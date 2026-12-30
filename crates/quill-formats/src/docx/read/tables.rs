//! Tables: rows, cells, and what table styles give them by position.

use super::formatting::{read_border, read_borders, read_shading};
use super::{Reader, twips_or, wrapped};
use crate::docx::cells::Under;
use crate::docx::word_settings::{self, Place};
use crate::report as notes;
use crate::xml::Element;
use quill_core::para::{Mark, Paragraph};
use quill_core::props::{Align, BorderLine, Borders, CellProps, CharProps, RowHeight, RowProps};
use std::collections::HashSet;
use std::sync::Arc;

/// The most cells a row keeps, as the ODT and HTML readers do. Word itself
/// stops at 63; past this the text joins the row's last cell.
const MAX_ROW_CELLS: usize = 255;

/// Borders over `was`, the style's or the paragraph's so far: each side
/// the element names replaces that side, as in Word, and the others stay.
/// Where a cell is in its table.
#[derive(Clone, Copy, Debug)]
pub(super) struct CellAt {
    row: usize,
    rows: usize,
    col: usize,
    cols: usize,
    /// Whether the row has cell spacing, which gives every cell a box of
    /// its own.
    spaced: bool,
}

#[derive(Clone, Debug)]
pub(super) struct StyleLayer {
    pub(super) owner: Arc<Element>,
    child: Option<usize>,
}

impl StyleLayer {
    pub(super) fn element(&self) -> &Element {
        match self.child {
            None => &self.owner,
            Some(index) => match &self.owner.children[index] {
                crate::xml::Node::Element(element) => element,
                crate::xml::Node::Text(_) => unreachable!(),
            },
        }
    }
}

/// A table's w:tblLook: which of its style's special rows and columns
/// it shows.
#[derive(Clone, Copy, Debug)]
struct Look {
    first_row: bool,
    last_row: bool,
    first_col: bool,
    last_col: bool,
    h_bands: bool,
    v_bands: bool,
}

impl Look {
    fn read(e: Option<&Element>) -> Look {
        // Word's own default: header row, first column and row banding.
        let mut look = Look {
            first_row: true,
            last_row: false,
            first_col: true,
            last_col: false,
            h_bands: true,
            v_bands: false,
        };
        let Some(e) = e else {
            return look;
        };
        // Older files give the flags as one hexadecimal number.
        if let Some(v) = e.attr("val").and_then(|v| u32::from_str_radix(v, 16).ok()) {
            look.first_row = v & 0x20 != 0;
            look.last_row = v & 0x40 != 0;
            look.first_col = v & 0x80 != 0;
            look.last_col = v & 0x100 != 0;
            look.h_bands = v & 0x200 == 0;
            look.v_bands = v & 0x400 == 0;
        }
        let flag = |name: &str, was: bool| e.attr(name).map_or(was, |v| v == "1" || v == "true");
        look.first_row = flag("firstRow", look.first_row);
        look.last_row = flag("lastRow", look.last_row);
        look.first_col = flag("firstColumn", look.first_col);
        look.last_col = flag("lastColumn", look.last_col);
        look.h_bands = !flag("noHBand", !look.h_bands);
        look.v_bands = !flag("noVBand", !look.v_bands);
        look
    }

    /// The style's special formats that apply to the cell at `at`, in the
    /// order Word applies them, later ones winning.
    fn conditions(&self, at: CellAt, band_rows: usize, band_cols: usize) -> Vec<&'static str> {
        let first_row = self.first_row && at.row == 0;
        let last_row = self.last_row && at.row + 1 == at.rows;
        let first_col = self.first_col && at.col == 0;
        let last_col = self.last_col && at.col + 1 == at.cols;
        let mut out = vec!["wholeTable"];
        if self.v_bands && !first_col && !last_col {
            let k = at.col - usize::from(self.first_col);
            out.push(if (k / band_cols).is_multiple_of(2) {
                "band1Vert"
            } else {
                "band2Vert"
            });
        }
        if self.h_bands && !first_row && !last_row {
            let k = at.row - usize::from(self.first_row);
            out.push(if (k / band_rows).is_multiple_of(2) {
                "band1Horz"
            } else {
                "band2Horz"
            });
        }
        for (on, name) in [
            (first_col, "firstCol"),
            (last_col, "lastCol"),
            (first_row, "firstRow"),
            (last_row, "lastRow"),
            (first_row && last_col, "neCell"),
            (first_row && first_col, "nwCell"),
            (last_row && last_col, "seCell"),
            (last_row && first_col, "swCell"),
        ] {
            if on {
                out.push(name);
            }
        }
        out
    }
}

