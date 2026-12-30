//! Undo and Redo of a document whose notes are also edited in a pane, which
//! hands them back as a visit that Undo takes back, or outside the history.
//! What each note says is kept apart from the document, by the number of its
//! reference, and what each citation names by the title of the work.
use super::cases;
use quill_core::notes::note_ids;
use quill_core::para::chars;
use quill_core::sources::{Citation, CitationEntry, Source, SourceKind};
use quill_core::{Document, Fragment, Position, Selection, StoryId};
use quill_formats::docx::{self, patch::patched, source::DocxSource};
use quill_formats::native;

const NOTES: StoryId = StoryId::Notes;
const BODY: StoryId = StoryId::Main;

/// The paragraphs of each note, in the order of the references.
type Notes = Vec<(u32, Vec<String>)>;

#[derive(Clone, Debug, PartialEq)]
struct Text {
    body: String,
    notes: Notes,
}

/// What Undo or Redo puts back: the text of the body, and of the notes if
/// the step had to do with them.
#[derive(Clone, Debug)]
struct Step {
    body: String,
    notes: Option<Notes>,
}

/// The works that are cited: a letter for each, as long as a citation's mark,
/// its tag and its title. Two that differ have the same tag.
const WORKS: [(char, &str, &str); 3] = [
    ('\u{4e00}', "Smith", "One"),
    ('\u{4e8c}', "Smith", "Two"),
    ('\u{4e09}', "Jones", "Three"),
];

/// A copy of a citation of `work` in another document, with its source.
fn citation(work: usize) -> Fragment {
    let (_, tag, title) = WORKS[work];
    let mut doc = Document::new();
    let mut source = Source::new(tag, SourceKind::Book);
    source.title = title.into();
    doc.add_source(source).unwrap();
    let entries = vec![CitationEntry::new(tag)];
    let start = Position::new(0, 0);
    doc.insert_citation(start, Default::default(), Citation { entries });
    doc.copy(BODY, start, Position::new(0, doc.main.paras[0].len()))
}

/// The text of `p` with the letter of its work for each citation.
fn shown(doc: &Document, p: &quill_core::Paragraph) -> String {
    let letter = |(at, c): (usize, char)| {
        if c != chars::CITATION {
            return c;
        }
        let citation = doc.citation(p.chp_of_char(at).object);
        let citation = citation.expect("a mark without a citation");
        let source = doc.source(&citation.entries[0].tag);
        let title = &source.expect("a citation without a source").title;
        WORKS.iter().find(|work| work.2 == title).unwrap().0
    };
    p.text.char_indices().map(letter).collect()
}

/// The visit to the pane that is the next step, as it began.
struct Visit {
    was: Document,
    notes: Notes,
}

struct Run {
    visit: Option<Visit>,
    doc: Document,
    source: DocxSource,
    text: Text,
    undo: Vec<Step>,
    redo: Vec<Step>,
    saved: Text,
}

fn read(doc: &Document) -> Text {
    let refs = note_ids(&doc.main.paras);
    let ranges = doc.note_ranges();
    assert_eq!(refs.len(), ranges.len(), "a reference without a note");
    let covered: usize = ranges.values().map(|r| r.len()).sum();
    assert!(
        refs.is_empty() || covered == doc.notes.paras.len(),
        "text of no note"
    );
    let note = |id: &u32| {
        let paras = &doc.notes.paras[ranges[id].clone()];
        assert_eq!(note_ids(paras), [*id], "one mark for each note");
        let mut text: Vec<String> = paras.iter().map(|p| shown(doc, p)).collect();
        text[0] = text[0].strip_prefix(chars::FOOTNOTE).unwrap().to_string();
        (*id, text)
    };
    Text {
        body: shown(doc, &doc.main.paras[0]).replace(chars::FOOTNOTE, ""),
        notes: refs.iter().map(note).collect(),
    }
}

fn open(bytes: Vec<u8>) -> (Document, DocxSource) {
    let mut doc = docx::read(&bytes).unwrap();
    doc.keep_in_bounds();
    let source = DocxSource::new(bytes);
    source.identify(&mut doc);
    (doc, source)
}

