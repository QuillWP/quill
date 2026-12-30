//! HTML import, for files and the clipboard: text, formatting, headings,
//! lists, tables, embedded pictures and equations. Bounded in size and
//! depth; it never runs scripts and never fetches anything a page links
//! to (style sheets, pictures, frames), which the import report names.

use crate::report::{self as notes, ImportReport};
use crate::xml::{Element, Node};
use quill_core::character_styles::CharacterFormat;
use quill_core::para::{Mark, Paragraph, chars};
use quill_core::props::{
    Align, BorderLine, BorderStyle, Borders, CellProps, CharProps, LineSpacing, ParaProps, Rgb,
    RowHeight, RowProps, TABLE_GAP, TabAlign, TabLeader, TabStop, Underline, VMerge,
};
use quill_core::{Document, Object};
use std::borrow::Cow;
use std::sync::Arc;

/// A width or height: absolute, or a percentage of what holds it.
#[derive(Clone, Copy, Debug)]
enum Size {
    Twips(i32),
    Percent(f64),
}

/// The format an element gives what is in it.
/// Elements that are part of a line of text.
const INLINE: [&str; 22] = [
    "span", "font", "mark", "a", "b", "strong", "i", "em", "u", "ins", "s", "strike", "del", "sub",
    "sup", "small", "big", "code", "tt", "kbd", "samp", "cite",
];

#[derive(Clone)]
struct Frame {
    chp: CharProps,
    pap: ParaProps,
    pre: bool,
    skip: bool,
    /// A border round the element itself (for table cells); not inherited.
    border: bool,
    width: Option<Size>,
    height: Option<i32>,
    /// list-style-type: none.
    list_none: bool,
    /// list-style-type's numbers or bullet: '1', 'a', 'A', 'i', 'I' as
    /// an ol's type, or the bullet itself.
    list_type: Option<char>,
    /// The element sets its own margin-left; not inherited.
    own_left: bool,
    /// The parent's color, for `color: inherit`.
    parent_color: quill_core::Rgb,
}

fn append(p: &mut Paragraph, text: &str, chp: CharProps) {
    p.text.push_str(text);
    if let Some(last) = p.runs.last_mut().filter(|r| r.chp == chp) {
        last.len += text.len();
    } else if !text.is_empty() {
        p.runs.push(quill_core::para::Run {
            len: text.len(),
            chp,
        });
    }
}

fn entities(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.find(';').filter(|&n| n <= 32) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let value = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            "copy" => Some('©'),
            "reg" => Some('®'),
            "trade" => Some('™'),
            "ndash" => Some('\u{2013}'),
            "mdash" => Some('\u{2014}'),
            "hellip" => Some('…'),
            "lsquo" => Some('‘'),
            "rsquo" => Some('’'),
            "ldquo" => Some('“'),
            "rdquo" => Some('”'),
            "bull" => Some('•'),
            "euro" => Some('€'),
            "shy" => Some('\u{ad}'),
            n if n.starts_with("#x") || n.starts_with("#X") => u32::from_str_radix(&n[2..], 16)
                .ok()
                .and_then(char::from_u32),
            n if n.starts_with('#') => n[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        if let Some(c) = value {
            out.push(c);
        } else if let Some(c) = crate::html_entities::lookup(name) {
            out.push(c);
        } else {
            out.push_str(&rest[..=end]);
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Where the `>` that ends the tag is, in `tag` (the text after its `<`).
/// A quote opens a quoted value only straight after `=`, as in a browser:
/// a quote anywhere else (`dir=&ltr"`) is an ordinary character, so a stray
/// one cannot swallow the rest of the page.
fn tag_end(tag: &str) -> Option<usize> {
    let mut quote = None;
    let mut after_equals = false;
    let mut unquoted = false;
    for (offset, c) in tag.char_indices() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
        } else if c == '>' {
            return Some(offset);
        } else if after_equals {
            if matches!(c, '\'' | '"') {
                quote = Some(c);
                after_equals = false;
            } else if !c.is_ascii_whitespace() {
                after_equals = false;
                unquoted = true;
            }
        } else if unquoted {
            unquoted = !c.is_ascii_whitespace();
        } else if c == '=' {
            after_equals = true;
        }
    }
    None
}

fn attributes(mut s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    while !s.trim_start().is_empty() {
        s = s.trim_start();
        let end = s
            .find(|c: char| c.is_ascii_whitespace() || matches!(c, '=' | '/' | '>'))
            .unwrap_or(s.len());
        if end == 0 {
            s = &s[1..];
            continue;
        }
        let name = s[..end].to_ascii_lowercase();
        s = s[end..].trim_start();
        let mut value = String::new();
        if let Some(tail) = s.strip_prefix('=') {
            s = tail.trim_start();
            if let Some(quote @ ('\'' | '"')) = s.chars().next() {
                s = &s[1..];
                let end = s.find(quote).unwrap_or(s.len());
                value = entities(&s[..end]);
                s = &s[end..];
                if s.starts_with(quote) {
                    s = &s[1..];
                }
            } else {
                let end = s.find(char::is_whitespace).unwrap_or(s.len());
                value = entities(&s[..end]);
                s = &s[end..];
            }
        }
        out.push((name, value));
    }
    out
}

fn length(s: &str, size: u16) -> Option<f64> {
    let s = s.trim().to_ascii_lowercase();
    let (n, factor) = if let Some(n) = s.strip_suffix("rem") {
        (n, 12.)
    } else if let Some(n) = s.strip_suffix("em") {
        (n, size as f64 / 2.)
    } else if let Some(n) = s.strip_suffix('%') {
        (n, size as f64 / 200.)
    } else if let Some(n) = s.strip_suffix("px") {
        (n, 0.75)
    } else if let Some(n) = s.strip_suffix("pt") {
        (n, 1.)
    } else if let Some(n) = s.strip_suffix("in") {
        (n, 72.)
    } else if let Some(n) = s.strip_suffix("cm") {
        (n, 72. / 2.54)
    } else if let Some(n) = s.strip_suffix("mm") {
        (n, 72. / 25.4)
    } else {
        (s.as_str(), 0.75)
    };
    let n = n.trim().parse::<f64>().ok()? * factor;
    n.is_finite().then_some(n)
}

fn color(s: &str) -> Option<Rgb> {
    let s = s.trim().to_ascii_lowercase();
    if let Some(hex) = s.strip_prefix('#') {
        let value = match hex.len() {
            3 => hex.chars().flat_map(|c| [c, c]).collect::<String>(),
            6 => hex.to_string(),
            _ => return None,
        };
        return Rgb::from_hex(&value);
    }
    if (s.starts_with("rgb(") || s.starts_with("rgba(")) && s.ends_with(')') {
        let start = s.find('(')? + 1;
        let values: Vec<_> = s[start..s.len() - 1]
            .split([',', ' ', '/'])
            .filter(|s| !s.is_empty())
            .collect();
        if values.len() < 3 {
            return None;
        }
        let mut rgb = 0;
        for value in &values[..3] {
            let (n, factor) = value.strip_suffix('%').map_or((*value, 1.), |n| (n, 2.55));
            let n = n.parse::<f64>().ok()? * factor;
            if !n.is_finite() {
                return None;
            }
            rgb = (rgb << 8) | n.round().clamp(0., 255.) as u32;
        }
        return Some(Rgb(rgb));
    }
    Some(Rgb(match s.as_str() {
        "black" => 0,
        "white" => 0xffffff,
        "red" => 0xff0000,
        "green" => 0x008000,
        "blue" => 0x0000ff,
        "yellow" => 0xffff00,
        "cyan" | "aqua" => 0x00ffff,
        "magenta" | "fuchsia" => 0xff00ff,
        // CSS standardizes both spellings.
        "gray" | "grey" => 0x808080,
        "silver" => 0xc0c0c0,
        "maroon" => 0x800000,
        "olive" => 0x808000,
        "purple" => 0x800080,
        "teal" => 0x008080,
        "navy" => 0x000080,
        "orange" => 0xffa500,
        "lime" => 0x00ff00,
        "rebeccapurple" => 0x663399,
        _ => return None,
    }))
}

/// Generic families, CSS-wide keywords and system aliases name no font.
fn generic_font(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "serif"
            | "sans-serif"
            | "monospace"
            | "cursive"
            | "fantasy"
            | "math"
            | "emoji"
            | "fangsong"
            | "system-ui"
            | "ui-serif"
            | "ui-sans-serif"
            | "ui-monospace"
            | "ui-rounded"
            | "blinkmacsystemfont"
            | "inherit"
            | "initial"
            | "unset"
            | "revert"
            | "revert-layer"
    )
}

/// The first real family in a CSS font list. Web pages often lead with
/// aliases such as -apple-system; those would become fonts nobody has.
fn font(doc: &mut Document, value: &str) -> Option<u16> {
    value
        .split(',')
        .map(|name| name.trim().trim_matches(['\'', '"']).trim())
        .find(|name| {
            !name.is_empty() && !name.starts_with('-') && !name.contains('(') && !generic_font(name)
        })
        .map(|name| doc.font_id(name))
}

fn css_declarations(style: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut quote = None;
    style
        .split(move |c| {
            if matches!(c, '\'' | '"') {
                if quote == Some(c) {
                    quote = None;
                } else if quote.is_none() {
                    quote = Some(c);
                }
            }
            c == ';' && quote.is_none()
        })
        .filter_map(|declaration| {
            let (name, value) = declaration.split_once(':')?;
            let value = value.trim();
            let value = value.strip_suffix("!important").unwrap_or(value).trim();
            Some((name.trim(), value))
        })
}

fn css<'a>(
    doc: &mut Document,
    frame: &mut Frame,
    declarations: impl Iterator<Item = (Cow<'a, str>, &'a str)>,
    work: &mut CssWork,
) {
    for (name, value) in declarations {
        if !work.spend(1 + name.len() + value.len()) {
            return;
        }
        // Interning a new font looks through the document's font table.
        if name == "font-family" && !work.spend(doc.fonts.len().saturating_mul(value.len().max(1)))
        {
            return;
        }
        let lower = value.to_ascii_lowercase();
        let name = name.as_ref();
        if !apply_char_css(doc, frame, name, value, &lower)
            && !apply_paragraph_css(frame, name, value, &lower)
        {
            apply_frame_css(frame, name, value, &lower);
        }
    }
}

/// A CSS length in twips, as the declarations keep them.
fn css_twips(value: &str, size: u16) -> Option<i32> {
    length(value, size).map(|n| (n * 20.).round().clamp(-288_000., 288_000.) as i32)
}

/// Apply a character declaration (font, size, weight, color, decoration,
/// spacing, vertical alignment). Returns whether `name` was one.
fn apply_char_css(
    doc: &mut Document,
    frame: &mut Frame,
    name: &str,
    value: &str,
    lower: &str,
) -> bool {
    let c = &mut frame.chp;
    match name {
        "font-family" => {
            if let Some(id) = font(doc, value) {
                c.font = id;
            }
        }
        "font-size" => {
            if let Some(size) = length(value, c.size) {
                c.size = (size * 2.).round().clamp(2., 3276.) as u16;
            }
        }
        "font-weight" => {
            c.bold =
                lower == "bold" || lower == "bolder" || lower.parse::<u16>().is_ok_and(|n| n >= 600)
        }
        "font-style" => c.italic = lower == "italic" || lower == "oblique",
        "color" => {
            if let Some(color) = color(value) {
                c.color = color;
            } else if lower == "inherit" {
                c.color = frame.parent_color;
            }
        }
        "text-decoration" | "text-decoration-line" => {
            c.underline = if lower.contains("underline") {
                Underline::Single
            } else {
                Underline::None
            };
            c.strike = lower.contains("line-through");
        }
        "text-decoration-style" if c.underline != Underline::None => {
            c.underline = match lower {
                "double" => Underline::Double,
                "dotted" => Underline::Dotted,
                _ => Underline::Single,
            }
        }
        "font-variant" | "font-variant-caps" => c.small_caps = lower == "small-caps",
        "text-transform" => c.all_caps = lower == "uppercase",
        "letter-spacing" => c.spacing = css_twips(value, c.size).unwrap_or(0),
        "vertical-align" => match lower {
            "super" => c.script = quill_core::Script::Super,
            "sub" => c.script = quill_core::Script::Sub,
            "baseline" => {
                c.script = quill_core::Script::None;
                c.position = 0;
            }
            _ => c.position = css_twips(value, c.size).unwrap_or(0),
        },
        // The text's own size under a superscript or subscript Quill
        // wrote, drawn smaller.
        "--quill-size" => {
            if let Some(t) = css_twips(value, c.size) {
                c.size = (t / 10).clamp(2, 3276) as u16;
            }
        }
        _ => return false,
    }
    true
}

