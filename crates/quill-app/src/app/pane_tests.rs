//! A visit to a pane is one step of the window's Undo.

use super::WinState;
use quill_base::commands::Cmd::{self, Backspace, NewParagraph, Redo, SelectAll, Undo};
use quill_core::{Document, Position, Selection, StoryId};
use quill_view::docview::{Clipboard, DocView};

const NOTES: StoryId = StoryId::Notes;
const HEADER: StoryId = StoryId::Header;

struct Window {
    st: WinState,
    clip: Clipboard,
}

/// All of a document's text that a pane or the window can change.
type Texts = (Vec<String>, Vec<String>, Vec<Vec<String>>);

impl Window {
    fn new(doc: Document) -> Window {
        Window {
            st: WinState::new(DocView::new(doc, "Test".into())),
            clip: Clipboard::without_system(),
        }
    }

    fn exec(&mut self, cmd: Cmd) {
        self.st.view.exec(cmd, false, &mut self.clip);
    }

    fn place(&mut self, para: usize) {
        let end = self.st.view.doc.main.paras[para].len();
        let caret = Selection::caret(Position::new(para, end));
        self.st.view.set_selection(caret);
    }

    fn doc(&self) -> &Document {
        &self.st.main_view().doc
    }

    fn texts(&self) -> Texts {
        let doc = self.doc();
        let text = |story: &quill_core::Story| -> Vec<String> {
            story.paras.iter().map(|p| p.text.clone()).collect()
        };
        let refs = quill_core::notes::note_ids(&doc.main.paras);
        if !refs.is_empty() {
            let marks = quill_core::notes::note_ids(&doc.notes.paras);
            assert_eq!(marks, refs, "each reference has its note");
        }
        let headers = doc.header_sets();
        let headers = headers.iter().map(|(_, set)| text(&set[0])).collect();
        (text(&doc.main), text(&doc.notes), headers)
    }

    /// Undo and Redo each of the steps with these labels, the last one
    /// first, and find each state there was.
    fn goes_over(&mut self, states: &[Texts], labels: &[&str]) {
        assert_eq!(states.len(), labels.len() + 1);
        assert_eq!(&self.texts(), states.last().unwrap());
        for _ in 0..2 {
            for (k, label) in labels.iter().enumerate().rev() {
                assert_eq!(self.st.view.undo_label(), format!("Undo {label}"));
                self.exec(Undo);
                assert_eq!(self.texts(), states[k], "Undo {label}");
            }
            assert!(!self.st.view.can_undo(), "no step more");
            for (k, label) in labels.iter().enumerate() {
                assert_eq!(self.st.view.redo_label(), format!("Redo {label}"));
                self.exec(Redo);
                assert_eq!(self.texts(), states[k + 1], "Redo {label}");
            }
            assert!(!self.st.view.can_redo());
        }
    }
}

fn plain(text: &str) -> Document {
    let mut doc = quill_core::text::from_plain_text(text);
    doc.forget_history();
    doc
}

#[test]
fn typing_a_new_note_and_its_text_are_three_steps() {
    for moves in [false, true] {
        let mut w = Window::new(plain("One"));
        let mut states = vec![w.texts()];
        w.place(0);
        w.st.view.type_text("x");
        states.push(w.texts());
        let id = w.st.view.insert_footnote(None);
        states.push(w.texts());
        w.st.open_note(id);
        for text in ["a", "b", "c"] {
            w.st.view.type_text(text);
            // Drawing hands the text over, and so does a change of focus.
            w.st.sync_pane();
            if moves {
                w.st.focus_main();
                w.st.sync_pane();
                w.st.focus_pane();
            }
        }
        w.exec(NewParagraph);
        w.st.view.type_text("more");
        w.st.close_pane();
        states.push(w.texts());
        assert_eq!(states[3].1.len(), 2);
        w.goes_over(&states, &["Typing", "Footnote", "Footnotes"]);
    }
}

#[test]
fn two_visits_are_two_steps() {
    let mut w = Window::new(plain("One"));
    w.place(0);
    let id = w.st.view.insert_footnote(None);
    w.st.view.doc.forget_history();
    let mut states = vec![w.texts()];
    for text in ["a", "b"] {
        w.st.open_note(id);
        w.st.view.type_text(text);
        w.st.close_pane();
        states.push(w.texts());
    }
    w.goes_over(&states, &["Footnotes", "Footnotes"]);
}

