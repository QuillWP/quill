use quill_core::Document;
use quill_core::para::{Mark, Paragraph};
use quill_core::props::{
    Align, CellPad, Padding, RowHeight, RowProps, TableAlt, TableFloat, TableSpacing, Twips, VMerge,
};
use quill_core::{FrameH, FrameRel, FrameV};

/// The fuzz input, read a value at a time; zeros once it runs out.
struct Input<'a>(&'a [u8]);

impl Input<'_> {
    fn byte(&mut self) -> u8 {
        let Some((&b, rest)) = self.0.split_first() else {
            return 0;
        };
        self.0 = rest;
        b
    }

    /// No room as often as some, and now and then more than any table may
    /// have.
    fn length(&mut self) -> Twips {
        match self.byte() {
            0..=95 => 0,
            250.. => 1_000_000,
            _ => Twips::from(u16::from_le_bytes([self.byte(), self.byte() % 32])),
        }
    }

    /// A table's title or description: often none, else a few pieces that
    /// each format has to escape. Never starts or ends with a space, as the
    /// dialog trims them.
    fn words(&mut self) -> String {
        const PIECES: [&str; 12] = [
            "Prices",
            "a < b & c",
            "\"quoted\"",
            "it's",
            "{braces}",
            "back\\slash",
            "é €",
            "漢字",
            "𝄞",
            "two\nlines",
            "semi; colon",
            "--",
        ];
        let count = self.byte() % 8;
        let picked: Vec<&str> = (0..count.saturating_sub(4))
            .map(|_| PIECES[usize::from(self.byte()) % PIECES.len()])
            .collect();
        picked.join(" ")
    }

    /// Where a table floats; most do not.
    fn float(&mut self) -> Option<TableFloat> {
        if !self.byte().is_multiple_of(3) {
            return None;
        }
        let rel = |b: u8| [FrameRel::Column, FrameRel::Margin, FrameRel::Page][usize::from(b % 3)];
        let h = match self.byte() % 8 {
            0 => FrameH::Left,
            1 => FrameH::Center,
            2 => FrameH::Right,
            3 => FrameH::Inside,
            4 => FrameH::Outside,
            _ => FrameH::At(self.length() - 400),
        };
        let v = match self.byte() % 7 {
            0 => FrameV::InLine,
            1 => FrameV::Top,
            2 => FrameV::Center,
            3 => FrameV::Bottom,
            _ => FrameV::At(self.length() - 400),
        };
        Some(TableFloat {
            h,
            h_rel: rel(self.byte()),
            v,
            v_rel: rel(self.byte()),
            from_text: Padding {
                left: self.length(),
                top: self.length(),
                right: self.length(),
                bottom: self.length(),
            },
        })
    }

    /// A cell's own padding on one side, or the table's.
    fn side(&mut self) -> Option<Twips> {
        match self.byte() {
            0..=191 => None,
            n => Some(Twips::from(n - 192) * 7),
        }
    }
}

fn text(doc: &Document, level: u8, mark: Mark) -> Paragraph {
    let normal = doc.styles.get(0);
    let mut p = Paragraph::new(normal.pap.clone(), normal.chp);
    p.pap.set_level(level);
    p.mark = mark;
    p
}

/// A table `level` deep, whose first cell may hold another. Its rows either
/// share their columns, so cells can be merged down them, or each has cells
/// and an indent of its own.
fn table(doc: &Document, input: &mut Input, level: u8, out: &mut Vec<Paragraph>) {
    let rows = 1 + input.byte() % 4;
    let cols = 1 + input.byte() % 3;
    let nested = level < 3 && input.byte().is_multiple_of(4);
    let align = match input.byte() % 4 {
        0 => Align::Center,
        1 => Align::Right,
        _ => Align::Left,
    };
    let uneven = input.byte().is_multiple_of(2);
    let width = |n: u8| 720 * Twips::from(1 + n % 4) + Twips::from(n / 32) * 15;
    let shared: Vec<Twips> = (0..cols).map(|_| width(input.byte())).collect();
    let indent = Twips::from(input.byte()) * 10 - 400;
    let headers = input.byte() % 3;
    let spacing = TableSpacing {
        pad_top: Twips::from(input.byte()),
        pad_bottom: Twips::from(input.byte()),
        before: input.length(),
        after: input.length(),
    };
    let mut alt = TableAlt::new(input.words(), input.words());
    let float = input.float();
    for r in 0..rows {
        let cells = if uneven { 1 + input.byte() % 3 } else { cols };
        let mut row = RowProps::even(usize::from(cells), 1440);
        row.align = align;
        row.repeat_header = r < headers;
        row.keep_whole = input.byte().is_multiple_of(3);
        row.alt = alt.take();
        row.float = float;
        let tall = 20 + Twips::from(input.byte()) * 20;
        row.height = match input.byte() % 4 {
            0 => RowHeight::AtLeast(tall),
            1 => RowHeight::Exactly(tall),
            _ => RowHeight::Auto,
        };
        row.indent = if uneven {
            indent + Twips::from(input.byte() % 4) * 360
        } else {
            indent
        };
        row.spacing = TableSpacing {
            before: if r == 0 { spacing.before } else { 0 },
            after: if r + 1 == rows { spacing.after } else { 0 },
            ..spacing
        };
        for (c, cell) in row.cells.iter_mut().enumerate() {
            cell.width = if uneven {
                width(input.byte())
            } else {
                shared[c]
            };
            // A cell holding a table is not merged into another.
            if !uneven && !(nested && c == 0) {
                cell.vmerge = match input.byte() % 8 {
                    0 => VMerge::Restart,
                    1 | 2 => VMerge::Continue,
                    _ => VMerge::None,
                };
            }
            cell.pad = CellPad {
                left: input.side(),
                top: input.side(),
                right: input.side(),
                bottom: input.side(),
            };
            // ODT keeps nothing of a cell hidden under a merge.
            if cell.vmerge != VMerge::None {
                cell.pad = CellPad::default();
            }
            if nested && r == 0 && c == 0 {
                table(doc, input, level + 1, out);
            }
            out.push(text(doc, level, Mark::CellEnd));
        }
        let mut end = text(doc, level, Mark::RowEnd);
        end.row = Some(Box::new(row));
        out.push(end);
    }
}

