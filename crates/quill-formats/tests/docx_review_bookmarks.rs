//! Which bookmarks of a .docx are clear, and that a document keeps them.

#[allow(dead_code)]
#[path = "support/letters.rs"]
mod letters;
use letters::fixture;
use quill_core::{Document, Position, StoryId};
use quill_formats::docx::patch::{Uncovered, patched};
use quill_formats::{
    docx::{self, source::DocxSource},
    native, zip,
};

fn pair(id: &str, name: &str, word: &str) -> String {
    format!(
        r#"<w:p><w:bookmarkStart w:id="{id}" w:name="{name}"/><w:r><w:t>{word}</w:t></w:r><w:bookmarkEnd w:id="{id}"/></w:p>"#
    )
}
fn open(bytes: Vec<u8>) -> (Document, usize) {
    let mut doc = docx::read(&bytes).unwrap();
    doc.keep_in_bounds();
    let n = DocxSource::new(bytes).identify_with_bookmarks(&mut doc);
    (doc, n)
}
fn count(id: &str, name: &str) -> usize {
    open(fixture::package(
        &(pair("4", "One", "Ada") + &pair(id, name, "Bea")),
    ))
    .1
}
#[test]
fn distinct() {
    assert_eq!(count("5", "Two"), 2)
}
#[test]
fn duplicate_case() {
    assert_eq!(count("5", "one"), 0)
}
#[test]
fn duplicate_entity_name() {
    assert_eq!(count("5", "&#79;ne"), 0)
}
#[test]
fn duplicate_entity_number() {
    assert_eq!(count("&#52;", "Two"), 0)
}
#[test]
fn duplicate_decimal() {
    assert_eq!(count("04", "Two"), 0)
}
#[test]
fn invalid_number() {
    assert_eq!(open(fixture::package(&pair("abc", "One", "Ada"))).1, 0)
}
/// Type a letter in "Cy" and save.
fn edited(bytes: &[u8], follows: bool) -> (usize, Result<Vec<u8>, Uncovered>) {
    let mut doc = docx::read(bytes).unwrap();
    doc.keep_in_bounds();
    let source = DocxSource::new(bytes.to_vec());
    let count = match follows {
        true => source.identify_with_bookmarks(&mut doc),
        false => {
            source.identify(&mut doc);
            0
        }
    };
    let at = letters::find(&doc, StoryId::Main, "Cy");
    let at = Position::new(at.para, at.offset + 1);
    letters::edit(&mut doc, StoryId::Main, at, (0, "n"));
    (
        count,
        patched(&source, &doc, 0).map(|saved| saved.into_owned()),
    )
}

/// How many bookmarks of `body` are followed. An edit beside them gives the same
/// file as if none were, with only that letter in it, or is refused as then.
#[track_caller]
fn beside(body: &str) -> usize {
    let bytes = fixture::package(body);
    let (count, saved) = edited(&bytes, true);
    assert_eq!(saved, edited(&bytes, false).1, "{body}");
    if let Ok(saved) = saved {
        let (was, is) = (letters::parts(&bytes), letters::parts(&saved));
        let main = is["word/document.xml"].replacen("Cny", "Cy", 1);
        assert_eq!(main, was["word/document.xml"]);
        let others = |all: &std::collections::BTreeMap<String, String>| {
            let mut all = all.clone();
            all.remove("word/document.xml");
            all
        };
        assert_eq!(others(&is), others(&was));
    }
    count
}