/// Apply a paragraph declaration (shading, alignment, margins, indent, tab
/// stops, line height). Returns whether `name` was one.
fn apply_paragraph_css(frame: &mut Frame, name: &str, value: &str, lower: &str) -> bool {
    let size = frame.chp.size;
    let p = &mut frame.pap;
    match name {
        "background-color" => {
            if lower == "transparent" {
                p.shading_color = None;
            } else if let Some(c) = color(value) {
                p.shading_color = Some(c);
            }
        }
        "text-align" => {
            p.align = match lower {
                "right" | "end" => Align::Right,
                "center" => Align::Center,
                "justify" => Align::Justify,
                _ => Align::Left,
            }
        }
        // The shorthand, as Quill's own HTML and most browsers write it:
        // one to four values for top, right, bottom and left.
        "margin" => {
            let parts: Vec<&str> = value.split_ascii_whitespace().collect();
            let [top, right, bottom, left] = match parts.len() {
                1 => [0, 0, 0, 0],
                2 => [0, 1, 0, 1],
                3 => [0, 1, 2, 1],
                4 => [0, 1, 2, 3],
                _ => return true,
            };
            let side = |i: usize| css_twips(parts[i], size);
            if let Some(n) = side(top) {
                p.before = n.max(0);
            }
            if let Some(n) = side(right) {
                p.right = n;
            }
            if let Some(n) = side(bottom) {
                p.after = n.max(0);
            }
            if let Some(n) = side(left) {
                p.left = n;
                frame.own_left = true;
            }
        }
        "margin-left" => {
            if let Some(n) = css_twips(value, size) {
                p.left = n;
                frame.own_left = true;
            }
        }
        "margin-right" => {
            if let Some(n) = css_twips(value, size) {
                p.right = n;
            }
        }
        "margin-top" => {
            if let Some(n) = css_twips(value, size) {
                p.before = n.max(0);
            }
        }
        "margin-bottom" => {
            if let Some(n) = css_twips(value, size) {
                p.after = n.max(0);
            }
        }
        "text-indent" => {
            if let Some(n) = css_twips(value, size) {
                p.first = n;
            }
        }
        "tab-stops" => p.tabs = tab_stops(lower, size),
        "line-height" => {
            p.line = if lower == "normal" {
                LineSpacing::Auto
            } else if let Ok(n) = lower.parse::<f64>() {
                LineSpacing::Multiple((n * 240.).clamp(1., 65535.) as u16)
            } else {
                css_twips(value, size)
                    .map(LineSpacing::AtLeast)
                    .unwrap_or(LineSpacing::Auto)
            }
        }
        _ => return false,
    }
    true
}

/// Apply a block-level or frame declaration (white space, page breaks,
/// size, list style, borders, skipping the element).
fn apply_frame_css(frame: &mut Frame, name: &str, value: &str, lower: &str) {
    let size = frame.chp.size;
    let p = &mut frame.pap;
    match name {
        "white-space" => frame.pre = lower.starts_with("pre") || lower == "break-spaces",
        "break-before" | "page-break-before" => {
            p.page_break_before = matches!(lower, "page" | "always")
        }
        "break-after" | "page-break-after" => p.keep_with_next = lower == "avoid",
        "break-inside" | "page-break-inside" => p.keep_together = lower == "avoid",
        "width" | "height" => {
            let size = match lower.strip_suffix('%') {
                Some(n) => n.trim().parse::<f64>().ok().map(Size::Percent),
                None => css_twips(value, size).map(Size::Twips),
            };
            if name == "width" {
                frame.width = size;
            } else if let Some(Size::Twips(h)) = size {
                frame.height = Some(h);
            }
        }
        "list-style" | "list-style-type" => {
            frame.list_none = lower.contains("none");
            if let Some(kind) = list_style_type(value) {
                frame.list_type = Some(kind);
            }
        }
        "border" | "border-style" | "border-top" | "border-bottom" | "border-left"
        | "border-right" => {
            frame.border =
                !(lower.contains("none") || lower.contains("hidden") || lower.starts_with('0'))
        }
        "display" if lower == "none" => frame.skip = true,
        "visibility" if lower == "hidden" => frame.skip = true,
        _ => {}
    }
}

/// How much HTML one read takes on.
struct Limits {
    bytes: usize,
    depth: usize,
    tags: usize,
    /// "HTML clipboard content" or "The HTML file", for error messages.
    what: &'static str,
    /// Refuse a tag the input ends inside, rather than dropping it as a
    /// browser does at the end of a file.
    strict: bool,
    css_work: usize,
}

const CLIPBOARD: Limits = Limits {
    bytes: 8 << 20,
    depth: 128,
    tags: 100_000,
    what: "HTML clipboard content",
    strict: true,
    css_work: MAX_CSS_WORK,
};

const FILE: Limits = Limits {
    bytes: 64 << 20,
    depth: 512,
    tags: 2_000_000,
    what: "The HTML file",
    strict: false,
    css_work: MAX_CSS_WORK,
};

/// Elements with no content and no end tag.
const VOID: &[&str] = &[
    "area", "base", "basefont", "br", "col", "embed", "frame", "hr", "img", "input", "keygen",
    "link", "meta", "param", "source", "track", "wbr",
];

/// Elements whose content is text up to their end tag, never markup.
const RAW: &[&str] = &[
    "script", "style", "textarea", "title", "xmp", "noembed", "noframes", "iframe",
];

fn find_ascii_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    haystack
        .as_bytes()
        .windows(needle.len())
        .position(|part| part.eq_ignore_ascii_case(needle.as_bytes()))
}

/// Pop the elements from `at` up, each into its parent.
fn pop_to(stack: &mut Vec<Element>, at: usize) {
    while stack.len() > at.max(1) {
        let e = stack.pop().expect("checked");
        if let Some(parent) = stack.last_mut() {
            parent.children.push(Node::Element(e));
        }
    }
}

/// Close the nearest open element named in `names`, unless one of
/// `boundary` is nearer: a new list item closes the last one, but not one
/// in an outer list.
fn close_open(stack: &mut Vec<Element>, names: &[&str], boundary: &[&str]) {
    for k in (1..stack.len()).rev() {
        let name = stack[k].name.as_str();
        if names.contains(&name) {
            pop_to(stack, k);
            return;
        }
        if boundary.contains(&name) {
            return;
        }
    }
}

/// The ends HTML leaves out: a block closes an open paragraph, a list
/// item the last item, a cell the last cell, and so on.
fn close_implied(stack: &mut Vec<Element>, tag: &str) {
    const SCOPE: &[&str] = &[
        "table", "td", "th", "caption", "li", "dd", "dt", "button", "body",
    ];
    match tag {
        "li" => close_open(stack, &["li"], &["ul", "ol", "menu", "table", "td", "th"]),
        "dt" | "dd" => close_open(stack, &["dt", "dd"], &["dl", "table", "td", "th"]),
        "tr" => close_open(stack, &["tr"], &["table"]),
        "td" | "th" => close_open(stack, &["td", "th"], &["tr", "table"]),
        "thead" | "tbody" | "tfoot" => close_open(stack, &["thead", "tbody", "tfoot"], &["table"]),
        "option" => close_open(stack, &["option"], &["select", "datalist"]),
        _ => {}
    }
    if matches!(
        tag,
        "p" | "div"
            | "ul"
            | "ol"
            | "dl"
            | "li"
            | "table"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "pre"
            | "blockquote"
            | "hr"
            | "section"
            | "article"
            | "aside"
            | "header"
            | "footer"
            | "nav"
            | "main"
            | "form"
            | "figure"
            | "address"
            | "fieldset"
            | "details"
            | "menu"
            | "center"
    ) {
        close_open(stack, &["p"], SCOPE);
    }
}