#[test]
fn a_visit_without_a_change_is_no_step() {
    let mut w = Window::new(plain("One"));
    w.place(0);
    let id = w.st.view.insert_footnote(None);
    w.st.view.type_text("x");
    w.exec(Undo);
    w.st.view.doc.mark_saved();
    let was = w.texts();
    for undone in [false, true] {
        w.st.open_note(id);
        if undone {
            w.st.view.type_text("a");
            w.st.sync_pane();
            assert!(w.doc().is_modified());
            assert_eq!(w.doc().redo_label(), None);
            w.exec(Undo);
        }
        w.st.close_pane();
        assert_eq!(w.texts(), was);
        assert!(!w.doc().is_modified());
        assert_eq!(w.st.view.undo_label(), "Undo Footnote");
        assert_eq!(w.st.view.redo_label(), "Redo Typing");
    }
}

#[test]
fn undo_in_the_text_takes_back_the_visit_of_an_open_pane() {
    let mut w = Window::new(plain("One"));
    w.place(0);
    let id = w.st.view.insert_footnote(None);
    let mut states = vec![w.texts()];
    w.st.view.doc.forget_history();
    w.st.open_note(id);
    w.st.view.type_text("abc");
    w.st.focus_main();
    states.push(w.texts());
    // The main text is edited between two edits in the pane.
    w.place(0);
    w.st.view.type_text("x");
    states.push(w.texts());
    w.st.focus_pane();
    w.st.view.type_text("def");
    w.st.focus_main();
    states.push(w.texts());
    w.goes_over(&states, &["Footnotes", "Typing", "Footnotes"]);
    // The pane has the text that Undo brought back, and its Undo does not
    // go on where the window's stopped.
    w.exec(Undo);
    w.st.focus_pane();
    assert_eq!(w.st.view.doc.main, w.doc().notes);
    assert!(!w.st.view.can_undo());
    w.st.view.type_text("!");
    w.st.close_pane();
    assert!(!w.st.view.can_redo());
    assert_eq!(w.st.view.doc.undo_depth(), 3);
}

/// Two notes, the second of them two paragraphs, pasted into the text. This
/// is where Undo ran past the end of the notes.
#[test]
fn pasted_notes_joined_in_the_pane_come_apart_again() {
    let mut w = Window::new(plain("One\nTwo"));
    for para in [0, 1] {
        w.place(para);
        let id = w.st.view.insert_footnote(None);
        w.st.open_note(id);
        w.st.view.type_text("note");
        if para == 1 {
            w.exec(NewParagraph);
            w.st.view.type_text("more");
        }
        w.st.close_pane();
    }
    w.st.view.doc.forget_history();
    let mut states = vec![w.texts()];
    w.exec(SelectAll);
    w.exec(Cmd::Copy);
    w.place(1);
    w.exec(Cmd::Paste);
    states.push(w.texts());
    assert_eq!(states[1].1.len(), 6);
    w.st.open_pane(NOTES);
    for para in [5, 2] {
        w.st.view
            .set_selection(Selection::caret(Position::new(para, 0)));
        w.exec(Backspace);
        w.st.sync_pane();
    }
    w.st.close_pane();
    states.push(w.texts());
    assert_eq!(states[2].1.len(), 4);
    w.goes_over(&states, &["Paste", "Footnotes"]);
}

/// A save in the middle of a visit is a state that Undo comes back to: the
/// visit is a step up to it and another one after it.
#[test]
fn undo_comes_back_to_a_save_in_a_visit() {
    let mut w = Window::new(plain("One"));
    let mut states = vec![w.texts()];
    w.place(0);
    let id = w.st.view.insert_footnote(None);
    states.push(w.texts());
    w.st.open_note(id);
    w.st.view.type_text("saved");
    w.st.sync_pane();
    w.st.main_view_mut().doc.mark_saved();
    states.push(w.texts());
    w.st.sync_pane();
    assert!(!w.doc().is_modified());
    w.st.view.type_text(" not");
    w.st.close_pane();
    states.push(w.texts());
    assert!(w.doc().is_modified());
    w.goes_over(&states, &["Footnote", "Footnotes", "Footnotes"]);
    w.exec(Undo);
    assert!(!w.doc().is_modified(), "this is what was saved");
    w.exec(Undo);
    assert!(w.doc().is_modified());
    w.exec(Redo);
    assert!(!w.doc().is_modified());
    // An edit after Undo is not the saved state, though the visit it
    // replaces was made from it.
    w.exec(Undo);
    w.st.open_note(id);
    w.st.view.type_text("other");
    w.st.close_pane();
    assert!(w.doc().is_modified());
    assert_eq!(w.st.view.doc.undo_depth(), 2);
}

