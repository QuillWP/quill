//! Format > Borders and Shading: the sides to draw, a line style and color, presets,
//! distance from text and a background color, for a paragraph, cells or a whole table.

use crate::commands::Cmd;
use crate::dialog::{Dialog, units};
use crate::docview::DocView;
use quill_core::props::{BorderLine, BorderStyle, Borders, Rgb, Twips};
use quill_core::table;
use std::collections::BTreeSet;

/// Lines selected in the dialog, as bits of `BorderState::sel`.
const TOP: u16 = 1;
const BOTTOM: u16 = 2;
const LEFT: u16 = 4;
const RIGHT: u16 = 8;
const BETWEEN: u16 = 16;
const DOWN: u16 = 32;
const UP: u16 = 64;
/// The lines inside a block of cells: across it and down it.
const INNER_H: u16 = 128;
const INNER_V: u16 = 256;
const BOX: u16 = TOP | BOTTOM | LEFT | RIGHT;
const INNER: u16 = INNER_H | INNER_V;
const EDGES: [u16; 5] = [TOP, BOTTOM, LEFT, RIGHT, BETWEEN];
const LINES_IDS: [(&str, u16); 9] = [
    ("top", TOP),
    ("bottom", BOTTOM),
    ("left", LEFT),
    ("right", RIGHT),
    ("between", BETWEEN),
    ("diagonal_down", DOWN),
    ("diagonal_up", UP),
    ("inner_h", INNER_H),
    ("inner_v", INNER_V),
];

/// The shapes a line can have, top to bottom. How thick it is comes from the
/// width list: for a thin-thick line, the width of the stroke that grows
/// with it, as Word counts it.
pub(crate) const SHAPES: [(&str, BorderStyle); 14] = [
    ("None", BorderStyle::None),
    ("Solid", BorderStyle::Single),
    ("Dotted", BorderStyle::Dotted),
    ("Dashed", BorderStyle::Dashed),
    ("Double", BorderStyle::Double),
    ("Thin-Thick, Small Gap", BorderStyle::ThinThickSmallGap),
    ("Thick-Thin, Small Gap", BorderStyle::ThickThinSmallGap),
    (
        "Thin-Thick-Thin, Small Gap",
        BorderStyle::ThinThickThinSmallGap,
    ),
    ("Thin-Thick, Medium Gap", BorderStyle::ThinThickMediumGap),
    ("Thick-Thin, Medium Gap", BorderStyle::ThickThinMediumGap),
    (
        "Thin-Thick-Thin, Medium Gap",
        BorderStyle::ThinThickThinMediumGap,
    ),
    ("Thin-Thick, Large Gap", BorderStyle::ThinThickLargeGap),
    ("Thick-Thin, Large Gap", BorderStyle::ThickThinLargeGap),
    (
        "Thin-Thick-Thin, Large Gap",
        BorderStyle::ThinThickThinLargeGap,
    ),
];

/// Every shape of the shape list, for its pictures.
pub(crate) fn shape_styles() -> Vec<BorderStyle> {
    SHAPES.iter().map(|&(_, style)| style).collect()
}

/// The widths the list offers, in eighths of a point, with the last choice
/// "Custom…" after them for any other.
pub const WIDTHS: [(&str, u8); 10] = [
    ("\u{bc} pt", 2),
    ("\u{bd} pt", 4),
    ("\u{be} pt", 6),
    ("1 pt", 8),
    ("1\u{bd} pt", 12),
    ("2\u{bc} pt", 18),
    ("3 pt", 24),
    ("4\u{bd} pt", 36),
    ("6 pt", 48),
    ("8 pt", 64),
];
pub(crate) const CUSTOM: usize = WIDTHS.len();
/// The last choice of each list, shown when the lines it stands for differ.
const MIXED_SHAPE: usize = SHAPES.len();
const MIXED_WIDTH: usize = CUSTOM + 1;

/// Solid lines of any thickness are one shape; they differ only in width.
fn is_solid(style: BorderStyle) -> bool {
    matches!(
        style,
        BorderStyle::Hairline | BorderStyle::Single | BorderStyle::Thick
    )
}

pub(crate) fn shape_index(style: BorderStyle) -> usize {
    // Hairline and thick lines are solid lines of a given width.
    SHAPES.iter().position(|&(_, s)| s == style).unwrap_or(1)
}

/// Where `width` is in the width list: Custom when it is not there.
pub(crate) fn width_index(width: u8) -> usize {
    WIDTHS
        .iter()
        .position(|&(_, w)| w == width)
        .unwrap_or(CUSTOM)
}

/// A width as the Custom field shows it: "1.25 pt".
pub(crate) fn width_text(width: u8) -> String {
    format!("{} pt", f64::from(width) / 8.0)
}

/// A width typed in the Custom field, in eighths of a point: a bare number
/// is points. None for anything that is not a length between 1/8 and 12 pt.
pub(crate) fn parse_width(text: &str) -> Option<u8> {
    let twips = units::parse(text, "pt")?;
    let eighths = (f64::from(twips) * 0.4).round();
    (1.0..=f64::from(BorderLine::MAX_WIDTH))
        .contains(&eighths)
        .then_some(eighths as u8)
}
#[derive(Clone, Debug)]
pub struct BorderState {
    /// What the paragraph had, to tell whether anything changed.
    base: (Borders, Option<Rgb>),
    pub borders: Borders,
    pub shading_color: Option<Rgb>,
    diagonals: [BorderLine; 2],
    diagonal_edits: u16,
    /// The lines inside a block of cells, across and down, and what they were.
    inner: [BorderLine; 2],
    base_inner: [BorderLine; 2],
    /// Lines the person has set, even when to what they already were: a
    /// line that differs from cell to cell is then made the same.
    touched: u16,
    /// Lines that are not the same along their whole length in the cells.
    mixed: u16,
    /// Of those, the lines whose shape or width differs. They count only
    /// while the line is still in `mixed`.
    mixed_shape: u16,
    mixed_width: u16,
    /// How many rows and columns of cells the lines run along.
    block: (usize, usize),
    target: usize,
    /// Lines selected for styling or removal.
    pub sel: u16,
    /// The line shape chosen in the list.
    pub line: BorderStyle,
    /// The width chosen, in eighths of a point.
    pub width: u8,
    /// The line color chosen.
    pub color: Rgb,
}

fn side(b: &mut Borders, bit: u16) -> &mut BorderLine {
    match bit {
        TOP => &mut b.top,
        BOTTOM => &mut b.bottom,
        LEFT => &mut b.left,
        RIGHT => &mut b.right,
        _ => &mut b.between,
    }
}

