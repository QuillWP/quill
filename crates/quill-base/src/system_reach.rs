//! The places where Quill steps outside itself: the system's file panels
//! and message boxes, the web browser and the person's dictionary.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether `allow` was called.
static ALLOWED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static HELD: Cell<usize> = const { Cell::new(0) };
}

/// Let Quill step outside itself from now on. `main` calls this first. A
/// test never runs `main`, so nothing in a test can open a panel that waits
/// for a person, whichever crate it is in.
pub fn allow() {
    ALLOWED.store(true, Ordering::Relaxed);
}

/// Whether `main` has let Quill step outside itself: true in the program and
/// false in a test.
pub fn allowed() -> bool {
    ALLOWED.load(Ordering::Relaxed)
}

/// Ask before stepping outside Quill, and go no further when this is true.
/// It is never true in the program. In a test it always is, and counts the
/// call, so a test can press any button without opening a panel that waits
/// for a person or changing their dictionary.
pub fn held_back() -> bool {
    if allowed() {
        return false;
    }
    HELD.with(|n| n.set(n.get() + 1));
    true
}

/// How many times this thread's test was held back.
pub fn count() -> usize {
    HELD.with(Cell::get)
}

/// Whether a test may use the system's own services. They are unavailable in
/// CI and in the coding agent's restricted process sandbox. Integration
/// tests for them still run from an ordinary developer shell and in the
/// release checks that exercise the app.
#[cfg(target_os = "macos")]
pub fn unrestricted_host_services() -> bool {
    std::env::var_os("CI").is_none() && std::env::var_os("CODEX_CI").is_none()
}
