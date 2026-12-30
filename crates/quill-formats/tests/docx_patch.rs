//! An edit written into the .docx it was made in changes that text and
//! nothing else, and an edit that is more than text is refused.

#[path = "support/docx_audit.rs"]
mod fixtures;

use quill_core::props::{Align, CharProps, LineSpacing, ParaProps, Rgb, TabAlign, TabStop};
use quill_core::{Document, Position, StoryId};
use quill_formats::docx::patch::{Uncovered, patched};
use quill_formats::docx::source::{DocxSource, Unmapped};
use quill_formats::{docx, zip};
use std::borrow::Cow;

const MAIN: &str = "word/document.xml";

fn open(body: &str) -> (DocxSource, Document) {
    reopen(fixtures::package(body))
}

fn reopen(bytes: Vec<u8>) -> (DocxSource, Document) {
    let mut doc = docx::read(&bytes).unwrap();
    doc.keep_in_bounds();
    let source = DocxSource::new(bytes);
    source.identify(&mut doc);
    (source, doc)
}

fn main_part(bytes: &[u8]) -> String {
    let zip = zip::Archive::open(bytes).unwrap();
    String::from_utf8(zip.read(MAIN).unwrap().unwrap()).unwrap()
}

fn type_at(doc: &mut Document, para: usize, offset: usize, text: &str) {
    let chp = doc.main.paras[para].chp_at(offset);
    doc.insert_text(StoryId::Main, Position::new(para, offset), text, chp);
}

fn delete(doc: &mut Document, para: usize, from: usize, to: usize) {
    let at = |offset| Position::new(para, offset);
    doc.delete(StoryId::Main, at(from), at(to));
}

/// Saves `doc` into `source` and requires that `from` became `to` in the
/// main part, with every other byte of every part as it was.
fn check(source: &DocxSource, doc: &Document, from: &str, to: &str) -> Vec<u8> {
    let saved = patched(source, doc, 0).unwrap().into_owned();
    let before = main_part(source.bytes());
    assert_eq!(before.matches(from).count(), 1, "{from}");
    assert_eq!(main_part(&saved), before.replace(from, to));
    let (old, new) = (
        zip::Archive::open(source.bytes()).unwrap(),
        zip::Archive::open(&saved).unwrap(),
    );
    assert!(old.names().eq(new.names()));
    for name in old.names().filter(|name| *name != MAIN) {
        assert_eq!(old.read(name).unwrap(), new.read(name).unwrap(), "{name}");
    }
    saved
}

fn refusal(source: &DocxSource, doc: &Document) -> Uncovered {
    match patched(source, doc, 0) {
        Err(why) => why,
        Ok(saved) => panic!("the edit is more than text: {}", main_part(&saved)),
    }
}

/// Gives text a setting that Quill only keeps for Word, as pasted text can.
fn kern(chp: &mut quill_core::CharProps) {
    let kern = r#"<w:kern w:val="28"/>"#;
    chp.word = quill_core::word_settings::intern([("kern".into(), kern.into())].into());
}

