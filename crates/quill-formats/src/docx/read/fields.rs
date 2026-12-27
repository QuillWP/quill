//! Fields: which Quill keeps as its own, which keep their text, and
//! citations and bibliographies.

use super::runs::{flush, insert_object};
use super::{Part, Reader, descendant};
use crate::report as notes;
use crate::xml::Element;
use quill_core::para::{Mark, Paragraph, chars};
use quill_core::props::{CharProps, StyleId};

/// Where we are inside complex fields: text between "begin" and
/// "separate" is the field code (skipped); between "separate" and "end" is
/// the result (kept).
#[derive(Default)]
pub(super) struct FieldState {
    pub(super) depth: u32,
    pub(super) showing: u32,
    /// The outermost field's instruction, as read so far.
    pub(super) instr: String,
    /// The outermost field is a page number, date or time: Quill keeps it
    /// as that field's character and drops the stored result.
    pub(super) known: Option<char>,
    /// The known field's character has been written.
    pub(super) placed: bool,
    /// The outermost field is locked (w:fldLock): Word doesn't update it.
    pub(super) locked: bool,
    /// The outermost field has a stored result.
    pub(super) separated: bool,
    /// The outermost field is a hyperlink: its number, for the runs of
    /// its result.
    pub(super) link: u32,
    /// The outermost field is a citation or bibliography of Zotero's: its
    /// code's number, for the runs of its result.
    pub(super) zotero: u32,
    /// A field directly inside a hyperlink's result (a page number in a
    /// link, as Word nests them): its instruction, whether it is one Quill
    /// keeps as its own character, and whether it is locked or has a
    /// stored result.
    pub(super) inner: String,
    pub(super) inner_known: Option<char>,
    pub(super) inner_locked: bool,
    pub(super) inner_separated: bool,
    /// The outermost field is a CITATION Quill keeps: the citation's id.
    pub(super) cite: Option<u32>,
    /// The outermost field is an index or contents entry Quill also wrote
    /// as its own hidden text (quill:inText), so it is skipped.
    pub(super) entry_in_text: bool,
    /// The outermost field began in this paragraph and is a TOC.
    pub(super) contents: bool,
    /// The outermost field is kept as marked text (see `keeps_field`).
    pub(super) foreign: bool,
}

/// A field starting (w:fldChar begin).
pub(super) fn field_begin(x: &Element, field: &mut FieldState) {
    field.depth += 1;
    if field.depth == 2 && field.link != 0 && field.showing == 1 {
        field.inner.clear();
        field.inner_known = None;
        field.inner_separated = false;
        field.inner_locked = x
            .attr("fldLock")
            .is_some_and(|v| v == "1" || v == "true" || v == "on");
    }
    if field.depth == 1 {
        field.instr.clear();
        field.cite = None;
        field.known = None;
        field.placed = false;
        field.separated = false;
        field.entry_in_text = x.attr("inText") == Some("1");
        field.foreign = false;
        field.locked = x
            .attr("fldLock")
            .is_some_and(|v| v == "1" || v == "true" || v == "on");
    }
}

impl Reader<'_, '_> {
    /// The end of a field's instruction and the start of its stored result
    /// (w:fldChar separate): decides what the field becomes.
    pub(super) fn field_separate(
        &mut self,
        p: &mut Paragraph,
        chp: &mut CharProps,
        text: &mut String,
        field: &mut FieldState,
    ) {
        if field.depth == 1 {
            field.separated = true;
            field.contents = field
                .instr
                .split_whitespace()
                .next()
                .is_some_and(|w| w.eq_ignore_ascii_case("TOC"));
            self.in_contents |= field.contents;
            // A locked field keeps the result Word stored.
            field.known = known_field(&field.instr).filter(|_| !field.locked);
            field.link = hyperlink_field(&field.instr).map_or(0, quill_core::link::intern);
            field.cite = if field.link == 0 && field.known.is_none() {
                self.citation_for(&field.instr)
            } else {
                None
            };
            if let Some(id) = field.cite {
                flush(p, text, *chp);
                insert_object(p, chars::CITATION, id, *chp);
            }
            field.zotero = self.zotero_field(&field.instr);
            if field.zotero != 0 {
                flush(p, text, *chp);
                chp.zotero = field.zotero;
                self.zotero_open = field.zotero;
            } else if field.link != 0 {
                chp.link = field.link;
            } else if field.known.is_none() && field.cite.is_none() {
                let instr = field.instr.clone();
                if self.keeps_field(&instr) {
                    flush(p, text, *chp);
                    self.mark_field_start(p, *chp, &instr, field.locked);
                    field.foreign = true;
                } else {
                    self.note_field(&instr);
                }
            }
        }
        if let Some(c) = field.known.filter(|_| !field.placed) {
            text.push(c);
            field.placed = true;
        }
        if field.depth == 2 && field.link != 0 && field.showing == 1 {
            field.inner_separated = true;
            field.inner_known = known_field(&field.inner).filter(|_| !field.inner_locked);
            text.extend(field.inner_known);
        }
        field.showing = field.depth;
    }

