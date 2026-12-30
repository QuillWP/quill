//! An edit can leave a text that reads the same: a letter in a bookmark is
//! deleted and the same one typed beside it. The file has to say so in the
//! main text, a header and both kinds of note, whenever Save is chosen.

#[path = "support/letters.rs"]
mod letters;

use letters::{HOMES, Home, MAIN, Outcome, edit, file, find, open, open_followed, parts};
use quill_core::props::CharProps;
use quill_core::{Document, Position, Selection, StoryId};
use quill_formats::docx;
use quill_formats::docx::patch::{Uncovered, patched};
use quill_formats::docx::source::DocxSource;
use std::collections::BTreeMap;

/// The first of two letters in a bookmark, or the second.
const FIRST: &str = r#"<w:bookmarkStart w:id="9" w:name="b"/><w:r><w:t>A</w:t></w:r><w:bookmarkEnd w:id="9"/><w:r><w:t>A.</w:t></w:r>"#;
const SECOND: &str = r#"<w:r><w:t>A</w:t></w:r><w:bookmarkStart w:id="9" w:name="b"/><w:r><w:t>A</w:t></w:r><w:bookmarkEnd w:id="9"/><w:r><w:t>.</w:t></w:r>"#;

#[track_caller]
fn save(source: &DocxSource, doc: &Document) -> DocxSource {
    let saved = patched(source, doc, 0).unwrap().into_owned();
    let mut back = docx::read(&saved).unwrap();
    back.keep_in_bounds();
    assert!(back.main == doc.main && back.notes == doc.notes);
    assert_eq!(back.story(StoryId::Header), doc.story(StoryId::Header));
    source.edited(saved, doc)
}

/// The text of `xml` before, in and after the bookmark, which is there once,
/// as far as the end of its paragraph.
fn around(xml: &str) -> [String; 3] {
    let (start, end) = (
        r#"<w:bookmarkStart w:id="9" w:name="b"/>"#,
        r#"<w:bookmarkEnd w:id="9"/>"#,
    );
    assert_eq!(
        (
            xml.matches("<w:bookmark").count(),
            xml.matches("w:id=\"9\"").count()
        ),
        (2, 2)
    );
    let (before, rest) = xml.split_once(start).unwrap();
    let (within, after) = rest.split_once(end).unwrap();
    let after = after.split("</w:p>").next().unwrap();
    [before, within, after].map(|xml| {
        let texts = xml.split("<w:t").skip(1);
        let texts = texts.filter_map(|at| at.split_once('>')?.1.split_once("</w:t>"));
        texts.map(|(text, _)| text).collect()
    })
}

/// Delete the letter in the bookmark and type it on the other side of the one
/// that stays. Returns the document, the file after one save of both, and the
/// file after a save of each.
fn moved(home: Home, letters: &str) -> (Document, DocxSource, DocxSource, DocxSource) {
    let (story, _) = home;
    let (source, mut doc) = open(file(home.1, letters));
    let at = find(&doc, story, "AA.");
    let after = |by: usize| Position::new(at.para, at.offset + by);
    let (gone, typed) = if letters == FIRST { (0, 1) } else { (1, 0) };
    edit(&mut doc, story, after(gone), (1, ""));
    let between = save(&source, &doc);
    edit(&mut doc, story, after(typed), (0, "A"));
    assert_eq!(find(&doc, story, "AA."), at, "it reads the same");
    let (once, twice) = (save(&source, &doc), save(&between, &doc));
    (doc, source, once, twice)
}

#[test]
fn a_letter_typed_beside_a_bookmark_is_not_the_one_in_it() {
    for home in HOMES {
        for (letters, texts) in [(FIRST, ["", "", "AA."]), (SECOND, ["AA", "", "."])] {
            let (_, source, once, twice) = moved(home, letters);
            let was = parts(source.bytes());
            for saved in [&once, &twice] {
                let is = parts(saved.bytes());
                let [before, within, after] = around(&is[home.1]);
                let before = before.trim_start_matches([' ']).to_string();
                assert_eq!([before, within, after], texts.map(String::from), "{home:?}");
                for (name, xml) in &is {
                    assert!(name == home.1 || *xml == was[name], "{home:?} {name}");
                }
                assert_eq!(is.len(), was.len());
            }
        }
    }
}

