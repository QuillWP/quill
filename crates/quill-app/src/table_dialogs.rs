//! Insert > Table and Format > Table Layout. Layouts
//! measured from the original.

use quill_base::commands::Cmd;
use std::ops::RangeInclusive;

#[cfg(not(test))]
use crate::build_info::app_text;
use quill_base::units;
use quill_core::props::{CellPad, MIN_CELL_TEXT, RowProps, Twips};
use quill_core::table::{self, Convert};
use quill_core::{Selection, StoryId};
use quill_view::docview::DocView;
use quill_view::docview::table_edit::{
    border_new_table, change_cells, table_edit_fits, table_selection,
};
use quill_widgets::dialog::Dialog;

const MAIN: StoryId = StoryId::Main;

// ----- Insert Table -----

/// The room a new table has where the insertion point is: the text
/// column, or the text of the cell it is in.
fn available_width(view: &DocView) -> Twips {
    let p = view.sel.focus.para;
    let text_width = view.doc.column_width_at(p);
    let paras = &view.doc.main.paras;
    let Some(row) = table::row_at(paras, p) else {
        return text_width;
    };
    let k = row.cell_of(p).unwrap_or(row.cells.len().saturating_sub(1));
    let props = table::row_props(paras, &row, text_width);
    // Rows of tables inside cells are fitted to their cell by layout, so
    // the room is bounded by the outer cells too.
    let own = (props.cells[k].width - props.gap).max(360);
    match table::row_at_level(paras, p, 1).filter(|outer| outer.first != row.first) {
        Some(outer) => {
            let outer_props = table::row_props(paras, &outer, text_width);
            let j = outer
                .cell_of(p)
                .unwrap_or(outer.cells.len().saturating_sub(1));
            own.min((outer_props.cells[j].width - outer_props.gap).max(360))
        }
        None => own,
    }
}

/// What Insert Table will do: make a new table, or turn the selected
/// paragraphs into one.
#[derive(Clone, Debug)]
pub struct InsertState {
    /// The selected paragraphs, when there is text to convert.
    pub convert: Option<(usize, usize)>,
    /// The room the table has. The width field shows it divided by the
    /// number of columns, rounded, so an unedited field reads back as that.
    room: Twips,
}

/// Down the first column, then the second.
const CONVERTS: [(&str, &str); 4] = [
    ("c_paras", "Paragraphs"),
    ("c_tabs", "Tab Delimited"),
    ("c_commas", "Comma Delimited"),
    ("c_side", "Side by Side Only"),
];

pub fn insert_table(view: &DocView) -> (Dialog, InsertState) {
    let (s, e) = view.sel.range();
    let paras = &view.doc.main.paras;
    let convert = (!view.sel.is_empty() && !paras[s.para].pap.in_table).then(|| {
        // A selection ending at a paragraph's very start leaves it out.
        let last = if e.offset == 0 && e.para > s.para {
            e.para - 1
        } else {
            e.para
        };
        (s.para, last)
    });
    let (mut cols, mut rows) = (2, 2);
    let mut tabs = false;
    if let Some((a, b)) = convert {
        tabs = paras[a..=b].iter().any(|p| p.text.contains('\t'));
        if tabs {
            cols = paras[a..=b]
                .iter()
                .map(|p| p.text.matches('\t').count() + 1)
                .max()
                .unwrap_or(1);
            rows = b - a + 1;
        } else {
            cols = 1;
            rows = b - a + 1;
        }
    }
    let room = available_width(view);
    let width = room / cols as Twips;
    let mut d = Dialog::new(Cmd::InsertTable.title(), 318.0, 186.0);
    d.text("Number of Columns:", 13.0, 16.0);
    d.field("cols", &cols.to_string(), 151.0, 14.0, 67.0);
    d.text("Number of Rows:", 13.0, 40.0);
    d.field("rows", &rows.to_string(), 151.0, 38.0, 67.0);
    d.text("Column Width:", 13.0, 65.0);
    d.field("width", &units::length(width), 151.0, 63.0, 67.0);
    d.button("format", "Format…", 231.0, 65.0, 69.0, false);
    d.group("Convert From", 12.0, 88.0, 291.0, 53.0);
    // Two columns of choices, as in the original.
    for (k, (id, label)) in CONVERTS.into_iter().enumerate() {
        let x = if k < 2 { 15.0 } else { 150.0 };
        let y = if k % 2 == 0 { 103.0 } else { 119.0 };
        let on = match k {
            0 => !tabs,
            1 => tabs,
            _ => false,
        };
        d.radio(id, label, x, y, 1, on);
        if convert.is_none() {
            d.disable(id);
        }
    }
    d.action_buttons(&[("cancel", "Cancel", 69.0, false), ("ok", "OK", 69.0, true)]);
    d.focus("cols");
    (d, InsertState { convert, room })
}

