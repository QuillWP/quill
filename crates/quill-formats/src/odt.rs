//! OpenDocument Text 1.3 export. Native ODF content with metadata for uncited sources.

use crate::export::{Block, blocks_at, border_shape, escape, escape_attr, points};
use crate::zip;
use quill_core::Document;
use quill_core::character_styles::CharacterFormat;
use quill_core::para::{Paragraph, Run, chars};
use quill_core::props::{
    Align, BorderLine, CellProps, CharProps, LineSpacing, ParaProps, RowHeight, RowProps, TabAlign,
    Twips, Underline, VAlign,
};
use quill_core::table::{Merged, Row};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

const MIME: &str = "application/vnd.oasis.opendocument.text";
const NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0" xmlns:loext="urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0" xmlns:quill="urn:quill:character-styles:1" office:version="1.3" xmlns:qref="urn:quill:citations:1""#;

/// Whether `bytes` are an OpenDocument Text package (or its template).
pub fn is_odt(bytes: &[u8]) -> bool {
    zip::Archive::open(bytes)
        .ok()
        .and_then(|z| z.read("mimetype").ok().flatten())
        .is_some_and(|m| {
            m == MIME.as_bytes()
                || m == b"application/vnd.oasis.opendocument.text-template"
                || m == b"application/vnd.oasis.opendocument.text-master"
        })
}

/// ODT's text-position: how far up (or down, negative) in percent of the
/// size, and how big. A superscript or subscript says how big it is drawn;
/// a shift set by hand keeps the full size.
fn text_position(c: &CharProps) -> String {
    let by_hand = c.position as f64 * 100. / (c.size.max(1) as f64 * 10.);
    match c.script {
        quill_core::Script::None => format!("{by_hand}% 100%"),
        quill_core::Script::Super => format!(
            "{}% {}%",
            by_hand + quill_core::ScriptSizes::WORD.raise as f64 * 100.0,
            quill_core::ScriptSizes::WORD.super_size * 100.0
        ),
        quill_core::Script::Sub => format!(
            "{}% {}%",
            by_hand - quill_core::ScriptSizes::WORD.drop as f64 * 100.0,
            quill_core::ScriptSizes::WORD.sub_size * 100.0
        ),
    }
}

fn text_props(c: &CharProps, base: Option<&CharProps>) -> String {
    let full = format!(
        r##"<style:text-properties style:font-name="f{}" fo:font-size="{}pt" fo:font-weight="{}" fo:font-style="{}" fo:color="#{:06x}" fo:font-variant="{}" fo:text-transform="{}" fo:letter-spacing="{}pt" text:display="{}" style:text-position="{}" style:text-underline-style="{}" style:text-underline-type="{}" style:text-underline-mode="{}" style:text-line-through-style="{}" fo:background-color="{}"/>"##,
        c.font,
        points(c.size as i32 * 10),
        if c.bold { "bold" } else { "normal" },
        if c.italic { "italic" } else { "normal" },
        c.color.0 & 0xffffff,
        if c.small_caps { "small-caps" } else { "normal" },
        if c.all_caps { "uppercase" } else { "none" },
        points(c.spacing),
        if c.hidden { "none" } else { "true" },
        text_position(c),
        match c.underline {
            Underline::None => "none",
            Underline::Dotted => "dotted",
            _ => "solid",
        },
        // LibreOffice underlines text whose type is "single" even when the
        // style says "none", so no underline is no type either.
        match c.underline {
            Underline::None => "none",
            Underline::Double => "double",
            _ => "single",
        },
        if c.underline == Underline::Word {
            "skip-white-space"
        } else {
            "continuous"
        },
        if c.strike { "solid" } else { "none" },
        c.highlight.map_or_else(
            || "transparent".into(),
            |c| format!("#{:06x}", c.0 & 0xffffff)
        )
    );
    let Some(base) = base else {
        return full;
    };
    // Keep named styles effective in other editors: write only changed
    // attributes on direct runs, including explicit resets such as bold=false.
    let inherited = text_props(base, None);
    let own = crate::xml::parse(full.as_bytes()).expect("generated text properties");
    let inherited = crate::xml::parse(inherited.as_bytes()).expect("generated text properties");
    let mut attrs = String::new();
    for (name, value) in &own.attrs {
        if inherited.attrs.iter().any(|(n, v)| n == name && v == value) {
            continue;
        }
        let prefix = match name.as_str() {
            "font-name"
            | "text-position"
            | "text-underline-style"
            | "text-underline-type"
            | "text-underline-mode"
            | "text-line-through-style" => "style",
            "display" => "text",
            _ => "fo",
        };
        let _ = write!(attrs, " {prefix}:{name}=\"{}\"", escape(value));
    }
    format!("<style:text-properties{attrs}/>")
}

fn text_props_mask(c: &CharProps, mask: u16) -> String {
    let all = crate::xml::parse(text_props(c, None).as_bytes()).expect("generated properties");
    let mut out = String::from("<style:text-properties");
    for (name, value) in all.attrs {
        let bit = match name.as_str() {
            "font-name" => CharacterFormat::FONT,
            "font-size" => CharacterFormat::SIZE,
            "font-weight" => CharacterFormat::BOLD,
            "font-style" => CharacterFormat::ITALIC,
            "text-underline-style" | "text-underline-type" | "text-underline-mode" => {
                CharacterFormat::UNDERLINE
            }
            "text-line-through-style" => CharacterFormat::STRIKE,
            "font-variant" => CharacterFormat::SMALL_CAPS,
            "text-transform" => CharacterFormat::ALL_CAPS,
            "display" => CharacterFormat::HIDDEN,
            "color" => CharacterFormat::COLOR,
            "text-position" => CharacterFormat::POSITION,
            "letter-spacing" => CharacterFormat::SPACING,
            "background-color" => CharacterFormat::HIGHLIGHT,
            _ => continue,
        };
        if mask & bit == 0 {
            continue;
        }
        let prefix = match name.as_str() {
            "font-name"
            | "text-position"
            | "text-underline-style"
            | "text-underline-type"
            | "text-underline-mode"
            | "text-line-through-style" => "style",
            "display" => "text",
            _ => "fo",
        };
        let _ = write!(out, " {prefix}:{name}=\"{}\"", escape(&value));
    }
    out.push_str("/>");
    out
}

