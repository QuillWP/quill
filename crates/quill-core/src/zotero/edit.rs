//! The edits Zotero asks for: placing a field, giving it text and a code,
//! removing it, and moving it between the text and a footnote.

use super::{Field, intern, is_bibliography, note_marks, spans};
use crate::document::{Document, StoryId};
use crate::para::{Mark, Paragraph, chars};
use crate::props::{CharProps, ParaProps, Script, Underline};
use crate::revision;
use crate::sources::BIBLIOGRAPHY;
use crate::story::Position;

/// The look Zotero gives a piece of a citation, on top of the text's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub small_caps: bool,
    pub script: Script,
}

/// Text in one look. It holds no paragraph breaks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub look: Look,
}

/// What a field shows: one paragraph for a citation, and one for each
/// entry of a bibliography.
pub type FieldText = Vec<Vec<Piece>>;

/// Why a field cannot go somewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceError {
    /// Fields go in the main text and footnotes only.
    Story,
    /// The place is inside another field.
    InField,
}

/// What a new field shows until Zotero gives its text.
const PLACEHOLDER: &str = "{Citation}";

impl Document {
    /// Whether a field can go at `at`.
    pub fn can_place_zotero(&self, story: StoryId, at: Position) -> Result<(), PlaceError> {
        if !matches!(story, StoryId::Main | StoryId::Notes) {
            return Err(PlaceError::Story);
        }
        let inside = self.story(story).paras.get(at.para).is_none_or(|p| {
            spans(p)
                .iter()
                .any(|(r, _)| r.start < at.offset && at.offset < r.end)
        });
        if inside {
            return Err(PlaceError::InField);
        }
        Ok(())
    }

    /// Put a new field at `at` with the code `id`: in a new footnote when
    /// `in_note`, unless `at` is in one already. Returns the position after
    /// it in `story` (after the reference, for a new footnote).
    pub fn insert_zotero_field(
        &mut self,
        story: StoryId,
        at: Position,
        chp: CharProps,
        id: u32,
        in_note: bool,
    ) -> Result<Position, PlaceError> {
        self.can_place_zotero(story, at)?;
        let chp = content_free(chp);
        if !in_note || story == StoryId::Notes {
            let chp = CharProps { zotero: id, ..chp };
            return Ok(self.insert_text(story, at, PLACEHOLDER, chp));
        }
        let note = self.insert_note(at, chp, None);
        if let Some(start) = self.note_text_start(note) {
            let p = &self.notes.paras[start.para];
            let base = content_free(neighbour(p, start.offset, start.offset));
            let chp = CharProps { zotero: id, ..base };
            self.insert_text(StoryId::Notes, start, PLACEHOLDER, chp);
        }
        let after = at.offset + chars::FOOTNOTE.len_utf8();
        Ok(Position::new(at.para, after))
    }

    /// Give a field the code `id`. Its text stays.
    pub fn set_zotero_code(&mut self, f: &Field, id: u32) {
        let parts = if is_bibliography(&f.code()) {
            self.zotero_parts(f.id)
        } else {
            vec![f.clone()]
        };
        for part in &parts {
            self.retag(part, id);
        }
    }

    /// Give the runs of `f` the number `id`; 0 leaves ordinary text. This
    /// changes nothing the person can see, so it is not tracked.
    fn retag(&mut self, f: &Field, id: u32) {
        let old = &self.story(f.story).paras[f.start.para..=f.end.para];
        let mut new = old.to_vec();
        for (k, p) in new.iter_mut().enumerate() {
            let i = f.start.para + k;
            for (r, n) in spans(p) {
                if n == f.id && covers(f, i, &r) {
                    p.format_range(r.start, r.end, &mut |c| c.zotero = id);
                }
            }
        }
        if new[..] != *old {
            self.splice(f.story, f.start.para, new.len(), new);
        }
    }

    /// Every part of the text and the footnotes with the code `id`.
    fn zotero_parts(&self, id: u32) -> Vec<Field> {
        let mut out = Vec::new();
        for story in [StoryId::Main, StoryId::Notes] {
            for (i, p) in self.story(story).paras.iter().enumerate() {
                for (range, n) in spans(p).into_iter().filter(|(_, n)| *n == id) {
                    self.push_field(&mut out, self.field_at(story, i, range, n, 0));
                }
            }
        }
        out
    }

    /// The parts of the bibliography `f` other than `f` itself, last first,
    /// so that changing one does not move the next.
    fn other_parts(&self, f: &Field) -> Vec<Field> {
        let mut parts = self.zotero_parts(f.id);
        parts.retain(|p| (p.story, p.start) != (f.story, f.start));
        parts.reverse();
        parts
    }

