//! Taking back the story a pane edited in a copy of its own (see
//! `copy_story_for_edit`), and one Undo step for each visit to the pane.
//!
//! A pane hands its story over many times in a visit: to be drawn, to be
//! saved, when it loses the keyboard. The first time something changed, the
//! story as it was is kept aside with all that goes with it. The visit is a
//! step of the history from then on, though it still grows. Whatever else
//! uses the history ends it first (`end_visit`), so steps are always in the
//! order they were made in, and each finds the text it was made for. When
//! the story is as it was again, the visit never happened.

use std::collections::HashMap;
use std::sync::Arc;

use super::history::{Record, Refs};
use super::{Change, Document, StoryId};
use crate::sources::{Citation, Source};
use crate::story::{Selection, Story};
use crate::styles::StyleSheet;

/// A visit to a pane that changed something and has no step yet: what the
/// document had before.
#[derive(Clone, Debug)]
pub(super) struct Visit {
    id: StoryId,
    /// For a header or footer: the section whose it is.
    section: usize,
    pub(super) story: Story,
    /// For a header of a later section: all of the section's own, or None if
    /// it showed those of the section before.
    pub(super) headers: Option<Arc<Vec<Story>>>,
    /// For the notes.
    sources: Vec<Source>,
    citations: HashMap<u32, Citation>,
    /// The styles, if a character style came with the text.
    sheet: Option<Box<StyleSheet>>,
    sel: Selection,
}

impl Visit {
    pub(super) fn label(&self) -> &'static str {
        self.id.name()
    }

    /// Whether the headers of a section of its own are what it changes.
    fn is_in_section(&self) -> bool {
        self.section > 0
    }
}

impl Document {
    /// Whether `pane`'s text and all it names are what story `id` has here.
    /// The sources and citations count for the notes alone: no other story
    /// that has a pane holds citations.
    pub fn has_pane_story(&self, id: StoryId, pane: &Document) -> bool {
        self.fonts == pane.fonts
            && self.objects == pane.objects
            && (id != StoryId::Notes || self.has_sources_of(pane))
            && self.story(id).is_the_very(&pane.main)
    }

    fn has_sources_of(&self, other: &Document) -> bool {
        self.sources == other.sources && self.citations == other.citations
    }

    /// Give story `id` the text of `pane`, with the pictures, the character
    /// styles, the sources and the citations it uses, as a part of the visit
    /// to the pane. `sel` is the selection in the main text.
    ///
    /// The pane's sources and citations are this document's own and what was
    /// pasted there: a pane that did not have the keyboard while they changed
    /// is brought up to date before it is edited again.
    pub fn take_pane_story(&mut self, id: StoryId, pane: &Document, sel: Selection) {
        if self.has_pane_story(id, pane) {
            return;
        }
        self.commit_open();
        let section = match id.header_index_checked() {
            Some(_) => self.header_section.min(self.sections().len() - 1),
            None => 0,
        };
        let same = |v: &Visit| v.id == id && v.section == section;
        if !self.history.visit.as_ref().is_some_and(same) {
            self.end_visit();
        }
        let visit = self.history.visit.take();
        let mut visit = visit.unwrap_or_else(|| self.visit_to(id, section, sel));

        let styles = self.styles.characters.len();
        let mut story = self.styled_story(&pane.main, &pane.styles, &pane.fonts, &pane.objects);
        if self.styles.characters.len() > styles && visit.sheet.is_none() {
            let mut sheet = Box::new(self.styles.clone());
            sheet.characters.truncate(styles);
            visit.sheet = Some(sheet);
        }
        // A save can have numbered the letters since.
        story.take_numbers_of(&visit.story);
        // The pane goes on with its last step, and this document does not.
        crate::bookmark::close_gaps(&mut story.paras);
        if id == StoryId::Notes && !self.has_sources_of(pane) {
            self.sources.clone_from(&pane.sources);
            self.citations.clone_from(&pane.citations);
        }
        self.put_story(id, story);

        let has_sources = self.sources == visit.sources && self.citations == visit.citations;
        let is_as_it_was =
            self.story(id).is_the_very(&visit.story) && (id != StoryId::Notes || has_sources);
        if !is_as_it_was {
            self.history.visit = Some(visit);
            return;
        }
        if visit.is_in_section() {
            self.swap_headers(section, visit.headers);
        }
        if let Some(sheet) = visit.sheet {
            self.styles = *sheet;
        }
    }

