//! The bookmarks in a .docx that Quill writes whole, read with another reader than its
//! own.

use quick_xml::events::{BytesStart, Event};
use quick_xml::name::ResolveResult;
use quick_xml::reader::NsReader;
use quill_core::bookmark::{Owner, Side};
use quill_core::control::Control;
use quill_core::text::from_plain_text;
use quill_core::{CharProps, Document, Position, StoryId};
use quill_formats::docx::source::DocxSource;
use quill_formats::save_warning::docx_word_rewrite_losses;
use quill_formats::{docx, native, zip};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[path = "support/marked.rs"]
mod marked;
use Side::{End, Start};
use marked::{add, body, body_of, everywhere, put, seen};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

/// What is in a paragraph, in order, as far as a bookmark can be beside it.
#[derive(Clone, Debug, PartialEq)]
enum Said {
    Text(String),
    /// A bookmark's number, and its name where it begins.
    Start(String, String),
    End(String),
    /// "begin", "separate" or "end".
    Field(String),
    Control(bool),
    Paragraph,
}

fn read(xml: &str) -> Vec<Said> {
    let mut reader = NsReader::from_str(xml);
    let mut out = Vec::new();
    let mut open: Vec<String> = Vec::new();
    loop {
        let (space, event) = reader.read_resolved_event().unwrap();
        let is_word = matches!(space, ResolveResult::Bound(ns) if ns.as_ref() == W);
        let is_empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(tag) | Event::Empty(tag) if is_word => {
                let name = tag.local_name().as_ref().to_string();
                let value = |of: &str| value(&tag, of);
                match name.as_str() {
                    "bookmarkStart" | "bookmarkEnd" => {
                        assert_eq!(open.last().unwrap(), parent(&open), "{open:?}");
                        out.push(match name.as_str() {
                            "bookmarkStart" => Said::Start(value("w:id"), value("w:name")),
                            _ => Said::End(value("w:id")),
                        });
                    }
                    "fldChar" => out.push(Said::Field(value("w:fldCharType"))),
                    "sdt" => out.push(Said::Control(true)),
                    _ => {}
                }
                if !is_empty {
                    open.push(name);
                }
            }
            Event::Start(_) => open.push(String::new()),
            Event::End(_) => match open.pop().unwrap().as_str() {
                "sdt" => out.push(Said::Control(false)),
                "p" => out.push(Said::Paragraph),
                _ => {}
            },
            Event::Text(text) if open.last().is_some_and(|name| name == "t") => {
                let text = text.xml10_content();
                match out.last_mut() {
                    Some(Said::Text(last)) => last.push_str(&text),
                    _ => out.push(Said::Text(text.to_string())),
                }
            }
            Event::GeneralRef(what) if open.last().is_some_and(|name| name == "t") => {
                let said = format!("&{};", &*what);
                out.push(Said::Text(
                    quick_xml::escape::unescape(&said).unwrap().into(),
                ));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    assert!(open.is_empty());
    out
}

/// What a bookmark has to be in: a paragraph, or a control in one.
fn parent(open: &[String]) -> &str {
    match open.last().unwrap().as_str() {
        "sdtContent" => "sdtContent",
        _ => "p",
    }
}

fn value(tag: &BytesStart, of: &str) -> String {
    let mut all = tag.attributes().map(Result::unwrap);
    let found = all.find(|attr| attr.key.as_ref() == of).unwrap();
    quick_xml::escape::unescape(&found.value).unwrap().into()
}

/// The parts of a file with text, by name.
fn parts(bytes: &[u8]) -> HashMap<String, Vec<Said>> {
    let zip = zip::Archive::open(bytes).unwrap();
    let kinds = ["document", "header", "footer", "footnotes", "endnotes"];
    let mut out = HashMap::new();
    for name in zip.names() {
        let Some(file) = name.strip_prefix("word/") else {
            continue;
        };
        if kinds.iter().any(|kind| file.starts_with(kind)) {
            let xml = String::from_utf8(zip.read(name).unwrap().unwrap()).unwrap();
            out.insert(file.trim_end_matches(".xml").to_string(), read(&xml));
        }
    }
    out
}

/// The text in each bookmark of a part, by its name. Each has a number that no
/// other in the part has, and begins and ends once.
fn held(part: &[Said]) -> HashMap<String, String> {
    let (mut open, mut done, mut seen) = (HashMap::new(), HashMap::new(), HashSet::new());
    for said in part {
        let more = match said {
            Said::Start(number, name) => {
                assert!(seen.insert(number.clone()), "{number} twice");
                open.insert(number.clone(), (name.clone(), String::new()));
                continue;
            }
            Said::End(number) => {
                let (name, text) = open.remove(number).unwrap();
                assert!(done.insert(name, text).is_none());
                continue;
            }
            Said::Text(text) => text,
            Said::Paragraph => "\n",
            _ => continue,
        };
        open.values_mut().for_each(|(_, text)| text.push_str(more));
    }
    assert!(open.is_empty());
    done
}

fn all_held(bytes: &[u8]) -> HashMap<String, (String, String)> {
    let mut out = HashMap::new();
    for (name, part) in parts(bytes) {
        for (bookmark, text) in held(&part) {
            assert!(out.insert(bookmark, (name.clone(), text)).is_none());
        }
    }
    out
}

/// The bookmarks that Quill can follow in a .docx are where they were.
fn reopened(doc: &Document) -> Document {
    let bytes = docx::write(doc, 0);
    let mut back = docx::read(&bytes).unwrap();
    back.keep_in_bounds();
    DocxSource::new(bytes).identify_with_bookmarks(&mut back);
    back
}

#[test]
fn a_whole_file_has_the_bookmarks_of_every_story() {
    let doc = everywhere();
    assert!(docx_word_rewrite_losses(&doc).is_empty());
    let bytes = docx::write(&doc, 0);
    let all = all_held(&bytes);
    let want = [
        ("A", "document", "Ada and"),
        ("B&<\"", "document", "and "),
        ("C", "document", ""),
        ("D", "document", ""),
        ("É", "document", "Aé"),
        ("Long", "document", "\nThe"),
        ("Head", "header1", "ag"),
        ("Foot", "footer2", "ag"),
        ("Note 1", "footnotes", "Text"),
        ("Note 2", "footnotes", "Text"),
    ];
    for (name, part, text) in want {
        assert_eq!(all[name], (part.to_string(), text.to_string()), "{name}");
    }
    // Those of the second section are in parts of its own.
    for name in ["Own Head", "Own Foot"] {
        let (part, text) = &all[name];
        assert!(text.is_empty() && !["header1", "footer2"].contains(&&**part));
    }
    assert_eq!(all.len(), 12);
    // The same after a crash, and each time.
    let back = native::read(&native::write(&doc, 0)).unwrap();
    assert_eq!(docx::write(&back, 0), bytes);
}

/// Quill reads back what it can follow in the same places: what is in one paragraph,
/// with a name that needs no other spelling. Two had one number.
#[test]
fn a_whole_file_opens_with_its_bookmarks() {
    let doc = body_of(["A", "B b", "C", "D", "\u{c9}"]);
    let places = |doc: &Document| -> Vec<_> {
        let all = seen(doc).into_iter();
        all.map(|(_, para, at, side, known, of)| (para, at, side, known.name, of))
            .collect()
    };
    let back = reopened(&doc);
    assert_eq!(back.main, doc.main);
    assert_eq!(places(&back), places(&doc));
    // Then each has its own, and keeps it.
    assert_eq!(seen(&reopened(&back)), seen(&back));
}

/// Every place in a text with looks, spaces, and letters of more than one byte.
#[test]
fn a_bookmark_can_begin_and_end_at_any_letter() {
    let text = " A\u{e9}  & <b>\u{1f642}\tz ";
    let places: Vec<usize> = (0..=text.len())
        .filter(|at| text.is_char_boundary(*at))
        .collect();
    for &start in &places {
        for &end in places.iter().filter(|end| **end >= start) {
            let mut doc = from_plain_text(text);
            let look = |bold| CharProps {
                bold,
                ..doc.main.paras[0].chp_at(0)
            };
            let (plain, bold) = (look(false), look(true));
            doc.main.paras[0].format_range(4, 9, &mut |chp| *chp = bold);
            assert_ne!(plain, bold);
            let id = add(&mut doc, "One", Owner::Body);
            put(
                &mut doc.main.paras[0],
                &[(start, Start, id), (end, End, id)],
            );
            let back = reopened(&doc);
            assert_eq!(back.main, doc.main, "{start}..{end}");
            assert_eq!(seen(&back), seen(&doc), "{start}..{end}");
        }
    }
}

fn tokens(doc: &Document) -> Vec<Said> {
    let mut all = parts(&docx::write(doc, 0)).remove("document").unwrap();
    all.pop();
    all
}

fn said(short: &str) -> Vec<Said> {
    short
        .split('|')
        .map(|word| match word.split_at(1) {
            ("[", name) => Said::Start(name[..1].into(), name[1..].into()),
            ("]", number) => Said::End(number.into()),
            ("{", _) => Said::Control(true),
            ("}", _) => Said::Control(false),
            ("%", kind) => Said::Field(kind.into()),
            _ => Said::Text(word.into()),
        })
        .collect()
}

/// A bookmark is beside a link or the field of a form that is between its ends, and
/// in one that goes on past it.
#[test]
fn a_bookmark_is_beside_what_it_is_around() {
    let link = quill_core::link::intern(quill_core::Link::new("https://example.invalid/"));
    let marked = |start, end| {
        let mut doc = from_plain_text("to Ada and");
        let id = add(&mut doc, "One", Owner::Body);
        put(
            &mut doc.main.paras[0],
            &[(start, Start, id), (end, End, id)],
        );
        doc
    };
    let linked = |start, end| {
        let mut doc = marked(start, end);
        doc.main.paras[0].format_range(3, 6, &mut |chp| chp.link = link);
        tokens(&doc)
    };
    let (b, s, e) = ("%begin", "%separate", "%end");
    let same = |all: Vec<Said>, want: String| assert_eq!(all, said(&want));
    same(linked(3, 6), format!("to |[4One|{b}|{s}|Ada|{e}|]4| and"));
    same(linked(0, 3), format!("[4One|to |]4|{b}|{s}|Ada|{e}| and"));
    same(linked(6, 10), format!("to |{b}|{s}|Ada|{e}|[4One| and|]4"));
    same(linked(4, 5), format!("to |{b}|{s}|A|[4One|d|]4|a|{e}| and"));

    let field = |start, end, (from, to)| {
        let mut doc = marked(start, end);
        let id = doc.add_control(Control::default()).unwrap();
        assert!(doc.main.paras[0].controls.push(id, from, to));
        tokens(&doc)
    };
    same(field(3, 6, (3, 6)), "to |[4One|{|Ada|}|]4| and".into());
    same(field(4, 5, (3, 6)), "to |{|A|[4One|d|]4|a|}| and".into());
    same(field(0, 10, (3, 6)), "[4One|to |{|Ada|}| and|]4".into());
    same(field(3, 3, (3, 3)), "to |[4One|]4|{|}|Ada and".into());
}

/// Two parts of a .docx can have one number, and become one part here. The numbers
/// of tracked changes come after those of bookmarks.
#[test]
fn numbers_are_there_once_in_a_part() {
    let mut doc = body();
    let odd = [("Odd", "abc"), ("Large", "4294967295"), ("Less", "-4")];
    for (name, number) in odd {
        let id = add(&mut doc, name, Owner::Body);
        let mut known = doc.bookmark(id).unwrap().clone();
        known.number = number.into();
        let id = doc.add_bookmark(known).unwrap();
        put(&mut doc.main.paras[1], &[(3, Start, id), (3, End, id)]);
    }
    let all = tokens(&doc);
    let numbers: Vec<u32> = all
        .iter()
        .filter_map(|said| match said {
            Said::Start(number, _) => Some(number.parse().unwrap()),
            _ => None,
        })
        .collect();
    assert_eq!(numbers, [4, 1, 2, 3, 5, 6, 7, 8]);
    assert_eq!(held(&all).len(), 8);

    doc.props.track_changes = true;
    doc.author = "Ada".into();
    let chp = doc.main.paras[0].chp_at(0);
    doc.insert_text(StoryId::Main, Position::new(0, 0), "New", chp);
    let bytes = docx::write(&doc, 0);
    let zip = zip::Archive::open(&bytes).unwrap();
    let main = String::from_utf8(zip.read("word/document.xml").unwrap().unwrap()).unwrap();
    assert!(main.contains(r#"<w:ins w:id="9""#), "{main}");
}

/// What a whole file cannot have is said before it is written, and the rest is
/// there.
#[test]
fn a_bookmark_that_is_left_out_is_a_loss() {
    let lost = |doc: &Document| {
        let losses = docx_word_rewrite_losses(doc);
        losses.iter().any(|loss| loss.contains("bookmarks"))
    };
    let names = |doc: &Document| {
        let mut names: Vec<_> = all_held(&docx::write(doc, 0)).into_keys().collect();
        names.sort();
        names
    };
    let entry = |start, end| {
        let mut doc = from_plain_text("My .i.Cats; and Dogs");
        doc.main.paras[0].format_range(3, 11, &mut |chp| chp.hidden = true);
        for (name, start, end) in [("In", start, end), ("Out", 12, 15)] {
            let id = add(&mut doc, name, Owner::Body);
            let edges = [(start, Start, id), (end, End, id)];
            put(&mut doc.main.paras[0], &edges);
        }
        doc
    };
    let around = entry(3, 11);
    assert!(!lost(&around) && names(&around) == ["In", "Out"]);
    let split = entry(3, 7);
    assert!(lost(&split) && names(&split) == ["Out"]);
    // The second of two with one name, whatever the letters.
    let mut twins = body();
    assert!(!lost(&twins));
    let id = add(&mut twins, "a", Owner::Body);
    put(&mut twins.main.paras[1], &[(3, Start, id), (3, End, id)]);
    assert!(lost(&twins) && names(&twins).len() == 5);
    // One without an end.
    let mut half = body();
    let id = add(&mut half, "Half", Owner::Body);
    put(&mut half.main.paras[1], &[(3, Start, id)]);
    assert!(lost(&half) && names(&half).len() == 5);
    // One that only Undo has is no loss, nor is a header that is there twice.
    let mut gone = everywhere();
    add(&mut gone, "Gone", Owner::Body);
    let mut own = gone.section.headers.take().unwrap().to_vec();
    own[0] = gone.headers[0].clone();
    gone.section.headers = Some(Arc::new(own));
    assert!(!lost(&gone) && names(&gone).len() == 11);
    // An empty header with one is a header.
    let mut empty = from_plain_text("Ada");
    let id = add(&mut empty, "Empty", Owner::Header);
    put(
        &mut empty.headers[0].paras[0],
        &[(0, Start, id), (0, End, id)],
    );
    assert!(!lost(&empty) && names(&empty) == ["Empty"]);
}
