//! Zotero's citations and bibliographies. A run's `CharProps::zotero` names
//! an entry here.
//!
//! Zotero writes a citation as text plus a code: the works it cites, in
//! Zotero's own notation, which Quill keeps and gives back without reading.
//! The text is ordinary text in the document, so it wraps, mixes italics
//! and goes out in every format like any other. Its runs hold the number of
//! the code, which is kept once in a table shared by all open documents, as
//! links are (see `crate::link`). A code never changes once it has a number,
//! so Undo and Copy need nothing beyond the runs themselves.
//!
//! These are apart from Quill's own citations (`crate::sources`), which
//! Quill formats itself.

use crate::document::{Document, DocumentProps, StoryId};
use crate::para::{Mark, Paragraph, chars};
use crate::revision;
use crate::shared_table::{self, Entries, SharedTable};
use crate::story::Position;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

mod edit;
pub use edit::{FieldText, Look, Piece, PlaceError};

/// The longest code kept. One holds a citation's works with their
/// abstracts, a few thousand bytes each.
pub const MAX_CODE_BYTES: usize = 1 << 20;
/// The most codes one process remembers, and the most memory they use.
/// Zotero replaces a code when a citation changes, and Undo may need the
/// old one, so the table only grows.
const MAX_CODES: usize = 1_000_000;
const MAX_TABLE_BYTES: usize = 256 << 20;
/// The longest document data (Zotero's style and preferences) kept.
pub const MAX_DATA_BYTES: usize = 64 << 10;

#[derive(Default)]
struct Table {
    codes: Vec<Arc<str>>,
    ids: HashMap<Arc<str>, u32>,
    bytes: usize,
}

impl Table {
    /// Add `code` unless a limit would be passed; 0 (no field) if so.
    fn add(&mut self, code: &str) -> u32 {
        if self.codes.len() >= MAX_CODES || self.bytes + code.len() > MAX_TABLE_BYTES {
            return 0;
        }
        let code: Arc<str> = code.into();
        self.bytes += code.len();
        self.codes.push(code.clone());
        let id = self.codes.len() as u32;
        self.ids.insert(code, id);
        id
    }
}

impl Entries for Table {
    fn count(&self) -> usize {
        self.codes.len()
    }

    fn truncate(&mut self, len: usize) {
        if len >= self.codes.len() {
            return;
        }
        for code in self.codes.drain(len..) {
            self.ids.remove(&code);
            self.bytes -= code.len();
        }
    }
}

static TABLE: SharedTable<Table> = SharedTable::new(&OWN_CALLS);

thread_local! {
    /// Calls to `intern` on this thread.
    static OWN_CALLS: Cell<u64> = const { Cell::new(0) };
}

/// The number for `code`, adding it to the table if it is new. 0 means "no
/// field": it comes back for an empty code and past the limits.
pub fn intern(code: &str) -> u32 {
    if code.is_empty() || code.len() > MAX_CODE_BYTES {
        return 0;
    }
    TABLE.find_or_add(code, |t, code| t.ids.get(*code).copied(), Table::add)
}

/// The code numbered `id`, or None for 0 and numbers never handed out.
pub fn code(id: u32) -> Option<Arc<str>> {
    let i = (id as usize).checked_sub(1)?;
    TABLE.read().codes.get(i).cloned()
}

/// Where the table stood, so the codes of a file Quill then refuses can be
/// taken out again (`rollback`). It stays on the thread that made it.
#[derive(Debug)]
pub struct Checkpoint(shared_table::Checkpoint);

pub fn mark() -> Checkpoint {
    Checkpoint(TABLE.checkpoint())
}

/// Take out the codes added since `mark`; see `SharedTable::rollback`. Call
/// it only once nothing holds a number from the failed read. False if
/// another thread used the table since then, and nothing was taken out.
pub fn rollback(mark: Checkpoint) -> bool {
    TABLE.rollback(mark.0)
}

/// Whether `code` is a bibliography's, not a citation's.
pub fn is_bibliography(code: &str) -> bool {
    code.trim_start().starts_with("BIBL")
}

/// A citation or bibliography in the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    /// Its number in this module's table.
    pub id: u32,
    pub story: StoryId,
    pub start: Position,
    pub end: Position,
    /// The footnote it is in, counting from 1, or 0 in the main text.
    pub note: usize,
}

impl Field {
    pub fn code(&self) -> Arc<str> {
        code(self.id).unwrap_or_else(|| "".into())
    }
}

