//! A DOCX Quill did not write must keep everything that was not edited.
//! These compare the packages themselves: two imported documents can both
//! lack what the first import already lost.

use quill_core::{Position, StoryId};
use quill_formats::docx::patch::patched;
use quill_formats::docx::source::{DocxSource, is_at_risk};
use quill_formats::{
    Format, Opening, docx, load_as, load_reported, save_checked, save_docx_package, zip,
};

#[path = "support/docx_audit.rs"]
mod fixtures;

const MAIN: &str = "word/document.xml";

fn parts(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let zip = zip::Archive::open(bytes).unwrap();
    let mut parts: Vec<_> = zip
        .names()
        .map(|name| (name.to_string(), zip.read(name).unwrap().unwrap()))
        .collect();
    parts.sort();
    parts
}

/// Type "!" after "First", write it into the source, and require that only
/// that text differs from the source package.
fn typing_changes_only_its_text(label: &str, body: &str) {
    let input = std::env::temp_dir().join(format!("quill-keep-{label}-{}", std::process::id()));
    let source = fixtures::package(body);
    std::fs::write(&input, &source).unwrap();
    let (mut doc, report) = load_reported(&input, true).unwrap();
    std::fs::remove_file(&input).unwrap();
    let chp = doc.main.paras[0].chp_at(0);
    doc.insert_text(StoryId::Main, Position::new(0, 5), "!", chp);
    let saved = patched(&report.docx.unwrap(), &doc, 0)
        .unwrap()
        .into_owned();

    let mut expected = parts(&source);
    let main = expected.iter_mut().find(|(name, _)| name == MAIN).unwrap();
    let xml = String::from_utf8(main.1.clone()).unwrap();
    assert_eq!(xml.matches("<w:t>First</w:t>").count(), 1);
    main.1 = xml
        .replace("<w:t>First</w:t>", "<w:t>First!</w:t>")
        .into_bytes();
    let saved = parts(&saved);
    let names = |parts: &[(String, Vec<u8>)]| -> Vec<String> {
        parts.iter().map(|(name, _)| name.clone()).collect()
    };
    assert_eq!(names(&saved), names(&expected));
    for ((name, saved), (_, expected)) in saved.iter().zip(&expected) {
        assert_eq!(
            String::from_utf8_lossy(saved),
            String::from_utf8_lossy(expected),
            "{name}"
        );
    }
}

#[test]
fn p02_typing_beside_an_unknown_part_keeps_it() {
    typing_changes_only_its_text("p02", fixtures::PLAIN);
}

#[test]
fn p03_typing_beside_word_structures_keeps_them() {
    typing_changes_only_its_text("p03", fixtures::RICH);
}

