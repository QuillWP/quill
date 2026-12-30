//! Citations in a .docx stay citations when it is opened, saved and opened
//! again, in the text and in notes, each with one entry of its own.

#[path = "support/note_citations.rs"]
#[allow(dead_code)]
mod cases;

use cases::{assert_one_each, cited_by_place, control, field, open, package};
use quill_core::para::chars;
use quill_core::props::CharProps;
use quill_core::{Document, Position, Selection, StoryId};
use quill_formats::docx::{
    self,
    patch::{Uncovered, patched},
    source::DocxSource,
};

const SMITH: &[&str] = &[" CITATION Smi20 \\l 1033 "];
const JONES: &[&str] = &[" CITATION Jon21 \\l 1033 "];

/// A field makes one citation, whether or not it has a stored result, and two
/// of one work are two.
#[test]
fn a_field_makes_one_citation() {
    let shown = Some("(Smith, 2020)");
    let one = field(SMITH, shown, "");
    let bare = field(SMITH, None, "");
    let other = field(JONES, shown, "");
    for (main, tags) in [
        (one.clone(), &["Smi20"][..]),
        (control(1, &one), &["Smi20"]),
        (bare.clone(), &["Smi20"]),
        (format!("{one}{one}"), &["Smi20", "Smi20"]),
        (format!("{one}{other}{bare}"), &["Smi20", "Jon21", "Smi20"]),
    ] {
        let mut doc = open(&package(&main, [""; 3])).1;
        for _ in 0..3 {
            assert_eq!(cited_by_place(&doc)[0].concat(), tags, "{main}");
            assert_one_each(&doc);
            assert_eq!(doc.sources.len(), cases::WORKS.len());
            doc = open(&docx::write(&doc, 0)).1;
        }
    }
}

/// The short form of a field is the text it shows, as before, and so is one
/// that names a work the file does not have. Neither makes a citation.
#[test]
fn a_field_that_stays_text_makes_no_citation() {
    let simple = r#"<w:fldSimple w:instr=" CITATION Smi20 "><w:r><w:t>(Smith, 2020)</w:t></w:r></w:fldSimple>"#;
    let unknown = field(&[" CITATION Nobody "], Some("(Smith, 2020)"), "");
    for main in [simple, &unknown] {
        let doc = open(&package(main, [""; 3])).1;
        assert_eq!(doc.main.paras[0].text, "First(Smith, 2020)");
        assert!(doc.citations.is_empty());
    }
}

