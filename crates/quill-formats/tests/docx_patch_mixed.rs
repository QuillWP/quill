//! Edits of features that stand together are written into the .docx they were
//! made in: changes in a list in a table, a new footer beside edited text, a
//! header with a picture that sections share, and a field in a bookmark. Each
//! is saved twice, undone past both saves, done again, and opened anew.

#[path = "support/docx_audit.rs"]
mod fixtures;

use quill_core::props::CharProps;
use quill_core::{Document, Position, StoryId};
use quill_formats::docx::patch::patched;
use quill_formats::docx::source::DocxSource;
use quill_formats::{docx, xml, zip};
use std::collections::{BTreeMap, HashSet};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const MAIN: &str = "word/document.xml";
const HEADER: &str = "word/header1.xml";

const TABLE: &str = r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid><w:tr><w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr><w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="3"/></w:numPr></w:pPr><w:r><w:t>First item</w:t></w:r></w:p><w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="3"/></w:numPr></w:pPr><w:ins w:id = "4" w:author="Jane" w:date="2025-02-01T10:00:00Z"><w:r><w:t>Hers</w:t></w:r></w:ins></w:p></w:tc></w:tr></w:tbl>"#;
const FIELD: &str = r#"<w:p><w:r><w:t xml:space="preserve">See </w:t></w:r><w:bookmarkStart w:id="5" w:name="Here"/><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:bookmarkEnd w:id="5"/><w:r><w:t xml:space="preserve"> for more.</w:t></w:r></w:p>"#;
const PICTURE: &str = r#"<w:p><w:r><w:t xml:space="preserve">Top </w:t></w:r><w:r><w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"><wp:extent cx="95250" cy="95250"/><wp:docPr id="1" name="Dot"/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="1" name="Dot"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="rId1"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="95250" cy="95250"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#;
/// One black dot.
const DOT: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\0\0\0\0\x3a\x7e\x9b\x55\0\0\0\nIDATx\x9cc`\0\0\0\x02\0\x01\x48\xaf\xa4\x71\0\0\0\0IEND\xaeB`\x82";

fn parts(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let zip = zip::Archive::open(bytes).unwrap();
    let names = zip.names();
    names
        .map(|name| (name.to_string(), zip.read(name).unwrap().unwrap()))
        .collect()
}

fn text(parts: &BTreeMap<String, Vec<u8>>, name: &str) -> String {
    String::from_utf8(parts[name].clone()).unwrap()
}

/// A file with all of them. Its second section has the header of the first.
fn file() -> Vec<u8> {
    let link = |id: &str, kind: &str, to: &str| {
        format!(r#"<Relationship Id="{id}" Type="{R}/{kind}" Target="{to}"/>"#)
    };
    let kind = |name: &str, kind: &str| {
        format!(
            r#"<Override PartName="/word/{name}.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml"/>"#
        )
    };
    let word = "<w:p><w:r><w:t>Intro words</w:t></w:r></w:p>";
    let page = r#"<w:pgSz w:w="12240" w:h="15840"/>"#;
    let shared = r#"<w:headerReference w:type="default" r:id="rIdTop"/>"#;
    let first = format!("<w:p><w:pPr><w:sectPr>{shared}{page}</w:sectPr></w:pPr></w:p>");
    let body = format!(
        "{word}{TABLE}{FIELD}{first}{}{}<w:sectPr>{page}</w:sectPr>",
        fixtures::PLAIN,
        fixtures::RICH
    );
    let bytes = fixtures::package(&body);
    let mut all = parts(&bytes);
    let mut add = |name: &str, end: &str, more: String| {
        let with = text(&all, name).replace(end, &format!("{more}{end}"));
        all.insert(name.to_string(), with.into_bytes());
    };
    let png = r#"<Default Extension="png" ContentType="image/png"/>"#;
    let kinds = kind("header1", "header") + &kind("numbering", "numbering");
    let rels = "word/_rels/document.xml.rels";
    add("[Content_Types].xml", "</Types>", kinds);
    add(
        rels,
        "</Relationships>",
        link("rIdTop", "header", "header1.xml") + &link("rIdLists", "numbering", "numbering.xml"),
    );
    let types =
        text(&all, "[Content_Types].xml").replacen("<Override", &format!("{png}<Override"), 1);
    all.insert("[Content_Types].xml".into(), types.into_bytes());
    // Its own settings of the section come after those of the package.
    let main = text(&all, MAIN);
    let own = main.rfind("<w:sectPr").unwrap();
    let end = main.rfind("</w:body>").unwrap();
    all.insert(
        MAIN.into(),
        [&main[..own], &main[end..]].concat().into_bytes(),
    );
    let header = format!(r#"<w:hdr xmlns:w="{W}" xmlns:r="{R}">{PICTURE}</w:hdr>"#);
    all.insert(HEADER.into(), header.into_bytes());
    let links = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{}</Relationships>"#,
        link("rId1", "image", "media/dot.png")
    );
    all.insert("word/_rels/header1.xml.rels".into(), links.into_bytes());
    all.insert("word/media/dot.png".into(), DOT.to_vec());
    let lists = format!(
        r#"<w:numbering xmlns:w="{W}"><w:abstractNum w:abstractNumId="2"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl></w:abstractNum><w:num w:numId="3"><w:abstractNumId w:val="2"/></w:num></w:numbering>"#
    );
    all.insert("word/numbering.xml".into(), lists.into_bytes());
    let mut out = zip::Writer::new(0);
    for (name, data) in &all {
        out.add(name, data);
    }
    out.finish()
}

fn open(bytes: Vec<u8>) -> (DocxSource, Document) {
    let mut doc = docx::read(&bytes).unwrap();
    doc.keep_in_bounds();
    let source = DocxSource::new(bytes);
    source.identify(&mut doc);
    doc.author = "Me".into();
    (source, doc)
}

/// Every element of `at`, whatever it is in.
fn all<'a>(at: &'a xml::Element, out: &mut Vec<&'a xml::Element>) {
    out.push(at);
    at.elements().for_each(|inside| all(inside, out));
}