    /// Give a field its text. Text that is the same already is not touched,
    /// so a refresh that changes nothing leaves the document unmodified.
    pub fn set_zotero_text(&mut self, f: &Field, text: &FieldText) {
        if !is_bibliography(&f.code()) || f.story != StoryId::Main {
            return self.set_citation_text(f, text);
        }
        // Text typed between a bibliography's entries breaks it in parts.
        // The first gets the whole list and the others go; the typed text
        // stays. A copy of the whole bibliography is updated like it.
        let shown = self.zotero_text(f);
        for part in self.other_parts(f) {
            if part.story == StoryId::Notes {
                self.set_citation_text(&part, text);
            } else if self.zotero_text(&part) == shown {
                self.set_bibliography_text(&part, text);
            } else {
                self.delete(part.story, part.start, part.end);
            }
        }
        self.set_bibliography_text(f, text);
    }

    fn set_citation_text(&mut self, f: &Field, text: &FieldText) {
        let p = &self.story(f.story).paras[f.start.para];
        let end = if f.end.para == f.start.para {
            f.end.offset
        } else {
            p.len()
        };
        let own = p.chp_of_char(f.start.offset);
        let base = plain_look(own, neighbour(p, f.start.offset, end));
        let mut pieces: Vec<Piece> = Vec::new();
        for (i, line) in text.iter().enumerate() {
            if i > 0 {
                pieces.push(Piece {
                    text: " ".into(),
                    ..Default::default()
                });
            }
            pieces.extend(line.iter().cloned());
        }
        let want = built(ParaProps::default(), base, &pieces, PLACEHOLDER);
        if f.end.para == f.start.para && same_text(&p.slice(f.start.offset, end), &want) {
            return;
        }
        let mut at = self.delete_and_end(f.story, f.start, f.end);
        for (s, e, chp) in want.run_bounds() {
            at = self.insert_text(f.story, at, &want.text[s..e], *chp);
        }
    }

    /// A bibliography is a list Zotero makes, like a table of contents: it
    /// is replaced whole, a paragraph to an entry, and not tracked.
    fn set_bibliography_text(&mut self, f: &Field, text: &FieldText) {
        self.ensure_bibliography_styles();
        let style = self.styles.find(BIBLIOGRAPHY).unwrap_or(0);
        let (mut first, mut last) = (f.start.para, f.end.para);
        // It has its paragraphs to itself.
        if f.end.offset < self.main.paras[last].len() {
            self.split_paragraph(f.story, f.end);
        }
        if f.start.offset > 0 {
            self.split_paragraph(f.story, f.start);
            first += 1;
            last += 1;
        }
        let old = &self.main.paras[first..=last];
        let st = self.styles.get(style);
        // Changes made to the list's look since last time stay.
        let (pap, base) = if old[0].pap.style == style && !old[0].is_empty() {
            let own = old[0].chp_of_char(0);
            (old[0].pap.clone(), plain_look(own, old[0].mark_chp))
        } else {
            let pap = ParaProps {
                style,
                in_table: old[0].pap.in_table,
                nest: old[0].pap.nest,
                ..st.pap.clone()
            };
            (pap, st.chp)
        };
        let base = CharProps {
            zotero: f.id,
            rev: 0,
            ..base
        };
        let blank = vec![Vec::new()];
        let text = if text.is_empty() { &blank } else { text };
        let mut new: Vec<Paragraph> = text
            .iter()
            .map(|entry| built(pap.clone(), base, entry, "{Bibliography}"))
            .collect();
        // The last paragraph's mark may end a cell or a section.
        let end = &old[old.len() - 1];
        if let Some(p) = new.last_mut()
            && end.mark != Mark::Paragraph
        {
            p.mark = end.mark;
            p.row = end.row.clone();
            p.section = end.section.clone();
        }
        if new[..] != *old {
            self.splice(f.story, first, last - first + 1, new);
        }
    }

    /// Remove a field and its text. A footnote with nothing else in it goes
    /// too.
    pub fn delete_zotero_field(&mut self, f: &Field) {
        if let Some(at) = self.note_only_for(f) {
            let after = Position::new(at.para, at.offset + chars::FOOTNOTE.len_utf8());
            self.delete(StoryId::Main, at, after);
            return;
        }
        if is_bibliography(&f.code()) {
            for part in self.other_parts(f) {
                self.delete(part.story, part.start, part.end);
            }
        }
        self.delete(f.story, f.start, f.end);
    }

    /// The footnote `f` is in and where its reference is in the text.
    fn note_of(&self, f: &Field) -> Option<(u32, Position)> {
        if f.story != StoryId::Notes {
            return None;
        }
        let ranges = self.note_ranges();
        let (&id, _) = ranges.iter().find(|(_, r)| r.contains(&f.start.para))?;
        self.main.paras.iter().enumerate().find_map(|(i, p)| {
            let (offset, _) = note_marks(p).into_iter().find(|(_, n)| *n == id)?;
            Some((id, Position::new(i, offset)))
        })
    }

    /// Where `f` starts and ends in the main text: for one in a footnote,
    /// the note's reference.
    pub fn zotero_place(&self, f: &Field) -> (Position, Position) {
        match self.note_of(f) {
            Some((_, at)) => {
                let after = at.offset + chars::FOOTNOTE.len_utf8();
                (at, Position::new(at.para, after))
            }
            None => (f.start, f.end),
        }
    }