    /// A field ending (w:fldChar end). A field with no stored result
    /// becomes what Quill makes of its instruction here.
    pub(super) fn field_end(
        &mut self,
        p: &mut Paragraph,
        chp: &mut CharProps,
        text: &mut String,
        field: &mut FieldState,
    ) {
        // A TOC usually ends paragraphs after it began, where this
        // paragraph's state has no field open.
        if field.depth == 0 || (field.depth == 1 && field.contents) {
            self.in_contents = false;
            field.contents = false;
        }
        // The end of a table of contents or index that began in an earlier
        // paragraph.
        if field.depth == 0 && self.foreign_depth > 0 {
            flush(p, text, *chp);
            self.mark_field_end(p, *chp);
        }
        // So does a bibliography of Zotero's.
        if field.depth == 0 && self.zotero_open != 0 || field.depth == 1 && field.zotero != 0 {
            flush(p, text, *chp);
            chp.zotero = 0;
            field.zotero = 0;
            self.zotero_open = 0;
        }
        if field.depth == 1 && field.foreign {
            flush(p, text, *chp);
            self.mark_field_end(p, *chp);
            field.foreign = false;
        }
        if field.depth == 1 {
            // An index entry becomes Quill's hidden entry, unless Quill
            // wrote that hidden text beside the field itself.
            if let Some(entry) = crate::docx::write::marked_entry(&field.instr) {
                if !field.entry_in_text {
                    flush(p, text, *chp);
                    let at = p.len();
                    p.insert(
                        at,
                        &entry,
                        CharProps {
                            hidden: true,
                            ..*chp
                        },
                    );
                }
            // A field with no stored result.
            } else if let Some(c) = field_kind(&field.instr).filter(|_| !field.separated) {
                text.push(c);
            } else if let Some(id) = self.citation_for(&field.instr).filter(|_| !field.separated) {
                flush(p, text, *chp);
                insert_object(p, chars::CITATION, id, *chp);
            } else if !field.separated {
                let instr = field.instr.clone();
                self.note_field(&instr);
                text.push_str(&button_text(&instr).unwrap_or_default());
            }
            field.known = None;
            field.cite = None;
            if field.link != 0 {
                // The result's text so far is the link's.
                flush(p, text, *chp);
                field.link = 0;
                chp.link = 0;
            }
        }
        if field.depth == 2 && field.link != 0 {
            if !field.inner_separated {
                text.extend(field_kind(&field.inner));
            }
            field.inner_known = None;
        }
        field.depth = field.depth.saturating_sub(1);
        field.showing = field.showing.min(field.depth);
    }
}

/// A table of contents Word made that Quill can update when asked.
fn updatable_toc(start: &quill_core::contents::EntrySpan) -> bool {
    start.flags != "locked" && quill_core::word_toc::WordToc::parse(&start.text).is_some()
}

/// An INDEX field with no switches, the one Quill writes for its own
/// index. One with switches (a separator, a leader, columns) is Word's own
/// layout, which Quill keeps as it was written.
fn is_bare_index(instr: &str) -> bool {
    let mut words = instr.split_whitespace();
    words
        .next()
        .is_some_and(|w| w.eq_ignore_ascii_case("INDEX"))
        && words.next().is_none()
}