/// The parts of `p` that belong to fields: the bytes and the code's number.
/// Text a tracked change deleted is not part of one.
fn spans(p: &Paragraph) -> Vec<(Range<usize>, u32)> {
    let mut out: Vec<(Range<usize>, u32)> = Vec::new();
    for (s, e, chp) in p.run_bounds() {
        if chp.zotero == 0 || revision::is_deleted(chp.rev) {
            continue;
        }
        match out.last_mut() {
            Some((range, id)) if *id == chp.zotero && range.end == s => range.end = e,
            _ => out.push((s..e, chp.zotero)),
        }
    }
    out
}

impl Document {
    /// The document's fields, in reading order: one in a footnote comes
    /// where the note's reference is. A bibliography broken up by text
    /// typed between its entries is reported once, by its first part.
    pub fn zotero_fields(&self) -> Vec<Field> {
        let has = |p: &Paragraph| p.runs.iter().any(|r| r.chp.zotero != 0);
        let noted = self.notes.paras.iter().any(has);
        let ranges = if noted {
            self.note_ranges()
        } else {
            HashMap::new()
        };
        let mut out: Vec<Field> = Vec::new();
        let mut note = 0;
        for (i, p) in self.main.paras.iter().enumerate() {
            let refs = if noted && p.text.contains(chars::FOOTNOTE) {
                note_marks(p)
            } else {
                Vec::new()
            };
            let mut refs = refs.into_iter().peekable();
            // A footnote whose reference a tracked change deleted is still
            // counted, but what it says is deleted with it.
            let in_notes = |(at, id): (usize, u32), note: usize, out: &mut Vec<Field>| {
                if revision::is_deleted(p.chp_of_char(at).rev) {
                    return;
                }
                for para in ranges.get(&id).cloned().unwrap_or(0..0) {
                    self.fields_in(StoryId::Notes, para, note, out);
                }
            };
            for (range, id) in spans(p) {
                while let Some(mark) = refs.next_if(|(at, _)| *at < range.start) {
                    note += 1;
                    in_notes(mark, note, &mut out);
                }
                self.push_field(&mut out, self.field_at(StoryId::Main, i, range, id, 0));
            }
            for mark in refs {
                note += 1;
                in_notes(mark, note, &mut out);
            }
        }
        let mut seen = HashSet::new();
        out.retain(|f| !is_bibliography(&f.code()) || seen.insert(f.id));
        out
    }

    /// Add `f`, joined to the last field when it carries on from it: a
    /// bibliography's next paragraph.
    fn push_field(&self, out: &mut Vec<Field>, f: Field) {
        if let Some(last) = out.last_mut()
            && last.id == f.id
            && last.story == f.story
            && last.end.para + 1 == f.start.para
            && f.start.offset == 0
            && is_bibliography(&f.code())
        {
            let before = &self.story(f.story).paras[last.end.para];
            if last.end.offset == before.len() && before.mark == Mark::Paragraph {
                last.end = f.end;
                return;
            }
        }
        out.push(f);
    }

    /// The paragraphs of the main text whose start carries on a field from
    /// the paragraph before.
    pub fn zotero_joins(&self) -> HashSet<usize> {
        self.main_fields()
            .iter()
            .flat_map(|f| f.start.para + 1..=f.end.para)
            .collect()
    }

    /// The empty paragraphs of the main text straight after a bibliography,
    /// each with the number of the bibliography's code. Zotero's Word plugin
    /// ends a bibliography's field in a paragraph of its own, and adds one
    /// when the field ends with the last entry.
    pub fn zotero_tails(&self) -> HashMap<usize, u32> {
        let paras = &self.main.paras;
        self.main_fields()
            .iter()
            .filter(|f| is_bibliography(&f.code()))
            .filter_map(|f| {
                let last = &paras[f.end.para];
                let tail = paras.get(f.end.para + 1)?;
                let shown = last
                    .runs
                    .last()
                    .is_some_and(|r| r.chp.zotero == f.id && !revision::is_deleted(r.chp.rev));
                let follows = last.mark == Mark::Paragraph
                    && tail.mark != Mark::RowEnd
                    && tail.pap.level() == last.pap.level();
                (shown && follows && tail.text.is_empty()).then_some((f.end.para + 1, f.id))
            })
            .collect()
    }

    fn main_fields(&self) -> Vec<Field> {
        let mut fields = Vec::new();
        for i in 0..self.main.paras.len() {
            self.fields_in(StoryId::Main, i, 0, &mut fields);
        }
        fields
    }

