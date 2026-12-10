#![no_main]

use libfuzzer_sys::fuzz_target;
use quill_app_fuzz::clipboard_rich::RichContent;
use quill_core::para::chars;
use quill_core::sources::{Citation, CitationEntry, Name, Source, SourceKind};
use quill_core::{Document, Position, Selection, StoryId};
use std::collections::HashMap;

#[path = "../support/editing.rs"]
mod editing;

/// A document with sources whose tags a paste is likely to bring, one of
/// them cited in the text and one in a footnote.
fn target() -> Document {
    let mut doc = quill_core::text::from_plain_text("Existing text\nSecond paragraph");
    for (i, tag) in ["knuth1984", "smith", "Smith2020", "a"].iter().enumerate() {
        let mut s = Source::new(tag, SourceKind::ALL[i % SourceKind::ALL.len()]);
        s.title = format!("Work number {i} already here");
        s.year = format!("{}", 2000 + i);
        s.authors = vec![Name::person("Here", "Ann")];
        doc.add_source(s).unwrap();
    }
    let chp = doc.main.paras[0].chp_at(0);
    let cite = |tag: &str| Citation {
        entries: vec![CitationEntry::new(tag)],
    };
    doc.insert_citation(Position::new(0, 8), chp, cite("knuth1984"));
    let note = doc.insert_note(Position::new(1, 6), chp, None);
    doc.reconcile_notes();
    let at = doc.note_text_start(note).unwrap();
    doc.insert_text(StoryId::Notes, at, "See ", chp);
    let at = doc.note_text_start(note).unwrap();
    // A citation in a note goes in through the main text's command, so put
    // the mark there by hand as a reader would.
    let mark = quill_core::CharProps { object: 900, ..chp };
    doc.citations.insert(900, cite("smith"));
    doc.insert_text(StoryId::Notes, at, &chars::CITATION.to_string(), mark);
    doc.forget_history();
    doc
}

/// A position in `story` from two bytes, on a character boundary.
fn position(doc: &Document, story: StoryId, a: u8, b: u8) -> Position {
    let paras = &doc.story(story).paras;
    let para = usize::from(a) % paras.len();
    let text = &paras[para].text;
    let offsets: Vec<_> = text
        .char_indices()
        .map(|(i, _)| i)
        .chain([text.len()])
        .collect();
    Position::new(para, offsets[usize::from(b) % offsets.len()])
}

/// Each citation in the text, by id, with the works its entries name here
/// (tags left out, since a paste may rename them).
fn works(doc: &Document) -> HashMap<u32, Vec<Option<Source>>> {
    doc.citation_ids()
        .into_iter()
        .filter_map(|id| {
            let c = doc.citation(id)?;
            let named = c
                .entries
                .iter()
                .map(|e| {
                    doc.source(&e.tag).map(|s| Source {
                        tag: String::new(),
                        ..s.clone()
                    })
                })
                .collect();
            Some((id, named))
        })
        .collect()
}

fn unique_tags(doc: &Document) -> bool {
    let mut tags: Vec<&str> = doc.sources.iter().map(|s| s.tag.as_str()).collect();
    let count = tags.len();
    tags.sort_unstable();
    tags.dedup();
    tags.len() == count
}

fn no_marks_outside_main_and_notes(doc: &Document) {
    for story in std::iter::once(&doc.annotations).chain(doc.headers.iter()) {
        for p in &story.paras {
            assert!(
                !p.text.contains(chars::CITATION),
                "a citation mark in {:?}",
                p.text
            );
        }
    }
}

// The first byte picks where the paste goes (the text, a footnote or a
// header) and whether the copy comes from the document itself; the next four
// pick the range copied. The rest is a .qwp or .docx document.
fuzz_target!(|data: &[u8]| {
    if data.len() < 5 {
        return;
    }
    let (head, body) = data.split_at(5);
    let read = if body.starts_with(b"PK") {
        quill_formats::docx::read(body)
    } else {
        quill_formats::native::read(body)
    };
    let Ok(mut from) = read else {
        return;
    };
    from.keep_in_bounds();
    let mut to = if head[0] & 4 != 0 {
        from.clone()
    } else {
        target()
    };
    let mut a = position(&from, StoryId::Main, head[1], head[2]);
    let mut b = position(&from, StoryId::Main, head[3], head[4]);
    if b < a {
        std::mem::swap(&mut a, &mut b);
    }
    let fragment = from.copy(StoryId::Main, a, b);
    let rich = RichContent::new(&from, fragment);

    let before = editing::round_trip::snapshot(&to);
    let before_works = works(&to);
    let unique_before = unique_tags(&to);
    let story = match head[0] % 3 {
        0 => StoryId::Main,
        1 if to.notes.paras.len() > 1 || !to.notes.paras[0].text.is_empty() => StoryId::Notes,
        _ => StoryId::Header,
    };
    let at = position(&to, story, 0, 4);
    let selection = Selection::caret(at);
    to.begin("Paste", selection);
    let fragment = rich.prepare(&mut to);
    to.insert_fragment(story, at, &fragment);
    to.commit(selection);
    if story == StoryId::Notes {
        to.reconcile_notes();
    }

    editing::valid(&to);
    no_marks_outside_main_and_notes(&to);
    // The citations already here still name the works they named.
    let after = works(&to);
    for (id, named) in &before_works {
        let Some(now) = after.get(id) else { continue };
        for (was, is) in named.iter().zip(now) {
            if was.is_some() {
                assert_eq!(is, was, "citation {id} names another work after the paste");
            }
        }
    }
    // A paste never gives two sources the same tag.
    if unique_before {
        assert!(unique_tags(&to), "two sources share a tag");
    }
    editing::round_trip::check_imported(&to);

    to.undo().expect("the paste undoes");
    assert_eq!(
        editing::round_trip::snapshot(&to),
        before,
        "Undo must restore the document"
    );
});
