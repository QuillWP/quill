//! Basic self-contained HTML5: named paragraph styles become CSS classes,
//! direct formatting becomes inline CSS, and pictures use data URLs.

use crate::export::{Block, base64, blocks_at, escape, points};
use quill_core::Document;
use quill_core::numbering::{LevelSuffix, ListLabel, ListLevel, ListRef};
use std::fmt::Write as _;

pub use crate::html_read::{is_html, read_clipboard, read_file};
use quill_core::para::{Paragraph, chars};
use quill_core::props::{
    Align, BorderLine, BorderStyle, CharProps, LineSpacing, ParaProps, Rgb, TabAlign, TabLeader,
    Underline,
};

fn css_string(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_alphanumeric() || c == ' ' || c == '-' {
            out.push(c);
        } else {
            let _ = write!(out, "\\{:x} ", c as u32);
        }
    }
    out
}

fn character(doc: &Document, c: &CharProps, base: Option<&CharProps>) -> String {
    let mut out = String::new();
    macro_rules! prop {
        ($field:ident, $name:literal, $value:expr) => {
            if base.is_none_or(|b| c.$field != b.$field) {
                let _ = write!(out, concat!($name, ":{};"), $value);
            }
        };
    }
    prop!(
        font,
        "font-family",
        format!("'{}'", css_string(doc.font_name(c.font)))
    );
    prop!(
        size,
        "font-size",
        format!("{}pt", points(c.size as i32 * 10))
    );
    prop!(color, "color", format!("#{:06x}", c.color.0 & 0xffffff));
    prop!(bold, "font-weight", if c.bold { "bold" } else { "normal" });
    prop!(
        italic,
        "font-style",
        if c.italic { "italic" } else { "normal" }
    );
    prop!(
        small_caps,
        "font-variant",
        if c.small_caps { "small-caps" } else { "normal" }
    );
    prop!(
        all_caps,
        "text-transform",
        if c.all_caps { "uppercase" } else { "none" }
    );
    prop!(hidden, "display", if c.hidden { "none" } else { "inline" });
    prop!(
        spacing,
        "letter-spacing",
        format!("{}pt", points(c.spacing))
    );
    prop!(
        position,
        "vertical-align",
        format!("{}pt", points(c.position))
    );
    // A superscript or subscript: raised and smaller by the document's
    // amounts, with the text's own size kept for Quill to read back.
    if c.script != quill_core::Script::None
        && base.is_none_or(|b| c.script != b.script || c.size != b.size)
    {
        let shown = quill_core::ScriptSizes::shown(*c);
        let _ = write!(
            out,
            "vertical-align:{};font-size:{}pt;--quill-size:{}pt;",
            if c.script == quill_core::Script::Super {
                "super"
            } else {
                "sub"
            },
            points(shown.size as i32 * 10),
            points(c.size as i32 * 10)
        );
    } else if c.script == quill_core::Script::None
        && base.is_some_and(|b| b.script != quill_core::Script::None)
    {
        out.push_str("vertical-align:baseline;");
    }
    if base.is_none_or(|b| c.underline != b.underline || c.strike != b.strike) {
        let mut lines = Vec::new();
        if c.underline != Underline::None {
            lines.push("underline");
        }
        if c.strike {
            lines.push("line-through");
        }
        let _ = write!(
            out,
            "text-decoration-line:{};text-decoration-style:{};",
            if lines.is_empty() {
                "none".into()
            } else {
                lines.join(" ")
            },
            match c.underline {
                Underline::Double => "double",
                Underline::Dotted => "dotted",
                _ => "solid",
            }
        );
    }
    out
}

fn paragraph_css(p: &ParaProps) -> String {
    let mut out = format!(
        "text-align:{};margin:{}pt {}pt {}pt {}pt;text-indent:{}pt;",
        match p.align {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
            Align::Justify => "justify",
        },
        points(p.before),
        points(p.right),
        points(p.after),
        points(p.left),
        points(p.first)
    );
    match p.line {
        LineSpacing::Auto => out.push_str("line-height:normal;"),
        LineSpacing::Multiple(n) => {
            let _ = write!(out, "line-height:{:.4};", n as f64 / 240.);
        }
        LineSpacing::Exactly(n) | LineSpacing::AtLeast(n) => {
            let _ = write!(out, "line-height:{}pt;", points(n));
        }
    }
    let _ = write!(
        out,
        "break-before:{};break-after:{};break-inside:{};",
        if p.page_break_before { "page" } else { "auto" },
        if p.keep_with_next { "avoid" } else { "auto" },
        if p.keep_together { "avoid" } else { "auto" }
    );
    if let Some(color) = p.shading_color {
        let _ = write!(out, "background-color:#{:06x};", color.0);
    } else {
        out.push_str("background-color:transparent;");
    }
    for (edge, line) in [
        ("top", p.borders.top),
        ("right", p.borders.right),
        ("bottom", p.borders.bottom),
        ("left", p.borders.left),
    ] {
        let _ = write!(
            out,
            "border-{edge}:{};padding-{edge}:{}pt;",
            border_css(&line),
            points(line.space)
        );
        if let Some(word) = word_line_css(edge, &line) {
            let _ = write!(out, "{word};");
        }
    }
    if !p.tabs.is_empty() {
        out.push_str("tab-stops:");
        out.push_str(&tab_stops_css(&p.tabs));
        out.push(';');
    }
    out
}