/// What has to be true of any package, as a reader of XML finds it: each id of
/// a relationship is there once and known where it is used, each part it goes
/// to is there, no two changes or bookmarks have one number, a bookmark has
/// both ends, and a list that is named is there.
fn assert_sound(bytes: &[u8]) {
    let parts = parts(bytes);
    let read = |name: &str| parts.get(name).map(|data| xml::parse(data).unwrap());
    let mut numbers = HashSet::new();
    let mut lists = HashSet::new();
    let lists_part = read("word/numbering.xml").unwrap();
    for list in lists_part.children_named("num") {
        assert!(lists.insert(list.attr("numId").unwrap().to_string()));
    }
    let texts = parts.keys().filter(|name| {
        let file = name.strip_prefix("word/").unwrap_or_default();
        !file.contains('/')
            && ["document", "header", "footer"]
                .iter()
                .any(|k| file.starts_with(k))
    });
    for name in texts {
        let links = read(
            &name
                .replace("word/", "word/_rels/")
                .replace(".xml", ".xml.rels"),
        );
        let mut known = BTreeMap::new();
        for link in links
            .iter()
            .flat_map(|links| links.children_named("Relationship"))
        {
            let to = link.attr("Target").unwrap();
            let id = link.attr("Id").unwrap().to_string();
            assert!(known.insert(id, to.to_string()).is_none(), "{name}");
            let part = to
                .strip_prefix("../")
                .map_or(format!("word/{to}"), str::to_string);
            assert!(parts.contains_key(&part), "{name} to {part}");
        }
        let root = read(name).unwrap();
        let mut elements = Vec::new();
        all(&root, &mut elements);
        let (mut starts, mut ends) = (Vec::new(), Vec::new());
        for element in elements {
            let id = || element.attr("id").unwrap().trim().to_string();
            match element.name.as_str() {
                "ins" | "del" | "rPrChange" => assert!(numbers.insert(id()), "{name} {}", id()),
                "bookmarkStart" => {
                    assert!(numbers.insert(id()), "{name}");
                    starts.push(id());
                }
                "bookmarkEnd" => ends.push(id()),
                "headerReference" | "footerReference" => assert!(known.contains_key(&id())),
                "blip" => assert!(known.contains_key(element.attr("embed").unwrap())),
                "numId" => assert!(lists.contains(element.attr("val").unwrap())),
                _ => {}
            }
        }
        assert_eq!(starts, ends, "{name}");
    }
}

fn para(doc: &Document, text: &str) -> usize {
    let mut paras = doc.main.paras.iter();
    paras.position(|para| para.text.contains(text)).unwrap()
}

