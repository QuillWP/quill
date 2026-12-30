//! Shared, deterministic helpers for document exports.

use quill_core::para::Paragraph;
use quill_core::props::{BorderLine, BorderStyle};
use quill_core::table::Row;

pub fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if c < ' ' && !matches!(c, '\n' | '\t' | '\r') => {}
            '\u{fffe}' | '\u{ffff}' => {}
            c => out.push(c),
        }
    }
    out
}

/// `escape` for an XML attribute value. A reader turns a newline, tab or
/// return written as it is inside an attribute into a space, so they are
/// written as character references, which it keeps.
pub fn escape_attr(text: &str) -> String {
    escape(text)
        .replace('\r', "&#13;")
        .replace('\n', "&#10;")
        .replace('\t', "&#9;")
}

/// A border line's width and style as CSS writes them, "0.5pt solid", which
/// OpenDocument does too. None for no line.
pub fn border_shape(line: &BorderLine) -> Option<String> {
    let style = match line.style {
        BorderStyle::None => return None,
        BorderStyle::Dotted => "dotted",
        BorderStyle::Dashed => "dashed",
        BorderStyle::Hairline | BorderStyle::Single | BorderStyle::Thick => "solid",
        _ => "double",
    };
    // As thick as Quill draws it: its own width, or its style's. A double
    // line's is the whole of it, two strokes and the gap.
    let points = (line.points() * 100.0).round() / 100.0;
    Some(format!("{points}pt {style}"))
}

pub fn points(twips: i32) -> String {
    // Keep twips exact without locale-dependent formatting.
    let mut s = format!("{:.2}", twips as f64 / 20.);
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    s
}

pub enum Block<'a> {
    Paragraph(&'a Paragraph),
    Table(Vec<Row>),
}

/// The paragraphs of a story, or of a cell that is `level` tables deep, as
/// paragraphs and the tables made by those deeper. Row indexes are into
/// `paras`.
pub fn blocks_at(paras: &[Paragraph], level: u8) -> Vec<Block<'_>> {
    let mut result = Vec::new();
    let mut i = 0;
    while i < paras.len() {
        if paras[i].pap.level() > level
            && let Some(row) = quill_core::table::row_at_level(paras, i, level + 1)
        {
            let mut rows = vec![row];
            i = rows.last().unwrap().end + 1;
            while let Some(row) = quill_core::table::row_at_level(paras, i, level + 1) {
                i = row.end + 1;
                rows.push(row);
            }
            result.push(Block::Table(rows));
        } else {
            result.push(Block::Paragraph(&paras[i]));
            i += 1;
        }
    }
    result
}

pub fn base64(data: &[u8]) -> String {
    const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for b in data.chunks(3) {
        let n = ((b[0] as u32) << 16)
            | ((b.get(1).copied().unwrap_or(0) as u32) << 8)
            | b.get(2).copied().unwrap_or(0) as u32;
        for shift in [18, 12] {
            out.push(ABC[((n >> shift) & 63) as usize] as char);
        }
        out.push(if b.len() > 1 {
            ABC[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if b.len() > 2 {
            ABC[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// An annotation's paragraphs as another program keeps them: without the
/// space Quill keeps between the annotation's mark and its text, which
/// Word and LibreOffice would show as part of the text. The mark itself
/// stays for each writer to write in its own way. A space in another
/// format than the one the readers put back (`comments::space_format`) is
/// the comment's own text, as in a comment from Word, so it stays.
pub fn annotation_paras(paras: &[Paragraph]) -> Vec<Paragraph> {
    let mut out = paras.to_vec();
    if let Some(first) = out.first_mut() {
        let mark = quill_core::para::chars::ANNOTATION;
        let at = mark.len_utf8();
        if first.text.starts_with(mark)
            && first.text[at..].starts_with(' ')
            // Text of its own that starts with a space keeps both, since
            // one alone reads back as the space after the mark.
            && !first.text[at + 1..].starts_with(' ')
            && first.chp_of_char(at) == crate::comments::space_format(first)
        {
            first.remove(at, at + 1);
        }
    }
    out
}
