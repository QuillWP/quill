//! Markdown export: what Markdown can say of a document. Headings become
//! `#` lines, bold, italic, strikethrough and links their marks, typed
//! bullets and numbers list items, a ruled left edge a quote, shaded
//! Courier paragraphs a fenced code block, and tables GitHub-style tables.
//! Underline, superscript and subscript use the HTML tags renderers
//! accept. Pictures are copied into a folder beside the file and named where
//! they stand; where there is nowhere to put files (`write`, with no file)
//! they go at the end as reference definitions holding the picture itself. A picture the
//! document only links to on the web stays a link.

use super::is_mono;
use super::read::{
    CODE_FILL, LIST_INDENT, QUOTE_GAP, QUOTE_INDENT, bare_address, can_come_before_address,
    is_remote, linked_picture_alt, one_line, percent_encode, starts_address,
};
use crate::export::{Block, base64, blocks_at};
use quill_core::Document;
use quill_core::para::{Mark, Paragraph, chars};
use quill_core::props::{Align, BorderStyle, CharProps, Underline};
use std::collections::HashSet;

/// The Markdown for `doc`, with every tracked change taken as accepted and
/// its pictures held in the text itself.
pub fn write(doc: &Document) -> String {
    write_to(doc, None).0
}

/// A picture saved beside the Markdown: its file name and its bytes.
pub struct PictureFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// The Markdown for `doc` with its pictures named as files in the folder
/// `folder` beside it, and those files. The caller writes the folder.
pub fn write_with_pictures(doc: &Document, folder: &str) -> (String, Vec<PictureFile>) {
    write_to(doc, Some(folder))
}

fn write_to(doc: &Document, folder: Option<&str>) -> (String, Vec<PictureFile>) {
    let marked = with_list_marks(doc);
    let doc = &*marked;
    let accepted;
    let paras = if quill_core::tracking::any_changes(&doc.main.paras) {
        accepted = quill_core::tracking::accepted(&doc.main.paras);
        &accepted
    } else {
        &doc.main.paras
    };
    let (chunks, images) = used_chunks(doc, folder, paras);
    let mut out = assemble(&chunks);
    keep_first_rule(&mut out, &chunks);
    let files = write_pictures(doc, &images, folder, &mut out);
    out.push('\n');
    (out, files)
}

/// A rule at the very top with a "---" or "..." line further down would read
/// as a YAML header in many programs, with everything between as its text, so
/// that rule is written "***".
fn keep_first_rule(out: &mut String, chunks: &[Chunk]) {
    if chunks.first().is_some_and(|c| c.text == "---")
        && out
            .lines()
            .skip(1)
            .any(|l| matches!(l.trim_end(), "---" | "..."))
        && let Some(rest) = out.strip_prefix("---")
    {
        *out = format!("***{rest}");
    }
}

/// Every block written into a chunk, less the items that say nothing, and
/// the pictures in them. An item's depth and its mark depend on the items
/// before it, so when some are left out the rest are written again as if
/// those had never been there. Leaving one out can leave the item around it
/// with nothing in it, so this goes on until every item is used.
fn used_chunks(
    doc: &Document,
    folder: Option<&str>,
    paras: &[Paragraph],
) -> (Vec<Chunk>, Vec<u32>) {
    let mut left_out = HashSet::new();
    loop {
        let mut w = Writer {
            doc,
            images: Vec::new(),
            folder: folder.map(str::to_string),
            lists: Vec::new(),
            path: Vec::new(),
        };
        let chunks = collect_chunks(&mut w, paras, &left_out);
        let unused = unused_items(&chunks);
        if unused.is_empty() {
            return (chunks, w.images);
        }
        left_out.extend(unused);
    }
}

/// Write every block into a chunk, in order, but for the paragraphs in
/// `left_out`, named by their place among the blocks.
fn collect_chunks(
    w: &mut Writer<'_>,
    paras: &[Paragraph],
    left_out: &HashSet<usize>,
) -> Vec<Chunk> {
    let mut chunks: Vec<Chunk> = Vec::new();
    let blocks = blocks_at(paras, 0);
    // The paragraph just before, if nothing was written for it.
    let mut silent: Option<&Paragraph> = None;
    let mut i = 0;
    while i < blocks.len() {
        let before = silent.take();
        match &blocks[i] {
            Block::Paragraph(p) if left_out.contains(&i) => silent = Some(p),
            Block::Table(rows) => {
                let text = w.table(rows, paras);
                w.go_to_table(table_indent(rows, paras), before);
                chunks.push(Chunk {
                    kind: Kind::Lines,
                    ..Chunk::other(text, w.path.clone())
                });
            }
            Block::Paragraph(p) => {
                // The block of code this paragraph starts: the code
                // paragraphs after it in the same quote and list item, up to
                // the one with space after it, which ends a block as the
                // reader makes one. Two blocks in a row stay two, as they
                // read back.
                if w.is_code(p) {
                    let mut lines = Vec::new();
                    let quote = quote_depth(p);
                    let items = w.items_around(p);
                    while let Some(Block::Paragraph(c)) = blocks.get(i)
                        && w.is_code(c)
                        && quote_depth(c) == quote
                        && w.items_around(c) == items
                    {
                        lines.extend(w.code_lines(c));
                        i += 1;
                        if c.pap.after > 0 {
                            break;
                        }
                    }
                    w.go_on_in(quote, items);
                    let text = fenced(&lines, chunks.is_empty());
                    chunks.push(Chunk {
                        kind: Kind::Lines,
                        ..Chunk::other(text, w.path.clone())
                    });
                    continue;
                }
                if let Some(chunk) = w.paragraph(p) {
                    chunks.push(Chunk { block: i, ..chunk });
                } else {
                    silent = Some(p);
                }
            }
        }
        i += 1;
    }
    chunks
}

/// The blocks of the items that hold only their mark and have nothing set in
/// them after them. Decided from the end, since what comes next may be an
/// empty item that is left out itself ("1. 2." is an item holding an empty
/// one).
fn unused_items(chunks: &[Chunk]) -> Vec<usize> {
    let mut unused = Vec::new();
    let mut next: Option<&Chunk> = None;
    let mut next_used = false;
    for chunk in chunks.iter().rev() {
        let used = !chunk.is_only_mark() || (next_used && next.is_some_and(|n| n.is_in(chunk)));
        if !used {
            unused.push(chunk.block);
        }
        next = Some(chunk);
        next_used = used;
    }
    unused
}

