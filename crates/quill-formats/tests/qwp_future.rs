//! Files from a future Quill (docs/qwp-compatibility.md): a newer minor
//! version opens with a warning and a newer major version is refused.
//! `qwp-future/README.txt` says how the files were made.
//!
//! Also checks the format specification's decoder, `tools/qwp_decode.py`,
//! against what Quill writes and reads, so that the spec and its decoder
//! cannot fall behind the format.

use quill_formats::{load, native, report};
use std::path::{Path, PathBuf};
use std::process::Command;

mod common;

fn tests_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests")
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn future(name: &str) -> PathBuf {
    tests_dir().join("qwp-future").join(name)
}

#[test]
fn a_newer_minor_version_opens_with_a_warning_and_reads_what_it_knows() {
    let bytes = std::fs::read(future("newer-minor.qwp")).unwrap();
    let (doc, notes) = native::read_reported(&bytes).unwrap();
    assert_eq!(notes.notes(), [report::NEWER_QUILL]);
    let baseline = std::fs::read(tests_dir().join("qwp-baseline/comments.qwp")).unwrap();
    let expected = native::read(&baseline).unwrap();
    assert_eq!(common::describe(&doc), common::describe(&expected));
}

#[test]
fn a_newer_major_version_is_refused() {
    for name in ["newer-major.qwp", "highest-version.qwp"] {
        let bytes = std::fs::read(future(name)).unwrap();
        let error = native::read(&bytes).unwrap_err();
        assert!(error.contains("newer version"), "{name}: {error}");
        // Opening the file refuses it too, rather than trying another format.
        assert!(load(&future(name)).is_err(), "{name} opened");
    }
}

/// The decoder's exit status and its error output, or None where Python
/// is not installed.
fn decode(path: &Path) -> Option<(i32, String)> {
    run_decoder(&[path.as_os_str()])
}

