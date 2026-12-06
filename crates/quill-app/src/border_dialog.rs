//! Format > Borders and Shading: the sides to draw, a line style and color, presets,
//! distance from text and a background color, for a paragraph, cells or a whole table.

use crate::dialog::{Dialog, units};
use crate::docview::DocView;
use quill_core::props::{BorderLine, BorderStyle, Borders, Rgb};
use quill_core::table;
use std::collections::BTreeSet;

/// Lines selected in the dialog, as bits of `BorderState::sel`.
const TOP: u8 = 1;
const BOTTOM: u8 = 2;
const LEFT: u8 = 4;
const RIGHT: u8 = 8;
const BETWEEN: u8 = 16;
const DOWN: u8 = 32;
const UP: u8 = 64;
const BOX: u8 = TOP | BOTTOM | LEFT | RIGHT;
const EDGES: [u8; 5] = [TOP, BOTTOM, LEFT, RIGHT, BETWEEN];
const LINES_IDS: [(&str, u8); 7] = [
    ("top", TOP),
    ("bottom", BOTTOM),
    ("left", LEFT),
    ("right", RIGHT),
    ("between", BETWEEN),
    ("diagonal_down", DOWN),
    ("diagonal_up", UP),
];

/// The line list, top to bottom.
const LINES: [(&str, BorderStyle); 6] = [
    ("None", BorderStyle::None),
    ("Dotted", BorderStyle::Dotted),
    ("Hairline", BorderStyle::Hairline),
    ("Single", BorderStyle::Single),
    ("Thick", BorderStyle::Thick),
    ("Double", BorderStyle::Double),
];
#[derive(Clone, Debug)]
pub struct BorderState {
    /// What the paragraph had, to tell whether anything changed.
    base: (Borders, Option<Rgb>),
    pub borders: Borders,
    pub shading_color: Option<Rgb>,
    diagonals: [BorderLine; 2],
    diagonal_edits: u8,
    target: usize,
    /// Lines selected for styling or removal.
    pub sel: u8,
    /// The line style chosen in the list.
    pub line: BorderStyle,
    /// The line color chosen.
    pub color: Rgb,
}

fn side(b: &mut Borders, bit: u8) -> &mut BorderLine {
    match bit {
        TOP => &mut b.top,
        BOTTOM => &mut b.bottom,
        LEFT => &mut b.left,
        RIGHT => &mut b.right,
        _ => &mut b.between,
    }
}

impl BorderState {
    fn line_at(&mut self, bit: u8) -> &mut BorderLine {
        match bit {
            DOWN => &mut self.diagonals[0],
            UP => &mut self.diagonals[1],
            _ => side(&mut self.borders, bit),
        }
    }

    fn drawn(&self, bit: u8) -> bool {
        let line = match bit {
            DOWN => self.diagonals[0],
            UP => self.diagonals[1],
            TOP => self.borders.top,
            BOTTOM => self.borders.bottom,
            LEFT => self.borders.left,
            RIGHT => self.borders.right,
            _ => self.borders.between,
        };
        !line.is_none()
    }

    /// Whether the dialog offers line `bit` for the current target.
    fn offered(&self, bit: u8) -> bool {
        match bit {
            BETWEEN => self.target == 0,
            DOWN | UP => self.target == 1,
            _ => true,
        }
    }

    /// Give the lines a new style or color: the line last turned on or off,
    /// or every line shown when none has been.
    fn style_lines(&mut self, style: Option<BorderStyle>) {
        let sel = if self.sel != 0 {
            self.sel
        } else {
            LINES_IDS
                .iter()
                .filter(|&&(_, bit)| self.offered(bit) && self.drawn(bit))
                .fold(0, |all, &(_, bit)| all | bit)
        };
        for (_, bit) in LINES_IDS {
            if sel & bit == 0 {
                continue;
            }
            let color = self.color;
            let line = self.line_at(bit);
            if let Some(style) = style {
                line.style = style;
            }
            if line.is_none() {
                *line = BorderLine::default();
            } else {
                line.color = color;
            }
            self.diagonal_edits |= bit & (DOWN | UP);
        }
    }
}

/// Show the line color and the background in their boxes, with the HTML
/// code beside the line color.
fn show_colors(st: &BorderState, d: &mut Dialog) {
    d.set_swatch("line_color", st.color.0);
    d.set_label("line_color_hex", &crate::palette::hex(st.color));
    d.set_swatch("shading_color", st.shading_color.map_or(0xFFFFFF, |c| c.0));
}

