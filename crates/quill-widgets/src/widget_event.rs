//! What the system's own controls report back to Quill.
//!
//! AppKit, GTK and Windows call Quill from inside their own event handling,
//! so a control only posts what happened. The app reads it from winit's
//! event queue afterwards.

#[cfg(windows)]
use quill_base::action::Action;
use std::sync::Arc;
#[cfg(any(target_os = "macos", windows))]
use winit::window::WindowId;

/// Something that happened to one of the system's controls.
#[derive(Debug)]
pub enum WidgetEvent {
    /// A choice from a window's menu bar.
    #[cfg(windows)]
    Menu { window: WindowId, action: Action },
    /// The menu bar was put away with a refresh waiting.
    #[cfg(windows)]
    MenuRefresh,
    /// The floating stylesheets palette's button to dock it was pressed.
    #[cfg(target_os = "macos")]
    DockStylesPalette,
    /// Text the Mac sent without a key press (Emoji & Symbols, dictation),
    /// to type into the window in front.
    #[cfg(target_os = "macos")]
    InsertText { window: WindowId, text: String },
    /// An AppKit scrollbar moved. `scroller` is its stable object address.
    #[cfg(target_os = "macos")]
    NativeScroll {
        scroller: usize,
        part: usize,
        value: f64,
    },
    /// A control in a Windows or GTK dialog changed or was pressed.
    #[cfg(any(windows, target_os = "linux"))]
    Dialog { panel: usize, id: &'static str },
    /// The palette window was put away by a press outside it.
    #[cfg(windows)]
    PopoutClosed { panel: usize },
    /// A control in a native AppKit dialog changed or was pressed.
    #[cfg(target_os = "macos")]
    NativeDialog {
        panel: usize,
        id: &'static str,
        choice: Option<(usize, bool, bool)>,
    },
}

/// Posts a `WidgetEvent` to the app.
#[derive(Clone)]
pub struct EventSender(Arc<dyn Fn(WidgetEvent) -> bool + Send + Sync>);

impl EventSender {
    /// `post` puts an event in the app's queue, and says whether the app is
    /// still there to read it.
    pub fn new(post: impl Fn(WidgetEvent) -> bool + Send + Sync + 'static) -> EventSender {
        EventSender(Arc::new(post))
    }

    /// Post `event`. False when the app has stopped reading events.
    pub fn send(&self, event: WidgetEvent) -> bool {
        (self.0)(event)
    }
}
