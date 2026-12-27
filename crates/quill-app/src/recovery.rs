//! Atomic autosave files and startup crash recovery.

use crate::build_info::app_text;
use quill_base::background::{self, Task};
use quill_core::Document;
use std::path::{Path, PathBuf};

const EXTENSION: &str = "wrec";
const OPENING: &str = ".opening";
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
    quill_base::settings::sibling("Recovery", "Recovery", "recovery")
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
        quill_core::process::id(),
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
/// first autosave.
#[cfg(test)]
pub fn save(
    current: Option<&Path>,
    doc: &Document,
    title: &str,
    serial: u64,
) -> Result<PathBuf, String> {
    let path = slot(current, title, serial)?;
    write_document(&path, doc.snapshot_for_save())?;
    Ok(path)
}

fn write_document(path: &Path, doc: Document) -> Result<(), String> {
    quill_base::settings::write_user_file(path, &native_bytes(doc))
}

/// One window's autosave, with an independent copy of its live document.
pub struct Job {
    pub path: PathBuf,
    pub doc: Document,
}

/// Each job's recovery path and whether it was written.
pub type Outcome = Vec<(PathBuf, Result<(), String>)>;

/// The writer thread, and the recovery paths it was given to write.
struct Batch {
    paths: Vec<PathBuf>,
    thread: Task<Outcome>,
}

impl Batch {
    /// Wait for the thread. One that panicked wrote no answer, so every
    /// path is reported as failed rather than left looking unfinished.
    fn outcome(self) -> Outcome {
        let paths = self.paths;
        self.thread.join().unwrap_or_else(|_| {
            let why = app_text!(
                "",
                " hit a fault while writing the recovery copy. The details are in its crash log."
            );
            paths
                .into_iter()
                .map(|path| (path, Err(why.to_string())))
                .collect()
        })
    }
}

/// The writer's batch, while it has work or an answer nobody has taken.
static WRITER: std::sync::Mutex<Option<Batch>> = std::sync::Mutex::new(None);

fn writer() -> std::sync::MutexGuard<'static, Option<Batch>> {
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
    let paths = jobs.iter().map(|job| job.path.clone()).collect();
    let thread = background::spawn("quill-recovery", move || {
        jobs.into_iter()
            .map(|job| {
                let done = write_document(&job.path, job.doc);
                (job.path, done)
            })
            .collect()
    });
    let Ok(thread) = thread else {
        return false;
    };
    *slot = Some(Batch { paths, thread });
    true
}

/// The last batch's outcome, once it has finished.
pub fn finished() -> Option<Outcome> {
    let mut slot = writer();
    if !slot.as_ref()?.thread.is_finished() {
        return None;
    }
    slot.take().map(Batch::outcome)
}

/// Wait for any batch in flight, so a late write cannot bring back a
/// recovery file that was just removed.
fn wait() -> Option<Outcome> {
    let batch = writer().take()?;
    Some(batch.outcome())
}

/// A document left by an earlier process.
pub struct Recovered {
    pub opening: Opening,
    pub title: String,
    pub doc: Document,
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
        delete_copy(&opening.marker);
        delete_copy(&opening.path);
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

/// A recovery file that could not be opened, for telling the person.
#[derive(Debug)]
pub struct Unrecovered {
    pub title: String,
    pub detail: String,
}

fn unrecovered(path: &Path, kept: &Path, why: &dyn std::fmt::Display) -> Unrecovered {
    eprintln!("quill: could not recover {}: {why}", path.display());
    Unrecovered {
        title: title_from_path(path),
        detail: format!("{why}\n\nThe recovery file was kept: {}", kept.display()),
    }
}

fn load_one(path: PathBuf) -> Result<Recovered, Unrecovered> {
    let opening = opening_path(&path);
    if let Err(e) = std::fs::rename(&path, &opening) {
        return Err(unrecovered(&path, &path, &e));
    }
    match quill_formats::load(&opening) {
        Ok(mut doc) => {
            doc.touch();
            let title = title_from_path(&path);
            Ok(Recovered {
                opening: Opening {
                    marker: opening.clone(),
                    path: path.clone(),
                },
                title,
                doc,
            })
        }
        Err(e) => Err(unrecovered(&path, &opening, &e)),
    }
}

/// Recovery files left by an earlier process. Damaged files remain on disk
/// for manual salvage; valid ones retain their slot until saved or closed.
pub fn load_all() -> Vec<Result<Recovered, Unrecovered>> {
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
    paths.into_iter().map(load_one).collect()
}

fn delete_copy(path: &Path) {
    if let Err(detail) = try_delete_copy(path) {
        crate::app::alert("Could not remove the recovery copy.", &detail);
    }
}

fn try_delete_copy(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!(
            "An older draft may reopen next time. {}: {e}",
            path.display()
        )),
    }
}

