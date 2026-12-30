//! Text beside a comment is edited in the .docx it is in. The comment, the words
//! it is on and its reference stay to the byte, and what could be meant for those
//! words is refused.

#[path = "support/comments.rs"]
mod support;

use quill_core::para::chars;
use quill_core::{Document, Position, StoryId};
use quill_formats::docx::patch::patched;
use quill_formats::docx::source::DocxSource;
use quill_formats::zip;
use support::{MAIN, Parts, comment, open, package, parts, type_at};

const BEFORE: &str =
    r#"<w:r><w:t xml:space="preserve">Same caf&#233; &amp; Same words </w:t></w:r>"#;
const NOTED: &str = r#"<w:commentRangeStart w:id="7"/><w:r><w:rPr><w:i/></w:rPr><w:t>Same</w:t></w:r><w:r><w:tab/><w:t>noted</w:t></w:r><w:commentRangeEnd w:id="7"/><w:r><w:rPr><w:rStyle w:val="CommentReference"/></w:rPr><w:commentReference w:id="7"/></w:r>"#;
const AFTER: &str =
    r#"<w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve"> Same after</w:t></w:r>"#;
/// Where the words after the comment begin in the text.
const END: usize = "Same caf\u{e9} & Same words Same\tnoted".len() + chars::ANNOTATION.len_utf8();

fn file() -> Vec<u8> {
    let body = format!("<w:p>{BEFORE}{NOTED}{AFTER}</w:p><w:p><w:r><w:t>Other</w:t></w:r></w:p>");
    package(&body, &comment("7"))
}

fn save(source: &DocxSource, doc: &mut Document) -> DocxSource {
    let bytes = patched(source, doc, 0).unwrap().into_owned();
    let back = open(bytes.clone()).1;
    assert_eq!(back.main, doc.main);
    assert_eq!(back.notes, doc.notes);
    let source = source.edited(bytes, doc);
    doc.mark_saved();
    source
}

/// The parts of `file` with this in place of that in the main one.
fn with(file: &[u8], changes: &[(&str, &str)]) -> Parts {
    let mut parts = parts(file);
    let main = parts.get_mut(MAIN).unwrap();
    for (was, is) in changes {
        assert_eq!(main.matches(was).count(), 1, "{was}");
        *main = main.replace(was, is);
    }
    parts
}

#[test]
fn text_is_typed_before_and_after_a_comment() {
    let is = |edits: &[(usize, &str)], changes: &[(&str, &str)]| {
        let (source, doc) = open(file());
        assert_eq!(doc.main.paras[0].text.find(" Same after"), Some(END));
        // At once, and with a save after each.
        let mut at_once = doc.clone();
        let mut each = doc.clone();
        let mut last = source.edited(file(), &doc);
        for (at, text) in edits {
            type_at(&mut at_once, (0, *at), text);
            type_at(&mut each, (0, *at), text);
            last = save(&last, &mut each);
        }
        let saved = save(&source, &mut at_once);
        let want = with(source.bytes(), changes);
        assert!(want[MAIN].contains(NOTED));
        assert_eq!(parts(saved.bytes()), want);
        assert_eq!(parts(last.bytes()), want);
        // Undo past each save gives the file there was.
        while each.undo().is_some() {
            last = save(&last, &mut each);
        }
        assert_eq!(last.bytes(), source.bytes());
    };
    is(&[(2, "x")], &[(">Same caf", ">Saxme caf")]);
    is(&[(END + 3, "x")], &[("> Same after", "> Saxme after")]);
    is(
        &[(2, "\u{e9}&<"), (END + 3 + 4, "\u{1F600}")],
        &[
            (">Same caf", ">Sa\u{e9}&amp;&lt;me caf"),
            ("> Same after", "> Sa\u{1F600}me after"),
        ],
    );
}

