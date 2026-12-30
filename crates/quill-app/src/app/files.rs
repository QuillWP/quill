//! Opening, saving, backup creation, and close confirmation.

use super::doc_windows::{file_name, strip_ext};
use super::docx_guard::{self, Consent};
use super::{App, alert, warn};
use crate::build_info::{APP_NAME, app_text};
use crate::format_dialogs::Which;
use quill_base::commands::Cmd;
use quill_core::Selection;
use quill_formats::Format;
use quill_formats::save_warning::{
    ODT_HEADERS, RTF_CITATIONS, docx_word_rewrite_losses, save_format_warning,
};
use quill_view::docview::DocView;
use std::path::Path;
use std::path::PathBuf;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event_loop::ActiveEventLoop;
use winit::window::WindowId;

/// What a document lost or changed as it opened, to tell the person.
pub(super) struct OpenWarning {
    path: PathBuf,
    message: String,
    detail: String,
    /// Each missing font and the font shown in its place.
    missing: Vec<(String, String)>,
}

/// After going on with missing fonts: where to deal with them later, until
/// the person says not to show this. It needs the Mac's checkbox.
fn font_reminder() {
    #[cfg(target_os = "macos")]
    if quill_base::settings::shows(quill_base::settings::Warning::MissingFontReminder)
        && quill_widgets::mac_alert::remind(
            "You can deal with missing fonts at any time.",
            "Edit > Missing Fonts > Highlight Missing Fonts marks the text they affect, and \
             Replace Missing Fonts in the same menu chooses installed fonts for them.",
            "Don't show this reminder again",
        )
    {
        quill_base::settings::suppress(quill_base::settings::Warning::MissingFontReminder);
    }
}

/// A Markdown file names pictures outside its own folder. They stay out
/// unless the person says to load them, and Don't Load is the default
/// button so a stray Return loads nothing. Show Paths lists the files and
/// comes back to the question.
fn ask_to_load_outside_pictures(name: &str, pictures: &[PathBuf]) -> bool {
    const SHOWN: usize = 15;
    let count = pictures.len();
    let what = if count == 1 {
        "1 picture outside its folder".to_string()
    } else {
        format!("{count} pictures outside its folder")
    };
    loop {
        let answer = super::message_box(
            rfd::MessageLevel::Warning,
            APP_NAME,
            format!(
                "\u{201c}{name}\u{201d} links to {what}.\n\nLoading a picture copies it \
                 into the document, and it is included when you save or share the document. \
                 Load them only if you trust this file."
            ),
            rfd::MessageButtons::YesNoCancelCustom(
                "Don't Load".into(),
                "Show Paths".into(),
                "Load Pictures".into(),
            ),
        );
        match answer {
            rfd::MessageDialogResult::Custom(label) if label == "Load Pictures" => return true,
            rfd::MessageDialogResult::Custom(label) if label == "Show Paths" => {
                super::message_box(
                    rfd::MessageLevel::Info,
                    APP_NAME,
                    format!(
                        "Pictures outside the folder:\n\n{}",
                        path_list(pictures, SHOWN)
                    ),
                    rfd::MessageButtons::Ok,
                );
            }
            _ => return false,
        }
    }
}

/// The first `shown` of `paths`, one to a line, then how many more.
fn path_list(paths: &[PathBuf], shown: usize) -> String {
    let mut list = paths
        .iter()
        .take(shown)
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join("\n");
    if paths.len() > shown {
        list.push_str(&format!("\n{} more.", paths.len() - shown));
    }
    list
}