/// The color the palette starts on for color box `anchor`.
pub fn color_start(st: &BorderState, anchor: &str) -> Option<Rgb> {
    match anchor {
        "line_color" => Some(st.color),
        _ => st.shading_color,
    }
}

/// Color box `anchor` was given `color` (None puts the background away).
/// A new line color goes to the sides picked. The background is a plain
/// color: it replaces any gray percentage the paragraph had.
pub fn set_color(st: &mut BorderState, d: &mut Dialog, anchor: &str, color: Option<Rgb>) {
    if anchor == "line_color" {
        st.color = color.unwrap_or(Rgb::BLACK);
        st.style_lines(None);
    } else {
        st.shading_color = color;
    }
    show_colors(st, d);
    refresh_lines(st, d);
}

/// Refresh controls after choosing a different target for the formatting.
fn sync_controls(st: &BorderState, d: &mut Dialog) {
    show_colors(st, d);
    let space = [
        st.borders.top,
        st.borders.left,
        st.borders.bottom,
        st.borders.right,
    ]
    .iter()
    .map(|l| l.space)
    .max()
    .unwrap_or(0);
    d.set_field("space", &units::points(space));
    d.set_selected(
        "lines",
        LINES
            .iter()
            .position(|(_, style)| *style == st.line)
            .unwrap_or(3),
    );
    refresh_lines(st, d);
}

/// Apply To: Paragraph (0), Cells (1) or Table (2) was chosen. What the
/// person already changed in the dialog goes with them to the new target;
/// otherwise the new target shows its own borders and shading.
pub fn target_changed(st: &mut BorderState, d: &mut Dialog, view: &DocView) {
    let target = d.selected("applyto");
    let mut loaded = load_target(st.clone(), view, target);
    apply_border_changes(&mut loaded.borders, st.borders, st.base.0);
    if st.shading_color != st.base.1 {
        loaded.shading_color = st.shading_color;
    }
    if st.diagonal_edits != 0 {
        for (i, bit) in [DOWN, UP].into_iter().enumerate() {
            if st.diagonal_edits & bit != 0 {
                loaded.diagonals[i] = st.diagonals[i];
            }
        }
        loaded.diagonal_edits = st.diagonal_edits;
    }
    if (st.borders, st.shading_color) != st.base || st.diagonal_edits != 0 {
        loaded.color = st.color;
        loaded.line = st.line;
        loaded.sel = st.sel & if target == 1 { u8::MAX } else { BOX | BETWEEN };
    }
    *st = loaded;
    sync_controls(st, d);
}

/// The dialog opened on Apply To `target` (1 cells, 2 table) when in a table.
pub fn border_at(view: &DocView, target: usize) -> (Dialog, BorderState) {
    let (mut d, st) = border(view);
    if crate::table_dialogs::table_selection(view).is_none() {
        return (d, st);
    }
    d.set_selected("applyto", target);
    let st = for_cells(st, view, &mut d);
    (d, st)
}

