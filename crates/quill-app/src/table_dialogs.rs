//! Insert > Table, Format > Table Cells and Format > Table Layout. Layouts
//! measured from the original.

#[cfg(not(test))]
use crate::build_info::app_text;
use crate::dialog::{Dialog, units};
use crate::docview::DocView;
use quill_core::para::Mark;
use quill_core::props::{Align, BorderLine, BorderStyle, Rgb, RowHeight, RowProps, Twips, VAlign};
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
    let first = table::row_at(paras, s.para)?;
    let rows: Vec<Row> = table::table_rows(paras, s.para)
        .into_iter()
        .filter(|r| r.end >= s.para && r.first <= e.para.max(s.para))
        .collect();
    let a = first.cell_of(s.para).unwrap_or(first.cells.len() - 1);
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
    let k = row.cell_of(p).unwrap_or(row.cells.len() - 1);
    let props = table::row_props(paras, &row, text_width);
    // Rows of tables inside cells are fitted to their cell by layout, so
    // the room is bounded by the outer cells too.
    let own = (props.cells[k].width - props.gap).max(360);
    match table::row_at_level(paras, p, 1).filter(|outer| outer.first != row.first) {
        Some(outer) => {
            let outer_props = table::row_props(paras, &outer, text_width);
            let j = outer.cell_of(p).unwrap_or(outer.cells.len() - 1);
            own.min((outer_props.cells[j].width - outer_props.gap).max(360))
        }
        None => own,
    }
}

