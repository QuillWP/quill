//! Keeping a save from replacing a .docx with less than it held. Quill's
//! writer builds the whole file again from what the reader understood, so
//! it may replace only a file it can reproduce. Changes to the text of simple
//! paragraphs are written into any other file with the rest as it was. What that
//! cannot do goes into a converted copy, and the file is left alone.

use super::doc_windows::file_name;
use super::files::{SavePrompts, SaveStop, same_file};
use crate::build_info::{APP_NAME, app_text};
use quill_formats::docx::patch::patched;
use quill_formats::docx::source::{DocxSource, LeftOut, is_at_risk};
use quill_formats::{Format, SaveFailure};
use quill_view::docview::{DocView, DocxOrigin};
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What saving a document to one path may do.
#[derive(Debug, PartialEq)]
pub(super) enum Plan {
    /// Write the document as Quill writes any other.
    Write,
    /// Nothing was changed: write the file it was opened from.
    CopySource(Arc<DocxSource>),
    /// Write that file with the edited text in it, and all else as it was.
    Patch(Arc<DocxSource>),
    /// Write a new file, once the person knows it can hold less.
    Convert,
    /// The path holds something that would be lost.
    Refuse,
}

impl Plan {
    /// The whole package to write, when nothing is left out of it.
    fn package(&self) -> Option<&Arc<DocxSource>> {
        match self {
            Plan::CopySource(package) | Plan::Patch(package) => Some(package),
            Plan::Write | Plan::Convert | Plan::Refuse => None,
        }
    }

    /// Whether the file keeps everything, so there is nothing to warn of.
    pub(super) fn keeps_everything(&self) -> bool {
        self.package().is_some()
    }
}

fn is_one_of(paths: &[PathBuf], path: &Path) -> bool {
    paths.iter().any(|own| same_file(own, path))
}

/// Whether the backup that a save to `path` makes would take the place of a
/// file this document came from. That Quill can write the document again is
/// no leave to lose the file: a save that stops after its backup has written
/// nothing yet. A file that still has the same in it may be backed up there.
fn replaces_source(view: &DocView, path: &Path, backs_up: bool) -> bool {
    let Some(origin) = view.docx_origin.as_ref().filter(|_| backs_up) else {
        return false;
    };
    let Some(backup) = quill_formats::backup_path(path).filter(|_| path.exists()) else {
        return false;
    };
    if is_one_of(&origin.earlier, &backup) {
        return true;
    }
    let own = origin.converted || origin.source.survives_rewrite();
    let is_copy = own && is_one_of(&origin.paths, path) && !was_changed(view, path);
    is_one_of(&origin.paths, &backup) && !is_copy
}

/// Decide what a save of `view` to `path` as `format` may do.
/// `backs_up` is whether the save first copies the old file to its backup.
pub(super) fn plan(view: &DocView, path: &Path, format: Format, backs_up: bool) -> Plan {
    if view.recovered && view.path.as_deref() != Some(path) && is_at_risk(path) {
        return Plan::Refuse;
    }
    let Some(origin) = &view.docx_origin else {
        return Plan::Write;
    };
    // The backup is written before the file is, so it comes first whatever
    // the file gets.
    if is_one_of(&origin.earlier, path) || replaces_source(view, path, backs_up) {
        return Plan::Refuse;
    }
    // Quill can write its own file again, whole.
    let own = origin.converted || origin.source.survives_rewrite();
    let as_docx = format == Format::Docx;
    let as_opened = !origin.superseded && !view.doc.is_modified() && !(own && looks_new(view));
    if as_docx && as_opened && origin.source.is_plain_document() {
        return Plan::CopySource(origin.source.clone());
    }
    if own {
        return Plan::Write;
    }
    // A backup is kept as it is, so it has no backup of its own.
    if as_docx
        && quill_formats::backup_path(path).is_some()
        && let Some(plan) = in_place(origin, view)
    {
        return plan;
    }
    if is_one_of(&origin.paths, path) {
        Plan::Refuse
    } else if as_docx {
        Plan::Convert
    } else {
        Plan::Write
    }
}

/// Whether the document is shown in another view than its file says, which
/// Quill's own files keep and which is no change of the document.
fn looks_new(view: &DocView) -> bool {
    let kept = view.doc.props.view.as_ref();
    kept.is_some_and(|kept| *kept != view.current_view())
}

/// The source with the document's edits in it, if that is all of them.
fn in_place(origin: &DocxOrigin, view: &DocView) -> Option<Plan> {
    if !origin.source.is_plain_document() {
        return None;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    match patched(&origin.source, &view.doc, now) {
        Ok(Cow::Borrowed(_)) => Some(Plan::CopySource(origin.source.clone())),
        Ok(Cow::Owned(bytes)) => Some(Plan::Patch(Arc::new(
            origin.source.edited_for_save(bytes, &view.doc, now),
        ))),
        Err(why) => {
            quill_base::ev!("the edit cannot be saved in place: {why:?}");
            None
        }
    }
}

/// Whether a save has the person's leave to write a converted copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Consent {
    NotAsked,
    Given,
    /// Save a Copy protects the source and grants no conversion consent.
    ProtectOriginal,
}

/// Before Save writes to the document's own file: what to write there, or
/// None when the person agreed to save a converted copy somewhere else.
pub(super) fn settle_own_file(
    view: &DocView,
    path: &Path,
    format: Format,
    prompts: &mut dyn SavePrompts,
) -> Result<Option<Plan>, SaveStop> {
    leave_backup(view, path, backs_up(), prompts)?;
    match plan(view, path, format, backs_up()) {
        Plan::Convert | Plan::Refuse => ask_to_convert(view, prompts).map(|()| None),
        plan => {
            leave_if_changed(view, path, &plan, prompts)?;
            Ok(Some(plan))
        }
    }
}

/// Before a save writes to `path`, which the person chose: what to write.
pub(super) fn settle_destination(
    view: &DocView,
    path: &Path,
    format: Format,
    consent: Consent,
    prompts: &mut dyn SavePrompts,
) -> Result<Plan, SaveStop> {
    leave_backup(view, path, backs_up(), prompts)?;
    if consent == Consent::ProtectOriginal && expected(view, path).is_some() {
        prompts.original_is_protected(&file_name(path));
        return Err(SaveStop::Cancelled);
    }
    let plan = plan(view, path, format, backs_up());
    match plan {
        Plan::Refuse => {
            prompts.original_is_protected(&file_name(path));
            return Err(SaveStop::Cancelled);
        }
        Plan::Convert if consent != Consent::Given => {
            ask_to_convert(view, prompts)?;
        }
        Plan::Convert | Plan::Write | Plan::CopySource(_) | Plan::Patch(_) => {}
    }
    leave_if_changed(view, path, &plan, prompts)?;
    Ok(plan)
}

/// Ask only after the ordinary guard has allowed an edit to the source.
/// Exact copies, whole rewrites of reproducible files and conversions have
/// their own paths. Only record() after a successful write consumes the warning.
pub(super) fn protect_original(
    view: &DocView,
    path: &Path,
    plan: &Plan,
    ask: impl FnOnce() -> Option<bool>,
) -> Result<bool, SaveStop> {
    if matches!(plan, Plan::Patch(_))
        && view.docx_origin.as_ref().is_some_and(|o| !o.saved_here)
        && expected(view, path).is_some_and(|source| !source.names_quill())
    {
        return ask().ok_or(SaveStop::Cancelled);
    }
    Ok(false)
}

/// What the file at `path` holds, if it is known to hold the source.
fn expected<'a>(view: &'a DocView, path: &Path) -> Option<&'a DocxSource> {
    let origin = view.docx_origin.as_ref()?;
    is_one_of(&origin.paths, path).then_some(&*origin.source)
}

/// Stop a save that would put the source back over what something else has
/// written to its file since. The contents are compared, not the time, so
/// a file only touched or synced is no reason to stop.
fn leave_if_changed(
    view: &DocView,
    path: &Path,
    plan: &Plan,
    prompts: &mut dyn SavePrompts,
) -> Result<(), SaveStop> {
    if plan.keeps_everything() && was_changed(view, path) {
        prompts.source_was_changed(&file_name(path));
        return Err(SaveStop::Cancelled);
    }
    Ok(())
}

/// Stop a save whose backup would replace a file the document came from.
fn leave_backup(
    view: &DocView,
    path: &Path,
    backs_up: bool,
    prompts: &mut dyn SavePrompts,
) -> Result<(), SaveStop> {
    if replaces_source(view, path, backs_up) {
        prompts.backup_is_open(&file_name(path));
        return Err(SaveStop::Cancelled);
    }
    Ok(())
}

fn ask_to_convert(view: &DocView, prompts: &mut dyn SavePrompts) -> Result<(), SaveStop> {
    let notes = view
        .docx_origin
        .as_ref()
        .map_or(&[][..], |origin| &origin.notes);
    if prompts.convert_docx(&view.title, notes) {
        Ok(())
    } else {
        Err(SaveStop::Cancelled)
    }
}

fn backs_up() -> bool {
    quill_base::settings::with(|settings| settings.make_backup)
}

/// Whether the file at `path` should hold the source and something else has
/// written to it since, even if its size and time say nothing of it.
pub(super) fn was_changed(view: &DocView, path: &Path) -> bool {
    expected(view, path)
        .is_some_and(|source| std::fs::read(path).is_ok_and(|now| now != source.bytes()))
}

/// Write `view` to `path` as `plan` says. With `replace_changed` the person
/// agreed to lose what something else wrote there. Returns the file when
/// Quill wrote the whole of it from a document that came from a .docx.
pub(super) fn write(
    view: &DocView,
    path: &Path,
    format: Format,
    plan: &Plan,
    replace_changed: bool,
) -> Result<Option<Arc<DocxSource>>, SaveFailure> {
    let replaces = expected(view, path).filter(|_| !replace_changed);
    match plan {
        Plan::CopySource(package) | Plan::Patch(package) => {
            quill_formats::save_docx_package(package, path, replaces).map(|()| None)
        }
        Plan::Write | Plan::Convert if format == Format::Docx && view.docx_origin.is_some() => {
            quill_formats::save_docx(&view.doc, path, replaces).map(|file| Some(Arc::new(file)))
        }
        Plan::Write | Plan::Convert => {
            quill_formats::save_checked(&view.doc, path, format).map(|()| None)
        }
        Plan::Refuse => Err(SaveFailure::Other(
            app_text!("", " cannot replace this file without losing part of it.").into(),
        )),
    }
}

/// The save to `path` succeeded: remember which files hold the source. A
/// patched one is the source from here on, so the next save starts from it,
/// and so is `written`, from `write`.
pub(super) fn record(
    view: &mut DocView,
    path: &Path,
    plan: &Plan,
    written: Option<Arc<DocxSource>>,
) {
    let Some(origin) = &mut view.docx_origin else {
        return;
    };
    match plan {
        Plan::CopySource(_) => {
            if !is_one_of(&origin.paths, path) {
                origin.paths.push(path.to_path_buf());
            }
            origin.superseded = false;
        }
        Plan::Patch(package) => {
            package.identify(&mut view.doc);
            move_on(origin, path, package.clone());
        }
        Plan::Write | Plan::Convert | Plan::Refuse => match written {
            Some(package) => {
                move_on(origin, path, package);
                origin.converted = true;
                // This file has only those of the document.
                origin.leaves_bookmarks = false;
            }
            None => origin.superseded = true,
        },
    }
}

/// `source` is what `path` holds and the document is from here on. The
/// files with the source before it stay as they are, unless Quill can write
/// them again.
fn move_on(origin: &mut DocxOrigin, path: &Path, source: Arc<DocxSource>) {
    let old = std::mem::replace(&mut origin.paths, vec![path.to_path_buf()]);
    if !origin.converted && !origin.source.survives_rewrite() {
        let old = old.into_iter().filter(|own| !same_file(own, path));
        origin.earlier.extend(old);
    }
    origin.saved_here = true;
    origin.source = source;
    origin.superseded = false;
}

/// Whether the file that `view` was last saved to has bookmarks that the document does
/// not, or may have, so that a recovery copy of it lacks them.
pub(super) fn lacks_bookmarks(view: &DocView) -> bool {
    let origin = view.docx_origin.as_ref();
    origin.is_some_and(|origin| origin.leaves_bookmarks && !origin.superseded)
}

/// Remember the .docx at `path` that `view` was opened from. A document
/// opened as an Untitled copy remembers it too, since Save As can choose it.
pub(super) fn remember_origin(
    view: &mut DocView,
    path: &Path,
    report: &quill_formats::report::ImportReport,
) {
    view.docx_origin = report.docx.clone().map(|source| DocxOrigin {
        source,
        paths: vec![path.to_path_buf()],
        notes: report.notes().to_vec(),
        earlier: Vec::new(),
        leaves_bookmarks: report.bookmarks != LeftOut::Nothing,
        superseded: false,
        converted: false,
        saved_here: false,
    });
}