pub fn border(view: &DocView) -> (Dialog, BorderState) {
    let p = view.current_pap();
    let b = p.borders;
    let line = [b.top, b.bottom, b.left, b.right, b.between]
        .into_iter()
        .find(|line| !line.is_none())
        .map_or(BorderStyle::Single, |line| line.style);
    let space = [b.top, b.left, b.bottom, b.right]
        .iter()
        .map(|l| l.space)
        .max()
        .unwrap_or(0);
    // In a table the cell's own lines say which color to start from.
    let cell = crate::table_dialogs::table_selection(view).map(|ts| {
        let paras = &view.doc.main.paras;
        let row = quill_core::table::row_props(paras, &ts.rows[0], view.doc.props.text_width());
        row.cells[ts.from.min(row.cells.len() - 1)].borders
    });
    let color = [cell, Some(b)]
        .into_iter()
        .flatten()
        .flat_map(|b| [b.top, b.bottom, b.left, b.right, b.between])
        .find(|l| !l.is_none())
        .map_or(Rgb::BLACK, |l| l.color);
    let mut d = Dialog::new("Borders and Shading", 386.0, 244.0);
    d.group("Lines", 12.0, 6.0, 179.0, 100.0);
    for (id, text, x, y) in [
        ("top", "Top", 21.0, 26.0),
        ("bottom", "Bottom", 21.0, 50.0),
        ("left", "Left", 21.0, 74.0),
        ("right", "Right", 105.0, 26.0),
        ("between", "Between", 105.0, 50.0),
        ("diagonal_down", "Down-right", 105.0, 50.0),
        ("diagonal_up", "Down-left", 105.0, 74.0),
    ] {
        d.check(id, text, x, y, false);
    }
    d.group("Presets", 12.0, 112.0, 179.0, 53.0);
    d.radio("p_none", "None", 19.0, 133.0, 2, b.is_none());
    d.radio("p_box", "Box", 74.0, 133.0, 2, !b.is_none() && !b.shadow);
    d.radio("p_shadow", "Shadow", 119.0, 133.0, 2, b.shadow);
    d.text_as("applyto_label", "Apply To", 12.0, 178.0);
    d.popup(
        "applyto",
        &["Paragraph", "Cells", "Table"],
        0,
        12.0,
        196.0,
        179.0,
    );
    d.group("Line", 204.0, 6.0, 170.0, 138.0);
    let line_names: Vec<&str> = LINES.iter().map(|(name, _)| *name).collect();
    let line_at = LINES
        .iter()
        .position(|(_, style)| *style == line)
        .unwrap_or(3);
    d.popup("lines", &line_names, line_at, 214.0, 25.0, 147.0);
    d.text("Color", 214.0, 59.0);
    d.swatch_button("line_color", 214.0, 76.0, 44.0, 22.0, color.0);
    d.text_as("line_color_hex", &crate::palette::hex(color), 264.0, 79.0);
    d.text("From Text", 214.0, 113.0);
    d.field("space", &units::points(space), 290.0, 110.0, 71.0);
    d.text("Background", 204.0, 155.0);
    d.swatch_button(
        "shading_color",
        204.0,
        173.0,
        40.0,
        22.0,
        p.shading_color.map_or(0xFFFFFF, |c| c.0),
    );
    d.button("shading_clear", "No Color", 254.0, 173.0, 76.0, false);
    // Apply To: Cells and Table only mean something in a table.
    if crate::table_dialogs::table_selection(view).is_none() {
        d.disable("applyto_label");
        d.disable("applyto");
    }
    d.action_buttons(&[("cancel", "Cancel", 68.0, false), ("ok", "OK", 68.0, true)]);
    d.focus("space");
    let st = BorderState {
        base: (b, p.shading_color),
        borders: b,
        shading_color: p.shading_color,
        diagonals: [BorderLine::default(); 2],
        diagonal_edits: 0,
        target: 0,
        sel: 0,
        line,
        color,
    };
    refresh_lines(&st, &mut d);
    (d, st)
}

/// The cells `target` (1 cells, 2 table) puts borders on: the selected
/// cells, or every cell of the table the insertion point is in.
fn target_cells(view: &DocView, target: usize) -> Option<crate::table_dialogs::TableSel> {
    let mut ts = crate::table_dialogs::table_selection(view)?;
    if target == 2 {
        let paras = &view.doc.main.paras;
        // A selected table ends at the start of the paragraph after it, so
        // the table is found from where the selection starts.
        ts.rows = quill_core::table::table_rows(paras, view.sel.start().para);
        ts.from = 0;
        ts.to = usize::MAX;
    }
    (!ts.rows.is_empty()).then_some(ts)
}

/// The borders and shading `target` has now, as the dialog's starting point.
fn load_target(mut st: BorderState, view: &DocView, target: usize) -> BorderState {
    if target == 0 {
        return border(view).1;
    }
    if let Some(ts) = target_cells(view, target) {
        let paras = &view.doc.main.paras;
        let p = quill_core::table::row_props(paras, &ts.rows[0], view.doc.props.text_width());
        let cell = &p.cells[ts.from.min(p.cells.len() - 1)];
        st.borders = cell.borders;
        st.shading_color = cell.shading_color;
        st.base = (cell.borders, cell.shading_color);
        let rows = table::rows_around(paras, &ts.rows[0]);
        let first = rows.iter().position(|row| row.end == ts.rows[0].end);
        let col = ts.from.min(p.cells.len() - 1);
        st.diagonals = first
            .and_then(|r| table::merge_top(paras, &rows, r, col, view.doc.props.text_width()))
            .map_or([cell.diagonal_down, cell.diagonal_up], |(r, k)| {
                let row = table::row_props(paras, &rows[r], view.doc.props.text_width());
                [row.cells[k].diagonal_down, row.cells[k].diagonal_up]
            });
        st.diagonal_edits = 0;
        st.target = target;
        st.sel = 0;
        for (_, bit) in LINES_IDS {
            let line = *st.line_at(bit);
            if !line.is_none() && (bit < DOWN || target == 1) {
                st.line = line.style;
                st.color = line.color;
                break;
            }
        }
    }
    st
}

