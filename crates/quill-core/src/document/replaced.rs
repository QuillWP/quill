//! What Undo and Redo may still do after a story was replaced outside the
//! history, as a pane does with the text it edited.
//!
//! A step names paragraphs by their place in a story, so once the story is
//! another one the step would put its text over the wrong paragraphs, or
//! past the end. Steps are taken back in order, so whatever lies beyond such
//! a step is out of reach as well. Both are forgotten; steps nearer than
//! that are kept.

use super::history::{Record, Refs, Step};
use super::{Document, StoryId};
use crate::para::{Mark, Paragraph, chars};
use crate::props::CharProps;
use crate::styles::StyleSheet;

/// Whether a paragraph ends a section, and so holds that section's headers.
pub(super) fn any_section_break(paras: &[Paragraph]) -> bool {
    paras.iter().any(|p| p.mark == Mark::SectionBreak)
}

fn formats(p: &Paragraph) -> impl Iterator<Item = &CharProps> {
    p.runs
        .iter()
        .map(|r| &r.chp)
        .chain(std::iter::once(&p.mark_chp))
}

impl Document {
    /// Forget the steps that do not fit story `id` as it is now, and those
    /// beyond them. The document stays in the state it was in: it is neither
    /// more nor less modified by this.
    pub(super) fn forget_outdated_steps(&mut self, id: StoryId) {
        let open = self.history.open.as_ref();
        if open.is_some_and(|step| self.is_outdated(step, id)) {
            self.commit_open();
        }
        let outdated = |steps: &[Step]| {
            let last = steps.iter().rposition(|step| self.is_outdated(step, id));
            last.map_or(0, |at| at + 1)
        };
        let undo = outdated(&self.history.undo);
        let redo = outdated(&self.history.redo);
        if undo + redo == 0 {
            return;
        }
        if let Some(step) = self.history.undo.drain(..undo).next_back() {
            self.history.base_id = step.id;
        }
        self.history.redo.drain(..redo);
        self.reclaim_unreachable_objects();
    }

    fn is_outdated(&self, step: &Step, id: StoryId) -> bool {
        step.records.iter().any(|r| self.record_is_outdated(r, id))
    }

    fn record_is_outdated(&self, record: &Record, id: StoryId) -> bool {
        let is_header = id.header_index_checked().is_some();
        // The first section's headers are the document's own. Those of the
        // others are kept with the section's settings, which a step puts
        // back whole.
        let in_section = is_header && self.header_section.min(self.sections().len() - 1) > 0;
        (record.new_len > 0 || !record.old.is_empty()) && record.story == id
            || is_header && record.headers.is_some()
            || in_section && (record.has_break || record.section.is_some())
            || (record.sheet.as_ref()).is_some_and(|sheet| !self.looks_the_same_in(id, sheet))
            || (record.refs.as_ref()).is_some_and(|refs| self.cites_any_of(id, refs))
    }

    /// Whether `sheet` has the styles and lists that story `id` uses just as
    /// the document has them now. The story names them by number, and has
    /// their formatting in its text.
    fn looks_the_same_in(&self, id: StoryId, sheet: &StyleSheet) -> bool {
        let now = &self.styles;
        let same_style = |style| {
            let style = usize::from(style);
            sheet.styles.get(style) == now.styles.get(style)
        };
        let same_character = |c: &CharProps| {
            c.character_style == 0
                || sheet.character(c.character_style) == now.character(c.character_style)
        };
        let same_lists = sheet.numbering == now.numbering;
        self.story(id).paras.iter().all(|p| {
            same_style(p.pap.style)
                && same_style(p.pap.list_back)
                && (same_lists || p.pap.list.is_none())
                && formats(p).all(same_character)
        })
    }

