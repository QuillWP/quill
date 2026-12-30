//! Compare source XML with a rewrite and an unrelated edit. This diagnostic
//! prints observations, so improvements do not make a regression test fail.
//! Run with cargo run -p quill-formats --example docx_audit
use quill_core::{Position, StoryId};
use quill_formats::{Format, docx, load_reported, save_checked, save_warning, zip};
use std::{fs, path::Path};

#[path = "../tests/support/docx_audit.rs"]
mod fixtures;

fn inspect(label: &str, bytes: &[u8]) {
    let reopened = docx::read(bytes).unwrap();
    assert_eq!(
        reopened.main.paras[0].text,
        if label == "edit" { "First!" } else { "First" }
    );
    let package = zip::Archive::open(bytes).unwrap();
    let xml = |name| String::from_utf8(package.read(name).unwrap().unwrap()).unwrap();
    let body = xml("word/document.xml");
    let rels = xml("word/_rels/document.xml.rels");
    println!(
        "{label}: {}",
        body[body.find("<w:body>").unwrap()..body.find("<w:sectPr").unwrap()].replace('\n', "")
    );
    println!(
        "item7 relationship: {}, payload: {}",
        rels.contains("item7.xml"),
        package
            .names()
            .filter(|n| n.starts_with("customXml/") && n.ends_with(".xml"))
            .any(|n| xml(n).contains("AuditRecord"))
    );
}

fn audit(body: &str, dir: &Path) {
    let bytes = fixtures::package(body);
    inspect("input", &bytes);
    let input = dir.join("input.docx");
    fs::write(&input, &bytes).unwrap();
    let (mut doc, report) = load_reported(&input, true).unwrap();
    assert_eq!(report.source, Some(Format::Docx));
    let save = |label, doc: &quill_core::Document| {
        let output = dir.join(format!("{label}.docx"));
        save_checked(doc, &output, Format::Docx).unwrap();
        inspect(label, &fs::read(&output).unwrap());
        fs::remove_file(output).unwrap();
    };
    println!("Import: {:?}", report.notes());
    println!(
        "DOCX warnings: {:?}, {:?}",
        save_warning::docx_word_rewrite_losses(&doc),
        save_warning::save_format_warning(&doc, Format::Docx, true)
    );
    save("rewrite", &doc);
    let chp = doc.main.paras[0].chp_at(0);
    doc.insert_text(StoryId::Main, Position::new(0, 5), "!", chp);
    save("edit", &doc);
    fs::remove_file(input).unwrap();
}

fn main() {
    let dir = std::env::temp_dir().join(format!("quill-docx-audit-{}", quill_core::process::id()));
    fs::create_dir(&dir).unwrap();
    println!("Custom XML with plain text only");
    audit(fixtures::PLAIN, &dir);
    println!("Custom XML with bookmarks, a control and math");
    audit(fixtures::RICH, &dir);
    fs::remove_dir(dir).unwrap();
}