/// Word's `tab-stops` CSS, which Word reads from pasted HTML: each tab's
/// kind, leader and place. Word has no leader of another character, so
/// one is dotted, as in .docx and RTF.
fn tab_stops_css(tabs: &[quill_core::TabStop]) -> String {
    let words: Vec<String> = tabs
        .iter()
        .map(|t| {
            let kind = match t.align {
                TabAlign::Left => "left",
                TabAlign::Center => "center",
                TabAlign::Right => "right",
                TabAlign::Decimal => "decimal",
                TabAlign::Bar => "bar",
            };
            let leader = match t.leader {
                TabLeader::None => "",
                TabLeader::Dots | TabLeader::Char(_) => " dotted",
                TabLeader::Dashes => " dashed",
                TabLeader::Underline => " lined",
            };
            format!("{kind}{leader} {}pt", points(t.pos))
        })
        .collect();
    words.join(" ")
}

/// Word's own name for a thin-thick line, beside the CSS double that a
/// browser draws: Word pastes HTML before RTF, and without it every
/// thin-thick line arrives as a double, so boxes of the same width merge.
/// Word writes the width as the whole line, as `BorderLine::points` does.
fn word_line_css(edge: &str, line: &BorderLine) -> Option<String> {
    if !BorderStyle::THIN_THICK.contains(&line.style) {
        return None;
    }
    let mut name = String::new();
    for c in line.style.docx_name().chars() {
        if c.is_ascii_uppercase() {
            name.push('-');
        }
        name.push(c.to_ascii_lowercase());
    }
    let points = (line.points() * 100.0).round() / 100.0;
    let color = line.color.0 & 0xFF_FFFF;
    Some(format!(
        "mso-border-{edge}-alt:{name} #{color:06x} {points}pt"
    ))
}

fn border_css(line: &BorderLine) -> String {
    let style = match line.style {
        BorderStyle::None => return "none".to_string(),
        BorderStyle::Dotted => "dotted",
        BorderStyle::Dashed => "dashed",
        BorderStyle::Hairline | BorderStyle::Single | BorderStyle::Thick => "solid",
        _ => "double",
    };
    // As thick as Quill draws it: its own width, or its style's. A double
    // line's is the whole of it, two strokes and the gap.
    let points = (line.points() * 100.0).round() / 100.0;
    let kind = format!("{points}pt {style}");
    if line.color == Rgb::BLACK {
        kind
    } else {
        format!("{kind} #{:06x}", line.color.0 & 0xFF_FFFF)
    }
}

/// A table cell's borders and shading. The page style gives every `td` a
/// thin gray border, so each edge is written, "none" included, or a
/// borderless cell would gain one.
fn cell_css(cell: &quill_core::props::CellProps) -> String {
    let b = &cell.borders;
    let mut out = String::new();
    // One rule for all four only when they are the same line: each edge
    // can have its own width and color.
    let top = border_css(&b.top);
    if [b.bottom, b.left, b.right]
        .iter()
        .all(|l| border_css(l) == top)
    {
        let _ = write!(out, ";border:{top}");
    } else {
        for (edge, line) in [
            ("top", b.top),
            ("right", b.right),
            ("bottom", b.bottom),
            ("left", b.left),
        ] {
            let _ = write!(out, ";border-{edge}:{}", border_css(&line));
        }
    }
    for (edge, line) in [
        ("top", b.top),
        ("right", b.right),
        ("bottom", b.bottom),
        ("left", b.left),
    ] {
        if let Some(word) = word_line_css(edge, &line) {
            let _ = write!(out, ";{word}");
        }
    }
    if let Some(color) = cell.shading_color {
        let _ = write!(out, ";background-color:#{:06x}", color.0);
    }
    out
}

struct Writer<'a> {
    doc: &'a Document,
    inline: bool,
    /// Each link and color met, whose CSS class is `l` and its place
    /// here: a link's three colors need :visited and :hover rules, which
    /// a style attribute cannot hold.
    links: std::cell::RefCell<Vec<(u32, quill_core::Rgb)>>,
}