/// The pane's own Undo goes back over a save. The window has that as a step
/// too, since the saved text is still one to come back to.
#[test]
fn the_panes_undo_over_a_save_is_a_change() {
    let mut w = Window::new(plain("One"));
    w.place(0);
    let id = w.st.view.insert_footnote(None);
    w.st.view.doc.forget_history();
    let mut states = vec![w.texts()];
    w.st.open_note(id);
    w.st.view.type_text("saved");
    w.st.sync_pane();
    w.st.main_view_mut().doc.mark_saved();
    states.push(w.texts());
    w.exec(Undo);
    w.st.close_pane();
    states.push(w.texts());
    assert_eq!(states[0], states[2]);
    assert!(w.doc().is_modified());
    w.goes_over(&states, &["Footnotes", "Footnotes"]);
    w.exec(Undo);
    assert!(!w.doc().is_modified());
}

/// Three sections: the second and third show the header of the first, or
/// have their own that says the same.
fn sections(own: bool) -> Document {
    let mut doc = quill_core::text::from_plain_text("One\nTwo\nThree");
    let header = quill_core::text::from_plain_text("Head").main;
    doc.set_story(HEADER, header.clone());
    doc.set_story(StoryId::FirstFooter, header.clone());
    doc.insert_section_break(Position::new(1, 3));
    doc.insert_section_break(Position::new(0, 3));
    if own {
        doc.header_section = 1;
        doc.set_own_story(HEADER, header);
        doc.header_section = 0;
    }
    doc.forget_history();
    doc
}

/// Undo of an edit that gave a section a header of its own shares the one
/// before again: a change of that one shows in both. A section that had its
/// own keeps it, though it says the same.
#[test]
fn undo_shares_a_header_again() {
    for story in [HEADER, StoryId::FirstFooter, StoryId::EvenHeader] {
        for (own, section) in [(false, 1), (false, 2), (true, 1), (true, 2)] {
            let mut w = Window::new(sections(own));
            let had: Vec<bool> = (0..3).map(|k| w.doc().has_own_headers(k)).collect();
            assert_eq!(had, [true, own, false]);
            let has = |w: &Window| {
                (0..3)
                    .map(|k| w.doc().has_own_headers(k))
                    .collect::<Vec<_>>()
            };
            let before = w.doc().compact_for_save();
            let same = |w: &Window| w.doc().compact_for_save().saved_difference(&before);

            // Undone in the pane, and nothing has changed.
            w.st.open_pane_in(story, section);
            w.st.view.type_text("X");
            w.st.sync_pane();
            assert!(w.doc().has_own_headers(section));
            w.exec(Undo);
            w.st.sync_pane();
            w.st.close_pane();
            assert_eq!((has(&w), same(&w)), (had.clone(), None));
            assert!(w.doc().main == before.main && !w.st.view.can_undo());

            // Undone in the window.
            w.st.open_pane_in(story, section);
            w.st.view.type_text("X");
            w.st.close_pane();
            let after = w.doc().compact_for_save();
            assert!(w.doc().has_own_headers(section));
            for _ in 0..2 {
                w.exec(Undo);
                assert_eq!((has(&w), same(&w)), (had.clone(), None), "{own} {section}");
                assert!(w.doc().main == before.main);
                w.exec(Redo);
                let now = w.doc().compact_for_save();
                assert!(now.main == after.main);
                assert_eq!(now.saved_difference(&after), None);
            }
            w.exec(Undo);
            assert!(!w.doc().is_modified());

            // The first section's shows where it is shared.
            w.st.open_pane_in(story, 0);
            w.st.view.type_text("First");
            w.st.close_pane();
            let shows = |k: usize| {
                let text = &w.doc().header_story(k, story).paras[0].text;
                text.contains("First")
            };
            assert_eq!([shows(0), shows(1), shows(2)], [true, !own, !own]);
        }
    }
}