/// Split a paragraph of a note, join two, type a letter or take one out. The
/// notes are `story` of `doc`: the document's own, or a pane's copy.
fn edit_note(
    doc: &mut Document,
    story: StoryId,
    notes: &mut Notes,
    (what, which, at): (u8, u8, u8),
) {
    if notes.is_empty() {
        return;
    }
    let count = notes.len();
    let note = usize::from(which) % count;
    let before: usize = notes[..note].iter().map(|(_, paras)| paras.len()).sum();
    let paras = &mut notes[note].1;
    let k = usize::from(at) % paras.len();
    // The mark comes before the text of the first paragraph.
    let mark = if k == 0 {
        chars::FOOTNOTE.len_utf8()
    } else {
        0
    };
    let offsets = paras[k].char_indices().map(|(at, _)| at);
    let offsets: Vec<usize> = offsets.chain([paras[k].len()]).collect();
    let offset = offsets[usize::from(at / 7) % offsets.len()];
    let place = |offset| Position::new(before + k, mark + offset);
    match what % 5 {
        4 => {
            let work = usize::from(at) % WORKS.len();
            doc.insert_fragment(story, place(offset), &citation(work));
            paras[k].insert(offset, WORKS[work].0);
        }
        0 => {
            doc.split_paragraph(story, place(offset));
            let rest = paras[k].split_off(offset);
            paras.insert(k + 1, rest);
        }
        1 if k > 0 => {
            let end = Position::new(before + k - 1, doc.story(story).paras[before + k - 1].len());
            doc.delete(story, end, Position::new(before + k, 0));
            let rest = paras.remove(k);
            paras[k - 1].push_str(&rest);
        }
        2 if offset < paras[k].len() => {
            let letter = paras[k].remove(offset);
            doc.delete(story, place(offset), place(offset + letter.len_utf8()));
        }
        _ => {
            let letter = char::from(b'a' + at % 3);
            let look = doc.story(story).paras[before + k].mark_chp;
            doc.insert_text(story, place(offset), &letter.to_string(), look);
            paras[k].insert(offset, letter);
        }
    }
}

impl Run {
    /// Run `f` as one step of the document.
    fn step(&mut self, touches_notes: bool, f: impl FnOnce(&mut Document, &mut Text)) {
        self.end_visit();
        let before = Step {
            body: self.text.body.clone(),
            notes: touches_notes.then(|| self.text.notes.clone()),
        };
        let caret = Selection::caret(Position::new(0, 0));
        self.doc.begin("Step", caret);
        f(&mut self.doc, &mut self.text);
        self.doc.commit(caret);
        self.undo.push(before);
        self.redo.clear();
    }

    /// The visit is a step now, and what is typed in the pane next is another.
    fn end_visit(&mut self) {
        if let Some(visit) = self.visit.take() {
            // One that pasted a citation and took it out again has only the
            // source it brought to take back.
            let has_text = !self.doc.notes.is_the_very(&visit.was.notes);
            self.undo.push(Step {
                body: self.text.body.clone(),
                notes: has_text.then_some(visit.notes),
            });
            self.redo.clear();
        }
    }

    /// Change the notes in a copy and hand them back as the pane does, a time
    /// for each edit. `closed` ends the visit.
    fn visit(&mut self, edits: [(u8, u8, u8); 2], give_up: bool, closed: bool) {
        let caret = Selection::caret(Position::new(0, 0));
        let mut pane = self.doc.copy_story_for_edit(NOTES);
        for edit in edits {
            let was = self.doc.clone();
            let notes = self.text.notes.clone();
            pane.begin("Pane", caret);
            edit_note(&mut pane, BODY, &mut self.text.notes, edit);
            pane.commit(caret);
            self.hand_over(&pane, was, notes);
            self.check();
        }
        if give_up {
            let notes = read_notes(&self.doc, &mut pane);
            let was = self.doc.clone();
            let before = std::mem::replace(&mut self.text.notes, notes);
            self.hand_over(&pane, was, before);
        }
        if closed {
            self.doc.end_visit();
            self.end_visit();
        }
    }

