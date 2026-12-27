//! Turns the page's calls into the events an application expects.

use crate::application::ApplicationHandler;
use crate::dpi::{LogicalPosition, PhysicalPosition};
use crate::event::{
    ElementState, Ime, KeyEvent, Modifiers, MouseButton, MouseScrollDelta, StartCause, Touch,
    TouchPhase, WindowEvent,
};
use crate::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use crate::keyboard::{KeyLocation, ModifiersState};
use crate::window::{self, Theme, WindowId};
use crate::{keys, window::scale};
use quill_web_host as host;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::time::Instant;

/// The kinds of event, numbered as in `web/shell/quill.js`.
mod kind {
    pub const START: u32 = 0;
    pub const FRAME: u32 = 1;
    pub const TIMER: u32 = 2;
    pub const RESIZED: u32 = 3;
    pub const FOCUSED: u32 = 4;
    pub const MODIFIERS: u32 = 5;
    pub const KEY: u32 = 6;
    pub const COMPOSING: u32 = 7;
    pub const TEXT: u32 = 8;
    pub const POINTER: u32 = 9;
    pub const BUTTON: u32 = 10;
    pub const WHEEL: u32 = 11;
    pub const TOUCH: u32 = 12;
    pub const POINTER_LEFT: u32 = 13;
    pub const CLOSE: u32 = 14;
    pub const FILE: u32 = 15;
    pub const LOOK: u32 = 16;
    pub const MOVED: u32 = 17;
    pub const PINCH: u32 = 18;
}

/// One call from the page.
struct Call {
    kind: u32,
    window: WindowId,
    /// Four numbers, whose meaning depends on the kind.
    n: [f64; 4],
    text: String,
}

type Handler = Box<dyn FnMut(Call)>;

thread_local! {
    static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
    static TEXT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static WAKE: Cell<Option<Instant>> = const { Cell::new(None) };
}

extern "C" fn alloc(len: usize) -> *mut u8 {
    TEXT.with(|t| {
        let mut t = t.borrow_mut();
        t.clear();
        t.resize(len, 0);
        t.as_mut_ptr()
    })
}

extern "C" fn event(kind: u32, window: u32, a: f64, b: f64, c: f64, d: f64, len: usize) {
    let text = if len == 0 {
        String::new()
    } else {
        String::from_utf8(TEXT.take()).unwrap_or_default()
    };
    // Taken out while it runs. The page never calls in again before this
    // call is done, but a call that did would be dropped, not a crash.
    let Some(mut handler) = HANDLER.take() else {
        return;
    };
    handler(Call {
        kind,
        window: WindowId(window),
        n: [a, b, c, d],
        text,
    });
    HANDLER.set(Some(handler));
}

/// Hand `app` to the page, which sends it a start event next.
pub(crate) fn start<T: 'static, A: ApplicationHandler<T> + 'static>(
    mut app: A,
    proxy: EventLoopProxy<T>,
) {
    let el = ActiveEventLoop {
        flow: Cell::default(),
        exiting: Cell::new(false),
    };
    HANDLER.set(Some(Box::new(move |call| {
        if el.exiting.get() {
            return;
        }
        take(&mut app, &el, call);
        while let Some(event) = proxy.next() {
            app.user_event(&el, event);
        }
        app.about_to_wait(&el);
        // Events sent while getting ready to wait are not left for later.
        while let Some(event) = proxy.next() {
            app.user_event(&el, event);
        }
        if el.exiting.get() {
            host::exit();
        } else {
            wait(&el);
        }
    })));
    host::register(alloc, event);
}

/// Ask the page for a timer when the application wants waking.
fn wait(el: &ActiveEventLoop) {
    let (wake, milliseconds) = match el.flow.get() {
        ControlFlow::Wait => (None, -1.0),
        ControlFlow::Poll => (Some(Instant::now()), 0.0),
        ControlFlow::WaitUntil(at) => {
            let left = at.saturating_duration_since(Instant::now());
            (Some(at), left.as_secs_f64() * 1000.0)
        }
    };
    WAKE.set(wake);
    host::wait_until(milliseconds);
}

fn take<T: 'static, A: ApplicationHandler<T>>(app: &mut A, el: &ActiveEventLoop, call: Call) {
    let now = Instant::now();
    let cause = match (call.kind, WAKE.get()) {
        (kind::START, _) => StartCause::Init,
        (kind::TIMER, Some(at)) if at <= now => StartCause::ResumeTimeReached {
            start: now,
            requested_resume: at,
        },
        (_, requested_resume) => StartCause::WaitCancelled {
            start: now,
            requested_resume,
        },
    };
    app.new_events(el, cause);
    match call.kind {
        kind::START => app.resumed(el),
        kind::TIMER => {}
        kind::FRAME => {
            for id in window::ids() {
                if window::update(id, |s| std::mem::take(&mut s.redraw)) == Some(true) {
                    app.window_event(el, id, WindowEvent::RedrawRequested);
                }
            }
        }
        _ => {
            let id = call.window;
            for event in window_events(call) {
                app.window_event(el, id, event);
            }
        }
    }
}