/// The parts of a table style (its chain, base first) that apply to a
/// cell: each style's whole-table settings, then each condition's, in
/// order.
pub(super) fn style_layers(chain: &[Arc<Element>], conditions: &[&str]) -> Vec<StyleLayer> {
    let mut out: Vec<StyleLayer> = chain
        .iter()
        .map(|owner| StyleLayer {
            owner: owner.clone(),
            child: None,
        })
        .collect();
    for cond in conditions {
        for s in chain {
            for (index, child) in s.children.iter().enumerate() {
                if let crate::xml::Node::Element(element) = child
                    && element.name == "tblStylePr"
                    && element.attr("type") == Some(cond)
                {
                    out.push(StyleLayer {
                        owner: s.clone(),
                        child: Some(index),
                    });
                }
            }
        }
    }
    out
}

/// A table's outside and inside borders (w:tblBorders).
#[derive(Clone, Copy, Debug, Default)]
struct TableBorders {
    top: BorderLine,
    bottom: BorderLine,
    left: BorderLine,
    right: BorderLine,
    inside_h: BorderLine,
    inside_v: BorderLine,
}

impl TableBorders {
    /// Take each side `e` gives; the sides it leaves out stay.
    fn overlay(&mut self, e: &Element) {
        for (names, side) in [
            (&["top"][..], &mut self.top),
            (&["bottom"], &mut self.bottom),
            (&["left", "start"], &mut self.left),
            (&["right", "end"], &mut self.right),
            (&["insideH"], &mut self.inside_h),
            (&["insideV"], &mut self.inside_v),
        ] {
            if let Some(b) = names.iter().find_map(|n| e.child(n)) {
                *side = read_border(b).0;
            }
        }
    }

    /// The table's outside lines, drawn round its cells when they have
    /// spacing.
    fn outline(&self) -> Borders {
        Borders {
            top: self.top,
            bottom: self.bottom,
            left: self.left,
            right: self.right,
            ..Borders::default()
        }
    }

    /// The borders of the cell at `at`: the table's outside edges on the
    /// outside, its inside lines between cells.
    fn for_cell(&self, at: CellAt) -> Borders {
        // With cell spacing the outside lines go round the table, apart
        // from its cells, and each cell is boxed in the inside lines.
        let pick = |outer: bool, edge: BorderLine, inside: BorderLine| {
            if outer && !at.spaced { edge } else { inside }
        };
        Borders {
            top: pick(at.row == 0, self.top, self.inside_h),
            bottom: pick(at.row + 1 == at.rows, self.bottom, self.inside_h),
            left: pick(at.col == 0, self.left, self.inside_v),
            right: pick(at.col + 1 == at.cols, self.right, self.inside_v),
            ..Borders::default()
        }
    }
}

/// A cell's w:tcBorders over `was`. In a table style's special rows and
/// columns, insideH and insideV give the lines between that part's cells.
fn cell_borders(e: &Element, was: &Borders, at: CellAt) -> Borders {
    let mut b = read_borders(e, was);
    if let Some(h) = e.child("insideH") {
        let line = read_border(h).0;
        if at.row > 0 && e.child("top").is_none() {
            b.top = line;
        }
        if at.row + 1 < at.rows && e.child("bottom").is_none() {
            b.bottom = line;
        }
    }
    if let Some(v) = e.child("insideV") {
        let line = read_border(v).0;
        if at.col > 0 && e.child("left").or_else(|| e.child("start")).is_none() {
            b.left = line;
        }
        if at.col + 1 < at.cols && e.child("right").or_else(|| e.child("end")).is_none() {
            b.right = line;
        }
    }
    b
}

