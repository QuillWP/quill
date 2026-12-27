//! What the document view asks the person part-way through a change: whether
//! to go ahead with a paste, a wider table or an update of the contents. The
//! view says what to ask, and the program that shows it says how, so the view
//! needs no message boxes of its own.

use std::cell::Cell;
use std::sync::OnceLock;

/// How the program asks. Each call waits for the person's answer.
pub struct Questions {
    /// A message, its detail and the button that goes ahead, beside Cancel.
    /// True to go ahead.
    pub ask: fn(&str, &str, &str) -> bool,
    /// Whether to include more than was selected, with the names of the
    /// buttons for yes and no. None for Cancel.
    pub ask_include: fn(&str, &str, &str, &str) -> Option<bool>,
    /// Like `ask`, with "Don't show this again": whether to go ahead, and
    /// whether that box was ticked.
    pub confirm_once: fn(&str, &str, &str) -> (bool, bool),
    /// Pasted text names these fonts, which are missing, and the font at the
    /// insertion point is the second. Some(false) keeps their names,
    /// Some(true) pastes and then offers to replace them, None cancels.
    pub missing_fonts: fn(&[String], &str) -> Option<bool>,
}

static ASKER: OnceLock<Questions> = OnceLock::new();

thread_local! {
    static GO_AHEAD: Cell<bool> = const { Cell::new(true) };
    static FONTS: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Ask the person this way from now on. `main` calls this at the start. A
/// test never does, so its questions are answered at once, as
/// `set_test_answer` last said.
pub fn set_asker(questions: Questions) {
    let _ = ASKER.set(questions);
}

/// What `ask` answers in this thread's test: true unless this says otherwise.
pub fn set_test_answer(go_ahead: bool) {
    GO_AHEAD.set(go_ahead);
}

/// What the next question about missing fonts answers in this thread's test.
/// The ones after it are canceled, as they are without this.
pub fn set_test_fonts_answer(replace: bool) {
    FONTS.set(Some(replace));
}

pub fn ask(message: &str, detail: &str, yes: &str) -> bool {
    match ASKER.get() {
        Some(q) => (q.ask)(message, detail, yes),
        None => GO_AHEAD.get(),
    }
}

pub fn ask_include(message: &str, detail: &str, yes: &str, no: &str) -> Option<bool> {
    match ASKER.get() {
        Some(q) => (q.ask_include)(message, detail, yes, no),
        None => Some(false),
    }
}

pub fn confirm_once(message: &str, detail: &str, ok: &str) -> (bool, bool) {
    match ASKER.get() {
        Some(q) => (q.confirm_once)(message, detail, ok),
        None => (false, false),
    }
}

pub fn missing_fonts(missing: &[String], font: &str) -> Option<bool> {
    match ASKER.get() {
        Some(q) => (q.missing_fonts)(missing, font),
        None => FONTS.take(),
    }
}
