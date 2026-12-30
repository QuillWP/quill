//! Tables: columns, rows and cells, with their repeats and spans.

use super::formatting::{borders, parse_color};
use super::{MAX_COLUMNS, MAX_REPEATED_ROWS, MAX_ROWS_SPANNED, Reader, length};
use crate::report as notes;
use crate::xml::Element;
use quill_core::limits::MAX_LENGTH;
use quill_core::para::{Mark, Paragraph};
use quill_core::props::{Align, CellProps, CharProps, RowHeight, RowProps, Twips};

impl<'a> Reader<'a> {
    /// The rows of table `e` in order, each with whether it is a header row,
    /// which repeats at the top of each page.
    fn table_rows(e: &'a Element, header: bool, out: &mut Vec<(&'a Element, bool)>) {
        for c in e.elements() {
            match c.name.as_str() {
                "table-row" => {
                    let n = c
                        .int("number-rows-repeated")
                        .unwrap_or(1)
                        .clamp(1, MAX_REPEATED_ROWS as i32);
                    for _ in 0..n {
                        if out.len() < 32_767 {
                            out.push((c, header));
                        }
                    }
                }
                "table-header-rows" => Self::table_rows(c, true, out),
                "table-rows" | "table-row-group" => Self::table_rows(c, header, out),
                _ => {}
            }
        }
    }

    fn table_columns(&self, e: &'a Element, out: &mut Vec<(Option<Twips>, Option<f64>)>) {
        for c in e.elements() {
            match c.name.as_str() {
                "table-column" => {
                    let props = c
                        .attr("style-name")
                        .and_then(|s| self.style("table-column", s))
                        .and_then(|s| s.child("table-column-properties"));
                    let width = props.and_then(|p| p.attr("column-width")).and_then(length);
                    let rel = props
                        .and_then(|p| p.attr("rel-column-width"))
                        .and_then(|v| v.trim_end_matches('*').trim().parse::<f64>().ok());
                    let n = c.int("number-columns-repeated").unwrap_or(1).clamp(1, 64);
                    for _ in 0..n {
                        if out.len() < MAX_COLUMNS {
                            out.push((width, rel));
                        }
                    }
                }
                "table-columns" | "table-header-columns" | "table-column-group" => {
                    self.table_columns(c, out)
                }
                _ => {}
            }
        }
    }

    pub(super) fn read_table(&mut self, t: &'a Element, out: &mut Vec<Paragraph>) {
        let mut rows = Vec::new();
        Self::table_rows(t, false, &mut rows);
        if self.table_depth >= quill_core::limits::MAX_TABLE_LEVEL {
            self.report.note(notes::NESTED_TABLES);
            // Past the depth Quill keeps, the inner table's text becomes
            // paragraphs of the cell it is in.
            for (row, _) in rows {
                if !self.budget.table_step() {
                    return;
                }
                for cell in row.children_named("table-cell") {
                    if !self.budget.table_step() {
                        return;
                    }
                    self.read_block(cell, out, true);
                }
            }
            return;
        }
        self.table_depth += 1;
        let mut table = self.table_state(t);
        let start = out.len();
        for (row, header) in rows {
            if !self.budget.table_step() || !self.budget.note_paragraph_count(out.len()) {
                break;
            }
            table.header = header;
            self.read_row(&mut table, row, out);
        }
        self.space_table(t, &mut out[start..]);
        self.describe_table(t, &mut out[start..]);
        self.float_table(t, &mut out[start..]);
        self.table_depth -= 1;
    }

    /// Puts the room the table's style asks for above it on its first row,
    /// and the room below it on its last.
    fn space_table(&self, t: &'a Element, paras: &mut [Paragraph]) {
        let Some(props) = self.table_properties(t) else {
            return;
        };
        let margin = |side: &str| {
            props
                .attr(&format!("margin-{side}"))
                .or(props.attr("margin"))
                .and_then(length)
                .map_or(0, |v| v.max(0))
        };
        let depth = self.table_depth;
        let mut rows = paras
            .iter_mut()
            .filter(|p| p.mark == Mark::RowEnd && p.pap.level() == depth)
            .filter_map(|p| p.row.as_deref_mut());
        let Some(first) = rows.next() else {
            return;
        };
        first.spacing.before = margin("top");
        rows.last().unwrap_or(first).spacing.after = margin("bottom");
    }

    /// Puts the table's title and description on its first row.
    fn describe_table(&self, t: &Element, paras: &mut [Paragraph]) {
        let value = |name| t.child(name).map(Element::text).unwrap_or_default();
        let alt = quill_core::props::TableAlt::new(value("title"), value("desc"));
        let depth = self.table_depth;
        let first = paras
            .iter_mut()
            .find(|p| p.mark == Mark::RowEnd && p.pap.level() == depth);
        if let Some(row) = first.and_then(|p| p.row.as_deref_mut()) {
            row.alt = alt;
        }
    }

    /// Puts where a floating table sits on each of its rows.
    fn float_table(&self, t: &'a Element, paras: &mut [Paragraph]) {
        let float = self
            .table_properties(t)
            .and_then(|p| p.attr("float"))
            .and_then(crate::table_float::read);
        if float.is_none() {
            return;
        }
        let depth = self.table_depth;
        for p in paras {
            if p.mark == Mark::RowEnd
                && p.pap.level() == depth
                && let Some(row) = p.row.as_deref_mut()
            {
                row.float = float;
            }
        }
    }

    fn table_properties(&self, t: &'a Element) -> Option<&'a Element> {
        t.attr("style-name")
            .and_then(|s| self.style("table", s))
            .and_then(|s| s.child("table-properties"))
    }

    /// The table's own settings and column widths, before any row is read.
    fn table_state(&self, t: &'a Element) -> TableState {
        let props = self.table_properties(t);
        let text_width = self.doc.props.text_width();
        let table_width = props
            .and_then(|p| p.attr("width"))
            .and_then(length)
            .unwrap_or(text_width);
        let margin_left = props
            .and_then(|p| p.attr("margin-left"))
            .and_then(length)
            .unwrap_or(0);
        let align = match props.and_then(|p| p.attr("align")) {
            Some("center") => Align::Center,
            Some("right") => Align::Right,
            _ => Align::Left,
        };
        let mut columns = Vec::new();
        self.table_columns(t, &mut columns);
        let rel_total: f64 = columns.iter().filter_map(|c| c.1).sum();
        let widths: Vec<Twips> = columns
            .iter()
            .map(|&(abs, rel)| {
                match (abs, rel) {
                    (Some(w), _) if w > 0 => w,
                    (_, Some(r)) if rel_total > 0.0 => {
                        (table_width as f64 * r / rel_total).round() as Twips
                    }
                    _ => 0,
                }
                .clamp(0, MAX_LENGTH)
            })
            .collect();
        TableState {
            table_width,
            margin_left,
            align,
            widths,
            header: false,
            gap: None,
            pad_tb: None,
            down: Vec::new(),
        }
    }

    /// Reads one row: its cells, then the paragraph that ends the row.
    fn read_row(&mut self, table: &mut TableState, row: &'a Element, out: &mut Vec<Paragraph>) {
        let mut r = RowState {
            cells: Vec::new(),
            chp: self.doc.styles.get(0).chp,
            col: 0,
            covered: 0,
            indent: 0,
        };
        for cell in row.elements() {
            let covered = match cell.name.as_str() {
                "table-cell" => false,
                "covered-table-cell" => true,
                _ => continue,
            };
            let repeat = cell
                .int("number-columns-repeated")
                .unwrap_or(1)
                .clamp(1, MAX_COLUMNS as i32) as usize;
            if covered {
                self.read_covered_cells(table, &mut r, repeat, out);
            } else if is_filler(cell) {
                skip_filler(table, &mut r, cell);
            } else {
                self.read_cell(table, &mut r, cell, repeat, out);
            }
        }
        self.end_row(table, row, r, out);
    }

    /// `repeat` covered cells. Under a cell spanning rows: an empty cell
    /// continuing it, as Quill and Word keep a vertical merge. Beside a
    /// cell spanning columns: nothing.
    fn read_covered_cells(
        &mut self,
        table: &mut TableState,
        r: &mut RowState,
        repeat: usize,
        out: &mut Vec<Paragraph>,
    ) {
        for _ in 0..repeat {
            // A column of a cell spanning several, already passed over.
            if r.covered > 0 {
                r.covered -= 1;
                continue;
            }
            match table.down.get(r.col).cloned().flatten() {
                Some((left, cols, props)) => {
                    let n = self.doc.styles.get(0);
                    let mut p = Paragraph::new(n.pap.clone(), n.chp);
                    p.pap.set_level(self.table_depth);
                    p.mark = Mark::CellEnd;
                    self.budget.add_paragraph(&p);
                    out.push(p);
                    r.cells.push(CellProps {
                        width: table.span_width(r.col, cols),
                        vmerge: quill_core::props::VMerge::Continue,
                        ..props.clone()
                    });
                    table.down[r.col] = (left > 1).then_some((left - 1, cols, props));
                    r.col += cols;
                    r.covered = cols.saturating_sub(1);
                }
                None => r.col += 1,
            }
        }
    }

    /// A cell, repeated `repeat` times along the row.
    fn read_cell(
        &mut self,
        table: &mut TableState,
        r: &mut RowState,
        cell: &'a Element,
        repeat: usize,
        out: &mut Vec<Paragraph>,
    ) {
        let rows_spanned = cell
            .int("number-rows-spanned")
            .unwrap_or(1)
            .clamp(1, MAX_ROWS_SPANNED) as usize;
        let span = cell
            .int("number-columns-spanned")
            .unwrap_or(1)
            .clamp(1, MAX_COLUMNS as i32) as usize;
        let cp = cell
            .attr("style-name")
            .and_then(|s| self.style("table-cell", s))
            .and_then(|s| s.child("table-cell-properties"));
        let pad = |side: &str| {
            cp.and_then(|p| p.attr(&format!("padding-{side}")).or(p.attr("padding")))
                .and_then(length)
        };
        if table.gap.is_none() {
            table.gap = Some(match (pad("left"), pad("right")) {
                (Some(l), Some(r)) => l + r,
                _ => 114,
            });
            table.pad_tb = Some((
                pad("top").unwrap_or(0).max(0),
                pad("bottom").unwrap_or(0).max(0),
            ));
        }
        // What a cell sets that the table's padding does not say.
        let table_gap = table.gap.unwrap_or(114);
        let (table_top, table_bottom) = table.pad_tb.unwrap_or((0, 0));
        let own = quill_core::CellPad {
            left: pad("left")
                .map(|v| v.max(0))
                .filter(|&v| v != table_gap / 2),
            right: pad("right")
                .map(|v| v.max(0))
                .filter(|&v| v != table_gap - table_gap / 2),
            top: pad("top").map(|v| v.max(0)).filter(|&v| v != table_top),
            bottom: pad("bottom")
                .map(|v| v.max(0))
                .filter(|&v| v != table_bottom),
        };
        for _ in 0..repeat {
            if !self.budget.note_paragraph_count(out.len()) {
                break;
            }
            // Past the most cells a row can have, the text joins
            // the row's last cell rather than being lost.
            let full = r.cells.len() >= MAX_COLUMNS;
            if full {
                self.report.note(notes::WIDE_ROWS);
                if let Some(last) = out.last_mut() {
                    last.mark = Mark::Paragraph;
                }
            }
            let start = out.len();
            self.read_block(cell, out, true);
            // Paragraphs read in a cell are in a table; this deep.
            for p in &mut out[start..] {
                if p.pap.in_table && p.pap.level() < self.table_depth {
                    p.pap.set_level(self.table_depth);
                }
            }
            if out.len() == start && full {
                // Nothing to add to the last cell.
                if let Some(last) = out.last_mut() {
                    last.mark = Mark::CellEnd;
                }
                continue;
            }
            // A cell ends in a paragraph of its own, even after a
            // table in it.
            if out.len() == start || out.last().is_some_and(|p| p.pap.level() > self.table_depth) {
                let n = self.doc.styles.get(0);
                let mut p = Paragraph::new(n.pap.clone(), n.chp);
                p.pap.set_level(self.table_depth);
                self.budget.add_paragraph(&p);
                out.push(p);
            }
            let last = out.last_mut().unwrap();
            last.mark = Mark::CellEnd;
            r.chp = last.mark_chp;
            let width: Twips = table.span_width(r.col, span);
            let at = r.col;
            r.col += span;
            r.covered = span - 1;
            if full {
                continue;
            }
            r.cells.push(CellProps {
                pad: own,
                hide_mark: false,
                width,
                borders: cp.map(borders).unwrap_or_default(),
                diagonal_down: Default::default(),
                diagonal_up: Default::default(),
                shading_color: cp
                    .and_then(|p| p.attr("background-color"))
                    .and_then(parse_color),
                valign: match cp.and_then(|p| p.attr("vertical-align")) {
                    Some("middle") => quill_core::props::VAlign::Center,
                    Some("bottom") => quill_core::props::VAlign::Bottom,
                    _ => quill_core::props::VAlign::Top,
                },
                vmerge: if rows_spanned > 1 {
                    quill_core::props::VMerge::Restart
                } else {
                    quill_core::props::VMerge::None
                },
                word: 0,
            });
            if rows_spanned > 1 && repeat == 1 {
                if table.down.len() < at + 1 {
                    table.down.resize(at + 1, None);
                }
                let props = r.cells.last().cloned().unwrap_or_default();
                table.down[at] = Some((rows_spanned - 1, span, props));
            }
        }
    }

    /// Adds the paragraph that ends `row`, holding its cells and settings.
    /// A row with no cells is left out.
    fn end_row(
        &mut self,
        table: &TableState,
        row: &'a Element,
        r: RowState,
        out: &mut Vec<Paragraph>,
    ) {
        let RowState {
            mut cells,
            chp,
            indent: further,
            ..
        } = r;
        if cells.is_empty() {
            return;
        }
        let n = cells.len() as Twips;
        for c in &mut cells {
            if c.width <= 0 {
                c.width = table.table_width / n;
            }
        }
        let rp = row
            .attr("style-name")
            .and_then(|s| self.style("table-row", s))
            .and_then(|s| s.child("table-row-properties"));
        let height = if let Some(h) = rp.and_then(|p| p.attr("row-height")).and_then(length) {
            RowHeight::Exactly(h)
        } else if let Some(h) = rp.and_then(|p| p.attr("min-row-height")).and_then(length) {
            RowHeight::AtLeast(h)
        } else {
            RowHeight::Auto
        };
        let keep_whole = rp.and_then(|p| p.attr("keep-together")) == Some("always");
        let gap = table.gap.unwrap_or(114);
        let n = self.doc.styles.get(0);
        let mut row_end = Paragraph::new(n.pap.clone(), chp);
        row_end.pap.set_level(self.table_depth);
        row_end.mark = Mark::RowEnd;
        row_end.row = Some(Box::new(RowProps {
            repeat_header: table.header,
            cells,
            gap,
            indent: if table.align == Align::Left {
                (i64::from(table.margin_left) + i64::from(further) + i64::from(gap / 2))
                    .clamp(-i64::from(MAX_LENGTH), i64::from(MAX_LENGTH)) as Twips
            } else {
                gap / 2
            },
            height,
            align: table.align,
            spacing: quill_core::props::TableSpacing {
                pad_top: table.pad_tb.map_or(0, |p| p.0),
                pad_bottom: table.pad_tb.map_or(0, |p| p.1),
                ..Default::default()
            },
            keep_whole,
            alt: None,
            float: None,
            cell_spacing: 0,
            outline: Default::default(),
            word: 0,
            table_word: 0,
        }));
        self.budget.add_paragraph(&row_end);
        out.push(row_end);
    }
}