/// The text of the kept chunks, with their quotes, list columns and the
/// blank lines between them.
fn assemble(chunks: &[Chunk]) -> String {
    let mut out = String::new();
    for (k, chunk) in chunks.iter().enumerate() {
        let prefix = line_prefix(&chunk.path);
        // An item with only its mark says nothing unless what comes next is
        // in it, to be written beside the mark: a paragraph that goes on in
        // it (a quote that starts the item) or a list inside it.
        if let Some(item) = k.checked_sub(1).map(|j| &chunks[j])
            && item.is_only_mark()
            && chunk.is_in(item)
        {
            // A list inside starts at its usual column ("-   - a"), so the
            // items under it, written at their usual columns, stay in it.
            // So does a block of code or a table, whose other lines are
            // written there.
            let pad = match (&chunk.kind, &item.kind) {
                (Kind::Item { .. } | Kind::Lines, Kind::Item { width, .. }) => {
                    width.saturating_sub(item.text.len()).max(1)
                }
                _ => 1,
            };
            out.push_str(&" ".repeat(pad));
            out.push_str(&line_prefix(&chunk.path[item.path.len() + 1..]));
            // "- ---" is a rule and no item.
            if chunk.text == "---" {
                out.push_str("***");
                continue;
            }
        } else {
            if k > 0 {
                append_separator(&mut out, written_as(chunks, k - 1), chunk);
            }
            out.push_str(&prefix);
        }
        append_lines(&mut out, chunk, &prefix);
    }
    out
}

/// The chunk that chunk `k` reads back as. A paragraph written on the line of
/// the empty item before it is that item's own text, unless it is a quote.
fn written_as(chunks: &[Chunk], k: usize) -> &Chunk {
    if matches!(chunks[k].kind, Kind::Other)
        && let Some(item) = k.checked_sub(1).map(|j| &chunks[j])
        && item.is_only_mark()
        && chunks[k].path == item.inside()
    {
        return item;
    }
    &chunks[k]
}

/// The blank line and quote marks between two chunks, or none between two
/// items of the same list.
fn append_separator(out: &mut String, prev: &Chunk, chunk: &Chunk) {
    let before = prev.inside();
    let shared = before
        .iter()
        .zip(&chunk.path)
        .take_while(|(a, b)| a == b)
        .count();
    let tight = match (&prev.kind, &chunk.kind) {
        (
            Kind::Item { ordered: a, .. },
            Kind::Item {
                ordered: b,
                needs_gap,
                ..
            },
        ) => {
            a == b
                && !(items_in(&chunk.path) > items_in(&prev.path) && *needs_gap)
                && outer_quotes(&prev.path) == outer_quotes(&chunk.path)
                // Without a blank line after a quote, "2. b" would go on in
                // its last paragraph.
                && prev.path.get(shared) != Some(&Container::Quote)
        }
        _ => false,
    };
    out.push('\n');
    if !tight {
        out.push_str(line_prefix(&chunk.path[..shared]).trim_end());
        out.push('\n');
    }
}

/// Write a chunk's lines, the first where the text written so far ends and
/// each other one after what the chunk is in.
fn append_lines(out: &mut String, chunk: &Chunk, prefix: &str) {
    let hang = match chunk.kind {
        Kind::Item { width, .. } => " ".repeat(width),
        Kind::Lines | Kind::Other => String::new(),
    };
    for (n, line) in chunk.text.split('\n').enumerate() {
        if n == 0 {
            out.push_str(line);
        } else if line.is_empty() {
            out.push('\n');
            out.push_str(prefix.trim_end());
        } else {
            out.push('\n');
            out.push_str(prefix);
            out.push_str(&hang);
            out.push_str(line);
        }
    }
}

/// The picture files to save beside the Markdown, or with no folder the
/// picture definitions appended to `out`; returns the files.
fn write_pictures(
    doc: &Document,
    images: &[u32],
    folder: Option<&str>,
    out: &mut String,
) -> Vec<PictureFile> {
    let mut files = Vec::new();
    if folder.is_some() {
        for (n, id) in images.iter().enumerate() {
            if let Some(pic) = doc.picture(*id) {
                files.push(PictureFile {
                    name: picture_name(n, pic),
                    bytes: pic.data.to_vec(),
                });
            }
        }
    } else if !images.is_empty() {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        for (n, id) in images.iter().enumerate() {
            if let Some(pic) = doc.picture(*id) {
                if n > 0 {
                    out.push('\n');
                }
                out.push_str(&format!(
                    "[img{}]: data:{};base64,{}",
                    n + 1,
                    pic.format.mime(),
                    base64(&pic.data)
                ));
            }
        }
    }
    files
}

/// The file name of the `n`th picture (from 0) written.
fn picture_name(n: usize, pic: &quill_core::Picture) -> String {
    // New bytes get a new name, so preparing a save never changes the
    // pictures referenced by the Markdown file still on disk.
    format!(
        "image{}-{:08x}.{}",
        n + 1,
        crate::zip::crc32(&pic.data),
        pic.format.extension()
    )
}

/// The paragraph's runs, with a link's text taken line by line: marks end at
/// a line break, so each line of it is a link by itself when read back. The
/// spaces around a line are apart from it, as they go outside the marks. A
/// web address in underlined text is apart too, without the underline: it
/// becomes a link when it is opened, and a link is underlined anyway.
fn spans(
    p: &Paragraph,
    table: bool,
    is_code: impl Fn(&CharProps) -> bool,
) -> Vec<(usize, CharProps)> {
    let space = |c: char| c.is_whitespace() && c != chars::NONBREAKING_SPACE;
    let mut out = Vec::with_capacity(p.runs.len());
    let mut start = 0;
    // The look of the run before, if it is underlined text: with the same
    // look there is no mark between the two.
    let marks = |c: &CharProps| (c.bold, c.italic, c.strike, c.script, c.position);
    let mut under = None;
    for run in &p.runs {
        let text = &p.text[start..start + run.len];
        start += run.len;
        if run.chp.link == 0 {
            if run.chp.underline == Underline::None || is_code(&run.chp) {
                out.push((run.len, run.chp));
            } else {
                let joined = under == Some(marks(&run.chp));
                let before = p.text[..start - run.len].chars().next_back();
                let mut from = 0;
                for (a, b) in addresses(text, before.filter(|_| joined), table) {
                    let mut plain = run.chp;
                    plain.underline = Underline::None;
                    out.push((a - from, run.chp));
                    out.push((b - a, plain));
                    from = b;
                }
                out.push((run.len - from, run.chp));
            }
            under = (run.chp.underline != Underline::None).then(|| marks(&run.chp));
            continue;
        }
        under = None;
        for line in text.split_inclusive(chars::LINE_BREAK) {
            let before = line.len() - line.trim_start_matches(space).len();
            let after = line[before..].trim_end_matches(space).len();
            for len in [before, after, line.len() - before - after] {
                if len > 0 {
                    out.push((len, run.chp));
                }
            }
        }
    }
    out
}

