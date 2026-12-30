//! Footnotes and annotations, as the original keeps them. A reference in the text
//! is a FOOTNOTE (or ANNOTATION) character whose `CharProps::object` is
//! the note's id. The notes of each kind live in one story, in the order
//! of their references; each note starts with a paragraph whose first
//! character is its own mark (same id). After any edit that adds or
//! removes references, the story is rebuilt in the references' order, so
//! cut, paste, undo and sorting keep every note with its reference.

use crate::document::{Document, StoryId};
use crate::para::{Paragraph, chars};
use crate::props::CharProps;
use crate::story::{Position, Story};
use crate::word_settings::{self, OTHER_SIZE};
use std::collections::HashMap;

/// Which kind of note.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoteKind {
    Foot,
    Annotation,
}

impl NoteKind {
    pub const ALL: [NoteKind; 2] = [NoteKind::Foot, NoteKind::Annotation];

    /// The character that marks a reference to this kind of note.
    pub fn mark(self) -> char {
        match self {
            NoteKind::Foot => chars::FOOTNOTE,
            NoteKind::Annotation => chars::ANNOTATION,
        }
    }

    pub fn story(self) -> StoryId {
        match self {
            NoteKind::Foot => StoryId::Notes,
            NoteKind::Annotation => StoryId::Annotations,
        }
    }

    /// The style the note's text is in.
    fn style(self) -> &'static str {
        match self {
            NoteKind::Foot => "footnote text",
            NoteKind::Annotation => "Normal",
        }
    }
}

/// Who wrote an annotation and when, as the original shows them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnnotationInfo {
    pub initials: String,
    pub author: String,
    /// "2026-10-14T14:05:00Z", or just the day from older files.
    pub date: String,
    /// The annotation this one is a reply to.
    pub parent: Option<u32>,
    /// Marked resolved.
    pub done: bool,
}

/// A copied note, carried on the clipboard with its reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteCopy {
    pub kind: NoteKind,
    pub id: u32,
    pub mark: Option<String>,
    pub info: Option<AnnotationInfo>,
    pub paras: Vec<Paragraph>,
}

/// The ids of references to notes of `kind` in paragraphs, in order.
pub fn ref_ids<'a>(paras: impl IntoIterator<Item = &'a Paragraph>, kind: NoteKind) -> Vec<u32> {
    let ch = kind.mark();
    let mut out = Vec::new();
    for p in paras {
        if !p.text.contains(ch) {
            continue;
        }
        for (s, e, chp) in p.run_bounds() {
            out.extend(
                p.text[s..e]
                    .chars()
                    .filter(|&c| c == ch)
                    .map(|_| chp.object),
            );
        }
    }
    out
}

/// The footnote ids referenced in paragraphs, in order.
pub fn note_ids<'a>(paras: impl IntoIterator<Item = &'a Paragraph>) -> Vec<u32> {
    ref_ids(paras, NoteKind::Foot)
}

/// The annotation ids referenced in paragraphs, in order.
pub fn annotation_ids<'a>(paras: impl IntoIterator<Item = &'a Paragraph>) -> Vec<u32> {
    ref_ids(paras, NoteKind::Annotation)
}

/// The id of the note a notes-story paragraph starts, if it starts one.
fn starts(p: &Paragraph, kind: NoteKind) -> Option<u32> {
    p.text
        .starts_with(kind.mark())
        .then(|| p.chp_of_char(0).object)
}

/// The id of the footnote a notes-story paragraph starts, if any.
pub fn note_start(p: &Paragraph) -> Option<u32> {
    starts(p, NoteKind::Foot)
}

/// Where note `id`'s text starts in a story's paragraphs: after its mark
/// and the space after it.
pub fn text_start_in(paras: &[Paragraph], id: u32, kind: NoteKind) -> Option<Position> {
    let i = paras.iter().position(|p| starts(p, kind) == Some(id))?;
    let mut off = kind.mark().len_utf8();
    if paras[i].text[off..].starts_with(' ') {
        off += 1;
    }
    Some(Position::new(i, off))
}

impl Document {
    /// The paragraphs of each note of `kind` in its story, by id.
    pub fn ranges(&self, kind: NoteKind) -> HashMap<u32, std::ops::Range<usize>> {
        let paras = &self.story(kind.story()).paras;
        let mut out = HashMap::new();
        let mut cur: Option<(u32, usize)> = None;
        for (i, p) in paras.iter().enumerate() {
            if let Some(id) = starts(p, kind) {
                if let Some((prev, first)) = cur {
                    out.entry(prev).or_insert(first..i);
                }
                cur = Some((id, i));
            }
        }
        if let Some((prev, first)) = cur {
            out.entry(prev).or_insert(first..paras.len());
        }
        out
    }

    /// The paragraphs of each footnote, by id.
    pub fn note_ranges(&self) -> HashMap<u32, std::ops::Range<usize>> {
        self.ranges(NoteKind::Foot)
    }

    /// The paragraphs of each annotation, by id.
    pub fn annotation_ranges(&self) -> HashMap<u32, std::ops::Range<usize>> {
        self.ranges(NoteKind::Annotation)
    }

    fn text_para(&self, kind: NoteKind) -> Paragraph {
        let style = self.styles.find(kind.style()).unwrap_or(0);
        let st = self.styles.get(style);
        let mut p = Paragraph::new(st.pap.clone(), st.chp);
        p.pap.style = style;
        p
    }