/// A table's settings, and what carries from one row to the next.
struct TableState {
    table_width: Twips,
    margin_left: Twips,
    align: Align,
    /// The width of each grid column.
    widths: Vec<Twips>,
    /// Whether the row being read is a header row.
    header: bool,
    /// The space between cells, taken from the first cell read.
    gap: Option<Twips>,
    /// The table's own padding above and below, from its first cell.
    pad_tb: Option<(Twips, Twips)>,
    /// Cells spanning rows down: by grid column, how many more rows they
    /// cover, how many columns wide, and their settings, which the cells
    /// under them take.
    down: Vec<Option<(usize, usize, CellProps)>>,
}

impl TableState {
    fn span_width(&self, col: usize, span: usize) -> Twips {
        self.widths
            .iter()
            .skip(col)
            .take(span)
            .copied()
            .fold(0, Twips::saturating_add)
    }
}

/// Whether `cell` is one of the empty cells Quill writes where a row has
/// none. One that has been typed in since is a cell like any other.
fn is_filler(cell: &Element) -> bool {
    let mut inside = cell.elements();
    cell.attr("filler") == Some("true")
        && inside
            .next()
            .is_none_or(|p| p.name == "p" && p.children.is_empty())
        && inside.next().is_none()
}

/// Passes over a filler's columns. Those before the row's first cell move
/// the row in.
fn skip_filler(table: &TableState, r: &mut RowState, cell: &Element) {
    let span = cell
        .int("number-columns-spanned")
        .unwrap_or(1)
        .clamp(1, MAX_COLUMNS as i32) as usize;
    if r.cells.is_empty() {
        let width: Twips = table.span_width(r.col, span);
        r.indent = r.indent.saturating_add(width);
    }
    r.col += span;
    r.covered = span - 1;
}

/// The row being read: its cells so far, the character look of the last
/// cell's end mark (which the row end takes), the grid column the next cell
/// starts in, the covered columns still to come after the last cell, and how
/// far past the table's edge the first cell starts.
struct RowState {
    cells: Vec<CellProps>,
    chp: CharProps,
    col: usize,
    covered: usize,
    indent: Twips,
}