#[test]
fn a_header_and_then_a_footer_are_a_step_each() {
    let mut w = Window::new(sections(false));
    let mut states = vec![w.texts()];
    w.st.open_pane_in(HEADER, 1);
    w.st.view.type_text("a");
    w.st.open_pane_in(StoryId::Footer, 1);
    states.push(w.texts());
    w.st.view.type_text("b");
    w.st.open_pane_in(HEADER, 2);
    states.push(w.texts());
    w.st.view.type_text("c");
    w.st.close_pane();
    states.push(w.texts());
    w.goes_over(&states, &["Header", "Footer", "Header"]);
    // With changes of the sections before and after.
    let last = w.doc().main.paras.len() - 1;
    w.place(last);
    let section = quill_core::SectionProps {
        columns: 2,
        ..w.doc().section.clone()
    };
    w.st.view.set_last_section("Section", section);
    states.push(w.texts());
    w.st.open_pane_in(HEADER, 2);
    w.st.view.type_text("d");
    w.st.close_pane();
    states.push(w.texts());
    w.goes_over(
        &states,
        &["Header", "Footer", "Header", "Section", "Header"],
    );
}

#[test]
fn a_comment_edited_in_its_pane_is_a_step() {
    let mut w = Window::new(plain("One"));
    let at = Position::new(0, 0);
    let id =
        w.st.view
            .doc
            .insert_annotation(at, Default::default(), Default::default());
    w.st.view.doc.forget_history();
    let was = w.doc().annotations.clone();
    w.st.open_note_in(StoryId::Annotations, id);
    w.st.view.type_text("comment");
    w.st.close_pane();
    let now = w.doc().annotations.clone();
    assert_ne!(now, was);
    assert_eq!(w.st.view.undo_label(), "Undo Comments");
    w.exec(Undo);
    assert_eq!(w.doc().annotations, was);
    w.exec(Redo);
    assert_eq!(w.doc().annotations, now);
}

/// Two notes, the second of two paragraphs, and the footnote pane open on
/// them.
fn two_notes(tracked: bool) -> Window {
    let mut w = Window::new(plain("One\nTwo"));
    for (para, text) in [(0, "first"), (1, "second")] {
        w.place(para);
        let id = w.st.view.insert_footnote(None);
        w.st.open_note(id);
        w.st.view.type_text(text);
        if para == 1 {
            w.exec(NewParagraph);
            w.st.view.type_text("more");
        }
        w.st.close_pane();
    }
    w.st.view.doc.props.track_changes = tracked;
    w.st.view.doc.author = "Ada".into();
    w.st.view.doc.forget_history();
    w.st.open_pane(NOTES);
    w
}

/// The text of the notes, with a star for each mark.
fn shown(w: &Window) -> Vec<String> {
    let mark = quill_core::para::chars::FOOTNOTE;
    let notes = w.texts().1.into_iter();
    notes.map(|text| text.replace(mark, "*")).collect()
}

/// `texts` checks that each reference still has its note.
#[test]
fn deleting_all_in_the_footnote_pane_leaves_empty_notes() {
    for cmd in [Backspace, Cmd::DeleteForward, Cmd::Clear, Cmd::Cut] {
        let mut w = two_notes(false);
        let was = w.texts();
        w.exec(SelectAll);
        w.exec(cmd);
        w.st.sync_pane();
        assert_eq!(shown(&w), ["* ", "* "], "{cmd:?}");
        // What is typed next is in the first note, after its mark.
        w.st.view.type_text("New");
        w.st.close_pane();
        assert_eq!(shown(&w), ["* New", "* "], "{cmd:?}");
        w.exec(Undo);
        assert_eq!(w.texts(), was, "{cmd:?}");
        w.exec(Redo);
        assert_eq!(shown(&w), ["* New", "* "], "{cmd:?}");
    }
}