impl BorderState {
    fn line_at(&mut self, bit: u16) -> &mut BorderLine {
        match bit {
            DOWN => &mut self.diagonals[0],
            UP => &mut self.diagonals[1],
            INNER_H => &mut self.inner[0],
            INNER_V => &mut self.inner[1],
            _ => side(&mut self.borders, bit),
        }
    }

    fn drawn(&self, bit: u16) -> bool {
        !self.clone_line(bit).is_none()
    }

    fn clone_line(&self, bit: u16) -> BorderLine {
        match bit {
            DOWN => self.diagonals[0],
            UP => self.diagonals[1],
            INNER_H => self.inner[0],
            INNER_V => self.inner[1],
            TOP => self.borders.top,
            BOTTOM => self.borders.bottom,
            LEFT => self.borders.left,
            RIGHT => self.borders.right,
            _ => self.borders.between,
        }
    }

    /// Whether the dialog offers line `bit` for the current target.
    fn offered(&self, bit: u16) -> bool {
        match bit {
            BETWEEN => self.target == 0,
            DOWN | UP => self.target == 1,
            INNER_H => self.target > 0 && self.block.0 > 1,
            INNER_V => self.target > 0 && self.block.1 > 1,
            _ => true,
        }
    }

    /// The lines to restyle: the one last turned on or off, or every line
    /// shown when none has been.
    fn picked(&self) -> u16 {
        if self.sel != 0 {
            self.sel
        } else {
            LINES_IDS
                .iter()
                .filter(|&&(_, bit)| self.offered(bit) && self.drawn(bit))
                .fold(0, |all, &(_, bit)| all | bit)
        }
    }

    /// Whether the lines the shape and width lists stand for differ in
    /// shape, and in width. They are the lines picked, or with none picked,
    /// every line that is drawn along any of its length.
    fn differing(&self) -> (bool, bool) {
        let lines = if self.sel != 0 {
            self.sel
        } else {
            self.picked() | self.mixed
        };
        let drawn: Vec<BorderLine> = LINES_IDS
            .iter()
            .filter(|&&(_, bit)| lines & bit != 0 && self.offered(bit) && self.drawn(bit))
            .map(|&(_, bit)| self.clone_line(bit))
            .collect();
        let uneven = lines & self.mixed;
        (
            uneven & self.mixed_shape != 0
                || drawn
                    .windows(2)
                    .any(|w| shape_index(w[0].style) != shape_index(w[1].style)),
            uneven & self.mixed_width != 0
                || drawn.windows(2).any(|w| w[0].eighths() != w[1].eighths()),
        )
    }

    /// Give the lines a new shape or color. A line turned on takes the width
    /// chosen; one already drawn keeps its own. A solid line stays the solid
    /// line it was, whatever its thickness.
    fn style_lines(&mut self, style: Option<BorderStyle>) {
        let sel = self.picked();
        for (_, bit) in LINES_IDS {
            if sel & bit == 0 {
                continue;
            }
            let (color, width) = (self.color, self.width);
            let line = self.line_at(bit);
            let was_none = line.is_none();
            if let Some(style) = style
                && !(is_solid(style) && is_solid(line.style))
            {
                line.style = style;
            }
            if line.is_none() {
                *line = BorderLine::default();
            } else {
                line.color = color;
                if was_none {
                    line.set_width(i32::from(width));
                }
            }
            self.diagonal_edits |= bit & (DOWN | UP);
            self.touched |= bit;
            self.mixed &= !bit;
        }
    }

    /// Give the lines picked the width chosen. A solid line becomes a plain
    /// one of that width.
    fn width_lines(&mut self) {
        let sel = self.picked();
        for (_, bit) in LINES_IDS {
            if sel & bit == 0 {
                continue;
            }
            let width = self.width;
            let line = self.line_at(bit);
            if line.is_none() {
                continue;
            }
            if is_solid(line.style) {
                line.style = BorderStyle::Single;
            }
            line.set_width(i32::from(width));
            self.diagonal_edits |= bit & (DOWN | UP);
            self.touched |= bit;
            self.mixed &= !bit;
        }
    }

    /// Make line `bit` the shape, width and color chosen all along its length.
    fn set_whole(&mut self, bit: u16) {
        let style = if self.line == BorderStyle::None {
            BorderStyle::Single
        } else {
            self.line
        };
        let (color, width) = (self.color, self.width);
        let line = self.line_at(bit);
        *line = BorderLine {
            style,
            color,
            ..Default::default()
        };
        line.set_width(i32::from(width));
        self.line = style;
        self.diagonal_edits |= bit & (DOWN | UP);
        self.touched |= bit;
        self.mixed &= !bit;
    }

    /// Whether the person changed line `bit` (to something else, or by
    /// setting it), so it is written to the cells.
    fn edited(&self, bit: u16, base: &Borders) -> bool {
        self.touched & bit != 0
            || match bit {
                INNER_H => self.inner[0] != self.base_inner[0],
                INNER_V => self.inner[1] != self.base_inner[1],
                _ => {
                    let (mut now, mut was) = (self.borders, *base);
                    *side(&mut now, bit) != *side(&mut was, bit)
                }
            }
    }

    /// Whether any line of the block, inside or out, was edited.
    fn lines_edited(&self) -> bool {
        self.borders != self.base.0
            || self.inner != self.base_inner
            || self.touched & (BOX | INNER) != 0
    }
}

/// Show the line color and the background in their boxes, with the HTML
/// code beside the line color.
fn show_colors(st: &BorderState, d: &mut Dialog) {
    d.set_swatch("line_color", st.color.0);
    d.set_label("line_color_hex", &crate::palette::hex(st.color));
    d.set_swatch("shading_color", st.shading_color.map_or(0xFFFFFF, |c| c.0));
    d.set_swatch_unset("shading_color", st.shading_color.is_none());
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
    show_shape_and_width(st, d);
    refresh_lines(st, d);
}

/// The shape and width lists, and the Custom field when the width is not
/// one of the list's.
fn show_shape_and_width(st: &BorderState, d: &mut Dialog) {
    d.set_selected("shape", shape_index(st.line));
    let at = width_index(st.width);
    d.set_selected("width", at);
    d.set_hidden("width_custom", at != CUSTOM);
    d.set_field("width_custom", &width_text(st.width));
}

/// Show Mixed in a list whose lines differ, and put the value chosen back
/// once they no longer do. A list not showing Mixed is left alone, so
/// Custom stays chosen while its width is typed.
fn show_mixed(st: &BorderState, d: &mut Dialog) {
    let (shape, width) = st.differing();
    if shape {
        d.set_selected("shape", MIXED_SHAPE);
    } else if d.selected("shape") == MIXED_SHAPE {
        d.set_selected("shape", shape_index(st.line));
    }
    if width {
        d.set_selected("width", MIXED_WIDTH);
        d.set_hidden("width_custom", true);
    } else if d.selected("width") == MIXED_WIDTH {
        let at = width_index(st.width);
        d.set_selected("width", at);
        d.set_hidden("width_custom", at != CUSTOM);
    }
}