/// What is typed right beside the words of a comment, or changes them or the
/// comment, is refused.
#[test]
fn a_comment_and_its_words_are_left_alone() {
    type Edit = fn(&mut Document);
    let start = "Same caf\u{e9} & Same words ".len();
    assert_eq!(start, END - 13);
    let edits: [(&str, Edit); 12] = [
        ("before the words", |doc| type_at(doc, (0, END - 13), "x")),
        ("in the words", |doc| type_at(doc, (0, END - 10), "x")),
        ("before the reference", |doc| {
            type_at(doc, (0, END - 3), "x")
        }),
        ("after the reference", |doc| type_at(doc, (0, END), "x")),
        ("a letter typed again", |doc| {
            let look = doc.main.paras[0].chp_of_char(END - 12);
            let (a, b) = (Position::new(0, END - 12), Position::new(0, END - 11));
            doc.delete(StoryId::Main, a, b);
            doc.insert_text(StoryId::Main, a, "a", look);
            // By itself that leaves nothing to save.
            type_at(doc, (0, 2), "x");
        }),
        ("words gone", |doc| {
            doc.delete(
                StoryId::Main,
                Position::new(0, END - 13),
                Position::new(0, END - 9),
            );
        }),
        ("the reference gone", |doc| {
            doc.delete(
                StoryId::Main,
                Position::new(0, END - 3),
                Position::new(0, END),
            );
        }),
        ("all of it gone", |doc| {
            doc.delete(
                StoryId::Main,
                Position::new(0, END - 13),
                Position::new(0, END),
            );
        }),
        ("the paragraph gone", |doc| {
            doc.delete(StoryId::Main, Position::new(0, 0), Position::new(1, 0));
        }),
        ("words with it replaced", |doc| {
            let look = doc.main.paras[0].chp_at(2);
            let (a, b) = (Position::new(0, 2), Position::new(0, END + 2));
            doc.delete(StoryId::Main, a, b);
            doc.insert_text(StoryId::Main, a, "x", look);
        }),
        ("a split in the words", |doc| {
            doc.split_paragraph(StoryId::Main, Position::new(0, END - 10));
        }),
        ("tracked", |doc| {
            doc.author = "Me".into();
            doc.props.track_changes = true;
            type_at(doc, (0, 2), "x");
        }),
    ];
    for (name, edit) in edits {
        let (source, mut doc) = open(file());
        edit(&mut doc);
        assert!(patched(&source, &doc, 0).is_err(), "{name}");
        assert_eq!(source.bytes(), file(), "{name}");
    }
}

