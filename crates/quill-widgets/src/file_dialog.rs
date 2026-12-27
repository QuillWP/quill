//! File dialogs and message boxes for Windows and Linux (the Mac has its own
//! panels, and uses `rfd` for Open).
//!
//! Off Linux these are `rfd`'s. On Linux Quill draws them itself with GTK, on
//! the main thread: `rfd`'s GTK backend runs every dialog on a thread of its
//! own and waits for it, and when the program already uses GTK on the main
//! thread (as it does, to host its window) the dialog never appears and the
//! program freezes with a CPU at 100%. The Open dialog of a build on Ubuntu
//! 24.04 showed exactly that in the `--with-events` log: "begin: Open file
//! dialog" with no "end".

use std::path::{Path, PathBuf};

/// The part of `rfd::FileDialog` that Quill uses.
#[derive(Clone, Debug, Default)]
pub struct FileDialog {
    title: String,
    /// Each filter's name and its extensions, without dots. "*" means any.
    filters: Vec<(String, Vec<String>)>,
    directory: Option<PathBuf>,
    file_name: Option<String>,
}

impl FileDialog {
    pub fn new() -> FileDialog {
        FileDialog::default()
    }

    pub fn set_title(mut self, title: impl Into<String>) -> FileDialog {
        self.title = title.into();
        self
    }

    pub fn add_filter(mut self, name: impl Into<String>, extensions: &[&str]) -> FileDialog {
        self.filters.push((
            name.into(),
            extensions.iter().map(|e| (*e).to_string()).collect(),
        ));
        self
    }

    pub fn set_directory(mut self, directory: impl AsRef<Path>) -> FileDialog {
        self.directory = Some(directory.as_ref().to_path_buf());
        self
    }

    pub fn set_file_name(mut self, name: impl Into<String>) -> FileDialog {
        self.file_name = Some(name.into());
        self
    }

    pub fn pick_file(self) -> Option<PathBuf> {
        if quill_base::system_reach::held_back() {
            return None;
        }
        #[cfg(target_os = "linux")]
        {
            gtk_dialogs::choose(&self, gtk_dialogs::Kind::Open, false)
                .into_iter()
                .next()
        }
        #[cfg(not(any(target_os = "linux", target_os = "wasi")))]
        {
            native(move |owner| self.rfd(owner).pick_file())
        }
        #[cfg(target_os = "wasi")]
        {
            web::open(&self, false).into_iter().next()
        }
    }

    // The Mac's Open uses mac_open_panel, for its Open as Copy checkbox.
    #[cfg(not(target_os = "macos"))]
    pub fn pick_files(self) -> Option<Vec<PathBuf>> {
        if quill_base::system_reach::held_back() {
            return None;
        }
        #[cfg(target_os = "linux")]
        {
            let files = gtk_dialogs::choose(&self, gtk_dialogs::Kind::Open, true);
            (!files.is_empty()).then_some(files)
        }
        #[cfg(not(any(target_os = "linux", target_os = "wasi")))]
        {
            native(move |owner| self.rfd(owner).pick_files())
        }
        #[cfg(target_os = "wasi")]
        {
            let files = web::open(&self, true);
            (!files.is_empty()).then_some(files)
        }
    }