/// Keep the column width in step with the number of columns.
pub fn insert_changed(view: &DocView, d: &mut Dialog, id: &str) {
    if id == "cols"
        && let Ok(n) = d.field_text("cols").trim().parse::<usize>()
        && n > 0
    {
        let w = available_width(view) / n as Twips;
        d.set_field("width", &units::length(w));
    }
}

/// The columns, rows and column width Insert Table was asked for, or why
/// they will not do.
fn insert_values(st: &InsertState, d: &Dialog) -> Result<(usize, usize, Twips), &'static str> {
    // Converting tab or comma separated text takes the number of columns
    // from the text, so what the fields say about it does not matter.
    let from_text = st.convert.is_some() && !matches!(d.radio_on(1), "c_paras");
    let cols: usize = match d.field_text("cols").trim().parse() {
        Ok(n) if (1..=31).contains(&n) => n,
        _ if from_text => 1,
        _ => return Err("Number of Columns must be a number from 1 to 31."),
    };
    let rows: usize = match d.field_text("rows").trim().parse() {
        Ok(n) if (1..=999).contains(&n) => n,
        _ if from_text => 1,
        _ => return Err("Number of Rows must be a number from 1 to 999."),
    };
    // Past MAX_LENGTH, the next open would cut the width down, so the
    // document would change between saving and reopening.
    const RANGE: &str = "Column Width must be from 0.25 in to 22 in.";
    let shown = st.room / cols as Twips;
    match units::parse_length_from(&d.field_text("width"), shown) {
        Some(w) if w > quill_core::limits::MAX_LENGTH => Err(RANGE),
        Some(w) if w >= 360 => Ok((cols, rows, w)),
        // The width the dialog filled in for a wide row of text is under
        // the minimum; the table then divides the text width instead.
        _ if from_text => Ok((cols, rows, 0)),
        _ => Err(RANGE),
    }
}

/// How wide the table would be, and how much room there is for it (the
/// text column, or the cell it goes in), when it would not fit.
fn insert_too_wide(
    st: &InsertState,
    d: &Dialog,
    view: &DocView,
    cols: usize,
    width: Twips,
) -> Option<(Twips, Twips)> {
    // A converted table takes as many columns as its text has; one that
    // got no width of its own divides the room instead.
    let columns = match st.convert {
        Some((a, b)) if width > 0 => {
            let paras = &view.doc.main.paras[a..=b];
            let most = |sep: char| paras.iter().map(|p| p.text.matches(sep).count() + 1).max();
            match d.radio_on(1) {
                "c_tabs" => most('\t').unwrap_or(1),
                "c_commas" => most(',').unwrap_or(1),
                "c_side" => paras.len(),
                _ => cols,
            }
        }
        Some(_) => return None,
        None => cols,
    };
    let total = width.saturating_mul(columns as Twips);
    let room = available_width(view);
    // A table made to fill the room can come out a few twips over.
    (total > room + 20).then_some((total, room))
}