    /// The reference of the footnote `f` is in, when the note holds nothing
    /// but `f`.
    fn note_only_for(&self, f: &Field) -> Option<Position> {
        let (id, at) = self.note_of(f)?;
        let range = self.note_ranges().get(&id)?.clone();
        let start = self.note_text_start(id)?;
        let blank = |s: &str| s.trim().is_empty();
        let alone = range.into_iter().all(|i| {
            let p = &self.notes.paras[i];
            let from = if i == start.para { start.offset } else { 0 };
            if i == f.start.para && i == f.end.para {
                blank(&p.text[from.min(f.start.offset)..f.start.offset])
                    && blank(&p.text[f.end.offset..])
            } else {
                blank(&p.text[from..])
            }
        });
        alone.then_some(at)
    }

    /// Move a citation into a footnote of its own, or out of one into the
    /// text. A citation in a footnote that says more stays there.
    pub fn move_zotero_field(&mut self, f: &Field, to_note: bool) {
        let text = vec![vec![Piece {
            text: self.zotero_text(f).replace('\n', " "),
            ..Default::default()
        }]];
        let at = match (f.story, to_note) {
            (StoryId::Main, true) => f.start,
            (StoryId::Notes, false) => match self.note_only_for(f) {
                Some(at) => at,
                None => return,
            },
            _ => return,
        };
        self.delete_zotero_field(f);
        let chp = self.main.paras[at.para].chp_at(at.offset);
        let id = f.id;
        if self
            .insert_zotero_field(StoryId::Main, at, chp, id, to_note)
            .is_err()
        {
            return;
        }
        let fields = self.zotero_fields();
        let placed = fields.iter().find(|g| {
            g.id == id
                && self.zotero_text(g) == PLACEHOLDER
                && (g.story == StoryId::Notes) == to_note
        });
        if let Some(placed) = placed.cloned() {
            self.set_zotero_text(&placed, &text);
        }
    }

    /// Turn a field into ordinary text.
    pub fn unlink_zotero_field(&mut self, f: &Field) {
        self.set_zotero_code(f, intern(""));
    }
}

/// Whether the span `r` of paragraph `para` lies in `f`.
fn covers(f: &Field, para: usize, r: &std::ops::Range<usize>) -> bool {
    (para > f.start.para || r.start >= f.start.offset)
        && (para < f.end.para || r.end <= f.end.offset)
}

/// `c` for text that is no picture, note mark, link or tracked change.
fn content_free(c: CharProps) -> CharProps {
    CharProps {
        object: 0,
        link: 0,
        rev: 0,
        field_marker: false,
        zotero: 0,
        ..c
    }
}

/// The format of the text beside `start..end` of `p`: of the character
/// before it, else after it, else of the paragraph mark. A note's mark and
/// other objects are passed over, since they have a look of their own.
fn neighbour(p: &Paragraph, start: usize, end: usize) -> CharProps {
    let text = |at: usize| {
        let c = p.chp_of_char(at);
        let object = p.text[at..].chars().next().is_none_or(|ch| {
            matches!(
                ch,
                chars::OBJECT | chars::FOOTNOTE | chars::ANNOTATION | chars::CITATION
            )
        });
        (!object && !revision::is_deleted(c.rev)).then_some(c)
    };
    let before = p.text[..start].char_indices().next_back();
    before
        .and_then(|(at, _)| text(at))
        .or_else(|| (end < p.len()).then(|| text(end)).flatten())
        .unwrap_or(p.mark_chp)
}

/// `own`, with the parts of its look Zotero sets put back to those of the
/// text around it.
fn plain_look(own: CharProps, around: CharProps) -> CharProps {
    CharProps {
        bold: around.bold,
        italic: around.italic,
        underline: around.underline,
        small_caps: around.small_caps,
        script: Script::None,
        link: 0,
        object: 0,
        rev: 0,
        ..own
    }
}

/// A paragraph of `pieces` in the format `base`, or of `empty` when they
/// hold no text.
fn built(pap: ParaProps, base: CharProps, pieces: &[Piece], empty: &str) -> Paragraph {
    let mut p = Paragraph::new(pap, CharProps { zotero: 0, ..base });
    for piece in pieces.iter().filter(|x| !x.text.is_empty()) {
        let chp = CharProps {
            bold: base.bold || piece.look.bold,
            // Italic inside italic text stands upright, as in print.
            italic: base.italic != piece.look.italic,
            underline: if piece.look.underline {
                Underline::Single
            } else {
                base.underline
            },
            small_caps: base.small_caps || piece.look.small_caps,
            script: piece.look.script,
            ..base
        };
        p.insert(p.len(), &piece.text, chp);
    }
    if p.is_empty() {
        p.insert(0, empty, base);
    }
    p
}

/// Whether two pieces of text read and look the same, whatever comment or
/// tracked change they are in.
fn same_text(a: &Paragraph, b: &Paragraph) -> bool {
    let bare = |p: &Paragraph| {
        let mut p = p.clone();
        p.format_range(0, p.len(), &mut |c| {
            c.rev = 0;
            c.comment = 0;
            c.direct_format = 0;
        });
        p.normalize();
        p.runs
    };
    a.text == b.text && bare(a) == bare(b)
}
