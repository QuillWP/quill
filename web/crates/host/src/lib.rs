//! What Quill asks of the browser page it runs in. `web/shell/quill.js`
//! has the other half of every call.
//!
//! Strings and bytes go out as a pointer and a length. An answer of unknown
//! length comes back in two steps: the call returns its length (negative for
//! no answer) and `take_answer` copies it out.
//!
//! The page starts Quill's work by calling the two functions given to
//! `register`. It never does so while an earlier call is still running, or
//! waiting for a dialog to be answered.
//!
//! Only the browser build uses this crate; elsewhere it is empty.

#![cfg(target_os = "wasi")]

mod page {
    #[link(wasm_import_module = "quill")]
    unsafe extern "C" {
        pub fn register(alloc: usize, event: usize);
        pub fn wait_until(milliseconds: f64);
        pub fn request_frame();
        pub fn exit();
        pub fn viewport(out: *mut f64);
        pub fn window_create(id: u32, flags: u32, x: f64, y: f64, w: f64, h: f64);
        pub fn window_close(id: u32);
        pub fn window_focus(id: u32);
        pub fn window_title(id: u32, text: *const u8, len: usize);
        pub fn window_cursor(id: u32, text: *const u8, len: usize);
        pub fn window_text_area(id: u32, x: f64, y: f64, w: f64, h: f64);
        pub fn window_move(id: u32, x: f64, y: f64);
        pub fn window_present(id: u32, rgba: *const u8, w: u32, h: u32, top: u32, rows: u32);
        pub fn full_screen(on: u32);
        pub fn keyboard(show: u32);
        pub fn typing_in(text: *const u8, len: usize);
        pub fn vibrate();
        pub fn unsaved(any: u32);
        pub fn local_time(out: *mut i32);
        pub fn message(request: *const u8, len: usize) -> i32;
        pub fn pick_open(request: *const u8, len: usize) -> i32;
        pub fn pick_save(request: *const u8, len: usize) -> i32;
        pub fn take_answer(out: *mut u8);
        pub fn clipboard_set(text: *const u8, len: usize, html: *const u8, html_len: usize);
        pub fn clipboard_get(kind: u32) -> i32;
        pub fn clipboard_refresh();
        pub fn open_url(url: *const u8, len: usize) -> i32;
        pub fn show_text(title: *const u8, title_len: usize, text: *const u8, len: usize);
        pub fn show_pdf(bytes: *const u8, len: usize, print: u32);
    }
}

fn text(s: &str) -> (*const u8, usize) {
    (s.as_ptr(), s.len())
}

/// Copy out an answer whose length the page has just given.
fn answer(len: i32) -> Option<Vec<u8>> {
    let mut bytes = vec![0u8; usize::try_from(len).ok()?];
    // SAFETY: the page writes exactly the length it answered with.
    unsafe { page::take_answer(bytes.as_mut_ptr()) };
    Some(bytes)
}

fn answer_text(len: i32) -> Option<String> {
    answer(len).and_then(|b| String::from_utf8(b).ok())
}

/// Give the page the functions it calls to hand Quill an event: `alloc`
/// makes room for the event's text, and `event` takes the event.
pub fn register(alloc: extern "C" fn(usize) -> *mut u8, event: EventFn) {
    // SAFETY: the page looks both up in the function table by these numbers.
    unsafe { page::register(alloc as usize, event as usize) }
}

/// Kind, window, four numbers, and the length of the text put where
/// `alloc` said.
pub type EventFn = extern "C" fn(u32, u32, f64, f64, f64, f64, usize);

// SAFETY, for every call below: the pointers are to live slices with the
// lengths passed beside them, and the page only reads them during the call.

/// Have the page send a timer event after this many milliseconds, instead
/// of any it was asked for before. Negative for no timer.
pub fn wait_until(milliseconds: f64) {
    unsafe { page::wait_until(milliseconds) }
}

/// Have the page send a frame event when the browser next draws.
pub fn request_frame() {
    unsafe { page::request_frame() }
}

/// Quill has quit.
pub fn exit() {
    unsafe { page::exit() }
}

/// The page's size in CSS pixels, its device pixel ratio, and 1 when the
/// browser asks for a dark look.
pub fn viewport() -> [f64; 4] {
    let mut out = [0.0; 4];
    unsafe { page::viewport(out.as_mut_ptr()) };
    out
}

/// How a window is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowKind {
    /// A document: it fills the page.
    Full = 0,
    /// A fixed size, centered over the page.
    Centered = 1,
    /// A small window over the document, which can be dragged and closed.
    Floating = 2,
}

pub fn window_create(id: u32, kind: WindowKind, (x, y): (f64, f64), (w, h): (f64, f64)) {
    unsafe { page::window_create(id, kind as u32, x, y, w, h) }
}

pub fn window_close(id: u32) {
    unsafe { page::window_close(id) }
}

pub fn window_focus(id: u32) {
    unsafe { page::window_focus(id) }
}

