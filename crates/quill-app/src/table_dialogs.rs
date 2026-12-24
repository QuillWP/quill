//! Insert > Table and Format > Table Layout. Layouts
//! measured from the original.

use crate::commands::Cmd;
use std::ops::RangeInclusive;

use crate::build_info::APP_NAME;
#[cfg(not(test))]
use crate::build_info::app_text;
use crate::dialog::{Dialog, units};
use crate::docview::DocView;
use quill_core::para::Mark;
use quill_core::props::{BorderLine, BorderStyle, CellPad, MIN_CELL_TEXT, Rgb, RowProps, Twips};
use quill_core::table::{self, Convert, Row};
use quill_core::{Position, Selection, StoryId};

const MAIN: StoryId = StoryId::Main;

/// The table cells a selection covers: the rows it touches and the range
/// of cell numbers (taken from where it starts and ends).
#[derive(Clone, Debug)]
pub struct TableSel {
    pub rows: Vec<Row>,
    pub from: usize,
    pub to: usize,
}

pub fn table_selection(view: &DocView) -> Option<TableSel> {
    let (s, e) = view.sel.range();
    let paras = &view.doc.main.paras;
    // Loading repairs a row with no cells, but every use below needs one,
    // so such a row is never part of a selection.
    let first = table::row_at(paras, s.para).filter(|r| !r.cells.is_empty())?;
    let rows: Vec<Row> = table::table_rows(paras, s.para)
        .into_iter()
        .filter(|r| r.end >= s.para && r.first <= e.para.max(s.para) && !r.cells.is_empty())
        .collect();
    let a = first
        .cell_of(s.para)
        .unwrap_or(first.cells.len().saturating_sub(1));
    let last = rows.last().unwrap_or(&first);
    let b = last
        .cell_of(e.para)
        .unwrap_or(last.cells.len().saturating_sub(1));
    let (from, to) = if rows.len() > 1 {
        (a.min(b), a.max(b))
    } else {
        (a, b.max(a))
    };
    Some(TableSel { rows, from, to })
}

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

/// The room an existing table has, from paragraph `first` of it, and what
/// to call that room: the text column, or the cell a table in a cell
/// sits in.
pub(crate) fn room_for_table(view: &DocView, first: usize) -> (Twips, &'static str) {
    let paras = &view.doc.main.paras;
    let text_width = view.doc.column_width_at(first);
    let level = paras[first].pap.level();
    if level > 1
        && let Some(outer) = table::row_at_level(paras, first, level - 1)
    {
        let props = table::row_props(paras, &outer, text_width);
        let k = outer
            .cell_of(first)
            .unwrap_or(outer.cells.len().saturating_sub(1));
        return ((props.cells[k].width - props.gap).max(360), "the cell");
    }
    let place = if view.doc.section_props_at(first).columns > 1 {
        "the column"
    } else {
        "the page"
    };
    (text_width, place)
}

/// The widest row of the table holding paragraph `first`.
fn widest_row(view: &DocView, first: usize) -> Twips {
    let paras = &view.doc.main.paras;
    let text_width = view.doc.column_width_at(first);
    table::table_rows(paras, first)
        .iter()
        .map(|r| table::row_props(paras, r, text_width).width())
        .max()
        .unwrap_or(0)
}

/// A change is about to make the table at `first` (now `before` wide at
/// its widest row) `after` wide. If that takes it past its room for the
/// first time, ask whether to go ahead, as Insert Table does. True to go
/// ahead.
pub(crate) fn confirm_wider(
    view: &DocView,
    first: usize,
    before: Twips,
    after: Twips,
    button: &str,
) -> bool {
    let (room, place) = room_for_table(view, first);
    // A table made to fill the room can come out a few twips over.
    if after <= room + 20 || before > room + 20 {
        return true;
    }
    #[cfg(not(test))]
    return crate::app::ask(
        &format!("The table will be wider than {place}."),
        &format!(
            "Its columns will add up to {}, but there is room for {}. {button} anyway?",
            units::length(after),
            units::length(room)
        ),
        button,
    );
    #[cfg(test)]
    {
        let _ = (place, button);
        WIDER_ANSWER.with(|a| a.get())
    }
}