    fn visit_to(&self, id: StoryId, section: usize, sel: Selection) -> Visit {
        let is_notes = id == StoryId::Notes;
        Visit {
            id,
            section,
            story: self.story(id).clone(),
            headers: match section {
                0 => None,
                k => self.nth_section(k).headers.clone(),
            },
            sources: if is_notes {
                self.sources.clone()
            } else {
                Vec::new()
            },
            citations: if is_notes {
                self.citations.clone()
            } else {
                HashMap::new()
            },
            sheet: None,
            sel,
        }
    }

    /// Make the visit to a pane a step that Undo takes back, if it changed
    /// anything. What is changed in the pane from then on is another one.
    pub fn end_visit(&mut self) {
        let Some(visit) = self.history.visit.take() else {
            return;
        };
        let mut records = Vec::new();
        if visit.is_in_section() {
            records.push(Record {
                headers: Some((visit.section, visit.headers)),
                ..Record::about(visit.id)
            });
        } else {
            records.extend(self.record_from(visit.id, visit.story));
        }
        if let Some(sheet) = visit.sheet {
            records.push(Record {
                sheet: Some(sheet),
                ..Record::about(visit.id)
            });
        }
        if visit.id == StoryId::Notes {
            let refs = self.refs_from(visit.sources, visit.citations);
            records.extend(refs.map(|refs| Record {
                refs: Some(Box::new(refs)),
                ..Record::about(visit.id)
            }));
        }
        self.begin(visit.id.name(), visit.sel);
        if let Some(step) = &mut self.history.open {
            step.records = records;
        }
        self.commit(visit.sel);
    }

    /// The record that puts back the paragraphs of `before` that story `id`
    /// has otherwise now.
    fn record_from(&self, id: StoryId, before: Story) -> Option<Record> {
        let now = &self.story(id).paras;
        let mut old = before.paras;
        let front = old.iter().zip(now).take_while(|(a, b)| a.is_the_very(b));
        let front = front.count();
        let room = old.len().min(now.len()) - front;
        let back = old.iter().rev().zip(now.iter().rev()).take(room);
        let back = back.take_while(|(a, b)| a.is_the_very(b)).count();
        if front + back == old.len().max(now.len()) {
            return None;
        }
        old.truncate(old.len() - back);
        old.drain(..front);
        Some(Record {
            first: front,
            old,
            new_len: now.len() - front - back,
            ..Record::about(id)
        })
    }

    /// What puts back `sources` and `citations`.
    fn refs_from(
        &self,
        sources: Vec<Source>,
        mut citations: HashMap<u32, Citation>,
    ) -> Option<Refs> {
        let mut ids: Vec<u32> = self
            .citations
            .keys()
            .chain(citations.keys())
            .copied()
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids.retain(|id| self.citations.get(id) != citations.get(id));
        let refs = Refs {
            sources: (sources != self.sources).then_some(sources),
            citations: ids
                .into_iter()
                .map(|id| (id, citations.remove(&id)))
                .collect(),
        };
        (refs.sources.is_some() || !refs.citations.is_empty()).then_some(refs)
    }