/// Every row's level, place between the margins, cell widths and the room
/// above and below it, and the padding each of its cells asks for, in order.
/// With `defaults`, the table's own top and bottom padding too.
fn rows(doc: &Document, defaults: bool, omit_outer: bool) -> Vec<String> {
    doc.main
        .paras
        .iter()
        .filter_map(|p| Some((p.pap.level(), p.row.as_ref()?)))
        .map(|(level, row)| {
            let pads: Vec<_> = (0..row.cells.len())
                .map(|c| row.padding_wanted(c))
                .collect();
            let mut spacing = row.spacing;
            if omit_outer {
                (spacing.before, spacing.after) = (0, 0);
            }
            if !defaults {
                (spacing.pad_top, spacing.pad_bottom) = (0, 0);
            }
            let edge = (row.align == Align::Left).then(|| row.indent - row.gap / 2);
            let widths: Vec<_> = row.cells.iter().map(|c| c.width).collect();
            format!(
                "{level} {:?} {edge:?} {widths:?} {:?} header {} {spacing:?} {pads:?} {}",
                row.align,
                row.height,
                row.repeat_header,
                described(row)
            )
        })
        .collect()
}

/// Whether a row stays on one page, the table description it carries and
/// where its table floats.
fn described(row: &RowProps) -> String {
    format!("whole {} {:?} {:?}", row.keep_whole, row.alt, row.float)
}

/// Which cells are merged down, table by table.
fn merged(doc: &Document) -> String {
    let text_width = doc.props.text_width();
    let paras = &doc.main.paras;
    let mut out = String::new();
    let mut table = Vec::new();
    // Only tables at the top level; the rows of one are together.
    let mut i = 0;
    while i < paras.len() {
        match quill_core::table::row_at_level(paras, i, 1) {
            Some(row) => {
                i = row.end + 1;
                table.push(quill_core::table::row_props(paras, &row, text_width));
            }
            None => {
                i += 1;
                out += &format!("{:?}", quill_core::table::merges(&table, text_width));
                table.clear();
            }
        }
    }
    out
}

/// Tables keep their widths, row heights, header rows, place, merged cells,
/// room above and below, cell padding, rows that may not break, their
/// descriptions and where they float through every format that has them. Shared by libFuzzer and
/// the test suite.
pub fn exercise(data: &[u8]) {
    let mut doc = Document::new();
    let mut input = Input(data);
    let mut paras = Vec::new();
    for _ in 0..1 + input.byte() % 4 {
        table(&doc, &mut input, 1, &mut paras);
        // Two tables with nothing between them would be one.
        paras.push(text(&doc, 0, Mark::Paragraph));
    }
    doc.main.paras = paras;
    doc.keep_in_bounds();

    let saves = [
        (
            "QWP",
            quill_formats::native::read(&quill_formats::native::write(&doc, 0)),
        ),
        (
            "DOCX",
            quill_formats::docx::read(&quill_formats::docx::write(&doc, 0)),
        ),
        (
            "RTF",
            quill_formats::rtf::read(&quill_formats::rtf::write(&doc)),
        ),
        (
            "ODT",
            quill_formats::odt_read::read(&quill_formats::odt::write(&doc, 0)),
        ),
    ];
    for (format, back) in saves {
        let back = back.unwrap_or_else(|e| panic!("{format} did not reopen: {e}"));
        // ODT has padding on cells only, so a table's default comes back
        // as whatever its first cell has. Every cell is padded the same.
        let defaults = format != "ODT";
        let (before, after) = (
            rows(&doc, defaults, format == "DOCX"),
            rows(&back, defaults, false),
        );
        assert_eq!(before.len(), after.len(), "{format} rows");
        for (i, (was, is)) in before.iter().zip(&after).enumerate() {
            assert_eq!(was, is, "{format} row {i}");
        }
        assert_eq!(merged(&doc), merged(&back), "{format} merged cells");
    }
    // A web page has no widths to compare, but keeps these.
    let page = quill_formats::html::write(&doc);
    let (back, _) = quill_formats::html::read_file(&page)
        .unwrap_or_else(|e| panic!("HTML did not reopen: {e}"));
    let all = |doc: &Document| -> Vec<String> {
        let rows = doc.main.paras.iter().filter_map(|p| p.row.as_deref());
        rows.map(described).collect()
    };
    assert_eq!(all(&doc), all(&back), "HTML rows");
}
