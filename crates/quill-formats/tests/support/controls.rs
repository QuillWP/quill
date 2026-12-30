//! Edits in and round a content control, with Undo, saves and opening again
//! between them, from the bytes of a program. For the tests and the fuzz target.

use quill_core::{Document, Position, Selection, StoryId};
use quill_formats::docx::patch::patched;
use quill_formats::docx::source::DocxSource;
use quill_formats::{docx, zip};
use std::collections::BTreeMap;

#[allow(dead_code)]
#[path = "docx_audit.rs"]
pub mod fixture;

#[allow(dead_code)]
#[path = "fields.rs"]
pub mod fields;

pub const MAIN: &str = "word/document.xml";

pub type Parts = BTreeMap<String, String>;

pub fn parts(bytes: &[u8]) -> Parts {
    let zip = zip::Archive::open(bytes).unwrap();
    let read = |name: &str| String::from_utf8(zip.read(name).unwrap().unwrap()).unwrap();
    zip.names()
        .map(|name| (name.to_string(), read(name)))
        .collect()
}

pub fn open(bytes: Vec<u8>) -> (DocxSource, Document) {
    let mut doc = docx::read(&bytes).unwrap();
    doc.keep_in_bounds();
    let source = DocxSource::new(bytes);
    source.identify(&mut doc);
    (source, doc)
}

/// A control with these properties and `content`.
pub fn control(props: &str, content: &str) -> String {
    format!("<w:sdt><w:sdtPr>{props}</w:sdtPr><w:sdtContent>{content}</w:sdtContent></w:sdt>")
}

/// Takes out `from..to` of paragraph `para` and types `text` there, as one step
/// that can be undone.
pub fn put(doc: &mut Document, para: usize, (from, to): (usize, usize), text: &str) {
    let at = |offset| Position::new(para, offset);
    doc.begin("Typing", Selection::caret(at(from)));
    if from < to {
        doc.delete(StoryId::Main, at(from), at(to));
    }
    if !text.is_empty() {
        let look = doc.main.paras[para].chp_at(from);
        doc.insert_text(StoryId::Main, at(from), text, look);
    }
    doc.commit(Selection::caret(at(from)));
}

/// What a program did.
#[derive(Default, Debug)]
#[allow(dead_code)]
pub struct Did {
    /// Saves of text changed in the control.
    pub inside: usize,
    /// Other saves with something to change.
    pub other: usize,
    /// Refusals of what is not to change.
    pub protected: usize,
    pub reopened: usize,
}

/// Where the control is in the text and what it shows, or that it is gone.
#[derive(Clone, Debug, PartialEq)]
struct State {
    start: usize,
    shows: Option<String>,
    /// There is other text in its place, typed when it went.
    is_typed_over: bool,
    text: String,
}

