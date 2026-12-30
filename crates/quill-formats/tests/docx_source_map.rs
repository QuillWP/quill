//! The place of a document's text in the .docx it came from: exact where
//! there is one, and refused with a reason where there is not.

#[path = "support/docx_audit.rs"]
mod fixtures;

use quill_formats::docx::package::Target;
use quill_formats::docx::source::{DocxSource, Holds, Unmapped};
use quill_formats::{docx, zip};

const MAIN: &str = "word/document.xml";
const RELS: &str = "word/_rels/document.xml.rels";

fn source(body: &str) -> DocxSource {
    DocxSource::new(fixtures::package(body))
}

/// The package again, with each part passed through `change`.
fn repacked(bytes: &[u8], change: impl Fn(&str, Vec<u8>) -> Vec<u8>) -> Vec<u8> {
    let zip = zip::Archive::open(bytes).unwrap();
    let mut out = zip::Writer::new(0);
    for name in zip.names() {
        out.add(name, &change(name, zip.read(name).unwrap().unwrap()));
    }
    out.finish()
}

fn replaced(bytes: &[u8], part: &str, from: &str, to: &str) -> Vec<u8> {
    repacked(bytes, |name, data| {
        if name != part {
            return data;
        }
        let text = String::from_utf8(data).unwrap();
        assert!(text.contains(from), "{from}");
        text.replace(from, to).into_bytes()
    })
}

/// Why each paragraph of `body` has no place, or None where it has one.
fn refusals(body: &str) -> Vec<Option<Unmapped>> {
    let source = source(body);
    let map = source.map().unwrap();
    map.paragraphs().iter().map(|p| p.clone().err()).collect()
}

/// Puts "!" at the end of paragraph `index` in the source and checks that
/// it is the only difference in the document read back.
fn check_place(source: &DocxSource, index: usize) {
    let map = source.map().unwrap();
    let span = map.paragraphs()[index].as_ref().unwrap();
    let mut before = docx::read(source.bytes()).unwrap();
    let text = &mut before.main.paras[index].text;
    let piece = span.pieces.last().unwrap();
    assert_eq!(piece.holds, Holds::Text);
    let at = map.place_of(piece, text.len()).unwrap();
    assert_eq!(at, piece.text.end);
    text.push('!');
    let edited = repacked(source.bytes(), |name, data| {
        if name != map.package().main().name {
            return data;
        }
        let mut xml = String::from_utf8(data).unwrap();
        assert_eq!(xml, map.xml());
        xml.insert(at, '!');
        xml.into_bytes()
    });
    let after = docx::read(&edited).unwrap();
    let texts = |doc: &quill_core::Document| -> Vec<String> {
        doc.main.paras.iter().map(|p| p.text.clone()).collect()
    };
    assert_eq!(texts(&after), texts(&before));
}

#[test]
fn a_simple_paragraph_has_the_exact_bytes_of_its_text() {
    let source = source(fixtures::PLAIN);
    let map = source.map().unwrap();
    let span = map.paragraphs()[0].as_ref().unwrap();
    let xml = map.xml();
    assert_eq!(&xml[span.paragraph.clone()], fixtures::PLAIN);
    assert_eq!(span.pieces.len(), 1);
    let piece = &span.pieces[0];
    assert_eq!(&xml[piece.text_tag.clone()], "<w:t>");
    assert_eq!(&xml[piece.text.clone()], "First");
    assert!(!piece.preserves_space);
    check_place(&source, 0);
}

/// The ordinary paragraph and those with a bookmark, a control and an equation
/// have places. The control and the equation are there as a whole.
#[test]
fn some_paragraphs_of_the_rich_fixture_have_a_place() {
    assert_eq!(refusals(fixtures::RICH)[..4], [None; 4]);
    let source = source(fixtures::RICH);
    check_place(&source, 0);
    check_place(&source, 1);
    for span in &source.map().unwrap().paragraphs()[2..4] {
        assert_eq!(span.as_ref().unwrap().pieces[0].holds, Holds::Stretch);
    }
}

#[test]
fn equal_paragraphs_keep_their_own_places() {
    let source = source(&fixtures::PLAIN.repeat(3));
    let map = source.map().unwrap();
    let places: Vec<_> = (0..3)
        .map(|i| map.paragraphs()[i].as_ref().unwrap().pieces[0].text.start)
        .collect();
    assert_eq!(places[1] - places[0], fixtures::PLAIN.len());
    assert_eq!(places[2] - places[1], fixtures::PLAIN.len());
    for index in 0..3 {
        check_place(&source, index);
    }
}

