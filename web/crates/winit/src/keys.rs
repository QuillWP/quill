//! The browser's key names as winit's.

use crate::keyboard::{Key, KeyCode, NamedKey, NativeKeyCode, PhysicalKey, SmolStr};

/// The key a KeyboardEvent's `code` names, for those Quill looks at.
pub fn physical(code: &str) -> PhysicalKey {
    use KeyCode::*;
    const LETTERS: [KeyCode; 26] = [
        KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN, KeyO,
        KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ,
    ];
    const DIGITS: [KeyCode; 10] = [
        Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
    ];
    let one = |prefix: &str| {
        code.strip_prefix(prefix)
            .filter(|rest| rest.len() == 1)
            .map(|rest| rest.as_bytes()[0])
    };
    if let Some(b @ b'A'..=b'Z') = one("Key") {
        return PhysicalKey::Code(LETTERS[usize::from(b - b'A')]);
    }
    if let Some(b @ b'0'..=b'9') = one("Digit") {
        return PhysicalKey::Code(DIGITS[usize::from(b - b'0')]);
    }
    PhysicalKey::Code(match code {
        "Minus" => Minus,
        "Equal" => Equal,
        "BracketLeft" => BracketLeft,
        "BracketRight" => BracketRight,
        "Backslash" => Backslash,
        "Semicolon" => Semicolon,
        "Quote" => Quote,
        "Comma" => Comma,
        "Period" => Period,
        "Slash" => Slash,
        "Backquote" => Backquote,
        "Space" => Space,
        "Enter" => Enter,
        "NumpadEnter" => NumpadEnter,
        _ => return PhysicalKey::Unidentified(NativeKeyCode::Unidentified),
    })
}

/// The key a KeyboardEvent's `key` names, and the text it types.
pub fn logical(key: &str) -> (Key, Option<SmolStr>) {
    let (named, text) = match key {
        "Enter" => (NamedKey::Enter, Some("\r")),
        "Tab" => (NamedKey::Tab, Some("\t")),
        " " => (NamedKey::Space, Some(" ")),
        "Backspace" => (NamedKey::Backspace, Some("\u{8}")),
        "Escape" => (NamedKey::Escape, None),
        "Delete" => (NamedKey::Delete, None),
        "Insert" => (NamedKey::Insert, None),
        "ArrowUp" => (NamedKey::ArrowUp, None),
        "ArrowDown" => (NamedKey::ArrowDown, None),
        "ArrowLeft" => (NamedKey::ArrowLeft, None),
        "ArrowRight" => (NamedKey::ArrowRight, None),
        "Home" => (NamedKey::Home, None),
        "End" => (NamedKey::End, None),
        "PageUp" => (NamedKey::PageUp, None),
        "PageDown" => (NamedKey::PageDown, None),
        "Shift" => (NamedKey::Shift, None),
        "Control" => (NamedKey::Control, None),
        "Alt" => (NamedKey::Alt, None),
        "Meta" => (NamedKey::Meta, None),
        "F1" => (NamedKey::F1, None),
        "F2" => (NamedKey::F2, None),
        "F3" => (NamedKey::F3, None),
        "F4" => (NamedKey::F4, None),
        "F5" => (NamedKey::F5, None),
        "F6" => (NamedKey::F6, None),
        "F7" => (NamedKey::F7, None),
        "F8" => (NamedKey::F8, None),
        "F9" => (NamedKey::F9, None),
        "F10" => (NamedKey::F10, None),
        "F11" => (NamedKey::F11, None),
        "F12" => (NamedKey::F12, None),
        "ContextMenu" => (NamedKey::ContextMenu, None),
        // One character, however many code points it takes. The names of
        // keys Quill does not know are longer and all ASCII.
        _ if key.chars().count() == 1 || !key.is_ascii() => {
            return (Key::Character(key.into()), Some(key.into()));
        }
        _ => (NamedKey::Fn, None),
    };
    (Key::Named(named), text.map(SmolStr::new))
}