    /// A note's first paragraph: its mark for note `id`, and a space.
    fn blank(&self, kind: NoteKind, id: u32) -> Paragraph {
        let mut p = self.text_para(kind);
        let base = p.mark_chp;
        let mut mark = match kind {
            NoteKind::Foot => self.note_mark_chp(base),
            NoteKind::Annotation => base,
        };
        mark.object = id;
        p.insert(0, &kind.mark().to_string(), mark);
        p.insert(kind.mark().len_utf8(), " ", base);
        p
    }

    /// `base` formatted as a footnote reference.
    pub fn note_mark_chp(&self, base: CharProps) -> CharProps {
        let mut c = base;
        if let Some(r) = self.styles.find("footnote reference") {
            let st = self.styles.get(r).chp;
            c.size = st.size;
            c.word = word_settings::take(c.word, st.word, OTHER_SIZE);
            c.position = st.position;
        }
        c.object = 0;
        c
    }

    /// A note id not used yet, by either kind.
    pub fn fresh_note_id(&mut self) -> u32 {
        self.fresh_note_ids(1)[0]
    }

    /// `count` different note ids, none in use yet. Ids that came from a
    /// file can be any number, so this never adds to one without checking:
    /// id 0 means no note, and a counter that wrapped would hand out an id
    /// that is already in use. Each id handed out is counted as taken
    /// before the next is chosen, so a batch never repeats one.
    pub fn fresh_note_ids(&mut self, count: usize) -> Vec<u32> {
        let taken: std::collections::HashSet<u32> = NoteKind::ALL
            .iter()
            .flat_map(|&k| {
                ref_ids(&self.main.paras, k)
                    .into_iter()
                    .chain(ref_ids(&self.story(k.story()).paras, k))
            })
            .chain(self.note_bank.keys().copied())
            .chain(self.note_marks.keys().copied())
            .chain(self.annotation_info.keys().copied())
            .collect();
        let used = taken.iter().copied().max().unwrap_or(0);
        let start = self.next_note.max(used.saturating_add(1)).max(1);
        // Normally one past the highest id there is, as ever.
        if (count as u64) < u64::from(u32::MAX) - u64::from(start) {
            let ids: Vec<u32> = (0..count as u32).map(|i| start + i).collect();
            self.next_note = start + count as u32;
            return ids;
        }
        // Out of room above: take the lowest numbers from 1 that are free.
        let ids: Vec<u32> = (1..=u32::MAX)
            .filter(|id| !taken.contains(id))
            .take(count)
            .collect();
        assert_eq!(ids.len(), count, "fewer than u32::MAX notes exist");
        self.next_note = ids.last().map_or(1, |id| id.saturating_add(1));
        ids
    }

    /// Rebuild the story of `kind` so it holds one note per reference, in
    /// the references' order. Notes whose reference went are kept aside,
    /// so pasting the reference back brings them along.
    pub fn reconcile(&mut self, kind: NoteKind) {
        let refs = ref_ids(&self.main.paras, kind);
        let ranges = self.ranges(kind);
        let story = kind.story();
        let mut taken: Vec<Paragraph> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for &id in &refs {
            if !seen.insert(id) {
                continue;
            }
            match ranges.get(&id) {
                Some(r) => taken.extend(self.story(story).paras[r.clone()].iter().cloned()),
                None => match self.note_bank.remove(&id) {
                    Some(paras) => taken.extend(paras),
                    None => taken.push(self.blank(kind, id)),
                },
            }
        }
        for (id, r) in &ranges {
            if !seen.contains(id) {
                let paras = self.story(story).paras[r.clone()].to_vec();
                self.note_bank.insert(*id, paras);
            }
        }
        if taken.is_empty() {
            taken.push(self.text_para(kind));
        }
        if taken != self.story(story).paras {
            let n = self.story(story).paras.len();
            self.splice(story, 0, n, taken);
        }
    }

    /// `reconcile` for footnotes.
    pub fn reconcile_notes(&mut self) {
        self.reconcile(NoteKind::Foot);
    }

    /// Drop the custom marks of footnotes and the author, initials and
    /// date of annotations whose reference is no longer in the text.
    /// Deleting a note keeps them so Undo and pasting the reference back
    /// bring them along; saving uses this so a file does not carry them.
    pub fn forget_unused_note_details(&mut self) {
        let notes: std::collections::HashSet<u32> =
            note_ids(&self.main.paras).into_iter().collect();
        let annotations: std::collections::HashSet<u32> =
            annotation_ids(&self.main.paras).into_iter().collect();
        self.note_marks.retain(|id, _| notes.contains(id));
        self.annotation_info
            .retain(|id, _| annotations.contains(id));
    }

    /// Insert > Footnote: a reference at `at`, formatted from `chp`, with
    /// `mark` instead of a number if given. Returns the note's id; its
    /// text starts at `note_text_start(id)`.
    pub fn insert_note(&mut self, at: Position, chp: CharProps, mark: Option<String>) -> u32 {
        let id = self.fresh_note_id();
        if let Some(m) = mark.filter(|m| !m.is_empty()) {
            self.note_marks.insert(id, m);
        }
        let mut c = self.note_mark_chp(chp);
        c.object = id;
        self.insert_text(StoryId::Main, at, &chars::FOOTNOTE.to_string(), c);
        id
    }

    /// Insert > Annotation: a mark at `at` for a note by `info`. Returns
    /// its id.
    pub fn insert_annotation(&mut self, at: Position, chp: CharProps, info: AnnotationInfo) -> u32 {
        let id = self.fresh_note_id();
        self.annotation_info.insert(id, info);
        let c = CharProps {
            object: id,
            comment: 0,
            zotero: 0,
            ..chp
        };
        // Comments are not tracked changes, in the original either.
        let tracking = std::mem::replace(&mut self.props.track_changes, false);
        self.insert_text(StoryId::Main, at, &chars::ANNOTATION.to_string(), c);
        self.props.track_changes = tracking;
        id
    }

