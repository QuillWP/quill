//! Changing the text: `splice`, which every edit goes through, and
//! typing, deleting, copying and pasting on top of it.

use super::history::Record;
use super::{Change, Document, Fragment, StoryId};
use crate::para::{Mark, Paragraph, chars};
use crate::props::CharProps;
use crate::story::{Position, Selection};

/// `base` for a run that keeps what it is: a picture or note it stands for,
/// the link it belongs to, the tracked change it is part of and the comment
/// it is about. Reverting to a style resets how text looks, not these.
pub(super) fn keep_content(base: CharProps, old: &CharProps) -> CharProps {
    CharProps {
        object: old.object,
        link: old.link,
        rev: old.rev,
        comment: old.comment,
        zotero: old.zotero,
        ..base
    }
}

impl Document {
    /// Replace paragraphs `first..first + remove` of a story with `new`.
    /// Every edit ends up here.
    pub(crate) fn splice(
        &mut self,
        story: StoryId,
        first: usize,
        remove: usize,
        mut new: Vec<Paragraph>,
    ) {
        assert!(
            !new.is_empty() || remove < self.story(story).paras.len(),
            "a story needs a paragraph"
        );
        new.iter_mut().for_each(|p| self.styles.keep_overrides(p));
        let inserted = new.len();
        let changed_kinds: Vec<crate::notes::NoteKind> = if story == StoryId::Main {
            crate::notes::NoteKind::ALL
                .into_iter()
                .filter(|&k| {
                    let mut a = crate::notes::ref_ids(&self.main.paras[first..first + remove], k);
                    let mut b = crate::notes::ref_ids(&new, k);
                    a.sort_unstable();
                    b.sort_unstable();
                    a != b
                })
                .collect()
        } else {
            Vec::new()
        };
        let s = self.story_mut(story);
        let old: Vec<Paragraph> = s.paras.splice(first..first + remove, new).collect();
        let removed_annotations = crate::notes::annotation_ids(&old);
        self.log_change(Change {
            story,
            first,
            removed: remove,
            inserted,
        });
        if self.history.open.is_none() {
            self.begin("Edit", Selection::default());
        }
        let step = self.history.open.as_mut().unwrap();
        let rec = Record {
            story,
            first,
            old,
            new_len: inserted,
            sheet: None,
            section: None,
            props: None,
            summary: None,
            refs: None,
            hf_section: self.header_section,
        };
        // If this edit only touches paragraphs the step already replaced,
        // the step's saved originals still cover it: just track the size.
        if let Some(last) = step.records.last_mut()
            && last.sheet.is_none()
            && last.section.is_none()
            && last.props.is_none()
            && last.summary.is_none()
            && last.story == rec.story
            && last.hf_section == rec.hf_section
            && rec.first >= last.first
            && rec.first + rec.old.len() <= last.first + last.new_len
        {
            last.new_len = last.new_len - rec.old.len() + rec.new_len;
        } else {
            step.records.push(rec);
        }
        // References came or went: bring the notes into line.
        let annotations = changed_kinds.contains(&crate::notes::NoteKind::Annotation);
        for kind in changed_kinds {
            self.reconcile(kind);
        }
        if annotations && !self.pruning {
            let present: std::collections::HashSet<u32> =
                crate::notes::annotation_ids(&self.main.paras)
                    .into_iter()
                    .collect();
            let gone: std::collections::HashSet<u32> = removed_annotations
                .into_iter()
                .filter(|id| !present.contains(id))
                .collect();
            if !gone.is_empty() {
                self.pruning = true;
                self.drop_orphan_replies(gone);
                self.pruning = false;
            }
        }
    }

    /// Insert text that contains no paragraph breaks at `at`, formatted
    /// `chp`. Returns the position after it.
    pub fn insert_text(
        &mut self,
        story: StoryId,
        at: Position,
        text: &str,
        chp: CharProps,
    ) -> Position {
        if text.is_empty() {
            return at;
        }
        debug_assert!(
            !text.contains(['\n', '\r']),
            "use insert_plain for paragraphs"
        );
        let chp = CharProps {
            rev: self.new_text_rev(story),
            comment: self.inserted_comment(story, at, text, chp.comment),
            ..chp
        };
        let mut p = self.story(story).paras[at.para].clone();
        p.insert(at.offset, text, chp);
        self.splice(story, at.para, 1, vec![p]);
        Position::new(at.para, at.offset + text.len())
    }