    fn hand_over(&mut self, pane: &Document, was: Document, notes: Notes) {
        let caret = Selection::caret(Position::new(0, 0));
        self.doc.take_pane_story(NOTES, pane, caret);
        let same = |a: &Document, b: &Document| {
            a.notes.is_the_very(&b.notes) && a.sources == b.sources && a.citations == b.citations
        };
        if !same(&was, &self.doc) && self.visit.is_none() {
            self.visit = Some(Visit { was, notes });
        }
        if self.visit.as_ref().is_some_and(|v| same(&v.was, &self.doc)) {
            self.visit = None;
        }
    }

    /// Change the notes in a copy and put them back outside the history.
    fn pane(&mut self, edits: [(u8, u8, u8); 2], give_up: bool) {
        let mut pane = self.doc.copy_story_for_edit(NOTES);
        let mut notes = self.text.notes.clone();
        for edit in edits {
            let caret = Selection::caret(Position::new(0, 0));
            pane.begin("Pane", caret);
            edit_note(&mut pane, BODY, &mut notes, edit);
            pane.commit(caret);
        }
        if give_up {
            while pane.undo().is_some() {}
            notes = self.text.notes.clone();
        }
        let same = self.doc.notes.is_the_very(&pane.main);
        assert!(same || !give_up);
        if !same {
            self.end_visit();
        }
        self.doc
            .import_styled_story(NOTES, &pane.main, &pane.styles, &pane.fonts, &pane.objects);
        self.text.notes = notes;
        if !same {
            // What had to do with the notes is out of reach, and so is all
            // that lies beyond it.
            for steps in [&mut self.undo, &mut self.redo] {
                let last = steps.iter().rposition(|step| step.notes.is_some());
                steps.drain(..last.map_or(0, |at| at + 1));
            }
            assert!(self.doc.is_modified());
        }
    }

    /// Undo, or Redo.
    fn go(&mut self, back: bool) {
        self.end_visit();
        let (from, to) = match back {
            true => (&mut self.undo, &mut self.redo),
            false => (&mut self.redo, &mut self.undo),
        };
        let done = match back {
            true => self.doc.undo(),
            false => self.doc.redo(),
        };
        let Some(step) = from.pop() else {
            assert_eq!(done, None);
            return;
        };
        assert!(done.is_some());
        let body = std::mem::replace(&mut self.text.body, step.body);
        let text = &mut self.text.notes;
        let notes = step.notes.map(|notes| std::mem::replace(text, notes));
        to.push(Step { body, notes });
    }

    /// Save into the .docx if it can hold the changes. If not, `reopen` goes on
    /// with a .qwp, or with a new .docx if `as_docx`.
    fn save(&mut self, reopen: bool, as_docx: bool) {
        self.end_visit();
        if let Ok(bytes) = patched(&self.source, &self.doc, 0) {
            let bytes = bytes.into_owned();
            let (doc, _) = open(bytes.clone());
            let texts = |text: Text| {
                let notes = text.notes.into_iter().map(|(_, paras)| paras);
                (text.body, notes.collect::<Vec<_>>())
            };
            assert_eq!(texts(read(&doc)), texts(self.text.clone()));
            self.source = self.source.edited(bytes.clone(), &self.doc);
            if reopen {
                (self.doc, self.source) = open(bytes);
            }
        } else if reopen && as_docx {
            // The citations pasted in the notes are there too.
            (self.doc, self.source) = open(docx::write(&self.doc, 0));
        } else if reopen {
            self.doc = native::read(&native::write(&self.doc, 0)).unwrap();
        }
        if reopen {
            // The numbers can be others now, the order is the same.
            let ids = note_ids(&self.doc.main.paras);
            assert_eq!(ids.len(), self.text.notes.len());
            for (note, id) in self.text.notes.iter_mut().zip(ids) {
                note.0 = id;
            }
            self.undo.clear();
            self.redo.clear();
        }
        self.doc.mark_saved();
        self.saved = self.text.clone();
    }