fn type_at(doc: &mut Document, story: StoryId, (para, at): (usize, usize), text: &str) {
    let look = doc.story(story).paras[para].chp_at(at);
    let look = CharProps { rev: 0, ..look };
    doc.insert_text(story, Position::new(para, at), text, look);
}

/// Does `edits`, saving after each, and gives what the last save has. Only
/// the parts `changed` may differ from the file.
fn check(edits: &[fn(&mut Document)], changed: &[&str]) -> BTreeMap<String, Vec<u8>> {
    let (mut source, before) = open(file());
    let first = source.bytes().to_vec();
    assert_sound(&first);
    let mut doc = before.clone();
    for edit in edits {
        edit(&mut doc);
        let saved = patched(&source, &doc, 0).unwrap().into_owned();
        assert_sound(&saved);
        let mut back = docx::read(&saved).unwrap();
        back.keep_in_bounds();
        assert_eq!(back.main, doc.main);
        source = source.edited(saved, &doc);
    }
    let last = parts(source.bytes());
    for (name, was) in &parts(&first) {
        let is_same = last.get(name) == Some(was);
        assert_eq!(is_same, !changed.contains(&name.as_str()), "{name}");
    }
    // Undo past both saves, and Redo.
    assert!(patched(&source, &before, 0).unwrap() == first);
    let undone = source.edited(first, &before);
    let again = patched(&undone, &doc, 0).unwrap().into_owned();
    assert!(parts(&again) == last);
    // Opened anew, nothing is to be saved, and more can be.
    let (source, mut doc) = open(again);
    assert!(patched(&source, &doc, 0).unwrap() == source.bytes());
    edits[0](&mut doc);
    assert_sound(&patched(&source, &doc, 0).unwrap());
    last
}

const TYPES: &str = "[Content_Types].xml";
const LINKS: &str = "word/_rels/document.xml.rels";
const SETTINGS: &str = "word/settings.xml";