#[test]
fn escaped_and_wide_characters_are_measured_in_the_source() {
    let source = source(concat!(
        r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:b/></w:rPr>"#,
        "<w:t xml:space=\"preserve\"> A&amp;B &#x1F600;e\u{301}&lt; </w:t></w:r></w:p>"
    ));
    let map = source.map().unwrap();
    let span = &map.paragraphs()[0].as_ref().unwrap().pieces[0];
    assert!(span.preserves_space);
    let start = span.text.start;
    // " A&B 😀é< ": where each byte of the text is in the file.
    for (text, file) in [
        (0, 0),
        (2, 2),
        (3, 7),
        (5, 9),
        (9, 18),
        (10, 19),
        (12, 21),
        (13, 25),
    ] {
        assert_eq!(map.place_of(span, text), Some(start + file), "{text}");
    }
    for inside in [6, 7, 8, 11, 15, 99] {
        assert_eq!(map.place_of(span, inside), None, "{inside}");
    }
    check_place(&source, 0);
}

/// Namespaces are matched by address, so another prefix, no prefix and a
/// byte order mark change nothing, and a borrowed prefix is not trusted.
#[test]
fn names_are_matched_by_their_namespace() {
    const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let with_main = |xml: String| {
        DocxSource::new(repacked(&fixtures::package(""), |name, data| {
            if name == MAIN {
                xml.clone().into_bytes()
            } else {
                data
            }
        }))
    };
    for mark in ["", "\u{feff}"] {
        let other = with_main(format!(
            r#"{mark}<x:document xmlns:x="{W}"><x:body><x:p><x:r><x:t>One</x:t></x:r></x:p><p xmlns="{W}"><r><t>Two</t></r></p></x:body></x:document>"#
        ));
        check_place(&other, 0);
        check_place(&other, 1);
    }
    let borrowed = with_main(format!(
        r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t xmlns:w="urn:other">One</w:t></w:r></w:p><w:p xmlns:w="urn:other"><w:r><w:t>Two</w:t></w:r></w:p></w:body></w:document>"#
    ));
    let map = borrowed.map().unwrap();
    assert_eq!(map.paragraphs()[0], Err(Unmapped::OtherMarkup));
    assert_eq!(map.paragraphs()[1], Err(Unmapped::Contained));
}

#[test]
fn text_that_is_not_in_plain_runs_is_refused() {
    use Unmapped::*;
    let p = |inside: &str| format!("<w:p>{inside}</w:p>");
    let run = "<w:r><w:t>a</w:t></w:r>";
    let cases = [
        (p(&format!("{run}<w:r><w:unknown/></w:r>")), OtherMarkup),
        (
            p(&format!("<w:proofErr><w:x/></w:proofErr>{run}")),
            OtherMarkup,
        ),
        (
            p(&format!("{run}<w:r><w:t>b </w:t></w:r>{run}")),
            UnclearSpace,
        ),
        (p("<w:r><w:t>a\tb</w:t></w:r>"), UnclearSpace),
        (p("<w:r><w:t>a<!-- b --></w:t></w:r>"), OtherMarkup),
        (p("<w:r><w:t><![CDATA[a]]></w:t></w:r>"), OtherMarkup),
        (
            p(&format!(
                r#"<w:hyperlink w:anchor="x">{run}<w:unknown/></w:hyperlink>"#
            )),
            OtherMarkup,
        ),
        (
            p(&format!(
                r#"<w:moveTo w:id="1" w:author="A">{run}</w:moveTo>"#
            )),
            Tracked,
        ),
        (
            p(&format!(
                r#"<w:pPr><w:rPr><w:moveFrom w:id="1" w:author="A"/></w:rPr></w:pPr>{run}"#
            )),
            Tracked,
        ),
        (p("<w:r><w:t> a</w:t></w:r>"), UnclearSpace),
        (
            p("<w:r><w:t xml:space=\"preserve\">a\nb</w:t></w:r>"),
            UnclearSpace,
        ),
        // A character Quill keeps for its own marks is read as another.
        (p("<w:r><w:t>a\u{e001}</w:t></w:r>"), Differs),
        (
            format!("<w:sdt><w:sdtContent>{}</w:sdtContent></w:sdt>", p(run)),
            Contained,
        ),
    ];
    for (body, why) in cases {
        // The paragraph after it is not affected.
        let found = refusals(&format!("{body}{}", fixtures::PLAIN));
        assert_eq!(found[..2], [Some(why), None], "{body}");
    }
}