#[cfg(test)]
thread_local! {
    /// What the "wider than" question answers in tests.
    pub(crate) static WIDER_ANSWER: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// The widest row of the table at `first` once `widths` gives each row's
/// new total, rows it leaves out keeping theirs.
pub(crate) fn widest_after(view: &DocView, first: usize, changed: &[(usize, Twips)]) -> Twips {
    let paras = &view.doc.main.paras;
    let text_width = view.doc.column_width_at(first);
    table::table_rows(paras, first)
        .iter()
        .map(|r| {
            changed
                .iter()
                .find(|(end, _)| *end == r.end)
                .map_or_else(|| table::row_props(paras, r, text_width).width(), |c| c.1)
        })
        .max()
        .unwrap_or(0)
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

fn table_edit_fits(view: &mut DocView, refusal: Option<String>) -> bool {
    if let Some(why) = refusal {
        view.status = Some(format!("{APP_NAME} could not change the table: {why}."));
        false
    } else {
        true
    }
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

/// The line a new table is drawn with, from settings: from then on it
/// belongs to the table, and Format > Border changes it.
fn new_table_line() -> BorderLine {
    crate::settings::with(|s| BorderLine {
        style: if s.table_border_dotted {
            BorderStyle::Dotted
        } else {
            BorderStyle::Hairline
        },
        space: 0,
        color: Rgb(s.table_border_color & 0xFF_FFFF),
        width: 0,
    })
}

/// Give the table just made at `at` its borders, in the open undo step.
/// Rows beside it that were there already have their own, or none on
/// purpose, and are left alone.
pub fn border_new_table(view: &mut DocView, at: Position) {
    let line = new_table_line();
    let tw = view.doc.column_width_at(at.para);
    let rows = table::table_rows(&view.doc.main.paras, at.para);
    for row in rows.iter().filter(|r| r.first >= at.para) {
        let mut p = table::row_props(&view.doc.main.paras, row, tw);
        if p.cells.iter().any(|c| !c.borders.is_none()) {
            break;
        }
        for cell in &mut p.cells {
            cell.borders.top = line;
            cell.borders.bottom = line;
            cell.borders.left = line;
            cell.borders.right = line;
        }
        view.doc.set_row(MAIN, row.end, p);
    }
}

// ----- Convert to Table -----

/// What Convert to Table would do with the selected lines: which lines,
/// how they split into cells, and how many lines just above and below
/// look like more rows of the same table.
#[derive(Clone, Debug, PartialEq)]
pub struct ConvertPlan {
    pub first: usize,
    pub last: usize,
    pub how: Convert,
    pub above: usize,
    pub below: usize,
}

/// The selected tab or comma separated lines, if there are any. Tabs win
/// when a line has both, as in Insert Table.
pub fn convert_plan(view: &DocView) -> Option<ConvertPlan> {
    let (s, e) = view.sel.range();
    let paras = &view.doc.main.paras;
    if view.sel.is_empty() || paras[s.para].pap.in_table {
        return None;
    }
    // A selection ending at a paragraph's very start leaves it out.
    let last = if e.offset == 0 && e.para > s.para {
        e.para - 1
    } else {
        e.para
    };
    let selected = &paras[s.para..=last];
    if selected.iter().any(|p| p.pap.in_table) {
        return None;
    }
    let (sep, how) = if selected.iter().any(|p| p.text.contains('\t')) {
        ('\t', Convert::Tabs)
    } else if selected.iter().any(|p| p.text.contains(',')) {
        (',', Convert::Commas)
    } else {
        return None;
    };
    let fields = |p: &quill_core::para::Paragraph| p.text.matches(sep).count() + 1;
    // Neighbors are only offered when the selected lines all have the
    // same number of fields to match them against.
    let n = fields(&selected[0]);
    let uniform = selected.iter().all(|p| fields(p) == n);
    let like_table = |p: &quill_core::para::Paragraph| {
        uniform && !p.pap.in_table && p.mark == Mark::Paragraph && fields(p) == n && n > 1
    };
    let above = (0..s.para)
        .rev()
        .take_while(|&i| like_table(&paras[i]))
        .count();
    let below = (last + 1..paras.len())
        .take_while(|&i| like_table(&paras[i]))
        .count();
    Some(ConvertPlan {
        first: s.para,
        last,
        how,
        above,
        below,
    })
}

/// Make the plan's lines (and, if asked, the lines beside them that
/// matched) into a table. Each column is as wide as the text allows.
pub fn convert_lines(view: &mut DocView, plan: &ConvertPlan, with_neighbors: bool) {
    let (a, b) = if with_neighbors {
        (plan.first - plan.above, plan.last + plan.below)
    } else {
        (plan.first, plan.last)
    };
    let refusal = view.doc.table_conversion_refusal(MAIN, a, b, plan.how);
    if !table_edit_fits(view, refusal) {
        return;
    }
    let text_width = view.doc.column_width_at(a);
    view.doc.begin(Cmd::ConvertToTable.title(), view.sel);
    let at = view
        .doc
        .convert_to_table(MAIN, a, b, plan.how, |n| (text_width / n as Twips).max(144));
    border_new_table(view, at);
    view.set_selection(Selection::caret(at));
    let sel = view.sel;
    view.doc.commit(sel);
}

/// Convert to Table in the right-click menu: when lines beside the
/// selection look like part of the same table, ask whether to include them.
pub fn convert_command(view: &mut DocView) {
    let Some(plan) = convert_plan(view) else {
        return;
    };
    let mut with_neighbors = false;
    if plan.above + plan.below > 0 {
        let lines = |n: usize| {
            if n == 1 {
                "1 line".to_string()
            } else {
                format!("{n} lines")
            }
        };
        let place = match (plan.above, plan.below) {
            (a, 0) => format!("{} above", lines(a)),
            (0, b) => format!("{} below", lines(b)),
            (a, b) => format!("{} above and {} below", lines(a), lines(b)),
        };
        #[cfg(not(test))]
        match crate::app::ask_include(
            "Text next to the selection looks like part of the same table.",
            &format!("Include {place} in the table?"),
            "Include",
            "Selection Only",
        ) {
            Some(include) => with_neighbors = include,
            None => return,
        }
        #[cfg(test)]
        let _ = (place, &mut with_neighbors);
    }
    convert_lines(view, &plan, with_neighbors);
}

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

/// Delete cells under Track Changes: the text is marked deleted and the
/// table stays as it is, so Reject All can bring it back.
fn delete_cells_tracked(
    view: &mut DocView,
    ts: &TableSel,
    what: &str,
    n: usize,
    all_rows: Vec<Row>,
) {
    let rows = if what == "column" {
        all_rows
    } else {
        ts.rows.clone()
    };
    for row in &rows {
        let (from, to) = if what == "row" {
            (0, row.cells.len() - 1)
        } else {
            let from = ts.from.min(row.cells.len() - 1);
            (from, (from + n - 1).min(row.cells.len() - 1))
        };
        for &(a, b) in &row.cells[from..=to] {
            let end = view.doc.main.paras[b].len();
            view.doc
                .delete(MAIN, Position::new(a, 0), Position::new(b, end));
        }
    }
    let sel = view.sel;
    view.doc.commit(sel);
}

/// Split the selected cells. A cell merged down is split back into its
/// rows' cells, not into two side by side. Returns false when the split
/// does not fit the document's limits (nothing is changed then).
fn split_cell_selection(view: &mut DocView, ts: &TableSel, label: &'static str, tw: i32) -> bool {
    let paras = &view.doc.main.paras;
    let all = table::table_rows(paras, ts.rows[0].first);
    let start = all
        .iter()
        .position(|r| r.first == ts.rows[0].first)
        .unwrap_or(0);
    let merged: Vec<(usize, usize)> = (start..start + ts.rows.len())
        .flat_map(|r| {
            let n = all[r].cells.len();
            (ts.from.min(n - 1)..=ts.to.min(n - 1)).map(move |k| (r, k))
        })
        .filter(|&(r, k)| table::merge_top(paras, &all, r, k, tw).is_some())
        .collect();
    if merged.is_empty() {
        let cells = ts
            .rows
            .iter()
            .map(|row| {
                let p = table::row_props(paras, row, tw);
                table::split_cell_count(&p, ts.from, ts.to)
            })
            .fold(0usize, usize::saturating_add);
        let refusal = view.doc.table_growth_refusal(cells, cells);
        if !table_edit_fits(view, refusal) {
            return false;
        }
        view.doc.begin(label, view.sel);
        for row in ts.rows.iter().rev() {
            let paras = &view.doc.main.paras;
            let p = table::row_props(paras, row, tw);
            view.doc.split_cells(MAIN, row, &p, ts.from, ts.to);
        }
    } else {
        view.doc.begin(label, view.sel);
        for (r, k) in merged {
            view.doc.unmerge_down(MAIN, &all, r, k, tw);
        }
    }
    true
}

/// Merge the selected cells across and, for more than one row, down.
fn merge_cells_selection(view: &mut DocView, ts: &TableSel, tw: i32) {
    let paras = &view.doc.main.paras;
    let all = table::table_rows(paras, ts.rows[0].first);
    let start = all
        .iter()
        .position(|r| r.first == ts.rows[0].first)
        .unwrap_or(0);
    for row in ts.rows.iter().rev() {
        let paras = &view.doc.main.paras;
        let p = table::row_props(paras, row, tw);
        view.doc.merge_cells(MAIN, row, &p, ts.from, ts.to);
    }
    // Cells selected down more than one row become one tall cell.
    if ts.rows.len() > 1 {
        let paras = &view.doc.main.paras;
        let all = table::table_rows(paras, ts.rows[0].first);
        let rows = &all[start..(start + ts.rows.len()).min(all.len())];
        let cells: Vec<usize> = rows
            .iter()
            .map(|r| ts.from.min(r.cells.len() - 1))
            .collect();
        view.doc.merge_cells_down(MAIN, rows, &cells, tw);
    }
}

/// Insert cells before or after the selection, or delete them; columns
/// run through every row, cells just the selected ones.
fn cells_insert_or_delete(
    view: &mut DocView,
    ts: &TableSel,
    id: &str,
    what: &str,
    tw: i32,
    n: usize,
    all_rows: &[Row],
) {
    let rows = if what == "column" {
        all_rows.to_vec()
    } else {
        ts.rows.clone()
    };
    for row in rows.iter().rev() {
        let paras = &view.doc.main.paras;
        let p = table::row_props(paras, row, tw);
        let from = ts.from.min(row.cells.len() - 1);
        let to = (from + n - 1).min(row.cells.len() - 1);
        match id {
            "insert" => {
                let width = p.cells[from].width;
                view.doc.insert_cells(MAIN, row, &p, from, n, width);
            }
            "after" => {
                let width = p.cells[to].width;
                view.doc.insert_cells(MAIN, row, &p, to + 1, n, width);
            }
            _ => view.doc.delete_cells(MAIN, row, &p, from, to),
        }
    }
}

/// Change the selected cells, from Table Layout or a command: `id` is
/// insert (before them), after, delete, merge or split, and `what` is row,
/// column or cells.
pub fn change_cells(view: &mut DocView, id: &str, what: &str) {
    let Some(ts) = table_selection(view) else {
        return;
    };
    let tw = view.doc.column_width_at(ts.rows[0].first);
    let label = match id {
        "insert" | "after" => "Insert Cells",
        "delete" => Cmd::DeleteCells.full_name(),
        "split" => Cmd::SplitCell.title(),
        _ => Cmd::MergeCells.title(),
    };
    let first_para = ts.rows[0].first;
    let all_rows = table::table_rows(&view.doc.main.paras, first_para);
    let n = ts.to - ts.from + 1;
    let growth = match (id, what) {
        ("insert", "row") => {
            let cells = ts.rows.len().saturating_mul(ts.rows[0].cells.len());
            Some((cells.saturating_add(ts.rows.len()), cells))
        }
        ("insert" | "after", target) => {
            let rows = if target == "column" {
                all_rows.len()
            } else {
                ts.rows.len()
            };
            let cells = rows.saturating_mul(n);
            Some((cells, cells))
        }
        _ => None,
    };
    let refusal =
        growth.and_then(|(paragraphs, cells)| view.doc.table_growth_refusal(paragraphs, cells));
    if !table_edit_fits(view, refusal) {
        return;
    }
    if id != "split" {
        view.doc.begin(label, view.sel);
    }
    if id == "delete" && view.doc.props.track_changes {
        delete_cells_tracked(view, &ts, what, n, all_rows);
        return;
    }
    let paras = &view.doc.main.paras;
    match (id, what) {
        ("insert", "row") => {
            let row = &ts.rows[0];
            let props = table::row_props(paras, row, tw);
            view.doc
                .insert_rows(MAIN, row, false, ts.rows.len(), &props);
        }
        ("delete", "row") => {
            let (a, b) = (ts.rows[0].clone(), ts.rows.last().unwrap().clone());
            view.doc.delete_rows(MAIN, &a, &b);
        }
        ("split", _) => {
            if !split_cell_selection(view, &ts, label, tw) {
                return;
            }
        }
        ("merge", _) => merge_cells_selection(view, &ts, tw),
        _ => cells_insert_or_delete(view, &ts, id, what, tw, n, &all_rows),
    }
    // Put the insertion point back in the table, where it was if possible.
    let paras = &view.doc.main.paras;
    let p = first_para.min(paras.len() - 1);
    view.set_selection(Selection::caret(Position::new(p, 0)));
    let sel = view.sel;
    view.doc.commit(sel);
}

/// Insert Row Above or Below: as many empty rows as are selected, above
/// the first or below the last. The insertion point goes to the first new
/// row, in the column it was in.
pub fn insert_rows(view: &mut DocView, below: bool) {
    let Some(ts) = table_selection(view) else {
        return;
    };
    let row = if below {
        ts.rows.last()
    } else {
        ts.rows.first()
    };
    let Some(row) = row.cloned() else {
        return;
    };
    let tw = view.doc.column_width_at(row.first);
    let props = table::row_props(&view.doc.main.paras, &row, tw);
    let cells = ts.rows.len().saturating_mul(row.cells.len());
    let refusal = view
        .doc
        .table_growth_refusal(cells.saturating_add(ts.rows.len()), cells);
    if !table_edit_fits(view, refusal) {
        return;
    }
    view.doc.begin("Insert Row", view.sel);
    view.doc
        .insert_rows(MAIN, &row, below, ts.rows.len(), &props);
    let at = if below { row.end + 1 } else { row.first };
    let new = table::row_at(&view.doc.main.paras, at);
    let p = new.map_or(at, |r| r.cells[ts.from.min(r.cells.len() - 1)].0);
    view.set_selection(Selection::caret(Position::new(p, 0)));
    let sel = view.sel;
    view.doc.commit(sel);
}

/// Insert Column Left or Right: as many empty columns as are selected,
/// through every row, each as wide as the cell beside it. A table that ran
/// margin to margin still does, its columns narrowed to make room.
pub fn insert_columns(view: &mut DocView, right: bool) {
    let Some(ts) = table_selection(view) else {
        return;
    };
    let first = ts.rows[0].first;
    let tw = view.doc.column_width_at(first);
    let here = view.sel.focus.para;
    let rows = table::table_rows(&view.doc.main.paras, first);
    let Some(top) = rows.first().map(|r| r.first) else {
        return;
    };
    let row_index = rows.iter().position(|r| r.first <= here && here <= r.end);
    let full = table::is_full_width(&view.doc.main.paras, &rows, tw);
    let n = ts.to - ts.from + 1;
    let cells = rows.len().saturating_mul(n);
    let refusal = view.doc.table_growth_refusal(cells, cells);
    if !table_edit_fits(view, refusal) {
        return;
    }
    if !full {
        let paras = &view.doc.main.paras;
        let after: Vec<(usize, Twips)> = rows
            .iter()
            .map(|row| {
                let p = table::row_props(paras, row, tw);
                let last = row.cells.len() - 1;
                let beside = if right {
                    ts.to.min(last)
                } else {
                    ts.from.min(last)
                };
                let added = Twips::try_from(n)
                    .unwrap_or(Twips::MAX)
                    .saturating_mul(p.cells[beside].width);
                (row.end, p.width().saturating_add(added))
            })
            .collect();
        let after = widest_after(view, top, &after);
        if !confirm_wider(view, top, widest_row(view, top), after, "Insert") {
            return;
        }
    }
    view.doc.begin("Insert Column", view.sel);
    for row in rows.iter().rev() {
        let p = table::row_props(&view.doc.main.paras, row, tw);
        let last = row.cells.len() - 1;
        let beside = if right {
            ts.to.min(last)
        } else {
            ts.from.min(last)
        };
        let at = if right { beside + 1 } else { beside };
        let width = p.cells[beside].width;
        view.doc.insert_cells(MAIN, row, &p, at, n, width);
    }
    let rows = table::table_rows(&view.doc.main.paras, top);
    if full {
        view.doc.fit_rows(MAIN, &rows, tw, tw);
    }
    let row = &rows[row_index.unwrap_or(0).min(rows.len() - 1)];
    let at = if right { ts.to + 1 } else { ts.from };
    let p = row.cells[at.min(row.cells.len() - 1)].0;
    view.set_selection(Selection::caret(Position::new(p, 0)));
    let sel = view.sel;
    view.doc.commit(sel);
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_core::Document;

    fn view_with_table() -> DocView {
        let mut v = DocView::new(Document::new(), "T".into());
        let at = v.doc.insert_table(MAIN, Position::new(0, 0), 2, 3, 2000);
        v.set_selection(Selection::caret(at));
        v
    }

    #[test]
    fn insert_row_above_and_below_span_the_table() {
        let mut v = view_with_table();
        let paras = &v.doc.main.paras;
        let second = table::table_rows(paras, 0)[1].cells[1].0;
        v.set_selection(Selection::caret(Position::new(second, 0)));
        insert_rows(&mut v, true);
        let rows = table::table_rows(&v.doc.main.paras, 0);
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|r| r.cells.len() == 3));
        assert_eq!(v.sel.focus.para, rows[2].cells[1].0);
        insert_rows(&mut v, false);
        let rows = table::table_rows(&v.doc.main.paras, 0);
        assert_eq!(rows.len(), 4);
        assert_eq!(v.sel.focus.para, rows[2].cells[1].0);
        v.doc.undo();
        assert_eq!(table::table_rows(&v.doc.main.paras, 0).len(), 3);
    }

    #[test]
    fn insert_column_runs_through_every_row() {
        let mut v = view_with_table();
        insert_columns(&mut v, true);
        let paras = &v.doc.main.paras;
        let rows = table::table_rows(paras, 0);
        assert!(rows.iter().all(|r| r.cells.len() == 4));
        assert_eq!(v.sel.focus.para, rows[0].cells[1].0);
        let w = table::row_props(paras, &rows[1], 9360);
        assert_eq!(w.width(), 8000);
        insert_columns(&mut v, false);
        let rows = table::table_rows(&v.doc.main.paras, 0);
        assert!(rows.iter().all(|r| r.cells.len() == 5));
        assert_eq!(v.sel.focus.para, rows[0].cells[1].0);
    }

    #[test]
    fn merge_cells_down_a_column_and_split_it_again() {
        let mut v = view_with_table();
        v.doc
            .insert_text(MAIN, Position::new(0, 0), "top", Default::default());
        v.doc
            .insert_text(MAIN, Position::new(4, 0), "under", Default::default());
        v.doc.forget_history();
        // From the first row's first cell to the second row's.
        v.set_selection(Selection::new(Position::new(0, 0), Position::new(4, 0)));
        change_cells(&mut v, "merge", "cells");
        let paras = &v.doc.main.paras;
        let rows = table::table_rows(paras, 0);
        let vm = |r: usize| table::row_props(paras, &rows[r], 8640).cells[0].vmerge;
        assert_eq!(vm(0), quill_core::VMerge::Restart);
        assert_eq!(vm(1), quill_core::VMerge::Continue);
        assert_eq!(paras[rows[0].cells[0].0].text, "top");
        assert_eq!(paras[rows[0].cells[0].1].text, "under");
        assert!(paras[rows[1].cells[0].0].text.is_empty());
        // Split Cell on it takes the merge apart, keeping the text on top.
        v.set_selection(Selection::caret(Position::new(rows[1].cells[0].0, 0)));
        change_cells(&mut v, "split", "cells");
        let paras = &v.doc.main.paras;
        let rows = table::table_rows(paras, 0);
        for r in &rows {
            let p = table::row_props(paras, r, 8640);
            assert_eq!(p.cells.len(), 3);
            assert_eq!(p.cells[0].vmerge, quill_core::VMerge::None);
        }
    }

    #[test]
    fn a_column_that_takes_the_table_past_the_page_is_asked_about() {
        // 3 columns of 2000 twips in a 8640-twip column: a fourth fits, a
        // fifth does not.
        let mut v = view_with_table();
        let cells = |v: &DocView| {
            let paras = &v.doc.main.paras;
            table::row_props(paras, &table::table_rows(paras, 0)[0], 8640)
                .cells
                .len()
        };
        insert_columns(&mut v, true);
        assert_eq!(cells(&v), 4);
        WIDER_ANSWER.with(|a| a.set(false));
        insert_columns(&mut v, true);
        assert_eq!(cells(&v), 4);
        WIDER_ANSWER.with(|a| a.set(true));
        insert_columns(&mut v, true);
        assert_eq!(cells(&v), 5);
        // Once it is past the page, widening it more is not asked again.
        WIDER_ANSWER.with(|a| a.set(false));
        insert_columns(&mut v, true);
        assert_eq!(cells(&v), 6);
        WIDER_ANSWER.with(|a| a.set(true));
    }

    #[test]
    fn a_full_width_table_stays_full_width_with_a_new_column() {
        let mut v = DocView::new(Document::new(), "T".into());
        let tw = v.doc.props.text_width();
        let at = v.doc.insert_table(MAIN, Position::new(0, 0), 2, 3, tw / 3);
        v.set_selection(Selection::caret(at));
        insert_columns(&mut v, false);
        let paras = &v.doc.main.paras;
        for r in table::table_rows(paras, 0) {
            let p = table::row_props(paras, &r, tw);
            assert_eq!(p.cells.len(), 4);
            assert_eq!(p.width(), tw);
        }
    }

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
    fn convert_to_table_offers_the_lines_that_match() {
        let text = "intro\na,b,c\nd,e,f\ng,h,i\nj,k,l\nclosing, with a comma";
        let mut v = DocView::new(quill_core::text::from_plain_text(text), "T".into());
        let end = v.doc.main.paras[3].len();
        v.set_selection(Selection::new(Position::new(2, 0), Position::new(3, end)));
        let plan = convert_plan(&v).unwrap();
        assert_eq!(plan.how, Convert::Commas);
        assert_eq!((plan.first, plan.last), (2, 3));
        assert_eq!((plan.above, plan.below), (1, 1));
        convert_lines(&mut v, &plan, true);
        let rows = table::table_rows(&v.doc.main.paras, 1);
        assert_eq!(rows.len(), 4);
        assert!(rows.iter().all(|r| r.cells.len() == 3));
        assert_eq!(v.doc.main.paras[0].text, "intro");
        assert!(
            v.doc
                .main
                .paras
                .iter()
                .any(|p| p.text.starts_with("closing"))
        );
    }

    #[test]
    fn convert_to_table_selection_only_and_no_plan_for_plain_text() {
        let mut v = DocView::new(
            quill_core::text::from_plain_text("a\tb\nc\td\ne\tf"),
            "T".into(),
        );
        let end = v.doc.main.paras[1].len();
        v.set_selection(Selection::new(Position::new(1, 0), Position::new(1, end)));
        let plan = convert_plan(&v).unwrap();
        assert_eq!((plan.above, plan.below), (1, 1));
        convert_lines(&mut v, &plan, false);
        assert_eq!(table::table_rows(&v.doc.main.paras, 0).len(), 0);
        assert_eq!(table::table_rows(&v.doc.main.paras, 1).len(), 1);
        let mut plain = DocView::new(
            quill_core::text::from_plain_text("no delimiters"),
            "T".into(),
        );
        plain.set_selection(Selection::new(Position::new(0, 0), Position::new(0, 5)));
        assert!(convert_plan(&plain).is_none());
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
        let mut clip = crate::docview::Clipboard::new();
        v.exec(crate::commands::Cmd::Tab, false, &mut clip);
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
    fn a_new_table_has_borders_from_the_settings() {
        let mut v = DocView::new(Document::new(), String::new());
        v.doc.begin("t", v.sel);
        let at = v.doc.insert_table(MAIN, Position::new(0, 0), 2, 2, 2000);
        border_new_table(&mut v, at);
        let sel = v.sel;
        v.doc.commit(sel);
        let line = new_table_line();
        for row in table::table_rows(&v.doc.main.paras, 0) {
            let p = table::row_props(&v.doc.main.paras, &row, 8640);
            assert!(p.cells.iter().all(|c| {
                let b = c.borders;
                [b.top, b.bottom, b.left, b.right] == [line; 4]
            }));
        }
        // Changing the setting later leaves the table as it is: it holds
        // its own color and style.
        assert_ne!(line.style, BorderStyle::None);
    }

    #[test]
    fn cells_go_in_before_or_after_the_one_selected() {
        let mut v = DocView::new(Document::new(), String::new());
        v.doc.begin("t", v.sel);
        v.doc.insert_table(MAIN, Position::new(0, 0), 1, 2, 2000);
        let sel = v.sel;
        v.doc.commit(sel);
        v.set_selection(Selection::caret(Position::new(0, 0)));
        v.type_text("A");
        let cell = |v: &DocView| {
            let row = table::row_at(&v.doc.main.paras, 0).unwrap();
            let k = row
                .cells
                .iter()
                .position(|&(a, _)| v.doc.main.paras[a].text == "A")
                .unwrap();
            (k, row.cells.len())
        };
        change_cells(&mut v, "after", "cells");
        assert_eq!(cell(&v), (0, 3));
        v.set_selection(Selection::caret(Position::new(0, 0)));
        change_cells(&mut v, "insert", "cells");
        assert_eq!(cell(&v), (1, 4));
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