/// OK (or Format…): insert the table. False if a field is bad.
pub fn insert_apply(st: &InsertState, d: &Dialog, view: &mut DocView) -> bool {
    let (cols, rows, width) = match insert_values(st, d) {
        Ok(values) => values,
        Err(why) => {
            #[cfg(not(test))]
            crate::app::alert(app_text!("", " cannot insert this table."), why);
            let _ = why;
            return false;
        }
    };
    let how = match d.radio_on(1) {
        "c_tabs" => Convert::Tabs,
        "c_commas" => Convert::Commas,
        "c_side" => Convert::SideBySide,
        _ => Convert::Paragraphs(cols),
    };
    let refusal = if let Some((a, b)) = st.convert {
        view.doc.table_conversion_refusal(MAIN, a, b, how)
    } else {
        let cells = rows.saturating_mul(cols);
        let split = usize::from(view.sel.focus.offset > 0);
        view.doc
            .table_growth_refusal(cells.saturating_add(rows).saturating_add(split), cells)
    };
    if !table_edit_fits(view, refusal) {
        #[cfg(not(test))]
        if let Some(message) = &view.status {
            crate::app::alert(app_text!("", " cannot insert this table."), message);
        }
        return false;
    }
    if let Some((total, room)) = insert_too_wide(st, d, view, cols, width) {
        let place = if view.current_pap().in_table {
            "the cell"
        } else if view.doc.section_props_at(view.sel.focus.para).columns > 1 {
            "the column"
        } else {
            "the page"
        };
        #[cfg(not(test))]
        if !crate::app::ask(
            &format!("The table is wider than {place}."),
            &format!(
                "Its columns add up to {}, but there is room for {}. Insert it anyway?",
                units::length(total),
                units::length(room)
            ),
            "Insert",
        ) {
            return false;
        }
        #[cfg(test)]
        let _ = (total, room, place);
    }
    view.doc.begin(Cmd::InsertTable.full_name(), view.sel);
    let before = view.doc.main.paras.len();
    let at = match st.convert {
        Some((a, b)) => {
            let text_width = view.doc.column_width_at(a);
            view.doc.convert_to_table(MAIN, a, b, how, |n| {
                if width > 0 {
                    width
                } else {
                    (text_width / n as Twips).max(144)
                }
            })
        }
        None => {
            let at = view.sel.focus;
            if view.sel.is_empty() {
                view.doc.insert_table(MAIN, at, rows, cols, width)
            } else {
                at
            }
        }
    };
    if view.doc.main.paras.len() != before {
        border_new_table(view, at);
    }
    view.set_selection(Selection::caret(at));
    let sel = view.sel;
    view.doc.commit(sel);
    true
}

// ----- Convert to Table -----

// ----- Shared with Table Properties -----

/// The padding the selected cells share, left, top, right and bottom, a side
/// being None where they differ.
pub(crate) fn selected_padding(
    props: &[RowProps],
    columns: RangeInclusive<usize>,
) -> [Option<Twips>; 4] {
    let mut shown: [Option<Option<Twips>>; 4] = [None; 4];
    for p in props {
        let last = p.cells.len() - 1;
        for k in (*columns.start()).min(last)..=(*columns.end()).min(last) {
            let pad = p.padding_wanted(k);
            for (i, v) in [pad.left, pad.top, pad.right, pad.bottom]
                .into_iter()
                .enumerate()
            {
                shown[i] = match shown[i] {
                    None => Some(Some(v)),
                    Some(Some(old)) if old == v => Some(Some(v)),
                    _ => Some(None),
                };
            }
        }
    }
    shown.map(Option::flatten)
}

/// Why a column cannot be made as narrow as asked.
pub(crate) fn too_narrow(narrowest: Twips) -> String {
    format!(
        "With these cell margins, a column can be no narrower than {}.",
        units::length(narrowest)
    )
}