/// Word divides text where its spelling checker or an earlier edit stopped,
/// and notes where a page last began.
#[test]
fn a_divided_paragraph_has_a_place_for_each_piece() {
    let source = source(concat!(
        r#"<w:p><w:r w:rsidR="00A1"><w:t xml:space="preserve">One </w:t></w:r>"#,
        r#"<w:proofErr w:type="spellStart"/><w:r><w:rPr><w:b/></w:rPr><w:t>tw&#111;</w:t></w:r>"#,
        r#"<w:proofErr w:type="spellEnd"/><w:r/><w:r><w:t/></w:r>"#,
        r#"<w:r><w:lastRenderedPageBreak/><w:t xml:space="preserve"> three</w:t><w:t>s</w:t></w:r></w:p>"#
    ));
    let map = source.map().unwrap();
    let span = map.paragraphs()[0].as_ref().unwrap();
    let texts: Vec<&str> = span
        .pieces
        .iter()
        .map(|piece| &map.xml()[piece.text.clone()])
        .collect();
    assert_eq!(texts, ["One ", "tw&#111;", "", " three", "s"]);
}

/// Tabs are pieces too. Bookmarks, even one from another paragraph, and
/// links leave the text its places.
#[test]
fn text_with_tabs_links_and_bookmarks_has_places() {
    let source = source(concat!(
        r#"<w:p><w:bookmarkStart w:id="1" w:name="a"/><w:r><w:t>One</w:t></w:r></w:p>"#,
        r#"<w:p><w:r><w:t>two</w:t><w:tab/><w:tab></w:tab></w:r><w:bookmarkEnd w:id="1"/>"#,
        r#"<w:hyperlink w:anchor="a"><w:proofErr w:type="spellStart"/><w:r><w:t>three</w:t></w:r>"#,
        r#"<w:bookmarkStart w:id="2" w:name="b"/></w:hyperlink><w:bookmarkEnd w:id="2"/></w:p>"#,
    ));
    let map = source.map().unwrap();
    let texts = |i: usize| -> Vec<&str> {
        let span = map.paragraphs()[i].as_ref().unwrap();
        let pieces = span.pieces.iter();
        pieces.map(|p| &map.xml()[p.text.clone()]).collect()
    };
    assert_eq!(texts(0), ["One"]);
    assert_eq!(texts(1), ["two", "<w:tab/>", "<w:tab></w:tab>", "three"]);
    let tab = &map.paragraphs()[1].as_ref().unwrap().pieces[1];
    assert_eq!(tab.holds, Holds::Character);
    assert_eq!(map.place_of(tab, 0), Some(tab.text.start));
    assert_eq!(map.place_of(tab, 1), Some(tab.text.end));
    assert_eq!(map.place_of(tab, 2), None);
}

/// An empty paragraph has a place, with no text in it.
#[test]
fn empty_paragraphs_have_a_place() {
    let source = source("<w:p/><w:p></w:p><w:p><w:pPr><w:rPr><w:b/></w:rPr></w:pPr></w:p>");
    let map = source.map().unwrap();
    for span in &map.paragraphs()[..3] {
        assert!(span.as_ref().unwrap().pieces.is_empty());
    }
}