/// The link a HYPERLINK field instruction makes, as Word writes it:
/// `HYPERLINK "address" \l "place" \t "_blank"`. None for other fields
/// and for links to a place in this document (only `\l`).
pub(crate) fn hyperlink_field(instr: &str) -> Option<quill_core::Link> {
    let mut words = field_words(instr).into_iter();
    if !words.next()?.eq_ignore_ascii_case("HYPERLINK") {
        return None;
    }
    let (mut url, mut place, mut new_window) = (String::new(), String::new(), false);
    while let Some(w) = words.next() {
        match w.as_str() {
            "\\l" => place = words.next().unwrap_or_default(),
            "\\t" => new_window = words.next().is_some_and(|t| t == "_blank"),
            "\\o" | "\\s" => {
                words.next();
            }
            "\\m" | "\\n" | "\\h" => {}
            _ if url.is_empty() => url = w,
            _ => {}
        }
    }
    if url.is_empty() {
        return None;
    }
    if !place.is_empty() {
        url = format!("{url}#{place}");
    }
    Some(quill_core::Link {
        new_window,
        ..quill_core::Link::new(&url)
    })
}

/// A field instruction's words, with quoted ones unquoted and Word's
/// doubled backslashes in them undone.
fn field_words(instr: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = instr.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        let mut w = String::new();
        if c == '"' {
            chars.next();
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' if matches!(chars.peek(), Some('\\' | '"')) => {
                        w.extend(chars.next());
                    }
                    _ => w.push(c),
                }
            }
        } else {
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                w.push(c);
                chars.next();
            }
        }
        out.push(w);
    }
    out
}

/// The Quill field a field instruction stands for: page, date or time,
/// however Word shows it.
pub(super) fn field_kind(instr: &str) -> Option<char> {
    match instr
        .split_whitespace()
        .next()?
        .to_ascii_uppercase()
        .as_str()
    {
        "PAGE" => Some(chars::FIELD_PAGE),
        "NUMPAGES" => Some(chars::FIELD_PAGES),
        "DATE" => Some(chars::FIELD_DATE),
        "TIME" => Some(chars::FIELD_TIME),
        _ => None,
    }
}

/// The Quill field a field becomes: a page number, or a date or time Word
/// shows the way Quill does. A date or time Word shows some other way,
/// "21 October 2026" say, keeps the text Word stored for it instead.
pub(crate) fn known_field(instr: &str) -> Option<char> {
    let c = field_kind(instr)?;
    let words = field_words(instr);
    // The picture can follow \@ with or without a space between.
    let picture = words.iter().position(|w| w.starts_with("\\@")).map(|i| {
        match words[i][2..].trim_matches('"') {
            "" => words.get(i + 1).cloned().unwrap_or_default(),
            p => p.to_string(),
        }
    });
    let shown_as_quill = match (c, picture) {
        (_, None) | (chars::FIELD_PAGE | chars::FIELD_PAGES, _) => true,
        (chars::FIELD_DATE, Some(p)) => p == "M/d/yy",
        (_, Some(p)) => p.eq_ignore_ascii_case("h:mm am/pm"),
    };
    shown_as_quill.then_some(c)
}

/// The text a MACROBUTTON or GOTOBUTTON field shows, which Word keeps in
/// the instruction after the macro or bookmark name rather than in a result.
pub(crate) fn button_text(instr: &str) -> Option<String> {
    let (name, rest) = instr.trim_start().split_once(char::is_whitespace)?;
    if !["MACROBUTTON", "GOTOBUTTON"].contains(&name.to_ascii_uppercase().as_str()) {
        return None;
    }
    let (_, shown) = rest.trim_start().split_once(char::is_whitespace)?;
    Some(shown.trim().to_string()).filter(|s| !s.is_empty())
}