/// The height w:trHeight in a row's properties gives it.
fn row_height(trpr: Option<&Element>) -> RowHeight {
    let Some(h) = trpr.and_then(|p| p.child("trHeight")) else {
        return RowHeight::Auto;
    };
    let v = twips_or(h, "val", 0);
    match h.attr("hRule") {
        Some("exact") => RowHeight::Exactly(v),
        Some("auto") => RowHeight::Auto,
        _ if v > 0 => RowHeight::AtLeast(v),
        _ => RowHeight::Auto,
    }
}

/// Whether the row itself was put in or taken out with changes tracked.
fn is_tracked_row(tr: &Element) -> bool {
    let mut props = tr.children_named("trPr").flat_map(Element::elements);
    props.any(|e| matches!(e.name.as_str(), "ins" | "del"))
}

/// Whether the cell `tc` is one of the grid, with paragraphs alone in it: merged
/// with no other, not tracked, and with no table in it.
fn is_ordinary(tc: &Element) -> bool {
    let mut props = tc.children_named("tcPr").flat_map(Element::elements);
    let is_merged = props.any(|e| match e.name.as_str() {
        "gridSpan" => e.int("val") != Some(1),
        "vMerge" | "hMerge" | "cellIns" | "cellDel" | "cellMerge" => true,
        _ => false,
    });
    !is_merged && wrapped(tc, "tbl").is_empty()
}

/// The cells of `tbl` with paragraphs that are as any in the text: ordinary ones,
/// with nothing around them or their rows.
fn plain_cells(tbl: &Element) -> HashSet<*const Element> {
    let rows = tbl.children_named("tr").filter(|tr| !is_tracked_row(tr));
    // The cells past the most that Quill keeps are joined to the last.
    let rows = rows.filter(|tr| wrapped(tr, "tc").len() <= MAX_ROW_CELLS);
    let cells = rows.flat_map(|tr| tr.children_named("tc"));
    cells
        .filter(|tc| is_ordinary(tc))
        .map(std::ptr::from_ref)
        .collect()
}

/// The rows of `tbl` that hold any cells. The others are not read, so they
/// count neither as its first row nor as its last.
fn rows_with_cells(tbl: &Element) -> Vec<&Element> {
    let mut rows = wrapped(tbl, "tr");
    rows.retain(|tr| !wrapped(tr, "tc").is_empty());
    rows
}

impl Reader<'_, '_> {
    /// What the parts `layers` of a table style put under the styles of the
    /// paragraphs in a cell, by its number in `unders`.
    fn table_style_under(&mut self, layers: Vec<StyleLayer>) -> Option<usize> {
        if layers.is_empty() {
            return None;
        }
        let defaults = self.defaults.clone();
        let mut table = defaults.clone();
        for layer in layers {
            let layer = layer.element();
            if let Some(p) = layer.child("pPr") {
                self.apply_ppr(p, &mut table.0);
            }
            if let Some(r) = layer.child("rPr") {
                self.apply_rpr(r, &mut table.1);
            }
        }
        let under = Under { defaults, table };
        let known = self.unders.iter().rposition(|known| *known == under);
        Some(known.unwrap_or_else(|| {
            self.unders.push(under);
            self.unders.len() - 1
        }))
    }

    /// Reads the table `tbl`, which `is_direct` says is in the body itself.
    pub(super) fn read_table(&mut self, tbl: &Element, is_direct: bool, out: &mut Vec<Paragraph>) {
        if self.table_depth >= quill_core::limits::MAX_TABLE_LEVEL {
            self.report.note(notes::NESTED_TABLES);
            // Past the depth Quill keeps, the inner table's text stays as
            // paragraphs of the cell it is in.
            for tr in wrapped(tbl, "tr") {
                for tc in wrapped(tr, "tc") {
                    self.read_block(tc, out, true);
                }
            }
            return;
        }
        if is_direct && self.reads_fields {
            self.plain_cells = plain_cells(tbl);
        }
        self.table_depth += 1;
        let table = self.table_settings(tbl);
        for (r, tr) in rows_with_cells(tbl).into_iter().enumerate() {
            if self.budget.full() {
                break;
            }
            self.read_row(&table, r, tr, out);
        }
        if is_direct {
            self.plain_cells.clear();
        }
        self.table_depth -= 1;
    }