/// Fields in the notes are citations as those in the text are, in the note
/// and in the order they stand in the file.
#[test]
fn citations_in_notes_are_read() {
    let shown = Some("(Smith, 2020)");
    let one = control(1, &field(SMITH, shown, ""));
    let split = field(
        &[" CITA", "TION Jon", "21 \\p 7", "-9 \\l 1033 "],
        shown,
        "",
    );
    let many = field(
        &[r#" CITATION smi20 \f "see " \m Jon21 "A&B" \n "#],
        shown,
        "",
    );
    let bare = field(SMITH, None, "");
    let file = package(&one, [&format!("{one}{split}"), &many, &bare]);
    let mut doc = open(&file).1;
    for pass in 0..3 {
        let expected: [&[&[&str]]; 4] = [
            &[&["Smi20"]],
            &[&["Smi20"], &["Jon21"]],
            &[&["smi20", "Jon21", "A&B"]],
            &[&["Smi20"]],
        ];
        assert_eq!(cited_by_place(&doc), expected, "pass {pass}");
        assert_one_each(&doc);
        assert_eq!(doc.sources.len(), cases::WORKS.len());
        let ids = doc.citation_ids();
        let entry = |k: usize| &doc.citation(ids[k]).unwrap().entries[0];
        assert_eq!(entry(2).pages, "7-9");
        assert_eq!((&*entry(3).prefix, entry(3).no_author), ("see ", true));
        let labels = doc.citation_labels();
        assert!(labels[&ids[2]].contains(", pp. 7"), "{labels:?}");
        // What Word stored is not beside what Quill shows.
        assert!(!doc.notes.paras.iter().any(|p| p.text.contains("2020")));

        let bytes = docx::write(&doc, 0);
        // Quill writes all notes as one kind, each with its own number.
        let notes = [cases::FOOTNOTES, cases::ENDNOTES]
            .map(|name| cases::parts(&bytes).into_iter().find(|(n, _)| n == name))
            .into_iter()
            .flatten()
            .map(|(_, xml)| String::from_utf8(xml).unwrap())
            .collect::<String>();
        assert_eq!(notes.matches(" CITATION ").count(), 4);
        for label in ids[1..].iter().map(|id| &labels[id]) {
            assert!(notes.contains(&cases::escaped(label)), "{label}");
        }
        doc = open(&bytes).1;
    }
}

/// A note that a header refers to is put there as its words. They have what
/// its citation shows, and the citation is not left behind with no mark.
#[test]
fn a_citation_in_a_note_of_a_header_is_its_text() {
    let one = control(1, &field(SMITH, Some("(Smith, 2020)"), ""));
    let file = cases::with_header(&package("", [&one, "", ""]), 5);
    let doc = open(&file).1;
    let header = &doc.story(quill_core::StoryId::Header).paras[0].text;
    assert_eq!(header, "HeadSame(Smith, 2020).");
    assert_eq!(cited_by_place(&doc)[1].concat(), ["Smi20"]);
    assert_one_each(&doc);
    // One that nothing else refers to.
    let main = r#"<w:r><w:footnoteReference w:id="5"/></w:r>"#;
    let xml = cases::part(&file, cases::MAIN).replace(main, "");
    let doc = open(&cases::with_part(&file, cases::MAIN, &xml)).1;
    let header = &doc.story(quill_core::StoryId::Header).paras[0].text;
    assert_eq!(header, "HeadSame(Smith, 2020).");
    assert_one_each(&doc);
}

/// Of two notes with one number the last is read. The citations of the other
/// go with it.
#[test]
fn a_note_that_is_not_kept_leaves_no_citation() {
    let one = control(1, &field(SMITH, Some("(Smith, 2020)"), ""));
    let file = package("", [&one, &one, ""]);
    let xml = cases::part(&file, cases::FOOTNOTES).replace(r#"w:id="2""#, r#"w:id="5""#);
    let doc = open(&cases::with_part(&file, cases::FOOTNOTES, &xml)).1;
    assert_eq!(doc.citation_ids().len(), 1);
    assert_one_each(&doc);
}

/// Headers and comments hold no citations, as before.
#[test]
fn a_citation_in_a_header_stays_text() {
    let one = field(SMITH, Some("(Smith, 2020)"), "");
    let file = cases::with_header(&package("", [""; 3]), 5);
    let mark = r#"<w:r><w:footnoteReference w:id="5"/></w:r>"#;
    let xml = cases::part(&file, cases::HEADER).replace(mark, &one);
    let doc = open(&cases::with_part(&file, cases::HEADER, &xml)).1;
    let header = &doc.story(quill_core::StoryId::Header).paras[0].text;
    assert_eq!(header, "Head(Smith, 2020)");
    assert!(doc.citations.is_empty());
}

/// Type `text` in a paragraph of `story` after `offset` bytes.
fn type_at(doc: &mut Document, story: StoryId, (para, offset): (usize, usize), text: &str) {
    let look = CharProps {
        object: 0,
        ..doc.story(story).paras[para].chp_at(offset)
    };
    doc.insert_text(story, Position::new(para, offset), text, look);
}

/// Save `doc` in its own file, and open that. Only the parts that `changed`
/// names differ, each by just the text that it gives.
fn save(
    (source, doc): (DocxSource, Document),
    changed: &[(&str, &str, &str)],
) -> (DocxSource, Document) {
    let saved = patched(&source, &doc, 0).unwrap().into_owned();
    let mut expected = cases::parts(source.bytes());
    for (name, was, is) in changed {
        let part = expected.iter_mut().find(|(part, _)| part == name).unwrap();
        let text = String::from_utf8(part.1.clone()).unwrap();
        assert!(text.contains(was), "{was}");
        part.1 = text.replacen(was, is, 1).into_bytes();
    }
    for ((name, was), (_, is)) in expected.iter().zip(cases::parts(&saved)) {
        let [was, is] = [was, &is].map(|bytes| String::from_utf8_lossy(bytes));
        assert_eq!(is, was, "{name}");
    }
    let (next, back) = open(&saved);
    assert_eq!((&back.main, &back.notes), (&doc.main, &doc.notes));
    assert_eq!(back.citations, doc.citations);
    (next, back)
}

/// Fields that Quill cannot say all of, or reads as text: whether the notes
/// have a citation for it.
fn fields_to_keep() -> Vec<(&'static str, String, bool)> {
    let shown = Some("(as Word had it)");
    let zotero = r#" ADDIN ZOTERO_ITEM CSL_CITATION {"citationID":"x"} "#;
    let nested = format!(
        r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> CITATION Smi20 \p </w:instrText></w:r>{}<w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>(nested)</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#,
        field(&[" PAGE "], Some("4"), "")
    );
    let control = |f: &str| control(9, f);
    vec![
        ("plain", control(&field(SMITH, shown, "")), true),
        ("switch", control(&field(&[r" CITATION Smi20 \v 3 \q x \* MERGEFORMAT "], shown, "")), true),
        ("missing second", control(&field(&[r" CITATION Smi20 \m Nobody "], shown, "")), true),
        ("locked", control(&field(SMITH, shown, r#" w:fldLock="1""#)), true),
        ("dirty", control(&field(SMITH, shown, r#" w:dirty="true""#)), true),
        ("no result", control(&field(SMITH, None, "")), true),
        ("nested", nested, true),
        ("unknown", control(&field(&[" CITATION Nobody "], shown, "")), false),
        ("no tag", control(&field(&[" CITATION "], shown, "")), false),
        ("zotero", field(&[zotero], shown, ""), false),
        (
            "simple",
            r#"<w:fldSimple w:instr=" CITATION Smi20 "><w:r><w:t>(simple)</w:t></w:r></w:fldSimple>"#.into(),
            false,
        ),
    ]
}

/// Edits of the text and beside a field in a note, saved in the file each
/// time, leave every byte of the field and all other parts as they were.
#[test]
fn saving_in_place_keeps_the_fields_of_notes() {
    let (mut worked, mut refused) = (Vec::new(), Vec::new());
    for (name, xml, is_citation) in fields_to_keep() {
        for k in 0..3 {
            let mut notes = [""; 3];
            notes[k] = &xml;
            let file = package("", notes);
            let (source, mut doc) = open(&file);
            let count = usize::from(is_citation);
            assert_eq!(cited_by_place(&doc)[k + 1].len(), count, "{name}");
            assert_one_each(&doc);
            // Nothing is changed.
            assert_eq!(patched(&source, &doc, 0).unwrap(), file, "{name}");

            type_at(&mut doc, StoryId::Main, (0, 5), "!");
            let first = [(cases::MAIN, "First<", "First!<")];
            let (source, mut doc) = save((source, doc), &first);
            let part = if k == 2 {
                cases::ENDNOTES
            } else {
                cases::FOOTNOTES
            };
            let len = doc.notes.paras[k].len();
            type_at(&mut doc, StoryId::Notes, (k, len), "?");
            let end = format!("{xml}<w:r><w:t>.");
            let saved = patched(&source, &doc, 0).map(|_| ());
            if let Err(why) = saved {
                refused.push(format!("{name} {k} {why:?}"));
                continue;
            }
            let after = [(part, &*end, &*format!("{end}?"))];
            let (source, mut doc) = save((source, doc), &after);
            // In front of the field, after the word before it.
            let at = doc.notes.paras[k].text.find("Same").unwrap() + 4;
            type_at(&mut doc, StoryId::Notes, (k, at), "&");
            let (was, is) = (
                format!("Same</w:t></w:r>{xml}"),
                format!("Same&amp;</w:t></w:r>{xml}"),
            );
            save((source, doc), &[(part, &was, &is)]);
            worked.push(name);
        }
    }
    assert_eq!(refused, Vec::<String>::new(), "{worked:?}");
}

/// Take citation `n` of paragraph `para` of `story` out, as Delete does.
fn delete(doc: &mut Document, story: StoryId, (para, n): (usize, usize)) {
    let text = &doc.story(story).paras[para].text;
    let (at, mark) = text.match_indices(chars::CITATION).nth(n).unwrap();
    let (start, end) = (
        Position::new(para, at),
        Position::new(para, at + mark.len()),
    );
    doc.begin("Delete", Selection::caret(start));
    doc.delete(story, start, end);
    doc.commit(Selection::caret(start));
}

/// `file` with the first `gone` in its part `name` taken out.
fn without(file: &[u8], name: &str, gone: &str) -> Vec<(String, Vec<u8>)> {
    let xml = cases::part(file, name);
    assert!(xml.contains(gone));
    let xml = xml.replacen(gone, "", 1).into_bytes();
    let parts = cases::parts(file).into_iter();
    parts
        .map(|(is, data)| {
            if is == name {
                (is, xml.clone())
            } else {
                (is, data)
            }
        })
        .collect()
}

/// A citation that goes from the text or a note takes its own field and
/// control out of the file and nothing else, also when others are just like
/// it. The next saves and Undo go on from there.
#[test]
fn a_deleted_citation_takes_its_own_field_out() {
    let inner = field(SMITH, Some("(Smith, 2020)"), "");
    let all = [7, 8, 9].map(|id| control(id, &inner));
    let some = all.join("<w:r><w:t>x</w:t></w:r>");
    let other = control(4, &field(JONES, Some("(Jones, 2021)"), ""));
    // Where the three are: the text, a footnote or the endnote. What is in
    // the others has the numbers before and after them.
    for place in [0, 1, 3] {
        for (n, own) in all.iter().enumerate() {
            let mut texts = [&*other; 4];
            texts[place] = &some;
            let [main, notes @ ..] = texts;
            let file = package(main, notes);
            let (source, mut doc) = open(&file);
            let story = [StoryId::Main, StoryId::Notes][place.min(1)];
            let para = place.saturating_sub(1);
            delete(&mut doc, story, (para, n));
            let saved = patched(&source, &doc, 0).unwrap().into_owned();
            let name = [cases::MAIN, cases::FOOTNOTES, "", cases::ENDNOTES][place];
            assert_eq!(cases::parts(&saved), without(&file, name, own));
            let back = open(&saved).1;
            assert_one_each(&back);
            assert!(cases::said(&back) == cases::said(&doc));

            // The document has other numbers than the file from here on.
            let edited = source.edited(saved.clone(), &doc);
            assert_eq!(patched(&edited, &doc, 0).unwrap(), saved);
            let word = doc.notes.paras[1].text.find("Same").unwrap();
            type_at(&mut doc, StoryId::Notes, (1, word + 4), "?");
            let typed = patched(&edited, &doc, 0).unwrap().into_owned();
            let edited = edited.edited(typed, &doc);
            assert_eq!(patched(&edited, &doc, 0).unwrap(), edited.bytes());
            doc.undo();
            let edited = edited.edited(patched(&edited, &doc, 0).unwrap().into_owned(), &doc);
            assert_eq!(cases::parts(edited.bytes()), cases::parts(&saved));
            doc.undo();
            let edited = edited.edited(patched(&edited, &doc, 0).unwrap().into_owned(), &doc);
            assert_eq!(cases::parts(edited.bytes()), cases::parts(&file));
            doc.redo();
            let again = patched(&edited, &doc, 0).unwrap();
            assert_eq!(cases::parts(&again), cases::parts(&saved));
        }
    }
}

/// Undo past a save gives the file that there was. With another edit of the
/// notes after it there was no such file, and the field is not made up.
#[test]
fn a_citation_that_is_back_with_another_edit_is_refused() {
    let one = control(1, &field(SMITH, Some("(Smith, 2020)"), ""));
    let file = package("", [&one, "", ""]);
    // In the same note, and in another.
    for para in [0, 1] {
        let (edited, mut doc) = with_one_deleted(&file, (0, 0));
        doc.undo();
        let end = doc.notes.paras[para].text.len();
        type_at(&mut doc, StoryId::Notes, (para, end), "!");
        let why = patched(&edited, &doc, 0).unwrap_err();
        assert_eq!(why, Uncovered::Other("citations"));
        doc.undo();
        assert_eq!(patched(&edited, &doc, 0).unwrap(), file);
    }
}

/// `file` once citation `n` of a note was deleted and that saved.
fn with_one_deleted(file: &[u8], (para, n): (usize, usize)) -> (DocxSource, Document) {
    let (source, mut doc) = open(file);
    delete(&mut doc, StoryId::Notes, (para, n));
    let saved = patched(&source, &doc, 0).unwrap().into_owned();
    (source.edited(saved, &doc), doc)
}

/// Type `text` in the main text, as a step that Undo can take back.
fn type_in_text(doc: &mut Document, at: (usize, usize), text: &str) {
    let caret = Selection::caret(Position::new(at.0, at.1));
    doc.begin("Typing", caret);
    type_at(doc, StoryId::Main, at, text);
    doc.commit(caret);
}

/// The field that Undo brings back past a save is the very one there was, also
/// beside others just like it and with typing in the main text since. The
/// saves after that go on from there.
#[test]
fn a_citation_that_is_back_is_saved_with_typing_in_the_text() {
    let inner = field(SMITH, Some("(Smith, 2020)"), "");
    let all = [7, 8, 9].map(|id| control(id, &inner));
    let some = all.concat();
    let file = package(&all[0], [&some, &all[1], &all[2]]);
    let typed = |was: &str, is: &str| {
        let xml = cases::part(&file, cases::MAIN);
        assert!(xml.contains(was));
        cases::with_main(&file, &xml.replacen(was, is, 1))
    };
    for n in 0..3 {
        let (edited, mut doc) = with_one_deleted(&file, (0, n));
        let deleted = cases::parts(edited.bytes());
        doc.undo();
        type_in_text(&mut doc, (0, 5), "!");
        let one = typed("First<", "First!<");
        let saved = patched(&edited, &doc, 0).unwrap().into_owned();
        assert_eq!(cases::parts(&saved), one);
        assert!(cases::said(&open(&saved).1) == cases::said(&doc));
        // More typing before the save, words deleted and other paragraphs.
        type_in_text(&mut doc, (2, 3), "&");
        doc.delete(StoryId::Main, Position::new(0, 0), Position::new(0, 2));
        let saved = patched(&edited, &doc, 0).unwrap().into_owned();
        assert!(cases::part(&saved, cases::MAIN).contains("rst!<"));
        assert!(cases::part(&saved, cases::MAIN).contains("ref&amp;<"));
        let notes = [cases::FOOTNOTES, cases::ENDNOTES];
        for name in notes {
            assert_eq!(cases::part(&saved, name), cases::part(&file, name));
        }

        let (mut now, mut doc) = with_one_deleted(&file, (0, n));
        doc.undo();
        type_in_text(&mut doc, (0, 5), "!");
        let twice = typed("First<", "First!?<");
        for (step, expected) in [
            ("save", &one),
            ("undo", &cases::parts(&file)),
            ("redo", &one),
            ("type", &twice),
            ("undo", &one),
        ] {
            match step {
                "undo" => assert!(doc.undo().is_some()),
                "redo" => assert!(doc.redo().is_some()),
                "type" => type_in_text(&mut doc, (0, 6), "?"),
                _ => {}
            }
            let saved = patched(&now, &doc, 0).unwrap().into_owned();
            assert_eq!(&cases::parts(&saved), expected, "{step}");
            now = now.edited(saved, &doc);
        }

        // Undo and then Redo is what the file has.
        let (edited, mut doc) = with_one_deleted(&file, (0, n));
        doc.undo();
        doc.redo();
        assert_eq!(patched(&edited, &doc, 0).unwrap(), edited.bytes());
        assert_eq!(cases::parts(edited.bytes()), deleted);
    }
}

/// A citation is only taken for one that a save took out if its own letter is
/// back, and the file is known as it was with that.
#[test]
fn a_citation_that_only_looks_like_one_that_went_is_refused() {
    let one = control(1, &field(SMITH, Some("(Smith, 2020)"), ""));
    let two = one.repeat(2);
    let file = package(&one, [&two, &one, &one]);
    let refused = Err(Uncovered::Other("citations"));
    let is_refused = |source: &DocxSource, doc: &Document, why: &str| {
        let before = source.bytes().to_vec();
        assert_eq!(patched(source, doc, 0).map(|_| ()), refused, "{why}");
        assert_eq!(source.bytes(), before);
    };
    let typed = |doc: &mut Document| type_in_text(doc, (1, 3), "!");

    // Another that is just like it, in the same place.
    let (edited, mut doc) = with_one_deleted(&file, (0, 1));
    let text = &doc.notes.paras[0].text;
    let at = text.rfind(chars::CITATION).unwrap();
    let look = doc.notes.paras[0].chp_of_char(at);
    let after = Position::new(0, at + chars::CITATION.len_utf8());
    let mark = chars::CITATION.to_string();
    doc.insert_text(StoryId::Notes, after, &mark, look);
    typed(&mut doc);
    is_refused(&edited, &doc, "a copy");

    let (edited, mut doc) = with_one_deleted(&file, (0, 0));
    doc.undo();
    typed(&mut doc);
    assert!(patched(&edited, &doc, 0).is_ok());
    // The file with nothing known of before.
    let again = DocxSource::new(edited.bytes().to_vec());
    is_refused(&again, &doc, "no history");
    let mut other = doc.clone();
    other.notes.paras[0].identity = Default::default();
    is_refused(&edited, &other, "letters not known");
    let mut other = doc.clone();
    other.props.track_changes = true;
    is_refused(&edited, &other, "tracked");
    let mut other = doc.clone();
    other.main.paras[1].format_range(0, 1, &mut |look| look.bold = !look.bold);
    is_refused(&edited, &other, "another look");
    let mut other = doc.clone();
    delete(&mut other, StoryId::Main, (0, 0));
    is_refused(&edited, &other, "one gone from the text");
    let mut other = doc.clone();
    other.split_paragraph(StoryId::Main, Position::new(1, 1));
    is_refused(&edited, &other, "another paragraph");

    // A save since: that took no citation out.
    let (edited, mut doc) = with_one_deleted(&file, (0, 0));
    let caret = Selection::caret(Position::new(0, 0));
    doc.begin("Typing", caret);
    let word = doc.notes.paras[1].text.find("Same").unwrap();
    type_at(&mut doc, StoryId::Notes, (1, word + 4), "x");
    doc.commit(caret);
    let later = edited.edited(patched(&edited, &doc, 0).unwrap().into_owned(), &doc);
    doc.undo();
    doc.undo();
    typed(&mut doc);
    is_refused(&later, &doc, "an older save");

    // The save took more out than one, and one from an endnote.
    let (source, mut doc) = open(&file);
    delete(&mut doc, StoryId::Notes, (0, 0));
    delete(&mut doc, StoryId::Notes, (0, 0));
    let edited = source.edited(patched(&source, &doc, 0).unwrap().into_owned(), &doc);
    doc.undo();
    doc.undo();
    typed(&mut doc);
    is_refused(&edited, &doc, "two went");
    let (edited, mut doc) = with_one_deleted(&file, (2, 0));
    doc.undo();
    typed(&mut doc);
    is_refused(&edited, &doc, "an endnote");
}

/// Every citation there is can go, one after another or all at once, and the
/// sources stay.
#[test]
fn the_last_citation_can_go() {
    let one = field(SMITH, Some("(Smith, 2020)"), "");
    let file = package(&control(1, &one), [&one, "", &control(2, &one)]);
    let (source, doc) = open(&file);
    let places = [
        (StoryId::Main, (0, 0)),
        (StoryId::Notes, (0, 0)),
        (StoryId::Notes, (2, 0)),
    ];
    let (mut now, mut doc) = (source, doc);
    for (story, place) in places {
        delete(&mut doc, story, place);
        let saved = patched(&now, &doc, 0).unwrap().into_owned();
        now = now.edited(saved, &doc);
    }
    let none = cases::parts(&package("", [""; 3]));
    assert_eq!(cases::parts(now.bytes()), none);
    let (source, mut doc) = open(&file);
    for (story, place) in places {
        delete(&mut doc, story, place);
    }
    let saved = patched(&source, &doc, 0).unwrap();
    assert_eq!(cases::parts(&saved), none);
    assert_eq!(open(&saved).1.sources.len(), cases::WORKS.len());
}

/// What cannot be told to be one whole citation, that nothing keeps in its
/// place, is not taken out of the file. A copy written anew has the edit, and
/// Undo has the file.
#[test]
fn a_citation_that_may_be_more_stays() {
    let shown = Some("(Smith, 2020)");
    let one = field(SMITH, shown, "");
    let props = r#"<w:citation/></w:sdtPr>"#;
    let with_props = |more: &str| control(1, &one).replace(props, &format!("{more}{props}"));
    let see = "<w:r><w:t>see </w:t></w:r>";
    let joined = one.replacen("<w:r>", "<w:r><w:t>x</w:t>", 1);
    let cases = [
        ("a locked field", field(SMITH, shown, r#" w:fldLock="1""#)),
        (
            "a locked field in a control",
            control(1, &field(SMITH, shown, r#" w:fldLock="true""#)),
        ),
        (
            "a locked control",
            with_props(r#"<w:lock w:val="sdtLocked"/>"#),
        ),
        (
            "locked contents",
            with_props(r#"<w:lock w:val="sdtContentLocked"/>"#),
        ),
        ("a control bound to data", with_props("<w:dataBinding/>")),
        (
            "a control with other words",
            control(1, &format!("{see}{one}")),
        ),
        ("a control with two", control(1, &format!("{one}{one}"))),
        ("a control in a control", control(1, &control(2, &one))),
        ("a field in a run with a word", joined),
        (
            "a tracked insertion",
            format!(r#"<w:ins w:id="90" w:author="A">{one}</w:ins>"#),
        ),
    ];
    for (name, xml) in cases {
        for k in 0..4 {
            let mut texts = [""; 4];
            texts[k] = &xml;
            let [main, notes @ ..] = texts;
            let file = package(main, notes);
            let (source, mut doc) = open(&file);
            assert!(doc.has_citations(), "{name}");
            let story = [StoryId::Main, StoryId::Notes][k.min(1)];
            let was = doc.citation_ids().len();
            delete(&mut doc, story, (k.saturating_sub(1), 0));
            assert!(patched(&source, &doc, 0).is_err(), "{name} {k}");
            let back = open(&docx::write(&doc, 0)).1;
            assert_eq!(back.citation_ids().len(), was - 1, "{name} {k}");
            doc.undo();
            assert_eq!(patched(&source, &doc, 0).unwrap(), file, "{name} {k}");
        }
    }
}

/// A citation in a control goes only if the control has no lock of any kind,
/// in either form of the format.
#[test]
fn a_citation_in_a_locked_control_stays() {
    let one = control(1, &field(SMITH, Some("(Smith, 2020)"), ""));
    let props = r#"<w:citation/></w:sdtPr>"#;
    let locks = [
        ("", true),
        (r#"<w:lock w:val="unlocked"/>"#, true),
        (r#"<w:lock w:val="sdtLocked"/>"#, false),
        (r#"<w:lock w:val="contentLocked"/>"#, false),
        (r#"<w:lock w:val="sdtContentLocked"/>"#, false),
        (r#"<w:lock w:val="other"/>"#, false),
        ("<w:lock/>", false),
    ];
    let strict = r#"<w:sdt xmlns:w="http://purl.oclc.org/ooxml/wordprocessingml/main">"#;
    for (lock, can_go) in locks {
        let xml = one.replace(props, &format!("{lock}{props}"));
        for xml in [xml.clone(), xml.replace("<w:sdt>", strict)] {
            let (source, mut doc) = open(&package(&xml, [""; 3]));
            assert!(doc.has_citations(), "{xml}");
            delete(&mut doc, StoryId::Main, (0, 0));
            assert_eq!(patched(&source, &doc, 0).is_ok(), can_go, "{xml}");
        }
    }
}

/// Only taking one out has a place in the file. Another citation, one that
/// cites something else and two that changed places do not.
#[test]
fn a_citation_that_came_changed_or_moved_is_refused() {
    let (smith, jones) = (field(SMITH, None, ""), field(JONES, None, ""));
    let file = package(&smith, [&format!("{smith}{jones}"), &smith, ""]);
    let refused = Uncovered::Other("citations");
    let edit = |f: &dyn Fn(&mut Document)| {
        let (source, mut doc) = open(&file);
        f(&mut doc);
        patched(&source, &doc, 0).map(|_| ()).unwrap_err()
    };
    let marks = |doc: &Document| {
        let para = &doc.notes.paras[0];
        let all = para.text.match_indices(chars::CITATION);
        all.map(|(at, _)| (at, para.chp_of_char(at).object))
            .collect::<Vec<_>>()
    };
    let put = |doc: &mut Document, at: usize, id: u32| {
        let end = at + chars::CITATION.len_utf8();
        doc.notes.paras[0].format_range(at, end, &mut |look| look.object = id);
    };
    let is = [
        // It cites other pages.
        edit(&|doc| {
            let id = marks(doc)[0].1;
            doc.citations.get_mut(&id).unwrap().entries[0].pages = "7".into();
        }),
        // The two in a note are the other way around.
        edit(&|doc| {
            let all = marks(doc);
            put(doc, all[0].0, all[1].1);
            put(doc, all[1].0, all[0].1);
        }),
        // One goes, and the other cites what that did.
        edit(&|doc| {
            let all = marks(doc);
            put(doc, all[1].0, all[0].1);
            delete(doc, StoryId::Notes, (0, 0));
        }),
        // One goes from a note, and a new one like it is in the text.
        edit(&|doc| {
            delete(doc, StoryId::Notes, (0, 0));
            let id = doc.main.paras[0].text.find(chars::CITATION).unwrap();
            let look = doc.main.paras[0].chp_of_char(id);
            let mark = chars::CITATION.to_string();
            doc.insert_text(StoryId::Main, Position::new(0, 0), &mark, look);
        }),
        // Nobody can tell which of two went once the letters are not known.
        edit(&|doc| {
            delete(doc, StoryId::Notes, (0, 0));
            doc.notes.paras[0].identity = Default::default();
        }),
    ];
    assert_eq!(is, [refused; 5]);
}

/// A citation of two works, one of which the file does not have, does not
/// look like one of the other alone.
#[test]
fn a_work_that_is_not_there_shows() {
    use quill_core::bibstyle::BibStyle;
    let xml = field(&[" CITATION Smi20 \\m Nobody "], Some("(both)"), "");
    for (main, note) in [(&*xml, ""), ("", &*xml)] {
        let mut doc = open(&package(main, [note, "", ""])).1;
        for style in [
            BibStyle::Apa,
            BibStyle::Mla,
            BibStyle::Chicago,
            BibStyle::Ieee,
        ] {
            doc.props.citation_style = style;
            let labels = doc.citation_labels();
            let label = labels.values().next().unwrap();
            assert!(label.contains('?'), "{label}");
        }
    }
}

/// What the fuzz target for citations runs, from numbers that are the same
/// each time.
#[test]
fn replay_citations() {
    let mut state = 0x6a09_e667_u32;
    for round in 0..80 {
        let mut byte = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 11) as u8
        };
        let mut program: Vec<u8> = (0..49).map(|_| byte()).collect();
        if round % 2 == 1 {
            // Whole fields, and little else than deleting, saving and Undo.
            let steps = 1 + usize::from(program[0] % 9) * 2;
            for form in program[1..steps].iter_mut().skip(1).step_by(2) {
                *form &= 0x7f;
            }
            const STEPS: [u8; 8] = [5, 10, 6, 10, 1, 7, 10, 9];
            for op in program[steps..].iter_mut().step_by(2) {
                *op = *op & 0xf0 | STEPS[usize::from(*op % 8)];
            }
        }
        println!("{program:?}");
        cases::program(&program);
    }
}

/// The step of the fuzz target that takes a citation of a footnote out, goes
/// back past the save and types, for each note, order and some fields that are
/// not locked.
#[test]
fn replay_restored_citations() {
    for order in 0..3 {
        for form in [0, 6, 8, 12] {
            for alike in 0..2 {
                let mut program = vec![4 + 9 * alike + 18 * order];
                program.extend([0, form, 1, form, 2, form, 3, form]);
                for which in 0..3 {
                    program.extend([which * 16 + 15, which * 9, 0x0a, 0]);
                }
                let restored = cases::program(&program);
                assert_eq!(restored, 2, "{program:?}");
            }
        }
    }
}

/// Text goes right after a citation, not in its field.
#[test]
fn text_goes_right_after_a_citation() {
    let xml = control(1, &field(SMITH, Some("(Smith, 2020)"), ""));
    for k in [0, 2] {
        let mut notes = [""; 3];
        notes[k] = &xml;
        let (source, mut doc) = open(&package("", notes));
        let at = doc.notes.paras[k].text.rfind('.').unwrap();
        assert!(doc.notes.paras[k].text[..at].ends_with(chars::CITATION));
        type_at(&mut doc, StoryId::Notes, (k, at), "!");
        let saved = patched(&source, &doc, 0).unwrap();
        let part = if k == 2 {
            cases::ENDNOTES
        } else {
            cases::FOOTNOTES
        };
        assert!(cases::part(&saved, part).contains(&xml));
        let back = open(&saved).1;
        assert_eq!(back.notes, doc.notes);
        assert_one_each(&back);
    }
}

/// The short form of a field is text that its field made, so an edit of it is
/// refused.
#[test]
fn the_text_of_a_simple_field_is_not_edited() {
    let xml =
        r#"<w:fldSimple w:instr=" CITATION Smi20 "><w:r><w:t>(simple)</w:t></w:r></w:fldSimple>"#;
    let (source, mut doc) = open(&package("", [xml, "", ""]));
    let at = doc.notes.paras[0].text.find("mple").unwrap();
    type_at(&mut doc, StoryId::Notes, (0, at), "!");
    assert!(patched(&source, &doc, 0).is_err());
}