/// The brackets ruby guide text goes in: full width beside Chinese,
/// Japanese or Korean.
pub(crate) fn ruby_brackets(guide: &str) -> (&'static str, &'static str) {
    let cjk = guide.chars().any(|c| {
        matches!(c as u32, 0x3040..=0x30FF | 0x3100..=0x312F | 0x3400..=0x9FFF | 0xAC00..=0xD7AF)
    });
    if cjk {
        ("\u{FF08}", "\u{FF09}")
    } else {
        ("(", ")")
    }
}

/// Mark the run of Bibliography-style paragraphs at the start of `paras` as
/// the generated entries, for a bibliography Word wrote as a bare
/// BIBLIOGRAPHY field with no content control round it. Unmarked, Quill
/// would know the entries only by matching their text against its own, and
/// Word's wording differs, so saving would drop the field.
fn mark_field_entries(paras: &mut [Paragraph], style: Option<StyleId>) {
    let is_entry =
        |p: &Paragraph| !p.pap.in_table && p.mark == Mark::Paragraph && Some(p.pap.style) == style;
    for p in paras.iter_mut().take_while(|p| is_entry(p)) {
        p.bibliography_entry = true;
    }
}

impl Reader<'_, '_> {
    /// The number of the Zotero code in `instr`, or 0: Quill keeps
    /// Zotero's fields in the main text and in notes.
    pub(super) fn zotero_field(&self, instr: &str) -> u32 {
        if !matches!(self.part, Part::Main | Part::Note) {
            return 0;
        }
        crate::docx::zotero::field_code(instr)
    }

    /// A field Quill keeps as its current text.
    /// A new citation for a CITATION field instruction, if the file's
    /// sources have the one it names.
    pub(super) fn citation_for(&mut self, instr: &str) -> Option<u32> {
        if !self.citing || self.part != Part::Main {
            return None;
        }
        let c = crate::docx::sources::parse_citation(instr)?;
        let known = c
            .entries
            .first()
            .is_some_and(|e| self.doc.source(&e.tag).is_some());
        if !known || self.doc.citations.len() >= quill_core::limits::MAX_CITATIONS {
            return None;
        }
        let id = self.doc.citations.keys().max().map_or(1, |m| m + 1);
        self.doc.citations.insert(id, c);
        Some(id)
    }

    /// The bibliography the file has, as Quill's options for it: the heading
    /// just above its entries is its title. Word's lists every source, not
    /// only the cited ones.
    pub(super) fn read_bibliography_options(&mut self) {
        let doc = &mut self.doc;
        let paras = &doc.main.paras;
        let entry = doc.styles.find("bibliography");
        let Some(first) = paras
            .iter()
            .position(|p| p.bibliography_entry)
            .or_else(|| paras.iter().position(|p| Some(p.pap.style) == entry))
        else {
            return;
        };
        if !paras.iter().any(|p| p.bibliography_entry) {
            mark_field_entries(&mut doc.main.paras[first..], entry);
        }
        let paras = &doc.main.paras;
        let title = first
            .checked_sub(1)
            .map(|i| &paras[i])
            .filter(|h| {
                doc.styles.heading_level(h.pap.style).is_some()
                    || doc.styles.find("bibliography heading") == Some(h.pap.style)
            })
            .map(quill_core::contents::visible_text)
            .unwrap_or_default();
        doc.props.bibliography = Some(quill_core::sources::BibliographyOptions {
            title,
            cited_only: false,
        });
    }

    /// Adopts fields that match a whole Quill-generated section. Other
    /// generated fields keep their original instruction for DOCX saves.
    pub(super) fn settle_generated_fields(&mut self) {
        let toc = self.doc.existing_toc();
        let index = self.doc.existing_index_with_field();
        let mut drop = Vec::new();
        let mut left = false;
        for pair in quill_core::contents::field_pairs(&self.doc.main.paras) {
            let (para, start, m) = (pair.first, pair.start, pair.end);
            let name = start.text.split_whitespace().next().unwrap_or_default();
            let covers = |r: &std::ops::Range<usize>| {
                start.flags != "locked"
                    && para == r.start
                    && start.start == 0
                    && pair.last + 1 == r.end
                    && m.end == self.doc.main.paras[pair.last].len()
            };
            let toc_options = (name == "TOC" && toc.as_ref().is_some_and(covers))
                .then(|| crate::docx::write::toc_options(&start.text))
                .flatten();
            if let Some(options) = toc_options {
                self.doc.props.live_toc = Some(options);
            }
            if toc_options.is_some()
                || (is_bare_index(&start.text) && index.as_ref().is_some_and(covers))
            {
                drop.push((para, start.start, start.end));
                drop.push((pair.last, m.start, m.end));
            } else if name == "INDEX" || (name == "TOC" && !updatable_toc(&start)) {
                left = true;
            }
        }
        drop.sort_unstable();
        for (para, start, end) in drop.into_iter().rev() {
            self.doc.main.paras[para].remove(start, end);
        }
        if left {
            self.report.note(notes::CONTENTS_FOR_WORD);
        }
    }