#[test]
fn changes_are_tracked_in_a_list_in_a_table() {
    let edits: [fn(&mut Document); 2] = [
        |doc| {
            doc.props.track_changes = true;
            let at = para(doc, "First");
            type_at(doc, StoryId::Main, (at, 5), " new");
        },
        |doc| {
            let at = para(doc, "Hers");
            type_at(doc, StoryId::Main, (at, 2), "--");
            let at = para(doc, "First");
            doc.delete(StoryId::Main, Position::new(at, 0), Position::new(at, 2));
        },
    ];
    let saved = check(&edits, &[MAIN, SETTINGS]);
    let main = text(&saved, MAIN);
    let hers = r#"<w:ins w:id = "4" w:author="Jane" w:date="2025-02-01T10:00:00Z">"#;
    assert_eq!(main.matches(hers).count(), 1);
    assert_eq!(main.matches(r#"w:author="Jane""#).count(), 2);
    assert!(main.contains(FIELD));
}

#[test]
fn a_new_footer_is_saved_with_text_and_changes() {
    let edits: [fn(&mut Document); 2] = [
        |doc| {
            doc.props.track_changes = true;
            type_at(doc, StoryId::Main, (0, 5), "!");
            type_at(doc, StoryId::Footer, (0, 0), "Foot");
        },
        |doc| {
            type_at(doc, StoryId::Main, (0, 0), "An ");
            let end = doc.story(StoryId::Footer).paras[0].text.len();
            type_at(doc, StoryId::Footer, (0, end), " two");
        },
    ];
    let saved = check(&edits, &[MAIN, SETTINGS, TYPES, LINKS]);
    let main = text(&saved, MAIN);
    // The header of the first section is still that of the second.
    assert_eq!(main.matches("<w:headerReference").count(), 1);
    assert!(text(&saved, "word/footer1.xml").contains("Foot"));
    assert!(main.contains(TABLE) && main.contains(FIELD));
}

#[test]
fn a_shared_header_with_a_picture_is_edited_once() {
    let edits: [fn(&mut Document); 2] = [
        |doc| type_at(doc, StoryId::Header, (0, 3), " left"),
        |doc| {
            doc.props.track_changes = true;
            let end = doc.story(StoryId::Header).paras[0].text.len();
            type_at(doc, StoryId::Header, (0, end), " right");
        },
    ];
    let saved = check(&edits, &[HEADER, SETTINGS]);
    let header = text(&saved, HEADER);
    let picture = |xml: &str| {
        let from = xml.find("<w:drawing>").unwrap();
        xml[from..xml.find("</w:drawing>").unwrap()].to_string()
    };
    assert_eq!(picture(&header), picture(PICTURE));
    assert!(!saved.contains_key("word/header2.xml"));
}

#[test]
fn text_is_typed_beside_a_bookmark_around_a_field() {
    let edits: [fn(&mut Document); 2] = [
        |doc| {
            let at = para(doc, "See ");
            type_at(doc, StoryId::Main, (at, 4), "page ");
        },
        |doc| {
            doc.props.track_changes = true;
            let at = para(doc, "See ");
            let after = doc.main.paras[at].text.find(" for").unwrap();
            type_at(doc, StoryId::Main, (at, after), " below");
        },
    ];
    let saved = check(&edits, &[MAIN, SETTINGS]);
    let main = text(&saved, MAIN);
    let field = &FIELD[FIELD.find("<w:r><w:fldChar").unwrap()..];
    let field = &field[..field.find("<w:bookmarkEnd").unwrap()];
    assert_eq!(main.matches(field).count(), 1, "{main}");
    assert!(main.contains(TABLE));
}

/// All of them in one save, and then again.
#[test]
fn all_of_them_are_saved_at_once() {
    fn all(doc: &mut Document) {
        doc.props.track_changes = true;
        for word in ["First", "Hers", "See ", "Intro"] {
            let at = para(doc, word);
            type_at(doc, StoryId::Main, (at, word.len()), "+");
        }
        type_at(doc, StoryId::Header, (0, 3), "+");
        type_at(doc, StoryId::Footer, (0, 0), "+");
    }
    fn more(doc: &mut Document) {
        let at = para(doc, "First");
        doc.format_chars(
            StoryId::Main,
            Position::new(at, 0),
            Position::new(at, 3),
            |c| {
                c.bold = true;
            },
        );
        doc.split_paragraph(StoryId::Main, Position::new(0, 6));
    }
    check(&[all, more], &[MAIN, HEADER, SETTINGS, TYPES, LINKS]);
}

/// `file` with a comment on a word and a footnote.
fn reviewed() -> Vec<u8> {
    let mut all = parts(&file());
    let mut add = |name: &str, end: &str, more: String| {
        let with = text(&all, name).replacen(end, &format!("{more}{end}"), 1);
        all.insert(name.to_string(), with.into_bytes());
    };
    let kind = |name: &str| {
        format!(
            r#"<Override PartName="/word/{name}.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{name}+xml"/>"#
        )
    };
    let link = |name: &str| {
        format!(r#"<Relationship Id="own{name}" Type="{R}/{name}" Target="{name}.xml"/>"#)
    };
    add(TYPES, "</Types>", kind("comments") + &kind("footnotes"));
    add(
        LINKS,
        "</Relationships>",
        link("comments") + &link("footnotes"),
    );
    let noted = r#"<w:p><w:r><w:t xml:space="preserve">Claim that </w:t></w:r><w:commentRangeStart w:id="0"/><w:r><w:t>needs</w:t></w:r><w:commentRangeEnd w:id="0"/><w:r><w:commentReference w:id="0"/></w:r><w:r><w:t xml:space="preserve"> proof</w:t></w:r><w:r><w:footnoteReference w:id="2"/></w:r><w:r><w:t>.</w:t></w:r></w:p>"#;
    add(MAIN, "<w:tbl>", noted.into());
    let words = |text: &str| format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>");
    let comments = format!(
        r#"<w:comments xmlns:w="{W}"><w:comment w:id="0" w:author="Jane" w:initials="J">{}</w:comment></w:comments>"#,
        words("Is it so?")
    );
    all.insert("word/comments.xml".into(), comments.into_bytes());
    let notes = format!(
        r#"<w:footnotes xmlns:w="{W}"><w:footnote w:type="separator" w:id="0"><w:p><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:type="continuationSeparator" w:id="1"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote><w:footnote w:id="2"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> Source here</w:t></w:r></w:p></w:footnote></w:footnotes>"#
    );
    all.insert("word/footnotes.xml".into(), notes.into_bytes());
    let mut out = zip::Writer::new(0);
    for (name, data) in &all {
        out.add(name, data);
    }
    out.finish()
}

type Action = (&'static str, fn(&mut Document));

/// What someone does to a report that others commented on, each in a place of
/// its own.
const ACTIONS: [Action; 10] = [
    ("body", |doc| type_at(doc, StoryId::Main, (0, 3), "+")),
    ("cell", |doc| {
        let at = para(doc, "item");
        type_at(doc, StoryId::Main, (at, 3), "+");
    }),
    ("list item", |doc| {
        let at = para(doc, "item");
        doc.split_paragraph(StoryId::Main, Position::new(at, doc.main.paras[at].len()));
        type_at(doc, StoryId::Main, (at + 1, 0), "Next");
    }),
    ("by a comment", |doc| {
        let at = para(doc, "needs");
        type_at(doc, StoryId::Main, (at, 2), "+");
    }),
    ("after a comment", |doc| {
        let at = para(doc, "needs");
        let end = doc.main.paras[at].text.find("needs").unwrap() + "needs. p".len();
        type_at(doc, StoryId::Main, (at, end + 4), "+");
    }),
    ("bold", |doc| {
        let at = para(doc, "for more");
        let (a, b) = (Position::new(at, 0), Position::new(at, 2));
        doc.format_chars(StoryId::Main, a, b, |look| look.bold = true);
    }),
    ("header", |doc| type_at(doc, StoryId::Header, (0, 3), "+")),
    ("footer", |doc| type_at(doc, StoryId::Footer, (0, 0), "+")),
    ("note", |doc| {
        let mut notes = doc.notes.paras.iter();
        let at = notes.position(|p| p.text.contains("Source")).unwrap();
        let end = doc.notes.paras[at].text.find("Source").unwrap() + "Source".len();
        type_at(doc, StoryId::Notes, (at, end + 2), "+");
    }),
    ("new paragraph", |doc| {
        doc.split_paragraph(StoryId::Main, Position::new(0, 0));
        type_at(doc, StoryId::Main, (0, 0), "Summary");
    }),
];

fn as_one_step(doc: &mut Document, action: fn(&mut Document)) {
    let caret = quill_core::Selection::caret(Position::new(0, 0));
    doc.begin("Edit", caret);
    action(doc);
    doc.commit(caret);
}

fn save(source: &DocxSource, doc: &Document) -> DocxSource {
    let bytes = patched(source, doc, 0).unwrap().into_owned();
    assert_sound(&bytes);
    let mut back = docx::read(&bytes).unwrap();
    back.keep_in_bounds();
    assert_eq!((&back.main, &back.notes), (&doc.main, &doc.notes));
    source.edited(bytes, doc)
}

/// `source`, saved from `first`, without what depends on the order of the edits
/// and means nothing: that spaces count, said of an edited text that has none at
/// its ends.
fn settled(source: &DocxSource, first: &DocxSource) -> BTreeMap<String, Vec<u8>> {
    let mut all = parts(source.bytes());
    let main = without_idle_spaces(&text(&all, MAIN), &text(&parts(first.bytes()), MAIN));
    all.insert(MAIN.into(), main.into_bytes());
    all
}

fn without_idle_spaces(main: &str, first: &str) -> String {
    const OPEN: &str = r#"<w:t xml:space="preserve">"#;
    let mut texts = main.split(OPEN);
    let mut out = texts.next().unwrap().to_string();
    for rest in texts {
        let end = rest.find("</w:t>").unwrap();
        let has_ends = rest[..end].trim() != &rest[..end] || end == 0;
        let is_old = first.contains(&format!("{OPEN}{}</w:t>", &rest[..end]));
        out += if has_ends || is_old { OPEN } else { "<w:t>" };
        out += rest;
    }
    out
}

#[test]
fn only_spaces_that_mean_nothing_are_left_out_of_a_comparison() {
    let keeps = r#"<w:t xml:space="preserve">"#;
    let without = |text: &str| without_idle_spaces(text, &format!("{keeps}old</w:t>"));
    for text in ["a ", " a", "", "old", "a\n"] {
        let text = format!("<w:p>{keeps}{text}</w:t></w:p>");
        assert_eq!(without(&text), text);
        assert_ne!(without(&text), without(&text.replace(keeps, "<w:t>")));
    }
    assert_eq!(without(&format!("{keeps}a b</w:t>")), "<w:t>a b</w:t>");
}

/// Each action after each other gives the same file with one save as with one
/// after each, and Undo gives back the file there was.
#[test]
fn any_two_actions_are_saved_together() {
    let pair = |one: &Action, two: &Action| {
        println!("{} and {}", one.0, two.0);
        let (source, mut doc) = open(reviewed());
        as_one_step(&mut doc, one.1);
        let first = save(&source, &doc);
        as_one_step(&mut doc, two.1);
        let (once, each) = (save(&source, &doc), save(&first, &doc));
        assert_eq!(settled(&once, &source), settled(&each, &source));
        while doc.undo().is_some() {}
        assert_eq!(parts(save(&once, &doc).bytes()), parts(source.bytes()));
    };
    std::thread::scope(|scope| {
        for (i, one) in ACTIONS.iter().enumerate() {
            let others = ACTIONS.iter().enumerate().filter(move |(k, _)| *k != i);
            scope.spawn(move || others.for_each(|(_, two)| pair(one, two)));
        }
    });
}

/// Text in a form, a note and a cell, with a save after each Undo and Redo.
#[test]
fn undo_and_redo_of_a_form_and_a_note_are_saved_one_by_one() {
    let form = r#"<w:p><w:sdt><w:sdtPr><w:id w:val="77"/><w:text/></w:sdtPr><w:sdtContent><w:r><w:t>Ada</w:t></w:r></w:sdtContent></w:sdt></w:p>"#;
    let mut all = parts(&reviewed());
    let main = text(&all, MAIN).replacen("<w:tbl>", &format!("{form}<w:tbl>"), 1);
    all.insert(MAIN.into(), main.into_bytes());
    let mut out = zip::Writer::new(0);
    for (name, data) in &all {
        out.add(name, data);
    }
    let (mut source, mut doc) = open(out.finish());
    let first = parts(source.bytes());
    let in_form: Action = ("form", |doc| {
        let at = para(doc, "Ada");
        type_at(doc, StoryId::Main, (at, 1), "+");
    });
    let named = |name: &str| *ACTIONS.iter().find(|(own, _)| *own == name).unwrap();
    let mut states = vec![first.clone()];
    for (_, action) in [in_form, named("note"), named("cell")] {
        as_one_step(&mut doc, action);
        source = save(&source, &doc);
        states.push(parts(source.bytes()));
    }
    assert!(text(&states[1], MAIN).contains(&form.replace("Ada", "A+da")));
    for k in [2, 1, 0, 1, 2, 3, 2, 3] {
        // Each is one step on or back.
        let has_all = states[k] == parts(source.bytes());
        assert!(!has_all);
        let now = states
            .iter()
            .position(|state| *state == parts(source.bytes()));
        let step = if now.unwrap() > k {
            doc.undo()
        } else {
            doc.redo()
        };
        assert!(step.is_some());
        source = save(&source, &doc);
        assert_eq!(parts(source.bytes()), states[k]);
    }
}

/// All of them, one after the other: with one save, with one after each, with
/// Undo and Redo past a save in the middle, and with more once it is opened
/// again. The comment, its words and its own text stay to the byte.
#[test]
fn a_whole_session_is_saved_and_goes_on_after_opening_again() {
    let (source, mut doc) = open(reviewed());
    let first = parts(source.bytes());
    let mut each = save(&source, &doc);
    for (_, action) in ACTIONS {
        as_one_step(&mut doc, action);
        each = save(&each, &doc);
    }
    let once = save(&source, &doc);
    assert_eq!(settled(&once, &source), settled(&each, &source));
    let last = parts(once.bytes());
    let changed: Vec<&str> = [MAIN, HEADER, "word/footnotes.xml", TYPES, LINKS].into();
    for (name, was) in &first {
        assert_eq!(
            last[name] != *was,
            changed.contains(&name.as_str()),
            "{name}"
        );
    }
    let xml = text(&first, MAIN);
    let ends = ["<w:commentRangeStart", "<w:footnoteReference"].map(|tag| xml.find(tag).unwrap());
    let noted = &xml[ends[0]..xml[..ends[1]].find("> proof").unwrap()];
    assert!(text(&last, MAIN).contains(noted));

    // Half of it is taken back past the last save, and done again.
    for _ in 0..5 {
        doc.undo().unwrap();
    }
    let half = save(&each, &doc);
    for _ in 0..5 {
        doc.redo().unwrap();
    }
    assert_eq!(parts(save(&half, &doc).bytes()), parts(each.bytes()));

    let (source, mut doc) = open(once.bytes().to_vec());
    for (_, action) in ACTIONS {
        as_one_step(&mut doc, action);
    }
    let again = save(&source, &doc);
    while doc.undo().is_some() {}
    assert_eq!(parts(save(&again, &doc).bytes()), last);
}