/// Undo and Redo go over it whether it was saved once or twice.
#[test]
fn undo_puts_the_letter_back_into_the_bookmark() {
    for home in HOMES {
        for letters in [FIRST, SECOND] {
            let (mut doc, source, once, twice) = moved(home, letters);
            doc.undo();
            doc.undo();
            for saved in [&once, &twice] {
                let back = save(saved, &doc);
                assert_eq!(parts(back.bytes()), parts(source.bytes()), "{home:?}");
                let mut again = doc.clone();
                again.redo();
                again.redo();
                let again = save(&back, &again);
                assert_eq!(parts(again.bytes()), parts(saved.bytes()), "{home:?}");
            }
            assert_eq!(patched(&source, &doc, 0).unwrap().as_ref(), source.bytes());
        }
    }
}

/// The same with an edit in each other text, made before it and after it: each
/// is written as it would be alone.
#[test]
fn other_edits_do_not_hide_it() {
    let others = |doc: &mut Document, home: Home, xml: &mut BTreeMap<String, String>| {
        for (story, part) in HOMES.into_iter().filter(|other| *other != home) {
            let paras = doc.story(story).paras.iter().enumerate();
            let own = paras.filter(|(_, para)| para.text.ends_with("Other."));
            let ends: Vec<_> = own.map(|(i, p)| Position::new(i, p.text.len())).collect();
            // Both notes are in one text, the footnote first.
            edit(doc, story, ends[0], (0, "!"));
            let xml = xml.get_mut(part).unwrap();
            *xml = xml.replace("Other.", "Other.!");
        }
    };
    for home in HOMES {
        for letters in [FIRST, SECOND] {
            for first in [true, false] {
                let (_, _, once, _) = moved(home, letters);
                let mut expected = parts(once.bytes());
                let (source, mut doc) = open(file(home.1, letters));
                if first {
                    others(&mut doc, home, &mut expected);
                }
                let at = find(&doc, home.0, "AA.");
                let after = |by: usize| Position::new(at.para, at.offset + by);
                let (gone, typed) = if letters == FIRST { (0, 1) } else { (1, 0) };
                edit(&mut doc, home.0, after(gone), (1, ""));
                edit(&mut doc, home.0, after(typed), (0, "A"));
                if !first {
                    others(&mut doc, home, &mut expected);
                }
                let saved = save(&source, &doc);
                assert_eq!(parts(saved.bytes()), expected, "{home:?} {first}");
            }
        }
    }
}

/// A letter that a save took out of a bookmark comes back with Undo, and one
/// like it beside the bookmark is deleted: the text is as in the file, which
/// has the first letter no more. The fuzz driver found it.
#[test]
fn a_letter_that_came_back_is_not_the_one_beside_it() {
    for home in HOMES {
        let letters = r#"<w:bookmarkStart w:id="9" w:name="b"/><w:r><w:t>AA</w:t></w:r><w:bookmarkEnd w:id="9"/><w:r><w:t>A.</w:t></w:r>"#;
        let (source, mut doc) = open(file(home.1, letters));
        let at = find(&doc, home.0, "AAA.");
        let place = |by: usize| Position::new(at.para, at.offset + by);
        edit(&mut doc, home.0, place(1), (1, ""));
        let once = save(&source, &doc);
        assert_eq!(around(&parts(once.bytes())[home.1])[1], "A");
        doc.undo();
        edit(&mut doc, home.0, place(2), (1, ""));
        // The place of the letter in the bookmark is no longer in the file.
        // To say so is right, and to leave the file as it is would not be.
        match patched(&once, &doc, 0) {
            Err(why) => assert!(matches!(why, Uncovered::Unclear(_)), "{why:?}"),
            Ok(is) => assert_eq!(around(&parts(&is)[home.1])[1], "AA", "{home:?}"),
        }
        // With a save of the letter that came back there is no doubt.
        doc.undo();
        let back = save(&once, &doc);
        assert_eq!(parts(back.bytes()), parts(source.bytes()));
        doc.redo();
        assert_eq!(around(&parts(save(&back, &doc).bytes())[home.1])[1], "AA");
    }
}

