//! Windows: run a message box or file dialog on a thread of its own, owned
//! by the document window, while this thread keeps answering messages.
//!
//! Run on the main thread, inside winit's event handler, a dialog worked
//! once and then hung with a core at full speed. While its handler is busy
//! winit answers a window's paint message by asking for another paint at
//! once (`WM_PAINT` in its `event_loop.rs`), which is the likely cause.
//! Waiting for a dialog thread in a plain `join` avoided that, but the
//! window stopped answering: Windows marked it "Not Responding", it did not
//! paint, and the dialog could have no owner, since an owner on a blocked
//! thread cannot answer the dialog's messages (2026-12-18 live test: Save As
//! opened in the screen's corner and boxes could fall behind the window).
//!
//! So this thread waits by handling its messages. The dialog disables its
//! owner while it is up, as every modal dialog does, so no input reaches
//! Quill; what does arrive (the owner being disabled and enabled, winit's
//! wake-ups) winit sets aside until the handler is free. Paint messages are
//! answered without drawing, and those windows are drawn again once the
//! dialog closes, since the window keeps its last picture meanwhile.

use std::num::NonZeroIsize;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{InvalidateRect, ValidateRect};
use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
    PeekMessageW, QS_ALLINPUT, TranslateMessage, WM_PAINT,
};
use winit::raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, RawWindowHandle,
    Win32WindowHandle, WindowHandle,
};

/// How long to wait for a message before checking whether the dialog has
/// closed, in milliseconds.
const POLL_MS: u32 = 50;

/// The window a dialog belongs to, as a number so it can go to the dialog's
/// thread.
#[derive(Clone, Copy, Debug)]
pub struct Owner(NonZeroIsize);

impl Owner {
    /// This thread's active window, which is the document window the dialog
    /// is for. None when no Quill window is active.
    fn active() -> Option<Owner> {
        let hwnd = unsafe { GetActiveWindow() };
        NonZeroIsize::new(hwnd.0 as isize).map(Owner)
    }

    pub fn hwnd(self) -> HWND {
        HWND(self.0.get() as *mut _)
    }
}

/// For `rfd`'s `set_parent`.
impl HasWindowHandle for Owner {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        let raw = RawWindowHandle::Win32(Win32WindowHandle::new(self.0));
        // The window outlives the dialog: it is disabled, not closed, while
        // the dialog is up.
        Ok(unsafe { WindowHandle::borrow_raw(raw) })
    }
}

impl HasDisplayHandle for Owner {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

/// Run `show` on a thread of its own, giving it the active window as owner,
/// and handle this thread's messages until it returns. Err if it panicked.
pub fn run<T: Send>(show: impl FnOnce(Option<Owner>) -> T + Send) -> std::thread::Result<T> {
    let owner = Owner::active();
    let _waiting = quill_base::events::Waiting::start("a dialog");
    let mut unpainted = Vec::new();
    let result = std::thread::scope(|scope| {
        let worker = scope.spawn(move || show(owner));
        while !worker.is_finished() {
            handle_messages(&mut unpainted);
        }
        worker.join()
    });
    for hwnd in unpainted {
        unsafe {
            let _ = InvalidateRect(Some(HWND(hwnd as *mut _)), None, false);
        }
    }
    result
}

/// Wait up to `POLL_MS` for a message, then handle every message waiting.
/// Windows whose paint was put off are added to `unpainted`.
fn handle_messages(unpainted: &mut Vec<isize>) {
    unsafe {
        MsgWaitForMultipleObjectsEx(None, POLL_MS, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            if msg.message == WM_PAINT && !msg.hwnd.is_invalid() {
                let _ = ValidateRect(Some(msg.hwnd), None);
                let hwnd = msg.hwnd.0 as isize;
                if !unpainted.contains(&hwnd) {
                    unpainted.push(hwnd);
                }
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
