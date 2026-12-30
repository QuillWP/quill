//! The bookmarks of a .docx in a .qwp, which is what crash recovery writes too: they
//! come back where they were, or none does and the file says so.

use quill_core::bookmark::{BookmarkId, Owner, Side};
use quill_core::text::from_plain_text;
use quill_core::{Position, StoryId};
use quill_formats::{native, report};
use std::sync::Arc;

#[path = "support/marked.rs"]
mod marked;
use Side::{End, Start};
use marked::{add, body, everywhere, put, seen};

#[path = "support/qwp.rs"]
mod qwp;
use qwp::{Fields, changed, fields, joined, number, set, with_body, within};

const PARAGRAPH: u64 = 1;
const MAIN: u64 = 6;
const NOTES: u64 = 7;
const EDGE: u64 = 10;
const BOOKMARK: u64 = 22;

#[test]
fn a_native_file_keeps_bookmarks_in_every_story() {
    for is_template in [false, true] {
        let mut doc = everywhere();
        doc.props.template = is_template;
        let want = seen(&doc);
        assert_eq!(want.len(), 2 * 12);
        let bytes = native::write(&doc, 0);
        let (back, notes) = native::read_reported(&bytes).unwrap();
        assert!(notes.is_empty(), "{:?}", notes.notes());
        assert_eq!(back.main, doc.main);
        assert_eq!(seen(&back), want);
        // Two readings have bookmarks of their own, and the file is the same.
        let again = native::read(&bytes).unwrap();
        assert_ne!(again.bookmarks_in_text(), back.bookmarks_in_text());
        assert_eq!(native::write(&again, 0), bytes);
        assert_eq!(native::write_owned(back.snapshot_for_save(), 0), bytes);
    }
}

