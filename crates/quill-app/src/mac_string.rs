//! Reading an Objective-C string back into Rust, for the Mac code that
//! gets names, paths and text from AppKit.

use objc2::msg_send;
use objc2::runtime::AnyObject;
use std::ffi::{CStr, c_char};

/// The text of an NSString (or anything answering `UTF8String`), or None
/// when there is no object or it has no UTF-8 form.
///
/// # Safety
/// `value` is null or a live object that answers `UTF8String`.
pub(crate) unsafe fn ns_string(value: *mut AnyObject) -> Option<String> {
    if value.is_null() {
        return None;
    }
    // SAFETY: the caller promises a live object that answers UTF8String.
    let utf8: *const c_char = unsafe { msg_send![value, UTF8String] };
    if utf8.is_null() {
        return None;
    }
    // SAFETY: UTF8String returns a NUL-terminated buffer that lives at
    // least as long as the autorelease pool around this call; it is copied
    // out here.
    Some(
        unsafe { CStr::from_ptr(utf8) }
            .to_string_lossy()
            .into_owned(),
    )
}

/// `ns_string`, with an empty string for no object or no text.
///
/// # Safety
/// As `ns_string`.
pub(crate) unsafe fn rust_string(value: *mut AnyObject) -> String {
    // SAFETY: passed on from the caller.
    unsafe { ns_string(value) }.unwrap_or_default()
}