#[test]
fn typing_and_pasting_over_all_notes_keep_their_marks() {
    let mut w = two_notes(false);
    w.exec(SelectAll);
    w.st.view.type_text("New");
    w.st.sync_pane();
    assert_eq!(shown(&w), ["* New", "* "]);
    // Their marks do not come with text cut or copied from the pane.
    for cmd in [Cmd::Cut, Cmd::Copy] {
        let mut w = two_notes(false);
        w.exec(SelectAll);
        w.exec(cmd);
        w.exec(Cmd::Paste);
        w.st.close_pane();
        assert_eq!(shown(&w), ["* first", "second", "more", "* "], "{cmd:?}");
        w.place(0);
        w.exec(Cmd::Paste);
        assert_eq!(quill_core::notes::note_ids(&w.doc().main.paras).len(), 2);
    }
}

#[test]
fn review_mark_edits_straddle_a_saved_visit() {
    let mut w = two_notes(false);
    let original = w.texts();
    w.st.view
        .set_selection(Selection::caret(Position::new(1, 0)));
    w.st.view.type_text("X");
    w.st.sync_pane();
    w.st.main_view_mut().doc.mark_saved();
    let saved = w.texts();
    assert_eq!(shown(&w), ["* first", "* Xsecond", "more"]);
    w.exec(SelectAll);
    w.st.view.type_text("New");
    w.st.close_pane();
    assert_eq!(shown(&w), ["* New", "* "]);
    w.exec(Undo);
    assert_eq!(w.texts(), saved);
    assert!(!w.doc().is_modified());
    w.exec(Undo);
    assert_eq!(w.texts(), original);
    w.exec(Redo);
    assert_eq!(w.texts(), saved);
    assert!(!w.doc().is_modified());
    w.exec(Redo);
    assert_eq!(shown(&w), ["* New", "* "]);
    assert!(w.doc().is_modified());
}

/// A selection from the middle of one note to the middle of the next.
#[test]
fn deleting_across_two_notes_does_not_join_them() {
    let mut w = two_notes(false);
    let at = |para, text: &str, w: &Window| {
        Position::new(
            para,
            w.st.view.doc.main.paras[para].text.find(text).unwrap(),
        )
    };
    let sel = Selection::new(at(0, "rst", &w), at(1, "cond", &w));
    w.st.view.set_selection(sel);
    w.exec(Backspace);
    w.st.sync_pane();
    assert_eq!(shown(&w), ["* fi", "* cond", "more"]);
    // Paragraphs of one note do join.
    w.st.view
        .set_selection(Selection::caret(Position::new(2, 0)));
    w.exec(Backspace);
    w.st.sync_pane();
    assert_eq!(shown(&w), ["* fi", "* condmore"]);
}

/// A key at the edge of a note does nothing, however often it is pressed, and
/// does not move on into the next one.
#[test]
fn a_key_at_the_edge_of_a_note_does_nothing() {
    for tracked in [false, true] {
        let w = two_notes(tracked);
        let was = shown(&w);
        let mark = quill_core::para::chars::FOOTNOTE.len_utf8();
        let end = w.st.view.doc.main.paras[0].len();
        for (cmd, at) in [
            (Backspace, Position::new(1, mark)),
            (Backspace, Position::new(1, 0)),
            (Cmd::DeletePrevWord, Position::new(1, mark)),
            (Cmd::DeletePrevWord, Position::new(1, 0)),
            (Cmd::DeleteForward, Position::new(0, end)),
            (Cmd::DeleteForward, Position::new(1, 0)),
            (Cmd::DeleteNextWord, Position::new(0, end)),
        ] {
            let mut w = two_notes(tracked);
            w.st.view.set_selection(Selection::caret(at));
            for _ in 0..3 {
                w.exec(cmd);
            }
            w.st.sync_pane();
            assert_eq!(shown(&w), was, "{cmd:?} {at:?}");
            assert_eq!(w.st.view.sel, Selection::caret(at), "{cmd:?} {at:?}");
            assert!(!w.st.view.can_undo(), "{cmd:?} {at:?}");
        }
    }
}