/// The letters from a place on that are deleted, and the text put there.
type Typed = (usize, usize, &'static str);

/// What is in the bookmark of "x[book]y" once `edits` are made, each a step
/// of its own: with a save at the end, and with one after each. Undo of them
/// all gives the file as it was.
fn within(home: Home, edits: &[Typed]) -> [String; 2] {
    let letters = r#"<w:r><w:t>x</w:t></w:r><w:bookmarkStart w:id="9" w:name="b"/><w:r><w:t>book</w:t></w:r><w:bookmarkEnd w:id="9"/><w:r><w:t>y.</w:t></w:r>"#;
    [false, true].map(|always| {
        let bytes = file(home.1, letters);
        let (mut source, mut doc) = open(bytes.clone());
        let from = find(&doc, home.0, "xbooky.");
        for &(at, len, text) in edits {
            let at = Position::new(from.para, from.offset + at);
            edit(&mut doc, home.0, at, (len, text));
            if always {
                source = save(&source, &doc);
            }
        }
        source = save(&source, &doc);
        let own = around(&parts(source.bytes())[home.1])[1].clone();
        for _ in edits {
            doc.undo();
        }
        let back = save(&source, &doc);
        assert_eq!(parts(back.bytes()), parts(&bytes), "{edits:?}");
        own
    })
}

/// Text typed where a bookmark was emptied is not in it, though it is the
/// same text. Typed over the bookmark's text it is, and so is text typed
/// at its start or between two letters of it. A save in between makes no
/// difference.
#[test]
fn a_bookmark_has_the_same_text_however_often_it_is_saved() {
    let cases: [(&[Typed], &str); 20] = [
        // Deleted and typed again.
        (&[(1, 4, ""), (1, 0, "book")], ""),
        (&[(1, 4, ""), (1, 0, "volume")], ""),
        (&[(1, 4, ""), (1, 0, "b"), (2, 0, "ook")], ""),
        (&[(1, 4, ""), (1, 0, "bk"), (2, 0, "oo")], ""),
        // The same for a part of it, at an end and in the middle.
        (&[(4, 1, ""), (4, 0, "k")], "boo"),
        (&[(1, 1, ""), (1, 0, "b")], "book"),
        (&[(2, 2, ""), (2, 0, "oo")], "book"),
        // Typed over a selection.
        (&[(1, 4, "book")], "book"),
        (&[(1, 4, "volume")], "volume"),
        (&[(1, 4, "a"), (1, 1, "b")], "b"),
        (&[(4, 1, "k")], "book"),
        // And then deleted and typed again.
        (&[(1, 4, "text"), (1, 4, ""), (1, 0, "book")], ""),
        // Typed in it, and the letters on both sides deleted.
        (&[(3, 0, "X"), (4, 2, ""), (1, 2, "")], "X"),
        // At its start, before and after text that was typed there or that is in
        // place of the letter before it or of more, and is gone or not.
        (&[(1, 0, "N"), (1, 0, "M")], "MNbook"),
        (&[(1, 0, "N"), (2, 0, "M")], "NMbook"),
        (&[(1, 0, "N"), (1, 0, "M"), (2, 1, "")], "Mbook"),
        (&[(0, 1, "N"), (1, 0, "M")], "Mbook"),
        (&[(0, 2, "N"), (0, 0, "M")], "ook"),
        (&[(0, 2, "N"), (1, 0, "M"), (0, 1, "")], "Mook"),
        // Typed after it, and then it is deleted.
        (&[(5, 0, "X"), (1, 4, "")], ""),
    ];
    for home in HOMES {
        for (edits, expected) in cases {
            assert_eq!(within(home, edits), [expected; 2], "{home:?} {edits:?}");
        }
    }
}

/// Text typed before a link at the start of a bookmark is not put in the link,
/// and text in another look has a run of its own on the right side.
#[test]
fn text_typed_at_the_start_of_a_bookmark_looks_and_links_as_it_should() {
    let words = |inside: &str| {
        format!(
            r#"<w:r><w:t>x</w:t></w:r><w:bookmarkStart w:id="9" w:name="b"/>{inside}<w:bookmarkEnd w:id="9"/><w:r><w:t>y.</w:t></w:r>"#
        )
    };
    let run = "<w:r><w:t>book</w:t></w:r>";
    let link = format!(r#"<w:hyperlink w:anchor="b">{run}</w:hyperlink>"#);
    for (inside, len, bold, want) in [
        (run, 0, false, "nbook"),
        (run, 0, true, "nbook"),
        (run, 1, false, "book"),
        (run, 1, true, "book"),
        (link.as_str(), 0, false, "book"),
    ] {
        for home in HOMES {
            let (source, mut doc) = open(file(home.1, &words(inside)));
            let from = find(&doc, home.0, "xbooky.");
            let at = Position::new(from.para, from.offset + 1 - len);
            let look = doc.story(home.0).paras[from.para].chp_of_char(from.offset);
            doc.begin("Edit", Selection::caret(at));
            doc.delete(home.0, at, Position::new(at.para, at.offset + len));
            doc.insert_text(home.0, at, "n", CharProps { bold, ..look });
            doc.commit(Selection::caret(at));
            let is = parts(save(&source, &doc).bytes());
            let [_, within, _] = around(&is[home.1]);
            assert_eq!(within, want, "{home:?} {len} {bold} {inside}");
            assert_eq!(is[home.1].contains("<w:b/>"), bold);
        }
    }
}

/// What the fuzz target runs, from numbers that are the same each time. Only
/// an edit that could be taken in two ways may be refused.
#[test]
fn sequences_of_edits_keep_to_their_bookmarks() {
    let mut state = 0x2545_f491_u32;
    let mut total = [Outcome::default(); 2];
    for _ in 0..40 {
        let mut byte = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 11) as u8
        };
        let data: Vec<u8> = (0..20).map(|_| byte()).collect();
        println!("{data:?}");
        for (total, one) in total.iter_mut().zip(letters::exercise(&data)) {
            total.saves += one.saves;
            total.refusals += one.refusals;
            total.returned += one.returned;
        }
    }
    println!("{total:?}");
    // Text this short, with two bookmarks in it, has more in doubt than most.
    for one in total {
        assert!(one.saves > 5 * one.refusals, "{total:?}");
    }
}

