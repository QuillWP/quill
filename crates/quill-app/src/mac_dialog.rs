//! AppKit presentation for Quill's platform-neutral dialog model.
//!
//! The document engine still owns dialog values and actions. This module
//! turns ordinary dialog items into native macOS controls and relays their
//! actions back through winit. Dialogs containing custom-drawn items keep
//! using Quill's canvas until they receive a native replacement of their own.

use crate::app::UserEvent;
use crate::dialog::{Dialog, Heading, Item, Kind, Outcome};
use crate::mac_string::rust_string;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Sel};
use objc2::{class, msg_send, sel};
use objc2_06::rc::Retained as Retained06;
use objc2_foundation::{NSPoint, NSRange, NSRect, NSSize, NSString};
use quill_core::props::{BorderLine, BorderStyle};
use std::ffi::{CStr, CString, c_char};
use std::sync::{Mutex, OnceLock};
use winit::event_loop::EventLoopProxy;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

// AppKit selections count UTF-16 units; dialog fields use UTF-8 byte offsets.
fn byte_offset(text: &str, units: usize) -> usize {
    let mut used = 0;
    for (byte, ch) in text.char_indices() {
        used += ch.len_utf16();
        if used > units {
            return byte;
        }
    }
    text.len()
}

pub(crate) const SCALE: f64 = 1.25;

/// Let font sources include application bundles without asking the user to
/// reveal their contents in Finder first. Other folder pickers keep treating
/// packages as files. A single font file may be chosen too.
pub fn pick_font_folder(directory: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    objc2::rc::autoreleasepool(|_| {
        // SAFETY: Preferences calls this on AppKit's main thread. The retained
        // panel and autorelease pool keep its URL and strings alive until the
        // selected filesystem path has been copied.
        unsafe {
            let raw: *mut AnyObject = msg_send![class!(NSOpenPanel), openPanel];
            let panel = Retained::retain(raw)?;
            let panel = &*panel;
            let title = NSString::from_str("Choose a Font Folder, App or Font File");
            let _: () = msg_send![panel, setTitle: &*title];
            let _: () = msg_send![panel, setCanChooseDirectories: true];
            // No file-type filter: with one, AppKit will not choose a folder
            // or an app. A file that is not a font is refused after.
            let _: () = msg_send![panel, setCanChooseFiles: true];
            let _: () = msg_send![panel, setAllowsMultipleSelection: false];
            let _: () = msg_send![panel, setTreatsFilePackagesAsDirectories: true];
            if let Some(directory) = directory {
                let path = NSString::from_str(&directory.to_string_lossy());
                let url: *mut AnyObject =
                    msg_send![class!(NSURL), fileURLWithPath: &*path isDirectory: true];
                let _: () = msg_send![panel, setDirectoryURL: url];
            }
            let response: isize = msg_send![panel, runModal];
            if response != 1 {
                return None;
            }
            let url: *mut AnyObject = msg_send![panel, URL];
            if url.is_null() {
                return None;
            }
            let path: *const c_char = msg_send![url, fileSystemRepresentation];
            if path.is_null() {
                return None;
            }
            use std::os::unix::ffi::OsStrExt;
            Some(std::path::PathBuf::from(std::ffi::OsStr::from_bytes(
                CStr::from_ptr(path).to_bytes(),
            )))
        }
    })
}

/// Ask the person to let Quill into `folder`, with an Open panel showing it
/// and `message` saying why. The App Sandbox grants what the panel returns:
/// `folder` itself when Allow is clicked with nothing selected, or the
/// folder chosen instead.
pub fn allow_folder(folder: &std::path::Path, message: &str) -> Option<std::path::PathBuf> {
    objc2::rc::autoreleasepool(|_| {
        // SAFETY: called on AppKit's main thread, as pick_font_folder is.
        unsafe {
            let raw: *mut AnyObject = msg_send![class!(NSOpenPanel), openPanel];
            let panel = Retained::retain(raw)?;
            let panel = &*panel;
            let message = NSString::from_str(message);
            let prompt = NSString::from_str("Allow");
            let _: () = msg_send![panel, setMessage: &*message];
            let _: () = msg_send![panel, setPrompt: &*prompt];
            let _: () = msg_send![panel, setCanChooseDirectories: true];
            let _: () = msg_send![panel, setCanChooseFiles: false];
            let _: () = msg_send![panel, setCanCreateDirectories: false];
            let _: () = msg_send![panel, setAllowsMultipleSelection: false];
            let path = NSString::from_str(&folder.to_string_lossy());
            let url: *mut AnyObject =
                msg_send![class!(NSURL), fileURLWithPath: &*path isDirectory: true];
            let _: () = msg_send![panel, setDirectoryURL: url];
            let response: isize = msg_send![panel, runModal];
            if response != 1 {
                return None;
            }
            let url: *mut AnyObject = msg_send![panel, URL];
            if url.is_null() {
                return None;
            }
            let path: *const c_char = msg_send![url, fileSystemRepresentation];
            if path.is_null() {
                return None;
            }
            use std::os::unix::ffi::OsStrExt;
            Some(std::path::PathBuf::from(std::ffi::OsStr::from_bytes(
                CStr::from_ptr(path).to_bytes(),
            )))
        }
    })
}

static PROXY: OnceLock<Mutex<EventLoopProxy<UserEvent>>> = OnceLock::new();
static ACTIONS: OnceLock<Mutex<Vec<ActionTarget>>> = OnceLock::new();
static TABLES: OnceLock<Mutex<Vec<TableData>>> = OnceLock::new();

#[derive(Debug)]
struct TableData {
    table: usize,
    rows: Vec<String>,
    /// Two lines a row with an icon column first; see `Kind::List`.
    tall: bool,
    swatches: bool,
    icons: Vec<std::path::PathBuf>,
}

/// The identifier of a tall table's icon column.
const ICON_COLUMN: &str = "quill-icon";

#[derive(Clone, Copy)]
struct ActionTarget {
    control: usize,
    panel: usize,
    id: &'static str,
    choice: Option<(usize, bool, bool)>,
    default: bool,
}

fn actions() -> &'static Mutex<Vec<ActionTarget>> {
    ACTIONS.get_or_init(|| Mutex::new(Vec::new()))
}