    /// Insert text where `\n` (or `\r\n`, `\r`) starts a new paragraph.
    /// New paragraphs copy the format of the paragraph at `at`.
    pub fn insert_plain(
        &mut self,
        story: StoryId,
        at: Position,
        text: &str,
        chp: CharProps,
    ) -> Position {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let pap = self.story(story).paras[at.para].pap.clone();
        let mut lines: Vec<&str> = normalized.split('\n').collect();
        // "a\n" is one whole paragraph; "a\nb" is a paragraph plus a piece.
        let ends_with_mark = lines.len() > 1 && lines.last() == Some(&"");
        if ends_with_mark {
            lines.pop();
        }
        let paras = lines
            .iter()
            .map(|line| Paragraph::with_text(line, chp, pap.clone()))
            .collect();
        self.insert_fragment(
            story,
            at,
            &Fragment {
                paras,
                ends_with_mark,
                ..Default::default()
            },
        )
    }

    /// Return: split the paragraph at `at`. At the end of a paragraph whose
    /// style names a different next style, the new paragraph gets that
    /// style. Returns the start of the new paragraph.
    pub fn split_paragraph(&mut self, story: StoryId, at: Position) -> Position {
        self.split_paragraph_typing(story, at, None)
    }

    /// Return typed at the keyboard: as `split_paragraph`, but a new empty
    /// paragraph that keeps its style also keeps `typing`, the format the
    /// person was typing in, so a font chosen at the insertion point
    /// carries on to the next line instead of falling back to the mark's.
    /// Only the look is taken; the mark keeps its own links, comments and
    /// revision.
    pub fn split_paragraph_typing(
        &mut self,
        story: StoryId,
        at: Position,
        typing: Option<CharProps>,
    ) -> Position {
        let mut head = self.story(story).paras[at.para].clone();
        let at_end = at.offset == head.len();
        let mut tail = head.split_off(at.offset);
        // The first half's mark is the new one.
        head.mark_chp.rev = self.new_text_rev(story);
        if at_end {
            let style = self.styles.get(head.pap.style);
            if style.next != head.pap.style {
                let next = self.styles.get(style.next);
                tail.pap = next.pap.clone();
                tail.mark_chp = next.chp;
                // Starting a new style does not take the paragraph out of
                // its table cell.
                tail.pap.in_table = head.pap.in_table;
                tail.pap.nest = head.pap.nest;
            } else if let Some(chp) = typing {
                let own = tail.mark_chp;
                tail.mark_chp = CharProps {
                    object: own.object,
                    link: own.link,
                    rev: own.rev,
                    comment: own.comment,
                    zotero: 0,
                    ..chp
                };
            }
        }
        self.splice(story, at.para, 1, vec![head, tail]);
        Position::new(at.para + 1, 0)
    }

    /// Delete `start..end`. Deleting a paragraph mark joins the text before
    /// it to the following paragraph, which keeps its own format: the
    /// format lives in the mark, as in the original. The story's last mark is never
    /// deleted. Returns `start`.
    pub fn delete(&mut self, story: StoryId, start: Position, end: Position) -> Position {
        let (start, end) = (start.min(end), start.max(end));
        self.delete_and_end(story, start, end);
        start
    }

    /// Delete `start..end` and return where its end is now: the start,
    /// unless Track Changes kept the deleted text in place.
    pub fn delete_and_end(&mut self, story: StoryId, start: Position, end: Position) -> Position {
        let (start, end) = (start.min(end), start.max(end));
        if start == end {
            return start;
        }
        if let Some(by) = self.tracking(story) {
            return self.delete_tracked(story, start, end, &by);
        }
        let paras = &self.story(story).paras;
        if start.para == end.para {
            let mut p = paras[start.para].clone();
            p.remove(start.offset, end.offset);
            self.splice(story, start.para, 1, vec![p]);
            return start;
        }
        let last = &paras[end.para];
        let mut joined = paras[start.para].slice(0, start.offset);
        joined.append(&last.slice(end.offset, last.len()));
        joined.pap = last.pap.clone();
        joined.mark = last.mark;
        joined.mark_chp = last.mark_chp;
        joined.row = last.row.clone();
        joined.section = last.section.clone();
        self.splice(story, start.para, end.para - start.para + 1, vec![joined]);
        start
    }