/// The check that a save makes looks for them.
#[test]
fn a_checked_save_has_the_bookmarks() {
    let folder = std::env::temp_dir().join(format!("quill-native-marks-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let doc = everywhere();
    for name in ["marked.qwp", "marked.qwt"] {
        let path = folder.join(name);
        let format = quill_formats::Format::from_path(&path).unwrap();
        quill_formats::save_checked(&doc, &path, format).unwrap_or_else(|_| panic!("{name}"));
        assert!(quill_formats::load(&path).unwrap().has_same_bookmarks(&doc));
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

/// They go on as before in a document that was read, also where one is over two
/// paragraphs because Quill split it.
#[test]
fn bookmarks_go_on_after_reading() {
    let mut edited = [body(), native::read(&native::write(&body(), 0)).unwrap()];
    for doc in &mut edited {
        let at = |para, at| Position::new(para, at);
        doc.split_paragraph(StoryId::Main, at(0, 5));
        let chp = doc.main.paras[0].chp_at(0);
        doc.insert_text(StoryId::Main, at(2, 0), "é", chp);
        doc.delete(StoryId::Main, at(0, 0), at(0, 2));
    }
    let [here, back] = &edited;
    assert_eq!(seen(back), seen(here));
    let again = native::read(&native::write(back, 0)).unwrap();
    assert_eq!(seen(&again), seen(here));
    let all = seen(here);
    let is_split = |name: &str| {
        let mut places = all.iter().filter(|e| e.4.name == name).map(|e| e.1);
        places.next() != places.next()
    };
    assert!(is_split("A") && is_split("B&<\""));
}

/// What only Undo has, and what is not whole, is not in the file. Of a header that
/// is there twice the first has them.
#[test]
fn only_whole_bookmarks_are_written() {
    let mut doc = body();
    let want = seen(&doc);
    let gone = add(&mut doc, "Gone", Owner::Body);
    let half = add(&mut doc, "Half", Owner::Body);
    let turned = add(&mut doc, "Turned", Owner::Body);
    let lost = add(&mut doc, "Lost", Owner::Header);
    let extra: [(usize, Side, BookmarkId); 5] = [
        (3, Start, half),
        (3, End, turned),
        (3, Start, turned),
        (3, Start, lost),
        (3, End, lost),
    ];
    put(&mut doc.main.paras[1], &extra);
    assert!(doc.bookmark(gone).is_some());
    let (back, notes) = native::read_reported(&native::write(&doc, 0)).unwrap();
    assert!(notes.is_empty());
    assert_eq!(seen(&back), want);

    let mut doc = everywhere();
    let mut own = doc.section.headers.take().unwrap().to_vec();
    own[0] = doc.headers[0].clone();
    doc.section.headers = Some(Arc::new(own));
    let back = native::read(&native::write(&doc, 0)).unwrap();
    let head: Vec<_> = seen(&back)
        .into_iter()
        .filter(|e| e.4.name == "Head")
        .collect();
    assert!(head.len() == 2 && head.iter().all(|e| e.0 == 3));
}

/// A document without any is the file it was before there were such tags.
#[test]
fn no_bookmarks_no_tags() {
    let mut doc = from_plain_text("Ada");
    let plain = native::write(&doc, 0);
    changed(&plain, |all| {
        assert!(all.iter().all(|(tag, _)| *tag != BOOKMARK));
        paragraph(all, |p| assert!(p.iter().all(|(tag, _)| *tag != EDGE)));
    });
    add(&mut doc, "Gone", Owner::Body);
    assert_eq!(native::write(&doc, 0), plain);
    assert!(!native::read(&plain).unwrap().has_bookmarks());
}

fn paragraph(body: &mut Fields, change: impl FnOnce(&mut Fields)) {
    within(body, MAIN, |story| within(story, PARAGRAPH, change));
}

/// Change the edge `n` of the first paragraph.
fn edge(body: &mut Fields, n: usize, change: impl FnOnce(&mut Fields)) {
    paragraph(body, |p| {
        let mut all = p.iter_mut().filter(|(tag, _)| *tag == EDGE);
        let (_, body) = all.nth(n).unwrap();
        let mut inner = fields(body);
        change(&mut inner);
        *body = joined(&inner);
    });
}

fn without(all: &mut Fields, tag: u64) {
    let at = all.iter().position(|(t, _)| *t == tag).unwrap();
    all.remove(at);
}

/// Whatever is wrong with any bookmark, none is read, and all the text is.
#[test]
fn damaged_bookmarks_are_all_left_out() {
    type Change = fn(&mut Fields);
    fn what(all: &mut Fields, change: impl FnOnce(&mut Fields)) {
        within(all, BOOKMARK, change);
    }
    let cases: [(&str, Change); 28] = [
        ("no end", |b| {
            paragraph(b, |p| {
                let at = p.iter().rposition(|(tag, _)| *tag == EDGE).unwrap();
                p.remove(at);
            })
        }),
        ("no start", |b| paragraph(b, |p| without(p, EDGE))),
        ("two starts", |b| edge(b, 2, |e| without(e, 3))),
        ("an end first", |b| edge(b, 0, |e| e.push((3, number(1))))),
        ("three edges", |b| {
            paragraph(b, |p| {
                let last = p.iter().rfind(|(tag, _)| *tag == EDGE).unwrap().clone();
                p.push(last);
            })
        }),
        ("a number that none has", |b| {
            edge(b, 0, |e| set(e, 1, number(77)))
        }),
        ("a number that is too large", |b| {
            edge(b, 0, |e| set(e, 1, number(1 << 32 | 1)))
        }),
        ("another one's number", |b| {
            edge(b, 0, |e| set(e, 1, number(2)))
        }),
        ("no bookmark", |b| edge(b, 0, |e| without(e, 1))),
        ("no place", |b| edge(b, 0, |e| without(e, 2))),
        ("a place before the last", |b| {
            edge(b, 1, |e| set(e, 2, number(8)))
        }),
        ("a place past the text", |b| {
            edge(b, 7, |e| set(e, 2, number(14)))
        }),
        ("the last place there is", |b| {
            edge(b, 7, |e| set(e, 2, number(u64::MAX)))
        }),
        ("half a letter", |b| {
            paragraph(b, |p| set(p, 1, "Ada é and Grac".into()));
            edge(b, 1, |e| set(e, 2, number(5)));
        }),
        ("an edge that cannot be read", |b| {
            paragraph(b, |p| set(p, EDGE, vec![1, 9, 1]))
        }),
        ("a bookmark that cannot be read", |b| {
            set(b, BOOKMARK, vec![0xFF])
        }),
        ("a bookmark that is not there", |b| without(b, BOOKMARK)),
        ("a bookmark that is nowhere", |b| {
            let mut more = b.iter().find(|(tag, _)| *tag == BOOKMARK).unwrap().clone();
            let mut inner = fields(&more.1);
            set(&mut inner, 1, number(99));
            more.1 = joined(&inner);
            b.push(more);
        }),
        ("one number for two", |b| what(b, |k| set(k, 1, number(2)))),
        ("no number", |b| what(b, |k| without(k, 1))),
        ("no part", |b| what(b, |k| without(k, 2))),
        ("no number in Word", |b| what(b, |k| without(k, 3))),
        ("no name", |b| what(b, |k| without(k, 4))),
        ("a name with nothing", |b| what(b, |k| set(k, 4, vec![]))),
        ("a name with no end", |b| {
            what(b, |k| set(k, 4, vec![b'x'; 1 << 20]))
        }),
        ("a name that is no text", |b| {
            what(b, |k| set(k, 4, vec![0xFF]))
        }),
        ("an owner of another story", |b| {
            what(b, |k| set(k, 5, number(1)))
        }),
        ("an owner that is not known", |b| {
            what(b, |k| set(k, 5, number(9)))
        }),
    ];
    let good = native::write(&body(), 0);
    for (what, change) in cases {
        check_damaged(&changed(&good, change), what);
    }
    // The whole main text is a comment's, a header's or a note's.
    for tag in [NOTES, 8] {
        let moved = changed(&good, |body| {
            let main = body.iter().find(|(tag, _)| *tag == MAIN).unwrap();
            let main = main.1.clone();
            set(body, tag, main);
            set(body, MAIN, joined(&vec![(PARAGRAPH, Vec::new())]));
        });
        check_damaged(&moved, "another story");
    }
}

fn check_damaged(bytes: &[u8], what: &str) {
    let (doc, notes) = native::read_reported(bytes).unwrap_or_else(|e| panic!("{what}: {e}"));
    assert_eq!(notes.notes(), [report::DAMAGED_BOOKMARKS], "{what}");
    assert!(!doc.has_bookmarks() && seen(&doc).is_empty(), "{what}");
    let mut words = doc.main.paras.iter().chain(&doc.notes.paras);
    let has_text = words.any(|p| p.text.contains("Grac"));
    assert!(has_text || what == "another story", "{what}");
    // What is left is a sound document.
    let (back, notes) = native::read_reported(&native::write(&doc, 0)).unwrap();
    assert!(notes.is_empty() && back.main == doc.main, "{what}");
}

/// Two notes can have one number, in one kind of note and the other. One bookmark
/// is in one note.
#[test]
fn a_bookmark_is_in_one_note() {
    let doc = everywhere();
    let notes: Vec<_> = seen(&doc).into_iter().filter(|e| e.0 == 1).collect();
    assert!(notes.len() == 4 && notes[0].4 != notes[2].4 && notes[0].4.number == notes[2].4.number);
    let bytes = changed(&native::write(&doc, 0), |body| {
        within(body, NOTES, |story| {
            // The ends of the two change places.
            let mut ends = Vec::new();
            for (_, p) in story.iter_mut() {
                let mut inner = fields(p);
                if let Some(at) = inner.iter().rposition(|(tag, _)| *tag == EDGE) {
                    ends.push(inner.remove(at));
                    *p = joined(&inner);
                }
            }
            for (_, p) in story.iter_mut() {
                let mut inner = fields(p);
                if inner.iter().any(|(tag, _)| *tag == EDGE) {
                    inner.push(ends.pop().unwrap());
                    *p = joined(&inner);
                }
            }
        });
    });
    check_damaged(&bytes, "two notes");
}

/// Any few bytes can be wrong: what still opens has all bookmarks in sound places,
/// or none.
#[test]
fn a_file_with_wrong_bytes_never_has_unsound_bookmarks() {
    let good = native::write(&body(), 0);
    let body = std::cell::RefCell::new(Vec::new());
    with_body(&good, |b| body.replace(b.to_vec()));
    let body = body.into_inner();
    // The bookmarks are last, and before them the main text.
    let all = fields(&body);
    let is_before = |tag: u64| tag != MAIN;
    let before: Vec<_> = all
        .iter()
        .take_while(|(tag, _)| is_before(*tag))
        .cloned()
        .collect();
    let from = joined(&before).len();
    let check = |at: usize| {
        let (mut opened, mut warned, mut most) = (0, 0, 0);
        for wrong in [0, 1, body[at].wrapping_add(1), 0xFF] {
            let mut bad = body.clone();
            bad[at] = wrong;
            let bytes = with_body(&good, |_| bad.clone());
            let Ok((doc, notes)) = native::read_reported(&bytes) else {
                continue;
            };
            opened += 1;
            let is_warned = notes.notes().contains(&report::DAMAGED_BOOKMARKS);
            warned += usize::from(is_warned);
            let all = seen(&doc);
            assert!(!is_warned || all.is_empty());
            assert_eq!(all.len(), 2 * doc.bookmarks_in_text().len());
            most = most.max(all.len());
            let (back, notes) = native::read_reported(&native::write(&doc, 0)).unwrap();
            assert!(notes.is_empty());
            assert_eq!(seen(&back), all);
        }
        (opened, warned, most)
    };
    let (mut opened, mut warned, mut most) = (0, 0, 0);
    std::thread::scope(|scope| {
        let parts = (0..4).map(|part| {
            let places = (from..body.len()).skip(part).step_by(4);
            let check = &check;
            scope.spawn(move || places.map(check).collect::<Vec<_>>())
        });
        let parts: Vec<_> = parts.collect();
        for (o, w, m) in parts.into_iter().flat_map(|part| part.join().unwrap()) {
            (opened, warned, most) = (opened + o, warned + w, m.max(most));
        }
    });
    assert!(
        opened > 200 && warned > 50 && most == 10,
        "{opened} {warned} {most}"
    );
}