fn paragraph(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

#[test]
fn p04_the_edited_one_of_two_equal_paragraphs_changes() {
    let two = fixtures::PLAIN.repeat(2);
    let (source, mut doc) = open(&two);
    type_at(&mut doc, 1, 5, "!");
    let edited = format!("{}{}", fixtures::PLAIN, paragraph("First!"));
    check(&source, &doc, &two, &edited);
}

#[test]
fn p04_another_prefix_and_escaped_text_keep_their_spelling() {
    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let body = |text: &str| {
        format!(r#"<x:p xmlns:x="{w}"><x:r><x:t>A&amp;B &#x43;&#68; e</x:t></x:r></x:p>"#)
            .replace(" e<", &format!(" {text}<"))
    };
    let (source, mut doc) = open(&body("e"));
    assert_eq!(doc.main.paras[0].text, "A&B CD e");
    type_at(&mut doc, 0, 8, "nd");
    check(&source, &doc, &body("e"), &body("end"));
}

#[test]
fn p05_typed_characters_are_escaped_and_read_back() {
    let (source, mut doc) = open(fixtures::PLAIN);
    let typed = " <b> & \u{1F600} e\u{301} ]]>";
    type_at(&mut doc, 0, 5, typed);
    let saved = check(
        &source,
        &doc,
        "First",
        "First &lt;b&gt; &amp; \u{1F600} e\u{301} ]]&gt;",
    );
    let back = docx::read(&saved).unwrap();
    assert_eq!(back.main.paras[0].text, format!("First{typed}"));
}

#[test]
fn p05_spaces_at_the_ends_are_marked_as_text() {
    let (source, mut doc) = open(fixtures::PLAIN);
    type_at(&mut doc, 0, 5, " ");
    let kept = r#"<w:t xml:space="preserve">First </w:t>"#;
    let saved = check(&source, &doc, "<w:t>First</w:t>", kept);
    // The next edit finds the attribute there.
    let (source, mut doc) = reopen(saved);
    type_at(&mut doc, 0, 0, " ");
    let both = r#"<w:t xml:space="preserve"> First </w:t>"#;
    check(&source, &doc, kept, both);

    let default = r#"<w:t xml:space="default">First</w:t>"#;
    let (source, mut doc) = open(&format!("<w:p><w:r>{default}</w:r></w:p>"));
    type_at(&mut doc, 0, 5, " ");
    check(&source, &doc, default, kept);
}

/// A field typed into a run is runs of its own, as Word writes one, and the
/// text after it is in another like the one before.
#[test]
fn a_page_number_in_the_middle_of_a_run_divides_it() {
    let run = |inside: &str| format!("<w:r><w:rPr><w:b/></w:rPr>{inside}</w:r>");
    let was = run("<w:t>Page here</w:t>");
    let (source, mut doc) = open(&format!("<w:p>{was}</w:p>"));
    let number = quill_core::para::chars::FIELD_PAGE.to_string();
    type_at(&mut doc, 0, 5, &number);
    let edge = |kind: &str| run(&format!(r#"<w:fldChar w:fldCharType="{kind}"/>"#));
    let is = [
        run(r#"<w:t xml:space="preserve">Page </w:t>"#),
        edge("begin"),
        run(r#"<w:instrText xml:space="preserve"> PAGE </w:instrText>"#),
        edge("separate"),
        run("<w:t>1</w:t>"),
        edge("end"),
        run(r#"<w:t xml:space="preserve">here</w:t>"#),
    ]
    .concat();
    check(&source, &doc, &was, &is);
}

#[test]
fn deleting_and_replacing_text_change_only_those_characters() {
    let (source, mut doc) = open(&paragraph("One &lt; two &#62; three"));
    delete(&mut doc, 0, 4, 6);
    check(&source, &doc, "One &lt; two", "One two");
    type_at(&mut doc, 0, 4, "or ");
    check(&source, &doc, "One &lt; two", "One or two");
}

/// "One **two** three four", divided as Word divides it.
const DIVIDED: &str = concat!(
    r#"<w:p><w:r w:rsidR="00A1"><w:t xml:space="preserve">One </w:t></w:r>"#,
    r#"<w:r><w:rPr><w:b/><w:em w:val="dot"/></w:rPr><w:t>two</w:t></w:r>"#,
    r#"<w:r><w:t xml:space="preserve"> </w:t></w:r><w:proofErr w:type="spellStart"/>"#,
    r#"<w:r w:rsidR="00B2"><w:t>three</w:t></w:r>"#,
    r#"<w:proofErr w:type="spellEnd"/>"#,
    r#"<w:r><w:lastRenderedPageBreak/><w:t xml:space="preserve"> four</w:t></w:r></w:p>"#
);

#[test]
fn an_edit_of_a_divided_paragraph_goes_into_its_piece() {
    let (source, opened) = open(DIVIDED);
    assert_eq!(opened.main.paras[0].text, "One two three four");
    type Edit = fn(&mut Document);
    let cases: [(&str, &str, Edit); 7] = [
        (">One <", ">One and <", |doc| type_at(doc, 0, 4, "and ")),
        (">two<", ">twos<", |doc| type_at(doc, 0, 7, "s")),
        (">three<", ">threes<", |doc| type_at(doc, 0, 13, "s")),
        (">three<", ">six<", |doc| {
            delete(doc, 0, 8, 13);
            type_at(doc, 0, 8, "six");
        }),
        ("> four<", "> five &amp; six<", |doc| {
            delete(doc, 0, 14, 18);
            type_at(doc, 0, 14, "five & six");
        }),
        // A piece can be left with nothing, and one with an edge space.
        (
            r#""dot"/></w:rPr><w:t>two<"#,
            r#""dot"/></w:rPr><w:t><"#,
            |doc| delete(doc, 0, 4, 7),
        ),
        ("<w:t>two<", r#"<w:t xml:space="preserve">two <"#, |doc| {
            type_at(doc, 0, 7, " ")
        }),
    ];
    for (from, to, edit) in cases {
        let mut doc = opened.clone();
        edit(&mut doc);
        let saved = check(&source, &doc, from, to);
        // Undo past the save gives the bytes back.
        check(&source.edited(saved, &doc), &opened, to, from);
    }
}

/// A save that empties pieces of several looks is undone in the next.
#[test]
fn undoing_a_saved_deletion_fills_each_piece_again() {
    let font = r#"<w:rPr><w:rFonts w:ascii="Courier" w:hAnsi="Courier"/></w:rPr>"#;
    let body = DIVIDED.replace(r#"<w:r w:rsidR="00B2">"#, &format!("<w:r>{font}"));
    let (source, opened) = open(&body);
    let mut doc = opened.clone();
    delete(&mut doc, 0, 2, 16);
    let emptied = body
        .replace(">One <", ">On<")
        .replace(">two<", "><")
        .replace(r#"preserve"> <"#, r#"preserve"><"#)
        .replace(">three<", "><")
        .replace("> four<", ">ur<");
    let saved = check(&source, &doc, &body, &emptied);
    check(&source.edited(saved, &doc), &opened, &emptied, &body);
}

#[test]
fn edits_in_several_pieces_leave_the_rest_between_them() {
    let (source, mut doc) = open(DIVIDED);
    type_at(&mut doc, 0, 18, "!");
    type_at(&mut doc, 0, 7, "s");
    delete(&mut doc, 0, 0, 1);
    type_at(&mut doc, 0, 0, "O");
    type_at(&mut doc, 0, 3, "s");
    let edited = DIVIDED
        .replace(">One <", ">Ones <")
        .replace(">two<", ">twos<")
        .replace("> four<", "> four!<");
    check(&source, &doc, DIVIDED, &edited);
}

/// The runs of a divided paragraph that change are written, and one that
/// changes in part is divided again.
#[test]
fn bold_and_italic_reach_over_the_pieces_of_a_paragraph() {
    let (source, opened) = open(DIVIDED);
    let bold = "<w:rPr><w:b/><w:bCs/></w:rPr>";
    let two = r#"<w:r><w:rPr><w:b/><w:em w:val="dot"/></w:rPr><w:t>two</w:t></w:r>"#;
    let cases = [
        // Beside a bold piece, inside one, and over parts of several.
        (
            (3, 4, true, false),
            r#"One </w:t></w:r>"#.to_string(),
            format!(
                r#"One</w:t></w:r><w:r w:rsidR="00A1">{bold}<w:t xml:space="preserve"> </w:t></w:r>"#
            ),
        ),
        (
            (4, 6, false, false),
            two.to_string(),
            concat!(
                r#"<w:r><w:rPr><w:em w:val="dot"/></w:rPr><w:t>tw</w:t></w:r>"#,
                r#"<w:r><w:rPr><w:b/><w:em w:val="dot"/></w:rPr><w:t>o</w:t></w:r>"#
            )
            .to_string(),
        ),
        (
            (10, 15, false, true),
            DIVIDED[DIVIDED.find(">three").unwrap()..].to_string(),
            concat!(
                r#">th</w:t></w:r><w:r w:rsidR="00B2"><w:rPr><w:i/><w:iCs/></w:rPr><w:t>ree</w:t></w:r>"#,
                r#"<w:proofErr w:type="spellEnd"/>"#,
                r#"<w:r><w:rPr><w:i/><w:iCs/></w:rPr><w:lastRenderedPageBreak/><w:t xml:space="preserve"> f</w:t></w:r>"#,
                r#"<w:r><w:t xml:space="preserve">our</w:t></w:r></w:p>"#
            )
            .to_string(),
        ),
    ];
    for ((from, to, bold, italic), was, is) in cases {
        let mut doc = opened.clone();
        doc.main.paras[0].format_range(from, to, &mut |chp| {
            chp.bold = bold;
            chp.italic = italic;
        });
        let edited = DIVIDED.replace(&was, &is);
        assert_ne!(edited, DIVIDED);
        let saved = check(&source, &doc, DIVIDED, &edited);
        check(&source.edited(saved, &doc), &opened, &edited, DIVIDED);
        type_at(&mut doc, 0, 18, "!");
        let typed = edited.replace("our<", "our!<");
        check(&source, &doc, DIVIDED, &typed);
    }
    // Any other look is refused, also along with these.
    let mut doc = opened.clone();
    doc.main.paras[0].format_range(4, 8, &mut |chp| {
        chp.bold = false;
        kern(chp);
    });
    assert_eq!(refusal(&source, &doc), Uncovered::Formatting(0));
}

#[test]
fn several_simple_paragraphs_can_change_at_once() {
    let body = ["One", "Two", "Three"].map(paragraph).concat();
    let (source, mut doc) = open(&body);
    type_at(&mut doc, 0, 3, "!");
    type_at(&mut doc, 2, 0, "At ");
    let edited = ["One!", "Two", "At Three"].map(paragraph).concat();
    check(&source, &doc, &body, &edited);
}

#[test]
fn p06_edits_that_cancel_out_give_back_the_same_archive() {
    let (source, mut doc) = open(fixtures::RICH);
    type_at(&mut doc, 0, 5, "!");
    let edited = check(&source, &doc, ">First<", ">First!<");
    delete(&mut doc, 0, 5, 6);
    let saved = patched(&source, &doc, 0).unwrap();
    assert!(matches!(saved, Cow::Borrowed(_)));
    assert_eq!(saved, source.bytes());
    // A second save starts from the first one's file.
    let (source, mut doc) = reopen(edited);
    type_at(&mut doc, 0, 6, "?");
    check(&source, &doc, ">First!<", ">First!?<");
}

#[test]
fn p07_edits_that_are_more_than_text_are_refused() {
    type Edit = fn(&mut Document);
    let cases: [(&str, Uncovered, Edit); 6] = [
        ("kerned", Uncovered::Formatting(0), |doc| {
            let len = doc.main.paras[0].len();
            doc.main.paras[0].format_range(0, len, &mut kern);
        }),
        (
            "bold and in small capitals",
            Uncovered::Formatting(0),
            |doc| {
                let len = doc.main.paras[0].len();
                let both = |chp: &mut quill_core::CharProps| {
                    chp.bold = true;
                    kern(chp);
                };
                doc.main.paras[0].format_range(0, len, &mut { both });
            },
        ),
        ("part kerned", Uncovered::Formatting(0), |doc| {
            doc.main.paras[0].format_range(0, 2, &mut kern);
        }),
        ("paragraph mark", Uncovered::Formatting(0), |doc| {
            kern(&mut doc.main.paras[0].mark_chp);
        }),
        ("style sheet", Uncovered::Other("styles"), |doc| {
            doc.styles.styles[0].chp.bold = true;
        }),
        ("tab stops", Uncovered::Other("document settings"), |doc| {
            doc.props.default_tab += 100;
        }),
    ];
    let (source, opened) = open(fixtures::PLAIN);
    for (label, why, edit) in cases {
        let mut doc = opened.clone();
        edit(&mut doc);
        assert_eq!(refusal(&source, &doc), why, "{label}");
        // Typing as well must not hide it.
        if !doc.main.paras[0].text.is_empty() {
            type_at(&mut doc, 0, 0, "x");
            assert_eq!(refusal(&source, &doc), why, "{label} and typing");
        }
    }
}

#[test]
fn p07_text_with_no_place_of_its_own_is_refused() {
    // The text of a form that is tied to data elsewhere, and of a field.
    let bound = r#"<w:dataBinding w:xpath="/a"/><w:text/>"#;
    let (source, opened) = open(&fixtures::RICH.replace("<w:text/>", bound));
    for para in 2..4 {
        let mut doc = opened.clone();
        type_at(&mut doc, 0, 5, "!");
        type_at(&mut doc, para, 1, "x");
        let why = Uncovered::Text(para, Unmapped::OtherMarkup);
        assert_eq!(refusal(&source, &doc), why);
    }
}

#[test]
fn p10_a_signed_file_is_refused() {
    let plain = fixtures::package(fixtures::PLAIN);
    let zip = zip::Archive::open(&plain).unwrap();
    let mut signed = zip::Writer::new(0);
    for name in zip.names() {
        signed.add(name, &zip.read(name).unwrap().unwrap());
    }
    signed.add("_xmlsignatures/sig1.xml", b"<a/>");
    let (source, mut doc) = reopen(signed.finish());
    // Unchanged, it is only a copy.
    assert_eq!(patched(&source, &doc, 0).unwrap(), source.bytes());
    type_at(&mut doc, 0, 0, "x");
    assert_eq!(refusal(&source, &doc), Uncovered::File(Unmapped::Signed));
}

const LINK_RELS: &str = "word/_rels/document.xml.rels";

/// `body` in a package where rIdLink is https://example.com/.
fn open_linked(body: &str) -> (DocxSource, Document) {
    const LINK: &str = r#"<Relationship Id="rIdLink" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.com/" TargetMode="External"/>"#;
    open_with(body, LINK_RELS, "</Relationships>", LINK)
}

/// `body` in a package that also has `style`.
fn open_styled(body: &str, style: &str) -> (DocxSource, Document) {
    open_with(body, "word/styles.xml", "</w:styles>", style)
}

/// `body` in a package with `more` put before `end` in `part`.
fn open_with(body: &str, part: &str, end: &str, more: &str) -> (DocxSource, Document) {
    let bytes = fixtures::package(body);
    let zip = zip::Archive::open(&bytes).unwrap();
    let mut out = zip::Writer::new(0);
    for name in zip.names() {
        let mut data = zip.read(name).unwrap().unwrap();
        if name == part {
            let text = String::from_utf8(data).unwrap();
            data = text.replace(end, &format!("{more}{end}")).into_bytes();
        }
        out.add(name, &data);
    }
    reopen(out.finish())
}

/// What an edit turns into what in the main part, and the edit.
type Edit = (&'static str, &'static str, fn(&mut Document));

/// Makes each edit, saves, undoes it and saves again.
fn check_edits(body: &str, edits: &[Edit]) {
    for (from, to, edit) in edits {
        assert_eq!(body.matches(from).count(), 1, "{from}");
        let (source, opened) = open_linked(body);
        let mut doc = opened.clone();
        edit(&mut doc);
        let edited = body.replace(from, to);
        let saved = check(&source, &doc, body, &edited);
        check(&source.edited(saved, &doc), &opened, &edited, body);
    }
}

/// "Name:<tab>one<tab>": typing around tabs, and tabs typed and deleted.
#[test]
fn tabs_can_be_typed_beside_added_and_deleted() {
    let body = concat!(
        r#"<w:p><w:r><w:t>Name:</w:t><w:tab/></w:r>"#,
        r#"<w:r w:rsidR="00B2"><w:t>one</w:t></w:r><w:r><w:tab /></w:r></w:p>"#
    );
    check_edits(
        body,
        &[
            (">one<", ">one two<", |doc| type_at(doc, 0, 9, " two")),
            (">one<", ">big one<", |doc| type_at(doc, 0, 6, "big ")),
            (
                "<w:tab />",
                r#"<w:tab /><w:t xml:space="preserve">a &amp; b</w:t>"#,
                |doc| type_at(doc, 0, 10, "a & b"),
            ),
            ("</w:t><w:tab/>", "</w:t>", |doc| delete(doc, 0, 5, 6)),
            ("<w:tab />", "", |doc| delete(doc, 0, 9, 10)),
            (
                ">one<",
                r#">o</w:t><w:tab/><w:t xml:space="preserve">ne<"#,
                |doc| type_at(doc, 0, 7, "\t"),
            ),
            (">Name:</w:t><w:tab/></w:r>", "></w:t></w:r>", |doc| {
                delete(doc, 0, 0, 6)
            }),
        ],
    );
}

/// Breaks and special hyphens are characters with elements of their own.
#[test]
fn breaks_and_hyphens_can_be_typed_beside_added_and_deleted() {
    let body = concat!(
        r#"<w:p><w:r><w:t>one</w:t><w:br/><w:t>two</w:t></w:r>"#,
        r#"<w:r><w:br w:type="page" /></w:r><w:r><w:t>co</w:t><w:noBreakHyphen/><w:t>op</w:t></w:r></w:p>"#
    );
    assert_eq!(
        open(body).1.main.paras[0].text,
        "one\u{b}two\u{c}co\u{2011}op"
    );
    check_edits(
        body,
        &[
            (">one<", ">ones<", |doc| type_at(doc, 0, 3, "s")),
            (">two<", ">a two<", |doc| type_at(doc, 0, 4, "a ")),
            ("<w:br/>", "", |doc| delete(doc, 0, 3, 4)),
            (r#"<w:br w:type="page" />"#, "", |doc| delete(doc, 0, 7, 8)),
            (
                ">two<",
                r#">t</w:t><w:br/><w:t xml:space="preserve">w</w:t><w:softHyphen/><w:t xml:space="preserve">o<"#,
                |doc| {
                    type_at(doc, 0, 6, "\u{ad}");
                    type_at(doc, 0, 5, "\u{b}");
                },
            ),
            (
                ">one<",
                r#">o</w:t><w:br w:type="page"/><w:t xml:space="preserve"></w:t><w:br w:type="column"/><w:t xml:space="preserve">ne<"#,
                |doc| type_at(doc, 0, 1, "\u{c}\u{e}"),
            ),
        ],
    );
}

/// "See [5] here", the five the result of a field in runs of its own.
const FIELD: &str = concat!(
    r#"<w:p><w:r><w:t xml:space="preserve">See </w:t></w:r>"#,
    r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r>"#,
    r#"<w:r><w:instrText xml:space="preserve"> REF Five \h </w:instrText></w:r>"#,
    r#"<w:r><w:fldChar w:fldCharType="separate"/></w:r>"#,
    r#"<w:r><w:t>5</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#,
    r#"<w:r><w:t xml:space="preserve"> here</w:t></w:r></w:p>"#
);

/// A field stays as it is or goes as a whole.
#[test]
fn text_around_a_field_can_be_edited() {
    let (source, opened) = open(FIELD);
    assert_eq!(opened.main.paras[0].text, "See 5 here");
    let field = &FIELD[FIELD
        .find(r#"<w:r><w:fldChar w:fldCharType="begin""#)
        .unwrap()
        ..FIELD
            .find(r#"<w:r><w:t xml:space="preserve"> here"#)
            .unwrap()];
    check_edits(
        FIELD,
        &[
            (">See <", ">See no. <", |doc| type_at(doc, 0, 4, "no. ")),
            ("> here<", ">, here<", |doc| type_at(doc, 0, 5, ",")),
            (field, "", |doc| delete(doc, 0, 4, 5)),
        ],
    );
    for at in [4, 5] {
        // With no other text, it is in a run of its own beside the field.
        let alone = format!("<w:p>{field}</w:p>");
        let (source, mut doc) = open(&alone);
        type_at(&mut doc, 0, at - 4, "x");
        let run = r#"<w:r><w:t xml:space="preserve">x</w:t></w:r>"#;
        let to = match at {
            4 => format!("<w:p>{run}{field}</w:p>"),
            _ => format!("<w:p>{field}{run}</w:p>"),
        };
        check(&source, &doc, &alone, &to);
    }
    let mut doc = opened.clone();
    set_bold(&mut doc, 0, 0..10, true);
    let saved = patched(&source, &doc, 0).unwrap().into_owned();
    let bold = "<w:rPr><w:b/><w:bCs/></w:rPr>";
    let all = FIELD.replace("<w:r>", &format!("<w:r>{bold}"));
    assert!(main_part(&saved).contains(&all));
    check(&source.edited(saved, &doc), &opened, &all, FIELD);
}

#[test]
fn the_result_of_a_field_cannot_be_edited_in_part() {
    let twelve = FIELD.replace(">5<", ">12<");
    let (source, opened) = open(&twelve);
    let why = Uncovered::Text(0, Unmapped::OtherMarkup);
    let mut doc = opened.clone();
    delete(&mut doc, 0, 4, 5);
    assert_eq!(refusal(&source, &doc), why);
    let mut doc = opened.clone();
    type_at(&mut doc, 0, 5, "0");
    assert!(matches!(
        refusal(&source, &doc),
        Uncovered::Text(0, _) | Uncovered::Formatting(0)
    ));
    let mut doc = opened.clone();
    doc.split_paragraph(StoryId::Main, Position::new(0, 5));
    refusal(&source, &doc);
}

/// A field that begins in the middle of a run cannot be taken out of it, but
/// the text on each side can change.
#[test]
fn a_field_in_a_run_with_text_stays() {
    let body = FIELD.replacen(
        r#"</w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/>"#,
        r#"</w:t><w:fldChar w:fldCharType="begin"/>"#,
        1,
    );
    check_edits(
        &body,
        &[
            (">See <", ">Sees <", |doc| type_at(doc, 0, 3, "s")),
            ("> here<", "> her<", |doc| delete(doc, 0, 9, 10)),
        ],
    );
    let (source, mut doc) = open(&body);
    delete(&mut doc, 0, 4, 5);
    assert_eq!(
        refusal(&source, &doc),
        Uncovered::Text(0, Unmapped::OtherMarkup)
    );
}

/// The text of a content control goes with it. A bookmark that ends in it
/// must not.
#[test]
fn controls_and_equations_stay_or_go_as_a_whole() {
    let control = r#"<w:sdt><w:sdtPr><w:id w:val="5"/></w:sdtPr><w:sdtContent><w:r><w:t>Ada</w:t></w:r></w:sdtContent></w:sdt>"#;
    let body = format!(
        "<w:p><w:r><w:t xml:space=\"preserve\">By </w:t></w:r>{control}<w:r><w:t>.</w:t></w:r></w:p>"
    );
    let (source, opened) = open(&body);
    assert_eq!(opened.main.paras[0].text, "By Ada.");
    let mut doc = opened.clone();
    type_at(&mut doc, 0, 7, "!");
    type_at(&mut doc, 0, 0, "Made ");
    let to = body.replace(">By <", ">Made By <").replace(">.<", ">.!<");
    check(&source, &doc, &body, &to);
    let mut doc = opened.clone();
    delete(&mut doc, 0, 3, 6);
    check(&source, &doc, control, "");

    let marked = body
        .replace("<w:p>", r#"<w:p><w:bookmarkStart w:id="1" w:name="a"/>"#)
        .replace(
            "</w:r></w:sdtContent>",
            r#"</w:r><w:bookmarkEnd w:id="1"/></w:sdtContent>"#,
        );
    let (source, mut doc) = open(&marked);
    delete(&mut doc, 0, 3, 6);
    assert_eq!(
        refusal(&source, &doc),
        Uncovered::Text(0, Unmapped::OtherMarkup)
    );
}

/// The mark of a note, with text put on both sides of it at once. The note
/// itself is in another part, so the mark cannot go yet.
#[test]
fn text_beside_the_mark_of_a_note_leaves_it() {
    let body = concat!(
        r#"<w:p><w:r><w:t>A</w:t></w:r><w:r><w:rPr><w:i/></w:rPr>"#,
        r#"<w:footnoteReference w:id="2"/></w:r><w:r><w:t>b</w:t></w:r></w:p>"#
    );
    let (source, opened) = open(body);
    let len = opened.main.paras[0].len();
    let mut doc = opened.clone();
    type_at(&mut doc, 0, len, "d");
    type_at(&mut doc, 0, 1, "nd");
    let to = body.replace(">A<", ">And<").replace(">b<", ">bd<");
    let saved = check(&source, &doc, body, &to);
    check(&source.edited(saved, &doc), &opened, &to, body);

    // In the look of the mark itself, it is in the same run.
    let mut look = opened.main.paras[0].chp_of_char(1);
    look.object = 0;
    let mut doc = opened.clone();
    for at in [len - 1, 1] {
        doc.insert_text(StoryId::Main, Position::new(0, at), "*", look);
    }
    let star = r#"<w:t xml:space="preserve">*</w:t>"#;
    let mark = r#"<w:footnoteReference w:id="2"/>"#;
    check(&source, &doc, mark, &format!("{star}{mark}{star}"));
}

/// Something that Quill has no letter for does not go unseen with its
/// paragraph.
#[test]
fn a_paragraph_with_something_not_shown_is_not_taken_out() {
    let empty = r#"<w:p><w:r><w:t>Shape</w:t></w:r><w:sdt><w:sdtPr/><w:sdtContent/></w:sdt></w:p>"#;
    let body = format!("{}{empty}{}", fixtures::PLAIN, paragraph("Last"));
    let (source, opened) = open(&body);
    let mut doc = opened.clone();
    delete(&mut doc, 1, 0, 5);
    check(&source, &doc, ">Shape<", "><");
    let mut doc = opened.clone();
    doc.delete(StoryId::Main, Position::new(1, 0), Position::new(2, 0));
    assert_eq!(
        refusal(&source, &doc),
        Uncovered::Text(1, Unmapped::OtherMarkup)
    );
}

/// Quill does not show bookmarks or links inside the document, so typing
/// must leave their edges where they are.
#[test]
fn bookmarks_and_their_links_stay_around_their_text() {
    let body = concat!(
        r#"<w:p><w:bookmarkStart w:id="1" w:name="_Toc1"/><w:r><w:t xml:space="preserve">See </w:t></w:r>"#,
        r#"<w:bookmarkStart w:id="2" w:name="fig"/><w:r w:rsidR="00B2"><w:t>figure</w:t></w:r><w:bookmarkEnd w:id="2"/>"#,
        r#"<w:hyperlink w:anchor="fig"><w:r w:rsidR="00C3"><w:t xml:space="preserve"> on </w:t></w:r></w:hyperlink>"#,
        r#"<w:r w:rsidR="00D4"><w:t>page</w:t></w:r><w:bookmarkEnd w:id="1"/></w:p>"#
    );
    check_edits(
        body,
        &[
            (">figure<", ">fig. ure<", |doc| type_at(doc, 0, 7, ". ")),
            (">figure<", ">table<", |doc| {
                delete(doc, 0, 4, 10);
                type_at(doc, 0, 4, "table");
            }),
            (">page<", ">pages<", |doc| type_at(doc, 0, 18, "s")),
            ("> on <", "> upon <", |doc| type_at(doc, 0, 11, "up")),
        ],
    );
    // A bookmark whose text went, and was saved so, gets it back by Undo
    // and not by typing.
    let (source, opened) = open_linked(body);
    let mut doc = opened.clone();
    delete(&mut doc, 0, 4, 10);
    let emptied = body.replace(">figure<", "><");
    let saved = check(&source, &doc, body, &emptied);
    let saved = source.edited(saved, &doc);
    check(&saved, &opened, &emptied, body);
    type_at(&mut doc, 0, 4, "figure");
    assert_eq!(doc.main, opened.main);
    let typed = emptied.replace(">See <", ">See figure<");
    check(&saved, &doc, &emptied, &typed);
}

/// A web link's text can change; it stays a link, and text beside it is
/// not made one.
#[test]
fn text_in_and_beside_a_web_link_keeps_to_its_side() {
    let body = concat!(
        r#"<w:p><w:r><w:t xml:space="preserve">Go to </w:t></w:r><w:hyperlink r:id="rIdLink" w:tooltip="Tip">"#,
        r#"<w:r><w:rPr><w:u w:val="single"/></w:rPr><w:t>our site</w:t></w:r></w:hyperlink>"#,
        r#"<w:r w:rsidR="00B2"><w:t xml:space="preserve"> now</w:t></w:r></w:p>"#
    );
    check_edits(
        body,
        &[
            (">our site<", ">our web site<", |doc| {
                type_at(doc, 0, 10, "web ")
            }),
            ("> now<", ">, now<", |doc| type_at(doc, 0, 14, ",")),
            (">our site<", "><", |doc| delete(doc, 0, 6, 14)),
        ],
    );
    let (source, opened) = open_linked(body);
    let mut doc = opened.clone();
    let para = &mut doc.main.paras[0];
    let plain = para.chp_at(1);
    para.format_range(6, 14, &mut |chp| *chp = plain);
    assert_eq!(refusal(&source, &doc), Uncovered::Formatting(0));
}

/// Each save remembers what it replaced, so Undo puts the words back in
/// their bookmark, however much around it was deleted and saved as well.
#[test]
fn a_paragraph_that_is_as_it_was_before_a_save_gets_its_bytes_back() {
    let body = concat!(
        r#"<w:p><w:r><w:t xml:space="preserve">See the </w:t></w:r><w:bookmarkStart w:id="1" w:name="a"/>"#,
        r#"<w:r><w:t>red figure</w:t></w:r><w:bookmarkEnd w:id="1"/><w:r><w:tab/><w:t>here</w:t></w:r></w:p>"#,
        r#"<w:p><w:r><w:t>Second</w:t></w:r></w:p>"#
    );
    let save = |source: &DocxSource, doc: &Document| {
        let bytes = patched(source, doc, 0).unwrap().into_owned();
        (main_part(&bytes), source.edited(bytes, doc))
    };
    let (source, opened) = open(body);
    let mut typed = opened.clone();
    type_at(&mut typed, 0, 0, "> ");
    let (typed_xml, first) = save(&source, &typed);
    let mut doc = typed.clone();
    delete(&mut doc, 0, 6, 23);
    let (_, second) = save(&first, &doc);
    type_at(&mut doc, 1, 6, "!");
    let (_, third) = save(&second, &doc);
    // The deletion undone, and then the typing too.
    assert_eq!(save(&third, &typed).0, typed_xml);
    let mut doc = opened.clone();
    type_at(&mut doc, 1, 6, "!");
    let expected = main_part(source.bytes()).replace(">Second<", ">Second!<");
    assert_eq!(save(&third, &doc).0, expected);
    // The same words with another look are put back first, and then get it.
    doc.main.paras[0].format_range(0, 3, &mut |chp| chp.bold = true);
    let bold = concat!(
        r#"<w:r><w:rPr><w:b/><w:bCs/></w:rPr><w:t xml:space="preserve">See</w:t></w:r>"#,
        r#"<w:r><w:t xml:space="preserve"> the </w:t></w:r>"#,
    );
    let see = r#"<w:r><w:t xml:space="preserve">See the </w:t></w:r>"#;
    assert_eq!(save(&third, &doc).0, expected.replace(see, bold));
}

fn set_bold(doc: &mut Document, para: usize, range: std::ops::Range<usize>, on: bool) {
    doc.main.paras[para].format_range(range.start, range.end, &mut |chp| chp.bold = on);
}

/// Bold for all of a run is one element in its properties. Undo past the
/// save gives the bytes back.
#[test]
fn bold_on_a_whole_run_changes_only_that() {
    type Edit = fn(&mut Document);
    let plain = r#"<w:r w:rsidR="00B2"><w:rPr><w:rFonts w:ascii="Courier" w:hAnsi="Courier"/><w:lang w:val="fr-FR"/></w:rPr><w:t>two</w:t></w:r>"#;
    let bold = plain.replace("<w:lang", "<w:b/><w:bCs/><w:lang");
    let line = |two: &str| {
        format!(
            r#"<w:p w:rsidR="00A1"><w:r><w:t xml:space="preserve">One </w:t></w:r>{two}<w:r><w:t xml:space="preserve"> three</w:t></w:r></w:p>"#
        )
    };
    let bold_all = bold.replace("two", "two more");
    let cases: [(&str, &str, &str, Edit); 5] = [
        ("on", plain, &bold, |doc| set_bold(doc, 0, 4..7, true)),
        ("off", &bold, plain, |doc| set_bold(doc, 0, 4..7, false)),
        ("typing and then bold", plain, &bold_all, |doc| {
            type_at(doc, 0, 7, " more");
            set_bold(doc, 0, 4..12, true);
        }),
        ("bold and then typing", plain, &bold_all, |doc| {
            set_bold(doc, 0, 4..7, true);
            type_at(doc, 0, 7, " more");
        }),
        ("a word deleted", plain, &bold.replace("two", "tw"), |doc| {
            set_bold(doc, 0, 4..7, true);
            delete(doc, 0, 6, 7);
        }),
    ];
    for (label, from, to, edit) in cases {
        let (from, to) = (line(from), line(to));
        let (source, opened) = open(&from);
        let mut doc = opened.clone();
        edit(&mut doc);
        let saved = check(&source, &doc, &from, &to);
        let saved = source.edited(saved, &doc);
        check(&saved, &opened, &to, &from);
        // Saved again as it is, it is the same file.
        let again = patched(&saved, &doc, 0).unwrap();
        assert_eq!(again, saved.bytes(), "{label}");
    }

    // Bold for other scripts goes along if the file says nothing of it, and
    // when it differs.
    for (from, to) in [
        ("<w:rPr><w:b/></w:rPr>", ""),
        ("<w:rPr><w:b/><w:i/></w:rPr>", "<w:rPr><w:i/></w:rPr>"),
        (r#"<w:rPr><w:b/><w:bCs w:val="0"/></w:rPr>"#, ""),
    ] {
        let run = |props: &str| line(&format!("<w:r>{props}<w:t>two</w:t></w:r>"));
        let (source, opened) = open(&run(from));
        let mut doc = opened.clone();
        set_bold(&mut doc, 0, 4..7, false);
        let saved = check(&source, &doc, &run(from), &run(to));
        let saved = source.edited(saved, &doc);
        check(&saved, &opened, &run(to), &run(from));
    }

    // Undo of the bold and not of the typing after it, with a save between.
    let (source, opened) = open(&line(plain));
    let mut doc = opened.clone();
    set_bold(&mut doc, 0, 4..7, true);
    let first = check(&source, &doc, &line(plain), &line(&bold));
    let first = source.edited(first, &doc);
    let once = doc.clone();
    type_at(&mut doc, 0, 0, "x");
    let typed = line(&bold).replace("One", "xOne");
    let second = first.edited(check(&first, &doc, &line(&bold), &typed), &doc);
    let third = second.edited(check(&second, &once, &typed, &line(&bold)), &once);
    check(&third, &opened, &line(&bold), &line(plain));
}

/// A style can be bold already. Then "not bold" must be written, and what
/// says so must go for the text to be bold again.
#[test]
fn bold_from_a_style_is_turned_off_and_on() {
    let styled = |props: &str| {
        let run = format!("<w:r>{props}<w:t>Title</w:t></w:r>");
        format!(r#"<w:p><w:pPr><w:pStyle w:val="Strongly"/></w:pPr>{run}</w:p>"#)
    };
    let off = r#"<w:rPr><w:b w:val="0"/><w:bCs w:val="0"/></w:rPr>"#;
    let style = concat!(
        r#"<w:style w:type="paragraph" w:customStyle="1" w:styleId="Strongly"><w:name w:val="Strongly"/>"#,
        r#"<w:rPr><w:b/><w:bCs/></w:rPr></w:style>"#
    );
    for (from, to, on) in [("", off, false), (off, "", true)] {
        let (source, opened) = open_styled(&styled(from), style);
        assert_eq!(opened.main.paras[0].runs[0].chp.bold, !on);
        let mut doc = opened.clone();
        set_bold(&mut doc, 0, 0..5, on);
        let saved = check(&source, &doc, &styled(from), &styled(to));
        let saved = source.edited(saved, &doc);
        check(&saved, &opened, &styled(to), &styled(from));
    }
}

fn set_italic(doc: &mut Document, para: usize, range: std::ops::Range<usize>, on: bool) {
    doc.main.paras[para].format_range(range.start, range.end, &mut |chp| chp.italic = on);
}

/// Part of a run gets a run of its own, with all else the run had. Undo past
/// the save makes it one again.
#[test]
fn bold_or_italic_on_part_of_a_run_divides_it() {
    type Edit = fn(&mut Document);
    type Runs<'a> = &'a [(&'a str, &'a str)];
    let run = |toggles: &str, text: &str| {
        let props =
            format!(r#"<w:rPr><w:rStyle w:val="x"/>{toggles}<w:lang w:val="fr-FR"/></w:rPr>"#);
        let space = match text.trim() == text {
            true => "",
            false => r#" xml:space="preserve""#,
        };
        format!(r#"<w:r w:rsidR="00B2">{props}<w:t{space}>{text}</w:t></w:r>"#)
    };
    let (b, i) = ("<w:b/><w:bCs/>", "<w:i/><w:iCs/>");
    let both = format!("{b}{i}");
    let plain = [("", "One &amp; two three")];
    let cases: [(&str, Runs, Runs, Edit); 10] = [
        (
            "the start",
            &plain,
            &[(b, "One"), ("", " &amp; two three")],
            |doc| set_bold(doc, 0, 0..3, true),
        ),
        (
            "the middle, by a reference",
            &plain,
            &[("", "One "), (i, "&amp;"), ("", " two three")],
            |doc| set_italic(doc, 0, 4..5, true),
        ),
        (
            "the end",
            &plain,
            &[("", "One &amp; two "), (i, "three")],
            |doc| set_italic(doc, 0, 10..15, true),
        ),
        (
            "two words",
            &plain,
            &[(b, "One"), ("", " &amp; "), (i, "two"), ("", " three")],
            |doc| {
                set_bold(doc, 0, 0..3, true);
                set_italic(doc, 0, 6..9, true);
            },
        ),
        (
            "both, one over part of the other",
            &plain,
            &[("", "One &amp; "), (b, "two"), (&both, " three")],
            |doc| {
                set_bold(doc, 0, 6..15, true);
                set_italic(doc, 0, 9..15, true);
            },
        ),
        (
            "off in the middle",
            &[(&both, "One two three")],
            &[(&both, "One "), (b, "two"), (&both, " three")],
            |doc| set_italic(doc, 0, 4..7, false),
        ),
        (
            "typing in it",
            &plain,
            &[("", "One &amp; "), (b, "twenty"), ("", " three")],
            |doc| {
                set_bold(doc, 0, 6..9, true);
                type_at(doc, 0, 8, "ent");
                delete(doc, 0, 11, 12);
                type_at(doc, 0, 11, "y");
            },
        ),
        (
            "typing beside it",
            &plain,
            &[("", "xOne &amp; "), (b, "two"), ("", " three!")],
            |doc| {
                set_bold(doc, 0, 6..9, true);
                type_at(doc, 0, 15, "!");
                type_at(doc, 0, 0, "x");
            },
        ),
        (
            "a letter of it deleted",
            &plain,
            &[("", "One &amp; "), (b, "to"), ("", " three")],
            |doc| {
                set_bold(doc, 0, 6..9, true);
                delete(doc, 0, 7, 8);
            },
        ),
        ("all of it", &plain, &[(i, "One &amp; two three")], |doc| {
            set_italic(doc, 0, 0..15, true);
        }),
    ];
    for (label, from, to, edit) in cases {
        println!("{label}");
        let line = |runs: Runs| {
            let runs: String = runs
                .iter()
                .map(|(toggles, text)| run(toggles, text))
                .collect();
            format!("<w:p>{runs}</w:p>")
        };
        let (from, to) = (line(from), line(to));
        let (source, opened) = open(&from);
        let mut doc = opened.clone();
        edit(&mut doc);
        let saved = check(&source, &doc, &from, &to);
        let saved = source.edited(saved, &doc);
        check(&saved, &opened, &to, &from);
        let again = patched(&saved, &doc, 0).unwrap();
        assert_eq!(again, saved.bytes(), "{label}");
    }
}

/// A run can hold several texts and tabs. It is divided between two of them
/// or in one, and both halves keep the spaces at their ends.
/// Strikethrough and underline go where the format wants them, and an element
/// that says more than Quill shows is taken off whole.
#[test]
fn strikethrough_and_underline_are_one_element_each() {
    use quill_core::{CharProps, Underline};
    type Set = fn(&mut CharProps);
    let run = |props: &str| match props {
        "" => "<w:p><w:r><w:t>One</w:t></w:r></w:p>".to_string(),
        _ => format!("<w:p><w:r><w:rPr>{props}</w:rPr><w:t>One</w:t></w:r></w:p>"),
    };
    let (strike, line): (Set, Set) = (|c| c.strike = true, |c| c.underline = Underline::Single);
    let (no_strike, no_line): (Set, Set) =
        (|c| c.strike = false, |c| c.underline = Underline::None);
    let sized = |strike: &str, line: &str| {
        format!(
            r#"<w:b/><w:bCs/>{strike}<w:color w:val="FF0000"/><w:sz w:val="28"/><w:szCs w:val="28"/>{line}<w:lang w:val="fr-FR"/>"#
        )
    };
    let single = r#"<w:u w:val="single"/>"#;
    let cases: [(String, Set, String); 16] = [
        (String::new(), strike, "<w:strike/>".into()),
        (String::new(), line, single.into()),
        (
            String::new(),
            |c| c.underline = Underline::Double,
            r#"<w:u w:val="double"/>"#.into(),
        ),
        (
            single.into(),
            |c| c.underline = Underline::Word,
            r#"<w:u w:val="words"/>"#.into(),
        ),
        (
            single.into(),
            |c| c.underline = Underline::Dotted,
            r#"<w:u w:val="dotted"/>"#.into(),
        ),
        (sized("", ""), strike, sized("<w:strike/>", "")),
        (sized("", ""), line, sized("", single)),
        (
            sized("", ""),
            |c| (c.strike, c.underline) = (true, Underline::Single),
            sized("<w:strike/>", single),
        ),
        (sized("<w:strike/>", single), no_strike, sized("", single)),
        (
            sized("<w:strike/>", single),
            no_line,
            sized("<w:strike/>", ""),
        ),
        ("<w:dstrike/>".into(), no_strike, String::new()),
        (
            r#"<w:strike w:val="0"/><w:dstrike/>"#.into(),
            no_strike,
            String::new(),
        ),
        (
            r#"<w:u w:val="wave" w:color="FF0000"/>"#.into(),
            no_line,
            String::new(),
        ),
        (
            r#"<w:u w:val="wave"/>"#.into(),
            |c| c.underline = Underline::Double,
            r#"<w:u w:val="double"/>"#.into(),
        ),
        // The one beside it stays as it is.
        (
            r#"<w:dstrike/><w:u w:val="wave"/>"#.into(),
            |c| c.bold = true,
            r#"<w:b/><w:bCs/><w:dstrike/><w:u w:val="wave"/>"#.into(),
        ),
        // Written again by some program.
        (format!("{single}{single}"), no_line, String::new()),
    ];
    for (from, set, to) in &cases {
        let (from, to) = (run(from), run(to));
        let (source, opened) = open(&from);
        let mut doc = opened.clone();
        let range = (Position::new(0, 0), Position::new(0, 3));
        doc.format_chars(StoryId::Main, range.0, range.1, set);
        let saved = check(&source, &doc, &from, &to);
        check(&source.edited(saved.clone(), &doc), &opened, &to, &from);

        // The look that was there, on the text of a file without it.
        let (was, (source, mut doc)) = (opened.main.paras[0].chp_of_char(0), reopen(saved));
        doc.format_chars(StoryId::Main, range.0, range.1, |c| *c = was);
        let again = patched(&source, &doc, 0).unwrap().into_owned();
        assert_eq!(reopen(again).1.main.paras[0].chp_of_char(0), was, "{from}");
    }
}

type Set = fn(&mut Document);

fn format_all(doc: &mut Document, set: impl Fn(&mut quill_core::CharProps)) {
    let (start, end) = (Position::new(0, 0), Position::new(0, 3));
    doc.format_chars(StoryId::Main, start, end, set);
}

fn in_font(doc: &mut Document, name: &str) {
    let font = doc.font_id(name);
    format_all(doc, |c| c.font = font);
}

const VERDANA: &str = r#"<w:rFonts w:ascii="Verdana" w:hAnsi="Verdana" w:cs="Verdana"/>"#;

/// Shading with `fill` that is no pattern.
fn shaded(fill: &str) -> String {
    format!(r#"<w:shd w:val="clear" w:color="auto" w:fill="{fill}"/>"#)
}

/// Makes each edit of a word with the properties before it, saves, and undoes
/// it: they are then the ones after it, and the ones before.
fn check_looks(cases: &[(&str, Set, &str)]) {
    let run = |props: &str| match props {
        "" => "<w:p><w:r><w:t>One</w:t></w:r></w:p>".to_string(),
        _ => format!("<w:p><w:r><w:rPr>{props}</w:rPr><w:t>One</w:t></w:r></w:p>"),
    };
    for (from, set, to) in cases {
        let (from, to) = (run(from), run(to));
        let (source, opened) = open(&from);
        let mut doc = opened.clone();
        set(&mut doc);
        let saved = check(&source, &doc, &from, &to);
        let mut undone = opened.clone();
        undone.fonts = doc.fonts.clone();
        check(&source.edited(saved.clone(), &doc), &undone, &to, &from);

        // The look that was there, on the text of a file without it.
        let was = opened.main.paras[0].chp_of_char(0);
        let (source, mut doc) = reopen(saved);
        let font = doc.font_id(opened.font_name(was.font));
        format_all(&mut doc, |c| *c = quill_core::CharProps { font, ..was });
        let again = patched(&source, &doc, 0).unwrap().into_owned();
        let (_, back) = reopen(again);
        let is = back.main.paras[0].chp_of_char(0);
        assert_eq!(back.font_name(is.font), opened.font_name(was.font));
        let font = was.font;
        assert_eq!(quill_core::CharProps { font, ..is }, was, "{from}");
    }
}

/// The font and size change in their places. What they say for text that
/// Quill has no font for stays.
#[test]
fn font_and_size_change_only_their_elements() {
    check_looks(&[
        ("", |d| in_font(d, "Verdana"), VERDANA),
        (
            r#"<w:rFonts w:ascii="Georgia" w:hAnsi="Georgia" w:eastAsia="MS Mincho" w:cs="Georgia" w:hint="eastAsia"/><w:b/>"#,
            |d| in_font(d, "Verdana"),
            r#"<w:rFonts w:ascii="Verdana" w:hAnsi="Verdana" w:eastAsia="MS Mincho" w:cs="Verdana" w:hint="eastAsia"/><w:b/>"#,
        ),
        (
            r#"<w:rFonts w:asciiTheme="majorHAnsi" w:eastAsiaTheme="majorEastAsia" w:hAnsiTheme="majorHAnsi" w:cstheme="majorBidi"/>"#,
            |d| in_font(d, "Verdana"),
            r#"<w:rFonts w:eastAsiaTheme="majorEastAsia" w:ascii="Verdana" w:hAnsi="Verdana" w:cs="Verdana"/>"#,
        ),
        (
            "<w:i/>",
            |d| in_font(d, "Q & \"A\""),
            r#"<w:rFonts w:ascii="Q &amp; &quot;A&quot;" w:hAnsi="Q &amp; &quot;A&quot;" w:cs="Q &amp; &quot;A&quot;"/><w:i/>"#,
        ),
        (
            "",
            |d| format_all(d, |c| c.size = 37),
            r#"<w:sz w:val="37"/><w:szCs w:val="37"/>"#,
        ),
        (
            r#"<w:sz w:val="28"/><w:szCs w:val="20"/>"#,
            |d| format_all(d, |c| c.size = 40),
            r#"<w:sz w:val="40"/><w:szCs w:val="40"/>"#,
        ),
        (
            r#"<w:b/><w:u w:val="single"/>"#,
            |d| format_all(d, |c| c.size = 40),
            r#"<w:b/><w:sz w:val="40"/><w:szCs w:val="40"/><w:u w:val="single"/>"#,
        ),
    ]);
}

#[test]
fn color_and_highlight_change_only_their_elements() {
    use quill_core::props::Rgb;
    check_looks(&[
        (
            "<w:b/>",
            |d| format_all(d, |c| c.color = Rgb(0xC00000)),
            r#"<w:b/><w:color w:val="C00000"/>"#,
        ),
        (
            r#"<w:color w:val="4472C4" w:themeColor="accent1" w:themeShade="BF"/>"#,
            |d| format_all(d, |c| c.color = Rgb(0xC00000)),
            r#"<w:color w:val="C00000"/>"#,
        ),
        (
            r#"<w:color w:val="C00000"/>"#,
            |d| format_all(d, |c| c.color = Rgb::BLACK),
            "",
        ),
        (
            "",
            |d| format_all(d, |c| c.highlight = Some(Rgb(0xFFFF00))),
            r#"<w:highlight w:val="yellow"/>"#,
        ),
        (
            r#"<w:highlight w:val="yellow"/>"#,
            |d| format_all(d, |c| c.highlight = None),
            "",
        ),
        (
            "",
            |d| format_all(d, |c| c.highlight = Some(Rgb(0x123456))),
            &shaded("123456"),
        ),
        (
            r#"<w:highlight w:val="yellow"/><w:u w:val="single"/>"#,
            |d| format_all(d, |c| c.highlight = Some(Rgb(0x123456))),
            &format!(r#"<w:u w:val="single"/>{}"#, shaded("123456")),
        ),
        (
            &shaded("123456"),
            |d| format_all(d, |c| c.highlight = None),
            "",
        ),
        // The highlighter covers the shading, as in Word, and both go.
        (
            &shaded("123456"),
            |d| format_all(d, |c| c.highlight = Some(Rgb(0xFFFF00))),
            &format!(r#"<w:highlight w:val="yellow"/>{}"#, shaded("123456")),
        ),
        (
            &format!(r#"<w:highlight w:val="yellow"/>{}"#, shaded("123456")),
            |d| format_all(d, |c| c.highlight = None),
            "",
        ),
        (
            r#"<w:shd w:val="pct25" w:color="auto" w:fill="FFFFFF"/>"#,
            |d| format_all(d, |c| c.highlight = None),
            "",
        ),
        // What shows as something else stays when another thing changes.
        (
            r#"<w:rFonts w:ascii="Georgia" w:hAnsi="Arial" w:cs="Arial"/><w:sz w:val="28"/><w:szCs w:val="20"/><w:shd w:val="pct25" w:color="auto" w:fill="FFFFFF"/>"#,
            |d| format_all(d, |c| c.color = Rgb(0xC00000)),
            r#"<w:rFonts w:ascii="Georgia" w:hAnsi="Arial" w:cs="Arial"/><w:color w:val="C00000"/><w:sz w:val="28"/><w:szCs w:val="20"/><w:shd w:val="pct25" w:color="auto" w:fill="FFFFFF"/>"#,
        ),
        (
            "",
            |d| {
                format_all(d, |c| {
                    (c.bold, c.size, c.color) = (true, 40, Rgb(0xC00000));
                    c.highlight = Some(Rgb(0x123456));
                    c.underline = quill_core::Underline::Single;
                });
                in_font(d, "Verdana");
            },
            &format!(
                r#"{VERDANA}<w:b/><w:bCs/><w:color w:val="C00000"/><w:sz w:val="40"/><w:szCs w:val="40"/><w:u w:val="single"/>{}"#,
                shaded("123456")
            ),
        ),
        (
            "",
            |d| {
                format_all(d, |c| {
                    c.highlight = Some(Rgb(0xFFFF00));
                    c.underline = quill_core::Underline::Single;
                });
            },
            r#"<w:highlight w:val="yellow"/><w:u w:val="single"/>"#,
        ),
    ]);
}

#[test]
fn capitals_hidden_script_spacing_and_position_are_one_element_each() {
    use quill_core::Script;
    let all = r#"<w:caps/><w:strike/><w:vanish/><w:color w:val="C00000"/><w:spacing w:val="20"/><w:w w:val="90"/><w:kern w:val="28"/><w:position w:val="-6"/><w:sz w:val="28"/><w:vertAlign w:val="superscript"/><w:lang w:val="fr-FR"/>"#;
    let few = r#"<w:strike/><w:color w:val="C00000"/><w:w w:val="90"/><w:kern w:val="28"/><w:sz w:val="28"/><w:lang w:val="fr-FR"/>"#;
    check_looks(&[
        ("", |d| format_all(d, |c| c.all_caps = true), "<w:caps/>"),
        (
            "<w:caps/>",
            |d| format_all(d, |c| (c.all_caps, c.small_caps) = (false, true)),
            "<w:smallCaps/>",
        ),
        ("", |d| format_all(d, |c| c.hidden = true), "<w:vanish/>"),
        (
            "",
            |d| format_all(d, |c| c.script = Script::Sub),
            r#"<w:vertAlign w:val="subscript"/>"#,
        ),
        (
            r#"<w:vertAlign w:val="superscript"/>"#,
            |d| format_all(d, |c| c.script = Script::Sub),
            r#"<w:vertAlign w:val="subscript"/>"#,
        ),
        (
            "",
            |d| format_all(d, |c| c.spacing = -15),
            r#"<w:spacing w:val="-15"/>"#,
        ),
        (
            "",
            |d| format_all(d, |c| c.position = 60),
            r#"<w:position w:val="6"/>"#,
        ),
        (
            few,
            |d| {
                format_all(d, |c| {
                    (c.all_caps, c.hidden, c.script) = (true, true, Script::Super);
                    (c.spacing, c.position) = (20, -60);
                });
            },
            all,
        ),
        (
            all,
            |d| {
                format_all(d, |c| {
                    (c.all_caps, c.hidden, c.script) = (false, false, Script::None);
                    (c.spacing, c.position) = (0, 0);
                });
            },
            few,
        ),
    ]);
}

/// Bold on some of `run`, or on all of paragraph `from`, saved and undone.
fn check_bold(from: &str, range: std::ops::Range<usize>, to: &str) {
    let (source, opened) = open(from);
    let mut doc = opened.clone();
    set_bold(&mut doc, 0, range.clone(), true);
    if range.end == doc.main.paras[0].len() {
        doc.main.paras[0].mark_chp.bold = true;
    }
    let saved = check(&source, &doc, from, to);
    check(&source.edited(saved, &doc), &opened, to, from);
}

/// Another program can put attributes on the properties of text, and on each
/// of them, that Quill does not read.
#[test]
fn attributes_of_other_programs_stay_on_properties() {
    const OPEN: &str = r#"<w:p xmlns:q="urn:review" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" mc:Ignorable="q">"#;
    let bold = "<w:b/><w:bCs/>";
    for (given, filled) in [
        (r#"<w:rPr q:m="1"/>"#, r#"<w:rPr q:m="1">|</w:rPr>"#),
        (r#"<w:rPr q:m="1" />"#, r#"<w:rPr q:m="1">|</w:rPr>"#),
        (r#"<w:rPr q:m="1"></w:rPr>"#, r#"<w:rPr q:m="1">|</w:rPr>"#),
        (
            r#"<w:rPr q:m="1"><w:i/></w:rPr>"#,
            r#"<w:rPr q:m="1">|<w:i/></w:rPr>"#,
        ),
    ] {
        let mark = format!("<w:pPr>{given}</w:pPr>");
        let from = format!("{OPEN}{mark}<w:r>{given}<w:t>abc</w:t></w:r></w:p>");
        let filled = filled.replace('|', bold);
        let all = format!("{OPEN}<w:pPr>{filled}</w:pPr><w:r>{filled}<w:t>abc</w:t></w:r></w:p>");
        check_bold(&from, 0..3, &all);
        let part = format!(
            "{OPEN}{mark}<w:r>{given}<w:t>a</w:t></w:r><w:r>{filled}<w:t>b</w:t></w:r><w:r>{given}<w:t>c</w:t></w:r></w:p>"
        );
        check_bold(&from, 1..2, &part);
    }
    // The properties of the paragraph, which had none for its mark.
    let from = format!(r#"{OPEN}<w:pPr q:m="1"/><w:r><w:t>abc</w:t></w:r></w:p>"#);
    let to = format!(
        r#"{OPEN}<w:pPr q:m="1"><w:rPr>{bold}</w:rPr></w:pPr><w:r><w:rPr>{bold}</w:rPr><w:t>abc</w:t></w:r></w:p>"#
    );
    check_bold(&from, 0..3, &to);

    // One property that changes, or goes.
    let line = |props: &str| format!("{OPEN}<w:r><w:rPr>{props}</w:rPr><w:t>abc</w:t></w:r></w:p>");
    let cases: [(&str, Set, &str); 3] = [
        (
            r#"<w:color w:val="FF0000" w:themeColor="accent1" q:m="1"/>"#,
            |d| format_all(d, |c| c.color = Rgb(0x00FF00)),
            r#"<w:color q:m="1" w:val="00FF00"/>"#,
        ),
        (
            r#"<w:b q:m="1"/><w:bCs/>"#,
            |d| format_all(d, |c| c.bold = false),
            r#"<w:b q:m="1" w:val="0"/>"#,
        ),
        (
            r#"<w:rFonts w:ascii="Georgia" w:hAnsi="Georgia" w:cs="Georgia" q:m="1"/>"#,
            |d| in_font(d, "Verdana"),
            r#"<w:rFonts w:ascii="Verdana" w:hAnsi="Verdana" w:cs="Verdana" q:m="1"/>"#,
        ),
    ];
    for (from, set, to) in cases {
        let (source, mut doc) = open(&line(from));
        set(&mut doc);
        check(&source, &doc, &line(from), &line(to));
    }
}

/// The same for the properties of a paragraph, which can hold others.
#[test]
fn attributes_of_other_programs_stay_on_a_paragraph() {
    let line = |props: &str| format!("<w:p><w:pPr>{props}</w:pPr><w:r><w:t>abc</w:t></w:r></w:p>");
    let all = |doc: &mut Document, set: fn(&mut ParaProps)| {
        doc.format_paras(StoryId::Main, 0, 0, set);
    };
    type Case<'a> = (&'a str, fn(&mut ParaProps), Option<&'a str>);
    let cases: [Case; 9] = [
        (
            r#"<w:jc w:val="center" w14:m="1"/>"#,
            |p| p.align = Align::Right,
            Some(r#"<w:jc w14:m="1" w:val="right"/>"#),
        ),
        (
            "<w:ind w14:m=\"1\" w:left\n= '720'/>",
            |p| p.left = 1440,
            Some(r#"<w:ind w14:m="1" w:left="1440"/>"#),
        ),
        (
            r#"<w:spacing w:before="120" w14:m="1"/>"#,
            |p| p.before = 240,
            Some(r#"<w:spacing w:before="240" w14:m="1"/>"#),
        ),
        (
            r#"<w:keepNext w14:m="1"/>"#,
            |p| p.keep_with_next = false,
            Some(r#"<w:keepNext w14:m="1" w:val="0"/>"#),
        ),
        (
            r#"<w:tabs w14:m="1"><w:tab w:val="left" w:pos="720" w14:n="2"/></w:tabs>"#,
            |p| p.tabs[0].align = TabAlign::Right,
            Some(r#"<w:tabs w14:m="1"><w:tab w14:n="2" w:val="right" w:pos="720"/></w:tabs>"#),
        ),
        (
            r#"<w:tabs w14:m="1"><w:tab w:val="left" w:pos="720" w14:n="2"/></w:tabs>"#,
            |p| {
                let more = TabStop {
                    pos: 1440,
                    ..p.tabs[0]
                };
                p.tabs.push(more);
            },
            Some(
                r#"<w:tabs w14:m="1"><w:tab w:val="left" w:pos="720" w14:n="2"/><w:tab w:val="left" w:pos="1440"/></w:tabs>"#,
            ),
        ),
        // It has nowhere to stay.
        (
            r#"<w:tabs w14:m="1"><w:tab w:val="left" w:pos="720"/></w:tabs>"#,
            |p| p.tabs.clear(),
            None,
        ),
        (
            r#"<w:tabs><w:tab w:val="left" w:pos="720" w14:n="2"/><w:tab w:val="left" w:pos="1440"/></w:tabs>"#,
            |p| {
                p.tabs.remove(0);
            },
            None,
        ),
        // Two, of which one goes.
        (
            r#"<w:jc w:val="center"/><w:jc w:val="center" w14:m="1"/>"#,
            |p| p.align = Align::Right,
            None,
        ),
    ];
    for (from, set, to) in cases {
        let (source, mut doc) = open(&line(from));
        all(&mut doc, set);
        match to {
            Some(to) => {
                check(&source, &doc, &line(from), &line(to));
            }
            None => assert!(patched(&source, &doc, 0).is_err(), "{from}"),
        }
    }
}

/// A fill of the letters, as Word 2010 and later write it.
fn filled(with: &str) -> String {
    format!("<w14:textFill>{with}</w14:textFill>")
}

const RED_FILL: &str = r#"<w14:solidFill><w14:srgbClr w14:val="FF0000"/></w14:solidFill>"#;
const THEME_FILL: &str = r#"<w14:solidFill><w14:schemeClr w14:val="accent2"/></w14:solidFill>"#;
const GRADIENT: &str = r#"<w14:gradFill><w14:gsLst><w14:gs w14:pos="0"><w14:srgbClr w14:val="FF0000"/></w14:gs><w14:gs w14:pos="100000"><w14:srgbClr w14:val="0000FF"/></w14:gs></w14:gsLst><w14:lin w14:ang="0" w14:scaled="0"/></w14:gradFill>"#;

/// Word shows what fills the letters and not their color, so it goes when
/// they get another color. Any other change leaves it.
#[test]
fn a_color_takes_the_place_of_a_fill() {
    let red = r#"<w:color w:val="FF0000"/>"#;
    let green = r#"<w:color w:val="00FF00"/>"#;
    let run = |props: &str, text: &str| match props {
        "" => format!("<w:r><w:t>{text}</w:t></w:r>"),
        _ => format!("<w:r><w:rPr>{props}</w:rPr><w:t>{text}</w:t></w:r>"),
    };
    let line = |runs: &[String]| {
        format!(
            r#"<w:p xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml">{}</w:p>"#,
            runs.concat()
        )
    };
    let glow = r#"<w14:glow w14:rad="63500"><w14:srgbClr w14:val="00FF00"/></w14:glow>"#;
    let nothing = "<w14:noFill/>";
    for fill in [RED_FILL, THEME_FILL, GRADIENT, nothing].map(filled) {
        for color in ["", red] {
            let from = line(&[run(&format!("{color}{glow}{fill}"), "abc")]);
            let (source, opened) = open(&from);
            let set = |range: std::ops::Range<usize>, to: Rgb| {
                let mut doc = opened.clone();
                let at = |offset| Position::new(0, offset);
                let (start, end) = (at(range.start), at(range.end));
                doc.format_chars(StoryId::Main, start, end, |c| c.color = to);
                doc
            };
            let doc = set(0..3, Rgb(0x00FF00));
            let to = line(&[run(&format!("{green}{glow}"), "abc")]);
            let saved = check(&source, &doc, &from, &to);
            check(&source.edited(saved, &doc), &opened, &to, &from);

            // On one letter.
            let own = format!("{color}{glow}{fill}");
            let to = line(&[
                run(&own, "a"),
                run(&format!("{green}{glow}"), "b"),
                run(&own, "c"),
            ]);
            check(&source, &set(1..2, Rgb(0x00FF00)), &from, &to);
            // And back to no color.
            if !color.is_empty() {
                let to = line(&[run(glow, "abc")]);
                check(&source, &set(0..3, Rgb::BLACK), &from, &to);
            }

            let mut bold = opened.clone();
            set_bold(&mut bold, 0, 0..3, true);
            let to = line(&[run(&format!("<w:b/><w:bCs/>{own}"), "abc")]);
            check(&source, &bold, &from, &to);
        }
    }
}

/// A color of its own hides the fill that a style gives the text, so it is
/// always written, black too.
#[test]
fn a_color_is_written_over_the_fill_of_a_style() {
    for fill in [RED_FILL, THEME_FILL, GRADIENT] {
        let style = format!(
            r#"<w:style w:type="paragraph" w:styleId="Filled" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml"><w:name w:val="Filled"/><w:rPr>{}</w:rPr></w:style>"#,
            filled(fill)
        );
        let line = |color: &str| {
            format!(
                r#"<w:p><w:pPr><w:pStyle w:val="Filled"/></w:pPr><w:r><w:rPr><w:b/>{color}</w:rPr><w:t>abc</w:t></w:r></w:p>"#
            )
        };
        let (none, red) = (line(""), line(r#"<w:color w:val="FF0000"/>"#));
        let black = line(r#"<w:color w:val="000000"/>"#);
        for (from, color, to) in [(&none, Rgb(0xFF0000), &red), (&red, Rgb::BLACK, &black)] {
            let (source, mut doc) = open_styled(from, &style);
            let end = Position::new(0, 3);
            doc.format_chars(StoryId::Main, Position::new(0, 0), end, |c| c.color = color);
            check(&source, &doc, from, to);
        }
    }
}

/// A font that only text has is numbered where the text comes. That is not a
/// change of the other text, or of the document's list.
#[test]
fn a_new_font_before_another_that_only_text_has() {
    let run = |font: &str, text: &str| {
        format!(
            r#"<w:p><w:r><w:rPr><w:rFonts w:ascii="{font}" w:hAnsi="{font}" w:cs="{font}"/></w:rPr><w:t>{text}</w:t></w:r></w:p>"#
        )
    };
    let from = paragraph("One") + &run("Zapfino", "Two") + &run("Optima", "Three");
    let (source, opened) = open(&from);
    let mut doc = opened.clone();
    let set = |doc: &mut Document, para: usize, name: &str| {
        let (font, len) = (doc.font_id(name), doc.main.paras[para].len());
        let (start, end) = (Position::new(para, 0), Position::new(para, len));
        doc.format_chars(StoryId::Main, start, end, |c| c.font = font);
    };
    set(&mut doc, 0, "Palatino");
    let to = run("Palatino", "One") + &run("Zapfino", "Two") + &run("Optima", "Three");
    let source = source.edited(check(&source, &doc, &from, &to), &doc);
    // And the next save, when nothing has one of the fonts.
    set(&mut doc, 1, "Didot");
    type_at(&mut doc, 2, 5, "!");
    let last = run("Palatino", "One") + &run("Didot", "Two") + &run("Optima", "Three!");
    let saved = check(&source, &doc, &to, &last);
    let mut undone = opened.clone();
    undone.fonts = doc.fonts.clone();
    check(&source.edited(saved, &doc), &undone, &last, &from);
}

/// A line that a style gives text is turned off by saying so.
#[test]
fn a_line_from_a_style_is_turned_off() {
    let styled = |props: &str| {
        let link = r#"<w:rStyle w:val="Lines"/>"#;
        format!("<w:p><w:r><w:rPr>{link}{props}</w:rPr><w:t>One</w:t></w:r></w:p>")
    };
    let (source, opened) = open_styled(
        &styled(""),
        r#"<w:style w:type="character" w:customStyle="1" w:styleId="Lines"><w:name w:val="Lines"/><w:rPr><w:strike/><w:u w:val="single"/></w:rPr></w:style>"#,
    );
    let look = opened.main.paras[0].chp_of_char(0);
    assert!(look.strike && look.underline != quill_core::Underline::None);
    let mut doc = opened.clone();
    let range = (Position::new(0, 0), Position::new(0, 3));
    doc.format_chars(StoryId::Main, range.0, range.1, |c| {
        (c.strike, c.underline) = (false, quill_core::Underline::None);
    });
    let off = styled(r#"<w:strike w:val="0"/><w:u w:val="none"/>"#);
    let saved = check(&source, &doc, &styled(""), &off);
    check(&source.edited(saved, &doc), &opened, &off, &styled(""));
}

#[test]
fn a_run_with_tabs_is_divided_where_the_look_changes() {
    let body = "<w:p><w:r><w:t>a b</w:t><w:tab/><w:t>c d</w:t></w:r></w:p>";
    let bold = "<w:rPr><w:b/><w:bCs/></w:rPr>";
    for (range, to) in [
        (
            3..5,
            format!(
                "<w:p><w:r><w:t>a b</w:t></w:r><w:r>{bold}<w:tab/><w:t>c</w:t></w:r><w:r><w:t xml:space=\"preserve\"> d</w:t></w:r></w:p>"
            ),
        ),
        (
            4..7,
            format!("<w:p><w:r><w:t>a b</w:t><w:tab/></w:r><w:r>{bold}<w:t>c d</w:t></w:r></w:p>"),
        ),
        (
            2..6,
            format!(
                "<w:p><w:r><w:t xml:space=\"preserve\">a </w:t></w:r><w:r>{bold}<w:t>b</w:t><w:tab/><w:t xml:space=\"preserve\">c </w:t></w:r><w:r><w:t>d</w:t></w:r></w:p>"
            ),
        ),
    ] {
        let (source, opened) = open(body);
        let mut doc = opened.clone();
        set_bold(&mut doc, 0, range, true);
        let saved = check(&source, &doc, body, &to);
        check(&source.edited(saved, &doc), &opened, &to, body);
    }
}

/// A run is divided where it stands, so links and bookmarks hold the text
/// they did. New words in a link stay in it.
#[test]
fn bold_and_italic_reach_into_links_and_over_edges() {
    type Edit = fn(&mut Document);
    let bold = "<w:rPr><w:b/><w:bCs/></w:rPr>";
    let r = |props: &str, text: &str| {
        format!(r#"<w:r>{props}<w:t xml:space="preserve">{text}</w:t></w:r>"#)
    };
    let marked = |runs: [&str; 3]| {
        let (start, end) = (
            r#"<w:bookmarkStart w:id="1" w:name="a"/>"#,
            r#"<w:bookmarkEnd w:id="1"/>"#,
        );
        format!("<w:p>{}{start}{}{end}{}</w:p>", runs[0], runs[1], runs[2])
    };
    let linked = |runs: [&str; 3]| {
        let link = format!(r#"<w:hyperlink w:anchor="a">{}</w:hyperlink>"#, runs[1]);
        format!("<w:p>{}{link}{}</w:p>", runs[0], runs[2])
    };
    let (one, two, three) = (r("", "One "), r("", "two"), r("", " three"));
    let cases: [([String; 3], Edit); 6] = [
        ([one.clone(), r(bold, "two"), three.clone()], |doc| {
            set_bold(doc, 0, 4..7, true)
        }),
        (
            [
                one.clone(),
                r("", "t") + &r(bold, "w") + &r("", "o"),
                three.clone(),
            ],
            |doc| set_bold(doc, 0, 5..6, true),
        ),
        (
            [r(bold, "One "), r(bold, "two"), r(bold, " three")],
            |doc| set_bold(doc, 0, 0..13, true),
        ),
        (
            [
                r("", "O") + &r(bold, "ne "),
                r(bold, "t") + &r("", "wo"),
                three.clone(),
            ],
            |doc| set_bold(doc, 0, 1..5, true),
        ),
        (
            [
                one.clone(),
                r("", "t") + &r(bold, "wo"),
                r(bold, " th") + &r("", "ree"),
            ],
            |doc| set_bold(doc, 0, 5..10, true),
        ),
        // Typed in the middle of it, in bold.
        (
            [
                one.clone(),
                r("", "t") + &r(bold, "x").replace(r#" xml:space="preserve""#, "") + &r("", "wo"),
                three.clone(),
            ],
            |doc| {
                type_at(doc, 0, 5, "x");
                set_bold(doc, 0, 5..6, true);
            },
        ),
    ];
    for (to, edit) in &cases {
        let (was, is) = ([&*one, &two, &three], [&*to[0], &to[1], &to[2]]);
        for (from, to) in [(marked(was), marked(is)), (linked(was), linked(is))] {
            let (source, opened) = open(&from);
            let mut doc = opened.clone();
            edit(&mut doc);
            let saved = check(&source, &doc, &from, &to);
            check(&source.edited(saved, &doc), &opened, &to, &from);
        }
    }
}

/// Bold words typed at the ends of a bookmark or link are not part of it,
/// as other words are not.
#[test]
fn bold_words_typed_beside_a_link_stay_outside() {
    let bold = "<w:rPr><w:b/><w:bCs/></w:rPr>";
    let one = r#"<w:r><w:t xml:space="preserve">One </w:t></w:r>"#;
    let three = r#"<w:r><w:t xml:space="preserve"> three</w:t></w:r>"#;
    let two = "<w:r><w:t>two</w:t></w:r>";
    let new = format!("<w:r>{bold}<w:t>new</w:t></w:r>");
    for (start, end) in [
        (r#"<w:hyperlink w:anchor="a">"#, "</w:hyperlink>"),
        (
            r#"<w:bookmarkStart w:id="1" w:name="a"/>"#,
            r#"<w:bookmarkEnd w:id="1"/>"#,
        ),
    ] {
        let from = format!("<w:p>{one}{start}{two}{end}{three}</w:p>");
        for (at, to) in [
            (4, format!("<w:p>{one}{new}{start}{two}{end}{three}</w:p>")),
            (7, format!("<w:p>{one}{start}{two}{end}{new}{three}</w:p>")),
        ] {
            let (source, opened) = open(&from);
            let mut doc = opened.clone();
            let look = quill_core::CharProps {
                bold: true,
                ..opened.main.paras[0].chp_of_char(0)
            };
            doc.insert_text(StoryId::Main, Position::new(0, at), "new", look);
            let saved = check(&source, &doc, &from, &to);
            check(&source.edited(saved, &doc), &opened, &to, &from);
        }
    }
}

fn split(doc: &mut Document, para: usize, offset: usize) {
    doc.split_paragraph(StoryId::Main, Position::new(para, offset));
}

/// Deletes from one place to another, each a paragraph and an offset.
fn delete_across(doc: &mut Document, from: (usize, usize), to: (usize, usize)) {
    let at = |(para, offset)| Position::new(para, offset);
    doc.delete(StoryId::Main, at(from), at(to));
}

/// Two paragraphs with what Quill does not show: attributes, bookmarks, a
/// link in the document, and an empty paragraph between them.
const PARAS: &str = concat!(
    r#"<w:p w:rsidR="00A1"><w:pPr><w:jc w:val="center"/></w:pPr><w:bookmarkStart w:id="1" w:name="a"/>"#,
    r#"<w:r w:rsidR="00B2"><w:rPr><w:b/></w:rPr><w:t>One two</w:t></w:r><w:bookmarkEnd w:id="1"/></w:p>"#,
    r#"<w:p w:rsidR="00C3"/>"#,
    r#"<w:p w:rsidR="00D4"><w:hyperlink w:anchor="a"><w:r><w:t>three four</w:t></w:r></w:hyperlink></w:p>"#,
);

type Change = fn(&mut Document);

/// Each edit of paragraphs is written so, and undone past a save it gives
/// back the file as it was.
#[test]
fn paragraphs_are_split_joined_added_and_deleted() {
    const BOLD: &str = r#"<w:r><w:rPr><w:b/></w:rPr>"#;
    const CENTER: &str = r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr>"#;
    const TEXT: &str = r#"<w:t xml:space="preserve">"#;
    let one = &PARAS[..PARAS.find(r#"<w:p w:rsidR="00C3"/>"#).unwrap()];
    let cases: [(&str, String, Change); 9] = [
        // Return in the middle, with the bookmark still around both words.
        (
            "One two<",
            format!("One</w:t></w:r></w:p>{CENTER}{BOLD}{TEXT} two<"),
            |doc| split(doc, 0, 3),
        ),
        // In a link: both halves are links to the same place.
        (
            "three four<",
            format!(
                r#"three</w:t></w:r></w:hyperlink></w:p><w:p><w:hyperlink w:anchor="a"><w:r>{TEXT} four<"#
            ),
            |doc| split(doc, 2, 5),
        ),
        // At the end, and typing in the new paragraph.
        (one, format!("{one}{CENTER}</w:p>"), |doc| split(doc, 0, 7)),
        (
            one,
            format!("{one}{CENTER}<w:r>{TEXT}New &amp;</w:t></w:r></w:p>"),
            |doc| {
                split(doc, 0, 7);
                doc.insert_text(
                    StoryId::Main,
                    Position::new(1, 0),
                    "New &",
                    doc.main.paras[1].mark_chp,
                );
            },
        ),
        // Typing in an empty paragraph.
        (
            r#"<w:p w:rsidR="00C3"/>"#,
            format!(r#"<w:p w:rsidR="00C3"><w:r>{TEXT}new</w:t></w:r></w:p>"#),
            |doc| type_at(doc, 1, 0, "new"),
        ),
        // Without the empty paragraph.
        (r#"<w:p w:rsidR="00C3"/>"#, String::new(), |doc| {
            delete_across(doc, (1, 0), (2, 0))
        }),
        // Without the first: its bookmark stays, around nothing.
        (
            one,
            r#"<w:bookmarkStart w:id="1" w:name="a"/><w:bookmarkEnd w:id="1"/>"#.into(),
            |doc| delete_across(doc, (0, 0), (1, 0)),
        ),
        // The first loses its text, and stays.
        ("One two<", "<".into(), |doc| delete(doc, 0, 0, 7)),
        // From inside the first to inside the last, which the rest joins.
        (PARAS, joined(), |doc| delete_across(doc, (0, 3), (2, 5))),
    ];
    for (from, to, edit) in cases {
        let (source, opened) = open(PARAS);
        let mut doc = opened.clone();
        edit(&mut doc);
        let saved = check(&source, &doc, from, &to);
        let saved = source.edited(saved, &doc);
        let back = patched(&saved, &opened, 0).unwrap();
        assert_eq!(main_part(&back), main_part(source.bytes()), "{to}");
        // And back again, as Redo has it.
        let back = saved.edited(back.into_owned(), &doc);
        let again = patched(&back, &doc, 0).unwrap();
        assert_eq!(main_part(&again), main_part(saved.bytes()), "{to}");
    }
}

/// "One" of the first of `PARAS` and " four" of the last in one paragraph,
/// which has the format of the last.
fn joined() -> String {
    concat!(
        r#"<w:p w:rsidR="00A1"><w:bookmarkStart w:id="1" w:name="a"/>"#,
        r#"<w:r w:rsidR="00B2"><w:rPr><w:b/></w:rPr><w:t>One</w:t></w:r><w:bookmarkEnd w:id="1"/>"#,
        r#"<w:hyperlink w:anchor="a"><w:r><w:t xml:space="preserve"> four</w:t></w:r></w:hyperlink></w:p>"#,
    )
    .into()
}

/// Edits in several places at once, some of them of paragraphs.
#[test]
fn edits_of_text_and_paragraphs_are_written_together() {
    let body = ["One", "Two", "Three", "Four", "Five"]
        .map(paragraph)
        .concat();
    let (source, opened) = open(&body);
    let mut doc = opened.clone();
    type_at(&mut doc, 4, 4, "!");
    split(&mut doc, 3, 2);
    delete_across(&mut doc, (1, 0), (2, 0));
    type_at(&mut doc, 0, 0, "Z");
    let split_four = r#">Fo</w:t></w:r></w:p><w:p><w:r><w:t xml:space="preserve">ur<"#;
    let expected = body
        .replace(">One<", ">ZOne<")
        .replace(&paragraph("Two"), "")
        .replace(">Four<", split_four)
        .replace(">Five<", ">Five!<");
    let saved = source.edited(check(&source, &doc, &body, &expected), &doc);
    // Undone but for the first edit.
    let mut doc = opened.clone();
    type_at(&mut doc, 0, 0, "Z");
    let (_, back) = reopen(patched(&saved, &doc, 0).unwrap().into_owned());
    assert_eq!(back.main, doc.main);
}

/// Typing in one of two empty paragraphs leaves the other alone, though it
/// is no different to Quill.
#[test]
fn a_paragraph_like_its_neighbor_is_told_from_it() {
    let marked = r#"<w:p><w:r><w:lastRenderedPageBreak/></w:r></w:p>"#;
    let odd = r#"<w:p><w:customXml w:element="a"/></w:p>"#;
    for other in [marked, odd] {
        let (source, mut doc) = open(&format!("<w:p/>{other}{}", paragraph("End")));
        type_at(&mut doc, 0, 0, "x");
        let typed = r#"<w:p><w:r><w:t xml:space="preserve">x</w:t></w:r></w:p>"#;
        check(&source, &doc, "<w:p/>", typed);
    }
}

/// Text joined to a paragraph of another style keeps its look, with a run's
/// properties written for it if the file has none to copy.
#[test]
fn text_joined_to_another_style_keeps_its_look() {
    let heading =
        r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Top</w:t></w:r></w:p>"#;
    let body = format!("{heading}{}", paragraph("body text"));
    let (source, opened) = open(&body);
    let look = opened.main.paras[0].chp_of_char(0);
    assert_ne!(
        look,
        opened.main.paras[1].chp_of_char(0),
        "the heading looks no different"
    );
    let mut doc = opened.clone();
    delete_across(&mut doc, (0, 3), (1, 0));
    assert_eq!(doc.main.paras[0].chp_of_char(0), look);
    let saved = patched(&source, &doc, 0).unwrap();
    let saved = source.edited(saved.into_owned(), &doc);
    assert_eq!(docx::read(saved.bytes()).unwrap().main, doc.main);
    let back = patched(&saved, &opened, 0).unwrap();
    assert_eq!(main_part(&back), main_part(source.bytes()));

    // Return after a heading, in a file with no other paragraph to copy.
    let (source, mut doc) = open(heading);
    split(&mut doc, 0, 3);
    doc.main.paras[1].pap = doc.styles.get(0).pap.clone();
    doc.main.paras[1].mark_chp = doc.styles.get(0).chp;
    check(&source, &doc, heading, &format!("{heading}<w:p></w:p>"));
}

/// Text beside a table or in the last paragraph of a section.
#[test]
fn paragraphs_that_hold_other_things_apart_stay() {
    let table = r#"<w:tbl><w:tr><w:tc><w:p><w:r><w:t>Cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
    let (source, opened) = open(&format!(
        "{table}{}{table}{}",
        paragraph("Mid"),
        paragraph("End")
    ));
    let mut doc = opened.clone();
    let mid = doc.main.paras.iter().position(|p| p.text == "Mid").unwrap();
    doc.main.paras.remove(mid);
    assert_eq!(refusal(&source, &doc), Uncovered::Paragraphs);
    // One can be added there, by its neighbor.
    let mut doc = opened.clone();
    split(&mut doc, mid, 3);
    check(
        &source,
        &doc,
        &paragraph("Mid"),
        &format!("{}<w:p></w:p>", paragraph("Mid")),
    );

    let section = r#"<w:p><w:pPr><w:sectPr><w:pgSz w:w="12240" w:h="15840"/></w:sectPr></w:pPr><w:r><w:t>Last one</w:t></w:r></w:p>"#;
    let (source, opened) = open(&format!(
        "{}{section}{}",
        paragraph("First"),
        paragraph("Next")
    ));
    for edit in [
        (|doc| split(doc, 1, 4)) as fn(&mut Document),
        |doc| delete_across(doc, (1, 4), (2, 1)),
        |doc| delete_across(doc, (0, 1), (1, 1)),
    ] {
        let mut doc = opened.clone();
        edit(&mut doc);
        assert!(patched(&source, &doc, 0).is_err());
    }
    let mut doc = opened.clone();
    type_at(&mut doc, 1, 4, "ly");
    check(&source, &doc, ">Last one<", ">Lastly one<");
}

/// Properties of a paragraph, what is changed, and what they become.
type Reformat = (&'static str, fn(&mut ParaProps), &'static str);

/// Makes each change to a paragraph of a file with `style` in its `part`,
/// saves, undoes it past the save and does it again.
fn check_formats((part, end, style): (&str, &str, &str), cases: &[Reformat]) {
    for (from, change, to) in cases {
        let of =
            |props: &str| format!(r#"<w:p w:rsidR="00A1">{props}<w:r><w:t>One</w:t></w:r></w:p>"#);
        let body = format!("{}{}", of(from), paragraph("Two"));
        let (source, opened) = open_with(&body, part, end, style);
        let mut doc = opened.clone();
        change(&mut doc.main.paras[0].pap);
        assert!(doc.main.paras[0].pap != opened.main.paras[0].pap, "{from}");
        let saved = check(&source, &doc, &of(from), &of(to));
        let saved = source.edited(saved, &doc);
        let back = patched(&saved, &opened, 0).unwrap();
        assert_eq!(main_part(&back), main_part(source.bytes()), "{to}");
        let back = saved.edited(back.into_owned(), &doc);
        let again = patched(&back, &doc, 0).unwrap();
        assert_eq!(main_part(&again), main_part(saved.bytes()), "{to}");
    }
}

const STYLES: &str = "word/styles.xml";

#[test]
fn alignment_indents_and_spacing_change_only_their_attributes() {
    let cases: &[Reformat] = &[
        (
            "",
            |p| p.align = Align::Center,
            r#"<w:pPr><w:jc w:val="center"/></w:pPr>"#,
        ),
        (
            r#"<w:pPr><w:jc w:val="center"/></w:pPr>"#,
            |p| p.align = Align::Left,
            "",
        ),
        // In its place among the others, which stay as they are.
        (
            r#"<w:pPr><w:keepNext/><w:spacing w:after="60"/><w:outlineLvl w:val="2"/><w:rPr><w:b/></w:rPr></w:pPr>"#,
            |p| p.align = Align::Justify,
            r#"<w:pPr><w:keepNext/><w:spacing w:after="60"/><w:jc w:val="both"/><w:outlineLvl w:val="2"/><w:rPr><w:b/></w:rPr></w:pPr>"#,
        ),
        // Text spread over the line shows as justified.
        (
            r#"<w:pPr><w:jc w:val="distribute"/></w:pPr>"#,
            |p| p.align = Align::Right,
            r#"<w:pPr><w:jc w:val="right"/></w:pPr>"#,
        ),
        (
            r#"<w:pPr><w:ind w:left="720" w:right="360" w:x="1"/></w:pPr>"#,
            |p| p.left = 1440,
            r#"<w:pPr><w:ind w:left="1440" w:right="360" w:x="1"/></w:pPr>"#,
        ),
        (
            r#"<w:pPr><w:ind w:start="720" w:end="360" w:hanging="360"/></w:pPr>"#,
            |p| (p.left, p.right, p.first) = (1440, 0, 200),
            r#"<w:pPr><w:ind w:start="1440" w:firstLine="200"/></w:pPr>"#,
        ),
        // Word would go by the characters. They count from the first line,
        // so that is a length now too.
        (
            r#"<w:pPr><w:ind w:leftChars="300" w:left="720" w:firstLineChars="100" w:firstLine="240"/></w:pPr>"#,
            |p| p.left = 500,
            r#"<w:pPr><w:ind w:left="500" w:firstLine="240"/></w:pPr>"#,
        ),
        (
            r#"<w:pPr><w:spacing w:beforeLines="50" w:before="120" w:after="60" w:line="360"/></w:pPr>"#,
            |p| (p.before, p.line) = (240, LineSpacing::Exactly(300)),
            r#"<w:pPr><w:spacing w:before="240" w:after="60" w:line="300" w:lineRule="exact"/></w:pPr>"#,
        ),
        (
            r#"<w:pPr><w:spacing w:before="100" w:beforeAutospacing="1"/></w:pPr>"#,
            |p| p.before = 40,
            r#"<w:pPr><w:spacing w:before="40"/></w:pPr>"#,
        ),
        (
            r#"<w:pPr><w:spacing w:after="100"/></w:pPr>"#,
            |p| p.set_auto_after(true),
            r#"<w:pPr><w:spacing w:after="280" w:afterAutospacing="1"/></w:pPr>"#,
        ),
        (
            r#"<w:pPr><w:pBdr/></w:pPr>"#,
            |p| p.contextual_spacing = true,
            r#"<w:pPr><w:pBdr/><w:contextualSpacing/></w:pPr>"#,
        ),
    ];
    check_formats((STYLES, "</w:styles>", ""), cases);
}

#[test]
fn formats_go_over_those_of_a_style() {
    const STYLE: &str = r#"<w:style w:type="paragraph" w:styleId="Own"><w:name w:val="Own"/><w:pPr><w:spacing w:before="100" w:beforeAutospacing="1"/><w:ind w:left="720"/><w:contextualSpacing/><w:jc w:val="right"/></w:pPr></w:style>"#;
    let cases: &[Reformat] = &[
        (
            r#"<w:pPr><w:pStyle w:val="Own"/></w:pPr>"#,
            |p| {
                (p.align, p.left, p.before) = (Align::Left, 0, 0);
                p.contextual_spacing = false;
            },
            r#"<w:pPr><w:pStyle w:val="Own"/><w:spacing w:before="0" w:beforeAutospacing="0"/><w:ind w:left="0"/><w:contextualSpacing w:val="0"/><w:jc w:val="left"/></w:pPr>"#,
        ),
        // As the style has it, it goes without its own.
        (
            r#"<w:pPr><w:pStyle w:val="Own"/><w:ind w:left="0" w:right="60"/><w:jc w:val="left"/></w:pPr>"#,
            |p| (p.align, p.left) = (Align::Right, 720),
            r#"<w:pPr><w:pStyle w:val="Own"/><w:ind w:right="60"/></w:pPr>"#,
        ),
    ];
    check_formats((STYLES, "</w:styles>", STYLE), cases);
}

/// Word goes by the characters and lines of a style even over a length in
/// the paragraph, unless that says there are none.
#[test]
fn a_length_ends_the_characters_and_lines_of_a_style() {
    const STYLE: &str = r#"<w:style w:type="paragraph" w:styleId="Own"><w:name w:val="Own"/><w:pPr><w:spacing w:beforeLines="100" w:before="312"/><w:ind w:leftChars="400" w:left="840"/></w:pPr></w:style>"#;
    let cases: &[Reformat] = &[
        (
            r#"<w:pPr><w:pStyle w:val="Own"/></w:pPr>"#,
            |p| (p.left, p.before) = (720, 240),
            r#"<w:pPr><w:pStyle w:val="Own"/><w:spacing w:before="240" w:beforeLines="0"/><w:ind w:left="720" w:leftChars="0" w:firstLine="0" w:firstLineChars="0" w:hangingChars="0"/></w:pPr>"#,
        ),
        (
            r#"<w:pPr><w:pStyle w:val="Own"/><w:ind w:left="720" w:leftChars="0" w:firstLine="0"/></w:pPr>"#,
            |p| p.left = 840,
            r#"<w:pPr><w:pStyle w:val="Own"/></w:pPr>"#,
        ),
    ];
    check_formats((STYLES, "</w:styles>", STYLE), cases);
}

/// Edits of text and paragraphs together with their format.
#[test]
fn formats_are_written_with_other_edits() {
    const TEXT: &str = r#"<w:t xml:space="preserve">"#;
    const RIGHT: &str = r#"<w:pPr><w:jc w:val="right"/></w:pPr>"#;
    let cases: [(&str, String, Change); 7] = [
        // An empty paragraph that is one tag, with and without text.
        (
            r#"<w:p w:rsidR="00C3"/>"#,
            format!(r#"<w:p w:rsidR="00C3">{RIGHT}</w:p>"#),
            |doc| doc.main.paras[1].pap.align = Align::Right,
        ),
        (
            r#"<w:p w:rsidR="00C3"/>"#,
            format!(r#"<w:p w:rsidR="00C3">{RIGHT}<w:r>{TEXT}new</w:t></w:r></w:p>"#),
            |doc| {
                type_at(doc, 1, 0, "new");
                doc.main.paras[1].pap.align = Align::Right;
            },
        ),
        // Return, and then either half.
        (
            "One two<",
            format!(r#"One</w:t></w:r></w:p><w:p>{RIGHT}<w:r><w:rPr><w:b/></w:rPr>{TEXT} two<"#),
            |doc| {
                split(doc, 0, 3);
                doc.main.paras[1].pap.align = Align::Right;
            },
        ),
        (
            r#"<w:jc w:val="center"/></w:pPr><w:bookmarkStart w:id="1" w:name="a"/><w:r w:rsidR="00B2"><w:rPr><w:b/></w:rPr><w:t>One two<"#,
            format!(
                r#"<w:jc w:val="right"/></w:pPr><w:bookmarkStart w:id="1" w:name="a"/><w:r w:rsidR="00B2"><w:rPr><w:b/></w:rPr><w:t>One</w:t></w:r></w:p><w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:b/></w:rPr>{TEXT} two<"#
            ),
            |doc| {
                split(doc, 0, 3);
                doc.main.paras[0].pap.align = Align::Right;
            },
        ),
        // Return in the empty one, which stays the first of the two.
        (
            r#"<w:p w:rsidR="00C3"/>"#,
            format!(r#"<w:p w:rsidR="00C3">{RIGHT}</w:p><w:p></w:p>"#),
            |doc| {
                split(doc, 1, 0);
                doc.main.paras[1].pap.align = Align::Right;
            },
        ),
        (
            r#"<w:p w:rsidR="00C3"/>"#,
            format!(r#"<w:p w:rsidR="00C3"/><w:p>{RIGHT}</w:p>"#),
            |doc| {
                split(doc, 1, 0);
                doc.main.paras[2].pap.align = Align::Right;
            },
        ),
        // Bold as well, with the look of the mark in the same properties.
        (
            r#"<w:hyperlink w:anchor="a"><w:r><w:t>three"#,
            r#"<w:pPr><w:jc w:val="right"/><w:rPr><w:b/><w:bCs/></w:rPr></w:pPr><w:hyperlink w:anchor="a"><w:r><w:rPr><w:b/><w:bCs/></w:rPr><w:t>three"#.into(),
            |doc| {
                let len = doc.main.paras[2].len();
                set_bold(doc, 2, 0..len, true);
                doc.main.paras[2].mark_chp.bold = true;
                doc.main.paras[2].mark_chp.direct_format =
                    doc.main.paras[2].chp_of_char(0).direct_format;
                doc.main.paras[2].pap.align = Align::Right;
            },
        ),
    ];
    for (from, to, edit) in cases {
        let (source, opened) = open(PARAS);
        let mut doc = opened.clone();
        edit(&mut doc);
        let saved = check(&source, &doc, from, &to);
        let saved = source.edited(saved, &doc);
        let back = patched(&saved, &opened, 0).unwrap();
        assert_eq!(main_part(&back), main_part(source.bytes()), "{to}");
    }
}

/// The last paragraph of a section keeps the settings of that.
#[test]
fn the_last_of_a_section_can_be_aligned() {
    let section = r#"<w:p><w:pPr>|<w:sectPr><w:pgSz w:w="12240" w:h="15840"/></w:sectPr></w:pPr><w:r><w:t>End</w:t></w:r></w:p>"#;
    let (from, to) = (section.replace('|', ""), r#"<w:jc w:val="center"/>"#);
    let (source, mut doc) = open(&format!("{from}{}", paragraph("Next")));
    doc.main.paras[0].pap.align = Align::Center;
    check(&source, &doc, &from, &section.replace('|', to));
}

/// Return at the start of the last paragraph of a section puts one before it,
/// and either can have a new format.
#[test]
fn a_paragraph_before_the_last_of_a_section_can_be_aligned() {
    const RIGHT: &str = r#"<w:jc w:val="right"/>"#;
    let last = |more: &str| {
        format!(
            r#"<w:p w:rsidR="00A1"><w:pPr>{more}<w:sectPr><w:pgSz w:w="12240" w:h="15840"/></w:sectPr></w:pPr></w:p>"#
        )
    };
    let plain = format!("<w:p><w:pPr>{RIGHT}</w:pPr></w:p>{}", last(""));
    let own = format!("<w:p></w:p>{}", last(RIGHT));
    for (n, to) in [(1, plain), (2, own)] {
        let body = format!("{}{}{}", paragraph("One"), last(""), paragraph("Next"));
        let (source, mut doc) = open(&body);
        split(&mut doc, 1, 0);
        doc.main.paras[n].pap.align = Align::Right;
        check(&source, &doc, &last(""), &to);
    }
}

/// What another program can have for a tab stop, a border and shading.
const TABBED: &str = concat!(
    r#"<w:pPr><w:keepLines/><w:pBdr><w:top w:val="wave" w:sz="6" w:space="1" w:color="FF0000" w:themeColor="accent1"/>"#,
    r#"</w:pBdr><w:tabs><w:tab w:val="left" w:pos="720" x:id="7"/><w:tab w:val="num" w:pos="1440"/></w:tabs>"#,
    r#"<w:suppressAutoHyphens/></w:pPr>"#,
);

/// Each of these is an element of its own, and the others stay.
#[test]
fn tabs_borders_shading_and_breaks_change_only_their_elements() {
    let at = |pos| quill_core::props::TabStop {
        pos,
        align: quill_core::props::TabAlign::Right,
        leader: quill_core::props::TabLeader::Dots,
        on: '.',
    };
    let own =
        |props: &str| format!(r#"<w:p w:rsidR="00A1">{props}<w:r><w:t>One</w:t></w:r></w:p>"#);
    let tabbed = TABBED.replace(r#" x:id="7""#, "");
    type Case<'a> = (&'a str, &'a dyn Fn(&mut ParaProps), String);
    let cases: [Case; 6] = [
        (
            "",
            &|p| (p.keep_with_next, p.page_break_before) = (true, true),
            "<w:pPr><w:keepNext/><w:pageBreakBefore/></w:pPr>".into(),
        ),
        (
            "<w:pPr><w:keepNext/><w:pageBreakBefore/></w:pPr>",
            &|p| (p.keep_with_next, p.page_break_before) = (false, false),
            String::new(),
        ),
        (
            &tabbed,
            &|p| p.tabs.push(at(2880)),
            tabbed.replace(
                "</w:tabs>",
                r#"<w:tab w:val="right" w:leader="dot" w:pos="2880"/></w:tabs>"#,
            ),
        ),
        (
            &tabbed,
            &|p| p.keep_together = false,
            tabbed.replace("<w:keepLines/>", ""),
        ),
        (
            &tabbed,
            &|p| p.shading_color = Some(Rgb(0x00_FFEE00)),
            tabbed.replace(
                "<w:tabs>",
                r#"<w:shd w:val="clear" w:color="auto" w:fill="FFEE00"/><w:tabs>"#,
            ),
        ),
        (
            "<w:pPr><w:tabs><w:tab w:val=\"left\" w:pos=\"720\"/></w:tabs></w:pPr>",
            &|p| p.tabs.clear(),
            String::new(),
        ),
    ];
    for (from, change, to) in cases {
        let body = format!("{}{}", own(from), paragraph("Two"));
        let (source, opened) = open(&body);
        let mut doc = opened.clone();
        change(&mut doc.main.paras[0].pap);
        let saved = check(&source, &doc, &own(from), &own(&to));
        let saved = source.edited(saved, &doc);
        let back = patched(&saved, &opened, 0).unwrap();
        assert_eq!(main_part(&back), main_part(source.bytes()), "{to}");
    }
}

/// A style of the file's own given to paragraphs with direct formatting, a bookmark and what Quill does not show in the paragraph.
#[test]
fn paragraphs_get_styles_that_the_file_has() {
    const HEAD: &str = concat!(
        r#"<w:style w:type="paragraph" w:styleId="Kop1"><w:name w:val="Chapter"/>"#,
        r#"<w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:pPr><w:keepNext/><w:spacing w:before="240"/></w:pPr>"#,
        r#"<w:rPr><w:b/><w:sz w:val="32"/></w:rPr></w:style>"#,
    );
    let one = |props: &str, run: &str| {
        format!(
            r#"<w:p w:rsidR="00A1">{props}<w:bookmarkStart w:id="1" w:name="a"/><w:r>{run}<w:t>One</w:t></w:r><w:bookmarkEnd w:id="1"/></w:p>"#
        )
    };
    let body = |props: &str, run: &str| format!("{}{}", one(props, run), paragraph("Two"));
    let head = r#"<w:pPr><w:pStyle w:val="Kop1"/></w:pPr>"#;
    let kept = r#"<w:pPr><w:pStyle w:val="Kop1"/><w:divId w:val="5"/></w:pPr>"#;
    let cases = [
        ("", "", head, ""),
        // The style has the format of the paragraph from then on, and text
        // that was made to look otherwise stays so.
        (
            r#"<w:pPr><w:spacing w:before="60"/><w:mirrorIndents/><w:jc w:val="center"/><w:divId w:val="5"/></w:pPr>"#,
            "<w:rPr><w:i/></w:rPr>",
            kept,
            "<w:rPr><w:i/></w:rPr>",
        ),
    ];
    for (props, run, styled, now) in cases {
        let (source, opened) = open_styled(&body(props, run), HEAD);
        let named = |style: &quill_core::Style| style.name == "Chapter";
        let chapter = opened.styles.styles.iter().position(named).unwrap() as u16;
        let mut doc = opened.clone();
        doc.apply_style(StoryId::Main, 0, 0, chapter);
        let saved = check(&source, &doc, &one(props, run), &one(styled, now));
        // And back, past the save and by hand.
        let edited = source.edited(saved, &doc);
        let back = patched(&edited, &opened, 0).unwrap();
        assert!(all_parts(&back) == all_parts(source.bytes()), "{props}");
        doc.apply_style(StoryId::Main, 0, 0, 0);
        let plain = patched(&edited, &doc, 0).unwrap();
        assert!(!main_part(&plain).contains("Kop1"));
    }
}

fn all_parts(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let zip = zip::Archive::open(bytes).unwrap();
    let part = |name: &str| (name.to_string(), zip.read(name).unwrap().unwrap());
    zip.names().map(part).collect()
}

const HEADING_9: u16 = 9;

/// A style of Quill's that the file does not have comes with the first text
/// in it, and goes with an Undo of that.
#[test]
fn a_style_is_added_to_the_file_and_taken_back() {
    let (source, opened) = open(fixtures::PLAIN);
    let styles = |bytes: &[u8]| {
        let parts = all_parts(bytes);
        let part = parts.iter().find(|(name, _)| name == STYLES).unwrap();
        String::from_utf8(part.1.clone()).unwrap()
    };
    let before = styles(source.bytes());
    // The fixture is one of Quill's own with all of them: take this one out.
    let start = before
        .find(r#"<w:style w:type="paragraph" w:styleId="Heading9">"#)
        .unwrap();
    let end = start + before[start..].find("</w:style>").unwrap() + "</w:style>".len();
    let less = format!("{}{}", &before[..start], &before[end..]);
    let zip = zip::Archive::open(source.bytes()).unwrap();
    let mut out = zip::Writer::new(0);
    for name in zip.names() {
        let data = zip.read(name).unwrap().unwrap();
        out.add(
            name,
            if name == STYLES {
                less.as_bytes()
            } else {
                &data
            },
        );
    }
    drop(opened);
    let (source, opened) = reopen(out.finish());
    let mut doc = opened.clone();
    doc.apply_style(StoryId::Main, 0, 0, HEADING_9);
    let saved = patched(&source, &doc, 0).unwrap().into_owned();
    assert!(main_part(&saved).contains(r#"<w:pStyle w:val="Heading9"/>"#));
    let now = styles(&saved);
    let end = less.rfind("</w:styles>").unwrap();
    assert!(now.starts_with(&less[..end]) && now.ends_with(&less[end..]));
    assert_eq!(now.matches(r#"w:styleId="Heading9""#).count(), 1);
    let edited = source.edited(saved.clone(), &doc);
    let back = patched(&edited, &opened, 0).unwrap().into_owned();
    assert!(all_parts(&back) == all_parts(source.bytes()));
    // Redo brings the style back too.
    let undone = edited.edited(back, &opened);
    assert!(all_parts(&patched(&undone, &doc, 0).unwrap()) == all_parts(&saved));
}

/// Character styles on part of a run, on new text, and off again.
#[test]
fn text_gets_and_loses_character_styles() {
    const STRONG: &str = concat!(
        r#"<w:style w:type="character" w:styleId="Fett"><w:name w:val="Strong"/>"#,
        r#"<w:rPr><w:b/><w:color w:val="112233"/></w:rPr></w:style>"#,
    );
    let one = |runs: &str| format!("<w:p>{runs}</w:p>");
    let given = r#"<w:r w:rsidR="00B2"><w:rPr><w:i/></w:rPr><w:t>One two</w:t></w:r>"#;
    let (source, opened) = open_styled(&one(given), STRONG);
    let strong = opened
        .styles
        .characters
        .iter()
        .position(|c| c.name == "Strong");
    let strong = strong.unwrap() as u16 + 1;
    let at = |offset| Position::new(0, offset);
    let mut doc = opened.clone();
    doc.apply_character_style(StoryId::Main, at(0), at(3), strong);
    let styled = concat!(
        r#"<w:r w:rsidR="00B2"><w:rPr><w:rStyle w:val="Fett"/><w:i/></w:rPr><w:t>One</w:t></w:r>"#,
        r#"<w:r w:rsidR="00B2"><w:rPr><w:i/></w:rPr><w:t xml:space="preserve"> two</w:t></w:r>"#,
    );
    let saved = check(&source, &doc, given, styled);
    let edited = source.edited(saved, &doc);
    let back = patched(&edited, &opened, 0).unwrap();
    assert!(all_parts(&back) == all_parts(source.bytes()));
    // Typed in the style, then without it.
    type_at(&mut doc, 0, 3, "!");
    let typed = patched(&edited, &doc, 0).unwrap();
    assert!(main_part(&typed).contains("<w:t>One!</w:t>"));
    doc.apply_character_style(StoryId::Main, at(0), at(8), 0);
    let plain = patched(&edited, &doc, 0).unwrap();
    assert!(!main_part(&plain).contains("Fett"));
}

/// One half of a paragraph divided in two is put in another style, which
/// needs the words in their places first.
#[test]
fn half_of_a_divided_paragraph_gets_a_style() {
    let given = paragraph("One two");
    for half in [0, 1] {
        let (source, opened) = open(&given);
        let mut doc = opened.clone();
        split(&mut doc, 0, 3);
        doc.apply_style(StoryId::Main, half, half, 1);
        let saved = patched(&source, &doc, 0).unwrap().into_owned();
        let (before, after) = main_part(&saved).split_once(" two").map_or_else(
            || panic!("the words are there"),
            |(a, b)| (a.to_string(), b.to_string()),
        );
        assert_eq!(before.matches("Heading1").count(), 1);
        assert!(!after.contains("Heading1"));
        let first = before.find("Heading1").unwrap() < before.find("One").unwrap();
        assert_eq!(first, half == 0);
        let edited = source.edited(saved, &doc);
        let back = patched(&edited, &opened, 0).unwrap();
        assert!(all_parts(&back) == all_parts(source.bytes()));
    }
}

const NUMBERING: &str = "word/numbering.xml";

/// A file with a list that Quill does not know all of, in this body.
fn open_listed(body: &str) -> (DocxSource, Document) {
    let level = |text: &str| {
        format!(
            r#"<w:lvl w:ilvl="0" w:tplc="1234"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="{text}"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl>"#
        )
    };
    let lists = format!(
        r#"<w:numbering {}><w:abstractNum w:abstractNumId="4" x:id="7">{}</w:abstractNum><w:abstractNum w:abstractNumId="9">{}</w:abstractNum><w:num w:numId="3"><w:abstractNumId w:val="9"/></w:num><w:num w:numId="12"><w:abstractNumId w:val="4"/></w:num><w:numIdMacAtCleanup w:val="5"/></w:numbering>"#,
        concat!(
            r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" "#,
            r#"xmlns:x="urn:x""#
        ),
        level("%1)"),
        level("%1."),
    );
    let (source, _) = open(body);
    let zip = zip::Archive::open(source.bytes()).unwrap();
    let mut out = zip::Writer::new(0);
    for name in zip.names().filter(|name| *name != NUMBERING) {
        let text = String::from_utf8(zip.read(name).unwrap().unwrap()).unwrap();
        let text = match name {
            "[Content_Types].xml" if !text.contains(NUMBERING) => text.replace(
                "</Types>",
                r#"<Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/></Types>"#,
            ),
            "word/_rels/document.xml.rels" if !text.contains("numbering.xml") => text.replace(
                "</Relationships>",
                r#"<Relationship Id="rL" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/></Relationships>"#,
            ),
            _ => text,
        };
        out.add(name, text.as_bytes());
    }
    out.add(NUMBERING, lists.as_bytes());
    reopen(out.finish())
}

fn part(bytes: &[u8], name: &str) -> Option<String> {
    let zip = zip::Archive::open(bytes).unwrap();
    Some(String::from_utf8(zip.read(name).unwrap()?).unwrap())
}

fn item(list: &str, text: &str) -> String {
    format!(
        r#"<w:p w:rsidR="00A1"><w:pPr><w:pStyle w:val="ListParagraph"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="{list}"/></w:numPr><w:divId w:val="5"/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
    )
}

/// A paragraph joins the list above it by the number the file has for that,
/// and leaves it again. The lists themselves stay as they are.
#[test]
fn paragraphs_join_and_leave_the_lists_of_the_file() {
    let body = |last: &str| format!("{}{}{last}", item("12", "One"), item("3", "Two"));
    let (source, opened) = open_listed(&body(&paragraph("Three")));
    let mut doc = opened.clone();
    doc.toggle_list(StoryId::Main, 2, 2, false);
    let joined = concat!(
        r#"<w:p><w:pPr><w:pStyle w:val="ListParagraph"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="3"/></w:numPr></w:pPr>"#,
        r#"<w:r><w:t>Three</w:t></w:r></w:p>"#,
    );
    let saved = check(&source, &doc, &paragraph("Three"), joined);
    let edited = source.edited(saved, &doc);
    let back = patched(&edited, &opened, 0).unwrap();
    assert!(all_parts(&back) == all_parts(source.bytes()));
    // By hand, and all of the others too.
    doc.toggle_list(StoryId::Main, 0, 2, false);
    let saved = patched(&edited, &doc, 0).unwrap();
    assert!(!main_part(&saved).contains("numPr"));
    assert_eq!(
        main_part(&saved).matches(r#"<w:divId w:val="5"/>"#).count(),
        2
    );
    assert_eq!(part(&saved, NUMBERING), part(source.bytes(), NUMBERING));
}

/// The numbers of lists are found however they are spelled, also that of one
/// that is not there, which a paragraph names here.
#[test]
fn new_lists_get_numbers_that_are_not_taken() {
    let body = item("12", "One") + &paragraph("Two");
    let (source, _) = open_listed(&body);
    let zip = zip::Archive::open(source.bytes()).unwrap();
    let mut out = zip::Writer::new(0);
    for name in zip.names() {
        let mut data = zip.read(name).unwrap().unwrap();
        if name == NUMBERING {
            let xml = String::from_utf8(data).unwrap();
            let spelled = xml
                .replace(r#"w:abstractNumId="4""#, "w:abstractNumId = '&#52;0'")
                .replace(
                    r#"<w:abstractNumId w:val="4"/>"#,
                    "<w:abstractNumId w:val\n='40'/>",
                )
                .replace(r#"<w:num w:numId="12""#, "<w:num w:numId = '12'");
            assert_ne!(spelled, xml);
            data = spelled.into_bytes();
        } else if name == "word/document.xml" {
            let xml = String::from_utf8(data).unwrap();
            let gone = "<w:p><w:pPr><w:numPr><w:numId w:val = '30'/></w:numPr></w:pPr></w:p>";
            data = xml
                .replace("<w:body>", &format!("<w:body>{gone}"))
                .into_bytes();
        }
        out.add(name, &data);
    }
    let (source, mut doc) = reopen(out.finish());
    doc.toggle_list(StoryId::Main, 2, 2, true);
    let saved = patched(&source, &doc, 0).unwrap().into_owned();
    let now = part(&saved, NUMBERING).unwrap();
    assert!(
        now.contains(r#"<w:num w:numId="31"><w:abstractNumId w:val="41"/></w:num>"#),
        "{now}"
    );
    assert!(now.contains(r#"<w:abstractNum w:abstractNumId="41""#));
    let (source, mut doc) = reopen(saved);
    type_at(&mut doc, 2, 0, "Again ");
    assert!(patched(&source, &doc, 0).is_ok());
}

/// A new list goes after those of the file, under numbers that nothing has.
#[test]
fn new_lists_are_added_to_those_of_the_file() {
    let body = format!(
        "{}{}{}",
        item("12", "One"),
        item("12", "Two"),
        paragraph("Three")
    );
    let (source, opened) = open_listed(&body);
    let before = part(source.bytes(), NUMBERING).unwrap();
    // The second item starts again, on the same definition.
    let mut doc = opened.clone();
    doc.restart_numbering(StoryId::Main, 1, Some(5));
    let saved = patched(&source, &doc, 0).unwrap().into_owned();
    let main = main_part(source.bytes()).replace(&item("12", "Two"), &item("13", "Two"));
    assert_eq!(main_part(&saved), main);
    let now = part(&saved, NUMBERING).unwrap();
    let added = r#"<w:num w:numId="13"><w:abstractNumId w:val="4"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="5"/></w:lvlOverride></w:num>"#;
    let end = "<w:numIdMacAtCleanup";
    assert_eq!(now, before.replace(end, &format!("{added}{end}")));
    // A bulleted list in a later save has a definition of its own.
    let edited = source.edited(saved.clone(), &doc);
    doc.toggle_list(StoryId::Main, 2, 2, true);
    let more = patched(&edited, &doc, 0).unwrap().into_owned();
    let last = part(&more, NUMBERING).unwrap();
    assert_eq!(last.matches("<w:abstractNum ").count(), 3);
    assert!(
        last.contains(r#"<w:num w:numId="14"><w:abstractNumId w:val="10"/></w:num><w:numIdMac"#)
    );
    assert!(last.contains(r#"</w:abstractNum><w:num w:numId="3">"#));
    // Undo of both, one save at a time or at once.
    let edited = edited.edited(more, &doc);
    let back = patched(&edited, &opened, 0).unwrap();
    assert!(all_parts(&back) == all_parts(source.bytes()));
}

/// Another look for a list leaves the one the file has, for what else is on
/// it, and puts the paragraphs in one that looks so.
#[test]
fn a_changed_list_is_a_new_one_in_the_file() {
    let body = format!("{}{}", item("12", "One"), item("12", "Two"));
    let (source, opened) = open_listed(&body);
    let mut doc = opened.clone();
    let mut look = quill_core::numbering::ListDefinition::standard(false);
    look.levels[0].text = "(%1)".into();
    doc.apply_list_look(StoryId::Main, 0, 0, Some(look), true);
    let saved = patched(&source, &doc, 0).unwrap().into_owned();
    let (before, now) = (part(source.bytes(), NUMBERING), part(&saved, NUMBERING));
    let at = before.as_ref().unwrap().find("<w:num ").unwrap();
    assert!(now.unwrap().starts_with(&before.unwrap()[..at]));
    assert_eq!(
        main_part(&saved)
            .matches(r#"<w:numId w:val="13"/>"#)
            .count(),
        2
    );
}

/// A file without lists gets a part for them, which goes with an Undo.
#[test]
fn the_first_list_of_a_file_brings_its_part() {
    let (source, opened) = open(fixtures::PLAIN);
    assert_eq!(part(source.bytes(), NUMBERING), None);
    let mut doc = opened.clone();
    doc.toggle_list(StoryId::Main, 0, 0, true);
    let saved = patched(&source, &doc, 0).unwrap().into_owned();
    assert!(part(&saved, NUMBERING).unwrap().contains("<w:abstractNum "));
    let types = part(&saved, "[Content_Types].xml").unwrap();
    assert_eq!(types.matches("/word/numbering.xml").count(), 1);
    let edited = source.edited(saved.clone(), &doc);
    let back = patched(&edited, &opened, 0).unwrap().into_owned();
    assert!(all_parts(&back) == all_parts(source.bytes()));
    let undone = edited.edited(back, &opened);
    assert!(all_parts(&patched(&undone, &doc, 0).unwrap()) == all_parts(&saved));
}

/// After an Undo another list can have the number the first had in the
/// window. The file still tells them apart.
#[test]
fn a_list_made_after_an_undo_is_not_the_one_before() {
    let (source, opened) = open(&format!("{}{}", paragraph("One"), paragraph("Two")));
    let mut first = opened.clone();
    first.toggle_list(StoryId::Main, 0, 0, true);
    let saved = patched(&source, &first, 0).unwrap().into_owned();
    let source = source.edited(saved, &first);
    let mut second = opened.clone();
    second.toggle_list(StoryId::Main, 0, 0, false);
    second.toggle_list(StoryId::Main, 1, 1, true);
    let saved = patched(&source, &second, 0).unwrap();
    let back = quill_formats::docx::read(&saved).unwrap();
    let bullets: Vec<bool> = back
        .main
        .paras
        .iter()
        .map(|p| back.is_bulleted(p.pap.list.unwrap()))
        .collect();
    assert_eq!(bullets, [false, true]);
}

/// A cell with these paragraphs, and what Quill does not know of.
fn cell(paragraphs: &str) -> String {
    format!(
        r#"<w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/><w:noWrap/></w:tcPr>{paragraphs}</w:tc>"#
    )
}

/// A table with these rows of cells, in the style "T".
fn table(rows: &[&[String]]) -> String {
    let rows = rows.iter().map(|cells| {
        let cells = cells.concat();
        format!(r#"<w:tr w:rsidR="00A1"><w:trPr><w:cantSplit/></w:trPr>{cells}</w:tr>"#)
    });
    format!(
        r#"<w:tbl><w:tblPr><w:tblStyle w:val="T"/><w:tblLook w:val="04A0"/></w:tblPr><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid>{}</w:tbl>"#,
        rows.collect::<String>()
    )
}

/// The place of the paragraph with this text.
fn at(doc: &Document, text: &str) -> usize {
    let mut paras = doc.main.paras.iter();
    paras.position(|para| para.text == text).unwrap()
}

/// Typing, Return and Backspace in cells change those and nothing else.
#[test]
fn text_is_edited_in_the_cells_of_a_table() {
    let of = |first: &str, last: &str| {
        let rows = [
            [cell(first), cell(&paragraph("B1"))],
            [cell("<w:p/>"), cell(last)],
        ];
        format!("{}{}", table(&[&rows[0], &rows[1]]), paragraph("After"))
    };
    let (one, two) = (paragraph("A1"), paragraph("B2"));
    let (source, opened) = open(&of(&one, &two));
    type Edit = fn(&mut Document);
    let cases: [(Edit, String, String); 6] = [
        (|doc| type_at(doc, 0, 2, "!"), paragraph("A1!"), two.clone()),
        // The mark of a cell's last paragraph stays its last.
        (
            |doc| split(doc, 0, 1),
            paragraph("A") + &paragraph("1").replace("<w:t>", r#"<w:t xml:space="preserve">"#),
            two.clone(),
        ),
        (
            |doc| {
                let last = at(doc, "B2");
                split(doc, last, 2);
                type_at(doc, last + 1, 0, "more");
            },
            one.clone(),
            two.clone() + r#"<w:p><w:r><w:t xml:space="preserve">more</w:t></w:r></w:p>"#,
        ),
        // Cells next to each other, and text gone from one.
        (
            |doc| {
                delete(doc, 0, 0, 2);
                let last = at(doc, "B2");
                type_at(doc, last, 0, "to ");
            },
            paragraph(""),
            paragraph("to B2"),
        ),
        (
            |doc| {
                doc.main.paras[0].pap.align = Align::Center;
                let last = at(doc, "B2");
                doc.main.paras[last].pap.align = Align::Right;
            },
            one.replace("<w:p>", r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr>"#),
            two.replace("<w:p>", r#"<w:p><w:pPr><w:jc w:val="right"/></w:pPr>"#),
        ),
        // A whole row in bold, with the marks and the end of the row.
        (
            |doc| {
                let last = at(doc, "B2");
                for para in [last, last + 1] {
                    doc.main.paras[para].mark_chp.bold = true;
                }
                doc.main.paras[last].format_range(0, 2, &mut |look| look.bold = true);
            },
            one.clone(),
            concat!(
                r#"<w:p><w:pPr><w:rPr><w:b/><w:bCs/></w:rPr></w:pPr>"#,
                r#"<w:r><w:rPr><w:b/><w:bCs/></w:rPr><w:t>B2</w:t></w:r></w:p>"#
            )
            .into(),
        ),
    ];
    for (edit, first, last) in cases {
        let mut doc = opened.clone();
        edit(&mut doc);
        let saved = check(&source, &doc, &of(&one, &two), &of(&first, &last));
        let edited = source.edited(saved, &doc);
        let back = patched(&edited, &opened, 0).unwrap();
        assert!(all_parts(&back) == all_parts(source.bytes()));
    }
}

/// What the style of a table gives its cells is not written into them, and
/// text without it says so.
#[test]
fn the_style_of_a_table_is_under_that_of_its_text() {
    let style = concat!(
        r#"<w:style w:type="table" w:styleId="T"><w:name w:val="T"/>"#,
        r#"<w:pPr><w:spacing w:after="80"/></w:pPr>"#,
        r#"<w:tblStylePr w:type="firstRow"><w:rPr><w:b/></w:rPr></w:tblStylePr></w:style>"#
    );
    let rows = [
        [cell(&paragraph("Head")), cell("<w:p/>")],
        [cell(&paragraph("Body")), cell("<w:p/>")],
    ];
    let body = format!("{}{}", table(&[&rows[0], &rows[1]]), paragraph("After"));
    let (source, opened) = open_styled(&body, style);
    let (head, text) = (at(&opened, "Head"), at(&opened, "Body"));
    let look = opened.main.paras[head].mark_chp;
    assert!(look.bold && !opened.main.paras[text].mark_chp.bold);
    assert_eq!(opened.main.paras[text].pap.after, 80);
    // The empty cells are filled in, one of them not in bold.
    let mut doc = opened.clone();
    type_at(&mut doc, head + 1, 0, "Two");
    type_at(&mut doc, text + 1, 0, "Four");
    split(&mut doc, text, 4);
    let saved = patched(&source, &doc, 0).unwrap().into_owned();
    let main = main_part(&saved);
    assert!(
        !main.contains("<w:rPr>") && !main.contains("w:spacing"),
        "{main}"
    );
    let mut doc = opened.clone();
    let plain = CharProps {
        bold: false,
        ..look
    };
    doc.insert_text(StoryId::Main, Position::new(head + 1, 0), "Two", plain);
    doc.main.paras[text].pap.after = 0;
    let saved = patched(&source, &doc, 0).unwrap().into_owned();
    let main = main_part(&saved);
    assert_eq!(main.matches(r#"<w:b w:val="0"/>"#).count(), 1, "{main}");
    assert_eq!(
        main.matches(r#"<w:spacing w:after="0"/>"#).count(),
        1,
        "{main}"
    );
    let back = patched(&source.edited(saved, &doc), &opened, 0)
        .unwrap()
        .into_owned();
    assert!(all_parts(&back) == all_parts(source.bytes()));
}

/// A table in a cell, and cells merged across in the older way, of which
/// Quill leaves the empty ones out.
#[test]
fn cells_are_told_apart_in_tables_of_any_shape() {
    let inner = table(&[&[cell(&paragraph("In")), cell("<w:p/>")]]);
    let merged = |how: &str, text: &str| {
        cell(text).replace("<w:noWrap/>", &format!(r#"<w:hMerge w:val="{how}"/>"#))
    };
    let body = |out: &str, inside: &str, last: &str| {
        let nested = format!("{out}{}{}", inner.replace("In<", inside), paragraph("Out"));
        let rows = [
            [
                merged("restart", &paragraph("Wide")),
                merged("continue", "<w:p/>"),
            ],
            [cell(&nested), cell(last)],
        ];
        table(&[&rows[0], &rows[1]]) + &paragraph("After")
    };
    let (first, last) = (paragraph("First"), paragraph("Last"));
    let before = body(&first, "In<", &last);
    let (source, opened) = open(&before);
    let mut doc = opened.clone();
    for text in ["First", "In", "Last"] {
        let para = at(&doc, text);
        type_at(&mut doc, para, text.len(), "!");
    }
    let after = body(&paragraph("First!"), "In!<", &paragraph("Last!"));
    check(&source, &doc, &before, &after);
    // The paragraph before the inner table can be divided too.
    let mut doc = opened.clone();
    split(&mut doc, at(&opened, "First"), 5);
    check(
        &source,
        &doc,
        &before,
        &body(&(first + "<w:p></w:p>"), "In<", &last),
    );
}

/// Save does not add or remove rows yet.
#[test]
fn other_cells_than_the_file_has_are_refused() {
    let rows = [
        [cell(&paragraph("A")), cell("<w:p/>")],
        [cell("<w:p/>"), cell("<w:p/>")],
    ];
    let (source, opened) = open(&(table(&[&rows[0], &rows[1]]) + &paragraph("After")));
    let mut doc = opened.clone();
    doc.main.paras.drain(3..6);
    assert_eq!(refusal(&source, &doc), Uncovered::Paragraphs);
    let mut doc = opened.clone();
    doc.insert_table(StoryId::Main, Position::new(6, 0), 1, 1, 2000);
    assert_eq!(refusal(&source, &doc), Uncovered::Paragraphs);
    // Its settings are at the end of a row, which the file has no paragraph for.
    let mut doc = opened;
    doc.main.paras[2].row.as_mut().unwrap().keep_whole = false;
    assert_eq!(
        refusal(&source, &doc),
        Uncovered::Text(2, Unmapped::Contained)
    );
}

fn review_control(extra: &str) -> (DocxSource, Document) {
    let body = format!(
        r#"<w:p><w:r><w:t>Before</w:t></w:r><w:sdt><w:sdtPr><w:id w:val="5"/>{extra}<w:text/></w:sdtPr><w:sdtContent><w:r><w:t>Ada</w:t></w:r></w:sdtContent></w:sdt><w:r><w:t>After</w:t></w:r></w:p>"#
    );
    let pair = open(&body);
    assert_eq!(pair.1.main.paras[0].text, "BeforeAdaAfter");
    pair
}

#[test]
fn review_control_unbound_text() {
    let (s, mut d) = review_control("");
    type_at(&mut d, 0, 7, "n");
    let saved = check(&s, &d, ">Ada<", ">Anda<");
    assert_eq!(reopen(saved).1.main, d.main);
}

#[test]
fn review_control_outside_lock() {
    let (s, mut d) = review_control(r#"<w:lock w:val="sdtContentLocked"/>"#);
    type_at(&mut d, 0, 2, "!");
    check(&s, &d, ">Before<", ">Be!fore<");
}

#[test]
fn review_control_locked_contents() {
    for lock in ["contentLocked", "sdtContentLocked"] {
        let (s, mut d) = review_control(&format!(r#"<w:lock w:val="{lock}"/>"#));
        type_at(&mut d, 0, 7, "n");
        assert!(patched(&s, &d, 0).is_err(), "{lock}");
    }
}

#[test]
fn review_control_locked_wrapper() {
    review_no_delete("sdtLocked");
}
#[test]
fn review_control_fully_locked_wrapper() {
    review_no_delete("sdtContentLocked");
}
fn review_no_delete(lock: &str) {
    let (s, mut d) = review_control(&format!(r#"<w:lock w:val="{lock}"/>"#));
    delete(&mut d, 0, 6, 9);
    assert_eq!(d.main.paras[0].text, "BeforeAfter");
    if let Ok(bytes) = patched(&s, &d, 0) {
        let xml = main_part(&bytes);
        panic!(
            "accepted deletion for {lock}, wrapper present = {}, lock present = {}, reopened = {:?}",
            xml.contains("<w:sdt>"),
            xml.contains("<w:lock "),
            reopen(bytes.into_owned()).1.main.paras[0].text
        );
    }
}