/// With Track Changes the text stays, deleted, and only when that is accepted
/// does it go. The notes stay.
#[test]
fn tracked_deletion_of_all_notes_leaves_their_marks() {
    let mut w = two_notes(true);
    let was = shown(&w);
    w.exec(SelectAll);
    w.exec(Backspace);
    w.st.close_pane();
    assert_eq!(shown(&w), was);
    let mut doc = w.doc().clone();
    let is_deleted = |rev| quill_core::revision::is_deleted(rev);
    for p in &doc.notes.paras {
        for (start, _, chp) in p.run_bounds() {
            let is_mark = p.text[start..].starts_with(quill_core::para::chars::FOOTNOTE);
            assert!(!is_mark || !is_deleted(chp.rev), "the mark is not deleted");
        }
    }
    let end = Position::new(
        doc.notes.paras.len() - 1,
        doc.notes.paras.last().unwrap().len(),
    );
    doc.accept_changes(NOTES, Position::new(0, 0), end);
    let refs = quill_core::notes::note_ids(&doc.main.paras);
    assert_eq!(quill_core::notes::note_ids(&doc.notes.paras), refs);
    assert_eq!(doc.note_ranges().len(), 2);
}

/// A way to put something in, by name, and the note's first paragraph then.
type Put = (&'static str, fn(&mut Window), String);

/// With the insertion point in front of a note's mark, what is put in goes
/// after the mark. `texts` checks that each reference still has its note.
#[test]
fn text_put_in_front_of_a_mark_goes_after_it() {
    let own = quill_core::para::chars::FOOTNOTE.len_utf8() + 1;
    for tracked in [false, true] {
        for note in [0, 1] {
            let front = Selection::caret(Position::new(note, 0));
            let start = Position::new(note, own);
            let text = ["first", "second"][note];
            let puts: [Put; 6] = [
                ("type", |w| w.st.view.type_text("X"), format!("* X{text}")),
                (
                    "type twice",
                    |w| {
                        w.st.view.type_text("X");
                        w.st.view.type_text("y");
                    },
                    format!("* Xy{text}"),
                ),
                // As after the mark, this is not the start of a sentence.
                ("small", |w| w.st.view.type_text("x"), format!("* x{text}")),
                (
                    "replace",
                    |w| {
                        let from = w.st.view.sel.focus;
                        let to = Position::new(from.para, from.offset + 3);
                        w.st.view.set_selection(Selection::new(from, to));
                        w.st.view.type_text("X");
                    },
                    format!("* X{text}"),
                ),
                ("return", |w| w.exec(NewParagraph), "* ".into()),
                ("paste", |w| w.exec(Cmd::Paste), format!("* mor{text}")),
            ];
            for (what, put, expected) in puts {
                let mut w = two_notes(tracked);
                let was = w.texts();
                let copied = Selection::new(Position::new(2, 0), Position::new(2, 3));
                w.st.view.set_selection(copied);
                w.exec(Cmd::Copy);
                w.st.view.set_selection(front);
                put(&mut w);
                assert!(w.st.view.sel.focus > start, "{what}");
                w.st.close_pane();
                let is = shown(&w);
                assert_eq!(is[note], expected, "{what} {note} {tracked}");
                if what == "return" {
                    assert_eq!(is[note + 1], text);
                }
                w.exec(Undo);
                assert_eq!(w.texts(), was, "{what} {note} {tracked}");
            }
        }
    }
}

/// The same for text that a tool puts at a place, not at the insertion point.
#[test]
fn a_document_puts_no_text_before_a_mark() {
    let front = Position::new(1, 0);
    let main = StoryId::Main;
    let w = two_notes(false);
    let copy =
        w.st.view
            .doc
            .copy(main, Position::new(2, 0), Position::new(2, 4));
    let puts: [&dyn Fn(&mut Document) -> Position; 3] = [
        &|doc| doc.insert_text(main, front, "more", Default::default()),
        &|doc| doc.insert_fragment(main, front, &copy),
        &|doc| doc.split_paragraph(main, front),
    ];
    for (put, expected) in puts.into_iter().zip(["* moresecond", "* moresecond", "* "]) {
        let mut w = two_notes(false);
        let end = put(&mut w.st.view.doc);
        let rest = &w.st.view.doc.main.paras[end.para].text[end.offset..];
        assert_eq!(rest, "second");
        w.st.close_pane();
        assert_eq!(shown(&w)[1], expected);
    }
}