fn tables() -> &'static Mutex<Vec<TableData>> {
    TABLES.get_or_init(|| Mutex::new(Vec::new()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DialogKeyAction {
    Default,
    Cancel,
}

fn dialog_key_action(chars: &str, flags: usize) -> Option<DialogKeyAction> {
    match chars.chars().next()? {
        // Return, and Enter on the keypad (or Fn-Return), as in any Mac dialog.
        '\r' | '\n' | '\u{3}' => Some(DialogKeyAction::Default),
        '\u{1b}' => Some(DialogKeyAction::Cancel),
        '.' if flags & (1usize << 20) != 0 => Some(DialogKeyAction::Cancel),
        _ => None,
    }
}

fn activate_dialog_key(panel: *mut AnyObject, action: DialogKeyAction) -> bool {
    let target = actions().lock().ok().and_then(|targets| {
        targets.iter().find_map(|target| {
            if target.panel != panel as usize {
                return None;
            }
            match action {
                DialogKeyAction::Cancel => (target.id == "cancel").then_some(target.control),
                DialogKeyAction::Default => target.default.then_some(target.control),
            }
        })
    });
    let Some(target) = target else {
        return false;
    };
    unsafe {
        let _: () =
            msg_send![target as *mut AnyObject, performClick: std::ptr::null::<AnyObject>()];
    }
    true
}

/// Move through the citation results while leaving the search field active.
fn move_citation_selection(panel: *mut AnyObject, delta: isize) -> bool {
    let Ok(targets) = actions().lock() else {
        return false;
    };
    let control = |id| {
        targets
            .iter()
            .find(|target| target.panel == panel as usize && target.id == id)
            .map(|target| target.control as *mut AnyObject)
    };
    let (Some(search), Some(list)) = (control("search"), control("list")) else {
        return false;
    };
    drop(targets);
    // Both controls belong to the panel handling this event. Other dialogs
    // can use the same IDs, so check the control types before messaging them.
    unsafe {
        let is_field: bool = msg_send![search, isKindOfClass: class!(NSTextField)];
        let is_table: bool = msg_send![list, isKindOfClass: class!(NSTableView)];
        if !is_field || !is_table {
            return false;
        }
        let editor: *mut AnyObject = msg_send![search, currentEditor];
        let responder: *mut AnyObject = msg_send![panel, firstResponder];
        if editor.is_null() || editor != responder {
            return false;
        }
        let composing: bool = msg_send![editor, hasMarkedText];
        if composing {
            return false;
        }
        let count: isize = msg_send![list, numberOfRows];
        if count > 0 {
            let selected: isize = msg_send![list, selectedRow];
            let row = (selected + delta).clamp(0, count - 1);
            let indexes: *mut AnyObject =
                msg_send![class!(NSIndexSet), indexSetWithIndex: row as usize];
            let _: () = msg_send![list, selectRowIndexes: indexes byExtendingSelection: false];
            let _: () = msg_send![list, scrollRowToVisible: row];
        }
    }
    true
}

extern "C" fn dialog_send_event(this: *mut AnyObject, _cmd: Sel, event: *mut AnyObject) {
    let event_type: usize = unsafe { msg_send![event, type] };
    if event_type == 10 {
        // NSWindow sees key-down events here before a field editor can
        // consume Return or Escape as text-navigation keys.
        let chars: *mut AnyObject = unsafe { msg_send![event, charactersIgnoringModifiers] };
        let flags: usize = unsafe { msg_send![event, modifierFlags] };
        let chars = unsafe { rust_string(chars) };
        if let Some(action) = dialog_key_action(&chars, flags)
            && activate_dialog_key(this, action)
        {
            return;
        }
        const EDITING_MODIFIERS: usize = 0x1e0000; // Shift, Control, Option, Command.
        if flags & EDITING_MODIFIERS == 0 {
            let delta = match chars.as_str() {
                "\u{f700}" => -1,
                "\u{f701}" => 1,
                _ => 0,
            };
            if delta != 0 && move_citation_selection(this, delta) {
                return;
            }
        }
    }
    unsafe {
        let _: () = msg_send![super(this, class!(NSPanel)), sendEvent: event];
    }
}

fn dialog_panel_class() -> &'static AnyClass {
    if let Some(class) = AnyClass::get("QuillDialogPanel") {
        return class;
    }
    let raw = unsafe {
        objc2::ffi::objc_allocateClassPair(
            class!(NSPanel) as *const AnyClass as *const _,
            c"QuillDialogPanel".as_ptr(),
            0,
        )
    };
    assert!(!raw.is_null(), "could not create dialog panel class");
    unsafe {
        let send_event: extern "C" fn(*mut AnyObject, Sel, *mut AnyObject) = dialog_send_event;
        objc2::ffi::class_addMethod(
            raw,
            sel!(sendEvent:).as_ptr(),
            Some(std::mem::transmute::<
                extern "C" fn(*mut AnyObject, Sel, *mut AnyObject),
                unsafe extern "C" fn(),
            >(send_event)),
            c"v@:@".as_ptr(),
        );
        let equivalent: extern "C" fn(*mut AnyObject, Sel, *mut AnyObject) -> bool =
            dialog_key_equivalent;
        objc2::ffi::class_addMethod(
            raw,
            sel!(performKeyEquivalent:).as_ptr(),
            Some(std::mem::transmute::<
                extern "C" fn(*mut AnyObject, Sel, *mut AnyObject) -> bool,
                unsafe extern "C" fn(),
            >(equivalent)),
            c"B@:@".as_ptr(),
        );
        objc2::ffi::objc_registerClassPair(raw);
    }
    AnyClass::get("QuillDialogPanel").expect("dialog panel class was registered")
}

/// Command-X, C, V, A, Z and Shift-Z in a dialog's text field belong to the field.
/// The menu bar would otherwise claim them for the document behind (or, for
/// Cut, find its item disabled and do nothing).
extern "C" fn dialog_key_equivalent(
    this: *mut AnyObject,
    _cmd: Sel,
    event: *mut AnyObject,
) -> bool {
    use crate::commands::Cmd;
    const COMMAND: usize = 1 << 20;
    const SHIFT: usize = 1 << 17;
    const CONTROL_OPTION: usize = (1 << 18) | (1 << 19);
    let flags: usize = unsafe { msg_send![event, modifierFlags] };
    // Shift with Z is Redo; with anything else it is not ours.
    if flags & COMMAND != 0 && flags & CONTROL_OPTION == 0 {
        let chars: *mut AnyObject = unsafe { msg_send![event, charactersIgnoringModifiers] };
        let shift = flags & SHIFT != 0;
        let cmd = match (unsafe { rust_string(chars) }.to_lowercase().as_str(), shift) {
            ("x", false) => Some(Cmd::Cut),
            ("c", false) => Some(Cmd::Copy),
            ("v", false) => Some(Cmd::Paste),
            ("a", false) => Some(Cmd::SelectAll),
            ("z", false) => Some(Cmd::Undo),
            ("z", true) => Some(Cmd::Redo),
            _ => None,
        };
        if cmd.is_some_and(edit_in_field) {
            return true;
        }
    }
    unsafe { msg_send![super(this, class!(NSPanel)), performKeyEquivalent: event] }
}

fn dispatch(sender: *mut AnyObject) {
    let Some(target) = actions()
        .lock()
        .ok()
        .and_then(|a| a.iter().find(|a| a.control == sender as usize).copied())
    else {
        return;
    };
    // IDs are shared by table views and ordinary style popups. Only a table
    // answers selectedRow; a popup's selection is read from its dialog value.
    let is_table: bool = unsafe { msg_send![sender, isKindOfClass: class!(NSTableView)] };
    let choice = if is_table {
        let row: isize = unsafe { msg_send![sender, selectedRow] };
        let double = unsafe {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let event: *mut AnyObject = msg_send![app, currentEvent];
            !event.is_null() && {
                let kind: usize = msg_send![event, type];
                // Only a mouse-up can be a double-click; a selection moved
                // by the keyboard is not.
                let clicks: isize = if kind == 2 {
                    msg_send![event, clickCount]
                } else {
                    0
                };
                clicks >= 2
            }
        };
        (row >= 0).then_some((row as usize, double, false))
    } else if target.choice.is_none() && target.id == "font" {
        unsafe {
            let selected: *mut AnyObject = msg_send![sender, selectedItem];
            if selected.is_null() {
                None
            } else {
                let tag: isize = msg_send![selected, tag];
                // The family's code (see face_code), read by apply_to_model.
                (tag > 0).then(|| ((tag - 1) as usize, false, false))
            }
        }
    } else if target.id.starts_with("std") || target.id.starts_with("cus") {
        // A box of the color pop-out: whether this press was the second of
        // a double-click.
        let double = unsafe {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let event: *mut AnyObject = msg_send![app, currentEvent];
            !event.is_null() && {
                let clicks: isize = msg_send![event, clickCount];
                clicks >= 2
            }
        };
        Some((0, double, false))
    } else {
        target.choice
    };
    if let Some(proxy) = PROXY.get().and_then(|p| p.lock().ok()) {
        let _ = proxy.send_event(UserEvent::NativeDialog {
            panel: target.panel,
            id: target.id,
            choice,
        });
    }
}

extern "C" fn control_action(_this: *mut AnyObject, _cmd: Sel, sender: *mut AnyObject) {
    if !sender.is_null() {
        dispatch(sender);
    }
}

extern "C" fn text_changed(_this: *mut AnyObject, _cmd: Sel, note: *mut AnyObject) {
    if note.is_null() {
        return;
    }
    let sender: *mut AnyObject = unsafe { msg_send![note, object] };
    if !sender.is_null() {
        dispatch(sender);
    }
}

/// Set while Quill itself loads a table or moves its selection. AppKit
/// announces those as if the person had picked a row (a table that cannot
/// be empty selects its first row on loading), which sent Settings back to
/// General as soon as another category was shown.
static LOADING_TABLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

extern "C" fn table_changed(_this: *mut AnyObject, _cmd: Sel, note: *mut AnyObject) {
    if note.is_null() || LOADING_TABLE.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let table: *mut AnyObject = unsafe { msg_send![note, object] };
    if !table.is_null() {
        dispatch(table);
    }
}

extern "C" fn table_rows(_this: *mut AnyObject, _cmd: Sel, table: *mut AnyObject) -> isize {
    tables()
        .lock()
        .ok()
        .and_then(|tables| {
            tables
                .iter()
                .find(|data| data.table == table as usize)
                .map(|data| data.rows.len() as isize)
        })
        .unwrap_or(0)
}

extern "C" fn table_value(
    _this: *mut AnyObject,
    _cmd: Sel,
    table: *mut AnyObject,
    column: *mut AnyObject,
    row: isize,
) -> *mut AnyObject {
    let row = row.max(0) as usize;
    let value = tables().lock().ok().and_then(|tables| {
        tables
            .iter()
            .find(|data| data.table == table as usize)
            .and_then(|data| {
                let text = data.rows.get(row)?.clone();
                Some((text, data.tall, data.swatches, data.icons.get(row).cloned()))
            })
    });
    let Some((value, tall, swatches, icon)) = value else {
        return std::ptr::null_mut();
    };
    if tall {
        // SAFETY: AppKit asks for cell values on the main thread; the
        // column is the table's own, alive for the call.
        let identifier = unsafe {
            let id: *mut AnyObject = msg_send![column, identifier];
            rust_string(id)
        };
        return if identifier == ICON_COLUMN && swatches {
            let rgb = value
                .split_once('\n')
                .and_then(|(_, hex)| crate::palette::parse_hex(hex));
            rgb.map_or(std::ptr::null_mut(), |rgb| unsafe {
                let image = swatch_image(rgb.0, NSSize::new(23.0, 23.0), false);
                msg_send![image, autorelease]
            })
        } else if identifier == ICON_COLUMN {
            icon.map_or(std::ptr::null_mut(), |path| unsafe { file_icon(&path) })
        } else {
            let (name, detail) = value.split_once('\n').unwrap_or((&value, ""));
            unsafe { two_line_text(name, detail) }
        };
    }
    let Some(value) = CString::new(value).ok() else {
        return std::ptr::null_mut();
    };
    unsafe { msg_send![class!(NSString), stringWithUTF8String: value.as_ptr()] }
}

/// The Finder's icon for `path`, autoreleased, sized for a tall row.
unsafe fn file_icon(path: &std::path::Path) -> *mut AnyObject {
    let text = NSString::from_str(&path.to_string_lossy());
    unsafe {
        let workspace: *mut AnyObject = msg_send![class!(NSWorkspace), sharedWorkspace];
        let image: *mut AnyObject = msg_send![workspace, iconForFile: &*text];
        if !image.is_null() {
            let _: () = msg_send![image, setSize: NSSize::new(28.0, 28.0)];
        }
        image
    }
}

/// `name` over `detail` in smaller gray type, autoreleased, for a tall row.
unsafe fn two_line_text(name: &str, detail: &str) -> *mut AnyObject {
    unsafe {
        let out: *mut AnyObject = msg_send![class!(NSMutableAttributedString), new];
        let parts = [
            (format!("{name}\n"), 13.0f64, false),
            (detail.to_string(), 11.0f64, true),
        ];
        for (text, size, gray) in parts {
            let font: *mut AnyObject = msg_send![class!(NSFont), systemFontOfSize: size];
            let color: *mut AnyObject = if gray {
                msg_send![class!(NSColor), secondaryLabelColor]
            } else {
                msg_send![class!(NSColor), labelColor]
            };
            // The values of NSFontAttributeName and NSForegroundColorAttributeName.
            let font_key = NSString::from_str("NSFont");
            let color_key = NSString::from_str("NSColor");
            let keys: [*const AnyObject; 2] = [
                Retained::as_ptr(&font_key).cast(),
                Retained::as_ptr(&color_key).cast(),
            ];
            let values = [font, color];
            let attrs: *mut AnyObject = msg_send![
                class!(NSDictionary),
                dictionaryWithObjects: values.as_ptr()
                forKeys: keys.as_ptr()
                count: 2usize
            ];
            let text = NSString::from_str(&text);
            let piece: *mut AnyObject = msg_send![class!(NSAttributedString), alloc];
            let piece: *mut AnyObject = msg_send![piece, initWithString: &*text attributes: attrs];
            let _: () = msg_send![out, appendAttributedString: piece];
            let _: () = msg_send![piece, release];
        }
        msg_send![out, autorelease]
    }
}

extern "C" fn should_close(_this: *mut AnyObject, _cmd: Sel, panel: *mut AnyObject) -> bool {
    let key = panel as usize;
    if let Some(proxy) = PROXY.get().and_then(|p| p.lock().ok()) {
        let _ = proxy.send_event(UserEvent::NativeDialog {
            panel: key,
            id: "cancel",
            choice: None,
        });
    }
    false
}

/// Install the selectors used by native dialog controls on winit's existing
/// application delegate.
pub fn install(proxy: EventLoopProxy<UserEvent>) {
    let _ = PROXY.set(Mutex::new(proxy));
    let Some(class) = AnyClass::get("WinitApplicationDelegate") else {
        return;
    };
    unsafe {
        let action: extern "C" fn(*mut AnyObject, Sel, *mut AnyObject) = control_action;
        let text: extern "C" fn(*mut AnyObject, Sel, *mut AnyObject) = text_changed;
        let close: extern "C" fn(*mut AnyObject, Sel, *mut AnyObject) -> bool = should_close;
        objc2::ffi::class_addMethod(
            class as *const AnyClass as *mut _,
            sel!(quillDialogAction:).as_ptr(),
            Some(std::mem::transmute::<
                extern "C" fn(*mut AnyObject, Sel, *mut AnyObject),
                unsafe extern "C" fn(),
            >(action)),
            c"v@:@".as_ptr(),
        );
        for selector in [
            sel!(quillDialogRadio0:),
            sel!(quillDialogRadio1:),
            sel!(quillDialogRadio2:),
        ] {
            objc2::ffi::class_addMethod(
                class as *const AnyClass as *mut _,
                selector.as_ptr(),
                Some(std::mem::transmute::<
                    extern "C" fn(*mut AnyObject, Sel, *mut AnyObject),
                    unsafe extern "C" fn(),
                >(action)),
                c"v@:@".as_ptr(),
            );
        }
        objc2::ffi::class_addMethod(
            class as *const AnyClass as *mut _,
            sel!(controlTextDidChange:).as_ptr(),
            Some(std::mem::transmute::<
                extern "C" fn(*mut AnyObject, Sel, *mut AnyObject),
                unsafe extern "C" fn(),
            >(text)),
            c"v@:@".as_ptr(),
        );
        let table_note: extern "C" fn(*mut AnyObject, Sel, *mut AnyObject) = table_changed;
        objc2::ffi::class_addMethod(
            class as *const AnyClass as *mut _,
            sel!(tableViewSelectionDidChange:).as_ptr(),
            Some(std::mem::transmute::<
                extern "C" fn(*mut AnyObject, Sel, *mut AnyObject),
                unsafe extern "C" fn(),
            >(table_note)),
            c"v@:@".as_ptr(),
        );
        let rows: extern "C" fn(*mut AnyObject, Sel, *mut AnyObject) -> isize = table_rows;
        objc2::ffi::class_addMethod(
            class as *const AnyClass as *mut _,
            sel!(numberOfRowsInTableView:).as_ptr(),
            Some(std::mem::transmute::<
                extern "C" fn(*mut AnyObject, Sel, *mut AnyObject) -> isize,
                unsafe extern "C" fn(),
            >(rows)),
            c"q@:@".as_ptr(),
        );
        let value: extern "C" fn(
            *mut AnyObject,
            Sel,
            *mut AnyObject,
            *mut AnyObject,
            isize,
        ) -> *mut AnyObject = table_value;
        objc2::ffi::class_addMethod(
            class as *const AnyClass as *mut _,
            sel!(tableView:objectValueForTableColumn:row:).as_ptr(),
            Some(std::mem::transmute::<
                extern "C" fn(
                    *mut AnyObject,
                    Sel,
                    *mut AnyObject,
                    *mut AnyObject,
                    isize,
                ) -> *mut AnyObject,
                unsafe extern "C" fn(),
            >(value)),
            c"@@:@@q".as_ptr(),
        );
        objc2::ffi::class_addMethod(
            class as *const AnyClass as *mut _,
            sel!(windowShouldClose:).as_ptr(),
            Some(std::mem::transmute::<
                extern "C" fn(*mut AnyObject, Sel, *mut AnyObject) -> bool,
                unsafe extern "C" fn(),
            >(close)),
            c"B@:@".as_ptr(),
        );
    }
}

/// Native conversion is deliberately conservative. A custom canvas item may
/// be interactive or a live preview, so it remains in the old renderer.
pub fn supported(dialog: &Dialog) -> bool {
    is_alert(dialog) || !dialog.needs_canvas()
}

fn is_alert(dialog: &Dialog) -> bool {
    dialog.plain
        && dialog
            .items
            .iter()
            .any(|item| item.id == "alert_icon" && matches!(item.kind, Kind::Custom))
}

fn alert_message(dialog: &Dialog) -> String {
    dialog
        .items
        .iter()
        .filter(|item| matches!(item.kind, Kind::Text))
        .map(|item| item.label.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

fn native_title(dialog: &Dialog) -> &str {
    dialog.native_title.as_deref().unwrap_or(&dialog.title)
}

#[derive(Clone, Copy)]
enum ControlKind {
    Button,
    Check,
    Radio(u8),
    Field,
    Popup(bool),
    /// A segmented control: a pop-up's choices side by side.
    Segmented,
    Static,
    Group,
    Table,
    /// A color button; the color its picture was last drawn in.
    Swatch,
    /// An NSStepper kept at zero, so a press reads as +1 or -1.
    Stepper,
}

struct Control {
    object: Retained<AnyObject>,
    _container: Option<Retained<AnyObject>>,
    id: &'static str,
    kind: ControlKind,
    options: Option<Vec<String>>,
    /// For a color button, the color its picture shows now.
    swatch: std::cell::Cell<(u32, bool)>,
}

pub struct NativeDialog {
    panel: Retained<AnyObject>,
    // An NSAlert owns its window and buttons. Ordinary dialogs do not need
    // a separate owner because their NSPanel owns every control directly.
    _alert: Option<Retained<AnyObject>>,
    parent: *mut AnyObject,
    controls: Vec<Control>,
    /// The panel popped out beside a control, while there is one.
    popover: Option<Popover>,
    depth: usize,
    title: String,
    modeless: bool,
    /// Shows the Find window (`Dialog::find_window`).
    find_window: bool,
    alert_message: Option<String>,
    /// Tab visits the fields in item order (see `Dialog::tab_in_order`).
    tab_in_order: bool,
}

impl NativeDialog {
    pub fn panel_id(&self) -> usize {
        Retained::as_ptr(&self.panel) as usize
    }

    pub fn activate(&self) {
        let panel = Retained::as_ptr(&self.panel) as *mut AnyObject;
        unsafe {
            let _: () = msg_send![panel, makeKeyAndOrderFront: std::ptr::null::<AnyObject>()];
        }
    }

    pub fn activate_find(&self) {
        if !self.find_window {
            return;
        }
        let panel = Retained::as_ptr(&self.panel) as *mut AnyObject;
        unsafe {
            let _: () = msg_send![panel, makeKeyAndOrderFront: std::ptr::null::<AnyObject>()];
            if let Some(control) = self.controls.iter().find(|c| c.id == "find") {
                let _: bool =
                    msg_send![panel, makeFirstResponder: Retained::as_ptr(&control.object)];
            }
        }
    }

    /// Open or close Find's Replace part in the same native window, keeping
    /// its top-left corner, and retitle it to match.
    pub fn resize_find(&mut self, depth: usize, dialog: &Dialog) -> bool {
        if self.depth != depth || !self.find_window || !dialog.find_window {
            return false;
        }
        let panel = Retained::as_ptr(&self.panel) as *mut AnyObject;
        unsafe {
            let old: NSRect = msg_send![panel, frame];
            let content_rect = NSRect::new(
                NSPoint::ZERO,
                NSSize::new(dialog.width as f64 * SCALE, dialog.height as f64 * SCALE),
            );
            let mut frame: NSRect = msg_send![panel, frameRectForContentRect: content_rect];
            frame.origin = NSPoint::new(
                old.origin.x,
                old.origin.y + old.size.height - frame.size.height,
            );
            let _: bool = msg_send![panel, makeFirstResponder: std::ptr::null::<AnyObject>()];
            if let Ok(mut targets) = actions().lock() {
                targets.retain(|a| a.panel != panel as usize);
            }
            for control in &self.controls {
                let view = control._container.as_ref().unwrap_or(&control.object);
                let _: () = msg_send![&**view, removeFromSuperview];
            }
            self.controls.clear();
            let _: () = msg_send![panel, setFrame: frame display: true];
            // "Find" or "Find and Replace", as the part now showing.
            let title = NSString::from_str(native_title(dialog));
            let _: () = msg_send![panel, setTitle: &*title];
            self.title = native_title(dialog).to_string();
            let content: *mut AnyObject = msg_send![panel, contentView];
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let delegate: *mut AnyObject = msg_send![app, delegate];
            for item in &dialog.items {
                let rect = native_rect(item.rect, dialog.height as f64 * SCALE);
                let Some((object, container, kind)) =
                    make_control(item, rect, panel, delegate, content)
                else {
                    return false;
                };
                self.controls.push(Control {
                    object,
                    _container: container,
                    id: item.id,
                    kind,
                    options: match &item.kind {
                        Kind::Popup { options, .. } => Some(options.clone()),
                        _ => None,
                    },
                    swatch: std::cell::Cell::new((0, false)),
                });
            }
            let _: () = msg_send![panel, recalculateKeyViewLoop];
            if let Some(control) = self
                .controls
                .iter()
                .find(|c| Some(c.id) == dialog.focused_id())
            {
                let _: bool =
                    msg_send![panel, makeFirstResponder: Retained::as_ptr(&control.object)];
            }
        }
        self.sync_from_model(dialog);
        true
    }

    pub fn matches(&self, depth: usize, dialog: &Dialog) -> bool {
        if let Some(message) = &self.alert_message {
            return self.depth == depth
                && is_alert(dialog)
                && *message == alert_message(dialog)
                && self.controls.len()
                    == dialog
                        .items
                        .iter()
                        .filter(|item| matches!(item.kind, Kind::Button { .. }))
                        .count()
                && self.controls.iter().all(|control| {
                    dialog.items.iter().any(|item| {
                        item.id == control.id && matches!(item.kind, Kind::Button { .. })
                    })
                });
        }
        self.depth == depth
            && self.title == native_title(dialog)
            && self.modeless == dialog.modeless
            && self.controls.len() == dialog.items.len()
            && self
                .controls
                .iter()
                .zip(&dialog.items)
                .all(|(control, item)| control.id == item.id && control.matches(item))
    }

    /// Where this window's top-left corner is, when `dialog` is the same
    /// kind of window rebuilt in its place (Preferences changing panels,
    /// Table Properties changing tabs).
    /// The new window opens there instead of back in the middle.
    pub fn top_left_for(&self, dialog: &Dialog) -> Option<(f64, f64)> {
        if self.alert_message.is_some()
            || is_alert(dialog)
            || self.modeless != dialog.modeless
            || self.title != native_title(dialog)
        {
            return None;
        }
        let panel = Retained::as_ptr(&self.panel) as *mut AnyObject;
        let frame: NSRect = unsafe { msg_send![panel, frame] };
        Some((frame.origin.x, frame.origin.y + frame.size.height))
    }

    pub fn show(
        window: &Window,
        depth: usize,
        dialog: &Dialog,
        top_left: Option<(f64, f64)>,
    ) -> Option<Self> {
        let handle = window.window_handle().ok()?.as_raw();
        let RawWindowHandle::AppKit(handle) = handle else {
            return None;
        };
        let view = handle.ns_view.as_ptr().cast::<AnyObject>();
        let parent: *mut AnyObject = unsafe { msg_send![view, window] };
        if parent.is_null() {
            return None;
        }
        Self::show_with_parent(parent, depth, dialog, top_left)
    }

    /// Application settings do not need a document window as their parent.
    pub fn show_standalone(
        depth: usize,
        dialog: &Dialog,
        top_left: Option<(f64, f64)>,
    ) -> Option<Self> {
        Self::show_with_parent(std::ptr::null_mut(), depth, dialog, top_left)
    }

    fn show_with_parent(
        parent: *mut AnyObject,
        depth: usize,
        dialog: &Dialog,
        top_left: Option<(f64, f64)>,
    ) -> Option<Self> {
        if !supported(dialog) {
            return None;
        }

        if is_alert(dialog) {
            return Self::show_alert(parent, depth, dialog);
        }

        let width = dialog.width as f64 * SCALE;
        let height = dialog.height as f64 * SCALE;
        let rect = NSRect::new(NSPoint::ZERO, NSSize::new(width, height));
        let style: usize = 1 | 2; // titled + closable
        let panel_class = dialog_panel_class();
        let raw: *mut AnyObject = unsafe { msg_send![panel_class, alloc] };
        let raw: *mut AnyObject = unsafe {
            msg_send![raw, initWithContentRect: rect styleMask: style backing: 2usize defer: false]
        };
        let panel = unsafe { Retained::from_raw(raw) }?;
        let panel_ptr = Retained::as_ptr(&panel) as *mut AnyObject;
        let title = NSString::from_str(native_title(dialog));
        let app: *mut AnyObject = unsafe { msg_send![class!(NSApplication), sharedApplication] };
        let delegate: *mut AnyObject = unsafe { msg_send![app, delegate] };
        unsafe {
            let _: () = msg_send![panel_ptr, setTitle: &*title];
            let background: *mut AnyObject = msg_send![class!(NSColor), windowBackgroundColor];
            let _: () = msg_send![panel_ptr, setOpaque: true];
            let _: () = msg_send![panel_ptr, setBackgroundColor: background];
            let _: () = msg_send![panel_ptr, setReleasedWhenClosed: false];
            let _: () = msg_send![panel_ptr, setDelegate: delegate];
            let _: () = msg_send![panel_ptr, setHidesOnDeactivate: false];
            let _: () = msg_send![panel_ptr, setAutorecalculatesKeyViewLoop: true];
            // A child NSPanel may otherwise leave its document window key,
            // sending Return, Escape and Command-period to winit instead of
            // the native controls and first responder.
            let _: () = msg_send![panel_ptr, setBecomesKeyOnlyIfNeeded: false];
            // A dialog over a document floats above it. Settings with no
            // document is a window of its own: floating would keep it
            // above other programs' windows after switching away.
            // Over a document it floats like a tool window, and goes away
            // with the program when another one is in front.
            // Settings is rebuilt as the category changes. The system's
            // window animations would show that as the window shrinking
            // and fading in and out.
            if parent.is_null() || top_left.is_some() {
                // NSWindowAnimationBehaviorNone.
                let _: () = msg_send![panel_ptr, setAnimationBehavior: 2isize];
            }
            if dialog.modeless && !parent.is_null() {
                let _: () = msg_send![panel_ptr, setFloatingPanel: true];
                let _: () = msg_send![panel_ptr, setHidesOnDeactivate: true];
            }
        }
        let content: *mut AnyObject = unsafe { msg_send![panel_ptr, contentView] };
        if content.is_null() {
            return None;
        }

        let mut controls = Vec::with_capacity(dialog.items.len());
        for item in &dialog.items {
            let frame = native_rect(item.rect, height);
            let (object, container, kind) =
                (unsafe { make_control(item, frame, panel_ptr, delegate, content) })?;
            controls.push(Control {
                object,
                _container: container,
                id: item.id,
                kind,
                options: match &item.kind {
                    Kind::Popup { options, .. } => Some(options.clone()),
                    _ => None,
                },
                swatch: std::cell::Cell::new(match &item.kind {
                    Kind::Swatch { rgb, .. } => (*rgb, item.unset),
                    _ => (0, false),
                }),
            });
        }
        let mut result = Self {
            panel,
            _alert: None,
            parent,
            controls,
            popover: None,
            depth,
            title: native_title(dialog).to_string(),
            modeless: dialog.modeless,
            find_window: dialog.find_window,
            alert_message: None,
            tab_in_order: dialog.tab_in_order,
        };
        if dialog.tab_in_order {
            unsafe {
                let _: () = msg_send![panel_ptr, setAutorecalculatesKeyViewLoop: false];
            }
        }
        result.sync_from_model(dialog);
        unsafe {
            let _: () = msg_send![panel_ptr, recalculateKeyViewLoop];
            if let Some(id) = dialog.focused_id()
                && let Some(control) = result.controls.iter().find(|control| control.id == id)
            {
                let _: () = msg_send![panel_ptr, setInitialFirstResponder: Retained::as_ptr(&control.object)];
                let _: bool = msg_send![
                    panel_ptr,
                    makeFirstResponder: Retained::as_ptr(&control.object)
                ];
            }
            if !parent.is_null() && dialog.find_window {
                let parent_frame: NSRect = msg_send![parent, frame];
                let frame: NSRect = msg_send![panel_ptr, frame];
                let origin = NSPoint::new(
                    parent_frame.origin.x + (parent_frame.size.width - frame.size.width) / 2.0,
                    parent_frame.origin.y + (parent_frame.size.height - frame.size.height) / 2.0,
                );
                let _: () = msg_send![panel_ptr, setFrameOrigin: origin];
            } else if let Some((x, y)) = top_left {
                let _: () = msg_send![panel_ptr, setFrameTopLeftPoint: NSPoint::new(x, y)];
            } else {
                let _: () = msg_send![panel_ptr, center];
            }
            if dialog.modeless {
                let _: () =
                    msg_send![panel_ptr, makeKeyAndOrderFront: std::ptr::null::<AnyObject>()];
                let _: () = msg_send![panel_ptr, makeKeyWindow];
            } else {
                // Keep a modal panel attached to its document while letting
                // winit's event loop continue to drive both windows.
                if !parent.is_null() {
                    let _: () = msg_send![parent, addChildWindow: panel_ptr ordered: 1isize];
                }
                let _: () =
                    msg_send![panel_ptr, makeKeyAndOrderFront: std::ptr::null::<AnyObject>()];
                let _: () = msg_send![panel_ptr, makeKeyWindow];
            }
        }
        Some(result)
    }

    fn show_alert(parent: *mut AnyObject, depth: usize, dialog: &Dialog) -> Option<Self> {
        let raw: *mut AnyObject = unsafe { msg_send![class!(NSAlert), alloc] };
        let raw: *mut AnyObject = unsafe { msg_send![raw, init] };
        let alert = unsafe { Retained::from_raw(raw) }?;
        let alert_ptr = Retained::as_ptr(&alert) as *mut AnyObject;
        let message_text = alert_message(dialog);
        let message = NSString::from_str(&message_text);
        let app: *mut AnyObject = unsafe { msg_send![class!(NSApplication), sharedApplication] };
        let delegate: *mut AnyObject = unsafe { msg_send![app, delegate] };
        let button_count = dialog
            .items
            .iter()
            .filter(|item| matches!(item.kind, Kind::Button { .. }))
            .count();
        unsafe {
            let _: () = msg_send![alert_ptr, setMessageText: &*message];
            // One-button notices are informational. Questions with a Cancel
            // choice use the standard warning appearance.
            let style: isize = if button_count == 1 { 1 } else { 0 };
            let _: () = msg_send![alert_ptr, setAlertStyle: style];
            let _: () = msg_send![alert_ptr, setShowsHelp: false];
            let _: () = msg_send![alert_ptr, setShowsSuppressionButton: false];
        }

        let panel_ptr: *mut AnyObject = unsafe { msg_send![alert_ptr, window] };
        let panel = unsafe { Retained::retain(panel_ptr) }?;
        let panel_ptr = Retained::as_ptr(&panel) as *mut AnyObject;

        let mut controls = Vec::with_capacity(button_count);
        for item in dialog
            .items
            .iter()
            .filter(|item| matches!(item.kind, Kind::Button { .. }))
        {
            let title = NSString::from_str(&item.label);
            let button_ptr: *mut AnyObject =
                unsafe { msg_send![alert_ptr, addButtonWithTitle: &*title] };
            let button = unsafe { Retained::retain(button_ptr) }?;
            unsafe {
                let _: () = msg_send![button_ptr, setTarget: delegate];
                let _: () = msg_send![button_ptr, setAction: sel!(quillDialogAction:)];
                if item.id == "cancel" {
                    let escape = NSString::from_str("\u{1b}");
                    let _: () = msg_send![button_ptr, setKeyEquivalent: &*escape];
                }
            }
            actions().lock().ok()?.push(ActionTarget {
                control: button_ptr as usize,
                panel: panel_ptr as usize,
                id: item.id,
                choice: None,
                default: matches!(&item.kind, Kind::Button { default: true }),
            });
            controls.push(Control {
                object: button,
                _container: None,
                id: item.id,
                kind: ControlKind::Button,
                options: None,
                swatch: std::cell::Cell::new((0, false)),
            });
        }

        unsafe {
            // NSAlert keeps placeholder controls until it performs its final
            // layout pass. Without this, a manually presented alert can show
            // its normally hidden help, suppression and spare button views.
            let _: () = msg_send![alert_ptr, layout];
            let _: () = msg_send![panel_ptr, setDelegate: delegate];
            let _: () = msg_send![panel_ptr, setReleasedWhenClosed: false];
            if !parent.is_null() {
                let _: () = msg_send![parent, addChildWindow: panel_ptr ordered: 1isize];
            }
            let _: () = msg_send![panel_ptr, center];
            let _: () = msg_send![panel_ptr, makeKeyAndOrderFront: std::ptr::null::<AnyObject>()];
        }
        Some(Self {
            panel,
            _alert: Some(alert),
            parent,
            controls,
            popover: None,
            depth,
            title: dialog.title.clone(),
            modeless: false,
            find_window: false,
            alert_message: Some(message_text),
            tab_in_order: false,
        })
    }

    pub fn apply_to_model(
        &self,
        dialog: &mut Dialog,
        changed: &'static str,
        choice: Option<(usize, bool, bool)>,
    ) {
        // Which arrow of a stepper was pressed, read before the fields are:
        // the press changes the model's field once they have been.
        let stepped = self.controls.iter().find_map(|c| {
            if c.id != changed || !matches!(c.kind, ControlKind::Stepper) {
                return None;
            }
            let ptr = Retained::as_ptr(&c.object) as *mut AnyObject;
            let value: f64 = unsafe { msg_send![ptr, doubleValue] };
            let _: () = unsafe { msg_send![ptr, setDoubleValue: 0.0f64] };
            (value != 0.0).then_some(value > 0.0)
        });
        // AppKit handles checkboxes. Quill handles radio groups explicitly so
        // groups in different boxes cannot interfere with one another.
        let radio_group = self.controls.iter().find_map(|c| {
            (c.id == changed).then_some(match c.kind {
                ControlKind::Radio(group) => Some(group),
                _ => None,
            })?
        });
        for control in &self.controls {
            let ptr = Retained::as_ptr(&control.object) as *mut AnyObject;
            unsafe {
                match control.kind {
                    ControlKind::Field => {
                        let s: *mut AnyObject = msg_send![ptr, stringValue];
                        let value = rust_string(s);
                        let editor: *mut AnyObject = msg_send![ptr, currentEditor];
                        if let Some(item) = dialog.items.iter_mut().find(|i| i.id == control.id)
                            && let Kind::Field { text, sel } = &mut item.kind
                        {
                            if !editor.is_null() {
                                let range: NSRange = msg_send![editor, selectedRange];
                                *sel = (
                                    byte_offset(&value, range.location),
                                    byte_offset(
                                        &value,
                                        range.location.saturating_add(range.length),
                                    ),
                                );
                            } else if *text != value {
                                *sel = (value.len(), value.len());
                            }
                            *text = value;
                        }
                    }
                    ControlKind::Popup(menu_button) => {
                        let selected: isize = msg_send![ptr, indexOfSelectedItem];
                        let selected = if menu_button {
                            selected.saturating_sub(1)
                        } else {
                            selected
                        };
                        dialog.set_selected(control.id, selected.max(0) as usize);
                    }
                    ControlKind::Segmented => {
                        let selected: isize = msg_send![ptr, selectedSegment];
                        dialog.set_selected(control.id, selected.max(0) as usize);
                    }
                    ControlKind::Check => {
                        let state: isize = msg_send![ptr, state];
                        if state == -1 {
                            dialog.set_check3(control.id, None);
                        } else {
                            dialog.set_on(control.id, state == 1);
                        }
                    }
                    ControlKind::Radio(group) => {
                        if Some(group) == radio_group {
                            dialog.set_on(control.id, control.id == changed);
                        }
                    }
                    ControlKind::Button
                    | ControlKind::Static
                    | ControlKind::Group
                    | ControlKind::Table
                    | ControlKind::Swatch
                    | ControlKind::Stepper => {}
                }
            }
        }
        if let Some(up) = stepped {
            dialog.step(changed, up);
        }
        if let Some((code, bold, italic)) = choice {
            if dialog.font_families(changed).is_some() {
                // A family or one of its faces (see face_code).
                let (family, face) = face_of_code(code);
                dialog.choose_font_face(changed, family, face);
            } else {
                dialog.set_selected(changed, code);
                dialog.set_font_variant(bold, italic);
            }
        }
    }

    /// Keep the document available for application activation while the
    /// app event handler blocks editing behind this modal panel.
    pub fn raise_modal(&self) -> bool {
        if self.modeless {
            return false;
        }
        unsafe {
            let _: () =
                msg_send![&*self.panel, makeKeyAndOrderFront: std::ptr::null::<AnyObject>()];
        }
        true
    }

    pub fn sync_from_model(&mut self, dialog: &Dialog) {
        if self.alert_message.is_some() {
            return;
        }
        for (control, item) in self.controls.iter().zip(&dialog.items) {
            let ptr = Retained::as_ptr(&control.object) as *mut AnyObject;
            unsafe {
                // A hidden item is not drawn, as in the classic dialog.
                let shown = control
                    ._container
                    .as_ref()
                    .map_or(ptr, |c| Retained::as_ptr(c) as *mut AnyObject);
                let _: () = msg_send![shown, setHidden: item.hidden];
                if !matches!(control.kind, ControlKind::Group) {
                    let _: () = msg_send![ptr, setEnabled: item.enabled];
                }
                match &item.kind {
                    Kind::Field { text, sel } => {
                        set_field_enabled(ptr, item.enabled);
                        let current: *mut AnyObject = msg_send![ptr, stringValue];
                        if rust_string(current) != *text {
                            let value = NSString::from_str(text);
                            let _: () = msg_send![ptr, setStringValue: &*value];
                        }
                        let editor: *mut AnyObject = msg_send![ptr, currentEditor];
                        if !editor.is_null() {
                            let a = text[..sel.0].encode_utf16().count();
                            let b = text[..sel.1].encode_utf16().count();
                            let range = NSRange::new(a.min(b), a.abs_diff(b));
                            let _: () = msg_send![editor, setSelectedRange: range];
                        }
                    }
                    Kind::Check {
                        on, mixed, switch, ..
                    } => {
                        let state: isize = if *mixed {
                            -1
                        } else if *on {
                            1
                        } else {
                            0
                        };
                        let _: () = msg_send![ptr, setState: state];
                        // An NSSwitch has no title; its label is a
                        // separate field in the container.
                        if !*switch {
                            let value = NSString::from_str(&item.label);
                            let _: () = msg_send![ptr, setTitle: &*value];
                        }
                    }
                    Kind::Radio { on, .. } => {
                        let state: isize = if *on { 1 } else { 0 };
                        let _: () = msg_send![ptr, setState: state];
                        let value = NSString::from_str(&item.label);
                        let _: () = msg_send![ptr, setTitle: &*value];
                    }
                    Kind::Popup { selected, .. }
                        if matches!(control.kind, ControlKind::Segmented) =>
                    {
                        let _: () = msg_send![ptr, setSelectedSegment: *selected as isize];
                    }
                    Kind::Popup { selected, .. } => {
                        if *selected != usize::MAX
                            && !matches!(control.kind, ControlKind::Popup(true))
                        {
                            let _: () = msg_send![ptr, selectItemAtIndex: *selected as isize];
                        }
                    }
                    Kind::Text | Kind::Note => {
                        set_item_label(ptr, item);
                    }
                    Kind::Button { .. } => {
                        let value = NSString::from_str(&item.label);
                        let _: () = msg_send![ptr, setTitle: &*value];
                    }
                    Kind::Swatch { rgb, button: true }
                        if control.swatch.get() != (*rgb, item.unset) =>
                    {
                        let frame: NSRect = msg_send![ptr, frame];
                        show_swatch(ptr, *rgb, item.unset, frame.size);
                        control.swatch.set((*rgb, item.unset));
                    }
                    Kind::Group if item.rect.h > 1.0 => {
                        let value = NSString::from_str(&item.label);
                        let _: () = msg_send![ptr, setTitle: &*value];
                    }
                    Kind::List {
                        rows, state, icons, ..
                    } if matches!(control.kind, ControlKind::Table) => {
                        let changed = tables().lock().is_ok_and(|mut tables| {
                            let Some(data) =
                                tables.iter_mut().find(|data| data.table == ptr as usize)
                            else {
                                return false;
                            };
                            if data.rows == *rows && data.icons == *icons {
                                return false;
                            }
                            data.rows = rows.clone();
                            data.icons = icons.clone();
                            true
                        });
                        LOADING_TABLE.store(true, std::sync::atomic::Ordering::Relaxed);
                        if changed {
                            let _: () = msg_send![ptr, reloadData];
                        }
                        if !rows.is_empty() {
                            let row = state.selected.min(rows.len() - 1);
                            let selected: isize = msg_send![ptr, selectedRow];
                            if selected != row as isize {
                                let set: *mut AnyObject =
                                    msg_send![class!(NSIndexSet), indexSetWithIndex: row];
                                let _: () = msg_send![ptr, selectRowIndexes: set byExtendingSelection: false];
                                let _: () = msg_send![ptr, scrollRowToVisible: row as isize];
                            }
                        }
                        LOADING_TABLE.store(false, std::sync::atomic::Ordering::Relaxed);
                    }
                    _ => {}
                }
            }
        }
        if self.tab_in_order {
            self.chain_fields(dialog);
        }
        self.sync_popover(dialog);
    }

    /// Make Tab go through the text fields in the order they were added,
    /// skipping those that are hidden or off, and round again.
    fn chain_fields(&self, dialog: &Dialog) {
        let fields: Vec<*mut AnyObject> = self
            .controls
            .iter()
            .zip(&dialog.items)
            .filter(|(c, item)| {
                matches!(c.kind, ControlKind::Field) && item.enabled && !item.hidden
            })
            .map(|(c, _)| Retained::as_ptr(&c.object) as *mut AnyObject)
            .collect();
        for (i, &field) in fields.iter().enumerate() {
            let next = fields[(i + 1) % fields.len()];
            unsafe {
                let _: () = msg_send![field, setNextKeyView: next];
            }
        }
    }

    /// Open, change or close the panel popped out beside a control to match
    /// what the model says.
    fn sync_popover(&mut self, dialog: &Dialog) {
        let Some(spec) = &dialog.popout else {
            self.popover = None;
            return;
        };
        if self.popover.as_ref().is_some_and(|p| p.spec == *spec) {
            return;
        }
        let panel = Retained::as_ptr(&self.panel) as *mut AnyObject;
        let Some(anchor) = self.controls.iter().find(|c| c.id == spec.anchor) else {
            return;
        };
        let anchor = Retained::as_ptr(&anchor.object) as *mut AnyObject;
        unsafe {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let delegate: *mut AnyObject = msg_send![app, delegate];
            let Some((view, controls)) = popover_view(spec, panel, delegate) else {
                return;
            };
            let vc: *mut AnyObject = msg_send![class!(NSViewController), new];
            if vc.is_null() {
                return;
            }
            let _: () = msg_send![vc, setView: Retained::as_ptr(&view) as *mut AnyObject];
            if let Some(p) = &mut self.popover {
                // Already open: swap what is in it, as a box is chosen.
                let _: () = msg_send![&*p.object, setContentViewController: vc];
                if let Ok(mut a) = actions().lock() {
                    a.retain(|a| !p.controls.contains(&a.control));
                }
                p.controls = controls;
                p.spec = spec.clone();
            } else {
                let raw: *mut AnyObject = msg_send![class!(NSPopover), new];
                if let Some(object) = Retained::from_raw(raw) {
                    // Transient: a press outside puts it away.
                    let _: () = msg_send![&*object, setBehavior: 1isize];
                    let _: () = msg_send![&*object, setContentViewController: vc];
                    let bounds: NSRect = msg_send![anchor, bounds];
                    // Below the control. Buttons are flipped views, where
                    // the lower edge is MaxY (3) rather than MinY (1).
                    let flipped: bool = msg_send![anchor, isFlipped];
                    let below: usize = if flipped { 3 } else { 1 };
                    let _: () = msg_send![
                        &*object, showRelativeToRect: bounds ofView: anchor preferredEdge: below
                    ];
                    self.popover = Some(Popover {
                        object,
                        spec: spec.clone(),
                        controls,
                        opened: std::time::Instant::now(),
                    });
                }
            }
            let _: () = msg_send![vc, release];
        }
    }

    /// Whether the system put the popped-out panel away by itself (a press
    /// outside it), so the model should forget it.
    pub fn popover_dismissed(&mut self) -> bool {
        let Some(p) = &self.popover else {
            return false;
        };
        if p.opened.elapsed() < std::time::Duration::from_millis(300) {
            return false;
        }
        let shown: bool = unsafe { msg_send![&*p.object, isShown] };
        if shown {
            return false;
        }
        self.popover = None;
        true
    }

    pub fn list_outcome(
        dialog: &mut Dialog,
        id: &'static str,
        choice: Option<(usize, bool, bool)>,
    ) -> Option<Outcome> {
        let (row, double, _) = choice?;
        let Kind::List { double: button, .. } = &dialog.item(id)?.kind else {
            return None;
        };
        let button = *button;
        dialog.select_row(id, row);
        Some(match button {
            Some(button) if double => Outcome::Button(button),
            _ => Outcome::Changed(id),
        })
    }

    pub fn outcome(dialog: &Dialog, id: &'static str) -> Outcome {
        match id {
            "ok" => Outcome::Ok,
            "cancel" => Outcome::Cancel,
            "apply" => Outcome::Apply,
            id if dialog.items.iter().any(|item| {
                item.id == id
                    && matches!(
                        item.kind,
                        Kind::Button { .. } | Kind::Swatch { button: true, .. }
                    )
            }) =>
            {
                Outcome::Button(id)
            }
            // A stepper's press is a change to its field.
            id => match dialog.item(id).map(|item| &item.kind) {
                Some(Kind::Stepper { field, .. }) => Outcome::Changed(field),
                _ => Outcome::Changed(id),
            },
        }
    }
}

impl Control {
    fn matches(&self, item: &crate::dialog::Item) -> bool {
        match (&self.kind, &item.kind) {
            (ControlKind::Button, Kind::Button { .. })
            | (ControlKind::Check, Kind::Check { .. })
            | (ControlKind::Field, Kind::Field { .. })
            | (ControlKind::Static, Kind::Text | Kind::Note)
            | (ControlKind::Group, Kind::Group) => true,
            (ControlKind::Table, Kind::List { .. }) => true,
            (ControlKind::Swatch, Kind::Swatch { button: true, .. }) => true,
            (ControlKind::Stepper, Kind::Stepper { .. }) => true,
            (ControlKind::Radio(a), Kind::Radio { group: b, .. }) => a == b,
            (
                ControlKind::Segmented,
                Kind::Popup {
                    options, selected, ..
                },
            ) => {
                item.segmented
                    && *selected != usize::MAX
                    && self.options.as_ref().is_some_and(|old| old == options)
            }
            (
                ControlKind::Popup(menu_button),
                Kind::Popup {
                    options, selected, ..
                },
            ) if !item.segmented => {
                // A menu button keeps its kind whatever the model holds: it
                // records the last item chosen, which must not rebuild the
                // window (and reselect the text being typed) on the next edit.
                (*menu_button || *selected != usize::MAX)
                    && self.options.as_ref().is_some_and(|old| old == options)
            }
            _ => false,
        }
    }
}

impl Drop for NativeDialog {
    fn drop(&mut self) {
        let panel = Retained::as_ptr(&self.panel) as *mut AnyObject;
        if let Ok(mut a) = actions().lock() {
            a.retain(|a| a.panel != panel as usize);
        }
        if let Ok(mut tables) = tables().lock() {
            tables.retain(|data| {
                !self
                    .controls
                    .iter()
                    .any(|control| Retained::as_ptr(&control.object) as usize == data.table)
            });
        }
        unsafe {
            let _: () = msg_send![panel, setDelegate: std::ptr::null::<AnyObject>()];
            if self.modeless {
                let _: () = msg_send![panel, orderOut: std::ptr::null::<AnyObject>()];
            } else {
                if !self.parent.is_null() {
                    let _: () = msg_send![self.parent, removeChildWindow: panel];
                }
                let _: () = msg_send![panel, orderOut: std::ptr::null::<AnyObject>()];
            }
            if !self.parent.is_null() {
                let _: () =
                    msg_send![self.parent, makeKeyAndOrderFront: std::ptr::null::<AnyObject>()];
            }
        }
    }
}

/// Give a menu-bar editing command to the text field being edited in a
/// dialog, if there is one. The menu bar's Cut, Copy, Paste, Select All,
/// Undo and Redo otherwise act on the document behind a Find or Replace window.
/// Returns whether a field took the command.
pub fn edit_in_field(cmd: crate::commands::Cmd) -> bool {
    use crate::commands::Cmd;
    let action = match cmd {
        Cmd::Cut => sel!(cut:),
        Cmd::Copy => sel!(copy:),
        Cmd::Paste => sel!(paste:),
        Cmd::SelectAll => sel!(selectAll:),
        Cmd::Undo => sel!(undo:),
        Cmd::Redo => sel!(redo:),
        _ => return false,
    };
    // SAFETY: the menu callback runs on the main thread; these are plain
    // AppKit queries on live objects, and sendAction walks the responder
    // chain from the key window's first responder.
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let key: *mut AnyObject = msg_send![app, keyWindow];
        if key.is_null() {
            return false;
        }
        let responder: *mut AnyObject = msg_send![key, firstResponder];
        if responder.is_null() {
            return false;
        }
        // A text field being edited has the field editor, an NSText, as its
        // first responder; the document window's is an ordinary view.
        let editing: bool = msg_send![responder, isKindOfClass: class!(NSText)];
        if !editing {
            return false;
        }
        msg_send![
            app,
            sendAction: action,
            to: std::ptr::null::<AnyObject>(),
            from: std::ptr::null::<AnyObject>()
        ]
    }
}

unsafe fn set_field_enabled(field: *mut AnyObject, enabled: bool) {
    unsafe {
        let _: () = msg_send![field, setEnabled: enabled];
        let _: () = msg_send![field, setEditable: enabled];
        let _: () = msg_send![field, setSelectable: enabled];
        let _: () = msg_send![field, setDrawsBackground: true];
        let background: *mut AnyObject = if enabled {
            msg_send![class!(NSColor), textBackgroundColor]
        } else {
            msg_send![class!(NSColor), controlBackgroundColor]
        };
        let foreground: *mut AnyObject = if enabled {
            msg_send![class!(NSColor), controlTextColor]
        } else {
            msg_send![class!(NSColor), disabledControlTextColor]
        };
        let _: () = msg_send![field, setBackgroundColor: background];
        let _: () = msg_send![field, setTextColor: foreground];
    }
}

fn native_rect(r: crate::canvas::Rect, content_height: f64) -> NSRect {
    let x = r.x as f64 * SCALE;
    let h = r.h as f64 * SCALE;
    let y = content_height - (r.y + r.h) as f64 * SCALE;
    NSRect::new(NSPoint::new(x, y), NSSize::new(r.w as f64 * SCALE, h))
}

// Keep overridden formatting legible rather than hiding its saved values.
/// Whether the application is drawing in dark mode.
unsafe fn in_dark_mode() -> bool {
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let appearance: *mut AnyObject = msg_send![app, effectiveAppearance];
        let name: *const NSString = msg_send![appearance, name];
        name.as_ref()
            .is_some_and(|name| name.to_string().contains("Dark"))
    }
}

/// A static item's words: plain, struck, or in the character formatting of
/// a sample.
unsafe fn set_item_label(field: *mut AnyObject, item: &crate::dialog::Item) {
    let Some(sample) = &item.sample else {
        unsafe { set_static_label(field, &item.label, item.struck) };
        return;
    };
    unsafe {
        let string = NSString::from_str(&item.label);
        let value: *mut AnyObject = msg_send![class!(NSMutableAttributedString), alloc];
        let value: *mut AnyObject = msg_send![value, initWithString: &*string];
        let range = NSRange::new(0, item.label.encode_utf16().count());
        let size = sample.size.clamp(8.0, 24.0) as f64;
        let manager: *mut AnyObject = msg_send![class!(NSFontManager), sharedFontManager];
        let name = NSString::from_str(&sample.font);
        // The family by name, else the face of that name, else the system
        // font; then the bold and italic asked for.
        let mut font: *mut AnyObject = msg_send![class!(NSFont), fontWithName: &*name size: size];
        if font.is_null() {
            font = msg_send![
                manager, fontWithFamily: &*name traits: 0usize weight: 5isize size: size
            ];
        }
        if font.is_null() {
            font = msg_send![class!(NSFont), systemFontOfSize: size];
        }
        // NSBoldFontMask and NSItalicFontMask.
        for (on, mask) in [(sample.bold, 2usize), (sample.italic, 1usize)] {
            if on {
                let converted: *mut AnyObject =
                    msg_send![manager, convertFont: font toHaveTrait: mask];
                if !converted.is_null() {
                    font = converted;
                }
            }
        }
        let _: () =
            msg_send![value, addAttribute: &*NSString::from_str("NSFont") value: font range: range];
        // As the page shows it, so black text stays readable in dark mode.
        let rgb = if in_dark_mode() {
            crate::canvas::page_ink(sample.color)
        } else {
            sample.color
        };
        let part = |shift: u32| ((rgb >> shift) & 0xFF) as f64 / 255.0;
        let color: *mut AnyObject = msg_send![
            class!(NSColor), colorWithSRGBRed: part(16) green: part(8) blue: part(0) alpha: 1.0f64
        ];
        let _: () = msg_send![value, addAttribute: &*NSString::from_str("NSColor") value: color range: range];
        let on: *mut AnyObject = msg_send![class!(NSNumber), numberWithInteger: 1isize];
        // NSUnderlineStyle: single, double, with the dotted pattern, or by
        // word.
        let underline = match sample.underline {
            quill_core::props::Underline::None => 0,
            quill_core::props::Underline::Single => 0x01,
            quill_core::props::Underline::Word => 0x8001,
            quill_core::props::Underline::Double => 0x09,
            quill_core::props::Underline::Dotted => 0x101,
        };
        if underline != 0 {
            let style: *mut AnyObject =
                msg_send![class!(NSNumber), numberWithInteger: underline as isize];
            let _: () = msg_send![value, addAttribute: &*NSString::from_str("NSUnderline") value: style range: range];
        }
        if sample.strike {
            let _: () = msg_send![value, addAttribute: &*NSString::from_str("NSStrikethrough") value: on range: range];
        }
        let _: () = msg_send![field, setAttributedStringValue: value];
        let _: () = msg_send![value, release];
    }
}

unsafe fn set_static_label(field: *mut AnyObject, text: &str, struck: bool) {
    unsafe {
        let string = NSString::from_str(text);
        if !struck {
            let _: () = msg_send![field, setStringValue: &*string];
            return;
        }
        let value: *mut AnyObject = msg_send![class!(NSMutableAttributedString), alloc];
        let value: *mut AnyObject = msg_send![value, initWithString: &*string];
        let range = NSRange::new(0, text.encode_utf16().count());
        let font: *mut AnyObject = msg_send![field, font];
        let _: () =
            msg_send![value, addAttribute: &*NSString::from_str("NSFont") value: font range: range];
        let strike: *mut AnyObject = msg_send![class!(NSNumber), numberWithInteger: 1isize];
        let _: () = msg_send![value, addAttribute: &*NSString::from_str("NSStrikethrough") value: strike range: range];
        let _: () = msg_send![field, setAttributedStringValue: value];
        let _: () = msg_send![value, release];
    }
}

/// An on/off switch row: a container the size of the row, holding the
/// label at the left and an NSSwitch against the right edge. The switch is
/// the control, so its state is read like a checkbox's.
unsafe fn make_switch(
    item: &crate::dialog::Item,
    frame: NSRect,
    panel: *mut AnyObject,
    delegate: *mut AnyObject,
    content: *mut AnyObject,
) -> Option<(
    Retained<AnyObject>,
    Option<Retained<AnyObject>>,
    ControlKind,
)> {
    unsafe {
        let raw: *mut AnyObject = msg_send![class!(NSView), alloc];
        let raw: *mut AnyObject = msg_send![raw, initWithFrame: frame];
        let container = Retained::from_raw(raw)?;
        let view = Retained::as_ptr(&container) as *mut AnyObject;
        let local = NSRect::new(NSPoint::ZERO, frame.size);

        let raw: *mut AnyObject = msg_send![class!(NSSwitch), alloc];
        let raw: *mut AnyObject = msg_send![raw, initWithFrame: local];
        let object = Retained::from_raw(raw)?;
        let ptr = Retained::as_ptr(&object) as *mut AnyObject;
        let _: () = msg_send![ptr, setControlSize: 1isize];
        let fit: NSSize = msg_send![ptr, fittingSize];
        let (w, h) = if fit.width > 0.0 && fit.height > 0.0 {
            (fit.width, fit.height)
        } else {
            (38.0, 22.0)
        };
        let at = NSRect::new(
            NSPoint::new(frame.size.width - w, (frame.size.height - h) / 2.0),
            NSSize::new(w, h),
        );
        let _: () = msg_send![ptr, setFrame: at];

        let raw: *mut AnyObject = msg_send![class!(NSTextField), alloc];
        let raw: *mut AnyObject = msg_send![raw, initWithFrame: NSRect::new(
            NSPoint::ZERO,
            NSSize::new((frame.size.width - w - 8.0).max(0.0), frame.size.height),
        )];
        let text = Retained::from_raw(raw)?;
        let field = Retained::as_ptr(&text) as *mut AnyObject;
        let _: () = msg_send![field, setEditable: false];
        let _: () = msg_send![field, setSelectable: false];
        let _: () = msg_send![field, setBezeled: false];
        let _: () = msg_send![field, setDrawsBackground: false];
        set_static_label(field, &item.label, false);

        let _: () = msg_send![view, addSubview: field];
        let _: () = msg_send![view, addSubview: ptr];
        let _: () = msg_send![ptr, setTarget: delegate];
        let _: () = msg_send![ptr, setAction: sel!(quillDialogAction:)];
        actions().lock().ok()?.push(ActionTarget {
            control: ptr as usize,
            panel: panel as usize,
            id: item.id,
            choice: None,
            default: false,
        });
        let _: () = msg_send![content, addSubview: view];
        Some((object, Some(container), ControlKind::Check))
    }
}

/// The AppKit class and Quill control kind for an item, and the NSButton
/// type to set after it is made.
fn control_class(item: &Item) -> (&'static AnyClass, ControlKind, Option<usize>) {
    match item.kind {
        Kind::Button { .. } => (class!(NSButton), ControlKind::Button, Some(0)),
        Kind::Check { .. } => (class!(NSButton), ControlKind::Check, Some(3)),
        Kind::Radio { group, .. } => (class!(NSButton), ControlKind::Radio(group), Some(4)),
        Kind::Field { .. } => (class!(NSTextField), ControlKind::Field, None),
        Kind::Popup { .. } if item.segmented => {
            (class!(NSSegmentedControl), ControlKind::Segmented, None)
        }
        Kind::Popup { selected, .. } => (
            class!(NSPopUpButton),
            ControlKind::Popup(selected == usize::MAX),
            None,
        ),
        Kind::Text | Kind::Note => (class!(NSTextField), ControlKind::Static, None),
        Kind::Group => (class!(NSBox), ControlKind::Group, None),
        Kind::Swatch { button: true, .. } => (class!(NSButton), ControlKind::Swatch, Some(0)),
        Kind::Stepper { .. } => (class!(NSStepper), ControlKind::Stepper, None),
        Kind::Custom | Kind::Swatch { .. } | Kind::Slider { .. } | Kind::List { .. } => {
            unreachable!()
        }
    }
}

/// A button, checkbox or radio button's title and key equivalent or
/// mixed-state allowance.
unsafe fn configure_button(ptr: *mut AnyObject, item: &Item, label: &NSString) {
    unsafe {
        match &item.kind {
            Kind::Button { default } => {
                let _: () = msg_send![ptr, setTitle: label];
                if *default {
                    let key = NSString::from_str("\r");
                    let _: () = msg_send![ptr, setKeyEquivalent: &*key];
                } else if item.id == "cancel" {
                    let key = NSString::from_str("\u{1b}");
                    let _: () = msg_send![ptr, setKeyEquivalent: &*key];
                }
            }
            Kind::Check { tri, .. } => {
                let _: () = msg_send![ptr, setTitle: label];
                let _: () = msg_send![ptr, setAllowsMixedState: *tri];
            }
            Kind::Radio { .. } => {
                let _: () = msg_send![ptr, setTitle: label];
            }
            _ => {}
        }
    }
}

/// A text field's value, delegate and wrapping.
unsafe fn configure_field(ptr: *mut AnyObject, item: &Item, delegate: *mut AnyObject) {
    let Kind::Field { text, .. } = &item.kind else {
        return;
    };
    unsafe {
        set_field_enabled(ptr, item.enabled);
        let value = NSString::from_str(text);
        let _: () = msg_send![ptr, setStringValue: &*value];
        let _: () = msg_send![ptr, setDelegate: delegate];
        if item.wrapped {
            // Several lines that wrap at words. Return still ends
            // the editing and presses the default button.
            let cell: *mut AnyObject = msg_send![ptr, cell];
            let _: () = msg_send![cell, setUsesSingleLineMode: false];
            let _: () = msg_send![cell, setWraps: true];
            let _: () = msg_send![cell, setScrollable: false];
            // NSLineBreakByWordWrapping.
            let _: () = msg_send![cell, setLineBreakMode: 0usize];
        }
    }
}

/// A popup, segmented or ordinary: its options, selected item, font
/// decoration and line images.
unsafe fn configure_popup(
    ptr: *mut AnyObject,
    item: &Item,
    panel: *mut AnyObject,
    delegate: *mut AnyObject,
) {
    let Kind::Popup {
        options,
        selected,
        font_families,
    } = &item.kind
    else {
        return;
    };
    unsafe {
        if item.segmented {
            let _: () = msg_send![ptr, setSegmentCount: options.len() as isize];
            for (i, option) in options.iter().enumerate() {
                let value = NSString::from_str(option);
                let _: () = msg_send![ptr, setLabel: &*value forSegment: i as isize];
            }
            // NSSegmentSwitchTrackingSelectOne, the segments sharing the
            // width equally (NSSegmentDistributionFillEqually).
            let _: () = msg_send![ptr, setTrackingMode: 0usize];
            let _: () = msg_send![ptr, setSegmentDistribution: 2usize];
            let _: () = msg_send![ptr, setSelectedSegment: *selected as isize];
            return;
        }
        if *selected == usize::MAX {
            let title = NSString::from_str(&item.label);
            let _: () = msg_send![ptr, addItemWithTitle: &*title];
        }
        for option in options {
            let value = NSString::from_str(option);
            let _: () = msg_send![ptr, addItemWithTitle: &*value];
        }
        if *selected != usize::MAX {
            let _: () = msg_send![ptr, selectItemAtIndex: *selected as isize];
        }
        if let Some(families) = font_families {
            decorate_font_popup(ptr, panel, delegate, item.id, families);
        }
        if item.mixed_last {
            // A hidden item can still be the one the button shows.
            let last = options.len() as isize - 1;
            let menu_item: *mut AnyObject = msg_send![ptr, itemAtIndex: last];
            if !menu_item.is_null() {
                let _: () = msg_send![menu_item, setHidden: true];
            }
        }
        let widths = item.line_widths.iter().map(|&w| line_image(w));
        let shapes = item.line_shapes.iter().map(|&s| shape_image(s));
        for (index, image) in widths.chain(shapes).enumerate() {
            let menu_item: *mut AnyObject = msg_send![ptr, itemAtIndex: index as isize];
            if !menu_item.is_null() {
                let _: () = msg_send![menu_item, setImage: image];
            }
            let _: () = msg_send![image, release];
        }
    }
}

/// Static text and notes: uneditable, with heading or note fonts and the
/// note's gray color.
unsafe fn configure_text(ptr: *mut AnyObject, item: &Item, label: &NSString) {
    unsafe {
        let _: () = msg_send![ptr, setStringValue: label];
        let _: () = msg_send![ptr, setEditable: false];
        let _: () = msg_send![ptr, setSelectable: false];
        let _: () = msg_send![ptr, setBezeled: false];
        let _: () = msg_send![ptr, setDrawsBackground: false];
        // Headings are bold; notes are the small gray help text
        // under a setting.
        let font: *mut AnyObject = match (&item.kind, item.heading) {
            (_, Some(Heading::Title)) => {
                msg_send![class!(NSFont), boldSystemFontOfSize: 17.0f64]
            }
            (_, Some(Heading::Section)) => {
                msg_send![class!(NSFont), boldSystemFontOfSize: 13.0f64]
            }
            (Kind::Note, None) => msg_send![class!(NSFont), systemFontOfSize: 11.0f64],
            _ => std::ptr::null_mut(),
        };
        if !font.is_null() {
            let _: () = msg_send![ptr, setFont: font];
        }
        if matches!(item.kind, Kind::Note) {
            let gray: *mut AnyObject = msg_send![class!(NSColor), secondaryLabelColor];
            let _: () = msg_send![ptr, setTextColor: gray];
        }
        set_item_label(ptr, item);
    }
}

/// A group box, swatch or stepper.
unsafe fn configure_other(ptr: *mut AnyObject, item: &Item, label: &NSString, frame: NSRect) {
    unsafe {
        match &item.kind {
            Kind::Group if item.rect.h <= 1.0 => {
                // NSBoxSeparator: a thin line between rows.
                let _: () = msg_send![ptr, setBoxType: 2usize];
            }
            Kind::Group => {
                let _: () = msg_send![ptr, setTitle: label];
            }
            Kind::Swatch { rgb, .. } => {
                let _: () = msg_send![ptr, setBordered: false];
                show_swatch(ptr, *rgb, item.unset, frame.size);
            }
            Kind::Stepper { .. } => {
                let _: () = msg_send![ptr, setMinValue: -1.0f64];
                let _: () = msg_send![ptr, setMaxValue: 1.0f64];
                let _: () = msg_send![ptr, setIncrement: 1.0f64];
                let _: () = msg_send![ptr, setDoubleValue: 0.0f64];
                let _: () = msg_send![ptr, setValueWraps: false];
                let _: () = msg_send![ptr, setAutorepeat: true];
                // NSControlSizeSmall, to sit beside a field.
                let _: () = msg_send![ptr, setControlSize: 1usize];
            }
            _ => {}
        }
    }
}

unsafe fn make_control(
    item: &crate::dialog::Item,
    frame: NSRect,
    panel: *mut AnyObject,
    delegate: *mut AnyObject,
    content: *mut AnyObject,
) -> Option<(
    Retained<AnyObject>,
    Option<Retained<AnyObject>>,
    ControlKind,
)> {
    if matches!(item.kind, Kind::Custom) {
        return None;
    }
    if let Kind::List { double, state, .. } = &item.kind {
        return unsafe {
            make_table(
                item.id,
                frame,
                panel,
                delegate,
                content,
                double.is_some(),
                *state,
            )
        };
    }
    if matches!(item.kind, Kind::Check { switch: true, .. }) {
        return unsafe { make_switch(item, frame, panel, delegate, content) };
    }
    let (class, kind, button_type) = control_class(item);
    let raw: *mut AnyObject = unsafe { msg_send![class, alloc] };
    let raw: *mut AnyObject =
        if let (Kind::Popup { selected, .. }, false) = (&item.kind, item.segmented) {
            unsafe { msg_send![raw, initWithFrame: frame pullsDown: *selected == usize::MAX] }
        } else {
            unsafe { msg_send![raw, initWithFrame: frame] }
        };
    let object = unsafe { Retained::from_raw(raw) }?;
    let ptr = Retained::as_ptr(&object) as *mut AnyObject;
    let label = NSString::from_str(&item.label);
    unsafe {
        match &item.kind {
            Kind::Button { .. } | Kind::Check { .. } | Kind::Radio { .. } => {
                configure_button(ptr, item, &label)
            }
            Kind::Field { .. } => configure_field(ptr, item, delegate),
            Kind::Popup { .. } => configure_popup(ptr, item, panel, delegate),
            Kind::Text | Kind::Note => configure_text(ptr, item, &label),
            Kind::Group | Kind::Swatch { .. } | Kind::Stepper { .. } => {
                configure_other(ptr, item, &label, frame)
            }
            Kind::Custom | Kind::Slider { .. } | Kind::List { .. } => unreachable!(),
        }
        if let Some(button_type) = button_type {
            let _: () = msg_send![ptr, setButtonType: button_type];
        }
        if !matches!(kind, ControlKind::Static | ControlKind::Group) {
            let _: () = msg_send![ptr, setTarget: delegate];
            let action = match kind {
                ControlKind::Radio(0) => sel!(quillDialogRadio0:),
                ControlKind::Radio(1) => sel!(quillDialogRadio1:),
                ControlKind::Radio(_) => sel!(quillDialogRadio2:),
                _ => sel!(quillDialogAction:),
            };
            let _: () = msg_send![ptr, setAction: action];
            actions().lock().ok()?.push(ActionTarget {
                control: ptr as usize,
                panel: panel as usize,
                id: item.id,
                choice: None,
                default: matches!(&item.kind, Kind::Button { default: true }),
            });
        }
        let _: () = msg_send![content, addSubview: ptr];
    }
    Some((object, None, kind))
}

/// A short horizontal line `points` thick, drawn as a template picture so
/// the system colors it for light and dark.
unsafe fn line_image(points: f32) -> *mut AnyObject {
    let thickness = f64::from(points).clamp(0.5, 10.0);
    let top = (12.0 - thickness) / 2.0;
    unsafe { picture_image(&[Mark::Bar(0.0, 48.0, top, thickness)]) }
}

/// A line of `style` for a shape pop-up: thin-thick lines at 2.25 pt, so
/// their strokes and gaps tell them apart, the others at 1 pt, and dots
/// 2 pt round.
unsafe fn shape_image(style: BorderStyle) -> *mut AnyObject {
    let line = BorderLine {
        style,
        width: if BorderStyle::THIN_THICK.contains(&style) {
            18
        } else {
            8
        },
        ..Default::default()
    };
    let w = f64::from(line.points());
    let top = (12.0 - w) / 2.0;
    let marks: Vec<Mark> = match style {
        BorderStyle::None => Vec::new(),
        BorderStyle::Dotted => (0..12)
            .map(|k| Mark::Dot(f64::from(k) * 4.0 + 1.0, 5.0, 2.0))
            .collect(),
        BorderStyle::Dashed => (0..6)
            .map(|k| Mark::Bar(f64::from(k) * 8.0 + 1.0, 5.0, top, w))
            .collect(),
        _ => style
            .strokes(line.points())
            .as_slice()
            .iter()
            .map(|&(at, thick)| Mark::Bar(0.0, 48.0, top + f64::from(at), f64::from(thick)))
            .collect(),
    };
    unsafe { picture_image(&marks) }
}

/// What a line picture is made of, in points from its top left: a bar
/// (start and length along, top and thickness across) or a round dot
/// (left, top and diameter).
enum Mark {
    Bar(f64, f64, f64, f64),
    Dot(f64, f64, f64),
}

/// A 48 by 12 point template image of black marks.
unsafe fn picture_image(marks: &[Mark]) -> *mut AnyObject {
    unsafe {
        let size = NSSize::new(48.0, 12.0);
        let image: *mut AnyObject = msg_send![class!(NSImage), alloc];
        let image: *mut AnyObject = msg_send![image, initWithSize: size];
        if image.is_null() {
            return image;
        }
        let _: () = msg_send![image, lockFocus];
        let black: *mut AnyObject = msg_send![class!(NSColor), blackColor];
        let _: () = msg_send![black, set];
        // AppKit counts up from the bottom.
        let rect = |x: f64, top: f64, w: f64, h: f64| {
            NSRect::new(NSPoint::new(x, size.height - top - h), NSSize::new(w, h))
        };
        for mark in marks {
            match *mark {
                Mark::Bar(x, len, top, thick) => {
                    let _: () = msg_send![class!(NSBezierPath), fillRect: rect(x, top, len, thick)];
                }
                Mark::Dot(x, top, d) => {
                    let path: *mut AnyObject = msg_send![class!(NSBezierPath),
                        bezierPathWithOvalInRect: rect(x, top, d, d)];
                    let _: () = msg_send![path, fill];
                }
            }
        }
        let _: () = msg_send![image, unlockFocus];
        let _: () = msg_send![image, setTemplate: true];
        image
    }
}

/// Draw a color button's picture: the color with a thin gray frame, and
/// a thick blue outline separated from the color when `chosen`.
unsafe fn swatch_image(rgb: u32, size: NSSize, chosen: bool) -> *mut AnyObject {
    unsafe {
        let image: *mut AnyObject = msg_send![class!(NSImage), alloc];
        let image: *mut AnyObject = msg_send![image, initWithSize: size];
        if image.is_null() {
            return image;
        }
        let _: () = msg_send![image, lockFocus];
        let fill = |rgb: u32, inset: f64| {
            let part = |shift: u32| ((rgb >> shift) & 0xFF) as f64 / 255.0;
            let color: *mut AnyObject = msg_send![class!(NSColor),
                colorWithSRGBRed: part(16) green: part(8) blue: part(0) alpha: 1.0f64];
            let _: () = msg_send![color, set];
            let rect = NSRect::new(
                NSPoint::new(inset, inset),
                NSSize::new(size.width - 2.0 * inset, size.height - 2.0 * inset),
            );
            let _: () = msg_send![class!(NSBezierPath), fillRect: rect];
        };
        if chosen {
            fill(crate::palette::SELECTED_SWATCH, 0.0);
            fill(0xFFFFFF, 2.0);
            fill(rgb, 3.0);
        } else {
            fill(0x808080, 0.0);
            fill(rgb, 1.0);
        }
        let _: () = msg_send![image, unlockFocus];
        image
    }
}

/// A dialog's color button: its color, or empty when none is set.
unsafe fn show_swatch(button: *mut AnyObject, rgb: u32, unset: bool, size: NSSize) {
    unsafe {
        if unset {
            set_empty_swatch_picture(button, size);
            let _: () = msg_send![button, setToolTip: &*NSString::from_str("No Color")];
        } else {
            set_swatch_picture(button, rgb, size);
            set_swatch_tip(button, rgb);
        }
    }
}

/// An empty color box: a faint outline and fill, both see-through so they
/// sit quietly on a light popover and a dark one.
unsafe fn set_empty_swatch_picture(button: *mut AnyObject, size: NSSize) {
    unsafe {
        let image: *mut AnyObject = msg_send![class!(NSImage), alloc];
        let image: *mut AnyObject = msg_send![image, initWithSize: size];
        if image.is_null() {
            return;
        }
        let _: () = msg_send![image, lockFocus];
        for (alpha, inset) in [(0.12f64, 1.0f64), (0.3, 0.5)] {
            let color: *mut AnyObject = msg_send![class!(NSColor), colorWithSRGBRed: 0.5f64 green: 0.5f64
                    blue: 0.5f64 alpha: alpha];
            let _: () = msg_send![color, set];
            let rect = NSRect::new(
                NSPoint::new(inset, inset),
                NSSize::new(size.width - 2.0 * inset, size.height - 2.0 * inset),
            );
            // The fill first, then a hairline around it.
            if inset >= 1.0 {
                let _: () = msg_send![class!(NSBezierPath), fillRect: rect];
            } else {
                let _: () = msg_send![class!(NSBezierPath), strokeRect: rect];
            }
        }
        let _: () = msg_send![image, unlockFocus];
        let _: () = msg_send![button, setImage: image];
        let _: () = msg_send![button, setImagePosition: 1usize];
        let _: () = msg_send![button, setImageScaling: 1usize];
        let _: () = msg_send![image, release];
    }
}

unsafe fn set_swatch_picture_marked(button: *mut AnyObject, rgb: u32, size: NSSize, chosen: bool) {
    unsafe {
        let image = swatch_image(rgb, size, chosen);
        let _: () = msg_send![button, setImage: image];
        let _: () = msg_send![button, setImagePosition: 1usize];
        let _: () = msg_send![button, setImageScaling: 1usize];
        let _: () = msg_send![image, release];
    }
}

/// The tooltip of a color button: the color's name, or its HTML code.
unsafe fn set_swatch_tip(button: *mut AnyObject, rgb: u32) {
    let tip = NSString::from_str(&crate::palette::tip(quill_core::props::Rgb(rgb)));
    unsafe {
        let _: () = msg_send![button, setToolTip: &*tip];
    }
}

unsafe fn set_swatch_picture(button: *mut AnyObject, rgb: u32, size: NSSize) {
    unsafe { set_swatch_picture_marked(button, rgb, size, false) }
}

/// The action target `panel` of the Font Color popover's controls, which no
/// dialog owns.
pub const TOOL_PANEL: usize = 1;

/// The Font Color palette of the document window, as the system's popover
/// below the toolbar's color control.
pub struct ToolPopover(Popover);

impl ToolPopover {
    /// Open it for `spec` below `anchor`, a place in the window's points
    /// from its top left.
    pub fn show(
        window: &Window,
        anchor: (f64, f64, f64, f64),
        spec: &crate::dialog::Popout,
    ) -> Option<Self> {
        let handle = window.window_handle().ok()?.as_raw();
        let RawWindowHandle::AppKit(handle) = handle else {
            return None;
        };
        let view = handle.ns_view.as_ptr().cast::<AnyObject>();
        unsafe {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let delegate: *mut AnyObject = msg_send![app, delegate];
            let (content, controls) = popover_view(spec, TOOL_PANEL as *mut AnyObject, delegate)?;
            let vc: *mut AnyObject = msg_send![class!(NSViewController), new];
            if vc.is_null() {
                return None;
            }
            let _: () = msg_send![vc, setView: Retained::as_ptr(&content) as *mut AnyObject];
            let raw: *mut AnyObject = msg_send![class!(NSPopover), new];
            let object = Retained::from_raw(raw)?;
            // Transient: a press outside, or Escape, puts it away.
            let _: () = msg_send![&*object, setBehavior: 1isize];
            let _: () = msg_send![&*object, setContentViewController: vc];
            let bounds: NSRect = msg_send![view, bounds];
            let flipped: bool = msg_send![view, isFlipped];
            let (x, y, w, h) = anchor;
            let y = if flipped {
                y
            } else {
                bounds.size.height - y - h
            };
            let below: usize = if flipped { 3 } else { 1 };
            let rect = NSRect::new(NSPoint::new(x, y), NSSize::new(w, h));
            let _: () = msg_send![
                &*object, showRelativeToRect: rect ofView: view preferredEdge: below
            ];
            let _: () = msg_send![vc, release];
            Some(ToolPopover(Popover {
                object,
                spec: spec.clone(),
                controls,
                opened: std::time::Instant::now(),
            }))
        }
    }

    /// Swap what is in it for `spec`, as a box is marked, keeping it open.
    pub fn update(&mut self, spec: &crate::dialog::Popout) {
        unsafe {
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let delegate: *mut AnyObject = msg_send![app, delegate];
            let Some((content, controls)) =
                popover_view(spec, TOOL_PANEL as *mut AnyObject, delegate)
            else {
                return;
            };
            let vc: *mut AnyObject = msg_send![class!(NSViewController), new];
            if vc.is_null() {
                return;
            }
            let _: () = msg_send![vc, setView: Retained::as_ptr(&content) as *mut AnyObject];
            let _: () = msg_send![&*self.0.object, setContentViewController: vc];
            let _: () = msg_send![vc, release];
            if let Ok(mut a) = actions().lock() {
                a.retain(|a| !self.0.controls.contains(&a.control));
            }
            self.0.controls = controls;
            self.0.spec = spec.clone();
        }
    }

    /// Whether it shows what `spec` describes.
    pub fn shows(&self, spec: &crate::dialog::Popout) -> bool {
        self.0.spec == *spec
    }

    /// Whether the system put it away by itself (a press outside, or
    /// Escape), so the palette should be forgotten.
    pub fn dismissed(&self) -> bool {
        if self.0.opened.elapsed() < std::time::Duration::from_millis(300) {
            return false;
        }
        let shown: bool = unsafe { msg_send![&*self.0.object, isShown] };
        !shown
    }
}

/// A box of a pop-out, or its button, as it was built.
struct Popover {
    object: Retained<AnyObject>,
    /// What it was built from, to see when the model has changed it.
    spec: crate::dialog::Popout,
    /// Its controls, to take their actions away.
    controls: Vec<usize>,
    opened: std::time::Instant,
}

impl Drop for Popover {
    fn drop(&mut self) {
        if let Ok(mut a) = actions().lock() {
            a.retain(|a| !self.controls.contains(&a.control));
        }
        unsafe {
            let _: () = msg_send![&*self.object, close];
        }
    }
}

/// The view holding a pop-out's boxes, its actions going to `panel`.
unsafe fn popover_view(
    spec: &crate::dialog::Popout,
    panel: *mut AnyObject,
    delegate: *mut AnyObject,
) -> Option<(Retained<AnyObject>, Vec<usize>)> {
    let size = NSSize::new(spec.size.0 as f64 * SCALE, spec.size.1 as f64 * SCALE);
    let raw: *mut AnyObject = unsafe { msg_send![class!(NSView), alloc] };
    let raw: *mut AnyObject =
        unsafe { msg_send![raw, initWithFrame: NSRect::new(NSPoint::ZERO, size)] };
    let view = unsafe { Retained::from_raw(raw) }?;
    let view_ptr = Retained::as_ptr(&view) as *mut AnyObject;
    let mut controls = Vec::new();
    for (index, item) in spec.items.iter().enumerate() {
        let frame = NSRect::new(
            NSPoint::new(
                item.rect.x as f64 * SCALE,
                size.height - (item.rect.y + item.rect.h) as f64 * SCALE,
            ),
            NSSize::new(item.rect.w as f64 * SCALE, item.rect.h as f64 * SCALE),
        );
        if !item.framed && !item.label.is_empty() {
            // A heading: small gray text, as AppKit draws a section label.
            let raw: *mut AnyObject = unsafe { msg_send![class!(NSTextField), alloc] };
            let raw: *mut AnyObject = unsafe { msg_send![raw, initWithFrame: frame] };
            if raw.is_null() {
                continue;
            }
            let text = unsafe { Retained::from_raw(raw) }?;
            let ptr = Retained::as_ptr(&text) as *mut AnyObject;
            unsafe {
                let title = NSString::from_str(item.label);
                let _: () = msg_send![ptr, setStringValue: &*title];
                let _: () = msg_send![ptr, setEditable: false];
                let _: () = msg_send![ptr, setSelectable: false];
                let _: () = msg_send![ptr, setBezeled: false];
                let _: () = msg_send![ptr, setDrawsBackground: false];
                // The system's medium weight, as a section label in a popover.
                let font: *mut AnyObject =
                    msg_send![class!(NSFont), systemFontOfSize: 12.0f64 weight: 0.23f64];
                let _: () = msg_send![ptr, setFont: font];
                let gray: *mut AnyObject = msg_send![class!(NSColor), secondaryLabelColor];
                let _: () = msg_send![ptr, setTextColor: gray];
                let _: () = msg_send![view_ptr, addSubview: ptr];
            }
            continue;
        }
        let raw: *mut AnyObject = unsafe { msg_send![class!(NSButton), alloc] };
        let raw: *mut AnyObject = unsafe { msg_send![raw, initWithFrame: frame] };
        if raw.is_null() {
            continue;
        }
        let button = unsafe { Retained::from_raw(raw) }?;
        let ptr = Retained::as_ptr(&button) as *mut AnyObject;
        unsafe {
            let _: () = msg_send![ptr, setButtonType: 0usize];
            if item.label.is_empty() {
                let _: () = msg_send![ptr, setBordered: false];
                let rgb = item.rgb.unwrap_or(0xFFFFFF);
                if item.rgb.is_some() {
                    set_swatch_picture_marked(ptr, rgb, frame.size, item.selected);
                } else {
                    set_empty_swatch_picture(ptr, frame.size);
                }
                if let Some(rgb) = item.rgb {
                    let hex = format!("#{:06X}", rgb & 0xFF_FFFF);
                    let tip = NSString::from_str(item.tip.as_deref().unwrap_or(&hex));
                    let _: () = msg_send![ptr, setToolTip: &*tip];
                }
            } else {
                let title = NSString::from_str(item.label);
                let _: () = msg_send![ptr, setTitle: &*title];
                let _: () = msg_send![ptr, setBezelStyle: 1usize];
                let _: () = msg_send![ptr, setEnabled: item.enabled];
                // Apply is the default button: Return presses it.
                if item.id == "ok" {
                    let key = NSString::from_str("\r");
                    let _: () = msg_send![ptr, setKeyEquivalent: &*key];
                }
                if let Some(tip) = &item.tip {
                    let tip = NSString::from_str(tip);
                    let _: () = msg_send![ptr, setToolTip: &*tip];
                }
            }
            let _: () = msg_send![ptr, setTarget: delegate];
            let _: () = msg_send![ptr, setAction: sel!(quillDialogAction:)];
            let _: () = msg_send![view_ptr, addSubview: ptr];
        }
        actions().lock().ok()?.push(ActionTarget {
            control: ptr as usize,
            panel: panel as usize,
            id: item.id,
            choice: Some((index, false, false)),
            default: false,
        });
        controls.push(ptr as usize);
    }
    Some((view, controls))
}

/// Draw the system symbol with the row's foreground color.
unsafe fn draw_sidebar_symbol(cell: *mut AnyObject, frame: NSRect) {
    unsafe {
        let value: *mut AnyObject = msg_send![cell, stringValue];
        let Some(symbol) = crate::prefs_dialog::sidebar_symbol(&rust_string(value)) else {
            return;
        };
        let image_class = class!(NSImage);
        let selector = sel!(imageWithSystemSymbolName:accessibilityDescription:);
        let supported: bool = msg_send![image_class, respondsToSelector: selector];
        if !supported {
            return;
        }
        let symbol = NSString::from_str(symbol);
        let image: *mut AnyObject = msg_send![image_class,
            imageWithSystemSymbolName: &*symbol accessibilityDescription: std::ptr::null::<AnyObject>()];
        if image.is_null() {
            return;
        }
        let style: isize = msg_send![cell, backgroundStyle];
        let color: *mut AnyObject = if style == 1 {
            msg_send![class!(NSColor), alternateSelectedControlTextColor]
        } else {
            msg_send![class!(NSColor), labelColor]
        };
        let config_class = class!(NSImageSymbolConfiguration);
        let supports_color: bool = msg_send![config_class,
            respondsToSelector: sel!(configurationWithHierarchicalColor:)];
        let image = if supports_color {
            let config: *mut AnyObject =
                msg_send![config_class, configurationWithHierarchicalColor: color];
            msg_send![image, imageWithSymbolConfiguration: config]
        } else {
            image
        };
        if image.is_null() {
            return;
        }
        let size: NSSize = msg_send![image, size];
        if size.width <= 0.0 || size.height <= 0.0 {
            return;
        }
        let extent = 15.0;
        let scale = extent / size.width.max(size.height);
        let size = NSSize::new(size.width * scale, size.height * scale);
        let origin = NSPoint::new(
            frame.origin.x + 4.0 + (extent - size.width) / 2.0,
            frame.origin.y + (frame.size.height - size.height) / 2.0,
        );
        let target = NSRect::new(origin, size);
        let _: () = msg_send![image, drawInRect: target fromRect: NSRect::ZERO
            operation: 2usize fraction: 1.0f64 respectFlipped: true
            hints: std::ptr::null::<AnyObject>()];
    }
}

// Cell-based tables draw text at the top of a tall row. Keep the
// selection at full height and center only the cell's text.
extern "C" fn draw_sidebar_label(
    cell: *mut AnyObject,
    _cmd: Sel,
    mut frame: NSRect,
    view: *mut AnyObject,
) {
    unsafe {
        draw_sidebar_symbol(cell, frame);
        frame.origin.x += 24.0;
        frame.size.width -= 24.0;
        let text_size: NSSize = msg_send![cell, cellSizeForBounds: frame];
        let height = text_size.height.min(frame.size.height);
        frame.origin.y += ((frame.size.height - height) / 2.0).floor();
        frame.size.height = height;
        let _: () = msg_send![super(cell, class!(NSTextFieldCell)),
            drawInteriorWithFrame: frame inView: view];
    }
}

fn sidebar_cell_class() -> &'static AnyClass {
    static CLASS: OnceLock<&'static AnyClass> = OnceLock::new();
    CLASS.get_or_init(|| {
        let mut builder =
            objc2::declare::ClassBuilder::new("QuillSidebarLabelCell", class!(NSTextFieldCell))
                .expect("could not create sidebar label cell class");
        unsafe {
            builder.add_method(
                sel!(drawInteriorWithFrame:inView:),
                draw_sidebar_label as extern "C" fn(*mut AnyObject, Sel, NSRect, *mut AnyObject),
            );
        }
        builder.register()
    })
}