/// Start from the borders and shading of the target chosen in Apply To.
pub fn for_cells(st: BorderState, view: &DocView, d: &mut Dialog) -> BorderState {
    let st = load_target(st, view, d.selected("applyto"));
    sync_controls(&st, d);
    st
}

fn apply_border_changes(to: &mut Borders, mut next: Borders, mut base: Borders) {
    for bit in EDGES {
        let line = *side(&mut next, bit);
        if line != *side(&mut base, bit) {
            *side(to, bit) = line;
        }
    }
    if next.shadow != base.shadow {
        to.shadow = next.shadow;
    }
}

/// Put borders and shading on the selected cells.
fn apply_to_cells(b: Borders, st: &BorderState, view: &mut DocView) {
    let Some(ts) = target_cells(view, st.target) else {
        return;
    };
    let tw = view.doc.props.text_width();
    view.doc.begin("Borders and Shading", view.sel);
    for row in &ts.rows {
        let mut p = quill_core::table::row_props(&view.doc.main.paras, row, tw);
        let n = p.cells.len();
        for cell in &mut p.cells[ts.from.min(n - 1)..=ts.to.min(n - 1)] {
            apply_border_changes(&mut cell.borders, b, st.base.0);
            if st.shading_color != st.base.1 {
                cell.shading_color = st.shading_color;
            }
        }
        view.doc.set_row(quill_core::StoryId::Main, row.end, p);
    }
    if st.target == 1 && st.diagonal_edits != 0 {
        apply_diagonals(view, &ts, st);
    }
    if b != st.base.0 {
        match_neighbors(view, &ts, &b, &st.base.0);
    }
    let sel = view.sel;
    view.doc.commit(sel);
}

/// A vertical merge draws its diagonals from the top cell. Clear the
/// edited directions on continuation cells so removed lines cannot reappear.
fn apply_diagonals(
    view: &mut DocView,
    selection: &crate::table_dialogs::TableSel,
    st: &BorderState,
) {
    let tw = view.doc.props.text_width();
    let paras = &view.doc.main.paras;
    let rows = table::rows_around(paras, &selection.rows[0]);
    let mut cells = BTreeSet::new();
    for row in &selection.rows {
        let Some(r) = rows.iter().position(|candidate| candidate.end == row.end) else {
            continue;
        };
        let n = row.cells.len();
        for k in selection.from.min(n - 1)..=selection.to.min(n - 1) {
            cells.insert(table::merge_top(paras, &rows, r, k, tw).unwrap_or((r, k)));
        }
    }
    for (r, k) in cells {
        let mut previous = Some(k);
        for (i, row) in rows.iter().enumerate().skip(r) {
            let Some(k) = previous else { break };
            let paras = &view.doc.main.paras;
            previous = table::merged_below(paras, &rows, i, k, tw);
            let mut props = table::row_props(paras, row, tw);
            let cell = &mut props.cells[k];
            let line = |direction| {
                if i == r {
                    st.diagonals[direction]
                } else {
                    BorderLine::default()
                }
            };
            if st.diagonal_edits & DOWN != 0 {
                cell.diagonal_down = line(0);
            }
            if st.diagonal_edits & UP != 0 {
                cell.diagonal_up = line(1);
            }
            view.doc.set_row(quill_core::StoryId::Main, row.end, props);
        }
    }
}

