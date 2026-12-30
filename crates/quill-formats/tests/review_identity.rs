//! Edits that give the same text from different letters. Quill does not show
//! a bookmark, so which of two equal words or paragraphs an edit took must
//! come from the edit itself, and where that is not known it is refused.

#[path = "support/docx_audit.rs"]
mod fixtures;

use quill_core::{Document, Position, StoryId};
use quill_formats::docx::patch::{Uncovered, patched};
use quill_formats::docx::source::DocxSource;
use quill_formats::{docx, zip};

const MAIN: &str = "word/document.xml";

fn main_part(bytes: &[u8]) -> String {
    let zip = zip::Archive::open(bytes).unwrap();
    String::from_utf8(zip.read(MAIN).unwrap().unwrap()).unwrap()
}

/// The document in a package as Quill opens it, with numbers for its
/// letters if `known`.
fn open(body: &str, known: bool) -> (DocxSource, Document) {
    let source = DocxSource::new(fixtures::package(body));
    let mut doc = docx::read(source.bytes()).unwrap();
    doc.keep_in_bounds();
    if known {
        source.identify(&mut doc);
    }
    (source, doc)
}

/// The body of the saved file, once all else in it is known to be as it was.
fn saved_body(source: &DocxSource, body: &str, saved: &[u8]) -> String {
    let main = main_part(source.bytes());
    let (before, after) = main.split_once(body).unwrap();
    let (old, new) = (
        zip::Archive::open(source.bytes()).unwrap(),
        zip::Archive::open(saved).unwrap(),
    );
    assert!(old.names().eq(new.names()));
    for name in old.names().filter(|name| *name != MAIN) {
        assert_eq!(old.read(name).unwrap(), new.read(name).unwrap(), "{name}");
    }
    let saved = main_part(saved);
    let rest = saved.strip_prefix(before).unwrap();
    rest.strip_suffix(after).unwrap().to_string()
}

