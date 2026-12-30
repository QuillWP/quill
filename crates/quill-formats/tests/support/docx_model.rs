//! Quill to .docx and back: documents built from every setting the model
//! has, saved as .docx, read back and compared. Shared by libFuzzer and the
//! test suite.

use quill_core::character_styles::CharacterFormat;
use quill_core::document::{
    FootnotePosition, PageBorderDisplay, PageBorderLine, PageBorders, SectionMargins,
};
use quill_core::notes::AnnotationInfo;
use quill_core::numbering::{
    LevelAlign, LevelOverride, LevelSuffix, ListDefinition, ListKind, ListLevel, ListRef,
};
use quill_core::para::{Mark, Paragraph, chars};
use quill_core::props::{
    Align, BorderLine, BorderStyle, Borders, CellPad, CharProps, LineSpacing, Padding, ParaProps,
    RowHeight, RowProps, Script, TabAlign, TabLeader, TabStop, TableAlt, TableFloat, TableSpacing,
    Twips, Underline, VAlign, VMerge,
};
use quill_core::revision::{Revision, Stamp};
use quill_core::sources::{BibliographyOptions, Citation, CitationEntry, Name, Source, SourceKind};
use quill_core::{
    Crop, Document, Frame, FrameH, FrameRel, FrameV, LineNumbering, Object, PageNumberFormat,
    Picture, Position, Rgb, SectionProps, SectionStart, Story, StoryId,
};

use super::round_trip::{self, common};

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

    /// True about once in `n`; never once the input has run out.
    fn one_in(&mut self, n: u8) -> bool {
        self.byte() % n == 1
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[usize::from(self.byte()) % from.len()]
    }

    /// A distance of up to about five inches.
    fn length(&mut self) -> Twips {
        Twips::from(u16::from_le_bytes([self.byte(), self.byte() % 28]))
    }

    /// The same, to either side.
    fn offset(&mut self) -> Twips {
        self.length() - 2000
    }

    fn color(&mut self) -> Rgb {
        self.pick(&[
            Rgb::BLACK,
            Rgb::WHITE,
            Rgb(0xCC2200),
            Rgb(0x00FF7F),
            Rgb(0x000001),
        ])
    }

    fn name(&mut self) -> &'static str {
        self.pick(&[
            "Ada",
            "a < b & c",
            "\"quoted\"",
            "back\\slash",
            "é 漢字",
            "two  spaces",
        ])
    }
}

const TEXT: [&str; 22] = [
    "word ",
    " leading",
    "trailing  ",
    "a < b & c > d",
    "\"q\" 'q'",
    "é 漢字 𝄞",
    "\t",
    "\t\t",
    "]]>",
    "&amp;",
    "back\\slash",
    "{braces}",
    ".",
    "1.",
    "\u{3}",
    " ",
    "\u{200B}\u{FEFF}",
    "e\u{301}",
    "עברית",
    "x",
    "Two sentences. Here.",
    "-",
];

/// `CharacterFormat`'s bit for hidden text.
const HIDDEN_BIT: u16 = 1 << 10;

const MARKS: [char; 10] = [
    chars::LINE_BREAK,
    chars::NONBREAKING_SPACE,
    chars::OPTIONAL_HYPHEN,
    chars::NONBREAKING_HYPHEN,
    chars::FIELD_PAGE,
    chars::FIELD_PAGES,
    chars::FIELD_DATE,
    chars::FIELD_TIME,
    chars::PAGE_BREAK,
    chars::COLUMN_BREAK,
];

const LINKS: [&str; 7] = [
    "https://example.com/a?b=1&c=\"d\"",
    "mailto:someone@example.com",
    "https://example.com/#part",
    "file:///C:\\Users\\a%20b\\c.docx#_Toc1",
    "#place",
    "relative page.html",
    "\\\\server\\share",
];

fn border(input: &mut Input) -> BorderLine {
    if !input.one_in(2) {
        return BorderLine::default();
    }
    let mut styles = vec![
        BorderStyle::Dotted,
        BorderStyle::Hairline,
        BorderStyle::Single,
        BorderStyle::Thick,
        BorderStyle::Double,
        BorderStyle::Dashed,
    ];
    styles.extend(BorderStyle::THIN_THICK);
    let mut line = BorderLine {
        style: input.pick(&styles),
        // .docx measures the room beside a line in points.
        space: Twips::from(input.byte() % 32) * 20,
        color: input.color(),
        width: 0,
    };
    let width = match line.style {
        // Word has one plain line, so how thick it is says which of
        // Quill's three it is.
        BorderStyle::Hairline => input.pick(&[1, 2]),
        BorderStyle::Single => input.pick(&[3, 4, 8, 12, 24, 48]),
        _ => input.pick(&[4, 8, 16, 18, 24, 48]),
    };
    if input.one_in(2) {
        line.set_width(width);
    }
    line
}

fn borders(input: &mut Input, between: bool) -> Borders {
    let mut b = Borders {
        top: border(input),
        bottom: border(input),
        left: border(input),
        right: border(input),
        between: BorderLine::default(),
        shadow: false,
    };
    if between {
        b.between = border(input);
        // The shadow is a setting of the bottom and right lines.
        b.shadow = input.one_in(3) && !(b.bottom.is_none() && b.right.is_none());
    }
    b
}

