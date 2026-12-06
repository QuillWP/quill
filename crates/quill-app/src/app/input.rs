//! Keys, text, the mouse and the cursor, as the app receives them.

use super::doc_windows::WindowContext;
use super::event_loop::keycode_char;
use super::{App, WinState};
use crate::canvas::Label;
use crate::commands as command_map;
use crate::commands::{Cmd, Mods};
use crate::dialog::DKey;
use crate::docview::{Clipboard, Effect};
use winit::event::ElementState;
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};
use winit::window::{ResizeDirection, WindowId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TextTarget {
    Document,
    Zoom,
    Formatting,
    Dialog,
    Blocked,
}

impl WinState {
    pub(super) fn text_target(&self) -> TextTarget {
        if self.toolbar.edit.is_some() {
            TextTarget::Blocked
        } else if self.zoom.edit.is_some() {
            TextTarget::Zoom
        } else if self.toolbar.field_edit.is_some() {
            TextTarget::Formatting
        } else if self.toolbar.color_palette.is_some() {
            TextTarget::Blocked
        } else if self.dialog_has_keys() {
            TextTarget::Dialog
        } else if self.menu.is_some() {
            TextTarget::Blocked
        } else {
            TextTarget::Document
        }
    }

    /// Candidate windows use logical window points. Toolbar and dialog
    /// rectangles are in interface units, while the text uses document zoom.
    pub(super) fn ime_cursor_area(&self) -> Option<crate::canvas::Rect> {
        use crate::bars::{Hit, popup_rect};
        use crate::canvas::Rect;
        use crate::editable_toolbar::Item;
        let rect = match self.text_target() {
            TextTarget::Document => {
                let (x, y, h) = self.view.caret_in_window();
                let z = self.view_zoom();
                return Some(Rect::new(x * z, y * z, 1.0, h * z));
            }
            TextTarget::Zoom => self.zoom_box()?,
            TextTarget::Formatting => {
                let hit = match self.toolbar.field_edit.as_ref()?.kind {
                    super::format_edit::Kind::Font => Hit::FontPopup,
                    super::format_edit::Kind::Size => Hit::SizePopup,
                };
                if self.toolbar.rows.is_some() {
                    self.editable_item_rect(Item::Control(hit))?
                } else {
                    popup_rect(
                        hit,
                        self.formatting_toolbar_top(),
                        self.paragraph_toolbar_top(),
                    )
                }
            }
            TextTarget::Dialog => {
                let (_, dialog) = self.dialogs.last()?;
                dialog.item_rect(dialog.focused_id()?)?
            }
            TextTarget::Blocked => return None,
        };
        let ui = self.ui;
        Some(Rect::new(
            rect.x * ui,
            rect.y * ui,
            rect.w * ui,
            rect.h * ui,
        ))
    }
}

impl App {
    pub(super) fn key(
        &mut self,
        el: &ActiveEventLoop,
        id: WindowId,
        event: winit::event::KeyEvent,
    ) {
        if event.state != ElementState::Pressed {
            return;
        }
        let clip = self.clipboard.get_or_insert_with(Clipboard::new);
        let Some(i) = self.windows.iter().position(|(w, _)| *w == id) else {
            return;
        };
        let w = &mut self.windows[i].1;
        // While the toolbar is edited the document is off: Escape puts the
        // old layout back, Return keeps the new one and nothing else types.
        if w.st.toolbar.edit.is_some() && w.st.dialogs.is_empty() && w.st.menu.is_none() {
            match &event.logical_key {
                Key::Named(NamedKey::Escape) => w.st.end_toolbar_edit(false),
                Key::Named(NamedKey::Enter) => w.st.end_toolbar_edit(true),
                _ => {}
            }
            w.window.request_redraw();
            return;
        }
        if w.st.zoom.edit.is_some() {
            let mods = Mods::from_winit(w.mods);
            match field_clip_key(&event.logical_key, mods) {
                Some(FieldClip::Paste) => {
                    if let Some(text) = clip.plain_text() {
                        w.st.zoom_text(&text);
                    }
                }
                Some(copy_or_cut) => {
                    if let Some(text) = w.st.zoom_selection() {
                        clip.put_text(&text);
                        if copy_or_cut == FieldClip::Cut {
                            w.st.zoom_key(DKey::Backspace, None);
                        }
                    }
                }
                None => w.st.zoom_key(
                    field_dkey(&event.logical_key, mods),
                    if mods.cmd {
                        None
                    } else {
                        event.text.as_deref()
                    },
                ),
            }
            w.window.request_redraw();
            return;
        }
        if w.st.toolbar.field_edit.is_some() {
            let mods = Mods::from_winit(w.mods);
            match field_clip_key(&event.logical_key, mods) {
                Some(FieldClip::Paste) => {
                    if let Some(text) = clip.plain_text() {
                        w.st.format_edit_text(&text);
                    }
                }
                Some(copy_or_cut) => {
                    if let Some(text) = w.st.format_edit_selection() {
                        clip.put_text(&text);
                        if copy_or_cut == FieldClip::Cut {
                            w.st.format_edit_key(DKey::Backspace, None);
                        }
                    }
                }
                None => w.st.format_edit_key(
                    field_dkey(&event.logical_key, mods),
                    if mods.cmd {
                        None
                    } else {
                        event.text.as_deref()
                    },
                ),
            }
            w.window.request_redraw();
            return;
        }
        if w.st.dialog_has_keys() {
            let mods = Mods::from_winit(w.mods);
            let key = dialog_dkey(&event, mods);
            if let Some(k) = key {
                w.st.dialog_key(k, event.text.as_deref(), clip);
                w.window.request_redraw();
                self.handle_effect(el, id, Effect::None);
                return;
            }
            // Menu keys still work while a modeless window has the
            // keyboard.
            let find_again = cfg!(target_os = "windows")
                && event.logical_key == Key::Named(NamedKey::F3)
                && mods == Mods::default();
            if !(w.st.front_modeless() && (mods.cmd || find_again)) {
                return;
            }
        }
        if w.st.toolbar.color_palette.is_some() {
            match &event.logical_key {
                Key::Named(NamedKey::Escape) => w.st.toolbar.color_palette = None,
                Key::Named(NamedKey::Enter) => w.st.tool_palette_ok(),
                _ => {}
            }
            w.window.request_redraw();
            return;
        }
        if w.st.menu.is_some() {
            if event.logical_key == Key::Named(NamedKey::Escape) {
                w.st.menu = None;
            } else {
                let fonts = self.fonts.as_mut().unwrap();
                let mut label = Label {
                    fonts,
                    cache: &mut self.cache,
                };
                let text = event.text.as_deref();
                let effect = w.st.menu_key(&event.logical_key, text, &mut label, clip);
                w.window.request_redraw();
                self.handle_effect(el, id, effect);
                return;
            }
            w.window.request_redraw();
            return;
        }
        self.command_key(el, id, i, event);
    }

    /// A key no dialog, menu or field took: a shortcut or command, or text
    /// for the document.
    fn command_key(
        &mut self,
        el: &ActiveEventLoop,
        id: WindowId,
        i: usize,
        event: winit::event::KeyEvent,
    ) {
        let clip = self.clipboard.get_or_insert_with(Clipboard::new);
        let w = &mut self.windows[i].1;
        let mods = Mods::from_winit(w.mods);
        let code = match event.physical_key {
            PhysicalKey::Code(c) => Some(c),
            PhysicalKey::Unidentified(_) => None,
        };
        if code == Some(KeyCode::KeyR) && mods.cmd && !mods.shift {
            let ruler =
                !mods.opt && !cfg!(target_os = "windows") && mods.ctrl == cfg!(target_os = "macos");
            if ruler {
                w.st.toolbar.show_ruler = !w.st.toolbar.show_ruler;
                w.window.request_redraw();
                return;
            }
            if mods.opt && !mods.ctrl {
                w.st.toolbar.show_formatting = !w.st.toolbar.show_formatting;
                w.window.request_redraw();
                return;
            }
        }
        if code == Some(KeyCode::KeyF) && mods.cmd && mods.ctrl && !mods.shift && !mods.opt {
            self.effect(el, id, Effect::FullScreen);
            return;
        }
        let cmd = if code == Some(KeyCode::NumpadEnter) && mods.shift && !mods.cmd {
            Some(Cmd::PageBreak)
        } else if code == Some(KeyCode::NumpadEnter) && mods.cmd && !mods.shift {
            Some(Cmd::SectionBreak)
        } else {
            command_map::lookup(&event.logical_key, code.and_then(keycode_char), mods)
        };
        crate::ev!(
            "key {:?} with cmd={} shift={} opt={} ctrl={} -> command {:?}",
            event.logical_key,
            mods.cmd,
            mods.shift,
            mods.opt,
            mods.ctrl,
            cmd
        );
        // After ⌘⌥T (Outline Command Prefix) the next key is an outline
        // command.
        let modifier = matches!(
            event.logical_key,
            Key::Named(
                NamedKey::Shift
                    | NamedKey::Control
                    | NamedKey::Alt
                    | NamedKey::Super
                    | NamedKey::Meta
            )
        );
        let cmd = if w.st.view.outline_state.outline_prefix
            && cmd != Some(Cmd::OutlinePrefix)
            && !modifier
        {
            w.st.view.outline_state.outline_prefix = false;
            let mapped = match &event.logical_key {
                Key::Named(NamedKey::ArrowLeft) => Some(Cmd::PromoteHeading),
                Key::Named(NamedKey::ArrowRight) => Some(Cmd::DemoteHeading),
                Key::Named(NamedKey::ArrowUp) => Some(Cmd::MoveHeadingUp),
                Key::Named(NamedKey::ArrowDown) => Some(Cmd::MoveHeadingDown),
                Key::Character(c) => match c.as_str() {
                    "+" | "=" => Some(Cmd::ExpandSubtext),
                    "-" => Some(Cmd::CollapseSubtext),
                    "a" | "A" => Some(Cmd::ShowBodyText),
                    "b" | "B" => Some(Cmd::MakeBodyText),
                    d => d
                        .parse::<u8>()
                        .ok()
                        .filter(|n| (1..=9).contains(n))
                        .and_then(|n| {
                            command_map::ALL
                                .iter()
                                .find(|c| format!("{c:?}") == format!("ShowHeading{n}"))
                                .copied()
                        }),
                },
                _ => None,
            };
            if mapped.is_none() {
                return;
            }
            mapped
        } else {
            cmd
        };

        let effect = if let Some(cmd) = cmd {
            let extend = mods.shift && cmd.is_movement();
            w.st.view.exec(cmd, extend, clip)
        } else {
            if !mods.cmd
                && !mods.ctrl
                && let Some(text) = &event.text
            {
                w.st.view.type_text(text);
            }
            Effect::None
        };
        // A bare Shift, Cmd, Ctrl or Alt press changes nothing in the
        // document, so it must not pull the view back to the caret (it did
        // on the way to a Cmd-Shift-3 screenshot).
        let bare_modifier = cmd.is_none() && modifier;
        if !bare_modifier && !matches!(cmd, Some(Cmd::PageUp | Cmd::PageDown)) {
            if let Some(fonts) = self.fonts.as_mut() {
                w.st.view.update_layout(fonts);
            }
            // Cmd-comma opens Settings from the keyboard; like the menu, it
            // leaves a scrolled view alone.
            if !super::commands::opens_preferences(&effect) {
                w.st.view.scroll_to_caret();
            }
        }
        w.window.request_redraw();
        self.handle_effect(el, id, effect);
    }

    /// Text from an input method (`typed`), which is typing like the
    /// keyboard's, or from the Mac's text services such as Emoji & Symbols,
    /// which goes in as its own step to undo.
    pub(super) fn insert_text(
        &mut self,
        el: &ActiveEventLoop,
        id: WindowId,
        text: &str,
        typed: bool,
    ) {
        let Some(i) = self.index(id) else {
            return;
        };
        let clip = self.clipboard.get_or_insert_with(Clipboard::new);
        let w = &mut self.windows[i].1;
        w.st.view.end_composing();
        match w.st.text_target() {
            TextTarget::Zoom => w.st.zoom_text(text),
            TextTarget::Formatting => w.st.format_edit_text(text),
            TextTarget::Dialog => {
                w.st.dialog_key(DKey::Char, Some(text), clip);
            }
            TextTarget::Blocked => {}
            TextTarget::Document => {
                if typed {
                    w.st.view.type_text(text);
                } else {
                    w.st.view.insert_text(text);
                }
                if let Some(fonts) = self.fonts.as_mut() {
                    w.st.view.update_layout(fonts);
                }
                w.st.view.scroll_to_caret();
                w.window.request_redraw();
                self.handle_effect(el, id, Effect::None);
                return;
            }
        }
        w.window.request_redraw();
    }

    pub(super) fn mouse_button(
        &mut self,
        el: &ActiveEventLoop,
        id: WindowId,
        state: ElementState,
        context: bool,
    ) {
        crate::ev!("mouse button {state:?} (context menu: {context})");
        let mut titles = Vec::new();
        let Some(WindowContext {
            window: w,
            env,
            clipboard,
            fonts,
            cache,
            ..
        }) = self.window_context(id, &mut titles)
        else {
            return;
        };
        let clip = clipboard.get_or_insert_with(Clipboard::new);
        let (x, y) = w.cursor;
        let mut label = Label { fonts, cache };
        if cfg!(not(target_os = "macos"))
            && !context
            && state == ElementState::Pressed
            && w.st.in_grow_box(x, y)
        {
            let _ = w.window.drag_resize_window(ResizeDirection::SouthEast);
            return;
        }
        if context {
            // While the toolbar is edited the document and palette are off:
            // a right-click (or Control-click) there does nothing.
            if w.st.toolbar.edit.is_some() {
                return;
            }
            if state == ElementState::Pressed && w.st.palette_context(x / w.st.ui, y / w.st.ui) {
                w.window.request_redraw();
                return;
            }
            // On the Mac the menu is the system's own.
            #[cfg(target_os = "macos")]
            if state == ElementState::Pressed {
                if let Some((m, actions)) = w.st.context_menu_at(x, y, clip) {
                    w.window.request_redraw();
                    let window = w.window.clone();
                    self.context_actions = actions;
                    crate::native_menu::show_context(&m, &window, None);
                }
                return;
            }
            if state == ElementState::Pressed {
                w.st.open_context(x, y, &mut label, clip);
            }
            w.window.request_redraw();
            return;
        }
        let (effect, raise) = if state == ElementState::Pressed {
            let mods = Mods::from_winit(w.mods);
            (w.st.mouse_down(x, y, mods, &mut label, &env, clip), None)
        } else {
            w.st.mouse_up(x, y, clip)
        };
        w.window.request_redraw();
        // On the Mac every menu is the system's own, so a pop-up Quill
        // would draw opens as a native menu where it would have been.
        #[cfg(target_os = "macos")]
        if let Some((m, actions, at)) = w.st.take_popup_menu() {
            let window = w.window.clone();
            self.context_actions = actions;
            crate::native_menu::show_context(&m, &window, Some(at));
        }
        if let Some(n) = raise
            && let Some((_, other)) = self.windows.get(n)
        {
            other.window.focus_window();
        }
        self.handle_effect(el, id, effect);
    }

    pub(super) fn cursor_moved(&mut self, id: WindowId, px: f64, py: f64) {
        let mut titles = Vec::new();
        let Some(WindowContext {
            index: i,
            window: w,
            env,
            fonts,
            cache,
            ..
        }) = self.window_context(id, &mut titles)
        else {
            return;
        };
        let scale = w.window.scale_factor();
        let (x, y) = ((px / scale) as f32, (py / scale) as f32);
        w.cursor = (x, y);
        if w.st.tear_off_palette(x, y) {
            let at = w.window.inner_position().ok().map(|origin| {
                winit::dpi::PhysicalPosition::new(
                    origin.x + (px - 20.0 * scale).round() as i32,
                    origin.y + (py - 12.0 * scale).round() as i32,
                )
            });
            w.window.request_redraw();
            self.palette_at = at;
            self.sync_menus();
            return;
        }
        let mut label = Label { fonts, cache };
        if w.st.mouse_move(x, y, &mut label, &env) {
            w.window.request_redraw();
        }
        self.update_cursor(i);
    }

    /// Show the pointer for what is under it now. Holding Control over a
    /// picture's handle changes it without the mouse moving.
    pub(super) fn update_cursor(&mut self, i: usize) {
        let w = &mut self.windows[i].1;
        let (x, y) = w.cursor;
        w.st.view.crop_held = w.mods.control_key();
        let (dx, dy) = w.st.document_point(x, y);
        if w.st.view.picture_crop_cursor(dx, dy)
            && let Some(crop) = &self.crop_cursor
        {
            w.window.set_cursor(crop.clone());
        } else {
            w.window.set_cursor(w.st.cursor_icon(x, y));
        }
    }
}

/// What a Cmd-key does to a one-line field being edited.
#[derive(PartialEq)]
enum FieldClip {
    Paste,
    Copy,
    Cut,
}

fn field_clip_key(key: &Key, mods: Mods) -> Option<FieldClip> {
    let Key::Character(c) = key else {
        return None;
    };
    if !mods.cmd {
        return None;
    }
    if c.eq_ignore_ascii_case("v") {
        Some(FieldClip::Paste)
    } else if c.eq_ignore_ascii_case("c") {
        Some(FieldClip::Copy)
    } else if c.eq_ignore_ascii_case("x") {
        Some(FieldClip::Cut)
    } else {
        None
    }
}

/// The dialog key for a key pressed in a field being edited.
fn field_dkey(key: &Key, mods: Mods) -> DKey {
    match key {
        Key::Named(NamedKey::Enter) => DKey::Return,
        Key::Named(NamedKey::Escape) => DKey::Escape,
        Key::Named(NamedKey::Tab) => DKey::Tab { back: mods.shift },
        Key::Named(NamedKey::Backspace) => DKey::Backspace,
        Key::Named(NamedKey::Delete) => DKey::Delete,
        Key::Named(NamedKey::ArrowLeft) => DKey::Left,
        Key::Named(NamedKey::ArrowRight) => DKey::Right,
        Key::Character(c) if mods.cmd && c.eq_ignore_ascii_case("a") => DKey::SelectAll,
        _ => DKey::Char,
    }
}

/// The key a dialog takes from a key press, if it takes it.
fn dialog_dkey(event: &winit::event::KeyEvent, mods: Mods) -> Option<DKey> {
    match &event.logical_key {
        Key::Named(NamedKey::Escape) => Some(DKey::Escape),
        Key::Character(c) if mods.cmd && c.as_str() == "." => Some(DKey::Escape),
        Key::Character(c) if mods.cmd && c.eq_ignore_ascii_case("a") => Some(DKey::SelectAll),
        _ if mods.cmd => None,
        Key::Named(NamedKey::Enter) => Some(DKey::Return),
        Key::Named(NamedKey::Tab) => Some(DKey::Tab { back: mods.shift }),
        Key::Named(NamedKey::Backspace) => Some(DKey::Backspace),
        Key::Named(NamedKey::Delete) => Some(DKey::Delete),
        Key::Named(NamedKey::ArrowLeft) => Some(DKey::Left),
        Key::Named(NamedKey::ArrowRight) => Some(DKey::Right),
        _ if event.text.is_some() => Some(DKey::Char),
        _ => None,
    }
}
