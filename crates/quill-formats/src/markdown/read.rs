//! Markdown import: CommonMark's headings, paragraphs, emphasis, code,
//! quotes, lists and links, plus GitHub's tables and strikethrough. Raw
//! HTML is kept as text, apart from the few inline tags Quill's own export
//! writes (<u>, <sup>, <sub> and <br>).
//!
//! Quill has no list objects, so a list item is a paragraph that starts with
//! its bullet or number and a tab, with a hanging indent, the same as
//! Insert > Bullet makes. A quote is a paragraph with a rule down its left
//! edge, and a code block is a run of shaded fixed-width paragraphs.

use super::write::list_label;
use crate::report::{self as notes, ImportReport};
use quill_core::limits::MAX_PICTURE_DATA_BYTES;
use quill_core::para::{Mark, Paragraph, chars};
use quill_core::props::{
    Align, BorderLine, BorderStyle, Borders, CellProps, CharProps, ParaProps, RowHeight, RowProps,
    TABLE_GAP, Underline,
};
use quill_core::{Document, Object};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Quotes and lists nested deeper than this are read as plain text.
const MAX_DEPTH: usize = 24;
/// The most cells a row can have, as in the other readers.
const MAX_COLUMNS: usize = 255;
/// The largest picture file read from beside the Markdown file.
const MAX_PICTURE: u64 = 64 << 20;
/// The most outside pictures listed in the report (all are still counted
/// as skipped).
const MAX_OUTSIDE_LISTED: usize = 1000;

/// Twips a list level and a quote level indent by.
pub(super) const LIST_INDENT: i32 = 360;
pub(super) const QUOTE_INDENT: i32 = 720;
/// Twips between a quote's rule and its text, per level of quoting. The
/// writer reads the depth back from this.
pub(super) const QUOTE_GAP: i32 = 80;
/// The background that marks a paragraph as code (10% black over white).
pub(super) const CODE_FILL: quill_core::props::Rgb = quill_core::props::Rgb(0xE6E6E6);

enum Block {
    Para(String),
    Heading(u8, String),
    Code(Vec<String>),
    Quote(Vec<Block>),
    List {
        ordered: bool,
        start: i32,
        /// What follows a number: '.' or ')'.
        delim: char,
        items: Vec<Vec<Block>>,
    },
    Rule,
    Table {
        align: Vec<Align>,
        head: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    Html(Vec<String>),
}

/// Columns of leading white space (a tab goes to the next multiple of 4)
/// and the byte offset where the text starts.
fn indent_of(line: &str) -> (usize, usize) {
    let mut col = 0;
    for (i, c) in line.char_indices() {
        match c {
            ' ' => col += 1,
            '\t' => col += 4 - col % 4,
            _ => return (col, i),
        }
    }
    (col, line.len())
}

fn is_blank(line: &str) -> bool {
    line.trim().is_empty()
}

/// `line` without its first `n` columns of indentation.
fn strip_indent(line: &str, n: usize) -> String {
    let mut col = 0;
    for (i, c) in line.char_indices() {
        if col >= n {
            return line[i..].to_string();
        }
        match c {
            ' ' => col += 1,
            '\t' => {
                let width = 4 - col % 4;
                if col + width > n {
                    return " ".repeat(col + width - n) + &line[i + 1..];
                }
                col += width;
            }
            _ => return line[i..].to_string(),
        }
    }
    String::new()
}

/// A code fence's character, length and indentation.
fn fence_open(line: &str) -> Option<(char, usize, usize)> {
    let (indent, at) = indent_of(line);
    if indent > 3 {
        return None;
    }
    let rest = &line[at..];
    let c = rest.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let n = rest.chars().take_while(|&x| x == c).count();
    if n < 3 || (c == '`' && rest[n..].contains('`')) {
        return None;
    }
    Some((c, n, indent))
}

fn fence_closes(line: &str, c: char, len: usize) -> bool {
    let (indent, at) = indent_of(line);
    let rest = line[at..].trim_end();
    indent <= 3 && rest.len() >= len && rest.chars().all(|x| x == c)
}

fn atx(line: &str) -> Option<(u8, String)> {
    let (indent, at) = indent_of(line);
    if indent > 3 {
        return None;
    }
    let rest = &line[at..];
    let n = rest.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&n) {
        return None;
    }
    let after = &rest[n..];
    if !after.is_empty() && !after.starts_with([' ', '\t']) {
        return None;
    }
    let mut text = after.trim();
    let stripped = text.trim_end_matches('#');
    if stripped.len() < text.len() && (stripped.is_empty() || stripped.ends_with([' ', '\t'])) {
        text = stripped.trim_end();
    }
    Some((n as u8, text.to_string()))
}

fn is_rule(line: &str) -> bool {
    let (indent, at) = indent_of(line);
    let text = line[at..].trim_end();
    let Some(c) = text.chars().next().filter(|c| matches!(c, '-' | '*' | '_')) else {
        return false;
    };
    indent <= 3
        && text.chars().all(|x| x == c || x == ' ' || x == '\t')
        && text.chars().filter(|&x| x == c).count() >= 3
}

/// 1 or 2 for a line of = or - under a paragraph (a setext heading).
fn setext(line: &str) -> Option<u8> {
    let (indent, at) = indent_of(line);
    let text = line[at..].trim_end();
    let c = text.chars().next()?;
    (indent <= 3 && matches!(c, '=' | '-') && text.chars().all(|x| x == c)).then_some(if c == '=' {
        1
    } else {
        2
    })
}

fn quote_strip(line: &str) -> Option<String> {
    let (indent, at) = indent_of(line);
    if indent > 3 {
        return None;
    }
    let rest = line[at..].strip_prefix('>')?;
    Some(rest.strip_prefix([' ', '\t']).unwrap_or(rest).to_string())
}

struct Marker {
    ordered: bool,
    start: i32,
    /// The bullet character, or the `.` or `)` after a number.
    ch: char,
    /// Columns from the line start to where the item's text begins.
    content: usize,
    /// The item's first line, after its marker.
    first: String,
}

fn list_marker(line: &str) -> Option<Marker> {
    let (indent, at) = indent_of(line);
    if indent > 3 {
        return None;
    }
    let rest = &line[at..];
    let (ordered, start, ch, width) = match rest.chars().next()? {
        c @ ('-' | '+' | '*') => (false, 0, c, 1),
        _ => {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            if digits == 0 || digits > 9 {
                return None;
            }
            let delim = rest[digits..]
                .chars()
                .next()
                .filter(|c| matches!(c, '.' | ')'))?;
            (true, rest[..digits].parse().ok()?, delim, digits + 1)
        }
    };
    let after = &rest[width..];
    if !(after.is_empty() || after.starts_with([' ', '\t'])) {
        return None;
    }
    let (spaces, text_at) = indent_of(after);
    let blank = after.trim().is_empty();
    let gap = if blank || spaces >= 5 { 1 } else { spaces };
    let first = if blank {
        String::new()
    } else if spaces >= 5 {
        after[1..].to_string()
    } else {
        after[text_at..].to_string()
    };
    Some(Marker {
        ordered,
        start,
        ch,
        content: indent + width + gap,
        first,
    })
}

const BLOCK_TAGS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "body",
    "center",
    "dd",
    "details",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "html",
    "iframe",
    "li",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "tr",
    "ul",
    "script",
    "style",
];

fn html_start(line: &str) -> bool {
    let (indent, at) = indent_of(line);
    let rest = &line[at..];
    if indent > 3 || !rest.starts_with('<') {
        return false;
    }
    if rest.starts_with("<!") || rest.starts_with("<?") {
        return true;
    }
    let name: String = rest[1..]
        .strip_prefix('/')
        .unwrap_or(&rest[1..])
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    BLOCK_TAGS.contains(&name.as_str())
}

/// Whether `line` could not continue a paragraph.
fn interrupts(line: &str) -> bool {
    if atx(line).is_some()
        || fence_open(line).is_some()
        || is_rule(line)
        || quote_strip(line).is_some()
        || html_start(line)
    {
        return true;
    }
    // Only a list that starts with 1, and an item with text in it, can
    // break into a paragraph.
    list_marker(line).is_some_and(|m| !m.first.trim().is_empty() && (!m.ordered || m.start == 1))
}

