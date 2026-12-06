//! Atomic autosave files and startup crash recovery.

use crate::build_info::app_text;
use quill_core::Document;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const EXTENSION: &str = "wrec";
const OPENING: &str = ".opening";
/// Beside a recovery copy of Markdown source that was being edited: the
/// formatted document the source was made from.
const ORIGINAL: &str = "wreco";

fn original_path(path: &Path) -> PathBuf {
    path.with_extension(ORIGINAL)
}

fn opening_path(path: &Path) -> PathBuf {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("recovery");
    path.with_file_name(format!("{stem}{OPENING}.{EXTENSION}"))
}

fn is_opening(path: &Path) -> bool {
    path.file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.ends_with(OPENING))
}

fn path_before_opening(path: &Path) -> Option<PathBuf> {
    let stem = path.file_stem()?.to_str()?.strip_suffix(OPENING)?;
    Some(path.with_file_name(format!("{stem}.{EXTENSION}")))
}

fn native_bytes(doc: Document) -> Vec<u8> {
    quill_formats::native::write_owned(
        doc,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
    )
}

fn directory() -> Option<PathBuf> {
    crate::settings::sibling("Recovery", "Recovery", "recovery")
}

fn safe_title(title: &str) -> String {
    let title: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let title = title.trim();
    if title.is_empty() {
        "Untitled".into()
    } else {
        title.into()
    }
}

fn new_path(dir: &Path, title: &str, serial: u64) -> PathBuf {
    dir.join(format!(
        "{}-{serial}-{}.{}",
        std::process::id(),
        safe_title(title),
        EXTENSION
    ))
}

fn title_from_path(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Untitled");
    stem.splitn(3, '-').nth(2).unwrap_or("Untitled").to_string()
}

/// Where one document's recovery copy lives: `current`, or a new stable
/// slot on its first autosave.
pub fn slot(current: Option<&Path>, title: &str, serial: u64) -> Result<PathBuf, String> {
    match current {
        Some(path) => Ok(path.to_path_buf()),
        None => Ok(new_path(
            &directory()
                .ok_or_else(|| app_text!("", "'s recovery folder is unavailable.").to_string())?,
            title,
            serial,
        )),
    }
}

/// Refresh one document's recovery copy, creating its stable slot on the
/// first autosave. `original` is the formatted document behind edited
/// Markdown source, kept beside it so recovery can put Source view back.
#[cfg(test)]
pub fn save(
    current: Option<&Path>,
    doc: &Document,
    original: Option<&Document>,
    title: &str,
    serial: u64,
) -> Result<PathBuf, String> {
    let path = slot(current, title, serial)?;
    write_documents(
        &path,
        doc.snapshot_for_save(),
        original.map(Document::snapshot_for_save),
    )?;
    Ok(path)
}

fn write_documents(path: &Path, doc: Document, original: Option<Document>) -> Result<(), String> {
    // The text goes first, so a stop between the two writes still leaves
    // what was typed.
    if let Some(original) = original {
        crate::settings::write_user_file(path, &native_bytes(doc))?;
        crate::settings::write_user_file(&original_path(path), &native_bytes(original))?;
    } else {
        let _ = std::fs::remove_file(original_path(path));
        crate::settings::write_user_file(path, &native_bytes(doc))?;
    }
    Ok(())
}

/// The parts a writer needs to choose between formatted and source recovery.
pub(crate) struct SourceSnapshot {
    pub original: Document,
    pub shown: Arc<String>,
}

pub(crate) struct Documents {
    pub current: Document,
    pub source: Option<SourceSnapshot>,
}

impl Documents {
    pub(crate) fn for_recovery(self) -> (Document, Option<Document>) {
        match self.source {
            None => (self.current, None),
            Some(source)
                if quill_formats::markdown::source_text(&self.current) == *source.shown =>
            {
                (source.original, None)
            }
            Some(source) => (self.current, Some(source.original)),
        }
    }
}

/// One window's autosave, with independent copies of its live documents.
pub struct Job {
    pub path: PathBuf,
    pub documents: Documents,
}

/// Each job's recovery path and whether it was written.
pub type Outcome = Vec<(PathBuf, Result<(), String>)>;

/// The writer thread, while it has work or an answer nobody has taken.
static WRITER: std::sync::Mutex<Option<std::thread::JoinHandle<Outcome>>> =
    std::sync::Mutex::new(None);

fn writer() -> std::sync::MutexGuard<'static, Option<std::thread::JoinHandle<Outcome>>> {
    WRITER.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether a batch can be submitted without throwing away its snapshots.
pub fn is_idle() -> bool {
    writer().is_none()
}

