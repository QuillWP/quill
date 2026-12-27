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
    assert!(files.len() >= 9, "some of the baseline files are missing");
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
