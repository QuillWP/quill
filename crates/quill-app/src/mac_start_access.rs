//! VoiceOver for the start window on the Mac.
//!
//! Quill draws the start window itself, so the Mac sees one empty view.
//! This puts an invisible native button over each tile and each recent row
//! in view, with the name drawn there as its label. The buttons never take
//! the mouse or the keyboard: clicks and keys still go to Quill's view. To
//! VoiceOver the button of the choice Quill has picked is the focused one,
//! so it reads each choice as the arrow keys and Tab move to it. Pressing a
//! button with VoiceOver (VO-Space) opens that choice, and VO-Shift-M on a
//! recent row shows the row's menu.
//!
//! Experimental, like the document's text mirror: it waits for someone who
//! uses VoiceOver to try it.

use crate::app::UserEvent;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{ClassType, DeclaredClass, declare_class, msg_send, msg_send_id, mutability};
use objc2_app_kit::{NSButton, NSView};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};
use quill_base::canvas::Rect;
use std::cell::Cell;
use std::sync::{Mutex, OnceLock};
use winit::event_loop::EventLoopProxy;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

static PROXY: OnceLock<Mutex<EventLoopProxy<UserEvent>>> = OnceLock::new();

thread_local! {
    /// The tag of the button for the choice Quill has picked.
    static PICKED: Cell<isize> = const { Cell::new(-1) };
}

fn send(event: UserEvent) {
    if let Some(proxy) = PROXY.get()
        && let Ok(proxy) = proxy.lock()
    {
        let _ = proxy.send_event(event);
    }
}

declare_class!(
    struct StartItem;

    unsafe impl ClassType for StartItem {
        type Super = NSButton;
        type Mutability = mutability::MainThreadOnly;
        const NAME: &'static str = "QuillStartItem";
    }

    impl DeclaredClass for StartItem {}

    unsafe impl StartItem {
        // Clicks go through to Quill's own view underneath.
        #[method(hitTest:)]
        fn hit_test(&self, _point: NSPoint) -> *mut NSView {
            std::ptr::null_mut()
        }

        // The keyboard stays with Quill's view.
        #[method(acceptsFirstResponder)]
        fn accepts_first_responder(&self) -> bool {
            false
        }

        #[method(isAccessibilityFocused)]
        fn is_accessibility_focused(&self) -> bool {
            self.is_picked()
        }

        // VoiceOver's press. Quill opens the choice; the button draws
        // nothing, so there is no click to show.
        #[method(accessibilityPerformPress)]
        fn perform_press(&self) -> bool {
            send(UserEvent::StartChoice(self.index()));
            true
        }

        #[method(accessibilityPerformShowMenu)]
        fn perform_show_menu(&self) -> bool {
            send(UserEvent::StartMenu(self.index()));
            true
        }
    }
);

impl StartItem {
    fn index(&self) -> usize {
        // SAFETY: a plain NSView getter on the main thread.
        let tag: isize = unsafe { msg_send![self, tag] };
        tag.max(0) as usize
    }

    fn is_picked(&self) -> bool {
        // SAFETY: plain AppKit getters on the main thread.
        let key = unsafe {
            let window: *mut AnyObject = msg_send![self, window];
            !window.is_null() && msg_send![window, isKeyWindow]
        };
        let tag: isize = unsafe { msg_send![self, tag] };
        key && PICKED.with(Cell::get) == tag
    }
}

/// Called by the shared `accessibilityFocusedUIElement` of Quill's view
/// (see `mac_text_mirror`): `sub` when it is the start window's picked
/// choice.
pub fn is_focused_item(sub: *mut AnyObject) -> bool {
    // SAFETY: AppKit hands over a live subview on the main thread.
    unsafe {
        let item: bool = msg_send![sub, isKindOfClass: StartItem::class()];
        item && (*sub.cast::<StartItem>()).is_picked()
    }
}

/// One thing VoiceOver can read: where it is drawn, in points from the
/// window's top left, its name, and the longer help (a document's path).
#[derive(Clone, PartialEq)]
pub struct Item {
    pub rect: Rect,
    pub label: String,
    pub help: String,
    /// The choice's place in keyboard order, sent back when it is pressed.
    pub index: usize,
    /// A plain button for the tiles; a row of the recent list otherwise.
    pub row: bool,
}

pub struct StartAccess {
    parent: Retained<NSView>,
    buttons: Vec<Retained<StartItem>>,
    shown: Vec<Item>,
    picked: Option<usize>,
}