    /// The table's own settings, shared by its rows.
    fn table_settings(&self, tbl: &Element) -> TableSettings {
        let tblpr = tbl.child("tblPr");
        // Its table style, or the document's default one.
        let chain: Arc<[Arc<Element>]> = tblpr
            .and_then(|p| p.child("tblStyle"))
            .and_then(|s| s.attr("val"))
            .map(str::to_string)
            .or_else(|| self.default_table_style.clone())
            .and_then(|id| self.table_styles.get(&id))
            .cloned()
            .unwrap_or_default();
        let look = Look::read(tblpr.and_then(|p| p.child("tblLook")));
        let band_rows = chain
            .iter()
            .rev()
            .find_map(|s| s.child("tblPr")?.child("tblStyleRowBandSize")?.int("val"))
            .unwrap_or(1)
            .max(1) as usize;
        let band_cols = chain
            .iter()
            .rev()
            .find_map(|s| s.child("tblPr")?.child("tblStyleColBandSize")?.int("val"))
            .unwrap_or(1)
            .max(1) as usize;
        // The table's borders: the style's, then its own, side by side.
        let mut edges = TableBorders::default();
        for pr in chain.iter().filter_map(|s| s.child("tblPr")).chain(tblpr) {
            if let Some(b) = pr.child("tblBorders") {
                edges.overlay(b);
            }
        }
        let n_rows = rows_with_cells(tbl).len();
        let grid: Vec<i32> = tbl
            .child("tblGrid")
            .map(|g| {
                g.children_named("gridCol")
                    .map(|c| twips_or(c, "w", 0))
                    .collect()
            })
            .unwrap_or_default();
        let margins = chain
            .iter()
            .filter_map(|s| s.child("tblPr"))
            .chain(tblpr)
            .fold((115, 115, 0, 0), |m, pr| cell_gap(Some(pr), m));
        // Room above and below the table: Word has none, so Quill's own
        // attributes on the table's properties carry it.
        let space_before = tblpr.and_then(|p| p.int("spaceBefore")).unwrap_or(0).max(0);
        let space_after = tblpr.and_then(|p| p.int("spaceAfter")).unwrap_or(0).max(0);
        let ind = tblpr
            .and_then(|p| p.child("tblInd"))
            .map(|i| twips_or(i, "w", 0))
            .unwrap_or(0);
        let align = match tblpr
            .and_then(|p| p.child("jc"))
            .and_then(|j| j.attr("val"))
        {
            Some("center") => Align::Center,
            Some("right") | Some("end") => Align::Right,
            _ => Align::Left,
        };
        let cell_spacing = chain
            .iter()
            .filter_map(|s| s.child("tblPr"))
            .chain(tblpr)
            .filter_map(|pr| cell_spacing_in(Some(pr)))
            .next_back()
            .unwrap_or(0);
        TableSettings {
            chain,
            look,
            band_rows,
            band_cols,
            edges,
            grid,
            n_rows,
            margins,
            space_before,
            space_after,
            ind,
            align,
            alt: table_alt(tblpr),
            float: table_float(tblpr),
            cell_spacing,
            word: tblpr.map_or(0, |p| word_settings::read(Place::Table, p, 0)),
        }
    }