fn frame(input: &mut Input) -> Frame {
    let rel = [FrameRel::Column, FrameRel::Margin, FrameRel::Page];
    let v = match input.byte() % 5 {
        0 => FrameV::InLine,
        1 => FrameV::Top,
        2 => FrameV::Center,
        3 => FrameV::Bottom,
        _ => FrameV::At(input.offset()),
    };
    let drop_lines = if input.one_in(3) {
        2 + input.byte() % 4
    } else {
        0
    };
    let mut f = Frame {
        h: match input.byte() % 6 {
            0 => FrameH::Left,
            1 => FrameH::Center,
            2 => FrameH::Right,
            3 => FrameH::Inside,
            4 => FrameH::Outside,
            _ => FrameH::At(input.offset()),
        },
        h_rel: input.pick(&rel),
        v,
        // In line with the text, there is nothing to measure from.
        v_rel: if v == FrameV::InLine {
            Frame::default().v_rel
        } else {
            input.pick(&rel)
        },
        width: input.one_in(2).then(|| 1 + input.length()),
        from_text: input.length() % 720,
        drop_lines,
        in_margin: drop_lines > 0 && input.one_in(2),
        overlay: false,
        avoid_body: false,
    };
    // No distance from the text is where the paragraph is anyway.
    if (f.v, f.v_rel) == (FrameV::At(0), FrameRel::Column) {
        (f.v, f.v_rel) = (FrameV::InLine, Frame::default().v_rel);
    }
    // A drop cap stands at the start of its paragraph.
    if drop_lines > 0 {
        (f.h, f.h_rel) = (FrameH::Left, FrameRel::Column);
        (f.v, f.v_rel) = (Frame::default().v, Frame::default().v_rel);
    }
    f
}