/// The features of `lost` as lines of a warning.
fn bullet_list(lost: &[&str]) -> String {
    lost.iter()
        .map(|l| format!("- {l}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether two paths name one file, however each was written.
pub(super) fn same_file(a: &Path, b: &Path) -> bool {
    a == b
        || match (quill_core::real_path(a), quill_core::real_path(b)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
}

/// Read the document at `path` for opening, asking about plain text and
/// pictures where needed. None when it cannot be opened or the person
/// declines.
fn load_for_open(
    path: &Path,
) -> Option<(quill_core::Document, quill_formats::report::ImportReport)> {
    let rtf = quill_base::settings::with(|s| s.interpret_rtf);
    quill_base::ev!("reading {path:?}");
    let opening = quill_formats::Opening {
        interpret_rtf: rtf,
        reads_fields: reads_fields(),
        reads_bookmarks: reads_bookmarks(),
        ..quill_formats::Opening::default()
    };
    let (mut doc, mut report) = match quill_formats::load_as(path, opening) {
        Ok(d) => d,
        // A file named as a document that holds plain text can
        // still be read, as text.
        Err(quill_formats::LoadError::PlainTextInstead(ref message))
            if crate::app::ask(
                &format!("Open \u{201c}{}\u{201d} as plain text?", file_name(path)),
                message,
                "Open as Text",
            ) =>
        {
            match quill_formats::load_as_text(path) {
                Ok(doc) => {
                    let mut report = quill_formats::report::ImportReport::default();
                    report.no_page = true;
                    report.source = Some(Format::Text);
                    (doc, report)
                }
                Err(e) => {
                    alert(
                        &format!(
                            "{APP_NAME} could not open \u{201c}{}\u{201d}.",
                            file_name(path)
                        ),
                        &e.to_string(),
                    );
                    return None;
                }
            }
        }
        Err(e) => {
            alert(
                &format!(
                    "{APP_NAME} could not open \u{201c}{}\u{201d}.",
                    file_name(path)
                ),
                &e.to_string(),
            );
            return None;
        }
    };
    quill_base::ev!("read with notes: {:?}", report.notes());
    // In the App Sandbox the pictures beside a Markdown file need the
    // person's leave for their folder, asked for once.
    let retry = |trust| {
        retry_markdown(path, rtf, trust, |detail| {
            alert("Could not reopen the document.", detail)
        })
    };
    if report
        .notes()
        .contains(&quill_formats::report::MARKDOWN_PICTURES)
        && Format::from_path(path) == Some(Format::Markdown)
        && crate::folder_access::ask_for_folder_of(path, "show the pictures of")
    {
        (doc, report) = retry(false)?;
    }
    if !report.outside_pictures.is_empty()
        && ask_to_load_outside_pictures(&file_name(path), &report.outside_pictures)
    {
        (doc, report) = retry(true)?;
    }
    Some((doc, report))
}

/// Whether the fields of a form in a .docx stay fields. Not for everyone yet.
/// For a test, start Quill with `QUILL_FORM_FIELDS=1`.
pub fn reads_fields() -> bool {
    std::env::var_os("QUILL_FORM_FIELDS").is_some_and(|value| value == "1")
}

/// Whether the bookmarks of a .docx stay in the text. Not for everyone yet. For a
/// test, start Quill with `QUILL_BOOKMARKS=1`.
pub fn reads_bookmarks() -> bool {
    std::env::var_os("QUILL_BOOKMARKS").is_some_and(|value| value == "1")
}

/// A grant can take long enough for the document to disappear or change.
/// Never attach the new file's disk stamp to the earlier read.
fn retry_markdown(
    path: &Path,
    rtf: bool,
    trust: bool,
    report_error: impl FnOnce(&str),
) -> Option<(quill_core::Document, quill_formats::report::ImportReport)> {
    quill_formats::load_reported_trusting(path, rtf, trust)
        .map_err(|e| report_error(&e.to_string()))
        .ok()
}

impl App {
    /// Open documents in new windows. An untouched Untitled window is reused,
    /// and a document already open comes to the front instead of opening
    /// again: two windows on one file would overwrite each other's saves.
    pub(super) fn open_files(&mut self, el: &ActiveEventLoop, paths: &[PathBuf]) {
        self.open_documents(el, paths, false);
    }

    /// Open recent document `index`. One that is no longer there gets an
    /// offer to take it off the list instead of a bare "not found".
    pub(super) fn open_recent(&mut self, el: &ActiveEventLoop, index: usize) {
        let Some(path) = self.recent.get(index).cloned() else {
            return;
        };
        if path.exists() {
            self.open_files(el, &[path]);
            return;
        }
        if crate::app::ask(
            &format!("\u{201c}{}\u{201d} could not be found.", file_name(&path)),
            &format!(
                "It may have been moved, renamed or deleted. It was in \u{201c}{}\u{201d}.",
                path.parent().unwrap_or(&path).display()
            ),
            "Remove from Recent",
        ) {
            crate::recent::remove(&mut self.recent, index);
            self.sync_menus();
            self.startup_list_changed();
        }
    }

    /// Open documents, each as a new Untitled copy when `as_template` is set
    /// or the file is a template.
    fn open_documents(&mut self, el: &ActiveEventLoop, paths: &[PathBuf], as_template: bool) {
        quill_base::ev!("open files: {paths:?} (as template: {as_template})");
        for path in paths {
            let open = self.windows.iter().find(|(_, w)| {
                let here = w.st.main_view().path.as_deref();
                here.is_some_and(|here| same_file(here, path))
            });
            if let Some((_, w)) = open.filter(|_| !as_template) {
                w.window.focus_window();
                crate::recent::note(&mut self.recent, path);
                continue;
            }
            let Some((mut doc, report)) = load_for_open(path) else {
                continue;
            };
            // A copy belongs to no file, and is an ordinary document: saving
            // it asks for a new name, as for a new document.
            let copy = as_template
                || doc.props.template
                || Format::from_path(path) == Some(Format::Template);
            doc.props.template = false;
            if report.no_page {
                quill_base::settings::with(|s| doc.props.take_paper(&s.document));
            }
            quill_base::image::prepare_document_previews(&mut doc);
            self.ensure_fonts();
            quill_view::font_names::prepare_opened_document(
                &mut doc,
                report.source.or_else(|| Format::from_path(path)),
            );
            let missing = self
                .fonts
                .as_ref()
                .map(|fonts| missing_fonts(&doc, fonts))
                .unwrap_or_default();
            #[cfg(debug_assertions)]
            if let Some(log) = std::env::var_os("QUILL_OPEN_LOG") {
                use std::io::Write as _;
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(log)
                {
                    let _ = writeln!(f, "{}", path.display());
                }
            }
            let Some(i) = self.place_open_window(el, path, doc, copy) else {
                continue;
            };
            // Laying the document out now finds tables too wide for their
            // columns; the window's first drawing reuses the layout.
            let mut wide = Vec::new();
            if let Some((_, w)) = self.windows.get_mut(i) {
                let v = w.st.main_view_mut();
                docx_guard::remember_origin(v, path, &report);
                if !copy {
                    v.path = Some(path.clone());
                    v.opened_as = report.source;
                    v.disk_stamp = disk_stamp(path);
                }
                quill_base::ev!("opened as {:?}, saved to {:?}", v.title, v.path);
                if let Some(fonts) = self.fonts.as_mut() {
                    v.update_layout(fonts);
                    wide = v.wide_table_pages();
                }
            }
            crate::recent::note(&mut self.recent, path);
            let accepted = quill_base::settings::with(|s| {
                let this = s.accepted_fonts.iter().find(|(p, _)| same_file(p, path));
                this.map_or(Vec::new(), |(_, fonts)| fonts.clone())
            });
            let missing: Vec<_> = missing
                .into_iter()
                .filter(|(font, _)| !accepted.iter().any(|a| a.eq_ignore_ascii_case(font)))
                .collect();
            if let Some(detail) = open_warning(&report, &missing, &wide) {
                let message = if report.is_empty() && missing.is_empty() {
                    format!("\u{201c}{}\u{201d} may not look right.", file_name(path))
                } else {
                    format!(
                        "{APP_NAME} opened \u{201c}{}\u{201d} with some changes.",
                        file_name(path)
                    )
                };
                if let Some(window) = self.windows.get(i).map(|(id, _)| *id) {
                    let warning = OpenWarning {
                        path: path.clone(),
                        message,
                        detail,
                        missing,
                    };
                    // On Windows a box asked before the window has drawn
                    // leaves it blank behind the box, so it waits for the
                    // window's first drawing (`show_open_warnings`).
                    #[cfg(windows)]
                    self.open_warnings.push((window, warning));
                    #[cfg(not(windows))]
                    self.show_open_warning(window, warning);
                }
            }
        }
    }

    /// Put the opened document into an empty Untitled window, or a new
    /// window, and return that window's index.
    fn place_open_window(
        &mut self,
        el: &ActiveEventLoop,
        path: &Path,
        doc: quill_core::Document,
        copy: bool,
    ) -> Option<usize> {
        let reuse = self.windows.iter().position(|(_, w)| {
            let v = w.st.main_view();
            w.group == 0
                && v.path.is_none()
                && !v.doc.is_modified()
                && v.doc.main.paras.len() == 1
                && v.doc.main.paras[0].text.is_empty()
        });
        let place = self.saved_place(el, &doc, reuse);
        match reuse {
            Some(i) => {
                let w = &mut self.windows[i].1;
                // A copy takes the Untitled window's own name.
                let title = if copy {
                    w.st.main_view().title.clone()
                } else {
                    file_name(path)
                };
                w.st.close_pane();
                w.st.view = DocView::new(doc, title.clone());
                w.st.view.open_in_its_view();
                w.st.open_at_saved_zoom();
                if let Some([x, y, width, height]) = place {
                    let _ = w.window.request_inner_size(LogicalSize::new(width, height));
                    w.window.set_outer_position(LogicalPosition::new(x, y));
                }
                w.window.set_title(&title);
                w.window.request_redraw();
                Some(i)
            }
            None => {
                let title = (!copy).then(|| file_name(path));
                self.new_window(el, doc, title)
            }
        }
    }

    /// Show the warnings put off for `window` until it had drawn.
    #[cfg(windows)]
    pub(super) fn show_open_warnings(&mut self, window: WindowId) {
        if !self.open_warnings.iter().any(|(w, _)| *w == window) {
            return;
        }
        let (now, later) = std::mem::take(&mut self.open_warnings)
            .into_iter()
            .partition(|(w, _)| *w == window);
        self.open_warnings = later;
        for (_, warning) in now {
            self.show_open_warning(window, warning);
        }
    }

    /// Say what changed in a document as it opened, offering to keep or
    /// replace its missing fonts when there are any.
    fn show_open_warning(&mut self, window: WindowId, warning: OpenWarning) {
        let OpenWarning {
            path,
            message,
            detail,
            missing,
        } = warning;
        if missing.is_empty() {
            warn(&message, &detail);
        } else {
            self.ask_about_fonts(window, &path, &message, &detail, &missing);
        }
    }

    /// The warning for a document with missing fonts, which offers to keep
    /// them, so it does not come up each time, or to replace them.
    fn ask_about_fonts(
        &mut self,
        window: WindowId,
        path: &Path,
        message: &str,
        detail: &str,
        missing: &[(String, String)],
    ) {
        let answer =
            crate::replace_fonts::ask_missing_fonts(format!("{message}\n\n{detail}"), "OK");
        match answer {
            crate::replace_fonts::FontChoice::Keep => {
                quill_base::settings::update(|s| {
                    let fonts = missing.iter().map(|(font, _)| font.clone());
                    match s
                        .accepted_fonts
                        .iter_mut()
                        .find(|(p, _)| same_file(p, path))
                    {
                        Some((_, kept)) => kept.extend(fonts),
                        None => {
                            s.accepted_fonts.push((path.to_path_buf(), fonts.collect()));
                            let over = s
                                .accepted_fonts
                                .len()
                                .saturating_sub(quill_base::settings::MAX_ACCEPTED_DOCUMENTS);
                            s.accepted_fonts.drain(..over);
                        }
                    }
                });
            }
            crate::replace_fonts::FontChoice::Replace => {
                self.replace_missing_fonts(window);
            }
            crate::replace_fonts::FontChoice::Other => font_reminder(),
        }
    }

    /// Locate Font… in Replace Missing Fonts: add the folder, app or font
    /// file the person chooses as a font source in use, search the sources
    /// again, then list what is still missing.
    pub(super) fn locate_font(&mut self, id: WindowId) {
        // Nothing chosen goes back to Replace Missing Fonts as it was.
        let Some(path) = crate::prefs_dialog::choose_font_source(None) else {
            self.replace_missing_fonts(id);
            return;
        };
        let mut added = Err(());
        quill_base::settings::update(|s| added = crate::prefs_dialog::add_source_in(s, path));
        if added.is_err() {
            crate::app::warn(
                app_text!("", " has as many font sources as it can use."),
                &format!(
                    "{APP_NAME} can use up to {} font sources. Remove one in Settings > Font \
                     Sources, then try again.",
                    quill_base::settings::MAX_FONT_FOLDERS
                ),
            );
            self.replace_missing_fonts(id);
            return;
        }
        self.relist_missing = Some(id);
        self.refresh_font_folders();
    }

    /// Open Replace Missing Fonts again for the window that located a font,
    /// once no search of the sources is running.
    pub(super) fn relist_after_locate(&mut self) {
        if self.font_rescan.is_none()
            && let Some(id) = self.relist_missing.take()
        {
            self.replace_missing_fonts(id);
        }
    }

    /// Edit > Missing Fonts > Replace Missing Fonts…
    pub(super) fn replace_missing_fonts(&mut self, id: WindowId) {
        self.ensure_fonts();
        let (Some(i), Some(fonts)) = (self.index(id), self.fonts.as_ref()) else {
            return;
        };
        let w = &mut self.windows[i].1;
        let mut missing = missing_fonts(&w.st.main_view().doc, fonts);
        // Fonts a paste just warned about are listed even when the layout's
        // catalog finds a stand-in for them as present.
        let view = w.st.main_view_mut();
        let warned = std::mem::take(&mut view.pasted_missing);
        let stand_in = fonts.family_info().first().map(|f| f.name.clone());
        for name in warned {
            let used = (0..view.doc.fonts.len())
                .filter_map(|id| u16::try_from(id).ok())
                .any(|id| view.doc.font_name(id).eq_ignore_ascii_case(&name));
            if used
                && !missing.iter().any(|(n, _)| n.eq_ignore_ascii_case(&name))
                && let Some(shown) = fonts
                    .substitute(&name)
                    .map(str::to_string)
                    .or(stand_in.clone())
            {
                missing.push((name, shown));
            }
        }
        if missing.is_empty() {
            w.st.main_view_mut().status = Some("No fonts are missing.".into());
            w.window.request_redraw();
            return;
        }
        w.st.focus_main();
        let (d, st) = crate::replace_fonts::dialog(&missing, &fonts.family_info());
        w.st.dialogs.push((Which::ReplaceFonts(st), d));
        w.window.request_redraw();
    }

    /// Ask for documents to open, as templates when `as_template` is set.
    /// On the Mac the panel's Open as Copy checkbox starts ticked for Open
    /// as Template, and whether it is ticked decides.
    pub(super) fn open_dialog(
        &mut self,
        el: &ActiveEventLoop,
        id: Option<WindowId>,
        as_template: bool,
    ) {
        let title = if as_template {
            Cmd::OpenAsTemplate.title()
        } else {
            Cmd::Open.title()
        };
        let directory = id
            .and_then(|id| self.index(id))
            .and_then(|i| self.windows[i].1.st.main_view().path.clone())
            .and_then(|p| p.parent().map(Path::to_path_buf));
        // Modal inside winit's event handler: needs the patched winit in
        // vendor/winit (see vendor/README.md).
        quill_base::ev!("Open: about to show the file dialog");
        #[cfg(target_os = "macos")]
        let picked = quill_base::events::timed("Open file dialog", || {
            // As the other systems' dialogs offer them: Readable Files,
            // then All Files.
            let types = [quill_formats::READABLE, &["*"]].concat();
            quill_widgets::mac_open_panel::pick_documents(
                title,
                directory.as_deref(),
                &types,
                as_template,
            )
        });
        #[cfg(not(target_os = "macos"))]
        let picked = {
            let mut dialog = quill_widgets::file_dialog::FileDialog::new()
                .set_title(title)
                .add_filter("Readable Files", quill_formats::READABLE)
                .add_filter("All Files", &["*"]);
            if let Some(dir) = directory {
                dialog = dialog.set_directory(dir);
            }
            quill_base::events::timed("Open file dialog", || dialog.pick_files())
                .map(|paths| (paths, as_template))
        };
        quill_base::ev!("Open: the dialog returned {picked:?}");
        if let Some((paths, as_copy)) = picked {
            self.open_documents(el, &paths, as_copy);
        }
    }

    /// Save a window, asking for a destination when needed.
    pub(super) fn save(&mut self, id: WindowId, ask: bool) -> bool {
        let Some(i) = self.index(id) else {
            return false;
        };
        let w = &mut self.windows[i].1;
        w.st.sync_pane();
        let known =
            w.st.main_view()
                .path
                .clone()
                .filter(|path| Format::from_path(path).is_some());
        let (mut direct, mut initial) = save_policy(
            known.as_ref().and_then(|p| Format::from_path(p)),
            ask,
            w.st.main_view().path_chosen,
            quill_base::settings::with(|s| s.save_imports_as_copies),
            super::save_format::for_unsaved(w.st.main_view().path.as_deref()),
        );
        let mut chosen = false;
        let (mut consent, mut planned) = (Consent::NotAsked, None);
        let own_path = w.st.main_view().path.clone();
        // A .docx that would lose something is left as it is, whatever its
        // name says: the changes can go into a copy.
        if let Some(path) = known.as_ref().filter(|_| direct) {
            let format = Format::from_path(path).unwrap_or(Format::Docx);
            match docx_guard::settle_own_file(w.st.main_view(), path, format, &mut Dialogs) {
                Ok(Some(plan)) => planned = Some(plan),
                Ok(None) => {
                    (direct, initial, consent) = (false, Format::Docx, Consent::Given);
                }
                Err(SaveStop::Cancelled) => return false,
            }
        }
        // A name that says one format over contents read as another would
        // replace the file with a different kind of file: confirm first.
        if let Some(path) = known.as_ref().filter(|_| direct)
            && let Some((asked, detail)) = format_mismatch(path, w.st.main_view().opened_as)
            && !crate::app::ask(&asked, &detail, "Save")
        {
            return false;
        }
        let (path, format, plan, confirmed) = loop {
            let path = match &known {
                Some(path) if direct => path.clone(),
                _ => {
                    chosen = true;
                    let Some(path) = self.ask_save_path(i, initial, consent) else {
                        return false;
                    };
                    // Save As over the file this window opened is a replacement
                    // too: ask if its contents were read as another format.
                    if own_path.as_deref().is_some_and(|own| same_file(own, &path))
                        && let Some((asked, detail)) =
                            format_mismatch(&path, self.windows[i].1.st.main_view().opened_as)
                        && !crate::app::ask(&asked, &detail, "Save")
                    {
                        return false;
                    }
                    path
                }
            };
            if self.open_elsewhere(i, &path) {
                return false;
            }
            let w = &mut self.windows[i].1;
            let format = Format::from_path(&path).unwrap_or(Format::Docx);
            let main = w.st.main_view();
            let plan = match planned.take() {
                Some(plan) => plan,
                None => {
                    match docx_guard::settle_destination(main, &path, format, consent, &mut Dialogs)
                    {
                        Ok(plan) => plan,
                        Err(SaveStop::Cancelled) => return false,
                    }
                }
            };
            match docx_guard::protect_original(main, &path, &plan, || {
                quill_widgets::alerts::ask_include(
                    &format!("Protect your original document “{}”", file_name(&path)),
                    &format!(
                        "{APP_NAME}’s DOCX editing is in beta. Saving may change formatting or other features. We recommend working on a copy."
                    ),
                    "Save a Copy…",
                    "Save Anyway",
                )
            }) {
                Ok(true) => {
                    (direct, initial, consent) = (false, Format::Docx, Consent::ProtectOriginal);
                    continue;
                }
                Ok(false) => {}
                Err(SaveStop::Cancelled) => return false,
            }
            let confirmed = if plan.keeps_everything() {
                Confirmed::default()
            } else {
                match confirm_save(main, &path, format, chosen, &mut Dialogs) {
                    Ok(confirmed) => confirmed,
                    Err(SaveStop::Cancelled) => return false,
                }
            };
            break (path, format, plan, confirmed);
        };
        self.write_confirmed(i, path, format, plan, confirmed, chosen)
    }

    /// All questions about the destination have been answered. Back up and
    /// write only that file, then adopt it if the write succeeded.
    fn write_confirmed(
        &mut self,
        i: usize,
        path: PathBuf,
        format: Format,
        plan: docx_guard::Plan,
        confirmed: Confirmed,
        chosen: bool,
    ) -> bool {
        if quill_base::settings::with(|settings| settings.make_backup)
            && (self.backup_is_open(&path) || !backed_up(&path))
        {
            return false;
        }
        let w = &mut self.windows[i].1;
        // The next time it opens, it opens in this view, and a .qwp or .qwt
        // in this window: where it is, its size and its zoom. Other formats
        // have nowhere to keep the window.
        let window = matches!(format, Format::Quill | Format::Template).then(|| {
            quill_core::document::SavedWindow {
                frame: super::sessions::window_frame(&w.window),
                zoom: w.st.zoom_hundredths(),
            }
        });
        let view = w.st.main_view_mut();
        view.doc.props.view = Some(view.current_view());
        view.doc.props.window = window;
        quill_base::ev!("writing {path:?} as {format:?}");
        let write = |view: &DocView| {
            docx_guard::write(view, &path, format, &plan, confirmed.replace_changed)
        };
        let mut saved = write(w.st.main_view());
        // In the App Sandbox a Markdown file's pictures folder needs the
        // person's leave, asked for once. Only a refusal at that folder asks:
        // a failure of the file itself is shown as it is.
        if let Err(failure) = &saved
            && matches!(failure, quill_formats::SaveFailure::PictureFolderDenied(_))
            && crate::folder_access::ask_for_folder_of(&path, "save the pictures of")
        {
            saved = write(w.st.main_view());
        }
        quill_base::ev!("written: {:?}", saved.as_ref().map(|_| ()));
        let written = match saved {
            Ok(written) => written,
            Err(error) => {
                if !self.save_anyway(i, &path, format, error) {
                    return false;
                }
                None
            }
        };
        let w = &mut self.windows[i].1;
        docx_guard::record(w.st.main_view_mut(), &path, &plan, written);
        record_saved_file(w.st.main_view_mut(), &path, chosen);
        confirmed.remember(w.st.main_view_mut());
        w.window.request_redraw();
        self.clear_recovery(i);
        self.retitle();
        crate::recent::note(&mut self.recent, &path);
        true
    }

    /// Whether a window other than `i` has the file at `path`, having said
    /// so. Two windows on one file would overwrite each other's saves, as
    /// Open already prevents.
    fn open_elsewhere(&self, i: usize, path: &Path) -> bool {
        let elsewhere = self.windows.iter().enumerate().any(|(k, (_, w))| {
            k != i
                && w.st
                    .main_view()
                    .path
                    .as_deref()
                    .is_some_and(|other| same_file(other, path))
        });
        if elsewhere {
            alert(
                &format!(
                    "{APP_NAME} could not save \u{201c}{}\u{201d}.",
                    file_name(path)
                ),
                "That document is open in another window. Close it first, or save under another name.",
            );
        }
        elsewhere
    }

    /// Whether the backup of the file at `path` is open in any window, having
    /// said so. A new backup would replace what that window shows.
    fn backup_is_open(&self, path: &Path) -> bool {
        let windows = self.windows.iter();
        let mut open = windows.filter_map(|(_, w)| w.st.main_view().path.as_deref());
        let is_open = backup_is_among(path, &mut open);
        if is_open {
            Dialogs.backup_is_open(&file_name(path));
        }
        is_open
    }

    /// Asks where to save window `i`, starting from the `initial` format.
    /// `None` when the person cancels or declines the format Quill would
    /// save in. A converted copy starts from a name of its own.
    fn ask_save_path(&mut self, i: usize, initial: Format, consent: Consent) -> Option<PathBuf> {
        let w = &mut self.windows[i].1;
        let filename = format!(
            "{}{}.{}",
            strip_ext(&w.st.main_view().title),
            match consent {
                Consent::Given => " (converted)",
                Consent::ProtectOriginal => " (copy)",
                Consent::NotAsked => "",
            },
            initial.extensions()[0]
        );
        let directory =
            w.st.main_view()
                .path
                .as_ref()
                .and_then(|path| path.parent());
        #[cfg(target_os = "macos")]
        let selected = {
            quill_base::ev!("Save: about to show the save panel");
            quill_base::events::timed("Save panel", || {
                quill_widgets::mac_save::save_file(&w.window, &filename, directory)
            })
        };
        #[cfg(not(target_os = "macos"))]
        let selected = {
            let mut dialog = quill_widgets::file_dialog::FileDialog::new()
                .set_title(Cmd::SaveAs.title())
                .set_file_name(&filename);
            for format in std::iter::once(initial)
                .chain(Format::SAVE_AS.into_iter().filter(|f| *f != initial))
            {
                dialog = dialog.add_filter(format.name(), format.extensions());
            }
            if let Some(dir) = directory {
                dialog = dialog.set_directory(dir);
            }
            {
                quill_base::ev!("Save: about to show the file dialog");
                quill_base::events::timed("Save file dialog", || dialog.save_file())
            }
        };
        match selected {
            Some(path) if Format::from_path(&path).is_some() => Some(path),
            Some(path) => {
                // Quill does not write this kind of file, so the
                // name changes. Say so, and say when that name is
                // taken, since the save panel asked about the other.
                // The Mac's panel allows only the format's own
                // extensions, so this is for the other systems'
                // dialogs; the App Sandbox would refuse the new name.
                let renamed = path.with_extension(initial.extensions()[0]);
                let replaces = if renamed.exists() {
                    " That file already exists and will be replaced."
                } else {
                    ""
                };
                super::ask(
                    &format!(
                        "{APP_NAME} cannot save \u{201c}{}\u{201d} in that format.",
                        file_name(&path)
                    ),
                    &format!(
                        "It will be saved as \u{201c}{}\u{201d}.{replaces}",
                        file_name(&renamed)
                    ),
                    "Save",
                )
                .then_some(renamed)
            }
            None => None,
        }
    }

    /// A save of window `i` failed with `error`. When it is a .qwp that
    /// does not read back exactly, offers to save the document as it reads
    /// back. True when that was done and the save can go on; false when the
    /// file on disk stays as it was.
    fn save_anyway(
        &mut self,
        i: usize,
        path: &Path,
        format: Format,
        error: quill_formats::SaveFailure,
    ) -> bool {
        let w = &mut self.windows[i].1;
        let check = (matches!(error, quill_formats::SaveFailure::ReadBack(_))
            && format.is_native())
        .then(|| quill_formats::native_check(&w.st.main_view().doc))
        .flatten();
        let name = file_name(path);
        // Anything else: the file on disk stays as it was.
        let Some((loss, back)) = check else {
            alert(
                &format!("{APP_NAME} could not save \u{201c}{name}\u{201d}."),
                &error.to_string(),
            );
            return false;
        };
        // A .qwp that doesn't read back exactly: show the paragraph at
        // fault, and offer to save the document as it reads back.
        let view = w.st.main_view_mut();
        if let Some(para) = loss.para {
            select_paragraph(view, para);
            w.window.request_redraw();
        }
        let keeps_undo = view.doc.can_match_saved(&back);
        let backup = quill_formats::backup_path(path);
        let detail = format!(
            "{error}{}\n\nSave Anyway saves the document as {APP_NAME} reads it back. The file \
             will open, and this window then shows what it holds, so you can check it and \
             fix what changed by hand. {}{}",
            if loss.para.is_some() {
                app_text!("\n\n", " has selected that paragraph.")
            } else {
                ""
            },
            if keeps_undo {
                "Undo takes the change back."
            } else {
                "This clears Undo, because the fonts or pictures changed."
            },
            match &backup {
                Some(backup) if path.exists() => format!(
                    " The file as it was is kept as \u{201c}{}\u{201d}.",
                    file_name(backup)
                ),
                _ => String::new(),
            },
        );
        if !super::ask(
            &format!("{APP_NAME} could not save \u{201c}{name}\u{201d} exactly."),
            &detail,
            "Save Anyway",
        ) {
            return false;
        }
        // Keep the old file even when backups are off, since this save
        // knowingly changes something.
        if !quill_base::settings::with(|settings| settings.make_backup)
            && (self.backup_is_open(path) || !backed_up(path))
        {
            return false;
        }
        let w = &mut self.windows[i].1;
        let view = w.st.main_view_mut();
        let back = match quill_formats::save_anyway(&view.doc, path) {
            Ok(back) => back,
            Err(error) => {
                alert(
                    &format!("{APP_NAME} could not save \u{201c}{name}\u{201d}."),
                    &error,
                );
                return false;
            }
        };
        if !view.doc.match_saved(&back, "Save Anyway", view.sel) {
            // Undo cannot take this back, so the window reopens the
            // file as it is now.
            w.st.close_pane();
            let origin = w.st.view.docx_origin.take();
            let recovered = w.st.view.recovered;
            w.st.view = DocView::new(back, name.clone());
            w.st.view.docx_origin = origin;
            w.st.view.recovered = recovered;
            w.st.view.open_in_its_view();
        }
        let view = w.st.main_view_mut();
        view.invalidate_layout();
        if let Some(para) = loss.para {
            select_paragraph(view, para.min(view.doc.main.paras.len() - 1));
        } else {
            view.clamp_selection();
        }

        true
    }

    /// Ask whether to save changes before a window closes.
    pub(super) fn confirm_close(&mut self, id: WindowId) -> bool {
        let Some(i) = self.index(id) else {
            return true;
        };
        let w = &self.windows[i].1;
        if !w.st.main_view().doc.is_modified() {
            return true;
        }
        w.window.focus_window();
        let answer = super::message_box(
            rfd::MessageLevel::Warning,
            APP_NAME,
            format!(
                "Save changes to \u{201c}{}\u{201d} before closing?",
                w.st.main_view().title
            ),
            rfd::MessageButtons::YesNoCancelCustom(
                "Save".into(),
                "Don\u{2019}t Save".into(),
                "Cancel".into(),
            ),
        );
        match answer {
            rfd::MessageDialogResult::Yes => self.save_before_close(id),
            rfd::MessageDialogResult::Custom(choice) if choice == "Save" => {
                self.save_before_close(id)
            }
            rfd::MessageDialogResult::No => true,
            rfd::MessageDialogResult::Custom(choice) if choice.starts_with("Don") => true,
            _ => false,
        }
    }

    fn save_before_close(&mut self, id: WindowId) -> bool {
        self.save(id, false)
            && self
                .index(id)
                .is_some_and(|i| !self.windows[i].1.st.main_view().doc.is_modified())
    }
}

/// Warn before adopting a format that cannot keep the whole document.
/// The questions a save asks before it writes anything. The app shows
/// dialogs; tests answer from a script. Each returns true to go on.
pub(super) trait SavePrompts {
    /// Whether to save a converted copy of the .docx called `name`, with
    /// what its reader could not keep.
    fn convert_docx(&mut self, name: &str, notes: &[&'static str]) -> bool;
    /// Say that the chosen file, `name`, was left alone.
    fn original_is_protected(&mut self, name: &str);
    /// Say that `name` was left alone, as its backup is an open document.
    fn backup_is_open(&mut self, name: &str);
    /// Say that something else changed the file, `name`, and it was left
    /// alone.
    fn source_was_changed(&mut self, name: &str);
    fn docx_losses(&mut self, losses: &[&'static str]) -> bool;
    fn markdown_losses(&mut self, lost: &[&'static str]) -> bool;
    fn format_warning(&mut self, warning: String) -> bool;
    fn replace_changed_file(&mut self, name: &str) -> bool;
}

/// The message boxes the app shows.
struct Dialogs;

impl SavePrompts for Dialogs {
    fn convert_docx(&mut self, name: &str, notes: &[&'static str]) -> bool {
        let (message, detail) = docx_guard::convert_question(name, notes);
        super::ask(&message, &detail, "Save Converted Copy")
    }

    fn original_is_protected(&mut self, name: &str) {
        alert(
            &format!("{APP_NAME} did not replace \u{201c}{name}\u{201d}."),
            app_text!(
                "That file holds something ",
                " does not keep, and replacing it would remove it. Save again under \
                 another name."
            ),
        );
    }

    fn backup_is_open(&mut self, name: &str) {
        alert(
            &format!("{APP_NAME} did not replace \u{201c}{name}\u{201d}."),
            "The file would be backed up first, and the new backup would replace one that is open \
             or that this document came from. Close that backup if it is in another window, or \
             save under another name.",
        );
    }

    fn source_was_changed(&mut self, name: &str) {
        alert(
            &format!(
                "\u{201c}{name}\u{201d} has been changed by something else since you opened or \
                 saved it."
            ),
            app_text!(
                "",
                " did not replace it. To keep what is in this window, use File > Save As and \
                 choose another name."
            ),
        );
    }

    fn docx_losses(&mut self, losses: &[&'static str]) -> bool {
        super::message_box(
            rfd::MessageLevel::Warning,
            "Some Settings May Be Lost",
            format!(
                "These settings may change or disappear when you save as DOCX or resave in Word:\n\n{}\n\nSave a .qwp copy to preserve them. Save as a Word document anyway?",
                losses.join("\n")
            ),
            rfd::MessageButtons::YesNo,
        ) == rfd::MessageDialogResult::Yes
    }

    fn markdown_losses(&mut self, lost: &[&'static str]) -> bool {
        super::message_box(
            rfd::MessageLevel::Warning,
            "Some Features Will Be Left Out",
            format!(
                "Markdown cannot carry these, so the saved file will leave them out:\n\n{}\n\nThe document you're editing keeps them, but the next time you open the file they will be gone. Save a .qwp copy to keep them. Save as Markdown anyway?",
                bullet_list(lost)
            ),
            rfd::MessageButtons::YesNo,
        ) == rfd::MessageDialogResult::Yes
    }

    fn format_warning(&mut self, warning: String) -> bool {
        super::message_box(
            rfd::MessageLevel::Warning,
            "Some Features Will Be Left Out",
            warning,
            rfd::MessageButtons::YesNo,
        ) == rfd::MessageDialogResult::Yes
    }

    fn replace_changed_file(&mut self, name: &str) -> bool {
        super::ask(
            &format!(
                "\u{201c}{name}\u{201d} has been changed by something else since you opened or saved it."
            ),
            "Saving now replaces those changes with this window's version. Turn on backups in Settings to keep a copy of the file you replace.",
            "Replace File",
        )
    }
}

/// Why a save stopped before writing.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum SaveStop {
    /// The person said no to one of the questions.
    Cancelled,
}

/// What a save settled before writing.
#[derive(Default)]
struct Confirmed {
    /// The person agreed to lose what something else wrote to the file.
    replace_changed: bool,
    /// What Markdown cannot carry that the person has now been told of. Kept
    /// here until the file is written: a save that is cancelled later, or
    /// fails, has told the person nothing that should stop the next warning.
    md_warned: Option<Vec<&'static str>>,
    /// The person has been told that RTF keeps a citation as plain text.
    rtf_citations_warned: bool,
    /// A changed set of headers and footers the ODT writer leaves out.
    odt_warned_headers: Option<Vec<(usize, usize, quill_core::Story)>>,
}

impl Confirmed {
    /// The file was written: remember what the person was told.
    fn remember(self, view: &mut DocView) {
        if let Some(lost) = self.md_warned {
            view.md_warned = lost;
        }
        view.rtf_citations_warned |= self.rtf_citations_warned;
        if let Some(headers) = self.odt_warned_headers {
            view.odt_warned_headers = headers;
        }
    }
}

/// Prepare the document a save writes and ask every question it needs
/// answered first: Word settings that may be lost, Markdown's losses, what
/// the format leaves out, and a file changed by something else.
fn confirm_save(
    view: &DocView,
    path: &Path,
    format: Format,
    chosen: bool,
    prompts: &mut dyn SavePrompts,
) -> Result<Confirmed, SaveStop> {
    let mut md_warned = None;
    if format == Format::Docx {
        let losses = docx_word_rewrite_losses(&view.doc);
        if !losses.is_empty() && !prompts.docx_losses(&losses) {
            return Err(SaveStop::Cancelled);
        }
    }
    if format == Format::Markdown {
        let lost = quill_formats::markdown::losses(
            &view.doc,
            &quill_base::settings::with(|s| s.document.clone()),
        );
        let unwarned = lost.iter().any(|l| !view.md_warned.contains(l));
        if ((chosen && !lost.is_empty()) || unwarned) && !prompts.markdown_losses(&lost) {
            return Err(SaveStop::Cancelled);
        }
        md_warned = Some(lost);
    }
    let odt_headers = if format == Format::Odt {
        // Keep the section and slot even when empty stories are skipped.
        std::iter::once((0, &view.doc.headers))
            .chain(
                view.doc
                    .section_props_iter()
                    .enumerate()
                    .skip(1)
                    .filter_map(|(section, props)| {
                        props.headers.as_deref().map(|set| (section, set))
                    }),
            )
            .flat_map(|(section, set)| {
                set.iter()
                    .enumerate()
                    .map(move |(slot, story)| (section, slot, story))
            })
            .filter(|(_, _, story)| {
                story.paras.len() > 1 || story.paras.iter().any(|p| !p.is_empty())
            })
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let odt_headers_changed = !odt_headers.iter().copied().eq(view
        .odt_warned_headers
        .iter()
        .map(|(section, slot, story)| (*section, *slot, story)));
    let warning = save_format_warning(&view.doc, format, chosen).or_else(|| {
        (!odt_headers.is_empty() && odt_headers_changed).then(|| ODT_HEADERS.to_owned())
    });
    if let Some(warning) = warning
        && !prompts.format_warning(warning)
    {
        return Err(SaveStop::Cancelled);
    }
    // Save As said it above. A plain Save to an RTF file warns once, when a
    // citation was added since: it would otherwise be lost on reopening.
    let rtf_citations = format == Format::Rtf && view.doc.has_citations();
    if rtf_citations
        && !chosen
        && !view.rtf_citations_warned
        && !prompts.format_warning(format!("{RTF_CITATIONS}\n\nSave as RTF anyway?"))
    {
        return Err(SaveStop::Cancelled);
    }
    let replace_changed = changed_on_disk(view, path) || docx_guard::was_changed(view, path);
    if replace_changed && !prompts.replace_changed_file(&file_name(path)) {
        return Err(SaveStop::Cancelled);
    }
    Ok(Confirmed {
        replace_changed,
        md_warned,
        rtf_citations_warned: rtf_citations,
        odt_warned_headers: odt_headers_changed.then(|| {
            odt_headers
                .into_iter()
                .map(|(section, slot, story)| (section, slot, story.clone()))
                .collect()
        }),
    })
}

/// Every successful Save As adopts the destination and its saved point.
/// Select paragraph `para` of the main text and scroll to it.
fn select_paragraph(view: &mut DocView, para: usize) {
    let end = view.doc.main.paras[para].len();
    view.set_selection(Selection::new(
        quill_core::Position::new(para, 0),
        quill_core::Position::new(para, end),
    ));
    view.scroll_to_caret();
}

/// Copy `document` to its backup beside it (Report.qwp-backup) before a
/// save replaces it. A document that is itself a backup gets none.
pub(super) fn make_backup(document: &Path) -> Result<(), String> {
    let Some(backup) = quill_formats::backup_path(document) else {
        return Ok(());
    };
    // The App Sandbox allows the backup only as a related file of the
    // document, written while the system coordinates the two.
    #[cfg(target_os = "macos")]
    return quill_widgets::mac_save::copy_related(document, &backup);
    #[cfg(not(target_os = "macos"))]
    quill_formats::copy_atomic(document, &backup)
}

/// Whether the backup that a save to `path` makes would replace one of `open`.
fn backup_is_among<'a>(path: &Path, open: &mut impl Iterator<Item = &'a Path>) -> bool {
    let backup = quill_formats::backup_path(path).filter(|_| path.exists());
    backup.is_some_and(|backup| open.any(|other| same_file(other, &backup)))
}

/// Back up the file a save is about to replace, if there is one. False,
/// having said why, when that failed and the save must not go on.
fn backed_up(path: &Path) -> bool {
    if !path.exists() {
        return true;
    }
    let Err(error) = make_backup(path) else {
        return true;
    };
    alert(
        &format!(
            "{APP_NAME} could not make a backup of \u{201c}{}\u{201d}.",
            file_name(path)
        ),
        &format!(
            "{error}\n\nThe document was not saved, so its previous saved version is unchanged."
        ),
    );
    false
}

pub(super) fn record_saved_file(view: &mut DocView, path: &Path, chosen: bool) {
    view.doc.mark_saved();
    view.title = file_name(path);
    view.path = Some(path.to_path_buf());
    view.path_chosen |= chosen;
    view.opened_as = Format::from_path(path);
    view.disk_stamp = disk_stamp(path);
}

/// A file's modified time and size, or None if it can't be read.
fn disk_stamp(path: &Path) -> Option<(std::time::SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// True when `path` is the document's own file and it has been changed or
/// replaced since Quill opened or last saved it.
fn changed_on_disk(view: &DocView, path: &Path) -> bool {
    match (&view.path, view.disk_stamp, disk_stamp(path)) {
        (Some(own), Some(then), Some(now)) => own == path && then != now,
        _ => false,
    }
}

/// The question to ask before Save writes over `path` as the format its name
/// says, when the file was opened as another format, or None when they agree.
fn format_mismatch(path: &Path, opened_as: Option<Format>) -> Option<(String, String)> {
    let (opened, named) = (opened_as?, Format::from_path(path)?);
    // A .qwt is read as a .qwp, and a .qwp's format named .qwt is a template.
    (opened != named && !(opened.is_native() && named.is_native())).then(|| {
        (
            format!(
                "Save \u{201c}{}\u{201d} as {}?",
                file_name(path),
                named.name()
            ),
            format!(
                "{APP_NAME} opened this file as {}, but its name says {}. \
                 Saving writes {} and replaces what is in the file now. \
                 To keep the file as it is, cancel and use File > Save As to \
                 choose a format and a name.",
                opened.name(),
                named.name(),
                named.name()
            ),
        )
    })
}

/// Whether Save writes straight to the document's file, and the format to
/// suggest when it asks: `unsaved` for a document with no format yet.
fn save_policy(
    format: Option<Format>,
    ask: bool,
    chosen: bool,
    save_copy: bool,
    unsaved: Format,
) -> (bool, Format) {
    match format {
        None => (false, unsaved),
        // Treat opening an old document as an import. An explicit Save As
        // still lets someone keep editing a .qwp in place.
        Some(Format::Quill) if !chosen => (false, Format::Docx),
        Some(Format::Docx) => (!ask, Format::Docx),
        Some(f) if !f.is_native() && save_copy && !chosen => (false, Format::Docx),
        Some(f) => (!ask, f),
    }
}

/// The fonts a document's text uses that are not installed, each with the
/// font shown in its place.
fn missing_fonts(doc: &quill_core::Document, fonts: &quill_layout::Fonts) -> Vec<(String, String)> {
    let mut used: Vec<u16> = Vec::new();
    let stories = std::iter::once(&doc.main)
        .chain(doc.stored_header_stories())
        .chain([&doc.notes, &doc.annotations]);
    for story in stories {
        for p in &story.paras {
            for run in p.runs.iter().filter(|r| r.len > 0) {
                if !used.contains(&run.chp.font) {
                    used.push(run.chp.font);
                }
            }
        }
    }
    let mut out: Vec<(String, String)> = Vec::new();
    for id in used {
        let name = doc.font_name(id);
        if fonts.substitute(name).is_some()
            && !out.iter().any(|(n, _)| n.eq_ignore_ascii_case(name))
        {
            let shown = quill_base::settings::with(|settings| {
                let preferred =
                    quill_view::font_names::display_name(doc, name, fonts, &settings.font);
                fonts.substitute(preferred).unwrap_or(preferred).to_owned()
            });
            out.push((name.to_string(), shown));
        }
    }
    out
}

/// What to tell the person who opened a file: what the reader could not
/// keep exactly and which fonts are standing in for missing ones. None
/// when there is nothing to say.
fn open_warning(
    report: &quill_formats::report::ImportReport,
    missing: &[(String, String)],
    wide_tables: &[usize],
) -> Option<String> {
    const MOST_FONTS: usize = 12;
    use quill_formats::report::NEWER_QUILL;
    let mut parts = Vec::new();
    // A document from a newer version comes first, in its own words.
    if report.notes().contains(&NEWER_QUILL) {
        parts.push(NEWER_QUILL.to_string());
    }
    let lines: Vec<String> = report
        .notes()
        .iter()
        .filter(|n| **n != NEWER_QUILL)
        .map(|n| format!("• {n}"))
        .collect();
    if !lines.is_empty() {
        parts.push(format!(
            "Some of it could not be kept exactly:\n{}",
            lines.join("\n")
        ));
    }
    if !missing.is_empty() {
        let mut lines: Vec<String> = missing
            .iter()
            .take(MOST_FONTS)
            .map(|(font, shown)| format!("• {font}, shown as {shown}"))
            .collect();
        if missing.len() > MOST_FONTS {
            lines.push(format!("• and {} more", missing.len() - MOST_FONTS));
        }
        parts.push(format!(
            "These fonts are not installed, so another font is shown in their place:\n{}",
            lines.join("\n")
        ));
    }
    if !wide_tables.is_empty() {
        parts.push(format!(
            "There may be a formatting error on {}: a table is wider than its column \
             and may run over the text beside it.",
            page_list(wide_tables)
        ));
    }
    (!parts.is_empty()).then(|| parts.join("\n\n"))
}

/// "page 8", "pages 8 and 12", "pages 3, 8 and 12", or the first few and
/// how many more.
fn page_list(pages: &[usize]) -> String {
    const MOST: usize = 8;
    let mut shown: Vec<String> = pages.iter().take(MOST).map(|p| p.to_string()).collect();
    if pages.len() > MOST {
        shown.push(format!("{} more", pages.len() - MOST));
    }
    match shown.len() {
        1 => format!("page {}", shown[0]),
        n => format!("pages {} and {}", shown[..n - 1].join(", "), shown[n - 1]),
    }
}

#[cfg(test)]
mod tests {
    use super::{docx_word_rewrite_losses, record_saved_file, save_policy};
    use quill_core::{Document, Position, StoryId};
    use quill_formats::Format;
    use quill_view::docview::DocView;

    #[test]
    fn markdown_retry_reports_a_failed_read_after_folder_access() {
        let path = std::env::temp_dir().join(format!("quill-retry-{}.md", std::process::id()));
        std::fs::write(&path, "![figure](missing.png)").unwrap();
        let (_, report) = quill_formats::load_reported(&path, true).unwrap();
        assert!(
            report
                .notes()
                .contains(&quill_formats::report::MARKDOWN_PICTURES)
        );
        std::fs::remove_file(&path).unwrap();
        for trust in [false, true] {
            let mut error = String::new();
            assert!(super::retry_markdown(&path, true, trust, |e| error = e.to_owned()).is_none());
            assert!(error.contains("quill-retry-"));
        }
    }

    #[test]
    fn saving_over_a_file_opened_as_another_format_asks_first() {
        use super::format_mismatch;
        use std::path::Path;
        // A Word document named .qwp, and a Quill file named .txt.
        let (asked, detail) =
            format_mismatch(Path::new("Draft.qwp"), Some(Format::Docx)).expect("asks");
        assert!(
            asked.contains("Draft.qwp") && asked.contains("Quill Document"),
            "{asked}"
        );
        assert!(
            detail.contains("Word Document") && detail.contains("Save As"),
            "{detail}"
        );
        assert!(format_mismatch(Path::new("Draft.txt"), Some(Format::Quill)).is_some());
        // Raw RTF opened as text, then saved under its .rtf name.
        assert!(format_mismatch(Path::new("a.rtf"), Some(Format::Text)).is_some());
        // The usual cases, and files with no known format, do not ask.
        assert!(format_mismatch(Path::new("a.docx"), Some(Format::Docx)).is_none());
        assert!(format_mismatch(Path::new("a.htm"), Some(Format::Html)).is_none());
        assert!(format_mismatch(Path::new("a.qwp"), None).is_none());
        assert!(format_mismatch(Path::new("a"), Some(Format::Text)).is_none());
    }

    #[test]
    fn opening_records_the_format_the_contents_were_read_as() {
        let dir = std::env::temp_dir().join(format!("quill-source-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let doc = Document::new();
        let real = dir.join("real.docx");
        quill_formats::save(&doc, &real, Format::Docx).unwrap();
        let renamed = dir.join("renamed.qwp");
        std::fs::copy(&real, &renamed).unwrap();
        let source = |p: &std::path::Path| quill_formats::load_reported(p, true).unwrap().1.source;
        assert_eq!(source(&real), Some(Format::Docx));
        assert_eq!(source(&renamed), Some(Format::Docx));
        let rtf = dir.join("a.rtf");
        quill_formats::save(&doc, &rtf, Format::Rtf).unwrap();
        assert_eq!(source(&rtf), Some(Format::Rtf));
        // Raw RTF, with Always Interpret RTF off, is text.
        assert_eq!(
            quill_formats::load_reported(&rtf, false).unwrap().1.source,
            Some(Format::Text)
        );
        // Saving records the format of the name now on the file.
        let mut view = DocView::new(doc, "renamed.qwp".into());
        view.opened_as = Some(Format::Docx);
        quill_formats::save(&view.doc, &renamed, Format::Quill).unwrap();
        record_saved_file(&mut view, &renamed, false);
        assert_eq!(view.opened_as, Some(Format::Quill));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_changed_by_something_else_is_noticed_before_saving() {
        let dir = std::env::temp_dir().join(format!("quill-stamp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("letter.qwp");
        std::fs::write(&path, b"one").unwrap();
        let mut view = DocView::new(Document::new(), "letter.qwp".into());
        // Not opened or saved from the file yet: nothing to compare.
        assert!(!super::changed_on_disk(&view, &path));
        view.path = Some(path.clone());
        view.disk_stamp = super::disk_stamp(&path);
        assert!(!super::changed_on_disk(&view, &path));
        // Another program changes it (a different size, so the check holds
        // even on a file system with coarse times).
        std::fs::write(&path, b"changed elsewhere").unwrap();
        assert!(super::changed_on_disk(&view, &path));
        // A different file is not this document's own.
        let other = dir.join("other.qwp");
        std::fs::write(&other, b"x").unwrap();
        assert!(!super::changed_on_disk(&view, &other));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_open_warning_lists_losses_then_fonts() {
        use quill_formats::report::{self, ImportReport};
        assert_eq!(
            super::open_warning(&ImportReport::default(), &[], &[]),
            None
        );
        let mut r = ImportReport::default();
        r.note(report::EQUATIONS);
        let fonts: Vec<(String, String)> = (0..14)
            .map(|i| (format!("Font {i}"), "Times".to_string()))
            .collect();
        let text = super::open_warning(&r, &fonts, &[]).unwrap();
        assert!(text.starts_with(&format!(
            "Some of it could not be kept exactly:\n• {}",
            report::EQUATIONS
        )));
        assert!(text.contains("• Font 0, shown as Times"));
        assert!(text.ends_with("• and 2 more"));
    }

    #[test]
    fn a_document_from_a_newer_version_is_warned_about_first() {
        use quill_formats::report::{self, ImportReport};
        let mut r = ImportReport::default();
        r.note(report::EQUATIONS);
        r.note(report::NEWER_QUILL);
        let text = super::open_warning(&r, &[], &[]).unwrap();
        assert!(text.starts_with(report::NEWER_QUILL));
        assert!(text.contains(&format!(
            "\n\nSome of it could not be kept exactly:\n• {}",
            report::EQUATIONS
        )));
        assert!(!text.contains(&format!("• {}", report::NEWER_QUILL)));
    }

    #[test]
    fn the_open_warning_names_pages_with_tables_too_wide_for_their_column() {
        use quill_formats::report::ImportReport;
        let text = super::open_warning(&ImportReport::default(), &[], &[8]).unwrap();
        assert!(text.starts_with("There may be a formatting error on page 8: a table"));
        assert_eq!(super::page_list(&[8, 12]), "pages 8 and 12");
        assert_eq!(super::page_list(&[3, 8, 12]), "pages 3, 8 and 12");
        let many: Vec<usize> = (1..=10).collect();
        assert_eq!(
            super::page_list(&many),
            "pages 1, 2, 3, 4, 5, 6, 7, 8 and 2 more"
        );
    }

    #[test]
    fn missing_fonts_are_the_used_ones_not_installed() {
        let path = std::path::PathBuf::from("unused.ttf");
        let fonts = quill_layout::Fonts::new(quill_layout::Catalog::from_files(&[(
            "Times", path, 0, 400, false,
        )]));
        let mut doc = Document::new();
        let calibri = doc.font_id("Calibri");
        let unused = doc.font_id("Zapfino");
        assert_ne!(calibri, unused);
        let chp = quill_core::CharProps {
            font: calibri,
            ..doc.styles.get(0).chp
        };
        doc.main.paras[0].insert(0, "Hello", chp);
        assert_eq!(
            super::missing_fonts(&doc, &fonts),
            [("Calibri".to_string(), "Times".to_string())]
        );
    }

    #[test]
    fn foreign_save_default_preserves_explicitly_chosen_formats() {
        use super::save_policy;
        use quill_formats::Format;
        assert_eq!(
            save_policy(Some(Format::Docx), false, false, true, Format::Odt),
            (true, Format::Docx)
        );
        for ask in [true, false] {
            for native in [true, false] {
                assert_eq!(
                    save_policy(Some(Format::Quill), ask, false, native, Format::Odt),
                    (false, Format::Docx)
                );
            }
        }
        assert_eq!(
            save_policy(Some(Format::Rtf), false, false, false, Format::Quill),
            (true, Format::Rtf)
        );
        assert_eq!(
            save_policy(Some(Format::Rtf), false, false, true, Format::Quill),
            (false, Format::Docx)
        );
        assert!(save_policy(Some(Format::Docx), false, true, true, Format::Quill).0);
        assert_eq!(
            save_policy(Some(Format::Docx), true, true, false, Format::Quill),
            (false, Format::Docx)
        );
        assert_eq!(
            save_policy(None, false, false, true, Format::Quill),
            (false, Format::Quill)
        );
        // A new document starts from the default the person chose.
        assert_eq!(
            save_policy(None, false, false, true, Format::Docx),
            (false, Format::Docx)
        );
    }

    #[test]
    fn every_explicit_save_as_format_becomes_the_save_destination() {
        for format in Format::ALL {
            for save_copy in [false, true] {
                assert_eq!(
                    save_policy(Some(format), false, true, save_copy, Format::Quill),
                    (true, format)
                );
                assert_eq!(
                    save_policy(Some(format), true, true, save_copy, Format::Quill),
                    (false, format)
                );
            }
        }
    }

    #[test]
    fn same_file_sees_through_how_a_path_is_written() {
        let root = std::env::temp_dir().join(format!("quill-same-file-{}", std::process::id()));
        std::fs::create_dir_all(root.join("sub")).unwrap();
        let (a, b) = (root.join("a.qwp"), root.join("b.qwp"));
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        assert!(super::same_file(&a, &a));
        assert!(super::same_file(&a, &root.join("sub/../a.qwp")));
        assert!(!super::same_file(&a, &b));
        // A file that has gone only matches its own path.
        assert!(!super::same_file(&a, &root.join("gone.qwp")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn save_as_adopts_each_former_export_and_keeps_the_original_file_unchanged() {
        let root = std::env::temp_dir().join(format!("quill-save-as-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        for format in [Format::Docx, Format::Text, Format::Odt, Format::Html] {
            let original = root.join(format!("Original-{}.qwp", format.extensions()[0]));
            let destination = root.join(format!("Saved.{}", format.extensions()[0]));
            let mut view = DocView::new(Document::new(), "Original.qwp".into());
            view.type_text("Original sentence.");
            view.doc.format_chars(
                StoryId::Main,
                Position::new(0, 0),
                Position::new(0, 8),
                |c| c.bold = true,
            );
            view.doc.commit(view.sel);
            quill_formats::save(&view.doc, &original, Format::Quill).unwrap();
            record_saved_file(&mut view, &original, true);
            let original_bytes = std::fs::read(&original).unwrap();
            view.type_text(" Added sentence.");
            let before = view.doc.main.paras.clone();
            let undo = view.doc.undo_label();
            assert!(view.doc.is_modified());
            quill_formats::save(&view.doc, &destination, format).unwrap();
            record_saved_file(&mut view, &destination, true);
            assert!(
                !view.doc.is_modified(),
                "closing should not ask to save the old file"
            );
            assert_eq!(view.path.as_ref(), Some(&destination));
            assert_eq!(view.title, super::file_name(&destination));
            assert!(view.path_chosen);
            assert_eq!(view.doc.main.paras, before);
            assert_eq!(view.doc.undo_label(), undo);
            let back = quill_formats::load_reported(&destination, true).unwrap().0;
            assert_eq!(
                back.main.paras[0].text,
                "Original sentence. Added sentence."
            );
            view.type_text(" More editing.");
            assert!(
                view.doc.is_modified(),
                "editing the saved file must ask to save again"
            );
            assert!(save_policy(Some(format), false, view.path_chosen, true, Format::Quill).0);
            quill_formats::save(&view.doc, view.path.as_ref().unwrap(), format).unwrap();
            record_saved_file(&mut view, &destination, false);
            assert!(!view.doc.is_modified());
            let back = quill_formats::load_reported(&destination, true).unwrap().0;
            assert!(back.main.paras[0].text.ends_with(" More editing."));
            assert_eq!(std::fs::read(&original).unwrap(), original_bytes);
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    /// A backup open in any window, by any name, is not replaced by a new one.
    #[test]
    fn a_backup_open_in_a_window_is_found() {
        let root = std::env::temp_dir().join(format!("quill-open-backup-{}", std::process::id()));
        std::fs::create_dir_all(root.join("sub")).unwrap();
        for ext in ["docx", "qwp", "rtf"] {
            let path = root.join(format!("Report.{ext}"));
            let backup = root.join(format!("Report.{ext}-backup"));
            std::fs::write(&backup, "old").unwrap();
            let is_open = |open: &[&std::path::Path]| {
                super::backup_is_among(&path, &mut open.iter().copied())
            };
            // Nothing is backed up while there is no file to replace.
            assert!(!is_open(&[&backup]));
            std::fs::write(&path, "now").unwrap();
            assert!(is_open(&[&root.join("Other.docx"), &backup]));
            let other_name = root.join(format!("sub/../Report.{ext}-backup"));
            assert!(is_open(&[&other_name]));
            assert!(!is_open(&[&path, &root.join("Other.docx-backup")]));
            assert!(!super::backup_is_among(
                &backup,
                &mut [backup.as_path()].into_iter()
            ));
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Answers a save's questions from a script and counts each question.
    #[derive(Default)]
    struct Script {
        docx: std::collections::VecDeque<bool>,
        markdown: std::collections::VecDeque<bool>,
        replace: std::collections::VecDeque<bool>,
        format: std::collections::VecDeque<bool>,
        format_asked: usize,
        last_format_warning: Option<String>,
        markdown_asked: usize,
        replace_asked: usize,
    }

    impl super::SavePrompts for Script {
        fn convert_docx(&mut self, _: &str, _: &[&'static str]) -> bool {
            panic!("no question about a converted copy expected");
        }
        fn source_was_changed(&mut self, _: &str) {
            panic!("no changed file expected")
        }
        fn original_is_protected(&mut self, _: &str) {
            panic!("no protected file expected");
        }
        fn backup_is_open(&mut self, _: &str) {
            panic!("no open backup expected");
        }
        fn docx_losses(&mut self, _: &[&'static str]) -> bool {
            self.docx
                .pop_front()
                .expect("an answer for the Word question")
        }
        fn markdown_losses(&mut self, _: &[&'static str]) -> bool {
            self.markdown_asked += 1;
            self.markdown
                .pop_front()
                .expect("an answer for the Markdown question")
        }
        fn format_warning(&mut self, warning: String) -> bool {
            self.format_asked += 1;
            self.last_format_warning = Some(warning);
            self.format
                .pop_front()
                .expect("an answer for the format question")
        }
        fn replace_changed_file(&mut self, _: &str) -> bool {
            self.replace_asked += 1;
            self.replace
                .pop_front()
                .expect("an answer for Replace File")
        }
    }

    /// A bookmark that the new file cannot have is one of the losses that are asked
    /// about. Cancel stops the save.
    #[test]
    fn a_lost_bookmark_can_cancel_a_save() {
        use quill_core::bookmark::{Bookmark, Owner, Side};
        let mut doc = quill_core::text::from_plain_text("My .i.Cats; and");
        doc.main.paras[0].format_range(3, 11, &mut |chp| chp.hidden = true);
        let mark = Bookmark {
            part: "word/document.xml".into(),
            number: "4".into(),
            name: "One".into(),
            owner: Owner::Body,
        };
        let id = doc.add_bookmark(mark).unwrap();
        // It ends in the middle of the index entry.
        for (at, side) in [(0, Side::Start), (7, Side::End)] {
            assert!(doc.main.paras[0].bookmarks.push(at, side, id));
        }
        let view = DocView::new(doc, "Draft.docx".into());
        for (answer, chosen) in [(false, false), (false, true), (true, true)] {
            let mut prompts = Script::default();
            prompts.docx.push_back(answer);
            let path = std::path::Path::new("Draft.docx");
            let asked = super::confirm_save(&view, path, Format::Docx, chosen, &mut prompts);
            assert_eq!(asked.is_ok(), answer);
            assert!(prompts.docx.is_empty());
        }
    }

    #[test]
    fn docx_loss_can_cancel_both_save_and_save_as() {
        let mut view = DocView::new(Document::new(), "Draft.docx".into());
        view.doc.section.margin_page_numbers = true;
        for chosen in [false, true] {
            let mut prompts = Script::default();
            prompts.docx.push_back(false);
            assert!(matches!(
                super::confirm_save(
                    &view,
                    std::path::Path::new("Draft.docx"),
                    Format::Docx,
                    chosen,
                    &mut prompts
                ),
                Err(super::SaveStop::Cancelled)
            ));
            assert!(prompts.docx.is_empty());
        }
    }

    #[test]
    fn moving_the_same_text_to_a_footer_warns_again() {
        let dir = std::env::temp_dir().join(format!("quill-odt-move-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Move.odt");
        let mut view = DocView::new(quill_core::text::from_plain_text("Body"), "Move".into());
        let h = StoryId::Header.header_index();
        let f = StoryId::Footer.header_index();
        view.doc.headers[h] = quill_core::text::from_plain_text("Same").main;
        for chosen in [true, false] {
            if !chosen {
                view.doc.headers.swap(h, f);
            }
            let mut ask = Script::default();
            ask.format.push_back(true);
            let confirmed = super::confirm_save(&view, &path, Format::Odt, chosen, &mut ask)
                .ok()
                .unwrap();
            assert_eq!(ask.format_asked, 1);
            quill_formats::save(&view.doc, &path, Format::Odt).unwrap();
            record_saved_file(&mut view, &path, chosen);
            confirmed.remember(&mut view);
            let back = quill_formats::load(&path).unwrap();
            assert!(back.story_is_empty(StoryId::Header) && back.story_is_empty(StoryId::Footer));
            assert!(
                super::confirm_save(&view, &path, Format::Odt, false, &mut Script::default())
                    .is_ok()
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn plain_odt_save_warns_about_headers_added_after_save_as() {
        use quill_core::{Selection, StoryId, text::from_plain_text};

        let dir = std::env::temp_dir().join(format!("quill-odt-header-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Notes.odt");
        let mut view = DocView::new(from_plain_text("Body"), "Notes".into());
        let mut ask = Script::default();
        ask.format.push_back(true);
        let confirmed = super::confirm_save(&view, &path, Format::Odt, true, &mut ask)
            .ok()
            .unwrap();
        quill_formats::save(&view.doc, &path, Format::Odt).unwrap();
        record_saved_file(&mut view, &path, true);
        confirmed.remember(&mut view);
        let original = std::fs::read(&path).unwrap();
        assert!(
            super::confirm_save(&view, &path, Format::Odt, false, &mut Script::default()).is_ok()
        );

        let at = Position::default();
        let header = StoryId::Header;
        let chp = view.doc.story(header).paras[0].chp_at(0);
        view.doc.begin("Type header", Selection::caret(at));
        let end = view.doc.insert_text(header, at, "New header", chp);
        view.doc.commit(Selection::caret(end));
        let mut ask = Script::default();
        ask.format.push_back(false);
        assert!(super::confirm_save(&view, &path, Format::Odt, false, &mut ask).is_err());
        assert_eq!(ask.format_asked, 1);
        assert_eq!(ask.last_format_warning.as_deref(), Some(super::ODT_HEADERS));
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert!(view.doc.is_modified());

        // Accepting the warning does not count as a completed save.
        let mut ask = Script::default();
        ask.format.push_back(true);
        assert!(super::confirm_save(&view, &path, Format::Odt, false, &mut ask).is_ok());
        assert!(view.odt_warned_headers.is_empty());
        assert_eq!(std::fs::read(&path).unwrap(), original);

        let mut ask = Script::default();
        ask.format.push_back(true);
        let confirmed = super::confirm_save(&view, &path, Format::Odt, false, &mut ask)
            .ok()
            .unwrap();
        assert_eq!(ask.format_asked, 1);
        quill_formats::save(&view.doc, &path, Format::Odt).unwrap();
        record_saved_file(&mut view, &path, false);
        confirmed.remember(&mut view);
        assert_eq!(view.doc.story(header).paras[0].text, "New header");
        assert!(quill_formats::load(&path).unwrap().story_is_empty(header));
        assert!(
            super::confirm_save(&view, &path, Format::Odt, false, &mut Script::default()).is_ok()
        );

        view.doc.begin("Edit header", Selection::caret(end));
        let end = view.doc.insert_text(header, end, " with a new detail", chp);
        view.doc.commit(Selection::caret(end));
        let mut ask = Script::default();
        ask.format.push_back(false);
        assert!(super::confirm_save(&view, &path, Format::Odt, false, &mut ask).is_err());
        assert_eq!(ask.format_asked, 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_citation_added_after_save_as_rtf_is_warned_about_on_the_next_save() {
        use quill_core::sources::{Citation, CitationEntry};
        let dir = std::env::temp_dir().join(format!("quill-rtf-cite-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Notes.rtf");
        std::fs::write(&path, "{\\rtf1 x}").unwrap();
        let mut view = DocView::new(Document::new(), "Notes.rtf".into());
        view.path = Some(path.clone());
        view.disk_stamp = super::disk_stamp(&path);
        // Saved as RTF with no citation: nothing to say.
        let mut ask = Script::default();
        let confirmed = super::confirm_save(&view, &path, Format::Rtf, true, &mut ask)
            .ok()
            .unwrap();
        confirmed.remember(&mut view);
        assert_eq!(ask.format_asked, 0);
        // The first citation, then a plain Save: asked, and a no cancels.
        let chp = view.doc.main.paras[0].chp_at(0);
        view.doc
            .insert_citation(
                quill_core::Position::new(0, 0),
                chp,
                Citation {
                    entries: vec![CitationEntry::new("a")],
                },
            )
            .unwrap();
        let mut ask = Script::default();
        ask.format.push_back(false);
        assert!(super::confirm_save(&view, &path, Format::Rtf, false, &mut ask).is_err());
        assert_eq!(ask.format_asked, 1);
        // A yes that saves is remembered; the next Save does not ask again.
        let mut ask = Script::default();
        ask.format.push_back(true);
        let confirmed = super::confirm_save(&view, &path, Format::Rtf, false, &mut ask)
            .ok()
            .unwrap();
        confirmed.remember(&mut view);
        let mut ask = Script::default();
        assert!(super::confirm_save(&view, &path, Format::Rtf, false, &mut ask).is_ok());
        assert_eq!(ask.format_asked, 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn markdown_losses_are_remembered_only_by_a_save_that_happened() {
        let dir = std::env::temp_dir().join(format!("quill-md-warned-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Notes.md");
        std::fs::write(&path, "one").unwrap();
        let mut view = DocView::new(Document::new(), "Notes.md".into());
        view.path = Some(path.clone());
        view.disk_stamp = super::disk_stamp(&path);
        // A feature Markdown cannot carry, added to a document that had none.
        view.doc.summary.title = "Draft".into();
        let md = Format::Markdown;

        // Accept the Markdown warning, but something else has changed the
        // file and the person cancels Replace File: nothing was saved.
        std::fs::write(&path, "changed elsewhere").unwrap();
        let mut ask = Script::default();
        ask.markdown.push_back(true);
        ask.replace.push_back(false);
        assert!(super::confirm_save(&view, &path, md, false, &mut ask).is_err());
        assert_eq!((ask.markdown_asked, ask.replace_asked), (1, 1));

        // Saving again must warn again: the first attempt wrote nothing.
        let mut ask = Script::default();
        ask.markdown.push_back(true);
        ask.replace.push_back(true);
        let confirmed =
            super::confirm_save(&view, &path, md, false, &mut ask).expect("accepted both");
        assert_eq!(
            (ask.markdown_asked, ask.replace_asked),
            (1, 1),
            "the warning came back after a cancelled save"
        );

        // The save happened, as save() records it: now the same losses are
        // not asked about again.
        record_saved_file(&mut view, &path, false);
        confirmed.remember(&mut view);
        let mut ask = Script::default();
        assert!(super::confirm_save(&view, &path, md, false, &mut ask).is_ok());
        assert_eq!((ask.markdown_asked, ask.replace_asked), (0, 0));
        // A newly added unsupported feature is a new loss and asks again.
        view.doc.section.columns = 2;
        let mut ask = Script::default();
        ask.markdown.push_back(true);
        assert!(super::confirm_save(&view, &path, md, false, &mut ask).is_ok());
        assert_eq!(ask.markdown_asked, 1);
        // And a person who declines is not asked a second thing.
        let mut ask = Script::default();
        ask.markdown.push_back(false);
        assert!(super::confirm_save(&view, &path, md, false, &mut ask).is_err());
        assert_eq!(ask.replace_asked, 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A two-section document, the first with text in an installed font,
    /// whose second section owns its headers and footers. `fill` changes the
    /// second section's header story.
    fn second_section_owns_its_header(
        fill: impl FnOnce(&mut Document, &mut quill_core::Story),
    ) -> Document {
        let mut doc = Document::new();
        let times = doc.font_id("Times");
        let chp = quill_core::CharProps {
            font: times,
            ..doc.styles.get(0).chp
        };
        doc.main.paras[0].insert(0, "Body text", chp);
        doc.insert_section_break(Position::new(0, 4));
        let mut header = quill_core::text::from_plain_text("").main;
        fill(&mut doc, &mut header);
        let mut set = vec![quill_core::text::from_plain_text("").main; 6];
        set[0] = header;
        doc.section.headers = Some(std::sync::Arc::new(set));
        doc
    }

    #[test]
    fn plain_odt_save_also_warns_about_a_later_sections_own_header() {
        use std::path::Path;

        let doc = second_section_owns_its_header(|_, header| {
            *header = quill_core::text::from_plain_text("Second section").main;
        });
        assert!(doc.story_is_empty(quill_core::StoryId::Header));
        let view = DocView::new(doc, "Notes.odt".into());
        let mut ask = Script::default();
        ask.format.push_back(false);
        assert!(
            super::confirm_save(&view, Path::new("Notes.odt"), Format::Odt, false, &mut ask)
                .is_err()
        );
        assert_eq!(ask.last_format_warning.as_deref(), Some(super::ODT_HEADERS));
    }

    #[test]
    fn a_font_only_in_a_section_owned_header_is_reported_missing() {
        let fonts = quill_layout::Fonts::new(quill_layout::Catalog::from_files(&[(
            "Times",
            std::path::PathBuf::from("unused.ttf"),
            0,
            400,
            false,
        )]));
        let doc = second_section_owns_its_header(|doc, header| {
            let zapfino = doc.font_id("Zapfino");
            let chp = quill_core::CharProps {
                font: zapfino,
                ..doc.styles.get(0).chp
            };
            header.paras[0].insert(0, "Chapter two", chp);
        });
        assert_eq!(
            super::missing_fonts(&doc, &fonts),
            [("Zapfino".to_string(), "Times".to_string())]
        );
    }

    #[test]
    fn a_margin_frame_only_in_a_section_owned_header_is_named_by_the_docx_warning() {
        let doc = second_section_owns_its_header(|_, header| {
            header.paras[0].pap.frame = Some(quill_core::Frame {
                v: quill_core::FrameV::At(720),
                v_rel: quill_core::FrameRel::Margin,
                ..Default::default()
            });
        });
        assert_eq!(
            docx_word_rewrite_losses(&doc),
            ["• Frame positions relative to the vertical margin"]
        );
    }

    #[test]
    fn replacing_a_font_found_in_a_section_owned_header_can_be_undone() {
        let fonts = quill_layout::Fonts::new(quill_layout::Catalog::from_files(&[(
            "Times",
            std::path::PathBuf::from("unused.ttf"),
            0,
            400,
            false,
        )]));
        let mut doc = second_section_owns_its_header(|doc, header| {
            let zapfino = doc.font_id("Zapfino");
            let chp = quill_core::CharProps {
                font: zapfino,
                ..doc.styles.get(0).chp
            };
            header.paras[0].insert(0, "Chapter two", chp);
        });
        let missing = super::missing_fonts(&doc, &fonts);
        assert_eq!(missing.len(), 1);
        let (zapfino, times) = (doc.font_id("Zapfino"), doc.font_id("Times"));
        let sel = quill_core::Selection::default();
        doc.begin("Replace Fonts", sel);
        doc.replace_font(&[zapfino], times);
        doc.commit(sel);
        assert!(super::missing_fonts(&doc, &fonts).is_empty());
        doc.undo();
        assert_eq!(super::missing_fonts(&doc, &fonts), missing);
    }

    #[test]
    fn linked_headers_are_reported_once() {
        let fonts = quill_layout::Fonts::new(quill_layout::Catalog::from_files(&[(
            "Times",
            std::path::PathBuf::from("unused.ttf"),
            0,
            400,
            false,
        )]));
        // Three sections; the headers in the first are shown by the others
        // (Same as Previous), so they are stored once.
        let mut doc = Document::new();
        let times = doc.font_id("Times");
        let zapfino = doc.font_id("Zapfino");
        let body = quill_core::CharProps {
            font: times,
            ..doc.styles.get(0).chp
        };
        doc.main.paras[0].insert(0, "Body text", body);
        doc.insert_section_break(Position::new(0, 2));
        doc.insert_section_break(Position::new(1, 1));
        let chp = quill_core::CharProps {
            font: zapfino,
            ..doc.styles.get(0).chp
        };
        doc.headers[0].paras[0].insert(0, "Running head", chp);
        doc.headers[0].paras[0].pap.frame = Some(quill_core::Frame {
            v: quill_core::FrameV::At(720),
            v_rel: quill_core::FrameRel::Margin,
            ..Default::default()
        });
        assert_eq!(doc.sections().len(), 3);
        assert_eq!(
            super::missing_fonts(&doc, &fonts),
            [("Zapfino".to_string(), "Times".to_string())]
        );
        assert_eq!(
            docx_word_rewrite_losses(&doc),
            ["• Frame positions relative to the vertical margin"]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_markdown_save_asks_for_the_pictures_folder_only_when_that_was_refused() {
        use std::os::unix::fs::PermissionsExt;
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
        let dir = std::env::temp_dir().join(format!("quill-md-denied-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        if std::fs::write(dir.join("probe"), b"x").is_ok() {
            // Running as a user who can write anywhere: nothing to refuse.
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        let path = dir.join("Notes.md");
        let md = Format::Markdown;
        // A document with a picture: the pictures folder is refused.
        let (doc, _) = quill_formats::markdown::read(
            &format!("One ![a][d].\n\n[d]: data:image/png;base64,{png}\n"),
            None,
        );
        let failure = quill_formats::save_checked(&doc, &path, md).unwrap_err();
        assert!(
            matches!(failure, quill_formats::SaveFailure::PictureFolderDenied(_)),
            "{failure}"
        );
        // A document without pictures has no pictures folder: when the file
        // itself is refused, that is the error.
        let mut plain = DocView::new(Document::new(), "Notes.md".into());
        plain.type_text("Just text");
        let failure = quill_formats::save_checked(&plain.doc, &path, md).unwrap_err();
        assert!(!matches!(
            failure,
            quill_formats::SaveFailure::PictureFolderDenied(_)
        ));
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_outside_pictures_list_shows_fifteen_and_counts_the_rest() {
        let paths: Vec<std::path::PathBuf> = (0..17)
            .map(|n| std::path::PathBuf::from(format!("/p/{n}.png")))
            .collect();
        let list = super::path_list(&paths, 15);
        assert_eq!(list.lines().count(), 16);
        assert!(list.starts_with("/p/0.png\n/p/1.png"));
        assert!(list.ends_with("/p/14.png\n2 more."));
        assert_eq!(super::path_list(&paths[..1], 15), "/p/0.png");
    }
}