/// Programs where a save took a letter out, Undo brought it back and there was
/// another edit before the next save.
#[test]
fn letters_that_came_back_keep_to_their_bookmarks() {
    for data in letters::RETURNED {
        let [one, _] = letters::exercise(data);
        assert!(one.returned > 0 && one.refusals == 0, "{data:?} {one:?}");
    }
    let mut state = 0x9e37_79b1_u32;
    let mut total = Outcome::default();
    for _ in 0..60 {
        let mut byte = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 11) as u8
        };
        let mut data = vec![0, byte(), byte(), byte()];
        let edits = 1 + usize::from(byte() % 3);
        for _ in 0..edits {
            data.extend([[0, 1, 2, 6][usize::from(byte() % 4)], byte()]);
            if byte() % 2 == 0 {
                data.extend([5, 0]);
            }
        }
        data.extend([5, 0]);
        for _ in 0..=usize::from(byte()) % edits {
            data.extend([3, 0]);
        }
        for _ in 0..=byte() % 2 {
            data.extend([[0, 1, 2, 6][usize::from(byte() % 4)], byte()]);
        }
        let [one, _] = letters::exercise(&data);
        total.saves += one.saves;
        total.refusals += one.refusals;
        total.returned += one.returned;
    }
    println!("{total:?}");
    assert!(total.returned > 20, "{total:?}");
    assert!(total.returned > 5 * total.refusals, "{total:?}");
}