    pub fn save_file(self) -> Option<PathBuf> {
        if quill_base::system_reach::held_back() {
            return None;
        }
        #[cfg(target_os = "linux")]
        {
            gtk_dialogs::choose(&self, gtk_dialogs::Kind::Save, false)
                .into_iter()
                .next()
        }
        #[cfg(not(any(target_os = "linux", target_os = "wasi")))]
        {
            native(move |owner| self.rfd(owner).save_file())
        }
        #[cfg(target_os = "wasi")]
        {
            web::save(&self)
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub fn pick_folder(self) -> Option<PathBuf> {
        if quill_base::system_reach::held_back() {
            return None;
        }
        #[cfg(target_os = "linux")]
        {
            gtk_dialogs::choose(&self, gtk_dialogs::Kind::Folder, false)
                .into_iter()
                .next()
        }
        #[cfg(not(any(target_os = "linux", target_os = "wasi")))]
        {
            native(move |owner| self.rfd(owner).pick_folder())
        }
        // A page is given files, never a folder.
        #[cfg(target_os = "wasi")]
        {
            None
        }
    }

    #[cfg(not(any(target_os = "linux", target_os = "wasi")))]
    fn rfd(&self, owner: Owner) -> rfd::FileDialog {
        let mut d = rfd::FileDialog::new().set_title(&self.title);
        #[cfg(windows)]
        if let Some(owner) = owner {
            d = d.set_parent(&owner);
        }
        #[cfg(target_os = "macos")]
        let () = owner;
        for (name, extensions) in &self.filters {
            d = d.add_filter(name, extensions);
        }
        if let Some(directory) = &self.directory {
            d = d.set_directory(directory);
        }
        if let Some(name) = &self.file_name {
            d = d.set_file_name(name);
        }
        d
    }
}

/// The window a dialog belongs to. Only Windows gives one; the Mac's
/// dialogs find their window themselves.
#[cfg(windows)]
type Owner = Option<crate::win_modal::Owner>;
#[cfg(target_os = "macos")]
type Owner = ();

/// Run a native dialog. On Windows that is on a thread of its own, owned by
/// the document window, while this one keeps answering messages (see
/// `win_modal`). The Mac needs its dialogs on the main thread.
#[cfg(not(any(target_os = "linux", target_os = "wasi")))]
fn native<T: Send>(show: impl FnOnce(Owner) -> T + Send) -> T {
    #[cfg(windows)]
    {
        quill_base::ev!("file dialog: showing on its own thread");
        crate::win_modal::run(show).unwrap_or_else(|_| panic!("the file dialog thread panicked"))
    }
    #[cfg(not(windows))]
    {
        show(())
    }
}

/// Show a message box and wait for the answer, as `rfd::MessageDialog` does.
#[cfg(not(target_os = "macos"))]
pub fn message(
    level: rfd::MessageLevel,
    title: &str,
    text: &str,
    buttons: rfd::MessageButtons,
) -> rfd::MessageDialogResult {
    #[cfg(target_os = "linux")]
    {
        gtk_dialogs::message(level, title, text, buttons)
    }
    #[cfg(windows)]
    {
        win_message::show(level, title, text, buttons)
    }
    #[cfg(target_os = "wasi")]
    {
        web::message(level, title, text, buttons)
    }
    #[cfg(not(any(target_os = "linux", target_os = "wasi", windows)))]
    {
        rfd::MessageDialog::new()
            .set_level(level)
            .set_title(title)
            .set_description(text)
            .set_buttons(buttons)
            .show()
    }
}

/// Button labels left to right with what each one answers.
#[cfg(any(windows, target_os = "wasi"))]
fn choices(buttons: rfd::MessageButtons) -> Vec<(String, rfd::MessageDialogResult)> {
    use rfd::{MessageButtons as B, MessageDialogResult as R};
    match buttons {
        B::Ok => vec![("OK".into(), R::Ok)],
        B::OkCancel => vec![("OK".into(), R::Ok), ("Cancel".into(), R::Cancel)],
        B::YesNo => vec![("Yes".into(), R::Yes), ("No".into(), R::No)],
        B::YesNoCancel => vec![
            ("Yes".into(), R::Yes),
            ("No".into(), R::No),
            ("Cancel".into(), R::Cancel),
        ],
        B::OkCustom(ok) => vec![(ok.clone(), R::Custom(ok))],
        B::OkCancelCustom(ok, cancel) => vec![
            (ok.clone(), R::Custom(ok)),
            (cancel.clone(), R::Custom(cancel)),
        ],
        B::YesNoCancelCustom(yes, no, cancel) => vec![
            (yes.clone(), R::Custom(yes)),
            (no.clone(), R::Custom(no)),
            (cancel.clone(), R::Custom(cancel)),
        ],
    }
}

/// Dialogs the browser page shows.
#[cfg(target_os = "wasi")]
mod web {
    use super::FileDialog;
    use quill_web_host as host;
    use rfd::{MessageButtons, MessageDialogResult, MessageLevel};
    use std::path::PathBuf;

    pub fn open(d: &FileDialog, multiple: bool) -> Vec<PathBuf> {
        let extensions: Vec<&str> = d
            .filters
            .iter()
            .flat_map(|(_, e)| e.iter().map(String::as_str))
            .collect();
        host::pick_open(&d.title, &extensions, multiple)
            .into_iter()
            .map(PathBuf::from)
            .collect()
    }

    pub fn save(d: &FileDialog) -> Option<PathBuf> {
        let kinds: Vec<(&str, &str)> = d
            .filters
            .iter()
            .filter_map(|(name, e)| Some((name.as_str(), e.first()?.as_str())))
            .collect();
        let name = d.file_name.as_deref().unwrap_or_default();
        host::pick_save(&d.title, name, &kinds).map(PathBuf::from)
    }

    /// Closing the box without a button is the same as Cancel.
    pub fn message(
        level: MessageLevel,
        title: &str,
        text: &str,
        buttons: MessageButtons,
    ) -> MessageDialogResult {
        let level = match level {
            MessageLevel::Info => "info",
            MessageLevel::Warning => "warning",
            MessageLevel::Error => "error",
        };
        let choices = super::choices(buttons);
        let labels: Vec<&str> = choices.iter().map(|(label, _)| label.as_str()).collect();
        host::message(level, title, text, &labels)
            .and_then(|i| choices.get(i))
            .map_or(MessageDialogResult::Cancel, |(_, answer)| answer.clone())
    }
}

/// Windows message boxes. rfd's build here has no custom button text, so
/// Quill shows its own task dialog. This keeps the button labels.
#[cfg(windows)]
mod win_message {
    use crate::win_modal::Owner;
    use rfd::{MessageButtons as B, MessageDialogResult as R, MessageLevel};
    use windows::Win32::UI::Controls::{
        TASKDIALOG_BUTTON, TASKDIALOGCONFIG, TD_ERROR_ICON, TD_INFORMATION_ICON, TD_WARNING_ICON,
        TDF_ALLOW_DIALOG_CANCELLATION, TDF_POSITION_RELATIVE_TO_WINDOW, TaskDialogIndirect,
    };
    use windows::core::{HSTRING, PCWSTR};

    /// Show the box on a thread of its own, owned by the document window and
    /// centered on it, while this one keeps answering messages (see
    /// `win_modal`).
    pub fn show(level: MessageLevel, title: &str, text: &str, buttons: B) -> R {
        let (title, text) = (title.to_string(), text.to_string());
        crate::win_modal::run(move |owner| run(level, (&title, &text), buttons, owner))
            .unwrap_or(R::Cancel)
    }

    fn run(
        level: MessageLevel,
        (title, text): (&str, &str),
        buttons: B,
        owner: Option<Owner>,
    ) -> R {
        quill_base::ev!("Windows message box: showing on its own thread");
        let choices = super::choices(buttons);
        let labels: Vec<HSTRING> = choices
            .iter()
            .map(|(l, _)| HSTRING::from(l.as_str()))
            .collect();
        // Ids start at 100 so they never collide with the stock IDOK/IDCANCEL.
        let list: Vec<TASKDIALOG_BUTTON> = labels
            .iter()
            .enumerate()
            .map(|(i, l)| TASKDIALOG_BUTTON {
                nButtonID: 100 + i as i32,
                pszButtonText: PCWSTR(l.as_ptr()),
            })
            .collect();
        let title = HSTRING::from(title);
        let text = HSTRING::from(text);
        let mut config: TASKDIALOGCONFIG = unsafe { std::mem::zeroed() };
        config.cbSize = std::mem::size_of::<TASKDIALOGCONFIG>() as u32;
        config.dwFlags = TDF_ALLOW_DIALOG_CANCELLATION;
        if let Some(owner) = owner {
            config.hwndParent = owner.hwnd();
            // The struct is packed, so no `|=` (it would borrow the field).
            config.dwFlags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW;
        }
        config.pszWindowTitle = PCWSTR(title.as_ptr());
        config.pszContent = PCWSTR(text.as_ptr());
        config.Anonymous1.pszMainIcon = match level {
            MessageLevel::Info => TD_INFORMATION_ICON,
            MessageLevel::Warning => TD_WARNING_ICON,
            MessageLevel::Error => TD_ERROR_ICON,
        };
        config.cButtons = list.len() as u32;
        config.pButtons = list.as_ptr();
        let mut chosen = 0i32;
        let done = unsafe { TaskDialogIndirect(&config, Some(&mut chosen), None, None) };
        quill_base::ev!("Windows message box returned {done:?}, button {chosen}");
        if done.is_err() {
            return R::Cancel;
        }
        match usize::try_from(chosen - 100)
            .ok()
            .and_then(|i| choices.get(i))
        {
            Some((_, answer)) => answer.clone(),
            // Closed with the X or Escape: the same as Cancel.
            None => R::Cancel,
        }
    }
}

#[cfg(target_os = "linux")]
mod gtk_dialogs {
    use super::FileDialog;
    use gtk::prelude::*;
    use rfd::{MessageButtons as B, MessageDialogResult as R, MessageLevel};
    use std::path::PathBuf;

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub enum Kind {
        Open,
        Save,
        Folder,
    }

    /// Run a GTK file chooser on this (the main) thread. Empty when canceled.
    pub fn choose(d: &FileDialog, kind: Kind, multiple: bool) -> Vec<PathBuf> {
        if !gtk::is_initialized_main_thread() {
            return Vec::new();
        }
        let (action, accept) = match kind {
            Kind::Open => (gtk::FileChooserAction::Open, "_Open"),
            Kind::Save => (gtk::FileChooserAction::Save, "_Save"),
            Kind::Folder => (gtk::FileChooserAction::SelectFolder, "_Select"),
        };
        let dialog = gtk::FileChooserDialog::new(Some(&d.title), active_window().as_ref(), action);
        dialog.add_button("_Cancel", gtk::ResponseType::Cancel);
        dialog.add_button(accept, gtk::ResponseType::Accept);
        dialog.set_default_response(gtk::ResponseType::Accept);
        dialog.set_select_multiple(multiple);
        if kind == Kind::Save {
            dialog.set_do_overwrite_confirmation(true);
        }
        // Each filter with the extension it stands for, for naming a saved file.
        let mut filters: Vec<(gtk::FileFilter, Option<String>)> = Vec::new();
        for (name, extensions) in &d.filters {
            let filter = gtk::FileFilter::new();
            filter.set_name(Some(name));
            for e in extensions {
                if e == "*" {
                    filter.add_pattern("*");
                } else {
                    filter.add_pattern(&format!("*.{}", e.to_lowercase()));
                    filter.add_pattern(&format!("*.{}", e.to_uppercase()));
                }
            }
            dialog.add_filter(filter.clone());
            let first = extensions
                .iter()
                .find(|e| *e != "*")
                .map(|e| e.to_lowercase());
            filters.push((filter, first));
        }
        if let Some((first, _)) = filters.first() {
            dialog.set_filter(first);
        }
        // In Save As the filter is the file type: choosing one changes the
        // name's extension to match, as the Mac's save panel does.
        if kind == Kind::Save {
            let filters = filters.clone();
            dialog.connect_notify_local(Some("filter"), move |dialog, _| {
                let Some(current) = dialog.filter() else {
                    return;
                };
                let Some((_, Some(ext))) = filters.iter().find(|(f, _)| *f == current) else {
                    return;
                };
                if let Some(name) = dialog.current_name() {
                    let name = name.to_string();
                    let stem = match name.rsplit_once('.') {
                        Some((stem, _)) if !stem.is_empty() => stem,
                        _ => name.as_str(),
                    };
                    dialog.set_current_name(&format!("{stem}.{ext}"));
                }
            });
        }
        if let Some(directory) = &d.directory {
            let _ = dialog.set_current_folder(directory);
        }
        if let Some(name) = &d.file_name {
            dialog.set_current_name(name);
        }
        let files = loop {
            if dialog.run() != gtk::ResponseType::Accept {
                break Vec::new();
            }
            let mut files = dialog.filenames();
            // A name typed with no extension takes the chosen file type's.
            // GTK asked about replacing the name as typed, so ask about the
            // longer one, and on No leave the panel open.
            let mut taken = None;
            if kind == Kind::Save
                && let Some(current) = dialog.filter()
                && let Some((_, Some(ext))) = filters.iter().find(|(f, _)| *f == current)
            {
                for path in &mut files {
                    if path.extension().is_none() {
                        path.set_extension(ext);
                        if path.exists() {
                            taken = Some(path.clone());
                        }
                    }
                }
            }
            if taken.is_none_or(|path| may_replace(&dialog, &path)) {
                break files;
            }
        };
        dismiss(&dialog);
        files
    }

    /// Asks over the save panel whether to replace the file at `path`.
    fn may_replace(panel: &gtk::FileChooserDialog, path: &std::path::Path) -> bool {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let ask = gtk::MessageDialog::new(
            Some(panel),
            gtk::DialogFlags::MODAL,
            gtk::MessageType::Question,
            gtk::ButtonsType::None,
            &format!(
                "A file named \u{201c}{name}\u{201d} already exists. Do you want to replace it?"
            ),
        );
        ask.set_secondary_text(Some("Replacing it will overwrite its contents."));
        ask.add_button("_Cancel", gtk::ResponseType::Cancel);
        ask.add_button("_Replace", gtk::ResponseType::Accept);
        ask.set_default_response(gtk::ResponseType::Cancel);
        let answer = ask.run();
        dismiss(&ask);
        answer == gtk::ResponseType::Accept
    }

    /// The window being used, which a dialog opens over and stays with.
    fn active_window() -> Option<gtk::Window> {
        gtk::Window::list_toplevels()
            .into_iter()
            .filter_map(|w| w.downcast::<gtk::Window>().ok())
            .find(|w| w.is_active() && w.is_visible())
    }

    /// Take a finished dialog off the screen for good. Closing a window only
    /// asks GTK to; until the main loop runs it stays up and keeps its grab
    /// on the keyboard and mouse, so the document window would get no input
    /// while Quill carries on with the answer. Destroying it releases the
    /// grab, and GTK's pending events are run so the window really goes.
    fn dismiss(dialog: &(impl IsA<gtk::Window> + IsA<gtk::Widget>)) {
        dialog.hide();
        // SAFETY: nothing uses the dialog after this; it is dropped by the
        // caller straight away.
        unsafe { dialog.destroy() };
        let mut handled = 0;
        for _ in 0..200 {
            if !gtk::events_pending() {
                break;
            }
            gtk::main_iteration_do(false);
            handled += 1;
        }
        quill_base::ev!("GTK dialog destroyed, {handled} pending events run");
    }

    /// Run a GTK message box on this thread and say which button was used.
    pub fn message(level: MessageLevel, title: &str, text: &str, buttons: B) -> R {
        // GTK could not start. Say it where a terminal shows it.
        if !gtk::is_initialized_main_thread() {
            eprintln!("quill: {text}");
            return R::Cancel;
        }
        let kind = match level {
            MessageLevel::Info => gtk::MessageType::Info,
            MessageLevel::Warning => gtk::MessageType::Warning,
            MessageLevel::Error => gtk::MessageType::Error,
        };
        // Buttons left to right as GTK wants them (the default last), each with
        // what rfd would answer for it.
        let choices: Vec<(String, R)> = match buttons {
            B::Ok => vec![("_OK".into(), R::Ok)],
            B::OkCancel => vec![("_Cancel".into(), R::Cancel), ("_OK".into(), R::Ok)],
            B::YesNo => vec![("_No".into(), R::No), ("_Yes".into(), R::Yes)],
            B::YesNoCancel => vec![
                ("_Cancel".into(), R::Cancel),
                ("_No".into(), R::No),
                ("_Yes".into(), R::Yes),
            ],
            B::OkCustom(ok) => vec![(ok.clone(), R::Custom(ok))],
            B::OkCancelCustom(ok, cancel) => {
                vec![
                    (cancel.clone(), R::Custom(cancel)),
                    (ok.clone(), R::Custom(ok)),
                ]
            }
            B::YesNoCancelCustom(yes, no, cancel) => vec![
                (cancel.clone(), R::Custom(cancel)),
                (no.clone(), R::Custom(no)),
                (yes.clone(), R::Custom(yes)),
            ],
        };
        // The message, then after a blank line what more there is to say,
        // which GTK shows smaller under it.
        let (message, detail) = match text.split_once("\n\n") {
            Some((message, detail)) => (message, Some(detail)),
            None => (text, None),
        };
        let dialog = gtk::MessageDialog::new(
            active_window().as_ref(),
            gtk::DialogFlags::MODAL,
            kind,
            gtk::ButtonsType::None,
            message,
        );
        dialog.set_secondary_text(detail);
        dialog.set_title(title);
        for (i, (label, _)) in choices.iter().enumerate() {
            let button = dialog.add_button(label, gtk::ResponseType::Other(i as u16));
            if i + 1 == choices.len() {
                button.style_context().add_class("suggested-action");
            }
        }
        dialog.set_default_response(gtk::ResponseType::Other(choices.len() as u16 - 1));
        let answer = dialog.run();
        dismiss(&dialog);
        match answer {
            gtk::ResponseType::Other(i) => choices
                .into_iter()
                .nth(i as usize)
                .map_or(R::Cancel, |(_, result)| result),
            _ if choices.len() == 1 => choices.into_iter().next().map_or(R::Cancel, |(_, r)| r),
            _ => R::Cancel,
        }
    }
}