/// A comment that is not one start, one end and one reference on plain words of
/// one paragraph keeps text beside it from being changed there. It can still be
/// changed in another paragraph.
#[test]
fn text_is_not_typed_beside_a_comment_that_is_not_clear() {
    let paragraph = format!("<w:p>{BEFORE}{NOTED}{AFTER}</w:p>");
    let other = "<w:p><w:r><w:t>Other</w:t></w:r></w:p>";
    let one = comment("7");
    let start = r#"<w:commentRangeStart w:id="7"/>"#;
    let end = r#"<w:commentRangeEnd w:id="7"/>"#;
    let reference = r#"<w:r><w:commentReference w:id="7"/></w:r>"#;
    let swap = |was: &str, is: &str| {
        assert!(paragraph.contains(was), "{was}");
        paragraph.replacen(was, is, 1)
    };
    let eight = |xml: &str| xml.replace(r#""7""#, r#""8""#);
    let two = one.clone() + &comment("8");
    let cases = [
        ("good", paragraph.clone(), one.clone()),
        ("another end", swap(end, &eight(end)), two.clone()),
        ("no end", swap(end, ""), one.clone()),
        ("no start", swap(start, ""), one.clone()),
        ("no body", paragraph.clone(), comment("8")),
        ("two bodies", paragraph.clone(), one.clone() + &one),
        (
            "no number",
            paragraph.replace(r#""7""#, r#""a""#),
            comment("a"),
        ),
        (
            "another spelling",
            swap(end, r#"<w:commentRangeEnd w:id="07"/>"#),
            one.clone(),
        ),
        (
            "a zero before the number",
            paragraph.replace(r#""7""#, r#""07""#),
            comment("07"),
        ),
        ("named again", paragraph.clone() + &paragraph, one.clone()),
        (
            "another reference",
            format!("{paragraph}<w:p>{reference}</w:p>"),
            one.clone(),
        ),
        (
            "overlapping",
            swap(start, &(start.to_string() + &eight(start)))
                .replace(end, &(end.to_string() + &eight(end)))
                .replace("</w:p>", &(eight(reference) + "</w:p>")),
            two.clone(),
        ),
        (
            "over two paragraphs",
            swap("<w:r><w:tab/>", "</w:p><w:p><w:r><w:tab/>"),
            one.clone(),
        ),
        (
            "no words",
            swap(NOTED, &format!("{start}{end}{reference}")),
            one.clone(),
        ),
        (
            "a bookmark in it",
            swap(
                "<w:r><w:tab/>",
                r#"<w:bookmarkStart w:id="1" w:name="b"/><w:bookmarkEnd w:id="1"/><w:r><w:tab/>"#,
            ),
            one.clone(),
        ),
        (
            "a tracked change in it",
            swap(
                "<w:r><w:tab/><w:t>noted</w:t></w:r>",
                r#"<w:ins w:id="3" w:author="J" w:date="2026-02-01T10:00:00Z"><w:r><w:tab/><w:t>noted</w:t></w:r></w:ins>"#,
            ),
            one.clone(),
        ),
        (
            "unknown markup in it",
            swap("<w:tab/>", "<w:tab/><w:strange/>"),
            one.clone(),
        ),
        (
            "unknown markup beside it",
            swap(end, &format!("{end}<w:strange/>")),
            one.clone(),
        ),
        (
            "text by the reference",
            swap(
                r#"<w:commentReference w:id="7"/>"#,
                r#"<w:commentReference w:id="7"/><w:t>x</w:t>"#,
            ),
            one.clone(),
        ),
        (
            "a run between",
            swap(end, &format!("{end}<w:r><w:t>x</w:t></w:r>")),
            one.clone(),
        ),
    ];
    for (name, body, comments) in cases {
        let bytes = package(&format!("{body}{other}"), &comments);
        let (source, doc) = open(bytes);
        let mut beside = doc.clone();
        type_at(&mut beside, (0, 2), "x");
        let is_ok = patched(&source, &beside, 0).is_ok();
        let is_good = ["good", "no words"].contains(&name);
        assert_eq!(is_ok, is_good, "{name}");
        let mut apart = doc.clone();
        let last = apart
            .main
            .paras
            .iter()
            .position(|p| p.text == "Other")
            .unwrap();
        type_at(&mut apart, (last, 2), "x");
        if ["another end", "no end", "another spelling"].contains(&name) {
            // All that follows could be in it.
            assert!(patched(&source, &apart, 0).is_err(), "{name}");
            continue;
        }
        let saved = patched(&source, &apart, 0).unwrap();
        assert_eq!(
            parts(&saved),
            with(source.bytes(), &[(">Other<", ">Otxher<")]),
            "{name}"
        );
    }
}

/// Both comments are there once, each with the reference of the other.
#[test]
fn text_is_not_typed_beside_comments_with_each_others_reference() {
    let named = |edges: &str, reference: &str| {
        let own = format!(r#"<w:commentReference w:id="{edges}"/>"#);
        let xml = NOTED.replace(r#""7""#, &format!(r#""{edges}""#));
        assert!(xml.contains(&own));
        let xml = xml.replace(
            &own,
            &format!(r#"<w:commentReference w:id="{reference}"/>"#),
        );
        format!("<w:p>{BEFORE}{xml}{AFTER}</w:p>")
    };
    for (one, two) in [("7", "8"), ("8", "7")] {
        let body = named("7", one) + &named("8", two);
        let (source, mut doc) = open(package(&body, &(comment("7") + &comment("8"))));
        type_at(&mut doc, (0, 2), "x");
        assert_eq!(patched(&source, &doc, 0).is_ok(), one == "7");
    }
}

#[test]
fn a_signed_file_is_not_changed_beside_a_comment() {
    let mut signed = zip::Writer::new(0);
    for (name, data) in parts(&file()) {
        signed.add(&name, data.as_bytes());
    }
    signed.add("_xmlsignatures/sig1.xml", b"<a/>");
    let (source, mut doc) = open(signed.finish());
    type_at(&mut doc, (0, 2), "x");
    assert!(patched(&source, &doc, 0).is_err());
}

/// The other edits of the text beside a comment, which are no different from
/// those in any paragraph.
#[test]
fn other_edits_beside_a_comment_keep_it() {
    type Edit = fn(&mut Document);
    let edits: [(&str, Edit); 5] = [
        ("deleting", |doc| {
            doc.delete(StoryId::Main, Position::new(0, 1), Position::new(0, 3));
        }),
        ("deleting up to it", |doc| {
            doc.delete(
                StoryId::Main,
                Position::new(0, 0),
                Position::new(0, END - 13),
            );
        }),
        ("bold before it", |doc| {
            let (a, b) = (Position::new(0, 0), Position::new(0, 4));
            doc.format_chars(StoryId::Main, a, b, |look| look.bold = true);
        }),
        ("a split before it", |doc| {
            doc.split_paragraph(StoryId::Main, Position::new(0, 5));
        }),
        ("a split after it", |doc| {
            doc.split_paragraph(StoryId::Main, Position::new(0, END + 5));
        }),
    ];
    for (name, edit) in edits {
        let (source, mut doc) = open(file());
        edit(&mut doc);
        let saved = patched(&source, &doc, 0);
        let saved = parts(&saved.unwrap_or_else(|why| panic!("{name}: {why:?}")));
        assert_eq!(saved[MAIN].matches(NOTED).count(), 1, "{name}");
        let mut was = parts(source.bytes());
        was.insert(MAIN.into(), saved[MAIN].clone());
        assert_eq!(saved, was, "{name}");
    }
}

/// Fixed programs through the harness that `fuzz/` runs.
#[test]
fn replay_comments() {
    let (mut state, mut saved, mut refused) = (0x51a7_33c1_u32, 0, 0);
    for _ in 0..150 {
        let mut byte = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 11) as u8
        };
        let program: Vec<u8> = (0..18).map(|_| byte()).collect();
        println!("{program:?}");
        let saves = support::program(&program);
        saved += saves.all;
        refused += saves.refused;
    }
    assert!(saved > 100 && refused > 20, "{saved} {refused}");
}

const STRICT: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";
const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

/// Only what is a comment to Word is the text of one: the element, its number and
/// the root it is in are all of Word's format.
#[test]
fn the_text_of_a_comment_is_known_by_its_namespace() {
    let body = format!("<w:p>{BEFORE}{NOTED}{AFTER}</w:p><w:p><w:r><w:t>Other</w:t></w:r></w:p>");
    let one = comment("7");
    let part = format!(r#"<w:comments xmlns:w="{WORD}">{one}</w:comments>"#);
    let swap = |from: &str, to: &str| {
        assert!(part.contains(from), "{from}");
        part.replace(from, to)
    };
    let foreign = |xml: &str| xml.replacen(" ", r#" xmlns:x="urn:unrelated" "#, 1);
    let cases = [
        ("good", part.clone(), true),
        (
            "another prefix",
            swap("w:", "q:").replace("xmlns:w", "xmlns:q"),
            true,
        ),
        ("the strict format", swap(WORD, STRICT), true),
        (
            "a number of another program too",
            foreign(&swap("w:id=", r#"x:id="8" w:id="#)),
            true,
        ),
        (
            "a foreign element",
            foreign(&swap("w:comment ", "x:comment ").replace("/w:comment>", "/x:comment>")),
            false,
        ),
        ("a foreign number", foreign(&swap("w:id=", "x:id=")), false),
        ("a number without a prefix", swap("w:id=", "id="), false),
        ("another root", swap("w:comments", "w:footnotes"), false),
        (
            "a foreign root",
            foreign(&swap("w:comments", "x:comments")),
            false,
        ),
        (
            "the prefix is of something else there",
            swap("<w:comment ", r#"<w:comment xmlns:w="urn:unrelated" "#),
            false,
        ),
        (
            "both formats",
            swap("<w:comment ", &format!(r#"<w:comment xmlns:w="{STRICT}" "#)),
            false,
        ),
        (
            "another number after it",
            swap(
                r#"w:id="7""#,
                &format!(r#"w:id="7" xmlns:q="{WORD}" q:id="8""#),
            ),
            false,
        ),
        (
            "two numbers",
            swap(
                "<w:comment ",
                &format!(r#"<w:comment xmlns:q="{WORD}" q:id="8" "#),
            ),
            false,
        ),
        (
            "not right in the root",
            swap(&one, &format!("<w:p>{one}</w:p>")),
            false,
        ),
        (
            "one in it too",
            swap("<w:r><w:t>Is", &format!("{}<w:r><w:t>Is", comment("8"))),
            false,
        ),
        ("it does not end", swap("</w:comments>", ""), false),
    ];
    for (name, comments, is_good) in cases {
        let mut all = parts(&package(&body, &one));
        all.insert("word/comments.xml".into(), comments);
        let mut out = zip::Writer::new(0);
        for (name, data) in &all {
            out.add(name, data.as_bytes());
        }
        let bytes = out.finish();
        // One that is damaged may not open at all.
        if quill_formats::docx::read(&bytes).is_err() {
            assert!(!is_good, "{name}");
            continue;
        }
        let (source, doc) = open(bytes);
        let mut beside = doc.clone();
        type_at(&mut beside, (0, 2), "!");
        assert_eq!(patched(&source, &beside, 0).is_ok(), is_good, "{name}");
        let mut apart = doc.clone();
        type_at(&mut apart, (1, 2), "x");
        let saved = patched(&source, &apart, 0).unwrap();
        assert_eq!(
            parts(&saved),
            with(source.bytes(), &[(">Other<", ">Otxher<")])
        );
    }
}

/// A comment does not go with its words, whether alone, with text beside it or
/// with its paragraph, though no part but the text says so.
#[test]
fn a_comment_is_not_taken_out_of_the_text() {
    let other = "<w:p><w:r><w:t>Other</w:t></w:r></w:p>";
    let body = format!("{other}<w:p>{BEFORE}{NOTED}{AFTER}</w:p>{other}");
    let (source, doc) = open(package(&body, &comment("7")));
    let text = &doc.main.paras[1].text;
    let mark = text.find(chars::ANNOTATION).unwrap();
    let (end, len) = (mark + chars::ANNOTATION.len_utf8(), text.len());
    for (from, to) in [
        ((1, mark), (1, end)),
        ((1, mark - 1), (1, end)),
        ((1, 0), (1, end)),
        ((1, 1), (1, len - 1)),
        ((1, 0), (1, len)),
        ((1, 0), (2, 0)),
        ((0, 1), (2, 1)),
    ] {
        let mut doc = doc.clone();
        let at = |(para, offset)| Position::new(para, offset);
        doc.delete(StoryId::Main, at(from), at(to));
        assert!(patched(&source, &doc, 0).is_err(), "{from:?} to {to:?}");
        // The same if the document still has the text of the comment.
        assert!(
            !doc.main
                .paras
                .iter()
                .any(|p| p.text.contains(chars::ANNOTATION))
        );
    }
}