/// HTML as a tree, the way a browser would build it from loose markup.
fn parse(html: &str, limits: &Limits) -> Result<Element, String> {
    let what = limits.what;
    let mut stack = vec![Element {
        name: "#root".into(),
        ..Element::default()
    }];
    let text = |stack: &mut Vec<Element>, t: String| {
        if let Some(top) = stack.last_mut() {
            match top.children.last_mut() {
                Some(Node::Text(s)) => s.push_str(&t),
                _ => top.children.push(Node::Text(t)),
            }
        }
    };
    let mut i = 0;
    let mut tags = 0;
    while i < html.len() {
        let rest = &html[i..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            i = comment.find("-->").map_or(html.len(), |n| i + 4 + n + 3);
            continue;
        }
        if !rest.starts_with('<') {
            let end = rest.find('<').map_or(html.len(), |n| i + n);
            text(&mut stack, entities(&html[i..end]));
            i = end;
            continue;
        }
        // A < that starts no tag is text.
        if !rest[1..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?'))
        {
            text(&mut stack, "<".into());
            i += 1;
            continue;
        }
        let end = tag_end(&rest[1..]).map(|offset| i + 1 + offset);
        let Some(end) = end else {
            if limits.strict {
                return Err(format!("{what} has an unfinished tag."));
            }
            break;
        };
        tags += 1;
        if tags > limits.tags {
            return Err(format!("{what} has too many elements."));
        }
        let raw = html[i + 1..end].trim();
        i = end + 1;
        if raw.starts_with(['!', '?']) {
            continue;
        }
        let close = raw.starts_with('/');
        let body = raw.trim_start_matches('/');
        let name_end = body
            .find(|c: char| c.is_ascii_whitespace() || c == '/')
            .unwrap_or(body.len());
        let tag = body[..name_end].to_ascii_lowercase();
        if close && tag != "br" {
            if let Some(at) = stack.iter().rposition(|e| e.name == tag)
                && at > 0
            {
                pop_to(&mut stack, at);
            }
            continue;
        }
        close_implied(&mut stack, &tag);
        let mut e = Element {
            name: tag.clone(),
            attrs: if close {
                Vec::new()
            } else {
                attributes(&body[name_end..])
            },
            children: Vec::new(),
            ..Default::default()
        };
        if RAW.contains(&tag.as_str()) && !raw.ends_with('/') {
            let stop = find_ascii_case_insensitive(&html[i..], &format!("</{tag}"))
                .map_or(html.len(), |n| i + n);
            let content = &html[i..stop];
            let content = if matches!(tag.as_str(), "title" | "textarea") {
                entities(content)
            } else {
                content.to_string()
            };
            e.children.push(Node::Text(content));
            i = html[stop..].find('>').map_or(html.len(), |n| stop + n + 1);
            if let Some(top) = stack.last_mut() {
                top.children.push(Node::Element(e));
            }
            continue;
        }
        if VOID.contains(&tag.as_str()) || raw.ends_with('/') {
            if let Some(top) = stack.last_mut() {
                top.children.push(Node::Element(e));
            }
            continue;
        }
        if stack.len() > limits.depth {
            return Err(format!("{what} is nested too deeply."));
        }
        stack.push(e);
    }
    pop_to(&mut stack, 1);
    Ok(stack.pop().expect("the root stays"))
}

// Style sheets: simple selectors only (tag, .class, #id, and one parent
// or ancestor), which covers Quill's own exports and plain pages.

#[derive(Clone, Debug, Default)]
struct Simple {
    tag: Option<String>,
    classes: Vec<String>,
    id: Option<String>,
}

impl Simple {
    fn parse(s: &str) -> Option<Simple> {
        if s.is_empty() || s.contains([':', '[', '(', '+', '~']) {
            return None;
        }
        let mut out = Simple::default();
        let mut rest = s;
        let head = rest.find(['.', '#']).unwrap_or(rest.len());
        let tag = &rest[..head];
        if !tag.is_empty() && tag != "*" {
            out.tag = Some(tag.to_ascii_lowercase());
        }
        rest = &rest[head..];
        while let Some(kind) = rest.chars().next() {
            let end = rest[1..].find(['.', '#']).map_or(rest.len(), |n| n + 1);
            let name = rest[1..end].to_string();
            if name.is_empty() {
                return None;
            }
            if kind == '.' {
                out.classes.push(name);
            } else {
                out.id = Some(name);
            }
            rest = &rest[end..];
        }
        Some(out)
    }

    fn matches(&self, e: &Element, work: &mut CssWork) -> bool {
        if !work.spend(1 + self.tag.as_ref().map_or(0, String::len))
            || self.tag.as_ref().is_some_and(|t| *t != e.name)
        {
            return false;
        }
        if let Some(id) = &self.id
            && (!work.spend(e.attrs.len() + id.len()) || e.attr("id") != Some(id.as_str()))
        {
            return false;
        }
        if self.classes.is_empty() {
            return true;
        }
        if !work.spend(e.attrs.len()) {
            return false;
        }
        let classes = e.attr("class").unwrap_or_default();
        self.classes.iter().all(|class| {
            work.spend(classes.len().max(1))
                && classes
                    .split_whitespace()
                    .any(|word| word == class.as_str())
        })
    }

    fn weight(&self) -> u32 {
        self.id.is_some() as u32 * 100 + self.classes.len() as u32 * 10 + self.tag.is_some() as u32
    }
}

struct Rule {
    target: Simple,
    /// The element's parent (true) or any ancestor (false) must match.
    context: Option<(bool, Simple)>,
    weight: u32,
    /// Shared by every selector of one block, so a long list of selectors
    /// over a big block holds the text once.
    declarations: Arc<[CssDeclaration]>,
}

type CssDeclaration = (Box<str>, Box<str>);

const MAX_RULES: usize = 10_000;
const MAX_SELECTOR_BYTES: usize = 4 << 10;
const MAX_SHEET_BYTES: usize = 8 << 20;
const MAX_DECLARATION_BYTES: usize = 4 << 20;
const MAX_CSS_WORK: usize = 64 << 20;

/// Charge repeated work before doing it. Once a page runs out, the rest of
/// the text still imports, with the formatting that could be read so far.
struct CssWork {
    left: usize,
    exhausted: bool,
}

impl CssWork {
    fn spend(&mut self, units: usize) -> bool {
        if !self.exhausted
            && let Some(left) = self.left.checked_sub(units)
        {
            self.left = left;
            true
        } else {
            self.exhausted = true;
            false
        }
    }
}

#[derive(Default)]
struct SheetNotes {
    imports: bool,
    limited: bool,
}

/// Read simple rules and report linked sheets and omitted formatting.
fn style_sheet(css: &str, rules: &mut Vec<Rule>, bytes_left: &mut usize) -> SheetNotes {
    let mut text = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(at) = rest.find("/*") {
        text.push_str(&rest[..at]);
        rest = rest[at + 2..]
            .find("*/")
            .map_or("", |n| &rest[at + 2 + n + 2..]);
    }
    text.push_str(rest);
    let mut notes = SheetNotes::default();
    let mut rest = text.as_str();
    while !rest.is_empty() {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        if rules.len() >= MAX_RULES {
            notes.limited = true;
            break;
        }
        if let Some(at_rule) = rest.strip_prefix('@') {
            notes.imports |= at_rule
                .as_bytes()
                .get(..6)
                .is_some_and(|name| name.eq_ignore_ascii_case(b"import"));
            let Some(boundary) = rest.find([';', '{']) else {
                break;
            };
            if rest.as_bytes()[boundary] == b';' {
                rest = &rest[boundary + 1..];
            } else {
                // Skip the block, nested braces and all.
                let mut depth = 0;
                let mut end = rest.len();
                for (offset, c) in rest[boundary..].char_indices() {
                    match c {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                end = boundary + offset + 1;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                rest = &rest[end..];
            }
            continue;
        }
        let Some(open) = rest.find('{') else { break };
        let close = rest[open..].find('}').map_or(rest.len(), |n| open + n);
        let declarations = &rest[open + 1..close];
        let mut shared: Option<Arc<[CssDeclaration]>> = None;
        for selector in rest[..open].split(',') {
            if rules.len() >= MAX_RULES {
                notes.limited = true;
                break;
            }
            if selector.len() > MAX_SELECTOR_BYTES {
                notes.limited = true;
                continue;
            }
            let spaced = selector.replace('>', " > ");
            let parts: Vec<&str> = spaced.split_whitespace().collect();
            let (target, context) = match parts.as_slice() {
                [t] => (Simple::parse(t), None),
                [.., c, ">", t] => (Simple::parse(t), Simple::parse(c).map(|c| (true, c))),
                [.., c, t] => (Simple::parse(t), Simple::parse(c).map(|c| (false, c))),
                _ => (None, None),
            };
            let Some(target) = target else { continue };
            if parts.len() > 1 && context.is_none() {
                continue;
            }
            let weight = target.weight() + context.as_ref().map_or(0, |c| c.1.weight());
            if shared.is_none() {
                // Past the byte budget, the rest of the sheet is dropped.
                if declarations.len() > *bytes_left {
                    notes.limited = true;
                    return notes;
                }
                *bytes_left -= declarations.len();
                shared = Some(Arc::from(
                    css_declarations(declarations)
                        .map(|(name, value)| {
                            (name.to_ascii_lowercase().into_boxed_str(), value.into())
                        })
                        .collect::<Vec<_>>(),
                ));
            }
            let Some(declarations) = shared.clone() else {
                continue;
            };
            rules.push(Rule {
                target,
                context,
                weight,
                declarations,
            });
        }
        rest = &rest[(close + 1).min(rest.len())..];
    }
    notes
}

/// Every element named `name` under `e`.
fn find_all<'e>(e: &'e Element, name: &str, out: &mut Vec<&'e Element>) {
    for c in e.elements() {
        if c.name == name {
            out.push(c);
        }
        find_all(c, name, out);
    }
}

/// The list an outermost ul or ol becomes, on a definition of its own
/// whose levels the lists inside it set, first come first.
struct HtmlList {
    list: u32,
    def: u32,
    set: [bool; quill_core::numbering::LEVELS],
}

/// A list being read: numbered or not, the count so far and the style
/// of its numbers.
struct List {
    ordered: bool,
    n: i32,
    kind: char,
    none: bool,
}

struct Reader<'a> {
    doc: Document,
    report: ImportReport,
    rules: Vec<Rule>,
    css_work: CssWork,
    /// The elements being read, outermost first, for style sheet rules.
    path: Vec<&'a Element>,
    /// The paragraph being written, and whether to keep it when empty.
    cur: Option<Paragraph>,
    keep: bool,
    /// A space held back until the next character, since a run of spaces
    /// reads as one. It keeps the formatting it had where it appeared, so
    /// the space before a link is not part of the link.
    space: Option<CharProps>,
    lists: Vec<List>,
    /// The list being read, and the list item the next paragraph starts:
    /// its list and level, and the level's indents.
    html_list: Option<HtmlList>,
    item: Option<(quill_core::numbering::ListRef, i32, i32)>,
    tables: u32,
    /// Reading a file rather than the clipboard: styles named by Quill's
    /// export are added to the document.
    file: bool,
}

/// What a CSS list-style-type shows: an ol type's letter for numbers, or
/// the bullet itself (a quoted string's first character).
fn list_style_type(value: &str) -> Option<char> {
    let v = value.trim();
    if let Some(quoted) = v
        .strip_prefix(['"', '\''])
        .and_then(|q| q.chars().next())
        .filter(|c| !c.is_whitespace())
    {
        return Some(quoted);
    }
    v.split_whitespace().find_map(|word| {
        Some(match word.to_ascii_lowercase().as_str() {
            "decimal" => '1',
            "lower-alpha" | "lower-latin" => 'a',
            "upper-alpha" | "upper-latin" => 'A',
            "lower-roman" => 'i',
            "upper-roman" => 'I',
            "disc" => '\u{2022}',
            "circle" => '\u{25E6}',
            "square" => '\u{25AA}',
            _ => return None,
        })
    })
}

/// The tab stops of Word's `tab-stops` CSS: each place, after its kind
/// (left if none) and leader. "list" tabs and unknown words are passed
/// over; after 64 tabs (Word's most) the rest are left out.
fn tab_stops(value: &str, size: u16) -> Vec<TabStop> {
    let mut tabs: Vec<TabStop> = Vec::new();
    let mut t = TabStop::default();
    for word in value.split_ascii_whitespace() {
        match word {
            "left" => t.align = TabAlign::Left,
            "center" => t.align = TabAlign::Center,
            "right" => t.align = TabAlign::Right,
            "decimal" => t.align = TabAlign::Decimal,
            "bar" => t.align = TabAlign::Bar,
            "dotted" | "middot" => t.leader = TabLeader::Dots,
            "dashed" => t.leader = TabLeader::Dashes,
            "lined" | "heavy" => t.leader = TabLeader::Underline,
            "blank" => t.leader = TabLeader::None,
            w => {
                if let Some(n) = length(w, size).filter(|n| (0.0..=1_584.0).contains(n)) {
                    t.pos = (n * 20.).round() as i32;
                    tabs.retain(|x| x.pos != t.pos);
                    let at = tabs.partition_point(|x| x.pos < t.pos);
                    tabs.insert(at, t);
                    if tabs.len() >= 64 {
                        break;
                    }
                }
                if length(w, size).is_some() {
                    t = TabStop::default();
                }
            }
        }
    }
    tabs
}

/// How many tabs a span of Word's stands for (`mso-tab-count`), at most
/// 64.
fn tab_count(e: &Element) -> Option<usize> {
    let style = e.attr("style")?;
    let at = style.find("mso-tab-count")?;
    let rest = style[at + "mso-tab-count".len()..]
        .trim_start()
        .strip_prefix(':')?;
    let digits: String = rest
        .trim_start()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse::<usize>().ok().map(|n| n.clamp(1, 64))
}

/// An element's own padding-left, in twips, from its style attribute:
/// how far a list sits in from the one round it.
fn padding_left(style: &str) -> Option<i32> {
    style.split(';').find_map(|d| {
        let (name, value) = d.split_once(':')?;
        (name.trim().eq_ignore_ascii_case("padding-left"))
            .then(|| length(value, 24))
            .flatten()
            .map(|pt| (pt * 20.).round().clamp(0., 31_680.) as i32)
    })
}

/// The bullet for a list this deep.
fn bullet(depth: usize) -> char {
    ['\u{2022}', '\u{25E6}', '\u{25AA}'][(depth.max(1) - 1) % 3]
}

/// A list's `start` or an item's `value`, held to +/-1,000,000 so the
/// counting around it cannot overflow.
fn list_value(attr: Option<&str>) -> Option<i32> {
    let n: i64 = attr?.trim().parse().ok()?;
    Some(n.clamp(-1_000_000, 1_000_000) as i32)
}

fn list_number(n: i32, kind: char) -> String {
    let letters = |upper: bool| {
        let mut s = String::new();
        let mut k = n.max(1);
        while k > 0 {
            k -= 1;
            let base = if upper { b'A' } else { b'a' };
            s.insert(0, (base + (k % 26) as u8) as char);
            k /= 26;
        }
        s
    };
    let roman = |upper: bool| {
        let mut s = String::new();
        let mut k = n.clamp(1, 3999);
        for (v, r) in [
            (1000, "m"),
            (900, "cm"),
            (500, "d"),
            (400, "cd"),
            (100, "c"),
            (90, "xc"),
            (50, "l"),
            (40, "xl"),
            (10, "x"),
            (9, "ix"),
            (5, "v"),
            (4, "iv"),
            (1, "i"),
        ] {
            while k >= v {
                s.push_str(r);
                k -= v;
            }
        }
        if upper { s.to_uppercase() } else { s }
    };
    match kind {
        'a' => letters(false),
        'A' => letters(true),
        'i' => roman(false),
        'I' => roman(true),
        _ => n.to_string(),
    }
}

impl<'a> Reader<'a> {
    fn style_element(&mut self, e: &Element, frame: &mut Frame) {
        let work = &mut self.css_work;
        if work.exhausted {
            return;
        }
        let mut matched = Vec::new();
        for (index, rule) in self.rules.iter().enumerate() {
            let found = rule.target.matches(e, work)
                && match &rule.context {
                    None => true,
                    Some((true, parent)) => {
                        self.path.last().is_some_and(|p| parent.matches(p, work))
                    }
                    Some((false, ancestor)) => {
                        let mut found = false;
                        for element in self.path.iter().rev() {
                            found = ancestor.matches(element, work);
                            if found || work.exhausted {
                                break;
                            }
                        }
                        found
                    }
                };
            if work.exhausted {
                return;
            }
            if found {
                matched.push((rule.weight, index));
            }
        }
        // The original index preserves source order for equal specificity.
        let sort_work = matched.len() * matched.len().checked_ilog2().unwrap_or(0) as usize;
        if !work.spend(sort_work) {
            return;
        }
        matched.sort_unstable();
        for (_, index) in matched {
            let declarations = self.rules[index]
                .declarations
                .iter()
                .map(|(name, value)| (Cow::Borrowed(name.as_ref()), value.as_ref()));
            css(&mut self.doc, frame, declarations, work);
            if work.exhausted {
                return;
            }
        }
        if let Some(style) = e.attr("style")
            && work.spend(style.len())
        {
            let declarations = css_declarations(style)
                .map(|(name, value)| (Cow::Owned(name.to_ascii_lowercase()), value));
            css(&mut self.doc, frame, declarations, work);
        }
    }

    /// The format for `e` inside `parent`: what the tag means, then the
    /// style sheet's rules, then its own style attribute.
    fn frame_for(&mut self, e: &Element, parent: &Frame) -> Frame {
        let mut f = parent.clone();
        f.parent_color = parent.chp.color;
        f.width = None;
        f.height = None;
        f.border = false;
        f.own_left = false;
        let size = f.chp.size;
        match e.name.as_str() {
            "b" | "strong" => f.chp.bold = true,
            "i" | "em" | "cite" | "var" | "dfn" | "address" => f.chp.italic = true,
            "u" | "ins" => f.chp.underline = Underline::Single,
            // A link to another page, blue and underlined as a browser
            // shows it unless the page's styles say otherwise. Links to
            // places on the same page stay plain text, and so does a link
            // Quill could not keep, so it does not look like a link.
            "a" if let Some(href) = e
                .attr("href")
                .map(str::trim)
                .filter(|h| !h.is_empty() && !h.starts_with('#')) =>
            {
                f.chp.link = quill_core::link::intern(quill_core::Link {
                    new_window: e.attr("target") == Some("_blank"),
                    ..quill_core::Link::new(href)
                });
                if f.chp.link != 0 {
                    f.chp.color = quill_core::link::BROWSER_BLUE;
                    f.chp.underline = Underline::Single;
                }
            }
            "mark" => f.pap.shading_color = Some(quill_core::props::HIGHLIGHTS[0].2),
            "s" | "strike" | "del" => f.chp.strike = true,
            "sup" => f.chp.script = quill_core::Script::Super,
            "sub" => f.chp.script = quill_core::Script::Sub,
            "small" => f.chp.size = (size * 5 / 6).max(2),
            "big" => f.chp.size = (u32::from(size) * 6 / 5).min(3276) as u16,
            "code" | "tt" | "kbd" | "samp" | "pre" => {
                f.chp.font = self.doc.code_font_id();
                f.pre |= e.name == "pre";
            }
            "center" => f.pap.align = Align::Center,
            "blockquote" | "dd" => f.pap.left += 720,
            "th" => {
                f.chp.bold = true;
                f.pap.align = Align::Center;
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let level = e.name[1..].parse::<u16>().unwrap_or(1);
                if let Some(id) = self.doc.styles.find(&format!("heading {level}")) {
                    let align = f.pap.align;
                    f.pap = self.doc.styles.get(id).pap.clone();
                    f.pap.align = align;
                }
                f.chp.bold = true;
                f.chp.size = [48, 36, 28, 24, 20, 16][level.clamp(1, 6) as usize - 1];
            }
            _ => {}
        }
        for (name, value) in &e.attrs {
            match name.as_str() {
                "face" if e.name == "font" => {
                    if let Some(id) = font(&mut self.doc, value) {
                        f.chp.font = id;
                    }
                }
                "color" if e.name == "font" => {
                    if let Some(color) = color(value) {
                        f.chp.color = color;
                    }
                }
                "size" if e.name == "font" => {
                    if let Ok(n) = value.trim().parse::<usize>() {
                        f.chp.size = [16, 20, 24, 28, 36, 48, 72][n.clamp(1, 7) - 1];
                    }
                }
                "align" if e.name != "img" && e.name != "table" => {
                    f.pap.align = match value.to_ascii_lowercase().as_str() {
                        "center" => Align::Center,
                        "right" => Align::Right,
                        "justify" => Align::Justify,
                        _ => Align::Left,
                    }
                }
                "width" | "height" => {
                    let v = value.trim();
                    let size = match v.strip_suffix('%') {
                        Some(n) => n.trim().parse::<f64>().ok().map(Size::Percent),
                        None => length(v, f.chp.size).map(|pt| Size::Twips((pt * 20.) as i32)),
                    };
                    if name == "width" {
                        f.width = size;
                    } else if let Some(Size::Twips(h)) = size {
                        f.height = Some(h);
                    }
                }
                "hidden" => f.skip = true,
                _ => {}
            }
        }
        self.style_element(e, &mut f);
        if INLINE.contains(&e.name.as_str()) {
            // Behind text, a background is a highlight. White is what most
            // pages put there, and shows nothing.
            let behind = std::mem::replace(&mut f.pap.shading_color, parent.pap.shading_color);
            if behind != parent.pap.shading_color {
                f.chp.highlight = behind.filter(|c| c.0 != 0xFF_FFFF);
            }
        }
        if let Some(name) = e.attr("data-quill-character") {
            if let Some(id) = self.doc.styles.find_character(name) {
                f.chp.character_style = id;
                f.chp.direct_format = e
                    .attr("data-quill-direct")
                    .and_then(|n| n.parse::<u16>().ok())
                    .unwrap_or(0)
                    & quill_core::character_styles::CharacterFormat::ALL;
            } else {
                self.report.note(notes::CHARACTER_STYLES);
            }
        }
        // The page's own margins are not the paragraphs'.
        if matches!(e.name.as_str(), "body" | "html") {
            f.pap = parent.pap.clone();
        }
        f
    }

    /// End the paragraph being written. A last line break adds no line in
    /// a browser, so it goes; a paragraph that had one stays, empty.
    fn flush(&mut self, out: &mut Vec<Paragraph>) {
        self.space = None;
        let Some(mut p) = self.cur.take() else {
            return;
        };
        let broke = p.text.ends_with(chars::LINE_BREAK);
        if broke {
            let end = p.text.len();
            p.remove(end - chars::LINE_BREAK.len_utf8(), end);
        }
        if p.text.is_empty() && !self.keep && !broke {
            return;
        }
        p.pap
            .set_level(self.tables.min(quill_core::limits::MAX_TABLE_LEVEL as u32) as u8);
        out.push(p);
        self.keep = false;
    }

    /// Start a paragraph for a block in format `f`.
    fn start(&mut self, out: &mut Vec<Paragraph>, f: &Frame, keep: bool) {
        self.flush(out);
        self.cur = Some(self.new_para(f));
        self.keep = keep;
    }

    /// The paragraph being written, starting one in format `f` if none is.
    fn para(&mut self, f: &Frame) -> &mut Paragraph {
        if self.cur.is_none() {
            self.cur = Some(self.new_para(f));
        }
        self.cur.as_mut().expect("just set")
    }

    /// A new paragraph in format `f`: a list item's first paragraph when
    /// one is waiting, in its list and hanging its number from the level's
    /// indents, in List Paragraph when it would be Normal. A margin or
    /// text-indent of the paragraph's own (as Quill's export writes for
    /// one whose indents differ from its level's) moves it from there.
    fn new_para(&mut self, f: &Frame) -> Paragraph {
        let mut p = Paragraph::new(f.pap.clone(), f.chp);
        if let Some((r, left, hanging)) = self.item.take() {
            p.pap.list = Some(r);
            let own = if f.own_left { f.pap.left } else { 0 };
            p.pap.left = left.saturating_add(own);
            p.pap.first = f.pap.first.saturating_sub(hanging);
            if p.pap.style == 0
                && let Some(id) = self.doc.styles.find("List Paragraph")
            {
                p.pap.style = id;
            }
        }
        p
    }

    /// Set level `depth` of the list being read from a ul or ol (numbered
    /// in `kind`, or bulleted with it) the first time a list that deep
    /// comes; a later one that starts elsewhere starts the level again.
    /// An outermost one starts a list of its own.
    fn list_level(
        &mut self,
        depth: usize,
        ordered: bool,
        kind: char,
        start: Option<i32>,
        padding: Option<i32>,
        quill: Option<&Element>,
    ) {
        use quill_core::limits::MAX_LISTS;
        use quill_core::numbering::{LEVELS, LevelAlign, ListDefinition, ListLevel};
        let numbering = &mut self.doc.styles.numbering;
        if depth == 0 {
            self.html_list = None;
            if let Some(list) = numbering.add_with_definition(ListDefinition::standard(!ordered)) {
                self.html_list = Some(HtmlList {
                    list,
                    def: numbering.definitions.len() as u32 - 1,
                    set: [false; LEVELS],
                });
            }
        }
        let Some(h) = &mut self.html_list else {
            return;
        };
        if depth >= LEVELS {
            return;
        }
        if !h.set[depth] {
            h.set[depth] = true;
            let level = if ordered {
                ListLevel {
                    format: match kind {
                        'a' => "lowerLetter",
                        'A' => "upperLetter",
                        'i' => "lowerRoman",
                        'I' => "upperRoman",
                        _ => "decimal",
                    }
                    .into(),
                    text: format!("%{}.", depth + 1),
                    start: start.unwrap_or(1).max(0),
                    align: LevelAlign::Start,
                    hanging: 360,
                    ..ListLevel::numbered(depth)
                }
            } else {
                let mut level = ListLevel::bulleted(depth);
                if !matches!(kind, '1' | 'a' | 'A' | 'i' | 'I') {
                    level.text = kind.to_string();
                }
                level
            };
            let levels = &mut numbering.definitions[h.def as usize].levels;
            let mut level = level;
            // Quill's export says the level's text and format exactly.
            if let Some(e) = quill {
                if let Some(text) = e.attr("data-quill-text") {
                    level.text = text
                        .chars()
                        .take(quill_core::numbering::MAX_LEVEL_TEXT)
                        .collect();
                }
                if let Some(format) = e.attr("data-quill-format").filter(|f| {
                    !f.is_empty() && f.len() <= 32 && f.bytes().all(|b| b.is_ascii_alphanumeric())
                }) {
                    level.format = format.to_string();
                }
                level.legal = e.attr("data-quill-legal") == Some("1");
            }
            let quill_hanging = quill
                .and_then(|e| e.attr("data-quill-hanging"))
                .and_then(|h| h.parse::<i32>().ok())
                .map(|h| h.clamp(-31_680, 31_680));
            // A list's padding sets where its text starts; its number
            // hangs a quarter inch out, or as far as there is room.
            if let Some(pad) = padding {
                let parent = if depth == 0 {
                    0
                } else {
                    levels[depth - 1].left
                };
                level.left = parent + pad;
                level.hanging = level.hanging.min(level.left);
            }
            if let Some(h) = quill_hanging {
                level.hanging = h;
            }
            levels[depth] = level;
        } else if let Some(start) = start.filter(|_| ordered)
            && numbering.lists.len() < MAX_LISTS
        {
            h.list = numbering
                .restart(h.list, depth as u8, start.max(0))
                .unwrap_or(h.list);
        }
    }

    fn text(&mut self, t: &str, f: &Frame) {
        if f.skip {
            return;
        }
        for c in t.chars() {
            if !f.pre && c.is_ascii_whitespace() {
                if self.space.is_none() && self.cur.as_ref().is_some_and(|p| !p.text.is_empty()) {
                    self.space = Some(f.chp);
                }
                continue;
            }
            if c.is_control() && !matches!(c, '\n' | '\t' | '\r') {
                continue;
            }
            let space = self.space.take();
            let p = self.para(f);
            if let Some(chp) = space {
                append(p, " ", chp);
            }
            if f.pre && matches!(c, '\n' | '\r') {
                append(p, &chars::LINE_BREAK.to_string(), f.chp);
            } else {
                let mut buf = [0u8; 4];
                append(p, c.encode_utf8(&mut buf), f.chp);
            }
        }
    }

    fn children(&mut self, e: &'a Element, f: &Frame, out: &mut Vec<Paragraph>) {
        for n in &e.children {
            match n {
                Node::Text(t) => self.text(t, f),
                Node::Element(c) => self.element(c, f, out),
            }
        }
    }

    /// Elements whose content is not read at all, with the note their
    /// presence earns. Returns true when the element is left out.
    fn ignored_element(&mut self, name: &str) -> bool {
        match name {
            "script" | "style" | "head" | "template" | "noscript" | "title" | "meta" | "link"
            | "base" | "param" | "source" | "track" | "datalist" | "option" | "map" | "area" => {
                true
            }
            "iframe" | "frame" | "frameset" => {
                self.report.note(notes::EMBEDDED_DOCUMENTS);
                true
            }
            "object" | "embed" | "applet" | "video" | "audio" | "canvas" => {
                self.report.note(notes::OBJECTS);
                true
            }
            "svg" => {
                self.report.note(notes::DRAWINGS);
                true
            }
            "input" | "select" | "textarea" => {
                self.report.note(notes::CONTROLS);
                true
            }
            _ => false,
        }
    }

    /// The elements that finish without the general children walk: a tab
    /// span, a break, a picture, math, a rule, a quote, or a block.
    /// Returns whether `name` was one of them.
    fn inline_element(
        &mut self,
        e: &'a Element,
        name: &str,
        f: &Frame,
        out: &mut Vec<Paragraph>,
    ) -> bool {
        match name {
            // Word's tab in its HTML: a span of spaces it reads as tabs.
            "span" if tab_count(e).is_some() => {
                let n = tab_count(e).unwrap_or(1);
                self.space = None;
                let p = self.para(f);
                append(p, &"\t".repeat(n), f.chp);
            }
            "br" => {
                let class = e.attr("class").unwrap_or_default();
                let c = if class.contains("page-break") {
                    chars::PAGE_BREAK
                } else if class.contains("column-break") {
                    chars::COLUMN_BREAK
                } else {
                    chars::LINE_BREAK
                };
                self.space = None;
                let p = self.para(f);
                append(p, &c.to_string(), f.chp);
            }
            "img" => self.picture(e, f),
            "math" => {
                self.report.note(notes::EQUATIONS);
                self.space = None;
                let p = self.para(f);
                crate::math::mathml(e, p, f.chp);
            }
            "hr" => {
                self.start(out, f, true);
                if let Some(p) = &mut self.cur {
                    p.pap.borders.bottom = BorderLine {
                        style: BorderStyle::Single,
                        space: 0,
                        ..Default::default()
                    };
                }
                self.flush(out);
            }
            "q" => {
                self.text("\u{201C}", f);
                self.children(e, f, out);
                self.text("\u{201D}", f);
            }
            _ if block(name) => {
                let keep = name == "p";
                let mut f = f.clone();
                if let Some(style) = e.attr("data-quill-style") {
                    f.pap.style = self.named_style(style, e, &f);
                }
                self.start(out, &f, keep);
                self.children(e, &f, out);
                self.flush(out);
            }
            _ => return false,
        }
        true
    }

    fn element(&mut self, e: &'a Element, parent: &Frame, out: &mut Vec<Paragraph>) {
        let name = e.name.as_str();
        if self.ignored_element(name) {
            return;
        }
        let f = self.frame_for(e, parent);
        if f.skip {
            return;
        }
        self.path.push(e);
        if !self.inline_element(e, name, &f, out) {
            match name {
                "table" => self.table(e, &f, out),
                "ul" | "ol" | "menu" | "dir" => self.list_element(e, name, &f, out),
                "li" => self.list_item(e, parent, &f, out),
                // The number Quill's export writes for a browser that
                // cannot show it; a list item Quill reads shows its own.
                "span"
                    if e.attr("class")
                        .is_some_and(|c| c.split_whitespace().any(|c| c == "quill-label"))
                        && (self.item.is_some()
                            || self.cur.as_ref().is_some_and(|p| p.pap.list.is_some())) => {}
                _ => self.children(e, &f, out),
            }
        }
        self.path.pop();
    }

    /// A `ul`, `ol`, `menu` or `dir` list: its level's format and the
    /// list's items.
    fn list_element(&mut self, e: &'a Element, name: &str, f: &Frame, out: &mut Vec<Paragraph>) {
        self.flush(out);
        let ordered = name == "ol";
        let depth = self.lists.len();
        // The list's own CSS, then its type, then the default.
        let kind = f
            .list_type
            .filter(|k| ordered == matches!(k, '1' | 'a' | 'A' | 'i' | 'I'))
            .or_else(|| {
                e.attr("type")
                    .and_then(|t| t.chars().next())
                    .filter(|_| ordered)
            })
            .unwrap_or(if ordered { '1' } else { bullet(depth + 1) });
        let start = list_value(e.attr("start"));
        let padding = e.attr("style").and_then(padding_left);
        self.list_level(depth, ordered, kind, start, padding, Some(e));
        self.lists.push(List {
            ordered,
            n: start.unwrap_or(1) - 1,
            kind,
            none: f.list_none,
        });
        self.children(e, f, out);
        self.flush(out);
        self.lists.pop();
        if self.lists.is_empty() {
            self.html_list = None;
        }
    }

    /// An `li` item, numbered through the document's numbering when the
    /// list is numbered, or with its bullet or number written as text.
    fn list_item(&mut self, e: &'a Element, parent: &Frame, f: &Frame, out: &mut Vec<Paragraph>) {
        let depth = self.lists.len().max(1);
        let mut f = f.clone();
        // Each list sits a level in from what holds it.
        f.pap.left = parent.pap.left + 360;
        f.pap.first = -360;
        // An item outside any list is a bullet of a list of its own.
        let stray = self.lists.is_empty();
        if stray {
            self.list_level(0, false, bullet(1), None, None, None);
        }
        // Quill's export marks an item whose number it writes as
        // text, since a browser cannot show it.
        let own = e
            .attr("class")
            .is_some_and(|c| c.split_whitespace().any(|c| c == "quill-numbered"));
        let numbered = own || (self.lists.last().is_none_or(|l| !l.none) && !f.list_none);
        let ordered = self.lists.last().is_some_and(|l| l.ordered);
        if let Some(h) = self.html_list.as_mut().filter(|_| numbered) {
            let level = (depth - 1).min(quill_core::numbering::LEVELS - 1);
            let numbering = &mut self.doc.styles.numbering;
            if let Some(value) = list_value(e.attr("value")).filter(|_| ordered)
                && numbering.lists.len() < quill_core::limits::MAX_LISTS
            {
                h.list = numbering
                    .restart(h.list, level as u8, value.max(0))
                    .unwrap_or(h.list);
            }
            let lvl = numbering
                .levels(h.list)
                .and_then(|l| l.get(level).cloned())
                .unwrap_or_else(|| quill_core::numbering::ListLevel::numbered(level));
            let r = quill_core::numbering::ListRef {
                list: h.list,
                level: level as u8,
            };
            self.flush(out);
            self.item = Some((r, lvl.left, lvl.hanging));
            // The item's later paragraphs line up with its text.
            f.pap.left = lvl.left;
            f.pap.first = 0;
            self.children(e, &f, out);
            // An empty item is still an item.
            if self.item.is_some() {
                self.para(&f);
                self.keep = true;
            }
            self.flush(out);
            if stray {
                self.html_list = None;
            }
            return;
        }
        if stray {
            self.html_list = None;
        }
        let label = match self.lists.last_mut() {
            Some(l) if !l.none && !f.list_none => {
                if l.ordered {
                    l.n = match list_value(e.attr("value")) {
                        Some(n) => n,
                        None => l.n + 1,
                    };
                    Some(format!("{}.", list_number(l.n, l.kind)))
                } else {
                    Some(bullet(depth).to_string())
                }
            }
            None => Some(bullet(1).to_string()),
            Some(_) => None,
        };
        if let Some(label) = label {
            self.start(out, &f, true);
            self.report.note(notes::NUMBERING);
            let p = self.para(&f);
            append(p, &format!("{label}\t"), f.chp);
        }
        // Text after a list inside this item lines up with it.
        f.pap.first = 0;
        self.children(e, &f, out);
        self.flush(out);
    }

    /// The style a paragraph from Quill's own export names, adding it (with
    /// the paragraph's format and its runs' class format) when the document
    /// has none by that name.
    fn named_style(&mut self, name: &str, e: &'a Element, f: &Frame) -> u16 {
        if let Some(id) = self.doc.styles.find(name) {
            return id;
        }
        if !self.file {
            return f.pap.style;
        }
        let run = Element {
            name: "span".into(),
            attrs: vec![("class".into(), "run".into())],
            children: Vec::new(),
            ..Default::default()
        };
        self.path.push(e);
        let chp = self.frame_for(&run, f).chp;
        self.path.pop();
        self.doc.styles.add(name, 0, f.pap.clone(), chp)
    }

    /// A picture the page carries itself (a data: URL); one it links to
    /// is never fetched.
    fn picture(&mut self, e: &Element, f: &Frame) {
        let src = e.attr("src").unwrap_or_default().trim();
        let Some(data) = src.strip_prefix("data:") else {
            if !src.is_empty() {
                self.report.note(notes::LINKED_PICTURES);
            }
            return;
        };
        let picture = data
            .split_once(";base64,")
            .and_then(|(_, b64)| crate::odt_read::base64_decode(b64))
            .and_then(crate::images::picture);
        let Some(mut pic) = picture else {
            self.report.note(notes::PICTURES);
            return;
        };
        let (w, h) = pic.size;
        let width = match f.width {
            Some(Size::Twips(t)) => Some(t),
            Some(Size::Percent(p)) => Some((self.doc.props.text_width() as f64 * p / 100.) as i32),
            None => None,
        };
        pic.size = match (width, f.height) {
            (Some(nw), Some(nh)) => (nw, nh),
            (Some(nw), None) if w > 0 => (nw, (h as i64 * nw as i64 / w as i64) as i32),
            (None, Some(nh)) if h > 0 => ((w as i64 * nh as i64 / h as i64) as i32, nh),
            _ => (w, h),
        };
        pic.size = (pic.size.0.clamp(20, 31_680), pic.size.1.clamp(20, 31_680));
        pic.decorative = e.attr("role") == Some("presentation");
        if !pic.decorative {
            pic.description = e.attr("alt").unwrap_or_default().trim().to_string();
        }
        pic.caption = e.attr("title").unwrap_or_default().trim().to_string();
        quill_core::limits::clip_picture_text(&mut pic.description);
        quill_core::limits::clip_picture_text(&mut pic.caption);
        let id = self.doc.add_object(Object::Picture(pic));
        let space = self.space.take();
        let p = self.para(f);
        if let Some(chp) = space {
            append(p, " ", chp);
        }
        append(
            p,
            &chars::OBJECT.to_string(),
            CharProps {
                object: id,
                ..f.chp
            },
        );
    }

    /// A table as Quill's: each cell's paragraphs, the last ending in a cell
    /// mark, then the row's end with its cells' widths.
    fn table(&mut self, e: &'a Element, f: &Frame, out: &mut Vec<Paragraph>) {
        self.flush(out);
        let (rows, captions) = table_children(e);
        for c in captions {
            self.element(c, f, out);
            self.flush(out);
        }
        if self.tables >= quill_core::limits::MAX_TABLE_LEVEL as u32 {
            // Past the depth Quill keeps, the inner table's text becomes
            // paragraphs of the cell it is in.
            self.report.note(notes::NESTED_TABLES);
            for row in rows {
                for cell in cells_of(row) {
                    let cf = self.frame_for(cell, f);
                    self.start(out, &cf, false);
                    self.children(cell, &cf, out);
                    self.flush(out);
                }
            }
            return;
        }
        let mut t = table_state(e, f, &self.doc, &rows);
        self.path.push(e);
        for row in rows {
            self.table_row(row, f, out, &mut t);
        }
        self.path.pop();
    }

    /// Read one table row's cells and push its RowEnd paragraph.
    fn table_row(
        &mut self,
        row: &'a Element,
        f: &Frame,
        out: &mut Vec<Paragraph>,
        t: &mut TableState,
    ) {
        self.path.push(row);
        let rf = self.frame_for(row, f);
        self.tables += 1;
        let level = self.tables as u8;
        let mut build = RowBuild {
            cells: Vec::new(),
            col: 0,
            row_chp: f.chp,
        };
        for cell in cells_of(row) {
            self.table_cell(cell, &rf, out, t, &mut build, level);
        }
        // Spans still coming down at the end of the row.
        while build.col < t.down.len() {
            let before = build.col;
            continue_down(
                &mut t.down,
                &mut build.col,
                out,
                &mut build.cells,
                &rf.pap,
                build.row_chp,
                level,
            );
            if build.col == before {
                build.col += 1;
            }
        }
        self.tables -= 1;
        self.path.pop();
        if build.cells.is_empty() {
            return;
        }
        let n = self.doc.styles.get(0);
        let mut end = Paragraph::new(n.pap.clone(), build.row_chp);
        end.pap.set_level(self.tables as u8 + 1);
        end.mark = Mark::RowEnd;
        end.row = Some(Box::new(RowProps {
            repeat_header: false,
            cells: build.cells,
            gap: TABLE_GAP,
            indent: 0,
            height: RowHeight::Auto,
            align: t.align,
            spacing: Default::default(),
            keep_whole: row.attr("style").is_some_and(keeps_whole),
            // On the first row only.
            alt: t.alt.take(),
            float: t.float,
            cell_spacing: t.spacing,
            outline: t.outline,
            word: 0,
            table_word: 0,
        }));
        out.push(end);
    }

    /// One cell of a row: its text, its trailing cell-end paragraph, and
    /// its CellProps added to the row; a rowspan is noted in `t.down`.
    fn table_cell(
        &mut self,
        cell: &'a Element,
        rf: &Frame,
        out: &mut Vec<Paragraph>,
        t: &mut TableState,
        build: &mut RowBuild,
        level: u8,
    ) {
        continue_down(
            &mut t.down,
            &mut build.col,
            out,
            &mut build.cells,
            &rf.pap,
            build.row_chp,
            level,
        );
        let at = build.col;
        build.col += span_of(cell);
        let rows_spanned = cell
            .attr("rowspan")
            .and_then(|s| s.trim().parse::<usize>().ok())
            .unwrap_or(1)
            .clamp(1, MAX_ROWS_SPANNED);
        let full = build.cells.len() >= MAX_COLUMNS;
        if full {
            // Past the most cells a row can have, the text joins
            // the row's last cell rather than being lost.
            self.report.note(notes::WIDE_ROWS);
            if let Some(last) = out.last_mut() {
                last.mark = Mark::Paragraph;
            }
        }
        let cf = self.frame_for(cell, rf);
        let start = out.len();
        self.start(out, &cf, false);
        self.path.push(cell);
        self.children(cell, &cf, out);
        self.path.pop();
        self.flush(out);
        // A cell ends in a paragraph of its own, even after a table
        // in it.
        if out.len() == start
            || out
                .last()
                .is_some_and(|p| p.pap.level() as u32 > self.tables)
        {
            let mut p = Paragraph::new(cf.pap.clone(), cf.chp);
            p.pap.set_level(self.tables as u8);
            out.push(p);
        }
        let last = out.last_mut().expect("pushed");
        last.mark = Mark::CellEnd;
        build.row_chp = last.mark_chp;
        if full {
            return;
        }
        // A width the page states can be as narrow as a column goes;
        // one worked out here keeps room to read the text.
        let (width, least) = match cf.width {
            Some(Size::Twips(tw)) => (tw, quill_core::props::MIN_CELL_TEXT),
            Some(Size::Percent(pc)) => ((t.width as f64 * pc / 100.) as i32, 144),
            None => (t.width * span_of(cell) as i32 / t.columns as i32, 144),
        };
        let width = width.clamp(least, 31_680);
        let edge = if t.ruled || cf.border {
            t.line
        } else {
            BorderLine::default()
        };
        build.cells.push(CellProps {
            pad: Default::default(),
            hide_mark: false,
            width,
            borders: Borders {
                top: edge,
                bottom: edge,
                left: edge,
                right: edge,
                ..Borders::default()
            },
            shading_color: cf.pap.shading_color,
            diagonal_down: Default::default(),
            diagonal_up: Default::default(),
            valign: Default::default(),
            vmerge: if rows_spanned > 1 {
                VMerge::Restart
            } else {
                VMerge::None
            },
            word: 0,
        });
        if rows_spanned > 1 {
            if t.down.len() < at + 1 {
                t.down.resize(at + 1, None);
            }
            let props = build.cells.last().cloned().unwrap_or_default();
            t.down[at] = Some((rows_spanned - 1, span_of(cell), props));
        }
    }
}

/// What every row of a table being read shares.
struct TableState {
    width: i32,
    columns: usize,
    ruled: bool,
    line: BorderLine,
    spacing: i32,
    outline: Borders,
    align: Align,
    float: Option<quill_core::props::TableFloat>,
    alt: Option<std::sync::Arc<quill_core::props::TableAlt>>,
    /// Cells with rowspan still covering columns below: by column, the
    /// rows left, the columns wide and their settings.
    down: Vec<Option<(usize, usize, CellProps)>>,
}

/// One row's cells while it is read.
struct RowBuild {
    cells: Vec<CellProps>,
    col: usize,
    row_chp: CharProps,
}

/// A table's row elements and its caption elements.
fn table_children(e: &Element) -> (Vec<&Element>, Vec<&Element>) {
    let mut rows: Vec<&Element> = Vec::new();
    let mut captions = Vec::new();
    for c in e.elements() {
        match c.name.as_str() {
            "tr" => rows.push(c),
            "thead" | "tbody" | "tfoot" => rows.extend(c.children_named("tr")),
            "caption" => captions.push(c),
            _ => {}
        }
    }
    (rows, captions)
}

/// The `td` and `th` elements of one table row.
fn cells_of(row: &Element) -> impl Iterator<Item = &Element> {
    row.elements().filter(|c| c.name == "td" || c.name == "th")
}

/// A table cell's colspan, held to the most columns a row can have.
fn span_of(c: &Element) -> usize {
    c.attr("colspan")
        .and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, MAX_COLUMNS)
}

