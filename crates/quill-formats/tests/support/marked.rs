//! Documents with bookmarks in all places that they can be in.

use quill_core::bookmark::Side::{self, End, Start};
use quill_core::bookmark::{Bookmark, BookmarkId, Owner, are_sound};
use quill_core::notes::note_start;
use quill_core::para::{Mark, Paragraph};
use quill_core::text::from_plain_text;
use quill_core::{Document, Position, SectionProps, Story};
use std::sync::Arc;

/// Every edge of a document, in order: which story and paragraph it is in, where, and
/// what it is an edge of. Which two are of one bookmark is said by the place of
/// the first.
pub type Seen = Vec<(usize, usize, usize, Side, Bookmark, usize)>;

pub fn seen(doc: &Document) -> Seen {
    let mut stories = vec![&doc.main, &doc.notes, &doc.annotations];
    stories.extend(&doc.headers);
    for section in doc.main.paras.iter().filter_map(|p| p.section.as_ref()) {
        stories.extend(section.headers.iter().flat_map(|all| all.iter()));
    }
    stories.extend(doc.section.headers.iter().flat_map(|all| all.iter()));
    let (mut out, mut ids) = (Seen::new(), Vec::<BookmarkId>::new());
    for (s, story) in stories.into_iter().enumerate() {
        assert!(are_sound(&story.paras));
        for (i, p) in story.paras.iter().enumerate() {
            for e in p.bookmarks.all() {
                let first = ids.iter().position(|id| *id == e.id);
                let known = doc.bookmark(e.id).unwrap().clone();
                out.push((s, i, e.at, e.side, known, first.unwrap_or(ids.len())));
                ids.push(e.id);
            }
        }
    }
    out
}

pub fn add(doc: &mut Document, name: &str, owner: Owner) -> BookmarkId {
    let part = match owner {
        Owner::Body => "word/document.xml",
        Owner::Header => "word/header1.xml",
        Owner::Footnote(_) => "word/footnotes.xml",
        Owner::Endnote(_) => "word/endnotes.xml",
    };
    let bookmark = Bookmark {
        part: part.into(),
        number: "4".into(),
        name: name.into(),
        owner,
    };
    doc.add_bookmark(bookmark).unwrap()
}

pub fn put(p: &mut Paragraph, edges: &[(usize, Side, BookmarkId)]) {
    for (at, side, id) in edges {
        assert!(p.bookmarks.push(*at, *side, *id));
    }
}

/// Bookmarks that cross, two that hold nothing at one place, and one around "é".
pub fn body() -> Document {
    body_of(["A", "B&<\"", "C", "D", "É"])
}

pub fn body_of(names: [&str; 5]) -> Document {
    let mut doc = from_plain_text("Ada and Grace\nAé");
    let [a, b, c, d, e] = names.map(|name| add(&mut doc, name, Owner::Body));
    put(
        &mut doc.main.paras[0],
        &[
            (0, Start, a),
            (4, Start, b),
            (7, End, a),
            (8, End, b),
            (13, Start, c),
            (13, End, c),
            (13, Start, d),
            (13, End, d),
        ],
    );
    put(&mut doc.main.paras[1], &[(0, Start, e), (3, End, e)]);
    doc
}

/// One in each kind of story, with one number, of which the last is over two
/// paragraphs.
pub fn everywhere() -> Document {
    let mut doc = body();
    let mut own = doc.headers.clone();
    let mut all = Vec::new();
    for (k, name) in [(0, "Head"), (1, "Foot")] {
        let id = add(&mut doc, name, Owner::Header);
        let mut p = from_plain_text("Page").main.paras.remove(0);
        put(&mut p, &[(1, Start, id), (3, End, id)]);
        all.push(Story { paras: vec![p] });
        // A section with the first header as a copy, and one with its own.
        let id = add(&mut doc, &format!("Own {name}"), Owner::Header);
        let mut p = from_plain_text("Page").main.paras.remove(0);
        put(&mut p, &[(0, Start, id), (0, End, id)]);
        own[k] = Story { paras: vec![p] };
    }
    doc.headers[..2].clone_from_slice(&all);
    let mut first = from_plain_text("One").main.paras.remove(0);
    first.mark = Mark::SectionBreak;
    first.section = Some(Box::new(SectionProps::default()));
    doc.main.paras.insert(0, first);
    doc.section.headers = Some(Arc::new(own));
    for (at, name, owner) in [
        (1, "Note 1", Owner::Footnote("4".into())),
        (2, "Note 2", Owner::Endnote("4".into())),
    ] {
        let note = doc.insert_note(Position::new(at, 1), Default::default(), None);
        let id = add(&mut doc, name, owner);
        let notes = &mut doc.notes.paras;
        let i = notes.iter().position(|p| note_start(p) == Some(note));
        let i = i.unwrap();
        let len = notes[i].len();
        notes[i].insert(len, "Text", Default::default());
        let len = notes[i].len();
        put(&mut notes[i], &[(len - 4, Start, id), (len, End, id)]);
    }
    let long = add(&mut doc, "Long", Owner::Body);
    let last = doc.main.paras.len() - 1;
    let len = doc.main.paras[last].len();
    put(&mut doc.main.paras[last], &[(len, Start, long)]);
    let mut more = from_plain_text("The end").main.paras.remove(0);
    put(&mut more, &[(3, End, long)]);
    doc.main.paras.push(more);
    doc
}
