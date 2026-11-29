//! OpenDocument Text 1.3 export. No private document payload or external tools.

use crate::export::{Block, blocks_at, escape, points};
use crate::zip;
use quill_core::Document;
use quill_core::para::{Paragraph, chars};
use quill_core::props::{
    Align, BorderLine, BorderStyle, CellProps, CharProps, LineSpacing, ParaProps, Underline, VAlign,
};
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;

const MIME: &str = "application/vnd.oasis.opendocument.text";
const NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:quill="urn:quill:character-styles:1" office:version="1.3""#;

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

thread_local! {
    /// The superscript and subscript sizes of the document being written,
    /// which ODT holds on each style rather than once.
    static SCRIPTS: std::cell::Cell<quill_core::ScriptSizes> =
        std::cell::Cell::new(quill_core::ScriptSizes::default());
}

/// ODT's text-position: how far up (or down, negative) in percent of the
/// size, and how big. A superscript or subscript says how big it is drawn;
/// a shift set by hand keeps the full size.
fn text_position(c: &CharProps) -> String {
    let by_hand = c.position as f64 * 100. / (c.size.max(1) as f64 * 10.);
    let s = SCRIPTS.with(|s| s.get());
    match c.script {
        quill_core::Script::None => format!("{by_hand}% 100%"),
        quill_core::Script::Super => format!("{}% {}%", by_hand + s.raise as f64, s.super_size),
        quill_core::Script::Sub => format!("{}% {}%", by_hand - s.drop as f64, s.sub_size),
    }
}