/// Apply To: Paragraph (0), Cells (1) or Table (2) was chosen. What the
/// person already changed in the dialog goes with them to the new target;
/// otherwise the new target shows its own borders and shading.
pub fn target_changed(st: &mut BorderState, d: &mut Dialog, view: &DocView) {
    let target = d.selected("applyto");
    let mut loaded = load_target(st.clone(), view, target);
    apply_border_changes(&mut loaded.borders, st.borders, st.base.0);
    for (i, bit) in [INNER_H, INNER_V].into_iter().enumerate() {
        if st.edited(bit, &st.base.0) && loaded.offered(bit) {
            loaded.inner[i] = st.inner[i];
        }
    }
    let carried = LINES_IDS
        .iter()
        .filter(|&&(_, bit)| loaded.offered(bit))
        .fold(0, |all, &(_, bit)| all | bit);
    loaded.touched = st.touched & carried & (BOX | INNER);
    loaded.mixed &= !loaded.touched;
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
    if (st.borders, st.shading_color) != st.base
        || st.diagonal_edits != 0
        || st.inner != st.base_inner
        || st.touched != 0
    {
        loaded.color = st.color;
        loaded.line = st.line;
        loaded.width = st.width;
        loaded.sel = st.sel & carried;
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
    let drawn = [b.top, b.bottom, b.left, b.right, b.between]
        .into_iter()
        .find(|line| !line.is_none());
    let line = drawn.map_or(BorderStyle::Single, |line| line.style);
    let width = drawn.map_or(BorderStyle::Single.default_width(), |line| line.eighths());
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
    let mut d = Dialog::new(Cmd::BorderDialog.title(), 386.0, 330.0);
    d.group("Lines", 12.0, 6.0, 179.0, 148.0);
    // Between (paragraphs only) and Down-right (cells only) share a place:
    // `offered` never shows both, so keep it that way if it changes.
    for (id, text, x, y) in [
        ("top", "Top", 21.0, 26.0),
        ("bottom", "Bottom", 21.0, 50.0),
        ("left", "Left", 21.0, 74.0),
        ("right", "Right", 105.0, 26.0),
        ("between", "Between", 105.0, 50.0),
        ("diagonal_down", "Down-right", 105.0, 50.0),
        ("diagonal_up", "Down-left", 105.0, 74.0),
        ("inner_h", "Inside Horizontal", 21.0, 98.0),
        ("inner_v", "Inside Vertical", 21.0, 122.0),
    ] {
        d.check(id, text, x, y, false);
    }
    d.group("Presets", 12.0, 160.0, 179.0, 77.0);
    d.radio("p_none", "None", 19.0, 181.0, 2, b.is_none());
    d.radio("p_box", "Box", 74.0, 181.0, 2, !b.is_none() && !b.shadow);
    d.radio("p_all", "All", 119.0, 181.0, 2, false);
    d.radio("p_shadow", "Shadow", 19.0, 205.0, 2, b.shadow);
    d.text_as("applyto_label", "Apply To", 12.0, 247.0);
    d.popup(
        "applyto",
        &["Paragraph", "Cells", "Table"],
        0,
        12.0,
        265.0,
        179.0,
    );
    d.group("Line", 204.0, 6.0, 170.0, 196.0);
    let mut shapes: Vec<&str> = SHAPES.iter().map(|(name, _)| *name).collect();
    shapes.push("Mixed");
    d.popup("shape", &shapes, shape_index(line), 214.0, 25.0, 147.0);
    d.shape_previews("shape", &shape_styles());
    d.mixed_choice("shape");
    d.text("Width", 214.0, 57.0);
    let mut widths: Vec<&str> = WIDTHS.iter().map(|(name, _)| *name).collect();
    widths.push("Custom\u{2026}");
    widths.push("Mixed");
    d.popup("width", &widths, width_index(width), 214.0, 74.0, 147.0);
    d.mixed_choice("width");
    let drawn: Vec<f32> = WIDTHS.iter().map(|&(_, w)| f32::from(w) / 8.0).collect();
    d.line_previews("width", &drawn);
    d.field("width_custom", &width_text(width), 214.0, 98.0, 71.0);
    d.set_hidden("width_custom", width_index(width) != CUSTOM);
    d.text("Color", 214.0, 126.0);
    d.swatch_button("line_color", 214.0, 143.0, 44.0, 22.0, color.0);
    d.text_as("line_color_hex", &crate::palette::hex(color), 264.0, 146.0);
    d.text("From Text", 214.0, 181.0);
    d.field("space", &units::points(space), 290.0, 178.0, 71.0);
    d.text("Background", 204.0, 214.0);
    d.swatch_button(
        "shading_color",
        204.0,
        232.0,
        40.0,
        22.0,
        p.shading_color.map_or(0xFFFFFF, |c| c.0),
    );
    d.set_swatch_unset("shading_color", p.shading_color.is_none());
    d.button("shading_clear", "No Color", 254.0, 232.0, 76.0, false);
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
        inner: [BorderLine::default(); 2],
        base_inner: [BorderLine::default(); 2],
        touched: 0,
        mixed: 0,
        mixed_shape: 0,
        mixed_width: 0,
        block: (1, 1),
        target: 0,
        sel: 0,
        line,
        width,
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
        let edges = read_edges(view, &ts);
        st.borders = edges.borders;
        st.inner = edges.inner;
        st.base_inner = edges.inner;
        st.mixed = edges.mixed;
        st.mixed_shape = edges.mixed_shape;
        st.mixed_width = edges.mixed_width;
        st.touched = 0;
        st.block = edges.block;
        st.shading_color = cell.shading_color;
        st.base = (edges.borders, cell.shading_color);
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
            if !line.is_none() && offered_for(target, bit) {
                st.line = line.style;
                st.width = line.eighths();
                st.color = line.color;
                break;
            }
        }
    }
    st
}

/// Whether a line is one of the ones a target offers for the lines'
/// shape, width and color to start from.
fn offered_for(target: usize, bit: u16) -> bool {
    match bit {
        BETWEEN => target == 0,
        DOWN | UP => target == 1,
        _ => true,
    }
}

/// The lines of a block of cells, as the dialog shows them.
struct Edges {
    /// The four outer lines of the block.
    borders: Borders,
    /// The lines across it and down it.
    inner: [BorderLine; 2],
    /// Lines that differ from cell to cell.
    mixed: u16,
    /// Of those, the lines whose shape or width differs.
    mixed_shape: u16,
    mixed_width: u16,
    /// Rows and columns.
    block: (usize, usize),
}

