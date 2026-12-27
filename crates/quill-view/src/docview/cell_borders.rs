//! Putting borders and shading on cells: the lines of a block of cells, its
//! diagonals, and the cells beside it that share an edge with it.

use super::table_edit::{TableSel, table_selection};
use super::{DocView, MAIN};
use quill_core::props::{BorderLine, Borders, Rgb, RowProps};
use quill_core::table;
use std::collections::BTreeSet;

/// Lines, as bits of a set of them.
pub const TOP: u16 = 1;
pub const BOTTOM: u16 = 2;
pub const LEFT: u16 = 4;
pub const RIGHT: u16 = 8;
pub const BETWEEN: u16 = 16;
pub const DOWN: u16 = 32;
pub const UP: u16 = 64;
/// The lines inside a block of cells: across it and down it.
pub const INNER_H: u16 = 128;
pub const INNER_V: u16 = 256;
pub const BOX: u16 = TOP | BOTTOM | LEFT | RIGHT;
pub const INNER: u16 = INNER_H | INNER_V;

pub fn side(b: &mut Borders, bit: u16) -> &mut BorderLine {
    match bit {
        TOP => &mut b.top,
        BOTTOM => &mut b.bottom,
        LEFT => &mut b.left,
        RIGHT => &mut b.right,
        _ => &mut b.between,
    }
}

/// The cells `target` (1 cells, 2 table) puts borders on: the selected
/// cells, or every cell of the table the insertion point is in.
pub fn target_cells(view: &DocView, target: usize) -> Option<TableSel> {
    let mut ts = table_selection(view)?;
    if target == 2 {
        let paras = &view.doc.main.paras;
        // A selected table ends at the start of the paragraph after it, so
        // the table is found from where the selection starts.
        ts.rows = table::table_rows(paras, view.sel.start().para);
        ts.from = 0;
        ts.to = usize::MAX;
    }
    (!ts.rows.is_empty()).then_some(ts)
}

/// What to change about the borders and shading of a block of cells. A line
/// is written only when its bit is in `edited`.
pub struct CellBorders {
    /// The block's four outer lines.
    pub borders: Borders,
    /// The lines across it and down it.
    pub inner: [BorderLine; 2],
    /// The outer and inner lines to write, as bits.
    pub edited: u16,
    pub shadow: Option<bool>,
    /// The new shading, None inside for no color.
    pub shading: Option<Option<Rgb>>,
    /// Down-right and down-left, and which of them to write.
    pub diagonals: [BorderLine; 2],
    pub diagonal_edits: u16,
}

/// Put borders and shading on the cells of `ts`. The block's outer lines
/// go on the cells along its edge, and the lines across and down it between
/// the cells; only lines that were edited are written.
pub fn apply_to_cells(view: &mut DocView, ts: &TableSel, new: &CellBorders) {
    let tw = view.doc.props.text_width();
    // The line to write for each of the block's lines, if it was edited.
    let want = |bit: u16| -> Option<BorderLine> {
        (new.edited & bit != 0).then(|| match bit {
            INNER_H => new.inner[0],
            INNER_V => new.inner[1],
            _ => *side(&mut new.borders.clone(), bit),
        })
    };
    let last_row = ts.rows.len() - 1;
    for (r, row) in ts.rows.iter().enumerate() {
        let mut p = table::row_props(&view.doc.main.paras, row, tw);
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
                if let Some(wanted) = want(bit) {
                    *line = wanted;
                }
            }
            if let Some(shadow) = new.shadow {
                cell.borders.shadow = shadow;
            }
            if let Some(color) = new.shading {
                cell.shading_color = color;
            }
        }
        view.doc.set_row(MAIN, row.end, p);
    }
    if new.diagonal_edits != 0 {
        apply_diagonals(view, ts, new);
    }
    if new.edited & BOX != 0 {
        match_neighbors(view, ts, new);
    }
}

/// A vertical merge draws its diagonals from the top cell. Clear the
/// edited directions on continuation cells so removed lines cannot reappear.
fn apply_diagonals(view: &mut DocView, selection: &TableSel, new: &CellBorders) {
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
                    new.diagonals[direction]
                } else {
                    BorderLine::default()
                }
            };
            if new.diagonal_edits & DOWN != 0 {
                cell.diagonal_down = line(0);
            }
            if new.diagonal_edits & UP != 0 {
                cell.diagonal_up = line(1);
            }
            view.doc.set_row(MAIN, row.end, props);
        }
    }
}

/// Two cells that touch both draw their own line on the shared edge, and the
/// one drawn last wins. So a side that changed is also set on the cell
/// across it, outside the cells being changed, to keep the edge one color.
fn match_neighbors(view: &mut DocView, ts: &TableSel, new: &CellBorders) {
    let b = &new.borders;
    let tw = view.doc.props.text_width();
    let all = table::table_rows(&view.doc.main.paras, ts.rows[0].first);
    let copy = |to: &mut BorderLine, from: BorderLine| {
        to.style = from.style;
        to.color = from.color;
        to.width = from.width;
    };
    // Where each cell of a row starts and ends across the table.
    let spans = |p: &RowProps| -> Vec<(i32, i32)> {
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
        let mut p = table::row_props(&view.doc.main.paras, row, tw);
        let n = p.cells.len();
        let (from, to) = (ts.from.min(n - 1), ts.to.min(n - 1));
        let mut edited = false;
        if from > 0 && new.edited & LEFT != 0 {
            copy(&mut p.cells[from - 1].borders.right, b.left);
            edited = true;
        }
        if to + 1 < n && new.edited & RIGHT != 0 {
            copy(&mut p.cells[to + 1].borders.left, b.right);
            edited = true;
        }
        if edited {
            view.doc.set_row(MAIN, row.end, p);
        }
    }
    // Top of the first row and bottom of the last: the cells across them
    // that share any of the block's width.
    let own = table::row_props(&view.doc.main.paras, &all[first], tw);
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
        let unchanged = new.edited & (if edge == 0 { TOP } else { BOTTOM }) == 0;
        let Some(r) = row.filter(|_| !unchanged) else {
            continue;
        };
        let mut p = table::row_props(&view.doc.main.paras, &all[r], tw);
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
        view.doc.set_row(MAIN, all[r].end, p);
    }
}
