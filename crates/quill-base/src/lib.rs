//! What the rest of Quill is built on: drawing into a window's pixels,
//! icons and pictures, the commands and their names, the settings, the
//! system's clock and region, and the event log. Nothing here knows about
//! dialogs, menus or the document view.

// In a browser page these stand in for the desktop crates (docs/web.md).
#[cfg(target_os = "wasi")]
extern crate quill_web_winit as winit;

pub mod action;
pub mod background;
pub mod canvas;
pub mod clock;
pub mod color_glyph;
mod command_names;
pub mod commands;
pub mod events;
pub mod icon;
mod icon_path;
pub mod image;
#[cfg(target_os = "macos")]
pub mod mac_string;
pub mod regional;
pub mod settings;
pub mod system_reach;
pub mod units;