/// Write the jobs on a background thread. Returns false, writing nothing,
/// when the last batch is still running or its outcome has not been taken.
pub fn start(jobs: Vec<Job>) -> bool {
    let mut slot = writer();
    if slot.is_some() {
        return false;
    }
    *slot = Some(std::thread::spawn(move || {
        jobs.into_iter()
            .map(|job| {
                let (doc, original) = job.documents.for_recovery();
                let done = write_documents(&job.path, doc, original);
                (job.path, done)
            })
            .collect()
    }));
    true
}

/// The last batch's outcome, once it has finished.
pub fn finished() -> Option<Outcome> {
    let mut slot = writer();
    if !slot.as_ref()?.is_finished() {
        return None;
    }
    slot.take()?.join().ok()
}

/// Wait for any batch in flight, so a late write cannot bring back a
/// recovery file that was just removed.
pub fn wait() {
    let handle = writer().take();
    if let Some(handle) = handle {
        let _ = handle.join();
    }
}

/// A document left by an earlier process.
pub struct Recovered {
    pub opening: Opening,
    pub title: String,
    pub doc: Document,
    /// The formatted document behind Markdown source, if `doc` is source
    /// that was being edited.
    pub original: Option<Document>,
}

/// A recovery file kept under its crash marker until its window has laid
/// out and drawn successfully. If Quill stops first, the marker makes the
/// next launch offer to skip it.
pub struct Opening {
    marker: PathBuf,
    path: PathBuf,
}

/// Release a recovered file from quarantine after its first successful draw.
pub fn finish(opening: &Opening) -> Result<PathBuf, String> {
    std::fs::rename(&opening.marker, &opening.path).map_err(|e| {
        format!(
            "Could not finish recovery of {}: {e}",
            opening.path.display()
        )
    })?;
    Ok(opening.path.clone())
}

/// Discard a recovered window before its first draw completed.
pub fn discard(opening: Option<Opening>) {
    if let Some(opening) = opening {
        let _ = std::fs::remove_file(opening.marker);
        let _ = std::fs::remove_file(opening.path.clone());
        let _ = std::fs::remove_file(original_path(&opening.path));
    }
}

/// Recovery files whose previous opening did not finish. They stay aside
/// until the person explicitly chooses to try them again.
pub fn interrupted() -> Vec<PathBuf> {
    let Some(dir) = directory() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some(EXTENSION) && is_opening(p))
        .collect();
    paths.sort();
    paths
}

/// Put interrupted files back in the normal recovery queue.
pub fn retry_interrupted(paths: &[PathBuf]) {
    for opening in paths {
        let Some(path) = path_before_opening(opening) else {
            continue;
        };
        if let Err(e) = std::fs::rename(opening, &path) {
            eprintln!("quill: could not retry recovery {}: {e}", opening.display());
        }
    }
}

fn load_one(path: PathBuf) -> Option<Recovered> {
    let opening = opening_path(&path);
    if let Err(e) = std::fs::rename(&path, &opening) {
        eprintln!("quill: could not guard recovery {}: {e}", path.display());
        return None;
    }
    let loaded = quill_formats::load(&opening);
    match loaded {
        Ok(mut doc) => {
            doc.touch();
            let title = title_from_path(&path);
            let beside = original_path(&path);
            let original = beside
                .is_file()
                .then(|| quill_formats::load(&beside))
                .and_then(|r| match r {
                    Ok(d) => Some(d),
                    Err(e) => {
                        eprintln!("quill: could not recover {}: {e}", beside.display());
                        None
                    }
                });
            Some(Recovered {
                opening: Opening {
                    marker: opening.clone(),
                    path: path.clone(),
                },
                title,
                doc,
                original,
            })
        }
        Err(e) => {
            eprintln!("quill: could not recover {}: {e}", path.display());
            None
        }
    }
}

/// Recovery files left by an earlier process. Damaged files remain on disk
/// for manual salvage; valid ones retain their slot until saved or closed.
pub fn load_all() -> Vec<Recovered> {
    let Some(dir) = directory() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some(EXTENSION) && !is_opening(p))
        .collect();
    paths.sort();
    paths.into_iter().filter_map(load_one).collect()
}