/// Two cells that touch both draw their own line on the shared edge, and the
/// one drawn last wins. So a side that changed is also set on the cell
/// across it, outside the cells being changed, to keep the edge one color.
fn match_neighbors(
    view: &mut DocView,
    ts: &crate::table_dialogs::TableSel,
    b: &Borders,
    base: &Borders,
) {
    use quill_core::StoryId;
    let tw = view.doc.props.text_width();
    let all = quill_core::table::table_rows(&view.doc.main.paras, ts.rows[0].first);
    let same = |x: BorderLine, y: BorderLine| (x.style, x.color) == (y.style, y.color);
    let copy = |to: &mut BorderLine, from: BorderLine| {
        to.style = from.style;
        to.color = from.color;
    };
    // Where each cell of a row starts and ends across the table.
    let spans = |p: &quill_core::props::RowProps| -> Vec<(i32, i32)> {
        let mut x = 0;
        p.cells
            .iter()
            .map(|c| {
                let span = (x, x + c.width);
                x = span.1;
                span
            })
            .collect()
    };
    let first = all.iter().position(|r| r.first == ts.rows[0].first);
    let last = all
        .iter()
        .position(|r| r.first == ts.rows[ts.rows.len() - 1].first);
    let (Some(first), Some(last)) = (first, last) else {
        return;
    };
    // Left and right of each row's block.
    for row in &ts.rows {
        let mut p = quill_core::table::row_props(&view.doc.main.paras, row, tw);
        let n = p.cells.len();
        let (from, to) = (ts.from.min(n - 1), ts.to.min(n - 1));
        let mut edited = false;
        if from > 0 && !same(b.left, base.left) {
            copy(&mut p.cells[from - 1].borders.right, b.left);
            edited = true;
        }
        if to + 1 < n && !same(b.right, base.right) {
            copy(&mut p.cells[to + 1].borders.left, b.right);
            edited = true;
        }
        if edited {
            view.doc.set_row(StoryId::Main, row.end, p);
        }
    }
    // Top of the first row and bottom of the last: the cells across them
    // that share any of the block's width.
    let own = quill_core::table::row_props(&view.doc.main.paras, &all[first], tw);
    let n = own.cells.len();
    let spans_own = spans(&own);
    let (x0, x1) = (
        spans_own[ts.from.min(n - 1)].0,
        spans_own[ts.to.min(n - 1)].1,
    );
    for (edge, row, line) in [
        (0, first.checked_sub(1), b.top),
        (1, Some(last + 1).filter(|&r| r < all.len()), b.bottom),
    ] {
        let unchanged = if edge == 0 {
            same(b.top, base.top)
        } else {
            same(b.bottom, base.bottom)
        };
        let Some(r) = row.filter(|_| !unchanged) else {
            continue;
        };
        let mut p = quill_core::table::row_props(&view.doc.main.paras, &all[r], tw);
        for (k, (a, z)) in spans(&p).into_iter().enumerate() {
            if a < x1 && z > x0 {
                let side = if edge == 0 {
                    &mut p.cells[k].borders.bottom
                } else {
                    &mut p.cells[k].borders.top
                };
                copy(side, line);
            }
        }
        view.doc.set_row(StoryId::Main, all[r].end, p);
    }
}

/// Keep the line controls and preview in step.
pub fn changed(st: &mut BorderState, d: &mut Dialog, id: &str) {
    match id {
        "lines" => {
            st.line = LINES[d.selected("lines").min(LINES.len() - 1)].1;
            st.style_lines(Some(st.line));
        }
        "p_none" => set_preset(st, false, false),
        "p_box" => set_preset(st, true, false),
        "p_shadow" => set_preset(st, true, true),
        _ => {}
    }
    refresh_lines(st, d);
}

/// Whether `id` is one of the line checkboxes.
pub fn is_line(id: &str) -> bool {
    LINES_IDS.iter().any(|&(name, _)| name == id)
}

/// A line's checkbox was clicked: turn that line on in the chosen style
/// and color, or take it away.
pub fn line_toggled(st: &mut BorderState, d: &mut Dialog, id: &str) {
    let Some(&(_, bit)) = LINES_IDS.iter().find(|&&(name, _)| name == id) else {
        return;
    };
    if d.is_on(id) {
        select_line(st, d, bit);
    } else {
        st.sel = bit;
        st.style_lines(Some(BorderStyle::None));
        refresh_lines(st, d);
    }
}

fn select_line(st: &mut BorderState, d: &mut Dialog, bit: u8) {
    st.sel = bit;
    let line = *st.line_at(bit);
    if line.is_none() {
        let style = if st.line == BorderStyle::None {
            BorderStyle::Single
        } else {
            st.line
        };
        st.line = style;
        st.style_lines(Some(style));
    } else {
        st.line = line.style;
        st.color = line.color;
    }
    show_colors(st, d);
    d.set_selected(
        "lines",
        LINES
            .iter()
            .position(|(_, style)| *style == st.line)
            .unwrap_or(3),
    );
    refresh_lines(st, d);
}

fn set_preset(st: &mut BorderState, boxed: bool, shadow: bool) {
    st.borders = Borders::default();
    if boxed {
        if st.line == BorderStyle::None {
            st.line = BorderStyle::Single;
        }
        st.sel = BOX;
        st.style_lines(Some(st.line));
    } else if st.target == 1 {
        st.sel = DOWN | UP;
        st.style_lines(Some(BorderStyle::None));
        st.sel = 0;
    } else {
        st.sel = 0;
    }
    st.borders.shadow = shadow;
}