impl StartAccess {
    pub fn new(window: &Window) -> Option<Self> {
        let handle = window.window_handle().ok()?.as_raw();
        let RawWindowHandle::AppKit(handle) = handle else {
            return None;
        };
        // SAFETY: winit makes and uses its NSView on this thread, and keeps
        // it alive as long as the window.
        let parent = unsafe { Retained::retain(handle.ns_view.as_ptr().cast::<NSView>())? };
        // SAFETY: the view is winit's live view, on the main thread.
        unsafe { crate::mac_text_mirror::answer_focus(&parent) };
        Some(Self {
            parent,
            buttons: Vec::new(),
            shown: Vec::new(),
            picked: None,
        })
    }

    /// Match the buttons to what the window draws, and tell VoiceOver when
    /// the picked choice moved. Does nothing when neither changed.
    pub fn update(&mut self, items: &[Item], picked: usize) {
        if items != self.shown.as_slice() {
            self.rebuild(items);
        }
        if self.picked != Some(picked) {
            self.picked = Some(picked);
            PICKED.with(|p| p.set(picked as isize));
            if let Some(button) = self.buttons.iter().find(|b| b.index() == picked) {
                // SAFETY: a live button of ours, on the main thread.
                unsafe { post(button, "AXFocusedUIElementChanged") };
            }
        }
    }

    fn rebuild(&mut self, items: &[Item]) {
        // SAFETY: the main thread, as every caller is.
        let mtm = unsafe { MainThreadMarker::new_unchecked() };
        while self.buttons.len() < items.len() {
            let this = mtm.alloc::<StartItem>().set_ivars(());
            // SAFETY: a plain initWithFrame: on the freshly allocated
            // subclass; the parent retains the subview.
            let button: Retained<StartItem> =
                unsafe { msg_send_id![super(this), initWithFrame: NSRect::ZERO] };
            // SAFETY: our own button, set up on the main thread.
            unsafe {
                let _: () = msg_send![&*button, setBordered: false];
                let _: () = msg_send![&*button, setTransparent: true];
                let empty = NSString::from_str("");
                let _: () = msg_send![&*button, setTitle: &*empty];
                self.parent.addSubview(&button);
            }
            self.buttons.push(button);
        }
        while self.buttons.len() > items.len() {
            if let Some(button) = self.buttons.pop() {
                // SAFETY: a live subview of ours.
                unsafe {
                    let _: () = msg_send![&*button, removeFromSuperview];
                }
            }
        }
        for (button, item) in self.buttons.iter().zip(items) {
            let frame = NSRect::new(
                NSPoint::new(f64::from(item.rect.x), f64::from(item.rect.y)),
                NSSize::new(f64::from(item.rect.w), f64::from(item.rect.h)),
            );
            let label = NSString::from_str(&item.label);
            let help = NSString::from_str(&item.help);
            // A row of the list reads as a cell VoiceOver can open, the
            // tiles as buttons.
            let description = NSString::from_str(if item.row {
                "recent document"
            } else {
                "button"
            });
            // SAFETY: our own button, on the main thread. Winit's view is
            // flipped, so the frame is in the same top-left points Quill
            // draws in.
            unsafe {
                let _: () = msg_send![&**button, setFrame: frame];
                let _: () = msg_send![&**button, setTag: item.index as isize];
                let _: () = msg_send![&**button, setAccessibilityLabel: &*label];
                let _: () = msg_send![&**button, setAccessibilityHelp: &*help];
                let _: () = msg_send![&**button, setAccessibilityRoleDescription: &*description];
            }
        }
        self.shown = items.to_vec();
        // SAFETY: winit's live view, on the main thread.
        unsafe { post(&self.parent, "AXLayoutChanged") };
    }
}

impl Drop for StartAccess {
    fn drop(&mut self) {
        PICKED.with(|p| p.set(-1));
        for button in &self.buttons {
            // SAFETY: live subviews of ours.
            unsafe {
                let _: () = msg_send![&**button, removeFromSuperview];
            }
        }
    }
}

/// Post an accessibility notification about `element` by its AX name.
unsafe fn post(element: &AnyObject, name: &str) {
    unsafe extern "C" {
        fn NSAccessibilityPostNotification(
            element: *const AnyObject,
            notification: *const NSString,
        );
    }
    let name = NSString::from_str(name);
    // SAFETY: AppKit's function, with a live element and a notification name.
    unsafe { NSAccessibilityPostNotification(element, &*name) };
}

/// Keep the proxy the buttons send their presses through.
pub fn install(proxy: EventLoopProxy<UserEvent>) {
    let _ = PROXY.set(Mutex::new(proxy));
}