/// Settings of Word's that Quill keeps and does not show, by what has them.
const RUN_WORD: [(&str, &str); 6] = [
    ("lang@val", "fr-FR"),
    ("rFonts@eastAsia", "MS Mincho"),
    ("kern", r#"<w:kern w:val="28"/>"#),
    ("noProof", "<w:noProof/>"),
    ("em", r#"<w:em w:val="dot"/>"#),
    (
        "w14:ligatures",
        r#"<w14:ligatures w14:val="standardContextual"/>"#,
    ),
];
const PARA_WORD: [(&str, &str); 4] = [
    ("autoSpaceDE", r#"<w:autoSpaceDE w:val="0"/>"#),
    ("bidi", "<w:bidi/>"),
    ("textAlignment", r#"<w:textAlignment w:val="center"/>"#),
    ("snapToGrid", r#"<w:snapToGrid w:val="0"/>"#),
];
const CELL_WORD: [(&str, &str); 2] = [
    ("noWrap", "<w:noWrap/>"),
    ("textDirection", r#"<w:textDirection w:val="btLr"/>"#),
];
const ROW_WORD: [(&str, &str); 1] = [("hidden", "<w:hidden/>")];
const TABLE_WORD: [(&str, &str); 1] = [("bidiVisual", "<w:bidiVisual/>")];
const SECTION_WORD: [(&str, &str); 3] = [
    ("noEndnote", "<w:noEndnote/>"),
    ("vAlign", r#"<w:vAlign w:val="center"/>"#),
    ("pgNumType@chapStyle", "1"),
];
const STYLE_WORD: [(&str, &str); 3] = [
    ("qFormat", "<w:qFormat/>"),
    ("uiPriority", r#"<w:uiPriority w:val="34"/>"#),
    ("aliases", r#"<w:aliases w:val="A &amp; B"/>"#),
];
const DOCUMENT_WORD: [(&str, &str); 3] = [
    ("autoHyphenation", "<w:autoHyphenation/>"),
    ("decimalSymbol", r#"<w:decimalSymbol w:val=","/>"#),
    ("compat", "<w:compat><w:doNotExpandShiftReturn/></w:compat>"),
];

/// The settings `under` with one of `from` over them, now and then.
fn word(input: &mut Input, from: &[(&str, &str)], under: u32) -> u32 {
    if !input.one_in(4) {
        return under;
    }
    let (name, value) = input.pick(from);
    let own = [(name.to_string(), value.to_string())].into();
    quill_core::word_settings::change(under, &[], own)
}

/// `p` with a few of its settings changed. The style, the list and the
/// table level are the caller's.
fn change_pap(input: &mut Input, p: &mut ParaProps) {
    for _ in 0..input.byte() % 6 {
        match input.byte() % 21 {
            0 => p.align = input.pick(&[Align::Left, Align::Center, Align::Right, Align::Justify]),
            1 => p.left = input.offset(),
            2 => p.right = input.offset(),
            3 => p.first = input.offset(),
            4 => p.before = input.length(),
            5 => p.after = input.length(),
            6 => p.set_auto_before(!p.auto_before()),
            7 => p.set_auto_after(!p.auto_after()),
            8 => p.contextual_spacing = !p.contextual_spacing,
            9 => {
                p.line = match input.byte() % 4 {
                    0 => LineSpacing::Auto,
                    1 => LineSpacing::AtLeast(input.length()),
                    2 => LineSpacing::Exactly(1 + input.length()),
                    // 240 is single spacing, which has a name of its own.
                    _ => LineSpacing::Multiple(input.pick(&[1, 200, 276, 360, 480, 2400])),
                }
            }
            10 | 11 => p.set_tab(TabStop {
                pos: input.length(),
                align: input.pick(&[
                    TabAlign::Left,
                    TabAlign::Center,
                    TabAlign::Right,
                    TabAlign::Decimal,
                    TabAlign::Bar,
                ]),
                leader: input.pick(&[
                    TabLeader::None,
                    TabLeader::Dots,
                    TabLeader::Dashes,
                    TabLeader::Underline,
                ]),
                ..Default::default()
            }),
            12 => {
                if let Some(t) = p.tabs.first() {
                    let pos = t.pos;
                    p.clear_tab(pos);
                }
            }
            13 => p.page_break_before = !p.page_break_before,
            14 => p.keep_with_next = !p.keep_with_next,
            15 => p.keep_together = !p.keep_together,
            16 => p.widow_control = !p.widow_control,
            17 => p.suppress_line_numbers = !p.suppress_line_numbers,
            18 => p.borders = borders(input, true),
            19 => p.shading_color = input.one_in(2).then(|| input.color()),
            _ => p.frame = Some(frame(input)),
        }
    }
    p.word = word(input, &PARA_WORD, p.word);
}

/// `c` with a few of its settings changed.
fn change_chp(input: &mut Input, doc: &mut Document, c: &mut CharProps) {
    for _ in 0..input.byte() % 4 {
        match input.byte() % 15 {
            0 => c.bold = !c.bold,
            1 => c.italic = !c.italic,
            2 => c.strike = !c.strike,
            3 => c.small_caps = !c.small_caps,
            4 => c.all_caps = !c.all_caps,
            5 => c.hidden = !c.hidden,
            6 => c.color = input.color(),
            // .docx measures the baseline shift in half points.
            7 => c.position = (Twips::from(input.byte()) - 128) * 10,
            8 => c.spacing = Twips::from(input.byte()) - 128,
            9 => c.size = 2 + u16::from(input.byte()),
            10 => c.script = input.pick(&[Script::None, Script::Super, Script::Sub]),
            11 => {
                let name = input.pick(&["Courier", "Symbol", "A & B \"Sans\"", "Times New Roman"]);
                c.font = doc.font_id(name);
            }
            12 => {
                let marker = input.pick(&quill_core::props::HIGHLIGHTS).2;
                let any = input.color();
                c.highlight = input.pick(&[None, Some(marker), Some(any)]);
            }
            _ => {
                c.underline = input.pick(&[
                    Underline::None,
                    Underline::Single,
                    Underline::Word,
                    Underline::Double,
                    Underline::Dotted,
                ])
            }
        }
    }
    c.word = word(input, &RUN_WORD, c.word);
}

/// Text in the look of `base`, a paragraph style's, or in a character style
/// over it, with some changes by hand and perhaps a tracked change.
fn look(input: &mut Input, doc: &mut Document, base: CharProps) -> CharProps {
    let mut c = CharProps {
        character_style: 0,
        direct_format: 0,
        ..base
    };
    let count = doc.styles.characters.len() as u16;
    if count > 0 && input.one_in(4) {
        let id = 1 + u16::from(input.byte()) % count;
        let named = doc.styles.character(id).unwrap().format.resolved(base);
        c = named;
        change_chp(input, doc, &mut c);
        c.direct_format = CharacterFormat::difference(named, c);
        c.character_style = id;
    } else {
        change_chp(input, doc, &mut c);
    }
    if input.one_in(5) {
        let mut stamp = |date| Stamp::new(input.name(), date);
        let (first, second) = (stamp("2026-12-27T09:00:00Z"), stamp(""));
        let mut change = Revision::default();
        let kinds = input.byte();
        change.inserted = (kinds & 1 != 0).then(|| first.clone());
        change.deleted = (kinds & 2 != 0).then_some(second);
        if kinds & 4 != 0 {
            let mut old = base;
            change_chp(input, doc, &mut old);
            change.formatted = Some((first, old));
        }
        if !change.is_empty() {
            c.rev = quill_core::revision::intern(change);
        }
    }
    c
}

fn picture(input: &mut Input, doc: &mut Document) -> u32 {
    let data = common::png(4, 3, |x, y| [(x * 40) as u8, (y * 40) as u8, 128]);
    let mut pic = Picture::from_bytes(data).unwrap();
    pic.size = (20 + input.length(), 20 + input.length());
    if input.one_in(2) {
        pic.crop = Crop {
            left: i32::from(input.byte()) * 100,
            top: i32::from(input.byte()) * 100,
            right: i32::from(input.byte()) * 100,
            bottom: i32::from(input.byte()) * 100,
        };
    }
    if input.one_in(2) {
        pic.description = input.name().into();
    }
    if input.one_in(3) {
        pic.caption = input.name().into();
    }
    pic.decorative = input.one_in(6);
    if input.one_in(3) {
        pic.link = input.pick(&LINKS).into();
    }
    doc.add_object(Object::Picture(pic))
}

/// A paragraph `level` tables deep, in a style of the document's.
fn paragraph(input: &mut Input, doc: &mut Document, level: u8) -> Paragraph {
    let style = u16::from(input.byte()) % doc.styles.styles.len() as u16;
    let st = doc.styles.get(style).clone();
    let mut pap = st.pap.clone();
    change_pap(input, &mut pap);
    if input.one_in(4) && !doc.styles.numbering.lists.is_empty() {
        let list = 1 + u32::from(input.byte()) % doc.styles.numbering.lists.len() as u32;
        let level = input.byte() % 9;
        pap.list = Some(ListRef { list, level });
        if !input.one_in(3) {
            let l = &doc.styles.numbering.levels(list).unwrap()[usize::from(level)];
            (pap.left, pap.first) = (l.left, -l.hanging);
        }
    } else if input.one_in(6) {
        pap.list = None;
    }
    pap.set_level(level);
    let mark = look(input, doc, st.chp);
    let mut p = Paragraph::new(pap, mark);
    let mut link = 0;
    for _ in 0..input.byte() % 6 {
        let mut c = look(input, doc, st.chp);
        match input.byte() % 8 {
            0 => {
                link = quill_core::link::intern(quill_core::Link {
                    new_window: input.one_in(3),
                    ..quill_core::Link::new(input.pick(&LINKS))
                });
            }
            1 => link = 0,
            _ => {}
        }
        c.link = link;
        let at = p.len();
        match input.byte() % 10 {
            0 => p.insert(at, &input.pick(&MARKS).to_string(), c),
            1 => {
                c.object = picture(input, doc);
                p.insert(at, &chars::OBJECT.to_string(), c);
            }
            2 => {
                c.direct_format &= !HIDDEN_BIT;
                c.hidden = true;
                let entry = input.pick(&[".i.Entry;", ".ib.a \"b\" & c\\d;", ".c2.Heading;"]);
                p.insert(at, entry, c);
            }
            _ => p.insert(at, input.pick(&TEXT).trim_matches('\u{3}'), c),
        }
    }
    p
}

fn row(input: &mut Input, widths: &[Twips]) -> RowProps {
    let mut row = RowProps::even(widths.len(), 1440);
    row.repeat_header = input.one_in(4);
    row.keep_whole = input.one_in(4);
    row.height = match input.byte() % 4 {
        1 => RowHeight::AtLeast(1 + input.length()),
        2 => RowHeight::Exactly(1 + input.length()),
        _ => RowHeight::Auto,
    };
    row.word = word(input, &ROW_WORD, 0);
    for (cell, &width) in row.cells.iter_mut().zip(widths) {
        cell.width = width;
        cell.word = word(input, &CELL_WORD, 0);
        cell.borders = borders(input, false);
        cell.diagonal_down = if input.one_in(5) {
            border(input)
        } else {
            BorderLine::default()
        };
        cell.diagonal_up = if input.one_in(5) {
            border(input)
        } else {
            BorderLine::default()
        };
        // These lines have no room beside them to set.
        cell.shading_color = input.one_in(4).then(|| input.color());
        cell.valign = input.pick(&[VAlign::Top, VAlign::Center, VAlign::Bottom]);
        cell.hide_mark = input.one_in(6);
        if input.one_in(4) {
            let mut side = || {
                if input.one_in(2) {
                    Some(input.length() % 400)
                } else {
                    None
                }
            };
            cell.pad = CellPad {
                left: side(),
                top: side(),
                right: side(),
                bottom: side(),
            };
        }
    }
    row
}

/// A table `level` deep, which may hold another.
fn table(input: &mut Input, doc: &mut Document, level: u8, out: &mut Vec<Paragraph>) {
    let widths: Vec<Twips> = (0..1 + input.byte() % 3)
        .map(|_| 700 + input.length() / 4)
        .collect();
    let rows = 1 + input.byte() % 3;
    let align = input.pick(&[Align::Left, Align::Left, Align::Center, Align::Right]);
    let indent = input.offset() / 4;
    let gap = input.pick(&[158, 216, 0, 300]);
    let cell_spacing = if input.one_in(6) {
        1 + input.length() % 300
    } else {
        0
    };
    let outline = if cell_spacing > 0 {
        borders(input, false)
    } else {
        Borders::default()
    };
    let spacing = TableSpacing {
        pad_top: Twips::from(input.byte() % 100),
        pad_bottom: Twips::from(input.byte() % 100),
        before: if input.one_in(3) { input.length() } else { 0 },
        after: if input.one_in(3) { input.length() } else { 0 },
    };
    let float = input.one_in(4).then(|| {
        let f = frame(input);
        TableFloat {
            h: f.h,
            h_rel: f.h_rel,
            v: f.v,
            v_rel: f.v_rel,
            from_text: Padding {
                left: input.length() % 720,
                top: input.length() % 720,
                right: input.length() % 720,
                bottom: input.length() % 720,
            },
        }
    });
    let alt = input.one_in(4).then(|| (input.name(), input.name()));
    let table_word = word(input, &TABLE_WORD, 0);
    let mut merging = vec![false; widths.len()];
    for r in 0..rows {
        let start = out.len();
        let mut props = row(input, &widths);
        (props.align, props.indent, props.gap) = (align, indent, gap);
        (props.float, props.cell_spacing, props.outline) = (float, cell_spacing, outline);
        props.table_word = table_word;
        props.spacing = TableSpacing {
            before: if r == 0 { spacing.before } else { 0 },
            after: if r + 1 == rows { spacing.after } else { 0 },
            ..spacing
        };
        if let Some((title, text)) = alt.filter(|_| r == 0) {
            props.alt = TableAlt::new(title.into(), text.into());
        }
        for (c, cell) in props.cells.iter_mut().enumerate() {
            cell.vmerge = match input.byte() % 6 {
                1 => VMerge::Restart,
                2 if merging[c] => VMerge::Continue,
                _ => VMerge::None,
            };
            merging[c] = cell.vmerge != VMerge::None;
            if level < 3 && input.one_in(12) {
                table(input, doc, level + 1, out);
            } else if input.one_in(4) {
                out.push(paragraph(input, doc, level));
            }
            let mut last = paragraph(input, doc, level);
            last.mark = Mark::CellEnd;
            out.push(last);
        }
        // The row's end has no paragraph of its own in the file: it takes
        // Normal's settings and the last cell's look.
        let mut end = Paragraph::new(doc.styles.get(0).pap.clone(), out.last().unwrap().mark_chp);
        end.pap.set_level(level);
        // A row all in one frame ends in it.
        let frame = out[start].pap.frame;
        if out[start..].iter().all(|p| p.pap.frame == frame) {
            end.pap.frame = frame;
        }
        end.mark = Mark::RowEnd;
        end.row = Some(Box::new(props));
        out.push(end);
    }
}

fn section(input: &mut Input) -> SectionProps {
    let line_numbers = input.pick(&[
        LineNumbering::Off,
        LineNumbering::Off,
        LineNumbering::ByPage,
        LineNumbering::BySection,
        LineNumbering::Continuous,
    ]);
    let numbered = line_numbers != LineNumbering::Off;
    let restart = input.one_in(3);
    SectionProps {
        start: input.pick(&[
            SectionStart::NoBreak,
            SectionStart::NewColumn,
            SectionStart::NewPage,
            SectionStart::EvenPage,
            SectionStart::OddPage,
        ]),
        columns: 1 + u16::from(input.byte() % 4),
        column_spacing: input.length() % 1440,
        header_from_top: input.length(),
        footer_from_bottom: input.length(),
        different_first_page: input.one_in(3),
        page_number_format: input.pick(&[
            PageNumberFormat::Arabic,
            PageNumberFormat::UpperRoman,
            PageNumberFormat::LowerRoman,
            PageNumberFormat::UpperLetter,
            PageNumberFormat::LowerLetter,
        ]),
        restart_page_numbers: restart,
        page_number_start: if restart {
            1 + u32::from(input.byte())
        } else {
            1
        },
        line_numbers,
        line_count_by: if numbered {
            1 + u16::from(input.byte() % 9)
        } else {
            1
        },
        line_from_text: (numbered && input.one_in(2)).then(|| input.length()),
        margins: if input.one_in(3) {
            Some(SectionMargins {
                left: input.length() / 3,
                right: input.length() / 3,
                top: input.length() / 3,
                bottom: input.length() / 3,
                gutter: input.length() / 8,
            })
        } else {
            None
        },
        page_borders: page_borders(input),
        word: word(input, &SECTION_WORD, 0),
        ..Default::default()
    }
}

fn page_borders(input: &mut Input) -> Option<Box<PageBorders>> {
    if !input.one_in(4) {
        return None;
    }
    let mut sides = [(); 4].map(|()| {
        input.one_in(2).then(|| PageBorderLine {
            style: input
                .pick(&["single", "double", "thick", "apples", "dashed"])
                .into(),
            color: input.one_in(2).then(|| input.color()),
            size: 1 + u16::from(input.byte() % 96),
            space: u16::from(input.byte() % 32),
            shadow: input.one_in(3),
        })
    });
    if sides.iter().all(Option::is_none) {
        sides[0] = Some(PageBorderLine {
            style: "single".into(),
            color: None,
            size: 4,
            space: 24,
            shadow: false,
        });
    }
    Some(Box::new(PageBorders {
        sides,
        display: input.pick(&[
            PageBorderDisplay::All,
            PageBorderDisplay::First,
            PageBorderDisplay::ExceptFirst,
        ]),
        from_page_edge: input.one_in(2),
        behind_text: input.one_in(2),
    }))
}

/// Styles and lists of the document's own.
fn sheet(input: &mut Input, doc: &mut Document) {
    for _ in 0..input.byte() % 3 {
        let mut definition = ListDefinition::standard(input.one_in(2));
        definition.kind = input.pick(&[
            ListKind::HybridMultilevel,
            ListKind::Multilevel,
            ListKind::SingleLevel,
        ]);
        for _ in 0..input.byte() % 4 {
            let l = usize::from(input.byte()) % definition.levels.len();
            change_level(input, &mut definition.levels[l], l);
        }
        if input.one_in(3) {
            definition.name = input.name().into();
        }
        (definition.nsid, definition.template) = (u32::from(input.byte()), u32::from(input.byte()));
        doc.styles.numbering.add_with_definition(definition);
    }
    list_overrides(input, doc);
    for i in 0..input.byte() % 4 {
        let mut c = CharProps::default();
        change_chp(input, doc, &mut c);
        let mask = CharacterFormat::difference(CharProps::default(), c);
        let name = format!("{} {i}", input.name());
        let format = CharacterFormat::new(c, mask).with_word(c.word);
        if let Some(id) = doc.styles.add_character(&name, format) {
            doc.styles.characters[usize::from(id) - 1].word = word(input, &STYLE_WORD, 0);
        }
    }
    for i in 0..input.byte() % 4 {
        let based_on = u16::from(input.byte()) % doc.styles.styles.len() as u16;
        let base = doc.styles.get(based_on).clone();
        let (mut pap, mut chp) = (base.pap, base.chp);
        change_pap(input, &mut pap);
        // A frame in a style is one its paragraphs cannot be without.
        pap.frame = None;
        change_chp(input, doc, &mut chp);
        let name = format!("{} {i}", input.name());
        let id = doc.styles.add(&name, based_on, pap, chp);
        doc.styles.styles[usize::from(id)].word = word(input, &STYLE_WORD, 0);
        if input.one_in(3) {
            doc.styles.styles[usize::from(id)].next = 0;
        }
        let lists = doc.styles.numbering.lists.len() as u32;
        if lists > 0 && input.one_in(3) {
            let list = 1 + u32::from(input.byte()) % lists;
            doc.styles.styles[usize::from(id)].pap.list = Some(ListRef {
                list,
                level: input.byte() % 9,
            });
        }
    }
}

/// More lists on the same definitions, and levels that lists start again or
/// replace.
fn list_overrides(input: &mut Input, doc: &mut Document) {
    let numbering = &mut doc.styles.numbering;
    if numbering.definitions.is_empty() {
        return;
    }
    for _ in 0..input.byte() % 3 {
        let definition = usize::from(input.byte()) % numbering.definitions.len();
        numbering.add_list(definition as u32);
    }
    for list in &mut numbering.lists {
        let levels = &numbering.definitions[list.definition as usize].levels;
        for (l, level) in levels.iter().enumerate() {
            if !input.one_in(12) {
                continue;
            }
            let start = input.one_in(2).then(|| i32::from(input.byte()));
            let definition = (start.is_none() || input.one_in(2)).then(|| {
                let mut level = level.clone();
                change_level(input, &mut level, l);
                level
            });
            list.overrides.push(LevelOverride {
                level: l as u8,
                start,
                definition,
            });
        }
    }
}

fn change_level(input: &mut Input, level: &mut ListLevel, l: usize) {
    if !level.is_bullet() {
        level.start = i32::from(input.byte());
        level.format = input
            .pick(&[
                "decimal",
                "upperRoman",
                "lowerLetter",
                "decimalZero",
                "ordinalText",
                "none",
            ])
            .into();
        level.text = input
            .pick(&[
                format!("%{}.", l + 1).as_str(),
                "(%1)",
                "",
                "Item %1: ",
                "<&>",
            ])
            .into();
        level.legal = input.one_in(4);
        level.restart = input.one_in(4).then_some(0);
    }
    if input.one_in(3) {
        // The number's own look: bold, italic, colored or in another size.
        let c = CharProps {
            bold: input.one_in(2),
            italic: input.one_in(2),
            color: input.color(),
            size: 2 + u16::from(input.byte()),
            ..CharProps::default()
        };
        level.chp = CharacterFormat::new(c, CharacterFormat::difference(CharProps::default(), c))
            .with_word(word(input, &RUN_WORD, 0));
    }
    level.align = input.pick(&[LevelAlign::Start, LevelAlign::Center, LevelAlign::End]);
    level.suffix = input.pick(&[LevelSuffix::Tab, LevelSuffix::Space, LevelSuffix::Nothing]);
    (level.left, level.hanging) = (input.length(), input.offset());
    level.tab = input.one_in(3).then(|| input.length());
}

fn story(input: &mut Input, doc: &mut Document) -> Story {
    let mut paras = Vec::new();
    for _ in 0..1 + input.byte() % 3 {
        if input.one_in(10) {
            table(input, doc, 1, &mut paras);
        }
        let p = paragraph(input, doc, 0);
        paras.push(p);
    }
    Story { paras }
}

/// Notes and comments in the main text, each at the end of a paragraph.
fn notes(input: &mut Input, doc: &mut Document) {
    for _ in 0..input.byte() % 4 {
        let para = usize::from(input.byte()) % doc.main.paras.len();
        if doc.main.paras[para].mark == Mark::RowEnd {
            continue;
        }
        let at = Position::new(para, doc.main.paras[para].len());
        let base = doc.styles.get(doc.main.paras[para].pap.style).chp;
        if input.one_in(2) {
            let info = AnnotationInfo {
                initials: "AB".into(),
                author: input.name().into(),
                date: "2026-12-27T09:00:00Z".into(),
                done: input.one_in(3),
                parent: None,
            };
            let id = doc.insert_annotation(at, base, info);
            let start = doc.annotation_text_start(id).unwrap();
            doc.insert_text(StoryId::Annotations, start, input.pick(&TEXT[..6]), base);
            // What it is about: the text before it, back a paragraph or more.
            let from = para.saturating_sub(usize::from(input.byte() % 3));
            let free = doc.main.paras[from..=para]
                .iter()
                .all(|p| p.mark != Mark::RowEnd && p.run_bounds().all(|(_, _, c)| c.comment == 0));
            if free && input.one_in(2) {
                doc.set_comment_range(Position::new(from, 0), at, id);
            }
            if input.one_in(3) {
                let info = AnnotationInfo {
                    initials: "R".into(),
                    author: input.name().into(),
                    ..Default::default()
                };
                doc.insert_reply(id, info);
            }
        } else {
            let mark = input
                .one_in(3)
                .then(|| input.pick(&["*", "a<b", "† "]).to_string());
            let id = doc.insert_note(at, base, mark);
            let start = doc.note_text_start(id).unwrap();
            doc.insert_text(StoryId::Notes, start, input.pick(&TEXT[..6]), base);
        }
    }
}

/// What a citation adds to its source.
const DETAILS: [&str; 6] = ["", "see", "p. 3", "a<b & c", "é 漢字", "two  spaces"];

fn source(input: &mut Input, tag: String) -> Source {
    let mut s = Source::new(&tag, input.pick(&SourceKind::ALL));
    for field in s.fields_mut() {
        if input.one_in(3) {
            *field = input.name().into();
        }
    }
    // Word has a place for the container only in the kinds that have one.
    if matches!(
        s.kind,
        SourceKind::Book | SourceKind::Report | SourceKind::Misc
    ) {
        s.container.clear();
    }
    let people = |input: &mut Input| {
        let person = |input: &mut Input| Name::Person {
            last: input.name().into(),
            first: input.pick(&["", "Ada", "é & co"]).into(),
            middle: input.pick(&["", "B."]).into(),
        };
        (0..input.byte() % 3).map(|_| person(input)).collect()
    };
    (s.authors, s.editors) = (people(input), people(input));
    // Word names an organization only as the sole author.
    if input.one_in(4) {
        s.authors = vec![Name::Org(input.name().into())];
    }
    s
}

/// Sources, citations of them at either end of a paragraph, and a
/// bibliography at the end.
fn citations(input: &mut Input, doc: &mut Document) {
    for i in 0..input.byte() % 4 {
        let tag = format!("{}{i}", input.pick(&["Tag", "é", "a<b"]));
        let _ = doc.add_source(source(input, tag));
    }
    if doc.sources.is_empty() {
        return;
    }
    let tag = |input: &mut Input, doc: &Document| {
        let k = usize::from(input.byte()) % doc.sources.len();
        CitationEntry::new(&doc.sources[k].tag)
    };
    for _ in 0..input.byte() % 4 {
        let para = usize::from(input.byte()) % doc.main.paras.len();
        let p = &doc.main.paras[para];
        if p.mark == Mark::RowEnd {
            continue;
        }
        let offset = if input.one_in(2) { 0 } else { p.len() };
        let base = doc.styles.get(p.pap.style).chp;
        let mut first = tag(input, doc);
        first.prefix = input.pick(&DETAILS).into();
        first.suffix = input.pick(&DETAILS).into();
        first.pages = input.pick(&DETAILS).into();
        first.no_author = input.one_in(4);
        first.no_year = input.one_in(4);
        first.no_title = input.one_in(4);
        let mut entries = vec![first];
        // A Word field holds the details of its first source only.
        entries.extend((0..input.byte() % 3).map(|_| tag(input, doc)));
        let chp = look(input, doc, base);
        doc.insert_citation(Position::new(para, offset), chp, Citation { entries });
    }
    if input.one_in(3) {
        // Word's bibliography lists every source.
        doc.make_bibliography(BibliographyOptions {
            title: String::new(),
            cited_only: false,
        });
    }
}

const ZOTERO_CODES: [&str; 5] = [
    r#"ITEM CSL_CITATION {"citationID":"a1","properties":{"noteIndex":0}}"#,
    r#"ITEM CSL_CITATION {"citationID":"b2","title":"a < b & \"c\" \\ é"}"#,
    "ITEM x",
    r#"BIBL {"uncited":[]} CSL_BIBLIOGRAPHY"#,
    "TEMP",
];

/// Zotero's fields, each over some of the runs of a paragraph of the text or
/// of a note, a bibliography over whole paragraphs, and its settings.
fn zotero(input: &mut Input, doc: &mut Document) {
    for _ in 0..input.byte() % 4 {
        let id = quill_core::zotero::intern(input.pick(&ZOTERO_CODES));
        let story = if input.one_in(4) {
            &mut doc.notes
        } else {
            &mut doc.main
        };
        if story.paras.is_empty() {
            continue;
        }
        let para = usize::from(input.byte()) % story.paras.len();
        let whole = input.one_in(3);
        let count = if whole { 1 + input.byte() % 3 } else { 1 };
        let paras = story.paras[para..].iter_mut().take(count.into());
        // Zotero writes its own bibliography, never over Quill's.
        for p in paras.filter(|p| !p.bibliography_entry) {
            let runs: Vec<_> = p.run_bounds().map(|(s, e, _)| (s, e)).collect();
            let first = usize::from(input.byte()) % runs.len().max(1);
            let most = 1 + usize::from(input.byte() % 3);
            let (first, most) = if whole {
                (0, runs.len())
            } else {
                (first, most)
            };
            for (s, e) in runs.into_iter().skip(first).take(most) {
                p.format_range(s, e, &mut |c| {
                    // Deleted text is saved outside the field, and a note's
                    // mark is no part of one.
                    if c.object == 0 && !quill_core::revision::is_deleted(c.rev) {
                        c.zotero = id;
                    }
                });
            }
        }
    }
    if input.one_in(3) {
        let long = "é<&>".repeat(usize::from(input.byte()) * 2);
        doc.props.zotero_data = format!(
            r#"<data><style id="{long}"/><prefs><pref name="fieldType" value="Http"/></prefs></data>"#
        );
    }
}

fn settings(input: &mut Input, doc: &mut Document) {
    let p = &mut doc.props;
    (p.page_width, p.page_height) = input.pick(&[(12240, 15840), (11906, 16838), (15840, 12240)]);
    p.margin_left = input.length() / 3;
    p.margin_right = input.length() / 3;
    p.margin_top = input.length() / 3;
    p.margin_bottom = input.length() / 3;
    p.top_exact = input.one_in(3) && p.margin_top > 0;
    p.bottom_exact = input.one_in(3) && p.margin_bottom > 0;
    p.gutter = input.length() / 8;
    p.mirror_margins = input.one_in(3);
    p.default_tab = 36 + input.length();
    p.even_odd_headers = input.one_in(3);
    p.footnote_position = input.pick(&[
        FootnotePosition::BottomOfPage,
        FootnotePosition::BeneathText,
        FootnotePosition::EndOfSection,
        FootnotePosition::EndOfDocument,
    ]);
    p.footnote_restart_each_page = input.one_in(3);
    p.footnote_start = 1 + u16::from(input.byte() % 20);
    p.track_changes = input.one_in(4);
    p.word_mode = input.pick(&[15, 15, 14, 12, 11]);
    p.word = word(input, &DOCUMENT_WORD, 0);
    let s = &mut doc.summary;
    s.title = input.name().into();
    s.subject = input.name().into();
    s.author = input.name().into();
    s.version = input.name().into();
    s.keywords = input.name().into();
}

/// The document the input describes.
pub fn build(data: &[u8]) -> Document {
    let mut input = Input(data);
    let input = &mut input;
    let mut doc = Document::new();
    sheet(input, &mut doc);
    if input.one_in(2) {
        settings(input, &mut doc);
    }
    let mut paras = Vec::new();
    for _ in 0..1 + input.byte() % 8 {
        match input.byte() % 6 {
            1 => table(input, &mut doc, 1, &mut paras),
            2 => {
                let mut p = paragraph(input, &mut doc, 0);
                p.mark = Mark::SectionBreak;
                let mut props = section(input);
                if input.one_in(3) && paras.iter().any(|p: &Paragraph| p.section.is_some()) {
                    let own = StoryId::HEADERS.map(|_| story(input, &mut doc)).to_vec();
                    props.headers = Some(std::sync::Arc::new(own));
                }
                p.section = Some(Box::new(props));
                paras.push(p);
            }
            _ => {
                let p = paragraph(input, &mut doc, 0);
                paras.push(p);
            }
        }
    }
    let last = paragraph(input, &mut doc, 0);
    paras.push(last);
    // A section's margins are given whole in .docx: ones that are the
    // document's do not read back as the section's own.
    for props in paras.iter_mut().filter_map(|p| p.section.as_mut()) {
        props.margins = props.margins.filter(|m| *m != doc.props.margins());
    }
    doc.main.paras = paras;
    if input.one_in(2) {
        doc.section = section(input);
        // The last section's margins are the document's in .docx.
        doc.section.margins = None;
    }
    if input.one_in(3) {
        for id in StoryId::HEADERS {
            let s = story(input, &mut doc);
            doc.set_story(id, s);
        }
    }
    notes(input, &mut doc);
    citations(input, &mut doc);
    zotero(input, &mut doc);
    doc.keep_in_bounds();
    // Quill keeps a link on the picture itself, never on its character.
    doc.move_picture_links();
    common::settle_table_settings(&mut doc);
    round_trip::with_whole_comments(&doc)
}

/// Every document reads back from .docx as it was, and saving what was read
/// settles: from then on every save writes the same file.
pub fn exercise(data: &[u8]) {
    let doc = build(data);
    let saved = quill_formats::docx::write(&doc, 0);
    // QUILL_KEEP=/path/file.docx saves the document, to look inside.
    if let Ok(path) = std::env::var("QUILL_KEEP") {
        std::fs::write(path, &saved).unwrap();
    }
    let back = quill_formats::docx::read(&saved).expect("Quill must reopen its own .docx");
    let mut doc = common::expected_docx(&doc);
    if let (Some(was), Some(now)) = (&mut doc.props.bibliography, &back.props.bibliography) {
        // The file has no title for a bibliography: any heading above it is.
        was.title.clone_from(&now.title);
    }
    let changes = common::differences(&doc, &back);
    assert!(changes.is_empty(), "DOCX: {}", changes.join("\n"));
    assert_eq!(doc.sources, back.sources, "DOCX: sources");
    let cited = |d: &Document| -> Vec<_> {
        let ids = d.citation_ids();
        ids.iter().map(|&id| d.citation(id).cloned()).collect()
    };
    assert_eq!(cited(&doc), cited(&back), "DOCX: citations");
    // Reading numbers the notes and pictures afresh, in the order they come,
    // so it is from then on that saves must match.
    let saved = quill_formats::docx::write(&back, 0);
    let back = quill_formats::docx::read(&saved).expect("Quill must reopen its second .docx");
    let again = quill_formats::docx::write(&back, 0);
    if let Some(change) = first_difference(&saved, &again) {
        panic!("a third save writes another .docx: {change}");
    }
}

/// The first package part that differs between two saves, and where.
fn first_difference(a: &[u8], b: &[u8]) -> Option<String> {
    use quill_formats::zip::Archive;
    let (za, zb) = (Archive::open(a).unwrap(), Archive::open(b).unwrap());
    for name in za.names().chain(zb.names()) {
        let (pa, pb) = (za.read(name).unwrap(), zb.read(name).unwrap());
        let (Some(pa), Some(pb)) = (&pa, &pb) else {
            return Some(format!("{name} is in one of them"));
        };
        if pa != pb {
            let at = pa.iter().zip(pb).take_while(|(x, y)| x == y).count();
            let around = |p: &[u8]| {
                let end = (at + 160).min(p.len());
                String::from_utf8_lossy(&p[at.saturating_sub(120)..end]).into_owned()
            };
            return Some(format!("{name}: {} => {}", around(pa), around(pb)));
        }
    }
    (a != b).then(|| "the same parts, packed differently".into())
}