/// A one-column table in a scroll view. `double` makes a double-click on a
/// row send the action again, with the click count to tell it apart.
/// A tall list has two-line rows with an icon column before the text.
unsafe fn make_table(
    id: &'static str,
    mut frame: NSRect,
    panel: *mut AnyObject,
    delegate: *mut AnyObject,
    content: *mut AnyObject,
    double: bool,
    state: crate::listbox::ListBox,
) -> Option<(
    Retained<AnyObject>,
    Option<Retained<AnyObject>>,
    ControlKind,
)> {
    let row_h = if state.tall {
        36.0
    } else if state.sidebar {
        25.0
    } else {
        20.0
    };
    if state.sidebar {
        // Only the row area participates in hit testing. The table's style
        // pads the rows by 10 pt above and below; without room for that the
        // last row is cut short and clicking it scrolls the list.
        let height = ((row_h + 1.0) * state.len as f64 + 20.0).min(frame.size.height);
        frame.origin.y += frame.size.height - height;
        frame.size.height = height;
    }
    let scroll_raw: *mut AnyObject = unsafe { msg_send![class!(NSScrollView), alloc] };
    let scroll_raw: *mut AnyObject = unsafe { msg_send![scroll_raw, initWithFrame: frame] };
    let scroll = unsafe { Retained::from_raw(scroll_raw) }?;
    let scroll_ptr = Retained::as_ptr(&scroll) as *mut AnyObject;

    let table_raw: *mut AnyObject = unsafe { msg_send![class!(NSTableView), alloc] };
    let table_raw: *mut AnyObject =
        unsafe { msg_send![table_raw, initWithFrame: NSRect::new(NSPoint::ZERO, frame.size)] };
    let table = unsafe { Retained::from_raw(table_raw) }?;
    let table_ptr = Retained::as_ptr(&table) as *mut AnyObject;

    let tall = state.tall;
    const ICON_W: f64 = 38.0;
    if tall {
        let raw: *mut AnyObject = unsafe { msg_send![class!(NSTableColumn), alloc] };
        let identifier = NSString::from_str(ICON_COLUMN);
        let raw: *mut AnyObject = unsafe { msg_send![raw, initWithIdentifier: &*identifier] };
        let icons = unsafe { Retained::from_raw(raw) }?;
        unsafe {
            let cell: *mut AnyObject = msg_send![class!(NSImageCell), new];
            // NSImageScaleProportionallyDown.
            let _: () = msg_send![cell, setImageScaling: 0usize];
            let _: () = msg_send![&*icons, setDataCell: cell];
            let _: () = msg_send![cell, release];
            let _: () = msg_send![&*icons, setWidth: ICON_W];
            let _: () = msg_send![table_ptr, addTableColumn: &*icons];
        }
    }
    let column_raw: *mut AnyObject = unsafe { msg_send![class!(NSTableColumn), alloc] };
    let identifier = NSString::from_str(id);
    let column_raw: *mut AnyObject =
        unsafe { msg_send![column_raw, initWithIdentifier: &*identifier] };
    let column = unsafe { Retained::from_raw(column_raw) }?;
    let column_ptr = Retained::as_ptr(&column) as *mut AnyObject;
    let text_w = if tall {
        frame.size.width - ICON_W - 4.0
    } else {
        frame.size.width
    };
    unsafe {
        let _: () = msg_send![column_ptr, setWidth: text_w];
        if state.sidebar {
            let cell: *mut AnyObject = msg_send![sidebar_cell_class(), new];
            let original: *mut AnyObject = msg_send![column_ptr, dataCell];
            let font: *mut AnyObject = msg_send![original, font];
            let _: () = msg_send![cell, setFont: font];
            let _: () = msg_send![column_ptr, setDataCell: cell];
            let _: () = msg_send![column_ptr, setEditable: false];
            let _: () = msg_send![cell, release];
        } else if tall {
            let cell: *mut AnyObject = msg_send![column_ptr, dataCell];
            let _: () = msg_send![cell, setWraps: true];
        }
        let _: () = msg_send![table_ptr, addTableColumn: column_ptr];
        let _: () = msg_send![table_ptr, setHeaderView: std::ptr::null::<AnyObject>()];
        let _: () = msg_send![table_ptr, setAllowsMultipleSelection: false];
        // A list always has a row chosen.
        let _: () = msg_send![table_ptr, setAllowsEmptySelection: false];
        if double {
            let _: () = msg_send![table_ptr, setTarget: delegate];
            let _: () = msg_send![table_ptr, setDoubleAction: sel!(quillDialogAction:)];
        }
        let _: () = msg_send![table_ptr, setRowHeight: row_h];
        let _: () = msg_send![table_ptr, setIntercellSpacing: NSSize::new(0.0, 1.0)];
        let _: () = msg_send![table_ptr, setDelegate: delegate];
        let _: () = msg_send![table_ptr, setDataSource: delegate];
        let _: () = msg_send![scroll_ptr, setDocumentView: table_ptr];
        let _: () = msg_send![scroll_ptr, setHasVerticalScroller: true];
        let _: () = msg_send![scroll_ptr, setAutohidesScrollers: true];
        if state.sidebar {
            let clear: *mut AnyObject = msg_send![class!(NSColor), clearColor];
            let _: () = msg_send![table_ptr, setBackgroundColor: clear];
            let _: () = msg_send![scroll_ptr, setDrawsBackground: false];
            // NSFocusRingTypeNone. The selected row supplies the highlight.
            let _: () = msg_send![table_ptr, setFocusRingType: 1usize];
            let _: () = msg_send![scroll_ptr, setFocusRingType: 1usize];
            // NSScrollElasticityNone: every row fits, so it never bounces.
            let _: () = msg_send![scroll_ptr, setVerticalScrollElasticity: 1isize];
        } else {
            let _: () = msg_send![scroll_ptr, setBorderType: 2usize];
        }
        let _: () = msg_send![content, addSubview: scroll_ptr];
    }
    tables().lock().ok()?.push(TableData {
        table: table_ptr as usize,
        rows: Vec::new(),
        tall,
        swatches: state.swatches,
        icons: Vec::new(),
    });
    actions().lock().ok()?.push(ActionTarget {
        control: table_ptr as usize,
        panel: panel as usize,
        id,
        choice: None,
        default: false,
    });
    Some((table, Some(scroll), ControlKind::Table))
}