/// The values shared by every row of a table, from the table element and
/// its rows.
fn table_state(e: &Element, f: &Frame, doc: &Document, rows: &[&Element]) -> TableState {
    let value = |name| e.attr(name).unwrap_or_default().to_string();
    let alt = quill_core::props::TableAlt::new(value("aria-label"), value("aria-description"));
    let float = e
        .attr("data-quill-float")
        .and_then(crate::table_float::read);
    let columns = rows
        .iter()
        .map(|r| cells_of(r).map(span_of).sum::<usize>())
        .max()
        .unwrap_or(0)
        .clamp(1, MAX_COLUMNS);
    let text_width = doc.props.text_width();
    let table_width = match f.width {
        Some(Size::Twips(t)) => t,
        Some(Size::Percent(p)) => (text_width as f64 * p / 100.) as i32,
        None => text_width,
    }
    .clamp(720, 31_680);
    let ruled = e.attr("border").is_some_and(|b| b.trim() != "0") || f.border;
    let align = match e.attr("align").map(str::to_ascii_lowercase).as_deref() {
        Some("center") => Align::Center,
        Some("right") => Align::Right,
        _ => Align::Left,
    };
    let line = BorderLine {
        style: BorderStyle::Single,
        space: 0,
        ..Default::default()
    };
    let (spacing, outline) = spaced(e, ruled, line);
    TableState {
        width: table_width,
        columns,
        ruled,
        line,
        spacing,
        outline,
        align,
        float,
        alt,
        down: Vec::new(),
    }
}

