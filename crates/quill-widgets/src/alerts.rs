//! Message boxes: errors, warnings and questions.

use quill_core::APP_NAME;
// These message boxes, and every rfd file dialog, run modally inside winit's
// event handler. On the Mac that only works because of the patched winit in
// vendor/winit: unpatched, a click while one is up crashes Quill. See
// vendor/README.md before upgrading winit.

/// Show a message box and wait for the answer.
pub fn message_box(
    level: rfd::MessageLevel,
    title: &str,
    text: impl AsRef<str>,
    buttons: rfd::MessageButtons,
) -> rfd::MessageDialogResult {
    if quill_base::system_reach::held_back() {
        return rfd::MessageDialogResult::Cancel;
    }
    let what = format!(
        "message box {title:?}: {}",
        quill_base::events::short(text.as_ref())
    );
    quill_base::events::timed(&what, || {
        #[cfg(target_os = "macos")]
        {
            crate::mac_alert::show(level, title, text.as_ref(), buttons)
        }
        #[cfg(not(target_os = "macos"))]
        {
            crate::file_dialog::message(level, title, text.as_ref(), buttons)
        }
    })
}

/// Ask a question with `yes` and Cancel; true for `yes`.
pub fn ask(message: &str, detail: &str, yes: &str) -> bool {
    let answer = message_box(
        rfd::MessageLevel::Warning,
        APP_NAME,
        format!("{message}\n\n{detail}"),
        rfd::MessageButtons::OkCancelCustom(yes.into(), "Cancel".into()),
    );
    matches!(answer, rfd::MessageDialogResult::Custom(ref b) if b == yes)
        || matches!(answer, rfd::MessageDialogResult::Ok)
}

/// Ask whether to include more than was selected: Some(true) for yes,
/// Some(false) for the selection only, None for Cancel.
pub fn ask_include(message: &str, detail: &str, yes: &str, no: &str) -> Option<bool> {
    let answer = message_box(
        rfd::MessageLevel::Info,
        APP_NAME,
        format!("{message}\n\n{detail}"),
        rfd::MessageButtons::YesNoCancelCustom(yes.into(), no.into(), "Cancel".into()),
    );
    match answer {
        rfd::MessageDialogResult::Yes => Some(true),
        rfd::MessageDialogResult::No => Some(false),
        rfd::MessageDialogResult::Custom(choice) if choice == yes => Some(true),
        rfd::MessageDialogResult::Custom(choice) if choice == no => Some(false),
        _ => None,
    }
}

pub fn alert(message: &str, detail: &str) {
    message_box(
        rfd::MessageLevel::Error,
        APP_NAME,
        format!("{message}\n\n{detail}"),
        rfd::MessageButtons::Ok,
    );
}

/// A question with `ok` and Cancel that offers "Don't show this again".
/// Says whether `ok` was chosen and whether the box was ticked. Off the Mac
/// there is no checkbox yet, so it is never ticked.
pub fn confirm_once(message: &str, detail: &str, ok: &str) -> (bool, bool) {
    if quill_base::system_reach::held_back() {
        return (false, false);
    }
    #[cfg(target_os = "macos")]
    {
        crate::mac_alert::confirm_with_checkbox(message, detail, ok, "Don't show this again")
    }
    #[cfg(not(target_os = "macos"))]
    {
        (ask(message, detail, ok), false)
    }
}

/// A warning the person should read but that does not stop anything.
pub fn warn(message: &str, detail: &str) {
    message_box(
        rfd::MessageLevel::Warning,
        APP_NAME,
        format!("{message}\n\n{detail}"),
        rfd::MessageButtons::Ok,
    );
}