/// Where the web addresses in `text` are that Markdown would make links of.
/// `prev` is the character before it.
fn addresses(text: &str, mut prev: Option<char>, table: bool) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut end = 0;
    for (i, c) in text.char_indices() {
        if i < end {
            continue;
        }
        let rest = &text[i..];
        if can_come_before_address(prev) && starts_address(rest) {
            let word = rest.split(char::is_whitespace).next().unwrap_or(rest);
            if let Some((_, shown, _)) = bare_address(&escape(word, false, table))
                && word.starts_with(&shown)
            {
                end = i + shown.len();
                found.push((i, end));
            }
        }
        prev = Some(c);
    }
    found
}

/// Whether a link's text is just its address, which Markdown readers make a
/// link by themselves, so it is written bare. The address is read from
/// the text as it is written, with its escapes, as a reader sees it.
fn shows_its_address(text: &str, link: u32) -> bool {
    let written = escape(text, false, false);
    link != 0
        && bare_address(&written).is_some_and(|(taken, shown, url)| {
            taken == written.len() && shown == text && url == quill_core::link::url(link)
        })
}

/// How many levels of quote a paragraph is in: the gap between its rule
/// and its text says.
fn quote_depth(p: &Paragraph) -> u8 {
    let left = p.pap.borders.left;
    if left.style == BorderStyle::None {
        0
    } else {
        (left.space / QUOTE_GAP).clamp(1, 8) as u8
    }
}

/// What a block of Markdown can be in.
#[derive(Clone, Copy, PartialEq)]
enum Container {
    Quote,
    /// A list item, with how far what is in it is set in.
    Item(usize),
}

/// The marks and spaces before each line of what is in `path`.
fn line_prefix(path: &[Container]) -> String {
    path.iter()
        .map(|c| match c {
            Container::Quote => "> ".to_string(),
            Container::Item(width) => " ".repeat(*width),
        })
        .collect()
}

fn items_in(path: &[Container]) -> usize {
    path.iter().filter(|c| **c != Container::Quote).count()
}

/// How far a table is set in, by its first row.
fn table_indent(rows: &[quill_core::table::Row], paras: &[Paragraph]) -> i32 {
    rows.first()
        .and_then(|row| paras[row.end].row.as_ref())
        .filter(|row| row.align == Align::Left)
        .map_or(0, |row| row.indent)
}

/// How many list levels `at` twips is set in.
fn level(at: i32) -> usize {
    ((at.max(0) + LIST_INDENT / 2) / LIST_INDENT) as usize
}

/// How many quotes `path` starts with, before any item.
fn outer_quotes(path: &[Container]) -> usize {
    path.iter().take_while(|c| **c == Container::Quote).count()
}

enum Kind {
    /// A list item.
    Item {
        /// How far what is in it is set in past its mark's start.
        width: usize,
        ordered: bool,
        /// A numbered item that is not 1, which cannot start a list right
        /// after a line of text without a blank line.
        needs_gap: bool,
        /// Only the mark: its text is the paragraph after it (a quote that
        /// starts the item), written on the same line.
        empty: bool,
    },
    /// A block of code or a table, whose lines keep their places.
    Lines,
    Other,
}

struct Chunk {
    /// The place among the blocks of the list item this is.
    block: usize,
    text: String,
    /// The quotes and list items it is in, outermost first.
    path: Vec<Container>,
    kind: Kind,
}

impl Chunk {
    fn other(text: String, path: Vec<Container>) -> Chunk {
        Chunk {
            block: 0,
            text,
            path,
            kind: Kind::Other,
        }
    }

    /// The path of what is in this item, or beside this block.
    fn inside(&self) -> Vec<Container> {
        let mut path = self.path.clone();
        if let Kind::Item { width, .. } = self.kind {
            path.push(Container::Item(width));
        }
        path
    }

    fn is_only_mark(&self) -> bool {
        matches!(self.kind, Kind::Item { empty: true, .. })
    }

    /// Whether this, the chunk right after `item`, is in it.
    fn is_in(&self, item: &Chunk) -> bool {
        self.path.starts_with(&item.inside())
    }
}

/// Lines of code as a fenced block. A YAML header kept from a file's
/// start goes back without a fence, unless it would not read as one again.
fn fenced(lines: &[String], first: bool) -> String {
    if first
        && lines.len() >= 2
        && lines[0].trim_end() == "---"
        && !lines[1].trim().is_empty()
        && !lines[1..lines.len() - 1]
            .iter()
            .any(|l| matches!(l.trim_end(), "---" | "..."))
        && matches!(lines[lines.len() - 1].trim_end(), "---" | "...")
    {
        return lines.join("\n");
    }
    let longest = lines
        .iter()
        .map(|l| {
            let t = l.trim_start();
            t.len() - t.trim_start_matches('`').len()
        })
        .max()
        .unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    let mut out = format!("{fence}\n");
    for line in lines {
        out.push_str(line);
        out.push('\n');
    }
    out.push_str(&fence);
    out
}

/// `doc` with each list item's mark written at the start of its main-text
/// paragraph, as the writer below turns into a Markdown list item: a
/// bullet, or the item's number with a dot or ")" after it. Markdown has no
/// letters or outline numbers, so those items go as their number alone.
/// Other stories get their numbers as text.
fn with_list_marks(doc: &Document) -> std::borrow::Cow<'_, Document> {
    if doc.styles.numbering.lists.is_empty() {
        return std::borrow::Cow::Borrowed(doc);
    }
    let labels = quill_core::numbering::labels(&doc.styles.numbering, &doc.main.paras);
    let marks: Vec<Option<String>> = doc
        .main
        .paras
        .iter()
        .zip(labels)
        .map(|(p, label)| {
            let (r, label) = p.pap.list.zip(label)?;
            Some(if doc.is_bulleted(r) {
                "\u{2022}".to_string()
            } else if label.text.ends_with(')') {
                format!("{})", label.number)
            } else {
                format!("{}.", label.number)
            })
        })
        .collect();
    let mut out = doc.clone();
    for (p, mark) in out.main.paras.iter_mut().zip(marks) {
        if let Some(mark) = mark {
            let chp = p.chp_at(0);
            p.insert(0, &format!("{mark}\t"), chp);
        }
        p.pap.list = None;
    }
    std::borrow::Cow::Owned(out.with_list_numbers_as_text().into_owned())
}