/// The room an existing table has, from paragraph `first` of it, and what
/// to call that room: the text column, or the cell a table in a cell
/// sits in.
fn room_for_table(view: &DocView, first: usize) -> (Twips, &'static str) {
    let paras = &view.doc.main.paras;
    let text_width = view.doc.column_width_at(first);
    let level = paras[first].pap.level();
    if level > 1
        && let Some(outer) = table::row_at_level(paras, first, level - 1)
    {
        let props = table::row_props(paras, &outer, text_width);
        let k = outer.cell_of(first).unwrap_or(outer.cells.len() - 1);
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
    let width = available_width(view) / cols as Twips;
    let mut d = Dialog::new("Table", 318.0, 186.0);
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
    (d, InsertState { convert })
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
    match units::parse_length(&d.field_text("width")) {
        Some(w) if w >= 360 => Ok((cols, rows, w)),
        // The width the dialog filled in for a wide row of text is under
        // the minimum; the table then divides the text width instead.
        _ if from_text => Ok((cols, rows, 0)),
        _ => Err("Column Width must be at least 0.25 in."),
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
    view.doc.begin("Insert Table", view.sel);
    let before = view.doc.main.paras.len();
    let at = match st.convert {
        Some((a, b)) => {
            let how = match d.radio_on(1) {
                "c_tabs" => Convert::Tabs,
                "c_commas" => Convert::Commas,
                "c_side" => Convert::SideBySide,
                _ => Convert::Paragraphs(cols),
            };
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
    let text_width = view.doc.column_width_at(a);
    view.doc.begin("Convert to Table", view.sel);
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

// ----- Table Cells -----

const APPLY_TO: [&str; 4] = [
    "Selection",
    "Each Cell In Table",
    "Entire Columns Selected",
    "Entire Rows Selected",
];

const HALIGN: [&str; 4] = ["Left", "Center", "Right", "Justified"];
const VALIGN: [&str; 3] = ["Top", "Center", "Bottom"];

/// The first selected cell's alignment, as indexes into VALIGN and HALIGN.
fn cell_alignment(view: &DocView, ts: &TableSel) -> (usize, usize) {
    let paras = &view.doc.main.paras;
    let row = &ts.rows[0];
    let k = ts.from.min(row.cells.len() - 1);
    let props = table::row_props(paras, row, view.doc.column_width_at(row.first));
    let v = match props.cells[k].valign {
        VAlign::Top => 0,
        VAlign::Center => 1,
        VAlign::Bottom => 2,
    };
    let h = match paras[row.cells[k].0].pap.align {
        Align::Left => 0,
        Align::Center => 1,
        Align::Right => 2,
        Align::Justify => 3,
    };
    (v, h)
}

/// The selected rows' layouts, and the column width if the selected cells
/// share one.
fn selected_rows(view: &DocView, ts: &TableSel) -> (Vec<RowProps>, Option<Twips>) {
    let paras = &view.doc.main.paras;
    let tw = view.doc.column_width_at(ts.rows[0].first);
    let props: Vec<RowProps> = ts
        .rows
        .iter()
        .map(|r| table::row_props(paras, r, tw))
        .collect();
    let widths: Vec<Twips> = props
        .iter()
        .flat_map(|p| {
            p.cells[ts.from.min(p.cells.len() - 1)..=ts.to.min(p.cells.len() - 1)]
                .iter()
                .map(|c| c.width)
        })
        .collect();
    let width = widths
        .windows(2)
        .all(|w| w[0] == w[1])
        .then(|| widths.first().copied())
        .flatten();
    (props, width)
}

/// What every selected row has for `f`, or None where they differ.
fn shared<T: PartialEq>(props: &[RowProps], f: impl Fn(&RowProps) -> T) -> Option<T> {
    let first = f(props.first()?);
    props[1..].iter().all(|p| f(p) == first).then_some(first)
}

/// How Table Cells shows a row height: the popup's choice and the field's
/// text. Rows that differ show the first row's choice and an empty field.
fn height_shown(props: &[RowProps]) -> (usize, String) {
    let rule = |h: RowHeight| match h {
        RowHeight::Auto => 0,
        RowHeight::AtLeast(_) => 1,
        RowHeight::Exactly(_) => 2,
    };
    match shared(props, |p| p.height) {
        Some(RowHeight::Auto) => (0, String::new()),
        Some(RowHeight::AtLeast(t) | RowHeight::Exactly(t)) => {
            (rule(props[0].height), units::points(t))
        }
        None => (rule(props[0].height), String::new()),
    }
}

/// The row alignment's place in Table Cells' popup.
fn align_index(a: Align) -> usize {
    match a {
        Align::Center => 1,
        Align::Right => 2,
        _ => 0,
    }
}

/// The padding the selected cells share, left, top, right and bottom, a side
/// being None where they differ.
fn selected_padding(props: &[RowProps], ts: &TableSel) -> [Option<Twips>; 4] {
    let mut shown: [Option<Option<Twips>>; 4] = [None; 4];
    for p in props {
        for k in ts.from.min(p.cells.len() - 1)..=ts.to.min(p.cells.len() - 1) {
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

/// The room above the table (on its first row) and below it (on its last).
fn table_spacing(view: &DocView, ts: &TableSel) -> (Twips, Twips) {
    let paras = &view.doc.main.paras;
    let tw = view.doc.column_width_at(ts.rows[0].first);
    let rows = table::table_rows(paras, ts.rows[0].first);
    match (rows.first(), rows.last()) {
        (Some(a), Some(b)) => (
            table::row_props(paras, a, tw).spacing.before,
            table::row_props(paras, b, tw).spacing.after,
        ),
        _ => (0, 0),
    }
}

pub fn table_cells(view: &DocView) -> Option<Dialog> {
    let ts = table_selection(view)?;
    let (props, width) = selected_rows(view, &ts);
    let width = width.map(units::length).unwrap_or_default();
    // Row settings the selected rows do not share show empty (or, for a
    // popup, as the first row has them) and change only if edited.
    let mut d = Dialog::new("Table Cells", 352.0, 432.0);
    d.text("Apply To:", 15.0, 9.0);
    d.popup("applyto", &APPLY_TO, 0, 82.0, 7.0, 170.0);
    d.text("Column Width:", 15.0, 34.0);
    d.field("width", &width, 186.0, 32.0, 65.0);
    d.group("Row", 11.0, 54.0, 249.0, 121.0);
    d.text("Height:", 17.0, 73.0);
    let (rule, value) = height_shown(&props);
    d.popup(
        "height",
        &["Auto", "At Least", "Exactly"],
        rule,
        90.0,
        72.0,
        82.0,
    );
    d.field("height_by", &value, 185.0, 70.0, 66.0);
    let text = |t: Option<Twips>| t.map(units::length).unwrap_or_default();
    d.text("Space Between Columns:", 17.0, 99.0);
    d.field("gap", &text(shared(&props, |p| p.gap)), 185.0, 97.0, 66.0);
    d.text("Indent:", 17.0, 126.0);
    d.field(
        "indent",
        &text(shared(&props, |p| p.indent)),
        185.0,
        124.0,
        66.0,
    );
    d.text("Alignment:", 17.0, 152.0);
    d.popup(
        "align",
        &["Left", "Center", "Right"],
        align_index(props[0].align),
        173.0,
        151.0,
        79.0,
    );
    let (v, h) = cell_alignment(view, &ts);
    d.group("Text In Cell", 11.0, 182.0, 249.0, 72.0);
    d.text("Horizontal:", 17.0, 201.0);
    d.popup("halign", &HALIGN, h, 120.0, 199.0, 132.0);
    d.text("Vertical:", 17.0, 227.0);
    d.popup("valign", &VALIGN, v, 120.0, 225.0, 132.0);
    let shown = selected_padding(&props, &ts);
    d.group("Cell Padding", 11.0, 260.0, 249.0, 72.0);
    d.text("Top:", 17.0, 281.0);
    d.field("pad_top", &text(shown[1]), 62.0, 278.0, 64.0);
    d.text("Bottom:", 136.0, 281.0);
    d.field("pad_bottom", &text(shown[3]), 188.0, 278.0, 64.0);
    d.text("Left:", 17.0, 307.0);
    d.field("pad_left", &text(shown[0]), 62.0, 304.0, 64.0);
    d.text("Right:", 136.0, 307.0);
    d.field("pad_right", &text(shown[2]), 188.0, 304.0, 64.0);
    let (before, after) = table_spacing(view, &ts);
    d.group("Space Around Table", 11.0, 340.0, 249.0, 46.0);
    d.text("Above:", 17.0, 361.0);
    d.field("space_before", &units::length(before), 62.0, 358.0, 64.0);
    d.text("Below:", 136.0, 361.0);
    d.field("space_after", &units::length(after), 188.0, 358.0, 64.0);
    d.button("border", "Borders…", 271.0, 88.0, 69.0, false);
    d.action_buttons(&[
        ("cancel", "Cancel", 69.0, false),
        ("apply", "Apply", 69.0, false),
        ("ok", "OK", 69.0, true),
    ]);
    d.focus("width");
    d.mark_shown();
    Some(d)
}

/// Length field `id` of Table Cells: None when empty, an error when it is
/// not a length. A field showing `old` reads back as exactly that.
fn field_len(d: &Dialog, id: &str, old: Option<Twips>) -> Result<Option<Twips>, ()> {
    let t = d.field_text(id);
    if t.trim().is_empty() {
        Ok(None)
    } else {
        match old {
            Some(old) => units::parse_length_from(&t, old),
            None => units::parse_length(&t),
        }
        .map(Some)
        .ok_or(())
    }
}

/// What Table Cells' fields ask for, read once and used for the checks, the
/// page-width warning and the change. Each is None where it stays as it is.
struct CellsPlan {
    ts: TableSel,
    /// Apply To's choice.
    mode: usize,
    /// The rows Apply To reaches.
    rows: Vec<Row>,
    width: Option<Twips>,
    gap: Option<Twips>,
    indent: Option<Twips>,
    /// Padding, left, top, right and bottom.
    pad: [Option<Twips>; 4],
    before: Option<Twips>,
    after: Option<Twips>,
    height: Option<RowHeight>,
    align: Option<Align>,
    valign: Option<VAlign>,
    halign: Option<Align>,
}

impl CellsPlan {
    /// The columns Apply To reaches in a row of `n` cells.
    fn cols(&self, n: usize) -> std::ops::RangeInclusive<usize> {
        match self.mode {
            1 | 3 => 0..=n - 1,
            _ => self.ts.from.min(n - 1)..=self.ts.to.min(n - 1),
        }
    }

    /// Row `p` as the plan leaves it, apart from its first and last rows'
    /// room round the table and the text alignment, which are paragraphs'.
    fn change_row(&self, p: &mut RowProps) {
        for k in self.cols(p.cells.len()) {
            let cell = &mut p.cells[k];
            if let Some(w) = self.width {
                cell.width = w;
            }
            if let Some(v) = self.valign {
                cell.valign = v;
            }
            for (i, v) in self.pad.iter().enumerate() {
                let Some(v) = *v else {
                    continue;
                };
                let side = match i {
                    0 => &mut cell.pad.left,
                    1 => &mut cell.pad.top,
                    2 => &mut cell.pad.right,
                    _ => &mut cell.pad.bottom,
                };
                // Over the whole table, top and bottom become the table's
                // own padding, so new cells and rows follow it.
                *side = if self.mode == 1 && (i == 1 || i == 3) {
                    None
                } else {
                    Some(v)
                };
            }
        }
        if self.mode == 1 {
            if let Some(v) = self.pad[1] {
                p.spacing.pad_top = v;
            }
            if let Some(v) = self.pad[3] {
                p.spacing.pad_bottom = v;
            }
        }
        if let Some(g) = self.gap {
            p.gap = g.max(0);
        }
        if let Some(i) = self.indent {
            p.indent = i;
        }
        if let Some(h) = self.height {
            p.height = h;
        }
        if let Some(a) = self.align {
            p.align = a;
        }
    }
}

/// Read Table Cells' fields against the table as it is. A field left as
/// the dialog showed it (when it opened, or after its last Apply) changes
/// nothing. Ok(None) with no table selected. Err(None) when a field is not
/// a length, which leaves the dialog open as other dialogs do; Err(Some)
/// with what to tell the person when Quill cannot do what the fields ask:
/// a column narrower than `MIN_CELL_WIDTH`, or left and right padding that
/// leave a cell's text less than `MIN_CELL_TEXT`.
fn read_cells(d: &Dialog, view: &DocView) -> Result<Option<CellsPlan>, Option<String>> {
    use quill_core::props::{MIN_CELL_TEXT, MIN_CELL_WIDTH};
    let Some(ts) = table_selection(view) else {
        return Ok(None);
    };
    let (props, shown_width) = selected_rows(view, &ts);
    let len = |id, old: Option<Twips>| field_len(d, id, old).map_err(|()| None);
    // The width shows the selected cells' own, so it goes to the other
    // cells Apply To reaches only if it was typed. Unchanged, it would make
    // every cell in the table as wide as the selected one.
    let width = len("width", shown_width)?.filter(|_| d.field_edited("width"));
    if width.is_some_and(|w| w < MIN_CELL_WIDTH) {
        return Err(Some(format!(
            "A column can be no narrower than {}.",
            units::length(MIN_CELL_WIDTH)
        )));
    }
    let (gap0, indent0) = (shared(&props, |p| p.gap), shared(&props, |p| p.indent));
    let gap = len("gap", gap0)?.filter(|g| Some(*g) != gap0);
    let indent = len("indent", indent0)?.filter(|i| Some(*i) != indent0);
    // Padding changes only on the sides that were edited.
    let shown = selected_padding(&props, &ts);
    let mut pad = [None; 4];
    for (i, id) in ["pad_left", "pad_top", "pad_right", "pad_bottom"]
        .into_iter()
        .enumerate()
    {
        pad[i] = len(id, shown[i])?
            .filter(|v| Some(*v) != shown[i])
            .map(|v| v.max(0));
    }
    let (before0, after0) = table_spacing(view, &ts);
    let before = len("space_before", Some(before0))?
        .filter(|v| *v != before0)
        .map(|v| v.max(0));
    let after = len("space_after", Some(after0))?
        .filter(|v| *v != after0)
        .map(|v| v.max(0));
    // A bad or out-of-range height leaves the table as it was. Height and
    // alignment change only if they differ from what was shown.
    let by_text = d.field_text("height_by");
    let by = units::parse(&by_text, "pt").map(|t| t.abs()).ok_or(None)?;
    let height = match d.selected("height") {
        1 if by > 0 => RowHeight::AtLeast(by),
        2 if by > 0 => RowHeight::Exactly(by),
        _ => RowHeight::Auto,
    };
    let height = ((d.selected("height"), by_text) != height_shown(&props)).then_some(height);
    let align_at = d.selected("align").min(2);
    let align = (align_at != align_index(props[0].align))
        .then(|| [Align::Left, Align::Center, Align::Right][align_at]);
    // Text alignment changes only if it was changed here, so cells that
    // differ keep their own when other settings are applied.
    let (v0, h0) = cell_alignment(view, &ts);
    let (v1, h1) = (d.selected("valign").min(2), d.selected("halign").min(3));
    let valign = (v1 != v0).then(|| [VAlign::Top, VAlign::Center, VAlign::Bottom][v1]);
    let halign = (h1 != h0).then(|| [Align::Left, Align::Center, Align::Right, Align::Justify][h1]);
    let mode = d.selected("applyto");
    let rows = if mode == 1 || mode == 2 {
        table::table_rows(&view.doc.main.paras, ts.rows[0].first)
    } else {
        ts.rows.clone()
    };
    let plan = CellsPlan {
        ts,
        mode,
        rows,
        width,
        gap,
        indent,
        pad,
        before,
        after,
        height,
        align,
        valign,
        halign,
    };
    // Every cell reached must keep room for its text.
    if plan.width.is_some() || plan.gap.is_some() || plan.pad[0].is_some() || plan.pad[2].is_some()
    {
        let tw = view.doc.column_width_at(plan.rows[0].first);
        for row in &plan.rows {
            let mut p = table::row_props(&view.doc.main.paras, row, tw);
            plan.change_row(&mut p);
            if let Some(k) = plan.cols(p.cells.len()).find(|&k| !p.padding_fits(k)) {
                let w = p.cells[k].width;
                return Err(Some(format!(
                    "The cell padding leaves too little room for text. In a cell {} wide, \
                     the left and right padding together can be up to {}.",
                    units::length(w),
                    units::length((w - MIN_CELL_TEXT).max(0))
                )));
            }
        }
    }
    Ok(Some(plan))
}

/// OK or Apply in Table Cells. Err(None) if a field is bad or the person
/// declined the page-width warning; Err(Some) with what to tell them when
/// Quill cannot do what the fields ask (see `read_cells`). After a change
/// the dialog takes what it shows as its new starting point, so a field
/// already applied is not applied again when only Apply To changes.
pub fn table_cells_apply(d: &mut Dialog, view: &mut DocView) -> Result<(), Option<String>> {
    let Some(plan) = read_cells(d, view)? else {
        return Ok(());
    };
    let tw = view.doc.column_width_at(plan.rows[0].first);
    if plan.width.is_some() {
        let paras = &view.doc.main.paras;
        let after: Vec<(usize, Twips)> = plan
            .rows
            .iter()
            .map(|row| {
                let mut p = table::row_props(paras, row, tw);
                plan.change_row(&mut p);
                (row.end, p.width())
            })
            .collect();
        let first = plan.rows[0].first;
        let after = widest_after(view, first, &after);
        if !confirm_wider(view, first, widest_row(view, first), after, "Apply") {
            return Err(None);
        }
    }
    view.doc.begin("Format Cells", view.sel);
    for row in &plan.rows {
        let paras = &view.doc.main.paras;
        let mut p = table::row_props(paras, row, tw);
        plan.change_row(&mut p);
        if let Some(h) = plan.halign {
            for k in plan.cols(p.cells.len()) {
                if let Some(&(a, b)) = row.cells.get(k) {
                    view.doc.format_paras(MAIN, a, b, |pap| pap.align = h);
                }
            }
        }
        view.doc.set_row(MAIN, row.end, p);
    }
    // Room above and below the table sits on its first and last rows.
    if plan.before.is_some() || plan.after.is_some() {
        let paras = &view.doc.main.paras;
        let table_rows = table::table_rows(paras, plan.ts.rows[0].first);
        let (first, last) = (table_rows.first().cloned(), table_rows.last().cloned());
        for (row, above, side) in [(first, true, plan.before), (last, false, plan.after)] {
            let (Some(row), Some(v)) = (row, side) else {
                continue;
            };
            let paras = &view.doc.main.paras;
            let mut p = table::row_props(paras, &row, tw);
            if above {
                p.spacing.before = v;
            } else {
                p.spacing.after = v;
            }
            view.doc.set_row(MAIN, row.end, p);
        }
    }
    let sel = view.sel;
    view.doc.commit(sel);
    d.mark_shown();
    Ok(())
}

// ----- Table Layout -----

pub fn table_layout(view: &DocView) -> Option<Dialog> {
    let ts = table_selection(view)?;
    let mut d = Dialog::new("Table Layout", 241.0, 130.0);
    d.radio("row", "Row", 16.0, 8.0, 1, false);
    d.radio("column", "Column", 16.0, 26.0, 1, false);
    d.radio("selection", "Selection", 16.0, 43.0, 1, true);
    d.group("Shift Cells", 14.0, 62.0, 111.0, 57.0);
    d.radio("horiz", "Horizontally", 21.0, 80.0, 2, true);
    d.radio("vert", "Vertically", 21.0, 98.0, 2, false);
    d.button("insert", "Insert", 141.0, 10.0, 84.0, false);
    d.button("delete", "Delete", 141.0, 33.0, 84.0, false);
    d.button("merge", "Merge Cells", 141.0, 56.0, 84.0, false);
    d.button("split", "Split Cell", 141.0, 79.0, 84.0, false);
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
        "delete" => "Delete Cells",
        "split" => "Split Cell",
        _ => "Merge Cells",
    };
    view.doc.begin(label, view.sel);
    let first_para = ts.rows[0].first;
    let paras = &view.doc.main.paras;
    let all_rows = table::table_rows(paras, first_para);
    let n = ts.to - ts.from + 1;
    if id == "delete" && view.doc.props.track_changes {
        // Track Changes keeps what is deleted, so Reject All can bring it
        // back: the text of the rows, columns or cells is marked deleted
        // and the table is left as it is.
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
        return;
    }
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
            // A cell merged down is split back into its rows' cells, not
            // into two side by side.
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
                for row in ts.rows.iter().rev() {
                    let paras = &view.doc.main.paras;
                    let p = table::row_props(paras, row, tw);
                    view.doc.split_cells(MAIN, row, &p, ts.from, ts.to);
                }
            } else {
                for (r, k) in merged {
                    view.doc.unmerge_down(MAIN, &all, r, k, tw);
                }
            }
        }
        ("merge", _) => {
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
        (_, w) => {
            // Columns run through every row; cells just the selected ones.
            let rows = if w == "column" {
                all_rows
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
                (row.end, p.width() + n as Twips * p.cells[beside].width)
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
    fn insert_table_refuses_a_new_table_with_too_many_columns() {
        let mut v = DocView::new(Document::new(), "T".into());
        let (mut d, st) = insert_table(&v);
        d.set_field("cols", "32");
        assert!(insert_values(&st, &d).is_err());
        assert!(!insert_apply(&st, &d, &mut v));
        assert!(table::row_at(&v.doc.main.paras, 0).is_none());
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
    fn table_cells_sets_widths_and_row_settings() {
        let mut v = view_with_table();
        let mut d = table_cells(&v).unwrap();
        assert_eq!(d.field_text("width"), "1.39 in");
        d.set_field("width", "2 in");
        d.set_selected("align", 1);
        d.set_selected("height", 2);
        d.set_field("height_by", "30 pt");
        assert!(table_cells_apply(&mut d, &mut v).is_ok());
        let paras = &v.doc.main.paras;
        let row = table::row_at(paras, 0).unwrap();
        let p = table::row_props(paras, &row, 8640);
        assert_eq!(p.cells[0].width, 2880);
        assert_eq!(p.cells[1].width, 2000);
        assert_eq!(p.align, Align::Center);
        assert_eq!(p.height, RowHeight::Exactly(600));
        // Each Cell In Table reaches the second row too, once a width is
        // typed in again: after Apply, what the dialog shows is what it
        // starts from.
        d.set_selected("applyto", 1);
        d.set_field("width", "2.0 in");
        assert!(table_cells_apply(&mut d, &mut v).is_ok());
        let paras = &v.doc.main.paras;
        let r2 = table::row_at(paras, row.end + 1).unwrap();
        let p2 = table::row_props(paras, &r2, 8640);
        assert!(p2.cells.iter().all(|c| c.width == 2880));
    }

    #[test]
    fn table_cells_changes_widths_only_when_the_width_was_typed() {
        let mut v = view_with_table();
        let rows = table::table_rows(&v.doc.main.paras, 0);
        let widths = |v: &DocView| -> Vec<Vec<Twips>> {
            let paras = &v.doc.main.paras;
            table::table_rows(paras, 0)
                .iter()
                .map(|r| {
                    let p = table::row_props(paras, r, 8640);
                    p.cells.iter().map(|c| c.width).collect()
                })
                .collect()
        };
        // Unequal widths: the first cell narrower than the rest.
        for row in &rows {
            let mut p = table::row_props(&v.doc.main.paras, row, 8640);
            p.cells[0].width = 1500;
            v.doc.set_row(MAIN, row.end, p);
        }
        let before = widths(&v);
        assert_ne!(before[0][0], before[0][1]);
        for (scope, name) in APPLY_TO.iter().enumerate() {
            // Only Apply To and the padding change; OK and then Apply.
            for _ in 0..2 {
                let mut d = table_cells(&v).unwrap();
                d.set_selected("applyto", scope);
                d.set_field("pad_left", "0.1 in");
                assert!(table_cells_apply(&mut d, &mut v).is_ok());
                assert_eq!(widths(&v), before, "Apply To {name}");
            }
        }
        // A width typed and applied to the cell is not applied again when
        // only Apply To changes afterwards, by OK or by Apply.
        let mut d = table_cells(&v).unwrap();
        d.set_field("width", "2 in");
        assert!(table_cells_apply(&mut d, &mut v).is_ok());
        let applied = widths(&v);
        assert_eq!((applied[0][0], applied[0][1]), (2880, before[0][1]));
        d.set_selected("applyto", 1);
        assert!(table_cells_apply(&mut d, &mut v).is_ok());
        assert_eq!(widths(&v), applied);
        // The second press changed nothing, so one Undo takes the width
        // back off.
        v.doc.undo();
        assert_eq!(widths(&v), before);
    }

    #[test]
    fn cell_text_is_never_narrower_than_its_least_room_and_table_cells_says_why() {
        use quill_core::props::{CellPad, MIN_CELL_TEXT};
        let mut v = view_with_table();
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
        assert_eq!((pad.left, pad.right), (82, 246));
        assert!(!p.padding_fits(0));
        assert_eq!(p.padding_wanted(0).right, 3000);
        // In a cell narrower than that, no padding and no less than nothing.
        p.cells[0].width = 50;
        assert_eq!(p.padding(0).across(), 0);

        // Table Cells refuses a column under 0.17 in, and says so.
        let mut d = table_cells(&v).unwrap();
        let before = v.doc.main.paras.clone();
        d.set_field("width", "0.1 in");
        let why = read_cells(&d, &v).err().flatten().unwrap();
        assert!(why.contains("no narrower than 0.17 in"), "{why}");
        assert!(!table_cells_apply(&mut d, &mut v).is_ok());
        assert_eq!(v.doc.main.paras, before);
        d.set_field("width", "0.17 in");
        assert!(read_cells(&d, &v).err().flatten().is_none());
        // And padding that leaves the text less than its least room.
        d.set_field("pad_left", "0.1 in");
        d.set_field("pad_right", "0.1 in");
        let why = read_cells(&d, &v).err().flatten().unwrap();
        assert!(why.contains("can be up to"), "{why}");
        assert!(!table_cells_apply(&mut d, &mut v).is_ok());
        assert_eq!(v.doc.main.paras, before);
        d.set_field("pad_right", "0 in");
        assert!(table_cells_apply(&mut d, &mut v).is_ok());
        let p = table::row_props(&v.doc.main.paras, &row, 8640);
        assert_eq!(p.cells[0].width, 245);
        assert!(p.padding_fits(0));
    }

    #[test]
    fn table_cells_sets_padding_and_space_around_the_table() {
        let mut v = view_with_table();
        let mut d = table_cells(&v).unwrap();
        // The table's own padding: half the gap a side, none above or below.
        assert_eq!(d.field_text("pad_top"), "0 in");
        assert_eq!(d.field_text("space_before"), "0 in");
        // Untouched fields change nothing.
        let before = v.doc.main.paras.clone();
        assert!(table_cells_apply(&mut d, &mut v).is_ok());
        assert_eq!(v.doc.main.paras, before);
        // Padding for the selected cell only, and room around the table.
        d.set_field("pad_top", "0.1 in");
        d.set_field("pad_left", "0.2 in");
        d.set_field("space_before", "0.25 in");
        d.set_field("space_after", "0.5 in");
        assert!(table_cells_apply(&mut d, &mut v).is_ok());
        let paras = &v.doc.main.paras;
        let row = table::row_at(paras, 0).unwrap();
        let p = table::row_props(paras, &row, 8640);
        let pad = p.padding(0);
        assert_eq!((pad.top, pad.left), (144, 288));
        assert_eq!(pad.bottom, 0);
        // The other cell follows the table.
        assert_eq!(p.padding(1).top, 0);
        assert_eq!(p.spacing.before, 360);
        let rows = table::table_rows(paras, 0);
        let last = table::row_props(paras, rows.last().unwrap(), 8640);
        assert_eq!(last.spacing.after, 720);
        // The whole table takes top padding as its own.
        let mut d = table_cells(&v).unwrap();
        d.set_selected("applyto", 1);
        d.set_field("pad_top", "0.05 in");
        assert!(table_cells_apply(&mut d, &mut v).is_ok());
        let paras = &v.doc.main.paras;
        let p = table::row_props(paras, &table::row_at(paras, 0).unwrap(), 8640);
        assert_eq!(p.spacing.pad_top, 72);
        assert!(p.cells.iter().all(|c| c.pad.top.is_none()));
    }

    #[test]
    fn table_cells_leaves_room_for_its_buttons() {
        let v = view_with_table();
        let d = table_cells(&v).unwrap();
        let actions = ["cancel", "apply", "ok"];
        let top = d
            .items
            .iter()
            .filter(|i| actions.contains(&i.id))
            .map(|i| i.rect.y)
            .fold(f32::MAX, f32::min);
        for item in d.items.iter().filter(|i| !actions.contains(&i.id)) {
            assert!(
                item.rect.bottom() + 8.0 <= top,
                "{} reaches the action buttons",
                item.id
            );
        }
    }

    #[test]
    fn table_cells_keeps_row_settings_the_rows_do_not_share() {
        let mut v = view_with_table();
        let rows = table::table_rows(&v.doc.main.paras, 0);
        for (row, (height, gap, indent, align)) in rows.iter().zip([
            (RowHeight::Auto, 100, 0, Align::Left),
            (RowHeight::Exactly(400), 300, 200, Align::Right),
        ]) {
            let mut p = table::row_props(&v.doc.main.paras, row, 8640);
            (p.height, p.gap, p.indent, p.align) = (height, gap, indent, align);
            v.doc.set_row(MAIN, row.end, p);
        }
        let rows = table::table_rows(&v.doc.main.paras, 0);
        let a = rows[0].cells[0].0;
        let b = rows[1].cells[2].0;
        v.set_selection(Selection::new(Position::new(a, 0), Position::new(b, 0)));
        let before: Vec<RowProps> = rows
            .iter()
            .map(|r| table::row_props(&v.doc.main.paras, r, 8640))
            .collect();
        let mut d = table_cells(&v).unwrap();
        assert_eq!(d.field_text("gap"), "");
        assert_eq!(d.field_text("indent"), "");
        assert_eq!(d.field_text("height_by"), "");
        d.set_field("pad_left", "0.2 in");
        assert!(table_cells_apply(&mut d, &mut v).is_ok());
        let paras = &v.doc.main.paras;
        for (row, old) in table::table_rows(paras, 0).iter().zip(&before) {
            let p = table::row_props(paras, row, 8640);
            assert_eq!(
                (p.height, p.gap, p.indent, p.align),
                (old.height, old.gap, old.indent, old.align)
            );
            assert!(p.cells.iter().all(|c| c.pad.left == Some(288)));
        }
        // An edited field still reaches every row.
        let mut d = table_cells(&v).unwrap();
        d.set_field("gap", "0.25 in");
        assert!(table_cells_apply(&mut d, &mut v).is_ok());
        let paras = &v.doc.main.paras;
        let rows = table::table_rows(paras, 0);
        assert!(
            rows.iter()
                .all(|r| table::row_props(paras, r, 8640).gap == 360)
        );
        assert_eq!(table::row_props(paras, &rows[1], 8640).indent, 200);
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
