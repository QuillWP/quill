//! Edits of text round a comment, with Undo, saves and opening again between
//! them, from the bytes of a program. For the test and the fuzz target.

use quill_core::para::chars;
use quill_core::{Document, Position, Selection, StoryId};
use quill_formats::docx::patch::patched;
use quill_formats::docx::source::DocxSource;
use quill_formats::{docx, zip};
use std::collections::BTreeMap;

#[allow(dead_code)]
#[path = "docx_audit.rs"]
pub mod fixture;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub const MAIN: &str = "word/document.xml";

pub type Parts = BTreeMap<String, String>;

pub fn parts(bytes: &[u8]) -> Parts {
    let zip = zip::Archive::open(bytes).unwrap();
    let read = |name: &str| String::from_utf8(zip.read(name).unwrap().unwrap()).unwrap();
    zip.names()
        .map(|name| (name.to_string(), read(name)))
        .collect()
}

pub fn comment(id: &str) -> String {
    format!(
        r#"<w:comment w:id="{id}" w:author="Jane" w:date="2026-02-01T10:00:00Z" w:initials="J"><w:p><w:r><w:t>Is it so?</w:t></w:r></w:p></w:comment>"#
    )
}

/// A file with `body` and these comments.
pub fn package(body: &str, comments: &str) -> Vec<u8> {
    let part = format!(r#"<w:comments xmlns:w="{W}">{comments}</w:comments>"#);
    package_with(body, part)
}

/// A file with `body` and all of the part with its comments.
fn package_with(body: &str, part: String) -> Vec<u8> {
    let mut all = parts(&fixture::package(body));
    let kind = "application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml";
    let mut add = |name: &str, end: &str, more: String| {
        let part = all.get_mut(name).unwrap();
        *part = part.replace(end, &(more + end));
    };
    add(
        "[Content_Types].xml",
        "</Types>",
        format!(r#"<Override PartName="/word/comments.xml" ContentType="{kind}"/>"#),
    );
    add(
        "word/_rels/document.xml.rels",
        "</Relationships>",
        format!(r#"<Relationship Id="notes" Type="{R}/comments" Target="comments.xml"/>"#),
    );
    all.insert("word/comments.xml".into(), part);
    let mut out = zip::Writer::new(0);
    for (name, data) in &all {
        out.add(name, data.as_bytes());
    }
    out.finish()
}

pub fn open(bytes: Vec<u8>) -> (DocxSource, Document) {
    let mut doc = docx::read(&bytes).unwrap();
    doc.keep_in_bounds();
    let source = DocxSource::new(bytes);
    source.identify(&mut doc);
    (source, doc)
}

/// Types `text` at `at` of paragraph `para`, as one step that can be undone.
pub fn type_at(doc: &mut Document, (para, at): (usize, usize), text: &str) {
    let look = doc.main.paras[para].chp_at(at);
    let place = Position::new(para, at);
    doc.begin("Typing", Selection::caret(place));
    doc.insert_text(StoryId::Main, place, text, look);
    doc.commit(Selection::caret(place));
}

/// A comment on the words `noted`, as Word writes it.
pub fn around(id: usize, noted: &str) -> String {
    format!(
        r#"<w:commentRangeStart w:id="{id}"/>{noted}<w:commentRangeEnd w:id="{id}"/><w:r><w:rPr><w:rStyle w:val="CommentReference"/></w:rPr><w:commentReference w:id="{id}"/></w:r>"#
    )
}

/// How many saves had something to change, and how many were refused.
#[derive(Default, Debug)]
#[allow(dead_code)]
pub struct Saves {
    pub all: usize,
    pub refused: usize,
}

/// The part with `comments`, whose elements are Word's in one way or another, or
/// not all of them.
fn part_of(comments: &str, kind: u8) -> (String, bool) {
    let part = |uri: &str| format!(r#"<w:comments xmlns:w="{uri}">{comments}</w:comments>"#);
    let foreign = |from: &str, to: &str| part(W).replacen(from, to, 1);
    match kind {
        0..=2 => (part(W), true),
        3 => (
            part("http://purl.oclc.org/ooxml/wordprocessingml/main"),
            true,
        ),
        4 => {
            let part = part(W).replace("<w:", "<q:").replace("</w:", "</q:");
            let part = part.replace(" w:", " q:").replace("xmlns:w", "xmlns:q");
            (part, true)
        }
        5 => (part("urn:unrelated"), false),
        6 => (
            foreign("<w:comment ", r#"<w:comment xmlns:w="urn:unrelated" "#),
            false,
        ),
        _ => (
            foreign(" w:id=", r#" xmlns:x="urn:unrelated" x:id="#),
            false,
        ),
    }
}

/// A paragraph with one to three comments that all have the same words, and text
/// of its own between. The first byte says how many. Each after it types a letter
/// in the text between, deletes one there, does so at a comment, saves, goes back
/// or on, or opens the file again. Each comment stays to the byte, and what is
/// only between them has to be saved.
pub fn program(data: &[u8]) -> Saves {
    let mut saves = Saves::default();
    let [first, steps @ ..] = data else {
        return saves;
    };
    let count = 1 + usize::from(first % 3);
    let words = r#"<w:r><w:rPr><w:i/></w:rPr><w:t>Same</w:t></w:r>"#;
    let between = |k: usize| {
        match first / 3 % 3 {
        0 => "<w:r><w:t>Same</w:t></w:r>".to_string(),
        1 => format!("<w:r><w:t>Sa</w:t></w:r><w:r><w:rPr><w:b/></w:rPr><w:t>me{k}</w:t></w:r>"),
        _ => r#"<w:r><w:t>Sam</w:t></w:r><w:bookmarkStart w:id="50" w:name="b"/><w:bookmarkEnd w:id="50"/><w:r><w:t>e</w:t></w:r>"#
            .replace("50", &(50 + k).to_string()),
    }
    };
    // One can be on a place alone.
    let is_on = |k: usize| k == 0 || first < &200;
    let words = |k: usize| if is_on(k) { words } else { "" };
    let noted: Vec<String> = (0..count).map(|k| around(k, words(k))).collect();
    let mut body = format!("<w:p>{}", between(0));
    for (k, noted) in noted.iter().enumerate() {
        body += &(noted.clone() + &between(k + 1));
    }
    let comments: String = (0..count).map(|k| comment(&k.to_string())).collect();
    let (part, is_word) = part_of(&comments, first / 9 % 8);
    let file = package_with(&(body + "</w:p>"), part);
    let (mut source, mut doc) = open(file.clone());
    if !is_word {
        type_at(&mut doc, (0, 1), "x");
        assert!(patched(&source, &doc, 0).is_err(), "a foreign comment");
        saves.refused += 1;
        return saves;
    }
    // Whether what is not saved was only typed or deleted between comments.
    let mut is_apart = true;
    // Words that Undo or Redo brings back after a save, and more typing, are not
    // told apart in a paragraph with a bookmark.
    let has_bookmarks = first / 3 % 3 == 2;
    let (mut undone, mut done, mut reopened) = (0, 0usize, false);
    for step in steps.iter().take(20) {
        let (op, more) = (step % 10, usize::from(step / 10));
        // The text between, with the places strictly inside.
        let text = &doc.main.paras[0].text;
        let noted_at: Vec<usize> = text
            .match_indices(chars::ANNOTATION)
            .map(|(at, _)| at)
            .collect();
        let mark = chars::ANNOTATION.len_utf8();
        let ends = noted_at.iter().map(|at| at + mark);
        let starts: Vec<usize> = [0].into_iter().chain(ends).collect();
        let of_words = |k: usize| if is_on(k) { 4 } else { 0 };
        let stops = noted_at.iter().enumerate().map(|(k, at)| at - of_words(k));
        let stops = stops.chain([text.len()]);
        let gaps: Vec<_> = starts.into_iter().zip(stops).collect();
        let (start, stop) = gaps[more % gaps.len()];
        match op {
            0..=3 if stop - start > 2 => {
                let at = start + 1 + (more / gaps.len()) % (stop - start - 1);
                if op < 3 {
                    type_at(&mut doc, (0, at), ["x", "S", "&"][usize::from(op)]);
                } else if at + 1 < stop {
                    doc.begin("Deleting", Selection::caret(Position::new(0, at)));
                    doc.delete(
                        StoryId::Main,
                        Position::new(0, at),
                        Position::new(0, at + 1),
                    );
                    doc.commit(Selection::caret(Position::new(0, at)));
                } else {
                    continue;
                }
                (done, undone) = (done + 1, 0);
            }
            4 => {
                // Beside a comment, or in its words.
                let k = more % count;
                let at = noted_at[k] - [4, 2, 0][more / count % 3].min(of_words(k));
                type_at(&mut doc, (0, at), "y");
                (is_apart, done, undone) = (false, done + 1, 0);
            }
            5 if done > 0 => {
                assert!(doc.undo().is_some());
                (done, undone) = (done - 1, undone + 1);
                is_apart &= !has_bookmarks;
            }
            6 if undone > 0 => {
                assert!(doc.redo().is_some());
                (done, undone) = (done + 1, undone - 1);
                is_apart &= !has_bookmarks;
            }
            7..=9 => {
                let before = source.bytes().to_vec();
                let saved = match patched(&source, &doc, 0) {
                    Ok(saved) => saved.into_owned(),
                    Err(why) => {
                        assert!(!is_apart, "refused: {why:?}");
                        assert_eq!(source.bytes(), before);
                        saves.refused += 1;
                        continue;
                    }
                };
                saves.all += usize::from(saved != before);
                let (again, back) = open(saved.clone());
                assert_eq!((&back.main, &back.notes), (&doc.main, &doc.notes));
                let (was, now) = (parts(&before), parts(&saved));
                for noted in &noted {
                    assert_eq!(now[MAIN].matches(noted).count(), 1, "{}", now[MAIN]);
                }
                assert!(
                    was.iter()
                        .all(|(name, was)| name == MAIN || now[name] == *was)
                );
                assert_eq!(was.len(), now.len());
                if op == 9 {
                    (source, doc) = (again, back);
                    (done, undone, reopened, is_apart) = (0, 0, true, true);
                } else {
                    source = source.edited(saved, &doc);
                }
            }
            _ => {}
        }
    }
    while doc.undo().is_some() {}
    if !reopened && let Ok(last) = patched(&source, &doc, 0) {
        assert_eq!(parts(&last), parts(&file));
    } else {
        assert!(reopened, "refused after Undo");
    }
    saves
}