pub fn window_title(id: u32, title: &str) {
    let (p, n) = text(title);
    unsafe { page::window_title(id, p, n) }
}

/// Show the pointer with this CSS cursor name.
pub fn window_cursor(id: u32, css: &str) {
    let (p, n) = text(css);
    unsafe { page::window_cursor(id, p, n) }
}

/// Where typed text goes, so an input method shows its choices there.
pub fn window_text_area(id: u32, (x, y): (f64, f64), (w, h): (f64, f64)) {
    unsafe { page::window_text_area(id, x, y, w, h) }
}

pub fn window_move(id: u32, (x, y): (f64, f64)) {
    unsafe { page::window_move(id, x, y) }
}

/// Put rows `top..` of a `width` by `height` picture on the window's
/// canvas. `rgba` holds just those rows.
pub fn window_present(id: u32, rgba: &[u8], (width, height): (u32, u32), top: u32) {
    let rows = rgba.len() as u32 / (width * 4).max(1);
    unsafe { page::window_present(id, rgba.as_ptr(), width, height, top, rows) }
}

pub fn full_screen(on: bool) {
    unsafe { page::full_screen(on.into()) }
}

/// Bring up the on-screen keyboard, or put it away. Browsers allow it only
/// while a touch is being handled.
pub fn keyboard(show: bool) {
    unsafe { page::keyboard(show.into()) }
}

/// Say what is being typed in, for a screen reader: the field of a form, or
/// nothing for the document's text.
pub fn typing_in(field: &str) {
    let (p, n) = text(field);
    unsafe { page::typing_in(p, n) }
}

/// A short buzz, on devices that have one, for a long press.
pub fn vibrate() {
    unsafe { page::vibrate() }
}

/// Whether leaving the page would lose changes.
pub fn unsaved(any: bool) {
    unsafe { page::unsaved(any.into()) }
}

/// Year, month (1-12), day, hour, minute, second, weekday (0 is Sunday).
pub fn local_time() -> [i32; 7] {
    let mut out = [0; 7];
    unsafe { page::local_time(out.as_mut_ptr()) };
    out
}

/// Fields of a request, apart by a character none of them holds.
fn fields(parts: &[&str]) -> String {
    parts.join("\u{1f}")
}

/// Show a message box and wait. The answer is the index of the button
/// pressed; None when it was closed another way.
pub fn message(level: &str, title: &str, body: &str, buttons: &[&str]) -> Option<usize> {
    let request = fields(&[&[level, title, body], buttons].concat());
    let (p, n) = text(&request);
    usize::try_from(unsafe { page::message(p, n) }).ok()
}

/// Ask for files to open and wait. `extensions` are without dots; "*" means
/// any. The answers are paths in Quill's file system.
pub fn pick_open(title: &str, extensions: &[&str], multiple: bool) -> Vec<String> {
    let several = if multiple { "1" } else { "0" };
    let request = fields(&[title, several, &extensions.join(",")]);
    let (p, n) = text(&request);
    answer_text(unsafe { page::pick_open(p, n) })
        .map(|t| t.split('\n').map(str::to_string).collect())
        .unwrap_or_default()
}

/// Ask where to save and wait. Each kind is a name and its extension.
pub fn pick_save(title: &str, name: &str, kinds: &[(&str, &str)]) -> Option<String> {
    let kinds: Vec<String> = kinds.iter().map(|(n, e)| format!("{e}={n}")).collect();
    let request = fields(&[title, name, &kinds.join("\n")]);
    let (p, n) = text(&request);
    answer_text(unsafe { page::pick_save(p, n) })
}

pub fn clipboard_set(plain: &str, html: Option<&str>) {
    let (p, n) = text(plain);
    let (hp, hn) = text(html.unwrap_or_default());
    unsafe { page::clipboard_set(p, n, hp, hn) }
}

/// What the page last learned is on the clipboard.
pub fn clipboard(kind: Clip) -> Option<Vec<u8>> {
    answer(unsafe { page::clipboard_get(kind as u32) })
}

/// Have the page read the clipboard now, which the browser may ask the
/// person to allow.
pub fn clipboard_refresh() {
    unsafe { page::clipboard_refresh() }
}

/// Open a web address in another tab. False when the browser refused.
pub fn open_url(url: &str) -> bool {
    let (p, n) = text(url);
    unsafe { page::open_url(p, n) != 0 }
}

/// Show a long text to read.
pub fn show_text(title: &str, body: &str) {
    let ((tp, tn), (p, n)) = (text(title), text(body));
    unsafe { page::show_text(tp, tn, p, n) }
}

/// Show a PDF, or print it.
pub fn show_pdf(bytes: &[u8], print: bool) {
    unsafe { page::show_pdf(bytes.as_ptr(), bytes.len(), print.into()) }
}

/// Which form of what was copied `clipboard` reads.
#[derive(Clone, Copy)]
pub enum Clip {
    Text = 0,
    Html = 1,
    Picture = 2,
}
