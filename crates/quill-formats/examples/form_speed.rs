//! How long a form takes: `cargo run --release -p quill-formats --example
//! form_speed [PARAGRAPHS...]`. For each number of paragraphs it makes a .docx
//! with no fields, with one in every 20 paragraphs, and with all of the same number
//! in one paragraph, and prints the milliseconds of each action, the median of five
//! after one that is not counted. There is no window, so a letter typed is without
//! its layout.

use quill_core::{Document, Position, Selection, StoryId};
use quill_formats::docx;
use quill_formats::docx::patch::patched;
use quill_formats::docx::source::DocxSource;
use quill_formats::zip::{Archive, Writer};
use quill_formats::{Opening, load_as};
use std::hint::black_box;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

const RUNS: usize = 6;

/// `paras` paragraphs, some with a field, and with `dense` fields in one more.
fn file(paras: usize, every: usize, dense: usize) -> Vec<u8> {
    let run = |text: &str| format!(r#"<w:r><w:t xml:space="preserve">{text}</w:t></w:r>"#);
    let field = |n: usize| {
        let value = run(&format!("Value {n}"));
        format!(
            r#"<w:sdt><w:sdtPr><w:alias w:val="Field {n}"/><w:id w:val="{}"/><w:text/></w:sdtPr><w:sdtContent>{value}</w:sdtContent></w:sdt>"#,
            n + 1
        )
    };
    let mut body = String::new();
    for i in 0..paras {
        body += "<w:p>";
        body += &run(&format!("Paragraph {i} has some words in it, and then "));
        if every > 0 && i % every == 0 {
            body += &field(i);
        }
        body += &(run(" ends.") + "</w:p>");
    }
    body += "<w:p>";
    body += &run("All: ");
    for i in 0..dense {
        body += &(field(paras + i) + &run("; "));
    }
    body += "</w:p>";
    let plain = docx::write(&quill_core::text::from_plain_text("x"), 0);
    let zip = Archive::open(&plain).unwrap();
    let mut out = Writer::new(0);
    for name in zip.names() {
        let mut data = zip.read(name).unwrap().unwrap();
        if name == "word/document.xml" {
            let xml = String::from_utf8(data).unwrap();
            let (start, end) = (xml.find("<w:p>").unwrap(), xml.rfind("</w:p>").unwrap());
            data = [&xml[..start], &body, &xml[end + 6..]]
                .concat()
                .into_bytes();
        }
        out.add(name, &data);
    }
    out.finish()
}

fn open(bytes: &[u8]) -> (DocxSource, Document) {
    let name = format!("quill-form-speed-{}.docx", std::process::id());
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, bytes).unwrap();
    let opened = read(&path);
    std::fs::remove_file(&path).unwrap();
    opened
}

fn read(path: &Path) -> (DocxSource, Document) {
    let opening = Opening {
        reads_fields: true,
        ..Opening::default()
    };
    let (mut doc, report) = load_as(path, opening).unwrap();
    let source = Arc::into_inner(report.docx.unwrap()).unwrap();
    source.identify(&mut doc);
    (source, doc)
}

/// The median of the milliseconds that `action` says it took.
fn median(mut action: impl FnMut() -> f64) -> f64 {
    let mut all: Vec<f64> = (0..RUNS).map(|_| action()).skip(1).collect();
    all.sort_by(f64::total_cmp);
    all[all.len() / 2]
}

fn timed<T>(action: impl FnOnce() -> T) -> f64 {
    let start = Instant::now();
    black_box(action());
    start.elapsed().as_secs_f64() * 1000.0
}

fn type_letter(doc: &mut Document) {
    let look = doc.main.paras[0].mark_chp;
    doc.insert_text(StoryId::Main, Position::new(0, 3), "x", look);
    doc.commit(Selection::default());
    assert_eq!(doc.take_refusal(), None);
}

/// Give the middle field of the last paragraph that has any a new value.
fn fill(doc: &mut Document) {
    let mut all = doc.main.paras.iter();
    let para = all.rposition(|p| !p.controls.is_empty()).unwrap();
    let fields: Vec<_> = doc.main.paras[para].controls.fields().collect();
    let field = fields[fields.len() / 2];
    let look = doc.main.paras[para].mark_chp;
    let at = |offset| Position::new(para, offset);
    let mut caret = Selection::caret(at(field.start));
    caret.inside = Some(field.id);
    doc.begin("Typing", caret);
    doc.delete(StoryId::Main, at(field.start), at(field.end));
    doc.insert_text(StoryId::Main, at(field.start), "New", look);
    doc.commit(Selection::default());
    assert_eq!(doc.take_refusal(), None);
}

fn main() {
    let sizes: Vec<usize> = std::env::args()
        .skip(1)
        .map(|n| n.parse().unwrap())
        .collect();
    let sizes = if sizes.is_empty() {
        vec![1_000, 10_000]
    } else {
        sizes
    };
    println!(
        "paras  fields        KB   open  letter    fill  save letter  save fill  undo+save  whole"
    );
    for paras in sizes {
        let some = paras / 20;
        for (name, every, dense) in [("none", 0, 0), ("sparse", 20, 0), ("dense", 0, some)] {
            let bytes = file(paras, every, dense);
            let has_fields = name != "none";
            let opened = median(|| timed(|| open(&bytes)));
            let (source, doc) = open(&bytes);
            assert_eq!(
                doc.controls_in_text().len(),
                if has_fields { some } else { 0 }
            );
            let of = |change: fn(&mut Document)| {
                median(|| {
                    let mut doc = doc.clone();
                    doc.forget_history();
                    timed(|| change(&mut doc))
                })
            };
            let save_of = |change: fn(&mut Document)| {
                let mut doc = doc.clone();
                change(&mut doc);
                median(|| timed(|| patched(&source, &doc, 0).unwrap()))
            };
            let change = if has_fields { fill } else { type_letter };
            let back = {
                let mut doc = doc.clone();
                change(&mut doc);
                let saved = patched(&source, &doc, 0).unwrap().into_owned();
                let source = source.edited(saved, &doc);
                median(|| {
                    let mut doc = doc.clone();
                    timed(|| {
                        doc.undo().unwrap();
                        patched(&source, &doc, 0).unwrap().into_owned()
                    })
                })
            };
            let whole = median(|| timed(|| docx::write(&doc, 0)));
            println!(
                "{paras:5}  {name:6} {:9.1} {opened:6.1} {:7.3} {:7.3} {:12.1} {:10.1} {back:10.1} {whole:6.1}",
                bytes.len() as f64 / 1000.0,
                of(type_letter),
                of(change),
                save_of(type_letter),
                save_of(change),
            );
        }
    }
}