impl Writer<'_> {
    fn link_class(&self, link: u32, color: quill_core::Rgb) -> usize {
        let mut links = self.links.borrow_mut();
        match links.iter().position(|&l| l == (link, color)) {
            Some(k) => k,
            None => {
                links.push((link, color));
                links.len() - 1
            }
        }
    }

    /// The style sheet's rules for the links written so far.
    fn link_css(&self) -> String {
        let mut out = String::new();
        for (k, &(link, color)) in self.links.borrow().iter().enumerate() {
            if let Some(l) = quill_core::link::get(link) {
                let _ = writeln!(
                    out,
                    "a.l{k}{{color:#{:06x};}}a.l{k}:visited{{color:#{:06x};}}a.l{k}:hover{{color:#{:06x};}}",
                    color.0 & 0xffffff,
                    l.visited.0 & 0xffffff,
                    l.hover.0 & 0xffffff
                );
            }
        }
        out
    }

    /// A paragraph, with `label` written at its start when its list's
    /// number cannot be shown by the browser's own.
    fn paragraph(&self, p: &Paragraph, label: Option<&ListLabel>, out: &mut String, note: bool) {
        let style = self.doc.styles.get(p.pap.style);
        let id = if (p.pap.style as usize) < self.doc.styles.styles.len() {
            p.pap.style
        } else {
            0
        };
        let mut css = if !self.inline && p.pap == style.pap {
            String::new()
        } else {
            paragraph_css(&p.pap)
        };
        // A copied blank line is a bare break, its type on the paragraph:
        // Word keeps any other form as a line break in the text. Not in a
        // table: Word flattens a row whose cells have nothing in them.
        let blank = self.inline && p.text.is_empty() && label.is_none() && !p.pap.in_table;
        if blank {
            css.push_str(&character(self.doc, &p.mark_chp, None));
        }
        let _ = write!(
            out,
            "<p class=\"s{id}\" data-quill-style=\"{}\" style=\"{}\">",
            escape(&style.name),
            escape(&css)
        );
        if let Some(label) = label {
            let after = match label.suffix {
                LevelSuffix::Tab => "\t",
                LevelSuffix::Space => " ",
                LevelSuffix::Nothing => "",
            };
            let _ = write!(
                out,
                "<span class=\"quill-label\" style=\"{}\">{}{after}</span>",
                escape(&character(self.doc, &label.chp, None)),
                escape(&label.text)
            );
        }
        if blank {
            out.push_str("<br class=\"Apple-interchange-newline\">");
        } else {
            self.runs(p, out, note);
        }
        out.push_str("</p>\n");
    }

    /// A paragraph's text, without the paragraph around it.
    fn runs(&self, p: &Paragraph, out: &mut String, note: bool) {
        let style = self.doc.styles.get(p.pap.style);
        let mut start = 0;
        // The link whose <a> is open, and the class that gives its color.
        let mut open_link: Option<(u32, Option<usize>)> = None;
        for run in &p.runs {
            // A link whose address a browser would run as script or open as
            // data goes out as plain text, not as an <a>.
            let link = quill_core::link::get(run.chp.link).filter(|l| safe_href(&l.url));
            let mut chp = run.chp;
            if link.is_some() && !self.inline {
                // The link's class gives its color.
                chp.color = style.chp.color;
            }
            // One <a> covers the runs of a link that look the same, not one
            // per run: a link across many formatting runs would otherwise
            // repeat its whole address for each.
            let wanted = link.as_ref().map(|_| {
                let class = (!self.inline).then(|| self.link_class(run.chp.link, run.chp.color));
                (run.chp.link, class)
            });
            if wanted != open_link {
                if open_link.is_some() {
                    out.push_str("</a>");
                }
                if let (Some(l), Some((_, class))) = (&link, wanted) {
                    let class = class
                        .map(|c| format!(" class=\"lk l{c}\""))
                        .unwrap_or_default();
                    let target = if l.new_window {
                        " target=\"_blank\" rel=\"noopener\""
                    } else {
                        ""
                    };
                    let _ = write!(out, "<a href=\"{}\"{target}{class}>", escape(&l.url));
                }
                open_link = wanted;
            }
            let css = character(self.doc, &chp, (!self.inline).then_some(&style.chp));
            let _ = write!(out, "<span class=\"run\" style=\"{}\">", escape(&css));
            if let Some(style) = self.doc.styles.character(run.chp.character_style) {
                // No extra visible element: attributes retain the named layer
                // while ordinary CSS remains sufficient for other readers.
                let at = out.rfind('>').expect("just wrote a span");
                out.insert_str(
                    at,
                    &format!(
                        r#" data-quill-character="{}" data-quill-direct="{}""#,
                        escape(&style.name),
                        run.chp.direct_format
                    ),
                );
            }
            let end = start + run.len;
            for c in p.text[start..end].chars() {
                match c {
                    chars::LINE_BREAK | '\n' => out.push_str("<br>"),
                    chars::PAGE_BREAK => out.push_str("<br class=\"page-break\">"),
                    chars::COLUMN_BREAK => out.push_str("<br class=\"column-break\">"),
                    chars::OBJECT => {
                        if let Some(pic) = self.doc.picture(run.chp.object) {
                            // The picture's own link, unless its run is
                            // already inside one. It passes the same check
                            // as a text link, so a document cannot put a
                            // script link in the page.
                            let own =
                                !pic.link.is_empty() && run.chp.link == 0 && safe_href(&pic.link);
                            if own {
                                let _ = write!(out, "<a href=\"{}\">", escape(&pic.link));
                            }
                            let title = if pic.caption.is_empty() {
                                String::new()
                            } else {
                                format!(" title=\"{}\"", escape(&pic.caption))
                            };
                            let decorative = if pic.decorative {
                                " role=\"presentation\""
                            } else {
                                ""
                            };
                            let _ = write!(
                                out,
                                "<img alt=\"{}\"{title}{decorative} src=\"data:{};base64,{}\" style=\"width:{}pt;height:{}pt;max-width:100%;\">",
                                escape(&pic.description),
                                pic.format.mime(),
                                base64(&pic.data),
                                points(pic.size.0),
                                points(pic.size.1)
                            );
                            if own {
                                out.push_str("</a>");
                            }
                        }
                    }
                    chars::FOOTNOTE if !note => {
                        let id = run.chp.object;
                        let _ = write!(
                            out,
                            "<sup><a href=\"#note-{id}\">{}</a></sup>",
                            escape(
                                &self
                                    .doc
                                    .note_labels(None)
                                    .get(&id)
                                    .cloned()
                                    .unwrap_or_else(|| id.to_string())
                            )
                        );
                    }
                    chars::ANNOTATION | chars::FOOTNOTE => {}
                    chars::FIELD_PAGE => out.push_str("[Page]"),
                    chars::FIELD_PAGES => out.push_str("[Pages]"),
                    chars::FIELD_DATE => out.push_str("[Date]"),
                    chars::FIELD_TIME => out.push_str("[Time]"),
                    // On the clipboard, a tab as Word writes one: Word
                    // reads the span as a tab and ignores its space, and a
                    // tab character there would give two tabs.
                    '\t' if self.inline => {
                        out.push_str("<span style=\"mso-tab-count:1\"> </span>");
                    }
                    // Codes 80-9F come from symbol fonts (Wingdings' 95).
                    // HTML has no room for them as they are, so they go
                    // in Word's private-use form, which the font draws.
                    c @ '\u{80}'..='\u{9F}' => {
                        out.extend(char::from_u32(0xF000 + c as u32));
                    }
                    c => out.push_str(&escape(&c.to_string())),
                }
            }
            out.push_str("</span>");
            start = end;
        }
        if open_link.is_some() {
            out.push_str("</a>");
        }
        if p.text.is_empty() {
            let css = character(self.doc, &p.mark_chp, (!self.inline).then_some(&style.chp));
            let _ = write!(
                out,
                "<span class=\"run\" style=\"{}\"><br></span>",
                escape(&css)
            );
        }
    }

    fn story(&self, paras: &[Paragraph], out: &mut String, note: bool) {
        self.story_at(paras, 0, out, note);
    }

    /// The paragraphs of a story, or of a cell `level` tables deep. A
    /// list's paragraphs go in ol and ul elements, nested by level.
    fn story_at(&self, paras: &[Paragraph], level: u8, out: &mut String, note: bool) {
        let labels = quill_core::numbering::labels(&self.doc.styles.numbering, paras);
        let mut open = OpenLists::default();
        for block in blocks_at(paras, level) {
            match block {
                Block::Paragraph(p) => {
                    // Where `p` is in `paras`, for its number.
                    let i = (p as *const Paragraph as usize - paras.as_ptr() as usize)
                        / std::mem::size_of::<Paragraph>();
                    let listed = p.pap.list.zip(labels.get(i).and_then(Option::as_ref));
                    match listed.and_then(|(r, label)| {
                        Some((r, label, self.doc.styles.numbering.levels(r.list)?))
                    }) {
                        Some((r, label, levels)) => {
                            let shown = open.enter(r, label, &levels, out);
                            // The list gives the indents; the paragraph
                            // says only how its own differ from its level's.
                            let lvl = &levels[(r.level as usize).min(levels.len() - 1)];
                            let mut q = p.clone();
                            q.pap.left = p.pap.left - lvl.left;
                            q.pap.first = p.pap.first + lvl.hanging;
                            self.paragraph(&q, (!shown).then_some(label), out, note);
                        }
                        None => {
                            open.close(out);
                            self.paragraph(p, None, out, note);
                        }
                    }
                }
                Block::Table(rows) => {
                    open.close(out);
                    let text_width = self.doc.props.text_width();
                    let all: Vec<_> = rows
                        .iter()
                        .map(|r| quill_core::table::row_props(paras, r, text_width))
                        .collect();
                    open_table(out, self.inline, &all);
                    let merged = quill_core::table::merges(&all, text_width);
                    for (r, row) in rows.into_iter().enumerate() {
                        let props = &all[r];
                        out.push_str(if props.keep_whole {
                            "<tr style=\"break-inside:avoid\">"
                        } else {
                            "<tr>"
                        });
                        for (i, (a, b)) in row.cells.iter().copied().enumerate() {
                            // The top of a vertical merge spans the rows; the
                            // cells under it are not written.
                            let rowspan = match merged[r][i] {
                                quill_core::table::Merged::Under => continue,
                                quill_core::table::Merged::Top(n) => format!(" rowspan=\"{n}\""),
                                quill_core::table::Merged::No => String::new(),
                            };
                            // A page's style sheet says top; pasted HTML
                            // has none, and cells are centered without it.
                            let valign = match props.cells[i].valign {
                                quill_core::props::VAlign::Top if self.inline => {
                                    ";vertical-align:top"
                                }
                                quill_core::props::VAlign::Top => "",
                                quill_core::props::VAlign::Center => ";vertical-align:middle",
                                quill_core::props::VAlign::Bottom => ";vertical-align:bottom",
                            };
                            let padding = if self.inline {
                                let pad = props.padding_wanted(i);
                                format!(
                                    ";padding:{}pt {}pt {}pt {}pt",
                                    points(pad.top),
                                    points(pad.right),
                                    points(pad.bottom),
                                    points(pad.left)
                                )
                            } else {
                                String::new()
                            };
                            let _ = write!(
                                out,
                                "<td{rowspan} style=\"width:{}pt{valign}{}{padding}\">",
                                points(props.cells[i].width),
                                cell_css(&props.cells[i])
                            );
                            self.story_at(&paras[a..=b], level + 1, out, note);
                            out.push_str("</td>");
                        }
                        out.push_str("</tr>\n");
                    }
                    out.push_str("</tbody></table>\n");
                }
            }
        }
        open.close(out);
    }
}