fn refresh_lines(st: &BorderState, d: &mut Dialog) {
    let boxed = [
        st.borders.top,
        st.borders.bottom,
        st.borders.left,
        st.borders.right,
    ]
    .iter()
    .all(|line| !line.is_none());
    let has_diagonals = st.target == 1 && st.diagonals.iter().any(|line| !line.is_none());
    d.set_on("p_none", st.borders.is_none() && !has_diagonals);
    d.set_on("p_box", boxed && !st.borders.shadow && !has_diagonals);
    d.set_on("p_shadow", boxed && st.borders.shadow && !has_diagonals);
    d.set_hidden("between", st.target != 0);
    d.set_hidden("diagonal_down", st.target != 1);
    d.set_hidden("diagonal_up", st.target != 1);
    for (id, bit) in LINES_IDS {
        d.set_on(id, st.drawn(bit));
    }
}

/// OK: put the borders and shading on the selected paragraphs. False if
/// From Text is not a measurement.
pub fn apply(st: &BorderState, d: &Dialog, view: &mut DocView) -> bool {
    let old_space = [
        st.base.0.top,
        st.base.0.left,
        st.base.0.bottom,
        st.base.0.right,
    ]
    .iter()
    .map(|l| l.space)
    .max()
    .unwrap_or(0);
    let Some(space) = units::parse_length_from(&d.field_text("space"), old_space) else {
        return false;
    };
    let mut b = st.borders;
    for bit in [TOP, BOTTOM, LEFT, RIGHT, BETWEEN] {
        let old = *side(&mut st.base.0.clone(), bit);
        let l = side(&mut b, bit);
        if space != old_space || (old.is_none() && !l.is_none()) {
            l.space = if l.is_none() { 0 } else { space.max(0) };
        }
    }
    let shading_color = st.shading_color;
    let borders_changed = b != st.base.0;
    let shading_changed = shading_color != st.base.1;
    if d.selected("applyto") > 0 && d.is_enabled("applyto") {
        if borders_changed || shading_changed || (st.target == 1 && st.diagonal_edits != 0) {
            apply_to_cells(b, st, view);
        }
        return true;
    }
    if borders_changed || shading_changed {
        view.format_paras("Borders and Shading", move |p| {
            if borders_changed {
                apply_border_changes(&mut p.borders, b, st.base.0);
            }
            if shading_changed {
                p.shading_color = shading_color;
            }
        });
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_core::Document;

    fn dialog_state() -> (Dialog, BorderState) {
        let view = DocView::new(Document::new(), "Test".to_string());
        border(&view)
    }

    /// Click a line's checkbox, leaving it `on`.
    fn click(st: &mut BorderState, d: &mut Dialog, id: &str, on: bool) {
        d.set_on(id, on);
        line_toggled(st, d, id);
    }

    #[test]
    fn line_choice_applies_when_a_blank_side_is_selected() {
        let (mut d, mut st) = dialog_state();
        d.set_selected("lines", 4);
        changed(&mut st, &mut d, "lines");
        assert!(st.borders.is_none());
        click(&mut st, &mut d, "top", true);
        assert_eq!(st.sel, TOP);
        assert_eq!(st.borders.top.style, BorderStyle::Thick);
        assert!(st.borders.left.is_none());
    }

    #[test]
    fn removing_a_side_keeps_the_other_sides() {
        let (mut d, mut st) = dialog_state();
        changed(&mut st, &mut d, "p_box");
        click(&mut st, &mut d, "left", false);
        assert!(st.borders.left.is_none());
        assert_eq!(st.borders.top.style, BorderStyle::Single);
    }

    #[test]
    fn cell_diagonals_can_be_added_restyled_and_removed_independently() {
        use quill_core::{Position, Selection, StoryId};
        let mut doc = Document::new();
        doc.insert_table(StoryId::Main, Position::new(0, 0), 1, 2, 3000);
        let row = doc
            .main
            .paras
            .iter_mut()
            .find_map(|p| p.row.as_mut())
            .unwrap();
        row.cells[0].diagonal_up.style = BorderStyle::Double;
        row.cells[1].diagonal_up.style = BorderStyle::Dotted;
        row.cells[1].borders.left.style = BorderStyle::Thick;
        let original = row.cells.clone();

        let mut view = DocView::new(doc, "Test".into());
        view.set_selection(Selection::new(Position::new(0, 0), Position::new(1, 0)));
        let (mut d, mut st) = border_at(&view, 1);
        click(&mut st, &mut d, "diagonal_down", true);
        assert_eq!(st.sel, DOWN);
        d.set_selected("lines", 4);
        changed(&mut st, &mut d, "lines");
        set_color(&mut st, &mut d, "line_color", Some(Rgb(0xC02020)));
        assert!(apply(&st, &d, &mut view));
        let cells = |view: &DocView| {
            view.doc
                .main
                .paras
                .iter()
                .find_map(|p| p.row.as_ref())
                .unwrap()
                .cells
                .clone()
        };
        for (cell, original) in cells(&view).iter().zip(&original) {
            assert_eq!(cell.diagonal_down.style, BorderStyle::Thick);
            assert_eq!(cell.diagonal_down.color, Rgb(0xC02020));
            assert_eq!(cell.diagonal_up, original.diagonal_up);
            assert_eq!(cell.borders, original.borders);
        }
        let (mut d, mut st) = border_at(&view, 1);
        click(&mut st, &mut d, "diagonal_down", false);
        assert!(apply(&st, &d, &mut view));
        assert!(cells(&view).iter().all(|cell| cell.diagonal_down.is_none()));
        view.doc.undo();
        assert_eq!(cells(&view)[1].diagonal_down.style, BorderStyle::Thick);
    }

    #[test]
    fn unchanged_dialog_preserves_exact_fill_and_unequal_border_distances() {
        let mut doc = Document::new();
        let p = &mut doc.main.paras[0].pap;
        p.shading_color = Some(Rgb(0xEBF0FA));
        p.borders.top = BorderLine {
            style: BorderStyle::Single,
            space: 241,
            ..Default::default()
        };
        p.borders.left = BorderLine {
            style: BorderStyle::Single,
            space: 122,
            ..Default::default()
        };
        let original = p.clone();
        let mut view = DocView::new(doc, "Test".into());
        let (d, st) = border(&view);
        assert!(apply(&st, &d, &mut view));
        assert_eq!(view.doc.main.paras[0].pap, original);
        assert_eq!(view.doc.undo_label(), None);
    }

    #[test]
    fn border_only_edits_preserve_each_paragraphs_fill_and_undo_redo() {
        use quill_core::{Position, Selection};
        let mut doc = quill_core::text::from_plain_text("One\nTwo");
        let colors = [Some(Rgb(0xEBF0FA)), Some(Rgb(0x123456))];
        for (p, color) in doc.main.paras.iter_mut().zip(colors) {
            p.pap.shading_color = color;
        }
        let mut view = DocView::new(doc, "Test".into());
        view.set_selection(Selection::new(Position::new(0, 0), Position::new(1, 3)));
        let (mut d, mut st) = border(&view);
        changed(&mut st, &mut d, "p_box");
        assert!(apply(&st, &d, &mut view));
        assert_eq!(
            view.doc
                .main
                .paras
                .iter()
                .map(|p| p.pap.shading_color)
                .collect::<Vec<_>>(),
            colors
        );
        assert!(!view.doc.main.paras[0].pap.borders.is_none());
        view.doc.undo();
        assert!(view.doc.main.paras[0].pap.borders.is_none());
        view.doc.redo();
        assert_eq!(view.doc.main.paras[1].pap.shading_color, colors[1]);
    }

    #[test]
    fn cell_target_displays_its_fill_and_border_edits_keep_other_cell_colors() {
        use quill_core::{Position, Selection, StoryId};
        let mut doc = Document::new();
        doc.insert_table(StoryId::Main, Position::new(0, 0), 1, 2, 3000);
        let row = doc
            .main
            .paras
            .iter_mut()
            .find_map(|p| p.row.as_mut())
            .unwrap();
        row.cells[0].shading_color = Some(Rgb(0xEBF0FA));
        row.cells[1].shading_color = Some(Rgb(0xABCDEF));
        let mut view = DocView::new(doc, "Test".into());
        view.set_selection(Selection::new(Position::new(0, 0), Position::new(1, 0)));
        let (mut d, st) = border(&view);
        d.set_selected("applyto", 1);
        let mut st = for_cells(st, &view, &mut d);
        changed(&mut st, &mut d, "p_box");
        assert!(apply(&st, &d, &mut view));
        let row = view
            .doc
            .main
            .paras
            .iter()
            .find_map(|p| p.row.as_ref())
            .unwrap();
        assert_eq!(row.cells[0].shading_color, Some(Rgb(0xEBF0FA)));
        assert_eq!(row.cells[1].shading_color, Some(Rgb(0xABCDEF)));
    }

    #[test]
    fn a_line_color_goes_to_the_sides_picked() {
        let mut view = DocView::new(Document::new(), "Test".to_string());
        let (mut d, mut st) = border(&view);
        assert_eq!(d.swatch_rgb("line_color"), Some(0));
        changed(&mut st, &mut d, "p_box");
        set_color(&mut st, &mut d, "line_color", Some(Rgb(0xFF0000)));
        assert_eq!(st.borders.top.color, Rgb(0xFF0000));
        assert_eq!(d.item_label("line_color_hex"), "#FF0000");
        assert!(apply(&st, &d, &mut view));
        assert_eq!(view.doc.main.paras[0].pap.borders.left.color, Rgb(0xFF0000));
    }

    #[test]
    fn a_background_color_replaces_the_old_one_and_clears_to_none() {
        let mut view = DocView::new(Document::new(), "Test".to_string());
        view.doc.main.paras[0].pap.shading_color = Some(Rgb(0xCCCCCC));
        let (mut d, mut st) = border(&view);
        set_color(&mut st, &mut d, "shading_color", Some(Rgb(0x3366CC)));
        assert_eq!(d.swatch_rgb("shading_color"), Some(0x3366CC));
        assert!(apply(&st, &d, &mut view));
        let p = &view.doc.main.paras[0].pap;
        assert_eq!(p.shading_color, Some(Rgb(0x3366CC)));
        let (mut d, mut st) = border(&view);
        set_color(&mut st, &mut d, "shading_color", None);
        assert!(apply(&st, &d, &mut view));
        assert_eq!(view.doc.main.paras[0].pap.shading_color, None);
    }

    #[test]
    fn choices_survive_a_change_of_target_and_a_table_target_reaches_every_cell() {
        use quill_core::{Position, Selection, StoryId};
        let mut doc = Document::new();
        doc.insert_table(StoryId::Main, Position::new(0, 0), 2, 2, 3000);
        let mut view = DocView::new(doc, "Test".into());
        view.set_selection(Selection::caret(Position::new(0, 0)));
        let (mut d, mut st) = border(&view);
        changed(&mut st, &mut d, "p_box");
        set_color(&mut st, &mut d, "line_color", Some(Rgb(0x3366CC)));
        d.set_selected("applyto", 1);
        target_changed(&mut st, &mut d, &view);
        assert_eq!(st.color, Rgb(0x3366CC));
        assert_eq!(d.swatch_rgb("line_color"), Some(0x3366CC));
        d.set_selected("applyto", 2);
        target_changed(&mut st, &mut d, &view);
        assert!(apply(&st, &d, &mut view));
        let lines: Vec<_> = view
            .doc
            .main
            .paras
            .iter()
            .filter_map(|p| p.row.as_ref())
            .flat_map(|r| r.cells.iter().map(|c| c.borders.top.color))
            .collect();
        assert_eq!(lines.len(), 4);
        assert!(lines.iter().all(|c| *c == Rgb(0x3366CC)));
    }

    #[test]
    fn a_changed_side_is_also_set_on_the_cell_across_it() {
        use quill_core::{Position, Selection, StoryId};
        let mut doc = Document::new();
        doc.insert_table(StoryId::Main, Position::new(0, 0), 2, 2, 3000);
        let mut view = DocView::new(doc, "Test".into());
        view.set_selection(Selection::caret(Position::new(0, 0)));
        let (mut d, mut st) = border_at(&view, 1);
        changed(&mut st, &mut d, "p_box");
        set_color(&mut st, &mut d, "line_color", Some(Rgb(0xFF0000)));
        assert!(apply(&st, &d, &mut view));
        let rows: Vec<_> = view
            .doc
            .main
            .paras
            .iter()
            .filter_map(|p| p.row.as_ref())
            .collect();
        // The top left cell's right edge is the top right cell's left edge,
        // and its bottom edge is the bottom left cell's top edge.
        assert_eq!(rows[0].cells[1].borders.left.color, Rgb(0xFF0000));
        assert_eq!(rows[1].cells[0].borders.top.color, Rgb(0xFF0000));
        // Cells that do not touch it are left alone.
        assert!(rows[1].cells[1].borders.is_none());
    }

    #[test]
    fn a_selected_whole_table_opens_on_table_and_applies_to_every_cell() {
        use quill_core::{Position, Selection, StoryId};
        let mut doc = Document::new();
        doc.insert_table(StoryId::Main, Position::new(0, 0), 2, 2, 3000);
        let mut view = DocView::new(doc, "Test".into());
        view.set_selection(Selection::caret(Position::new(0, 0)));
        view.select_table();
        let (mut d, mut st) = border_at(&view, 2);
        changed(&mut st, &mut d, "p_box");
        assert!(apply(&st, &d, &mut view));
        assert!(
            view.doc
                .main
                .paras
                .iter()
                .filter_map(|p| p.row.as_ref())
                .all(|r| r.cells.iter().all(|c| !c.borders.is_none()))
        );
    }
}
