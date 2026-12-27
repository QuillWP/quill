//! Quill's dialogs, menus, palettes and message boxes, and the system
//! controls that show them on each platform. They work from the models in
//! `dialog` and `menu`; what a dialog is for, and what its buttons do to a
//! document, is the app's business. What the system's controls report comes
//! back as a `widget_event::WidgetEvent`.

// In a browser page these stand in for the desktop crates (docs/web.md).
#[cfg(target_os = "wasi")]
extern crate quill_web_rfd as rfd;
#[cfg(target_os = "wasi")]
extern crate quill_web_winit as winit;

pub mod alerts;
pub mod chrome;
pub mod dialog;
#[cfg(any(test, target_os = "linux"))]
mod dialog_fit;
pub mod file_dialog;
#[cfg(target_os = "linux")]
pub mod linux_dialog;
#[cfg(target_os = "linux")]
pub mod linux_menu;
pub mod listbox;
#[cfg(target_os = "macos")]
pub mod mac_alert;
#[cfg(target_os = "macos")]
pub mod mac_color_panel;
#[cfg(target_os = "macos")]
pub mod mac_dialog;
#[cfg(target_os = "macos")]
pub mod mac_open_panel;
#[cfg(target_os = "macos")]
pub mod mac_palette;
#[cfg(target_os = "macos")]
pub mod mac_save;
#[cfg(target_os = "macos")]
pub mod mac_text_input;
#[cfg(target_os = "macos")]
pub mod mac_widgets;
#[cfg(target_os = "macos")]
pub mod mac_window_geometry;
pub mod menu;
#[cfg(target_os = "macos")]
pub mod native_menu;
pub mod palette;
pub mod widget_event;
// win_dialog and win_list take the Win32 API modules they use whole
// (`windows::Win32::...::*`), dozens of constants and functions each. They
// are the system's names, not Quill's modules, so the wildcard lint does
// not apply.
#[cfg(windows)]
#[allow(clippy::wildcard_imports)]
pub mod win_dialog;
#[cfg(windows)]
#[allow(clippy::wildcard_imports)]
mod win_list;
#[cfg(windows)]
pub mod win_menu;
#[cfg(windows)]
mod win_modal;