/// Bookmarks that only seem to have a name or number of their own, with one that
/// is clear for all that.
#[test]
fn aliases_leave_a_file_as_it_was() {
    let good = pair("7", "Good", "Cy");
    let one = pair("4", "One", "Ada");
    let end = r#"<w:p><w:bookmarkEnd w:id="4"/><w:r><w:t>x</w:t></w:r></w:p>"#;
    let two = |id: &str| one.clone() + &pair(id, "Two", "Bea") + &good;
    let cases = [
        (one.clone() + &pair("5", "&#x6F;NE", "Bea") + &good, 1),
        (two("4"), 1),
        (two("&#x34;"), 1),
        (two("+4"), 1),
        (two(" 4\n"), 1),
        (two("0000000000000000000000000000004"), 1),
        (
            pair("0", "One", "Ada") + &pair("-0", "Two", "Bea") + &good,
            1,
        ),
        // The end alone is there twice.
        (one.clone() + end + &good, 1),
        (one.clone() + &end.replace('4', "&#52;") + &good, 1),
        // Not the same number, or none.
        (two("4x"), 2),
        (two("-4"), 2),
        (two("4294967300"), 3),
        // One bookmark whose two tags are spelled differently is left alone.
        (one.replacen(r#""4""#, r#""04""#, 1) + &good, 1),
    ];
    for (body, count) in cases {
        assert_eq!(beside(&body), count, "{body}");
    }
}

/// What two places in the text cannot say: the columns of a table that are meant,
/// and where an edge was before custom XML around it went.
#[test]
fn bookmarks_that_say_more_are_left_alone() {
    let good = pair("7", "Good", "Cy");
    let plain = r#"<w:bookmarkStart w:id="4" w:name="One"/>"#;
    let columns = plain.replace("/>", r#" w:colFirst="0" w:colLast="1"/>"#);
    let displaced = plain.replace("/>", r#" w:displacedByCustomXml="next"/>"#);
    let cell = |inside: &str| {
        format!(
            r#"<w:tc><w:tcPr><w:tcW w:w="100" w:type="dxa"/></w:tcPr><w:p>{inside}<w:r><w:t>x</w:t></w:r></w:p></w:tc>"#
        )
    };
    let end = r#"<w:bookmarkEnd w:id="4"/>"#;
    let table = format!(
        r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="100"/><w:gridCol w:w="100"/></w:tblGrid><w:tr>{}{}</w:tr></w:tbl>"#,
        cell(&columns),
        cell(end),
    );
    assert_eq!(beside(&(table + &good)), 1);
    let end_displaced = end.replace("/>", r#" w:displacedByCustomXml="prev"/>"#);
    for (start, end) in [(displaced.as_str(), end), (plain, &end_displaced)] {
        let own = format!("<w:p>{start}<w:r><w:t>Ada</w:t></w:r>{end}</w:p>");
        assert_eq!(beside(&(own + &good)), 1);
    }
}

/// The same bookmark in each of two ways to show one thing, of which a program
/// takes the first that it knows. Neither is taken for the bookmark of the text.
#[test]
fn both_ways_to_show_a_thing_are_kept() {
    let good = pair("7", "Good", "Cy");
    let own = |word: &str| {
        format!(
            r#"<w:bookmarkStart w:id="4" w:name="One"/><w:r><w:t>{word}</w:t></w:r><w:bookmarkEnd w:id="4"/>"#
        )
    };
    const MC: &str = r#"xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:known="http://schemas.microsoft.com/office/word/2010/wordml" xmlns:new="urn:example:new""#;
    for needs in ["known", "new"] {
        for (open, close) in [("<w:p>", "</w:p>"), ("", "")] {
            let inside = |word: &str| match open {
                "" => format!("<w:p>{}</w:p>", own(word)),
                _ => own(word),
            };
            let both = format!(
                r#"{open}<mc:AlternateContent {MC}><mc:Choice Requires="{needs}">{}</mc:Choice><mc:Fallback>{}</mc:Fallback></mc:AlternateContent>{close}"#,
                inside("New"),
                inside("Old"),
            );
            assert_eq!(beside(&(both + &good)), 1, "{needs} {open}");
        }
    }
    // An edge in each is no pair.
    let halves = format!(
        r#"<w:p><mc:AlternateContent {MC}><mc:Choice Requires="new"><w:bookmarkStart w:id="4" w:name="One"/></mc:Choice><mc:Fallback><w:bookmarkEnd w:id="4"/></mc:Fallback></mc:AlternateContent></w:p>"#
    );
    assert_eq!(beside(&(halves + &good)), 1);
}

/// The same name in the body and a header is one too many, however it is spelled.
/// The same number is not.
#[test]
fn a_name_is_of_the_whole_file() {
    let own = pair("4", "One", "Ada");
    let bytes = letters::file("word/header1.xml", &own[5..own.len() - 6]);
    for (name, count) in [("Two", 2), ("one", 0), ("&#79;ne", 0)] {
        let zip = zip::Archive::open(&bytes).unwrap();
        let mut out = zip::Writer::new(0);
        for part in zip.names() {
            let mut data = zip.read(part).unwrap().unwrap();
            if part == letters::MAIN {
                let xml = String::from_utf8(data).unwrap();
                let first = format!("<w:body>{}", pair("4", name, "Bea"));
                data = xml.replacen("<w:body>", &first, 1).into_bytes();
            }
            out.add(part, &data);
        }
        assert_eq!(open(out.finish()).1, count, "{name}");
    }
}

/// A file whose header is the part `path`, which the main part calls `target`, and
/// is that of two sections. The id that the main part has for it is another thing in
/// the header.
fn with_header_at(path: &str, target: &str) -> Vec<u8> {
    let own = pair("4", "One", "Ada");
    let bytes = letters::file("word/header1.xml", &own[5..own.len() - 6]);
    let zip = zip::Archive::open(&bytes).unwrap();
    let mut out = zip::Writer::new(0);
    for part in zip.names() {
        let mut xml = String::from_utf8(zip.read(part).unwrap().unwrap()).unwrap();
        xml = xml.replace(r#"Target="header1.xml""#, &format!(r#"Target="{target}""#));
        xml = xml.replace("/word/header1.xml", &format!("/{path}"));
        if part == letters::MAIN {
            // Another section, which goes on with the header of the first.
            let at = xml.rfind("<w:sectPr").unwrap();
            let first = xml[at..xml.rfind("</w:body>").unwrap()].to_string();
            let first = format!(
                "<w:p><w:pPr>{first}</w:pPr></w:p>{}",
                pair("9", "Two", "Bea")
            );
            let named = r#"<w:headerReference w:type="default" r:id="ownheader"/>"#;
            xml = xml[..at].to_string() + &first + &xml[at..].replacen(named, "", 1);
        }
        let name = part.replace("word/header1.xml", path);
        out.add(&name, xml.as_bytes());
    }
    let links = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="ownheader" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://example.invalid/other" TargetMode="External"/></Relationships>"#;
    let (dir, file) = path.rsplit_once('/').unwrap();
    out.add(&format!("{dir}/_rels/{file}.rels"), links.as_bytes());
    out.finish()
}

#[test]
fn a_header_is_found_by_the_part_that_names_it() {
    const HEAD: &str = "word/heads/own-head.xml";
    let bytes = with_header_at(HEAD, "heads/own-head.xml");
    let mut doc = docx::read(&bytes).unwrap();
    doc.keep_in_bounds();
    assert_eq!(doc.sections().len(), 2);
    let source = DocxSource::new(bytes.clone());
    assert_eq!(source.identify_with_bookmarks(&mut doc), 2);
    let at = letters::find(&doc, StoryId::Header, "Ada");
    letters::edit(&mut doc, StoryId::Header, at, (0, "n"));
    let saved = patched(&source, &doc, 0).unwrap();
    let (was, mut is) = (letters::parts(&bytes), letters::parts(&saved));
    let head = is.get_mut(HEAD).unwrap();
    let bookmark = r#"<w:bookmarkStart w:id="4" w:name="One"/><w:r><w:t>nAda</w:t></w:r><w:bookmarkEnd w:id="4"/>"#;
    assert!(head.contains(bookmark), "{head}");
    *head = head.replacen("nAda", "Ada", 1);
    assert_eq!(is, was);
    let back = docx::read(&saved).unwrap();
    assert_eq!(back.sections().len(), 2);
    assert_eq!(back.story(StoryId::Header).paras[0].text, "nAda");
}

/// Quill does not find a header by a way that goes up, and shows none. An edit of the
/// text leaves it as it is, and its bookmark is not followed.
#[test]
fn a_header_that_is_not_found_is_left_alone() {
    let bytes = with_header_at("heads/own-head.xml", "../heads/own-head.xml");
    let mut doc = docx::read(&bytes).unwrap();
    doc.keep_in_bounds();
    let source = DocxSource::new(bytes.clone());
    assert_eq!(source.identify_with_bookmarks(&mut doc), 1);
    let at = letters::find(&doc, StoryId::Main, "Bea");
    letters::edit(&mut doc, StoryId::Main, at, (0, "n"));
    let saved = patched(&source, &doc, 0).unwrap();
    let (was, mut is) = (letters::parts(&bytes), letters::parts(&saved));
    let main = is.get_mut(letters::MAIN).unwrap();
    *main = main.replacen("nBea", "Bea", 1);
    assert_eq!(is, was);
    assert!(!source.survives_rewrite());
}

fn original() -> Document {
    let (doc, n) = open(fixture::package(&pair("4", "One", "Aé")));
    assert_eq!(n, 1);
    assert_eq!(edges(&doc).len(), 2);
    doc
}
fn edges(
    doc: &Document,
) -> Vec<(
    usize,
    usize,
    quill_core::bookmark::Side,
    quill_core::bookmark::Bookmark,
)> {
    let mut out = vec![];
    for (i, p) in doc.main.paras.iter().enumerate() {
        for e in p.bookmarks.all() {
            out.push((i, e.at, e.side, doc.bookmark(e.id).unwrap().clone()));
        }
    }
    out
}
#[test]
fn native_recovery_payload() {
    let doc = original();
    let saved = native::write_owned(doc.clone(), 0);
    assert_eq!(edges(&native::read(&saved).unwrap()), edges(&doc))
}

#[test]
fn whole_docx_body() {
    let doc = original();
    let (again, _) = open(docx::write(&doc, 0));
    assert_eq!(edges(&again), edges(&doc))
}