    /// Whether a field made in another program is kept as marked text, so
    /// that a save writes it as the field again: a table of contents or
    /// index (which Word updates) and a sequence number (a caption's).
    pub(super) fn keeps_field(&self, instr: &str) -> bool {
        let first = instr.split_whitespace().next().unwrap_or_default();
        ["TOC", "INDEX", "SEQ"]
            .iter()
            .any(|k| first.eq_ignore_ascii_case(k))
            && !instr.contains(';')
    }

    /// The hidden mark for the start of a kept field's result.
    pub(super) fn mark_field_start(
        &mut self,
        p: &mut Paragraph,
        chp: CharProps,
        instr: &str,
        locked: bool,
    ) {
        let name_end = instr.trim_start().find(char::is_whitespace);
        let trimmed = instr.trim();
        let instr = match name_end {
            Some(_) => {
                let (name, rest) = trimmed
                    .split_once(char::is_whitespace)
                    .unwrap_or((trimmed, ""));
                format!("{} {}", name.to_ascii_uppercase(), rest.trim_start())
            }
            None => trimmed.to_ascii_uppercase(),
        };
        let at = p.len();
        p.insert(
            at,
            &quill_core::contents::field_start_marker(&instr, locked),
            CharProps {
                hidden: true,
                field_marker: true,
                link: 0,
                ..chp
            },
        );
        self.foreign_depth += 1;
    }

    /// The hidden mark for the end of a kept field's result.
    pub(super) fn mark_field_end(&mut self, p: &mut Paragraph, chp: CharProps) {
        let at = p.len();
        p.insert(
            at,
            quill_core::contents::FIELD_END_MARKER,
            CharProps {
                hidden: true,
                field_marker: true,
                link: 0,
                ..chp
            },
        );
        self.foreign_depth -= 1;
    }

    pub(super) fn note_field(&mut self, instr: &str) {
        if crate::docx::write::marked_entry(instr).is_some() {
            return;
        }
        let first = instr.split_whitespace().next().unwrap_or_default();
        if self.citing && first.eq_ignore_ascii_case("BIBLIOGRAPHY") {
            self.saw_bibliography |= self.part == Part::Main;
            return;
        }
        let name = instr.split_whitespace().next().unwrap_or_default();
        let what = match name.to_ascii_uppercase().as_str() {
            "" => return,
            "HYPERLINK" => notes::HYPERLINKS,
            "TOC" | "INDEX" => notes::GENERATED_INDEXES,
            _ => notes::FIELDS,
        };
        self.report.note(what);
    }

    /// Reports content controls which lose their behaviour on import.
    pub(super) fn note_control(&mut self, sdt: &Element) {
        // The controls around citations and the bibliography are kept.
        if self.citing
            && sdt.child("sdtPr").is_some_and(|pr| {
                pr.child("citation").is_some()
                    || pr.child("bibliography").is_some()
                    || descendant(pr, "docPartGallery")
                        .and_then(|g| g.attr("val"))
                        .is_some_and(|g| g == "Bibliographies")
            })
        {
            return;
        }
        let gallery = descendant(sdt, "docPartGallery").and_then(|g| g.attr("val"));
        // A gallery is only a wrapper. The field inside it reports its
        // own status, and a manual contents list has no field to lose.
        if gallery.is_none() {
            self.report.note(notes::CONTROLS);
        }
    }
}
