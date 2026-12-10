//! A column break must survive every format that can keep one, and be
//! dropped cleanly by the ones that cannot.

use quill_core::Document;
use quill_core::para::chars;
use quill_formats::{docx, html, native, odt, odt_read, rtf};

fn doc() -> Document {
    quill_core::text::from_plain_text(&format!("Left{}Right", chars::COLUMN_BREAK))
}

/// The document's text with each column break shown as "|".
fn shown(d: &Document) -> String {
    d.main
        .paras
        .iter()
        .map(|p| p.text.replace(chars::COLUMN_BREAK, "|"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn docx_keeps_a_column_break() {
    let back = docx::read(&docx::write(&doc(), 0)).unwrap();
    assert_eq!(shown(&back), "Left|Right");
}

#[test]
fn native_keeps_a_column_break() {
    let back = native::read(&native::write(&doc(), 0)).unwrap();
    assert_eq!(shown(&back), "Left|Right");
}

#[test]
fn rtf_keeps_a_column_break() {
    let bytes = rtf::write(&doc());
    assert!(String::from_utf8_lossy(&bytes).contains("\\column"));
    let back = quill_formats::rtf::read(&bytes).unwrap();
    assert_eq!(shown(&back), "Left|Right");
}

#[test]
fn html_keeps_a_column_break() {
    let bytes = html::write(&doc());
    assert!(String::from_utf8_lossy(&bytes).contains("column-break"));
    let dir = std::env::temp_dir().join(format!("quill-column-break-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("columns.html");
    std::fs::write(&path, &bytes).unwrap();
    let back = quill_formats::load(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(shown(&back), "Left|Right");
}

#[test]
fn odt_keeps_a_column_break_as_a_paragraph_that_starts_a_column() {
    let mut back = doc();
    // The break becomes a paragraph property in ODT, so the text splits
    // there and the second paragraph starts with the break.
    for _ in 0..3 {
        back = odt_read::read(&odt::write(&back, 0)).unwrap();
        assert_eq!(shown(&back), "Left\n|Right");
    }
}
