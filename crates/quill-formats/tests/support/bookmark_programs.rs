//! Bookmarks in documents and files made from bytes, for tests and libFuzzer. What
//! should come back is worked out here, without the code that is tried.

#[allow(dead_code)]
#[path = "letters.rs"]
pub mod letters;

use quill_core::bookmark::{Bookmark, Owner, Side};
use quill_core::text::from_plain_text;
use quill_core::{Document, Position, Selection, StoryId};
use quill_formats::docx::patch::{Uncovered, patched};
use quill_formats::docx::source::DocxSource;
use quill_formats::{docx, native, zip};
use std::collections::BTreeMap;

/// Bytes, and zeros after the last one.
struct Bytes<'a>(std::slice::Iter<'a, u8>);

impl Bytes<'_> {
    fn next(&mut self) -> usize {
        self.0.next().copied().unwrap_or(0).into()
    }

    /// A place in the text of `doc`.
    fn place(&mut self, doc: &Document) -> Position {
        let para = self.next() % doc.main.paras.len();
        let text = &doc.main.paras[para].text;
        let mut at = self.next() % (text.len() + 1);
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        Position::new(para, at)
    }
}

/// The text that each bookmark of the main text is around, by name.
type Held = BTreeMap<String, String>;

fn held(doc: &Document) -> Held {
    let mut open = BTreeMap::new();
    let mut out = Held::new();
    let more = |open: &mut BTreeMap<_, String>, text: &str| {
        open.values_mut().for_each(|held| held.push_str(text));
    };
    for p in &doc.main.paras {
        let mut from = 0;
        for edge in p.bookmarks.all() {
            more(&mut open, &p.text[from..edge.at]);
            from = edge.at;
            match edge.side {
                Side::Start => assert!(open.insert(edge.id, String::new()).is_none()),
                Side::End => {
                    let name = doc.bookmark(edge.id).unwrap().name.clone();
                    let text = open.remove(&edge.id).unwrap();
                    assert!(out.insert(name, text).is_none());
                }
            }
        }
        more(&mut open, &p.text[from..]);
        more(&mut open, "\n");
    }
    assert!(open.is_empty());
    out
}