fn para_props(p: &ParaProps, parent: Option<&ParaProps>) -> String {
    let line = match p.line {
        LineSpacing::Auto => "fo:line-height=\"normal\"".into(),
        LineSpacing::Multiple(n) => format!("fo:line-height=\"{}%\"", n as f64 * 100. / 240.),
        LineSpacing::Exactly(n) => format!("fo:line-height=\"{}pt\"", points(n)),
        LineSpacing::AtLeast(n) => format!("style:line-height-at-least=\"{}pt\"", points(n)),
    };
    let fill = match p.shading_color {
        Some(c) => format!("#{:06x}", c.0),
        None => "transparent".into(),
    };
    let mut out = format!(
        r##"<style:paragraph-properties fo:text-align="{}" fo:margin-left="{}pt" fo:margin-right="{}pt" fo:margin-top="{}pt" fo:margin-bottom="{}pt" fo:text-indent="{}pt" {line} fo:break-before="{}" fo:keep-with-next="{}" fo:keep-together="{}" fo:background-color="{fill}""##,
        match p.align {
            Align::Left => "start",
            Align::Center => "center",
            Align::Right => "end",
            Align::Justify => "justify",
        },
        points(p.left),
        points(p.right),
        points(p.before),
        points(p.after),
        points(p.first),
        if p.page_break_before { "page" } else { "auto" },
        if p.keep_with_next { "always" } else { "auto" },
        if p.keep_together { "always" } else { "auto" }
    );
    if parent.map_or(p.tabs.is_empty(), |base| {
        p.tabs == base.tabs && (p.tabs.is_empty() || p.left == base.left)
    }) {
        out.push_str("/>");
        return out;
    }
    // ODT counts tab positions from the paragraph indent. An empty list
    // clears inherited stops.
    out.push_str("><style:tab-stops>");
    for tab in &p.tabs {
        let kind = match tab.align {
            TabAlign::Left => "left",
            TabAlign::Center => "center",
            TabAlign::Right => "right",
            TabAlign::Decimal => "char",
            TabAlign::Bar => continue,
        };
        let _ = write!(
            out,
            r#"<style:tab-stop style:position="{}pt" style:type="{kind}""#,
            points(tab.pos.saturating_sub(p.left))
        );
        if tab.align == TabAlign::Decimal {
            let on = escape_attr(&tab.on.to_string());
            let _ = write!(out, r#" style:char="{on}""#);
        }
        if let Some(leader) = tab.leader.fill_char() {
            let leader = escape_attr(&leader.to_string());
            let _ = write!(
                out,
                r#" style:leader-style="solid" style:leader-type="single" style:leader-text="{leader}""#
            );
        }
        out.push_str("/>");
    }
    out.push_str("</style:tab-stops></style:paragraph-properties>");
    out
}

/// The most columns a table's grid has. The reader takes no more.
const MAX_GRID: usize = 255;

/// A table's column edges, and where each row's cells lie among them.
struct Grid {
    /// Every cell edge of any row, left to right.
    edges: Vec<Twips>,
    /// Each row's own edges: each cell's left, then the last one's right.
    rows: Vec<Vec<Twips>>,
    /// Whether the edges are lengths. A table with more edges than a grid
    /// can have counts cells instead, and its columns have no widths.
    measured: bool,
}

impl Grid {
    fn new(rows: &[RowProps], text_width: Twips) -> Grid {
        let mut own: Vec<Vec<Twips>> = rows
            .iter()
            .map(|r| {
                let left = r.lefts(text_width).first().copied().unwrap_or(0);
                let mut x = left;
                let rights = r.cells.iter().map(|c| {
                    // A cell with no width still takes a column.
                    x = x.saturating_add(c.width.max(1));
                    x
                });
                std::iter::once(left).chain(rights).collect()
            })
            .collect();
        let mut edges: Vec<Twips> = own.concat();
        edges.sort_unstable();
        edges.dedup();
        let measured = edges.len() <= MAX_GRID + 1;
        if !measured {
            own = rows
                .iter()
                .map(|r| (0..=r.cells.len() as Twips).collect())
                .collect();
            edges = own.concat();
            edges.sort_unstable();
            edges.dedup();
        }
        Grid {
            edges,
            rows: own,
            measured,
        }
    }

    /// How many columns lie from `left` to `right`: the edges after
    /// `left` up to `right`, found in the sorted edges by halving, since a
    /// row may have thousands of cells.
    fn span(&self, left: Twips, right: Twips) -> usize {
        edges_between(&self.edges, left, right)
    }
}

/// How many of the sorted `edges` lie after `left`, up to `right`.
pub(crate) fn edges_between(edges: &[Twips], left: Twips, right: Twips) -> usize {
    let after_right = edges.partition_point(|&e| e <= right);
    let after_left = edges.partition_point(|&e| e <= left);
    after_right.saturating_sub(after_left)
}

/// The columns a cell spanning several has beyond its first.
fn covered(out: &mut String, n: usize) {
    if n > 0 {
        let _ = write!(
            out,
            r#"<table:covered-table-cell table:number-columns-repeated="{n}"/>"#
        );
    }
}

/// An empty cell across `span` columns where a row has none.
fn filler(out: &mut String, span: usize) {
    if span > 0 {
        let _ = write!(
            out,
            r#"<table:table-cell quill:filler="true" table:number-columns-spanned="{span}"><text:p/></table:table-cell>"#
        );
        covered(out, span - 1);
    }
}

/// A border as `fo:border` writes it. The widths are chosen so the reader
/// maps each back to the same line style.
fn border_value(line: &BorderLine) -> String {
    border_shape(line).map_or_else(
        || "none".to_string(),
        |kind| format!("{kind} #{:06x}", line.color.0 & 0xFF_FFFF),
    )
}

/// `style:border-line-width` for a line of two strokes: the inner stroke,
/// the gap and the outer stroke, so a thin-thick line keeps its weights.
/// None for other lines; a three-stroke line has no ODF form and is
/// written as a plain double line.
fn line_widths(edge: &str, line: &BorderLine) -> Option<String> {
    let strokes = line.style.strokes(line.points());
    let &[first, second] = strokes.as_slice() else {
        return None;
    };
    let gap = second.0 - (first.0 + first.1);
    // The top and left lines start outside; the bottom and right inside.
    let (inner, outer) = if matches!(edge, "top" | "left") {
        (second.1, first.1)
    } else {
        (first.1, second.1)
    };
    let pt = |v: f32| (v * 100.0).round() / 100.0;
    Some(format!("{}pt {}pt {}pt", pt(inner), pt(gap), pt(outer)))
}

struct Writer<'a> {
    doc: &'a Document,
    automatic: String,
    pictures: BTreeSet<u32>,
    serial: usize,
    labels: HashMap<u32, String>,
    notes: HashMap<u32, std::ops::Range<usize>>,
    /// Each annotation's paragraphs in the annotations story.
    comments: HashMap<u32, std::ops::Range<usize>>,
    /// The annotations whose office:annotation has been written at the
    /// start of the text they are about; their mark ends that text.
    opened: BTreeSet<u32>,
    /// Lists: each list's style name, the xml:id of the last text:list
    /// written on each style (a later one continues it, as Quill's lists
    /// on one definition count on from each other), and the levels each
    /// list starts again where it is first used.
    list_styles: HashMap<u32, String>,
    last_list: HashMap<String, String>,
    pending_starts: HashMap<u32, Vec<(u8, i32)>>,
    /// What each citation shows, by id.
    citations: HashMap<u32, String>,
    marked_sources: HashSet<&'a str>,
}

