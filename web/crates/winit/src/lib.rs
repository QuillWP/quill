//! The part of winit's interface Quill uses, for Quill in a browser page.
//!
//! winit has a web backend of its own, but it needs the
//! `wasm32-unknown-unknown` target (which has no files, clock or settings
//! folder), takes no on-screen keyboard or input method, and shows one
//! canvas to a window with nothing to manage them. This keeps the same
//! names and types, so Quill's window code is shared with the desktop, and
//! leaves the windows to `web/shell/quill.js`.
#![cfg(target_os = "wasi")]

pub use dpi;

pub mod application;
pub mod error;
pub mod event;
pub mod event_loop;
/// winit's own key names, from the copy Quill's desktop builds use.
#[rustfmt::skip] // It is laid out as winit has it.
#[path = "../../../../vendor/winit/src/keyboard.rs"]
#[allow(clippy::all, unexpected_cfgs, dead_code, rustdoc::all)]
pub mod keyboard;
mod keys;
pub mod platform;
mod runner;
pub mod window;