    /// Copy `start..end` as a fragment.
    /// Attach the pictures a fragment's paragraphs name.
    pub(crate) fn with_objects(&self, mut frag: Fragment) -> Fragment {
        frag.notes = self.notes_for(&frag.paras);
        // Pictures in the copied notes' text come along too.
        let note_paras = frag.notes.iter().flat_map(|n| &n.paras);
        // So do those in the headers a section break brings.
        let header_paras = (frag.paras.iter())
            .filter_map(|p| p.section.as_ref()?.headers.as_ref())
            .flat_map(|stories| stories.iter().flat_map(|s| &s.paras));
        let mut ids: Vec<u32> = frag
            .paras
            .iter()
            .chain(note_paras)
            .chain(header_paras)
            .flat_map(|p| {
                p.run_bounds()
                    .filter(|(s, e, _)| p.text[*s..*e].contains(chars::OBJECT))
                    .map(|(_, _, c)| c.object)
            })
            .filter(|&id| id != 0)
            .collect();
        ids.sort();
        ids.dedup();
        frag.objects = ids
            .into_iter()
            .filter_map(|id| Some((id, self.object(id)?.clone())))
            .collect();
        (frag.citations, frag.sources) = self.citations_for(&frag.paras, &frag.notes);
        frag
    }

    pub fn copy(&self, story: StoryId, start: Position, end: Position) -> Fragment {
        let (start, end) = (start.min(end), start.max(end));
        let paras = &self.story(story).paras;
        let to_end = end.para + 1 == paras.len()
            && end.offset == paras[end.para].len()
            && (start.para < end.para || start.offset == 0);
        if start.para == end.para {
            let p = &paras[start.para];
            return self.with_objects(Fragment {
                paras: vec![p.slice(start.offset, end.offset)],
                ends_with_mark: false,
                to_end,
                ..Default::default()
            });
        }
        let mut out = vec![paras[start.para].slice(start.offset, paras[start.para].len())];
        out.extend(
            paras[start.para + 1..end.para]
                .iter()
                .cloned()
                .map(|mut p| {
                    p.bibliography_entry = false;
                    p
                }),
        );
        let ends_with_mark = end.offset == 0;
        if !ends_with_mark {
            out.push(paras[end.para].slice(0, end.offset));
        }
        self.with_objects(Fragment {
            paras: out,
            ends_with_mark,
            to_end,
            ..Default::default()
        })
    }

    /// Pictures join this document's objects, under new ids if need be,
    /// and pasted footnotes become new notes. Returns the changed fragment
    /// and the new id of each note, or None when it has none of those.
    pub(crate) fn remap_fragment(
        &mut self,
        story: StoryId,
        frag: &Fragment,
    ) -> Option<(Fragment, std::collections::HashMap<u32, u32>)> {
        if frag.objects.is_empty()
            && frag.notes.is_empty()
            && !frag.paras.iter().any(|p| p.text.contains(chars::CITATION))
        {
            return None;
        }
        let map = self.paste_objects(&frag.objects);
        let mut f = frag.clone();
        crate::adopt::each_para(&mut f, &mut |p| {
            let mut start = 0;
            for run in &mut p.runs {
                let end = start + run.len;
                if p.text[start..end].contains(chars::OBJECT)
                    && let Some(id) = map.get(&run.chp.object)
                {
                    run.chp.object = *id;
                }
                start = end;
            }
            p.normalize();
        });
        // Citations first: their marks are in the notes' text too.
        let (citations, sources) = (
            std::mem::take(&mut f.citations),
            std::mem::take(&mut f.sources),
        );
        self.adopt_citations(story, &mut f.paras, &mut f.notes, &citations, &sources);
        let mut note_ids = Default::default();
        if story == StoryId::Main {
            let notes = std::mem::take(&mut f.notes);
            note_ids = self.adopt_notes(&mut f.paras, &notes);
        }
        f.objects.clear();
        Some((f, note_ids))
    }

