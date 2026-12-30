//! Edits of repeated letters in and beside bookmarks, for tests and libFuzzer.
//! What a bookmark holds does not show, so it is followed apart from the text.

#[allow(dead_code)]
#[path = "docx_audit.rs"]
pub mod fixture;

use quill_core::{Document, Position, Selection, StoryId};
use quill_formats::docx::patch::{Uncovered, patched};
use quill_formats::docx::source::DocxSource;
use quill_formats::{docx, zip};
use std::collections::BTreeMap;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub const MAIN: &str = "word/document.xml";

/// A story and the part it is in.
pub type Home = (StoryId, &'static str);
pub const HOMES: [Home; 4] = [
    (StoryId::Main, MAIN),
    (StoryId::Header, "word/header1.xml"),
    (StoryId::Notes, "word/footnotes.xml"),
    (StoryId::Notes, "word/endnotes.xml"),
];

/// The parts of a package but the one with its times.
pub fn parts(bytes: &[u8]) -> BTreeMap<String, String> {
    let zip = zip::Archive::open(bytes).unwrap();
    let text = |name: &str| String::from_utf8(zip.read(name).unwrap().unwrap()).unwrap();
    let names = zip.names().filter(|name| *name != "docProps/core.xml");
    names.map(|name| (name.to_string(), text(name))).collect()
}

/// A file with a header, a footnote and an endnote, both numbered 4, with
/// `letters` in the part `home` and "Other." in the rest.
pub fn file(home: &str, letters: &str) -> Vec<u8> {
    let kinds = ["header", "footnotes", "endnotes"];
    let part = |kind: &str| match kind {
        "header" => "header1".to_string(),
        kind => kind.to_string(),
    };
    let text = |part: &str| match home == format!("word/{part}.xml") {
        true => letters.to_string(),
        false => "<w:r><w:t>Other.</w:t></w:r>".to_string(),
    };
    let marks = ["footnote", "endnote"].map(|kind| {
        format!(r#"<w:p><w:r><w:t>See</w:t><w:{kind}Reference w:id="4"/></w:r></w:p>"#)
    });
    let body = format!("<w:p>{}</w:p>{}", text("document"), marks.concat());
    let package = fixture::package(&body);
    let from = zip::Archive::open(&package).unwrap();
    let mut to = zip::Writer::new(0);
    for name in from.names() {
        let mut xml = String::from_utf8(from.read(name).unwrap().unwrap()).unwrap();
        for kind in kinds {
            let file = part(kind);
            let (end, more) = match name {
                "[Content_Types].xml" => (
                    "</Types>",
                    format!(
                        r#"<Override PartName="/word/{file}.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml"/>"#
                    ),
                ),
                "word/_rels/document.xml.rels" => (
                    "</Relationships>",
                    format!(
                        r#"<Relationship Id="own{kind}" Type="{R}/{kind}" Target="{file}.xml"/>"#
                    ),
                ),
                _ => continue,
            };
            xml = xml.replace(end, &format!("{more}{end}"));
        }
        if name == MAIN {
            let section = xml.rfind("<w:sectPr").unwrap();
            let at = section + xml[section..].find('>').unwrap() + 1;
            let header = r#"<w:headerReference w:type="default" r:id="ownheader"/>"#;
            xml.insert_str(at, header);
            if !xml.contains("xmlns:r=") {
                xml = xml.replacen("<w:document ", &format!(r#"<w:document xmlns:r="{R}" "#), 1);
            }
        }
        to.add(name, xml.as_bytes());
    }
    let header = format!(
        r#"<w:hdr xmlns:w="{W}"><w:p>{}</w:p></w:hdr>"#,
        text("header1")
    );
    to.add("word/header1.xml", header.as_bytes());
    for kind in ["footnote", "endnote"] {
        let own = text(&format!("{kind}s"));
        let xml = format!(
            r#"<w:{kind}s xmlns:w="{W}"><w:{kind} w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:{kind}><w:{kind} w:id="4"><w:p><w:r><w:{kind}Ref/></w:r><w:r><w:t xml:space="preserve"> </w:t></w:r>{own}</w:p></w:{kind}></w:{kind}s>"#
        );
        to.add(&format!("word/{kind}s.xml"), xml.as_bytes());
    }
    to.finish()
}

pub fn open(bytes: Vec<u8>) -> (DocxSource, Document) {
    let mut doc = docx::read(&bytes).unwrap();
    doc.keep_in_bounds();
    let source = DocxSource::new(bytes);
    source.identify(&mut doc);
    (source, doc)
}

/// The same with the bookmarks followed, of which there is one at least.
#[allow(dead_code)]
pub fn open_followed(bytes: Vec<u8>) -> (DocxSource, Document) {
    let mut doc = docx::read(&bytes).unwrap();
    doc.keep_in_bounds();
    let source = DocxSource::new(bytes);
    assert!(source.identify_with_bookmarks(&mut doc) > 0);
    (source, doc)
}

pub fn find(doc: &Document, story: StoryId, text: &str) -> Position {
    let mut paras = doc.story(story).paras.iter().enumerate();
    let found = paras.find_map(|(i, para)| Some(Position::new(i, para.text.find(text)?)));
    found.unwrap()
}

/// One step of Undo that puts `text` in place of the letters from `at` to
/// `at + len`.
pub fn edit(doc: &mut Document, story: StoryId, at: Position, (len, text): (usize, &str)) {
    let end = Position::new(at.para, at.offset + len);
    let look = doc.story(story).paras[at.para].chp_of_char(at.offset);
    doc.begin("Edit", Selection::caret(at));
    doc.delete(story, at, end);
    if !text.is_empty() {
        doc.insert_text(story, at, text, look);
    }
    doc.commit(Selection::caret(at));
}

/// A letter, and whether it is in each of the bookmarks, if that is certain.
/// It is worked out as each is typed, whatever becomes of those beside it.
#[derive(Clone, Copy)]
struct Letter {
    within: [Option<bool>; 2],
    shown: char,
    /// No other letter has it.
    number: usize,
}

/// What a sequence of edits came to in one of the ways to save it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub saves: usize,
    pub refusals: usize,
    /// Saves of a letter that an earlier save took out, with more edits since it
    /// came back.
    pub returned: usize,
}

/// Programs with such a letter: one that goes or is typed over, a save, Undo, and then
/// another edit beside it, in the main text.
#[allow(dead_code)]
pub const RETURNED: [&[u8]; 4] = [
    &[0, 0, 6, 6, 0, 1, 5, 0, 3, 0, 0, 2],
    &[0, 0, 6, 6, 0, 1, 5, 0, 3, 0, 1, 2],
    &[0, 0, 13, 9, 6, 2, 0, 3, 5, 0, 3, 0, 3, 0, 2, 4],
    &[0, 21, 1, 14, 0, 0, 5, 0, 0, 1, 5, 0, 3, 0, 3, 0, 0, 3],
];

const NAMES: [u32; 2] = [9, 12];

/// Runs with `text`, and the bookmarks `held` around some of its letters.
fn spelled(text: &str, held: &[(usize, usize)]) -> String {
    let mut out = String::new();
    for at in 0..=text.len() {
        for ((_, end), id) in held.iter().zip(NAMES) {
            if *end == at {
                out += &format!(r#"<w:bookmarkEnd w:id="{id}"/>"#);
            }
        }
        for ((start, _), id) in held.iter().zip(NAMES) {
            if *start == at {
                out += &format!(r#"<w:bookmarkStart w:id="{id}" w:name="b{id}"/>"#);
            }
        }
        if let Some(letter) = text.get(at..at + 1) {
            out += &format!("<w:r><w:t>{letter}</w:t></w:r>");
        }
    }
    out + "<w:r><w:t>.</w:t></w:r>"
}

/// The letters of the paragraph of `xml` with the bookmarks, and whether each
/// is in the first and in the second.
fn read(xml: &str) -> Vec<(char, [bool; 2])> {
    let at = xml.find("<w:bookmarkStart").expect("the bookmarks stay");
    let start = xml[..at].rfind("<w:p>").unwrap();
    let end = start + xml[start..].find("</w:p>").unwrap();
    let (mut open, mut out) = ([false; 2], Vec::new());
    let mut ends = [0; 2];
    for tag in xml[start..end].split('<').skip(1) {
        let (name, text) = tag.split_once('>').unwrap();
        for (k, id) in NAMES.iter().enumerate() {
            if name.starts_with("w:bookmark") && name.contains(&format!(r#"w:id="{id}""#)) {
                open[k] = name.starts_with("w:bookmarkStart");
                ends[k] += 1;
            }
        }
        if name == "w:t" || name.starts_with("w:t ") {
            out.extend(text.chars().map(|c| (c, open)));
        }
    }
    assert_eq!(
        (ends, open),
        ([2; 2], [false; 2]),
        "each bookmark is there once"
    );
    out.retain(|(c, _)| c.is_ascii_uppercase());
    out
}

/// Whether `xml` has `letters`, each in the bookmarks it has to be in.
fn check(xml: &str, letters: &[Letter]) {
    let is = read(xml);
    let text: String = letters.iter().map(|l| l.shown).collect();
    assert_eq!(is.iter().map(|(c, _)| *c).collect::<String>(), text);
    for (i, ((_, is), letter)) in is.iter().zip(letters).enumerate() {
        for (is, within) in is.iter().zip(letter.within) {
            let right = within.is_none_or(|within| within == *is);
            assert!(right, "letter {i} of {text}, {:?}: {xml}", letter.within);
        }
    }
}

fn numbers(letters: &[Letter]) -> Vec<usize> {
    letters.iter().map(|letter| letter.number).collect()
}

/// The bookmarks a letter is in that is typed between two others: those that
/// the next one is in. One at the end of a bookmark is not in it, and one at the
/// start of it is, as in Word.
fn between(before: Option<&Letter>, after: Option<&Letter>) -> [Option<bool>; 2] {
    // The text ends with a full stop, which is in none.
    let within = |letter: Option<&Letter>| letter.map_or([Some(false); 2], |l| l.within);
    let (a, b) = (within(before), within(after));
    [0, 1].map(|k| match b[k] {
        // Nothing before it: the start of the text, where it is in what begins.
        Some(true) if before.is_none() => Some(true),
        _ if a[k] == b[k] => a[k],
        Some(within) => a[k].map(|_| within),
        None => None,
    })
}

/// Edits, Undo and Redo, two bytes for each, after four for the file. They are
/// saved in two ways: only when the data says so, and after every one.
pub fn exercise(data: &[u8]) -> [Outcome; 2] {
    exercise_as(data, open)
}

/// The same with the bookmarks followed, so that no save is refused for not
/// knowing what is in them.
#[allow(dead_code)]
pub fn exercise_followed(data: &[u8]) -> [Outcome; 2] {
    let outcomes = exercise_as(data, open_followed);
    assert!(outcomes.iter().all(|outcome| outcome.refusals == 0));
    outcomes
}

type Opens = fn(Vec<u8>) -> (DocxSource, Document);

fn exercise_as(data: &[u8], opens: Opens) -> [Outcome; 2] {
    let [home, letters, first, second, steps @ ..] = data else {
        return Default::default();
    };
    let home = HOMES[usize::from(home % 4)];
    let text: String = (0..6)
        .map(|k| if letters >> k & 1 == 0 { 'A' } else { 'B' })
        .collect();
    let range = |byte: &u8| {
        let start = usize::from(byte % 6);
        (start, (start + 1 + usize::from(byte / 6 % 3)).min(6))
    };
    let held = [range(first), range(second)];
    let bytes = file(home.1, &spelled(&text, &held));
    [false, true].map(|always| run((&bytes, opens), home, (&text, &held), (steps, always)))
}

fn run(
    (bytes, opens): (&[u8], Opens),
    (story, part): Home,
    (text, held): (&str, &[(usize, usize); 2]),
    (steps, always): (&[u8], bool),
) -> Outcome {
    let (mut source, mut doc) = opens(bytes.to_vec());
    let was = parts(bytes);
    let from = find(&doc, story, &format!("{text}."));
    let mut now: Vec<Letter> = Vec::new();
    now.extend(text.chars().enumerate().map(|(i, shown)| Letter {
        within: [0, 1].map(|k| Some((held[k].0..held[k].1).contains(&i))),
        shown,
        number: i,
    }));
    let mut next = now.len();
    let mut files = vec![numbers(&now)];
    let (mut undo, mut redo) = (Vec::new(), Vec::new());
    let mut outcome = Outcome::default();
    let mut save = |doc: &Document, letters: &[Letter]| {
        let saved = match patched(&source, doc, 0) {
            Ok(saved) => saved.into_owned(),
            Err(Uncovered::Unclear(_)) => {
                outcome.refusals += 1;
                return;
            }
            Err(why) => panic!("{why:?}"),
        };
        outcome.saves += 1;
        let is = numbers(letters);
        let last = files.last().unwrap();
        let is_back = |n: &usize| !last.contains(n) && files.iter().any(|file| file.contains(n));
        let is_more = !files.contains(&is) && is.iter().any(is_back);
        outcome.returned += usize::from(is_more);
        files.push(is);
        let is = parts(&saved);
        check(&is[part], letters);
        for (name, xml) in &is {
            assert!(name == part || *xml == was[name], "{name}");
        }
        assert_eq!(is.len(), was.len());
        source = source.edited(saved, doc);
    };
    for &[op, at] in steps.as_chunks::<2>().0.iter().take(16) {
        let at = usize::from(at);
        match op % 7 {
            op @ (0..=2 | 6) => {
                let before = now.clone();
                let (i, len, typed) = match op {
                    0 | 6 if now.is_empty() => continue,
                    // Typed over one.
                    6 => (at % now.len(), 1, Some(if at < 128 { 'A' } else { 'B' })),
                    0 => (at % now.len(), 1, None),
                    1 => (at % (now.len() + 1), 0, Some('A')),
                    _ => (at % (now.len() + 1), 0, Some('B')),
                };
                let within = match len {
                    0 => between(i.checked_sub(1).map(|i| &now[i]), now.get(i)),
                    _ => now[i].within,
                };
                next += 1;
                let new = typed.map(|shown| Letter {
                    within,
                    shown,
                    number: next,
                });
                now.splice(i..i + len, new);
                let typed = typed.map(String::from).unwrap_or_default();
                let place = Position::new(from.para, from.offset + i);
                edit(&mut doc, story, place, (len, &typed));
                undo.push(before);
                redo.clear();
            }
            3 => {
                let Some(before) = undo.pop() else { continue };
                doc.undo();
                redo.push(std::mem::replace(&mut now, before));
            }
            4 => {
                let Some(after) = redo.pop() else { continue };
                doc.redo();
                undo.push(std::mem::replace(&mut now, after));
            }
            _ => save(&doc, &now),
        }
        if always {
            save(&doc, &now);
        }
    }
    save(&doc, &now);
    outcome
}