/// The bullet or number a paragraph starts with, and whether it counts.
pub(super) fn list_label(text: &str) -> Option<(bool, String)> {
    let (head, _) = text.split_once('\t')?;
    if head.contains(chars::LINE_BREAK) {
        return None;
    }
    // Control characters are not written, so they do not keep a mark from
    // being one: the text reads back without them.
    let head: String = head.chars().filter(|c| !c.is_control()).collect();
    let head = head.as_str();
    if matches!(
        head,
        "\u{2022}"
            | "\u{25E6}"
            | "\u{25AA}"
            | "\u{25CB}"
            | "\u{25A0}"
            | "\u{00B7}"
            | "-"
            | "*"
            | "\u{2013}"
    ) {
        return Some((false, "-".into()));
    }
    let digits = head.strip_suffix(['.', ')'])?;
    (!digits.is_empty() && digits.len() <= 9 && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| (true, head.to_string()))
}

/// What can be told of a run's look, apart from what its style gives.
#[derive(Clone, Copy, PartialEq, Default)]
struct Look {
    bold: bool,
    italic: bool,
    strike: bool,
    under: bool,
    sup: bool,
    sub: bool,
    link: u32,
}

#[derive(Clone, Copy, PartialEq)]
enum Mk {
    Link(u32),
    Bold,
    Italic,
    Strike,
    Under,
    Sup,
    Sub,
}

impl Look {
    fn marks(&self) -> Vec<Mk> {
        let mut m = Vec::new();
        if self.link != 0 {
            m.push(Mk::Link(self.link));
        }
        for (on, mk) in [
            (self.bold, Mk::Bold),
            (self.italic, Mk::Italic),
            (self.strike, Mk::Strike),
            (self.under, Mk::Under),
            (self.sup, Mk::Sup),
            (self.sub, Mk::Sub),
        ] {
            if on {
                m.push(mk);
            }
        }
        m
    }
}

fn open_mark(m: Mk) -> &'static str {
    match m {
        Mk::Link(_) => "[",
        Mk::Bold => "**",
        Mk::Italic => "*",
        Mk::Strike => "~~",
        Mk::Under => "<u>",
        Mk::Sup => "<sup>",
        Mk::Sub => "<sub>",
    }
}

fn close_mark(m: Mk) -> String {
    match m {
        // The address is written by `Inline::close`.
        Mk::Link(_) => "]".into(),
        Mk::Bold => "**".into(),
        Mk::Italic => "*".into(),
        Mk::Strike => "~~".into(),
        Mk::Under => "</u>".into(),
        Mk::Sup => "</sup>".into(),
        Mk::Sub => "</sub>".into(),
    }
}

/// A link's address as Markdown writes it: in angle brackets when it has
/// spaces or parentheses that would end it early. A "<" cannot stand in
/// either form, so it is always written as %3C; deciding on the brackets
/// after that means the address written is one that is written the same
/// way again.
fn destination(url: &str) -> String {
    let depth_ok = {
        let mut depth = 0i32;
        let mut ok = true;
        for c in url.chars() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    ok &= depth >= 0;
                }
                _ => {}
            }
        }
        ok && depth == 0
    };
    // A backslash before punctuation would be read as an escape.
    // Control characters can stand in neither form either, so they are
    // written as %XX too (tabs and line ends included).
    let escaped = url.replace('\\', "\\\\").replace('<', "%3C");
    let mut url = String::with_capacity(escaped.len());
    for c in escaped.chars() {
        if c.is_control() {
            percent_encode(c, &mut url);
        } else {
            url.push(c);
        }
    }
    if url.is_empty() || url.contains(char::is_whitespace) || !depth_ok {
        format!("<{}>", url.replace('>', "%3E"))
    } else {
        url
    }
}

/// The HTML tag for a mark Markdown writes with "*" or "~".
fn mark_tag(m: Mk) -> &'static str {
    match m {
        Mk::Bold => "strong",
        Mk::Italic => "em",
        Mk::Strike => "s",
        _ => "",
    }
}

fn first_char(text: Option<&str>) -> char {
    text.and_then(|t| t.chars().next()).unwrap_or(' ')
}

fn code_span(text: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in text.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat(longest + 1);
    let pad = text.starts_with('`')
        || text.ends_with('`')
        || (text.starts_with(' ') && text.ends_with(' ') && !text.trim().is_empty());
    if pad {
        format!("{fence} {text} {fence}")
    } else {
        format!("{fence}{text}{fence}")
    }
}

/// The longest name or number of an entity, with its "#".
const MAX_ENTITY: usize = 10;

/// Whether `rest` (after an &) reads as an entity such as `amp;` or `#9;`.
fn entity_like(rest: &[char]) -> bool {
    let body = rest.strip_prefix(&['#']).unwrap_or(rest);
    let name = body
        .iter()
        .take(MAX_ENTITY + 1)
        .take_while(|c| c.is_ascii_alphanumeric())
        .count();
    name > 0 && name <= MAX_ENTITY && body.get(name) == Some(&';')
}

/// Text of one word with the characters Markdown would take for marks
/// escaped. `line_start` also escapes what would make a line a heading,
/// quote, list or rule.
fn escape(word: &str, line_start: bool, table: bool) -> String {
    let cs: Vec<char> = word.chars().collect();
    let mut out = String::with_capacity(word.len());
    for (i, &c) in cs.iter().enumerate() {
        // Control characters are not written, so they are not beside it.
        let shown = |c: &&char| !c.is_control() || c.is_whitespace();
        let prev = cs[..i].iter().rev().find(shown).copied();
        let next = cs[i + 1..].iter().find(shown).copied();
        match c {
            '\\' | '`' | '*' | '[' | ']' | '<' | '~' => {
                out.push('\\');
                out.push(c);
            }
            '_' if prev.is_some_and(char::is_alphanumeric)
                && next.is_some_and(char::is_alphanumeric) =>
            {
                out.push(c)
            }
            '_' => out.push_str("\\_"),
            '|' if table => out.push_str("\\|"),
            '&' if entity_like(&cs[i + 1..]) => out.push_str("\\&"),
            '#' | '>' | '+' | '-' | '=' | '|' if line_start && i == 0 => {
                out.push('\\');
                out.push(c);
            }
            '.' | ')'
                if line_start && i > 0 && i <= 9 && cs[..i].iter().all(char::is_ascii_digit) =>
            {
                out.push('\\');
                out.push(c);
            }
            '\u{00A0}' => out.push_str("&nbsp;"),
            '\u{00AD}' => out.push_str("&shy;"),
            '\u{2011}' => out.push_str("&#8209;"),
            c => out.push(c),
        }
    }
    out
}