/// The same from the main part of a .docx with only letters in its text.
fn held_in(bytes: &[u8]) -> Held {
    let archive = zip::Archive::open(bytes).unwrap();
    let xml = String::from_utf8(archive.read(letters::MAIN).unwrap().unwrap()).unwrap();
    let mut open: BTreeMap<String, (String, String)> = BTreeMap::new();
    let mut out = Held::new();
    let value = |tag: &str, of: &str| {
        let rest = tag.split_once(&format!(r#" {of}=""#)).unwrap().1;
        rest.split('"').next().unwrap().to_string()
    };
    for piece in xml.split('<').skip(1) {
        let (tag, text) = piece.split_once('>').unwrap();
        let more = match tag.split(' ').next().unwrap() {
            "w:bookmarkStart" => {
                let is_new = open
                    .insert(value(tag, "w:id"), (value(tag, "w:name"), String::new()))
                    .is_none();
                assert!(is_new, "two with one number: {tag}");
                continue;
            }
            "w:bookmarkEnd" => {
                let (name, text) = open.remove(&value(tag, "w:id")).unwrap();
                assert!(out.insert(name, text).is_none());
                continue;
            }
            "w:t" => text,
            "/w:p" => "\n",
            _ => continue,
        };
        open.values_mut().for_each(|(_, held)| held.push_str(more));
    }
    assert!(open.is_empty());
    out
}

/// A document with a bookmark that holds nothing, two that cross and up to five more,
/// some over paragraphs, is edited. All are still there, in a .qwp and in a .docx
/// that is written whole. Returns how many bookmarks it had.
pub fn document(data: &[u8]) -> usize {
    let mut bytes = Bytes(data.iter());
    let words = ["Ada", "A\u{e9}b", "", " x \u{1f642}y ", "Grace"];
    let text: Vec<_> = (0..=bytes.next() % 4)
        .map(|_| words[bytes.next() % words.len()].to_string() + words[bytes.next() % words.len()])
        .collect();
    let mut doc = from_plain_text(&format!("abcdef\n{}", text.join("\n")));
    let at = |offset| Position::new(0, offset);
    let mut ranges = vec![(at(3), at(3)), (at(1), at(4)), (at(2), at(5))];
    for _ in 0..bytes.next() % 6 {
        let (a, b) = (bytes.place(&doc), bytes.place(&doc));
        ranges.push((a.min(b), a.max(b)));
    }
    let mut edges = Vec::new();
    for (k, (start, end)) in ranges.iter().enumerate() {
        let bookmark = Bookmark {
            part: letters::MAIN.into(),
            number: (bytes.next() % 5).to_string(),
            name: format!("Mark{k}"),
            owner: Owner::Body,
        };
        let id = doc.add_bookmark(bookmark).unwrap();
        // Where some are at one place, any order that has each start before its end.
        let mut order = [bytes.next(), bytes.next()];
        order.sort_unstable();
        edges.push((*start, order[0], Side::Start, id));
        edges.push((*end, order[1], Side::End, id));
    }
    edges.sort_by_key(|(at, order, ..)| (*at, *order));
    for (at, _, side, id) in edges {
        assert!(doc.main.paras[at.para].bookmarks.push(at.offset, side, id));
    }
    let count = ranges.len();
    check(&doc, count);
    for _ in 0..12 {
        let step = bytes.next();
        let (a, b) = (bytes.place(&doc), bytes.place(&doc));
        let (start, end) = (a.min(b), a.max(b));
        let look = doc.main.paras[start.para].chp_at(start.offset);
        let caret = Selection::caret(start);
        match step % 8 {
            0 => break,
            1 => drop(doc.undo()),
            2 => drop(doc.redo()),
            kind => {
                doc.begin("Edit", caret);
                if kind != 3 && kind != 4 {
                    doc.delete(StoryId::Main, start, end);
                }
                match kind {
                    3 | 6 => drop(doc.insert_text(StoryId::Main, start, "z\u{e9}", look)),
                    4 | 7 => drop(doc.split_paragraph(StoryId::Main, start)),
                    _ => {}
                }
                doc.commit(caret);
            }
        }
    }
    check(&doc, count);
    count
}

fn check(doc: &Document, count: usize) {
    let want = held(doc);
    assert_eq!(want.len(), count);
    let bytes = native::write(doc, 0);
    let (back, notes) = native::read_reported(&bytes).unwrap();
    assert!(notes.is_empty());
    assert!(back.has_same_bookmarks(doc) && back.main == doc.main);
    assert_eq!(native::write(&back, 0), bytes);
    let whole = docx::write(&back, 0);
    assert_eq!(held_in(&whole), want);
    // Those that Quill then follows itself are the same.
    let mut again = docx::read(&whole).unwrap();
    again.keep_in_bounds();
    let count = DocxSource::new(whole).identify_with_bookmarks(&mut again);
    let followed = held(&again);
    assert_eq!(followed.len(), count);
    for (name, text) in followed {
        assert_eq!(want[&name], text, "{name}");
    }
}

/// A spelling, what it says, if that can be anything, and whether it is the usual one.
type Spelling = (&'static str, Option<&'static str>, bool);

const NUMBERS: [Spelling; 21] = [
    ("4", Some("4"), true),
    ("04", Some("4"), false),
    ("&#52;", Some("4"), false),
    ("&#x34;", Some("4"), false),
    ("+4", Some("4"), false),
    (" 4 ", Some("4"), false),
    ("5", Some("5"), true),
    ("&#x35;", Some("5"), false),
    ("0", Some("0"), true),
    ("-0", Some("0"), false),
    ("-4", Some("-4"), false),
    // The low four bytes of this are 4.
    ("4294967300", Some("4294967300"), true),
    ("04294967300", Some("4294967300"), false),
    ("abc", None, false),
    ("", None, false),
    ("4 5", None, false),
    ("&#9;4", Some("4"), false),
    ("4&#xA;", Some("4"), false),
    ("&#13;+4", Some("4"), false),
    ("&#160;4", None, false),
    ("4&#10;5", None, false),
];
const NAMES: [Spelling; 6] = [
    ("One", Some("one"), true),
    ("ONE", Some("one"), true),
    ("&#79;ne", Some("one"), false),
    ("Two", Some("two"), true),
    ("T&#x77;o", Some("two"), false),
    ("Tw\u{f3}", Some("tw\u{f3}"), true),
];

/// Two bookmarks and one more end, each number and name spelled in some way, the
/// second maybe in a header. Those are followed that are clear, and edits leave
/// all of them as they are written. Returns how many are followed.
pub fn aliases(data: &[u8]) -> usize {
    let mut bytes = Bytes(data.iter());
    let mut pair = || {
        let mut number = || NUMBERS[bytes.next() % NUMBERS.len()];
        let start = number();
        // Most often both are the same, or no pair would be clear.
        let other = number();
        let end = (bytes.next() % 4 == 0).then_some(other);
        (
            start,
            end.unwrap_or(start),
            NAMES[bytes.next() % NAMES.len()],
        )
    };
    let pairs = [pair(), pair()];
    let stray = NUMBERS[bytes.next() % NUMBERS.len()];
    let is_apart = bytes.next() % 2 == 1;
    let marked = |(start, end, name): (Spelling, Spelling, Spelling), text: &str| {
        format!(
            r#"<w:bookmarkStart w:id="{}" w:name="{}"/><w:r><w:t>{text}</w:t></w:r><w:bookmarkEnd w:id="{}"/>"#,
            start.0, name.0, end.0
        )
    };
    let more = format!(
        r#"</w:p><w:p><w:r><w:t>Stray</w:t></w:r><w:bookmarkEnd w:id="{}"/></w:p><w:p><w:r><w:t>Plain.</w:t></w:r>"#,
        stray.0
    );
    let (first, second) = (marked(pairs[0], "Ada"), marked(pairs[1], "Bo"));
    let main = match is_apart {
        true => first + &more,
        false => format!("{first}</w:p><w:p>{second}{more}"),
    };
    let mut file = letters::file(letters::MAIN, &main);
    if is_apart {
        file = with_header(&file, &second);
    }

    let count = |numbers: &[Spelling], own: Spelling| {
        numbers.iter().filter(|other| other.1 == own.1).count()
    };
    let is_clear = |k: usize| {
        let (start, _, name) = pairs[k];
        // The ends in the same part, with how many starts of `pairs` are before each.
        let (starts, ends) = match (is_apart, k) {
            (true, 0) => (vec![pairs[0].0], vec![(1, pairs[0].1), (2, stray)]),
            (true, _) => (vec![pairs[1].0], vec![(2, pairs[1].1)]),
            _ => (
                vec![pairs[0].0, pairs[1].0],
                vec![(1, pairs[0].1), (2, pairs[1].1), (2, stray)],
            ),
        };
        let own: Vec<_> = ends.iter().filter(|(_, end)| end.1 == start.1).collect();
        start.2
            && name.2
            && matches!(own[..], [(before, end)] if end.2 && *before > k)
            && count(&starts, start) == 1
            && count(&[pairs[0].2, pairs[1].2], name) == 1
    };
    let want = [0, 1].map(is_clear);
    let mut doc = docx::read(&file).unwrap();
    doc.keep_in_bounds();
    let source = DocxSource::new(file.clone());
    let followed = source.identify_with_bookmarks(&mut doc);
    let is_there = |name: Spelling| {
        let all = doc.bookmarks_in_text().into_iter();
        let mut names = all.map(|id| doc.bookmark(id).unwrap().name.clone());
        names.any(|own| own == name.0)
    };
    assert_eq!(
        [0, 1].map(|k| is_there(pairs[k].2) && want[k]),
        want,
        "{pairs:?} {stray:?}"
    );
    assert_eq!(
        followed,
        usize::from(want[0]) + usize::from(want[1]),
        "{pairs:?} {stray:?}"
    );

    let second = if is_apart {
        StoryId::Header
    } else {
        StoryId::Main
    };
    let places = [
        (StoryId::Main, "Plain."),
        (StoryId::Main, "Ada"),
        (second, "Bo"),
    ];
    let (story, word) = places[bytes.next() % places.len()];
    let mut plain = docx::read(&file).unwrap();
    plain.keep_in_bounds();
    // A source is of the one document that was opened from it.
    let own = DocxSource::new(file.clone());
    own.identify(&mut plain);
    let saved = [(&source, &mut doc), (&own, &mut plain)].map(|(source, doc)| {
        let mut at = letters::find(doc, story, word);
        at.offset += 1;
        letters::edit(doc, story, at, (0, "n"));
        match patched(source, doc, 0) {
            Ok(saved) => Some(letters::parts(&saved)),
            Err(Uncovered::Unclear(_)) => None,
            Err(why) => panic!("{why:?} {word} {is_apart} {pairs:?} {stray:?}"),
        }
    });
    let was = letters::parts(&file);
    let typed = format!("{}n{}", &word[..1], &word[1..]);
    for mut now in saved.into_iter().flatten() {
        for text in now.values_mut() {
            *text = text.replacen(&typed, word, 1);
        }
        assert_eq!(now, was, "{pairs:?} {stray:?}");
    }
    let whole = held_in(&docx::write(&doc, 0));
    assert_eq!(whole, held(&doc));
    followed
}

/// `file` with `letters` for the text of its header.
fn with_header(file: &[u8], letters: &str) -> Vec<u8> {
    let from = zip::Archive::open(file).unwrap();
    let mut to = zip::Writer::new(0);
    for name in from.names() {
        let mut data = from.read(name).unwrap().unwrap();
        if name == "word/header1.xml" {
            let xml = String::from_utf8(data).unwrap();
            let run = "<w:r><w:t>Other.</w:t></w:r>";
            assert!(xml.contains(run));
            data = xml.replacen(run, letters, 1).into_bytes();
        }
        to.add(name, &data);
    }
    to.finish()
}

/// What came of the saves of a program (`spread`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Saves {
    pub made: usize,
    pub refused: usize,
    /// Refused, though the file could be saved if no bookmark was followed.
    pub refused_alone: usize,
}

/// Three paragraphs in which each letter is there once, with three bookmarks that begin
/// and end anywhere. The number of the last one is most often spelled so that it is
/// not followed. After edits and saves in place the file has what the document says
/// in the first two, and all three have the letters they had, less those deleted.
pub fn spread(data: &[u8]) -> Saves {
    let mut bytes = Bytes(data.iter());
    let lines = ["abcd", "efgh", "ijkl"];
    let is_odd = bytes.next() % 4 != 0;
    let places: Vec<(usize, usize)> = (0..3)
        .flat_map(|i| (0..=4).map(move |at| (i, at)))
        .collect();
    // The tags at each place, in an order that has no end before its start.
    let mut tags = vec![Vec::new(); places.len()];
    let mut within = Vec::new();
    for (k, name) in ["One", "Two", "Odd"].into_iter().enumerate() {
        let number = if is_odd && k == 2 {
            "06".to_string()
        } else {
            (k + 4).to_string()
        };
        let (a, b) = (bytes.next() % places.len(), bytes.next() % places.len());
        let (a, b) = (a.min(b), a.max(b));
        let at = bytes.next() % (tags[a].len() + 1);
        tags[a].insert(
            at,
            format!(r#"<w:bookmarkStart w:id="{number}" w:name="{name}"/>"#),
        );
        let from = if a == b { at + 1 } else { 0 };
        let at = from + bytes.next() % (tags[b].len() + 1 - from);
        tags[b].insert(at, format!(r#"<w:bookmarkEnd w:id="{number}"/>"#));
        let letters = (a..b).filter_map(|p| lines[places[p].0].chars().nth(places[p].1));
        within.push((name, letters.collect::<String>()));
    }
    let mut xml = String::new();
    for ((i, at), tags) in places.iter().zip(&tags) {
        if (*i, *at) != (0, 0) && *at == 0 {
            xml += "</w:p><w:p>";
        }
        xml += &tags.concat();
        if let Some(letter) = lines[*i].chars().nth(*at) {
            xml += &format!("<w:r><w:t>{letter}</w:t></w:r>");
        }
    }
    let file = letters::file(letters::MAIN, &xml);
    let opened = |is_followed: bool| {
        let mut doc = docx::read(&file).unwrap();
        doc.keep_in_bounds();
        let source = DocxSource::new(file.clone());
        match is_followed {
            true => assert_eq!(
                source.identify_with_bookmarks(&mut doc),
                3 - usize::from(is_odd)
            ),
            false => source.identify(&mut doc),
        }
        (source, doc)
    };
    let mut both = [opened(true), opened(false)];
    let was = letters::parts(&file);
    let mut out = Saves::default();
    let steps: Vec<_> = (0..14).map(|_| [(); 5].map(|()| bytes.next())).collect();
    for (n, step) in steps.iter().enumerate() {
        for (_, doc) in &mut both {
            edit_spread(doc, step);
        }
        if step[0] % 8 != 0 && n + 1 != steps.len() {
            continue;
        }
        let [followed, plain] = &mut both;
        let alone = patched(&plain.0, &plain.1, 0).map(|saved| saved.into_owned());
        let saved = patched(&followed.0, &followed.1, 0).map(|saved| saved.into_owned());
        let Ok(saved) = saved else {
            out.refused += 1;
            out.refused_alone += usize::from(alone.is_ok());
            continue;
        };
        out.made += 1;
        let (is, doc) = (held_in(&saved), &followed.1);
        for (name, text) in held(doc) {
            assert_eq!(
                is[&name], text,
                "tracked {name} odd {is_odd} {xml} {steps:?}"
            );
        }
        assert_eq!(is.len(), 3);
        let edited = doc
            .main
            .paras
            .iter()
            .take_while(|p| !p.text.starts_with("See"));
        let there: String = edited.map(|p| &*p.text).collect();
        for (name, letters) in &within {
            let old = |text: &str| {
                text.chars()
                    .filter(char::is_ascii_lowercase)
                    .collect::<String>()
            };
            let kept: String = letters.chars().filter(|c| there.contains(*c)).collect();
            assert_eq!(old(&is[*name]), kept, "{name} {xml} {steps:?}");
        }
        for (name, xml) in letters::parts(&saved) {
            assert!(name == letters::MAIN || xml == was[&name], "{name}");
        }
        followed.0 = followed.0.edited(saved, doc);
        if let Ok(saved) = alone {
            plain.0 = plain.0.edited(saved, &plain.1);
        }
    }
    out
}

/// Type a capital, or delete, divide or join, in the first three lines and what they
/// became, or undo or redo that.
fn edit_spread(doc: &mut Document, step: &[usize; 5]) {
    let last = doc
        .main
        .paras
        .iter()
        .position(|p| p.text.starts_with("See"));
    let count = last.unwrap();
    let place = |para: usize, at: usize| {
        let para = para % count;
        Position::new(para, at % (doc.main.paras[para].len() + 1))
    };
    let (a, b) = (place(step[1], step[2]), place(step[3], step[4]));
    let (start, end) = (a.min(b), a.max(b));
    let caret = Selection::caret(start);
    let look = doc.main.paras[start.para].chp_at(start.offset);
    match step[0] % 8 {
        1 => drop(doc.undo()),
        2 => drop(doc.redo()),
        kind @ 3..=7 => {
            doc.begin("Edit", caret);
            if kind >= 6 {
                doc.delete(StoryId::Main, start, end);
            }
            match kind {
                3 | 4 | 7 => drop(doc.insert_text(StoryId::Main, start, "N", look)),
                5 => drop(doc.split_paragraph(StoryId::Main, start)),
                _ => {}
            }
            doc.commit(caret);
        }
        _ => {}
    }
}