/// Read the lines of the cells of `ts`. A line along several cells takes
/// the first cell's; when the others differ it is marked mixed.
fn read_edges(view: &DocView, ts: &crate::table_dialogs::TableSel) -> Edges {
    let paras = &view.doc.main.paras;
    let tw = view.doc.props.text_width();
    let grid: Vec<Vec<quill_core::props::CellProps>> = ts
        .rows
        .iter()
        .map(|row| {
            let p = quill_core::table::row_props(paras, row, tw);
            let n = p.cells.len();
            p.cells[ts.from.min(n - 1)..=ts.to.min(n - 1)].to_vec()
        })
        .collect();
    let rows = grid.len();
    let cols = grid.iter().map(Vec::len).max().unwrap_or(1);
    let last_row = rows - 1;
    let mut edges = Edges {
        borders: Borders {
            shadow: grid[0][0].borders.shadow,
            ..Default::default()
        },
        inner: [BorderLine::default(); 2],
        mixed: 0,
        mixed_shape: 0,
        mixed_width: 0,
        block: (rows, cols),
    };
    // One line's value over the cells' sides that make it: the first, and
    // whether any other differs.
    let mut gather = |bit: u16, lines: Vec<BorderLine>| {
        let Some(&first) = lines.first() else { return };
        let same = |a: &BorderLine, b: &BorderLine| {
            (a.style, a.color, a.eighths()) == (b.style, b.color, b.eighths())
        };
        if !lines.iter().all(|line| same(line, &first)) {
            edges.mixed |= bit;
        }
        if lines
            .iter()
            .any(|l| shape_index(l.style) != shape_index(first.style))
        {
            edges.mixed_shape |= bit;
        }
        let mut widths = lines.iter().filter(|l| !l.is_none()).map(|l| l.eighths());
        if let Some(width) = widths.next()
            && widths.any(|other| other != width)
        {
            edges.mixed_width |= bit;
        }
        match bit {
            INNER_H => edges.inner[0] = first,
            INNER_V => edges.inner[1] = first,
            _ => *side(&mut edges.borders, bit) = first,
        }
    };
    gather(TOP, grid[0].iter().map(|c| c.borders.top).collect());
    gather(
        BOTTOM,
        grid[last_row].iter().map(|c| c.borders.bottom).collect(),
    );
    gather(LEFT, grid.iter().map(|r| r[0].borders.left).collect());
    gather(
        RIGHT,
        grid.iter().map(|r| r[r.len() - 1].borders.right).collect(),
    );
    if rows > 1 {
        let mut across: Vec<BorderLine> = Vec::new();
        for (r, row) in grid.iter().enumerate() {
            for cell in row {
                if r > 0 {
                    across.push(cell.borders.top);
                }
                if r < last_row {
                    across.push(cell.borders.bottom);
                }
            }
        }
        gather(INNER_H, across);
    }
    if cols > 1 {
        let mut down: Vec<BorderLine> = Vec::new();
        for row in &grid {
            for (c, cell) in row.iter().enumerate() {
                if c > 0 {
                    down.push(cell.borders.left);
                }
                if c + 1 < row.len() {
                    down.push(cell.borders.right);
                }
            }
        }
        gather(INNER_V, down);
    }
    edges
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

/// Put borders and shading on the selected cells. The block's outer lines
/// go on the cells along its edge, and the lines across and down it between
/// the cells; only lines that were edited are written.
fn apply_to_cells(b: Borders, st: &BorderState, view: &mut DocView) {
    let Some(ts) = target_cells(view, st.target) else {
        return;
    };
    let tw = view.doc.props.text_width();
    let base = st.base.0;
    // The line to write for each of the block's lines, if it was edited.
    let want = |bit: u16| -> Option<BorderLine> {
        st.edited(bit, &base).then(|| match bit {
            INNER_H => st.inner[0],
            INNER_V => st.inner[1],
            _ => *side(&mut b.clone(), bit),
        })
    };
    let last_row = ts.rows.len() - 1;
    for (r, row) in ts.rows.iter().enumerate() {
        let mut p = quill_core::table::row_props(&view.doc.main.paras, row, tw);
        let n = p.cells.len();
        let (from, to) = (ts.from.min(n - 1), ts.to.min(n - 1));
        for (c, cell) in p.cells[from..=to].iter_mut().enumerate() {
            let edges = [
                (&mut cell.borders.top, if r == 0 { TOP } else { INNER_H }),
                (
                    &mut cell.borders.bottom,
                    if r == last_row { BOTTOM } else { INNER_H },
                ),
                (&mut cell.borders.left, if c == 0 { LEFT } else { INNER_V }),
                (
                    &mut cell.borders.right,
                    if c == to - from { RIGHT } else { INNER_V },
                ),
            ];
            for (line, bit) in edges {
                if let Some(new) = want(bit) {
                    *line = new;
                }
            }
            if b.shadow != base.shadow {
                cell.borders.shadow = b.shadow;
            }
            if st.shading_color != st.base.1 {
                cell.shading_color = st.shading_color;
            }
        }
        view.doc.set_row(quill_core::StoryId::Main, row.end, p);
    }
    if st.target == 1 && st.diagonal_edits != 0 {
        apply_diagonals(view, &ts, st);
    }
    if st.lines_edited() {
        match_neighbors(view, &ts, st, &b);
    }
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
    st: &BorderState,
    b: &Borders,
) {
    let base = &st.base.0;
    use quill_core::StoryId;
    let tw = view.doc.props.text_width();
    let all = quill_core::table::table_rows(&view.doc.main.paras, ts.rows[0].first);
    let copy = |to: &mut BorderLine, from: BorderLine| {
        to.style = from.style;
        to.color = from.color;
        to.width = from.width;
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
        if from > 0 && st.edited(LEFT, base) {
            copy(&mut p.cells[from - 1].borders.right, b.left);
            edited = true;
        }
        if to + 1 < n && st.edited(RIGHT, base) {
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
        let unchanged = !st.edited(if edge == 0 { TOP } else { BOTTOM }, base);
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
        "shape" => {
            // Mixed is not a shape to give anything.
            if let Some(&(_, shape)) = SHAPES.get(d.selected("shape")) {
                st.line = shape;
                st.style_lines(Some(shape));
            }
        }
        "width" if d.selected("width") == MIXED_WIDTH => {}
        "width" => {
            let at = d.selected("width");
            if let Some(&(_, width)) = WIDTHS.get(at) {
                st.width = width;
                st.width_lines();
            }
            // Custom shows its field, started on the width in use.
            d.set_hidden("width_custom", at != CUSTOM);
            d.set_field("width_custom", &width_text(st.width));
        }
        "width_custom" => {
            // Typing is read as it goes; text that is not a width waits.
            if let Some(width) = parse_width(&d.field_text("width_custom")) {
                st.width = width;
                st.width_lines();
            }
        }
        "p_none" => set_preset(st, false, false, false),
        "p_box" => set_preset(st, true, false, false),
        "p_all" => set_preset(st, true, false, true),
        "p_shadow" => set_preset(st, true, true, false),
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
    // What a click means comes from what the line was, not from the check
    // box's own cycle through its three states. A line that differs along
    // its length turns on all along it.
    if st.mixed & bit != 0 {
        st.sel = bit;
        st.set_whole(bit);
        show_colors(st, d);
        show_shape_and_width(st, d);
        refresh_lines(st, d);
    } else if !st.drawn(bit) {
        select_line(st, d, bit);
    } else {
        st.sel = bit;
        st.style_lines(Some(BorderStyle::None));
        refresh_lines(st, d);
    }
}

fn select_line(st: &mut BorderState, d: &mut Dialog, bit: u16) {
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
        st.width = line.eighths();
        st.color = line.color;
    }
    show_colors(st, d);
    show_shape_and_width(st, d);
    refresh_lines(st, d);
}

/// A preset: no lines, a box (the outer lines), or, for a block of cells,
/// all the lines. Every line it sets or clears counts as set by the person.
fn set_preset(st: &mut BorderState, boxed: bool, shadow: bool, all: bool) {
    st.borders = Borders::default();
    st.inner = [BorderLine::default(); 2];
    let offered = LINES_IDS
        .iter()
        .filter(|&&(_, bit)| st.offered(bit))
        .fold(0, |all, &(_, bit)| all | bit);
    st.touched |= offered & (BOX | INNER);
    st.mixed &= !offered;
    if boxed {
        if st.line == BorderStyle::None {
            st.line = BorderStyle::Single;
        }
        st.sel = BOX | if all { offered & INNER } else { 0 };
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
    let any_inner = st.inner.iter().any(|line| !line.is_none());
    let every_inner = [INNER_H, INNER_V]
        .iter()
        .all(|&bit| !st.offered(bit) || st.drawn(bit));
    let plain = st.mixed == 0 && !has_diagonals;
    d.set_hidden("p_all", !(st.offered(INNER_H) || st.offered(INNER_V)));
    d.set_on("p_none", st.borders.is_none() && !any_inner && plain);
    d.set_on("p_box", boxed && !any_inner && !st.borders.shadow && plain);
    d.set_on(
        "p_all",
        boxed && any_inner && every_inner && !st.borders.shadow && plain,
    );
    d.set_on("p_shadow", boxed && st.borders.shadow && plain);
    for (id, bit) in LINES_IDS {
        d.set_hidden(id, !st.offered(bit));
        // A line that differs from cell to cell shows as mixed.
        d.set_check3(id, (st.mixed & bit == 0).then(|| st.drawn(bit)));
    }
    show_mixed(st, d);
}

fn border_space(st: &BorderState) -> Twips {
    [
        st.base.0.top,
        st.base.0.left,
        st.base.0.bottom,
        st.base.0.right,
    ]
    .iter()
    .map(|l| l.space)
    .max()
    .unwrap_or(0)
}

pub fn has_preview(st: &BorderState, d: &Dialog) -> bool {
    let old_space = border_space(st);
    st.borders != st.base.0
        || st.inner != st.base_inner
        || st.touched & (BOX | INNER) != 0
        || st.shading_color != st.base.1
        || st.diagonal_edits != 0
        || units::parse_length_from(&d.field_text("space"), old_space)
            .is_some_and(|space| space != old_space)
}

/// The From Text distance as typed, if it is one a file can hold.
fn typed_space(st: &BorderState, d: &Dialog) -> Option<Twips> {
    units::parse_length_from(&d.field_text("space"), border_space(st))
        .filter(|space| (0..=quill_core::limits::MAX_LENGTH).contains(space))
}

/// The Custom width field's text, when Custom is chosen and the text is not
/// a width a line can have. Typing is read as it goes, so a line already has
/// the last width that could be read, which may not be the one typed.
fn custom_width_refused(d: &Dialog) -> Option<String> {
    let text = d.field_text("width_custom");
    (d.selected("width") == CUSTOM && parse_width(&text).is_none()).then_some(text)
}

/// Why OK did nothing: a Custom width or From Text that cannot be used.
pub fn refusal(st: &BorderState, d: &Dialog) -> Option<String> {
    if custom_width_refused(d).is_some() {
        return Some("The line width must be from 1/8 pt to 12 pt.".to_string());
    }
    if typed_space(st, d).is_some() {
        return None;
    }
    let text = d.field_text("space");
    let max = quill_core::limits::MAX_LENGTH;
    Some(
        units::range_warning("From Text", &text, 0, max).unwrap_or_else(|| {
            format!(
                "From Text must be a distance from 0 to {}.",
                units::length_like(&text, max)
            )
        }),
    )
}

/// Borders and shading already read and validated by the dialog.
#[derive(Clone, Debug)]
pub(crate) struct BorderEdit {
    state: BorderState,
    borders: Borders,
    cells: bool,
    borders_changed: bool,
    shading_changed: bool,
}

impl BorderEdit {
    pub(crate) fn changed(&self) -> bool {
        self.borders_changed
            || self.shading_changed
            || (self.cells && self.state.target == 1 && self.state.diagonal_edits != 0)
    }

    /// Apply within the caller's undo step.
    pub(crate) fn apply(&self, view: &mut DocView) {
        if !self.changed() {
            return;
        }
        if self.cells {
            apply_to_cells(self.borders, &self.state, view);
        } else {
            view.format_selected_paras(|p| self.format_paragraph(p));
        }
    }

    fn format_paragraph(&self, p: &mut quill_core::ParaProps) {
        if self.borders_changed {
            apply_border_changes(&mut p.borders, self.borders, self.state.base.0);
        }
        if self.shading_changed {
            p.shading_color = self.state.shading_color;
        }
    }
}

pub(crate) fn read_edit(st: &BorderState, d: &Dialog) -> Option<BorderEdit> {
    if custom_width_refused(d).is_some() {
        return None;
    }
    let old_space = border_space(st);
    let space = typed_space(st, d)?;
    let mut b = st.borders;
    for bit in [TOP, BOTTOM, LEFT, RIGHT, BETWEEN] {
        let old = *side(&mut st.base.0.clone(), bit);
        let l = side(&mut b, bit);
        if space != old_space || (old.is_none() && !l.is_none()) {
            l.space = if l.is_none() {
                0
            } else {
                space.clamp(0, quill_core::limits::MAX_LENGTH)
            };
        }
    }
    Some(BorderEdit {
        state: st.clone(),
        borders: b,
        cells: d.selected("applyto") > 0 && d.is_enabled("applyto"),
        borders_changed: b != st.base.0 || (st.target != 0 && st.lines_edited()),
        shading_changed: st.shading_color != st.base.1,
    })
}

/// OK: put the borders and shading on the selected paragraphs or cells.
pub fn apply(st: &BorderState, d: &Dialog, view: &mut DocView) -> bool {
    let Some(edit) = read_edit(st, d) else {
        return false;
    };
    if edit.changed() {
        if edit.cells {
            view.doc.begin(Cmd::BorderDialog.title(), view.sel);
            edit.apply(view);
            view.doc.commit(view.sel);
        } else {
            view.format_paras(Cmd::BorderDialog.title(), |p| edit.format_paragraph(p));
        }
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
        d.set_selected("shape", 4);
        changed(&mut st, &mut d, "shape");
        assert!(st.borders.is_none());
        click(&mut st, &mut d, "top", true);
        assert_eq!(st.sel, TOP);
        assert_eq!(st.borders.top.style, BorderStyle::Double);
        assert!(st.borders.left.is_none());
    }

    /// Choose width `at` in the width list.
    fn pick_width(st: &mut BorderState, d: &mut Dialog, at: usize) {
        d.set_selected("width", at);
        changed(st, d, "width");
    }

    #[test]
    fn each_side_takes_the_width_chosen_when_it_is_turned_on() {
        let (mut d, mut st) = dialog_state();
        pick_width(&mut st, &mut d, 6);
        click(&mut st, &mut d, "top", true);
        click(&mut st, &mut d, "left", true);
        // A width then changes the side last turned on alone.
        pick_width(&mut st, &mut d, 1);
        assert_eq!(st.borders.top.points(), 3.0);
        assert_eq!(st.borders.left.points(), 0.5);
        assert!(st.borders.right.is_none());
    }

    #[test]
    fn a_width_changes_only_the_side_picked() {
        let (mut d, mut st) = dialog_state();
        changed(&mut st, &mut d, "p_box");
        select_line(&mut st, &mut d, RIGHT);
        pick_width(&mut st, &mut d, 8);
        assert_eq!(st.borders.right.points(), 6.0);
        assert_eq!(st.borders.top.points(), 1.0);
        assert_eq!(st.borders.left.points(), 1.0);
    }

    #[test]
    fn custom_widths_are_read_as_points_and_ignored_when_not_a_width() {
        let (mut d, mut st) = dialog_state();
        click(&mut st, &mut d, "bottom", true);
        pick_width(&mut st, &mut d, CUSTOM);
        assert!(!d.is_hidden("width_custom"));
        d.set_field("width_custom", "1.25");
        changed(&mut st, &mut d, "width_custom");
        assert_eq!(st.borders.bottom.points(), 1.25);
        d.set_field("width_custom", "x");
        changed(&mut st, &mut d, "width_custom");
        assert_eq!(st.borders.bottom.points(), 1.25);
        d.set_field("width_custom", "13 pt");
        changed(&mut st, &mut d, "width_custom");
        assert_eq!(
            st.borders.bottom.points(),
            1.25,
            "wider than a file can hold"
        );
        pick_width(&mut st, &mut d, 3);
        assert!(d.is_hidden("width_custom"));
        assert_eq!(st.borders.bottom.points(), 1.0);
    }

    #[test]
    fn ok_refuses_a_custom_width_that_is_not_a_width() {
        let mut view = DocView::new(Document::new(), "Test".to_string());
        let (mut d, mut st) = border(&view);
        click(&mut st, &mut d, "bottom", true);
        pick_width(&mut st, &mut d, CUSTOM);
        // Typed a key at a time: "2" is read, "20" is past 12 pt.
        for text in ["2", "20"] {
            d.set_field("width_custom", text);
            changed(&mut st, &mut d, "width_custom");
        }
        assert!(!apply(&st, &d, &mut view));
        assert_eq!(
            refusal(&st, &d).as_deref(),
            Some("The line width must be from 1/8 pt to 12 pt.")
        );
        assert!(view.doc.main.paras[0].pap.borders.bottom.is_none());
        assert_eq!(view.doc.undo_label(), None);
        for text in ["", "x", "0", "-1 pt", "\u{0662} pt"] {
            d.set_field("width_custom", text);
            changed(&mut st, &mut d, "width_custom");
            assert!(!apply(&st, &d, &mut view), "{text:?}");
        }
        // A width it can read is applied as typed.
        d.set_field("width_custom", "12");
        changed(&mut st, &mut d, "width_custom");
        assert_eq!(refusal(&st, &d), None);
        assert!(apply(&st, &d, &mut view));
        assert_eq!(view.doc.main.paras[0].pap.borders.bottom.points(), 12.0);
    }

    #[test]
    fn choosing_a_line_shows_its_shape_and_width() {
        let mut doc = Document::new();
        let line = &mut doc.main.paras[0].pap.borders.top;
        line.style = BorderStyle::Double;
        line.set_width(20);
        let view = DocView::new(doc, "Test".into());
        let (mut d, mut st) = border(&view);
        select_line(&mut st, &mut d, TOP);
        assert_eq!(d.selected("shape"), 4);
        assert_eq!(d.selected("width"), CUSTOM);
        assert!(!d.is_hidden("width_custom"));
        assert_eq!(d.field_text("width_custom"), "2.5 pt");
    }

    #[test]
    fn a_cells_dialog_starts_on_its_lines_width() {
        use quill_core::{Position, StoryId};
        let mut doc = Document::new();
        doc.insert_table(StoryId::Main, Position::new(0, 0), 1, 1, 3000);
        let row = doc
            .main
            .paras
            .iter_mut()
            .find_map(|p| p.row.as_mut())
            .unwrap();
        row.cells[0].borders.top.style = BorderStyle::Single;
        row.cells[0].borders.top.set_width(24);
        let view = DocView::new(doc, "Test".into());
        let (d, st) = border_at(&view, 1);
        assert_eq!(st.width, 24);
        assert_eq!(d.selected("width"), 6);
    }

    #[test]
    fn a_thick_line_keeps_its_thickness_when_the_shape_is_set_to_solid() {
        let mut doc = Document::new();
        doc.main.paras[0].pap.borders.top.style = BorderStyle::Thick;
        let view = DocView::new(doc, "Test".into());
        let (mut d, mut st) = border(&view);
        select_line(&mut st, &mut d, TOP);
        d.set_selected("shape", 1);
        changed(&mut st, &mut d, "shape");
        assert_eq!(st.borders.top.points(), 2.0);
        assert_eq!(st.borders.top, view.current_pap().borders.top);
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
        d.set_selected("shape", 4);
        changed(&mut st, &mut d, "shape");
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
            assert_eq!(cell.diagonal_down.style, BorderStyle::Double);
            assert_eq!(cell.diagonal_down.color, Rgb(0xC02020));
            assert_eq!(cell.diagonal_up, original.diagonal_up);
            assert_eq!(cell.borders, original.borders);
        }
        let (mut d, mut st) = border_at(&view, 1);
        click(&mut st, &mut d, "diagonal_down", false);
        assert!(apply(&st, &d, &mut view));
        assert!(cells(&view).iter().all(|cell| cell.diagonal_down.is_none()));
        view.doc.undo();
        assert_eq!(cells(&view)[1].diagonal_down.style, BorderStyle::Double);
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
        assert!(d.items.iter().any(|i| i.id == "shading_color" && i.unset));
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
        // The box goes round the table: the top row's top lines, and
        // nothing across it.
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[..2], [Rgb(0x3366CC); 2]);
        assert!(
            view.doc
                .main
                .paras
                .iter()
                .filter_map(|p| p.row.as_ref())
                .nth(1)
                .is_some_and(|r| r.cells.iter().all(|c| c.borders.top.is_none()))
        );
        // All puts the lines across it too.
        let (mut d, mut st) = border_at(&view, 2);
        changed(&mut st, &mut d, "p_all");
        set_color(&mut st, &mut d, "line_color", Some(Rgb(0x112233)));
        assert!(apply(&st, &d, &mut view));
        for row in view.doc.main.paras.iter().filter_map(|p| p.row.as_ref()) {
            assert!(
                row.cells
                    .iter()
                    .all(|c| c.borders.top.color == Rgb(0x112233))
            );
            assert!(
                row.cells
                    .iter()
                    .all(|c| c.borders.left.color == Rgb(0x112233))
            );
        }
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

    /// A table of `rows` by `cols` cells, the caret in the first, and its
    /// cells' own lines.
    fn grid(rows: usize, cols: usize) -> DocView {
        use quill_core::{Position, Selection, StoryId};
        let mut doc = Document::new();
        doc.insert_table(StoryId::Main, Position::new(0, 0), rows, cols, 6000);
        let mut view = DocView::new(doc, "Test".into());
        view.set_selection(Selection::caret(Position::new(0, 0)));
        view
    }

    fn cells(view: &DocView) -> Vec<Vec<quill_core::props::CellProps>> {
        view.doc
            .main
            .paras
            .iter()
            .filter_map(|p| p.row.as_ref())
            .map(|r| r.cells.clone())
            .collect()
    }

    #[test]
    fn inside_lines_are_offered_only_where_cells_have_something_between_them() {
        let view = grid(2, 3);
        let (d, _) = border_at(&view, 2);
        assert!(!d.is_hidden("inner_h") && !d.is_hidden("inner_v") && !d.is_hidden("p_all"));
        let (d, _) = border_at(&view, 1);
        assert!(d.is_hidden("inner_h") && d.is_hidden("inner_v") && d.is_hidden("p_all"));
        let (d, _) = border(&view);
        assert!(d.is_hidden("inner_h") && d.is_hidden("p_all"));
        let view = grid(1, 3);
        let (d, _) = border_at(&view, 2);
        assert!(d.is_hidden("inner_h") && !d.is_hidden("inner_v"));
    }

    #[test]
    fn box_draws_round_the_block_and_all_draws_across_it() {
        let mut view = grid(2, 2);
        let (mut d, mut st) = border_at(&view, 2);
        changed(&mut st, &mut d, "p_box");
        assert!(apply(&st, &d, &mut view));
        let c = cells(&view);
        assert!(!c[0][0].borders.top.is_none() && !c[0][0].borders.left.is_none());
        assert!(c[0][0].borders.right.is_none() && c[0][0].borders.bottom.is_none());
        assert!(!c[1][1].borders.right.is_none() && !c[1][1].borders.bottom.is_none());
        let (mut d, mut st) = border_at(&view, 2);
        assert!(d.is_on("p_box") && !d.is_on("p_all"));
        changed(&mut st, &mut d, "p_all");
        assert!(d.is_on("p_all"));
        assert!(apply(&st, &d, &mut view));
        assert!(
            cells(&view)
                .iter()
                .flatten()
                .all(|c| !c.borders.top.is_none() && !c.borders.right.is_none())
        );
    }

    #[test]
    fn a_width_for_the_inside_lines_leaves_the_outer_lines_alone() {
        let mut view = grid(2, 2);
        let (mut d, mut st) = border_at(&view, 2);
        changed(&mut st, &mut d, "p_all");
        assert!(apply(&st, &d, &mut view));
        let (mut d, mut st) = border_at(&view, 2);
        click(&mut st, &mut d, "inner_v", true);
        // Already drawn: the click turned it off, so turn it on again at 3 pt.
        click(&mut st, &mut d, "inner_v", true);
        pick_width(&mut st, &mut d, 6);
        assert!(apply(&st, &d, &mut view));
        let c = cells(&view);
        // The line down the middle is 3 points from both cells.
        assert_eq!(c[0][0].borders.right.points(), 3.0);
        assert_eq!(c[0][1].borders.left.points(), 3.0);
        assert_eq!(c[1][0].borders.right.points(), 3.0);
        // The lines round the block and across it are as they were.
        assert_eq!(c[0][0].borders.left.points(), 1.0);
        assert_eq!(c[0][1].borders.right.points(), 1.0);
        assert_eq!(c[0][0].borders.bottom.points(), 1.0);
        assert_eq!(c[0][0].borders.top.points(), 1.0);
    }

    #[test]
    fn lines_that_differ_from_cell_to_cell_show_as_mixed_and_one_click_evens_them() {
        use quill_core::{Position, Selection};
        let mut view = grid(1, 3);
        let doc = &mut view.doc;
        let row = doc
            .main
            .paras
            .iter_mut()
            .find_map(|p| p.row.as_mut())
            .unwrap();
        row.cells[0].borders.top.style = BorderStyle::Single;
        row.cells[2].borders.top.style = BorderStyle::Double;
        view.set_selection(Selection::new(Position::new(0, 0), Position::new(2, 0)));
        let (mut d, mut st) = border_at(&view, 2);
        assert_eq!(d.check3_state("top"), None, "the top line differs");
        assert!(d.check3_state("bottom").is_some());
        // Clicking it makes it one line all along.
        click(&mut st, &mut d, "top", true);
        assert_eq!(d.check3_state("top"), Some(true));
        assert!(apply(&st, &d, &mut view));
        let top = cells(&view)[0]
            .iter()
            .map(|c| c.borders.top)
            .collect::<Vec<_>>();
        assert!(top.iter().all(|l| *l == top[0] && !l.is_none()), "{top:?}");
    }

    #[test]
    fn lists_show_mixed_while_the_lines_differ() {
        let mut doc = Document::new();
        let borders = &mut doc.main.paras[0].pap.borders;
        borders.top.style = BorderStyle::Double;
        borders.bottom.style = BorderStyle::Single;
        borders.bottom.set_width(24);
        let mut view = DocView::new(doc, "Test".into());
        let before = view.current_pap().borders;
        let (mut d, mut st) = border(&view);
        assert_eq!(d.selected_text("shape"), "Mixed");
        assert_eq!(d.selected_text("width"), "Mixed");
        // Choosing Mixed, where a platform lists it, changes nothing.
        changed(&mut st, &mut d, "shape");
        changed(&mut st, &mut d, "width");
        assert!(apply(&st, &d, &mut view));
        assert_eq!(view.current_pap().borders, before);
        // A shape goes on both lines; their widths still differ.
        d.set_selected("shape", 2);
        changed(&mut st, &mut d, "shape");
        assert_eq!(d.selected_text("shape"), "Dotted");
        assert_eq!(d.selected_text("width"), "Mixed");
        pick_width(&mut st, &mut d, 6);
        assert_eq!(d.selected_text("width"), "3 pt");
    }

    #[test]
    fn a_line_that_differs_along_its_length_shows_mixed_in_the_lists_it_differs_in() {
        use quill_core::{Position, Selection};
        let mut view = grid(1, 3);
        let row = view
            .doc
            .main
            .paras
            .iter_mut()
            .find_map(|p| p.row.as_mut())
            .unwrap();
        for cell in &mut row.cells {
            cell.borders.top.style = BorderStyle::Single;
        }
        row.cells[2].borders.top.set_width(24);
        view.set_selection(Selection::new(Position::new(0, 0), Position::new(2, 0)));
        let (mut d, mut st) = border_at(&view, 2);
        assert_eq!(d.selected_text("shape"), "Solid");
        assert_eq!(d.selected_text("width"), "Mixed");
        click(&mut st, &mut d, "top", true);
        assert_ne!(d.selected_text("width"), "Mixed");
    }

    #[test]
    fn a_dialog_that_changes_nothing_leaves_each_cells_lines_as_they_were() {
        let mut view = grid(2, 2);
        let row = view
            .doc
            .main
            .paras
            .iter_mut()
            .find_map(|p| p.row.as_mut())
            .unwrap();
        row.cells[1].borders.left.style = BorderStyle::Double;
        row.cells[1].borders.left.set_width(20);
        let before = cells(&view);
        let (d, st) = border_at(&view, 2);
        assert!(apply(&st, &d, &mut view));
        assert_eq!(cells(&view), before);
    }

    #[test]
    fn a_dashed_line_can_be_chosen_and_keeps_its_width() {
        let view = grid(1, 1);
        let (mut d, mut st) = border_at(&view, 1);
        click(&mut st, &mut d, "top", true);
        d.set_selected("shape", 3);
        changed(&mut st, &mut d, "shape");
        pick_width(&mut st, &mut d, 6);
        assert_eq!(st.borders.top.style, BorderStyle::Dashed);
        assert_eq!(st.borders.top.points(), 3.0);
        assert_eq!(shape_index(BorderStyle::Dashed), 3);
    }

    #[test]
    fn every_thin_thick_line_can_be_chosen_and_shows_its_picture() {
        let view = grid(1, 1);
        let (mut d, mut st) = border_at(&view, 1);
        let shapes = d
            .items
            .iter()
            .find(|i| i.id == "shape")
            .map(|i| i.line_shapes.clone())
            .unwrap();
        assert_eq!(shapes, shape_styles());
        for style in BorderStyle::THIN_THICK {
            click(&mut st, &mut d, "top", true);
            d.set_selected("shape", shape_index(style));
            changed(&mut st, &mut d, "shape");
            pick_width(&mut st, &mut d, 6);
            assert_eq!(st.borders.top.style, style);
            assert_eq!(st.borders.top.eighths(), 24, "{style:?} names 3 pt");
        }
        #[cfg(target_os = "macos")]
        assert!(crate::mac_dialog::supported(&d));
    }

    #[test]
    fn hostile_width_and_space_text_never_leaves_the_allowed_range() {
        let hostile = [
            "-1",
            "0",
            "0.01",
            "12",
            "12.1",
            "96",
            "1e9",
            "NaN",
            "inf",
            "-inf",
            "999999 in",
            "1.2.3",
            "--1",
            "1 2",
            "12 parsecs",
            "\u{663}",
            "%",
            "\0",
            "   ",
            "",
            "9223372036854775808",
        ];
        for text in hostile {
            let (mut d, mut st) = dialog_state();
            click(&mut st, &mut d, "bottom", true);
            pick_width(&mut st, &mut d, CUSTOM);
            let start = st.borders.bottom.width;
            d.set_field("width_custom", text);
            changed(&mut st, &mut d, "width_custom");
            let w = st.borders.bottom.width;
            assert!(
                w == start || (1..=BorderLine::MAX_WIDTH).contains(&w),
                "{text:?} gave width {w}"
            );

            let (mut d, st) = dialog_state();
            let mut view = DocView::new(Document::new(), "Test".to_string());
            let mut st = st;
            click(&mut st, &mut d, "bottom", true);
            d.set_field("space", text);
            if apply(&st, &d, &mut view) {
                let line = view.doc.main.paras[0].pap.borders.bottom;
                assert!(
                    (0..=quill_core::limits::MAX_LENGTH).contains(&line.space),
                    "{text:?} gave space {}",
                    line.space
                );
            }
        }
    }

    #[test]
    fn a_from_text_distance_past_the_limit_is_refused_with_the_limit_named() {
        for (text, cap) in [
            ("23 in", "22 in"),
            ("500", "22 in"),
            ("50000", "22 in"),
            ("-1", "22 in"),
            ("abc", "22 in"),
            ("5000 pt", "1584 pt"),
            ("99 cm", "55.88 cm"),
            ("999 mm", "558.8 mm"),
        ] {
            // The range as the unit typed states it.
            let (mut d, mut st) = dialog_state();
            click(&mut st, &mut d, "bottom", true);
            d.set_field("space", text);
            let mut view = DocView::new(Document::new(), "Test".to_string());
            assert!(!apply(&st, &d, &mut view), "{text:?} was applied");
            let why = refusal(&st, &d).unwrap_or_default();
            assert!(why.ends_with(&format!("{cap}.")), "{text:?}: {why}");
        }
        let (mut d, mut st) = dialog_state();
        click(&mut st, &mut d, "bottom", true);
        d.set_field("space", "0.1 in");
        assert_eq!(refusal(&st, &d), None);
    }
}