/// The cells of a table row, with the `\|` escapes left for the inline
/// reader.
fn split_row(line: &str) -> Vec<String> {
    let text = line.trim();
    let ended = text.ends_with('|') && !text.ends_with("\\|");
    let text = text.strip_prefix('|').unwrap_or(text);
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut it = text.chars();
    while let Some(c) = it.next() {
        match c {
            '\\' => {
                cur.push(c);
                if let Some(n) = it.next() {
                    cur.push(n);
                }
            }
            '|' => {
                cells.push(cur.trim().to_string());
                cur.clear();
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() || !ended {
        cells.push(cur.trim().to_string());
    }
    cells
}

/// The columns' alignments if `line` is a table's row of dashes.
fn table_delimiter(line: &str) -> Option<Vec<Align>> {
    if !line.contains('|') || !line.contains('-') || indent_of(line).0 > 3 {
        return None;
    }
    split_row(line)
        .iter()
        .map(|cell| {
            let left = cell.starts_with(':');
            let right = cell.ends_with(':');
            let dashes = cell.trim_matches(':');
            (!dashes.is_empty() && dashes.bytes().all(|b| b == b'-')).then_some(
                match (left, right) {
                    (true, true) => Align::Center,
                    (false, true) => Align::Right,
                    _ => Align::Left,
                },
            )
        })
        .collect()
}

fn blocks(lines: &[String], depth: usize) -> Vec<Block> {
    let mut out = Vec::new();
    let n = lines.len();
    let mut i = 0;
    while i < n {
        let line = &lines[i];
        if is_blank(line) {
            i += 1;
            continue;
        }
        if depth > MAX_DEPTH {
            let text: Vec<&str> = lines[i..].iter().map(|l| l.trim()).collect();
            out.push(Block::Para(text.join("\n")));
            break;
        }
        let (block, next) = block_at(lines, i, depth);
        out.push(block);
        i = next;
    }
    out
}

/// The block that starts at `lines[i]`, and the first line after it.
fn block_at(lines: &[String], i: usize, depth: usize) -> (Block, usize) {
    let line = &lines[i];
    if indent_of(line).0 >= 4 {
        return indented_code(lines, i);
    }
    if let Some((c, len, indent)) = fence_open(line) {
        return fenced_code(lines, i, (c, len, indent));
    }
    if let Some((level, text)) = atx(line) {
        return (Block::Heading(level, text), i + 1);
    }
    if is_rule(line) {
        return (Block::Rule, i + 1);
    }
    if quote_strip(line).is_some() {
        return quoted_block(lines, i, depth);
    }
    if let Some(marker) = list_marker(line) {
        return list_block(lines, i, depth, marker);
    }
    if html_start(line) {
        return html_block(lines, i);
    }
    if i + 1 < lines.len()
        && line.contains('|')
        && let Some(align) = table_delimiter(&lines[i + 1])
        && split_row(line).len() == align.len()
    {
        return table_block(lines, i, align);
    }
    paragraph_block(lines, i)
}

/// Indented code lines, with trailing blank lines left off.
fn indented_code(lines: &[String], i: usize) -> (Block, usize) {
    let n = lines.len();
    let mut code = Vec::new();
    let mut j = i;
    while j < n && (is_blank(&lines[j]) || indent_of(&lines[j]).0 >= 4) {
        code.push(strip_indent(&lines[j], 4));
        j += 1;
    }
    while code.last().is_some_and(|l| l.trim().is_empty()) {
        code.pop();
    }
    (Block::Code(code), j)
}

/// A fenced code block from its opening line `(char, count, indent)`.
fn fenced_code(lines: &[String], i: usize, open: (char, usize, usize)) -> (Block, usize) {
    let (c, len, indent) = open;
    let n = lines.len();
    let mut code = Vec::new();
    let mut j = i + 1;
    while j < n && !fence_closes(&lines[j], c, len) {
        code.push(strip_indent(&lines[j], indent));
        j += 1;
    }
    (Block::Code(code), (j + 1).min(n))
}

/// A block quote: its `>` lines, with lazy continuation lines, read again
/// one level deeper.
fn quoted_block(lines: &[String], i: usize, depth: usize) -> (Block, usize) {
    let n = lines.len();
    let mut inner: Vec<String> = Vec::new();
    let mut j = i;
    while j < n {
        if let Some(s) = quote_strip(&lines[j]) {
            inner.push(s);
        } else if !is_blank(&lines[j])
            && inner.last().is_some_and(|l| {
                !is_blank(l)
                    && indent_of(l).0 < 4
                    && atx(l).is_none()
                    && !is_rule(l)
                    && fence_open(l).is_none()
            })
            && !interrupts(&lines[j])
        {
            inner.push(lines[j].trim_start().to_string());
        } else {
            break;
        }
        j += 1;
    }
    (Block::Quote(blocks(&inner, depth + 1)), j)
}

/// A list from its first item's marker: each item is read again one level
/// deeper.
fn list_block(lines: &[String], i: usize, depth: usize, first: Marker) -> (Block, usize) {
    let n = lines.len();
    let (ordered, start, ch) = (first.ordered, first.start, first.ch);
    let mut items = Vec::new();
    let mut j = i;
    while let Some(mk) = list_marker(&lines[j]) {
        let mut item = vec![mk.first.clone()];
        j += 1;
        // Blank lines, which are in the item if more of it comes after
        // them. Spaces past the item's indent count in a block of code.
        let mut blanks = Vec::new();
        while j < n {
            let l = &lines[j];
            if is_blank(l) {
                blanks.push(strip_indent(l, mk.content));
                j += 1;
                continue;
            }
            if indent_of(l).0 >= mk.content {
                item.append(&mut blanks);
                item.push(strip_indent(l, mk.content));
            } else if blanks.is_empty()
                && item
                    .last()
                    .is_some_and(|p| !is_blank(p) && fence_open(p).is_none() && indent_of(p).0 < 4)
                && !interrupts(l)
                && list_marker(l).is_none()
            {
                item.push(l.trim_start().to_string());
            } else {
                break;
            }
            j += 1;
        }
        items.push(blocks(&item, depth + 1));
        let same = j < n
            && !is_rule(&lines[j])
            && list_marker(&lines[j]).is_some_and(|m| m.ordered == ordered && m.ch == ch);
        if !same {
            break;
        }
    }
    (
        Block::List {
            ordered,
            start,
            delim: ch,
            items,
        },
        j,
    )
}

/// An HTML block: the lines to a blank line, or a comment to its `-->`.
fn html_block(lines: &[String], i: usize) -> (Block, usize) {
    let n = lines.len();
    let comment = lines[i].trim_start().starts_with("<!--");
    let mut html = Vec::new();
    let mut j = i;
    while j < n && (comment || !is_blank(&lines[j])) {
        html.push(lines[j].trim().to_string());
        j += 1;
        if comment && html.last().is_some_and(|l| l.contains("-->")) {
            break;
        }
    }
    (Block::Html(html), j)
}

/// A GitHub-style table from its head line and the delimiter after it.
fn table_block(lines: &[String], i: usize, align: Vec<Align>) -> (Block, usize) {
    let n = lines.len();
    let mut head = split_row(&lines[i]);
    head.truncate(MAX_COLUMNS);
    let columns = head.len();
    let mut rows = Vec::new();
    let mut j = i + 2;
    while j < n && !is_blank(&lines[j]) && !interrupts(&lines[j]) {
        let mut row = split_row(&lines[j]);
        row.resize(columns, String::new());
        rows.push(row);
        j += 1;
    }
    let mut align = align;
    align.truncate(columns);
    (Block::Table { align, head, rows }, j)
}

/// A paragraph, or a setext heading when a line under it turns out to be
/// its underline.
fn paragraph_block(lines: &[String], i: usize) -> (Block, usize) {
    let n = lines.len();
    let mut text = vec![lines[i].trim_start()];
    let mut j = i + 1;
    let mut heading = None;
    while j < n && !is_blank(&lines[j]) {
        if let Some(level) = setext(&lines[j]) {
            heading = Some(level);
            j += 1;
            break;
        }
        if interrupts(&lines[j]) {
            break;
        }
        text.push(lines[j].trim_start());
        j += 1;
    }
    let text = text.join("\n");
    (
        match heading {
            Some(level) => Block::Heading(level, text.trim().to_string()),
            None => Block::Para(text),
        },
        j,
    )
}

/// A reference's label as links match it: lower case, one space between
/// words.
fn label_key(label: &str) -> String {
    label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// `[label]: destination "title"` on one line.
fn definition(line: &str) -> Option<(String, String)> {
    let (indent, at) = indent_of(line);
    let rest = line[at..].strip_prefix('[')?;
    if indent > 3 {
        return None;
    }
    let (label, after) = rest.split_once("]:")?;
    if label.is_empty() || label.starts_with('^') || label.contains(['[', ']']) {
        return None;
    }
    let after = after.trim();
    let dest = if let Some(angled) = after.strip_prefix('<') {
        angled.split_once('>')?.0
    } else {
        after.split_whitespace().next()?
    };
    Some((label_key(label), dest.to_string()))
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Flags {
    bold: bool,
    italic: bool,
    strike: bool,
    underline: bool,
    sup: bool,
    sub: bool,
    code: bool,
    link: u32,
}

struct Seg {
    text: String,
    f: Flags,
    object: u32,
}

impl Seg {
    fn plain(text: String) -> Seg {
        Seg {
            text,
            f: Flags::default(),
            object: 0,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tag {
    Bold,
    Italic,
    Strike,
    Underline,
    Sup,
    Sub,
}

enum Tok {
    Seg(Seg),
    Delim {
        ch: char,
        n: usize,
        open: bool,
        close: bool,
        /// The look the emphasis around it gives, which it keeps as text.
        f: Flags,
    },
    Tag {
        tag: Tag,
        open: bool,
        raw: String,
    },
}

pub(super) fn is_punct(c: char) -> bool {
    c.is_ascii_punctuation() || (!c.is_alphanumeric() && !c.is_whitespace() && !c.is_control())
}

/// Characters Markdown text cannot hold: control characters, and those
/// Quill uses for fields, notes and pictures. The writer leaves them out, so
/// the reader does too, or what is on either side would read differently the
/// next time.
fn not_text(c: char) -> bool {
    (c.is_control() && !c.is_whitespace())
        || matches!(
            c,
            chars::OBJECT
                | chars::FIELD_PAGE
                | chars::FIELD_PAGES
                | chars::FIELD_DATE
                | chars::FIELD_TIME
                | chars::FOOTNOTE
                | chars::ANNOTATION
        )
}

/// `text` with those characters left out and page breaks, which Markdown has
/// none of, as spaces. In a link's address they are written as %XX.
fn only_text(text: &str) -> String {
    let plain = |s: &str| s.replace(not_text, "").replace(chars::PAGE_BREAK, " ");
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for (at, _) in text.match_indices("](") {
        if at < from {
            continue;
        }
        if let Some((_, end)) = inline_destination(text, at + 2) {
            out.push_str(&plain(&text[from..at]));
            for c in text[at..end].chars() {
                if not_text(c) || c == chars::PAGE_BREAK {
                    percent_encode(c, &mut out);
                } else {
                    out.push(c);
                }
            }
            from = end;
        }
    }
    out.push_str(&plain(&text[from..]));
    out
}

/// Add `c` to `out` as the %XX of each of its bytes.
pub(super) fn percent_encode(c: char, out: &mut String) {
    for b in c.encode_utf8(&mut [0; 4]).bytes() {
        out.push_str(&format!("%{b:02X}"));
    }
}

fn entity(text: &str) -> Option<(char, usize)> {
    let body = text.strip_prefix('&')?;
    let end = body.find(';').filter(|&e| e <= 10)?;
    let name = &body[..end];
    let c = if let Some(num) = name.strip_prefix('#') {
        // Digits alone: Rust would take a "+" before them too.
        let (digits, radix) = match num.strip_prefix(['x', 'X']) {
            Some(hex) => (hex, 16),
            None => (num, 10),
        };
        if !digits.chars().all(|c| c.is_digit(radix)) {
            return None;
        }
        match char::from_u32(u32::from_str_radix(digits, radix).ok()?)? {
            '\n' | '\r' => ' ',
            '\t' => '\t',
            c if c.is_control() || not_text(c) => return None,
            c => c,
        }
    } else {
        match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            "nbsp" => chars::NONBREAKING_SPACE,
            "shy" => chars::OPTIONAL_HYPHEN,
            "copy" => '\u{A9}',
            "reg" => '\u{AE}',
            "trade" => '\u{2122}',
            "mdash" => '\u{2014}',
            "ndash" => '\u{2013}',
            "hellip" => '\u{2026}',
            "lsquo" => '\u{2018}',
            "rsquo" => '\u{2019}',
            "ldquo" => '\u{201C}',
            "rdquo" => '\u{201D}',
            _ => return None,
        }
    };
    Some((c, end + 2))
}

/// Everything in `label` after backslash escapes are taken out.
fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match (c, it.peek()) {
            ('\\', Some(n)) if n.is_ascii_punctuation() => {
                out.push(*n);
                it.next();
            }
            _ => out.push(c),
        }
    }
    out
}

/// The `]` that closes the `[` at `open`, skipping nested brackets, escapes
/// and code spans.
fn closing_bracket(s: &str, open: usize) -> Option<usize> {
    let b = s.as_bytes();
    let mut depth = 0;
    let mut i = open;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            b'`' => {
                let run = b[i..].iter().take_while(|&&c| c == b'`').count();
                if let Some(end) = code_end(s, i + run, run) {
                    i = end - 1;
                } else {
                    i += run - 1;
                }
            }
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Every `[` in `s` that has a closing `]`, by the same rules as
/// `closing_bracket`, found in one pass.
fn bracket_pairs(s: &str) -> HashMap<usize, usize> {
    let b = s.as_bytes();
    let mut pairs = HashMap::new();
    let mut open = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 1,
            b'`' => {
                let run = b[i..].iter().take_while(|&&c| c == b'`').count();
                if let Some(end) = code_end(s, i + run, run) {
                    i = end - 1;
                } else {
                    i += run - 1;
                }
            }
            b'[' => open.push(i),
            b']' => {
                if let Some(start) = open.pop() {
                    pairs.insert(start, i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    pairs
}

/// Finds closing brackets for one paragraph. Each `[` is searched from its
/// own place, as always, until the searches have covered many times the
/// paragraph's length. That only happens in text made to be slow (thousands
/// of nested or unclosed brackets), and from then on the answers come from
/// one table of the whole paragraph, so the time stays in proportion.
struct Brackets {
    left: usize,
    pairs: Option<HashMap<usize, usize>>,
}

impl Brackets {
    fn new(s: &str) -> Brackets {
        Brackets {
            left: s.len().saturating_mul(16).saturating_add(4096),
            pairs: None,
        }
    }

    fn closing(&mut self, s: &str, open: usize) -> Option<usize> {
        if self.left == 0 {
            return self
                .pairs
                .get_or_insert_with(|| bracket_pairs(s))
                .get(&open)
                .copied();
        }
        let close = closing_bracket(s, open);
        let searched = close.unwrap_or(s.len()).saturating_sub(open);
        self.left = self.left.saturating_sub(searched.max(1));
        close
    }
}

/// Most brackets nested in a link's address, and the longest reference
/// label, as CommonMark has them. Past these it is not a link.
const MAX_DESTINATION_PARENS: usize = 32;
const MAX_LABEL: usize = 999;

/// Where the backtick run of exactly `run` characters that closes a code
/// span starting at `from` ends.
fn code_end(s: &str, from: usize, run: usize) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = from;
    while i < b.len() {
        if b[i] == b'`' {
            let n = b[i..].iter().take_while(|&&c| c == b'`').count();
            if n == run {
                return Some(i + n);
            }
            i += n;
        } else {
            i += 1;
        }
    }
    None
}

/// A link's destination and the byte just past the `)` that ends it.
fn inline_destination(s: &str, at: usize) -> Option<(String, usize)> {
    let b = s.as_bytes();
    let skip = |mut i: usize| {
        while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n') {
            i += 1;
        }
        i
    };
    let mut i = skip(at);
    let dest;
    if b.get(i) == Some(&b'<') {
        // The address ends at the first `>`; another `<` or a line end
        // before it means this is not one.
        let end = b[i + 1..]
            .iter()
            .position(|c| matches!(c, b'>' | b'<' | b'\n'))
            .filter(|&n| b[i + 1 + n] == b'>')?
            + i
            + 1;
        dest = s[i + 1..end].to_string();
        i = end + 1;
    } else {
        let start = i;
        let mut depth = 0;
        while i < b.len() {
            match b[i] {
                b'\\' => i += 1,
                b'(' if depth == MAX_DESTINATION_PARENS => return None,
                b'(' => depth += 1,
                b')' if depth == 0 => break,
                b')' => depth -= 1,
                b' ' | b'\t' | b'\n' => break,
                _ => {}
            }
            i += 1;
        }
        dest = s.get(start..i.min(b.len()))?.to_string();
    }
    i = skip(i);
    if let Some(&q) = b.get(i).filter(|&&q| matches!(q, b'"' | b'\'' | b'(')) {
        let close = if q == b'(' { b')' } else { q };
        let mut k = i + 1;
        while k < b.len() && b[k] != close {
            // A title in brackets cannot hold another opening one.
            if q == b'(' && b[k] == b'(' {
                return None;
            }
            if b[k] == b'\\' {
                k += 1;
            }
            k += 1;
        }
        if k >= b.len() {
            return None;
        }
        i = skip(k + 1);
    }
    (b.get(i) == Some(&b')')).then(|| (unescape(&dest), i + 1))
}

/// Whether a picture's address is on the web or another server, not a file.
pub(super) fn is_remote(src: &str) -> bool {
    let src = src.trim();
    src.contains("://") && !src.starts_with("file://")
}

/// A picture's description as one line, with tabs and line breaks in it as
/// spaces, as the writer writes it.
pub(super) fn one_line(alt: &str) -> String {
    alt.replace(['\t', '\n', chars::LINE_BREAK, chars::PAGE_BREAK], " ")
        .trim_matches(' ')
        .to_string()
}

/// What a picture linked from the web shows in the text: `[image: alt]`.
pub(super) fn linked_picture_text(alt: &str) -> String {
    if alt.is_empty() {
        "[image]".into()
    } else {
        format!("[image: {alt}]")
    }
}

/// The description in text made by `linked_picture_text`.
pub(super) fn linked_picture_alt(text: &str) -> Option<&str> {
    if text == "[image]" {
        return Some("");
    }
    text.strip_prefix("[image: ")?.strip_suffix(']')
}

/// Whether `c`, which the writer may write as an entity, ends an address.
fn ends_address(c: char) -> bool {
    c.is_whitespace() || matches!(c, chars::OPTIONAL_HYPHEN | chars::NONBREAKING_HYPHEN)
}

/// How far to look for the end of a link that may follow an address.
const MAX_LINK_AFTER_ADDRESS: usize = 2000;

/// Whether a link's or picture's `[...](` or `[...][` starts `text`.
fn starts_link(text: &str) -> bool {
    let mut end = text.len().min(MAX_LINK_AFTER_ADDRESS);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let text = &text[..end];
    closing_bracket(text, 0).is_some_and(|close| text[close + 1..].starts_with(['(', '[']))
}

/// Whether a web address can start after `prev`, the character before it.
pub(super) fn can_come_before_address(prev: Option<char>) -> bool {
    prev.is_none_or(|p| !p.is_alphanumeric() && p != '/' && p != '.')
}

/// Whether `text` starts with what a web address starts with.
pub(super) fn starts_address(text: &str) -> bool {
    ["www.", "http://", "https://"].iter().any(|scheme| {
        text.get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    })
}

/// A web address that starts `text`, as GitHub finds them: `http://`,
/// `https://` or `www.`, up to a space, `<`, a backtick that starts a code
/// span, a link or a space written as an entity, without the punctuation or
/// closing bracket that ends the sentence. Returns how many bytes of `text`
/// it takes, what to show and where it points. A backslash before
/// punctuation is an escape, as the writer puts in front of "_" or "~".
pub(super) fn bare_address(text: &str) -> Option<(usize, String, String)> {
    let lower = |n: usize| text.get(..n).map(str::to_ascii_lowercase);
    let www = lower(4).is_some_and(|p| p == "www.");
    let https = lower(8).is_some_and(|p| p == "https://");
    let http = lower(7).is_some_and(|p| p == "http://");
    if !www && !http && !https {
        return None;
    }
    // A backtick that is not escaped starts a code span, which binds
    // tighter than the address, so the address ends before it.
    let mut end = text.len();
    let mut escaped = false;
    let mut bracketed = false;
    for (i, c) in text.char_indices() {
        let ends = match c {
            '<' => true,
            '`' => !escaped,
            '&' if !escaped => entity(&text[i..]).is_some_and(|(e, _)| ends_address(e)),
            // Only the first bracket is looked at, so that many of them
            // take no longer.
            '[' if !escaped && !bracketed => {
                bracketed = true;
                starts_link(&text[i..])
            }
            c => ends_address(c),
        };
        if ends {
            end = i;
            break;
        }
        escaped = c == '\\' && !escaped;
    }
    loop {
        let shown = &text[..end];
        let last = shown.chars().next_back()?;
        let unbalanced = last == ')' && shown.matches(')').count() > shown.matches('(').count();
        // A backslash at the end escapes what comes after the address
        // ("\<", "\*", or a line break), so it is not part of it.
        // Control characters are not saved, so they do not shield the
        // punctuation before them.
        if "?!.,:;*_~'\"\\".contains(last) || last.is_control() || unbalanced {
            end -= last.len_utf8();
        } else {
            break;
        }
    }
    let raw = &text[..end];
    let shown = unescape(raw);
    // Something must follow the scheme or the "www.".
    let after = if www {
        4
    } else if https {
        8
    } else {
        7
    };
    if shown.len() <= after || !shown[after..].contains(|c: char| c.is_alphanumeric()) {
        return None;
    }
    let url = if www {
        format!("http://{shown}")
    } else {
        shown.clone()
    };
    Some((end, shown, url))
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = s
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// An inline tag Quill's export or common Markdown uses for formatting.
fn known_tag(inner: &str) -> Option<(Option<Tag>, bool)> {
    let (closing, name) = match inner.strip_prefix('/') {
        Some(n) => (true, n),
        None => (false, inner),
    };
    let name = name.trim_end_matches('/').trim().to_ascii_lowercase();
    let tag = match name.as_str() {
        "u" | "ins" => Tag::Underline,
        "sup" => Tag::Sup,
        "sub" => Tag::Sub,
        "b" | "strong" => Tag::Bold,
        "i" | "em" => Tag::Italic,
        "s" | "del" | "strike" => Tag::Strike,
        "br" if !closing => return Some((None, true)),
        _ => return None,
    };
    Some((Some(tag), !closing))
}

pub(super) struct Reader {
    pub(super) doc: Document,
    base: Option<PathBuf>,
    report: ImportReport,
    refs: HashMap<String, String>,
    images: HashMap<String, Option<u32>>,
    /// Inside a link's label, where a web address is not made a link again.
    in_link: usize,
    /// Read pictures from outside the document's folder too. Off unless the
    /// person said so for this document.
    trust_outside: bool,
    /// Picture bytes taken so far, against `MAX_PICTURE_DATA_BYTES`.
    picture_bytes: u64,
    /// The list the outermost list being read became, on a definition of
    /// its own, and which of its levels the lists inside it have set.
    list: Option<(u32, u32, [bool; quill_core::numbering::LEVELS])>,
    /// The depths that already have a list in the item being read. Another
    /// list that deep in the same item is a new one in Markdown, so it
    /// starts again rather than going on from the one before it.
    begun: [bool; quill_core::numbering::LEVELS],
}

#[derive(Clone, Copy, Default)]
struct Ctx {
    quote: u8,
    list: u8,
}

impl Reader {
    /// A reader whose document has the default font at 12 pt, as plain
    /// text opens.
    fn new(base: Option<&Path>) -> Reader {
        let mut doc = Document::with_default_font(quill_core::default_font(), 24);
        let font = doc.styles.styles[0].chp.font;
        doc.styles.styles[0].pap.after = 120;
        // Headings by size and weight alone, in the body font, at the
        // usual sizes for a 12 pt body.
        for (level, size) in [40u16, 32, 28, 26, 24, 24].into_iter().enumerate() {
            if let Some(id) = doc.styles.find(&format!("heading {}", level + 1)) {
                let style = &mut doc.styles.styles[id as usize];
                style.chp.font = font;
                style.chp.size = size;
                style.chp.bold = true;
                style.chp.italic = false;
                style.chp.underline = Underline::None;
                style.pap.left = 0;
                style.pap.before = 240;
                style.pap.after = 120;
                // What the style is built from when a load links it to the
                // default character style.
                style.own_chp = style.chp;
            }
        }
        Reader {
            doc,
            base: base.map(Path::to_path_buf),
            report: ImportReport::default(),
            refs: HashMap::new(),
            images: HashMap::new(),
            in_link: 0,
            trust_outside: false,
            picture_bytes: 0,
            list: None,
            begun: Default::default(),
        }
    }

    // ---- inline text ----

    fn inline(&mut self, text: &str, depth: usize) -> Vec<Seg> {
        let kept: String;
        let text = text.trim();
        let text = if depth == 0 && text.contains(|c| not_text(c) || c == chars::PAGE_BREAK) {
            kept = only_text(text);
            &kept
        } else {
            text
        };
        let mut toks = self.tokens(text.trim(), depth);
        emphasis(&mut toks);
        let mut open: Vec<(usize, Tag)> = Vec::new();
        for i in 0..toks.len() {
            let (tag, is_open) = match &toks[i] {
                Tok::Tag { tag, open, .. } => (*tag, *open),
                _ => continue,
            };
            if is_open {
                open.push((i, tag));
            } else if let Some(at) = open.iter().rposition(|&(_, t)| t == tag) {
                let (from, _) = open.remove(at);
                for tok in &mut toks[from + 1..i] {
                    match tok {
                        Tok::Seg(s) => set_tag(&mut s.f, tag),
                        Tok::Delim { f, .. } => set_tag(f, tag),
                        Tok::Tag { .. } => {}
                    }
                }
                toks[from] = Tok::Seg(Seg::plain(String::new()));
                toks[i] = Tok::Seg(Seg::plain(String::new()));
            }
        }
        let mut out: Vec<Seg> = Vec::new();
        for tok in toks {
            let seg = match tok {
                Tok::Seg(s) => s,
                Tok::Delim { ch, n, f, .. } => Seg {
                    text: ch.to_string().repeat(n),
                    f,
                    object: 0,
                },
                Tok::Tag { raw, .. } => Seg::plain(raw),
            };
            match out.last_mut() {
                Some(last) if last.f == seg.f && last.object == 0 && seg.object == 0 => {
                    last.text.push_str(&seg.text)
                }
                _ if seg.text.is_empty() => {}
                _ => out.push(seg),
            }
        }
        out
    }

    fn tokens(&mut self, s: &str, depth: usize) -> Vec<Tok> {
        let mut sc = Scan::default();
        let mut i = 0;
        let last_close_bracket = s.as_bytes().iter().rposition(|&b| b == b']');
        let last_close_paren = s.as_bytes().iter().rposition(|&b| b == b')');
        let mut brackets = Brackets::new(s);
        while i < s.len() {
            let c = s[i..].chars().next().unwrap_or(' ');
            let rest = &s[i..];
            i = match c {
                '\\' => backslash(s, i, &mut sc),
                '`' => code_span(s, i, &mut sc),
                '&' => match entity(rest) {
                    Some((e, len)) => {
                        sc.text.push(e);
                        i + len
                    }
                    None => {
                        sc.text.push('&');
                        i + 1
                    }
                },
                '\n' => {
                    let hard = sc.text.ends_with("  ");
                    let kept = sc.text.trim_end_matches(' ').len();
                    sc.text.truncate(kept);
                    sc.flush();
                    sc.toks.push(Tok::Seg(Seg::plain(if hard {
                        chars::LINE_BREAK.to_string()
                    } else {
                        " ".to_string()
                    })));
                    i + 1
                }
                '!' | '[' => {
                    let image = c == '!';
                    let open = if image { i + 1 } else { i };
                    if (!image || s[open..].starts_with('['))
                        && depth < MAX_DEPTH
                        && last_close_bracket.is_some_and(|end| end > open)
                        && let Some((segs, end)) =
                            self.link(s, open, image, depth, last_close_paren, &mut brackets)
                    {
                        sc.flush();
                        sc.toks.extend(segs.into_iter().map(Tok::Seg));
                        end
                    } else {
                        sc.text.push(c);
                        i + 1
                    }
                }
                '<' => self.angle_brackets(rest, i, &mut sc),
                '*' | '_' | '~' => delimiter(s, i, c, &mut sc),
                c => self.plain_char(s, i, c, &mut sc),
            };
        }
        sc.flush();
        sc.toks
    }

    /// Text starting with `<` at `i`: a link or mail address in angle
    /// brackets, an HTML tag Quill knows, or just a `<`. Returns where
    /// scanning goes on.
    fn angle_brackets(&mut self, rest: &str, i: usize, sc: &mut Scan) -> usize {
        // A link or tag in angle brackets holds no line end
        // and no second `<`, so the search stops at either.
        let close = rest[1..]
            .find(['>', '<', '\n'])
            .map(|e| e + 1)
            .filter(|&e| rest.as_bytes()[e] == b'>');
        let inner = close.map(|e| &rest[1..e]);
        let (Some(end), Some(inner)) = (close, inner) else {
            sc.text.push('<');
            return i + 1;
        };
        let is_url = inner.split_once(':').is_some_and(|(scheme, _)| {
            (2..=32).contains(&scheme.len())
                && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"+.-".contains(&b))
        }) && !inner.contains([' ', '<']);
        let is_mail = !is_url && inner.contains('@') && !inner.contains([' ', '<', ':']);
        if is_url || is_mail {
            sc.flush();
            let url = if is_mail {
                format!("mailto:{inner}")
            } else {
                inner.to_string()
            };
            sc.toks.push(Tok::Seg(Seg {
                text: inner.to_string(),
                f: Flags {
                    link: link_id(&url),
                    ..Flags::default()
                },
                object: 0,
            }));
            i + end + 1
        } else if let Some((tag, open)) = known_tag(inner) {
            sc.flush();
            sc.toks.push(match tag {
                Some(tag) => Tok::Tag {
                    tag,
                    open,
                    raw: rest[..=end].to_string(),
                },
                None => Tok::Seg(Seg::plain(chars::LINE_BREAK.to_string())),
            });
            i + end + 1
        } else {
            if inner.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') {
                self.report.note(notes::MARKDOWN_HTML);
            }
            sc.text.push('<');
            i + 1
        }
    }

    /// Any other character at `i`: a bare web address is a link, as on
    /// GitHub, and anything else is text. Returns where scanning goes on.
    fn plain_char(&self, s: &str, i: usize, c: char, sc: &mut Scan) -> usize {
        let rest = &s[i..];
        if (c == 'h' || c == 'H' || c == 'w' || c == 'W')
            && self.in_link == 0
            && can_come_before_address(s[..i].chars().next_back())
            && let Some((taken, shown, url)) = bare_address(rest)
        {
            sc.flush();
            sc.toks.push(Tok::Seg(Seg {
                text: shown,
                f: Flags {
                    link: link_id(&url),
                    ..Flags::default()
                },
                object: 0,
            }));
            return i + taken;
        }
        sc.text.push(c);
        i + c.len_utf8()
    }

    /// A link or picture whose `[` is at `open`: its segments and the byte
    /// after its end.
    fn link(
        &mut self,
        s: &str,
        open: usize,
        image: bool,
        depth: usize,
        last_close_paren: Option<usize>,
        brackets: &mut Brackets,
    ) -> Option<(Vec<Seg>, usize)> {
        let close = brackets.closing(s, open)?;
        let label = &s[open + 1..close];
        let after = close + 1;
        let (dest, end) = if s[after..].starts_with('(') {
            if last_close_paren.is_none_or(|end| end <= after) {
                return None;
            }
            inline_destination(s, after + 1)?
        } else {
            let key = if s[after..].starts_with('[') {
                let end = brackets.closing(s, after)?;
                let inner = &s[after + 1..end];
                if inner.len() > MAX_LABEL || (inner.is_empty() && label.len() > MAX_LABEL) {
                    return None;
                }
                (
                    label_key(if inner.is_empty() { label } else { inner }),
                    end + 1,
                )
            } else {
                if label.len() > MAX_LABEL {
                    return None;
                }
                (label_key(label), after)
            };
            if key.0.starts_with('^') {
                return None;
            }
            (unescape(self.refs.get(&key.0)?), key.1)
        };
        if image {
            let segs = match self.picture(&dest) {
                Some(id) => vec![Seg {
                    text: chars::OBJECT.to_string(),
                    f: Flags::default(),
                    object: id,
                }],
                None if !is_remote(&dest) => {
                    // Only the description is left, as text.
                    let mut segs = self.inline(label, depth + 1);
                    for seg in &mut segs {
                        seg.f = Flags {
                            link: seg.f.link,
                            code: seg.f.code,
                            ..Flags::default()
                        };
                        if seg.object != 0 {
                            (seg.text, seg.object) = (String::new(), 0);
                        }
                    }
                    if segs.iter().all(|s| s.text.is_empty()) {
                        segs = vec![Seg::plain("[image]".into())];
                    }
                    segs
                }
                None => {
                    self.in_link += 1;
                    let alt: String = self
                        .inline(label, depth + 1)
                        .into_iter()
                        .map(|s| s.text)
                        .collect();
                    let alt = one_line(&alt);
                    self.in_link -= 1;
                    // A picture on the web stays a link to it, which the
                    // writer turns back into the same picture reference.
                    vec![Seg {
                        text: linked_picture_text(&alt),
                        f: Flags {
                            link: link_id(dest.trim()),
                            ..Flags::default()
                        },
                        object: 0,
                    }]
                }
            };
            return Some((segs, end));
        }
        self.in_link += 1;
        let mut segs = self.inline(label, depth + 1);
        self.in_link -= 1;
        if !dest.is_empty() {
            let id = link_id(&dest);
            for seg in &mut segs {
                if seg.f.link == 0 {
                    seg.f.link = id;
                }
            }
        }
        Some((segs, end))
    }

    fn picture(&mut self, src: &str) -> Option<u32> {
        if let Some(&known) = self.images.get(src) {
            return known;
        }
        let found = self.load_picture(src);
        self.images.insert(src.to_string(), found);
        found
    }

    fn load_picture(&mut self, src: &str) -> Option<u32> {
        let src = src.trim();
        let bytes = if let Some(data) = src.strip_prefix("data:") {
            crate::odt_read::base64_decode(data.split_once(";base64,")?.1)?
        } else if is_remote(src) {
            self.report.note(notes::MARKDOWN_LINKED_PICTURES);
            return None;
        } else {
            let name = percent_decode(src.strip_prefix("file://").unwrap_or(src));
            let Some(base) = &self.base else {
                self.report.note(notes::MARKDOWN_OUTSIDE_PICTURES);
                return None;
            };
            let Some(path) = crate::local_document_reference(Some(base), Path::new(&name)) else {
                self.report.note(notes::MARKDOWN_LINKED_PICTURES);
                return None;
            };
            // Resolve the path before checking whether it is inside the folder.
            let Ok(real) = quill_core::real_path(&path) else {
                self.report.note(notes::MARKDOWN_PICTURES);
                return None;
            };
            let inside = quill_core::real_path(base).is_ok_and(|base| real.starts_with(base));
            if !inside && !self.trust_outside {
                self.report.note(notes::MARKDOWN_OUTSIDE_PICTURES);
                let listed = &mut self.report.outside_pictures;
                if listed.len() < MAX_OUTSIDE_LISTED && !listed.contains(&real) {
                    listed.push(real);
                }
                return None;
            }
            match crate::read_file_with_limit(&real, MAX_PICTURE) {
                Ok(bytes) => bytes,
                Err(_) => {
                    self.report.note(notes::MARKDOWN_PICTURES);
                    return None;
                }
            }
        };
        self.picture_bytes = self.picture_bytes.saturating_add(bytes.len() as u64);
        if self.picture_bytes > MAX_PICTURE_DATA_BYTES as u64 {
            self.report.note(notes::MARKDOWN_PICTURES);
            return None;
        }
        let Some(mut pic) = crate::images::picture(bytes) else {
            self.report.note(notes::PICTURES);
            return None;
        };
        let width = self.doc.props.text_width().max(720);
        if pic.size.0 > width {
            pic.size = (
                width,
                (pic.size.1 as i64 * width as i64 / pic.size.0 as i64).max(20) as i32,
            );
        }
        Some(self.doc.add_object(Object::Picture(pic)))
    }

    // ---- blocks ----

    fn chp(&self, s: &Seg, base: CharProps) -> CharProps {
        let mut c = base;
        let f = s.f;
        c.bold |= f.bold;
        c.italic |= f.italic;
        c.strike |= f.strike;
        if f.underline {
            c.underline = Underline::Single;
        }
        if f.sup {
            c.script = quill_core::Script::Super;
        } else if f.sub {
            c.script = quill_core::Script::Sub;
        }
        if f.link != 0 {
            c.link = f.link;
            c.color = quill_core::link::BROWSER_BLUE;
            c.underline = Underline::Single;
        }
        c.object = s.object;
        c
    }

    fn mono_chp(&mut self, mut chp: CharProps) -> CharProps {
        chp.font = self.doc.code_font_id();
        chp
    }

    /// Paragraph properties for a block in `cx`; `item` for the first
    /// paragraph of a list item, which hangs its bullet.
    fn pap(&self, cx: Ctx, item: bool) -> ParaProps {
        let mut pap = self.doc.styles.get(0).pap.clone();
        pap.left = cx.quote as i32 * QUOTE_INDENT + cx.list as i32 * LIST_INDENT;
        if item {
            pap.left += LIST_INDENT;
            pap.first = -LIST_INDENT;
            pap.after = 0;
        }
        if cx.quote > 0 {
            pap.borders.left = BorderLine {
                style: BorderStyle::Single,
                space: QUOTE_GAP * cx.quote as i32,
                ..Default::default()
            };
        }
        pap
    }

    fn text_paragraph(
        &mut self,
        text: &str,
        pap: ParaProps,
        base: CharProps,
        label: Option<String>,
    ) -> Paragraph {
        let mut p = Paragraph::new(pap, base);
        if let Some(label) = label {
            p.insert(0, &format!("{label}\t"), base);
        }
        for seg in self.inline(text, 0) {
            let mut chp = self.chp(&seg, base);
            if seg.f.code {
                chp = self.mono_chp(chp);
            }
            p.push(&seg.text, chp);
        }
        p
    }

    fn emit(&mut self, blocks: &[Block], cx: Ctx, out: &mut Vec<Paragraph>) {
        let normal = self.doc.styles.get(0).chp;
        for block in blocks {
            match block {
                Block::Para(text) => {
                    let pap = self.pap(cx, false);
                    let mut p = self.text_paragraph(text, pap, normal, None);
                    keep_from_listing(&mut p);
                    out.push(p);
                }
                Block::Heading(level, text) => {
                    let id = self
                        .doc
                        .styles
                        .find(&format!("heading {level}"))
                        .unwrap_or(0);
                    let style = self.doc.styles.get(id);
                    let (mut pap, chp) = (style.pap.clone(), style.chp);
                    let place = self.pap(cx, false);
                    pap.left += place.left;
                    if cx.quote > 0 {
                        pap.borders.left = place.borders.left;
                    }
                    out.push(self.text_paragraph(text, pap, chp, None));
                }
                Block::Code(lines) => {
                    let chp = self.mono_chp(normal);
                    for (n, line) in lines.iter().enumerate() {
                        let mut pap = self.pap(cx, false);
                        pap.after = if n + 1 == lines.len() { 120 } else { 0 };
                        pap.shading_color = Some(CODE_FILL);
                        let mut p = Paragraph::new(pap, chp);
                        p.insert(0, &line.replace('\t', "    "), chp);
                        out.push(p);
                    }
                    if lines.is_empty() {
                        let mut pap = self.pap(cx, false);
                        pap.shading_color = Some(CODE_FILL);
                        out.push(Paragraph::new(pap, chp));
                    }
                }
                Block::Quote(inner) => {
                    let cx = Ctx {
                        quote: cx.quote.saturating_add(1),
                        ..cx
                    };
                    // A table has no line down its left, so one that starts
                    // a quote has an empty paragraph that does before it.
                    if matches!(inner.first(), Some(Block::Table { .. })) {
                        let pap = self.pap(cx, false);
                        out.push(Paragraph::with_text("", normal, pap));
                    }
                    self.emit(inner, cx, out);
                }
                Block::List {
                    ordered,
                    start,
                    delim,
                    items,
                } => {
                    let depth = cx.list as usize;
                    let outer = self.list_level(depth, *ordered, *start, *delim);
                    for (n, item) in items.iter().enumerate() {
                        let label = if *ordered {
                            format!("{}{delim}", start.saturating_add(n as i32))
                        } else {
                            ['\u{2022}', '\u{25E6}', '\u{25AA}'][cx.list as usize % 3].to_string()
                        };
                        let inner = Ctx {
                            list: cx.list.saturating_add(1),
                            ..cx
                        };
                        let r = self
                            .list
                            .map(|(list, _, _)| quill_core::numbering::ListRef {
                                list,
                                level: depth.min(quill_core::numbering::LEVELS - 1) as u8,
                            });
                        // The lists inside the item before ended with it.
                        for (d, begun) in self.begun.iter_mut().enumerate().skip(depth) {
                            *begun = d == depth;
                        }
                        // The bullet paragraph hangs from the outer level.
                        self.emit_item(item, cx, inner, label, r, out);
                    }
                    if depth == 0 {
                        self.list = None;
                    } else if outer.is_some() {
                        // The items after this list go on in their own.
                        self.list = outer;
                    }
                }
                Block::Rule => {
                    let mut pap = self.pap(cx, false);
                    pap.borders.bottom = BorderLine {
                        style: BorderStyle::Single,
                        space: 0,
                        ..Default::default()
                    };
                    out.push(Paragraph::new(pap, normal));
                }
                Block::Table { align, head, rows } => {
                    // Two tables side by side in a document are one table,
                    // so an empty paragraph keeps them apart.
                    if out.last().is_some_and(|p| p.mark == Mark::RowEnd) {
                        let pap = self.pap(cx, false);
                        out.push(Paragraph::with_text("", normal, pap));
                    }
                    self.table(align, head, rows, cx, out)
                }
                Block::Html(lines) => {
                    self.report.note(notes::MARKDOWN_HTML);
                    for line in lines {
                        let pap = self.pap(cx, false);
                        out.push(Paragraph::with_text(
                            &line.replace(not_text, ""),
                            normal,
                            pap,
                        ));
                    }
                }
            }
        }
    }

    /// Set level `depth` of the list being read, numbered from `start`
    /// with `delim` after the number or bulleted, the first time a list
    /// that deep comes; a later one that starts elsewhere starts the
    /// level again. An outermost one starts a list of its own.
    ///
    /// A level has one kind, so a later list that deep of another kind (a
    /// bulleted one where a numbered one was, or `1)` where `1.` was) gets
    /// a list of its own whose level is that kind. Then the list it
    /// interrupts is returned, for the items after it to go on in.
    fn list_level(
        &mut self,
        depth: usize,
        ordered: bool,
        start: i32,
        delim: char,
    ) -> Option<(u32, u32, [bool; quill_core::numbering::LEVELS])> {
        use quill_core::limits::MAX_LISTS;
        use quill_core::numbering::{LEVELS, ListDefinition, ListLevel};
        let numbering = &mut self.doc.styles.numbering;
        if depth == 0 {
            self.list = None;
            self.begun = Default::default();
            let mut def = ListDefinition::standard(!ordered);
            // Markdown's lists step in by its own indent.
            for (k, l) in def.levels.iter_mut().enumerate() {
                l.left = LIST_INDENT * (k as i32 + 1);
                l.hanging = LIST_INDENT;
            }
            if let Some(list) = numbering.add_with_definition(def) {
                let def = numbering.definitions.len() as u32 - 1;
                self.list = Some((list, def, [false; LEVELS]));
            }
        }
        let Some((list, def, set)) = &mut self.list else {
            return None;
        };
        if depth >= LEVELS {
            return None;
        }
        let kind = |level: &ListLevel| {
            let mut new = if ordered {
                ListLevel {
                    format: "decimal".into(),
                    text: format!("%{}{delim}", depth + 1),
                    start: start.max(0),
                    align: quill_core::numbering::LevelAlign::Start,
                    ..ListLevel::numbered(depth)
                }
            } else {
                ListLevel::bulleted(depth)
            };
            (new.left, new.hanging) = (level.left, level.hanging);
            new
        };
        let level = &numbering.definitions[*def as usize].levels[depth];
        let other_kind = level.is_bullet() == ordered
            || (ordered && level.text != format!("%{}{delim}", depth + 1));
        let wanted = kind(level);
        if !set[depth] {
            set[depth] = true;
            numbering.definitions[*def as usize].levels[depth] = wanted;
        } else if other_kind {
            let mut definition = numbering.definitions[*def as usize].clone();
            definition.levels[depth] = wanted;
            let outer = (*list, *def, *set);
            if let Some(new) = numbering.add_with_definition(definition) {
                *list = new;
                *def = numbering.definitions.len() as u32 - 1;
                return Some(outer);
            }
        } else if ordered
            && (self.begun[depth]
                || numbering
                    .levels(*list)
                    .is_some_and(|l| l[depth].start != start))
            && numbering.lists.len() < MAX_LISTS
        {
            *list = numbering
                .restart(*list, depth as u8, start.max(0))
                .unwrap_or(*list);
        }
        None
    }

    /// A list item: its first paragraph is in list `r` (or, past Quill's
    /// limits, starts with `label`) and hangs from `outer`; everything else
    /// in it sits at `inner`.
    fn emit_item(
        &mut self,
        item: &[Block],
        outer: Ctx,
        inner: Ctx,
        label: String,
        r: Option<quill_core::numbering::ListRef>,
        out: &mut Vec<Paragraph>,
    ) {
        let normal = self.doc.styles.get(0).chp;
        let mut pap = self.pap(outer, true);
        let label = match r {
            Some(r) => {
                pap.list = Some(r);
                if let Some(id) = self.doc.styles.find("List Paragraph") {
                    pap.style = id;
                }
                None
            }
            None => Some(label),
        };
        match item.first() {
            Some(Block::Para(text)) => {
                out.push(self.text_paragraph(text, pap, normal, label));
                self.emit(&item[1..], inner, out);
            }
            _ => {
                let text = label.map(|l| format!("{l}\t")).unwrap_or_default();
                out.push(Paragraph::with_text(&text, normal, pap));
                self.emit(item, inner, out);
            }
        }
    }

    fn table(
        &mut self,
        align: &[Align],
        head: &[String],
        rows: &[Vec<String>],
        cx: Ctx,
        out: &mut Vec<Paragraph>,
    ) {
        let normal = self.doc.styles.get(0).chp;
        let columns = head.len().clamp(1, MAX_COLUMNS);
        // Set in as the text of its list item or quote is.
        let indent = self.pap(cx, false).left;
        let width = ((self.doc.props.text_width() - indent) / columns as i32).max(144);
        let line = BorderLine {
            style: BorderStyle::Single,
            space: 0,
            ..Default::default()
        };
        let edge = Borders {
            top: line,
            bottom: line,
            left: line,
            right: line,
            ..Borders::default()
        };
        for (r, row) in std::iter::once(head)
            .chain(rows.iter().map(Vec::as_slice))
            .enumerate()
        {
            // Past the limit the document is refused anyway; stop building
            // rows of empty cells from a short file.
            if out.len() > quill_core::limits::MAX_PARAGRAPHS {
                break;
            }
            for (c, cell) in row.iter().enumerate().take(columns) {
                let mut pap = self.pap(Ctx::default(), false);
                pap.set_level(1);
                pap.after = 0;
                pap.align = align.get(c).copied().unwrap_or_default();
                let mut base = normal;
                base.bold = r == 0;
                let mut p = self.text_paragraph(cell, pap, base, None);
                p.mark = Mark::CellEnd;
                out.push(p);
            }
            let mut pap = self.pap(Ctx::default(), false);
            pap.set_level(1);
            pap.after = 0;
            let mut end = Paragraph::new(pap, normal);
            end.mark = Mark::RowEnd;
            end.row = Some(Box::new(RowProps {
                repeat_header: false,
                cells: vec![
                    CellProps {
                        width,
                        borders: edge,
                        ..CellProps::default()
                    };
                    columns
                ],
                gap: TABLE_GAP,
                indent,
                height: RowHeight::Auto,
                align: Align::Left,
                spacing: Default::default(),
                keep_whole: false,
                alt: None,
                float: None,
                cell_spacing: 0,
                outline: Default::default(),
                word: 0,
                table_word: 0,
            }));
            out.push(end);
        }
    }
}

/// Text that only looks like an item ("1\\." and a tab) would become one,
/// since a mark and a tab are how a typed list starts. A tab is the same as a
/// space in Markdown, so it is made one.
fn keep_from_listing(p: &mut Paragraph) {
    if list_label(p.text.trim_start()).is_some()
        && let Some(tab) = p
            .text
            .trim_start()
            .find('\t')
            .map(|t| p.text.len() - p.text.trim_start().len() + t)
    {
        let chp = p.chp_at(tab);
        p.remove(tab, tab + 1);
        p.insert(tab, " ", chp);
    }
}

fn link_id(url: &str) -> u32 {
    quill_core::link::intern(quill_core::Link::new(url))
}

fn set_tag(f: &mut Flags, tag: Tag) {
    match tag {
        Tag::Bold => f.bold = true,
        Tag::Italic => f.italic = true,
        Tag::Strike => f.strike = true,
        Tag::Underline => f.underline = true,
        Tag::Sup => f.sup = true,
        Tag::Sub => f.sub = true,
    }
}

/// CommonMark's emphasis rules over the delimiter runs in `toks`.
fn emphasis(toks: &mut [Tok]) {
    let mut i = 0;
    while i < toks.len() {
        let (ch, close_n, opens) = match &toks[i] {
            Tok::Delim {
                ch,
                n,
                open,
                close: true,
                ..
            } if *n > 0 => (*ch, *n, *open),
            _ => {
                i += 1;
                continue;
            }
        };
        let mut found = None;
        for j in (0..i).rev() {
            if let Tok::Delim {
                ch: c,
                n,
                open: true,
                close,
                ..
            } = &toks[j]
                && *c == ch
                && *n > 0
            {
                // The rule of three: runs that could both open and close
                // match only when their lengths don't add to a multiple
                // of three.
                if (*close || opens) && (n + close_n) % 3 == 0 && !(n % 3 == 0 && close_n % 3 == 0)
                {
                    continue;
                }
                found = Some(j);
                break;
            }
        }
        let Some(j) = found else {
            i += 1;
            continue;
        };
        let open_n = match &toks[j] {
            Tok::Delim { n, .. } => *n,
            _ => 0,
        };
        let used = if ch == '~' || (open_n >= 2 && close_n >= 2) {
            2
        } else {
            1
        };
        if ch == '~' && open_n < 2 {
            i += 1;
            continue;
        }
        for tok in &mut toks[j + 1..i] {
            match tok {
                Tok::Seg(s) => match (ch, used) {
                    ('~', _) => s.f.strike = true,
                    (_, 2) => s.f.bold = true,
                    _ => s.f.italic = true,
                },
                Tok::Delim { open, close, f, .. } => {
                    *open = false;
                    *close = false;
                    match (ch, used) {
                        ('~', _) => f.strike = true,
                        (_, 2) => f.bold = true,
                        _ => f.italic = true,
                    }
                }
                Tok::Tag { .. } => {}
            }
        }
        if let Tok::Delim { n, .. } = &mut toks[j] {
            *n -= used;
        }
        if let Tok::Delim { n, .. } = &mut toks[i] {
            *n -= used;
            if *n == 0 {
                i += 1;
            }
        }
    }
}

/// Read Markdown. `base` is the folder the file is in, for pictures it
/// names; nothing is fetched from the network. Pictures outside that
/// folder and its subfolders are left out and listed in the report.
pub fn read(text: &str, base: Option<&Path>) -> (Document, ImportReport) {
    read_trusting(text, base, false)
}

/// `read`, with the pictures outside the folder loaded too when
/// `trust_outside` is true: the person has agreed to it for this document.
pub fn read_trusting(
    text: &str,
    base: Option<&Path>,
    trust_outside: bool,
) -> (Document, ImportReport) {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    // The character Quill has for a line break is only a space in a file.
    let text = text.replace(chars::LINE_BREAK, " ");
    let mut lines: Vec<String> = text.split('\n').map(String::from).collect();
    let mut r = Reader::new(base);
    r.trust_outside = trust_outside;

    // YAML front matter at the very top is kept as a block of code. A "---"
    // with a blank line after it is a rule, not the start of a header.
    let mut front = Vec::new();
    if lines.first().is_some_and(|l| l.trim_end() == "---")
        && lines.get(1).is_some_and(|l| !l.trim().is_empty())
        && let Some(end) = lines
            .iter()
            .skip(1)
            .position(|l| matches!(l.trim_end(), "---" | "..."))
    {
        front = lines.drain(..end + 2).collect();
    }

    // Link reference definitions, which can be anywhere outside code.
    let mut fence: Option<(char, usize)> = None;
    for line in &mut lines {
        match fence {
            Some((c, len)) => {
                if fence_closes(line, c, len) {
                    fence = None;
                }
            }
            None => {
                if let Some((c, len, _)) = fence_open(line) {
                    fence = Some((c, len));
                } else if let Some((key, dest)) = definition(line) {
                    r.refs.entry(key).or_insert(dest);
                    line.clear();
                } else if line.trim_start().starts_with("[^") && line.contains("]:") {
                    r.report.note(notes::MARKDOWN_NOTES);
                }
            }
        }
    }

    let parsed = blocks(&lines, 0);
    let mut paras = Vec::new();
    if !front.is_empty() {
        let normal = r.doc.styles.get(0).chp;
        let chp = r.mono_chp(normal);
        let n = front.len();
        for (k, line) in front.iter().enumerate() {
            let mut pap = r.pap(Ctx::default(), false);
            pap.after = if k + 1 == n { 120 } else { 0 };
            pap.shading_color = Some(CODE_FILL);
            let mut p = Paragraph::new(pap, chp);
            p.insert(0, line, chp);
            paras.push(p);
        }
    }
    r.emit(&parsed, Ctx::default(), &mut paras);
    let normal = r.doc.styles.get(0).clone();
    // A table cannot be the very last thing, and a document is never empty.
    if paras.is_empty() || paras.last().is_some_and(|p| p.pap.in_table) {
        paras.push(Paragraph::new(normal.pap, normal.chp));
    }
    r.doc.main.paras = paras;
    r.doc.forget_history();
    (r.doc, r.report)
}

/// What `tokens` has found so far: the tokens, and the plain text since the
/// last one.
#[derive(Default)]
struct Scan {
    toks: Vec<Tok>,
    text: String,
}

impl Scan {
    /// Ends the plain text so far as a token.
    fn flush(&mut self) {
        if !self.text.is_empty() {
            self.toks
                .push(Tok::Seg(Seg::plain(std::mem::take(&mut self.text))));
        }
    }
}

/// A backslash at `i`: a line break before a line end, an escaped
/// punctuation mark, or a backslash. Returns where scanning goes on.
fn backslash(s: &str, i: usize, sc: &mut Scan) -> usize {
    match s[i + 1..].chars().next() {
        Some('\n') => {
            sc.flush();
            sc.toks
                .push(Tok::Seg(Seg::plain(chars::LINE_BREAK.to_string())));
            i + 2
        }
        Some(n) if n.is_ascii_punctuation() => {
            sc.text.push(n);
            i + 1 + n.len_utf8()
        }
        _ => {
            sc.text.push('\\');
            i + 1
        }
    }
}

/// A run of backticks at `i`: a code span if one closes it, else the
/// backticks as text. Returns where scanning goes on.
fn code_span(s: &str, i: usize, sc: &mut Scan) -> usize {
    let rest = &s[i..];
    let run = rest.bytes().take_while(|&b| b == b'`').count();
    let Some(end) = code_end(s, i + run, run) else {
        sc.text.push_str(&rest[..run]);
        return i + run;
    };
    sc.flush();
    let inner = s[i + run..end - run].replace('\n', " ");
    let pad = inner.len() > 2
        && inner.starts_with(' ')
        && inner.ends_with(' ')
        && !inner.trim().is_empty();
    let inner = if pad {
        &inner[1..inner.len() - 1]
    } else {
        &inner
    };
    sc.toks.push(Tok::Seg(Seg {
        text: inner.to_string(),
        f: Flags {
            code: true,
            ..Flags::default()
        },
        object: 0,
    }));
    end
}

/// A run of `*`, `_` or `~` at `i`: an emphasis delimiter, with whether it
/// can open and close, unless it is a `~` run that is not strikethrough.
/// Returns where scanning goes on.
fn delimiter(s: &str, i: usize, c: char, sc: &mut Scan) -> usize {
    let rest = &s[i..];
    let run = rest.chars().take_while(|&x| x == c).count();
    if c == '~' && run != 2 {
        sc.text.push_str(&rest[..run]);
        return i + run;
    }
    // What is beside the run once control characters are passed over:
    // they are not saved, so the run must open and close the same way in
    // the file written without them.
    let shown = |c: &char| !c.is_control() || c.is_whitespace();
    let prev = s[..i].chars().rev().find(shown).unwrap_or(' ');
    let next = s[i + run..].chars().find(shown).unwrap_or(' ');
    let left = !next.is_whitespace() && (!is_punct(next) || prev.is_whitespace() || is_punct(prev));
    let right =
        !prev.is_whitespace() && (!is_punct(prev) || next.is_whitespace() || is_punct(next));
    let (open, close) = if c == '_' {
        (
            left && (!right || is_punct(prev)),
            right && (!left || is_punct(next)),
        )
    } else {
        (left, right)
    };
    sc.flush();
    sc.toks.push(Tok::Delim {
        ch: c,
        n: run,
        open,
        close,
        f: Flags::default(),
    });
    i + run
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_table_stops_building_at_the_paragraph_limit() {
        let cells = "|".repeat(255);
        let rule = "-|".repeat(254);
        let mut text = format!("{cells}\n|{rule}\n");
        text.push_str(&format!("{cells}\n").repeat(4_000));
        let (doc, _) = read(&text, None);
        let built = doc.main.paras.len();
        assert!(
            built < quill_core::limits::MAX_PARAGRAPHS + 1_000,
            "{built}"
        );
        assert!(doc.size().too_large().is_some());
    }

    #[test]
    fn a_document_stops_taking_pictures_at_the_total_budget() {
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
        let src = format!("data:image/png;base64,{png}");
        let mut r = Reader::new(None);
        assert!(r.load_picture(&src).is_some());
        r.picture_bytes = MAX_PICTURE_DATA_BYTES as u64;
        assert!(r.load_picture(&src).is_none());
        assert!(r.report.notes().contains(&notes::MARKDOWN_PICTURES));
    }

    #[test]
    fn many_unclosed_links_are_left_as_text_in_one_pass() {
        for source in ["[".repeat(20_000), "[a](".repeat(20_000)] {
            let mut reader = Reader::new(None);
            let shown: String = reader
                .inline(&source, 0)
                .into_iter()
                .map(|segment| segment.text)
                .collect();
            assert_eq!(shown, source);
        }
    }

    #[test]
    fn brackets_made_to_be_slow_read_in_proportion_to_their_length() {
        let n = 40_000;
        let sources = [
            // One closer at the very end, so every opener has to look.
            format!("{}]", "[".repeat(n)),
            format!("{})", "[a](".repeat(n)),
            format!("{}>)", "[a](<".repeat(n)),
            format!("{})", "[a](x (".repeat(n)),
            format!("{}]", "[a][".repeat(n)),
            format!("{}{}", "[".repeat(n), "]".repeat(n)),
            format!("{}>", "a b<".repeat(n)),
        ];
        let started = std::time::Instant::now();
        for source in &sources {
            let mut reader = Reader::new(None);
            let shown: String = reader
                .inline(source, 0)
                .into_iter()
                .map(|segment| segment.text)
                .collect();
            // All of it stays as text, but for the last opener, which the
            // closer at the end can turn into a real (empty) link.
            assert!(
                source.starts_with(&shown[..shown.len() - 8]),
                "{}",
                &source[..8]
            );
            assert!(shown.len() + 8 >= source.len(), "{}", &source[..8]);
        }
        // Each took seconds before, in a release build; all six take well
        // under one here.
        assert!(started.elapsed() < std::time::Duration::from_secs(20));
    }

    #[test]
    fn the_bracket_table_agrees_with_the_search() {
        let text = r"[a [b] `]` \] c] [d [e] ] ] [f";
        let pairs = bracket_pairs(text);
        for (open, _) in text.match_indices('[') {
            // An escaped or coded bracket is never asked about.
            if open == 0 || open == 3 || open == 18 || open == 21 || open == 29 {
                assert_eq!(
                    pairs.get(&open).copied(),
                    closing_bracket(text, open),
                    "{open}"
                );
            }
        }
        let mut brackets = Brackets::new(text);
        brackets.left = 0;
        assert_eq!(brackets.closing(text, 0), closing_bracket(text, 0));
        assert_eq!(brackets.closing(text, 29), None);
    }

    #[test]
    fn links_with_brackets_in_their_addresses_still_read() {
        let mut reader = Reader::new(None);
        let segs = reader.inline("[a](x(y)z) [b](<p q>) [c](d (title))", 0);
        let text: String = segs.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(text, "a b c");
        assert!(segs.iter().filter(|s| s.f.link != 0).count() == 3);
    }
}