    fn field_at(
        &self,
        story: StoryId,
        para: usize,
        range: Range<usize>,
        id: u32,
        note: usize,
    ) -> Field {
        Field {
            id,
            story,
            start: Position::new(para, range.start),
            end: Position::new(para, range.end),
            note,
        }
    }

    fn fields_in(&self, story: StoryId, para: usize, note: usize, out: &mut Vec<Field>) {
        for (range, id) in spans(&self.story(story).paras[para]) {
            self.push_field(out, self.field_at(story, para, range, id, note));
        }
    }

    /// Whether any text is Zotero's.
    pub fn has_zotero_fields(&self) -> bool {
        [&self.main, &self.notes]
            .into_iter()
            .flat_map(|s| &s.paras)
            .any(|p| p.runs.iter().any(|r| r.chp.zotero != 0))
    }

    /// The text of a field, as it is now, a line for each paragraph.
    pub fn zotero_text(&self, f: &Field) -> String {
        let paras = &self.story(f.story).paras;
        let mut out = String::new();
        for (i, p) in paras
            .iter()
            .enumerate()
            .take(f.end.para + 1)
            .skip(f.start.para)
        {
            if i > f.start.para {
                out.push('\n');
            }
            for (range, _) in spans(p).into_iter().filter(|(_, id)| *id == f.id) {
                let inside = (i > f.start.para || range.start >= f.start.offset)
                    && (i < f.end.para || range.end <= f.end.offset);
                if inside {
                    out.push_str(&p.text[range]);
                }
            }
        }
        out
    }

    /// The field at `at` in `story`, by its place in `zotero_fields`: one
    /// `at` is in or touches, or else, in the main text, the one in the
    /// footnote whose reference is beside `at`.
    pub fn zotero_field_near(&self, story: StoryId, at: Position) -> Option<usize> {
        let fields = self.zotero_fields();
        let hit = |inside: bool| {
            fields.iter().position(|f| {
                f.story == story
                    && if inside {
                        f.start <= at && at < f.end
                    } else {
                        f.end == at
                    }
            })
        };
        hit(true).or_else(|| hit(false)).or_else(|| {
            let id = (story == StoryId::Main).then(|| self.note_beside(at))??;
            let range = self.note_ranges().get(&id)?.clone();
            fields
                .iter()
                .position(|f| f.story == StoryId::Notes && range.contains(&f.start.para))
        })
    }

    /// The footnote whose reference is just before or after `at`.
    fn note_beside(&self, at: Position) -> Option<u32> {
        let p = self.main.paras.get(at.para)?;
        let width = chars::FOOTNOTE.len_utf8();
        note_marks(p)
            .into_iter()
            .find(|&(s, _)| s + width == at.offset || s == at.offset)
            .map(|(_, id)| id)
    }

    /// Keep Zotero's document data (its style and preferences). Undone with
    /// the edits around it.
    pub fn set_zotero_data(&mut self, data: &str) {
        if self.props.zotero_data != data && data.len() <= MAX_DATA_BYTES {
            self.change_document_props(DocumentProps {
                zotero_data: data.to_string(),
                ..self.props.clone()
            });
        }
    }

    /// Give every run that has one the number `map` has for its field, or
    /// none: a file's own numbers become this process's.
    pub fn renumber_zotero(&mut self, map: &HashMap<u32, u32>) {
        self.each_paragraph_mut(&mut |p| {
            if p.mark_chp.zotero == 0 && p.runs.iter().all(|r| r.chp.zotero == 0) {
                return;
            }
            for r in &mut p.runs {
                r.chp.zotero = map.get(&r.chp.zotero).copied().unwrap_or(0);
            }
            p.mark_chp.zotero = 0;
            p.normalize();
        });
    }

    /// The numbers of the codes the text uses, each once, in the order the
    /// stories hold them.
    pub fn zotero_ids(&self) -> Vec<u32> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        self.each_paragraph(&mut |p| {
            for r in &p.runs {
                if r.chp.zotero != 0 && seen.insert(r.chp.zotero) {
                    out.push(r.chp.zotero);
                }
            }
        });
        out
    }
}

/// The footnote references in `p`: where each is and its note's id.
fn note_marks(p: &Paragraph) -> Vec<(usize, u32)> {
    p.text
        .char_indices()
        .filter(|&(_, c)| c == chars::FOOTNOTE)
        .map(|(at, _)| (at, p.chp_of_char(at).object))
        .collect()
}

#[cfg(test)]
mod tests;