    fn check(&self) {
        assert_eq!(read(&self.doc), self.text);
        assert_eq!(
            self.doc.undo_depth(),
            self.undo.len() + usize::from(self.visit.is_some())
        );
        let redo = self.visit.is_none() && !self.redo.is_empty();
        assert_eq!(self.doc.redo_label().is_some(), redo);
        if !self.doc.is_modified() {
            assert_eq!(self.text, self.saved, "unsaved text counts as saved");
        }
    }
}

/// Take back all the edits of `pane` there, and give the notes it has then as
/// they are in `doc`, whose references they belong to.
fn read_notes(doc: &Document, pane: &mut Document) -> Notes {
    while pane.undo().is_some() {}
    let mut with = doc.clone();
    with.notes = pane.main.clone();
    with.sources = pane.sources.clone();
    with.citations = pane.citations.clone();
    read(&with).notes
}

/// Three bytes for each step, after two for the file.
pub fn program(data: &[u8]) {
    let [flags, base, steps @ ..] = data else {
        return;
    };
    let id = 1 + u32::from(*base);
    let (doc, source) = open(cases::package(flags & 1 != 0, id, flags & 2 != 0, false));
    let text = read(&doc);
    let mut run = Run {
        visit: None,
        doc,
        source,
        saved: text.clone(),
        text,
        undo: Vec::new(),
        redo: Vec::new(),
    };
    for &[op, which, at] in steps.as_chunks::<3>().0.iter().take(30) {
        let edit = (op / 16, which, at);
        match op % 16 {
            0..=2 => run.step(!run.text.notes.is_empty(), |doc, text| {
                edit_note(doc, NOTES, &mut text.notes, edit);
                if text.notes.is_empty() {
                    type_in_body(doc, text);
                }
            }),
            3 => run.step(false, type_in_body),
            4 => run.step(false, |doc, text| {
                let end = Position::new(0, doc.main.paras[0].len());
                let work = usize::from(which) % WORKS.len();
                doc.insert_fragment(BODY, end, &citation(work));
                text.body.push(WORKS[work].0);
            }),
            5 => run.step(true, |doc, text| {
                let look = doc.main.paras[0].mark_chp;
                let id = doc.insert_note(Position::new(0, 0), look, None);
                text.notes.insert(0, (id, vec![" ".into()]));
            }),
            6 if !run.text.notes.is_empty() => run.step(true, |doc, text| {
                let gone = usize::from(which) % text.notes.len();
                remove_reference(doc, text.notes.remove(gone).0);
            }),
            7..=9 => run.visit([edit, (which / 16, at, op)], at % 5 == 0, at % 2 == 0),
            // No citation is pasted here: it can take the number of one that
            // Redo would bring back, and that step is forgotten then.
            10 => run.pane(
                [(op / 16 % 4, which, at), (which / 16 % 4, at, op)],
                at % 3 == 0,
            ),
            6 | 11 | 12 => run.go(true),
            13 => run.go(false),
            14 => run.save(false, false),
            _ => run.save(at % 4 == 0, which % 2 == 0),
        }
        run.check();
    }
    run.end_visit();
    run.doc.end_visit();
    while !run.undo.is_empty() {
        run.go(true);
        run.check();
    }
    while !run.redo.is_empty() {
        run.go(false);
        run.check();
    }
}

fn type_in_body(doc: &mut Document, text: &mut Text) {
    let look = doc.main.paras[0].mark_chp;
    let end = Position::new(0, doc.main.paras[0].len());
    doc.insert_text(BODY, end, "x", look);
    text.body.push('x');
}

/// Take out the reference of note `id`, which takes the note with it.
fn remove_reference(doc: &mut Document, id: u32) {
    let mut paras = doc.main.paras.iter().enumerate();
    let found = paras.find_map(|(k, p)| {
        let is_it = |p: &quill_core::para::Paragraph, at: usize| p.chp_of_char(at).object == id;
        let mut marks = p.text.match_indices(chars::FOOTNOTE);
        marks.find_map(|(at, _)| is_it(p, at).then_some((k, at)))
    });
    let (k, at) = found.unwrap();
    let end = at + chars::FOOTNOTE.len_utf8();
    doc.delete(BODY, Position::new(k, at), Position::new(k, end));
}