fn text_props(c: &CharProps, base: Option<&CharProps>) -> String {
    let full = format!(
        r##"<style:text-properties style:font-name="f{}" fo:font-size="{}pt" fo:font-weight="{}" fo:font-style="{}" fo:color="#{:06x}" fo:font-variant="{}" fo:text-transform="{}" fo:letter-spacing="{}pt" text:display="{}" style:text-outline="{}" fo:text-shadow="{}" style:text-position="{}" style:text-underline-style="{}" style:text-underline-type="{}" style:text-underline-mode="{}" style:text-line-through-style="{}"/>"##,
        c.font,
        points(c.size as i32 * 10),
        if c.bold { "bold" } else { "normal" },
        if c.italic { "italic" } else { "normal" },
        c.color.0 & 0xffffff,
        if c.small_caps { "small-caps" } else { "normal" },
        if c.all_caps { "uppercase" } else { "none" },
        points(c.spacing),
        if c.hidden { "none" } else { "true" },
        c.outline,
        if c.shadow { "1pt 1pt #808080" } else { "none" },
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
        if c.strike { "solid" } else { "none" }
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
            | "text-outline"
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
            "font-name" => 0,
            "font-size" => 1,
            "font-weight" => 2,
            "font-style" => 3,
            "text-underline-style" | "text-underline-type" | "text-underline-mode" => 4,
            "text-line-through-style" => 5,
            "text-outline" => 6,
            "text-shadow" => 7,
            "font-variant" => 8,
            "text-transform" => 9,
            "display" => 10,
            "color" => 11,
            "text-position" => 12,
            "letter-spacing" => 13,
            _ => continue,
        };
        if mask & (1 << bit) == 0 {
            continue;
        }
        let prefix = match name.as_str() {
            "font-name"
            | "text-outline"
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

fn para_props(p: &ParaProps) -> String {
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
    format!(
        r##"<style:paragraph-properties fo:text-align="{}" fo:margin-left="{}pt" fo:margin-right="{}pt" fo:margin-top="{}pt" fo:margin-bottom="{}pt" fo:text-indent="{}pt" {line} fo:break-before="{}" fo:keep-with-next="{}" fo:keep-together="{}" fo:background-color="{fill}"/>"##,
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
    )
}

/// A border as `fo:border` writes it. The widths are chosen so the reader
/// maps each back to the same line style.
fn border_value(line: &BorderLine) -> String {
    let kind = match line.style {
        BorderStyle::None => return "none".to_string(),
        BorderStyle::Dotted => "0.5pt dotted",
        BorderStyle::Hairline => "0.25pt solid",
        BorderStyle::Single => "0.5pt solid",
        BorderStyle::Thick => "3pt solid",
        BorderStyle::Double => "1.5pt double",
    };
    format!("{kind} #{:06x}", line.color.0 & 0xFF_FFFF)
}

struct Writer<'a> {
    doc: &'a Document,
    automatic: String,
    pictures: BTreeSet<u32>,
    serial: usize,
    labels: HashMap<u32, String>,
    notes: HashMap<u32, std::ops::Range<usize>>,
}

impl Writer<'_> {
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
                para_props(p)
            }
        );
        name
    }

    /// A table-cell style for a cell's borders, shading and vertical
    /// alignment, one per distinct set.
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
        let name = self.paragraph_style(&p.pap);
        let _ = write!(out, r#"<text:p text:style-name="{name}">"#);
        let mut start = 0;
        for run in &p.runs {
            let t = self.id("t");
            let mut base = self.doc.styles.get(p.pap.style).chp;
            if let Some(style) = self.doc.styles.character(run.chp.character_style) {
                quill_core::character_styles::CharacterFormat::copy_fields(
                    &mut base,
                    style.format.props,
                    style.format.mask,
                );
                if style.format.mask & (1 << 12) != 0 {
                    base.position = run.chp.position.wrapping_add(1);
                }
                // A different position, so the run says its own.
                if style.format.mask & (1 << 14) != 0 {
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
            // A linked run's text goes in a text:a inside its span.
            let (a_open, a_close) = match quill_core::link::get(run.chp.link) {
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
            };
            let _ = write!(out, r#"<text:span text:style-name="{t}">{a_open}"#);
            let end = start + run.len;
            for c in p.text[start..end].chars() {
                match c {
                    ' ' => out.push_str("<text:s/>"),
                    '\t' => out.push_str("<text:tab/>"),
                    chars::LINE_BREAK | '\n' => out.push_str("<text:line-break/>"),
                    chars::PAGE_BREAK => {
                        let mut pap = p.pap.clone();
                        pap.page_break_before = true;
                        let next = self.paragraph_style(&pap);
                        let _ = write!(
                            out,
                            r#"{a_close}</text:span></text:p><text:p text:style-name="{next}"><text:span text:style-name="{t}">{a_open}"#
                        );
                    }
                    chars::OBJECT => {
                        let id = run.chp.object;
                        if let Some(pic) = self.doc.picture(id) {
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
                                let _ =
                                    write!(text, "<svg:title>{}</svg:title>", escape(&pic.caption));
                            }
                            if !pic.description.is_empty() {
                                let _ = write!(
                                    text,
                                    "<svg:desc>{}</svg:desc>",
                                    escape(&pic.description)
                                );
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
                    }
                    chars::FOOTNOTE if !in_note => {
                        let id = run.chp.object;
                        if let Some(range) = self.notes.get(&id).cloned() {
                            let label =
                                escape(self.labels.get(&id).map(String::as_str).unwrap_or("*"));
                            let _ = write!(
                                out,
                                r#"<text:note text:id="note{id}" text:note-class="footnote"><text:note-citation>{label}</text:note-citation><text:note-body>"#
                            );
                            for p in &self.doc.notes.paras[range] {
                                self.paragraph(p, out, true);
                            }
                            out.push_str("</text:note-body></text:note>");
                        }
                    }
                    chars::FOOTNOTE => {}
                    chars::ANNOTATION => {
                        if !in_note {
                            let _ = write!(
                                out,
                                "<office:annotation><text:p>{}</text:p></office:annotation>",
                                escape(&self.doc.annotation_text(run.chp.object))
                            );
                        }
                    }
                    chars::FIELD_PAGE => out.push_str("<text:page-number>1</text:page-number>"),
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

    fn story(&mut self, paras: &[Paragraph], out: &mut String) {
        self.story_at(paras, 0, out);
    }

    /// The paragraphs of a story, or of a cell `level` tables deep.
    fn story_at(&mut self, paras: &[Paragraph], level: u8, out: &mut String) {
        for block in blocks_at(paras, level) {
            match block {
                Block::Paragraph(p) => self.paragraph(p, out, false),
                Block::Table(rows) => {
                    let name = self.id("Table");
                    let columns = rows.iter().map(|r| r.cells.len()).max().unwrap_or(1);
                    let _ = write!(
                        out,
                        r#"<table:table table:name="{name}"><table:table-column table:number-columns-repeated="{columns}"/>"#
                    );
                    let text_width = self.doc.props.text_width();
                    let all: Vec<_> = rows
                        .iter()
                        .map(|r| quill_core::table::row_props(paras, r, text_width))
                        .collect();
                    let merged = quill_core::table::merges(&all, text_width);
                    for (r, row) in rows.into_iter().enumerate() {
                        out.push_str("<table:table-row>");
                        let props = &all[r];
                        let n = row.cells.len();
                        for (i, (a, b)) in row.cells.into_iter().enumerate() {
                            // A cell under the top of a vertical merge is
                            // covered by it.
                            let spanned = match merged[r][i] {
                                quill_core::table::Merged::Under => {
                                    out.push_str("<table:covered-table-cell/>");
                                    continue;
                                }
                                quill_core::table::Merged::Top(n) => {
                                    format!(" table:number-rows-spanned=\"{n}\"")
                                }
                                quill_core::table::Merged::No => String::new(),
                            };
                            let style = self.cell_style(&props.cells[i], props.padding_wanted(i));
                            let _ = write!(
                                out,
                                "<table:table-cell table:style-name=\"{style}\"{spanned} office:value-type=\"string\">"
                            );
                            self.story_at(&paras[a..=b], level + 1, out);
                            out.push_str("</table:table-cell>");
                        }
                        for _ in n..columns {
                            out.push_str("<table:table-cell><text:p/></table:table-cell>");
                        }
                        out.push_str("</table:table-row>");
                    }
                    out.push_str("</table:table>\n");
                }
            }
        }
    }
}

pub fn write(doc: &Document, now: u64) -> Vec<u8> {
    SCRIPTS.with(|s| s.set(doc.props.scripts));
    let mut writer = Writer {
        doc,
        automatic: String::new(),
        pictures: BTreeSet::new(),
        serial: 0,
        labels: doc.note_labels(None),
        notes: doc.note_ranges(),
    };
    let mut body = String::new();
    writer.story(&doc.main.paras, &mut body);
    let mut fonts = String::new();
    for (id, name) in doc.fonts.iter().enumerate() {
        // CSS-style font-family strings need quoting inside this XML attribute.
        let name = name.replace('\\', "\\\\").replace('\'', "\\'");
        let _ = write!(
            fonts,
            r#"<style:font-face style:name="f{id}" svg:font-family="{}"/>"#,
            escape(&format!("'{name}'"))
        );
    }
    let mut named = String::new();
    for (id, style) in doc.styles.styles.iter().enumerate() {
        let _ = write!(
            named,
            r#"<style:style style:name="s{id}" style:display-name="{}" style:family="paragraph">{}{}</style:style>"#,
            escape(&style.name),
            para_props(&style.pap),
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
    let meta = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document-meta {NS}><office:meta><dc:title>{}</dc:title><dc:creator>{}</dc:creator><dc:subject>{}</dc:subject></office:meta></office:document-meta>"#,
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

#[cfg(test)]
mod tests {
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