/// The most cells a row can have, as in the other readers.
const MAX_COLUMNS: usize = 255;
/// The most rows a cell with rowspan is read as covering.
const MAX_ROWS_SPANNED: usize = 10_000;

/// Under cells with rowspan from rows above, starting at column `col`:
/// empty cells continuing them, as Quill and Word keep a vertical merge.
fn continue_down(
    down: &mut [Option<(usize, usize, CellProps)>],
    col: &mut usize,
    out: &mut Vec<Paragraph>,
    cells: &mut Vec<CellProps>,
    pap: &ParaProps,
    chp: CharProps,
    level: u8,
) {
    while let Some(Some((left, cols, props))) = down.get(*col).cloned() {
        if cells.len() >= MAX_COLUMNS {
            return;
        }
        let mut p = Paragraph::new(pap.clone(), chp);
        p.pap.set_level(level);
        p.mark = Mark::CellEnd;
        out.push(p);
        cells.push(CellProps {
            vmerge: VMerge::Continue,
            ..props.clone()
        });
        down[*col] = (left > 1).then_some((left - 1, cols, props));
        *col += cols;
    }
}

fn block(tag: &str) -> bool {
    matches!(
        tag,
        "p" | "div"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "pre"
            | "blockquote"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "main"
            | "nav"
            | "aside"
            | "address"
            | "figure"
            | "figcaption"
            | "caption"
            | "dl"
            | "dt"
            | "dd"
            | "center"
            | "form"
            | "fieldset"
            | "legend"
            | "details"
            | "summary"
            | "body"
    )
}