/// Why a cell `width` wide cannot have the left and right padding asked.
pub(crate) fn padding_too_wide(width: Twips) -> String {
    format!(
        "The cell padding leaves too little room for text. In a cell {} wide, \
         the left and right padding together can be up to {}.",
        units::length(width),
        units::length((width - MIN_CELL_TEXT).max(0))
    )
}

/// Side `i` of a cell's own padding: left, top, right or bottom.
pub(crate) fn pad_side(pad: &mut CellPad, i: usize) -> &mut Option<Twips> {
    match i {
        0 => &mut pad.left,
        1 => &mut pad.top,
        2 => &mut pad.right,
        _ => &mut pad.bottom,
    }
}

/// Length field `id`: None when empty, an error when it is
/// not a length. A field showing `old` reads back as exactly that.
pub(crate) fn field_len(
    d: &Dialog,
    id: &str,
    old: Option<Twips>,
    what: &str,
) -> Result<Option<Twips>, Option<String>> {
    let t = d.field_text(id);
    if t.trim().is_empty() {
        return Ok(None);
    }
    let value = match old {
        Some(old) => units::parse_length_from(&t, old),
        None => units::parse_length(&t),
    };
    in_range(what, &t, value, 0, quill_core::limits::MAX_LENGTH).map(Some)
}

/// A length read from `text` as `value`, if it is within `lowest..=highest`.
/// Otherwise the warning to show, in the unit typed, or None (nothing to say)
/// when the text is not a measurement at all.
pub(crate) fn in_range(
    what: &str,
    text: &str,
    value: Option<Twips>,
    lowest: Twips,
    highest: Twips,
) -> Result<Twips, Option<String>> {
    match value {
        Some(v) if (lowest..=highest).contains(&v) => Ok(v),
        _ => Err(units::range_warning(what, text, lowest, highest)),
    }
}

// ----- Table Layout -----

pub fn table_layout(view: &DocView) -> Option<Dialog> {
    let ts = table_selection(view)?;
    let mut d = Dialog::new(Cmd::TableLayout.title(), 241.0, 130.0);
    d.radio("row", "Row", 16.0, 8.0, 1, false);
    d.radio("column", "Column", 16.0, 26.0, 1, false);
    d.radio("selection", "Selection", 16.0, 43.0, 1, true);
    d.group("Shift Cells", 14.0, 62.0, 111.0, 57.0);
    d.radio("horiz", "Horizontally", 21.0, 80.0, 2, true);
    d.radio("vert", "Vertically", 21.0, 98.0, 2, false);
    d.button("insert", "Insert", 141.0, 10.0, 84.0, false);
    d.button("delete", "Delete", 141.0, 33.0, 84.0, false);
    d.button("merge", Cmd::MergeCells.name(), 141.0, 56.0, 84.0, false);
    d.button("split", Cmd::SplitCell.name(), 141.0, 79.0, 84.0, false);
    d.button("cancel", "Cancel", 141.0, 102.0, 84.0, false);
    if ts.from == ts.to && ts.rows.len() == 1 {
        d.disable("merge");
    }
    Some(d)
}

/// Shift Cells only means something for Selection.
pub fn table_layout_changed(d: &mut Dialog) {
    let sel = d.is_on("selection");
    d.enable("horiz", sel);
    d.enable("vert", sel);
}

