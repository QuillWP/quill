//! Which bookmarks of a .docx are clear however their numbers are spelled, and what
//! is said of those that a document does not have.

#[allow(dead_code)]
#[path = "support/letters.rs"]
mod letters;
use letters::fixture;
use quill_core::{Document, bookmark::Side};
use quill_formats::docx::source::{DocxSource, LeftOut};
use quill_formats::{Opening, docx, load_as, report, zip};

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
fn two_distinct() {
    assert_eq!(count("5", "Two"), 2)
}
#[test]
fn literal_space() {
    assert_eq!(count(" 4 ", "Two"), 0)
}
#[test]
fn referenced_tab() {
    assert_eq!(count("&#9;4", "Two"), 0)
}
#[test]
fn referenced_linefeed() {
    assert_eq!(count("4&#10;", "Two"), 0)
}
#[test]
fn referenced_return() {
    assert_eq!(count("&#xD;4", "Two"), 0)
}
#[test]
fn simple_span() {
    let body =
        pair("4", "One", "Ada").replace("</w:r>", "</w:r></w:p><w:p><w:r><w:t>Bea</w:t></w:r>");
    let (doc, n) = open(fixture::package(&body));
    assert_eq!(n, 1);
    let a = doc.main.paras[0].bookmarks.all();
    let b = doc.main.paras[1].bookmarks.all();
    assert_eq!((a.len(), b.len()), (1, 1));
    assert_eq!(a[0].id, b[0].id);
    assert_eq!((a[0].at, b[0].at), (0, 3));
}
#[test]
fn independent_neighbor() {
    let good = pair("4", "One", "Ada");
    let other =
        pair("5", "Two", "Bea").replace("w:name=", r#"w:displacedByCustomXml="next" w:name="#);
    let body = (good + &other).replace("</w:p><w:p>", "");
    let (doc, n) = open(fixture::package(&body));
    assert_eq!(n, 1);
    let edges = doc.main.paras[0].bookmarks.all();
    assert_eq!(edges.len(), 2);
    assert_eq!(doc.bookmark(edges[0].id).unwrap().name, "One");
}

/// Each is another way to write 4, or no number at all. Neither is taken for one of
/// its own, and the bookmark beside it is followed only if it cannot be the same.
#[test]
fn numbers_with_space_or_signs() {
    let same = [
        "&#x9;4",
        "4&#xA;",
        "&#x0D;4",
        "&#32;4",
        "+4",
        "&#9;+04&#10;",
        " \t4",
    ];
    for id in same {
        assert_eq!(count(id, "Two"), 0, "{id}");
    }
    for id in [
        "&#160;4", "4&#8195;", "4&#10;2", "4 2", "&#9;", "-4", "&#9;5",
    ] {
        assert_eq!(count(id, "Two"), 1, "{id}");
    }
    let zero = pair("0", "One", "Ada") + &pair("-0&#9;", "Two", "Bea");
    assert_eq!(open(fixture::package(&zero)).1, 0);
    // One more end is enough.
    let end = r#"<w:p><w:r><w:t>x</w:t></w:r><w:bookmarkEnd w:id="&#13;4"/></w:p>"#;
    let both = pair("4", "One", "Ada") + &pair("5", "Two", "Bea") + end;
    let (doc, n) = open(fixture::package(&both));
    assert_eq!(n, 1);
    let id = doc.bookmarks_in_text()[0];
    assert_eq!(doc.bookmark(id).unwrap().name, "Two");
}

/// Both edges are in one part, but in two notes.
#[test]
fn a_bookmark_is_in_one_note() {
    let start = r#"<w:bookmarkStart w:id="4" w:name="One"/><w:r><w:t>Ada</w:t></w:r>"#;
    let bytes = letters::file("word/footnotes.xml", start);
    let more = r#"<w:footnote w:id="5"><w:p><w:r><w:t>Bea</w:t></w:r><w:bookmarkEnd w:id="4"/></w:p></w:footnote></w:footnotes>"#;
    let mark = r#"<w:p><w:r><w:t>Also</w:t><w:footnoteReference w:id="5"/></w:r></w:p>"#;
    let from = zip::Archive::open(&bytes).unwrap();
    let mut to = zip::Writer::new(0);
    for name in from.names() {
        let xml = String::from_utf8(from.read(name).unwrap().unwrap()).unwrap();
        let xml = xml.replace("</w:footnotes>", more);
        let xml = xml.replacen("<w:sectPr", &format!("{mark}<w:sectPr"), 1);
        to.add(name, xml.as_bytes());
    }
    let (doc, n) = open(to.finish());
    assert_eq!(n, 0);
    assert!(doc.notes.paras.iter().any(|para| para.text.contains("Bea")));
}

/// What a document lacks of the bookmarks in its file, and what is said when that is
/// opened, with the bookmarks followed and without.
#[test]
fn what_is_left_out_is_known() {
    let odd = pair("05", "Two", "Bea");
    let clear = pair("4", "One", "Ada");
    let hidden = |id: &str, name: &str| pair(id, name, "Cy");
    let far = pair("6", "Far", "Di").replace("w:name=", r#"w:colFirst="0" w:name="#);
    let plain = "<w:p><w:r><w:t>Ada</w:t></w:r></w:p>".to_string();
    let named = Some(report::BOOKMARKS);
    let some = Some(report::SOME_BOOKMARKS);
    use LeftOut::{Hidden, Named, Nothing};
    // Each is the text, and what is lacking and noted: as always, and when followed.
    let all = [
        (plain.clone(), (Nothing, None), (Nothing, None)),
        (hidden("7", "_GoBack"), (Nothing, None), (Nothing, None)),
        (clear.clone(), (Named, named), (Nothing, None)),
        (hidden("7", "_Toc7"), (Hidden, None), (Nothing, None)),
        (hidden("07", "_Toc7"), (Hidden, None), (Hidden, None)),
        (clear.clone() + &odd, (Named, named), (Named, some)),
        (
            clear.clone() + &hidden("07", "_Toc7"),
            (Named, named),
            (Hidden, None),
        ),
        (odd, (Named, named), (Named, named)),
        (far, (Named, named), (Named, named)),
    ];
    let path = std::env::temp_dir().join(format!("quill-left-out-{}.docx", std::process::id()));
    for (body, always, followed) in all {
        std::fs::write(&path, fixture::package(&body)).unwrap();
        for (reads_bookmarks, (lacks, note)) in [(false, always), (true, followed)] {
            let opening = Opening {
                reads_bookmarks,
                ..Opening::default()
            };
            let (doc, said) = load_as(&path, opening).unwrap();
            assert_eq!(said.bookmarks, lacks, "{reads_bookmarks} {body}");
            let notes = [report::BOOKMARKS, report::SOME_BOOKMARKS];
            let mut notes = said.notes().iter().copied().filter(|n| notes.contains(n));
            assert_eq!((notes.next(), notes.next()), (note, None), "{body}");
            assert!(reads_bookmarks || !doc.has_bookmarks());
        }
    }
    std::fs::remove_file(&path).unwrap();
}

/// A part that cannot be read may have more, and one in letters of two bytes with no
/// bookmark in it has none.
#[test]
fn a_part_that_cannot_be_read_is_not_taken_for_empty() {
    let bytes = fixture::package(&pair("4", "One", "Ada"));
    let wide = |xml: &str| -> Vec<u8> {
        let xml = format!("\u{feff}{xml}");
        xml.encode_utf16().flat_map(u16::to_le_bytes).collect()
    };
    let more = [
        (wide("<item/>"), 1, LeftOut::Nothing),
        (wide("<w:bookmarkStart/>"), 0, LeftOut::Unknown),
        (b"<bookmarkStart <".to_vec(), 0, LeftOut::Unknown),
    ];
    for (part, count, lacks) in more {
        let from = zip::Archive::open(&bytes).unwrap();
        let mut to = zip::Writer::new(0);
        for name in from.names() {
            to.add(name, &from.read(name).unwrap().unwrap());
        }
        to.add("other/part.xml", &part);
        let bytes = to.finish();
        let mut doc = docx::read(&bytes).unwrap();
        doc.keep_in_bounds();
        let source = DocxSource::new(bytes);
        assert_eq!(source.identify_with_bookmarks(&mut doc), count);
        assert_eq!(source.bookmarks_left_out(&doc), lacks);
        let sides = doc.main.paras[0].bookmarks.all().iter().map(|e| e.side);
        assert_eq!(sides.filter(|side| *side == Side::Start).count(), count);
    }
}