/// A heading's text with any "#" it ends in kept: after a space, Markdown
/// takes them for the end of the heading's mark and drops them.
fn keep_last_hashes(mut text: String) -> String {
    let at = text.trim_end_matches('#').len();
    if at < text.len() && text[..at].ends_with(char::is_whitespace) {
        text.insert(at, '\\');
    }
    text
}

/// Inline text being written: marks open in `stack`, and white space held
/// back until the next word shows whether a mark closes before it (a mark
/// can't end after a space).
struct Inline {
    s: String,
    ws: String,
    stack: Vec<Mk>,
    /// Where in `s` each mark in `stack` was written.
    starts: Vec<usize>,
    /// The open marks written as HTML tags (see `open`).
    html: Vec<Mk>,
    /// Where the last mark closed ends in `s`.
    closed: usize,
    table: bool,
    heading: bool,
    /// The code span written last: where it starts in `s`, and its text,
    /// while nothing has been written after it.
    code: Option<(usize, String)>,
}

impl Inline {
    /// Whether the next word starts a line: held-back spaces there are
    /// dropped when they are written (`flush_ws`), and only a tab, kept
    /// as "&#9;", stands before it.
    fn at_line_start(&self) -> bool {
        !self.ws.contains('\t') && (self.s.is_empty() || self.s.ends_with('\n'))
    }

    fn flush_ws(&mut self) {
        if self.s.is_empty() || self.s.ends_with('\n') {
            // Markdown drops a line's leading white space; a tab is kept
            // as a character.
            self.ws.retain(|c| c == '\t');
            self.ws = self.ws.replace('\t', "&#9;");
        }
        let ws = std::mem::take(&mut self.ws);
        self.s.push_str(&ws);
    }

    /// Change the open marks to `want`, closing any that no longer apply
    /// (and those opened after them) before the held-back space.
    /// `next` is the first character to be written after the marks.
    fn switch(&mut self, want: &[Mk], next: char) {
        if let Some(bad) = self.stack.iter().position(|m| !want.contains(m)) {
            while self.stack.len() > bad {
                let m = self.stack.pop().expect("longer than bad");
                let at = self.starts.pop().unwrap_or(0);
                let after = self.ws.chars().next().unwrap_or(next);
                self.close(m, at, after);
            }
        }
        self.flush_ws();
        let new: Vec<Mk> = want
            .iter()
            .filter(|m| !self.stack.contains(m))
            .copied()
            .collect();
        for (k, &m) in new.iter().enumerate() {
            // What comes after this mark is the next one to open, unless
            // the two read as one run ("***").
            let run = open_mark(m).chars().next();
            let next = new[k + 1..]
                .iter()
                .find_map(|&n| open_mark(n).chars().next().filter(|c| Some(*c) != run))
                .unwrap_or(next);
            self.starts.push(self.s.len());
            self.open(m, next);
            self.stack.push(m);
        }
    }

    fn word(&mut self, text: &str, look: Look, mono: bool) {
        let want = look.marks();
        let line_start = self.at_line_start() && !self.table;
        let escaped = (!mono).then(|| escape(text, line_start && want.is_empty(), self.table));
        self.switch(
            &want,
            if mono {
                '`'
            } else {
                first_char(escaped.as_deref())
            },
        );
        if mono {
            // Two code spans side by side read back as one with a run of
            // backticks in it, so a span right after another (code split
            // by a page break, or by a change Markdown does not keep)
            // joins it.
            let joined = match self.code.take() {
                Some((at, before)) if self.s.len() == at + code_span(&before).len() => {
                    self.s.truncate(at);
                    before + text
                }
                _ => text.to_string(),
            };
            let at = self.s.len();
            self.s.push_str(&code_span(&joined));
            self.code = Some((at, joined));
        } else {
            let at = self.s.len();
            self.s.push_str(escaped.as_deref().unwrap_or_default());
            self.split_entity(at);
        }
    }

    fn space(&mut self, c: char) {
        if self.s.is_empty() && self.stack.is_empty() && !self.table {
            // Leading space means nothing in Markdown.
            if c != '\t' {
                return;
            }
        }
        self.ws.push(c);
    }

    /// Whether the word being written holds a web address, which would
    /// take a "*" or "~" beside it as part of itself.
    fn in_address(&self) -> bool {
        let word = self.s.rsplit(char::is_whitespace).next().unwrap_or("");
        let lower = word.to_ascii_lowercase();
        ["http://", "https://", "www."]
            .iter()
            .any(|scheme| lower.contains(scheme))
    }

    /// The address of link `id`. In a table a "|" in it would end the cell.
    fn destination(&self, id: u32) -> String {
        let to = destination(&quill_core::link::url(id));
        if self.table {
            to.replace('|', "\\|")
        } else {
            to
        }
    }

    /// If the text written from `at` on makes an entity with an "&" before
    /// it ("&a" and then ";"), escape the "&".
    fn split_entity(&mut self, at: usize) {
        let in_entity = |c: &char| c.is_ascii_alphanumeric() || *c == '#';
        let before = self.s[..at].chars().rev().take(MAX_ENTITY + 1);
        let amp = at - before.take_while(in_entity).count();
        let Some(text) = self.s[..amp].strip_suffix('&') else {
            return;
        };
        let escapes = text.len() - text.trim_end_matches('\\').len();
        let rest: Vec<char> = self.s[amp..].chars().take(MAX_ENTITY + 2).collect();
        if escapes % 2 == 0 && entity_like(&rest) {
            self.s.insert(amp - 1, '\\');
        }
    }

