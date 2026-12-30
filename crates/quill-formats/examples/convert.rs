//! Convert between formats: `cargo run -p quill-formats --example convert
//! in.docx out.rtf`. The output format follows the extension.
//!
//! `QUILL_BOOKMARKS=1` and `QUILL_FORM_FIELDS=1` keep the bookmarks and the
//! fields of a form of a .docx, as they do for Quill's windows.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (input, output) = (
        std::path::Path::new(&args[1]),
        std::path::Path::new(&args[2]),
    );
    let is_on = |name| std::env::var(name).is_ok_and(|value| value == "1");
    let opening = quill_formats::Opening {
        reads_bookmarks: is_on("QUILL_BOOKMARKS"),
        reads_fields: is_on("QUILL_FORM_FIELDS"),
        ..quill_formats::Opening::default()
    };
    let (doc, report) = quill_formats::load_as(input, opening).unwrap_or_else(|e| panic!("{e}"));
    for note in report.notes() {
        eprintln!("{note:?}");
    }
    let format = quill_formats::Format::from_path(output).expect("unknown output extension");
    quill_formats::save(&doc, output, format).unwrap_or_else(|e| panic!("{e}"));
}