pub fn remove(path: Option<PathBuf>) {
    if let Some(path) = path {
        wait();
        let _ = std::fs::remove_file(original_path(&path));
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_autosave_writes_every_job_and_reports_each() {
        let dir = std::env::temp_dir().join(format!("quill-bg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("good.wrec");
        // A file where a folder is needed, so this write fails.
        let blocker = dir.join("blocker");
        std::fs::write(&blocker, b"x").unwrap();
        let bad = blocker.join("bad.wrec");
        let mut doc = quill_core::text::from_plain_text("Draft");
        let change = |doc: &mut Document, text: &str| {
            use quill_core::{Position, Selection, StoryId};
            let at = Position::new(0, doc.main.paras[0].len());
            let sel = Selection::caret(at);
            let props = doc.main.paras[0].chp_at(at.offset);
            doc.begin("Edit", sel);
            doc.insert_text(StoryId::Main, at, text, props);
            doc.commit(sel);
        };
        change(&mut doc, " saved");
        let job = |path: &Path| Job {
            path: path.to_path_buf(),
            documents: Documents {
                current: doc.snapshot_for_save(),
                source: None,
            },
        };
        let first = job(&good);
        let bad_job = job(&bad);
        assert_eq!(doc.undo_label(), Some("Edit"));
        assert_eq!(first.documents.current.undo_label(), None);
        change(&mut doc, " later");
        assert!(is_idle());
        assert!(start(vec![first, bad_job]));
        // Only one batch at a time, including a completed batch whose
        // outcome the event loop has yet to collect.
        assert!(!is_idle());
        let outcome = loop {
            if let Some(outcome) = finished() {
                break outcome;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert_eq!(outcome.len(), 2);
        assert!(outcome[0].1.is_ok() && good.exists());
        assert!(outcome[1].1.is_err());
        assert!(is_idle());
        let recovered = quill_formats::load(&good).unwrap();
        assert_eq!(recovered.main.paras[0].text, "Draft saved");
        assert_eq!(doc.main.paras[0].text, "Draft saved later");
        // Removing waits for a batch that is still running.
        assert!(start(vec![Job {
            path: good.clone(),
            documents: Documents {
                current: doc.snapshot_for_save(),
                source: None,
            },
        }]));
        remove(Some(good.clone()));
        assert!(!good.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recovery_names_are_safe_and_keep_a_readable_title() {
        let dir = Path::new("/tmp/recovery");
        let path = new_path(dir, "Draft/One: revised.qwp", 7);
        assert_eq!(path.extension().and_then(|e| e.to_str()), Some("wrec"));
        assert_eq!(title_from_path(&path), "Draft_One_ revised_qwp");
        let opening = opening_path(&path);
        assert!(is_opening(&opening));
        assert_eq!(
            path_before_opening(&opening).as_deref(),
            Some(path.as_path())
        );
    }

    #[test]
    fn recovery_copy_is_a_loadable_native_document_and_replaces_atomically() {
        let dir = std::env::temp_dir().join(format!("quill-recovery-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("slot.wrec");
        let first = quill_core::text::from_plain_text("First draft");
        let second = quill_core::text::from_plain_text("Second draft");

        save(Some(&path), &first, None, "Draft", 1).unwrap();
        save(Some(&path), &second, None, "Draft", 1).unwrap();

        let back = quill_formats::load(&path).unwrap();
        assert_eq!(back.main.paras[0].text, "Second draft");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        remove(Some(path));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn edited_markdown_source_is_saved_with_the_document_behind_it() {
        let dir = std::env::temp_dir().join(format!("quill-recovery-md-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("slot.wrec");
        let source = quill_core::text::from_plain_text("[draft]: https://example.com/x");
        let original = quill_core::text::from_plain_text("Formatted");
        save(Some(&path), &source, Some(&original), "Draft", 1).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        let back = quill_formats::load(&original_path(&path)).unwrap();
        assert_eq!(back.main.paras[0].text, "Formatted");
        // Saved again without one, the old one goes.
        save(Some(&path), &original, None, "Draft", 1).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        save(Some(&path), &source, Some(&original), "Draft", 1).unwrap();
        remove(Some(path));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn opening_a_recovery_file_uses_a_crash_marker() {
        let dir = std::env::temp_dir().join(format!("quill-recovery-guard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("7-Draft.wrec");
        save(
            Some(&path),
            &quill_core::text::from_plain_text("Draft"),
            None,
            "Draft",
            1,
        )
        .unwrap();

        let recovered = load_one(path.clone()).unwrap();
        assert_eq!(recovered.doc.main.paras[0].text, "Draft");
        assert!(!path.exists());
        assert!(opening_path(&path).is_file());

        let restored = finish(&recovered.opening).unwrap();
        assert_eq!(restored, path);
        assert!(path.is_file());
        assert!(!opening_path(&path).exists());

        std::fs::rename(&path, opening_path(&path)).unwrap();
        let opening = opening_path(&path);
        assert_eq!(
            path_before_opening(&opening).as_deref(),
            Some(path.as_path())
        );
        retry_interrupted(std::slice::from_ref(&opening));
        assert!(path.is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn discarding_a_quarantined_recovery_removes_its_sidecar() {
        let dir =
            std::env::temp_dir().join(format!("quill-recovery-discard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("7-Draft.wrec");
        let source = quill_core::text::from_plain_text("Source");
        let original = quill_core::text::from_plain_text("Formatted");
        save(Some(&path), &source, Some(&original), "Draft", 1).unwrap();

        let recovered = load_one(path.clone()).unwrap();
        discard(Some(recovered.opening));

        assert!(!path.exists());
        assert!(!opening_path(&path).exists());
        assert!(!original_path(&path).exists());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
