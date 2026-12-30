//! Edits of headers and footers are written into the .docx they were made in,
//! each into its own part, and one that is new gets a part.

#[path = "support/docx_audit.rs"]
mod fixtures;

use quill_core::para::chars;
use quill_core::props::CharProps;
use quill_core::{Document, Position, StoryId};
use quill_formats::docx::patch::{Uncovered, patched};
use quill_formats::docx::source::DocxSource;
use quill_formats::{docx, xml, zip};
use std::borrow::Cow;
use std::collections::BTreeMap;

const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const MAIN: &str = "word/document.xml";

fn parts(bytes: &[u8]) -> BTreeMap<String, String> {
    let zip = zip::Archive::open(bytes).unwrap();
    let text = |name: &str| String::from_utf8_lossy(&zip.read(name).unwrap().unwrap()).into_owned();
    zip.names()
        .map(|name| (name.to_string(), text(name)))
        .collect()
}

fn open(bytes: Vec<u8>) -> (DocxSource, Document) {
    let mut doc = docx::read(&bytes).unwrap();
    doc.keep_in_bounds();
    let source = DocxSource::new(bytes);
    source.identify(&mut doc);
    (source, doc)
}

/// A file with `body`, and with `headers`, each a part's name and what is in
/// it.
fn file(body: &str, headers: &[(&str, &str)]) -> Vec<u8> {
    let bytes = fixtures::package(body);
    let old = zip::Archive::open(&bytes).unwrap();
    let mut out = zip::Writer::new(0);
    let kind = |name: &str| {
        name.trim_end_matches(|c: char| c.is_ascii_digit())
            .to_string()
    };
    for name in old.names() {
        let mut text = String::from_utf8(old.read(name).unwrap().unwrap()).unwrap();
        if name == MAIN {
            // The settings that the document came with.
            let from = text.rfind("<w:sectPr").unwrap();
            let end = text.rfind("</w:body>").unwrap();
            text.replace_range(from..end, "");
            let start = text.find("<w:body>").unwrap() + "<w:body>".len();
            let end = text.rfind("</w:body>").unwrap();
            text.replace_range(start..end, body);
        }
        for (header, _) in headers {
            let kind = kind(header);
            let (end, entry) = match name {
                "[Content_Types].xml" => (
                    "</Types>",
                    format!(
                        r#"<Override PartName="/word/{header}.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml"/>"#
                    ),
                ),
                "word/_rels/document.xml.rels" => (
                    "</Relationships>",
                    format!(
                        r#"<Relationship Id="{header}" Type="{R}/{kind}" Target="{header}.xml"/>"#
                    ),
                ),
                _ => continue,
            };
            text = text.replace(end, &format!("{entry}{end}"));
        }
        out.add(name, text.as_bytes());
    }
    for (name, contents) in headers {
        let tag = if kind(name) == "footer" { "ftr" } else { "hdr" };
        let xml = format!(r#"<w:{tag} xmlns:w="{W}" xmlns:r="{R}">{contents}</w:{tag}>"#);
        out.add(&format!("word/{name}.xml"), xml.as_bytes());
    }
    out.finish()
}

fn section(references: &[(&str, &str)]) -> String {
    let one = |(which, name): &(&str, &str)| {
        let kind = name.trim_end_matches(|c: char| c.is_ascii_digit());
        format!(r#"<w:{kind}Reference w:type="{which}" r:id="{name}"/>"#)
    };
    let all: String = references.iter().map(one).collect();
    format!(r#"<w:sectPr>{all}<w:pgSz w:w="12240" w:h="15840"/></w:sectPr>"#)
}

fn p(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

/// Two sections, the first with a header and the second with the `second`
/// references.
fn two_sections(second: &[(&str, &str)], headers: &[(&str, &str)]) -> Vec<u8> {
    let first = section(&[("default", "header1")]);
    let body = format!(
        "<w:p><w:pPr>{first}</w:pPr><w:r><w:t>One</w:t></w:r></w:p>{}{}",
        p("Two"),
        section(second)
    );
    file(&body, headers)
}

fn type_at(doc: &mut Document, (k, id): (usize, StoryId), at: (usize, usize), text: &str) {
    doc.header_section = k;
    let chp = doc.story(id).paras[at.0].chp_at(at.1);
    doc.insert_text(id, Position::new(at.0, at.1), text, chp);
    doc.header_section = 0;
}

/// Saves `doc`, which must read back as it is, and returns the names of the
/// parts that are not as they were with what they were and are.
fn save(source: &DocxSource, doc: &Document) -> (DocxSource, BTreeMap<String, (String, String)>) {
    let saved = patched(source, doc, 0).unwrap().into_owned();
    let (was, is) = (parts(source.bytes()), parts(&saved));
    assert!(was.keys().all(|name| is.contains_key(name)));
    let changed = is.into_iter().filter_map(|(name, is)| {
        let was = was.get(&name).cloned().unwrap_or_default();
        (was != is).then_some((name, (was, is)))
    });
    let changed = changed.collect();
    let mut back = docx::read(&saved).unwrap();
    back.keep_in_bounds();
    for ((_, a), (_, b)) in back.header_sets().iter().zip(doc.header_sets()) {
        let texts = |set: &[quill_core::Story]| -> Vec<Vec<String>> {
            let one = |s: &quill_core::Story| s.paras.iter().map(|p| p.text.clone()).collect();
            set.iter().map(one).collect()
        };
        assert_eq!(texts(a), texts(b));
    }
    (source.edited(saved, doc), changed)
}

#[test]
fn only_the_part_of_the_edited_header_changes() {
    let rich = format!(
        r#"{}<w:tbl><w:tr><w:tc><w:p><w:r><w:rPr><w:i/></w:rPr><w:t>Cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p w:rsidR="00AA"><w:r><w:t>Same</w:t></w:r></w:p>"#,
        p("Same")
    );
    let refs = section(&[("default", "header1"), ("default", "footer1")]);
    let bytes = file(
        &format!("{}{refs}", fixtures::RICH),
        &[("header1", &rich), ("footer1", &p("Foot"))],
    );
    let (source, mut doc) = open(bytes);
    let before = doc.clone();
    let header = (0, StoryId::Header);
    let last = doc.headers[0].paras.len() - 1;
    type_at(&mut doc, header, (last, 4), "!");
    type_at(&mut doc, header, (1, 4), "s");
    let (saved, changed) = save(&source, &doc);
    let [(name, (was, is))] = &changed.into_iter().collect::<Vec<_>>()[..] else {
        panic!("one part");
    };
    assert_eq!(name, "word/header1.xml");
    let edited = was.replace("Cell", "Cells").replace(
        r#"<w:p w:rsidR="00AA"><w:r><w:t>Same"#,
        r#"<w:p w:rsidR="00AA"><w:r><w:t>Same!"#,
    );
    assert_eq!(*is, edited);
    // Undo past the save is the file there was.
    assert!(patched(&saved, &before, 0).unwrap() == source.bytes());
    // Nothing to write is the same file.
    assert!(matches!(patched(&saved, &doc, 0), Ok(Cow::Borrowed(_))));
}

#[test]
fn the_text_and_every_header_change_in_one_save() {
    let refs = section(&[("default", "header1"), ("default", "footer1")]);
    let bytes = file(
        &format!("{}{refs}", p("Text")),
        &[("header1", &p("Head")), ("footer1", &p("Foot"))],
    );
    let (source, mut doc) = open(bytes);
    let before = doc.clone();
    let chp = doc.main.paras[0].chp_at(0);
    doc.insert_text(StoryId::Main, Position::new(0, 4), "s", chp);
    type_at(&mut doc, (0, StoryId::Header), (0, 4), "s");
    doc.format_chars(
        StoryId::Footer,
        Position::new(0, 0),
        Position::new(0, 4),
        |look| look.bold = true,
    );
    let (saved, changed) = save(&source, &doc);
    let names: Vec<&str> = changed.keys().map(String::as_str).collect();
    assert_eq!(names, [MAIN, "word/footer1.xml", "word/header1.xml"]);
    assert!(changed["word/footer1.xml"].1.contains("<w:b/>"));
    assert!(patched(&saved, &before, 0).unwrap() == source.bytes());
}

/// A file without headers gets a part for one, with a page number.
#[test]
fn a_new_footer_gets_a_part() {
    let text = fixtures::PLAIN;
    let ends = [String::new(), "<w:sectPr/>".into(), section(&[])];
    for body in ends.map(|end| format!("{text}{end}")) {
        let (source, mut doc) = open(file(&body, &[]));
        let before = doc.clone();
        let footer = (0, StoryId::Footer);
        type_at(&mut doc, footer, (0, 0), "Page ");
        type_at(&mut doc, footer, (0, 5), &chars::FIELD_PAGE.to_string());
        type_at(
            &mut doc,
            footer,
            (0, 5 + chars::FIELD_PAGE.len_utf8()),
            " here",
        );
        let (saved, changed) = save(&source, &doc);
        let part = &changed["word/footer1.xml"].1;
        assert!(
            part.contains("> PAGE <") && part.contains("Page "),
            "{part}"
        );
        assert_eq!(changed[MAIN].1.matches("<w:footerReference ").count(), 1);
        assert!(
            changed["[Content_Types].xml"]
                .1
                .contains("/word/footer1.xml")
        );
        // It is like any other from then on.
        let first = doc.clone();
        let len = doc.headers[1].paras[0].text.len();
        doc.format_chars(
            StoryId::Footer,
            Position::new(0, 0),
            Position::new(0, len),
            |look| look.italic = true,
        );
        let (again, changed) = save(&saved, &doc);
        assert_eq!(changed.keys().collect::<Vec<_>>(), ["word/footer1.xml"]);
        // And Undo takes it out again.
        assert!(patched(&again, &first, 0).unwrap() == saved.bytes());
        let undone = patched(&again, &before, 0).unwrap();
        assert!(undone == source.bytes());
    }
}

/// Typing in a header that is the same as the section before's gives the
/// section one of its own, a copy of that.
#[test]
fn a_section_gets_a_header_of_its_own() {
    let head = r#"<w:p><w:bookmarkStart w:id="1" w:name="b"/><w:r><w:t>Head</w:t></w:r><w:bookmarkEnd w:id="1"/></w:p>"#;
    let (source, mut doc) = open(two_sections(&[], &[("header1", head)]));
    let before = doc.clone();
    type_at(&mut doc, (1, StoryId::Header), (0, 4), " two");
    let (saved, changed) = save(&source, &doc);
    assert!(!changed.contains_key("word/header1.xml"));
    let part = &changed["word/header2.xml"].1;
    assert!(
        part.contains("Head two") && part.contains("bookmarkStart"),
        "{part}"
    );
    assert!(patched(&saved, &before, 0).unwrap() == source.bytes());
}

/// A section with a footer of its own shows the header it did, whatever the
/// one before has now.
#[test]
fn a_header_that_was_the_same_as_before_stays_as_it_is_shown() {
    let bytes = two_sections(
        &[("default", "footer1")],
        &[("header1", &p("Head")), ("footer1", &p("Foot"))],
    );
    let (source, mut doc) = open(bytes);
    type_at(&mut doc, (0, StoryId::Header), (0, 4), "s");
    let (_, changed) = save(&source, &doc);
    assert!(changed["word/header1.xml"].1.contains("Heads"));
    assert!(changed["word/header2.xml"].1.contains(">Head<"));
}

/// Two sections that get the same header need one part for both, though the
/// second has a footer of its own.
#[test]
fn sections_with_the_same_new_header_share_it() {
    let refs = section(&[]);
    let body = format!(
        "<w:p><w:pPr>{refs}</w:pPr><w:r><w:t>One</w:t></w:r></w:p>{}{}",
        p("Two"),
        section(&[("default", "footer1")])
    );
    let (source, mut doc) = open(file(&body, &[("footer1", &p("Foot"))]));
    let before = doc.clone();
    for k in [0, 1] {
        type_at(&mut doc, (k, StoryId::Header), (0, 0), "Head");
    }
    let (saved, changed) = save(&source, &doc);
    let new = changed.keys().filter(|name| name.contains("header"));
    assert_eq!(new.count(), 1);
    assert!(patched(&saved, &before, 0).unwrap() == source.bytes());
}

#[test]
fn what_has_no_place_in_a_header_is_refused() {
    // One part for two sections cannot say two things.
    let bytes = two_sections(&[("default", "header1")], &[("header1", &p("Head"))]);
    let (source, mut doc) = open(bytes);
    type_at(&mut doc, (1, StoryId::Header), (0, 4), "s");
    assert!(patched(&source, &doc, 0).is_err());
    // A part that is not there.
    let refs = format!(
        r#"<w:sectPr><w:headerReference w:type="default" xmlns:r="{R}" r:id="gone"/></w:sectPr>"#
    );
    let (source, mut doc) = open(file(&format!("{}{refs}", p("Text")), &[]));
    doc.insert_text(
        StoryId::Header,
        Position::new(0, 0),
        "x",
        CharProps::default(),
    );
    assert!(patched(&source, &doc, 0).is_err());
    // Same as Previous takes the section's own away.
    let bytes = two_sections(
        &[("default", "header2")],
        &[("header1", &p("Head")), ("header2", &p("Other"))],
    );
    let (source, mut doc) = open(bytes);
    doc.link_headers(1);
    let refused = Uncovered::Other("headers and footers");
    assert_eq!(patched(&source, &doc, 0), Err(refused));
}

/// The changes in all the texts of a file are numbered together.
#[test]
fn changes_in_a_header_and_the_text_have_numbers_of_their_own() {
    let old = r#"<w:p><w:ins w:id = "3" w:author="A"><w:r><w:t>Top</w:t></w:r></w:ins></w:p>"#;
    let link = r#"<w:sectPr><w:headerReference w:type="default" r:id="header1"/></w:sectPr>"#;
    let body = format!("{}{link}", fixtures::PLAIN);
    let (source, before) = open(file(&body, &[("header1", old)]));
    let mut doc = before.clone();
    doc.props.track_changes = true;
    doc.author = "Me".into();
    for (id, at) in [
        (StoryId::Main, 5),
        (StoryId::Header, 3),
        (StoryId::Footer, 0),
    ] {
        let look = doc.story(id).paras[0].chp_at(at);
        doc.insert_text(id, Position::new(0, at), "!", CharProps { rev: 0, ..look });
    }
    let saved = patched(&source, &doc, 0).unwrap().into_owned();
    let is = parts(&saved);
    let footer = is
        .keys()
        .find(|name| name.starts_with("word/footer"))
        .unwrap();
    let mut ids = Vec::new();
    for name in [MAIN, "word/header1.xml", footer] {
        let found = is[name].split("<w:ins ").skip(1);
        ids.extend(found.map(|tag| tag.split('"').nth(1).unwrap().to_string()));
    }
    ids.sort_unstable();
    assert_eq!(ids, ["3", "4", "5", "6"]);
    let edited = source.edited(saved, &doc);
    assert!(patched(&edited, &before, 0).unwrap() == source.bytes());
}

/// The relationships of the main part: the id of each, its kind and where it
/// goes, as any reader of XML finds them.
fn links(bytes: &[u8]) -> Vec<(String, String, String)> {
    let xml = parts(bytes)["word/_rels/document.xml.rels"].clone();
    let root = xml::parse(xml.as_bytes()).unwrap();
    let of = |link: &xml::Element, name| link.attr(name).unwrap().to_string();
    let links = root.children_named("Relationship");
    let kind = |link| of(link, "Type").rsplit('/').next().unwrap().to_string();
    links
        .map(|link| (of(link, "Id"), kind(link), of(link, "Target")))
        .collect()
}

/// A new part gets an id that nothing has, however the file spells those it
/// has, and nothing else that they name changes.
#[test]
fn a_new_footer_gets_an_id_that_is_not_taken() {
    const RELS: &str = "word/_rels/document.xml.rels";
    const SPACE: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
    let audit = r#"<Relationship Id="rIdAudit""#;
    type Respell = fn(String) -> String;
    let whole: Respell = |xml| {
        let xml = xml.replace("<Relationship", "<k:Relationship");
        let xml = xml.replace("</Relationships>", "</k:Relationships >");
        xml.replace(
            &format!(r#"xmlns="{SPACE}""#),
            &format!(r#"xmlns:k="{SPACE}""#),
        )
    };
    for (id, respell) in [
        ("Id='rIdFooter'", (|xml| xml) as Respell),
        (r#"Id="rIdFooter""#, |xml| xml),
        (r#"Id = "rIdFooter""#, |xml| xml),
        ("Id\n=\n'rIdFooter'", |xml| xml),
        (r#"Id="rId&#70;ooter""#, |xml| xml),
        ("Id='rIdFooter'", whole),
    ] {
        let bytes = fixtures::package(fixtures::PLAIN);
        let old = zip::Archive::open(&bytes).unwrap();
        let mut out = zip::Writer::new(0);
        for name in old.names() {
            let mut data = old.read(name).unwrap().unwrap();
            if name == RELS {
                let xml = String::from_utf8(data).unwrap();
                let xml = xml.replace(audit, &format!("<Relationship {id}"));
                data = respell(xml).into_bytes();
            }
            out.add(name, &data);
        }
        let (source, before) = open(out.finish());
        let mut doc = before.clone();
        let mut source = source;
        let first = source.bytes().to_vec();
        for (story, text) in [(StoryId::Footer, "foot"), (StoryId::Header, "head")] {
            let look = doc.story(story).paras[0].chp_at(0);
            doc.insert_text(story, Position::new(0, 0), text, look);
            let was = links(source.bytes());
            let saved = patched(&source, &doc, 0).unwrap().into_owned();
            let is = links(&saved);
            // The ones there were, among them the other program's, stay.
            assert_eq!(is[..was.len()], was, "{id}");
            assert!(is.iter().any(|(id, kind, to)| {
                (id.as_str(), kind.as_str(), to.as_str())
                    == ("rIdFooter", "customXml", "../customXml/item7.xml")
            }));
            let mut ids: Vec<&String> = is.iter().map(|link| &link.0).collect();
            ids.sort_unstable();
            ids.dedup();
            assert_eq!(ids.len(), is.len(), "{id}: {is:?}");
            let kind = if text == "foot" { "footer" } else { "header" };
            let (new, _, file) = is.iter().find(|link| link.1 == kind).unwrap();
            let all = parts(&saved);
            let kinds = xml::parse(all["[Content_Types].xml"].as_bytes()).unwrap();
            let part = format!("/word/{file}");
            let mut kinds = kinds.children_named("Override");
            let own = kinds
                .find(|own| own.attr("PartName") == Some(&part))
                .unwrap();
            let content = own.attr("ContentType").unwrap();
            assert!(content.ends_with(&format!("wordprocessingml.{kind}+xml")));
            assert!(all[&part[1..]].contains(&format!(">{text}</w:t>")));
            assert!(all[MAIN].contains(&format!(r#"w:type="default" r:id="{new}"/>"#)));
            assert_eq!(
                all["customXml/item7.xml"],
                parts(&first)["customXml/item7.xml"]
            );
            source = source.edited(saved, &doc);
        }
        assert!(patched(&source, &before, 0).unwrap() == first);
    }
}