/// The question before a converted copy: its first line, then the rest.
pub(super) fn convert_question(name: &str, notes: &[&str]) -> (String, String) {
    const MOST: usize = 6;
    let mut detail = String::from(app_text!(
        "This file holds something ",
        " does not keep, which may not show in the window. Saving over the file would \
         remove it. Most changes to text and its formatting can be saved into such a file, \
         but one of these changes cannot."
    ));
    if !notes.is_empty() {
        detail.push_str("\n\nWhen the file was opened:");
        for note in notes.iter().take(MOST) {
            detail.push_str("\n- ");
            detail.push_str(note);
        }
        if notes.len() > MOST {
            detail.push_str(&format!("\n- and {} more", notes.len() - MOST));
        }
    }
    detail.push_str(app_text!(
        "\n\nA converted copy is a new file with your changes and what ",
        " can keep. The original stays as it is."
    ));
    (
        format!(
            "{APP_NAME} cannot save these changes to \u{201c}{name}\u{201d} without losing part of it."
        ),
        detail,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::files::record_saved_file;
    use quill_core::{Document, Position, Selection, StoryId};
    use quill_formats::{docx, zip};

    /// Answers the guard's questions and counts them. Any other question
    /// is a failure.
    #[derive(Default)]
    struct Script {
        convert: Option<bool>,
        asked: usize,
        protected: usize,
        changed: usize,
        backups: usize,
    }

    impl SavePrompts for Script {
        fn convert_docx(&mut self, _: &str, _: &[&'static str]) -> bool {
            self.asked += 1;
            self.convert.expect("no question about a copy expected")
        }
        fn original_is_protected(&mut self, _: &str) {
            self.protected += 1;
        }
        fn backup_is_open(&mut self, _: &str) {
            self.backups += 1;
        }
        fn source_was_changed(&mut self, _: &str) {
            self.changed += 1;
        }
        fn docx_losses(&mut self, _: &[&'static str]) -> bool {
            panic!("no Word question expected")
        }
        fn markdown_losses(&mut self, _: &[&'static str]) -> bool {
            panic!("no Markdown question expected")
        }
        fn format_warning(&mut self, _: String) -> bool {
            panic!("no format question expected")
        }
        fn replace_changed_file(&mut self, _: &str) -> bool {
            panic!("no replace question expected")
        }
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(label: &str) -> Folder {
            let dir =
                std::env::temp_dir().join(format!("quill-guard-{label}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Folder(dir)
        }

        fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A .docx Quill wrote.
    fn own() -> Vec<u8> {
        docx::write(&quill_core::text::from_plain_text("First"), 1_700_000_000)
    }

    /// The same with a part Quill does not know, and says nothing about.
    fn foreign() -> Vec<u8> {
        let own = own();
        let from = zip::Archive::open(&own).unwrap();
        let mut to = zip::Writer::new(0);
        for name in from.names() {
            to.add(name, &from.read(name).unwrap().unwrap());
        }
        to.add("customXml/item7.xml", b"<record>AuditRecord</record>");
        to.finish()
    }

    fn word_properties(app: &str) -> Vec<u8> {
        let bytes = foreign();
        let from = zip::Archive::open(&bytes).unwrap();
        let mut out = zip::Writer::new(0);
        for name in from.names() {
            let mut data = from.read(name).unwrap().unwrap();
            if name == "docProps/app.xml" {
                data = format!(r#"<p:Properties xmlns:p="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><p:Company>Example</p:Company>{app}</p:Properties>"#).into_bytes();
            }
            if name == "docProps/core.xml" {
                data = String::from_utf8(data)
                    .unwrap()
                    .replace(
                        "</cp:coreProperties>",
                        "<cp:lastModifiedBy>Ada</cp:lastModifiedBy></cp:coreProperties>",
                    )
                    .into_bytes();
            }
            out.add(name, &data);
        }
        out.finish()
    }

    #[test]
    fn first_save_offers_a_copy_without_losing_the_original() {
        let dir = Folder::new("beta-copy");
        let original = word_properties(
            "<p:Application>Microsoft Office Word</p:Application><p:AppVersion>16.0000</p:AppVersion>",
        );
        let path = dir.file("Word.docx", &original);
        let mut view = open(&path);
        let mut ask = Script::default();
        let unchanged = plan(&view, &path, Format::Docx, false);
        assert!(matches!(unchanged, Plan::CopySource(_)));
        assert_eq!(
            protect_original(&view, &path, &unchanged, || panic!()),
            Ok(false)
        );
        type_mark(&mut view);
        let plan = settle_own_file(&view, &path, Format::Docx, &mut ask)
            .unwrap()
            .unwrap();
        assert!(matches!(plan, Plan::Patch(_)));
        assert_eq!(
            protect_original(&view, &path, &plan, || None),
            Err(SaveStop::Cancelled)
        );
        assert!(view.doc.is_modified());
        assert_eq!(
            protect_original(&view, &path, &plan, || Some(true)),
            Ok(true)
        );
        assert_eq!(
            settle_destination(
                &view,
                &path,
                Format::Docx,
                Consent::ProtectOriginal,
                &mut ask
            ),
            Err(SaveStop::Cancelled)
        );
        let copy = dir.0.join("Word (copy).docx");
        save_to(&mut view, &copy, Consent::ProtectOriginal, &mut ask).unwrap();
        assert_eq!(text(&copy), "First!");
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let saved = std::fs::read(&copy).unwrap();
        let parts = zip::Archive::open(&saved).unwrap();
        let props = String::from_utf8(parts.read("docProps/app.xml").unwrap().unwrap()).unwrap();
        assert!(props.contains("<p:Application>Quill</p:Application>"));
        assert!(props.contains("<p:Company>Example</p:Company>"));
        assert!(!props.contains("16.0000"));
        for (name, bytes) in other_parts(&original) {
            if name != "docProps/app.xml" {
                assert_eq!(parts.read(&name).unwrap().unwrap(), bytes)
            }
        }
        assert!(open(&copy).docx_origin.unwrap().source.names_quill());
    }

    #[test]
    fn first_save_anyway_checks_external_changes_and_only_remembers_success() {
        let dir = Folder::new("beta-anyway");
        for props in [
            "",
            "<p:Application>LibreOffice</p:Application>",
            "<p:Application>Word</p:Application><p:Application>Quill</p:Application>",
        ] {
            let bytes = word_properties(props);
            let path = dir.file("Other.docx", &bytes);
            let mut view = open(&path);
            let mut ask = Script::default();
            type_mark(&mut view);
            let first = settle_own_file(&view, &path, Format::Docx, &mut ask)
                .unwrap()
                .unwrap();
            assert_eq!(
                protect_original(&view, &path, &first, || Some(false)),
                Ok(false)
            );
            std::fs::write(&path, b"changed").unwrap();
            assert!(write(&view, &path, Format::Docx, &first, false).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), b"changed");
            assert_eq!(
                protect_original(&view, &path, &first, || None),
                Err(SaveStop::Cancelled)
            );
            std::fs::write(&path, &bytes).unwrap();
            assert_eq!(save_own(&mut view, &mut ask), Ok(true));
            type_mark(&mut view);
            let next = plan(&view, &path, Format::Docx, false);
            assert_eq!(
                protect_original(&view, &path, &next, || panic!()),
                Ok(false)
            );
            assert_eq!(save_own(&mut view, &mut ask), Ok(true));
            assert_eq!(text(&path), "First!!");
            let mut again = open(&path);
            type_mark(&mut again);
            let next = plan(&again, &path, Format::Docx, false);
            let opaque = props.matches("<p:Application>").count() > 1;
            assert_eq!(
                protect_original(&again, &path, &next, || Some(true)),
                Ok(opaque)
            );
        }
    }

    /// Open `path` the way the app does.
    fn open(path: &Path) -> DocView {
        open_as(path, quill_formats::Opening::default())
    }

    /// The same with the fields of its forms, as `QUILL_FORM_FIELDS=1` has it.
    fn open_form(path: &Path) -> DocView {
        let opening = quill_formats::Opening {
            reads_fields: true,
            ..quill_formats::Opening::default()
        };
        open_as(path, opening)
    }

    fn open_as(path: &Path, opening: quill_formats::Opening) -> DocView {
        let (doc, report) = quill_formats::load_as(path, opening).unwrap();
        let mut view = DocView::new(doc, file_name(path));
        remember_origin(&mut view, path, &report);
        view.path = Some(path.to_path_buf());
        view.opened_as = report.source;
        view
    }

    fn type_mark(view: &mut DocView) {
        let chp = view.doc.main.paras[0].chp_at(0);
        let at = Position::new(0, view.doc.main.paras[0].len());
        view.doc.begin("Typing", Selection::caret(at));
        let end = view.doc.insert_text(StoryId::Main, at, "!", chp);
        view.doc.commit(Selection::caret(end));
        assert!(view.doc.is_modified());
    }

    /// An edit that is more than text, so a file cannot take it in place.
    fn type_indented(view: &mut DocView) {
        type_mark(view);
        let kern = r#"<w:kern w:val="28"/>"#;
        let word = quill_core::word_settings::intern([("kern".into(), kern.into())].into());
        view.doc.main.paras[0].mark_chp.word = word;
    }

    /// Save to a chosen file: the steps `App::save` takes once it has one.
    fn save_to(
        view: &mut DocView,
        path: &Path,
        consent: Consent,
        ask: &mut Script,
    ) -> Result<(), SaveStop> {
        let format = Format::from_path(path).unwrap();
        let plan = settle_destination(view, path, format, consent, ask)?;
        let written = write(view, path, format, &plan, false).unwrap();
        record(view, path, &plan, written);
        record_saved_file(view, path, true);
        Ok(())
    }

    fn text(path: &Path) -> String {
        quill_formats::load(path).unwrap().main.paras[0]
            .text
            .clone()
    }

    #[test]
    fn a_file_quill_reproduces_saves_in_place() {
        let dir = Folder::new("own");
        let path = dir.file("Own.docx", &own());
        let mut view = open(&path);
        type_mark(&mut view);
        let mut ask = Script::default();
        assert_eq!(
            settle_own_file(&view, &path, Format::Docx, &mut ask),
            Ok(Some(Plan::Write))
        );
        save_to(&mut view, &path, Consent::NotAsked, &mut ask).unwrap();
        assert_eq!((ask.asked, ask.protected), (0, 0));
        assert_eq!(text(&path), "First!");
        // And again when it is opened another day.
        let mut view = open(&path);
        type_mark(&mut view);
        save_to(&mut view, &path, Consent::NotAsked, &mut ask).unwrap();
        assert_eq!(text(&path), "First!!");
    }

    #[test]
    fn an_edit_that_is_more_than_text_never_replaces_the_file() {
        let dir = Folder::new("foreign");
        let bytes = foreign();
        let path = dir.file("Word.docx", &bytes);
        let mut view = open(&path);
        assert!(view.docx_origin.as_ref().unwrap().notes.is_empty());
        type_indented(&mut view);

        // Cancel leaves the file and the unsaved work as they were.
        let mut ask = Script {
            convert: Some(false),
            ..Script::default()
        };
        assert_eq!(
            settle_own_file(&view, &path, Format::Docx, &mut ask),
            Err(SaveStop::Cancelled)
        );
        assert_eq!(ask.asked, 1);
        assert!(view.doc.is_modified());

        // Agreeing to a copy does not allow choosing the original for it.
        let mut ask = Script {
            convert: Some(true),
            ..Script::default()
        };
        assert_eq!(
            settle_own_file(&view, &path, Format::Docx, &mut ask),
            Ok(None)
        );
        let consent = Consent::Given;
        assert!(save_to(&mut view, &path, consent, &mut ask).is_err());
        assert_eq!((ask.asked, ask.protected), (1, 1));
        assert!(view.doc.is_modified());

        // Nor does a second try at the writer itself.
        assert!(write(&view, &path, Format::Docx, &Plan::Refuse, true).is_err());

        let copy = dir.0.join("Word (converted).docx");
        save_to(&mut view, &copy, consent, &mut ask).unwrap();
        assert_eq!(ask.asked, 1, "asked once for one save");
        assert_eq!(text(&copy), "First!");
        assert_eq!(std::fs::read(&path).unwrap(), bytes);

        // The copy is Quill's own file now, and saves in place.
        type_mark(&mut view);
        let mut ask = Script::default();
        assert_eq!(
            settle_own_file(&view, &copy, Format::Docx, &mut ask),
            Ok(Some(Plan::Write))
        );
        save_to(&mut view, &copy, Consent::NotAsked, &mut ask).unwrap();
        assert_eq!(text(&copy), "First!!");
        // The original stays out of reach, by any later Save As.
        assert!(save_to(&mut view, &path, Consent::NotAsked, &mut ask).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }

    #[cfg(unix)]
    #[test]
    fn another_name_for_the_original_is_still_the_original() {
        let dir = Folder::new("alias");
        let bytes = foreign();
        let path = dir.file("Word.docx", &bytes);
        let alias = dir.0.join("Alias.docx");
        std::os::unix::fs::symlink(&path, &alias).unwrap();
        let mut others = vec![
            alias,
            dir.0
                .join("../")
                .join(path.strip_prefix(dir.0.parent().unwrap()).unwrap()),
        ];
        // A disk that ignores case has the file under this name too.
        let upper = dir.0.join("WORD.DOCX");
        if upper.exists() {
            others.push(upper);
        }
        let mut view = open(&path);
        type_indented(&mut view);
        for other in others {
            let mut ask = Script::default();
            assert!(
                save_to(&mut view, &other, Consent::Given, &mut ask).is_err(),
                "{other:?}"
            );
            assert_eq!(ask.protected, 1);
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }
    }

    #[test]
    fn a_name_for_another_format_does_not_open_the_way_to_the_original() {
        let dir = Folder::new("renamed");
        let bytes = foreign();
        for name in ["Word.rtf", "Word.qwp", "Word.odt", "Word.docx-backup"] {
            let path = dir.file(name, &bytes);
            let mut view = open(&path);
            type_mark(&mut view);
            let format = Format::from_path(&path).unwrap();
            assert_eq!(plan(&view, &path, format, false), Plan::Refuse, "{name}");
        }
    }

    #[test]
    fn an_unchanged_document_saves_as_the_file_it_came_from() {
        let dir = Folder::new("unchanged");
        let bytes = foreign();
        let path = dir.file("Word.docx", &bytes);
        let copy = dir.0.join("Copy.docx");
        let mut view = open(&path);
        // Typing and taking it back is no change.
        type_mark(&mut view);
        view.doc.undo();
        assert!(!view.doc.is_modified());
        let kept = plan(&view, &copy, Format::Docx, false);
        assert!(matches!(kept, Plan::CopySource(_)));
        let mut ask = Script::default();
        save_to(&mut view, &copy, Consent::NotAsked, &mut ask).unwrap();
        assert_eq!(std::fs::read(&copy).unwrap(), bytes);
        // The copy holds as much as the original, and is kept as safe.
        type_indented(&mut view);
        for file in [&copy, &path] {
            assert_eq!(plan(&view, file, Format::Docx, false), Plan::Refuse);
        }
        // Once changes are saved, an unmodified window is not the source.
        let converted = dir.0.join("Converted.docx");
        save_to(&mut view, &converted, Consent::Given, &mut ask).unwrap();
        assert!(!view.doc.is_modified());
        let again = dir.0.join("Again.docx");
        save_to(&mut view, &again, Consent::NotAsked, &mut ask).unwrap();
        assert_eq!(text(&again), "First!");
    }

    /// Each look a document had is one the file can go back to.
    #[test]
    fn undo_past_saves_of_formatting_gives_back_each_file() {
        let dir = Folder::new("undo-looks");
        let path = dir.file("Word.docx", &foreign());
        let main = |path: &Path| {
            let bytes = std::fs::read(path).unwrap();
            let zip = zip::Archive::open(&bytes).unwrap();
            zip.read("word/document.xml").unwrap().unwrap()
        };
        let mut view = open(&path);
        let mut ask = Script::default();
        let mut files = vec![main(&path)];
        for end in 1..=5 {
            let (start, end) = (Position::new(0, end - 1), Position::new(0, end));
            view.doc.begin("Bold", Selection::caret(start));
            view.doc
                .format_chars(StoryId::Main, start, end, |c| c.bold = true);
            view.doc.commit(Selection::caret(end));
            save_to(&mut view, &path, Consent::NotAsked, &mut ask).unwrap();
            files.push(main(&path));
        }
        for file in files.iter().rev().skip(1) {
            view.doc.undo();
            save_to(&mut view, &path, Consent::NotAsked, &mut ask).unwrap();
            assert!(main(&path) == *file);
        }
    }

    /// A template's bytes under a .docx name would not open in Word.
    #[test]
    fn an_unchanged_template_is_converted_instead_of_copied() {
        let own = foreign();
        let from = zip::Archive::open(&own).unwrap();
        let mut to = zip::Writer::new(0);
        for name in from.names() {
            let mut data = from.read(name).unwrap().unwrap();
            if name == "[Content_Types].xml" {
                data = String::from_utf8(data)
                    .unwrap()
                    .replace("document.main+xml", "template.main+xml")
                    .into_bytes();
            }
            to.add(name, &data);
        }
        let dir = Folder::new("template");
        let path = dir.file("Letter.dotx", &to.finish());
        let view = open(&path);
        let target = dir.0.join("Letter.docx");
        assert_eq!(plan(&view, &target, Format::Docx, false), Plan::Convert);
    }

    /// The backup is written first, and a save that then stopped would leave
    /// the opened file nowhere.
    #[test]
    fn an_unchanged_backup_is_not_replaced_by_a_new_one() {
        let dir = Folder::new("unchanged-backup");
        let (bytes, other) = (foreign(), own());
        let backup = dir.file("Word.docx-backup", &bytes);
        let target = dir.file("Word.docx", &other);
        let mut view = open(&backup);
        let saves = |view: &DocView, path: &Path, backs_up| {
            matches!(
                plan(view, path, Format::Docx, backs_up),
                Plan::CopySource(_)
            )
        };
        assert_eq!(plan(&view, &target, Format::Docx, true), Plan::Refuse);
        assert_eq!(std::fs::read(&backup).unwrap(), bytes);
        assert_eq!(std::fs::read(&target).unwrap(), other);
        // With no backup to write, or another one, nothing is in the way.
        assert!(saves(&view, &target, false));
        assert!(saves(&view, &dir.0.join("New.docx"), true));
        assert!(saves(&view, &dir.file("Other.docx", &other), true));
        // The original stays safe once the document is saved as a converted copy.
        type_indented(&mut view);
        let mut ask = Script {
            convert: Some(true),
            ..Script::default()
        };
        let copy = dir.0.join("Copy.docx");
        save_to(&mut view, &copy, Consent::NotAsked, &mut ask).unwrap();
        assert!(!view.doc.is_modified());
        assert_eq!(plan(&view, &target, Format::Docx, true), Plan::Refuse);
    }

    /// Quill can write its own files again, but not once they are gone.
    #[test]
    fn a_backup_quill_wrote_is_not_replaced_while_it_is_open() {
        let dir = Folder::new("own-backup");
        let (bytes, other) = (own(), foreign());
        let backup = dir.file("Word.docx-backup", &bytes);
        let target = dir.file("Word.docx", &other);
        let mut view = open(&backup);
        assert!(view.docx_origin.as_ref().unwrap().source.survives_rewrite());
        // Edited or not, the save stops before it writes anything.
        for _ in 0..2 {
            assert_eq!(plan(&view, &target, Format::Docx, true), Plan::Refuse);
            let mut ask = Script::default();
            assert!(leave_backup(&view, &target, true, &mut ask).is_err());
            assert_eq!(ask.backups, 1);
            assert_eq!(std::fs::read(&backup).unwrap(), bytes);
            assert_eq!(std::fs::read(&target).unwrap(), other);
            assert_ne!(plan(&view, &target, Format::Docx, false), Plan::Refuse);
            let new = dir.0.join("New.docx");
            assert_ne!(plan(&view, &new, Format::Docx, true), Plan::Refuse);
            type_mark(&mut view);
        }
        // It is the same for any format that a file is replaced with.
        let text = dir.file("Word.docx", b"other");
        assert_eq!(plan(&view, &text, Format::Text, true), Plan::Refuse);
        // The backup itself has none, so Save writes there.
        assert_eq!(plan(&view, &backup, Format::Docx, true), Plan::Write);
    }

    /// A backup that was brought back under the document's name holds the
    /// same, so going on with the document may replace it.
    #[test]
    fn a_backup_brought_back_can_be_replaced_later() {
        let dir = Folder::new("restored");
        let bytes = own();
        let backup = dir.file("Word.docx-backup", &bytes);
        let target = dir.0.join("Word.docx");
        let mut view = open(&backup);
        let mut ask = Script::default();
        save_to(&mut view, &target, Consent::NotAsked, &mut ask).unwrap();
        for _ in 0..2 {
            type_mark(&mut view);
            assert_eq!(plan(&view, &target, Format::Docx, true), Plan::Write);
            crate::app::files::make_backup(&target).unwrap();
            save_to(&mut view, &target, Consent::NotAsked, &mut ask).unwrap();
        }
        assert_eq!(text(&backup), "First!");
        assert_eq!(text(&target), "First!!");

        // Not once something else has written there.
        let mut view = open(&backup);
        save_to(
            &mut view,
            &dir.0.join("Other.docx"),
            Consent::NotAsked,
            &mut ask,
        )
        .unwrap();
        std::fs::copy(&backup, dir.0.join("Other.docx-backup")).unwrap();
        view.docx_origin
            .as_mut()
            .unwrap()
            .paths
            .push(dir.0.join("Other.docx-backup"));
        std::fs::write(dir.0.join("Other.docx"), foreign()).unwrap();
        let other = dir.0.join("Other.docx");
        assert_eq!(plan(&view, &other, Format::Docx, true), Plan::Refuse);
    }

    /// A save that stops between the backup and the file loses nothing, and
    /// can be made again.
    #[test]
    fn a_save_that_stops_after_its_backup_can_be_made_again() {
        let dir = Folder::new("stopped");
        let (bytes, other) = (own(), foreign());
        let source = dir.file("Word.docx-backup", &bytes);
        let target = dir.file("Letter.docx", &other);
        let mut view = open(&source);
        type_mark(&mut view);
        let first = plan(&view, &target, Format::Docx, true);
        assert_eq!(first, Plan::Write);
        crate::app::files::make_backup(&target).unwrap();
        // Nothing can be written where a folder has to be.
        let blocked = target.join("Letter.docx");
        assert!(write(&view, &blocked, Format::Docx, &first, false).is_err());
        assert_eq!(std::fs::read(&source).unwrap(), bytes);
        assert_eq!(std::fs::read(&target).unwrap(), other);
        assert_eq!(
            std::fs::read(dir.0.join("Letter.docx-backup")).unwrap(),
            other
        );
        assert!(view.doc.is_modified());
        assert_eq!(view.path.as_deref(), Some(&*source));
        let mut ask = Script::default();
        assert_eq!(plan(&view, &target, Format::Docx, true), Plan::Write);
        save_to(&mut view, &target, Consent::NotAsked, &mut ask).unwrap();
        assert_eq!(
            (text(&target), text(&source)),
            ("First!".into(), "First".into())
        );
        assert!(!view.doc.is_modified());
    }

    /// Another name for the backup is the backup.
    #[cfg(unix)]
    #[test]
    fn a_backup_opened_by_another_name_is_not_replaced() {
        let dir = Folder::new("linked-backup");
        let backup = dir.file("Word.docx-backup", &foreign());
        let target = dir.file("Word.docx", &own());
        let link = dir.0.join("Link.docx");
        std::os::unix::fs::symlink(&backup, &link).unwrap();
        let view = open(&link);
        assert_eq!(plan(&view, &target, Format::Docx, true), Plan::Refuse);
    }

    #[test]
    fn a_new_backup_does_not_replace_the_opened_one() {
        let dir = Folder::new("backup");
        let backup = dir.file("Word.docx-backup", &foreign());
        let target = dir.file("Word.docx", &own());
        let mut view = open(&backup);
        type_indented(&mut view);
        assert_eq!(plan(&view, &target, Format::Docx, true), Plan::Refuse);
        assert_eq!(plan(&view, &target, Format::Docx, false), Plan::Convert);
    }

    #[test]
    fn a_recovered_document_cannot_replace_the_file_it_may_have_come_from() {
        let dir = Folder::new("recovered");
        let bytes = foreign();
        let path = dir.file("Word.docx", &bytes);
        let safe = dir.file("Own.docx", &own());
        let mut view = DocView::new(
            quill_core::text::from_plain_text("Recovered"),
            "Word - Recovered".into(),
        );
        view.recovered = true;
        view.doc.touch();
        let mut ask = Script::default();
        assert!(save_to(&mut view, &path, Consent::NotAsked, &mut ask).is_err());
        assert_eq!(ask.protected, 1);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert!(view.doc.is_modified());
        // A new name works, then Save writes there again, and a file that
        // loses nothing can be replaced.
        let copy = dir.0.join("New.docx");
        for target in [&copy, &copy, &safe] {
            save_to(&mut view, target, Consent::NotAsked, &mut ask).unwrap();
            assert_eq!(text(target), "Recovered");
        }
    }

    #[test]
    fn a_new_document_is_not_held_back() {
        let dir = Folder::new("new");
        let target = dir.0.join("New.docx");
        let mut view = DocView::new(Document::new(), "Untitled".into());
        type_mark(&mut view);
        let mut ask = Script::default();
        for _ in 0..2 {
            save_to(&mut view, &target, Consent::NotAsked, &mut ask).unwrap();
            type_mark(&mut view);
        }
        assert_eq!((ask.asked, ask.protected), (0, 0));
    }

    /// Every part of `bytes` but the main one, as they are.
    fn other_parts(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
        let zip = zip::Archive::open(bytes).unwrap();
        zip.names()
            .filter(|name| *name != "word/document.xml")
            .map(|name| (name.to_string(), zip.read(name).unwrap().unwrap()))
            .collect()
    }

    /// Save to the document's own file, as Save does.
    fn save_own(view: &mut DocView, ask: &mut Script) -> Result<bool, SaveStop> {
        let path = view.path.clone().unwrap();
        let Some(plan) = settle_own_file(view, &path, Format::Docx, ask)? else {
            return Ok(false);
        };
        let Ok(written) = write(view, &path, Format::Docx, &plan, false) else {
            return Ok(false);
        };
        record(view, &path, &plan, written);
        record_saved_file(view, &path, false);
        Ok(true)
    }

    #[test]
    fn typing_is_saved_in_place_again_and_again() {
        let dir = Folder::new("in-place");
        let bytes = foreign();
        let path = dir.file("Word.docx", &bytes);
        let mut view = open(&path);
        let mut ask = Script::default();
        for expected in ["First!", "First!!", "First!!!"] {
            type_mark(&mut view);
            assert_eq!(save_own(&mut view, &mut ask), Ok(true));
            assert!(!view.doc.is_modified());
            assert_eq!(text(&path), expected);
            assert_eq!(
                other_parts(&std::fs::read(&path).unwrap()),
                other_parts(&bytes)
            );
        }
        // Undo reaches back over the saves, and that saves too.
        view.doc.undo();
        view.doc.undo();
        assert!(view.doc.is_modified());
        assert_eq!(save_own(&mut view, &mut ask), Ok(true));
        assert_eq!(text(&path), "First!");
        view.doc.redo();
        assert_eq!(save_own(&mut view, &mut ask), Ok(true));
        assert_eq!(text(&path), "First!!");
        // Saving with nothing changed writes the same file again.
        let saved = std::fs::read(&path).unwrap();
        assert_eq!(save_own(&mut view, &mut ask), Ok(true));
        assert_eq!(std::fs::read(&path).unwrap(), saved);
        // An edit that is more than text is still held back.
        type_indented(&mut view);
        ask.convert = Some(false);
        assert_eq!(save_own(&mut view, &mut ask), Err(SaveStop::Cancelled));
        assert_eq!(std::fs::read(&path).unwrap(), saved);
        assert_eq!((ask.asked, ask.protected, ask.changed), (1, 0, 0));
    }

    #[test]
    fn save_as_moves_on_and_leaves_the_original_as_it_was() {
        let dir = Folder::new("save-as");
        let bytes = foreign();
        let path = dir.file("Word.docx", &bytes);
        let copy = dir.0.join("Copy.docx");
        let mut view = open(&path);
        type_mark(&mut view);
        let mut ask = Script::default();
        save_to(&mut view, &copy, Consent::NotAsked, &mut ask).unwrap();
        type_mark(&mut view);
        assert_eq!(save_own(&mut view, &mut ask), Ok(true));
        assert_eq!(text(&copy), "First!!");
        assert_eq!(
            other_parts(&std::fs::read(&copy).unwrap()),
            other_parts(&bytes)
        );
        // Changed or not, the window does not write over the original.
        assert!(save_to(&mut view, &path, Consent::NotAsked, &mut ask).is_err());
        type_mark(&mut view);
        assert!(save_to(&mut view, &path, Consent::NotAsked, &mut ask).is_err());
        assert_eq!((ask.asked, ask.protected, ask.changed), (0, 2, 0));
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }

    #[test]
    fn a_file_something_else_changed_is_left_alone() {
        let dir = Folder::new("conflict");
        let bytes = foreign();
        let path = dir.file("Word.docx", &bytes);
        let mut view = open(&path);
        type_mark(&mut view);
        // Of the same size, so only the contents tell them apart.
        let mut theirs = bytes.clone();
        *theirs.last_mut().unwrap() ^= 1;
        std::fs::write(&path, &theirs).unwrap();
        let mut ask = Script::default();
        assert_eq!(save_own(&mut view, &mut ask), Err(SaveStop::Cancelled));
        assert_eq!(ask.changed, 1);
        assert!(view.doc.is_modified());
        assert_eq!(std::fs::read(&path).unwrap(), theirs);

        // Changed only after the question was settled: the writer sees it.
        std::fs::write(&path, &bytes).unwrap();
        let plan = settle_own_file(&view, &path, Format::Docx, &mut ask)
            .unwrap()
            .unwrap();
        std::fs::write(&path, &theirs).unwrap();
        assert!(write(&view, &path, Format::Docx, &plan, false).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), theirs);
        let left = std::fs::read_dir(&dir.0).unwrap().count();
        assert_eq!(left, 1, "no temporary file stays behind");

        // Nothing was lost: another name takes the edit, and so does the
        // file itself once it is as it was, or gone.
        let copy = dir.0.join("Copy.docx");
        let mut other = open(&dir.file("Again.docx", &bytes));
        type_mark(&mut other);
        std::fs::write(dir.0.join("Again.docx"), &theirs).unwrap();
        save_to(&mut other, &copy, Consent::NotAsked, &mut ask).unwrap();
        assert_eq!(text(&copy), "First!");
        std::fs::remove_file(&path).unwrap();
        assert_eq!(save_own(&mut view, &mut ask), Ok(true));
        assert_eq!(text(&path), "First!");
        assert_eq!((ask.asked, ask.protected, ask.changed), (0, 0, 1));
    }

    /// The bytes of a file with others in it of the same size, and its time
    /// put back, as some sync programs leave it.
    fn change_unseen(path: &Path) -> Vec<u8> {
        let time = std::fs::metadata(path).unwrap().modified().unwrap();
        let mut theirs = std::fs::read(path).unwrap();
        *theirs.last_mut().unwrap() ^= 1;
        std::fs::write(path, &theirs).unwrap();
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(time).unwrap();
        assert_eq!(std::fs::metadata(path).unwrap().modified().unwrap(), time);
        theirs
    }

    #[test]
    fn quills_own_file_is_copied_unchanged_and_not_written_over_unseen() {
        let dir = Folder::new("own-changed");
        let bytes = own();
        let path = dir.file("Own.docx", &bytes);
        let mut view = open(&path);
        assert!(view.docx_origin.as_ref().unwrap().source.survives_rewrite());
        let mut ask = Script::default();
        let copy = dir.0.join("Copy.docx");
        save_to(&mut view, &copy, Consent::NotAsked, &mut ask).unwrap();
        assert_eq!(std::fs::read(&copy).unwrap(), bytes);

        // Both after it was opened and after Quill wrote it.
        for _ in 0..2 {
            type_mark(&mut view);
            assert!(!was_changed(&view, &copy));
            let before = std::fs::read(&copy).unwrap();
            let theirs = change_unseen(&copy);
            assert!(was_changed(&view, &copy), "so the app asks first");
            let plan = settle_own_file(&view, &copy, Format::Docx, &mut ask);
            let plan = plan.unwrap().unwrap();
            assert_eq!(plan, Plan::Write);
            // Not asked, as when it happens after the question.
            assert!(write(&view, &copy, Format::Docx, &plan, false).is_err());
            assert_eq!(std::fs::read(&copy).unwrap(), theirs);
            assert!(view.doc.is_modified());
            std::fs::write(&copy, before).unwrap();
            save_to(&mut view, &copy, Consent::NotAsked, &mut ask).unwrap();
        }
        assert_eq!(text(&copy), "First!!");
        // With leave it is replaced.
        type_mark(&mut view);
        change_unseen(&copy);
        assert!(write(&view, &copy, Format::Docx, &Plan::Write, true).is_ok());
        assert_eq!(text(&copy), "First!!!");
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!((ask.asked, ask.protected, ask.changed), (0, 0, 0));
    }

    /// Two equal paragraphs, the first in a bookmark, in a file with a part
    /// Quill does not know.
    fn with_bookmark() -> Vec<u8> {
        let bytes = foreign();
        let zip = zip::Archive::open(&bytes).unwrap();
        let mut out = zip::Writer::new(0);
        for name in zip.names() {
            let mut data = zip.read(name).unwrap().unwrap();
            if name == "word/document.xml" {
                let xml = String::from_utf8(data).unwrap();
                let start = xml.find("<w:p>").or(xml.find("<w:p ")).unwrap();
                let body = concat!(
                    r#"<w:p><w:bookmarkStart w:id="1" w:name="first"/><w:r><w:t>Same</w:t></w:r>"#,
                    r#"<w:bookmarkEnd w:id="1"/></w:p><w:p><w:r><w:t>Same</w:t></w:r></w:p>"#
                );
                data = format!("{}{body}{}", &xml[..start], &xml[start..]).into_bytes();
            }
            out.add(name, &data);
        }
        out.finish()
    }

    #[test]
    fn an_edit_that_could_be_another_goes_into_a_copy() {
        let dir = Folder::new("unclear");
        let bytes = with_bookmark();
        let path = dir.file("Word.docx", &bytes);
        let main = |path: &Path| {
            let bytes = std::fs::read(path).unwrap();
            let zip = zip::Archive::open(&bytes).unwrap();
            String::from_utf8(zip.read("word/document.xml").unwrap().unwrap()).unwrap()
        };
        let delete_first = |view: &mut DocView| {
            let at = Selection::caret(Position::new(0, 0));
            view.doc.begin("Clear", at);
            let (from, to) = (Position::new(0, 0), Position::new(1, 0));
            view.doc.delete(StoryId::Main, from, to);
            view.doc.commit(at);
        };
        // As the app knows the letters, the edit is saved: no text is left
        // in the bookmark.
        let known = dir.file("Known.docx", &bytes);
        let mut view = open(&known);
        delete_first(&mut view);
        let mut ask = Script::default();
        assert_eq!(save_own(&mut view, &mut ask), Ok(true));
        let empty = r#"w:name="first"/><w:bookmarkEnd w:id="1"/>"#;
        assert!(main(&known).contains(empty), "{}", main(&known));

        // Once they are lost, it is not.
        let mut view = open(&path);
        delete_first(&mut view);
        view.doc.main.paras[0].identity = Default::default();
        ask.convert = Some(false);
        assert_eq!(save_own(&mut view, &mut ask), Err(SaveStop::Cancelled));
        assert_eq!(ask.asked, 1);
        assert!(view.doc.is_modified());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        ask.convert = Some(true);
        let copy = dir.0.join("Copy.docx");
        save_to(&mut view, &copy, Consent::NotAsked, &mut ask).unwrap();
        assert_eq!(ask.asked, 2);
        assert_eq!(text(&copy), "Same");
        assert!(!view.doc.is_modified());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_write_changes_nothing_and_can_be_tried_again() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Folder::new("failed");
        let bytes = foreign();
        let path = dir.file("Word.docx", &bytes);
        let mut view = open(&path);
        type_mark(&mut view);
        let allow = |mode| {
            std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        allow(0o500);
        let mut ask = Script::default();
        let failed = save_own(&mut view, &mut ask);
        allow(0o700);
        assert_eq!(failed, Ok(false));
        assert!(view.doc.is_modified());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(save_own(&mut view, &mut ask), Ok(true));
        assert_eq!(text(&path), "First!");
    }

    /// A header is typed in a pane, which has a copy of it.
    #[test]
    fn a_header_typed_in_its_pane_is_saved_in_place() {
        let dir = Folder::new("header");
        let bytes = foreign();
        let path = dir.file("Word.docx", &bytes);
        let parts = |path: &Path| {
            let bytes = std::fs::read(path).unwrap();
            let zip = zip::Archive::open(&bytes).unwrap();
            let read = |name: &str| zip.read(name).unwrap().unwrap();
            let names = zip.names().filter(|name| *name != "docProps/core.xml");
            names.map(|name| (name.to_string(), read(name))).collect()
        };
        let before: std::collections::BTreeMap<String, Vec<u8>> = parts(&path);
        let mut state = crate::app::WinState::new(open(&path));
        let mut ask = Script::default();
        let mut save = |state: &mut crate::app::WinState| {
            state.close_pane();
            assert_eq!(save_own(&mut state.view, &mut ask), Ok(true));
        };
        state.open_pane(StoryId::Header);
        for letter in ["H", "e", "a", "d"] {
            state.view.type_text(letter);
        }
        save(&mut state);
        let first = parts(&path);
        assert_eq!(first.len(), before.len() + 1);
        let main = |parts: &std::collections::BTreeMap<String, Vec<u8>>| {
            String::from_utf8(parts["word/document.xml"].clone()).unwrap()
        };
        let named = r#"<w:headerReference w:type="default" r:id="rIdHeader"/>"#;
        assert_eq!(main(&first).replace(named, ""), main(&before));
        // Typed in again, with one word in bold, only its own part changes.
        state.open_pane(StoryId::Header);
        state
            .view
            .set_selection(Selection::caret(Position::new(0, 4)));
        state.view.type_text("er");
        let word = Selection::new(Position::new(0, 0), Position::new(0, 6));
        state.view.set_selection(word);
        let mut clip = quill_view::docview::Clipboard::without_system();
        state
            .view
            .exec(quill_base::commands::Cmd::Bold, false, &mut clip);
        save(&mut state);
        let second = parts(&path);
        let changed = |name: &&String| first[*name] != second[*name];
        let changed: Vec<&String> = second.keys().filter(changed).collect();
        assert_eq!(changed, ["word/header1.xml"]);
        let back = quill_formats::load(&path).unwrap();
        assert_eq!(back.headers[0].paras[0].text, "Header");
        assert!(back.headers[0].paras[0].chp_at(3).bold);
        assert_eq!(ask.asked, 0);
    }

    /// The parts of the file at `path` but the one with its times.
    fn parts(path: &Path) -> std::collections::BTreeMap<String, String> {
        let bytes = std::fs::read(path).unwrap();
        let zip = zip::Archive::open(&bytes).unwrap();
        let names = zip.names().filter(|name| *name != "docProps/core.xml");
        let read = |name: &str| String::from_utf8(zip.read(name).unwrap().unwrap()).unwrap();
        names.map(|name| (name.to_string(), read(name))).collect()
    }

    /// `foreign` with a footnote and an endnote that have the same number and
    /// the same text, and a reference to each after its own.
    fn with_notes() -> Vec<u8> {
        const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
        const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let kinds = ["footnote", "endnote"];
        let each = |of: &dyn Fn(&str) -> String| kinds.map(of).concat();
        let types = each(&|kind| {
            format!(
                r#"<Override PartName="/word/{kind}s.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}s+xml"/>"#
            )
        });
        let links = each(&|kind| {
            format!(r#"<Relationship Id="r{kind}" Type="{R}/{kind}s" Target="{kind}s.xml"/>"#)
        });
        let body = each(&|kind| {
            format!(r#"<w:p><w:r><w:t>See</w:t><w:{kind}Reference w:id="1"/></w:r></w:p>"#)
        });
        let bytes = foreign();
        let zip = zip::Archive::open(&bytes).unwrap();
        let mut out = zip::Writer::new(0);
        for name in zip.names() {
            let mut data = zip.read(name).unwrap().unwrap();
            for (part, end, more) in [
                ("[Content_Types].xml", "</Types>", &types),
                ("word/_rels/document.xml.rels", "</Relationships>", &links),
                ("word/document.xml", "<w:sectPr", &body),
            ] {
                if name == part {
                    let xml = String::from_utf8(data).unwrap();
                    data = xml.replacen(end, &format!("{more}{end}"), 1).into_bytes();
                }
            }
            out.add(name, &data);
        }
        for kind in kinds {
            let xml = format!(
                r#"<w:{kind}s xmlns:w="{W}"><w:{kind} w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:{kind}><w:{kind} w:id="1"><w:p><w:r><w:{kind}Ref/></w:r><w:r><w:t xml:space="preserve"> Same</w:t></w:r></w:p></w:{kind}></w:{kind}s>"#
            );
            out.add(&format!("word/{kind}s.xml"), xml.as_bytes());
        }
        out.finish()
    }

    /// Notes are typed in a pane too, all of them in one text, and the pane
    /// has an Undo of its own that reaches back over saves while it is open.
    /// Every save is read from the disk.
    #[test]
    fn notes_typed_in_their_pane_are_saved_in_place() {
        use quill_base::commands::Cmd::{Redo, Undo};
        const FOOT: &str = "word/footnotes.xml";
        const END: &str = "word/endnotes.xml";
        let dir = Folder::new("notes");
        let path = dir.file("Word.docx", &with_notes());
        let original = parts(&path);
        let mut state = crate::app::WinState::new(open(&path));
        let mut ask = Script::default();
        let mut clip = quill_view::docview::Clipboard::without_system();
        // Type at the end of the footnote (0) or the endnote (1).
        let type_in = |state: &mut crate::app::WinState, note: usize, text: &str| {
            state.open_pane(StoryId::Notes);
            let end = state.view.doc.main.paras[note].len();
            let end = Selection::caret(Position::new(note, end));
            state.view.set_selection(end);
            for letter in text.chars() {
                state.view.type_text(&letter.to_string());
            }
        };
        // As `App::save` does, with the pane open and the keyboard in it.
        let mut save = |state: &mut crate::app::WinState| {
            state.sync_pane();
            assert_eq!(save_own(state.main_view_mut(), &mut ask), Ok(true));
            assert!(!state.main_view().doc.is_modified());
            let back = quill_formats::load(&path).unwrap();
            assert_eq!(back.notes, state.main_view().doc.notes);
            parts(&path)
        };
        let with = |parts: &std::collections::BTreeMap<String, String>, name: &str, text: &str| {
            let mut parts = parts.clone();
            let part = parts.get_mut(name).unwrap();
            *part = part.replacen(" Same", &format!(" Same{text}"), 1);
            parts
        };

        type_in(&mut state, 0, "foot");
        let first = with(&original, FOOT, "foot");
        assert_eq!(save(&mut state), first);
        type_in(&mut state, 1, "end");
        let second = with(&first, END, "end");
        assert_eq!(save(&mut state), second);
        for (cmd, expected) in [
            (Undo, &first),
            (Undo, &original),
            (Redo, &first),
            (Redo, &second),
        ] {
            state.view.exec(cmd, false, &mut clip);
            assert_eq!(save(&mut state), *expected, "{cmd:?}");
        }

        // Save As goes on in the new file and leaves this one.
        let copy = dir.0.join("Copy.docx");
        type_in(&mut state, 0, "note");
        state.close_pane();
        save_to(&mut state.view, &copy, Consent::NotAsked, &mut ask).unwrap();
        type_in(&mut state, 1, "note");
        state.close_pane();
        assert_eq!(save_own(&mut state.view, &mut ask), Ok(true));
        let both = with(&with(&original, FOOT, "footnote"), END, "endnote");
        assert_eq!(parts(&copy), both);
        assert_eq!(parts(&path), second);
        assert_eq!((ask.asked, ask.protected, ask.changed), (0, 0, 0));
    }

    /// A letter deleted in the pane and typed again beside another that is the
    /// same: the text reads as before, but the bookmark is empty now. It is so
    /// whether the window was drawn, or the file saved, between the two.
    #[test]
    fn a_note_that_reads_the_same_is_still_saved() {
        use quill_base::commands::Cmd::Undo;
        const FOOT: &str = "word/footnotes.xml";
        let two = r#"<w:bookmarkStart w:id="9" w:name="b"/><w:r><w:t>A</w:t></w:r><w:bookmarkEnd w:id="9"/><w:r><w:t>A.</w:t></w:r>"#;
        let bytes = {
            let bytes = with_notes();
            let zip = zip::Archive::open(&bytes).unwrap();
            let mut out = zip::Writer::new(0);
            for name in zip.names() {
                let mut data = zip.read(name).unwrap().unwrap();
                if name == FOOT {
                    let xml = String::from_utf8(data).unwrap();
                    let text = r#" Same</w:t></w:r>"#;
                    assert!(xml.contains(text));
                    data = xml
                        .replace(text, &format!(" </w:t></w:r>{two}"))
                        .into_bytes();
                }
                out.add(name, &data);
            }
            out.finish()
        };
        for (drawn, saved) in [(false, false), (true, false), (false, true)] {
            let dir = Folder::new("reads-the-same");
            let path = dir.file("Word.docx", &bytes);
            let original = parts(&path);
            let mut state = crate::app::WinState::new(open(&path));
            let mut ask = Script::default();
            let mut clip = quill_view::docview::Clipboard::without_system();
            state.open_pane(StoryId::Notes);
            let at = state.view.doc.main.paras[0].text.find("AA.").unwrap();
            let place = |offset| Position::new(0, offset);
            let letter = Selection::new(place(at), place(at + 1));
            state.view.set_selection(letter);
            state
                .view
                .exec(quill_base::commands::Cmd::Backspace, false, &mut clip);
            if drawn || saved {
                state.sync_pane();
            }
            if saved {
                assert_eq!(save_own(state.main_view_mut(), &mut ask), Ok(true));
            }
            state.view.set_selection(Selection::caret(place(at + 1)));
            state.view.type_text("A");
            assert!(state.view.doc.main.paras[0].text.ends_with("AA."));
            state.sync_pane();
            assert!(state.main_view().doc.is_modified(), "{drawn} {saved}");
            assert_eq!(save_own(state.main_view_mut(), &mut ask), Ok(true));
            let once = parts(&path);
            let within = once[FOOT].split_once(r#"w:name="b"/>"#).unwrap().1;
            let (within, after) = within.split_once("<w:bookmarkEnd").unwrap();
            assert!(!within.contains("<w:t>A"), "{drawn} {saved}: {within}");
            assert_eq!(after.matches('A').count(), 2, "{after}");

            // Undo in the pane, and the letter is in the bookmark again.
            while state.view.can_undo() {
                state.view.exec(Undo, false, &mut clip);
            }
            state.close_pane();
            assert_eq!(save_own(&mut state.view, &mut ask), Ok(true));
            assert_eq!(parts(&path), original, "{drawn} {saved}");

            // The same with the pane closed and opened between the two.
            state.open_pane(StoryId::Notes);
            state.view.set_selection(letter);
            state
                .view
                .exec(quill_base::commands::Cmd::Backspace, false, &mut clip);
            state.close_pane();
            state.open_pane(StoryId::Notes);
            state.view.set_selection(Selection::caret(place(at + 1)));
            state.view.type_text("A");
            state.close_pane();
            assert_eq!(save_own(&mut state.view, &mut ask), Ok(true));
            assert_eq!(parts(&path)[FOOT], once[FOOT], "{drawn} {saved}");
            assert_eq!((ask.asked, ask.changed), (0, 0));
        }
    }

    /// A save numbers the letters of what had none, and the open pane has a
    /// copy from before. It is not taken for a change, and its letters are
    /// known from then on.
    #[test]
    fn a_save_with_a_pane_open_leaves_nothing_to_save() {
        let dir = Folder::new("numbered-by-a-save");
        let path = dir.file("Word.docx", &with_notes());
        let mut state = crate::app::WinState::new(open(&path));
        let mut ask = Script::default();
        let mut clip = quill_view::docview::Clipboard::without_system();
        state.open_pane(StoryId::Notes);
        state.view.doc.main.paras[0].identity = Default::default();
        let end = state.view.doc.main.paras[0].len();
        let place = |by: usize| Position::new(0, end + by);
        state.view.set_selection(Selection::caret(place(0)));
        state.view.type_text("AA");
        state.sync_pane();
        assert_eq!(save_own(state.main_view_mut(), &mut ask), Ok(true));
        state.sync_pane();
        assert!(!state.main_view().doc.is_modified());
        assert!(state.view.can_undo());

        // The first A goes, and one like it comes after the other.
        let first = Selection::new(place(0), place(1));
        state.view.set_selection(first);
        let delete = quill_base::commands::Cmd::Backspace;
        state.view.exec(delete, false, &mut clip);
        state.view.set_selection(Selection::caret(place(1)));
        state.view.type_text("A");
        state.sync_pane();
        assert!(state.main_view().doc.is_modified());
    }

    /// `foreign` with "AA" in a bookmark and "A." after it in a header, which
    /// is that of `sections` sections.
    fn with_marked_header(sections: usize) -> Vec<u8> {
        const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
        const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let types = r#"<Override PartName="/word/header1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/>"#;
        let link = format!(r#"<Relationship Id="rOwn" Type="{R}/header" Target="header1.xml"/>"#);
        let named = format!(r#"<w:headerReference xmlns:r="{R}" w:type="default" r:id="rOwn"/>"#);
        let bytes = foreign();
        let zip = zip::Archive::open(&bytes).unwrap();
        let mut out = zip::Writer::new(0);
        for name in zip.names() {
            let mut data = zip.read(name).unwrap().unwrap();
            let mut put = |part: &str, end: &str, more: &str| {
                if name == part {
                    let xml = String::from_utf8(std::mem::take(&mut data)).unwrap();
                    let at = xml.rfind(end).unwrap();
                    data = format!("{}{more}{}", &xml[..at], &xml[at..]).into_bytes();
                }
            };
            put("[Content_Types].xml", "</Types>", types);
            put("word/_rels/document.xml.rels", "</Relationships>", &link);
            if name == "word/document.xml" {
                let xml = String::from_utf8(data).unwrap();
                let at = xml.rfind("<w:sectPr").unwrap();
                let open = at + xml[at..].find('>').unwrap() + 1;
                assert!(!xml[at..open].ends_with("/>"));
                // The first section names it, and the next ones do not.
                let first = "<w:p><w:pPr><w:sectPr>".to_string()
                    + &named
                    + "</w:sectPr></w:pPr></w:p><w:p><w:r><w:t>Second</w:t></w:r></w:p>";
                data = match sections {
                    1 => format!("{}{named}{}", &xml[..open], &xml[open..]),
                    _ => format!("{}{first}{}", &xml[..at], &xml[at..]),
                }
                .into_bytes();
            }
            out.add(name, &data);
        }
        let xml = format!(
            r#"<w:hdr xmlns:w="{W}"><w:p><w:bookmarkStart w:id="9" w:name="b"/><w:r><w:t>AA</w:t></w:r><w:bookmarkEnd w:id="9"/><w:r><w:t>A.</w:t></w:r></w:p></w:hdr>"#
        );
        out.add("word/header1.xml", xml.as_bytes());
        out.finish()
    }

    /// `open` with the bookmark followed, which no window does.
    fn open_followed(path: &Path) -> crate::app::WinState {
        let mut view = open(path);
        let source = DocxSource::new(std::fs::read(path).unwrap());
        assert_eq!(source.identify_with_bookmarks(&mut view.doc), 1);
        view.docx_origin.as_mut().unwrap().source = Arc::new(source);
        crate::app::WinState::new(view)
    }

    /// The text in the bookmark of the header, and after it.
    fn marked_header(path: &Path) -> (String, String) {
        let xml = parts(path)["word/header1.xml"].clone();
        let text = |xml: &str| -> String {
            let tags = xml.split("<w:t").skip(1);
            let text = tags.map(|tag| tag.split_once('>').unwrap().1);
            text.map(|text| text.split('<').next().unwrap()).collect()
        };
        let (_, rest) = xml
            .split_once(r#"<w:bookmarkStart w:id="9" w:name="b"/>"#)
            .unwrap();
        let (inside, after) = rest.split_once(r#"<w:bookmarkEnd w:id="9"/>"#).unwrap();
        (text(inside), text(after))
    }

    /// Backspace over the letter at `at` of the text in the pane.
    fn delete_letter(state: &mut crate::app::WinState, at: usize) {
        let mut clip = quill_view::docview::Clipboard::without_system();
        let place = |at| Position::new(0, at);
        let letter = Selection::new(place(at), place(at + 1));
        state.view.set_selection(letter);
        let delete = quill_base::commands::Cmd::Backspace;
        state.view.exec(delete, false, &mut clip);
    }

    /// Letters go from a bookmark in a header and come back in its open pane, over
    /// saves: the file has the right ones in it, though it looks no different.
    #[test]
    fn a_bookmark_in_a_header_keeps_its_letters_over_saves_in_a_pane() {
        use quill_base::commands::Cmd::Undo;
        for sections in [1, 2] {
            let dir = Folder::new("header-bookmark");
            let path = dir.file("Word.docx", &with_marked_header(sections));
            let before = parts(&path);
            let mut state = open_followed(&path);
            assert_eq!(state.view.doc.sections().len(), sections);
            let mut ask = Script::default();
            let mut clip = quill_view::docview::Clipboard::without_system();
            let mut save = |state: &mut crate::app::WinState| {
                state.sync_pane();
                assert_eq!(save_own(state.main_view_mut(), &mut ask), Ok(true));
                state.sync_pane();
                assert!(!state.main_view().doc.is_modified());
            };
            let is = |inside: &str, after: &str| (inside.to_string(), after.to_string());
            state.open_pane(StoryId::Header);
            delete_letter(&mut state, 1);
            save(&mut state);
            assert_eq!(marked_header(&path), is("A", "A."));
            state.view.exec(Undo, false, &mut clip);
            delete_letter(&mut state, 2);
            save(&mut state);
            assert_eq!(marked_header(&path), is("AA", "."));
            // The text did not change, and nothing else did.
            let mut now = parts(&path);
            now.insert(
                "word/header1.xml".into(),
                before["word/header1.xml"].clone(),
            );
            assert!(now == before, "{sections}");

            // A pane without the keyboard has nothing of its own to put back.
            state.focus_main();
            state
                .view
                .set_selection(Selection::caret(Position::new(0, 0)));
            state.view.type_text("Body ");
            save(&mut state);
            assert_eq!(marked_header(&path), is("AA", "."));
            state.close_pane();

            let mut state = open_followed(&path);
            state.open_pane(StoryId::Header);
            delete_letter(&mut state, 0);
            state
                .view
                .set_selection(Selection::caret(Position::new(0, 1)));
            state.view.type_text("A");
            save(&mut state);
            assert_eq!(marked_header(&path), is("A", "A."));
            assert_eq!((ask.asked, ask.changed), (0, 0));
        }
    }

    /// The same where the bookmark is not followed, as in every window for now:
    /// the save is refused, the file stays and so does the edit.
    #[test]
    fn a_header_bookmark_in_doubt_leaves_the_file_as_it_was() {
        use quill_base::commands::Cmd::Undo;
        let dir = Folder::new("header-in-doubt");
        let path = dir.file("Word.docx", &with_marked_header(1));
        let mut state = crate::app::WinState::new(open(&path));
        let mut ask = Script {
            convert: Some(false),
            ..Script::default()
        };
        let mut clip = quill_view::docview::Clipboard::without_system();
        state.open_pane(StoryId::Header);
        delete_letter(&mut state, 1);
        state.sync_pane();
        assert_eq!(save_own(state.main_view_mut(), &mut ask), Ok(true));
        state.sync_pane();
        let saved = std::fs::read(&path).unwrap();
        state.view.exec(Undo, false, &mut clip);
        delete_letter(&mut state, 2);
        state.sync_pane();
        assert_ne!(save_own(state.main_view_mut(), &mut ask), Ok(true));
        assert!(std::fs::read(&path).unwrap() == saved);
        assert!(state.main_view().doc.is_modified());
        assert_eq!(state.main_view().doc.headers[0].paras[0].text, "AA.");
    }

    /// Another program wrote the file meanwhile. What the document knows of the
    /// bookmark is not of that file, which stays.
    #[test]
    fn a_header_bookmark_is_not_put_in_a_file_that_changed() {
        let dir = Folder::new("header-stale");
        let path = dir.file("Word.docx", &with_marked_header(1));
        let mut state = open_followed(&path);
        let mut ask = Script::default();
        state.open_pane(StoryId::Header);
        delete_letter(&mut state, 1);
        state.sync_pane();
        let other = with_marked_header(2);
        std::fs::write(&path, &other).unwrap();
        assert_ne!(save_own(state.main_view_mut(), &mut ask), Ok(true));
        assert!(std::fs::read(&path).unwrap() == other);
        assert!(state.main_view().doc.is_modified());
    }

    /// The text of each note, by the order of the references, without the
    /// marks.
    fn note_texts(doc: &quill_core::Document) -> Vec<Vec<String>> {
        let ids = quill_core::notes::note_ids(&doc.main.paras);
        let ranges = doc.note_ranges();
        assert_eq!(ids.len(), ranges.len());
        let text = |id: &u32| {
            let paras = doc.notes.paras[ranges[id].clone()].iter();
            let mark = quill_core::para::chars::FOOTNOTE;
            paras.map(|p| p.text.replace(mark, "")).collect()
        };
        ids.iter().map(text).collect()
    }

    /// A document that says "See" and a citation of `title`, by Ann `tag`.
    fn citing(tag: &str, title: &str) -> quill_core::Document {
        use quill_core::sources::{Citation, CitationEntry, Name, Source, SourceKind};
        let mut doc = quill_core::text::from_plain_text("See");
        let mut source = Source::new(tag, SourceKind::Book);
        source.title = title.into();
        source.year = "2025".into();
        source.authors = vec![Name::person(tag, "Ann")];
        doc.add_source(source).unwrap();
        let entries = vec![CitationEntry::new(tag)];
        let end = Position::new(0, 3);
        doc.insert_citation(end, Default::default(), Citation { entries });
        doc
    }

    /// Put all of `doc` on the clipboard.
    fn copy_all(doc: &quill_core::Document, clip: &mut quill_view::docview::Clipboard) {
        let last = doc.main.paras.len() - 1;
        let end = Position::new(last, doc.main.paras[last].len());
        clip.put(doc, doc.copy(StoryId::Main, Position::new(0, 0), end));
    }

    /// The titles of the works that the citations in `story` name.
    fn cited(doc: &quill_core::Document, story: StoryId) -> Vec<String> {
        let ids = quill_core::sources::copied_citation_ids(&doc.story(story).paras);
        let title = |id: &u32| {
            let citation = doc.citation(*id).expect("a mark without a citation");
            let source = doc.source(&citation.entries[0].tag);
            source.expect("a citation without a source").title.clone()
        };
        ids.iter().map(title).collect()
    }

    #[test]
    fn review_note_citation_is_live_after_docx_reload() {
        let dir = Folder::new("review-live-note");
        let path = dir.file("Word.docx", &with_notes());
        let mut state = crate::app::WinState::new(open(&path));
        let mut clip = quill_view::docview::Clipboard::without_system();
        copy_all(&citing("Smith", "Theirs"), &mut clip);
        state.open_pane(StoryId::Notes);
        let end = Position::new(0, state.view.doc.main.paras[0].len());
        state.view.set_selection(Selection::caret(end));
        state
            .view
            .exec(quill_base::commands::Cmd::Paste, false, &mut clip);
        state.close_pane();
        let mut doc = state.view.doc.clone();
        assert_eq!(cited(&doc, StoryId::Notes), ["Theirs"]);
        for pass in 1..=2 {
            let copy = dir.0.join(format!("pass-{pass}.docx"));
            std::fs::write(&copy, quill_formats::docx::write(&doc, 0)).unwrap();
            let xml = parts(&copy);
            assert!(
                ["word/footnotes.xml", "word/endnotes.xml"]
                    .iter()
                    .any(|key| xml.get(*key).is_some_and(|s| s.contains("CITATION Smith ")))
            );
            doc = quill_formats::load(&copy).unwrap();
            assert_eq!(doc.sources.len(), 1);
            assert_eq!(cited(&doc, StoryId::Notes), ["Theirs"], "pass {pass}");
        }
    }

    #[test]
    fn review_one_main_field_allocates_one_citation() {
        let dir = Folder::new("review-main-field");
        let doc = citing("Smith", "Theirs");
        let path = dir.file("one.docx", &quill_formats::docx::write(&doc, 0));
        let xml = parts(&path);
        assert_eq!(
            xml["word/document.xml"].matches("CITATION Smith ").count(),
            1
        );
        let back = quill_formats::load(&path).unwrap();
        assert_eq!(cited(&back, StoryId::Main), ["Theirs"]);
        assert_eq!(back.citations.len(), 1);
    }

    /// A citation pasted in a note is one there too, of the same work, though
    /// the document has another work of that name or a citation of that
    /// number. It is so after the text was handed over many times, after Undo
    /// and Redo in the pane, and in a file.
    #[test]
    fn a_citation_pasted_in_a_note_names_its_work() {
        use quill_base::commands::Cmd::{Paste, Redo, Undo};
        let theirs = citing("Smith", "Theirs");
        for (own, same) in [(None, false), (Some("Own"), false), (Some("Theirs"), true)] {
            let dir = Folder::new("cite-in-note");
            let path = dir.file("Word.docx", &with_notes());
            let mut state = crate::app::WinState::new(open(&path));
            let mut clip = quill_view::docview::Clipboard::without_system();
            if let Some(title) = own {
                copy_all(&citing("Smith", title), &mut clip);
                state
                    .view
                    .set_selection(Selection::caret(Position::new(0, 0)));
                state.view.exec(Paste, false, &mut clip);
                assert_eq!(cited(&state.view.doc, StoryId::Main), [title]);
            }
            let before = state.view.doc.clone();
            copy_all(&theirs, &mut clip);
            state.open_pane(StoryId::Notes);
            let end = Position::new(0, state.view.doc.main.paras[0].len());
            // Over the last letter, which Undo brings back.
            let last = Selection::new(Position::new(0, end.offset - 1), end);
            state.view.set_selection(last);
            state.view.exec(Paste, false, &mut clip);
            for _ in 0..3 {
                state.sync_pane();
                assert_eq!(cited(&state.main_view().doc, StoryId::Notes), ["Theirs"]);
            }
            state.view.exec(Undo, false, &mut clip);
            assert_eq!(state.view.sel, last);
            state.sync_pane();
            let main = &state.main_view().doc;
            assert_eq!(main.notes, before.notes);
            assert_eq!(main.sources, before.sources);
            assert_eq!(main.citations, before.citations);
            state.view.exec(Redo, false, &mut clip);
            state.focus_main();
            state.focus_pane();
            state.close_pane();
            let doc = &state.view.doc;
            assert!(doc.is_modified());
            assert_eq!(cited(doc, StoryId::Notes), ["Theirs"]);
            let works = 1 + usize::from(own.is_some() && !same);
            assert_eq!(doc.sources.len(), works);
            if let Some(title) = own {
                assert_eq!(cited(doc, StoryId::Main), [title]);
            }
            let shown: Vec<_> = {
                let labels = doc.citation_labels();
                doc.citation_ids()
                    .iter()
                    .map(|id| labels[id].clone())
                    .collect()
            };
            assert!(shown.iter().all(|text| text.contains("2025")), "{shown:?}");
            let copy = dir.0.join("Copy.qwp");
            std::fs::write(&copy, quill_formats::native::write(doc, 0)).unwrap();
            let back = quill_formats::load(&copy).unwrap();
            assert_eq!(cited(&back, StoryId::Notes), ["Theirs"]);
            assert_eq!(back.sources.len(), works);
            // Word finds a citation in the note of a .docx, by the tag the
            // work has here, and so does Quill, over two whole writes.
            let copy = dir.0.join("Copy.docx");
            std::fs::write(&copy, quill_formats::docx::write(doc, 0)).unwrap();
            let theirs = doc.sources.iter().find(|s| s.title == "Theirs").unwrap();
            let field = format!("CITATION {} ", theirs.tag);
            let written = parts(&copy);
            let kinds = ["footnotes", "endnotes"].map(|kind| format!("word/{kind}.xml"));
            assert!(
                kinds
                    .iter()
                    .filter_map(|part| written.get(part))
                    .any(|xml| xml.contains(&field)),
                "{:?}",
                written.keys()
            );
            let labels = |doc: &quill_core::Document| -> Vec<String> {
                let labels = doc.citation_labels();
                let ids = doc.citation_ids();
                ids.iter().map(|id| labels[id].clone()).collect()
            };
            let mut back = quill_formats::load(&copy).unwrap();
            for _ in 0..2 {
                assert_eq!(back.sources.len(), works);
                assert_eq!(cited(&back, StoryId::Notes), ["Theirs"]);
                let own: Vec<&str> = own.into_iter().collect();
                assert_eq!(cited(&back, StoryId::Main), own);
                assert_eq!(back.citations.len(), 1 + own.len());
                let id = quill_core::sources::copied_citation_ids(&back.notes.paras)[0];
                assert_eq!(back.citation(id).unwrap().entries[0].tag, theirs.tag);
                // It shows what it did, and not the stored text as well.
                assert_eq!(labels(&back), labels(doc));
                let year = back.notes.paras.iter().any(|p| p.text.contains("2025"));
                assert!(!year);
                std::fs::write(&copy, quill_formats::docx::write(&back, 0)).unwrap();
                back = quill_formats::load(&copy).unwrap();
            }
        }
    }

    /// A field in a control, as Word puts a citation of `tag` in the text.
    /// What it shows is not what Quill would.
    fn word_field(id: u32, tag: &str) -> String {
        format!(
            r#"<w:sdt><w:sdtPr><w:id w:val="{id}"/><w:citation/></w:sdtPr><w:sdtContent><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> CITATION {tag} \v 2 </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>(as Word had it)</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:sdtContent></w:sdt>"#
        )
    }

    const FOOT: &str = "word/footnotes.xml";
    const END: &str = "word/endnotes.xml";

    /// `with_notes`, with `foot` at the end of its footnote, `end` at that of
    /// its endnote, which has the same number, and the source "Smith".
    fn with_fields(foot: &str, end: &str) -> Vec<u8> {
        // The sources part, as Quill writes it.
        let from = quill_formats::docx::write(&citing("Smith", "Theirs"), 0);
        let from = zip::Archive::open(&from).unwrap();
        let sources = from.read("customXml/item1.xml").unwrap().unwrap();
        let bytes = with_notes();
        let zip = zip::Archive::open(&bytes).unwrap();
        let mut out = zip::Writer::new(0);
        for name in zip.names() {
            let mut data = zip.read(name).unwrap().unwrap();
            for (part, close, more) in [
                (FOOT, "</w:p></w:footnote></w:footnotes>", foot),
                (END, "</w:p></w:endnote></w:endnotes>", end),
            ] {
                if name == part {
                    let xml = String::from_utf8(data).unwrap();
                    data = xml.replace(close, &format!("{more}{close}")).into_bytes();
                }
            }
            out.add(name, &data);
        }
        out.add("customXml/item1.xml", &sources);
        out.finish()
    }

    /// `was` with `gone` in the part `name` as `now`.
    fn but(
        was: &std::collections::BTreeMap<String, String>,
        (name, gone, now): (&str, &str, &str),
    ) -> std::collections::BTreeMap<String, String> {
        let mut is = was.clone();
        let xml = is.get_mut(name).unwrap();
        assert!(xml.contains(gone));
        *xml = xml.replacen(gone, now, 1);
        is
    }

    /// Delete citation `n` of the notes in their pane.
    fn delete_citation(state: &mut crate::app::WinState, n: usize) {
        use quill_core::para::chars;
        let mut clip = quill_view::docview::Clipboard::without_system();
        state.open_pane(StoryId::Notes);
        let paras = state.view.doc.main.paras.iter().enumerate();
        let marks = paras.flat_map(|(i, para)| {
            let marks = para.text.match_indices(chars::CITATION);
            marks.map(move |(at, mark)| Position::new(i, at + mark.len()))
        });
        let after = marks.collect::<Vec<_>>()[n];
        state.view.set_selection(Selection::caret(after));
        let backspace = quill_base::commands::Cmd::Backspace;
        state.view.exec(backspace, false, &mut clip);
        state.close_pane();
    }

    /// Type "!" after the words of the first note in their pane.
    fn type_in_note(state: &mut crate::app::WinState) {
        state.open_pane(StoryId::Notes);
        let at = state.view.doc.main.paras[0].text.find("Same").unwrap() + 4;
        let caret = Selection::caret(Position::new(0, at));
        state.view.set_selection(caret);
        state.view.type_text("!");
        state.close_pane();
    }

    /// One of two citations that are just alike goes, is saved, and the file is
    /// opened again and edited beside the other. Only what was edited changes.
    #[test]
    fn a_citation_deleted_from_a_note_is_saved_in_place() {
        let alike = [word_field(7, "Smith"), word_field(8, "Smith")];
        let both = alike.join("<w:r><w:t>x</w:t></w:r>");
        let other = word_field(9, "Smith");
        for (part, foot, end, first) in [(FOOT, &both, &other, 0), (END, &other, &both, 1)] {
            for (n, gone) in alike.iter().enumerate() {
                let dir = Folder::new("cite-delete");
                let path = dir.file("Word.docx", &with_fields(foot, end));
                let original = parts(&path);
                let mut state = crate::app::WinState::new(open(&path));
                let mut ask = Script::default();
                delete_citation(&mut state, first + n);
                assert_eq!(save_own(&mut state.view, &mut ask), Ok(true));
                let saved = but(&original, (part, gone, ""));
                assert_eq!(parts(&path), saved);

                let mut state = crate::app::WinState::new(open(&path));
                assert_eq!(cited(&state.view.doc, StoryId::Notes), ["Theirs"; 2]);
                type_in_note(&mut state);
                assert_eq!(save_own(&mut state.view, &mut ask), Ok(true));
                let typed = but(&saved, (FOOT, "Same", "Same!"));
                assert_eq!(parts(&path), typed);
                let again = open(&path);
                assert_eq!(cited(&again.doc, StoryId::Notes), ["Theirs"; 2]);

                // Under another name, and with the rest of them gone.
                delete_citation(&mut state, 1);
                delete_citation(&mut state, 0);
                let copy = dir.0.join("Copy.docx");
                save_to(&mut state.view, &copy, Consent::NotAsked, &mut ask).unwrap();
                assert!(cited(&open(&copy).doc, StoryId::Notes).is_empty());
                assert_eq!(parts(&path), typed);
                assert_eq!((ask.asked, ask.protected, ask.changed), (0, 0, 0));
            }
        }
    }

    fn restored_note_case(save_between: bool, external_change: bool) {
        use quill_base::commands::Cmd::Undo;
        let first = word_field(7, "Smith");
        let other = word_field(8, "Smith");
        let dir = Folder::new(&format!("restored-note-{save_between}-{external_change}"));
        let path = dir.file("Word.docx", &with_fields(&first, &other));
        let original = parts(&path);
        let mut state = crate::app::WinState::new(open(&path));
        let mut ask = Script {
            convert: Some(false),
            ..Script::default()
        };
        let mut clip = quill_view::docview::Clipboard::without_system();
        delete_citation(&mut state, 0);
        assert_eq!(save_own(&mut state.view, &mut ask), Ok(true));
        assert_eq!(parts(&path), but(&original, (FOOT, &first, "")));
        let deleted = std::fs::read(&path).unwrap();
        state.view.exec(Undo, false, &mut clip);
        assert_eq!(cited(&state.view.doc, StoryId::Notes), ["Theirs"; 2]);
        if save_between {
            assert_eq!(save_own(&mut state.view, &mut ask), Ok(true));
            assert_eq!(parts(&path), original);
        }
        state
            .view
            .set_selection(Selection::caret(Position::new(0, 5)));
        state.view.type_text("!");
        assert_eq!(state.view.doc.main.paras[0].text, "First!");
        assert!(state.view.doc.is_modified());
        if !save_between {
            assert_eq!(std::fs::read(&path).unwrap(), deleted);
        }
        if external_change {
            let theirs = change_unseen(&path);
            assert!(save_own(&mut state.view, &mut ask).is_err());
            assert_eq!((ask.changed, ask.asked, ask.protected), (1, 0, 0));
            assert_eq!(std::fs::read(&path).unwrap(), theirs);
            assert!(state.view.doc.is_modified());
            return;
        }
        assert_eq!(save_own(&mut state.view, &mut ask), Ok(true));
        assert!(!state.view.doc.is_modified());
        let expected = but(&original, ("word/document.xml", "First<", "First!<"));
        assert_eq!(parts(&path), expected);
        let back = open(&path);
        assert_eq!(cited(&back.doc, StoryId::Notes), ["Theirs"; 2]);
        assert_eq!(back.doc.main.paras[0].text, "First!");
        // It is an ordinary file from here on, also in another window.
        let mut state = crate::app::WinState::new(back);
        type_in_note(&mut state);
        assert_eq!(save_own(&mut state.view, &mut ask), Ok(true));
        assert_eq!(parts(&path), but(&expected, (FOOT, "Same", "Same!")));
        assert_eq!((ask.asked, ask.protected, ask.changed), (0, 0, 0));
    }

    /// Undo and Redo with no save between leave the file as the deletion did.
    #[test]
    fn restored_note_and_redo_is_the_deletion() {
        use quill_base::commands::Cmd::{Redo, Undo};
        let dir = Folder::new("restored-redo");
        let bytes = with_fields(&word_field(7, "Smith"), &word_field(8, "Smith"));
        let path = dir.file("Word.docx", &bytes);
        let mut state = crate::app::WinState::new(open(&path));
        let mut ask = Script::default();
        let mut clip = quill_view::docview::Clipboard::without_system();
        delete_citation(&mut state, 0);
        assert_eq!(save_own(&mut state.view, &mut ask), Ok(true));
        let deleted = std::fs::read(&path).unwrap();
        state.view.exec(Undo, false, &mut clip);
        state.view.exec(Redo, false, &mut clip);
        assert_eq!(save_own(&mut state.view, &mut ask), Ok(true));
        assert_eq!(std::fs::read(&path).unwrap(), deleted);
        assert!(!state.view.doc.is_modified());
    }

    /// A citation pasted where one just like it was is a new one: the file
    /// has no field for it, and none is made up.
    #[test]
    fn restored_note_is_not_a_pasted_copy() {
        use quill_base::commands::Cmd::{Copy, Paste};
        use quill_core::para::chars;
        let dir = Folder::new("restored-paste");
        let bytes = with_fields(&word_field(7, "Smith"), &word_field(8, "Smith"));
        let path = dir.file("Word.docx", &bytes);
        let mut state = crate::app::WinState::new(open(&path));
        let mut ask = Script {
            convert: Some(false),
            ..Script::default()
        };
        let mut clip = quill_view::docview::Clipboard::without_system();
        delete_citation(&mut state, 0);
        assert_eq!(save_own(&mut state.view, &mut ask), Ok(true));
        let deleted = std::fs::read(&path).unwrap();
        state.open_pane(StoryId::Notes);
        let other = &state.view.doc.main.paras[1].text;
        let at = other.find(chars::CITATION).unwrap();
        let end = Position::new(1, at + chars::CITATION.len_utf8());
        state
            .view
            .set_selection(Selection::new(Position::new(1, at), end));
        state.view.exec(Copy, false, &mut clip);
        let end = Position::new(0, state.view.doc.main.paras[0].text.len());
        state.view.set_selection(Selection::caret(end));
        state.view.exec(Paste, false, &mut clip);
        state.close_pane();
        assert_eq!(cited(&state.view.doc, StoryId::Notes), ["Theirs"; 2]);
        state
            .view
            .set_selection(Selection::caret(Position::new(0, 5)));
        state.view.type_text("!");
        assert!(save_own(&mut state.view, &mut ask).is_err());
        assert_eq!((ask.asked, ask.changed), (1, 0));
        assert_eq!(std::fs::read(&path).unwrap(), deleted);
        assert!(state.view.doc.is_modified());
    }

    #[test]
    fn restored_note_with_intermediate_save() {
        restored_note_case(true, false);
    }

    #[test]
    fn restored_note_without_intermediate_save() {
        restored_note_case(false, false);
    }

    #[test]
    fn restored_note_preserves_external_change() {
        restored_note_case(false, true);
    }

    /// `foreign` with two links that say the same and share a relationship, to
    /// `url`.
    fn with_links(url: &str) -> Vec<u8> {
        const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let link = r#"<w:hyperlink r:id="shared" w:tooltip="Tip"><w:r><w:rPr><w:color w:val="AA0000"/></w:rPr><w:t>Same</w:t></w:r></w:hyperlink>"#;
        let row = format!(
            r#"<Relationship Id="shared" Type="{R}/hyperlink" Target="{url}" TargetMode="External"/>"#
        );
        let bytes = foreign();
        let zip = zip::Archive::open(&bytes).unwrap();
        let mut out = zip::Writer::new(0);
        for name in zip.names() {
            let mut data = zip.read(name).unwrap().unwrap();
            for (part, before, more) in [
                (
                    "word/document.xml",
                    "<w:sectPr",
                    format!(r#"<w:p xmlns:r="{R}">{link}<w:r><w:t>/</w:t></w:r>{link}</w:p>"#),
                ),
                (
                    "word/_rels/document.xml.rels",
                    "</Relationships>",
                    row.clone(),
                ),
            ] {
                if name == part {
                    let xml = String::from_utf8(data).unwrap();
                    data = xml
                        .replacen(before, &format!("{more}{before}"), 1)
                        .into_bytes();
                }
            }
            out.add(name, &data);
        }
        out.finish()
    }

    /// The addresses of the two links.
    fn addresses(doc: &Document) -> [String; 2] {
        let para = &doc.main.paras[1];
        assert_eq!(para.text, "Same/Same");
        [0, 5].map(|at| quill_core::link::url(para.chp_of_char(at).link))
    }

    /// Give the link at `at` another address in the dialog, and change what
    /// `more` does there.
    fn edit_link(
        view: &mut DocView,
        at: usize,
        url: &str,
        more: impl Fn(&mut quill_widgets::dialog::Dialog),
    ) {
        view.set_selection(Selection::caret(Position::new(1, at)));
        let (mut dialog, state) = crate::link_dialog::dialog(view);
        dialog.set_field("url", url);
        more(&mut dialog);
        let (text, link, color) = crate::link_dialog::read(&dialog, &state).unwrap();
        view.apply_link(&state.target, &text, link, color);
    }

    /// The Hyperlink dialog gives one of two links another address, which is
    /// saved in the file it came from. The other and all else stay, and Undo
    /// past the save gives the file there was.
    #[test]
    fn a_link_is_given_another_address_in_place() {
        use quill_base::commands::Cmd::{Redo, Undo};
        let (http, https) = ("http://example.org/old", "https://example.org/new?a=1&b=2");
        for (n, old, new) in [
            (0, "https://example.org/old", https),
            (1, "https://example.org/old", https),
            (0, http, https),
            (1, https, http),
        ] {
            let dir = Folder::new("relink");
            let path = dir.file("Word.docx", &with_links(&old.replace('&', "&amp;")));
            let original = parts(&path);
            let mut view = open(&path);
            let before = view.doc.clone();
            let mut ask = Script::default();
            let mut clip = quill_view::docview::Clipboard::without_system();
            edit_link(&mut view, n * 5 + 2, new, |_| {});
            assert_eq!(view.doc.styles, before.styles);
            assert_eq!(save_own(&mut view, &mut ask), Ok(true));
            assert!(!view.doc.is_modified());
            let mut want = [old, old];
            want[n] = new;
            let back = open(&path);
            assert_eq!(addresses(&back.doc), want);
            let color = quill_core::props::Rgb(0xAA0000);
            assert_eq!(back.doc.main.paras[1].chp_of_char(n * 5).color, color);
            let linked = parts(&path);
            let differ = original.iter().filter(|(name, xml)| linked[*name] != **xml);
            let differ: Vec<_> = differ.map(|(name, _)| name.as_str()).collect();
            assert_eq!(
                differ,
                ["word/_rels/document.xml.rels", "word/document.xml"]
            );

            view.exec(Undo, false, &mut clip);
            assert_eq!(save_own(&mut view, &mut ask), Ok(true));
            assert_eq!(parts(&path), original);
            view.exec(Redo, false, &mut clip);
            assert_eq!(save_own(&mut view, &mut ask), Ok(true));
            assert_eq!(parts(&path), linked);
            assert_eq!((ask.asked, ask.protected, ask.changed), (0, 0, 0));
        }
    }

    /// Undo of a saved address and then typing is one save. Nothing is written
    /// before that, and the new address is in no part after it.
    #[test]
    fn typing_after_undo_of_a_saved_address_is_saved_in_place() {
        use quill_base::commands::Cmd::Undo;
        for (para, at, was, is) in [(0, 5, "First<", "First!<"), (1, 5, "<w:t>/<", "<w:t>/!<")] {
            for external_change in [false, true] {
                let dir = Folder::new(&format!("relink-undo-{para}-{external_change}"));
                let path = dir.file("Word.docx", &with_links("https://example.org/old"));
                let original = parts(&path);
                let mut view = open(&path);
                let mut ask = Script::default();
                let mut clip = quill_view::docview::Clipboard::without_system();
                edit_link(&mut view, 2, "https://example.org/new", |_| {});
                assert_eq!(save_own(&mut view, &mut ask), Ok(true));
                let linked = std::fs::read(&path).unwrap();
                view.exec(Undo, false, &mut clip);
                let look = view.doc.main.paras[para].chp_of_char(at - 1);
                let place = Position::new(para, at);
                view.doc.begin("Typing", Selection::caret(place));
                view.doc.insert_text(StoryId::Main, place, "!", look);
                view.doc.commit(Selection::caret(place));
                assert!(view.doc.is_modified());
                assert_eq!(std::fs::read(&path).unwrap(), linked);
                if external_change {
                    let theirs = change_unseen(&path);
                    assert!(save_own(&mut view, &mut ask).is_err());
                    assert_eq!((ask.asked, ask.changed), (0, 1));
                    assert_eq!(std::fs::read(&path).unwrap(), theirs);
                    assert!(view.doc.is_modified());
                    continue;
                }
                assert_eq!(save_own(&mut view, &mut ask), Ok(true));
                assert!(!view.doc.is_modified());
                let expected = but(&original, ("word/document.xml", was, is));
                assert_eq!(parts(&path), expected);
                assert_eq!(open(&path).doc.main, view.doc.main);
                assert_eq!((ask.asked, ask.protected, ask.changed), (0, 0, 0));
            }
        }
    }

    /// A link is given another address in the dialog and a letter is typed in
    /// another paragraph, in either order: one save puts both in the file, and
    /// Undo of both gives the file there was. Nothing is written in between.
    #[test]
    fn a_link_and_typing_are_saved_in_place_together() {
        use quill_base::commands::Cmd::Undo;
        let (old, new) = ("https://example.org/old", "https://example.org/new");
        for (n, typing_first) in [(0, false), (0, true), (1, false), (1, true)] {
            for external_change in [false, true] {
                let dir = Folder::new(&format!("together-{n}-{typing_first}-{external_change}"));
                let bytes = with_links(old);
                let path = dir.file("Word.docx", &bytes);
                let original = parts(&path);
                let mut view = open(&path);
                let mut ask = Script::default();
                let mut clip = quill_view::docview::Clipboard::without_system();
                for typing in [typing_first, !typing_first] {
                    if typing {
                        view.set_selection(Selection::caret(Position::new(0, 5)));
                        view.type_text("!");
                    } else {
                        edit_link(&mut view, n * 5 + 2, new, |_| {});
                    }
                    assert_eq!(std::fs::read(&path).unwrap(), bytes);
                }
                if external_change {
                    let theirs = change_unseen(&path);
                    assert!(save_own(&mut view, &mut ask).is_err());
                    assert_eq!((ask.asked, ask.changed), (0, 1));
                    assert_eq!(std::fs::read(&path).unwrap(), theirs);
                    assert!(view.doc.is_modified());
                    continue;
                }
                assert_eq!(save_own(&mut view, &mut ask), Ok(true));
                assert!(!view.doc.is_modified());
                let back = open(&path);
                let mut want = [old, old];
                want[n] = new;
                assert_eq!(addresses(&back.doc), want);
                assert_eq!(back.doc.main.paras[0].text, "First!");
                assert_eq!(back.doc.main, view.doc.main);

                view.exec(Undo, false, &mut clip);
                view.exec(Undo, false, &mut clip);
                assert_eq!(save_own(&mut view, &mut ask), Ok(true));
                assert_eq!(parts(&path), original);
                assert_eq!((ask.asked, ask.protected, ask.changed), (0, 0, 0));
            }
        }
    }

    /// A letter is typed and then a link given another address, and both saved.
    /// Undo takes back the link: the next save gives what typing alone does, with
    /// nothing left of the address.
    #[test]
    fn undo_of_a_link_saved_with_typing_leaves_the_typing() {
        use quill_base::commands::Cmd::Undo;
        let (old, new) = ("https://example.org/old", "https://example.org/new");
        let typed = |path: &Path| {
            let mut view = open(path);
            view.set_selection(Selection::caret(Position::new(0, 5)));
            view.type_text("!");
            view
        };
        for (n, external_change) in [(0, false), (0, true), (1, false), (1, true)] {
            let dir = Folder::new(&format!("link-undone-{n}-{external_change}"));
            let bytes = with_links(old);
            let mut ask = Script::default();
            let control = dir.file("Control.docx", &bytes);
            assert_eq!(save_own(&mut typed(&control), &mut ask), Ok(true));

            let path = dir.file("Word.docx", &bytes);
            let mut view = typed(&path);
            edit_link(&mut view, n * 5 + 2, new, |_| {});
            assert_eq!(save_own(&mut view, &mut ask), Ok(true));
            let both = std::fs::read(&path).unwrap();
            let mut clip = quill_view::docview::Clipboard::without_system();
            view.exec(Undo, false, &mut clip);
            assert!(view.doc.is_modified());
            assert_eq!(std::fs::read(&path).unwrap(), both);
            if external_change {
                let theirs = change_unseen(&path);
                assert!(save_own(&mut view, &mut ask).is_err());
                assert_eq!((ask.asked, ask.changed), (0, 1));
                assert_eq!(std::fs::read(&path).unwrap(), theirs);
                assert!(view.doc.is_modified());
                continue;
            }
            assert_eq!(save_own(&mut view, &mut ask), Ok(true));
            assert!(!view.doc.is_modified());
            assert_eq!(parts(&path), parts(&control));
            let back = open(&path);
            assert_eq!(addresses(&back.doc), [old, old]);
            assert_eq!(back.doc.main.paras[0].text, "First!");
            assert_eq!((ask.asked, ask.protected, ask.changed), (0, 0, 0));
        }
    }

    /// `bytes` with a paragraph at the end of its text that has a form's field
    /// with "Ada" in it, with the properties `props`.
    fn with_form(bytes: &[u8], props: &str) -> Vec<u8> {
        let form = format!(
            r#"<w:p><w:r><w:t>Before</w:t></w:r><w:sdt><w:sdtPr><w:id w:val="5"/>{props}<w:text/></w:sdtPr><w:sdtContent><w:r><w:t>Ada</w:t></w:r></w:sdtContent></w:sdt><w:r><w:t>After</w:t></w:r></w:p>"#
        );
        with_main(bytes, |main| {
            main.replacen("<w:sectPr", &format!("{form}<w:sectPr"), 1)
        })
    }

    /// The form that `with_form` made with its paragraph in a cell of a table, and
    /// its value in the next one.
    fn in_cell(bytes: &[u8]) -> Vec<u8> {
        with_main(bytes, |main| {
            let start = main.find("<w:p><w:r><w:t>Before").unwrap();
            let end = start + main[start..].find("</w:p>").unwrap() + "</w:p>".len();
            let own = &main[start..end];
            let next = "<w:p><w:r><w:t>Ada</w:t></w:r></w:p>";
            let cells = [own, next].map(|p| format!("<w:tc>{p}</w:tc>")).concat();
            let grid = r#"<w:tblGrid><w:gridCol w:w="2400"/><w:gridCol w:w="2400"/></w:tblGrid>"#;
            let table = format!("<w:tbl><w:tblPr/>{grid}<w:tr>{cells}</w:tr></w:tbl><w:p/>");
            [&main[..start], &table, &main[end..]].concat()
        })
    }

    /// The .docx `bytes` with its main part as `change` has it.
    fn with_main(bytes: &[u8], change: impl Fn(&str) -> String) -> Vec<u8> {
        let from = zip::Archive::open(bytes).unwrap();
        let mut to = zip::Writer::new(0);
        for name in from.names() {
            let mut data = from.read(name).unwrap().unwrap();
            if name == "word/document.xml" {
                data = change(std::str::from_utf8(&data).unwrap()).into_bytes();
            }
            to.add(name, &data);
        }
        to.finish()
    }

    fn form_of(view: &DocView) -> usize {
        let mut paras = view.doc.main.paras.iter();
        paras.position(|p| p.text == "BeforeAdaAfter").unwrap()
    }

    /// A locked field of a form stays however it is taken out: Quill asks, and
    /// after Cancel the file is untouched and the edit is still there.
    #[test]
    fn a_locked_field_is_not_taken_out_of_the_file() {
        use quill_base::commands::Cmd::{Backspace, Cut};
        // One with a part that Quill does not know, and one without.
        let plain = docx::write(&quill_core::text::from_plain_text("First"), 0);
        for (n, file) in [foreign(), plain].iter().enumerate() {
            for lock in ["sdtLocked", "sdtContentLocked"] {
                let bytes = with_form(file, &format!(r#"<w:lock w:val="{lock}"/>"#));
                for how in ["delete", "cut", "replace", "around it", "its paragraph"] {
                    let dir = Folder::new(&format!("locked-{n}-{lock}-{}", how.len()));
                    let path = dir.file("Word.docx", &bytes);
                    let mut view = open(&path);
                    let i = form_of(&view);
                    let (from, to) = match how {
                        "around it" => (Position::new(i, 3), Position::new(i, 11)),
                        "its paragraph" => (Position::new(i - 1, 0), Position::new(i, 14)),
                        _ => (Position::new(i, 6), Position::new(i, 9)),
                    };
                    view.set_selection(Selection::new(from, to));
                    let mut clip = quill_view::docview::Clipboard::without_system();
                    match how {
                        "cut" => drop(view.exec(Cut, false, &mut clip)),
                        "replace" => view.type_text("Bob"),
                        _ => drop(view.exec(Backspace, false, &mut clip)),
                    }
                    let now = view.doc.main.clone();
                    assert!(now.paras.iter().all(|p| p.text != "BeforeAdaAfter"));
                    let mut ask = Script {
                        convert: Some(false),
                        ..Script::default()
                    };
                    assert!(save_own(&mut view, &mut ask).is_err(), "{lock} {how}");
                    assert_eq!(std::fs::read(&path).unwrap(), bytes, "{lock} {how}");
                    assert_eq!(ask.asked, 1);
                    assert!(view.doc.is_modified());
                    assert_eq!(view.doc.main, now);
                }
            }
        }
    }

    /// A field that is typed over would go from the file, so Quill offers a copy
    /// and leaves the file with the field.
    #[test]
    fn a_field_that_is_typed_over_is_not_lost_from_the_file() {
        let bytes = with_form(&foreign(), "");
        for convert in [false, true] {
            let dir = Folder::new(&format!("typed-over-{convert}"));
            let path = dir.file("Word.docx", &bytes);
            let mut view = open(&path);
            let i = form_of(&view);
            let (from, to) = (Position::new(i, 6), Position::new(i, 9));
            view.set_selection(Selection::new(from, to));
            view.type_text("Grace");
            let mut ask = Script {
                convert: Some(convert),
                ..Script::default()
            };
            let saved = save_own(&mut view, &mut ask);
            // Yes is to a copy, which is not written here.
            let want = if convert {
                Ok(false)
            } else {
                Err(SaveStop::Cancelled)
            };
            assert_eq!((saved, ask.asked), (want, 1));
            assert_eq!(std::fs::read(&path).unwrap(), bytes, "{convert}");
            assert_eq!(view.doc.main.paras[i].text, "BeforeGraceAfter");
        }
    }

    /// A field that is not locked takes text, unless another program changed the
    /// file, and Undo gives back the file there was.
    #[test]
    fn a_field_of_a_form_is_filled_in_in_place() {
        use quill_base::commands::Cmd::{Redo, Undo};
        let bytes = with_form(&foreign(), "");
        for external_change in [false, true] {
            let dir = Folder::new(&format!("form-{external_change}"));
            let path = dir.file("Word.docx", &bytes);
            let original = parts(&path);
            let mut view = open(&path);
            let i = form_of(&view);
            view.set_selection(Selection::caret(Position::new(i, 7)));
            view.type_text("n");
            view.type_text("&");
            let mut ask = Script::default();
            if external_change {
                let theirs = change_unseen(&path);
                assert!(save_own(&mut view, &mut ask).is_err());
                assert_eq!((ask.asked, ask.changed), (0, 1));
                assert_eq!(std::fs::read(&path).unwrap(), theirs);
                assert!(view.doc.is_modified());
                continue;
            }
            assert_eq!(save_own(&mut view, &mut ask), Ok(true));
            let mut want = original.clone();
            let main = want.get_mut("word/document.xml").unwrap();
            *main = main.replace(">Ada<", ">An&amp;da<");
            assert_eq!(parts(&path), want);
            assert_eq!(open(&path).doc.main, view.doc.main);
            let mut clip = quill_view::docview::Clipboard::without_system();
            view.exec(Undo, false, &mut clip);
            assert_eq!(save_own(&mut view, &mut ask), Ok(true));
            assert_eq!(parts(&path), original);
            view.exec(Redo, false, &mut clip);
            assert_eq!(save_own(&mut view, &mut ask), Ok(true));
            assert_eq!(parts(&path), want);
            assert_eq!((ask.asked, ask.protected, ask.changed), (0, 0, 0));
        }
    }

    #[test]
    fn review_range_save_as_and_keep_typing() {
        let dir = Folder::new("range-save-as");
        let original = with_form(&foreign(), "");
        let path = dir.file("Word.docx", &original);
        let copy = dir.0.join("Copy.docx");
        let mut view = open_form(&path);
        let i = form_of(&view);
        select_value(&mut view, i);
        view.type_text("Grace");
        let mut ask = Script::default();
        save_to(&mut view, &copy, Consent::NotAsked, &mut ask).unwrap();
        assert_eq!(ask.asked, 0);
        assert_eq!(value(&open_form(&copy)), "Grace");
        view.type_text("!");
        assert_eq!(value(&view), "Grace!");
        assert_eq!(save_own(&mut view, &mut ask), Ok(true));
        assert_eq!(value(&open_form(&copy)), "Grace!");
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }

    #[test]
    fn review_range_clear_reopen_refill() {
        use quill_base::commands::Cmd::{Backspace, Right};
        let dir = Folder::new("range-refill");
        let path = dir.file("Word.docx", &with_form(&foreign(), ""));
        let mut view = open_form(&path);
        let i = form_of(&view);
        select_value(&mut view, i);
        let mut clip = quill_view::docview::Clipboard::without_system();
        let mut ask = Script::default();
        view.exec(Backspace, false, &mut clip);
        assert_eq!(save_own(&mut view, &mut ask), Ok(true));
        let mut back = open_form(&path);
        assert_eq!(value(&back), "");
        back.set_selection(Selection::caret(Position::new(i, 5)));
        back.exec(Right, false, &mut clip);
        back.type_text("L");
        back.type_text("é");
        back.type_text("a");
        assert_eq!(value(&back), "Léa");
        assert_eq!(save_own(&mut back, &mut ask), Ok(true));
        assert_eq!(value(&open_form(&path)), "Léa");
        assert_eq!(ask.asked, 0);
    }

    #[test]
    fn review_range_foreign_lock_attribute() {
        let dir = Folder::new("range-foreign-lock");
        let bytes = with_form(
            &foreign(),
            r#"<w:lock xmlns:x="urn:other" x:val="unlocked"/>"#,
        );
        let path = dir.file("Word.docx", &bytes);
        let mut view = open_form(&path);
        let i = form_of(&view);
        select_value(&mut view, i);
        view.type_text("Grace");
        assert_eq!(value(&view), "Ada");
        assert!(!view.doc.is_modified());
    }

    /// What cannot be done in a locked field, or in one whose lock nobody can read,
    /// leaves no trace: not in the text, the selection, Undo or the file.
    #[test]
    fn a_refused_edit_of_a_field_leaves_no_trace() {
        use quill_base::commands::Cmd::{Backspace, Bold, Copy, Cut, Paste, Redo, Undo};
        let locks = [
            r#"<w:lock w:val="contentLocked"/>"#,
            r#"<w:lock w:val="sdtContentLocked"/>"#,
            r#"<w:lock xmlns:x="urn:other" x:val="unlocked"/>"#,
            r#"<w:lock w:val="unlocked"/><w:lock w:val="unlocked"/>"#,
        ];
        for lock in locks {
            let dir = Folder::new("refused");
            let bytes = with_form(&foreign(), lock);
            let path = dir.file("Word.docx", &bytes);
            let mut clip = quill_view::docview::Clipboard::without_system();
            // With nothing to undo or redo, and with some of both.
            for has_history in [false, true] {
                let mut view = open_form(&path);
                let i = form_of(&view);
                view.set_selection(Selection::new(Position::new(0, 0), Position::new(0, 2)));
                view.exec(Copy, false, &mut clip);
                if has_history {
                    type_mark(&mut view);
                    type_mark(&mut view);
                    view.exec(Undo, false, &mut clip);
                }
                select_value(&mut view, i);
                let (was, at) = (view.doc.main.clone(), view.sel);
                for how in ["type", "cut", "delete", "bold", "paste"] {
                    match how {
                        "type" => view.type_text("Grace"),
                        "cut" => drop(view.exec(Cut, false, &mut clip)),
                        "delete" => drop(view.exec(Backspace, false, &mut clip)),
                        "bold" => drop(view.exec(Bold, false, &mut clip)),
                        _ => drop(view.exec(Paste, false, &mut clip)),
                    }
                    assert!(view.doc.main == was, "{lock} {how}");
                    assert_eq!(view.sel, at, "{lock} {how}");
                    assert_eq!(view.doc.is_modified(), has_history, "{lock} {how}");
                }
                assert_eq!(std::fs::read(&path).unwrap(), bytes);
                let first = |view: &DocView| view.doc.main.paras[0].text.clone();
                if has_history {
                    view.exec(Redo, false, &mut clip);
                    assert_eq!(first(&view), "First!!");
                    view.exec(Undo, false, &mut clip);
                    view.exec(Undo, false, &mut clip);
                }
                assert_eq!(first(&view), "First");
                assert!(!view.doc.is_modified());
            }
        }
    }

    #[test]
    fn review_range_converted_copy() {
        let dir = Folder::new("range-convert");
        let original = with_form(&foreign(), "");
        let path = dir.file("Word.docx", &original);
        let mut view = open_form(&path);
        let i = form_of(&view);
        select_value(&mut view, i);
        view.type_text("Grace");
        type_indented(&mut view);
        let mut ask = Script {
            convert: Some(true),
            ..Script::default()
        };
        assert_eq!(save_own(&mut view, &mut ask), Ok(false));
        let copy = dir.0.join("Copy.docx");
        save_to(&mut view, &copy, Consent::Given, &mut ask).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let back = open_form(&copy);
        assert_eq!(back.doc.main.paras[i].text, "BeforeGraceAfter");
        assert_eq!(view.doc.controls_in_text().len(), 1);
        assert_eq!(back.doc.controls_in_text().len(), 1);
        assert!(view.doc.has_same_controls(&back.doc));
        assert_eq!(value(&back), "Grace");
    }

    /// After a converted copy the copy is the document: another edit goes in it, with
    /// no more questions, and its field is one each time it is opened.
    #[test]
    fn a_converted_copy_goes_on_as_a_form() {
        use quill_base::commands::Cmd::{Backspace, Redo, Undo};
        for lock in ["", r#"<w:lock w:val="sdtLocked"/>"#] {
            let dir = Folder::new("convert-on");
            let original = with_form(&foreign(), lock);
            let path = dir.file("Word.docx", &original);
            let mut clip = quill_view::docview::Clipboard::without_system();
            let mut view = open_form(&path);
            let i = form_of(&view);
            select_value(&mut view, i);
            view.type_text("Grace");
            type_indented(&mut view);
            // Cancel leaves the file, the field and what was typed.
            let mut ask = Script {
                convert: Some(false),
                ..Script::default()
            };
            let was = view.doc.main.clone();
            assert!(save_own(&mut view, &mut ask).is_err());
            assert!(view.doc.is_modified() && view.doc.main == was);
            assert_eq!(view.doc.controls_in_text().len(), 1);
            ask.convert = Some(true);
            let copy = dir.0.join("Copy.docx");
            save_to(&mut view, &copy, Consent::NotAsked, &mut ask).unwrap();
            assert_eq!(ask.asked, 2);
            view.path = Some(copy.clone());
            ask.convert = None;
            let same_on_disk = |view: &DocView, want: &str| {
                let back = open_form(&copy);
                assert_eq!((value(&back), value(view)), (want, want));
                assert!(back.doc.has_same_controls(&view.doc));
                assert!(!view.doc.is_modified());
            };
            same_on_disk(&view, "Grace");
            select_value(&mut view, i);
            view.exec(Backspace, false, &mut clip);
            assert_eq!(save_own(&mut view, &mut ask), Ok(true));
            same_on_disk(&view, "");
            view.exec(Undo, false, &mut clip);
            assert_eq!(save_own(&mut view, &mut ask), Ok(true));
            same_on_disk(&view, "Grace");
            view.exec(Redo, false, &mut clip);
            view.type_text("Eve");
            assert_eq!(save_own(&mut view, &mut ask), Ok(true));
            same_on_disk(&view, "Eve");
            // And from the file, in a new window.
            let mut back = open_form(&copy);
            select_value(&mut back, i);
            back.type_text("Lin");
            type_mark(&mut back);
            assert_eq!(save_own(&mut back, &mut ask), Ok(true));
            assert_eq!(value(&open_form(&copy)), "Lin");
            assert_eq!(ask.asked, 2);
            assert_eq!(std::fs::read(&path).unwrap(), original);
        }
    }

    #[test]
    fn review_range_recovery_codec() {
        let dir = Folder::new("range-recovery");
        let path = dir.file(
            "Word.docx",
            &with_form(&foreign(), r#"<w:lock w:val="sdtLocked"/>"#),
        );
        let mut view = open_form(&path);
        let i = form_of(&view);
        select_value(&mut view, i);
        view.type_text("Grace");
        let bytes = quill_formats::native::write_owned(view.doc.clone(), 0);
        let back = quill_formats::native::read(&bytes).unwrap();
        assert_eq!(back.main.paras[i].text, "BeforeGraceAfter");
        assert_eq!(back.controls_in_text().len(), 1);
        assert!(view.doc.has_same_controls(&back));
        assert_eq!(view.doc.main, back.main);
    }

    /// A crash before the form was saved: what the last autosave has goes on as the
    /// form, in a new .docx, and the file from Word stays as it was.
    #[test]
    fn a_recovered_form_goes_on_as_a_form() {
        use quill_base::commands::Cmd::Backspace;
        let ada = r#"<w:r><w:t>Ada</w:t></w:r></w:sdtContent></w:sdt>"#;
        let next = format!(
            r#"{ada}<w:sdt><w:sdtPr><w:id w:val="6"/><w:text/></w:sdtPr><w:sdtContent>{ada}"#
        );
        for (lock, typed, is_pair) in [
            ("", "Grace", false),
            ("", "", false),
            (r#"<w:lock w:val="sdtLocked"/>"#, "Grace", false),
            (r#"<w:lock w:val="contentLocked"/>"#, "Ada", false),
            ("", "Grace", true),
        ] {
            let dir = Folder::new("recover-form");
            let mut original = with_form(&foreign(), lock);
            if is_pair {
                original = with_main(&original, |main| main.replacen(ada, &next, 1));
            }
            let path = dir.file("Word.docx", &original);
            let mut clip = quill_view::docview::Clipboard::without_system();
            let mut view = open_form(&path);
            let mut paras = view.doc.main.paras.iter();
            let i = paras.position(|p| !p.controls.is_empty()).unwrap();
            let is_fixed = lock.contains("content");
            if !is_fixed {
                select_value(&mut view, i);
                if typed.is_empty() {
                    view.exec(Backspace, false, &mut clip);
                } else {
                    view.type_text(typed);
                }
            }
            let slot = dir.0.join("7-1-Word.wrec");
            crate::recovery::save(Some(&slot), &view.doc, "Word", 1).unwrap();
            let doc = quill_formats::load(&slot).unwrap();
            let mut back = DocView::new(doc, "Word - Recovered".into());
            assert_eq!(back.doc.main, view.doc.main);
            assert!(back.doc.has_same_controls(&view.doc));
            assert_eq!(back.doc.controls_in_text().len(), 1 + usize::from(is_pair));
            // It is still a form: a locked field stays, and another takes a value.
            select_value(&mut back, i);
            if typed.is_empty() {
                let at = back.sel.focus;
                let inside = back.doc.moved_to(at, back.sel);
                back.set_selection(inside);
            }
            back.type_text("Lin");
            let want = if is_fixed { "Ada" } else { "Lin" };
            assert_eq!(value(&back), want);
            let copy = dir.0.join("Copy.docx");
            let mut ask = Script::default();
            save_to(&mut back, &copy, Consent::NotAsked, &mut ask).unwrap();
            let last = open_form(&copy);
            assert_eq!(value(&last), want);
            assert_eq!(last.doc.main, back.doc.main);
            assert!(last.doc.has_same_controls(&back.doc));
            assert_eq!(std::fs::read(&path).unwrap(), original);
        }
    }

    /// Open `path` with its bookmarks, as `QUILL_BOOKMARKS=1` has it.
    fn open_marked(path: &Path) -> DocView {
        let opening = quill_formats::Opening {
            reads_bookmarks: true,
            ..quill_formats::Opening::default()
        };
        let view = open_as(path, opening);
        assert!(view.doc.has_bookmarks());
        view
    }

    /// Form fields and bookmarks at once: both come back after a crash, and both are
    /// in the file that is then saved.
    #[test]
    fn a_form_with_bookmarks_is_recovered_with_both() {
        let dir = Folder::new("form-and-marks");
        let original = with_form(&marked(), r#"<w:lock w:val="sdtLocked"/>"#);
        let path = dir.file("Word.docx", &original);
        let both = || quill_formats::Opening {
            reads_fields: true,
            reads_bookmarks: true,
            ..quill_formats::Opening::default()
        };
        let mut view = open_as(&path, both());
        assert!(!lacks_bookmarks(&view));
        assert_eq!(view.doc.bookmarks_in_text().len(), 3);
        let i = form_of(&view);
        select_value(&mut view, i);
        view.type_text("Grace");
        let slot = dir.0.join("7-1-Word.wrec");
        crate::recovery::save(Some(&slot), &view.doc, "Word", 1).unwrap();
        let doc = quill_formats::load(&slot).unwrap();
        let mut back = DocView::new(doc, "Word - Recovered".into());
        assert!(back.doc.has_same_bookmarks(&view.doc));
        assert!(back.doc.has_same_controls(&view.doc));
        let copy = dir.0.join("Copy.docx");
        let mut ask = Script::default();
        save_to(&mut back, &copy, Consent::NotAsked, &mut ask).unwrap();
        let last = open_as(&copy, both());
        assert!(last.doc.has_same_bookmarks(&view.doc));
        assert_eq!(value(&last), "Grace");
        // In the file from Word itself the edit is in place, with all as it was.
        assert_eq!(save_own(&mut view, &mut ask), Ok(true));
        assert_eq!(marks_in(&path), marks_in(&copy));
        assert_eq!((ask.asked, ask.protected), (0, 0));
    }

    /// Which recovery copies lack bookmarks: with the trial and without, for a file
    /// with none, clear ones, some of each and only ones that are not followed. A copy
    /// that Quill wrote lacks nothing that it was asked to keep.
    #[test]
    fn a_window_knows_if_its_recovery_lacks_bookmarks() {
        let odd = |of: &[u8]| {
            with_main(of, |main| {
                let mark = r#"<w:bookmarkStart w:id="09" w:name="Odd"/><w:bookmarkEnd w:id="09"/>"#;
                main.replacen("<w:r>", &format!("{mark}<w:r>"), 1)
            })
        };
        let all = [
            ("none", foreign(), false, false),
            ("clear", marked(), true, false),
            ("mixed", odd(&marked()), true, true),
            ("odd", odd(&foreign()), true, true),
        ];
        for (name, bytes, always, trial) in all {
            for (reads_bookmarks, want) in [(false, always), (true, trial)] {
                let dir = Folder::new(&format!("lacks-{name}-{reads_bookmarks}"));
                let path = dir.file("Word.docx", &bytes);
                let opening = quill_formats::Opening {
                    reads_bookmarks,
                    ..quill_formats::Opening::default()
                };
                let mut view = open_as(&path, opening);
                assert_eq!(lacks_bookmarks(&view), want, "{name} {reads_bookmarks}");
                // The same after a save in the file, which keeps them.
                type_mark(&mut view);
                let mut ask = Script::default();
                assert_eq!(save_own(&mut view, &mut ask), Ok(true));
                assert_eq!(lacks_bookmarks(&view), want, "{name} {reads_bookmarks}");
                type_indented(&mut view);
                ask.convert = Some(true);
                let copy = dir.0.join("Copy.docx");
                save_to(&mut view, &copy, Consent::NotAsked, &mut ask).unwrap();
                assert!(!lacks_bookmarks(&view), "{name} {reads_bookmarks}");
            }
        }
    }

    /// `foreign` with two more paragraphs, in which bookmarks cross and one is empty.
    fn marked() -> Vec<u8> {
        let mark = |kind: &str, id: u8, name: &str| {
            let name = match kind {
                "Start" => format!(r#" w:name="{name}""#),
                _ => String::new(),
            };
            format!(r#"<w:bookmark{kind} w:id="{id}"{name}/>"#)
        };
        let (start, end) = (|id, name| mark("Start", id, name), |id| mark("End", id, ""));
        let run = |text: &str| format!("<w:r><w:t>{text}</w:t></w:r>");
        let more = [
            "<w:p>".into(),
            start(4, "One"),
            run("Ada"),
            start(5, "Two"),
            run("Gr"),
            end(4),
            run("ace"),
            end(5),
            "</w:p><w:p>".into(),
            run("Before"),
            start(6, "Empty"),
            end(6),
            run("After"),
            "</w:p>".into(),
        ];
        let more = more.concat();
        with_main(&foreign(), |main| {
            main.replacen("<w:sectPr", &format!("{more}<w:sectPr"), 1)
        })
    }

    /// Where the bookmarks of the main text of a file are, whatever its reader follows.
    fn marks_in(path: &Path) -> Vec<(String, String)> {
        let bytes = std::fs::read(path).unwrap();
        let zip = zip::Archive::open(&bytes).unwrap();
        let main = zip.read("word/document.xml").unwrap().unwrap();
        let main = String::from_utf8(main).unwrap();
        let text = |xml: &str| -> String {
            let runs = xml.split("<w:t").skip(1);
            let text = |run: &str| run.split(['>', '<']).nth(1).unwrap_or_default().to_string();
            runs.map(text).collect()
        };
        let mut out = Vec::new();
        for (at, _) in main.match_indices("<w:bookmarkStart ") {
            let start = &main[at..];
            let value = |of: &str| {
                let rest = start.split_once(&format!(r#"{of}=""#)).unwrap().1;
                rest.split('"').next().unwrap().to_string()
            };
            let end = format!(r#"<w:bookmarkEnd w:id="{}"/>"#, value("w:id"));
            out.push((value("w:name"), text(start.split_once(&end).unwrap().0)));
        }
        out
    }

    /// Save As, when all of the file has to be written: the bookmarks are in the new
    /// file, around what they were around, and go on there. Cancel changes nothing.
    #[test]
    fn a_converted_copy_has_its_bookmarks() {
        let dir = Folder::new("marked-copy");
        let original = marked();
        let path = dir.file("Word.docx", &original);
        let mut view = open_marked(&path);
        let was = view.doc.bookmarks_in_text();
        assert_eq!(was.len(), 3);
        let i = view
            .doc
            .main
            .paras
            .iter()
            .position(|p| p.text == "AdaGrace")
            .unwrap();
        view.set_selection(Selection::caret(Position::new(i, 4)));
        view.type_text("x");
        type_indented(&mut view);
        let copy = dir.0.join("Copy.docx");
        let mut ask = Script {
            convert: Some(false),
            ..Script::default()
        };
        let before = view.doc.snapshot_for_save();
        assert!(save_to(&mut view, &copy, Consent::NotAsked, &mut ask).is_err());
        assert!(!copy.exists() && view.doc.is_modified());
        assert!(view.doc.has_same_bookmarks(&before) && view.path.as_ref() == Some(&path));
        ask.convert = Some(true);
        save_to(&mut view, &copy, Consent::NotAsked, &mut ask).unwrap();
        let want = [("One", "AdaGxr"), ("Two", "Gxrace"), ("Empty", "")];
        let want = want.map(|(name, text)| (name.to_string(), text.to_string()));
        assert_eq!(marks_in(&copy), want);
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(view.doc.bookmarks_in_text(), was);
        // The next edit, Undo and more go in the copy, in place.
        view.path = Some(copy.clone());
        view.set_selection(Selection::caret(Position::new(i, 0)));
        view.type_text("Y");
        assert_eq!(save_own(&mut view, &mut ask), Ok(true));
        assert_eq!(marks_in(&copy)[0].1, "YAdaGxr");
        let mut clip = quill_view::docview::Clipboard::without_system();
        view.exec(quill_base::commands::Cmd::Undo, false, &mut clip);
        assert_eq!(save_own(&mut view, &mut ask), Ok(true));
        assert_eq!(marks_in(&copy), want);
        assert_eq!(ask.asked, 2);
        let back = open_marked(&copy);
        assert!(back.doc.has_same_bookmarks(&view.doc) && back.doc.main == view.doc.main);
    }

    /// One that says more than a place, such as which columns it is of, is not followed.
    /// So the document knows nothing of it, and the loss is still asked about.
    #[test]
    fn a_bookmark_that_is_not_followed_is_not_lost_unasked() {
        let more = [
            r#"w:colFirst="0" w:colLast="1""#,
            r#"w:displacedByCustomXml="next""#,
        ];
        for (n, more) in more.into_iter().enumerate() {
            let dir = Folder::new(&format!("unmarked-{n}"));
            let original = with_main(&own(), |main| {
                let start = format!(r#"<w:bookmarkStart w:id="4" w:name="One" {more}/>"#);
                let main = main.replacen("<w:r>", &(start + "<w:r>"), 1);
                main.replacen("</w:r>", r#"</w:r><w:bookmarkEnd w:id="4"/>"#, 1)
            });
            let path = dir.file("Word.docx", &original);
            let mut view = open(&path);
            let origin = view.docx_origin.as_ref().unwrap();
            assert_eq!(origin.source.identify_with_bookmarks(&mut view.doc), 0);
            assert!(!view.doc.has_bookmarks());
            assert!(origin.notes.contains(&quill_formats::report::BOOKMARKS));
            type_indented(&mut view);
            let mut ask = Script {
                convert: Some(false),
                ..Script::default()
            };
            assert!(save_own(&mut view, &mut ask).is_err());
            let copy = dir.0.join("Copy.docx");
            assert!(save_to(&mut view, &copy, Consent::NotAsked, &mut ask).is_err());
            assert_eq!(ask.asked, 2);
            assert!(!copy.exists() && view.doc.is_modified());
            assert_eq!(view.path.as_ref(), Some(&path));
            assert_eq!(std::fs::read(&path).unwrap(), original);
        }
    }

    /// A crash, and then Save As: there is no other file to take the bookmarks from.
    /// The one from Word stays as it was.
    #[test]
    fn a_recovered_document_is_saved_with_its_bookmarks() {
        let dir = Folder::new("marked-recover");
        let original = marked();
        let path = dir.file("Word.docx", &original);
        let mut view = open_marked(&path);
        let i = view
            .doc
            .main
            .paras
            .iter()
            .position(|p| p.text == "AdaGrace")
            .unwrap();
        let slot = dir.0.join("7-1-Word.wrec");
        crate::recovery::save(Some(&slot), &view.doc, "Word", 1).unwrap();
        drop(view);
        let doc = quill_formats::load(&slot).unwrap();
        view = DocView::new(doc, "Word - Recovered".into());
        assert!(view.docx_origin.is_none() && view.path.is_none());
        view.set_selection(Selection::new(Position::new(i, 3), Position::new(i, 5)));
        view.type_text("L");
        let copy = dir.0.join("Copy.docx");
        let mut ask = Script::default();
        save_to(&mut view, &copy, Consent::NotAsked, &mut ask).unwrap();
        let marks = marks_in(&copy);
        let names: Vec<_> = marks.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["One", "Two", "Empty"]);
        assert_eq!((&*marks[0].1, &*marks[1].1), ("AdaL", "Lace"));
        // Its own later edits are in place, with the bookmarks beside them.
        let mut last = open_marked(&copy);
        assert!(last.doc.has_same_bookmarks(&view.doc));
        type_mark(&mut last);
        assert_eq!(save_own(&mut last, &mut ask), Ok(true));
        assert_eq!(marks_in(&copy), marks);
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }

    /// The value of the one field that Quill knows in `view`.
    fn value(view: &DocView) -> &str {
        let mut paras = view.doc.main.paras.iter();
        let found = paras.find_map(|p| p.controls.fields().next().map(|f| &p.text[f.start..f.end]));
        found.expect("a field")
    }

    /// Selects the value of the field in paragraph `i`.
    fn select_value(view: &mut DocView, i: usize) {
        let field = view.doc.main.paras[i].controls.fields().next().unwrap();
        let (from, to) = (Position::new(i, field.start), Position::new(i, field.end));
        view.set_selection(Selection::new(from, to));
    }

    /// All of a field that Quill knows can be typed over: that is saved in the
    /// file with no question, and all else of the file stays to the byte. Undo and
    /// Redo are saved too, and the file is the same form when it is opened again.
    #[test]
    fn a_known_field_that_is_typed_over_is_saved_in_place() {
        use quill_base::commands::Cmd::{Redo, Undo};
        let bytes = with_form(&foreign(), r#"<w:lock w:val="sdtLocked"/>"#);
        let dir = Folder::new("known-field");
        let path = dir.file("Word.docx", &bytes);
        let original = parts(&path);
        let with = |value: &str| {
            let mut want = original.clone();
            let main = want.get_mut("word/document.xml").unwrap();
            assert_eq!(main.matches(">Ada<").count(), 1);
            *main = main.replace(">Ada<", &format!(">{value}<"));
            want
        };
        let mut ask = Script::default();
        let mut clip = quill_view::docview::Clipboard::without_system();
        let mut view = open_form(&path);
        let i = form_of(&view);
        select_value(&mut view, i);
        for c in ["G", "r", "a", "c", "e"] {
            view.type_text(c);
        }
        assert_eq!(view.doc.main.paras[i].text, "BeforeGraceAfter");
        assert_eq!(value(&view), "Grace");
        assert_eq!(save_own(&mut view, &mut ask), Ok(true));
        assert_eq!(parts(&path), with("Grace"));
        view.exec(Undo, false, &mut clip);
        assert_eq!(value(&view), "Ada");
        assert_eq!(save_own(&mut view, &mut ask), Ok(true));
        assert_eq!(parts(&path), original);
        view.exec(Redo, false, &mut clip);
        assert_eq!(value(&view), "Grace");
        assert_eq!(save_own(&mut view, &mut ask), Ok(true));
        assert_eq!(parts(&path), with("Grace"));

        let mut again = open_form(&path);
        assert_eq!(again.doc.main, view.doc.main);
        select_value(&mut again, i);
        again.type_text("Ann");
        assert_eq!(save_own(&mut again, &mut ask), Ok(true));
        assert_eq!(parts(&path), with("Ann"));
        assert_eq!((ask.asked, ask.protected, ask.changed), (0, 0, 0));

        // Something else wrote the file: it stays, and so does the edit.
        again.type_text("a");
        let theirs = change_unseen(&path);
        assert!(save_own(&mut again, &mut ask).is_err());
        assert_eq!((ask.asked, ask.changed), (0, 1));
        assert_eq!(std::fs::read(&path).unwrap(), theirs);
        assert!(again.doc.is_modified());
        assert_eq!(value(&again), "Anna");
    }

    /// A value that Word has in three runs is typed over as one that it has in one,
    /// and the runs stay. In one that is locked nothing changes: not the selection,
    /// what Undo has, or the file.
    #[test]
    fn a_value_in_some_runs_is_typed_over_unless_it_is_locked() {
        use quill_base::commands::Cmd::{Backspace, Cut, Undo};
        let run = |n: usize, text: &str| {
            format!(r#"<w:r w:rsidR="00AA000{n}"><w:t xml:space="preserve">{text}</w:t></w:r>"#)
        };
        let runs = |texts: [&str; 3]| (0..3).map(|n| run(n, texts[n])).collect::<String>();
        let one = "<w:r><w:t>Ada</w:t></w:r>";
        let was = ["\u{c9}da ", "&amp; ", "Lin"];
        let lock = |name: &str| format!(r#"<w:lock w:val="{name}"/>"#);
        let two = lock("unlocked") + &lock("unlocked");
        for (props, is_open) in [
            (String::new(), true),
            (lock("unlocked"), true),
            (lock("sdtLocked"), true),
            (lock("contentLocked"), false),
            (lock("sdtContentLocked"), false),
            (two, false),
        ] {
            let bytes = with_form(&foreign(), &props);
            let bytes = with_main(&bytes, |main| main.replace(one, &runs(was)));
            let dir = Folder::new(&format!("some-runs-{}-{is_open}", props.len()));
            let path = dir.file("Word.docx", &bytes);
            let original = parts(&path);
            let mut view = open_form(&path);
            assert_eq!(value(&view), "\u{c9}da & Lin", "{props}");
            let i = view
                .doc
                .main
                .paras
                .iter()
                .position(|p| !p.controls.is_empty());
            select_value(&mut view, i.unwrap());
            let mut ask = Script::default();
            let mut clip = quill_view::docview::Clipboard::without_system();
            if !is_open {
                let there = view.sel;
                view.type_text("Grace");
                view.exec(Backspace, false, &mut clip);
                view.exec(Cut, false, &mut clip);
                assert_eq!(view.sel, there);
                assert_eq!(value(&view), "\u{c9}da & Lin");
                assert!(!view.doc.is_modified() && !view.can_undo());
                assert_eq!(save_own(&mut view, &mut ask), Ok(true));
                assert_eq!(std::fs::read(&path).unwrap(), bytes);
                continue;
            }
            view.type_text("Grace");
            assert_eq!(save_own(&mut view, &mut ask), Ok(true));
            let mut want = original.clone();
            let main = want.get_mut("word/document.xml").unwrap();
            *main = main.replace(&runs(was), &runs(["Grace", "", ""]));
            assert_eq!(parts(&path), want);
            assert_eq!(value(&open_form(&path)), "Grace");
            view.exec(Undo, false, &mut clip);
            assert_eq!(save_own(&mut view, &mut ask), Ok(true));
            assert_eq!(parts(&path), original);
            assert_eq!((ask.asked, ask.protected, ask.changed), (0, 0, 0));
        }
    }

    /// A field in a cell of a table is filled, emptied and saved as one in the text
    /// is. A change that the file cannot take leaves it as it was after Cancel, and
    /// one that another program changed is not written over.
    #[test]
    fn a_field_in_a_cell_is_saved_in_place() {
        use quill_base::commands::Cmd::{Backspace, Cut, Paste, Undo};
        let bytes = in_cell(&with_form(&foreign(), ""));
        let dir = Folder::new("form-in-cell");
        let path = dir.file("Word.docx", &bytes);
        let original = parts(&path);
        let with = |value: &str| {
            let mut want = original.clone();
            let main = want.get_mut("word/document.xml").unwrap();
            let own = "<w:sdtContent><w:r><w:t>Ada<";
            assert_eq!(main.matches(own).count(), 1);
            *main = main.replace(own, &own.replace("Ada", value));
            want
        };
        let mut ask = Script::default();
        let mut clip = quill_view::docview::Clipboard::without_system();
        let mut view = open_form(&path);
        let i = form_of(&view);
        assert!(view.doc.main.paras[i].pap.in_table);
        select_value(&mut view, i);
        view.type_text("Grace");
        assert_eq!(save_own(&mut view, &mut ask), Ok(true));
        assert_eq!(parts(&path), with("Grace"));
        // Cut leaves the empty field, and Paste fills it again.
        select_value(&mut view, i);
        view.exec(Cut, false, &mut clip);
        assert_eq!(value(&view), "");
        assert_eq!(save_own(&mut view, &mut ask), Ok(true));
        assert_eq!(value(&open_form(&path)), "");
        view.exec(Paste, false, &mut clip);
        assert_eq!(value(&view), "Grace");
        assert_eq!(save_own(&mut view, &mut ask), Ok(true));
        assert_eq!(parts(&path), with("Grace"));
        for _ in 0..3 {
            view.exec(Undo, false, &mut clip);
        }
        assert_eq!(save_own(&mut view, &mut ask), Ok(true));
        assert_eq!(parts(&path), original);
        // Both cells at once are refused, and so is the row.
        let was = view.doc.main.clone();
        view.set_selection(Selection::new(Position::new(i, 0), Position::new(i + 1, 3)));
        view.exec(Backspace, false, &mut clip);
        assert!(view.doc.main == was);
        assert_eq!((ask.asked, ask.protected, ask.changed), (0, 0, 0));
        // Cancel.
        select_value(&mut view, i);
        view.type_text("Lin");
        type_indented(&mut view);
        let on_disk = std::fs::read(&path).unwrap();
        ask.convert = Some(false);
        assert_ne!(save_own(&mut view, &mut ask), Ok(true));
        assert_eq!((ask.asked, value(&view)), (1, "Lin"));
        assert_eq!(std::fs::read(&path).unwrap(), on_disk);
        assert!(view.doc.is_modified());
        // Another program saved the file.
        let mut view = open_form(&path);
        let theirs = in_cell(&with_form(&foreign(), r#"<w:tag w:val="new"/>"#));
        std::fs::write(&path, &theirs).unwrap();
        select_value(&mut view, i);
        view.type_text("Lin");
        assert_ne!(save_own(&mut view, &mut ask), Ok(true));
        assert_eq!(value(&view), "Lin");
        assert_eq!(std::fs::read(&path).unwrap(), theirs);
    }

    /// Word's lock on the contents holds in a cell for all that a person can do.
    #[test]
    fn a_locked_field_in_a_cell_stays() {
        use quill_base::commands::Cmd::{Backspace, Cut, DeleteForward};
        let lock = r#"<w:lock w:val="sdtContentLocked"/>"#;
        let bytes = in_cell(&with_form(&foreign(), lock));
        let dir = Folder::new("locked-in-cell");
        let path = dir.file("Word.docx", &bytes);
        let mut view = open_form(&path);
        let i = form_of(&view);
        let mut clip = quill_view::docview::Clipboard::without_system();
        select_value(&mut view, i);
        let there = view.sel;
        view.type_text("Grace");
        for how in [Backspace, DeleteForward, Cut] {
            view.exec(how, false, &mut clip);
        }
        assert_eq!((value(&view), view.sel), ("Ada", there));
        assert!(!view.doc.is_modified() && !view.can_undo());
        assert_eq!(save_own(&mut view, &mut Script::default()), Ok(true));
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }

    /// A known field can be emptied with a key or with Cut and stays, however
    /// often the key is pressed, and what is typed next is in it.
    #[test]
    fn a_known_field_stays_when_it_is_emptied() {
        use quill_base::commands::Cmd::{Backspace, Cut, DeleteForward, Paste};
        let bytes = with_form(&foreign(), "");
        for how in [Backspace, DeleteForward, Cut] {
            let dir = Folder::new(&format!("emptied-{how:?}"));
            let path = dir.file("Word.docx", &bytes);
            let mut want = parts(&path);
            let mut view = open_form(&path);
            let i = form_of(&view);
            let mut clip = quill_view::docview::Clipboard::without_system();
            let mut ask = Script::default();
            select_value(&mut view, i);
            for _ in 0..3 {
                view.exec(how, false, &mut clip);
                assert_eq!(view.doc.main.paras[i].text, "BeforeAfter");
                assert_eq!(value(&view), "");
            }
            assert_eq!(save_own(&mut view, &mut ask), Ok(true), "{how:?}");
            let main = want.get_mut("word/document.xml").unwrap();
            *main = main.replace(">Ada<", "><");
            assert_eq!(parts(&path), want, "{how:?}");
            assert_eq!(value(&open_form(&path)), "");
            if how == Cut {
                view.exec(Paste, false, &mut clip);
            } else {
                view.type_text("Ada");
            }
            assert_eq!(value(&view), "Ada", "{how:?}");
            assert_eq!(save_own(&mut view, &mut ask), Ok(true), "{how:?}");
            assert_eq!(parts(&path), self::parts(&dir.file("Was.docx", &bytes)));
            assert_eq!((ask.asked, ask.protected, ask.changed), (0, 0, 0));
        }
    }

    /// An edit that another kind of file cannot hold is still asked about, and
    /// after Cancel the file and the edit are both there.
    #[test]
    fn a_known_field_is_kept_when_a_copy_is_offered() {
        let bytes = with_form(&foreign(), "");
        let dir = Folder::new("known-field-copy");
        let path = dir.file("Word.docx", &bytes);
        let mut view = open_form(&path);
        let i = form_of(&view);
        select_value(&mut view, i);
        view.type_text("Grace");
        type_indented(&mut view);
        let mut ask = Script {
            convert: Some(false),
            ..Script::default()
        };
        assert!(save_own(&mut view, &mut ask).is_err());
        assert_eq!(ask.asked, 1);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert!(view.doc.is_modified());
        assert_eq!(value(&view), "Grace");
        // A copy has the text, and the form is still in the file.
        ask.convert = Some(true);
        let copy = dir.0.join("Copy.docx");
        save_to(&mut view, &copy, Consent::Given, &mut ask).unwrap();
        assert_eq!(open(&copy).doc.main.paras[i].text, "BeforeGraceAfter");
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }

    /// A file from another program with a comment on a word in the middle of a
    /// paragraph.
    fn with_comment() -> Vec<u8> {
        const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
        const KIND: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";
        let noted = r#"<w:p><w:r><w:t xml:space="preserve">Before </w:t></w:r><w:commentRangeStart w:id="3"/><w:r><w:t>noted</w:t></w:r><w:commentRangeEnd w:id="3"/><w:r><w:commentReference w:id="3"/></w:r><w:r><w:t xml:space="preserve"> after</w:t></w:r></w:p>"#;
        let row = format!(r#"<Relationship Id="own" Type="{R}/comments" Target="comments.xml"/>"#);
        let kind = format!(
            r#"<Override PartName="/word/comments.xml" ContentType="{KIND}.comments+xml"/>"#
        );
        let bytes = foreign();
        let zip = zip::Archive::open(&bytes).unwrap();
        let mut out = zip::Writer::new(0);
        for name in zip.names() {
            let text = String::from_utf8(zip.read(name).unwrap().unwrap());
            let (end, more) = match name {
                "word/document.xml" => ("<w:sectPr", noted),
                "word/_rels/document.xml.rels" => ("</Relationships>", &*row),
                "[Content_Types].xml" => ("</Types>", &*kind),
                _ => {
                    out.add(name, &zip.read(name).unwrap().unwrap());
                    continue;
                }
            };
            let text = text.unwrap();
            assert_eq!(text.matches(end).count(), 1, "{name}");
            out.add(name, text.replace(end, &format!("{more}{end}")).as_bytes());
        }
        let comments = format!(
            r#"<w:comments xmlns:w="{W}"><w:comment w:id="3" w:author="Jane" w:initials="J"><w:p><w:r><w:t>Is it?</w:t></w:r></w:p></w:comment></w:comments>"#
        );
        out.add("word/comments.xml", comments.as_bytes());
        out.finish()
    }

    /// Words are typed on both sides of a comment and saved in the file, saved
    /// again after Undo, and refused right beside the comment.
    #[test]
    fn typing_beside_a_comment_is_saved_in_place() {
        use quill_base::commands::Cmd::Undo;
        let bytes = with_comment();
        for external_change in [false, true] {
            let dir = Folder::new(&format!("comment-{external_change}"));
            let path = dir.file("Word.docx", &bytes);
            let original = parts(&path);
            let mut view = open(&path);
            let mut paras = view.doc.main.paras.iter();
            let para = paras.position(|p| p.text.starts_with("Before")).unwrap();
            let text = view.doc.main.paras[para].text.clone();
            let type_at = |view: &mut DocView, at: usize| {
                view.set_selection(Selection::caret(Position::new(para, at)));
                view.type_text("!");
            };
            let mut ask = Script::default();
            type_at(&mut view, text.len() - 2);
            type_at(&mut view, 3);
            if external_change {
                let theirs = change_unseen(&path);
                assert!(save_own(&mut view, &mut ask).is_err());
                assert_eq!((ask.asked, ask.changed), (0, 1));
                assert_eq!(std::fs::read(&path).unwrap(), theirs);
                assert!(view.doc.is_modified());
                continue;
            }
            assert_eq!(save_own(&mut view, &mut ask), Ok(true));
            assert_eq!((ask.asked, ask.protected, ask.changed), (0, 0, 0));
            let mut want = original.clone();
            let main = want.get_mut("word/document.xml").unwrap();
            let xml = main.replace(">Before <", ">Bef!ore <");
            *main = xml.replace("> after<", "> aft!er<");
            assert_eq!(parts(&path), want);
            assert_eq!(open(&path).doc.main, view.doc.main);

            let mut clip = quill_view::docview::Clipboard::without_system();
            view.exec(Undo, false, &mut clip);
            view.exec(Undo, false, &mut clip);
            assert_eq!(save_own(&mut view, &mut ask), Ok(true));
            assert_eq!(parts(&path), original);

            // It could be meant for the words of the comment: Quill asks, and
            // nothing is written.
            ask.convert = Some(false);
            type_at(&mut view, "Before ".len());
            assert!(save_own(&mut view, &mut ask).is_err());
            assert_eq!(ask.asked, 1);
            assert_eq!(parts(&path), original);
            assert!(view.doc.is_modified());
        }
    }

    /// Another color, or other words, is more than an address: the question
    /// about a copy comes, and the file stays. So does one that another
    /// program changed.
    #[test]
    fn a_link_that_cannot_be_changed_in_place_leaves_the_file() {
        let new = "https://example.org/new";
        let dir = Folder::new("relink-refused");
        let bytes = with_links("https://example.org/old");
        type More = fn(&mut quill_widgets::dialog::Dialog);
        let more: [(More, &str); 2] = [
            (|dialog| dialog.set_field("text", "Other"), new),
            (|_| {}, "example.org"),
        ];
        for (more, url) in more {
            let path = dir.file("Word.docx", &bytes);
            let mut view = open(&path);
            let mut ask = Script {
                convert: Some(false),
                ..Script::default()
            };
            edit_link(&mut view, 2, url, more);
            assert!(save_own(&mut view, &mut ask).is_err());
            assert_eq!((ask.asked, ask.changed), (1, 0));
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
            assert!(view.doc.is_modified());
        }
        let path = dir.file("Word.docx", &bytes);
        let mut view = open(&path);
        edit_link(&mut view, 2, new, |_| {});
        let theirs = change_unseen(&path);
        let mut ask = Script::default();
        assert!(save_own(&mut view, &mut ask).is_err());
        assert_eq!((ask.asked, ask.changed), (0, 1));
        assert_eq!(std::fs::read(&path).unwrap(), theirs);
        assert!(view.doc.is_modified());
    }

    /// The same window saves, goes back past the save and saves, and goes
    /// forward and saves. Each time the file is just what it was then.
    #[test]
    fn undo_past_a_save_brings_a_deleted_citation_back() {
        use quill_base::commands::Cmd::{Redo, Undo};
        let alike = [word_field(7, "Smith"), word_field(8, "Smith")];
        let dir = Folder::new("cite-undo");
        let path = dir.file("Word.docx", &with_fields(&alike.concat(), &alike[0]));
        let original = parts(&path);
        let mut state = crate::app::WinState::new(open(&path));
        let mut ask = Script::default();
        let mut clip = quill_view::docview::Clipboard::without_system();
        delete_citation(&mut state, 0);
        assert_eq!(save_own(&mut state.view, &mut ask), Ok(true));
        let deleted = but(&original, (FOOT, &alike[0], ""));
        assert_eq!(parts(&path), deleted);
        type_in_note(&mut state);
        assert_eq!(save_own(&mut state.view, &mut ask), Ok(true));
        let typed = but(&deleted, (FOOT, "Same", "Same!"));
        assert_eq!(parts(&path), typed);
        for (command, count, expected) in [
            (Undo, 2, &original),
            (Redo, 1, &deleted),
            (Redo, 1, &typed),
            (Undo, 1, &deleted),
            (Undo, 1, &original),
        ] {
            for _ in 0..count {
                state.view.exec(command, false, &mut clip);
            }
            assert_eq!(save_own(&mut state.view, &mut ask), Ok(true));
            assert_eq!(parts(&path), *expected);
            assert!(!state.view.doc.is_modified());
        }
        assert_eq!((ask.asked, ask.protected, ask.changed), (0, 0, 0));
    }

    /// A locked field stays in the file: nothing is written, and Undo brings
    /// the document back to what the file has. A file that another program
    /// changed is left alone, and the edit can go in another.
    #[test]
    fn a_citation_that_cannot_go_leaves_the_file_as_it_was() {
        use quill_base::commands::Cmd::Undo;
        let begin = r#"w:fldCharType="begin""#;
        let locked =
            word_field(7, "Smith").replace(begin, r#"w:fldCharType="begin" w:fldLock="1""#);
        let dir = Folder::new("cite-stays");
        let bytes = with_fields(&locked, &word_field(8, "Smith"));
        let path = dir.file("Word.docx", &bytes);
        let mut state = crate::app::WinState::new(open(&path));
        delete_citation(&mut state, 0);
        let mut ask = Script {
            convert: Some(false),
            ..Script::default()
        };
        assert!(save_own(&mut state.view, &mut ask).is_err());
        assert_eq!(ask.asked, 1);
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert!(state.view.doc.is_modified());
        let mut clip = quill_view::docview::Clipboard::without_system();
        state.view.exec(Undo, false, &mut clip);
        assert_eq!(cited(&state.view.doc, StoryId::Notes), ["Theirs"; 2]);
        assert!(!state.view.doc.is_modified());

        // The other one can go, but the file is no longer what was opened.
        delete_citation(&mut state, 1);
        let theirs = change_unseen(&path);
        assert!(save_own(&mut state.view, &mut ask).is_err());
        assert_eq!((ask.asked, ask.changed), (1, 1));
        assert_eq!(std::fs::read(&path).unwrap(), theirs);
        let copy = dir.0.join("Copy.docx");
        save_to(&mut state.view, &copy, Consent::NotAsked, &mut ask).unwrap();
        let original = parts(&dir.file("Again.docx", &bytes));
        assert_eq!(
            parts(&copy),
            but(&original, (END, &word_field(8, "Smith"), ""))
        );
        assert_eq!(ask.asked, 1);
    }

    /// Text with references to notes is pasted in a pane without them: they
    /// named no note there, and in the notes they ended one too early.
    #[test]
    fn references_to_notes_stay_out_of_panes() {
        use quill_base::commands::Cmd::{Copy, Paste, SelectAll};
        for story in [StoryId::Notes, StoryId::Header] {
            let dir = Folder::new("references");
            let path = dir.file("Word.docx", &with_notes());
            let mut state = crate::app::WinState::new(open(&path));
            let mut clip = quill_view::docview::Clipboard::without_system();
            state.view.exec(SelectAll, false, &mut clip);
            state.view.exec(Copy, false, &mut clip);
            let before = note_texts(&state.view.doc);
            state.open_pane(story);
            let end = Position::new(0, state.view.doc.main.paras[0].len());
            state.view.set_selection(Selection::caret(end));
            state.view.exec(Paste, false, &mut clip);
            state.close_pane();
            let doc = &state.view.doc;
            let marks = quill_core::notes::note_ids(&doc.notes.paras);
            assert_eq!(marks, quill_core::notes::note_ids(&doc.main.paras));
            assert_eq!(quill_core::notes::note_ids(&doc.headers[0].paras), []);
            let notes = note_texts(doc);
            assert_eq!(notes[1], before[1]);
            match story {
                StoryId::Notes => assert_eq!(notes[0], [" SameFirst", "See", "See"]),
                _ => assert_eq!(notes, before),
            }
        }
    }

    /// A citation copied in a note and pasted in another is a citation too.
    #[test]
    fn a_citation_moves_between_notes() {
        use quill_base::commands::Cmd::{Cut, Paste};
        let dir = Folder::new("cite-moves");
        let path = dir.file("Word.docx", &with_notes());
        let mut state = crate::app::WinState::new(open(&path));
        let mut clip = quill_view::docview::Clipboard::without_system();
        copy_all(&citing("Smith", "Theirs"), &mut clip);
        for again in [false, true] {
            state.open_pane(StoryId::Notes);
            let note = usize::from(again);
            let end = Position::new(note, state.view.doc.main.paras[note].len());
            state.view.set_selection(Selection::caret(end));
            state.view.exec(Paste, false, &mut clip);
            if !again {
                let mark = quill_core::para::chars::CITATION.len_utf8();
                let is = state.view.doc.main.paras[0].len();
                let mark = Selection::new(Position::new(0, is - mark), Position::new(0, is));
                state.view.set_selection(mark);
                state.view.exec(Cut, false, &mut clip);
            }
            state.close_pane();
            let count = usize::from(again);
            assert_eq!(cited(&state.view.doc, StoryId::Notes).len(), count);
        }
        assert_eq!(cited(&state.view.doc, StoryId::Notes), ["Theirs"]);
        assert_eq!(state.view.doc.sources.len(), 1);
    }

    /// Headers, footers and comments hold no citations: there it is the text
    /// it showed, also when a source is missing.
    #[test]
    fn a_citation_pasted_where_none_can_be_is_its_text() {
        use quill_base::commands::Cmd::{Paste, Undo};
        for story in [StoryId::Header, StoryId::Footer, StoryId::Annotations] {
            for missing in [false, true] {
                let dir = Folder::new("cite-as-text");
                let path = dir.file("Word.docx", &with_notes());
                let mut state = crate::app::WinState::new(open(&path));
                let mut clip = quill_view::docview::Clipboard::without_system();
                let mut from = citing("Smith", "Theirs");
                if missing {
                    from.sources.clear();
                }
                copy_all(&from, &mut clip);
                if story == StoryId::Annotations {
                    let at = Position::new(0, 0);
                    let info = Default::default();
                    let id = state
                        .view
                        .doc
                        .insert_annotation(at, Default::default(), info);
                    state.open_note_in(story, id);
                } else {
                    state.open_pane(story);
                }
                let was = state.view.doc.main.clone();
                state.view.exec(Paste, false, &mut clip);
                state.sync_pane();
                state.view.exec(Undo, false, &mut clip);
                assert_eq!(state.view.doc.main, was);
                state
                    .view
                    .exec(quill_base::commands::Cmd::Redo, false, &mut clip);
                state.close_pane();
                let doc = &state.view.doc;
                let text: String = doc.story(story).paras.iter().map(|p| &*p.text).collect();
                assert!(!text.contains(quill_core::para::chars::CITATION));
                let shown = if missing { "See(Smith?)" } else { "2025" };
                assert!(text.contains(shown), "{story:?}: {text}");
                assert!(doc.sources.is_empty() && doc.citations.is_empty());
            }
        }
    }

    /// A visit to the pane, taken back and brought again in the window, over
    /// a save on each side: the file has the very parts it had each time.
    #[test]
    fn a_visit_to_a_pane_is_undone_in_the_file() {
        use quill_base::commands::Cmd::{Redo, Undo};
        let dir = Folder::new("visit");
        let path = dir.file("Word.docx", &with_notes());
        let mut state = crate::app::WinState::new(open(&path));
        let mut ask = Script::default();
        let mut clip = quill_view::docview::Clipboard::without_system();
        let mut files = vec![parts(&path)];
        for (note, story) in [(0, StoryId::Notes), (1, StoryId::Notes)] {
            state.open_pane(story);
            let end = Position::new(note, state.view.doc.main.paras[note].len());
            state.view.set_selection(Selection::caret(end));
            state.view.type_text("abc");
            state.close_pane();
            assert_eq!(save_own(&mut state.view, &mut ask), Ok(true));
            files.push(parts(&path));
        }
        assert!(files[0] != files[1] && files[1] != files[2]);
        for (cmd, file) in [(Undo, 1), (Undo, 0), (Redo, 1), (Redo, 2), (Undo, 1)] {
            state.view.exec(cmd, false, &mut clip);
            assert!(state.view.doc.is_modified());
            assert_eq!(save_own(&mut state.view, &mut ask), Ok(true));
            assert!(parts(&path) == files[file], "{cmd:?} {file}");
            assert!(!state.view.doc.is_modified());
        }
        assert_eq!((ask.asked, ask.changed), (0, 0));
    }

    /// With a pasted citation the visit takes its source along.
    #[test]
    fn undo_of_a_visit_takes_back_a_citation_and_its_source() {
        use quill_base::commands::Cmd::{Paste, Redo, Undo};
        let dir = Folder::new("visit-cites");
        let path = dir.file("Word.docx", &with_notes());
        let mut state = crate::app::WinState::new(open(&path));
        let mut clip = quill_view::docview::Clipboard::without_system();
        copy_all(&citing("Smith", "Theirs"), &mut clip);
        state.open_pane(StoryId::Notes);
        state.view.exec(Paste, false, &mut clip);
        state.close_pane();
        for _ in 0..2 {
            assert_eq!(cited(&state.view.doc, StoryId::Notes), ["Theirs"]);
            state.view.exec(Undo, false, &mut clip);
            let doc = &state.view.doc;
            assert!(doc.sources.is_empty() && doc.citations.is_empty());
            assert!(!doc.is_modified() && !state.view.can_undo());
            state.view.exec(Redo, false, &mut clip);
        }
    }

    /// A note's edit waits, like any other, while the file is another
    /// program's or cannot be written, and is saved when it can be.
    #[cfg(unix)]
    #[test]
    fn a_note_that_could_not_be_saved_can_be_later() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Folder::new("note-later");
        let bytes = with_notes();
        let path = dir.file("Word.docx", &bytes);
        let mut state = crate::app::WinState::new(open(&path));
        state.open_pane(StoryId::Notes);
        let end = state.view.doc.main.paras[0].len();
        let end = Selection::caret(Position::new(0, end));
        state.view.set_selection(end);
        state.view.type_text("!");
        state.close_pane();
        let mut ask = Script::default();

        let theirs = change_unseen(&path);
        let stopped = save_own(&mut state.view, &mut ask);
        assert_eq!((stopped, ask.changed), (Err(SaveStop::Cancelled), 1));
        assert_eq!(std::fs::read(&path).unwrap(), theirs);
        std::fs::write(&path, &bytes).unwrap();

        let allow = |mode| {
            std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        allow(0o500);
        let failed = save_own(&mut state.view, &mut ask);
        allow(0o700);
        assert_eq!(failed, Ok(false));
        assert_eq!(std::fs::read(&path).unwrap(), bytes);

        assert!(state.view.doc.is_modified());
        assert_eq!(save_own(&mut state.view, &mut ask), Ok(true));
        assert!(parts(&path)["word/footnotes.xml"].contains("> Same!<"));
        assert_eq!((ask.asked, ask.protected, ask.changed), (0, 0, 1));
    }

    /// A new note has no place in the file. Then nothing of the save is
    /// written, not even what could be, and Cancel keeps it all to be saved.
    #[test]
    fn a_new_note_is_held_back_with_the_rest() {
        let dir = Folder::new("new-note");
        let bytes = with_notes();
        let path = dir.file("Word.docx", &bytes);
        let mut view = open(&path);
        type_mark(&mut view);
        view.set_selection(Selection::caret(Position::new(0, 2)));
        let _ = view.insert_footnote(None);
        let mut ask = Script {
            convert: Some(false),
            ..Script::default()
        };
        assert_eq!(save_own(&mut view, &mut ask), Err(SaveStop::Cancelled));
        assert_eq!(ask.asked, 1);
        assert!(view.doc.is_modified());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        // Without the note the rest is saved.
        let mut clip = quill_view::docview::Clipboard::without_system();
        view.exec(quill_base::commands::Cmd::Undo, false, &mut clip);
        assert_eq!(save_own(&mut view, &mut ask), Ok(true));
        assert_eq!(text(&path), "First!");
        assert_eq!(ask.asked, 1);
    }

    #[test]
    fn edits_with_track_changes_on_are_saved_in_place() {
        let dir = Folder::new("tracked");
        let bytes = foreign();
        let path = dir.file("Word.docx", &bytes);
        let part = |name: &str| {
            let bytes = std::fs::read(&path).unwrap();
            let part = zip::Archive::open(&bytes).unwrap().read(name);
            String::from_utf8(part.unwrap().unwrap()).unwrap()
        };
        let before = part("word/document.xml");
        let (mut view, mut ask) = (open(&path), Script::default());
        let text = view.doc.main.paras[0].text.clone();
        let mut clip = quill_view::docview::Clipboard::without_system();
        view.exec(quill_base::commands::Cmd::TrackChanges, false, &mut clip);
        view.set_selection(Selection::new(Position::new(0, 0), Position::new(0, 2)));
        view.type_text("New");
        assert_eq!(save_own(&mut view, &mut ask), Ok(true));
        let xml = part("word/document.xml");
        assert!(
            xml.contains("<w:ins ") && xml.contains("<w:delText"),
            "{xml}"
        );
        assert!(part("word/settings.xml").contains("<w:trackRevisions/>"));
        let mut back = quill_formats::load(&path).unwrap();
        assert_eq!(back.main.paras[0].text.len(), text.len() + 3);
        let end = Position::new(0, back.main.paras[0].text.len());
        back.reject_changes(StoryId::Main, Position::new(0, 0), end);
        assert_eq!(back.main.paras[0].text, text);
        // Undo past the save, and the file says what it did.
        while view.can_undo() {
            view.exec(quill_base::commands::Cmd::Undo, false, &mut clip);
        }
        assert_eq!(save_own(&mut view, &mut ask), Ok(true));
        assert_eq!(part("word/document.xml"), before);
        assert_eq!(ask.asked, 0);
    }

    /// Exporting to another format says nothing about a converted .docx, so
    /// a later one still keeps everything or asks.
    #[test]
    fn a_save_in_another_format_does_not_let_a_docx_lose_anything() {
        let dir = Folder::new("exported");
        let bytes = foreign();
        let path = dir.file("Word.docx", &bytes);
        let mut view = open(&path);
        type_mark(&mut view);
        let mut ask = Script::default();
        let rich = dir.0.join("Word.rtf");
        save_to(&mut view, &rich, Consent::NotAsked, &mut ask).unwrap();
        assert!(!view.doc.is_modified());
        let copy = dir.0.join("Copy.docx");
        save_to(&mut view, &copy, Consent::NotAsked, &mut ask).unwrap();
        assert_eq!(text(&copy), "First!");
        assert_eq!(
            other_parts(&std::fs::read(&copy).unwrap()),
            other_parts(&bytes)
        );
        save_to(&mut view, &rich, Consent::NotAsked, &mut ask).unwrap();
        type_indented(&mut view);
        ask.convert = Some(false);
        let other = dir.0.join("Other.docx");
        assert!(save_to(&mut view, &other, Consent::NotAsked, &mut ask).is_err());
        assert_eq!(ask.asked, 1);
        assert!(!other.exists());
    }

    #[test]
    fn the_question_lists_what_was_left_out_and_shortens_a_long_list() {
        let (message, detail) = convert_question("Word.docx", &[]);
        assert!(message.contains("Word.docx"));
        assert!(!detail.contains("When the file was opened"));
        let (_, detail) = convert_question("Word.docx", &["Note."; 9]);
        assert_eq!(detail.matches("\n- Note.").count(), 6);
        assert!(detail.contains("- and 3 more"));
    }
}