fn run_decoder(args: &[&std::ffi::OsStr]) -> Option<(i32, String)> {
    let python = if cfg!(windows) { "python" } else { "python3" };
    let out = Command::new(python)
        .arg("-I")
        .arg(repo().join("tools/qwp_decode.py"))
        .args(args)
        .output();
    match out {
        Ok(out) => Some((
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("{python} is not installed: the decoder was not checked");
            None
        }
        Err(e) => panic!("could not run {python}: {e}"),
    }
}

/// The format version Quill writes, from `meta.txt` ("format 1.15").
fn written_version() -> String {
    let bytes = native::write(&quill_core::Document::new(), 0);
    let meta = quill_formats::zip::Archive::open(&bytes)
        .unwrap()
        .read("meta.txt")
        .unwrap()
        .unwrap();
    let meta = String::from_utf8(meta).unwrap();
    let line = meta.lines().next().unwrap();
    line.rsplit(' ').next().unwrap().to_string()
}

#[test]
fn the_spec_and_its_decoder_name_the_version_quill_writes() {
    let version = written_version();
    let (major, minor) = version.split_once('.').unwrap();
    // Git may check text files out with Windows' line ends.
    let read = |file: &str| {
        std::fs::read_to_string(repo().join(file))
            .unwrap()
            .replace("\r\n", "\n")
    };
    let decoder = read("tools/qwp_decode.py");
    assert!(
        decoder.contains(&format!("MAJOR, MINOR = {major}, {minor}\n")),
        "tools/qwp_decode.py does not know format {version}"
    );
    let spec = read("docs/qwp-format-spec.md");
    assert!(
        spec.starts_with(&format!("# The .qwp file format, version {version}\n")),
        "docs/qwp-format-spec.md is not about format {version}"
    );
}

#[test]
fn the_decoder_reads_every_baseline_file_and_what_quill_writes_now() {
    let mut files: Vec<PathBuf> = std::fs::read_dir(tests_dir().join("qwp-baseline"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "qwp" || e == "qwt"))
        .collect();
    files.sort();
    assert!(files.len() >= 4);
    // A template saved from a window, so the newest fields are in it.
    let mut doc = quill_core::text::from_plain_text("Dear");
    doc.props.template = true;
    doc.props.window = Some(quill_core::document::SavedWindow {
        frame: Some([-1200, 40, 900, 700]),
        zoom: 12550,
    });
    // Zotero's codes too.
    let id = quill_core::zotero::intern("ITEM CSL_CITATION {\"decoder\":1}");
    let at = quill_core::Position::new(0, 4);
    let chp = doc.main.paras[0].chp_at(4);
    doc.insert_zotero_field(quill_core::StoryId::Main, at, chp, id, false)
        .unwrap();
    doc.set_zotero_data("<data/>");
    // And a locked field of a form.
    let field = quill_core::control::Control {
        number: Some(-5),
        name: "Name".into(),
        tag: "name".into(),
        lock: quill_core::control::Lock::of(None),
        ..Default::default()
    };
    let field = doc.add_control(field).unwrap();
    assert!(doc.main.paras[0].controls.push(field, 0, 2));
    // And a bookmark.
    let bookmark = quill_core::bookmark::Bookmark {
        part: "word/document.xml".into(),
        number: "4".into(),
        name: "One".into(),
        owner: quill_core::bookmark::Owner::Body,
    };
    let bookmark = doc.add_bookmark(bookmark).unwrap();
    for (at, side) in [
        (0, quill_core::bookmark::Side::Start),
        (2, quill_core::bookmark::Side::End),
    ] {
        assert!(doc.main.paras[0].bookmarks.push(at, side, bookmark));
    }
    let dir = std::env::temp_dir().join(format!("quill-decoder-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let written = dir.join("written.qwt");
    std::fs::write(&written, native::write(&doc, 0)).unwrap();
    files.push(written);
    for path in &files {
        let Some((status, errors)) = decode(path) else {
            return;
        };
        // 0: everything decoded and every tag is known.
        assert_eq!(status, 0, "{}:\n{errors}", path.display());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_decoder_treats_future_files_as_quill_does() {
    // A newer minor version is read, with its new field reported (1); a
    // newer major version is not read at all (2).
    for (name, want) in [
        ("newer-minor.qwp", 1),
        ("newer-major.qwp", 2),
        ("highest-version.qwp", 2),
    ] {
        let Some((status, errors)) = decode(&future(name)) else {
            return;
        };
        assert_eq!(status, want, "{name}:\n{errors}");
    }
}

#[test]
fn the_spec_tables_match_the_decoder() {
    // Every structure and tag in section 5 of the spec, with its type,
    // against the decoder's tables, and no retired tag (5.37) in either.
    let spec = repo().join("docs/qwp-format-spec.md");
    let Some((status, errors)) = run_decoder(&["--check-spec".as_ref(), spec.as_os_str()]) else {
        return;
    };
    assert_eq!(
        status, 0,
        "the spec's tag tables and tools/qwp_decode.py differ:\n{errors}"
    );
}

/// The source file a spec citation's first part names (spec section 1.2).
fn cited_file(module: &str) -> Option<PathBuf> {
    if module == "quill_formats" {
        return Some(repo().join("crates/quill-formats/src/lib.rs"));
    }
    [
        "crates/quill-core/src",
        "crates/quill-core/src/document",
        "crates/quill-formats/src",
    ]
    .iter()
    .map(|dir| repo().join(dir).join(format!("{module}.rs")))
    .find(|p| p.exists())
}

/// Whether `word` appears in `text` as a whole word after `before`
/// ("fn read_revision", "struct Stamp").
fn declares(text: &str, before: &str, word: &str) -> bool {
    let needle = format!("{before}{word}");
    text.match_indices(&needle).any(|(at, _)| {
        let after = text[at + needle.len()..].chars().next();
        !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
    })
}

#[test]
fn the_spec_cites_code_that_exists() {
    let spec = std::fs::read_to_string(repo().join("docs/qwp-format-spec.md")).unwrap();
    let mut missing = Vec::new();
    let mut checked = 0;
    // Code spans are the odd pieces between backticks.
    for span in spec.split('`').skip(1).step_by(2) {
        let parts: Vec<&str> = span.split("::").collect();
        let plain = parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_alphanumeric() || c == '_'));
        if parts.len() < 2 || !plain {
            continue;
        }
        let Some(file) = cited_file(parts[0]) else {
            continue;
        };
        let text = std::fs::read_to_string(&file).unwrap();
        let name = parts[parts.len() - 1];
        let found = [
            "fn ", "struct ", "enum ", "const ", "static ", "type ", "trait ",
        ]
        .iter()
        .any(|kind| declares(&text, kind, name));
        // A method's type: declared or given an impl in that file.
        let owner = parts.len() < 3 || declares(&text, "", parts[parts.len() - 2]);
        if !(found && owner) {
            missing.push(span.to_string());
        }
        checked += 1;
    }
    // Line numbers go stale as the code moves: cite names instead.
    for (i, line) in spec.lines().enumerate() {
        if line.split('`').skip(1).step_by(2).any(|s| {
            [".rs:", ".md:"].iter().any(|ext| {
                s.split_once(ext)
                    .is_some_and(|(_, n)| n.starts_with(|c: char| c.is_ascii_digit()))
            })
        }) {
            missing.push(format!("line {}: a line-number citation", i + 1));
        }
    }
    assert!(checked > 300, "only {checked} citations found");
    assert!(
        missing.is_empty(),
        "the spec cites code that is not there: {missing:?}"
    );
}