    /// Open `m`. A "*" or "~" mark right after one that just closed with
    /// the same character would run into it, and Markdown would read the
    /// two runs as one ("***" closing bold italic, then "*" opening
    /// italic, reads as "****"), so it is written as its HTML tag instead.
    /// So is a mark that Markdown would not read as opening: one followed
    /// by punctuation (`next`) right after a letter or digit.
    fn open(&mut self, m: Mk, next: char) {
        let mark = open_mark(m);
        // A "!" just before a link's "[" would make it a picture.
        if matches!(m, Mk::Link(_)) && self.s.ends_with('!') {
            self.s.insert(self.s.len() - 1, '\\');
        }
        let tag = mark_tag(m);
        let first = mark.chars().next();
        let after_close = self.s.len() == self.closed && self.closed > 0;
        let prev = self.s.chars().next_back().unwrap_or(' ');
        let cannot_open = next.is_whitespace()
            || (super::read::is_punct(next)
                && !prev.is_whitespace()
                && !super::read::is_punct(prev));
        // A web address in the text before it would take the mark's "*" as
        // part of itself; a tag ends it.
        let cannot_open = cannot_open || self.in_address();
        let runs_on = after_close && first.is_some_and(|c| self.s.ends_with(c));
        if !tag.is_empty() && (runs_on || cannot_open) {
            self.s.push_str(&format!("<{tag}>"));
            self.html.push(m);
        } else {
            self.s.push_str(mark);
        }
    }

    /// Write the "*" or "~" mark `m` that opened at `at` as its HTML tag.
    fn make_tag(&mut self, m: Mk, at: usize) {
        let old = open_mark(m).len();
        let new = format!("<{}>", mark_tag(m));
        self.s.replace_range(at..at + old, &new);
        if let Some((code_at, _)) = &mut self.code
            && *code_at > at
        {
            *code_at = *code_at - old + new.len();
        }
    }

    /// Close `m`, which was written at `at`, the way it was opened. `next`
    /// is the character that comes after. A "*" or "~" mark that follows
    /// punctuation and goes before a letter or digit would not read as
    /// closing, so it is rewritten, opening included, as its HTML tag.
    fn close(&mut self, m: Mk, at: usize, next: char) {
        // The run this joins ("***" closing bold and italic) is judged by
        // what is before all of it.
        let run = open_mark(m).chars().next().unwrap_or('*');
        let prev = self
            .s
            .trim_end_matches(run)
            .chars()
            .next_back()
            .unwrap_or(' ');
        let tag = mark_tag(m);
        let is_html = self.html.contains(&m);
        let runs_into = !next.is_whitespace()
            && ((super::read::is_punct(prev) && !super::read::is_punct(next)) || self.in_address());
        if !tag.is_empty() && !is_html && runs_into {
            self.make_tag(m, at);
            // A mark that opened right before this one now has the tag's
            // "<" after it. After a letter it does not open then, so it
            // becomes a tag too.
            let mut inner = at;
            for k in (0..self.stack.len()).rev() {
                let (outer, start) = (self.stack[k], self.starts[k]);
                let before = self.s[..start].chars().next_back().unwrap_or(' ');
                if mark_tag(outer).is_empty()
                    || self.html.contains(&outer)
                    || start + open_mark(outer).len() != inner
                {
                    break;
                }
                inner = start;
                if !before.is_whitespace() && !super::read::is_punct(before) {
                    self.make_tag(outer, start);
                    self.html.push(outer);
                }
            }
            self.s.push_str(&format!("</{tag}>"));
            self.closed = self.s.len();
            return;
        }
        if let Some(k) = self.html.iter().position(|&h| h == m) {
            self.html.remove(k);
            let tag = match m {
                Mk::Bold => "strong",
                Mk::Italic => "em",
                _ => "s",
            };
            self.s.push_str(&format!("</{tag}>"));
        } else {
            self.s.push_str(&close_mark(m));
            if let Mk::Link(id) = m {
                let to = self.destination(id);
                self.s.push_str(&format!("({to})"));
            }
        }
        self.closed = self.s.len();
    }

    fn line_break(&mut self) {
        // A heading is one line, so a break in it is a space like any other.
        if self.heading {
            self.ws.push(' ');
            return;
        }
        // The marks end before a break and start again after it: a mark
        // can't close right after the break's own characters.
        while let Some(m) = self.stack.pop() {
            let at = self.starts.pop().unwrap_or(0);
            self.close(m, at, ' ');
        }
        if self.table {
            // Spaces alone on a line mean nothing.
            if self.s.is_empty() || self.s.ends_with("<br>") {
                self.ws.clear();
            }
            self.flush_ws();
            self.s.push_str("<br>");
        } else if !self.s.is_empty() && !self.s.ends_with('\n') {
            self.ws.clear();
            self.s.push_str("\\\n");
        }
    }

    fn finish(mut self) -> String {
        while let Some(m) = self.stack.pop() {
            let at = self.starts.pop().unwrap_or(0);
            self.close(m, at, ' ');
        }
        let mut s = self.s;
        // A "<br>" that is text is written "\\<br>".
        let is_break = |s: &str| {
            s.strip_suffix("<br>")
                .is_some_and(|b| (b.len() - b.trim_end_matches('\\').len()) % 2 == 0)
        };
        while s.ends_with("\\\n") || self.table && is_break(&s) {
            let cut = if s.ends_with("<br>") { 4 } else { 2 };
            s.truncate(s.len() - cut);
        }
        s
    }
}

struct Writer<'a> {
    doc: &'a Document,
    /// Pictures written so far, by object id, one for each picture with
    /// different bytes; `[imgN]` is its place + 1.
    images: Vec<u32>,
    /// The folder the pictures are saved in, beside the Markdown, if they
    /// are saved as files.
    folder: Option<String>,
    /// The list open at each depth of the list being written: what it is in,
    /// and if it is numbered, the last number written and whether its mark
    /// is `)`. In Markdown an item goes on the list before it at its depth
    /// when the mark is the same, and takes the next number whatever it
    /// says, so an item whose number is not the next starts a new list with
    /// the other mark.
    lists: Vec<OpenList>,
    /// The quotes and list items that what comes next can go on in. An
    /// item's width is usually 4, but what is in an item has to start past
    /// its mark, and "100. " takes 5.
    path: Vec<Container>,
}

type OpenList = (Vec<Container>, Option<LastNumber>);

/// The last number written in a list.
#[derive(Clone, Copy)]
struct LastNumber {
    number: u64,
    /// The mark after it in the document: '.' or ')'.
    own: char,
    /// The mark written.
    mark: char,
}

