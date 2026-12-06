#![no_main]

use libfuzzer_sys::fuzz_target;

// Reference files people import: a .bib or .ris file may be truncated, hold
// control characters, nested braces or far more fields than a source keeps.
// Read the same text as both, clamp what came back as a document does, then
// write the sources as .bib and read that back. Nothing may panic, and
// reading Quill's own .bib may not make more sources than it wrote.
fuzz_target!(|data: &[u8]| {
    let text = String::from_utf8_lossy(data);

    let mut sources = quill_formats::bibtex::parse(&text).sources;
    sources.extend(quill_formats::ris::parse(&text).sources);
    for source in &mut sources {
        source.keep_in_bounds();
    }

    let written = quill_formats::bibtex::write(&sources);
    let back = quill_formats::bibtex::parse(&written);
    assert!(
        back.sources.len() <= sources.len(),
        "reading Quill's own .bib made {} sources from {}:\n{written}",
        back.sources.len(),
        sources.len()
    );
});
