//! The fields of a form in a .qwp, which is what crash recovery writes too: they
//! come back as they were, and a file that is damaged keeps its text and says so.

use quill_core::control::{Control, Lock, Look};
use quill_core::text::from_plain_text;
use quill_core::{Document, StoryId};
use quill_formats::{native, report};

#[path = "support/qwp.rs"]
mod qwp;
use qwp::{Fields, changed, fields, joined, number, set, with_body, within};

const PARAGRAPH: u64 = 1;
const MAIN: u64 = 6;
const NOTES: u64 = 7;
const RANGE: u64 = 9;
const CONTROL: u64 = 21;

/// "Ada" and "Grace" in two fields that touch, an empty one, and "é" locked.
fn form() -> Document {
    let mut doc = from_plain_text("To AdaGrace: é");
    let mut look = doc.main.paras[0].chp_at(0);
    look.bold = true;
    look.size = 48;
    let lock = |value| Lock::of(Some(value));
    let controls = [
        (Some(-7), "Name", "a<&\u{1f642}", Lock::default(), (3, 6)),
        (None, "", "", lock("sdtLocked"), (6, 11)),
        (Some(i32::MAX), "Empty", "", lock("contentLocked"), (13, 13)),
        (Some(3), "", "t", lock("sdtContentLocked"), (13, 15)),
    ];
    for (number, name, tag, lock, (start, end)) in controls {
        let control = Control {
            number,
            name: name.into(),
            tag: tag.into(),
            lock,
            look: Look(look),
        };
        let id = doc.add_control(control).unwrap();
        assert!(doc.main.paras[0].controls.push(id, start, end));
    }
    doc
}

fn count(doc: &Document) -> usize {
    doc.controls_in_text().len()
}

#[test]
fn a_native_file_keeps_the_fields_of_a_form() {
    let doc = form();
    let bytes = native::write(&doc, 0);
    let (back, notes) = native::read_reported(&bytes).unwrap();
    assert!(notes.is_empty());
    assert_eq!(back.main, doc.main);
    assert!(back.has_same_controls(&doc) && count(&back) == 4);
    for id in back.controls_in_text() {
        let look = back.control(id).unwrap().look.0;
        assert!(look.bold && look.size == 48);
    }
    // Two readings have fields of their own, and the file is the same each time.
    let again = native::read(&bytes).unwrap();
    assert_ne!(again.controls_in_text(), back.controls_in_text());
    assert_eq!(native::write(&again, 0), bytes);
    assert_eq!(native::write_owned(back.snapshot_for_save(), 0), bytes);
    // A document with none has nothing of them in its file.
    let plain = native::write(&from_plain_text("Ada"), 0);
    changed(&plain, |body| {
        assert!(body.iter().all(|(tag, _)| *tag != CONTROL));
        within(body, MAIN, |story| {
            within(story, PARAGRAPH, |p| {
                assert!(p.iter().all(|(tag, _)| *tag != RANGE));
            });
        });
    });
    assert!(native::read_reported(&plain).unwrap().1.is_empty());
}