    /// Reads row `r` of a table: its cells, then the paragraph that ends the
    /// row and carries the row's settings. A row with no cells is left out,
    /// as the other readers do: a table row must have at least one.
    fn read_row(&mut self, t: &TableSettings, r: usize, tr: &Element, out: &mut Vec<Paragraph>) {
        let row_start = out.len();
        let tcs = wrapped(tr, "tc");
        if tcs.is_empty() {
            return;
        }
        let trpr = tr.child("trPr");
        let repeat_header = trpr
            .and_then(|p| p.child("tblHeader"))
            .is_some_and(Element::on);
        let keep_whole = trpr
            .and_then(|p| p.child("cantSplit"))
            .is_some_and(Element::on);
        if trpr.and_then(|p| p.child("cnfStyle")).is_some() {
            self.report.note(notes::TABLE_CONDITIONS);
        }
        // A row's own spacing, in its exceptions or its properties, over
        // the table's.
        let cell_spacing = cell_spacing_in(trpr)
            .or_else(|| cell_spacing_in(tr.child("tblPrEx")))
            .unwrap_or(t.cell_spacing);
        let (left, right, pad_top, pad_bottom) = cell_gap(tr.child("tblPrEx"), t.margins);
        let gap = (i64::from(left) + i64::from(right)).clamp(0, i32::MAX as i64) as i32;
        // A row can start further in than the table, skipping columns.
        let before = trpr
            .and_then(|p| p.child("gridBefore"))
            .and_then(|g| g.int("val"))
            .unwrap_or(0)
            .max(0) as usize;
        let skipped: i64 = t.grid.iter().take(before).map(|&n| i64::from(n)).sum();
        let align = match trpr.and_then(|p| p.child("jc")).and_then(|j| j.attr("val")) {
            Some("center") => Align::Center,
            Some("right") | Some("end") => Align::Right,
            Some(_) => Align::Left,
            None => t.align,
        };
        // A centered or right-aligned row's own indent, kept for when
        // it is aligned left again.
        let own_ind = tr
            .child("tblPrEx")
            .and_then(|p| p.child("tblInd"))
            .map(|i| twips_or(i, "w", 0));
        let indent = match (align, own_ind) {
            (Align::Left, _) => i64::from(t.ind) + skipped + i64::from(gap / 2),
            (_, Some(i)) => i64::from(i) + i64::from(gap / 2),
            _ => i64::from(t.ind) + i64::from(gap / 2),
        }
        .clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        let (mut cells, row_chp) = self.read_cells(t, r, tcs, before, cell_spacing > 0, out);
        if cells.is_empty() {
            // The budget was full before the first cell: nothing to end.
            return;
        }
        let height = row_height(trpr);
        // Cells with no width share the text column. Margins too wide for
        // the page leave none; they are held in bounds only after reading.
        let text_width = self
            .doc
            .props
            .text_width()
            .max(quill_core::limits::MIN_TEXT);
        let n = cells.len().max(1) as i32;
        for c in &mut cells {
            if c.width <= 0 {
                c.width = text_width / n;
            }
        }
        let n = self.doc.styles.get(0);
        let mut row_end = Paragraph::new(n.pap.clone(), row_chp);
        row_end.pap.set_level(self.table_depth);
        // A row whose cells are all in one frame ends in it too: a
        // .docx row end has no paragraph settings to say so.
        let cells_frame = out.get(row_start).and_then(|p| p.pap.frame);
        if out[row_start..].iter().all(|p| p.pap.frame == cells_frame) {
            row_end.pap.frame = cells_frame;
        }
        row_end.mark = Mark::RowEnd;
        self.budget.add_paragraph(&row_end);
        row_end.row = Some(Box::new(RowProps {
            repeat_header,
            cells,
            gap,
            // tblInd is the cell edge; the original measures to the text.
            indent,
            height,
            align,
            spacing: quill_core::props::TableSpacing {
                pad_top: pad_top.max(0),
                pad_bottom: pad_bottom.max(0),
                before: if r == 0 { t.space_before } else { 0 },
                after: if r + 1 == t.n_rows { t.space_after } else { 0 },
            },
            keep_whole,
            alt: if r == 0 { t.alt.clone() } else { None },
            float: t.float,
            cell_spacing,
            outline: if cell_spacing > 0 {
                t.edges.outline()
            } else {
                Borders::default()
            },
            word: trpr.map_or(0, |p| word_settings::read(Place::Row, p, 0)),
            table_word: t.word,
        }));
        out.push(row_end);
    }

