//! Content controls, such as the fields of a form: a locked one stays, and
//! text is typed in a plain one without a change to anything else of it.

#[path = "support/controls.rs"]
mod support;

use quill_core::{Document, Position, StoryId};
use quill_formats::docx::patch::{Uncovered, patched};
use quill_formats::docx::source::DocxSource;
use quill_formats::zip;
use support::{MAIN, control, fixture, open, parts, put};

const ADA: &str = r#"<w:r w:rsidR="00AB12CD"><w:rPr><w:i/></w:rPr><w:t>Ada</w:t></w:r>"#;
const W15: &str = "http://schemas.microsoft.com/office/word/2012/wordml";

fn t(text: &str) -> String {
    format!("<w:r><w:t>{text}</w:t></w:r>")
}

fn p(inside: &str) -> String {
    format!("<w:p>{inside}</w:p>")
}

fn lock(value: &str) -> String {
    format!(r#"<w:lock w:val="{value}"/><w:text/>"#)
}

/// `body` with its controls as they are, or in the ISO strict form.
fn in_both_forms(body: &str) -> [String; 2] {
    let space = r#"xmlns:w="http://purl.oclc.org/ooxml/wordprocessingml/main""#;
    let strict = body.replace("<w:sdt>", &format!("<w:sdt {space}>"));
    assert_ne!(strict, body);
    [body.to_string(), strict]
}

/// `inside` between two words, in a paragraph between two others.
fn around(inside: &str) -> String {
    let own = p(&(t("Before") + inside + &t("After")));
    p(&t("One")) + &own + &p(&t("Two"))
}

fn with(bytes: &[u8], from: &str, to: &str) -> support::Parts {
    let mut all = parts(bytes);
    let main = all.get_mut(MAIN).unwrap();
    assert_eq!(main.matches(from).count(), 1, "{from}");
    *main = main.replace(from, to);
    all
}

fn is_refused(source: &DocxSource, doc: &Document) -> bool {
    let before = source.bytes().to_vec();
    let is_refused = patched(source, doc, 0).is_err();
    assert_eq!(source.bytes(), before);
    is_refused
}

fn delete(doc: &mut Document, from: (usize, usize), to: (usize, usize)) {
    let at = |(para, offset)| Position::new(para, offset);
    doc.delete(StoryId::Main, at(from), at(to));
}

type Edit = (&'static str, fn(&mut Document));

/// Ways to take out the control of `around`.
const REMOVALS: [Edit; 5] = [
    ("alone", |doc| put(doc, 1, (6, 9), "")),
    ("with words beside it", |doc| put(doc, 1, (4, 11), "")),
    ("with its paragraph", |doc| delete(doc, (1, 0), (2, 0))),
    ("over paragraphs", |doc| delete(doc, (0, 1), (2, 1))),
    ("up to the end of its paragraph", |doc| {
        delete(doc, (1, 3), (2, 0));
    }),
];

#[test]
fn a_locked_control_does_not_go() {
    let w = |name: &str| format!(r#"<w:{name} w:val="unlocked"/>"#);
    let text = "<w:text/>";
    let locks = [
        ("free", text.to_string(), true),
        ("unlocked", lock("unlocked"), true),
        ("contents only", lock("contentLocked"), true),
        (
            "the lock of another program",
            format!(r#"<x:lock xmlns:x="urn:x" w:val="sdtLocked"/>{text}"#),
            true,
        ),
        ("itself", lock("sdtLocked"), false),
        ("all of it", lock("sdtContentLocked"), false),
        ("a lock that is not known", lock("Locked"), false),
        (
            "a lock that says nothing",
            format!("<w:lock/>{text}"),
            false,
        ),
        (
            "the value of another program",
            format!(r#"<w:lock xmlns:x="urn:x" x:val="unlocked"/>{text}"#),
            false,
        ),
        ("two locks", w("lock") + &lock("sdtLocked"), false),
        ("two that are the same", w("lock") + &w("lock"), false),
        (
            "one for some versions",
            format!(
                r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice Requires="w14">{}</mc:Choice></mc:AlternateContent>"#,
                lock("sdtLocked")
            ),
            false,
        ),
    ];
    let all = locks.iter().flat_map(|(name, props, can_go)| {
        in_both_forms(&around(&control(props, ADA))).map(|body| (name, body, *can_go))
    });
    for (name, body, can_go) in all {
        let (source, doc) = open(fixture::package(&body));
        assert_eq!(doc.main.paras[1].text, "BeforeAdaAfter");
        for (how, edit) in REMOVALS {
            let mut doc = doc.clone();
            edit(&mut doc);
            assert_eq!(is_refused(&source, &doc), !can_go, "{name}, {how}");
        }
        let mut beside = doc.clone();
        put(&mut beside, 1, (3, 3), "!");
        let saved = patched(&source, &beside, 0).unwrap();
        let want = with(source.bytes(), ">Before<", ">Bef!ore<");
        assert_eq!(parts(&saved), want, "{name}");
    }
}

/// A control with nothing in it is not in the text, so an edit over it cannot be
/// seen to take it out. A lock keeps it all the same.
#[test]
fn a_locked_control_with_nothing_in_it_does_not_go() {
    for content in ["", "<w:r/>", "<w:r><w:t></w:t></w:r>"] {
        let inside = control(&lock("sdtLocked"), content);
        let (source, doc) = open(fixture::package(&around(&inside)));
        assert_eq!(doc.main.paras[1].text, "BeforeAfter");
        let edits: [Edit; 4] = [
            ("around it", |doc| put(doc, 1, (3, 9), "")),
            ("all words", |doc| put(doc, 1, (0, 11), "")),
            ("its paragraph", |doc| delete(doc, (1, 0), (2, 0))),
            ("over paragraphs", |doc| delete(doc, (0, 1), (2, 1))),
        ];
        for (name, edit) in edits {
            let mut doc = doc.clone();
            edit(&mut doc);
            if let Ok(saved) = patched(&source, &doc, 0) {
                assert!(parts(&saved)[MAIN].contains(&inside), "{name} {content}");
            }
        }
    }
}

/// The lock counts wherever the control is, and one in a control that is free
/// keeps that too.
#[test]
fn a_locked_control_in_something_else_does_not_go() {
    let mark = |kind: &str| format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#);
    let code = "<w:r><w:instrText> REF x </w:instrText></w:r>";
    let ins = r#"<w:ins w:id="9" w:author="A" w:date="2026-01-01T00:00:00Z">"#;
    for (value, can_go) in [("unlocked", true), ("sdtLocked", false)] {
        let inner = control(&lock(value), ADA);
        let field = format!(
            "{}{code}{}{inner}{}",
            mark("begin"),
            mark("separate"),
            mark("end")
        );
        let strict = around(&inner).replace(
            "<w:sdt>",
            r#"<w:sdt xmlns:w="http://purl.oclc.org/ooxml/wordprocessingml/main">"#,
        );
        let cases = [
            ("a control", around(&control("<w:richText/>", &inner))),
            (
                "a tag",
                around(&format!(
                    r#"<w:smartTag w:element="x">{inner}</w:smartTag>"#
                )),
            ),
            ("an insertion", around(&format!("{ins}{inner}</w:ins>"))),
            ("a field", around(&field)),
            ("the strict format", strict),
        ];
        for (name, body) in cases {
            let (source, mut doc) = open(fixture::package(&body));
            assert_eq!(doc.main.paras[1].text, "BeforeAdaAfter", "{name}");
            put(&mut doc, 1, (6, 9), "");
            assert_eq!(is_refused(&source, &doc), !can_go, "{value} in {name}");
        }
    }
    // Which of two sets of properties holds is not said, so nothing goes.
    let once = "<w:sdtPr><w:text/></w:sdtPr>";
    let twice = control("<w:text/>", ADA).replace(once, &once.repeat(2));
    let (source, mut doc) = open(fixture::package(&around(&twice)));
    put(&mut doc, 1, (6, 9), "");
    assert!(is_refused(&source, &doc));
    // Paragraphs and cells in a control are not mapped, locked or not.
    let grid = r#"<w:tblPr/><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid>"#;
    let row = format!("<w:tr><w:tc>{}</w:tc></w:tr>", p(&t("Ada")));
    let locked = |inside: &str| control(r#"<w:lock w:val="sdtLocked"/>"#, inside);
    let blocks = [
        locked(&p(&t("Ada"))),
        locked(&format!("<w:tbl>{grid}{row}</w:tbl>")),
        format!("<w:tbl>{grid}{}</w:tbl>", locked(&row)),
    ];
    for block in blocks {
        let (source, doc) = open(fixture::package(&(p(&t("One")) + &block + &p(&t("Two")))));
        let last = doc.main.paras.len() - 1;
        let mut words = doc.clone();
        put(&mut words, 1, (0, 3), "");
        assert!(is_refused(&source, &words), "{block}");
        let mut whole = doc.clone();
        whole.main.paras.drain(1..last);
        assert!(is_refused(&source, &whole), "{block}");
    }
}

#[test]
fn the_look_of_locked_text_does_not_change() {
    for (value, is_open) in [
        ("unlocked", true),
        ("sdtLocked", true),
        ("contentLocked", false),
        ("sdtContentLocked", false),
        ("Locked", false),
    ] {
        let inside = control(&lock(value), ADA);
        let (source, doc) = open(fixture::package(&around(&inside)));
        for (from, to) in [(6, 9), (0, 14)] {
            let mut bold = doc.clone();
            let at = |offset| Position::new(1, offset);
            bold.format_chars(StoryId::Main, at(from), at(to), |look| look.bold = true);
            assert_eq!(is_refused(&source, &bold), !is_open, "{value}");
        }
        // The paragraph and the words beside it can.
        let mut beside = doc.clone();
        beside.main.paras[1].pap.align = quill_core::props::Align::Center;
        let (a, b) = (Position::new(1, 0), Position::new(1, 6));
        beside.format_chars(StoryId::Main, a, b, |look| look.bold = true);
        let saved = patched(&source, &beside, 0).unwrap();
        assert!(parts(&saved)[MAIN].contains(&inside), "{value}");
    }
}

#[test]
fn text_is_typed_in_a_plain_control() {
    let more = r#"<w:rPr><w:b/></w:rPr><w:alias w:val="Name"/><w:tag w:val="n"/><w:id w:val="5"/><w:lock w:val="unlocked"/><w:placeholder><w:docPart w:val="D"/></w:placeholder><w15:appearance xmlns:w15="W15" w15:val="tags"/><w15:color xmlns:w15="W15" w:val="FF0000"/><w:text w:multiLine="1"/>"#;
    let plain = control("<w:text/>", ADA);
    let ended = |end: &str| plain.replace("</w:sdtPr>", &format!("</w:sdtPr>{end}"));
    let kinds = [
        plain.clone(),
        control(&more.replace("W15", W15), ADA),
        ended("<w:sdtEndPr/>"),
        ended("<w:sdtEndPr><w:rPr><w:b/></w:rPr></w:sdtEndPr>"),
    ];
    for inside in kinds {
        let bytes = fixture::package(&around(&inside));
        let (source, mut doc) = open(bytes.clone());
        put(&mut doc, 1, (7, 7), "\u{e9} &<");
        let saved = patched(&source, &doc, 0).unwrap().into_owned();
        let want = with(&bytes, ">Ada<", ">A\u{e9} &amp;&lt;da<");
        assert_eq!(parts(&saved), want);
        // It is opened again and changed again, with another paragraph.
        let (next, mut back) = open(saved.clone());
        assert_eq!(back.main, doc.main);
        put(&mut back, 1, (7, 9), "\u{1F600}");
        put(&mut back, 2, (1, 1), "+");
        let main = want[MAIN].replace(">A\u{e9} &amp;", ">A\u{1F600} &amp;");
        let saved = patched(&next, &back, 0).unwrap();
        assert_eq!(parts(&saved)[MAIN], main.replace(">Two<", ">T+wo<"));
    }
}

/// Undo and Redo go past saves, with an edit elsewhere between.
#[test]
fn text_in_a_control_is_taken_back_after_a_save() {
    let bytes = fixture::package(&around(&control("<w:text/>", ADA)));
    let (source, mut doc) = open(bytes.clone());
    let save = |source: &DocxSource, doc: &Document| {
        let saved = patched(source, doc, 0).unwrap().into_owned();
        assert_eq!(open(saved.clone()).1.main, doc.main);
        source.edited(saved, doc)
    };
    put(&mut doc, 1, (7, 7), "n");
    let first = save(&source, &doc);
    put(&mut doc, 1, (8, 8), "a");
    put(&mut doc, 2, (1, 1), "+");
    let second = save(&first, &doc);
    let both = with(first.bytes(), ">Anda<", ">Anada<");
    let both = both[MAIN].replace(">Two<", ">T+wo<");
    assert_eq!(parts(second.bytes())[MAIN], both);
    doc.undo().unwrap();
    doc.undo().unwrap();
    let back = save(&second, &doc);
    assert_eq!(parts(back.bytes()), parts(first.bytes()));
    doc.redo().unwrap();
    let on = save(&back, &doc);
    assert_eq!(parts(on.bytes()), with(first.bytes(), ">Anda<", ">Anada<"));
    while doc.undo().is_some() {}
    assert_eq!(parts(save(&on, &doc).bytes()), parts(&bytes));
}

/// Text that is not plain, or that something else depends on, does not change.
#[test]
fn text_is_not_typed_in_a_control_that_is_not_plain() {
    let own = |props: &str| control(&format!("{props}<w:text/>"), ADA);
    let holds = |content: &str| control("<w:text/>", content);
    let run = |inside: &str| holds(&format!("<w:r>{inside}</w:r>"));
    let good = control("<w:text/>", ADA);
    let ended = |end: &str| good.replace("</w:sdtPr>", &format!("</w:sdtPr>{end}"));
    let cases = [
        ("no kind", control("", ADA)),
        ("rich text", control("<w:richText/>", ADA)),
        ("a list", control("<w:text/><w:dropDownList/>", ADA)),
        ("a date", control("<w:date/>", ADA)),
        ("tied to data", own(r#"<w:dataBinding w:xpath="/a"/>"#)),
        (
            "tied to data by a later Word",
            own(&format!(
                r#"<w15:dataBinding xmlns:w15="{W15}" w:xpath="/a"/>"#
            )),
        ),
        ("a placeholder", own("<w:showingPlcHdr/>")),
        (
            "no placeholder, said so",
            own(r#"<w:showingPlcHdr w:val="0"/>"#),
        ),
        ("for one use", own("<w:temporary/>")),
        (
            "one that repeats",
            own(&format!(r#"<w15:repeatingSectionItem xmlns:w15="{W15}"/>"#)),
        ),
        ("not known", own("<w:strange/>")),
        (
            "the kind of another program",
            control(r#"<x:text xmlns:x="urn:x"/>"#, ADA),
        ),
        ("a kind named twice", own("<w:text/>")),
        (
            "tracked properties",
            own(r#"<w:rPr><w:rPrChange w:id="1" w:author="A"><w:rPr/></w:rPrChange></w:rPr>"#),
        ),
        ("it cannot go", own(r#"<w:lock w:val="sdtLocked"/>"#)),
        ("contents locked", own(r#"<w:lock w:val="contentLocked"/>"#)),
        ("two looks of its end", ended("<w:sdtEndPr/><w:sdtEndPr/>")),
        (
            "more at its end",
            ended("<w:sdtEndPr><w:strange/></w:sdtEndPr>"),
        ),
        (
            "another program's end",
            ended(r#"<x:sdtEndPr xmlns:x="urn:x"/>"#),
        ),
        (
            "two runs",
            holds("<w:r><w:t>Ad</w:t></w:r><w:r><w:t>a</w:t></w:r>"),
        ),
        ("two texts", run("<w:t>Ad</w:t><w:t>a</w:t>")),
        (
            "a mark in the text",
            run("<w:t>Ad</w:t><w:lastRenderedPageBreak/><w:t>a</w:t>"),
        ),
        (
            "a spelling mark of another program",
            holds(&(ADA.to_string() + r#"<x:proofErr xmlns:x="urn:x"/>"#)),
        ),
        (
            "a bookmark",
            holds(
                &(ADA.to_string()
                    + r#"<w:bookmarkStart w:id="1" w:name="b"/><w:bookmarkEnd w:id="1"/>"#),
            ),
        ),
        (
            "an empty control too",
            holds(&(ADA.to_string() + &control(&lock("sdtLocked"), ""))),
        ),
        ("another control", holds(&control("<w:text/>", ADA))),
        (
            "an insertion",
            holds(&format!(
                r#"<w:ins w:id="9" w:author="A" w:date="2026-01-01T00:00:00Z">{ADA}</w:ins>"#
            )),
        ),
        (
            "text spelled another way",
            run("<w:t><![CDATA[Ada]]></w:t>"),
        ),
        ("a comment to nobody", run("<w:t>Ad<!-- -->a</w:t>")),
        (
            "a run that is more",
            holds(&ADA.replace("w:rsidR", "w:strange")),
        ),
        ("text that is more", run(r#"<w:t w:strange="1">Ada</w:t>"#)),
        (
            "in a link",
            format!(r#"<w:hyperlink w:anchor="b">{good}</w:hyperlink>"#),
        ),
    ];
    let types = |inside: &str| {
        let (source, mut doc) = open(fixture::package(&around(inside)));
        assert_eq!(doc.main.paras[1].text, "BeforeAdaAfter", "{inside}");
        put(&mut doc, 1, (7, 7), "n");
        !is_refused(&source, &doc)
    };
    assert!(types(&good));
    for (name, inside) in cases {
        assert!(!types(&inside), "{name}");
    }
    // Word's own spelling marks say nothing of the text, and stay.
    let marked = holds(&(ADA.to_string() + r#"<w:proofErr w:type="spellEnd"/>"#));
    let (source, mut doc) = open(fixture::package(&around(&marked)));
    put(&mut doc, 1, (7, 7), "n");
    let saved = patched(&source, &doc, 0).unwrap();
    assert_eq!(
        parts(&saved),
        with(source.bytes(), &marked, &marked.replace("Ada", "Anda"))
    );
    // Nor with a paragraph's end, a tab or another look.
    let (source, doc) = open(fixture::package(&around(&good)));
    let mut split = doc.clone();
    split.split_paragraph(StoryId::Main, Position::new(1, 7));
    assert!(is_refused(&source, &split));
    for text in ["\t", "\u{E001}"] {
        let mut doc = doc.clone();
        put(&mut doc, 1, (7, 7), text);
        assert!(is_refused(&source, &doc), "{text:?}");
    }
    let mut doc = doc;
    let look = doc.main.paras[0].chp_at(1);
    doc.insert_text(StoryId::Main, Position::new(1, 7), "n", look);
    assert!(is_refused(&source, &doc));
}

/// In a word of one letter over and over, only the letters themselves say where
/// another was typed.
#[test]
fn one_more_of_the_same_letter_goes_where_it_was_typed() {
    let same = |kind: &str| around(&control(kind, "<w:r><w:t>aa</w:t></w:r>"));
    let (source, mut doc) = open(fixture::package(&same("<w:text/>")));
    put(&mut doc, 1, (7, 7), "a");
    let saved = patched(&source, &doc, 0).unwrap();
    assert_eq!(parts(&saved), with(source.bytes(), ">aa<", ">aaa<"));
    let (source, mut doc) = open(fixture::package(&same(&lock("sdtContentLocked"))));
    put(&mut doc, 1, (7, 7), "a");
    assert!(is_refused(&source, &doc));
    // Right beside it, it is not in it.
    let (source, mut doc) = open(fixture::package(&same(&lock("sdtContentLocked"))));
    put(&mut doc, 1, (8, 8), "a");
    let saved = patched(&source, &doc, 0).unwrap();
    assert_eq!(parts(&saved), with(source.bytes(), ">After<", ">aAfter<"));
}

#[test]
fn a_signed_form_is_not_changed() {
    let mut signed = zip::Writer::new(0);
    let bytes = fixture::package(&around(&control("<w:text/>", ADA)));
    for (name, data) in parts(&bytes) {
        signed.add(&name, data.as_bytes());
    }
    signed.add("_xmlsignatures/sig1.xml", b"<a/>");
    let (source, mut doc) = open(signed.finish());
    put(&mut doc, 1, (7, 7), "n");
    assert!(is_refused(&source, &doc));
}

/// Fixed programs through the harness that `fuzz/` runs.
#[test]
fn replay_controls() {
    // Its control goes, comes back as plain text, and that is opened again.
    let gone = [
        0x08, 0xcc, 0xda, 0xeb, 0xf9, 0x90, 0xd1, 0x98, 0x36, 0xb0, 0xd7, 0xec, 0x0b, 0x3e, 0x97,
        0x81, 0x8e, 0x96, 0xc4, 0xdb,
    ];
    support::program(&gone);
    // The same, and then other words are typed over it.
    support::program(&[71, 77, 166, 6, 12, 128, 65, 71]);
    let mut all = support::Did::default();
    let mut state = 0x9e37_79b1_u32;
    for k in 0..240u8 {
        let mut byte = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 11) as u8
        };
        let steps = (0..14).map(|_| byte());
        let program: Vec<u8> = [k % 27].into_iter().chain(steps).collect();
        println!("{program:?}");
        let did = support::program(&program);
        all.inside += did.inside;
        all.other += did.other;
        all.protected += did.protected;
        all.reopened += did.reopened;
    }
    println!("{all:?}");
    let least = [all.inside, all.other, all.protected, all.reopened];
    assert!(least.iter().all(|&n| n > 40), "{all:?}");
}

/// Ways to type over all of the text of the control of `around`.
const TYPED_OVER: [Edit; 7] = [
    ("other words", |doc| put(doc, 1, (6, 9), "Bob")),
    ("the same words", |doc| put(doc, 1, (6, 9), "Ada")),
    ("words that begin and end the same", |doc| {
        put(doc, 1, (6, 9), "Alda");
    }),
    ("with words beside it", |doc| put(doc, 1, (4, 11), "Bob")),
    ("with its paragraph", |doc| put(doc, 1, (0, 14), "Bob")),
    ("over paragraphs", |doc| {
        delete(doc, (0, 1), (2, 1));
        put(doc, 0, (1, 1), "Bob");
    }),
    ("and more in a paragraph after it", |doc| {
        put(doc, 1, (6, 9), "Bob");
        doc.split_paragraph(StoryId::Main, Position::new(1, 9));
        put(doc, 2, (0, 0), "And");
    }),
];

/// Who fills in a form selects what a field has and types. The field would go
/// from the file with its old text, so the save is refused.
#[test]
fn a_field_that_is_typed_over_stays() {
    let w14 = r#"xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml""#;
    let kinds = [
        control("<w:text/>", ADA),
        control(&lock("unlocked"), ADA),
        control("", ADA),
        control("<w:richText/>", ADA),
        control("<w:date/>", ADA),
        control("<w:dropDownList/>", ADA),
        control("<w:showingPlcHdr/><w:text/>", ADA),
        control(r#"<w:dataBinding w:xpath="/a"/><w:text/>"#, ADA),
        control(&format!("<w14:checkbox {w14}/>"), ADA),
        control(r#"<x:citation xmlns:x="urn:x"/>"#, ADA),
        control("<w:richText/>", &control("<w:text/>", ADA)),
        control("<w:richText/>", &control("<w:citation/>", ADA)),
        format!(
            r#"<w:hyperlink w:anchor="b">{}</w:hyperlink>"#,
            control("<w:text/>", ADA)
        ),
        format!(
            r#"<w:smartTag w:element="x">{}</w:smartTag>"#,
            control("<w:text/>", ADA)
        ),
    ];
    for inside in kinds {
        for body in in_both_forms(&around(&inside)) {
            let (source, doc) = open(fixture::package(&body));
            assert_eq!(doc.main.paras[1].text, "BeforeAdaAfter", "{inside}");
            for (how, edit) in TYPED_OVER {
                let mut doc = doc.clone();
                edit(&mut doc);
                assert!(is_refused(&source, &doc), "{how}: {body}");
            }
            // It can still be taken out on purpose.
            let mut gone = doc.clone();
            put(&mut gone, 1, (6, 9), "");
            let saved = patched(&source, &gone, 0).unwrap();
            assert!(!parts(&saved)[MAIN].contains("Ada"), "{inside}");
        }
    }
}

/// The reason says that it is a field, also when the text could be put in a
/// paragraph before it instead.
#[test]
fn a_field_at_the_start_of_a_paragraph_is_not_typed_over_either() {
    let body = p(&t("One")) + &p(&(control("<w:text/>", ADA) + &t("After"))) + &p(&t("Two"));
    let (source, mut doc) = open(fixture::package(&body));
    put(&mut doc, 1, (0, 3), "Bob");
    assert_eq!(patched(&source, &doc, 0).err(), Some(Uncovered::Field(1)));
    doc.split_paragraph(StoryId::Main, Position::new(1, 3));
    assert_eq!(patched(&source, &doc, 0).err(), Some(Uncovered::Field(1)));
}

/// What is typed elsewhere has nothing to do with a field that is taken out, and
/// after Undo the field is as it was.
#[test]
fn only_text_in_the_place_of_a_field_is_refused() {
    let (source, doc) = open(fixture::package(&around(&control("<w:text/>", ADA))));
    let mut apart = doc.clone();
    put(&mut apart, 1, (6, 9), "");
    put(&mut apart, 1, (2, 2), "!");
    put(&mut apart, 2, (1, 1), "!");
    let saved = patched(&source, &apart, 0).unwrap();
    let main = &parts(&saved)[MAIN];
    assert!(
        !main.contains("<w:sdt>") && main.contains(">Be!fore<"),
        "{main}"
    );
    let mut split = doc.clone();
    put(&mut split, 1, (6, 9), "");
    split.split_paragraph(StoryId::Main, Position::new(1, 6));
    assert!(patched(&source, &split, 0).is_ok());
    let mut back = doc.clone();
    put(&mut back, 1, (6, 9), "Bob");
    assert!(is_refused(&source, &back));
    back.undo().unwrap();
    assert_eq!(&*patched(&source, &back, 0).unwrap(), source.bytes());
    // Its look can change with that of the words beside it.
    let mut bold = doc;
    let (a, b) = (Position::new(1, 0), Position::new(1, 14));
    bold.format_chars(StoryId::Main, a, b, |look| look.bold = true);
    assert!(patched(&source, &bold, 0).is_ok());
}