/// Read HTML into a document: the whole of it, or `limits` exceeded.
fn build(html: &str, limits: &Limits, file: bool) -> Result<(Document, ImportReport), String> {
    let normalized = html.replace("\r\n", "\n").replace('\r', "\n");
    let root = parse(&normalized, limits)?;
    let mut r = Reader {
        doc: Document::for_import(),
        report: ImportReport::default(),
        rules: Vec::new(),
        css_work: CssWork {
            left: limits.css_work,
            exhausted: false,
        },
        path: Vec::new(),
        cur: None,
        keep: false,
        space: None,
        lists: Vec::new(),
        html_list: None,
        item: None,
        tables: 0,
        file,
    };
    let mut sheets = Vec::new();
    find_all(&root, "style", &mut sheets);
    let mut bytes_left = MAX_DECLARATION_BYTES;
    let mut sheet_bytes_left = MAX_SHEET_BYTES;
    for sheet in sheets {
        let Some(Node::Text(text)) = sheet.children.first() else {
            continue;
        };
        let Some(left) = sheet_bytes_left.checked_sub(text.len()) else {
            r.report.note(notes::STYLE_LIMIT);
            break;
        };
        sheet_bytes_left = left;
        let sheet = style_sheet(text, &mut r.rules, &mut bytes_left);
        if sheet.imports {
            r.report.note(notes::STYLE_SHEETS);
        }
        if sheet.limited {
            r.report.note(notes::STYLE_LIMIT);
        }
    }
    let mut links = Vec::new();
    find_all(&root, "link", &mut links);
    if links.iter().any(|l| {
        l.attr("rel")
            .is_some_and(|r| r.to_ascii_lowercase().contains("stylesheet"))
    }) {
        r.report.note(notes::STYLE_SHEETS);
    }
    if file {
        let mut titles = Vec::new();
        find_all(&root, "title", &mut titles);
        if let Some(t) = titles.first() {
            r.doc.summary.title = t.text().split_whitespace().collect::<Vec<_>>().join(" ");
        }
    }
    let mut metadata = Vec::new();
    find_all(&root, "meta", &mut metadata);
    let mut taken = quill_core::character_styles::CharacterNames::of(&r.doc.styles);
    for e in metadata {
        if e.attr("name") != Some("quill-character-style") {
            continue;
        }
        if let (Some(name), Some(font), Some(encoded)) = (
            e.attr("content"),
            e.attr("data-font"),
            e.attr("data-format"),
        ) {
            if name.trim().is_empty()
                || name.chars().count() > 255
                || font.len() > 1024
                || r.doc.styles.characters.len() >= u16::MAX as usize
                || taken.contains(name)
            {
                r.report.note(notes::CHARACTER_STYLES);
                continue;
            }
            if let Some(mut format) = crate::character_styles::decode(encoded, 0) {
                if format.mask & CharacterFormat::FONT != 0 {
                    if r.doc.fonts.len() >= u16::MAX as usize {
                        r.report.note(notes::CHARACTER_STYLES);
                        continue;
                    }
                    format.props.font = r.doc.font_id(font);
                }
                if taken.add(&mut r.doc.styles, name, format).is_none() {
                    r.report.note(notes::CHARACTER_STYLES);
                }
            } else {
                r.report.note(notes::CHARACTER_STYLES);
            }
        }
    }
    let normal = r.doc.styles.get(0).clone();
    let base = Frame {
        chp: normal.chp,
        pap: normal.pap.clone(),
        pre: false,
        skip: false,
        border: false,
        width: None,
        height: None,
        list_none: false,
        list_type: None,
        own_left: false,
        parent_color: normal.chp.color,
    };
    let mut paras = Vec::new();
    r.children(&root, &base, &mut paras);
    if r.css_work.exhausted {
        r.report.note(notes::STYLE_LIMIT);
    }
    r.flush(&mut paras);
    if paras.is_empty() {
        paras.push(Paragraph::new(normal.pap.clone(), normal.chp));
    }
    // A table cannot be the very last thing.
    if paras.last().is_some_and(|p| p.pap.in_table) {
        paras.push(Paragraph::new(normal.pap, normal.chp));
    }
    r.doc.main.paras = paras;
    r.doc.styles.ensure_normal_character();
    r.doc.move_picture_links();
    r.doc.forget_history();
    Ok((r.doc, r.report))
}