    /// Reads the cells of row `r`, the first in grid column `col`: what each
    /// is like, and the formatting of the row's end.
    fn read_cells(
        &mut self,
        t: &TableSettings,
        r: usize,
        tcs: Vec<&Element>,
        mut col: usize,
        spaced: bool,
        out: &mut Vec<Paragraph>,
    ) -> (Vec<CellProps>, CharProps) {
        let n_cells = tcs.len().min(MAX_ROW_CELLS);
        let mut row_chp = self.doc.styles.get(0).chp;
        let mut cells = Vec::new();
        let mut merging = false;
        for (c, tc) in tcs.into_iter().enumerate() {
            // Each cell adds a paragraph even when empty, so a full budget
            // stops the row as it stops the table.
            if self.budget.full() {
                break;
            }
            let at = CellAt {
                row: r,
                rows: t.n_rows,
                col: c.min(MAX_ROW_CELLS - 1),
                cols: n_cells,
                spaced,
            };
            let end_of_last = out.len().checked_sub(1);
            let (cell, mark_chp) = self.read_cell(t, at, tc, &mut col, out);
            let merge = tc.child("tcPr").and_then(|p| p.child("hMerge"));
            let goes_on = merge.is_some_and(|m| m.attr("val") != Some("restart"));
            merging = merge.is_some() && (merging || !goes_on);
            if let (true, true, Some(i), Some(last)) =
                (merging, goes_on, end_of_last, cells.last_mut())
            {
                if join_cell(last, &cell, i + 1, out) {
                    row_chp = mark_chp;
                }
                let paras = out.len();
                self.origins.retain(|origin| origin.para < paras);
                continue;
            }
            // The row's end looks like the end of its last cell.
            row_chp = mark_chp;
            if c < MAX_ROW_CELLS {
                cells.push(cell);
            } else if let Some(i) = end_of_last {
                // The last cell kept goes on through this one's text.
                self.report.note(notes::WIDE_ROWS);
                out[i].mark = Mark::Paragraph;
            }
        }
        (cells, row_chp)
    }