const HELD: &str = r#"<w:r><w:t>A</w:t></w:r><w:bookmarkStart w:id="9" w:name="b"/><w:r><w:t>AA</w:t></w:r><w:bookmarkEnd w:id="9"/><w:r><w:t>A.</w:t></w:r>"#;

/// Undo brings back what a save took out, and there is another edit: the file is to
/// the byte the one that a save between the two gives, for each letter that can go
/// and each edit after, and it can be opened, edited and taken back.
#[test]
fn an_edit_after_undo_is_saved_as_with_a_save_between() {
    let at = |offset| Position::new(0, offset);
    let main = StoryId::Main;
    let mut done = 0;
    let gone = [(0, 1), (1, 1), (2, 1), (3, 1), (1, 2), (0, 4), (2, 2)];
    let gone = gone.into_iter().map(|gone| (None, gone));
    let typed = [
        (Some(2), (1, 1)),
        (Some(2), (3, 1)),
        (Some(1), (2, 1)),
        (Some(3), (2, 1)),
    ];
    for (typed, gone) in gone.chain(typed) {
        for put in ["", "A"] {
            let edits = (0..4)
                .map(|at| (at, 1, ""))
                .chain((0..5).map(|at| (at, 0, "A")))
                .chain([(1, 2, ""), (1, 2, "A"), (0, 4, "")]);
            for (place, len, text) in edits {
                let what = format!("{typed:?} {gone:?} {put} {place} {len} {text}");
                let (mut first, mut doc) = open(file(MAIN, HELD));
                let is_in_file = typed.is_none();
                if let Some(typed) = typed {
                    // This is there when the letter goes, and was not saved before.
                    edit(&mut doc, main, at(typed), (0, "y"));
                }
                let before = doc.clone();
                edit(&mut doc, main, at(gone.0), (gone.1, put));
                let saved = save(&first, &doc);
                doc.mark_saved();
                doc.undo().unwrap();
                let between = save(&saved, &doc);
                if !is_in_file {
                    first = save(&first, &before);
                }
                assert_eq!(parts(between.bytes()), parts(first.bytes()));
                edit(&mut doc, main, at(place), (len, text));
                let direct =
                    patched(&saved, &doc, 0).unwrap_or_else(|why| panic!("{why:?} {what}"));
                // All entries are the same, that with the times too.
                assert!(*direct == *patched(&between, &doc, 0).unwrap(), "{what}");
                let direct = saved.edited(direct.into_owned(), &doc);
                done += 1;
                if !put.is_empty() {
                    continue;
                }
                // The file that is opened again takes another edit, and gives it back.
                let (again, mut other) = open(direct.bytes().to_vec());
                edit(&mut other, main, at(0), (0, "B"));
                let more = save(&again, &other);
                other.undo().unwrap();
                assert_eq!(parts(save(&more, &other).bytes()), parts(direct.bytes()));
                // So do Undo and Redo of the edit, with a save after each.
                doc.undo().unwrap();
                let back = save(&direct, &doc);
                assert_eq!(parts(back.bytes()), parts(first.bytes()), "{what}");
                doc.redo().unwrap();
                assert_eq!(parts(save(&back, &doc).bytes()), parts(direct.bytes()));
            }
        }
    }
    assert_eq!(done, 11 * 2 * 12);
}

/// Saved again and again, and then Undo goes back over some of those saves.
#[test]
fn letters_come_back_over_some_saves() {
    let at = |offset| Position::new(0, offset);
    let main = StoryId::Main;
    for steps in 1..=3 {
        let (mut source, mut doc) = open(file(MAIN, HELD));
        for _ in 0..3 {
            edit(&mut doc, main, at(1), (1, ""));
            source = save(&source, &doc);
        }
        assert_eq!(doc.main.paras[0].text, "A.");
        for _ in 0..steps {
            doc.undo();
        }
        edit(&mut doc, main, at(0), (1, ""));
        let is = around(&parts(save(&source, &doc).bytes())[MAIN]);
        let want = [["", "", "A."], ["", "A", "A."], ["", "AA", "A."]][steps - 1];
        assert_eq!(is, want.map(String::from), "{steps}");
    }
}