impl Writer<'_> {
    fn mono(&self, chp: &CharProps) -> bool {
        is_mono(self.doc.font_name(chp.font))
    }

    fn is_code(&self, p: &Paragraph) -> bool {
        p.pap.shading_color == Some(CODE_FILL)
            && p.mark == Mark::Paragraph
            && self.mono(&p.chp_at(0))
    }

    fn code_lines(&self, p: &Paragraph) -> Vec<String> {
        p.text
            .replace(chars::LINE_BREAK, "\n")
            .split('\n')
            .map(str::to_string)
            .collect()
    }

    /// The paragraph's text from byte `from` as Markdown, its look judged
    /// against `base`.
    fn inline(
        &mut self,
        p: &Paragraph,
        from: usize,
        base: &CharProps,
        table: bool,
        heading: bool,
    ) -> String {
        let mut out = Inline {
            s: String::new(),
            ws: String::new(),
            stack: Vec::new(),
            starts: Vec::new(),
            html: Vec::new(),
            closed: 0,
            table,
            heading,
            code: None,
        };
        // The word being read, and its look. A word goes on from one run to
        // the next when they look the same, as it does when read back.
        let mut word = String::new();
        let mut word_look = (Look::default(), false);
        let flush = |out: &mut Inline, word: &mut String, (look, mono): (Look, bool)| {
            if !word.is_empty() {
                out.word(word, look, mono);
                word.clear();
            }
        };
        let mut start = 0;
        let doc = self.doc;
        let base_mono = self.mono(base);
        let is_code = |chp: &CharProps| is_mono(doc.font_name(chp.font)) && !base_mono;
        for (len, chp) in spans(p, table, is_code) {
            let end = start + len;
            let from_here = from.max(start);
            if from_here >= end {
                start = end;
                continue;
            }
            let look = Look {
                bold: chp.bold && !base.bold,
                italic: chp.italic && !base.italic,
                strike: chp.strike && !base.strike,
                under: chp.underline != Underline::None
                    && base.underline == Underline::None
                    && chp.link == 0,
                sup: (chp.script == quill_core::Script::Super
                    || (chp.script == quill_core::Script::None && chp.position > base.position))
                    && base.script != quill_core::Script::Super
                    && chp.object == 0,
                sub: (chp.script == quill_core::Script::Sub
                    || (chp.script == quill_core::Script::None && chp.position < base.position))
                    && base.script != quill_core::Script::Sub
                    && chp.object == 0,
                link: if shows_its_address(&p.text[from_here..end], chp.link) {
                    0
                } else {
                    chp.link
                },
            };
            let mono = is_code(&chp);
            if (look, mono) != word_look {
                flush(&mut out, &mut word, word_look);
                word_look = (look, mono);
            }
            // A picture on the web, kept as a link: written as the picture
            // reference it came from.
            if chp.link != 0
                && let Some(alt) = linked_picture_alt(&p.text[from_here..end])
                && is_remote(&quill_core::link::url(chp.link))
            {
                flush(&mut out, &mut word, word_look);
                out.switch(&Look { link: 0, ..look }.marks(), '!');
                out.s.push_str(&format!(
                    "![{}]({})",
                    escape(&one_line(alt), false, table),
                    out.destination(chp.link)
                ));
                start = end;
                continue;
            }
            for c in p.text[from_here..end].chars() {
                match c {
                    chars::LINE_BREAK => {
                        flush(&mut out, &mut word, word_look);
                        out.line_break();
                    }
                    chars::OBJECT => {
                        flush(&mut out, &mut word, word_look);
                        if let Some(pic) = self.doc.exported_picture(chp.object) {
                            // Pictures with the same bytes are one file, as
                            // they are one picture when the file is opened.
                            let same = |id: &u32| {
                                *id == chp.object
                                    || self.doc.picture(*id).is_some_and(|other| {
                                        other.format == pic.format && other.data == pic.data
                                    })
                            };
                            let n = match self.images.iter().position(same) {
                                Some(n) => n,
                                None => {
                                    self.images.push(chp.object);
                                    self.images.len() - 1
                                }
                            };
                            out.switch(&look.marks(), '!');
                            match (&self.folder, self.doc.picture(chp.object)) {
                                (Some(folder), Some(pic)) => {
                                    let path = format!("{folder}/{}", picture_name(n, pic));
                                    out.s
                                        .push_str(&format!("![Picture]({})", destination(&path)));
                                }
                                _ => out.s.push_str(&format!("![Picture][img{}]", n + 1)),
                            }
                        }
                    }
                    chars::PAGE_BREAK
                    | chars::COLUMN_BREAK
                    | chars::FIELD_PAGE
                    | chars::FIELD_PAGES
                    | chars::FIELD_DATE
                    | chars::FIELD_TIME
                    | chars::FOOTNOTE
                    // Written as nothing, so the text on either side stays
                    // one word, as it reads back.
                    | chars::ANNOTATION => {}
                    c if c.is_whitespace() && c != chars::NONBREAKING_SPACE && !mono => {
                        flush(&mut out, &mut word, word_look);
                        out.space(c);
                    }
                    // Code keeps its spaces; a tab in it is one.
                    c if c.is_whitespace() && c.is_control() => word.push(' '),
                    c if c.is_control() => {}
                    c => word.push(c),
                }
            }
            start = end;
        }
        flush(&mut out, &mut word, word_look);
        out.finish().trim_end().to_string()
    }

    /// A heading's line, or None for one with no text: nothing is written
    /// for it, so it ends no list.
    fn heading(&mut self, p: &Paragraph, base: &CharProps, level: u8) -> Option<String> {
        let text = self.inline(p, 0, base, false, true);
        (!text.is_empty()).then(|| {
            let mark = "#".repeat(level.min(6) as usize);
            format!("{mark} {}", keep_last_hashes(text))
        })
    }

    /// The part of `path` that something in `quotes` quotes and `items` list
    /// items can go on in.
    fn shared_path(&self, quotes: usize, items: usize) -> &[Container] {
        let (mut q, mut i) = (0, 0);
        let end = self
            .path
            .iter()
            .position(|c| {
                match c {
                    Container::Quote => q += 1,
                    Container::Item(_) => i += 1,
                }
                q > quotes || i > items
            })
            .unwrap_or(self.path.len());
        &self.path[..end]
    }

    /// Make `path` the place for something in `quotes` quotes and at most
    /// `items` of the items open now. The lists deeper than that end.
    fn go_to(&mut self, quotes: u8, items: usize) {
        let quotes = quotes as usize;
        let mut path = self.shared_path(quotes, items).to_vec();
        let open = path.len() - items_in(&path);
        path.extend(std::iter::repeat_n(Container::Quote, quotes - open));
        self.path = path;
    }

    /// How many of the list items open now `p` is in. A paragraph set in
    /// under a list item before it belongs to it. A heading's own style can
    /// set it in, which does not count.
    fn items_around(&self, p: &Paragraph) -> usize {
        let styles = &self.doc.styles;
        let (left, first) = match styles.heading_level(p.pap.style) {
            Some(_) => {
                let pap = &styles.get(p.pap.style).pap;
                (pap.left, pap.first)
            }
            None => (0, 0),
        };
        let quote = quote_depth(p);
        let items = level(p.pap.left - left - quote as i32 * QUOTE_INDENT);
        if p.pap.first == first && items_in(self.shared_path(quote as usize, items)) == items {
            items
        } else {
            0
        }
    }

    /// Make `path` the place for a block, not an item itself, that goes on
    /// in `items` of the items open now. The lists inside those end.
    fn go_on_in(&mut self, quotes: u8, items: usize) {
        self.go_to(quotes, items);
        self.lists.truncate(items);
    }

    /// Make `path` the place for a table set in by `indent`: in the quotes
    /// and items open now whose text starts there. `before` is the paragraph
    /// just before it if that wrote nothing. The line down its left says the
    /// table is in a quote, which a table cannot show.
    fn go_to_table(&mut self, indent: i32, before: Option<&Paragraph>) {
        let quotes = before.map_or(0, quote_depth);
        let past = indent - quotes as i32 * QUOTE_INDENT;
        if quotes > 0 && past > -LIST_INDENT / 2 {
            let items = level(past);
            if items_in(self.shared_path(quotes as usize, items)) == items {
                self.go_on_in(quotes, items);
                return;
            }
        }
        let mut at = 0;
        let mut depth = 0;
        for (k, container) in self.path.iter().enumerate() {
            at += match container {
                Container::Quote => QUOTE_INDENT,
                Container::Item(_) => LIST_INDENT,
            };
            if level(at) == level(indent) {
                depth = k + 1;
            }
        }
        self.path.truncate(depth);
        self.lists.truncate(items_in(&self.path));
    }

    /// A list item with its mark: whether it is numbered, and its label.
    /// `wanted` is how deep its indent puts it.
    fn item(
        &mut self,
        p: &Paragraph,
        base: &CharProps,
        wanted: usize,
        (ordered, mut label): (bool, String),
    ) -> Chunk {
        let from = p.text.find('\t').map_or(0, |t| t + 1);
        self.go_to(quote_depth(p), wanted);
        let path = self.path.clone();
        let depth = items_in(&path);
        // The lists deeper than this item end with it, and so does the one
        // at its depth if that is not in the same quotes.
        self.lists.truncate(depth + 1);
        self.lists.resize(depth + 1, OpenList::default());
        let open = &mut self.lists[depth];
        if open.0 != path {
            *open = (path.clone(), None);
        }
        open.1 =
            if ordered {
                let own = if label.ends_with(')') { ')' } else { '.' };
                let number: u64 = label.trim_end_matches(own).parse().unwrap_or(1);
                let mark =
                    match open.1 {
                        Some(last) if last.number.checked_add(1) == Some(number) => {
                            if last.own == own { last.mark } else { own }
                        }
                        Some(last) if last.mark == own => {
                            if own == '.' {
                                ')'
                            } else {
                                '.'
                            }
                        }
                        _ => own,
                    };
                label.pop();
                label.push(mark);
                Some(LastNumber { number, own, mark })
            } else {
                None
            };
        let text = self.inline(p, from, base, false, false);
        let width = (label.len() + 1).max(4);
        self.path.push(Container::Item(width));
        let needs_gap = ordered && !(label.starts_with("1.") || label.starts_with("1)"));
        // An item with no text of its own is only its mark; the paragraph
        // after it, if it goes on in the item, is written on the same line
        // (see `assemble`), and if none does it is left out.
        let empty = text.is_empty();
        Chunk {
            block: 0,
            text: if empty {
                label
            } else {
                format!("{label} {text}")
            },
            path,
            kind: Kind::Item {
                width,
                ordered,
                needs_gap,
                empty,
            },
        }
    }

    /// One paragraph as a chunk, or None when it holds nothing Markdown
    /// can show.
    fn paragraph(&mut self, p: &Paragraph) -> Option<Chunk> {
        let doc = self.doc;
        let style = doc.styles.get(p.pap.style);
        let quote = quote_depth(p);
        let rule = p.text.trim().is_empty()
            && p.pap.borders.bottom.style != BorderStyle::None
            && p.pap.borders.top.style == BorderStyle::None;
        if rule {
            self.go_on_in(quote, self.items_around(p));
            return Some(Chunk::other("---".into(), self.path.clone()));
        }
        if let Some(level) = doc.styles.heading_level(p.pap.style) {
            let heading = self.heading(p, &style.chp, level)?;
            self.go_on_in(quote, self.items_around(p));
            return Some(Chunk::other(heading, self.path.clone()));
        }
        let base = style.chp;
        let left = p.pap.left - quote as i32 * QUOTE_INDENT;
        if let Some(label) = list_label(&p.text) {
            return Some(self.item(p, &base, level(left + p.pap.first), label));
        }
        let text = self.inline(p, 0, &base, false, false);
        if text.is_empty() {
            return None;
        }
        self.go_on_in(quote, self.items_around(p));
        Some(Chunk::other(text, self.path.clone()))
    }

    fn table(&mut self, rows: &[quill_core::table::Row], paras: &[Paragraph]) -> String {
        let columns = rows.iter().map(|r| r.cells.len()).max().unwrap_or(0).max(1);
        let mut lines = Vec::new();
        let mut align = vec![Align::Left; columns];
        for (r, row) in rows.iter().enumerate() {
            let mut cells = Vec::new();
            for (c, &(a, b)) in row.cells.iter().enumerate() {
                let mut parts = Vec::new();
                for (k, p) in paras[a..=b].iter().enumerate() {
                    if p.mark == Mark::RowEnd {
                        continue;
                    }
                    if r == 0 && k == 0 {
                        align[c] = p.pap.align;
                    }
                    let mut base = self.doc.styles.get(p.pap.style).chp;
                    // A header row is bold already.
                    base.bold |= r == 0;
                    let text = self.inline(p, 0, &base, true, false);
                    if !text.is_empty() {
                        parts.push(text);
                    }
                }
                cells.push(parts.join("<br>"));
            }
            cells.resize(columns, String::new());
            lines.push(format!("| {} |", cells.join(" | ")));
            if r == 0 {
                let rule: Vec<&str> = align
                    .iter()
                    .map(|a| match a {
                        Align::Center => ":---:",
                        Align::Right => "---:",
                        _ => "---",
                    })
                    .collect();
                lines.push(format!("| {} |", rule.join(" | ")));
            }
        }
        lines.join("\n")
    }
}