    /// Paste a fragment at `at`. Returns the position after it.
    pub fn insert_fragment(&mut self, story: StoryId, at: Position, frag: &Fragment) -> Position {
        if frag.paras.is_empty() {
            return at;
        }
        // Deleted text stays behind, and what is pasted is new text.
        let fresh = Fragment {
            paras: Document::fresh_paste(&frag.paras, self.new_text_rev(story)),
            ..frag.clone()
        };
        let frag = &fresh;
        // Text pasted inside a comment joins it.
        let joined;
        let frag = match self.pasted_in_comment(story, at, &frag.paras) {
            Some(paras) => {
                joined = Fragment {
                    paras,
                    ..frag.clone()
                };
                &joined
            }
            None => frag,
        };
        let remapped = self.remap_fragment(story, frag);
        let frag = remapped.as_ref().map_or(frag, |(f, _)| f);
        let mut target = self.story(story).paras[at.para].clone();
        // Tables arrive whole or as text, never as broken rows. Inside a
        // cell, a whole table arrives as a table in that cell.
        let depth = target.pap.level();
        let fitted;
        let frag = if frag.paras.iter().any(|p| p.pap.in_table) || depth > 0 {
            let mut f = frag.clone();
            crate::table::fit_pasted(&mut f.paras, depth);
            if f.paras.is_empty() {
                return at;
            }
            fitted = f;
            &fitted
        } else {
            frag
        };
        // A pasted table starts and ends on a paragraph of its own: the
        // text before `at` stays in its paragraph, and the text after it
        // follows the table.
        if frag.paras[0].pap.level() > depth {
            let tail = target.split_off(at.offset);
            let mut out = Vec::with_capacity(frag.paras.len() + 2);
            if at.offset > 0 {
                out.push(target);
            }
            out.extend(frag.paras.iter().cloned());
            let mut tail = tail;
            if !frag.ends_with_mark && !frag.paras.last().is_some_and(|p| p.pap.level() > depth) {
                let offset = join_tail(&mut out, &tail);
                let end = Position::new(at.para + out.len() - 1, offset);
                self.splice(story, at.para, 1, out);
                return end;
            }
            tail.pap.set_level(depth);
            out.push(tail);
            let end = Position::new(at.para + out.len() - 1, 0);
            self.splice(story, at.para, 1, out);
            return end;
        }
        if frag.paras.len() == 1 && !frag.ends_with_mark {
            let piece = &frag.paras[0];
            if target.is_empty() {
                keep_last_format(&mut target, frag);
            }
            let tail = target.slice(at.offset, target.len());
            target.remove(at.offset, target.len());
            target.append(piece);
            let offset = target.len();
            target.append(&tail);
            self.splice(story, at.para, 1, vec![target]);
            return Position::new(at.para, offset);
        }
        // The text before `at` joins the first pasted paragraph and takes its
        // format, because that paragraph's mark comes with the paste. The
        // text after `at` keeps the target paragraph's format.
        let tail = target.split_off(at.offset);
        let mut first = target;
        first.append(&frag.paras[0]);
        first.pap = frag.paras[0].pap.clone();
        first.mark_chp = frag.paras[0].mark_chp;
        first.mark = Mark::Paragraph;
        // A pasted section break stays one.
        if frag.paras[0].mark == Mark::SectionBreak {
            first.mark = Mark::SectionBreak;
            first.section = frag.paras[0].section.clone();
        }
        let mut out: Vec<Paragraph> = Vec::with_capacity(frag.paras.len() + 1);
        out.push(first);
        out.extend(frag.paras[1..].iter().cloned());
        let end;
        // A pasted table's last row keeps its mark: the text after `at`
        // follows on a paragraph of its own.
        if frag.ends_with_mark || out.last().is_some_and(|p| p.pap.level() > 0) {
            end = Position::new(at.para + out.len(), 0);
            out.push(tail);
        } else {
            let offset = join_tail(&mut out, &tail);
            if at.offset == 0 && tail.is_empty() {
                let last = out.last_mut().expect("a paste has a paragraph");
                keep_last_format(last, frag);
            }
            end = Position::new(at.para + out.len() - 1, offset);
        }
        self.splice(story, at.para, 1, out);
        end
    }
}

/// A copy that ran to the end of its story brings its last paragraph's
/// format to the empty paragraph it lands on, outside a table, where the
/// paragraph's mark would otherwise give it the target's.
fn keep_last_format(target: &mut Paragraph, frag: &Fragment) {
    let Some(last) = frag.paras.last() else {
        return;
    };
    if !frag.to_end || target.mark != Mark::Paragraph || target.pap.in_table || last.pap.in_table {
        return;
    }
    target.pap = last.pap.clone();
    target.mark_chp = last.mark_chp;
}

/// The text after a paste joins the last pasted paragraph, which takes the
/// mark (and so the format, row and section) of the paragraph the text came
/// from. Returns where the pasted text ends in that paragraph.
fn join_tail(out: &mut [Paragraph], tail: &Paragraph) -> usize {
    let last = out.last_mut().expect("a paste has a paragraph");
    let offset = last.len();
    last.append(tail);
    last.pap = tail.pap.clone();
    last.mark = tail.mark;
    last.row = tail.row.clone();
    last.section = tail.section.clone();
    last.mark_chp = tail.mark_chp;
    offset
}