/// Ranges and fields that begin in one paragraph cover those after it.
#[test]
fn text_inside_an_open_range_or_field_is_refused() {
    let p = |inside: &str| format!("<w:p>{inside}</w:p>");
    let field = |kind: &str| {
        p(&format!(
            r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#
        ))
    };
    let plain = fixtures::PLAIN;
    let ranges = ["commentRange", "perm", "moveToRange"].map(|kind| {
        let edge = |end: &str| format!(r#"<w:{kind}{end} w:id="4" w:name="m"/>"#);
        (p(&edge("Start")), p(&edge("End")), Unmapped::InRange)
    });
    let field = (field("begin"), field("end"), Unmapped::InField);
    for (start, end, why) in ranges.into_iter().chain([field]) {
        let found = refusals(&format!("{plain}{start}{plain}{end}{plain}"));
        assert_eq!((&found[0], &found[4]), (&None, &None), "{start}");
        assert_eq!(found[2], Some(why), "{start}");
    }
    // The end of another range closes nothing.
    let found = refusals(&format!(
        r#"<w:permStart w:id="1"/><w:permEnd w:id="2"/>{plain}"#
    ));
    assert_eq!(found[0], Some(Unmapped::InRange));
}

/// Text boxes, tables and floating pictures put paragraphs in the document
/// that the body does not hold, before and after the one they belong to.
#[test]
fn paragraphs_from_boxes_and_tables_do_not_shift_the_rest() {
    let text_box = r#"<w:p><w:r><w:pict><v:shape xmlns:v="urn:schemas-microsoft-com:vml" style="position:absolute;width:100pt;height:50pt"><v:textbox><w:txbxContent><w:p><w:r><w:t>First</w:t></w:r></w:p></w:txbxContent></v:textbox></v:shape></w:pict></w:r><w:r><w:t>First</w:t></w:r></w:p>"#;
    let table =
        r#"<w:tbl><w:tr><w:tc><w:p><w:r><w:t>First</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
    let source = source(&format!("{text_box}{table}{}", fixtures::PLAIN));
    let map = source.map().unwrap();
    let mapped: Vec<usize> = (0..map.paragraphs().len())
        .filter(|&i| map.paragraphs()[i].is_ok())
        .collect();
    // The one with the box, the cell's and the one after the table.
    // What is in the box comes after the first and has none.
    assert_eq!(mapped, [0, 2, 4]);
    for index in mapped {
        check_place(&source, index);
    }
}

#[test]
fn the_index_keeps_types_and_relationships_by_owner() {
    let bytes = replaced(
        &fixtures::package(fixtures::PLAIN),
        RELS,
        "</Relationships>",
        r#"<Relationship Id="rIdOut" Type="urn:link" Target="https://example.com/a" TargetMode="External"/><Relationship Id="rIdGone" Type="urn:part" Target="gone.xml"/></Relationships>"#,
    );
    let source = DocxSource::new(bytes);
    let package = source.map().unwrap().package();
    assert_eq!(package.main().name, MAIN);
    let target = |id: &str| &package.relationship(MAIN, id).unwrap().target;
    let Target::Part(custom) = target("rIdAudit") else {
        panic!("the custom XML part is in the package");
    };
    assert_eq!(package.parts[*custom].name, "customXml/item7.xml");
    assert_eq!(
        target("rIdOut"),
        &Target::External("https://example.com/a".into())
    );
    assert_eq!(target("rIdGone"), &Target::Missing("word/gone.xml".into()));
    assert!(package.relationship("", "rIdAudit").is_none());
    assert!(package.part("WORD/Document.xml").is_some());
}

#[test]
fn unclear_or_protected_packages_are_refused() {
    let plain = fixtures::package(fixtures::PLAIN);
    let with = |name: &str, data: &[u8]| {
        let zip = zip::Archive::open(&plain).unwrap();
        let mut out = zip::Writer::new(0);
        for name in zip.names() {
            out.add(name, &zip.read(name).unwrap().unwrap());
        }
        out.add(name, data);
        out.finish()
    };
    let again = r#"<Relationship Id="rIdAudit" Type="urn:a" Target="a.xml"/></Relationships>"#;
    let types = "[Content_Types].xml";
    let cases = [
        (with("WORD/document.xml", b"<a/>"), Unmapped::DuplicateParts),
        (with("../out.xml", b"<a/>"), Unmapped::UnsafeName),
        (
            replaced(&plain, RELS, "</Relationships>", again),
            Unmapped::Relationships,
        ),
        (
            replaced(&plain, "_rels/.rels", "/officeDocument\"", "/other\""),
            Unmapped::Relationships,
        ),
        (
            with("word/vbaProject.bin", b"x"),
            Unmapped::NotPlainDocument,
        ),
        (
            replaced(&plain, types, "document.main+xml", "template.main+xml"),
            Unmapped::NotPlainDocument,
        ),
        (with("_xmlsignatures/sig1.xml", b"<a/>"), Unmapped::Signed),
        (
            replaced(&plain, MAIN, "encoding=\"UTF-8\"", "encoding=\"latin1\""),
            Unmapped::Encoding,
        ),
        (b"not a package".to_vec(), Unmapped::Damaged),
    ];
    for (bytes, why) in cases {
        assert_eq!(DocxSource::new(bytes).map().err(), Some(why));
    }
}