/// How a native font pop-up item says what it chooses, in its tag and in
/// its action: one more than family `k` times FACE_SLOTS plus 0 for the
/// family itself or 1 + `f` for its face `f`.
const FACE_SLOTS: usize = 1024;

/// A native font pop-up item's code for family `family`, face `face`.
fn face_code(family: usize, face: Option<usize>) -> usize {
    family * FACE_SLOTS + face.map_or(0, |f| f + 1)
}

/// The family and face a `face_code` stands for.
fn face_of_code(code: usize) -> (usize, Option<usize>) {
    (code / FACE_SLOTS, (code % FACE_SLOTS).checked_sub(1))
}

unsafe fn decorate_font_popup(
    popup: *mut AnyObject,
    panel: *mut AnyObject,
    delegate: *mut AnyObject,
    id: &'static str,
    families: &[quill_layout::FontFamilyInfo],
) {
    for (family_index, family) in families.iter().enumerate() {
        let item: *mut AnyObject = unsafe { msg_send![popup, itemAtIndex: family_index as isize] };
        if item.is_null() {
            continue;
        }
        if let Some(title) =
            crate::native_menu::font_title(&family.name, &family.name, false, false)
        {
            let value = Retained06::as_ptr(&title).cast::<AnyObject>();
            let _: () = unsafe { msg_send![item, setAttributedTitle: value] };
        }
        // The family itself, plain: so choosing it after one of its faces
        // goes back to the family.
        let tag = 1 + face_code(family_index, None);
        let _: () = unsafe { msg_send![item, setTag: tag as isize] };
        if family.faces.len() <= 1 {
            continue;
        }
        let menu_raw: *mut AnyObject = unsafe { msg_send![class!(NSMenu), alloc] };
        let menu_title = NSString::from_str(&family.name);
        let menu_raw: *mut AnyObject = unsafe { msg_send![menu_raw, initWithTitle: &*menu_title] };
        let Some(menu) = (unsafe { Retained::from_raw(menu_raw) }) else {
            continue;
        };
        // Each face by its own name, drawn in that very face.
        for (face_index, face) in family.faces.iter().enumerate() {
            let label = NSString::from_str(&face.label);
            let empty = NSString::from_str("");
            let child_raw: *mut AnyObject = unsafe { msg_send![class!(NSMenuItem), alloc] };
            let child_raw: *mut AnyObject = unsafe {
                msg_send![child_raw, initWithTitle: &*label action: sel!(quillDialogAction:) keyEquivalent: &*empty]
            };
            let Some(child) = (unsafe { Retained::from_raw(child_raw) }) else {
                continue;
            };
            let child_ptr = Retained::as_ptr(&child) as *mut AnyObject;
            let code = face_code(family_index, Some(face_index));
            unsafe {
                let _: () = msg_send![child_ptr, setTarget: delegate];
                let _: () = msg_send![child_ptr, setTag: (1 + code) as isize];
                let title = if face.postscript.is_empty() {
                    crate::native_menu::font_title(
                        &face.label,
                        &family.name,
                        face.bold,
                        face.italic,
                    )
                } else {
                    crate::native_menu::font_title(&face.label, &face.postscript, false, false)
                };
                if let Some(title) = title {
                    let value = Retained06::as_ptr(&title).cast::<AnyObject>();
                    let _: () = msg_send![child_ptr, setAttributedTitle: value];
                }
                let _: () = msg_send![Retained::as_ptr(&menu), addItem: child_ptr];
            }
            if let Ok(mut entries) = actions().lock() {
                entries.push(ActionTarget {
                    control: child_ptr as usize,
                    panel: panel as usize,
                    id,
                    choice: Some((code, false, false)),
                    default: false,
                });
            }
        }
        unsafe {
            let _: () = msg_send![item, setSubmenu: Retained::as_ptr(&menu)];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_and_keys_ids_do_not_send_table_messages_to_other_objects() {
        // NSObject is safe to construct off the main thread and, like a popup,
        // does not answer selectedRow. The control ID must not choose that API.
        let object: Retained<AnyObject> =
            unsafe { Retained::from_raw(msg_send![class!(NSObject), new]).unwrap() };
        let sender = Retained::as_ptr(&object) as *mut AnyObject;
        for id in ["list", "keys"] {
            actions().lock().unwrap().push(ActionTarget {
                control: sender as usize,
                panel: 0,
                id,
                choice: None,
                default: false,
            });
            dispatch(sender);
            actions()
                .lock()
                .unwrap()
                .retain(|target| target.control != sender as usize);
        }
    }

    #[test]
    fn special_codes_replace_only_the_native_field_selection() {
        for (start, length, expected) in [(4, 0, "a\u{1f600}b^t"), (1, 2, "a^tb"), (0, 4, "^t")] {
            let mut d = Dialog::new("Find", 300.0, 100.0);
            d.field("find", "a\u{1f600}b", 0.0, 0.0, 100.0);
            if let Kind::Field { sel, .. } = &mut d.items[0].kind {
                *sel = (
                    byte_offset("a\u{1f600}b", start),
                    byte_offset("a\u{1f600}b", start + length),
                );
            }
            d.insert_in_field("find", "^t");
            assert_eq!(d.field_text("find"), expected);
        }
    }

    #[test]
    fn standard_dialogs_are_native_but_custom_surfaces_fall_back() {
        let mut dialog = Dialog::new("Ordinary", 200.0, 100.0);
        dialog.field("name", "", 10.0, 10.0, 100.0);
        dialog.button("go", "Go", 120.0, 10.0, 60.0, true);
        assert!(supported(&dialog));
        dialog.custom("preview", 10.0, 40.0, 170.0, 40.0);
        assert!(!supported(&dialog));

        let alert = Dialog::alert("Something happened.", &[("ok", "OK")]);
        assert!(supported(&alert));
        assert!(is_alert(&alert));
        assert_eq!(alert_message(&alert), "Something happened.");
    }

    #[test]
    fn the_character_dialog_with_its_color_button_is_native() {
        let view = crate::docview::DocView::new(quill_core::Document::new(), "t".into());
        let (dialog, _) = crate::format_dialogs::character(&view, &[]);
        assert!(supported(&dialog));
        let mut swatch = Dialog::new("Colors", 200.0, 100.0);
        swatch.swatch("preview", 10.0, 10.0, 40.0, 40.0, 0);
        assert!(!supported(&swatch));
    }

    #[test]
    fn borders_and_shading_is_native_and_titled_like_its_menu_command() {
        let view = crate::docview::DocView::new(quill_core::Document::new(), "t".into());
        let (dialog, _) = crate::border_dialog::border(&view);
        assert!(supported(&dialog));
        assert_eq!(dialog.title, "Borders and Shading");
        assert_eq!(
            crate::commands::Cmd::BorderDialog
                .name()
                .trim_end_matches('…'),
            dialog.title
        );
    }

    #[test]
    fn stylesheets_is_native_with_a_segmented_kind_selector() {
        let view = crate::docview::DocView::new(quill_core::Document::new(), "t".into());
        let (dialog, _) = crate::style_dialog::list(&view);
        assert!(supported(&dialog));
        assert_eq!(dialog.title, "Stylesheet");
        assert!(dialog.items.iter().any(|i| i.id == "kinds" && i.segmented));
    }

    #[test]
    fn the_paragraph_style_editor_is_native_with_a_character_menu_and_sample() {
        let view = crate::docview::DocView::new(quill_core::Document::new(), "t".into());
        let (dialog, _) = crate::style_dialog::editor(&view, &[], Some(0));
        assert!(supported(&dialog));
        assert!(dialog.title.starts_with("Paragraph Style"));
        for id in ["charmode", "character_style", "sample", "font", "size"] {
            assert!(dialog.items.iter().any(|i| i.id == id), "{id}");
        }
        let sample = dialog.items.iter().find(|i| i.id == "sample").unwrap();
        assert!(sample.sample.is_some());
    }

    #[test]
    fn native_buttons_keep_dialog_outcome_semantics() {
        let mut dialog = Dialog::new("Actions", 200.0, 100.0);
        dialog.button("ok", "OK", 10.0, 10.0, 50.0, true);
        dialog.button("tabs", "Tabs", 70.0, 10.0, 50.0, false);
        dialog.check("keep", "Keep", 10.0, 40.0, false);
        assert_eq!(NativeDialog::outcome(&dialog, "ok"), Outcome::Ok);
        assert_eq!(
            NativeDialog::outcome(&dialog, "tabs"),
            Outcome::Button("tabs")
        );
        assert_eq!(
            NativeDialog::outcome(&dialog, "keep"),
            Outcome::Changed("keep")
        );
    }

    #[test]
    fn native_dialog_keyboard_routes_default_and_cancel_actions() {
        assert_eq!(dialog_key_action("\r", 0), Some(DialogKeyAction::Default));
        assert_eq!(
            dialog_key_action("\u{3}", 0),
            Some(DialogKeyAction::Default)
        );
        assert_eq!(
            dialog_key_action("\u{1b}", 0),
            Some(DialogKeyAction::Cancel)
        );
        assert_eq!(
            dialog_key_action(".", 1usize << 20),
            Some(DialogKeyAction::Cancel)
        );
        assert_eq!(dialog_key_action(".", 0), None);
        assert_eq!(dialog_key_action("x", 1usize << 20), None);
    }

    #[test]
    fn a_classic_plain_dialog_can_supply_a_native_window_title() {
        let mut dialog = Dialog::new("", 200.0, 100.0);
        dialog.plain = true;
        dialog.native_title = Some("Go To".to_string());
        assert_eq!(native_title(&dialog), "Go To");
    }
}