    /// Give section `k` these headers and footers of its own, or with None
    /// those of the section before, and return what it had.
    pub(super) fn swap_headers(
        &mut self,
        k: usize,
        headers: Option<Arc<Vec<Story>>>,
    ) -> Option<Arc<Vec<Story>>> {
        let lengths =
            |doc: &Document| StoryId::HEADERS.map(|id| doc.header_story(k, id).paras.len());
        let removed = lengths(self);
        let old = std::mem::replace(&mut self.nth_section_mut(k).headers, headers);
        let inserted = lengths(self);
        for (i, story) in StoryId::HEADERS.into_iter().enumerate() {
            self.log_change(Change {
                story,
                first: 0,
                removed: removed[i],
                inserted: inserted[i],
            });
        }
        old
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character_styles::CharacterFormat;
    use crate::picture::Picture;
    use crate::props::CharProps;
    use crate::story::Position;

    const MAIN: StoryId = StoryId::Main;
    const NOTES: StoryId = StoryId::Notes;

    fn caret() -> Selection {
        Selection::caret(Position::new(0, 0))
    }

    fn noted() -> Document {
        let mut doc = crate::text::from_plain_text("One");
        doc.insert_note(Position::new(0, 3), CharProps::default(), None);
        doc.forget_history();
        doc
    }

    /// A character style that comes with the text goes with it, whether the
    /// pane or the window takes the visit back.
    #[test]
    fn a_visit_brings_its_character_style() {
        let mut doc = noted();
        let was = doc.clone();
        let mut pane = doc.copy_story_for_edit(NOTES);
        let italic = CharProps {
            italic: true,
            ..Default::default()
        };
        let format = CharacterFormat::new(italic, 1 << 3);
        let id = pane.add_character_style("Emphasis", format).unwrap();
        let end = Position::new(0, pane.main.paras[0].len());
        pane.apply_character_style(MAIN, Position::new(0, 0), end, id);
        doc.take_pane_story(NOTES, &pane, caret());
        assert!(doc.styles.find_character("Emphasis").is_some());
        let with = doc.clone();
        while pane.undo().is_some() {}
        doc.take_pane_story(NOTES, &pane, caret());
        assert!(doc.styles == was.styles && doc.notes == was.notes);
        assert!(!doc.is_modified() && doc.undo_label().is_none());

        while pane.redo().is_some() {}
        doc.take_pane_story(NOTES, &pane, caret());
        doc.end_visit();
        for _ in 0..2 {
            assert!(doc.styles == with.styles && doc.notes == with.notes);
            doc.undo();
            assert!(doc.styles == was.styles && doc.notes == was.notes);
            doc.redo();
        }
    }

    /// A picture that only Undo or Redo still shows is kept for it.
    #[test]
    fn a_visit_keeps_its_picture_for_redo() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x02\0\0\0\x01\x08\x02\0\0\0".to_vec();
        let pic = Picture::from_bytes(png).unwrap();
        for id in [NOTES, StoryId::Header] {
            let mut doc = noted();
            doc.insert_section_break(Position::new(0, 0));
            doc.forget_history();
            doc.header_section = 1;
            let mut pane = doc.copy_story_for_edit(id);
            let end = Position::new(0, pane.main.paras[0].len());
            pane.insert_picture(MAIN, end, pic.clone(), CharProps::default());
            doc.take_pane_story(id, &pane, caret());
            let shows = |doc: &Document| {
                let p = &doc.story(id).paras[0];
                doc.picture(p.chp_of_char(end.offset).object).cloned()
            };
            doc.reclaim_unreachable_objects();
            assert_eq!(shows(&doc).as_ref(), Some(&pic));
            doc.undo();
            assert_eq!(doc.story(id).paras[0].len(), end.offset);
            doc.reclaim_unreachable_objects();
            doc.redo();
            assert_eq!(shows(&doc).as_ref(), Some(&pic), "{id:?}");
            // And one that a visit takes out, while it is no step yet.
            let mut pane = doc.copy_story_for_edit(id);
            let all = Position::new(0, pane.main.paras[0].len());
            pane.delete(MAIN, end, all);
            doc.take_pane_story(id, &pane, caret());
            doc.reclaim_unreachable_objects();
            doc.undo();
            assert_eq!(shows(&doc).as_ref(), Some(&pic), "{id:?}");
        }
    }
}