/// Import clipboard HTML: text, formatting, lists and tables. Scripts are
/// never run and nothing it links to is fetched.
pub fn read_clipboard(html: &str) -> Result<Document, String> {
    if html.len() > CLIPBOARD.bytes {
        return Err("HTML clipboard content is too large.".into());
    }
    build(html, &CLIPBOARD, false).map(|(doc, _)| doc)
}

/// Open an HTML file, with what could not be kept. The character set is
/// the file's byte-order mark, its `<meta charset>`, or UTF-8 when the
/// bytes are valid UTF-8 and Windows Latin otherwise.
pub fn read_file(bytes: &[u8]) -> Result<(Document, ImportReport), String> {
    if bytes.len() > FILE.bytes {
        return Err("The HTML file is too large.".into());
    }
    let mut report = ImportReport::default();
    let text = decode(bytes, &mut report);
    let (doc, mut more) = build(&text, &FILE, true)?;
    for note in report.notes() {
        more.note(note);
    }
    Ok((doc, more))
}

/// Whether bytes look like an HTML page rather than plain text.
pub fn is_html(bytes: &[u8]) -> bool {
    let head: String = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)])
        .trim_start_matches('\u{FEFF}')
        .trim_start()
        .chars()
        .take(512)
        .collect::<String>()
        .to_ascii_lowercase();
    head.starts_with("<!doctype html")
        || head.starts_with("<html")
        || ((head.starts_with("<?xml") || head.starts_with("<!--")) && head.contains("<html"))
}

fn decode(bytes: &[u8], report: &mut ImportReport) -> String {
    if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        return String::from_utf8_lossy(rest).into_owned();
    }
    for (bom, little) in [(b"\xFF\xFE", true), (b"\xFE\xFF", false)] {
        if let Some(rest) = bytes.strip_prefix(bom) {
            let units: Vec<u16> = rest
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&c| {
                    if little {
                        u16::from_le_bytes(c)
                    } else {
                        u16::from_be_bytes(c)
                    }
                })
                .collect();
            return String::from_utf16_lossy(&units);
        }
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]).to_ascii_lowercase();
    let charset = head.find("charset").map(|at| {
        head[at + 7..]
            .trim_start_matches([' ', '=', '"', '\''])
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            .collect::<String>()
    });
    let latin = |table: &dyn Fn(u8) -> char| bytes.iter().map(|&b| table(b)).collect::<String>();
    let cp1252 = |b: u8| match b {
        0x80..=0x9F => crate::rtf::read::CP1252[(b - 0x80) as usize],
        _ => b as char,
    };
    match charset.as_deref() {
        Some("windows-1252" | "iso-8859-1" | "latin1" | "iso-8859-15" | "us-ascii" | "ascii") => {
            latin(&cp1252)
        }
        Some("macintosh" | "x-mac-roman" | "mac") => latin(&|b: u8| match b {
            0x80.. => crate::rtf::read::MAC_ROMAN[(b - 0x80) as usize],
            _ => b as char,
        }),
        Some(c) if !c.is_empty() && !matches!(c, "utf-8" | "utf8") => {
            report.note(notes::ENCODING);
            String::from_utf8_lossy(bytes).into_owned()
        }
        _ => match std::str::from_utf8(bytes) {
            Ok(s) => s.to_string(),
            Err(_) => latin(&cp1252),
        },
    }
}

/// Whether a row's style asks for it not to be broken across pages.
/// Word's cell spacing on table `e`, which it names for itself, and the
/// outline round the cells it sets apart: `line` when the table is ruled.
/// A browser's spacing between cells is left out, as before.
fn spaced(e: &Element, ruled: bool, line: BorderLine) -> (i32, Borders) {
    let spacing = e.attr("style").map_or(0, cell_spacing);
    let outline = if spacing > 0 && ruled {
        Borders {
            top: line,
            bottom: line,
            left: line,
            right: line,
            ..Borders::default()
        }
    } else {
        Borders::default()
    };
    (spacing, outline)
}

/// A table's `mso-cellspacing`, in twips.
fn cell_spacing(style: &str) -> i32 {
    style
        .split(';')
        .filter_map(|part| part.split_once(':'))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("mso-cellspacing"))
        .and_then(|(_, value)| length(value, 24))
        .map_or(0, |pt| {
            ((pt * 20.0).round() as i32).clamp(0, quill_core::props::MAX_CELL_SPACING)
        })
}