    /// Whether story `id` has the mark of a citation that `refs` puts back
    /// as it was or takes out.
    fn cites_any_of(&self, id: StoryId, refs: &Refs) -> bool {
        self.story(id).paras.iter().any(|p| {
            p.run_bounds().any(|(start, end, chp)| {
                p.text[start..end].contains(chars::CITATION)
                    && refs.citations.iter().any(|(of, _)| *of == chp.object)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character_styles::CharacterFormat;
    use crate::sources::{Citation, CitationEntry};
    use crate::story::{Position, Selection, Story};

    const MAIN: StoryId = StoryId::Main;
    const NOTES: StoryId = StoryId::Notes;
    const HEADER: StoryId = StoryId::Header;

    fn at(para: usize, offset: usize) -> Position {
        Position::new(para, offset)
    }

    /// One step, `label`, that does `f`.
    fn step(doc: &mut Document, label: &'static str, f: impl FnOnce(&mut Document)) {
        doc.begin(label, Selection::caret(at(0, 0)));
        f(doc);
        doc.commit(Selection::caret(at(0, 0)));
    }

    fn type_at(doc: &mut Document, story: StoryId, text: &str) {
        let look = doc.story(story).paras[0].mark_chp;
        doc.insert_text(story, at(0, 0), text, look);
    }

    fn typed(doc: &mut Document, label: &'static str) {
        step(doc, label, |d| type_at(d, MAIN, "x"));
    }

    /// Story `id` as a pane hands it back after typing `text` in it.
    fn from_pane(doc: &Document, id: StoryId, text: &str) -> Story {
        let mut pane = doc.copy_story_for_edit(id);
        type_at(&mut pane, MAIN, text);
        pane.main
    }

    /// The labels of what Undo takes back, in that order, and that each
    /// one comes back with Redo.
    fn undone(doc: &mut Document) -> Vec<&'static str> {
        let mut labels = Vec::new();
        while let Some(label) = doc.undo_label() {
            let was = doc.snapshot_for_save();
            doc.undo().unwrap();
            doc.redo().unwrap();
            assert!(doc.main == was.main && doc.notes == was.notes);
            assert!(doc.section == was.section && doc.headers == was.headers);
            doc.undo().unwrap();
            labels.push(label);
        }
        labels
    }

    fn noted() -> Document {
        let mut doc = crate::text::from_plain_text("One\nTwo");
        doc.insert_note(at(0, 3), CharProps::default(), None);
        doc.forget_history();
        doc
    }

    #[test]
    fn only_steps_nearer_than_an_outdated_one_are_kept() {
        let mut doc = noted();
        typed(&mut doc, "Before");
        step(&mut doc, "Note", |d| type_at(d, NOTES, "n"));
        typed(&mut doc, "After");
        typed(&mut doc, "Last");
        // As many paragraphs as before: the step fits, but would put the
        // older text over what the pane typed.
        let story = from_pane(&doc, NOTES, "pane");
        doc.set_story(NOTES, story.clone());
        assert_eq!(undone(&mut doc), ["Last", "After"]);
        assert_eq!(doc.notes, story);
        assert!(doc.is_modified());
    }

    #[test]
    fn redo_is_kept_up_to_an_outdated_step() {
        let mut doc = noted();
        for label in ["1", "2"] {
            typed(&mut doc, label);
        }
        step(&mut doc, "Note", |d| type_at(d, NOTES, "n"));
        typed(&mut doc, "3");
        while doc.undo().is_some() {}
        let story = from_pane(&doc, NOTES, "pane");
        doc.set_story(NOTES, story.clone());
        for label in ["1", "2"] {
            assert_eq!(doc.redo_label(), Some(label));
            doc.redo();
        }
        assert_eq!(doc.redo(), None);
        assert_eq!(undone(&mut doc), ["2", "1"]);
        assert_eq!(doc.notes, story);
    }

    /// The same text again, letters that got their numbers from a save, and
    /// a look at the story from another section are no reason to forget.
    #[test]
    fn a_story_that_is_the_same_keeps_all_steps() {
        let mut doc = noted();
        step(&mut doc, "Note", |d| type_at(d, NOTES, "n"));
        typed(&mut doc, "Undone");
        doc.undo();
        let mut pane = doc.copy_story_for_edit(NOTES);
        doc.identify_text();
        doc.mark_saved();
        pane.main.take_numbers_of(&doc.notes);
        doc.set_story(NOTES, pane.main);
        assert!(!doc.is_modified());
        assert_eq!(doc.redo_label(), Some("Undone"));
        assert_eq!(undone(&mut doc), ["Note"]);
    }

    #[test]
    fn what_was_saved_is_told_from_what_was_not() {
        let mut doc = noted();
        step(&mut doc, "Note", |d| type_at(d, NOTES, "n"));
        let story = from_pane(&doc, NOTES, "pane");
        let state = doc.state_id();
        doc.set_story(NOTES, story);
        assert_eq!(doc.undo_depth(), 0);
        assert_eq!(doc.state_id(), state, "not taken for a new document");
        assert!(doc.is_modified());
        doc.mark_saved();
        assert!(!doc.is_modified());
        assert_eq!(doc.undo(), None);
        assert!(!doc.is_modified());
        typed(&mut doc, "After");
        assert!(doc.is_modified());
        doc.undo();
        assert!(!doc.is_modified());
        let story = from_pane(&doc, NOTES, "more");
        doc.set_story(NOTES, story);
        doc.redo();
        doc.undo();
        assert!(doc.is_modified(), "the pane's text is in no file");
    }

    /// Steps still open, as when an edit asks something partway through.
    #[test]
    fn an_open_step_is_ended_if_it_is_outdated() {
        let mut doc = noted();
        typed(&mut doc, "Before");
        doc.begin("Open", Selection::caret(at(0, 0)));
        type_at(&mut doc, NOTES, "n");
        let story = from_pane(&doc, NOTES, "pane");
        doc.set_story(NOTES, story);
        doc.commit(Selection::caret(at(0, 0)));
        assert_eq!(doc.undo_label(), None);
    }

    /// A document of two sections, the second with a header of its own if
    /// `own`.
    fn sections(own: bool) -> Document {
        let mut doc = crate::text::from_plain_text("One\nTwo\nThree");
        doc.insert_section_break(at(0, 3));
        if own {
            doc.in_header_section(1, |d| {
                let story = from_pane(d, HEADER, "own");
                d.set_own_story(HEADER, story);
            });
        }
        doc.forget_history();
        doc
    }

    /// The settings of a later section hold its headers, so a step that
    /// puts back the settings, or the text with the break they are kept
    /// at, would lose what was typed in the header.
    #[test]
    fn a_header_of_a_later_section_is_not_lost() {
        for own in [false, true] {
            for which in 0..3 {
                let mut doc = sections(own);
                match which {
                    0 => step(&mut doc, "Columns", |d| {
                        let last = d.main.paras.len() - 1;
                        d.format_sections(last, last, |s| s.columns = 2);
                    }),
                    1 => step(&mut doc, "Break", |d| {
                        d.insert_section_break(at(2, 1));
                    }),
                    _ => step(&mut doc, "Join", |d| {
                        // The first section's text goes into the second.
                        d.delete(MAIN, at(0, 0), at(1, 0));
                        d.insert_section_break(at(1, 1));
                    }),
                }
                typed_after(&mut doc);
                doc.header_section = 1;
                let story = from_pane(&doc, HEADER, "pane");
                doc.set_story(HEADER, story.clone());
                assert_eq!(undone(&mut doc), ["After"], "{own} {which}");
                assert_eq!(doc.header_story(1, HEADER), &story);
            }
        }
    }

    /// Typing in a paragraph that ends no section.
    fn typed_after(doc: &mut Document) {
        step(doc, "After", |d| {
            let last = d.main.paras.len() - 1;
            let look = d.main.paras[last].mark_chp;
            d.insert_text(MAIN, at(last, 0), "x", look);
        });
    }

    /// The first section's headers are not kept with its settings.
    #[test]
    fn the_first_header_leaves_changes_of_sections() {
        let mut doc = sections(true);
        step(&mut doc, "Header", |d| type_at(d, HEADER, "h"));
        step(&mut doc, "Columns", |d| {
            d.format_sections(0, 2, |s| s.columns = 2)
        });
        doc.header_section = 0;
        let footer = from_pane(&doc, StoryId::Footer, "pane");
        doc.set_story(StoryId::Footer, footer);
        assert_eq!(doc.undo_depth(), 2, "the footer is another story");
        let story = from_pane(&doc, HEADER, "pane");
        doc.set_story(HEADER, story);
        assert_eq!(undone(&mut doc), ["Columns"]);
    }

    /// A story names styles by number and has their look in its text.
    #[test]
    fn a_style_the_story_uses_is_not_taken_from_it() {
        let format = CharacterFormat::new(
            CharProps {
                italic: true,
                ..Default::default()
            },
            1 << 3,
        );
        for used in [false, true] {
            let mut doc = noted();
            let mut id = 0;
            step(&mut doc, "Style", |d| {
                id = d.add_character_style("Emphasis", format).unwrap();
            });
            let mut pane = doc.copy_story_for_edit(NOTES);
            type_at(&mut pane, MAIN, "pane");
            if used {
                pane.apply_character_style(MAIN, at(0, 0), at(0, 4), id);
            }
            doc.import_styled_story(NOTES, &pane.main, &pane.styles, &pane.fonts, &pane.objects);
            let left: &[&str] = if used { &[] } else { &["Style"] };
            assert_eq!(undone(&mut doc), left);
            for p in &doc.notes.paras {
                let known = |c: &CharProps| {
                    c.character_style == 0 || doc.styles.character(c.character_style).is_some()
                };
                assert!(formats(p).all(known));
            }

            let mut doc = noted();
            let normal = doc.styles.get(crate::styles::NORMAL).clone();
            let mut style = 0;
            step(&mut doc, "Style", |d| {
                style = d.add_style("Mine", 0, None, normal.pap.clone(), normal.chp);
            });
            let mut story = from_pane(&doc, NOTES, "pane");
            if used {
                story.paras[0].pap.style = style;
            }
            doc.set_story(NOTES, story);
            assert_eq!(undone(&mut doc), left);
            let style = usize::from(doc.notes.paras[0].pap.style);
            assert!(style < doc.styles.styles.len());
        }
    }

    #[test]
    fn a_citation_the_story_has_is_not_taken_from_it() {
        for used in [false, true] {
            let mut doc = noted();
            let citation = Citation {
                entries: vec![CitationEntry {
                    tag: "Smith".into(),
                    ..Default::default()
                }],
            };
            let mut id = 0;
            step(&mut doc, "Cite", |d| {
                id = d
                    .insert_citation(at(1, 0), CharProps::default(), citation)
                    .unwrap();
            });
            let mut story = from_pane(&doc, NOTES, "pane");
            if used {
                let mark = CharProps {
                    object: id,
                    ..Default::default()
                };
                story.paras[0].insert(0, &chars::CITATION.to_string(), mark);
            }
            doc.set_story(NOTES, story);
            let left: &[&str] = if used { &[] } else { &["Cite"] };
            assert_eq!(undone(&mut doc), left);
            assert_eq!(doc.citation(id).is_some(), used);
        }
    }
}