fn window_events(call: Call) -> Vec<WindowEvent> {
    let [a, b, c, d] = call.n;
    let place = |x, y| LogicalPosition::new(x, y).to_physical::<f64>(scale());
    let id = call.window;
    vec![match call.kind {
        kind::RESIZED => return resized(id, (a, b), c, d != 0.0),
        kind::FOCUSED => WindowEvent::Focused(a != 0.0),
        kind::MODIFIERS => WindowEvent::ModifiersChanged(Modifiers(modifiers(a as u32))),
        kind::KEY => WindowEvent::KeyboardInput {
            event: key(&call.text, a != 0.0, b != 0.0),
        },
        kind::COMPOSING => WindowEvent::Ime(Ime::Preedit(call.text, None)),
        kind::TEXT => WindowEvent::Ime(Ime::Commit(call.text)),
        kind::POINTER => WindowEvent::CursorMoved {
            position: place(a, b),
        },
        kind::BUTTON => WindowEvent::MouseInput {
            state: if b != 0.0 {
                ElementState::Pressed
            } else {
                ElementState::Released
            },
            button: match a as u32 {
                2 => MouseButton::Right,
                1 => MouseButton::Middle,
                _ => MouseButton::Left,
            },
        },
        kind::WHEEL => WindowEvent::MouseWheel {
            delta: if c != 0.0 {
                MouseScrollDelta::LineDelta(a as f32, b as f32)
            } else {
                MouseScrollDelta::PixelDelta(place(a, b))
            },
            phase: TouchPhase::Moved,
        },
        kind::TOUCH => WindowEvent::Touch(Touch {
            phase: phase(c),
            location: place(a, b),
            // Safari numbers touches below zero, which a cast straight to
            // unsigned would make the same finger.
            id: (d as i64).cast_unsigned(),
        }),
        kind::PINCH => WindowEvent::PinchGesture {
            delta: a,
            phase: phase(c),
        },
        kind::POINTER_LEFT => WindowEvent::CursorLeft {},
        kind::CLOSE => WindowEvent::CloseRequested,
        kind::FILE => WindowEvent::DroppedFile(PathBuf::from(call.text)),
        kind::LOOK => WindowEvent::ThemeChanged(if a != 0.0 { Theme::Dark } else { Theme::Light }),
        kind::MOVED => {
            window::update(id, |s| s.at = (a, b));
            let at = place(a, b);
            WindowEvent::Moved(PhysicalPosition::new(at.x as i32, at.y as i32))
        }
        _ => return Vec::new(),
    }]
}

fn resized(id: WindowId, size: (f64, f64), scale: f64, full_screen: bool) -> Vec<WindowEvent> {
    window::set_full_screen(full_screen);
    window::update(id, |s| {
        s.size = size;
        s.redraw = true;
    });
    host::request_frame();
    let pixels = |v: f64| (v * scale).round() as u32;
    vec![
        WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        },
        WindowEvent::Resized((pixels(size.0), pixels(size.1)).into()),
    ]
}

fn phase(n: f64) -> TouchPhase {
    match n as u32 {
        0 => TouchPhase::Started,
        1 => TouchPhase::Moved,
        2 => TouchPhase::Ended,
        _ => TouchPhase::Cancelled,
    }
}

fn modifiers(bits: u32) -> ModifiersState {
    let mut out = ModifiersState::empty();
    out.set(ModifiersState::SHIFT, bits & 1 != 0);
    out.set(ModifiersState::CONTROL, bits & 2 != 0);
    out.set(ModifiersState::ALT, bits & 4 != 0);
    out
}

/// A key press or release, sent as its `code` and `key` with a newline
/// between.
fn key(names: &str, pressed: bool, repeat: bool) -> KeyEvent {
    let (code, name) = names.split_once('\n').unwrap_or(("", names));
    let (logical_key, text) = keys::logical(name);
    KeyEvent {
        physical_key: keys::physical(code),
        logical_key,
        text: text.filter(|_| pressed),
        location: if code.starts_with("Numpad") {
            KeyLocation::Numpad
        } else {
            KeyLocation::Standard
        },
        state: if pressed {
            ElementState::Pressed
        } else {
            ElementState::Released
        },
        repeat,
    }
}
