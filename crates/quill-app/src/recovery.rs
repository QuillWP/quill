//! Atomic autosave files and startup crash recovery.

use crate::build_info::app_text;
use quill_base::background::{self, Task};
use quill_core::Document;
use quill_formats::Format;
use quill_formats::report::DAMAGED_BOOKMARKS;
use std::path::{Path, PathBuf};

const EXTENSION: &str = "wrec";
const OPENING: &str = ".opening";
/// After the serial number of a slot: the file that the document came from has
/// bookmarks that the document does not, or may have. The name says so through
/// every autosave, crash and new try.
const LACKS_BOOKMARKS: &str = ".bookmarks";
/// What to tell the person then.
const BOOKMARKS_WARNING: &str =
    "Some bookmarks may be missing from this recovered draft. Your original file is unchanged.";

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

/// `path`, or if some file has that name or would have it while it is opened, a
/// name like it that none has. The title is after the second hyphen as before.
fn free_path(path: &Path) -> PathBuf {
    let name = path.file_name().and_then(|s| s.to_str());
    let (start, end) = name.and_then(|s| s.split_once('-')).unwrap_or(("0", "0-"));
    let others = (2..).map(|n| path.with_file_name(format!("{start}.{n}-{end}")));
    let mut all = std::iter::once(path.to_path_buf()).chain(others);
    let is_free = |path: &PathBuf| !path.exists() && !opening_path(path).exists();
    all.find(is_free).unwrap_or_else(|| path.to_path_buf())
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

fn new_path(dir: &Path, title: &str, serial: u64, lacks_bookmarks: bool) -> PathBuf {
    dir.join(format!(
        "{}-{serial}{}-{}.{}",
        quill_core::process::id(),
        if lacks_bookmarks { LACKS_BOOKMARKS } else { "" },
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

fn lacks_bookmarks(path: &Path) -> bool {
    let stem = path.file_stem().and_then(|s| s.to_str());
    let serial = stem.and_then(|stem| stem.split('-').nth(1));
    serial.is_some_and(|serial| serial.ends_with(LACKS_BOOKMARKS))
}

/// Where one document's recovery copy lives: `current`, or a new stable
/// slot on its first autosave. `lacks_bookmarks` is for a new one: the file of the
/// document has bookmarks that the document does not.
pub fn slot(
    current: Option<&Path>,
    title: &str,
    serial: u64,
    lacks_bookmarks: bool,
) -> Result<PathBuf, String> {
    match current {
        Some(path) => Ok(path.to_path_buf()),
        None => Ok(new_path(
            &directory()
                .ok_or_else(|| app_text!("", "'s recovery folder is unavailable.").to_string())?,
            title,
            serial,
            lacks_bookmarks,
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
    let path = slot(current, title, serial, false)?;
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
    /// What to tell the person of a file that was not read as it was written.
    pub warning: Option<String>,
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
        let Some(mut path) = path_before_opening(opening) else {
            continue;
        };
        if path.exists() {
            path = free_path(&path);
        }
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

/// A copy of the recovery file `from` that no launch opens or writes over, named
/// for its slot.
fn keep_aside(from: &Path, slot: &Path) -> std::io::Result<PathBuf> {
    let bytes = std::fs::read(from)?;
    let mut copy = slot.with_extension("damaged");
    let mut n = 1;
    // One from an earlier try may be there.
    while copy.exists() && std::fs::read(&copy)? != bytes {
        n += 1;
        copy = slot.with_extension(format!("{n}.damaged"));
    }
    if !copy.exists() {
        quill_base::settings::write_user_file(&copy, &bytes).map_err(std::io::Error::other)?;
    }
    Ok(copy)
}

fn load_one(mut path: PathBuf) -> Result<Recovered, Unrecovered> {
    let from = path.clone();
    if opening_path(&path).exists() {
        // One that could not be opened has the name.
        path = free_path(&path);
    }
    let opening = opening_path(&path);
    if let Err(e) = std::fs::rename(&from, &opening) {
        return Err(unrecovered(&from, &from, &e));
    }
    match quill_formats::load_reported(&opening, true) {
        // Only Quill's own snapshots are put here. Anything else is what is left of
        // one, or was never one, though it can be opened as a document can.
        Ok((_, report)) if !report.source.is_some_and(Format::is_native) => Err(unrecovered(
            &path,
            &opening,
            &"The recovery file is damaged: it is not a Quill document.",
        )),
        // Half of what a file says of its bookmarks is worse than none: they would be
        // saved in the wrong place.
        Ok((_, report)) if report.notes().contains(&DAMAGED_BOOKMARKS) => Err(unrecovered(
            &path,
            &opening,
            &"The recovery file is damaged: its bookmarks do not fit its text.",
        )),
        Ok((mut doc, report)) => {
            doc.touch();
            let warning = if report.is_empty() {
                None
            } else {
                // The next autosave takes the place of this file, so what could
                // not be read is kept beside it.
                let kept = keep_aside(&opening, &path).map_err(|e| {
                    unrecovered(
                        &path,
                        &opening,
                        &format!("Could not keep a copy of it: {e}"),
                    )
                })?;
                let notes = report.notes().join("\n\n");
                let kept = kept.display();
                Some(format!("{notes}\n\nThe recovery file was kept: {kept}"))
            };
            let marks = lacks_bookmarks(&path).then(|| BOOKMARKS_WARNING.to_string());
            let warning = match (marks, warning) {
                (Some(marks), Some(more)) => Some(format!("{marks}\n\n{more}")),
                (marks, warning) => marks.or(warning),
            };
            let title = title_from_path(&path);
            Ok(Recovered {
                opening: Opening {
                    marker: opening.clone(),
                    path: path.clone(),
                },
                title,
                doc,
                warning,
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
    use crate::letters;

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
        let path = new_path(dir, "Draft/One: revised.qwp", 7, false);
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

    /// What cannot be read of a recovery file is not lost to the next autosave.
    #[test]
    fn a_damaged_recovery_file_is_kept_beside_what_was_read() {
        use quill_core::control::Control;
        let dir = std::env::temp_dir().join(format!("quill-damaged-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("7-1-Draft.wrec");
        let mut doc = quill_core::text::from_plain_text("For Ada");
        let id = doc.add_control(Control::default()).unwrap();
        assert!(doc.main.paras[0].controls.push(id, 4, 7));
        save(Some(&path), &doc, "Draft", 1).unwrap();
        let good = load_one(path.clone()).unwrap();
        assert!(good.warning.is_none() && good.doc.has_same_controls(&doc));
        discard(Some(good.opening));

        // The field ends past the text.
        let mut doc = quill_core::text::from_plain_text("For Ada");
        let id = doc.add_control(Control::default()).unwrap();
        assert!(doc.main.paras[0].controls.push(id, 4, 70));
        save(Some(&path), &doc, "Draft", 1).unwrap();
        let damaged = std::fs::read(&path).unwrap();
        for _ in 0..2 {
            let back = load_one(path.clone()).unwrap();
            assert_eq!(back.doc.main.paras[0].text, "For Ada");
            assert!(back.doc.controls_in_text().is_empty());
            let kept = path.with_extension("damaged");
            let warning = back.warning.unwrap();
            assert!(warning.contains(quill_formats::report::DAMAGED_FIELDS));
            assert!(warning.contains(&kept.display().to_string()));
            // A crash before the next autosave: the file is read once more.
            finish(&back.opening).unwrap();
        }
        save(
            Some(&path),
            &quill_core::text::from_plain_text("On"),
            "Draft",
            1,
        )
        .unwrap();
        assert_eq!(
            std::fs::read(path.with_extension("damaged")).unwrap(),
            damaged
        );
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// One session's file is damaged, and so is the next one's in the same place: each
    /// is kept as it was, and so is what was kept there before.
    #[test]
    fn each_damaged_recovery_file_is_kept() {
        use quill_core::control::Control;
        let dir = std::env::temp_dir().join(format!("quill-damaged-two-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("7-1-Draft.wrec");
        std::fs::write(path.with_extension("damaged"), "from before").unwrap();
        let mut all = vec![b"from before".to_vec()];
        for (n, text) in ["For Ada", "For Zoe", "For Ada"].into_iter().enumerate() {
            let mut doc = quill_core::text::from_plain_text(text);
            // It ends past the text, or is in the middle of a letter that is not there.
            let id = doc.add_control(Control::default()).unwrap();
            assert!(doc.main.paras[0].controls.push(id, 4, 70 + n));
            save(Some(&path), &doc, "Draft", 1).unwrap();
            let damaged = std::fs::read(&path).unwrap();
            let back = load_one(path.clone()).unwrap();
            assert_eq!(back.doc.main.paras[0].text, text);
            let kept = path.with_extension(format!("{}.damaged", n + 2));
            assert!(back.warning.unwrap().contains(&kept.display().to_string()));
            all.push(damaged);
            for (n, was) in all.iter().enumerate() {
                let name = match n {
                    0 => "damaged".to_string(),
                    _ => format!("{}.damaged", n + 1),
                };
                let now = std::fs::read(path.with_extension(&name)).unwrap();
                assert!(now == *was, "{name}");
            }
            discard(Some(back.opening));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Only a snapshot that Quill wrote is one. Any other file in its place, text or
    /// a document of another kind, is reported and stays as it was, also when it is
    /// tried again, and a later autosave can still use the place.
    #[test]
    fn a_recovery_file_has_to_be_a_snapshot_of_quill() {
        let dir = std::env::temp_dir().join(format!("quill-not-own-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let doc = quill_core::text::from_plain_text("Draft");
        let others = [
            b"".to_vec(),
            b"P".to_vec(),
            b"PK".to_vec(),
            b"PK\x03".to_vec(),
            b"ordinary text".to_vec(),
            b"{\\rtf1 Text}".to_vec(),
            b"<html><body>Text</body></html>".to_vec(),
            quill_formats::docx::write(&doc, 0),
        ];
        for (i, bytes) in others.iter().enumerate() {
            let path = dir.join(format!("7-{i}-Draft.wrec"));
            std::fs::write(&path, bytes).unwrap();
            for _ in 0..2 {
                let Err(failed) = load_one(path.clone()) else {
                    panic!("{i} was taken for a snapshot");
                };
                let opening = opening_path(&path);
                assert!(failed.detail.contains(&opening.display().to_string()));
                assert!(!path.exists());
                assert_eq!(std::fs::read(&opening).unwrap(), *bytes);
                retry_interrupted(&[opening]);
            }
            // An autosave that comes to have the same name does not take its place, nor
            // does a try of the old one take that of the new.
            for is_tried_again in [false, true] {
                let opening = opening_path(&path);
                std::fs::rename(&path, &opening).unwrap();
                save(Some(&path), &doc, "Draft", 1).unwrap();
                if is_tried_again {
                    retry_interrupted(std::slice::from_ref(&opening));
                }
                let good = load_one(path.clone()).unwrap();
                assert_eq!((good.title.as_str(), &good.doc.main), ("Draft", &doc.main));
                let all = std::fs::read_dir(&dir).unwrap();
                let mut all = all.map(|file| file.unwrap().path());
                let kept = all.find(|at| std::fs::read(at).unwrap() == *bytes);
                let kept = kept.unwrap_or_else(|| panic!("{i} is lost"));
                discard(Some(good.opening));
                assert!(kept.exists());
                std::fs::rename(kept, &path).unwrap();
            }
            std::fs::remove_file(&path).unwrap();
        }
        // Open still reads any of these as text.
        for bytes in &others[..5] {
            let path = dir.join("Notes.txt");
            std::fs::write(&path, bytes).unwrap();
            let doc = quill_formats::load(&path).unwrap();
            assert_eq!(doc.main.paras[0].text.as_bytes(), *bytes);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A recovery file that was cut short anywhere is still there after a try, with
    /// all that it had, and is never taken for a whole one.
    #[test]
    fn a_recovery_file_that_was_cut_short_is_kept() {
        use quill_core::control::Control;
        let dir = std::env::temp_dir().join(format!("quill-cut-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("7-1-Draft.wrec");
        let mut doc = quill_core::text::from_plain_text("For Ada");
        let id = doc.add_control(Control::default()).unwrap();
        assert!(doc.main.paras[0].controls.push(id, 4, 7));
        save(Some(&path), &doc, "Draft", 1).unwrap();
        let whole = std::fs::read(&path).unwrap();
        for len in (0..4).chain((4..whole.len()).step_by(7)) {
            let _ = std::fs::remove_file(&path);
            let _ = std::fs::remove_file(opening_path(&path));
            std::fs::write(&path, &whole[..len]).unwrap();
            let back = load_one(path.clone());
            assert!(back.is_err(), "{len} of {}", whole.len());
            let all = std::fs::read_dir(&dir).unwrap();
            let mut all = all.map(|file| std::fs::read(file.unwrap().path()).unwrap());
            assert!(all.any(|bytes| bytes == whole[..len]), "{len}");
        }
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

    /// After a crash the bookmarks of a .docx are where they were, in each kind of
    /// text, and stay there as it is edited further. The .docx is gone, and the
    /// window knows nothing of it.
    #[test]
    fn a_recovered_document_has_its_bookmarks() {
        let pair = |id: u8, name: &str, inside: &str| {
            format!(
                r#"<w:bookmarkStart w:id="{id}" w:name="{name}"/>{inside}<w:bookmarkEnd w:id="{id}"/>"#
            )
        };
        let word = "<w:r><w:t>A\u{e9}b</w:t></w:r>";
        let marked = pair(4, "One", word) + &pair(5, "Two", "") + &pair(6, "Three", "");
        let dir = std::env::temp_dir().join(format!("quill-marked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (story, part) in letters::HOMES {
            let (_, mut doc) = letters::open_followed(letters::file(part, &marked));
            assert_eq!(doc.bookmarks_in_text().len(), 3, "{part}");
            // In the main text the first is then over two paragraphs.
            let at = letters::find(&doc, story, "b");
            letters::edit(&mut doc, story, at, (0, "x"));
            if story == quill_core::StoryId::Main {
                doc.split_paragraph(story, at);
            }
            let slot = dir.join("7-1-Word.wrec");
            save(Some(&slot), &doc, "Word", 1).unwrap();
            let mut back = load_one(slot.clone()).unwrap();
            assert!(back.warning.is_none(), "{part}");
            assert!(back.doc.main == doc.main && back.doc.notes == doc.notes);
            assert!(back.doc.has_same_bookmarks(&doc), "{part}");
            assert_ne!(back.doc.bookmarks_in_text(), doc.bookmarks_in_text());
            assert_eq!(back.title, "Word");
            // And after another crash.
            for doc in [&mut doc, &mut back.doc] {
                let at = letters::find(doc, story, "b");
                letters::edit(doc, story, at, (1, "\u{e9}\u{e9}"));
            }
            assert!(back.doc.has_same_bookmarks(&doc), "{part}");
            let slot = finish(&back.opening).unwrap();
            save(Some(&slot), &back.doc, "Word", 1).unwrap();
            let last = load_one(slot).unwrap();
            assert!(last.warning.is_none() && last.doc.has_same_bookmarks(&doc));
            assert_eq!(last.doc.bookmarks_in_text().len(), 3, "{part}");
            discard(Some(last.opening));
        }
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The file of the document had bookmarks that the document did not. Every
    /// recovery says so, whatever became of the slot, until the draft is saved.
    #[test]
    fn a_draft_that_lacks_bookmarks_says_so_every_time() {
        let dir = std::env::temp_dir().join(format!("quill-lacks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let doc = quill_core::text::from_plain_text("For Ada");
        for (title, lacks) in [("Word", true), ("Word", false), ("a.bookmarks-b", false)] {
            let slot = new_path(&dir, title, 1, lacks);
            save(Some(&slot), &doc, title, 1).unwrap();
            save(Some(&slot), &doc, title, 1).unwrap();
            let first = load_one(slot).unwrap();
            // Quill stops before the window is drawn, and tries again beside another.
            let taken = path_before_opening(&first.opening.marker).unwrap();
            save(Some(&taken), &doc, title, 1).unwrap();
            retry_interrupted(std::slice::from_ref(&first.opening.marker));
            for _ in 0..2 {
                let back = load_one(waiting(&dir)).unwrap();
                let want = lacks.then_some(BOOKMARKS_WARNING);
                assert_eq!(back.warning.as_deref(), want, "{title}");
                assert_eq!(back.title, title_from_path(&taken));
                let slot = finish(&back.opening).unwrap();
                save(Some(&slot), &back.doc, title, 1).unwrap();
                assert_eq!(lacks_bookmarks(&slot), lacks);
                std::fs::remove_file(slot).unwrap();
            }
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The first recovery file in `dir` that waits to be opened.
    fn waiting(dir: &Path) -> PathBuf {
        let all = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path());
        all.filter(|path| !is_opening(path)).min().unwrap()
    }

    /// Bookmarks that do not fit fail the recovery, and the file is still there to
    /// open for its text.
    #[test]
    fn damaged_bookmarks_fail_the_recovery() {
        use quill_core::bookmark::{Bookmark, Owner, Side};
        let dir = std::env::temp_dir().join(format!("quill-unmarked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("7-1-Draft.wrec");
        let mut doc = quill_core::text::from_plain_text("For Ada");
        let one = Bookmark {
            part: "word/document.xml".into(),
            number: "4".into(),
            name: "MarkOne".into(),
            owner: Owner::Body,
        };
        let id = doc.add_bookmark(one).unwrap();
        for (at, side) in [(4, Side::Start), (7, Side::End)] {
            assert!(doc.main.paras[0].bookmarks.push(at, side, id));
        }
        save(Some(&path), &doc, "Draft", 1).unwrap();
        // Its name is no text any more.
        let good = std::fs::read(&path).unwrap();
        let from = quill_formats::zip::Archive::open(&good).unwrap();
        let mut to = quill_formats::zip::Writer::new(0);
        for name in from.names() {
            let mut data = from.read(name).unwrap().unwrap();
            if let Some(at) = data.windows(7).position(|w| w == b"MarkOne") {
                data[at] = 0xFF;
            }
            to.add(name, &data);
        }
        let damaged = to.finish();
        std::fs::write(&path, &damaged).unwrap();
        let failed = load_one(path.clone()).err().unwrap();
        assert!(failed.detail.contains("bookmarks"), "{}", failed.detail);
        let kept = opening_path(&path);
        assert!(failed.detail.contains(&kept.display().to_string()));
        assert_eq!(std::fs::read(&kept).unwrap(), damaged);
        let text = quill_formats::load(&kept).unwrap();
        assert!(text.main.paras[0].text == "For Ada" && !text.has_bookmarks());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