    /// Insert > Annotation with text selected: an annotation about
    /// `start..end`, its mark after the text. Returns its id.
    pub fn insert_annotation_on(
        &mut self,
        start: Position,
        end: Position,
        chp: CharProps,
        info: AnnotationInfo,
    ) -> u32 {
        let (start, end) = (start.min(end), start.max(end));
        let id = self.insert_annotation(end, chp, info);
        self.set_comment_range(start, end, id);
        id
    }

    /// The comment that text put at `at` of the main text falls inside:
    /// the one the characters on both sides of `at` are about, looking past
    /// empty paragraphs, or 0 when the two sides differ or are about none.
    /// Text typed or pasted there joins it, as in Word, which keeps one
    /// unbroken range for each comment and so could not save a gap in one.
    pub(crate) fn enclosing_comment(&self, at: Position) -> u32 {
        let paras = &self.main.paras;
        let before = paras[..=at.para]
            .iter()
            .rev()
            .enumerate()
            .find_map(|(k, p)| {
                let end = if k == 0 { at.offset } else { p.len() };
                let c = p.text[..end].chars().next_back()?;
                Some(p.chp_of_char(end - c.len_utf8()).comment)
            });
        let after = paras[at.para..].iter().enumerate().find_map(|(k, p)| {
            let start = if k == 0 { at.offset } else { 0 };
            (start < p.len()).then(|| p.chp_of_char(start).comment)
        });
        match (before, after) {
            (Some(b), Some(a)) if a == b => a,
            _ => 0,
        }
    }

    /// The comment text inserted at `at` of `story` is about: `own`, the
    /// one it comes with, or else the comment it falls inside. A comment's
    /// own mark never joins another comment.
    pub(crate) fn inserted_comment(
        &self,
        story: StoryId,
        at: Position,
        text: &str,
        own: u32,
    ) -> u32 {
        if own != 0 || story != StoryId::Main || text.contains(chars::ANNOTATION) {
            return own;
        }
        self.enclosing_comment(at)
    }

    /// `paras`, to be pasted at `at` of `story`, with the text that has no
    /// comment of its own joining the comment it falls inside, or None
    /// when there is none to join.
    pub(crate) fn pasted_in_comment(
        &self,
        story: StoryId,
        at: Position,
        paras: &[Paragraph],
    ) -> Option<Vec<Paragraph>> {
        if story != StoryId::Main || paras.iter().any(|p| p.text.contains(chars::ANNOTATION)) {
            return None;
        }
        let id = self.enclosing_comment(at);
        if id == 0 {
            return None;
        }
        let mut out = paras.to_vec();
        for p in &mut out {
            let len = p.len();
            p.format_range(0, len, &mut |c| {
                if c.comment == 0 {
                    c.comment = id;
                }
            });
        }
        Some(out)
    }

    /// Make `start..end` of the main text the text annotation `id` is
    /// about. Not a tracked change.
    pub fn set_comment_range(&mut self, start: Position, end: Position, id: u32) {
        let paras = &self.main.paras;
        let mut new = Vec::with_capacity(end.para - start.para + 1);
        for (i, p) in paras.iter().enumerate().take(end.para + 1).skip(start.para) {
            let mut p = p.clone();
            let s = if i == start.para { start.offset } else { 0 };
            let e = if i == end.para { end.offset } else { p.len() };
            p.format_range(s, e, &mut |c| c.comment = id);
            new.push(p);
        }
        if new[..] != self.main.paras[start.para..=end.para] {
            self.splice(StoryId::Main, start.para, new.len(), new);
        }
    }

    /// Where annotation `id`'s mark is in the main text.
    pub fn annotation_mark(&self, id: u32) -> Option<Position> {
        self.main.paras.iter().enumerate().find_map(|(i, p)| {
            p.text
                .char_indices()
                .find(|&(at, c)| c == chars::ANNOTATION && p.chp_of_char(at).object == id)
                .map(|(at, _)| Position::new(i, at))
        })
    }

    /// A reply to annotation `parent`, by `info`: its mark goes after the
    /// parent's and any replies already there. Returns its id, or None
    /// when the parent's mark is gone.
    pub fn insert_reply(&mut self, parent: u32, mut info: AnnotationInfo) -> Option<u32> {
        let at = self.annotation_mark(parent)?;
        let p = &self.main.paras[at.para];
        let chp = p.chp_of_char(at.offset);
        // After the parent's mark and the replies that follow it.
        let mut after = at.offset + chars::ANNOTATION.len_utf8();
        while p.text[after..].starts_with(chars::ANNOTATION)
            && self
                .annotation_info
                .get(&p.chp_of_char(after).object)
                .is_some_and(|i| i.parent == Some(parent))
        {
            after += chars::ANNOTATION.len_utf8();
        }
        info.parent = Some(parent);
        Some(self.insert_annotation(Position::new(at.para, after), chp, info))
    }