/// The ol and ul elements open around the paragraphs being written, the
/// outermost first, for one list: each with whether its li is open and
/// the number its next item shows without a value of its own.
#[derive(Default)]
struct OpenLists {
    list: Option<u32>,
    open: Vec<(&'static str, bool, i32)>,
}

impl OpenLists {
    fn close(&mut self, out: &mut String) {
        while let Some((tag, item, _)) = self.open.pop() {
            if item {
                out.push_str("</li>");
            }
            let _ = writeln!(out, "</{tag}>");
        }
        self.list = None;
    }

    /// Open or close lists so the next paragraph is an item of list
    /// `r.list` at its level, with the number `label` shows. Returns
    /// whether the browser shows that number itself; otherwise the item
    /// has no marker and the paragraph carries the number as text.
    fn enter(
        &mut self,
        r: ListRef,
        label: &ListLabel,
        levels: &[ListLevel],
        out: &mut String,
    ) -> bool {
        if self.list != Some(r.list) {
            self.close(out);
            self.list = Some(r.list);
        }
        let target = (r.level as usize + 1).min(levels.len());
        while self.open.len() > target {
            let (tag, item, _) = self.open.pop().expect("open");
            if item {
                out.push_str("</li>");
            }
            let _ = writeln!(out, "</{tag}>");
        }
        while self.open.len() < target {
            if let Some(last) = self.open.last_mut()
                && !last.1
            {
                out.push_str("<li style=\"list-style-type:none\">");
                last.1 = true;
            }
            let d = self.open.len();
            let lvl = &levels[d];
            let parent = if d == 0 { 0 } else { levels[d - 1].left };
            let tag = if lvl.is_bullet() { "ul" } else { "ol" };
            let mut attrs = String::new();
            let first = if d + 1 == target {
                label.number
            } else {
                lvl.start
            };
            if tag == "ol" {
                if let Some(t) = ol_type(&lvl.format) {
                    let _ = write!(attrs, " type=\"{t}\"");
                }
                if first != 1 {
                    let _ = write!(attrs, " start=\"{first}\"");
                }
            }
            // Quill's own record of the level, for reading it back: its
            // number's text and format, which HTML's markers cannot say.
            let _ = write!(
                attrs,
                " data-quill-text=\"{}\" data-quill-format=\"{}\"",
                escape(&lvl.text),
                escape(&lvl.format)
            );
            if lvl.legal {
                attrs.push_str(" data-quill-legal=\"1\"");
            }
            let _ = write!(attrs, " data-quill-hanging=\"{}\"", lvl.hanging);
            let _ = write!(
                out,
                "<{tag}{attrs} style=\"margin:0;padding-left:{}pt;list-style-type:{}\">",
                points((lvl.left - parent).max(0)),
                escape(&marker_css(lvl))
            );
            self.open.push((tag, false, first));
        }
        let lvl = &levels[target - 1];
        let o = self.open.last_mut().expect("open");
        if o.1 {
            out.push_str("</li>");
        }
        let shown = simple_marker(lvl, target - 1);
        if !shown {
            out.push_str("<li class=\"quill-numbered\" style=\"list-style-type:none\">");
        } else if o.0 == "ol" && label.number != o.2 {
            let _ = write!(out, "<li value=\"{}\">", label.number);
        } else {
            out.push_str("<li>");
        }
        o.1 = true;
        o.2 = label.number.saturating_add(1);
        shown
    }
}

/// An ol's type attribute for a number format, where it has one.
fn ol_type(format: &str) -> Option<char> {
    Some(match format {
        "lowerLetter" | "lowerAlphabetic" => 'a',
        "upperLetter" | "upperAlphabetic" => 'A',
        "lowerRoman" => 'i',
        "upperRoman" => 'I',
        _ => return None,
    })
}

/// A level's marker as CSS list-style-type.
fn marker_css(lvl: &ListLevel) -> String {
    if lvl.is_bullet() {
        let bullet = quill_core::numbering::bullet_text(&lvl.text);
        return match bullet.chars().next() {
            Some('\u{2022}') | None => "disc".into(),
            Some('\u{25E6}') => "circle".into(),
            Some('\u{25AA}') => "square".into(),
            Some(c) => format!("'{c} '"),
        };
    }
    match lvl.format.as_str() {
        "lowerLetter" | "lowerAlphabetic" => "lower-alpha",
        "upperLetter" | "upperAlphabetic" => "upper-alpha",
        "lowerRoman" => "lower-roman",
        "upperRoman" => "upper-roman",
        "decimalZero" => "decimal-leading-zero",
        _ => "decimal",
    }
    .into()
}

/// Whether a browser shows a level's marker as Quill does: any bullet, or
/// the level's own number with a dot after it in a format CSS has.
fn simple_marker(lvl: &ListLevel, level: usize) -> bool {
    lvl.is_bullet()
        || (lvl.text == format!("%{}.", level + 1)
            && matches!(
                lvl.format.as_str(),
                "decimal"
                    | "lowerLetter"
                    | "upperLetter"
                    | "lowerRoman"
                    | "upperRoman"
                    | "decimalZero"
            )
            && !lvl.legal)
}

fn character_style_metadata(doc: &Document, out: &mut String) {
    for style in &doc.styles.characters {
        let _ = write!(
            out,
            r#"<meta name="quill-character-style" content="{}" data-font="{}" data-format="{}">"#,
            escape(&style.name),
            escape(doc.font_name(style.format.props.font)),
            crate::character_styles::encode(style.format)
        );
    }
}

/// Whether a browser may be handed `url` as an <a href>. The scheme is
/// read the way a browser reads it: leading control characters and spaces
/// are dropped and tabs and newlines inside the address are ignored, so
/// "  JaVa\nScript:..." is still seen as "javascript". Only web, mail, phone
/// and file-transfer schemes pass, plus addresses with no scheme at all
/// (relative paths, "?query" and "#fragment").
fn safe_href(url: &str) -> bool {
    let cleaned: String = url
        .trim_start_matches(|c: char| c.is_ascii_control() || c == ' ')
        .chars()
        .filter(|c| !c.is_ascii_control())
        .collect();
    let head: &str = cleaned.split(['/', '?', '#']).next().unwrap_or("");
    let Some((scheme, _)) = head.split_once(':') else {
        return true;
    };
    matches!(
        scheme.trim().to_ascii_lowercase().as_str(),
        "http" | "https" | "mailto" | "ftp" | "tel"
    )
}

pub fn write(doc: &Document) -> Vec<u8> {
    let mut out = format!(
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{}</title>\n<style>\n",
        escape(&doc.summary.title)
    );
    out.push_str("body{margin:2rem auto;padding:0 1rem;}p{white-space:pre-wrap;tab-size:4;}table{border-collapse:collapse;}td{border:1px solid #aaa;padding:4pt;vertical-align:top;}img{vertical-align:baseline;} .page-break{display:block;break-after:page;}\n");
    let _ = writeln!(
        out,
        "body{{max-width:{}pt;}}@page{{size:{}pt {}pt;margin:{}pt {}pt {}pt {}pt;}}",
        points(doc.props.text_width().max(720)),
        points(doc.props.page_width),
        points(doc.props.page_height),
        points(doc.props.margin_top),
        points(doc.props.margin_right),
        points(doc.props.margin_bottom),
        points(doc.props.margin_left)
    );
    for (id, style) in doc.styles.styles.iter().enumerate() {
        let _ = writeln!(
            out,
            ".s{id}{{{}}}.s{id} .run{{{}}}",
            paragraph_css(&style.pap),
            character(doc, &style.chp, None)
        );
    }
    let writer = Writer {
        doc,
        inline: false,
        links: Default::default(),
    };
    let mut body = String::new();
    writer.story(&doc.main.paras, &mut body, false);
    let ranges = doc.note_ranges();
    let labels = doc.note_labels(None);
    let ids = quill_core::notes::note_ids(&doc.main.paras);
    if !ids.is_empty() {
        body.push_str("<section aria-label=\"Footnotes\"><hr>\n");
        for id in ids {
            if let Some(range) = ranges.get(&id) {
                let _ = write!(
                    body,
                    "<div id=\"note-{id}\"><span>{}</span>",
                    escape(labels.get(&id).map(String::as_str).unwrap_or("*"))
                );
                writer.story(&doc.notes.paras[range.clone()], &mut body, true);
                body.push_str("</div>\n");
            }
        }
        body.push_str("</section>\n");
    }
    // A linked run's span takes its color from the link.
    out.push_str("a.lk>.run{color:inherit;}\n");
    out.push_str(&writer.link_css());
    out.push_str("</style>");
    character_style_metadata(doc, &mut out);
    out.push_str("</head><body>\n");
    out.push_str(&body);
    out.push_str("</body></html>\n");
    out.into_bytes()
}

/// A clipboard fragment needs inline properties: receiving apps may discard
/// the document head and its stylesheet when inserting the selection.
/// Text from within one paragraph (no `ends_with_mark`) goes without a
/// paragraph around it, so pasting it does not start a new line.
pub fn write_clipboard(doc: &Document, ends_with_mark: bool) -> String {
    let words = match doc.main.paras.as_slice() {
        [p] if !ends_with_mark && !p.is_empty() && !p.pap.in_table => Some(p),
        _ => None,
    };
    let tag = if words.is_some() { "span" } else { "div" };
    let mut out = format!("<{tag}>");
    character_style_metadata(doc, &mut out);
    let writer = Writer {
        doc,
        inline: true,
        links: Default::default(),
    };
    match words {
        Some(p) => writer.runs(p, &mut out, false),
        None => writer.story(&doc.main.paras, &mut out, false),
    }
    let _ = write!(out, "</{tag}>");
    out
}

/// A table's opening tags, with its alternative text where screen readers
/// look for it. Clipboard HTML (`inline`) has no page stylesheet, so it
/// keeps borders joined and prevents the receiving app's cell spacing.
fn open_table(out: &mut String, inline: bool, rows: &[quill_core::RowProps]) {
    out.push_str("<table");
    let mut style = String::new();
    let spacing = rows.first().map_or(0, |r| r.cell_spacing);
    if spacing > 0 {
        // Word's cell spacing: twice it between the cells and round them,
        // in a box of the table's outline.
        let first = &rows[0];
        let _ = write!(
            style,
            "border-collapse:separate;border-spacing:{}pt;mso-cellspacing:{}pt;",
            points(spacing * 2),
            points(spacing)
        );
        let o = &first.outline;
        for (edge, line) in [
            ("top", &o.top),
            ("left", &o.left),
            ("bottom", &o.bottom),
            ("right", &o.right),
        ] {
            if !line.is_none() {
                let _ = write!(style, "border-{edge}:{};", border_css(line));
                if let Some(word) = word_line_css(edge, line) {
                    let _ = write!(style, "{word};");
                }
            }
        }
    } else if inline {
        out.push_str(" cellspacing=\"0\"");
        style.push_str("border-collapse:collapse;border-spacing:0;");
    }
    if let Some(float) = rows.first().and_then(|r| r.float.as_ref()) {
        let _ = write!(
            out,
            " data-quill-float=\"{}\"",
            crate::table_float::write(float)
        );
        // The nearest a browser has to it.
        match float.h {
            quill_core::FrameH::Left => style.push_str("float:left;"),
            quill_core::FrameH::Right => style.push_str("float:right;"),
            _ => {}
        }
        if inline {
            style.push_str(&crate::table_float::word_css(float));
        }
    }
    if !style.is_empty() {
        let _ = write!(out, " style=\"{style}\"");
    }
    if let Some(alt) = quill_core::table::alt_text(rows) {
        for (name, value) in [
            ("aria-label", &alt.title),
            ("aria-description", &alt.description),
        ] {
            if !value.is_empty() {
                let _ = write!(out, " {name}=\"{}\"", escape(value));
            }
        }
    }
    out.push_str("><tbody>\n");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::numbered_paragraphs;

    #[test]
    fn border_lines_are_as_thick_as_quill_draws_them() {
        let line = |style, width| BorderLine {
            style,
            width,
            ..Default::default()
        };
        for (l, css) in [
            (line(BorderStyle::Hairline, 0), "0.25pt solid"),
            (line(BorderStyle::Single, 0), "1pt solid"),
            (line(BorderStyle::Thick, 0), "2pt solid"),
            (line(BorderStyle::Dotted, 0), "1pt dotted"),
            (line(BorderStyle::Dashed, 0), "1pt dashed"),
            (line(BorderStyle::Double, 0), "3pt double"),
            (line(BorderStyle::Single, 12), "1.5pt solid"),
            (line(BorderStyle::Double, 6), "2.25pt double"),
        ] {
            assert_eq!(l.points(), css.split("pt").next().unwrap().parse().unwrap());
            assert_eq!(border_css(&l), css);
        }
        assert_eq!(border_css(&line(BorderStyle::None, 12)), "none");
    }

    #[test]
    fn thin_thick_lines_carry_words_names_beside_a_double() {
        let line = BorderLine {
            style: BorderStyle::ThinThickThinLargeGap,
            width: 24,
            color: Rgb(0x00_12_34_56),
            ..Default::default()
        };
        assert_eq!(border_css(&line), "9pt double #123456");
        assert_eq!(
            word_line_css("top", &line).as_deref(),
            Some("mso-border-top-alt:thin-thick-thin-large-gap #123456 9pt")
        );
        let mut p = ParaProps::default();
        p.borders.left = BorderLine {
            style: BorderStyle::ThickThinSmallGap,
            ..Default::default()
        };
        let css = paragraph_css(&p);
        assert!(css.contains("border-left:4.5pt double;"), "{css}");
        assert!(
            css.contains("mso-border-left-alt:thick-thin-small-gap #000000 4.5pt;"),
            "{css}"
        );
        let mut cell = quill_core::props::CellProps::default();
        cell.borders.bottom = p.borders.left;
        let css = cell_css(&cell);
        assert!(
            css.contains(";mso-border-bottom-alt:thick-thin-small-gap"),
            "{css}"
        );
        assert!(!css.contains("mso-border-top-alt"), "{css}");
        for style in [BorderStyle::Single, BorderStyle::Double, BorderStyle::None] {
            let line = BorderLine {
                style,
                ..Default::default()
            };
            assert_eq!(word_line_css("top", &line), None);
        }
    }

    #[test]
    fn a_cells_edges_of_one_style_keep_their_own_widths() {
        let mut cell = quill_core::props::CellProps::default();
        let b = &mut cell.borders;
        for (l, width) in [
            (&mut b.top, 0),
            (&mut b.right, 0),
            (&mut b.bottom, 24),
            (&mut b.left, 0),
        ] {
            l.style = BorderStyle::Single;
            l.set_width(width);
        }
        let css = cell_css(&cell);
        assert!(css.contains(";border-bottom:3pt solid"), "{css}");
        assert!(css.contains(";border-top:1pt solid"), "{css}");
        cell.borders.bottom.set_width(8);
        assert!(cell_css(&cell).starts_with(";border:1pt solid"));
    }

    #[test]
    fn lists_go_as_ol_and_ul_and_come_back_the_same() {
        let mut doc = Document::new();
        let normal = doc.styles.get(0).clone();
        doc.main.paras = ["One", "Inner", "Two", "Plain", "Dot", "Again"]
            .iter()
            .map(|t| Paragraph::with_text(t, normal.chp, normal.pap.clone()))
            .collect();
        let main = quill_core::StoryId::Main;
        doc.toggle_list(main, 0, 2, false);
        doc.change_list_level(main, 1, 1, true);
        doc.toggle_list(main, 4, 4, true);
        doc.toggle_list(main, 5, 5, false);
        doc.restart_numbering(main, 5, Some(7));
        // An outline level a browser cannot show: its number goes as text.
        let list = doc.main.paras[0].pap.list.unwrap().list;
        let def = doc.styles.numbering.lists[list as usize - 1].definition as usize;
        doc.styles.numbering.definitions[def].levels[1].text = "%1.%2)".into();
        let before = numbered_paragraphs(&doc);
        assert_eq!(
            before,
            [
                "1.|One",
                "1.a)|Inner",
                "2.|Two",
                "Plain",
                "\u{2022}|Dot",
                "7.|Again"
            ]
        );
        for html in [
            String::from_utf8(write(&doc)).unwrap(),
            write_clipboard(&doc, true),
        ] {
            assert!(html.contains("<ol"), "{html}");
            assert!(html.contains("<ul"), "{html}");
            assert!(html.contains("start=\"7\""), "{html}");
            assert!(html.contains(">1.a)\t</span>"), "{html}");
        }
        let back = read_file(&write(&doc)).unwrap().0;
        assert_eq!(numbered_paragraphs(&back), before);
        for i in 0..before.len() {
            let (a, b) = (&doc.main.paras[i].pap, &back.main.paras[i].pap);
            assert_eq!((a.left, a.first), (b.left, b.first), "paragraph {i}");
        }
    }

    #[test]
    fn other_pages_lists_are_lists() {
        let page = br#"<ol style="list-style-type:upper-roman"><li>one</li><li value="5">five<p>more</p></li><li><p>six</p><ul style="list-style-type:square"><li>dot</li></ul></li></ol><li>stray</li><ul style="list-style:none"><li>plain</li></ul>"#;
        let doc = read_file(page).unwrap().0;
        assert_eq!(
            numbered_paragraphs(&doc),
            [
                "I.|one",
                "V.|five",
                "more",
                "VI.|six",
                "\u{25AA}|dot",
                "\u{2022}|stray",
                "plain"
            ]
        );
        // A later paragraph of an item lines up with its text.
        assert_eq!(doc.main.paras[2].pap.left, doc.main.paras[1].pap.left);
        assert_eq!(doc.main.paras[2].pap.first, 0);
    }

    fn exported(href: &str) -> (String, String) {
        let page = format!("<p><a href=\"{href}\">Click me</a></p>");
        let doc = read_file(page.as_bytes()).unwrap().0;
        (
            String::from_utf8(write(&doc)).unwrap(),
            write_clipboard(&doc, true),
        )
    }

    /// A document of `n` one-letter runs, alternately bold, all inside one
    /// link to `url`.
    fn one_link_many_runs(n: usize, url: &str) -> Document {
        use quill_core::{CharProps, Position, StoryId};
        let link = quill_core::link::intern(quill_core::Link::new(url));
        let mut doc = quill_core::text::from_plain_text("");
        let mut at = Position::new(0, 0);
        for i in 0..n {
            let chp = CharProps {
                link,
                bold: i % 2 == 0,
                ..CharProps::default()
            };
            at = doc.insert_text(StoryId::Main, at, "x", chp);
        }
        doc
    }

    /// The link of each character of the first paragraph, and whether it
    /// is bold, as a reader sees them.
    fn links_and_bold(doc: &Document) -> Vec<(String, bool)> {
        let p = &doc.main.paras[0];
        let mut out = Vec::new();
        for (s, e, c) in p.run_bounds() {
            let url = quill_core::link::get(c.link).map(|l| l.url.clone());
            for _ in p.text[s..e].chars() {
                out.push((url.clone().unwrap_or_default(), c.bold));
            }
        }
        out
    }

    #[test]
    fn a_link_over_many_formatting_runs_is_one_anchor() {
        let url = format!("https://example.com/{}", "a".repeat(2000));
        let doc = one_link_many_runs(50, &url);
        let file = String::from_utf8(write(&doc)).unwrap();
        let clip = write_clipboard(&doc, true);
        for out in [&file, &clip] {
            assert_eq!(out.matches("<a ").count(), 1);
            assert_eq!(out.matches("</a>").count(), 1);
            // The address once, not once per run.
            assert_eq!(out.matches(&url).count(), 1);
        }
        // More runs add their own markup, but not the address again.
        let one_run = write(&one_link_many_runs(1, &url)).len();
        let extra = file.len() - one_run;
        assert!(extra < 49 * 300, "{extra} bytes for 49 more runs");
    }

    #[test]
    fn a_link_over_many_runs_reads_back_whole_and_keeps_its_formatting() {
        let doc = one_link_many_runs(20, "https://example.com/page");
        let back = read_file(&write(&doc)).unwrap().0;
        let seen = links_and_bold(&back);
        assert_eq!(seen.len(), 20);
        for (i, (url, bold)) in seen.iter().enumerate() {
            assert_eq!(url, "https://example.com/page", "char {i}");
            assert_eq!(*bold, i % 2 == 0, "char {i}");
        }
    }

    #[test]
    fn an_anchor_closes_where_the_link_or_its_color_changes() {
        use quill_core::{CharProps, Position, Rgb, StoryId};
        let one = quill_core::link::intern(quill_core::Link::new("https://one.example/"));
        let two = quill_core::link::intern(quill_core::Link::new("https://two.example/"));
        let mut doc = quill_core::text::from_plain_text("");
        let mut at = Position::new(0, 0);
        let plain = CharProps::default();
        let pieces = [
            ("a", CharProps { link: one, ..plain }),
            (
                "b",
                CharProps {
                    link: one,
                    bold: true,
                    ..plain
                },
            ),
            // Another color inside the same link gets its own class.
            (
                "c",
                CharProps {
                    link: one,
                    color: Rgb(0xAA0000),
                    ..plain
                },
            ),
            ("d", plain),
            ("e", CharProps { link: one, ..plain }),
            ("f", CharProps { link: two, ..plain }),
        ];
        for (text, chp) in pieces {
            at = doc.insert_text(StoryId::Main, at, text, chp);
        }
        let file = String::from_utf8(write(&doc)).unwrap();
        // a+b, c, e and f each open one; c's color and d's absence close.
        assert_eq!(file.matches("<a ").count(), 4, "{file}");
        assert_eq!(file.matches("</a>").count(), 4, "{file}");
        let back = links_and_bold(&read_file(file.as_bytes()).unwrap().0);
        let urls: Vec<&str> = back.iter().map(|(u, _)| u.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://one.example/",
                "https://one.example/",
                "https://one.example/",
                "",
                "https://one.example/",
                "https://two.example/"
            ]
        );
    }