    /// Reads the cell `tc` at `at`, adding its paragraphs to `out`. `col` is
    /// the grid column it starts in, and moves past the columns it spans.
    /// Returns the cell's settings and the character look of its last
    /// paragraph mark, which the row end takes.
    fn read_cell(
        &mut self,
        t: &TableSettings,
        at: CellAt,
        tc: &Element,
        col: &mut usize,
        out: &mut Vec<Paragraph>,
    ) -> (CellProps, CharProps) {
        let start = out.len();
        let layers = style_layers(&t.chain, &t.look.conditions(at, t.band_rows, t.band_cols));
        let under = self.table_style_under(layers.clone());
        let held = std::mem::replace(&mut self.cell_under, under);
        self.read_block(tc, out, true);
        self.cell_under = held;
        // A cell ends in a paragraph of its own, even after a table
        // in it.
        if out.len() == start || out.last().is_some_and(|p| p.pap.level() > self.table_depth) {
            let n = self.doc.styles.get(0);
            let mut p = Paragraph::new(n.pap.clone(), n.chp);
            p.pap.set_level(self.table_depth);
            self.budget.add_paragraph(&p);
            out.push(p);
        }
        let last = out.last_mut().unwrap();
        last.mark = Mark::CellEnd;
        let mark_chp = last.mark_chp;
        // The cell's width: its grid columns, else its own width.
        let tcpr = tc.child("tcPr");
        if tcpr.and_then(|p| p.child("cnfStyle")).is_some() {
            self.report.note(notes::TABLE_CONDITIONS);
        }
        let span = tcpr
            .and_then(|p| p.child("gridSpan"))
            .and_then(|g| g.int("val"))
            .unwrap_or(1)
            .max(1) as usize;
        let from_grid = t
            .grid
            .iter()
            .skip(*col)
            .take(span)
            .map(|&n| i64::from(n))
            .sum::<i64>()
            .clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        *col += span;
        let own = tcpr
            .and_then(|p| p.child("tcW"))
            .filter(|w| w.attr("type").is_none_or(|t| t == "dxa"))
            .map(|w| twips_or(w, "w", 0))
            .unwrap_or(0);
        let width = if from_grid > 0 { from_grid } else { own };
        // Borders and shading: the table's edges, then its style's
        // for this cell, then the cell's own.
        let mut borders = t.edges.for_cell(at);
        let mut diagonal_down = BorderLine::default();
        let mut diagonal_up = BorderLine::default();
        let mut shading_color = None;
        let mut valign = quill_core::props::VAlign::Top;
        let mut hide_mark = false;
        let mut word = 0;
        // Word's vertical merge: "restart" starts one, and a
        // vMerge with no value (or "continue") carries it on.
        let vmerge = match tcpr.and_then(|p| p.child("vMerge")).map(|v| v.attr("val")) {
            None => quill_core::props::VMerge::None,
            Some(Some("restart")) => quill_core::props::VMerge::Restart,
            // A table's first row has none above it to carry on, even when
            // another table touches it there.
            Some(_) if at.row == 0 => quill_core::props::VMerge::None,
            Some(_) => quill_core::props::VMerge::Continue,
        };
        for pr in layers
            .iter()
            .filter_map(|l| l.element().child("tcPr"))
            .chain(tcpr)
        {
            if let Some(v) = pr.child("vAlign") {
                valign = match v.attr("val") {
                    Some("center") => quill_core::props::VAlign::Center,
                    Some("bottom") => quill_core::props::VAlign::Bottom,
                    _ => quill_core::props::VAlign::Top,
                };
            }
            if let Some(h) = pr.child("hideMark") {
                hide_mark = h.on();
            }
            word = word_settings::read(Place::Cell, pr, word);
            if pr.child("tcFitText").is_some_and(Element::on) {
                self.report.note(notes::CELL_FIT_TEXT);
            }
            if let Some(b) = pr.child("tcBorders") {
                borders = cell_borders(b, &borders, at);
                for (name, line) in [("tl2br", &mut diagonal_down), ("tr2bl", &mut diagonal_up)] {
                    if let Some(edge) = b.child(name) {
                        *line = read_border(edge).0;
                    }
                }
            }
            if let Some(shd) = pr.child("shd") {
                shading_color = read_shading(shd, &mut self.report);
            }
        }
        // A cell's own margins, over the table's.
        let mut pad = quill_core::CellPad::default();
        if let Some(mar) = tcpr.and_then(|p| p.child("tcMar")) {
            let side = |names: [&str; 2]| {
                mar.child(names[0])
                    .or_else(|| mar.child(names[1]))
                    .map(|c| twips_or(c, "w", 0).max(0))
            };
            pad.left = side(["left", "start"]);
            pad.right = side(["right", "end"]);
            pad.top = side(["top", "top"]);
            pad.bottom = side(["bottom", "bottom"]);
        }
        let mut cell = CellProps {
            pad,
            width,
            borders,
            diagonal_down,
            diagonal_up,
            shading_color,
            valign,
            vmerge,
            hide_mark,
            word,
        };
        cell.word = word_settings::settled_cell(&cell);
        (cell, mark_chp)
    }
}

/// Cells merged across the older way, `w:hMerge`: each is there, and all but
/// the first say they carry it on. `last` takes in `cell`, whose paragraphs
/// are those of `out` from `start`. Empty ones go; text in them is kept,
/// and the answer is whether there was any.
fn join_cell(
    last: &mut CellProps,
    cell: &CellProps,
    start: usize,
    out: &mut Vec<Paragraph>,
) -> bool {
    last.width = last.width.saturating_add(cell.width);
    last.borders.right = cell.borders.right;
    let blank = |p: &Paragraph| p.text.is_empty() && p.mark != Mark::RowEnd;
    let empty = out[start..].iter().all(blank);
    if empty {
        out.truncate(start);
    } else {
        out[start - 1].mark = Mark::Paragraph;
    }
    !empty
}