/// The same letter typed where one was is not the one that was there, whatever it
/// looks like. Only the numbers of the letters say that one came back.
#[test]
fn a_letter_typed_again_did_not_come_back() {
    let at = |offset| Position::new(0, offset);
    let (first, mut doc) = open(file(MAIN, HELD));
    edit(&mut doc, StoryId::Main, at(2), (1, ""));
    let saved = save(&first, &doc);
    edit(&mut doc, StoryId::Main, at(2), (0, "A"));
    edit(&mut doc, StoryId::Main, at(3), (1, ""));
    let is = around(&parts(save(&saved, &doc).bytes())[MAIN]);
    assert_eq!(is, ["A", "A", "A."].map(String::from));
}

/// Nothing is made up when what came back is not all in one paragraph of the file
/// before, when it was never in a file, or among tracked changes.
#[test]
fn letters_with_no_known_place_are_refused_or_right() {
    let at = |offset| Position::new(0, offset);
    let main = StoryId::Main;
    let right = |source: &DocxSource, doc: &Document, want: [&str; 3]| match patched(source, doc, 0)
    {
        Ok(is) => assert_eq!(around(&parts(&is)[MAIN]), want.map(String::from)),
        Err(why) => assert!(matches!(why, Uncovered::Unclear(_)), "{why:?}"),
    };
    // Typed, and gone with one from the file, in a document that was not saved with it.
    let (first, mut doc) = open(file(MAIN, HELD));
    edit(&mut doc, main, at(2), (0, "x"));
    edit(&mut doc, main, at(1), (2, ""));
    let saved = save(&first, &doc);
    doc.undo();
    edit(&mut doc, main, at(4), (1, ""));
    right(&saved, &doc, ["A", "AxA", "."]);
    // The paragraph is in two now.
    let (first, mut doc) = open(file(MAIN, HELD));
    edit(&mut doc, main, at(1), (1, ""));
    let saved = save(&first, &doc);
    doc.undo();
    doc.split_paragraph(main, at(2));
    doc.commit(quill_core::Selection::default());
    let why = patched(&saved, &doc, 0).unwrap_err();
    assert!(matches!(why, Uncovered::Unclear(_)), "{why:?}");
    // The edit after Undo is tracked: it does not say that it is something else.
    let (first, mut doc) = open(file(MAIN, HELD));
    edit(&mut doc, main, at(1), (1, ""));
    let saved = save(&first, &doc);
    doc.undo();
    doc.props.track_changes = true;
    edit(&mut doc, main, at(3), (1, ""));
    if let Ok(is) = patched(&saved, &doc, 0) {
        let main = &parts(&is)[MAIN];
        let (_, rest) = main.split_once("<w:bookmarkStart").unwrap();
        let (held, _) = rest.split_once("<w:bookmarkEnd").unwrap();
        assert_eq!(held.matches('A').count(), 2, "{held}");
    }
}

/// A save of another part, or of another paragraph, between the two changes nothing.
#[test]
fn other_saves_do_not_hide_where_a_letter_was() {
    let main = StoryId::Main;
    for other in [HOMES[1], HOMES[2], HOMES[3], HOMES[0]] {
        let (first, mut doc) = open(file(MAIN, HELD));
        let place = |doc: &Document| match other.0 {
            StoryId::Main => find(doc, main, "See"),
            _ => find(doc, other.0, "Other."),
        };
        edit(&mut doc, main, Position::new(0, 1), (1, ""));
        let saved = save(&first, &doc);
        doc.undo();
        let to = place(&doc);
        edit(&mut doc, other.0, to, (0, "!"));
        edit(&mut doc, main, Position::new(0, 3), (1, ""));
        let is = parts(save(&saved, &doc).bytes());
        assert_eq!(
            around(&is[MAIN]),
            ["A", "AA", "."].map(String::from),
            "{other:?}"
        );
        doc.undo();
        doc.undo();
    }
}

