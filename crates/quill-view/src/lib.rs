//! The document view: laying out, drawing, editing and searching a document,
//! writing it as a PDF, and the clipboard and spelling services that takes.
//! Nothing here knows about the window, dialogs or menus: a command that needs
//! one returns an `Effect`, and a question part-way through a change goes
//! through `questions`.

// In a browser page these stand in for the desktop crates (docs/web.md).
#[cfg(target_os = "wasi")]
extern crate quill_web_arboard as arboard;

pub mod advanced;
pub mod docview;
pub mod font_names;
pub mod format_words;
pub mod language;
pub mod local_dictionary;
#[cfg(target_os = "macos")]
mod mac_hyphen;
pub mod pdf;
mod pdf_font;
pub mod questions;
mod spell_language;
pub mod spellcheck;
pub mod system_clipboard;
#[doc(hidden)]
pub mod test_support;
// A page cannot reach a program on the computer, so Zotero is left out of the
// browser version (docs/web.md).
#[cfg(not(target_os = "wasi"))]
pub mod zotero;