/// A save or close waits for its snapshot. The batch can include other
/// windows whose failures the event loop still needs to report.
#[must_use]
pub fn remove(path: &Path) -> Option<Outcome> {
    let outcome = wait();
    delete_copy(path);
    outcome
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
        let job = |doc: &Document, path: &Path| Job {
            path: path.to_path_buf(),
            doc: doc.snapshot_for_save(),
        };
        let first = job(&doc, &good);
        let bad_job = job(&doc, &bad);
        assert_eq!(doc.undo_label(), Some("Edit"));
        assert_eq!(first.doc.undo_label(), None);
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
        // Saving one window before the event loop polls the batch must
        // still deliver the other window's failure.
        assert!(start(vec![job(&doc, &good), job(&doc, &bad)]));
        let outcome = remove(&good).unwrap();
        assert_eq!(outcome.len(), 2);
        assert_eq!(outcome[1].0, bad);
        assert!(outcome[1].1.is_err());
        assert!(is_idle());
        assert!(!good.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_writer_that_panics_fails_every_path_it_had() {
        let paths = vec![PathBuf::from("a.wrec"), PathBuf::from("b.wrec")];
        let thread = std::thread::spawn(|| -> Outcome { panic!("a writer bug") });
        let outcome = Batch {
            paths: paths.clone(),
            thread,
        }
        .outcome();
        assert!(outcome.iter().map(|(path, _)| path).eq(&paths));
        assert!(outcome.iter().all(|(_, done)| done.is_err()));
    }

    #[test]
    fn an_unreadable_recovery_file_is_reported_and_kept() {
        let dir = std::env::temp_dir().join(format!("quill-recovery-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("7-1-Draft.wrec");
        // A zip's first bytes with nothing behind them.
        std::fs::write(&path, b"PK\x03\x04").unwrap();

        let Err(failed) = load_one(path.clone()) else {
            panic!("a damaged recovery file opened");
        };
        let kept = opening_path(&path);
        assert_eq!(failed.title, "Draft");
        assert!(failed.detail.contains(&kept.display().to_string()));
        assert!(kept.is_file());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cleanup_reports_a_stale_copy_but_accepts_a_missing_one() {
        let path = std::env::temp_dir().join(format!("quill-stale-{}.wrec", std::process::id()));
        // A directory reliably makes remove_file fail, even as root.
        std::fs::create_dir(&path).unwrap();
        let detail = try_delete_copy(&path).unwrap_err();
        assert!(detail.contains("may reopen") && detail.contains(&path.display().to_string()));
        std::fs::remove_dir(&path).unwrap();
        assert!(try_delete_copy(&path).is_ok());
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

        save(Some(&path), &first, "Draft", 1).unwrap();
        save(Some(&path), &second, "Draft", 1).unwrap();

        let back = quill_formats::load(&path).unwrap();
        assert_eq!(back.main.paras[0].text, "Second draft");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        try_delete_copy(&path).unwrap();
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
    fn discarding_a_quarantined_recovery_removes_it() {
        let dir =
            std::env::temp_dir().join(format!("quill-recovery-discard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("7-Draft.wrec");
        let draft = quill_core::text::from_plain_text("Draft");
        save(Some(&path), &draft, "Draft", 1).unwrap();

        let recovered = load_one(path.clone()).unwrap();
        discard(Some(recovered.opening));

        assert!(!path.exists());
        assert!(!opening_path(&path).exists());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