/// A save, Undo and another edit beside the bookmark, with a save in between or
/// not. `opens` is how the file is opened.
fn undone_in_bookmark(
    (story, part): Home,
    opens: fn(Vec<u8>) -> (DocxSource, Document),
    saves_between: bool,
) -> Result<BTreeMap<String, String>, Uncovered> {
    let xml = r#"<w:bookmarkStart w:id="9" w:name="b"/><w:r><w:t>AA</w:t></w:r><w:bookmarkEnd w:id="9"/><w:r><w:t>A.</w:t></w:r>"#;
    let bytes = file(part, xml);
    let was = parts(&bytes);
    let (mut source, mut d) = opens(bytes);
    let start = find(&d, story, "AAA.");
    let pos = |i| Position::new(start.para, start.offset + i);
    edit(&mut d, story, pos(1), (1, ""));
    source = save(&source, &d);
    let [_, inside, after] = around(&parts(source.bytes())[part]);
    assert_eq!((inside.as_str(), after.as_str()), ("A", "A."));
    d.mark_saved();
    d.undo().unwrap();
    if saves_between {
        source = save(&source, &d);
        d.mark_saved();
    }
    edit(&mut d, story, pos(2), (1, ""));
    let out = parts(&patched(&source, &d, 0)?);
    let [_, inside, after] = around(&out[part]);
    assert_eq!((inside.as_str(), after.as_str()), ("AA", "."));
    let start = r#"<w:bookmarkStart w:id="9" w:name="b"/>"#;
    let end = r#"<w:bookmarkEnd w:id="9"/>"#;
    assert_eq!(out[part].matches(start).count(), 1);
    assert_eq!(out[part].matches(end).count(), 1);
    let beside = |all: &BTreeMap<String, String>| {
        let mut all = all.clone();
        all.remove(part);
        all
    };
    assert_eq!(
        beside(&out),
        beside(&was),
        "all other parts are as they were"
    );
    Ok(out)
}

/// With the letters alone, a save knows it in the main text and refuses it in the
/// others. With the bookmarks followed it knows it in all of them.
#[test]
fn undo_and_an_edit_beside_a_bookmark_of_any_story() {
    for home in HOMES {
        let want = undone_in_bookmark(home, open, true).unwrap();
        let by_letters = undone_in_bookmark(home, open, false);
        if home.0 == StoryId::Main {
            assert_eq!(by_letters.as_ref(), Ok(&want));
        } else {
            assert!(matches!(by_letters, Err(Uncovered::Unclear(_))), "{home:?}");
        }
        for saves_between in [true, false] {
            let followed = undone_in_bookmark(home, open_followed, saves_between);
            assert_eq!(followed.as_ref(), Ok(&want), "{home:?}");
        }
    }
}

/// The programs of the two tests above with the bookmarks followed, in every
/// story: none of the saves is refused, and each letter is where it was typed.
#[test]
fn followed_bookmarks_keep_their_letters_in_every_story() {
    for story in 0..4 {
        let mut state = 0x51ed_270b_u32 + u32::from(story);
        let mut total = Outcome::default();
        for data in letters::RETURNED {
            let mut data = data.to_vec();
            data[0] = story;
            let [one, _] = letters::exercise_followed(&data);
            assert!(one.returned > 0, "{story} {data:?}");
        }
        for _ in 0..10 {
            let mut byte = || {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                (state >> 11) as u8
            };
            let mut data: Vec<u8> = (0..20).map(|_| byte()).collect();
            data[0] = story;
            println!("{data:?}");
            let [one, _] = letters::exercise_followed(&data);
            total.saves += one.saves;
        }
        assert!(total.saves > 10, "{story} {total:?}");
    }
}