/// The text between the start and the end of bookmark `id`, one of each.
fn enclosed(body: &str, id: u32) -> String {
    let only = |tag: String| {
        let mut found = body.match_indices(&tag);
        let (at, _) = found.next().unwrap_or_else(|| panic!("no {tag} in {body}"));
        assert!(found.next().is_none(), "two of {tag} in {body}");
        at
    };
    let start = only(format!(r#"<w:bookmarkStart w:id="{id}""#));
    let end = only(format!(r#"<w:bookmarkEnd w:id="{id}"/>"#));
    let texts = body[start..end].split("<w:t").skip(1);
    let texts = texts.filter_map(|t| t.split_once('>')?.1.split_once("</w:t>"));
    texts.map(|(text, _)| text).collect()
}

fn marked(id: u32, text: &str) -> String {
    let run = plain_run(text);
    format!(r#"<w:bookmarkStart w:id="{id}" w:name="m{id}"/>{run}<w:bookmarkEnd w:id="{id}"/>"#)
}

fn plain_run(text: &str) -> String {
    match text {
        "" => String::new(),
        _ => format!("<w:r><w:t>{text}</w:t></w:r>"),
    }
}

fn paragraphs(insides: &[String]) -> String {
    insides.iter().map(|p| format!("<w:p>{p}</w:p>")).collect()
}

fn delete(doc: &mut Document, from: (usize, usize), to: (usize, usize)) {
    let at = |(para, offset)| Position::new(para, offset);
    doc.delete(StoryId::Main, at(from), at(to));
}

/// Deletes paragraph `gone` and expects bookmark 1 to be around `text`.
fn check_deletion(insides: &[String], gone: usize, text: &str) {
    let body = paragraphs(insides);
    let (source, mut doc) = open(&body, true);
    delete(&mut doc, (gone, 0), (gone + 1, 0));
    let saved = patched(&source, &doc, 0).unwrap();
    let saved = saved_body(&source, &body, &saved);
    assert_eq!(enclosed(&saved, 1), text, "{gone} of {body}: {saved}");
    // The others are as they were, byte for byte.
    for (i, inside) in insides.iter().enumerate().filter(|(i, _)| *i != gone) {
        assert!(saved.contains(inside), "{i} of {body}: {saved}");
    }
    assert_eq!(saved.matches("<w:p>").count(), insides.len() - 1);

    // Without the numbers, no way to take it is better than another.
    let (source, mut doc) = open(&body, false);
    delete(&mut doc, (gone, 0), (gone + 1, 0));
    let refused = patched(&source, &doc, 0).unwrap_err();
    assert!(matches!(refused, Uncovered::Unclear(_)), "{refused:?}");
}

#[test]
fn delete_first_of_identical_paragraphs() {
    let same = [marked(1, "Same"), plain_run("Same"), plain_run("End")];
    check_deletion(&same, 0, "");
}

#[test]
fn delete_second_of_identical_paragraphs() {
    let same = [marked(1, "Same"), plain_run("Same"), plain_run("End")];
    check_deletion(&same, 1, "Same");
}

#[test]
fn delete_either_with_the_bookmark_on_the_second() {
    let same = [plain_run("Same"), marked(1, "Same"), plain_run("End")];
    check_deletion(&same, 0, "Same");
    check_deletion(&same, 1, "");
}

#[test]
fn delete_any_of_three_identical_paragraphs() {
    for bookmark in 0..3 {
        let mut same = vec![plain_run("Same"); 3];
        same[bookmark] = marked(1, "Same");
        same.push(plain_run("End"));
        for gone in 0..3 {
            let text = if gone == bookmark { "" } else { "Same" };
            check_deletion(&same, gone, text);
        }
    }
}

/// Empty paragraphs with a bookmark in one of them: it stays, and in its
/// own paragraph unless that is the one deleted.
#[test]
fn delete_one_of_two_empty_paragraphs() {
    let empty = [
        plain_run("Start"),
        marked(1, ""),
        String::new(),
        plain_run("End"),
    ];
    check_deletion(&empty, 1, "");
    check_deletion(&empty, 2, "");
}

#[test]
fn delete_one_of_two_letters_at_the_edge_of_a_bookmark() {
    // The bookmark is around "ba", "ab" and "a".
    let before = format!("{}{}", marked(1, "ba"), plain_run("ac"));
    let after = format!("{}{}", plain_run("ca"), marked(1, "ab"));
    let within = format!("{}{}{}", plain_run("a"), marked(1, "a"), plain_run("a"));
    for (inside, letter, text) in [
        (&before, 1, "b"),
        (&before, 2, "ba"),
        (&after, 1, "ab"),
        (&after, 2, "b"),
        (&within, 0, "a"),
        (&within, 1, ""),
        (&within, 2, "a"),
    ] {
        let body = paragraphs(std::slice::from_ref(inside));
        let edit = |known| {
            let (source, mut doc) = open(&body, known);
            delete(&mut doc, (0, letter), (0, letter + 1));
            let saved = patched(&source, &doc, 0).map(|saved| saved.into_owned());
            saved.map(|saved| enclosed(&saved_body(&source, &body, &saved), 1))
        };
        assert_eq!(edit(true), Ok(text.to_string()), "{letter} of {body}");
        assert_eq!(edit(false), Err(Uncovered::Unclear(0)));
    }
}

/// What can be taken in one way only, or comes to the same in any way, does
/// not need to be known.
#[test]
fn a_clear_edit_is_saved_without_numbers() {
    type Edit = fn(&mut Document);
    let body = paragraphs(&[
        marked(1, "One two"),
        plain_run("Same"),
        plain_run("Same"),
        plain_run("End"),
    ]);
    let cases: [(&str, &str, Edit); 5] = [
        ("typing", "One new two", |doc| {
            let chp = doc.main.paras[0].chp_at(4);
            doc.insert_text(StoryId::Main, Position::new(0, 4), "new ", chp);
        }),
        ("deletion", "two", |doc| delete(doc, (0, 0), (0, 4))),
        ("a plain one of two", "One two", |doc| {
            delete(doc, (1, 0), (2, 0))
        }),
        ("split", "One", |doc| {
            delete(doc, (0, 3), (0, 4));
            doc.split_paragraph(StoryId::Main, Position::new(0, 3));
        }),
        ("join", "One two", |doc| delete(doc, (2, 4), (3, 0))),
    ];
    for (label, start, edit) in cases {
        for known in [true, false] {
            let (source, mut doc) = open(&body, known);
            edit(&mut doc);
            let saved = patched(&source, &doc, 0).unwrap_or_else(|why| panic!("{label}: {why:?}"));
            let text = enclosed(&saved_body(&source, &body, &saved), 1);
            assert!(text.starts_with(start), "{label}: {text}");
        }
    }
}

#[test]
fn an_unchanged_document_is_its_file_with_or_without_numbers() {
    for body in [fixtures::PLAIN, fixtures::RICH] {
        for known in [true, false] {
            let (source, doc) = open(body, known);
            assert_eq!(patched(&source, &doc, 0).unwrap(), source.bytes());
        }
    }
}

/// Letters that are out of date are as good as unknown.
#[test]
fn numbers_that_do_not_fit_are_not_used() {
    let body = paragraphs(&[marked(1, "Same"), plain_run("Same"), plain_run("End")]);
    let (source, mut doc) = open(&body, true);
    delete(&mut doc, (0, 0), (1, 0));
    // The same letters in two places, as in a copy made in some odd way.
    let twice = doc.main.paras[1].identity.clone();
    let mut copied = doc.clone();
    copied.main.paras[0].identity = twice;
    let mut left_out = doc.clone();
    left_out.main.paras[0].identity = Default::default();
    for doc in [copied, left_out] {
        let refused = patched(&source, &doc, 0).unwrap_err();
        assert!(matches!(refused, Uncovered::Unclear(_)), "{refused:?}");
    }
    assert!(patched(&source, &doc, 0).is_ok());
}

/// A paragraph moved from its bookmark cannot take that along.
#[test]
fn a_moved_paragraph_with_a_bookmark_is_refused() {
    let body = paragraphs(&[marked(1, "Two"), plain_run("One"), plain_run("End")]);
    let (source, mut doc) = open(&body, true);
    doc.main.paras.swap(0, 1);
    let refused = patched(&source, &doc, 0).unwrap_err();
    assert!(matches!(refused, Uncovered::Unclear(_)), "{refused:?}");
}