/// Insert, Delete, Merge or Split Cells in Table Layout.
pub fn table_layout_button(d: &Dialog, view: &mut DocView, id: &str) {
    let what = if d.is_on("row") || (d.is_on("selection") && d.is_on("vert")) {
        "row"
    } else if d.is_on("column") {
        "column"
    } else {
        "cells"
    };
    change_cells(view, id, what);
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_core::{Document, Position};
    use quill_view::test_support::view_with_table;

    #[test]
    fn insert_table_dialog_makes_a_table() {
        let mut v = DocView::new(Document::new(), "T".into());
        let (mut d, st) = insert_table(&v);
        assert_eq!(d.field_text("width"), "3 in");
        assert!(!d.is_enabled("c_tabs"));
        d.set_field("cols", "4");
        insert_changed(&v, &mut d, "cols");
        assert_eq!(d.field_text("width"), "1.5 in");
        assert!(insert_apply(&st, &d, &mut v));
        let row = table::row_at(&v.doc.main.paras, 0).unwrap();
        assert_eq!(row.cells.len(), 4);
        assert_eq!(v.sel.focus, Position::new(0, 0));
    }

    #[test]
    fn insert_table_converts_text_wider_than_the_column_limit() {
        let line = (1..=70)
            .map(|n| format!("c{n}"))
            .collect::<Vec<_>>()
            .join("\t");
        let text = format!("{line}\n{line}");
        let mut v = DocView::new(quill_core::text::from_plain_text(&text), "T".into());
        let end = v.doc.main.paras[1].len();
        v.set_selection(Selection::new(Position::new(0, 0), Position::new(1, end)));
        let (d, st) = insert_table(&v);
        assert_eq!(d.field_text("cols"), "70");
        assert!(insert_apply(&st, &d, &mut v));
        let rows = table::table_rows(&v.doc.main.paras, 0);
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r.cells.len() == 70));
    }

    #[test]
    fn insert_table_keeps_the_column_width_it_showed() {
        let v = DocView::new(Document::new(), "T".into());
        let (mut d, st) = insert_table(&v);
        d.set_field("cols", "7");
        insert_changed(&v, &mut d, "cols");
        let exact = st.room / 7;
        // The field shows the width rounded, which reads back as another
        // width; an unedited OK must take the width it stands for.
        assert_ne!(units::parse_length(&d.field_text("width")), Some(exact));
        assert_eq!(insert_values(&st, &d), Ok((7, 2, exact)));
    }

    #[test]
    fn insert_table_refuses_a_new_table_with_too_many_columns() {
        let mut v = DocView::new(Document::new(), "T".into());
        let (mut d, st) = insert_table(&v);
        d.set_field("cols", "32");
        assert!(insert_values(&st, &d).is_err());
        assert!(!insert_apply(&st, &d, &mut v));
        assert!(table::row_at(&v.doc.main.paras, 0).is_none());
    }

    #[test]
    fn insert_table_refuses_a_column_wider_than_the_document_allows() {
        let mut v = DocView::new(Document::new(), "T".into());
        let (mut d, st) = insert_table(&v);
        d.set_field("width", "23 in");
        assert!(insert_values(&st, &d).is_err());
        assert!(!insert_apply(&st, &d, &mut v));
        assert!(table::row_at(&v.doc.main.paras, 0).is_none());
        d.set_field("width", "22 in");
        assert!(insert_values(&st, &d).is_ok());

        // Converted text is held to the same limit.
        let mut v = DocView::new(quill_core::text::from_plain_text("a\tb\nc\td"), "T".into());
        let end = v.doc.main.paras[1].len();
        v.set_selection(Selection::new(Position::new(0, 0), Position::new(1, end)));
        let (mut d, st) = insert_table(&v);
        d.set_field("width", "100 in");
        assert!(insert_values(&st, &d).is_err());
    }

    #[test]
    fn insert_table_in_a_cell_makes_a_table_in_the_cell() {
        let mut v = view_with_table();
        let (mut d, st) = insert_table(&v);
        d.set_field("rows", "2");
        d.set_field("cols", "2");
        insert_changed(&v, &mut d, "cols");
        // Each column gets half of what the cell has, less its padding.
        assert_eq!(
            d.field_text("width"),
            units::length((2000 - quill_core::props::TABLE_GAP) / 2)
        );
        assert!(insert_apply(&st, &d, &mut v));
        let paras = &v.doc.main.paras;
        assert_eq!(paras.iter().filter(|p| p.pap.level() == 2).count(), 6);
        let inner = table::table_rows(paras, v.sel.focus.para);
        assert_eq!(inner.len(), 2);
        assert!(inner.iter().all(|r| r.cells.len() == 2));
        // The outer table is still two rows by three cells.
        let outer = table::row_at_level(paras, 0, 1).unwrap();
        assert_eq!(outer.cells.len(), 3);
        // Tab moves between the inner cells, then to a new inner row.
        v.sel = Selection::caret(Position::new(inner[1].cells[1].0, 0));
        let mut clip = quill_view::docview::Clipboard::new();
        v.exec(quill_base::commands::Cmd::Tab, false, &mut clip);
        let rows = table::table_rows(&v.doc.main.paras, v.sel.focus.para);
        assert_eq!(rows.len(), 3);
        assert_eq!(v.doc.main.paras[v.sel.focus.para].pap.level(), 2);
    }

    #[test]
    fn a_table_inserted_in_a_column_is_as_wide_as_the_column() {
        let mut v = DocView::new(Document::new(), "T".into());
        v.doc.section.columns = 2;
        let column = v.doc.section.column_width(v.doc.props.text_width());
        assert!(column < v.doc.props.text_width() / 2);
        let (mut d, st) = insert_table(&v);
        d.set_field("cols", "3");
        insert_changed(&v, &mut d, "cols");
        let width = units::parse_length(&d.field_text("width")).unwrap();
        assert!((width * 3 - column).abs() <= 20, "{width} x 3 in {column}");
        // A table the width of the page is too wide for the column.
        let (_, room) = insert_too_wide(&st, &d, &v, 3, column).unwrap();
        assert_eq!(room, column);
    }

    #[test]
    fn insert_table_notices_columns_wider_than_the_room() {
        let v = DocView::new(Document::new(), "T".into());
        let (mut d, st) = insert_table(&v);
        // 4 columns of 3 inches on a 6 inch column: too wide.
        d.set_field("cols", "4");
        d.set_field("width", "3 in");
        let (total, room) = insert_too_wide(&st, &d, &v, 4, 4320).unwrap();
        assert_eq!((total, room), (17280, v.doc.props.text_width()));
        // The width the dialog fills in fits.
        insert_changed(&v, &mut d, "cols");
        let width = units::parse_length(&d.field_text("width")).unwrap();
        assert!(insert_too_wide(&st, &d, &v, 4, width).is_none());
        // In a cell the room is the cell's.
        let v = view_with_table();
        let (d, st) = insert_table(&v);
        let (_, room) = insert_too_wide(&st, &d, &v, 2, 2000).unwrap();
        assert_eq!(room, 2000 - quill_core::props::TABLE_GAP);
    }

    #[test]
    fn insert_table_converts_selected_text() {
        let mut v = DocView::new(quill_core::text::from_plain_text("a\tb\nc\td"), "T".into());
        v.set_selection(Selection::new(Position::new(0, 0), Position::new(1, 3)));
        let (d, st) = insert_table(&v);
        assert_eq!(d.field_text("cols"), "2");
        assert!(d.is_on("c_tabs"));
        assert!(insert_apply(&st, &d, &mut v));
        let rows = table::table_rows(&v.doc.main.paras, 0);
        assert_eq!(rows.len(), 2);
        assert_eq!(v.doc.main.paras[rows[1].cells[1].0].text, "d");
    }

    #[test]
    fn cell_text_is_never_narrower_than_its_least_room() {
        use quill_core::props::{CellPad, MIN_CELL_TEXT};
        let v = view_with_table();
        let row = table::row_at(&v.doc.main.paras, 0).unwrap();
        let mut p = table::row_props(&v.doc.main.paras, &row, 8640);
        // Padding wider than the cell, as a damaged file can have: laid out
        // shrunk alike, leaving the text its least room, and kept as asked.
        p.cells[0].width = 400;
        p.cells[0].pad = CellPad {
            left: Some(1000),
            right: Some(3000),
            top: None,
            bottom: None,
        };
        let pad = p.padding(0);
        assert_eq!(p.cells[0].width - pad.across(), MIN_CELL_TEXT);
        assert_eq!((pad.left, pad.right), (95, 285));
        assert!(!p.padding_fits(0));
        assert_eq!(p.padding_wanted(0).right, 3000);
        // In a cell narrower than that, no padding and no less than nothing.
        p.cells[0].width = 10;
        assert_eq!(p.padding(0).across(), 0);
    }

    #[test]
    fn table_layout_inserts_and_deletes() {
        let mut v = view_with_table();
        let mut d = table_layout(&v).unwrap();
        d.set_on("selection", false);
        d.set_on("row", true);
        table_layout_button(&d, &mut v, "insert");
        assert_eq!(table::table_rows(&v.doc.main.paras, 0).len(), 3);
        d.set_on("row", false);
        d.set_on("column", true);
        table_layout_button(&d, &mut v, "delete");
        let rows = table::table_rows(&v.doc.main.paras, 0);
        assert!(rows.iter().all(|r| r.cells.len() == 2));
        v.doc.undo();
        let rows = table::table_rows(&v.doc.main.paras, 0);
        assert!(rows.iter().all(|r| r.cells.len() == 3));
    }

    #[test]
    fn table_layout_delete_is_tracked_and_rejected() {
        let mut v = view_with_table();
        let chp = v.doc.styles.get(0).chp;
        let cells: Vec<usize> = table::table_rows(&v.doc.main.paras, 0)
            .iter()
            .flat_map(|r| r.cells.iter().map(|c| c.0))
            .collect();
        for (i, &c) in cells.iter().enumerate() {
            v.doc.main.paras[c].insert(0, &format!("c{i}"), chp);
        }
        v.doc.forget_history();
        v.doc.props.track_changes = true;
        v.doc.author = "Ada".into();
        let mut d = table_layout(&v).unwrap();
        d.set_on("selection", false);
        d.set_on("row", true);
        table_layout_button(&d, &mut v, "delete");
        // The table is still there, its first row's text marked deleted.
        let rows = table::table_rows(&v.doc.main.paras, 0);
        assert_eq!(rows.len(), 2);
        assert!(v.doc.has_changes());
        assert_eq!(v.doc.main.paras[cells[0]].text, "c0");
        v.doc.resolve_all_changes(false);
        assert!(!v.doc.has_changes());
        assert_eq!(table::table_rows(&v.doc.main.paras, 0).len(), 2);
        assert_eq!(v.doc.main.paras[cells[0]].text, "c0");
        // Accepting it empties the cells.
        table_layout_button(&d, &mut v, "delete");
        v.doc.resolve_all_changes(true);
        assert_eq!(v.doc.main.paras[cells[0]].text, "");
        assert_eq!(v.doc.main.paras[cells[3]].text, "c3");
    }

    #[test]
    fn table_layout_splits_the_selected_cell_in_two() {
        let mut v = view_with_table();
        let chp = v.doc.styles.get(0).chp;
        let first = table::table_rows(&v.doc.main.paras, 0)[0].cells[0].0;
        v.doc.main.paras[first].insert(0, "keep", chp);
        v.doc.forget_history();
        v.set_selection(Selection::caret(Position::new(first, 0)));
        let d = table_layout(&v).unwrap();
        table_layout_button(&d, &mut v, "split");
        let paras = &v.doc.main.paras;
        let rows = table::table_rows(paras, 0);
        assert_eq!(rows[0].cells.len(), 4);
        assert_eq!(rows[1].cells.len(), 3);
        let p = table::row_props(paras, &rows[0], 6000);
        assert_eq!(
            p.cells.iter().map(|c| c.width).collect::<Vec<_>>(),
            [1000, 1000, 2000, 2000]
        );
        assert_eq!(paras[rows[0].cells[0].0].text, "keep");
        assert_eq!(paras[rows[0].cells[1].0].text, "");
        v.doc.undo();
        assert_eq!(table::table_rows(&v.doc.main.paras, 0)[0].cells.len(), 3);
    }
}
