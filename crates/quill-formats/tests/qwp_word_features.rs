//! What format 1.19 adds for documents from Word, in a file that is opened as
//! everyone opens one: without the switches that read bookmarks and the fields
//! of a form from a .docx.
//!
//! `qwp-pending/word-features.docx` is made up for this. The release build that
//! first writes 1.19 turns it into `qwp-baseline/word-features.qwp`, as
//! docs/qwp-compatibility.md says. Until then the file is written here. Both have
//! to pass the same checks.

use quill_core::bookmark::{Owner, Side};
use quill_core::control::Lock;
use quill_core::{Document, KeptKind, Object, Paragraph, Rgb, word_settings};
use quill_formats::{Opening, load_as, native};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn tests() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests")
}

/// The input, with all that the switches keep.
fn input() -> Document {
    let opening = Opening {
        reads_bookmarks: true,
        reads_fields: true,
        ..Opening::default()
    };
    let path = tests().join("qwp-pending/word-features.docx");
    load_as(&path, opening).unwrap().0
}

/// The text of each bookmark, with a bar for each paragraph end in it.
fn bookmarks(doc: &Document, paras: &[Paragraph]) -> BTreeMap<String, (Owner, String)> {
    let mut open = BTreeMap::new();
    let mut whole = BTreeMap::new();
    for p in paras {
        let mut from = 0;
        for edge in p.bookmarks.all() {
            for text in open.values_mut() {
                let text: &mut String = text;
                text.push_str(&p.text[from..edge.at]);
            }
            from = edge.at;
            match edge.side {
                Side::Start => assert!(open.insert(edge.id, String::new()).is_none()),
                Side::End => {
                    let text = open.remove(&edge.id).expect("an end has a start");
                    let mark = doc.bookmark(edge.id).unwrap();
                    whole.insert(mark.name.clone(), (mark.owner.clone(), text));
                }
            }
        }
        for text in open.values_mut() {
            text.push_str(&p.text[from..]);
            text.push('|');
        }
    }
    assert!(open.is_empty(), "a bookmark has no end");
    whole
}

fn paragraph<'a>(doc: &'a Document, start: &str) -> &'a Paragraph {
    let mut all = doc.main.paras.iter();
    all.find(|p| p.text.starts_with(start))
        .unwrap_or_else(|| panic!("no paragraph starts with {start}"))
}

fn check_bookmarks(doc: &Document) {
    let said = |owner: Owner, text: &str| (owner, text.to_string());
    let want = [
        ("Both", said(Owner::Body, "a book|and a café")),
        ("Point", said(Owner::Body, "")),
        ("Title", said(Owner::Body, "Invitation")),
        ("_Ref1", said(Owner::Body, "a café map")),
    ];
    let want: BTreeMap<_, _> = want.map(|(name, what)| (name.to_string(), what)).into();
    assert_eq!(bookmarks(doc, &doc.main.paras), want);
    let note = said(Owner::Footnote("1".into()), "the page");
    let want = BTreeMap::from([("InNote".to_string(), note)]);
    assert_eq!(bookmarks(doc, &doc.notes.paras), want);
}

fn check_fields(doc: &Document) {
    let p = paragraph(doc, "To ");
    assert_eq!(p.text, "To Ada from Grace at Paris on Monday.");
    let lock = |value| Lock::of(Some(value));
    let want = [
        (Some(101), "Guest", "guest", Lock::default(), "Ada", true),
        (
            Some(-102),
            "Host",
            "host",
            lock("sdtLocked"),
            "Grace",
            false,
        ),
        (
            Some(103),
            "Place",
            "place",
            lock("contentLocked"),
            "Paris",
            false,
        ),
        (
            Some(104),
            "Day",
            "day",
            lock("sdtContentLocked"),
            "Monday",
            false,
        ),
    ];
    let fields: Vec<_> = p.controls.fields().collect();
    assert_eq!(fields.len(), want.len());
    for (field, (number, name, tag, lock, text, is_bold)) in fields.into_iter().zip(want) {
        let control = doc.control(field.id).unwrap();
        assert_eq!((control.number, control.lock), (number, lock), "{name}");
        assert_eq!((&*control.name, &*control.tag), (name, tag));
        assert_eq!(&p.text[field.start..field.end], text);
        assert_eq!(control.look.0.bold, is_bold, "{name}");
    }
    assert_eq!(doc.controls_in_text().len(), 4);
}

fn check_formatting(doc: &Document) {
    // What is kept for Word, by the element that says it.
    let kept = |id: u32, name: &str| {
        let all = format!("{:?}", word_settings::get(id));
        assert!(all.contains(&format!("\"{name}\"")), "no {name} in {all}");
    };
    let p = paragraph(doc, "Yellow");
    assert_eq!(p.text, "Yellow then twice struck and quiet.");
    let yellow = Some(Rgb(0xffff00));
    assert_eq!(p.chp_at(1).highlight, yellow);
    assert_eq!(p.chp_at("Yellow t".len()).highlight, None);
    let struck = p.chp_at("Yellow then tw".len());
    assert!(struck.strike);
    kept(struck.word, "dstrike");
    kept(p.pap.word, "textAlignment");
    let quiet = p.chp_at("Yellow then twice struck and qu".len());
    let style = doc.styles.character(quiet.character_style).unwrap();
    assert_eq!(style.name, "Quiet");
    kept(style.word, "uiPriority");
    kept(quiet.word, "kern");
    let title = doc.styles.get(paragraph(doc, "Invitation").pap.style);
    assert_eq!(title.name, "Fancy");
    assert_eq!(title.chp.highlight, Some(Rgb(0x00ffff)));
    kept(title.word, "uiPriority");
    kept(title.chp.word, "emboss");

    let row = doc.main.paras.iter().find_map(|p| p.row.as_ref()).unwrap();
    kept(row.word, "hidden");
    kept(row.table_word, "bidiVisual");
    kept(row.cells[0].word, "textDirection");
    kept(row.cells[1].word, "noWrap");
    kept(doc.section.word, "vAlign");
    kept(doc.props.word, "autoHyphenation");
    assert_eq!(doc.props.word_mode, 14);

    let oval = paragraph(doc, "Oval: ");
    let object = oval.chp_of_char("Oval: ".len()).object;
    let Some(Object::Picture(picture)) = doc.object(object) else {
        panic!("the oval is gone");
    };
    let shape = picture.kept.as_ref().unwrap();
    assert_eq!(shape.kind, KeptKind::Shape);
    assert!(shape.xml.contains("prst=\"ellipse\""));
}

fn check(doc: &Document) {
    check_bookmarks(doc);
    check_fields(doc);
    check_formatting(doc);
}

#[test]
fn a_file_has_what_format_1_19_adds() {
    let doc = input();
    check(&doc);
    let mut files = vec![("written now", native::write(&doc, 0))];
    let released = tests().join("qwp-baseline/word-features.qwp");
    if released.exists() {
        files.push(("released", std::fs::read(released).unwrap()));
    }
    let path = std::env::temp_dir().join(format!("quill-1-19-{}.qwp", std::process::id()));
    for (name, bytes) in files {
        println!("{name}");
        std::fs::write(&path, bytes).unwrap();
        let (once, report) = load_as(&path, Opening::default()).unwrap();
        assert!(report.is_empty(), "{name}: {:?}", report.notes());
        check(&once);
        // Saved again it is still all there.
        check(&native::read(&native::write(&once, 0)).unwrap());
    }
    std::fs::remove_file(&path).unwrap();
}