fn keeps_whole(style: &str) -> bool {
    style.split(';').any(|part| {
        part.split_once(':').is_some_and(|(name, value)| {
            matches!(name.trim(), "break-inside" | "page-break-inside") && value.trim() == "avoid"
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_text_closing_tags_are_found_without_lowercasing_the_remainder() {
        assert_eq!(
            find_ascii_case_insensitive("some text</TiTlE>x", "</title"),
            Some(9)
        );
        let page = "<title>First</TITLE><title>Second</title>";
        let (doc, _) = read_file(page.as_bytes()).unwrap();
        assert_eq!(doc.summary.title, "First");
    }

    #[test]
    fn a_stray_quote_in_an_unquoted_value_does_not_swallow_the_page() {
        for body in [
            "<body dir=&ltr\"><p>Hello world</p>",
            "<body dir=ltr\"><p>Hello world</p>",
            "<p class=a\"b>Hello world</p>",
            "<p \"x>Hello world</p>",
        ] {
            let (doc, _) = read_file(format!("<html>{body}</html>").as_bytes()).unwrap();
            let text: String = doc.main.paras.iter().map(|p| p.text.as_str()).collect();
            assert_eq!(text.trim(), "Hello world", "{body}");
        }
        // Quoted values still hold a > and the other quote character.
        let (doc, _) =
            read_file(br#"<p title="a > b" class='say "hi"'>Kept</p><p>Next</p>"#).unwrap();
        assert_eq!(doc.main.paras.len(), 2);
    }

    #[test]
    fn tag_end_follows_the_quoting_rules() {
        assert_eq!(tag_end("a href=\"x>y\">t"), Some(12));
        assert_eq!(tag_end("a href='x>y'>t"), Some(12));
        assert_eq!(tag_end("a b=c\">t"), Some(6));
        assert_eq!(tag_end("a b = \"c d\" e>"), Some(13));
        assert_eq!(tag_end("a b=>t"), Some(4));
        assert_eq!(tag_end("a href=\"unfinished>t"), None);
    }

    #[test]
    fn a_selector_list_cannot_pass_the_rule_cap() {
        let mut rules = Vec::new();
        let mut bytes = MAX_DECLARATION_BYTES;
        let list: Vec<String> = (0..MAX_RULES).map(|i| format!(".c{i}")).collect();
        style_sheet(
            &format!("{}, p {{ color: red }}", list.join(",")),
            &mut rules,
            &mut bytes,
        );
        assert_eq!(rules.len(), MAX_RULES);
        // The 10,001st selector (p) was never added, so p stays black.
        let (doc, _) = read_file(
            format!(
                "<style>{}, p {{ color: #ff0000 }}</style><p>x</p>",
                list.join(",")
            )
            .as_bytes(),
        )
        .unwrap();
        assert_eq!(doc.main.paras[0].runs[0].chp.color, quill_core::Rgb::BLACK);
    }

    #[test]
    fn selectors_share_one_declaration_block() {
        let big = "x".repeat(1 << 20);
        let selectors: Vec<String> = (0..5000).map(|i| format!(".c{i}")).collect();
        let sheet = format!("{} {{ --pad: {big} }}", selectors.join(","));
        let mut rules = Vec::new();
        let mut bytes = MAX_DECLARATION_BYTES;
        style_sheet(&sheet, &mut rules, &mut bytes);
        assert_eq!(rules.len(), 5000);
        assert!(std::sync::Arc::ptr_eq(
            &rules[0].declarations,
            &rules[4999].declarations
        ));
        // Charged once, not 5000 times.
        assert!(MAX_DECLARATION_BYTES - bytes < 2 << 20);
    }

    #[test]
    fn many_blocks_stop_at_the_total_budget() {
        let block = format!(".a {{ --pad: {} }}\n", "y".repeat(100_000));
        let sheet = block.repeat(100);
        let mut rules = Vec::new();
        let mut bytes = MAX_DECLARATION_BYTES;
        style_sheet(&sheet, &mut rules, &mut bytes);
        assert!(rules.len() < 100 && !rules.is_empty());
        assert!(bytes < 100_000);
        // And many separate style elements share the same pool.
        let page = format!("<style>{}</style>", ".a { color: red }\n".repeat(MAX_RULES)).repeat(3);
        let (doc, _) = read_file(page.as_bytes()).unwrap();
        assert!(doc.main.paras.len() <= 1);
    }

    #[test]
    fn embedded_styles_preserve_cascade_and_skip_at_rules() {
        let page = br#"<style>
            @charset "UTF-8";
            @IMPORT "external.css";
            @media print { div { color: #dddddd } }
            p.note { color: #aa0000; font-weight: bold }
            div > p.note { color: #00aa00 }
            div > p.note { color: #0000aa }
            section p.note { font-style: italic }
            p { font-family: 'Sample; Serif', serif }
        </style>
        <section><div>
            <p class="note">First</p>
            <p class="note" style="COLOR: #112233 !important">Second</p>
        </div></section>"#;
        let (doc, report) = read_file(page).unwrap();
        let (first, second) = (&doc.main.paras[0], &doc.main.paras[1]);
        assert_eq!(first.text, "First");
        assert_eq!(second.text, "Second");
        let first = first.chp_of_char(0);
        let second = second.chp_of_char(0);
        assert_eq!(first.color, Rgb(0x0000aa));
        assert!(first.bold && first.italic);
        assert_eq!(second.color, Rgb(0x112233));
        assert_eq!(doc.font_name(first.font), "Sample; Serif");
        assert!(report.notes().contains(&notes::STYLE_SHEETS));
        assert!(!report.notes().contains(&notes::STYLE_LIMIT));
    }

    #[test]
    fn declaration_work_is_bounded_across_elements() {
        let limits = Limits {
            css_work: 140,
            ..FILE
        };
        let page = format!(
            "<style>.note {{ color: #112233; --label: {} }}</style>\
             <p class='note'>First</p><p class='note'>Second</p>",
            "x".repeat(100)
        );
        let (doc, report) = build(&page, &limits, true).unwrap();
        let (first, second) = (&doc.main.paras[0], &doc.main.paras[1]);
        assert_eq!(first.text, "First");
        assert_eq!(second.text, "Second");
        assert_eq!(first.chp_of_char(0).color, Rgb(0x112233));
        assert_eq!(second.chp_of_char(0).color, Rgb::BLACK);
        assert!(report.notes().contains(&notes::STYLE_LIMIT));
    }

    #[test]
    fn descendant_matching_and_inline_css_spend_from_the_page_budget() {
        let limits = Limits {
            css_work: 64,
            ..CLIPBOARD
        };
        let page = format!(
            "<style>.outer p {{ color: #112233 }}</style>\
             <div class='{}'><p>First</p></div>\
             <p style='color: #112233'>Second</p>",
            "label ".repeat(20)
        );
        let (doc, report) = build(&page, &limits, false).unwrap();
        assert_eq!(doc.main.paras[0].text, "First");
        assert_eq!(doc.main.paras[1].text, "Second");
        for para in &doc.main.paras {
            assert_eq!(para.chp_of_char(0).color, Rgb::BLACK);
        }
        assert!(report.notes().contains(&notes::STYLE_LIMIT));

        let inline = format!("<p style='--label: {}'>Text</p>", "x".repeat(80));
        let (_, report) = build(&inline, &limits, false).unwrap();
        assert!(report.notes().contains(&notes::STYLE_LIMIT));
    }

    #[test]
    fn extreme_numbers_in_html_read_without_panicking() {
        let nested = format!("{}x{}", "<big>".repeat(64), "</big>".repeat(64));
        let pages = [
            "<ol start=\"-2147483648\"><li>x</li></ol>".to_string(),
            "<ol start=\"2147483647\"><li>x</li><li>y</li></ol>".to_string(),
            "<ol start=\"1\"><li value=\"-2147483648\">x</li><li>y</li></ol>".to_string(),
            "<ol start=\"99999999999999999999\"><li value=\"2147483647\">x</li><li>y</li></ol>"
                .to_string(),
            format!("<p>{nested}</p>"),
        ];
        for page in &pages {
            assert!(read_clipboard(page).is_ok(), "{page}");
            assert!(read_file(page.as_bytes()).is_ok(), "{page}");
        }
    }

    #[test]
    fn loose_markup_closes_the_way_browsers_close_it() {
        let root = parse(
            "<p>one<p>two<ul><li>a<li>b</ul><table><tr><td>x<td>y</table>",
            &FILE,
        )
        .unwrap();
        let names = |e: &Element| e.elements().map(|c| c.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&root), ["p", "p", "ul", "table"]);
        let ul = root.child("ul").unwrap();
        assert_eq!(names(ul), ["li", "li"]);
        let tr = root.child("table").unwrap().child("tr").unwrap();
        assert_eq!(names(tr), ["td", "td"]);
    }

    #[test]
    fn a_space_keeps_the_formatting_it_had_where_it_appeared() {
        let page = r#"<p>Go to <a href="https://example.invalid/">the site</a> or <b>this</b> now <a href="https://example.invalid/"> x</a></p>"#;
        let (doc, _) = read_file(page.as_bytes()).unwrap();
        let p = &doc.main.paras[0];
        assert_eq!(p.text, "Go to the site or this now x");
        let at = |i: usize| p.chp_of_char(i);
        // The spaces on either side of the link are outside it.
        assert_eq!(at(5).link, 0);
        assert_eq!(at(5).underline, Underline::None);
        assert_ne!(at(6).link, 0);
        assert_eq!(at(14).link, 0);
        // The space before the bold word is not bold.
        assert!(!at(17).bold);
        assert!(at(18).bold);
        // Two spaces in a row, one outside the link and one inside, read as
        // the first one, as a browser shows them.
        assert_eq!(at(26).link, 0);
        assert_ne!(at(27).link, 0);
    }

    #[test]
    fn a_link_too_long_to_keep_reads_as_plain_text() {
        let url = format!(
            "https://example.invalid/{}",
            "a".repeat(quill_core::link::MAX_URL_BYTES)
        );
        let page = format!(r#"<p><a href="{url}">too long</a></p>"#);
        let (doc, _) = read_file(page.as_bytes()).unwrap();
        let c = doc.main.paras[0].chp_of_char(0);
        assert_eq!(c.link, 0);
        assert_eq!(c.underline, Underline::None);
        assert_ne!(c.color, quill_core::link::BROWSER_BLUE);
    }

    #[test]
    fn a_page_reads_with_headings_lists_tables_and_its_title() {
        let (doc, report) = read_file(
            br#"<!doctype html><html><head><title>My  Page</title><style>.note{color:#ff0000} p > .big{font-size:24pt}</style><link rel="stylesheet" href="site.css"></head>
            <body><h1>Heading</h1><p class="note">Red <span class="big">big</span></p>
            <ol start="3"><li>three</li><li>four<ul><li>dot</li></ul></li></ol>
            <table border="1"><tr><th>A</th><td>B</td></tr><tr><td colspan="2">wide</td></tr></table>
            <p><img src="https://example.invalid/x.png"> <a href="https://example.invalid/">link</a></p></body></html>"#,
        )
        .unwrap();
        assert_eq!(doc.summary.title, "My Page");
        // The lists are lists; their numbers as Quill shows them.
        assert!(doc.main.paras[2].pap.list.is_some());
        let shown = doc.with_list_numbers_as_text();
        let texts: Vec<&str> = shown.main.paras.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(
            texts,
            [
                "Heading",
                "Red big",
                "3.\tthree",
                "4.\tfour",
                "\u{25E6}\tdot",
                "A",
                "B",
                "",
                "wide",
                "",
                "link"
            ]
        );
        let p = &doc.main.paras;
        assert_eq!(doc.styles.get(p[0].pap.style).name, "heading 1");
        assert_eq!(p[1].chp_of_char(0).color, Rgb(0xff0000));
        assert_eq!(p[1].chp_of_char(4).size, 48);
        assert_eq!((p[2].pap.left, p[2].pap.first), (720, -360));
        assert_eq!(p[4].pap.left, 1440);
        assert_eq!(p[5].mark, Mark::CellEnd);
        assert!(p[5].chp_of_char(0).bold);
        let row = p[7].row.as_ref().unwrap();
        assert_eq!(row.cells.len(), 2);
        assert!(!row.cells[0].borders.top.is_none());
        assert_eq!(p[9].row.as_ref().unwrap().cells.len(), 1);
        let link = p[10].chp_of_char(0);
        assert_eq!(quill_core::link::url(link.link), "https://example.invalid/");
        assert_eq!(link.color, quill_core::link::BROWSER_BLUE);
        assert_eq!(link.underline, Underline::Single);
        assert_eq!(
            report.notes(),
            [notes::STYLE_SHEETS, notes::LINKED_PICTURES]
        );
    }

    #[test]
    fn character_sets() {
        let (doc, _) =
            read_file(b"<html><meta charset=\"windows-1252\"><p>caf\xE9 \x93q\x94</p></html>")
                .unwrap();
        assert_eq!(doc.main.paras[0].text, "caf\u{E9} \u{201C}q\u{201D}");
        let (doc, _) = read_file(b"<html><p>caf\xE9</p></html>").unwrap();
        assert_eq!(doc.main.paras[0].text, "caf\u{E9}");
        let (doc, _) = read_file("<html><p>café</p></html>".as_bytes()).unwrap();
        assert_eq!(doc.main.paras[0].text, "café");
        assert!(is_html(b"\xEF\xBB\xBF  <!DOCTYPE html><p>x"));
        assert!(!is_html(b"plain <html> text"));
    }

    #[test]
    fn quill_s_own_export_opens_with_its_styles() {
        let mut doc = Document::new();
        let id = doc.styles.add(
            "Quote",
            0,
            ParaProps {
                left: 720,
                ..ParaProps::default()
            },
            CharProps {
                italic: true,
                ..CharProps::default()
            },
        );
        doc.main.paras[0].insert(
            0,
            "Quoted\ttext",
            CharProps {
                italic: true,
                ..CharProps::default()
            },
        );
        doc.main.paras[0].pap = doc.styles.get(id).pap.clone();
        let html = crate::html::write(&doc);
        let (back, _) = read_file(&html).unwrap();
        let p = &back.main.paras[0];
        assert_eq!(p.text, "Quoted\ttext");
        let style = back.styles.get(p.pap.style);
        assert_eq!(style.name, "Quote");
        assert_eq!(p.pap.left, 720);
        assert!(p.chp_of_char(0).italic);
    }
}