    #[test]
    fn many_runs_in_a_link_write_one_rtf_field() {
        let doc = one_link_many_runs(50, "https://example.com/page");
        let rtf = String::from_utf8_lossy(&crate::rtf::write(&doc)).into_owned();
        assert_eq!(rtf.matches("HYPERLINK").count(), 1);
    }

    #[test]
    fn script_and_data_links_leave_as_plain_text() {
        for href in [
            "javascript:alert(1)",
            "JaVaScRiPt:alert(1)",
            "  javascript:alert(1)",
            "java&#x09;script:alert(1)",
            "java&#10;script:alert(1)",
            "&#106;avascript:alert(1)",
            "\u{1}javascript:alert(1)",
            "data:text/html,<b>x</b>",
            "vbscript:msgbox(1)",
        ] {
            let (file, clip) = exported(href);
            for out in [&file, &clip] {
                assert!(!out.contains("<a "), "{href}: {out}");
                assert!(!out.to_ascii_lowercase().contains("script:"), "{href}");
                assert!(out.contains("Click me"), "{href}");
            }
        }
    }

    #[test]
    fn web_mail_relative_and_fragment_links_survive() {
        for href in [
            "https://example.com/a?b=c:d",
            "HTTP://example.com",
            "mailto:a@example.com",
            "page.html",
            "dir/page.html",
            "./a:b",
            "?q=javascript:x",
        ] {
            let (file, clip) = exported(href);
            assert!(file.contains("<a href="), "{href}");
            assert!(clip.contains("<a href="), "{href}");
        }
    }
}