/// The properties of the control of a program, whether what is in it can change,
/// and whether it can go.
const KINDS: [(&str, bool, bool); 9] = [
    (r#"<w:id w:val="5"/><w:text/>"#, true, true),
    (
        r#"<w:rPr><w:b/></w:rPr><w:alias w:val="Name"/><w:tag w:val="n"/><w:id w:val="5"/><w:lock w:val="unlocked"/><w:placeholder><w:docPart w:val="D"/></w:placeholder><w:text w:multiLine="1"/>"#,
        true,
        true,
    ),
    (r#"<w:lock w:val="sdtLocked"/><w:text/>"#, false, false),
    (r#"<w:lock w:val="contentLocked"/><w:text/>"#, false, true),
    (
        r#"<w:lock w:val="sdtContentLocked"/><w:text/>"#,
        false,
        false,
    ),
    (
        r#"<w:lock w:val="unlocked"/><w:lock w:val="sdtLocked"/><w:text/>"#,
        false,
        false,
    ),
    (r#"<w:lock w:val="?"/><w:text/>"#, false, false),
    (r#"<w:dataBinding w:xpath="/a"/><w:text/>"#, false, true),
    (r#"<w:showingPlcHdr/><w:text/>"#, false, true),
];

/// Makes the edit `op` of the text as it is `now`, if that is one: `more` says
/// where and what.
fn edited(doc: &mut Document, now: &State, op: u8, more: usize) -> Option<State> {
    let mut next = now.clone();
    let mut change = |from: usize, to: usize, text: &str| {
        put(doc, 0, (from, to), text);
        next.text.replace_range(from..to, text);
    };
    let typed = ["x", "&", "a"][more % 3];
    match (op, &now.shows) {
        // Strictly in the control.
        (0..=2, Some(shows)) => {
            let places: Vec<usize> = shows.char_indices().skip(1).map(|(at, _)| at).collect();
            let k = more % places.len();
            let to = places.get(k + 1).filter(|_| op > 0);
            let (from, to) = (places[k], *to.unwrap_or(&places[k]));
            let typed = if op == 1 && to > from { "" } else { typed };
            change(now.start + from, now.start + to, typed);
            let mut is = shows.clone();
            is.replace_range(from..to, typed);
            next.shows = Some(is);
        }
        (3, _) => {
            change(1, 1, typed);
            next.start += typed.len();
        }
        (4, _) => change(now.text.len() - 1, now.text.len() - 1, typed),
        (5, Some(shows)) => {
            change(now.start, now.start + shows.len(), ["", "New"][more % 2]);
            next.shows = None;
            next.is_typed_over = more % 2 == 1;
        }
        _ => return None,
    }
    Some(next)
}

/// A paragraph with a control between two runs, and another paragraph. The first
/// byte says which control and what is in it. Each after it changes text in the
/// control or beside it, takes that out, saves, goes back or on, or opens the
/// file again. What is locked, tied to other data or not clear is not to change,
/// and all else that is not text stays to the byte.
pub fn program(data: &[u8]) -> Did {
    let mut did = Did::default();
    let [first, steps @ ..] = data else {
        return did;
    };
    let (props, can_change, can_go) = KINDS[usize::from(first % 9)];
    let words = ["Same", "aaaa", "S&\u{e9} e"][usize::from(first / 9 % 3)];
    let escaped = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;");
    let run = |text: &str| {
        format!(
            "<w:r><w:rPr><w:i/></w:rPr><w:t>{}</w:t></w:r>",
            escaped(text)
        )
    };
    let body = format!(
        "<w:p>{}{}{}</w:p><w:p><w:r><w:t>Other</w:t></w:r></w:p>",
        run("Same"),
        control(props, &run(words)),
        run("Same")
    );
    let file = fixture::package(&body);
    let (mut source, mut doc) = open(file.clone());
    let mut now = State {
        start: 4,
        shows: Some(words.to_string()),
        is_typed_over: false,
        text: doc.main.paras[0].text.clone(),
    };
    let (mut undo, mut redo): (Vec<State>, Vec<State>) = (Vec::new(), Vec::new());
    let mut saved = now.clone();
    // Whether the control went at some time, and with that where text belongs.
    let (mut went, mut is_first) = (false, true);
    for step in steps.iter().take(20) {
        let (op, more) = (step % 12, usize::from(step / 12));
        let edited = edited(&mut doc, &now, op, more);
        if let Some(next) = edited {
            went |= next.shows.is_none();
            undo.push(std::mem::replace(&mut now, next));
            redo.clear();
        } else if op == 6 && !undo.is_empty() {
            assert!(doc.undo().is_some());
            redo.push(std::mem::replace(&mut now, undo.pop().unwrap()));
        } else if op == 7 && !redo.is_empty() {
            assert!(doc.redo().is_some());
            undo.push(std::mem::replace(&mut now, redo.pop().unwrap()));
        } else if op > 7 {
            assert_eq!(doc.main.paras[0].text, now.text);
            let before = source.bytes().to_vec();
            let result = patched(&source, &doc, 0).map(|bytes| bytes.into_owned());
            let is_gone = saved.shows.is_some() && now.shows.is_none();
            let is_changed = !is_gone && saved.shows != now.shows;
            let Ok(bytes) = result else {
                assert_eq!(source.bytes(), before);
                assert!(
                    went || is_gone && (!can_go || now.is_typed_over) || is_changed && !can_change,
                    "{result:?} {saved:?} {now:?}"
                );
                did.protected += 1;
                continue;
            };
            assert!(can_go || !is_gone, "a locked control went");
            // One that came back as plain text before is none in the file.
            let was_there = parts(&before)[MAIN].contains("<w:sdt>");
            let is_lost = was_there && is_gone && now.is_typed_over;
            assert!(!is_lost, "a field was typed over");
            assert!(can_change || !is_changed || went, "locked text changed");
            let (was, is) = (parts(&before), parts(&bytes));
            assert_eq!(was.len(), is.len());
            assert!(
                was.iter()
                    .all(|(name, was)| name == MAIN || is[name] == *was)
            );
            let shows = now.shows.as_deref();
            let has = shows.map(|shows| control(props, &run(shows)));
            let main = &is[MAIN];
            match has {
                Some(control) if main.contains(&control) => {}
                // Undo brings the words of one that a save took out back, but
                // with other edits as plain text.
                Some(control) => assert!(went && can_go, "{control} is not in {main}"),
                None => assert!(!main.contains("<w:sdt>")),
            }
            did.inside += usize::from(is_changed);
            did.other += usize::from(!is_changed && bytes != before);
            let (again, back) = open(bytes.clone());
            assert_eq!(back.main, doc.main);
            if op == 11 && !main.contains("<w:sdt>") {
                // What came back as plain text is no control any more.
                now.shows = None;
            }
            saved = now.clone();
            if op == 11 {
                (source, doc) = (again, back);
                (undo, redo) = (Vec::new(), Vec::new());
                (went, is_first) = (false, false);
                did.reopened += 1;
            } else {
                source = source.edited(bytes, &doc);
            }
        }
    }
    while doc.undo().is_some() {}
    if is_first {
        // All is as it was, though it may have been saved in other ways between.
        let last = patched(&source, &doc, 0).expect("refused after Undo");
        assert_eq!(parts(&last), parts(&file));
    }
    did
}