/// The text:list elements open around the paragraphs being written: the
/// list, how many levels deep, and whether the innermost has an open
/// text:list-item.
struct OpenList {
    list: u32,
    depth: usize,
    item: bool,
}

/// The opening and closing tags around a linked run's text, or empty
/// strings for a run that is not linked.
fn link_wrap(run: &Run) -> (String, &'static str) {
    match quill_core::link::get(run.chp.link) {
        Some(l) => (
            format!(
                r#"<text:a xlink:type="simple" xlink:href="{}"{}>"#,
                escape(&l.url),
                if l.new_window {
                    r#" office:target-frame-name="_blank" xlink:show="new""#
                } else {
                    ""
                }
            ),
            "</text:a>",
        ),
        None => (String::new(), ""),
    }
}

impl Writer<'_> {
    /// Close every open text:list-item and text:list.
    fn close_list(open: &mut Option<OpenList>, out: &mut String) {
        if let Some(o) = open.take() {
            for d in 0..o.depth {
                if o.item || d > 0 {
                    out.push_str("</text:list-item>");
                }
                out.push_str("</text:list>");
            }
        }
    }

    /// Open (or close) text:list and text:list-item elements so the next
    /// paragraph is an item of list `r.list` at level `r.level`.
    fn enter_list(
        &mut self,
        r: quill_core::numbering::ListRef,
        open: &mut Option<OpenList>,
        out: &mut String,
    ) {
        if open.as_ref().is_some_and(|o| o.list != r.list) {
            Self::close_list(open, out);
        }
        let o = match open {
            Some(o) => o,
            None => {
                let style = self.list_styles[&r.list].clone();
                let id = self.id("list");
                let _ = write!(out, r#"<text:list xml:id="{id}" text:style-name="{style}""#);
                if let Some(before) = self.last_list.insert(style, id) {
                    let _ = write!(out, r#" text:continue-list="{before}""#);
                }
                out.push('>');
                open.insert(OpenList {
                    list: r.list,
                    depth: 1,
                    item: false,
                })
            }
        };
        let target = r.level as usize + 1;
        while o.depth > target {
            if o.item {
                out.push_str("</text:list-item>");
            }
            out.push_str("</text:list>");
            o.depth -= 1;
            o.item = true;
        }
        while o.depth < target {
            if !o.item {
                out.push_str("<text:list-item>");
            }
            out.push_str("<text:list>");
            o.depth += 1;
            o.item = false;
        }
        if o.item {
            out.push_str("</text:list-item>");
        }
        // A level the list starts again, the first time it is used.
        let start = self.pending_starts.get_mut(&r.list).and_then(|starts| {
            let i = starts.iter().position(|s| s.0 == r.level)?;
            Some(starts.remove(i).1)
        });
        match start {
            Some(n) => {
                let _ = write!(out, r#"<text:list-item text:start-value="{n}">"#);
            }
            None => out.push_str("<text:list-item>"),
        }
        o.item = true;
    }

    fn id(&mut self, prefix: &str) -> String {
        self.serial += 1;
        format!("{prefix}{}", self.serial)
    }

    fn paragraph_style(&mut self, p: &ParaProps) -> String {
        let name = self.id("p");
        let style = if (p.style as usize) < self.doc.styles.styles.len() {
            p.style
        } else {
            0
        };
        let _ = write!(
            self.automatic,
            r#"<style:style style:name="{name}" style:family="paragraph" style:parent-style-name="s{style}">{} </style:style>"#,
            if *p == self.doc.styles.get(p.style).pap {
                String::new()
            } else {
                para_props(p, Some(&self.doc.styles.get(p.style).pap))
            }
        );
        name
    }

    /// A paragraph style that starts the paragraph in a new column: what
    /// follows a column break, which ODT keeps as a paragraph property.
    fn column_style(&mut self, p: &ParaProps) -> String {
        let name = self.id("p");
        let style = if (p.style as usize) < self.doc.styles.styles.len() {
            p.style
        } else {
            0
        };
        let props = para_props(
            &ParaProps {
                page_break_before: false,
                ..p.clone()
            },
            Some(&self.doc.styles.get(p.style).pap),
        )
        .replace(r#"fo:break-before="auto""#, r#"fo:break-before="column""#);
        let _ = write!(
            self.automatic,
            r#"<style:style style:name="{name}" style:family="paragraph" style:parent-style-name="s{style}">{props} </style:style>"#
        );
        name
    }

    /// A table-cell style for a cell's borders, shading and vertical
    /// alignment, one per distinct set.
    /// A style for a table: its width, where it sits between the margins,
    /// and the room above and below it. Returns the style's name.
    fn table_style(&mut self, rows: &[RowProps], grid: &Grid) -> String {
        let name = self.id("tbl");
        let first = rows.first();
        let mut props = match first.map(|r| r.align) {
            Some(Align::Center) => r#" table:align="center""#.to_string(),
            Some(Align::Right) => r#" table:align="right""#.to_string(),
            // Where the leftmost cell edge is, from the margin.
            _ => {
                let edge = if grid.measured {
                    grid.edges.first().copied().unwrap_or(0)
                } else {
                    first.map_or(0, |r| r.indent - r.gap / 2)
                };
                format!(r#" table:align="left" fo:margin-left="{}pt""#, points(edge))
            }
        };
        if grid.measured {
            let width = grid
                .edges
                .last()
                .unwrap_or(&0)
                .saturating_sub(*grid.edges.first().unwrap_or(&0));
            let _ = write!(props, r#" style:width="{}pt""#, points(width));
        }
        // The room above the table is kept on its first row, the room
        // below on its last.
        let _ = write!(
            props,
            r#" fo:margin-top="{}pt" fo:margin-bottom="{}pt""#,
            points(first.map_or(0, |r| r.spacing.before)),
            points(rows.last().map_or(0, |r| r.spacing.after))
        );
        if let Some(float) = first.and_then(|r| r.float.as_ref()) {
            let _ = write!(
                props,
                r#" quill:float="{}""#,
                crate::table_float::write(float)
            );
        }
        let _ = write!(
            self.automatic,
            r#"<style:style style:name="{name}" style:family="table"><style:table-properties{props}/></style:style>"#
        );
        name
    }

    fn cell_style(&mut self, cell: &CellProps, pad: quill_core::props::Padding) -> String {
        let name = self.id("c");
        let b = &cell.borders;
        let mut props = String::new();
        for (edge, line) in [
            ("top", b.top),
            ("bottom", b.bottom),
            ("left", b.left),
            ("right", b.right),
        ] {
            let _ = write!(props, r#" fo:border-{edge}="{}""#, border_value(&line));
            if let Some(widths) = line_widths(edge, &line) {
                let _ = write!(props, r#" style:border-line-width-{edge}="{widths}""#);
            }
        }
        // The padding the cell has, own or the table's, on each side.
        let _ = write!(
            props,
            r#" fo:padding-left="{}pt" fo:padding-top="{}pt" fo:padding-right="{}pt" fo:padding-bottom="{}pt""#,
            points(pad.left),
            points(pad.top),
            points(pad.right),
            points(pad.bottom)
        );
        if let Some(color) = cell.shading_color {
            let _ = write!(props, r##" fo:background-color="#{:06x}""##, color.0);
        }
        match cell.valign {
            VAlign::Top => {}
            VAlign::Center => props.push_str(r#" style:vertical-align="middle""#),
            VAlign::Bottom => props.push_str(r#" style:vertical-align="bottom""#),
        }
        let _ = write!(
            self.automatic,
            r#"<style:style style:name="{name}" style:family="table-cell"><style:table-cell-properties{props}/></style:style>"#
        );
        name
    }

    fn paragraph(&mut self, p: &Paragraph, out: &mut String, in_note: bool) {
        let leading_column_break =
            p.text.starts_with(chars::COLUMN_BREAK) && !p.pap.page_break_before;
        let name = if leading_column_break {
            self.column_style(&p.pap)
        } else {
            self.paragraph_style(&p.pap)
        };
        let _ = write!(out, r#"<text:p text:style-name="{name}">"#);
        let mut start = 0;
        for run in &p.runs {
            let t = self.run_style(p, run);
            // A linked run's text goes in a text:a inside its span.
            let (a_open, a_close) = link_wrap(run);
            // The text an annotation is about starts here: ODF puts the
            // annotation itself at the start, and its end where Quill's
            // mark is.
            let comment = run.chp.comment;
            if comment != 0 && !in_note && self.opened.insert(comment) {
                self.annotation(comment, out);
            }
            let _ = write!(out, r#"<text:span text:style-name="{t}">{a_open}"#);
            let end = start + run.len;
            let content_start = if start == 0 && leading_column_break {
                chars::COLUMN_BREAK.len_utf8()
            } else {
                start
            };
            for c in p.text[content_start..end].chars() {
                match c {
                    ' ' => out.push_str("<text:s/>"),
                    '\t' => out.push_str("<text:tab/>"),
                    chars::LINE_BREAK | '\n' => out.push_str("<text:line-break/>"),
                    chars::PAGE_BREAK | chars::COLUMN_BREAK => {
                        self.break_paragraph(p, c, &t, &a_open, a_close, out);
                    }
                    chars::OBJECT => self.object_run(run.chp.object, &a_open, out),
                    chars::FOOTNOTE => self.footnote_run(run.chp.object, in_note, out),
                    chars::ANNOTATION => self.annotation_mark(run.chp.object, in_note, out),
                    chars::CITATION => self.citation(run.chp.object, out, in_note),
                    chars::FIELD_PAGE => out.push_str("<text:page-number>1</text:page-number>"),
                    chars::FIELD_PAGES => out.push_str("<text:page-count>1</text:page-count>"),
                    chars::FIELD_DATE => out.push_str("<text:date>[Date]</text:date>"),
                    chars::FIELD_TIME => out.push_str("<text:time>[Time]</text:time>"),
                    c => out.push_str(&escape(&c.to_string())),
                }
            }
            out.push_str(a_close);
            out.push_str("</text:span>");
            start = end;
        }
        out.push_str("</text:p>\n");
    }

    /// The automatic text style for one run, named by a fresh id, with the
    /// paragraph style's character properties under the run's and its
    /// character style's.
    fn run_style(&mut self, p: &Paragraph, run: &Run) -> String {
        let t = self.id("t");
        let mut base = self.doc.styles.get(p.pap.style).chp;
        if let Some(style) = self.doc.styles.character(run.chp.character_style) {
            CharacterFormat::copy_fields(&mut base, style.format.props, style.format.mask);
            if style.format.mask & CharacterFormat::POSITION != 0 {
                base.position = run.chp.position.wrapping_add(1);
            }
            // A different position, so the run says its own.
            if style.format.mask & CharacterFormat::SCRIPT != 0 {
                base.position = run.chp.position.wrapping_add(1);
            }
        }
        let _ = write!(
            self.automatic,
            r#"<style:style style:name="{t}" style:family="text">{}</style:style>"#,
            text_props(&run.chp, Some(&base))
        );
        if let Some(style) = self.doc.styles.character(run.chp.character_style) {
            let at = self
                .automatic
                .rfind("<style:style")
                .expect("just wrote a text style");
            let end = self.automatic[at..].find('>').unwrap() + at;
            self.automatic.insert_str(
                end,
                &format!(
                    r#" style:parent-style-name="c{}" quill:character="{}" quill:direct="{}""#,
                    run.chp.character_style,
                    escape(&style.name),
                    run.chp.direct_format
                ),
            );
        }
        t
    }

    /// Break the paragraph at a page or column break: close the span and
    /// paragraph and open a new one in the style for the break.
    fn break_paragraph(
        &mut self,
        p: &Paragraph,
        c: char,
        t: &str,
        a_open: &str,
        a_close: &str,
        out: &mut String,
    ) {
        let next = if c == chars::PAGE_BREAK {
            let mut pap = p.pap.clone();
            pap.page_break_before = true;
            self.paragraph_style(&pap)
        } else {
            self.column_style(&p.pap)
        };
        let _ = write!(
            out,
            r#"{a_close}</text:span></text:p><text:p text:style-name="{next}"><text:span text:style-name="{t}">{a_open}"#
        );
    }

    /// A picture in the text, as an inline drawing frame (wrapped in its
    /// own link unless its run is already in one).
    fn object_run(&mut self, id: u32, a_open: &str, out: &mut String) {
        let Some(pic) = self.doc.exported_picture(id) else {
            return;
        };
        self.pictures.insert(id);
        // The picture's own link wraps its frame, unless
        // its run is already inside a link.
        let own = !pic.link.is_empty() && a_open.is_empty();
        if own {
            let _ = write!(
                out,
                r#"<draw:a xlink:type="simple" xlink:href="{}">"#,
                escape(&pic.link)
            );
        }
        let mut text = String::new();
        if !pic.caption.is_empty() {
            let _ = write!(text, "<svg:title>{}</svg:title>", escape(&pic.caption));
        }
        if !pic.description.is_empty() {
            let _ = write!(text, "<svg:desc>{}</svg:desc>", escape(&pic.description));
        }
        let _ = write!(
            out,
            r#"<draw:frame text:anchor-type="as-char" svg:width="{}pt" svg:height="{}pt"><draw:image xlink:href="Pictures/image{id}.{}" xlink:type="simple" xlink:show="embed" xlink:actuate="onLoad"/>{text}</draw:frame>"#,
            points(pic.size.0),
            points(pic.size.1),
            pic.format.extension()
        );
        if own {
            out.push_str("</draw:a>");
        }
    }

    /// A footnote reference in the text, with its note beside it. Notes
    /// hold no notes of their own.
    fn footnote_run(&mut self, id: u32, in_note: bool, out: &mut String) {
        if in_note {
            return;
        }
        let Some(range) = self.notes.get(&id).cloned() else {
            return;
        };
        let label = escape(self.labels.get(&id).map(String::as_str).unwrap_or("*"));
        let _ = write!(
            out,
            r#"<text:note text:id="note{id}" text:note-class="footnote"><text:note-citation>{label}</text:note-citation><text:note-body>"#
        );
        for p in &self.doc.notes.paras[range] {
            self.paragraph(p, out, true);
        }
        out.push_str("</text:note-body></text:note>");
    }

    /// An annotation's start or end marker.
    fn annotation_mark(&mut self, id: u32, in_note: bool, out: &mut String) {
        if in_note {
            // Quill keeps annotations in the main text only.
        } else if self.opened.contains(&id) {
            let _ = write!(
                out,
                r#"<office:annotation-end office:name="{}"/>"#,
                annotation_name(id)
            );
        } else {
            self.annotation(id, out);
        }
    }

    /// Annotation `id` as office:annotation (ODF 1.3 Part 3, 14.1): who
    /// and when, the initials and its paragraphs, named so that its end
    /// (office:annotation-end) and replies to it can refer to it. A reply and the
    /// resolved state are LibreOffice's extensions, loext:parent-name and
    /// loext:resolved, as LibreOffice writes them.
    fn annotation(&mut self, id: u32, out: &mut String) {
        let info = self
            .doc
            .annotation_info
            .get(&id)
            .cloned()
            .unwrap_or_default();
        let _ = write!(
            out,
            r#"<office:annotation office:name="{}""#,
            annotation_name(id)
        );
        if let Some(parent) = info.parent {
            let _ = write!(out, r#" loext:parent-name="{}""#, annotation_name(parent));
        }
        if info.done {
            out.push_str(r#" loext:resolved="true""#);
        }
        out.push('>');
        if !info.author.is_empty() {
            let _ = write!(out, "<dc:creator>{}</dc:creator>", escape(&info.author));
        }
        // dc:date is an xsd:dateTime; a bare day, from an older file, goes
        // in meta:date-string instead.
        if info.date.contains('T') {
            let _ = write!(out, "<dc:date>{}</dc:date>", escape(&info.date));
        } else if !info.date.is_empty() {
            let _ = write!(
                out,
                "<meta:date-string>{}</meta:date-string>",
                escape(&info.date)
            );
        }
        if !info.initials.is_empty() {
            let _ = write!(
                out,
                "<meta:creator-initials>{}</meta:creator-initials>",
                escape(&info.initials)
            );
        }
        let range = self.comments.get(&id).cloned().unwrap_or(0..0);
        let paras = crate::export::annotation_paras(&self.doc.annotations.paras[range]);
        if paras.is_empty() {
            out.push_str("<text:p/>");
        }
        // The annotation's own mark starts its first paragraph; written
        // as part of an aside, it is left out.
        for para in &paras {
            self.paragraph(para, out, true);
        }
        out.push_str("</office:annotation>");
    }

    /// A citation: a bibliography mark with its source's fields, showing the
    /// text the citation has. A source nobody can find is only its text.
    fn citation(&mut self, id: u32, out: &mut String, aside: bool) {
        let shown = escape(self.citations.get(&id).map_or("(?)", String::as_str));
        let doc = self.doc;
        let mut marks = Vec::new();
        if let Some(c) = doc.citation(id) {
            for (k, e) in c.entries.iter().enumerate() {
                let Some(s) = doc.source(&e.tag) else {
                    continue;
                };
                let mut attrs = crate::odt_sources::mark_attributes(s);
                attrs.push_str(&crate::odt_sources::citation_attributes(
                    e,
                    doc.props.citation_style,
                ));
                if k != 0 {
                    // Another source of the same citation.
                    attrs.push_str(r#" qref:cite-part="1""#);
                }
                marks.push((k, s.tag.as_str(), attrs));
            }
        }
        if marks.first().is_none_or(|m| m.0 != 0) {
            out.push_str(&shown);
            return;
        }
        for (k, tag, attrs) in marks {
            if !aside {
                self.marked_sources.insert(tag);
            }
            let text = if k == 0 { shown.as_str() } else { "" };
            let _ = write!(
                out,
                "<text:bibliography-mark{attrs}>{text}</text:bibliography-mark>"
            );
        }
    }

    /// The main text, with the bibliography as one.
    fn main_story(&mut self, out: &mut String) {
        let doc = self.doc;
        let paras = &doc.main.paras;
        let bibliography = doc
            .props
            .bibliography
            .as_ref()
            .and_then(|o| doc.existing_bibliography().map(|r| (o, r)))
            .filter(|(_, r)| paras[r.clone()].iter().all(|p| !p.pap.in_table));
        let Some((options, range)) = bibliography else {
            return self.story(paras, out);
        };
        self.story(&paras[..range.start], out);
        let _ = write!(
            out,
            r#"<text:bibliography text:name="Bibliography1" qref:cited-only="{}"><text:bibliography-source/><text:index-body>"#,
            options.cited_only
        );
        for p in &paras[range.clone()] {
            self.paragraph(p, out, false);
        }
        out.push_str("</text:index-body></text:bibliography>");
        self.story(&paras[range.end..], out);
    }

    fn story(&mut self, paras: &[Paragraph], out: &mut String) {
        self.story_at(paras, 0, out);
    }

    /// The paragraphs of a story, or of a cell `level` tables deep.
    fn story_at(&mut self, paras: &[Paragraph], level: u8, out: &mut String) {
        let mut open = None;
        for block in blocks_at(paras, level) {
            match block {
                Block::Paragraph(p) => {
                    match p
                        .pap
                        .list
                        .filter(|r| self.list_styles.contains_key(&r.list))
                    {
                        Some(r) => self.enter_list(r, &mut open, out),
                        None => Self::close_list(&mut open, out),
                    }
                    self.paragraph(p, out, false)
                }
                Block::Table(rows) => {
                    Self::close_list(&mut open, out);
                    self.table(paras, rows, level, out);
                }
            }
        }
        Self::close_list(&mut open, out);
    }

    /// A table of the paragraphs of `rows`, in a cell `level` tables deep.
    /// Its columns lie between every cell edge of any row, so each cell
    /// spans one or more of them.
    fn table(&mut self, paras: &[Paragraph], rows: Vec<Row>, level: u8, out: &mut String) {
        let text_width = self.doc.props.text_width();
        let mut all: Vec<_> = rows
            .iter()
            .map(|r| quill_core::table::row_props(paras, r, text_width))
            .collect();
        // OpenDocument has no cell spacing: the outline round spaced cells
        // is kept on the cells along the table's edge.
        quill_core::table::fold_outline(&mut all);
        let grid = Grid::new(&all, text_width);
        let name = self.id("Table");
        let style = self.table_style(&all, &grid);
        let _ = write!(
            out,
            r#"<table:table table:name="{name}" table:style-name="{style}">"#
        );
        if let Some(alt) = quill_core::table::alt_text(&all) {
            for (element, value) in [("title", &alt.title), ("desc", &alt.description)] {
                if !value.is_empty() {
                    let _ = write!(out, "<table:{element}>{}</table:{element}>", escape(value));
                }
            }
        }
        self.columns(&grid, out);
        let merged = quill_core::table::merges(&all, text_width);
        // The rows that repeat on each page are the ones at the top.
        let headers = all.iter().take_while(|r| r.repeat_header).count();
        if headers > 0 {
            out.push_str("<table:table-header-rows>");
        }
        for (r, row) in rows.into_iter().enumerate() {
            let props = &all[r];
            let style = self.row_style(props);
            let _ = write!(out, "<table:table-row{style}>");
            let edges = &grid.rows[r];
            // A row starting further in than the table, or ending short of
            // it, has empty cells of Quill's own to fill the grid.
            filler(out, grid.span(grid.edges[0], edges[0]));
            for (i, (a, b)) in row.cells.into_iter().enumerate() {
                let span = grid.span(edges[i], edges[i + 1]);
                // A cell under the top of a vertical merge is covered by it.
                let mut spanned = match merged[r][i] {
                    Merged::Under => {
                        covered(out, span);
                        continue;
                    }
                    Merged::Top(n) => format!(" table:number-rows-spanned=\"{n}\""),
                    Merged::No => String::new(),
                };
                if span > 1 {
                    let _ = write!(spanned, " table:number-columns-spanned=\"{span}\"");
                }
                let style = self.cell_style(&props.cells[i], props.padding_wanted(i));
                let _ = write!(
                    out,
                    "<table:table-cell table:style-name=\"{style}\"{spanned} office:value-type=\"string\">"
                );
                self.story_at(&paras[a..=b], level + 1, out);
                out.push_str("</table:table-cell>");
                covered(out, span.saturating_sub(1));
            }
            let end = edges.last().copied().unwrap_or(0);
            filler(out, grid.span(end, grid.edges.last().copied().unwrap_or(0)));
            out.push_str("</table:table-row>");
            if r + 1 == headers {
                out.push_str("</table:table-header-rows>");
            }
        }
        out.push_str("</table:table>\n");
    }

    /// The attribute naming a style that sets a row's height and whether
    /// it may break across pages. A row with neither needs none.
    fn row_style(&mut self, row: &RowProps) -> String {
        let mut props = match row.height {
            RowHeight::Auto => String::new(),
            RowHeight::AtLeast(h) => format!(r#"style:min-row-height="{}pt""#, points(h)),
            RowHeight::Exactly(h) => format!(r#"style:row-height="{}pt""#, points(h)),
        };
        if row.keep_whole {
            props.push_str(r#" fo:keep-together="always""#);
        }
        if props.is_empty() {
            return String::new();
        }
        let name = self.id("row");
        let _ = write!(
            self.automatic,
            r#"<style:style style:name="{name}" style:family="table-row"><style:table-row-properties {props}/></style:style>"#
        );
        format!(r#" table:style-name="{name}""#)
    }

    /// The table's columns, each with its width.
    fn columns(&mut self, grid: &Grid, out: &mut String) {
        if !grid.measured {
            let n = grid.edges.len().saturating_sub(1).max(1);
            let _ = write!(
                out,
                r#"<table:table-column table:number-columns-repeated="{n}"/>"#
            );
            return;
        }
        for pair in grid.edges.windows(2) {
            let name = self.id("col");
            let _ = write!(
                self.automatic,
                r#"<style:style style:name="{name}" style:family="table-column"><style:table-column-properties style:column-width="{}pt"/></style:style>"#,
                points(pair[1].saturating_sub(pair[0]))
            );
            let _ = write!(out, r#"<table:table-column table:style-name="{name}"/>"#);
        }
    }

    /// A text:list-style for each list definition, and one of its own for
    /// a list that replaces whole levels of its definition. Returns the
    /// styles to put among the automatic styles.
    fn list_styles(&mut self) -> String {
        let numbering = &self.doc.styles.numbering;
        let mut styles = String::new();
        let mut written: HashMap<u32, String> = HashMap::new();
        for (i, list) in numbering.lists.iter().enumerate() {
            let id = i as u32 + 1;
            let Some(levels) = numbering.levels(id) else {
                continue;
            };
            let own = list.overrides.iter().any(|o| o.definition.is_some());
            let name = if own {
                let name = format!("LI{id}");
                list_style(&mut styles, &name, &levels, self.doc);
                name
            } else {
                written
                    .entry(list.definition)
                    .or_insert_with(|| {
                        let name = format!("L{}", list.definition + 1);
                        list_style(&mut styles, &name, &levels, self.doc);
                        name
                    })
                    .clone()
            };
            self.list_styles.insert(id, name);
            let starts: Vec<(u8, i32)> = list
                .overrides
                .iter()
                .filter_map(|o| Some((o.level, o.start?)))
                .collect();
            if !starts.is_empty() {
                self.pending_starts.insert(id, starts);
            }
        }
        styles
    }
}

/// A list style's levels as ODF writes them: the number's format, the
/// numbers of `display-levels` levels joined by dots between a prefix and
/// a suffix, or a bullet; where it starts; and the indents. A level text
/// ODF cannot say that way keeps its own level's number between the text
/// around it.
fn list_style(
    out: &mut String,
    name: &str,
    levels: &[quill_core::numbering::ListLevel],
    doc: &Document,
) {
    use quill_core::numbering::{LevelAlign, LevelSuffix};
    let _ = write!(out, r#"<text:list-style style:name="{name}">"#);
    for (i, l) in levels
        .iter()
        .enumerate()
        .take(quill_core::numbering::LEVELS)
    {
        let level = i + 1;
        let props = format!(
            r#"<style:list-level-properties text:list-level-position-and-space-mode="label-alignment" fo:text-align="{}"><style:list-level-label-alignment text:label-followed-by="{}"{} fo:text-indent="{}pt" fo:margin-left="{}pt"/></style:list-level-properties>"#,
            match l.align {
                LevelAlign::Start => "start",
                LevelAlign::Center => "center",
                LevelAlign::End => "end",
            },
            match l.suffix {
                LevelSuffix::Tab => "listtab",
                LevelSuffix::Space => "space",
                LevelSuffix::Nothing => "nothing",
            },
            match (l.suffix, l.tab) {
                (LevelSuffix::Tab, Some(t)) =>
                    format!(r#" text:list-tab-stop-position="{}pt""#, points(t)),
                (LevelSuffix::Tab, None) =>
                    format!(r#" text:list-tab-stop-position="{}pt""#, points(l.left)),
                _ => String::new(),
            },
            points(-l.hanging),
            points(l.left)
        );
        let font = if l.chp.mask & CharacterFormat::FONT != 0 {
            format!(
                r#"<style:text-properties fo:font-family="{}"/>"#,
                escape(doc.font_name(l.chp.props.font))
            )
        } else {
            String::new()
        };
        if l.is_bullet() {
            let bullet = quill_core::numbering::bullet_text(&l.text);
            let c = bullet.chars().next().unwrap_or('\u{2022}');
            // A Symbol or Wingdings bullet is written as the Unicode one
            // it shows as, without the font that drew the old code.
            let font = if bullet == l.text {
                font
            } else {
                String::new()
            };
            let _ = write!(
                out,
                r#"<text:list-level-style-bullet text:level="{level}" text:bullet-char="{}">{props}{font}</text:list-level-style-bullet>"#,
                escape(&c.to_string())
            );
            continue;
        }
        let (prefix, suffix, shown) = odf_number_text(&l.text, level);
        let format = match l.format.as_str() {
            "lowerLetter" | "lowerAlphabetic" => "a",
            "upperLetter" | "upperAlphabetic" => "A",
            "lowerRoman" => "i",
            "upperRoman" => "I",
            "none" => "",
            _ => "1",
        };
        let letter_sync = match l.format.as_str() {
            "lowerLetter" | "upperLetter" => r#" style:num-letter-sync="true""#,
            "lowerAlphabetic" | "upperAlphabetic" => r#" style:num-letter-sync="false""#,
            _ => "",
        };
        let _ = write!(
            out,
            r#"<text:list-level-style-number text:level="{level}" style:num-prefix="{}" style:num-suffix="{}" style:num-format="{format}"{letter_sync} text:display-levels="{shown}" text:start-value="{}">{props}{font}</text:list-level-style-number>"#,
            escape(&prefix),
            escape(&suffix),
            l.start.max(0)
        );
    }
    out.push_str("</text:list-style>");
}

/// A level text (`%1.%2.`) as ODF's prefix, suffix and number of levels
/// shown: the numbers must be the levels down to this one, joined by
/// dots. Otherwise this level's number alone, with the text around it.
fn odf_number_text(text: &str, level: usize) -> (String, String, usize) {
    let mut marks = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'%' && (b'1'..=b'9').contains(&bytes[i + 1]) {
            marks.push((i, (bytes[i + 1] - b'0') as usize));
            i += 2;
        } else {
            i += 1;
        }
    }
    let strip = |s: &str| {
        let mut out = String::new();
        let mut chars = s.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '%' && chars.peek().is_some_and(|d| ('1'..='9').contains(d)) {
                chars.next();
            } else {
                out.push(c);
            }
        }
        out
    };
    let Some(&(last, n)) = marks.last() else {
        return (text.to_string(), String::new(), 1);
    };
    let k = marks.len();
    let dotted = n == level
        && marks
            .iter()
            .enumerate()
            .all(|(j, &(_, m))| m + k == level + j + 1)
        && marks.windows(2).all(|w| &text[w[0].0 + 2..w[1].0] == ".");
    let (first, shown) = if dotted { (marks[0].0, k) } else { (last, 1) };
    (strip(&text[..first]), strip(&text[last + 2..]), shown)
}

pub fn write(doc: &Document, now: u64) -> Vec<u8> {
    let mut writer = Writer {
        doc,
        automatic: String::new(),
        pictures: BTreeSet::new(),
        serial: 0,
        labels: doc.note_labels(None),
        notes: doc.note_ranges(),
        comments: doc.annotation_ranges(),
        opened: BTreeSet::new(),
        list_styles: HashMap::new(),
        last_list: HashMap::new(),
        pending_starts: HashMap::new(),
        marked_sources: HashSet::new(),
        citations: if doc.citations.is_empty() {
            HashMap::new()
        } else {
            doc.citation_labels()
        },
    };
    let list_styles = writer.list_styles();
    writer.automatic.push_str(&list_styles);
    let mut body = String::new();
    writer.main_story(&mut body);
    let mut fonts = String::new();
    for (id, name) in doc.fonts.iter().enumerate() {
        // CSS-style font-family strings need quoting inside this XML attribute.
        let quoted = |name: &str| {
            let name = name.replace('\\', "\\\\").replace('\'', "\\'");
            format!("'{name}'")
        };
        let mut family = quoted(name);
        // The font to show it in where it is missing comes after it.
        if let Some(alternate) = doc.font_alternates.get(&name.to_lowercase()) {
            family.push_str(", ");
            family.push_str(&quoted(alternate));
        }
        let _ = write!(
            fonts,
            r#"<style:font-face style:name="f{id}" svg:font-family="{}"/>"#,
            escape(&family)
        );
    }
    let mut named = String::new();
    for (id, style) in doc.styles.styles.iter().enumerate() {
        let _ = write!(
            named,
            r#"<style:style style:name="s{id}" style:display-name="{}" style:family="paragraph">{}{}</style:style>"#,
            escape(&style.name),
            para_props(&style.pap, None),
            text_props(&style.chp, None)
        );
    }
    let content = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document-content {NS}><office:font-face-decls>{fonts}</office:font-face-decls><office:automatic-styles>{}</office:automatic-styles><office:body><office:text>{body}</office:text></office:body></office:document-content>"#,
        writer.automatic
    );
    let p = &doc.props;
    for (i, style) in doc.styles.characters.iter().enumerate() {
        let _ = write!(
            named,
            r#"<style:style style:name="c{}" style:display-name="{}" style:family="text" quill:character-format="{}" quill:character-font="{}">{}</style:style>"#,
            i + 1,
            escape(&style.name),
            crate::character_styles::encode(style.format),
            escape(doc.font_name(style.format.props.font)),
            text_props_mask(&style.format.props, style.format.mask)
        );
    }
    // ODF has no gutter, so the gutter is folded into the left margin, which
    // is the inside margin when the page is mirrored.
    let usage = if p.mirror_margins {
        r#" style:page-usage="mirrored""#
    } else {
        ""
    };
    let styles = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document-styles {NS}><office:font-face-decls>{fonts}</office:font-face-decls><office:styles>{named}</office:styles><office:automatic-styles><style:page-layout style:name="Page"{usage}><style:page-layout-properties fo:page-width="{}pt" fo:page-height="{}pt" style:print-orientation="{}" fo:margin-top="{}pt" fo:margin-bottom="{}pt" fo:margin-left="{}pt" fo:margin-right="{}pt"/></style:page-layout></office:automatic-styles><office:master-styles><style:master-page style:name="Standard" style:page-layout-name="Page"/></office:master-styles></office:document-styles>"#,
        points(p.page_width),
        points(p.page_height),
        if p.page_width > p.page_height {
            "landscape"
        } else {
            "portrait"
        },
        points(p.margin_top),
        points(p.margin_bottom),
        points(p.margin_left.saturating_add(p.gutter)),
        points(p.margin_right)
    );
    let mut manifest = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.3"><manifest:file-entry manifest:full-path="/" manifest:media-type="{MIME}"/><manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/><manifest:file-entry manifest:full-path="styles.xml" manifest:media-type="text/xml"/><manifest:file-entry manifest:full-path="meta.xml" manifest:media-type="text/xml"/>"#
    );
    let mut zip = zip::Writer::new(now);
    zip.add_stored("mimetype", MIME.as_bytes());
    zip.add("content.xml", content.as_bytes());
    zip.add("styles.xml", styles.as_bytes());
    let uncited = crate::odt_sources::uncited_metadata(doc, &writer.marked_sources);
    let meta = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document-meta {NS}><office:meta><dc:title>{}</dc:title><dc:creator>{}</dc:creator><dc:subject>{}</dc:subject>{uncited}</office:meta></office:document-meta>"#,
        escape(&doc.summary.title),
        escape(&doc.summary.author),
        escape(&doc.summary.subject)
    );
    zip.add("meta.xml", meta.as_bytes());
    for id in writer.pictures {
        let pic = doc.picture(id).unwrap();
        let path = format!("Pictures/image{id}.{}", pic.format.extension());
        zip.add(&path, &pic.data);
        let _ = write!(
            manifest,
            r#"<manifest:file-entry manifest:full-path="{path}" manifest:media-type="{}"/>"#,
            pic.format.mime()
        );
    }
    manifest.push_str("</manifest:manifest>");
    zip.add("META-INF/manifest.xml", manifest.as_bytes());
    zip.finish()
}

/// The office:name an annotation is written under.
fn annotation_name(id: u32) -> String {
    format!("__Annotation__{id}")
}

#[cfg(test)]
mod tests {
    /// ODF shows several levels only when they are the levels down to this
    /// one joined by dots. Any other level text keeps this level's number
    /// with the text around it, the compromise in KNOWN-ISSUES.md.
    #[test]
    fn odf_number_text_keeps_what_odf_can_show() {
        let level_text = super::odf_number_text;
        assert_eq!(level_text("%1.", 1), (String::new(), ".".into(), 1));
        assert_eq!(level_text("%1.%2.", 2), (String::new(), ".".into(), 2));
        assert_eq!(level_text("%1.%2.%3.", 3), (String::new(), ".".into(), 3));
        assert_eq!(
            level_text("Chapter %1.", 1),
            ("Chapter ".into(), ".".into(), 1)
        );
        // Not joined by dots, so only this level's number is shown.
        assert_eq!(level_text("%1-%2.", 2), ("-".into(), ".".into(), 1));
        // A level text naming another level is not this level's number.
        assert_eq!(level_text("%2.", 1), (String::new(), ".".into(), 1));
        // A percent that is not a level mark stays as text.
        assert_eq!(level_text("100% %1.", 1), ("100% ".into(), ".".into(), 1));
        assert_eq!(
            level_text("No marks", 1),
            ("No marks".into(), String::new(), 1)
        );
    }

    #[test]
    fn text_without_underline_names_no_underline_type() {
        // LibreOffice underlines text whose type is "single", whatever
        // the style says.
        let out = super::text_props(&Default::default(), None);
        assert!(
            out.contains(r#"style:text-underline-style="none""#),
            "{out}"
        );
        assert!(out.contains(r#"style:text-underline-type="none""#), "{out}");
        let under = quill_core::CharProps {
            underline: quill_core::props::Underline::Single,
            ..Default::default()
        };
        let out = super::text_props(&under, None);
        assert!(
            out.contains(r#"style:text-underline-type="single""#),
            "{out}"
        );
    }
}