#[test]
fn a_checked_save_has_the_fields_and_looks_for_them() {
    let folder = std::env::temp_dir().join(format!("quill-native-form-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    for name in ["form.qwp", "form.qwt"] {
        let path = folder.join(name);
        let format = quill_formats::Format::from_path(&path).unwrap();
        quill_formats::save_checked(&form(), &path, format).unwrap_or_else(|_| panic!("{name}"));
        assert!(
            quill_formats::load(&path)
                .unwrap()
                .has_same_controls(&form())
        );
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

/// What a damaged file leaves of the four fields, all with the text it had.
#[test]
fn damaged_fields_leave_their_text_and_a_warning() {
    type Change = fn(&mut Fields);
    fn paragraph(body: &mut Fields, change: impl FnOnce(&mut Fields)) {
        within(body, MAIN, |story| within(story, PARAGRAPH, change));
    }
    fn range(body: &mut Fields, tag: u64, value: u64) {
        paragraph(body, |p| within(p, RANGE, |r| set(r, tag, number(value))));
    }
    fn without(all: &mut Fields, tag: u64) {
        let at = all.iter().position(|(t, _)| *t == tag).unwrap();
        all.remove(at);
    }
    let cases: [(&str, usize, Change); 19] = [
        ("an end past the text", 3, |b| range(b, 3, 400)),
        ("an end that is as large as can be", 3, |b| {
            range(b, 3, u64::MAX)
        }),
        ("an end before the start", 3, |b| range(b, 3, 2)),
        ("a start past the text", 3, |b| range(b, 2, 99)),
        ("a range over the next", 3, |b| range(b, 3, 8)),
        ("a number that no field has", 3, |b| range(b, 1, 77)),
        ("two ranges of one field", 3, |b| range(b, 1, 2)),
        ("half a letter", 3, |b| {
            paragraph(b, |p| {
                let last = p.iter_mut().rfind(|(tag, _)| *tag == RANGE).unwrap();
                let mut r = fields(&last.1);
                set(&mut r, 3, number(14));
                last.1 = joined(&r);
            })
        }),
        ("no start", 3, |b| {
            paragraph(b, |p| within(p, RANGE, |r| without(r, 2)))
        }),
        ("no end", 3, |b| {
            paragraph(b, |p| within(p, RANGE, |r| without(r, 3)))
        }),
        ("a range that cannot be read", 3, |b| {
            paragraph(b, |p| set(p, RANGE, vec![1, 9, 1]))
        }),
        ("a field that is nowhere", 3, |b| {
            paragraph(b, |p| without(p, RANGE))
        }),
        ("a range of nothing known", 3, |b| without(b, CONTROL)),
        ("a field that cannot be read", 3, |b| {
            set(b, CONTROL, vec![0xFF])
        }),
        ("no number", 3, |b| within(b, CONTROL, |c| without(c, 1))),
        ("one number for two fields", 2, |b| {
            within(b, CONTROL, |c| set(c, 1, number(2)))
        }),
        ("a number that Word cannot have", 3, |b| {
            within(b, CONTROL, |c| set(c, 2, number(u64::MAX - 1)))
        }),
        ("a break in a field", 3, |b| {
            paragraph(b, |p| set(p, 1, "To A\naGrace: é".into()))
        }),
        ("a name without end", 4, |b| {
            within(b, CONTROL, |c| set(c, 3, vec![b'x'; 1 << 20]))
        }),
    ];
    let good = native::write(&form(), 0);
    for (what, left, change) in cases {
        let bytes = changed(&good, change);
        let (doc, notes) = native::read_reported(&bytes).unwrap_or_else(|e| panic!("{what}: {e}"));
        let text = doc.main.paras[0].text.replace('\n', "d");
        assert_eq!(text, "To AdaGrace: é", "{what}");
        assert_eq!(notes.notes(), [report::DAMAGED_FIELDS], "{what}");
        assert_eq!(count(&doc), left, "{what}");
        assert!(doc.main.paras[0].controls.fits(&doc.main.paras[0].text));
        // What is left is a sound document.
        let again = native::write(&doc, 0);
        let (back, notes) = native::read_reported(&again).unwrap();
        assert!(notes.is_empty(), "{what}");
        assert!(back.main == doc.main && back.has_same_controls(&doc));
        for id in doc.controls_in_text() {
            let control = doc.control(id).unwrap();
            assert!(control.name.chars().count() <= quill_core::limits::MAX_NAME);
        }
    }
}

/// Only the main text has fields, and a look has nothing but a look.
#[test]
fn a_field_is_only_where_quill_can_have_one() {
    let good = native::write(&form(), 0);
    let moved = changed(&good, |body| {
        let main = body.iter().find(|(tag, _)| *tag == MAIN).unwrap().1.clone();
        set(body, NOTES, main);
        set(body, MAIN, joined(&vec![(PARAGRAPH, Vec::new())]));
    });
    let (doc, notes) = native::read_reported(&moved).unwrap();
    assert_eq!(notes.notes(), [report::DAMAGED_FIELDS]);
    assert!(doc.notes.paras[0].controls.is_empty() && count(&doc) == 0);
    assert_eq!(doc.story(StoryId::Notes).paras[0].text, "To AdaGrace: é");
    // An unknown lock keeps all there is, and a look is kept in bounds.
    let odd = changed(&good, |body| {
        within(body, CONTROL, |c| {
            set(
                c,
                6,
                joined(&vec![
                    (1, number(900)),
                    (2, number(60_000)),
                    (15, number(4)),
                ]),
            );
            c.push((5, number(9)));
        });
    });
    let doc = native::read(&odd).unwrap();
    let control = doc.control(doc.controls_in_text()[0]).unwrap();
    assert!(control.lock.stays && control.lock.is_fixed);
    let look = control.look.0;
    assert_eq!((look.font, look.object), (0, 0));
    assert_eq!(look.size, quill_core::limits::MAX_SIZE);
}

/// Any few bytes of the file can be wrong: what still opens is a sound document,
/// with the fields that Quill can have, and is the same once it is saved.
#[test]
fn a_file_with_wrong_bytes_never_opens_as_an_unsound_form() {
    let archive = native::write(&form(), 0);
    let body = std::cell::RefCell::new(Vec::new());
    changed(&archive, |all| *body.borrow_mut() = joined(all));
    let body = body.into_inner();
    // The fields are in the main text and at the end.
    let main = fields(&body);
    let before = main
        .iter()
        .take_while(|(tag, _)| *tag != MAIN)
        .cloned()
        .collect();
    let from = joined(&before).len();
    let mut state = 0x9e37_79b1_u32;
    let mut next = |n: usize| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state >> 7) as usize % n
    };
    let (mut opened, mut warned, mut kept) = (0, 0, 0);
    for _ in 0..1000 {
        let mut bad = body.clone();
        for _ in 0..=next(3) {
            let at = from + next(bad.len() - from);
            bad[at] = if next(2) == 0 { next(24) } else { next(256) } as u8;
        }
        let bytes = with_body(&archive, |_| bad.clone());
        let Ok((mut doc, notes)) = native::read_reported(&bytes) else {
            continue;
        };
        doc.keep_in_bounds();
        opened += 1;
        warned += usize::from(!notes.is_empty());
        kept += usize::from(count(&doc) > 0);
        assert!(doc.main.paras.iter().all(|p| p.controls.fits(&p.text)));
        let (back, notes) = native::read_reported(&native::write(&doc, 0)).unwrap();
        assert!(notes.is_empty());
        assert!(back.main == doc.main && back.has_same_controls(&doc));
        let word = quill_formats::docx::write(&doc, 0);
        quill_formats::docx::read_fields(&word).unwrap();
    }
    let all = (opened, warned, kept);
    assert!(opened > 100 && warned > 25 && kept > 100, "{all:?}");
}