    /// Delete annotation `id` and its replies: their marks go from the text
    /// and the text they were about is no longer marked. Returns where the
    /// first mark was.
    pub fn delete_annotation(&mut self, id: u32) -> Option<Position> {
        let at = self.annotation_mark(id)?;
        // The annotation, and every reply under it however deep.
        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        for (&child, info) in &self.annotation_info {
            if let Some(parent) = info.parent {
                children.entry(parent).or_default().push(child);
            }
        }
        let mut ids = std::collections::HashSet::new();
        let mut pending = vec![id];
        while let Some(next) = pending.pop() {
            if ids.insert(next) {
                pending.extend(children.get(&next).into_iter().flatten().copied());
            }
        }
        for i in 0..self.main.paras.len() {
            let p = &self.main.paras[i];
            if !p.runs.iter().any(|r| ids.contains(&r.chp.comment)) {
                continue;
            }
            let mut p = p.clone();
            let n = p.len();
            p.format_range(0, n, &mut |c| {
                if ids.contains(&c.comment) {
                    c.comment = 0;
                }
            });
            self.splice(StoryId::Main, i, 1, vec![p]);
        }
        // Marks last to first, so earlier positions stay put.
        let mut marks: Vec<Position> = Vec::new();
        for (i, p) in self.main.paras.iter().enumerate() {
            for (off, c) in p.text.char_indices() {
                if c == chars::ANNOTATION && ids.contains(&p.chp_of_char(off).object) {
                    marks.push(Position::new(i, off));
                }
            }
        }
        for m in marks.into_iter().rev() {
            let end = Position::new(m.para, m.offset + chars::ANNOTATION.len_utf8());
            // Comments are review metadata: removing one must also work
            // while body text is being tracked. Do not leave a deleted mark.
            let mut p = self.main.paras[m.para].clone();
            p.remove(m.offset, end.offset);
            self.splice(StoryId::Main, m.para, 1, vec![p]);
        }
        Some(at)
    }

    /// Remove the marks of the replies to annotations `gone`, whose marks
    /// an edit just took from the text (deleted by hand, say), and the
    /// replies under those. A reply cannot stand without what it answers;
    /// Delete Annotation takes them together too. Called from that edit,
    /// so one Undo brings the whole thread back. Replies a file arrived
    /// with no annotation for are left alone.
    pub(crate) fn drop_orphan_replies(&mut self, mut gone: std::collections::HashSet<u32>) {
        loop {
            let orphan = |id: u32| {
                self.annotation_info
                    .get(&id)
                    .and_then(|i| i.parent)
                    .is_some_and(|p| gone.contains(&p))
            };
            let mut found = None;
            'paras: for (i, p) in self.main.paras.iter().enumerate() {
                if !p.text.contains(chars::ANNOTATION) {
                    continue;
                }
                for (off, c) in p.text.char_indices() {
                    if c == chars::ANNOTATION && orphan(p.chp_of_char(off).object) {
                        found = Some(Position::new(i, off));
                        break 'paras;
                    }
                }
            }
            let Some(m) = found else {
                break;
            };
            gone.insert(self.main.paras[m.para].chp_of_char(m.offset).object);
            let mut p = self.main.paras[m.para].clone();
            p.remove(m.offset, m.offset + chars::ANNOTATION.len_utf8());
            self.splice(StoryId::Main, m.para, 1, vec![p]);
        }
    }

    /// The annotation a thread of replies starts with.
    pub fn thread_start(&self, mut id: u32) -> u32 {
        for _ in 0..64 {
            match self.annotation_info.get(&id).and_then(|i| i.parent) {
                Some(p) if self.annotation_info.contains_key(&p) => id = p,
                _ => break,
            }
        }
        id
    }

    /// Mark annotation `id` resolved, or open again.
    pub fn set_annotation_done(&mut self, id: u32, done: bool) {
        if let Some(info) = self.annotation_info.get_mut(&id)
            && info.done != done
        {
            info.done = done;
            self.touch();
        }
    }

    /// Where footnote `id`'s text starts in the notes story.
    pub fn note_text_start(&self, id: u32) -> Option<Position> {
        text_start_in(&self.notes.paras, id, NoteKind::Foot)
    }

    /// Where annotation `id`'s text starts in the annotations story.
    pub fn annotation_text_start(&self, id: u32) -> Option<Position> {
        text_start_in(&self.annotations.paras, id, NoteKind::Annotation)
    }

    /// An annotation's text, without its mark.
    pub fn annotation_text(&self, id: u32) -> String {
        let Some(r) = self.annotation_ranges().get(&id).cloned() else {
            return String::new();
        };
        let mut lines: Vec<String> = self.annotations.paras[r]
            .iter()
            .map(|p| p.text.clone())
            .collect();
        if let Some(first) = lines.first_mut() {
            let rest = first
                .strip_prefix(chars::ANNOTATION)
                .unwrap_or(first)
                .trim_start()
                .to_string();
            *first = rest;
        }
        lines.join("\n")
    }

    /// What each annotation mark shows: its initials and its number, as
    /// "LK1".
    pub fn annotation_labels(&self) -> HashMap<u32, String> {
        let mut out = HashMap::new();
        for (n, id) in annotation_ids(&self.main.paras).into_iter().enumerate() {
            let initials = self
                .annotation_info
                .get(&id)
                .map_or("", |i| i.initials.as_str());
            out.insert(id, format!("{initials}{}", n + 1));
        }
        out
    }

    /// What each reference shows: its own mark, or its number. Numbers
    /// count the automatic notes from Number From; `page_of` restarts
    /// them on each page when Restart Each Page is on.
    pub fn note_labels(&self, page_of: Option<&dyn Fn(u32) -> usize>) -> HashMap<u32, String> {
        let mut out = HashMap::new();
        let mut n = self.props.footnote_start.max(1) as u32;
        let mut page = None;
        for id in note_ids(&self.main.paras) {
            if let Some(m) = self.note_marks.get(&id) {
                out.insert(id, m.clone());
                continue;
            }
            if let Some(f) = page_of.filter(|_| self.props.footnote_restart_each_page) {
                let p = f(id);
                if page != Some(p) {
                    n = 1;
                    page = Some(p);
                }
            }
            out.entry(id).or_insert_with(|| {
                n += 1;
                (n - 1).to_string()
            });
        }
        out
    }

    /// Copies of the notes the references in `paras` name, for the
    /// clipboard.
    pub(crate) fn notes_for(&self, paras: &[Paragraph]) -> Vec<NoteCopy> {
        let mut out = Vec::new();
        for kind in NoteKind::ALL {
            let ranges = self.ranges(kind);
            let story = &self.story(kind.story()).paras;
            for id in ref_ids(paras, kind) {
                let Some(r) = ranges.get(&id) else {
                    continue;
                };
                out.push(NoteCopy {
                    kind,
                    id,
                    mark: self.note_marks.get(&id).cloned(),
                    info: self.annotation_info.get(&id).cloned(),
                    paras: story[r.clone()].to_vec(),
                });
            }
        }
        out
    }

    /// Give pasted notes new ids so they are copies, not the originals,
    /// and put their text where the next rebuild finds it. Returns the new
    /// id of each old one.
    pub(crate) fn adopt_notes(
        &mut self,
        paras: &mut [Paragraph],
        notes: &[NoteCopy],
    ) -> HashMap<u32, u32> {
        // Every copy gets its id first, so a reply can name its parent's.
        // The same note can be listed twice when its reference was.
        let mut old: Vec<u32> = Vec::new();
        for n in notes {
            if !old.contains(&n.id) {
                old.push(n.id);
            }
        }
        let fresh: HashMap<u32, u32> = old
            .iter()
            .copied()
            .zip(self.fresh_note_ids(old.len()))
            .collect();
        // Each reference is renamed once, from the full map, so a new id
        // that equals another copy's old one is not renamed again.
        paras.iter_mut().for_each(|p| renumber_notes(p, &fresh));
        let mut done = std::collections::HashSet::new();
        for n in notes {
            if !done.insert(n.id) {
                continue;
            }
            let new = fresh[&n.id];
            let mut text = n.paras.clone();
            text.iter_mut().for_each(|p| renumber_notes(p, &fresh));
            if let Some(m) = &n.mark {
                self.note_marks.insert(new, m.clone());
            }
            if let Some(i) = &n.info {
                let mut info = i.clone();
                // A reply follows its parent into the copy. One whose
                // parent was not copied stands alone, so that deleting the
                // original thread does not take this copy with it.
                info.parent = info.parent.and_then(|p| fresh.get(&p).copied());
                self.annotation_info.insert(new, info);
            }
            self.note_bank.insert(new, text);
        }
        fresh
    }

    /// The notes story as a whole, for a reader building a document.
    pub fn set_notes(&mut self, story: Story) {
        self.notes = story;
    }

    /// The annotations story as a whole, for a reader.
    pub fn set_annotations(&mut self, story: Story) {
        self.annotations = story;
    }
}