/// What a table's rows share: its style, borders, grid and margins.
struct TableSettings {
    chain: Arc<[Arc<Element>]>,
    look: Look,
    band_rows: usize,
    band_cols: usize,
    edges: TableBorders,
    grid: Vec<i32>,
    n_rows: usize,
    /// Left, right, top and bottom cell margins, in twips.
    margins: (i32, i32, i32, i32),
    space_before: i32,
    space_after: i32,
    ind: i32,
    align: Align,
    /// The table's title and description.
    alt: Option<Arc<quill_core::props::TableAlt>>,
    float: Option<quill_core::props::TableFloat>,
    /// w:tblCellSpacing, from the table's style and its own settings.
    cell_spacing: i32,
    /// Word's settings for the table that Quill has nothing for.
    word: u32,
}

/// A w:tblCellSpacing in `pr`, in twips: Word writes it in twips only.
fn cell_spacing_in(pr: Option<&Element>) -> Option<i32> {
    let e = pr?.child("tblCellSpacing")?;
    if e.attr("type").is_some_and(|t| t != "dxa") {
        return Some(0);
    }
    Some(twips_or(e, "w", 0).clamp(0, quill_core::props::MAX_CELL_SPACING))
}

/// Where a floating table sits, from its `w:tblpPr`.
fn table_float(tblpr: Option<&Element>) -> Option<quill_core::props::TableFloat> {
    use quill_core::{FrameH, FrameRel, FrameV};
    let x = tblpr?.child("tblpPr")?;
    let rel = |name, default| match x.attr(name) {
        Some("page") => FrameRel::Page,
        Some("margin") => FrameRel::Margin,
        Some("text") => FrameRel::Column,
        _ => default,
    };
    let from = |name| x.int(name).unwrap_or(0).max(0);
    Some(quill_core::props::TableFloat {
        h: match x.attr("tblpXSpec") {
            Some("center") => FrameH::Center,
            Some("right") => FrameH::Right,
            Some("inside") => FrameH::Inside,
            Some("outside") => FrameH::Outside,
            Some(_) => FrameH::Left,
            None => x.int("tblpX").map_or(FrameH::Left, FrameH::At),
        },
        h_rel: rel("horzAnchor", FrameRel::Column),
        v: match x.attr("tblpYSpec") {
            Some("center") => FrameV::Center,
            Some("bottom") => FrameV::Bottom,
            Some("inline") => FrameV::InLine,
            Some(_) => FrameV::Top,
            None => FrameV::At(x.int("tblpY").unwrap_or(0)),
        },
        v_rel: rel("vertAnchor", FrameRel::Margin),
        from_text: quill_core::props::Padding {
            left: from("leftFromText"),
            top: from("topFromText"),
            right: from("rightFromText"),
            bottom: from("bottomFromText"),
        },
    })
}

/// The table's alternative text, from its properties.
fn table_alt(tblpr: Option<&Element>) -> Option<Arc<quill_core::props::TableAlt>> {
    let value = |name| {
        tblpr
            .and_then(|p| p.child(name))
            .and_then(|e| e.attr("val"))
            .unwrap_or_default()
            .to_string()
    };
    quill_core::props::TableAlt::new(value("tblCaption"), value("tblDescription"))
}

/// The space between cells: their margins read from `pr`'s `tblCellMar`, by
/// default `default` (Word's 0.08 in a side). A row can set its own.
fn cell_gap(pr: Option<&Element>, default: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    let mar = pr.and_then(|p| p.child("tblCellMar"));
    let side = |names: [&str; 2], default: i32| {
        mar.and_then(|m| m.child(names[0]).or_else(|| m.child(names[1])))
            .map_or(default, |c| twips_or(c, "w", default))
    };
    (
        side(["left", "start"], default.0),
        side(["right", "end"], default.1),
        side(["top", "top"], default.2),
        side(["bottom", "bottom"], default.3),
    )
}
