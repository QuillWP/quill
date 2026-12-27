//! The events a page sends Quill, under winit's names.

use crate::dpi::{PhysicalPosition, PhysicalSize};
use crate::keyboard::{Key, KeyLocation, ModifiersState, PhysicalKey, SmolStr};
use crate::window::Theme;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartCause {
    Init,
    Poll,
    WaitCancelled {
        start: Instant,
        requested_resume: Option<Instant>,
    },
    ResumeTimeReached {
        start: Instant,
        requested_resume: Instant,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum WindowEvent {
    CloseRequested,
    RedrawRequested,
    Resized(PhysicalSize<u32>),
    Moved(PhysicalPosition<i32>),
    ScaleFactorChanged {
        scale_factor: f64,
    },
    ThemeChanged(Theme),
    Focused(bool),
    DroppedFile(PathBuf),
    KeyboardInput {
        event: KeyEvent,
    },
    ModifiersChanged(Modifiers),
    Ime(Ime),
    CursorMoved {
        position: PhysicalPosition<f64>,
    },
    CursorLeft {},
    /// Named so Quill's event log compiles; a page never sends these two.
    CursorEntered {},
    AxisMotion {},
    MouseInput {
        state: ElementState,
        button: MouseButton,
    },
    MouseWheel {
        delta: MouseScrollDelta,
        phase: TouchPhase,
    },
    PinchGesture {
        delta: f64,
        phase: TouchPhase,
    },
    Touch(Touch),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    pub physical_key: PhysicalKey,
    pub logical_key: Key,
    pub text: Option<SmolStr>,
    pub location: KeyLocation,
    pub state: ElementState,
    pub repeat: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers(pub(crate) ModifiersState);

impl Modifiers {
    pub fn state(&self) -> ModifiersState {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ime {
    Enabled,
    Preedit(String, Option<(usize, usize)>),
    Commit(String),
    Disabled,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElementState {
    Pressed,
    Released,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MouseScrollDelta {
    LineDelta(f32, f32),
    PixelDelta(PhysicalPosition<f64>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchPhase {
    Started,
    Moved,
    Ended,
    Cancelled,
}

/// A finger on the screen. `id` stays the same until it lifts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    pub phase: TouchPhase,
    pub location: PhysicalPosition<f64>,
    pub id: u64,
}
