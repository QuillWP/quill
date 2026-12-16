//! Native Open with an Open as Copy checkbox at the bottom left. rfd's
//! macOS backend has no way to add a control to the panel.

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use std::path::{Path, PathBuf};

/// The files picked, and whether Open as Copy was ticked; None if the
/// panel was cancelled. `types` are the extensions offered, as the Open
/// dialog's filters list them.
pub fn pick_documents(
    title: &str,
    directory: Option<&Path>,
    types: &[&str],
    as_copy: bool,
) -> Option<(Vec<PathBuf>, bool)> {
    autoreleasepool(|_| {
        // SAFETY: called on the app thread. Every alloc/init result below is
        // owned by Retained, and the panel retains its accessory while it runs.
        unsafe {
            let raw: *mut AnyObject = msg_send![class!(NSOpenPanel), openPanel];
            let panel = Retained::retain(raw)?;
            let panel = Retained::as_ptr(&panel) as *mut AnyObject;
            let title = NSString::from_str(title);
            let _: () = msg_send![panel, setTitle: &*title];
            let _: () = msg_send![panel, setMessage: &*title];
            let _: () = msg_send![panel, setCanChooseFiles: true];
            let _: () = msg_send![panel, setCanChooseDirectories: false];
            let _: () = msg_send![panel, setAllowsMultipleSelection: true];
            let allowed: *mut AnyObject = msg_send![class!(NSMutableArray), array];
            for ext in types {
                let ext = NSString::from_str(ext);
                let _: () = msg_send![allowed, addObject: &*ext];
            }
            let _: () = msg_send![panel, setAllowedFileTypes: allowed];
            if let Some(directory) = directory {
                let path = NSString::from_str(&directory.to_string_lossy());
                let url: *mut AnyObject =
                    msg_send![class!(NSURL), fileURLWithPath: &*path isDirectory: true];
                let _: () = msg_send![panel, setDirectoryURL: url];
            }

            // The panel centers its accessory view, so the view spans the
            // panel's width and stretches with it, and the checkbox keeps to
            // its left edge.
            let frame: NSRect = msg_send![panel, frame];
            let width = frame.size.width.max(400.);
            let raw: *mut AnyObject = msg_send![class!(NSView), alloc];
            let raw: *mut AnyObject = msg_send![raw, initWithFrame: NSRect::new(NSPoint::new(0., 0.), NSSize::new(width, 36.))];
            let accessory = Retained::from_raw(raw)?;
            // NSViewWidthSizable.
            let _: () = msg_send![&*accessory, setAutoresizingMask: 2usize];
            let label = NSString::from_str("Open as Copy");
            let check: *mut AnyObject = msg_send![
                class!(NSButton),
                checkboxWithTitle: &*label,
                target: std::ptr::null::<AnyObject>(),
                action: None::<objc2::runtime::Sel>
            ];
            let _: () = msg_send![check, setFrameOrigin: NSPoint::new(20., 8.)];
            let _: () = msg_send![check, sizeToFit];
            // NSViewMaxXMargin: the space to its right grows instead.
            let _: () = msg_send![check, setAutoresizingMask: 4usize];
            let _: () = msg_send![check, setState: isize::from(as_copy)];
            let _: () = msg_send![&*accessory, addSubview: check];
            let _: () = msg_send![panel, setAccessoryView: &*accessory];
            let _: () = msg_send![panel, setAccessoryViewDisclosed: true];

            // Runs inside winit's event handler. Clicks and drags while the
            // panel is up only wait, instead of crashing, because of the
            // patched winit in vendor/winit (see vendor/README.md).
            let response: isize = msg_send![panel, runModal];
            if response != 1 {
                return None;
            }
            let copy: isize = msg_send![check, state];
            let urls: *mut AnyObject = msg_send![panel, URLs];
            let count: usize = msg_send![urls, count];
            let mut paths = Vec::with_capacity(count);
            for i in 0..count {
                let url: *mut AnyObject = msg_send![urls, objectAtIndex: i];
                let path: *mut AnyObject = msg_send![url, path];
                if let Some(path) = crate::mac_string::ns_string(path) {
                    paths.push(PathBuf::from(path));
                }
            }
            (!paths.is_empty()).then_some((paths, copy == 1))
        }
    })
}
