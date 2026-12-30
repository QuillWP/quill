//! The .qwp compatibility promise (docs/qwp-compatibility.md): files that
//! released versions of Quill wrote keep opening as they were.
//!
//! Each `qwp-baseline/*.qwp` and `*.qwt` was written by Quill, by the
//! first release to write its format version (docs/qwp-compatibility.md),
//! and is never regenerated. Its `.txt`
//! describes what it must read as. Set `QUILL_BLESS_BASELINE=1` to rewrite
//! the descriptions, only when the description itself changes (the model
//! gains a field, or `common` describes documents differently), and read
//! the diff to be sure nothing else did.

use std::path::{Path, PathBuf};

mod common;

/// The baseline files, in name order.
fn baseline() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/qwp-baseline");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "qwp" || e == "qwt"))
        .collect();
    files.sort();
    files
}

/// Everything about `doc`, one line per property.
fn description(doc: &quill_core::Document) -> String {
    common::describe(doc)
        .into_iter()
        .map(|(k, v)| format!("{k}: {v}\n"))
        .collect()
}

#[test]
fn files_from_released_versions_open_as_they_were() {
    let files = baseline();
    assert!(files.len() >= 10, "some of the baseline files are missing");
    let bless = std::env::var_os("QUILL_BLESS_BASELINE").is_some();
    let mut failed = Vec::new();
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(&path).unwrap();
        let (doc, report) = quill_formats::native::read_reported(&bytes)
            .unwrap_or_else(|e| panic!("{name} no longer opens: {e}"));
        assert!(report.is_empty(), "{name} opens with a warning: {report:?}");
        let text = description(&doc);
        let expected = path.with_extension("txt");
        if bless {
            std::fs::write(&expected, &text).unwrap();
            continue;
        }
        // Git may check text files out with Windows' line ends.
        let want = std::fs::read_to_string(&expected)
            .unwrap_or_else(|_| panic!("{name} has no description"))
            .replace("\r\n", "\n");
        if text != want {
            let line = text
                .lines()
                .zip(want.lines())
                .position(|(a, b)| a != b)
                .map_or_else(|| "the end".to_string(), |i| format!("line {}", i + 1));
            failed.push(format!("{name} reads differently, first at {line}"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn files_from_released_versions_save_and_reopen_the_same() {
    for path in baseline() {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let doc = quill_formats::native::read(&std::fs::read(&path).unwrap()).unwrap();
        let back = quill_formats::native::read(&quill_formats::native::write(&doc, 0)).unwrap();
        let diffs = common::differences(&doc, &back);
        assert!(
            diffs.is_empty(),
            "{name} changes when saved again:\n{}",
            diffs.join("\n")
        );
    }
}

#[test]
fn released_documents_convert_to_word_packages_without_quill_extensions() {
    use quill_formats::{docx, zip::Archive};
    for path in baseline() {
        let doc = quill_formats::load(&path).unwrap();
        let bytes = docx::write(&doc, 0);
        let archive = Archive::open(&bytes).unwrap();
        assert!(archive.entry_size("word/document.xml").is_some());
        for name in archive.names() {
            assert!(!name.ends_with(".qwp") && name != "meta.txt" && name != "document.bin");
            if name.ends_with(".xml") {
                let xml = String::from_utf8(archive.read(name).unwrap().unwrap()).unwrap();
                assert!(!xml.contains("quill:"), "{path:?} in {name}");
            }
        }
        let back = docx::read(&bytes).unwrap();
        let mut expected = common::expected_docx(&doc);
        expected.props.template = false;
        // Read as everyone reads a .docx for now, without these.
        expected.for_each_story(&mut |_, _, paras| {
            for p in paras {
                p.bookmarks = Default::default();
                p.controls = Default::default();
            }
        });
        if let Some(options) = &mut expected.props.bibliography {
            options.cited_only = false;
        }
        // This fixture has TOC settings but no generated contents to wrap in a field.
        if path.ends_with("later-features.qwp") {
            expected.props.live_toc = None;
        }
        if path.ends_with("tab-stops.qwp") {
            use quill_core::props::TabLeader;
            for pap in expected
                .styles
                .styles
                .iter_mut()
                .map(|s| &mut s.pap)
                .chain(expected.main.paras.iter_mut().map(|p| &mut p.pap))
            {
                for tab in &mut pap.tabs {
                    tab.on = '.';
                    if matches!(tab.leader, TabLeader::Char(_)) {
                        tab.leader = TabLeader::Dots;
                    }
                }
            }
            // Empty comment stories inherit the file's Normal tabs on import.
            expected.annotations.paras[0].pap.tabs = expected.styles.styles[0].pap.tabs.clone();
        }
        let diffs = common::differences(&expected, &back);
        assert!(diffs.is_empty(), "{path:?} changed in DOCX: {diffs:#?}");
    }
}

#[test]
fn old_docx_extensions_are_read_but_not_written_again() {
    use quill_formats::{docx, zip};
    let mut old = zip::Writer::new(0);
    old.add(
        "word/document.xml",
        br#"<w:document
        xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
        xmlns:quill="urn:quill:docx:1">
      <w:body>
        <w:p><w:pPr><w:framePr w:wrap="around" quill:overlay="1" quill:avoidBody="1"/></w:pPr>
          <w:r><w:t>Frame</w:t></w:r></w:p>
        <w:p><w:r><w:rPr><w:vanish/></w:rPr><w:t>.i.Fruit</w:t></w:r>
          <w:r><w:fldChar w:fldCharType="begin" quill:inText="1"/></w:r>
          <w:r><w:instrText> XE "Fruit" </w:instrText></w:r>
          <w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>
        <w:tbl><w:tblPr quill:spaceBefore="120" quill:spaceAfter="240"/>
          <w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl>
        <w:sectPr><quill:marginPageNumbers quill:top="300" quill:right="400"/></w:sectPr>
      </w:body></w:document>"#,
    );
    let doc = docx::read(&old.finish()).unwrap();
    let frame = doc.main.paras[0].pap.frame.unwrap();
    assert!(frame.overlay && frame.avoid_body);
    assert_eq!(doc.main.paras[1].text, ".i.Fruit");
    let row = doc.main.paras.iter().find_map(|p| p.row.as_ref()).unwrap();
    assert_eq!((row.spacing.before, row.spacing.after), (120, 240));
    assert!(doc.section.margin_page_numbers);
    assert_eq!(doc.section.page_number_from_top, 300);
    assert_eq!(doc.section.page_number_from_right, 400);

    let saved = docx::write(&doc, 0);
    let package = zip::Archive::open(&saved).unwrap();
    let xml = String::from_utf8(package.read("word/document.xml").unwrap().unwrap()).unwrap();
    assert!(!xml.contains("quill:"));
    assert!(xml.contains(r#"w:wrap="none""#));
    let back = docx::read(&saved).unwrap();
    assert!(back.main.paras[0].pap.frame.unwrap().overlay);
    assert_eq!(back.index_entries().len(), 1);
    assert!(!back.section.margin_page_numbers);
}