/// Rename the note references in `p` by `map`, each run once. Only runs
/// holding a note mark carry a note id; other objects keep theirs.
fn renumber_notes(p: &mut Paragraph, map: &HashMap<u32, u32>) {
    let marks: Vec<char> = NoteKind::ALL.iter().map(|k| k.mark()).collect();
    let spans: Vec<(usize, usize, u32)> = p
        .run_bounds()
        .filter(|(s, e, _)| p.text[*s..*e].contains(&marks[..]))
        .filter_map(|(s, e, c)| map.get(&c.object).map(|&new| (s, e, new)))
        .collect();
    for (s, e, new) in spans {
        p.format_range(s, e, &mut |c| c.object = new);
    }
}

/// Take the references to `notes` out of `p`.
pub(crate) fn remove_references(p: &mut Paragraph, notes: &[NoteCopy]) {
    let is_reference = |(at, c): &(usize, char)| {
        let id = p.chp_of_char(*at).object;
        notes.iter().any(|n| n.kind.mark() == *c && n.id == id)
    };
    let found: Vec<_> = p.text.char_indices().filter(is_reference).collect();
    for (at, c) in found.into_iter().rev() {
        p.remove(at, at + c.len_utf8());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::StoryId::Main;

    fn doc() -> Document {
        let mut d = Document::new();
        d.insert_text(
            Main,
            Position::new(0, 0),
            "One two three",
            CharProps::default(),
        );
        d
    }

    fn note_text(d: &Document, id: u32) -> String {
        let r = d.note_ranges()[&id].clone();
        d.notes.paras[r].iter().map(|p| p.text.clone()).collect()
    }

    #[test]
    fn edits_to_annotations_are_never_tracked() {
        let mut d = crate::text::from_plain_text("Some text");
        let id = d.insert_annotation(
            Position::new(0, 4),
            CharProps::default(),
            AnnotationInfo::default(),
        );
        d.props.track_changes = true;
        let at = d.annotation_text_start(id).unwrap();
        let end = d.insert_text(StoryId::Annotations, at, "Remark", CharProps::default());
        d.format_chars(StoryId::Annotations, at, end, |c| c.bold = true);
        d.delete(
            StoryId::Annotations,
            at,
            Position::new(end.para, at.offset + 2),
        );
        assert_eq!(d.annotation_text(id), "mark");
        assert!(!crate::tracking::any_changes(&d.annotations.paras));
        // The text itself still is.
        d.insert_text(
            StoryId::Main,
            Position::new(0, 0),
            "New ",
            CharProps::default(),
        );
        assert!(d.has_changes());
    }

    #[test]
    fn notes_follow_their_references() {
        let mut d = doc();
        let sel = crate::Selection::default();
        let a = d.insert_note(Position::new(0, 13), CharProps::default(), None);
        let at = d.note_text_start(a).unwrap();
        d.insert_text(StoryId::Notes, at, "Last.", CharProps::default());
        let b = d.insert_note(Position::new(0, 3), CharProps::default(), None);
        d.commit(sel);
        // The new note goes first, as its reference does.
        assert_eq!(note_ids(&d.notes.paras), [b, a]);
        let labels = d.note_labels(None);
        assert_eq!((labels[&b].as_str(), labels[&a].as_str()), ("1", "2"));
        // Cutting the second reference and pasting it before the first
        // brings its text along.
        let end = d.main.paras[0].len();
        let start = Position::new(0, end - chars::FOOTNOTE.len_utf8());
        let frag = d.copy(Main, start, Position::new(0, end));
        d.begin("Cut", sel);
        d.delete(Main, start, Position::new(0, end));
        d.commit(sel);
        assert_eq!(note_ids(&d.notes.paras), [b]);
        d.begin("Paste", sel);
        d.insert_fragment(Main, Position::new(0, 0), &frag);
        d.commit(sel);
        let first = note_ids(&d.main.paras)[0];
        assert_ne!(first, a, "a pasted note is a copy");
        assert!(note_text(&d, first).ends_with("Last."));
        d.undo();
        d.undo();
        assert_eq!(note_ids(&d.notes.paras), [b, a]);
    }

    #[test]
    fn pasting_notes_whose_ids_cross_keeps_each_one() {
        // The later reference has the lower id, so the copies' new ids
        // are the old ids swapped. Renaming one at a time merged them.
        let mut d = doc();
        let sel = crate::Selection::default();
        let a = d.insert_note(Position::new(0, 13), CharProps::default(), None);
        let at = d.note_text_start(a).unwrap();
        d.insert_text(StoryId::Notes, at, "Later.", CharProps::default());
        let b = d.insert_note(Position::new(0, 3), CharProps::default(), None);
        let at = d.note_text_start(b).unwrap();
        d.insert_text(StoryId::Notes, at, "Earlier.", CharProps::default());
        d.commit(sel);
        assert_eq!(note_ids(&d.main.paras), [b, a]);
        let end = d.main.paras[0].len();
        let frag = d.copy(Main, Position::new(0, 0), Position::new(0, end));
        let mut other = Document::new();
        other.begin("Paste", sel);
        other.insert_fragment(Main, Position::new(0, 0), &frag);
        other.commit(sel);
        let ids = note_ids(&other.main.paras);
        assert_eq!(ids.len(), 2);
        assert_ne!(ids[0], ids[1], "two notes, not one");
        assert!(note_text(&other, ids[0]).ends_with("Earlier."));
        assert!(note_text(&other, ids[1]).ends_with("Later."));
    }

    #[test]
    fn a_batch_of_note_ids_never_repeats_one() {
        let mut d = doc();
        d.annotation_info
            .insert(u32::MAX, AnnotationInfo::default());
        d.note_marks.insert(2, "*".into());
        let ids = d.fresh_note_ids(4);
        let set: std::collections::HashSet<u32> = ids.iter().copied().collect();
        assert_eq!(set.len(), 4);
        assert!(!set.contains(&0) && !set.contains(&2) && !set.contains(&u32::MAX));
    }

    #[test]
    fn custom_marks_do_not_count() {
        let mut d = doc();
        let a = d.insert_note(Position::new(0, 3), CharProps::default(), Some("*".into()));
        let b = d.insert_note(Position::new(0, 7), CharProps::default(), None);
        let labels = d.note_labels(None);
        assert_eq!((labels[&a].as_str(), labels[&b].as_str()), ("*", "1"));
    }

    #[test]
    fn note_ids_near_the_top_of_the_range_do_not_overflow_or_repeat() {
        let mut d = doc();
        // A file can carry any id, the largest included.
        d.annotation_info
            .insert(u32::MAX, AnnotationInfo::default());
        d.note_marks.insert(7, "*".into());
        let first = d.fresh_note_id();
        assert!(first != 0 && first != u32::MAX && first != 7);
        // Each call gives one not given before, and not one in use.
        d.note_marks.insert(first, "+".into());
        let second = d.fresh_note_id();
        assert!(second != 0 && second != first && second != 7 && second != u32::MAX);
        // And the counter itself at its limit.
        let mut d = doc();
        d.next_note = u32::MAX;
        let id = d.fresh_note_id();
        assert!(id != 0);
        d.note_marks.insert(id, "*".into());
        assert_ne!(d.fresh_note_id(), id);
    }

    #[test]
    fn deleting_an_annotation_takes_its_replies_and_undo_brings_them_back() {
        let mut d = doc();
        let sel = crate::Selection::default();
        d.begin("Comment", sel);
        let a = d.insert_annotation_on(
            Position::new(0, 4),
            Position::new(0, 7),
            CharProps::default(),
            AnnotationInfo::default(),
        );
        let reply = d.insert_reply(a, AnnotationInfo::default()).unwrap();
        let other = d.insert_annotation(
            Position::new(0, 0),
            CharProps::default(),
            AnnotationInfo::default(),
        );
        d.commit(sel);
        let before = d.main.paras[0].clone();
        assert_eq!(annotation_ids(&d.annotations.paras), [other, a, reply]);
        d.begin("Delete Comment", sel);
        d.delete_annotation(a);
        d.commit(sel);
        let p = &d.main.paras[0];
        assert_eq!(p.text.replace(chars::ANNOTATION, "#"), "#One two three");
        assert!(p.runs.iter().all(|r| r.chp.comment == 0));
        assert_eq!(annotation_ids(&d.annotations.paras), [other]);
        d.undo();
        assert_eq!(d.main.paras[0], before);
        assert_eq!(annotation_ids(&d.annotations.paras), [other, a, reply]);
    }

    #[test]
    fn saving_drops_the_details_of_deleted_notes() {
        let mut d = doc();
        let sel = crate::Selection::default();
        let who = AnnotationInfo {
            initials: "AB".into(),
            author: "A Writer".into(),
            date: "2026-12-11".into(),
            ..Default::default()
        };
        d.begin("Comment", sel);
        // Last to first, so each offset is still in plain text.
        let gone = d.insert_annotation(Position::new(0, 8), CharProps::default(), who.clone());
        let starred = d.insert_note(Position::new(0, 4), CharProps::default(), Some("*".into()));
        let daggered = d.insert_note(Position::new(0, 2), CharProps::default(), Some("+".into()));
        let kept = d.insert_annotation(Position::new(0, 0), CharProps::default(), who.clone());
        d.commit(sel);
        d.begin("Delete Comment", sel);
        d.delete_annotation(gone);
        d.commit(sel);
        let at = note_ids(&d.main.paras)
            .iter()
            .position(|&id| id == starred)
            .unwrap();
        let off = d.main.paras[0]
            .text
            .match_indices(chars::FOOTNOTE)
            .nth(at)
            .unwrap()
            .0;
        d.begin("Clear", sel);
        d.delete(
            Main,
            Position::new(0, off),
            Position::new(0, off + chars::FOOTNOTE.len_utf8()),
        );
        d.commit(sel);

        let saved = d.compact_for_save();
        assert_eq!(saved.annotation_info.keys().collect::<Vec<_>>(), [&kept]);
        assert_eq!(saved.note_marks.keys().collect::<Vec<_>>(), [&daggered]);
        // The open document keeps them, so Undo brings them back whole.
        assert!(d.annotation_info.contains_key(&gone));
        assert!(d.note_marks.contains_key(&starred));
        d.undo();
        d.undo();
        assert_eq!(d.annotation_info[&gone], who);
        assert_eq!(d.compact_for_save().note_marks.len(), 2);
    }

    #[test]
    fn copied_replies_follow_their_copied_parents() {
        let mut d = doc();
        let sel = crate::Selection::default();
        d.begin("Comment", sel);
        let a = d.insert_annotation_on(
            Position::new(0, 4),
            Position::new(0, 7),
            CharProps::default(),
            AnnotationInfo::default(),
        );
        let reply = d.insert_reply(a, AnnotationInfo::default()).unwrap();
        d.commit(sel);
        let last = d.main.paras.len() - 1;
        let end = Position::new(last, d.main.paras[last].len());
        let thread = d.copy(StoryId::Main, Position::new(0, 0), end);
        d.begin("Paste", sel);
        d.insert_fragment(StoryId::Main, end, &thread);
        d.commit(sel);
        let ids = annotation_ids(&d.main.paras);
        assert_eq!(ids.len(), 4);
        let copies: Vec<u32> = ids
            .iter()
            .copied()
            .filter(|&i| i != a && i != reply)
            .collect();
        fn parent_of(d: &Document, id: u32) -> Option<u32> {
            d.annotation_info[&id].parent
        }
        // One copy is a comment and the other a reply to it, not to `a`.
        let (top, answer): (Vec<u32>, Vec<u32>) =
            copies.iter().partition(|&&c| parent_of(&d, c).is_none());
        assert_eq!((top.len(), answer.len()), (1, 1));
        assert_eq!(parent_of(&d, answer[0]), Some(top[0]));
        // Deleting the original thread leaves the copy's whole.
        d.begin("Delete Comment", sel);
        d.delete_annotation(a);
        d.commit(sel);
        assert_eq!(annotation_ids(&d.main.paras), copies);

        // A reply copied without its parent stands alone.
        let at = d.annotation_mark(answer[0]).unwrap();
        let mark = d.copy(
            StoryId::Main,
            at,
            Position::new(at.para, at.offset + chars::ANNOTATION.len_utf8()),
        );
        d.begin("Paste", sel);
        d.insert_fragment(StoryId::Main, Position::new(0, 0), &mark);
        d.commit(sel);
        let alone = annotation_ids(&d.main.paras)
            .into_iter()
            .find(|i| !copies.contains(i))
            .unwrap();
        assert_eq!(parent_of(&d, alone), None);
    }

    #[test]
    fn deleting_an_annotation_s_mark_by_hand_takes_its_replies() {
        let mut d = doc();
        let sel = crate::Selection::default();
        d.begin("Comment", sel);
        let a = d.insert_annotation(
            Position::new(0, 4),
            CharProps::default(),
            AnnotationInfo::default(),
        );
        let reply = d.insert_reply(a, AnnotationInfo::default()).unwrap();
        d.insert_reply(reply, AnnotationInfo::default()).unwrap();
        let other = d.insert_annotation(
            Position::new(0, 0),
            CharProps::default(),
            AnnotationInfo::default(),
        );
        d.commit(sel);
        let before = d.main.clone();
        let notes = d.annotations.clone();
        // Delete only the first annotation's own mark, as the Delete key does.
        let at = d.annotation_mark(a).unwrap();
        d.begin("Clear", sel);
        let mut p = d.main.paras[at.para].clone();
        p.remove(at.offset, at.offset + chars::ANNOTATION.len_utf8());
        d.splice(StoryId::Main, at.para, 1, vec![p]);
        d.commit(sel);
        assert_eq!(annotation_ids(&d.main.paras), [other]);
        assert_eq!(annotation_ids(&d.annotations.paras), [other]);
        d.undo();
        assert_eq!(d.main, before);
        assert_eq!(d.annotations, notes);
        // A reply that arrived without its annotation stays when some other
        // annotation is deleted.
        d.annotation_info.get_mut(&reply).unwrap().parent = Some(999);
        d.begin("Delete Comment", sel);
        d.delete_annotation(other);
        d.commit(sel);
        assert!(annotation_ids(&d.main.paras).contains(&reply));
    }

    #[test]
    fn delete_annotation_removes_deep_threads_even_with_tracking_on() {
        let mut d = doc();
        let sel = crate::Selection::default();
        d.begin("Comments", sel);
        let root = d.insert_annotation_on(
            Position::new(0, 0),
            Position::new(0, 3),
            CharProps::default(),
            AnnotationInfo::default(),
        );
        let mut parent = root;
        for _ in 0..80 {
            parent = d.insert_reply(parent, AnnotationInfo::default()).unwrap();
        }
        d.commit(sel);
        let before = d.main.clone();
        let notes = d.annotations.clone();
        d.props.track_changes = true;
        d.begin("Delete Comment", sel);
        d.delete_annotation(root);
        d.commit(sel);
        assert_eq!(d.main.paras[0].text, "One two three");
        assert!(annotation_ids(&d.annotations.paras).is_empty());
        assert!(d.annotation_ranges().is_empty());
        assert!(!d.has_changes());
        d.undo();
        assert_eq!(d.main, before);
        assert_eq!(d.annotations, notes);
        d.redo();
        assert!(d.annotation_ranges().is_empty());
    }

    /// "First", an empty paragraph and "Last line", with a comment on
    /// "First" through "Last", and "Outside" after it with none.
    fn commented_across_paragraphs() -> (Document, u32) {
        let mut d = crate::text::from_plain_text("First\n\nLast line\nOutside");
        let sel = crate::Selection::default();
        d.begin("Comment", sel);
        let a = d.insert_annotation_on(
            Position::new(0, 0),
            Position::new(2, 4),
            CharProps::default(),
            AnnotationInfo::default(),
        );
        d.commit(sel);
        (d, a)
    }

    /// The comment of each character of `p`, as one id per run.
    fn comments(p: &Paragraph) -> Vec<(String, u32)> {
        p.run_bounds()
            .map(|(s, e, c)| (p.text[s..e].replace(chars::ANNOTATION, "#"), c.comment))
            .collect()
    }

    #[test]
    fn typing_in_an_empty_paragraph_inside_a_comment_joins_it() {
        let (mut d, a) = commented_across_paragraphs();
        let sel = crate::Selection::default();
        let before = d.main.clone();
        d.begin("Typing", sel);
        let mark = d.main.paras[1].mark_chp;
        assert_eq!(mark.comment, 0);
        d.insert_text(Main, Position::new(1, 0), "new", mark);
        d.commit(sel);
        assert_eq!(comments(&d.main.paras[1]), [("new".to_string(), a)]);
        // One Undo step takes it all back.
        d.undo();
        assert_eq!(d.main, before);
    }

    #[test]
    fn typing_outside_a_comment_does_not_join_it() {
        let (mut d, _) = commented_across_paragraphs();
        let plain = CharProps::default();
        // Before its start, after its mark, and in the paragraph after it.
        d.insert_text(Main, Position::new(0, 0), "x", plain);
        let after_mark = "Last".len() + chars::ANNOTATION.len_utf8();
        d.insert_text(Main, Position::new(2, after_mark), "y", plain);
        d.insert_text(Main, Position::new(3, 0), "z", plain);
        assert_eq!(comments(&d.main.paras[0])[0], ("x".to_string(), 0));
        assert!(comments(&d.main.paras[2]).contains(&("y line".to_string(), 0)));
        assert_eq!(comments(&d.main.paras[3]), [("zOutside".to_string(), 0)]);
    }

    #[test]
    fn text_pasted_inside_a_comment_joins_it() {
        let (mut d, a) = commented_across_paragraphs();
        let outside = d.copy(Main, Position::new(3, 0), Position::new(3, 7));
        assert!(
            outside
                .paras
                .iter()
                .all(|p| p.runs.iter().all(|r| r.chp.comment == 0))
        );
        d.insert_fragment(Main, Position::new(0, 3), &outside);
        assert_eq!(
            comments(&d.main.paras[0]),
            [("FirOutsidest".to_string(), a)]
        );
        // Pasted outside it, it stays without one.
        d.insert_fragment(Main, Position::new(3, 0), &outside);
        assert!(comments(&d.main.paras[3]).iter().all(|(_, c)| *c == 0));
    }

    /// Text typed after a note has the look of its mark but is not the note,
    /// and is one run however many letters it takes.
    #[test]
    fn text_typed_after_a_note_does_not_have_its_number() {
        let mut d = Document::new();
        let mark = CharProps {
            object: 7,
            ..CharProps::default()
        };
        let at = Position::new(0, 0);
        let mut at = d.insert_text(Main, at, &chars::FOOTNOTE.to_string(), mark);
        for letter in ["a", "b", "c"] {
            at = d.insert_text(Main, at, letter, mark);
        }
        d.insert_plain(Main, at, "d\ne", mark);
        let p = &d.main.paras[0];
        assert_eq!(p.chp_of_char(0).object, 7);
        assert_eq!((p.runs.len(), p.chp_at(p.len()).object), (2, 0));
        assert_eq!(d.main.paras[1].chp_at(1).object, 0);
    }
}