/// The source of a .docx with these bytes, as Open keeps it.
fn opened(label: &str, bytes: &[u8]) -> std::sync::Arc<DocxSource> {
    let path =
        std::env::temp_dir().join(format!("quill-source-{label}-{}.docx", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    let source = load_reported(&path, true).unwrap().1.docx.unwrap();
    assert_eq!(is_at_risk(&path), !source.survives_rewrite());
    std::fs::remove_file(&path).unwrap();
    assert_eq!(source.bytes(), bytes);
    source
}

#[test]
fn p01_an_unchanged_document_saves_as_the_same_archive() {
    for (label, body) in [("plain", fixtures::PLAIN), ("rich", fixtures::RICH)] {
        let bytes = fixtures::package(body);
        let source = opened(&format!("p01-{label}"), &bytes);
        assert!(source.is_plain_document());
        let copy = std::env::temp_dir().join(format!("quill-p01-{label}-{}", std::process::id()));
        save_docx_package(&source, &copy, None).unwrap();
        assert_eq!(std::fs::read(&copy).unwrap(), bytes);
        std::fs::remove_file(copy).unwrap();
    }
}

/// The plain package has no import warning, so only comparing the packages
/// can tell that a rewrite would lose its custom XML.
#[test]
fn a_file_with_more_than_quill_writes_is_at_risk() {
    for (label, body) in [("plain", fixtures::PLAIN), ("rich", fixtures::RICH)] {
        assert!(!opened(&format!("risk-{label}"), &fixtures::package(body)).survives_rewrite());
    }
    let missing = std::path::Path::new("/nowhere/at all.docx");
    assert!(!is_at_risk(missing));
}

/// One added thing at a time, in a file Quill wrote and that is safe
/// without it.
#[test]
fn each_unknown_thing_alone_puts_a_file_at_risk() {
    let doc = quill_core::text::from_plain_text("First");
    let base = quill_formats::docx::write(&doc, 1_700_000_000);
    assert!(opened("base", &base).survives_rewrite());
    let with = |part: &str, from: &str, to: &str| {
        let mut z = zip::Writer::new(0);
        for (name, mut data) in parts(&base) {
            if name == part {
                let xml = String::from_utf8(data).unwrap();
                assert!(xml.contains(from), "{part} has no {from}");
                data = xml.replacen(from, to, 1).into_bytes();
            }
            z.add(&name, &data);
        }
        z.finish()
    };
    let changed = [
        ("attribute", MAIN, "<w:p>", r#"<w:p w:rsidR="11223344">"#),
        ("comment", MAIN, "<w:body>", "<w:body><!-- note -->"),
        (
            "property",
            "docProps/core.xml",
            "</cp:coreProperties>",
            "<cp:revision>4</cp:revision></cp:coreProperties>",
        ),
        (
            "setting",
            "word/settings.xml",
            "</w:settings>",
            "<w:unknown/></w:settings>",
        ),
    ];
    for (label, part, from, to) in changed {
        let source = opened(label, &with(part, from, to));
        assert!(!source.survives_rewrite(), "{label}");
    }
    let mut z = zip::Writer::new(0);
    for (name, data) in parts(&base).iter().chain(&parts(&base)[..1]) {
        z.add(name, data);
    }
    assert!(!opened("duplicate", &z.finish()).survives_rewrite());
}

/// The released .qwp files, each saved as a .docx, by its name.
fn converted(change: impl Fn(&mut quill_core::Document)) -> Vec<(String, Vec<u8>)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/qwp-baseline");
    let files = std::fs::read_dir(dir).unwrap();
    let mut out = Vec::new();
    for path in files.map(|entry| entry.unwrap().path()) {
        if !path
            .extension()
            .is_some_and(|ext| ext == "qwp" || ext == "qwt")
        {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let mut doc = quill_formats::load(&path).unwrap();
        change(&mut doc);
        let label = std::thread::current().name().unwrap_or("").to_string();
        let saved = std::env::temp_dir().join(format!(
            "quill-own-{}-{label}-{name}.docx",
            std::process::id()
        ));
        save_checked(&doc, &saved, Format::Docx).unwrap();
        out.push((name, std::fs::read(&saved).unwrap()));
        std::fs::remove_file(saved).unwrap();
    }
    assert_eq!(out.len(), 10);
    out
}

/// The released file with bookmarks and the fields of a form. Quill reads those
/// from a .docx only with its switches on.
const NEEDS_SWITCHES: &str = "word-features.qwp";

/// `bytes`, made from the released file `name`, read with all it holds.
fn read_whole(name: &str, bytes: &[u8]) -> quill_core::Document {
    if name != NEEDS_SWITCHES {
        return docx::read(bytes).unwrap();
    }
    let label = std::thread::current().name().unwrap_or("").to_string();
    let path =
        std::env::temp_dir().join(format!("quill-whole-{}-{label}.docx", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    let opening = Opening {
        reads_bookmarks: true,
        reads_fields: true,
        ..Opening::default()
    };
    let doc = load_as(&path, opening).unwrap().0;
    std::fs::remove_file(path).unwrap();
    doc
}

/// Opens and saves `bytes`, made from the released file `name`, again and says
/// where the first part to differ does, with the bytes around that.
fn first_difference(name: &str, bytes: &[u8]) -> Option<String> {
    let mut doc = read_whole(name, bytes);
    doc.keep_in_bounds();
    let again = std::env::temp_dir().join(format!(
        "quill-again-{}-{}.docx",
        std::process::id(),
        std::thread::current().name().unwrap_or("")
    ));
    save_checked(&doc, &again, Format::Docx).unwrap();
    let again_bytes = std::fs::read(&again).unwrap();
    std::fs::remove_file(again).unwrap();
    let (was, is) = (parts(bytes), parts(&again_bytes));
    if was.iter().map(|p| &p.0).ne(is.iter().map(|p| &p.0)) {
        return Some("the parts have other names".into());
    }
    let mut both = was
        .iter()
        .zip(&is)
        .filter(|(a, _)| a.0 != "docProps/core.xml");
    let ((name, was), (_, is)) = both.find(|(a, b)| a.1 != b.1)?;
    let at = was.iter().zip(is).take_while(|(a, b)| a == b).count();
    let around = |xml: &[u8]| {
        let near = at.saturating_sub(40)..(at + 80).min(xml.len());
        String::from_utf8_lossy(&xml[near]).into_owned()
    };
    Some(format!("{name}: {} became {}", around(was), around(is)))
}

/// A document Quill saved must stay one it can save again in place. One with
/// something that is read only with a switch must be kept from that without it.
#[test]
fn quill_reproduces_the_docx_files_it_writes() {
    for (name, bytes) in converted(|_| {}) {
        assert_eq!(first_difference(&name, &bytes), None, "{name}");
        let survives = opened(&name, &bytes).survives_rewrite();
        assert_eq!(survives, name != NEEDS_SWITCHES, "{name}");
    }
}

/// The same on a system whose default font is not one the file names. That
/// font must not join the file's list because the file was opened there.
/// The instruction of each field in a main part, in order, with its result.
fn fields(bytes: &[u8]) -> Vec<(String, String)> {
    let zip = zip::Archive::open(bytes).unwrap();
    let xml = String::from_utf8(zip.read(MAIN).unwrap().unwrap()).unwrap();
    let texts = |xml: &str, tag: &str| -> String {
        let open = format!("<{tag}");
        let found = xml.split(&open).skip(1);
        let found = found.filter(|rest| rest.starts_with(['>', ' ']));
        let found = found.filter_map(|rest| rest.split_once('>')?.1.split_once("</"));
        found.map(|(text, _)| text).collect()
    };
    let mut open: Vec<(usize, usize)> = Vec::new();
    let mut out = Vec::new();
    for (at, tag) in xml.match_indices("w:fldCharType=\"") {
        let kind = xml[at + tag.len()..].split('"').next().unwrap();
        match kind {
            "begin" => open.push((at, at)),
            "separate" => open.last_mut().unwrap().1 = at,
            _ => {
                let (begin, separate) = open.pop().expect("an end of a field that began");
                out.push((
                    texts(&xml[begin..separate], "w:instrText"),
                    texts(&xml[separate..at], "w:t"),
                ));
            }
        }
    }
    assert!(open.is_empty(), "a field without an end");
    out
}

/// A field's instruction, its result and where it begins and ends all come
/// back from a save, in the document and in the file.
#[test]
fn fields_keep_their_instructions_results_and_bounds() {
    use quill_core::contents::field_pairs;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/qwp-baseline/field-markers.qwp");
    let doc = quill_formats::load(&path).unwrap();
    let pairs = |doc: &quill_core::Document| {
        let paras = &doc.main.paras;
        let pairs = field_pairs(paras).into_iter().map(|pair| {
            let marker = |para: usize, at: &std::ops::Range<usize>| {
                (para, at.clone(), paras[para].text[at.clone()].to_string())
            };
            (
                marker(pair.first, &(pair.start.start..pair.start.end)),
                marker(pair.last, &(pair.end.start..pair.end.end)),
            )
        });
        pairs.collect::<Vec<_>>()
    };
    let expected = pairs(&doc);
    assert!(!expected.is_empty());
    let files = converted(|_| {});
    let (_, first) = files
        .iter()
        .find(|(name, _)| name == "field-markers.qwp")
        .unwrap();
    let mut file = first.clone();
    let written = fields(&file);
    assert!(!written.is_empty());
    assert!(
        written
            .iter()
            .any(|(code, result)| !code.trim().is_empty() && !result.is_empty())
    );
    for _ in 0..2 {
        let back = docx::read(&file).unwrap();
        assert_eq!(pairs(&back), expected);
        let texts = |doc: &quill_core::Document| -> Vec<String> {
            doc.main.paras.iter().map(|p| p.text.clone()).collect()
        };
        assert_eq!(texts(&back), texts(&doc));
        file = docx::write(&back, 0);
        assert_eq!(fields(&file), written);
    }
}

#[test]
fn the_default_font_of_a_system_stays_out_of_the_files_opened_on_it() {
    let own = quill_core::default_font();
    let other = "Some Other Default";
    for (name, bytes) in converted(|doc| {
        for font in doc.fonts.iter_mut().filter(|f| f.eq_ignore_ascii_case(own)) {
            *font = other.to_string();
        }
    }) {
        let doc = quill_formats::docx::read(&bytes).unwrap();
        assert!(
            !doc.fonts.iter().any(|f| f == own),
            "{name}: {:?}",
            doc.fonts
        );
        assert_eq!(first_difference(&name, &bytes), None, "{name}");
        let survives = opened(&format!("default-{name}"), &bytes).survives_rewrite();
        assert_eq!(survives, name != NEEDS_SWITCHES, "{name}");
    }
}

/// The fonts a file lists stay, in its order and spelling, whether used or
/// not, and a font it uses without listing it joins them.
#[test]
fn declared_and_used_fonts_are_kept() {
    let mut doc = quill_core::text::from_plain_text("First");
    doc.fonts = vec!["helvetica".into(), "Never Used".into(), "Monaco".into()];
    let bytes = quill_formats::docx::write(&doc, 0);
    let mut z = zip::Writer::new(0);
    for (name, mut data) in parts(&bytes) {
        if name == MAIN {
            let xml = String::from_utf8(data).unwrap();
            let run = r#"<w:r><w:rPr><w:rFonts w:ascii="Unlisted" w:hAnsi="Unlisted"/></w:rPr>"#;
            data = xml.replacen("<w:r>", run, 1).into_bytes();
        }
        z.add(&name, &data);
    }
    let back = quill_formats::docx::read(&z.finish()).unwrap();
    let names = ["helvetica", "Never Used", "Monaco", "Unlisted"];
    assert_eq!(back.fonts, names);
    let font = back.main.paras[0].chp_of_char(0).font;
    assert_eq!(back.font_name(font), "Unlisted");
}

/// A kept object that declares its own namespaces further in must not gain
/// the ones around it, or its file would change each time it is saved.
#[test]
fn a_kept_shape_reads_back_as_it_was_written() {
    let shape = r#"<w:p><w:r><mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"><mc:Choice xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" Requires="wps"><w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" distT="0" distB="0" distL="0" distR="0"><wp:extent cx="914400" cy="914400"/><wp:docPr id="1" name="Star"/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:cNvSpPr/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="914400" cy="914400"/></a:xfrm><a:prstGeom prst="star5"><a:avLst/></a:prstGeom></wps:spPr><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing></mc:Choice></mc:AlternateContent></w:r></w:p>"#;
    let doc = quill_formats::docx::read(&fixtures::package(shape)).unwrap();
    let written = quill_formats::docx::write(&doc, 0);
    let main = parts(&written).into_iter().find(|(name, _)| name == MAIN);
    let main = String::from_utf8(main.unwrap().1).unwrap();
    assert!(main.contains(r#"prst="star5""#), "the shape was not kept");
    assert!(opened("shape", &written).survives_rewrite());
}

#[test]
fn a_style_followed_by_itself_stays_so() {
    let mut doc = quill_core::Document::new();
    let ids: Vec<_> = ["heading 1", "Title", "Caption"]
        .map(|name| doc.styles.find(name).unwrap())
        .into();
    for &id in &ids {
        doc.styles.styles[id as usize].next = id;
    }
    let bytes = quill_formats::docx::write(&doc, 0);
    let back = quill_formats::docx::read(&bytes).unwrap();
    for name in ["heading 1", "Title", "Caption"] {
        let id = back.styles.find(name).unwrap();
        assert_eq!(back.styles.get(id).next, id, "{name}");
    }
    assert!(opened("next", &bytes).survives_rewrite());
}

/// Letters smaller than Quill allows are brought up to size on opening. An
/// Undo of everything since is still known to be the file as it was.
#[test]
fn undo_gives_back_a_file_with_sizes_out_of_range() {
    let small = r#"<w:p><w:r><w:rPr><w:sz w:val="1"/></w:rPr><w:t>First</w:t></w:r></w:p>"#;
    let input = std::env::temp_dir().join(format!("quill-small-{}.docx", std::process::id()));
    std::fs::write(&input, fixtures::package(small)).unwrap();
    let (opened, report) = load_reported(&input, true).unwrap();
    std::fs::remove_file(&input).unwrap();
    let source = report.docx.unwrap();
    let mut doc = opened.clone();
    doc.split_paragraph(StoryId::Main, Position::new(0, 2));
    let saved = patched(&source, &doc, 0).unwrap().into_owned();
    let edited = source.edited(saved, &doc);
    let back = patched(&edited, &opened, 0).unwrap();
    assert!(parts(&back) == parts(source.bytes()));
}
