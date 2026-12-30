//! The event loop: what the app does with each event winit delivers.

use super::doc_windows::RECOVERED;
use super::input::TextTarget;
use super::sessions::reopen_last_session;
use super::{App, UserEvent, alert, message_box};
use crate::build_info::APP_NAME;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use quill_base::action::Action;
#[cfg(target_os = "macos")]
use quill_base::commands::Cmd;
#[cfg(windows)]
use quill_view::docview::Clipboard;
#[cfg(target_os = "macos")]
use quill_view::docview::DialogId;
use quill_view::docview::Effect;
use quill_widgets::chrome::ScrollPart;
#[cfg(not(target_os = "wasi"))]
use quill_widgets::widget_event::WidgetEvent;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::{
    ElementState, Ime, MouseButton, MouseScrollDelta, StartCause, TouchPhase, WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::KeyCode;
use winit::window::{CustomCursor, WindowId};

/// The unshifted character a key produces on a US layout, used to match
/// shortcuts like ⌘⇧. whatever the shifted character is.
pub(super) fn keycode_char(code: KeyCode) -> Option<char> {
    use KeyCode::*;
    const LETTERS: [KeyCode; 26] = [
        KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN, KeyO,
        KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ,
    ];
    const DIGITS: [KeyCode; 10] = [
        Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
    ];
    if let Some(i) = LETTERS.iter().position(|&c| c == code) {
        return Some((b'a' + i as u8) as char);
    }
    if let Some(i) = DIGITS.iter().position(|&c| c == code) {
        return Some((b'0' + i as u8) as char);
    }
    Some(match code {
        Minus => '-',
        Equal => '=',
        BracketLeft => '[',
        BracketRight => ']',
        Backslash => '\\',
        Semicolon => ';',
        Quote => '\'',
        Comma => ',',
        Period => '.',
        Slash => '/',
        Backquote => '`',
        _ => return None,
    })
}

/// The crop pointer: two corner brackets, black with a white edge, 17 pixels
/// square with its hot spot in the middle.
fn crop_cursor(el: &ActiveEventLoop) -> Option<CustomCursor> {
    const SIZE: u16 = 17;
    let ink = |x: i32, y: i32| {
        // The upper left bracket runs right and down from (4, 4), the lower
        // right one left and up from (12, 12), each past the other's corner.
        (y == 4 && (1..=12).contains(&x))
            || (x == 4 && (1..=12).contains(&y))
            || (y == 12 && (4..=15).contains(&x))
            || (x == 12 && (4..=15).contains(&y))
    };
    let mut rgba = Vec::with_capacity(4 * SIZE as usize * SIZE as usize);
    for y in 0..SIZE as i32 {
        for x in 0..SIZE as i32 {
            let edge = (-1..=1).any(|dy| (-1..=1).any(|dx| ink(x + dx, y + dy)));
            rgba.extend_from_slice(match (ink(x, y), edge) {
                (true, _) => &[0, 0, 0, 255],
                (false, true) => &[255, 255, 255, 255],
                _ => &[0, 0, 0, 0],
            });
        }
    }
    let source = CustomCursor::from_rgba(rgba, SIZE, SIZE, SIZE / 2, SIZE / 2).ok()?;
    Some(el.create_custom_cursor(source))
}

/// A browser page has no controls of its own for this.
#[cfg(not(target_os = "wasi"))]
impl App {
    /// One of the system's own controls was used.
    fn widget_event(&mut self, el: &ActiveEventLoop, event: WidgetEvent) {
        match event {
            #[cfg(target_os = "macos")]
            WidgetEvent::DockStylesPalette => {
                if let Some(i) = self.front_index() {
                    let w = &mut self.windows[i].1;
                    w.st.set_palette_docked(true);
                    w.window.request_redraw();
                    self.sync_palette_window(el);
                    self.sync_menus();
                }
            }
            #[cfg(windows)]
            WidgetEvent::Menu { window, action } => {
                if self.is_startup_window(window) {
                    self.menu_action(el, action);
                } else if self.index(window).is_some() {
                    self.front = Some(window);
                    self.menu_action(el, action);
                }
            }
            #[cfg(windows)]
            WidgetEvent::MenuRefresh => {}
            #[cfg(target_os = "linux")]
            WidgetEvent::Dialog { panel, id } => self.linux_dialog(el, panel, id),
            #[cfg(target_os = "macos")]
            WidgetEvent::InsertText { window, text } => {
                self.insert_text(el, window, &text, false);
            }
            #[cfg(windows)]
            WidgetEvent::Dialog { panel, id } => self.windows_dialog(el, panel, id),
            #[cfg(windows)]
            WidgetEvent::PopoutClosed { panel } => self.windows_popout_closed(panel),
            #[cfg(target_os = "macos")]
            WidgetEvent::NativeScroll {
                scroller,
                part,
                value,
            } => self.native_scroll(scroller, part, value),
            #[cfg(target_os = "macos")]
            WidgetEvent::NativeDialog { panel, id, choice }
                if panel == quill_widgets::mac_dialog::TOOL_PANEL =>
            {
                self.tool_popover_press(id, choice);
            }
            #[cfg(target_os = "macos")]
            WidgetEvent::NativeDialog { panel, id, choice } => {
                self.native_dialog_click(el, panel, id, choice);
            }
        }
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        quill_base::ev!("event loop: resumed (window system is up)");
        #[cfg(target_os = "linux")]
        crate::linux_window::start_gtk(el);
        if self.crop_cursor.is_none() {
            self.crop_cursor = crop_cursor(el);
        }
        if !self.recovered {
            #[cfg(target_os = "macos")]
            {
                use winit::platform::macos::ActiveEventLoopExtMacOS;
                // Quill uses separate document windows until tab support is added.
                el.set_allows_automatic_window_tabbing(false);
            }
            self.recovered = true;
            let interrupted = crate::recovery::interrupted();
            if !interrupted.is_empty() {
                let answer = message_box(
                    rfd::MessageLevel::Warning,
                    APP_NAME,
                    format!(
                        "{APP_NAME} did not finish recovering {} document{} last time. The recovery \
                         files may make {APP_NAME} stop again.\n\nSkip them unless you are ready to try once more.",
                        interrupted.len(),
                        if interrupted.len() == 1 { "" } else { "s" }
                    ),
                    rfd::MessageButtons::YesNoCancelCustom(
                        "Skip Recovery".into(),
                        "Try Again".into(),
                        "Cancel".into(),
                    ),
                );
                if matches!(
                    answer,
                    rfd::MessageDialogResult::Custom(ref label) if label == "Try Again"
                ) {
                    crate::recovery::retry_interrupted(&interrupted);
                }
            }
            for loaded in crate::recovery::load_all() {
                let r = match loaded {
                    Ok(r) => r,
                    Err(failed) => {
                        let message = format!(
                            "{APP_NAME} could not recover \u{201c}{}\u{201d}.",
                            failed.title
                        );
                        crate::app::alert(&message, &failed.detail);
                        continue;
                    }
                };
                let Some(i) = self.new_window(el, r.doc, Some(format!("{}{RECOVERED}", r.title)))
                else {
                    // No document was drawn. Return the file to the queue
                    // instead of treating a window failure as a bad document.
                    if let Err(e) = crate::recovery::finish(&r.opening) {
                        eprintln!("quill: {e}");
                    }
                    continue;
                };
                let window = &mut self.windows[i].1;
                window.recovery_opening = Some(r.opening);
                window.st.main_view_mut().recovered = true;
                if let Some(warning) = r.warning {
                    let message = format!(
                        "{APP_NAME} could not recover all of \u{201c}{}\u{201d}.",
                        r.title
                    );
                    crate::app::alert(&message, &warning);
                }
            }
        }
        let mut files = std::mem::take(&mut self.pending);
        // Documents the Finder started Quill to open arrive before this.
        #[cfg(target_os = "macos")]
        files.extend(crate::mac_open::take());
        let show_startup = !self.reopened && files.is_empty();
        if !self.reopened {
            // Until Quit sets it again, a restart is taken as a crash.
            let quit_cleanly = quill_base::settings::with(|s| s.quit_cleanly);
            quill_base::settings::update(|s| s.quit_cleanly = false);
            if files.is_empty() {
                files = reopen_last_session(quit_cleanly);
            }
        }
        self.reopened = true;
        self.open_files(el, &files);
        if self.windows.is_empty()
            && self.startup.is_none()
            && !(show_startup && self.show_startup(el))
        {
            self.new_window(el, quill_base::settings::get().new_document(), None);
        }
        self.sync_menus();
    }

    fn user_event(&mut self, el: &ActiveEventLoop, event: UserEvent) {
        quill_base::ev!(
            "user event: {}",
            quill_base::events::short(&format!("{event:?}"))
        );
        #[cfg(not(target_os = "macos"))]
        let _ = el;
        match event {
            #[cfg(not(target_os = "wasi"))]
            UserEvent::Widget(event) => self.widget_event(el, event),
            UserEvent::FontsFound => {}
            UserEvent::UpdateChecked(result) => self.finish_update_check(result),
            #[cfg(not(target_os = "wasi"))]
            UserEvent::Zotero(message) => self.zotero_message(message),
            #[cfg(target_os = "macos")]
            UserEvent::StartChoice(index) => self.startup_choice(el, index),
            #[cfg(target_os = "macos")]
            UserEvent::StartMenu(index) => self.startup_menu(index, None),
            #[cfg(target_os = "linux")]
            UserEvent::LinuxMenu { window, action } => self.linux_menu(el, window, action),
            #[cfg(target_os = "linux")]
            UserEvent::LinuxClose(id) => self.window_event(el, id, WindowEvent::CloseRequested),
            #[cfg(target_os = "linux")]
            UserEvent::LinuxFocus(id) => self.linux_focus(el, id),
            #[cfg(target_os = "macos")]
            UserEvent::Menu(id) => self.menu_choice(el, &id),
            #[cfg(target_os = "macos")]
            UserEvent::OpenFiles => self.open_files(el, &crate::mac_open::take()),
            #[cfg(target_os = "macos")]
            UserEvent::Quit => self.menu_action(el, Action::Cmd(Cmd::Quit)),
            UserEvent::PrintProgress {
                window,
                done,
                total,
            } => self.print_progress(window, done, total),
            UserEvent::PrintFinished {
                window,
                result,
                #[cfg(target_os = "macos")]
                native,
            } => self.print_finished(
                window,
                result,
                #[cfg(target_os = "macos")]
                native,
            ),
            #[cfg(target_os = "macos")]
            UserEvent::NativePrintReady {
                window,
                bytes,
                title,
                props,
            } => self.native_print_ready(el, window, &bytes, &title, &props),
            #[cfg(target_os = "macos")]
            UserEvent::PageSetupFinished {
                window,
                result,
                document,
            } => {
                self.native_print_window = None;
                self.take_doc_for_page_setup(window, result);
                if document {
                    self.effect(el, window, Effect::Dialog(DialogId::Document));
                }
            }
        }
        self.sync_menus();
    }

    fn new_events(&mut self, _el: &ActiveEventLoop, cause: StartCause) {
        quill_base::events::busy();
        #[cfg(target_os = "wasi")]
        self.touch_tick(_el);
        self.refresh_private_fonts();
        quill_base::ev_all!("event loop wakes: {cause:?}");
        self.refresh_font_folders();
        if let StartCause::ResumeTimeReached { .. } = cause {
            let now = Instant::now();
            #[cfg(target_os = "linux")]
            if self.editor_wake.is_some_and(|deadline| now < deadline) {
                return;
            }
            self.collect_autosaves();
            if now >= self.next_recovery() && crate::recovery::is_idle() {
                let autosave = quill_base::settings::with(|s| s.autosave_secs) > 0;
                let mut serial = self.recovery_serial;
                let mut jobs = Vec::new();
                for (_, w) in &mut self.windows {
                    if autosave
                        && (w.group == 0 || w.holds)
                        && w.recovery_opening.is_none()
                        && w.st.main_view().doc.is_modified()
                    {
                        serial = serial.wrapping_add(1);
                        let view = w.st.main_view();
                        let slot = crate::recovery::slot(
                            w.recovery.as_deref(),
                            &view.title,
                            serial,
                            super::docx_guard::lacks_bookmarks(view),
                        );
                        match slot {
                            Ok(path) => {
                                jobs.push(crate::recovery::Job {
                                    path: path.clone(),
                                    doc: view.doc.snapshot_for_save(),
                                });
                                w.recovery = Some(path);
                            }
                            Err(e) => {
                                w.autosave_failed(&e);
                            }
                        }
                    }
                }
                self.recovery_serial = serial;
                // A batch still being written means this one waits a tick.
                let paths: Vec<_> = jobs.iter().map(|j| j.path.clone()).collect();
                if jobs.is_empty() || crate::recovery::start(jobs) {
                    self.last_recovery = now;
                    for (_, w) in &mut self.windows {
                        if w.recovery.as_ref().is_some_and(|p| paths.contains(p)) {
                            w.st.autosaving = true;
                            w.window.request_redraw();
                        }
                    }
                }
            }
            for (_, w) in &mut self.windows {
                if w.st.tick() || w.focused {
                    w.window.request_redraw();
                }
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        quill_base::events::window_event(&event);
        #[cfg(target_os = "wasi")]
        if let WindowEvent::Touch(touch) = event {
            self.touch(el, id, touch);
            return;
        }
        if self.is_startup_window(id) {
            self.startup_event(el, event);
            return;
        }
        if self.is_palette_window(id) {
            self.palette_window_event(el, event);
            return;
        }
        let Some(i) = self.index(id) else {
            return;
        };
        #[cfg(target_os = "macos")]
        if self.modal_swallows(i, &event) {
            return;
        }
        #[cfg(target_os = "linux")]
        if self.gtk_modal_swallows(i, &event) {
            return;
        }
        self.share_document(i, &event);
        #[cfg(target_os = "linux")]
        if matches!(
            event,
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                ..
            }
        ) {
            self.windows[i].1.window.focus_editor();
        }
        match event {
            WindowEvent::CloseRequested => {
                self.handle_effect(el, id, Effect::Close);
                self.sync_menus();
            }
            WindowEvent::RedrawRequested => {
                self.redraw(id);
                self.refresh_palette_window();
                #[cfg(windows)]
                self.show_open_warnings(id);
            }
            WindowEvent::ThemeChanged(theme) => {
                let w = &mut self.windows[i].1;
                w.st.dark = quill_base::settings::with(|s| s.appearance)
                    .is_dark(theme == winit::window::Theme::Dark);
                w.window.request_redraw();
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                // Entering or leaving full screen, by menu or green button,
                // resizes the window.
                #[cfg(target_os = "wasi")]
                self.touch_resized(i);
                let w = &mut self.windows[i].1;
                let full = w.window.fullscreen().is_some();
                w.window.request_redraw();
                if w.st.native.full_screen != full {
                    w.st.native.full_screen = full;
                    self.sync_menus();
                }
            }
            WindowEvent::Focused(f) => self.focus_changed(id, i, f),
            WindowEvent::ModifiersChanged(m) => {
                self.windows[i].1.mods = m.state();
                self.update_cursor(i);
            }
            WindowEvent::DroppedFile(path) => self.dropped_file(el, id, path),
            WindowEvent::KeyboardInput { event, .. } => {
                self.key(el, id, event);
                self.sync_menus();
            }
            // Input methods: Chinese, Japanese and Korean, and accents typed
            // with dead keys. What's being composed shows at the insertion
            // point; what's committed is typed in.
            WindowEvent::Ime(Ime::Preedit(text, _)) => self.preedit(i, &text),
            WindowEvent::Ime(Ime::Commit(text)) => {
                self.insert_text(el, id, &text, true);
                self.sync_menus();
            }
            WindowEvent::Ime(Ime::Disabled) => {
                let w = &mut self.windows[i].1;
                w.st.view.end_composing();
                w.window.request_redraw();
            }
            WindowEvent::MouseInput {
                state,
                button: button @ (MouseButton::Left | MouseButton::Right),
                ..
            } => self.mouse_input(el, id, i, state, button),
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_moved(id, position.x, position.y)
            }
            WindowEvent::CursorLeft { .. } => {
                // No ribbon button stays lit once the pointer has gone.
                let w = &mut self.windows[i].1;
                let lit =
                    w.st.toolbar.ribbon_hover.take().is_some() | w.st.toolbar.tip.take().is_some();
                if lit {
                    w.window.request_redraw();
                }
            }
            WindowEvent::MouseWheel { delta, phase, .. } => self.wheel(i, delta, phase),
            WindowEvent::PinchGesture { delta, phase, .. } => self.pinch(i, delta, phase),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let _idle = quill_base::events::IdleOnDrop;
        quill_base::ev_all!("event loop: about to wait");
        #[cfg(windows)]
        if self.leaving {
            quill_base::ev!("quitting: the windows are gone, ending the event loop");
            // Once: winit may call this again before the loop ends.
            self.leaving = false;
            el.exit();
            return;
        }
        self.sync_palette_window(el);
        #[cfg(target_os = "macos")]
        self.sync_edited_marks();
        // Ligatures or Use Zotero turned on or off redraws every window.
        let draw_with = quill_base::settings::with(|s| (s.ligatures, s.use_zotero));
        if draw_with != self.drawn_with {
            self.drawn_with = draw_with;
            for (_, w) in &self.windows {
                w.window.request_redraw();
            }
        }
        #[cfg(target_os = "linux")]
        crate::linux_window::poll();
        // winit sends no ThemeChanged on Linux, so watch the setting here.
        #[cfg(target_os = "linux")]
        if let Some(dark) = crate::linux_window::system_dark_changed() {
            let appearance = quill_base::settings::with(|s| s.appearance);
            for (_, w) in &mut self.windows {
                w.st.dark = appearance.is_dark(dark);
                w.window.request_redraw();
            }
            self.refresh_palette_window();
        }
        #[cfg(target_os = "linux")]
        let palette_wake = self.sync_palette_shown();
        #[cfg(not(target_os = "linux"))]
        let palette_wake: Option<Instant> = None;
        #[cfg(target_os = "macos")]
        crate::mac_open::set_unsaved(
            self.windows
                .iter()
                .any(|(_, w)| w.recovery.is_some() || w.st.main_view().doc.is_modified()),
        );
        #[cfg(target_os = "wasi")]
        quill_web_host::unsaved(
            self.windows
                .iter()
                .any(|(_, w)| w.st.main_view().doc.is_modified()),
        );
        // Holding a scroll arrow or track keeps scrolling; otherwise wake for the
        // caret's blink and sleep the rest of the time.
        let holding = self.windows.iter_mut().any(|(_, w)| {
            w.st.toolbar.ribbon.gliding()
                || w.st.scroll_press.is_some_and(|p| p.0 != ScrollPart::Thumb)
                || w.st
                    .horizontal_press
                    .is_some_and(|p| p.0 != ScrollPart::Thumb)
                || (w.focused && w.st.selection_scroll(false))
        });
        if holding {
            let next = Instant::now() + Duration::from_millis(60);
            #[cfg(target_os = "wasi")]
            let next = self.touches.deadline().map_or(next, |t| t.min(next));
            #[cfg(target_os = "linux")]
            {
                self.editor_wake = Some(next);
            }
            el.set_control_flow(ControlFlow::WaitUntil(next));
            return;
        }
        let mut recovery = self.next_recovery();
        let now = Instant::now();
        if recovery <= now && !crate::recovery::is_idle() {
            // The writer is still busy. Avoid waking continuously on a deadline
            // that has already passed.
            recovery = now + Duration::from_millis(250);
        }
        let next = self
            .windows
            .iter()
            .filter(|(_, w)| w.focused && w.st.menu.is_none())
            .map(|(_, w)| w.st.view.next_blink())
            .min()
            .map_or(recovery, |t| t.min(recovery));
        // Wake when a tooltip is due to show.
        let tip = self
            .windows
            .iter()
            .filter_map(|(_, w)| {
                w.st.toolbar
                    .tip
                    .as_ref()
                    .filter(|t| !t.shown)
                    .map(|t| t.due)
            })
            .min();
        let next = tip.map_or(next, |t| t.min(next));
        let notice = self
            .windows
            .iter()
            .filter_map(|(_, w)| w.st.autosaved.map(|t| t + super::AUTOSAVE_NOTICE))
            .min();
        let next = notice.map_or(next, |t| t.min(next));
        let spelling = self
            .windows
            .iter()
            .flat_map(|(_, w)| {
                [
                    w.st.view.live_spelling_deadline(),
                    w.st.pane
                        .as_ref()
                        .and_then(|p| p.other.live_spelling_deadline()),
                ]
            })
            .flatten()
            .min();
        let next = spelling.map_or(next, |t| t.min(next));
        let next = palette_wake.map_or(next, |t| t.min(next));
        #[cfg(target_os = "wasi")]
        let next = self.touches.deadline().map_or(next, |t| t.min(next));
        #[cfg(target_os = "linux")]
        {
            self.editor_wake = Some(next);
        }
        #[cfg(target_os = "linux")]
        let next = if self.has_gtk_window() {
            next.min(Instant::now() + Duration::from_millis(16))
        } else {
            next
        };
        el.set_control_flow(ControlFlow::WaitUntil(next));
    }
}

/// What `window_event` does for the longer kinds of event. `i` is the
/// index of the window the event is for.
impl App {
    /// A choice from a window's GTK menu bar.
    #[cfg(target_os = "linux")]
    fn linux_menu(&mut self, el: &ActiveEventLoop, window: WindowId, action: Action) {
        if self.is_startup_window(window) {
            self.menu_action(el, action);
        } else if self.index(window).is_some() {
            self.front = Some(window);
            self.menu_action(el, action);
            // A shortcut used in Find leaves the keyboard there.
            if let Some(i) = self.index(window)
                && !self.windows[i].1.gtk_dialogs.iter().any(|d| d.is_active())
            {
                self.windows[i].1.window.focus_editor();
            }
        }
    }

    /// GTK's window got the keyboard: pass it on to the document inside,
    /// unless a GTK dialog over it must be answered first.
    #[cfg(target_os = "linux")]
    fn linux_focus(&mut self, el: &ActiveEventLoop, id: WindowId) {
        if let Some(i) = self.index(id)
            && !self.gtk_modal_open(i)
        {
            self.windows[i].1.window.focus_editor();
        }
        self.window_event(el, id, WindowEvent::Focused(true));
    }

    /// Whether GTK hosts an open window, the start window included. winit
    /// does not wake for GTK's events, so the loop must look for them often:
    /// a window that is not looked after stays blank, and the desktop says
    /// it is not responding.
    #[cfg(target_os = "linux")]
    fn has_gtk_window(&self) -> bool {
        self.startup.as_ref().is_some_and(|s| s.has_native_menu())
            || self.windows.iter().any(|(_, w)| w.window.has_native_menu())
    }

    /// Carry out a native dialog button and then its effect, as a click on
    /// a drawn dialog would.
    #[cfg(target_os = "macos")]
    fn native_dialog_click(
        &mut self,
        el: &ActiveEventLoop,
        panel: usize,
        id: &'static str,
        choice: Option<(usize, bool, bool)>,
    ) {
        // A button may leave work for the app (open or save a settings file,
        // list commands, run one).
        let window = self.dialog_window(panel);
        self.native_dialog(panel, id, choice);
        if let Some(window) = window {
            self.handle_effect(el, window, Effect::None);
        }
    }

    /// On the Mac, a modal dialog or the Preferences window owns the
    /// keyboard and pointer: input meant for a document window raises it
    /// instead. True when the event is used up.
    #[cfg(target_os = "macos")]
    fn modal_swallows(&self, i: usize, event: &WindowEvent) -> bool {
        let is_input = |event: &WindowEvent| {
            matches!(
                event,
                WindowEvent::KeyboardInput { .. }
                    | WindowEvent::Ime(_)
                    | WindowEvent::MouseInput { .. }
                    | WindowEvent::MouseWheel { .. }
                    | WindowEvent::Touch(_)
                    | WindowEvent::DroppedFile(_)
            )
        };
        if let Some(preferences) = &self.preferences
            && preferences.is_modal()
        {
            let input = is_input(event);
            if input || matches!(event, WindowEvent::Focused(true)) {
                preferences.activate();
            }
            if input {
                return true;
            }
        }
        if self.windows[i].1.st.modal_dialog_open()
            && let Some(dialog) = &self.windows[i].1.dialog
        {
            let input = is_input(event);
            if (input || matches!(event, WindowEvent::Focused(true)))
                && dialog.raise_modal()
                && input
            {
                return true;
            }
        }
        false
    }

    /// A window shares its document with others: it needs the document
    /// to draw or to take input, and the others need redrawing after.
    fn share_document(&mut self, i: usize, event: &WindowEvent) {
        let shared = self.windows[i].1.group != 0;
        if shared {
            self.take_doc(i);
            if matches!(
                event,
                WindowEvent::KeyboardInput { .. }
                    | WindowEvent::MouseInput { .. }
                    | WindowEvent::Ime(_)
            ) {
                self.redraw_group(i);
            }
        }
    }

    fn focus_changed(&mut self, id: WindowId, i: usize, f: bool) {
        if f {
            self.front = Some(id);
            self.sync_menus();
        }
        let w = &mut self.windows[i].1;
        if f && w.st.native.dialogs
            && let Some((_, d)) = w.st.dialogs.last_mut()
            && d.modeless
        {
            d.inactive = true;
            w.st.dialog_mouse = false;
        }
        w.focused = f;
        // A menu closes when the window really loses focus. On
        // Linux the window reports a loss and a gain around every
        // mouse press, so a menu was closed just before the click
        // on its item arrived and the item did nothing. There, a
        // loss with the pointer still inside the window is not one.
        let (px, py) = w.cursor;
        let blip = cfg!(target_os = "linux") && w.st.point_in_window(px, py);
        if !f && !blip {
            w.st.view.end_composing();
            w.st.menu = None;
            w.st.palette.title_press = None;
            w.st.palette.resize_grab = None;
        }
        w.window.request_redraw();
    }

    fn dropped_file(&mut self, el: &ActiveEventLoop, id: WindowId, path: std::path::PathBuf) {
        // A picture dropped on a window goes in at the insertion
        // point; a document opens.
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase());
        if matches!(
            ext.as_deref(),
            Some("png" | "jpg" | "jpeg" | "gif" | "tif" | "tiff" | "bmp" | "webp")
        ) {
            self.insert_picture_file(id, &path);
        } else {
            self.open_files(el, &[path]);
        }
    }

    /// Text being composed by an input method, shown at the insertion
    /// point.
    fn preedit(&mut self, i: usize, text: &str) {
        self.ensure_fonts();
        let w = &mut self.windows[i].1;
        // Only the document renders inline preedit. Quill's
        // fields leave the composition display to the input method.
        if w.st.text_target() == TextTarget::Document
            && let Some(fonts) = self.fonts.as_mut()
        {
            w.st.view.set_composing(text, fonts);
        } else {
            w.st.view.end_composing();
        }
        w.window.request_redraw();
    }

    fn mouse_input(
        &mut self,
        el: &ActiveEventLoop,
        id: WindowId,
        i: usize,
        state: ElementState,
        button: MouseButton,
    ) {
        // On the Mac, Control-click on a link opens it. Anywhere
        // else it is a right-click, and a real right-click always is.
        let control_click = cfg!(target_os = "macos")
            && button == MouseButton::Left
            && self.windows[i].1.mods.control_key();
        // Control on a picture's handle crops, on any system. The
        // release goes with the press, whatever is held by then.
        let w = &mut self.windows[i].1;
        w.st.view.crop_held = w.mods.control_key();
        let (dx, dy) = w.st.document_point(w.cursor.0, w.cursor.1);
        let crop = button == MouseButton::Left
            && (w.st.view.picture_dragging()
                || (w.st.view.crop_held && w.st.view.picture_cursor(dx, dy).is_some()));
        if !crop && control_click && state == ElementState::Pressed && self.ask_to_open_link(id) {
            return;
        }
        let was_resizing = self.windows[i].1.st.review.resize.is_some();
        self.mouse_button(
            el,
            id,
            state,
            button == MouseButton::Right
                || (!crop && cfg!(target_os = "macos") && self.windows[i].1.mods.control_key()),
        );
        // A divider drag changes no command state. Native menu work
        // here stalls the first frame of the drag and the release.
        if !was_resizing
            && self
                .index(id)
                .is_none_or(|i| self.windows[i].1.st.review.resize.is_none())
        {
            self.sync_menus();
        }
    }

    fn wheel(&mut self, i: usize, delta: MouseScrollDelta, phase: TouchPhase) {
        let w = &mut self.windows[i].1;
        let dy = match delta {
            MouseScrollDelta::LineDelta(_, y) => -y * quill_widgets::menu::WHEEL_NOTCH,
            MouseScrollDelta::PixelDelta(p) => -(p.y / w.window.scale_factor()) as f32,
        };
        if w.mods.super_key() && w.st.dialogs.is_empty() && w.st.menu.is_none() {
            // ⌘-scroll zooms: a tenth bigger for each click of a
            // wheel scrolled up.
            let line = matches!(delta, MouseScrollDelta::LineDelta(..));
            let save = line || phase == TouchPhase::Ended;
            w.st.zoom_by(
                1.1f64.powf(-dy as f64 / f64::from(quill_widgets::menu::WHEEL_NOTCH)),
                save,
            );
        } else {
            let dx = match delta {
                MouseScrollDelta::LineDelta(x, _) => -x * quill_widgets::menu::WHEEL_NOTCH,
                MouseScrollDelta::PixelDelta(p) => -(p.x / w.window.scale_factor()) as f32,
            };
            if w.mods.shift_key() && dx.abs() < 0.01 {
                w.st.wheel_horizontal(dy);
            } else {
                w.st.wheel_horizontal(dx);
                w.st.wheel(dy);
            }
        }
        w.window.request_redraw();
    }

    fn pinch(&mut self, i: usize, delta: f64, phase: TouchPhase) {
        let w = &mut self.windows[i].1;
        if w.st.dialogs.is_empty() && w.st.menu.is_none() {
            let save = matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled);
            w.st.zoom_by(1.0 + delta, save);
            w.window.request_redraw();
        }
    }
}

/// What `user_event` does for the longer kinds of user event.
impl App {
    fn print_progress(&mut self, window: WindowId, done: usize, total: usize) {
        if let Some(i) = self.index(window) {
            let w = &mut self.windows[i].1;
            w.st.main_view_mut().status = Some(format!("Creating PDF\u{2026} {done} of {total}"));
            w.window.request_redraw();
        }
    }

    fn print_finished(
        &mut self,
        window: WindowId,
        result: Result<(), String>,
        #[cfg(target_os = "macos")] native: bool,
    ) {
        #[cfg(target_os = "macos")]
        if native && self.native_print_window == Some(window) {
            self.native_print_window = None;
        }
        if let Some(i) = self.index(window) {
            let w = &mut self.windows[i].1;
            w.st.main_view_mut().status = None;
            w.window.request_redraw();
        }
        if let Err(e) = result {
            alert("The PDF job did not finish.", &e);
        }
    }

    /// The PDF for the system Print panel is ready: hand it over.
    #[cfg(target_os = "macos")]
    fn native_print_ready(
        &mut self,
        el: &ActiveEventLoop,
        window: WindowId,
        bytes: &[u8],
        title: &str,
        props: &quill_core::DocumentProps,
    ) {
        let result = if let Some(i) = self.index(window) {
            let w = &self.windows[i].1;
            crate::mac_print::print(
                &w.window,
                bytes,
                title,
                props,
                &w.print_settings,
                self.proxy.clone(),
            )
        } else {
            Err("The document window closed before printing.".into())
        };
        if let Err(error) = result {
            self.user_event(
                el,
                UserEvent::PrintFinished {
                    window,
                    result: Err(error),
                    native: true,
                },
            );
        }
    }

    /// A box or button of the Font Color popover.
    #[cfg(target_os = "macos")]
    fn tool_popover_press(&mut self, id: &'static str, choice: Option<(usize, bool, bool)>) {
        if let Some(i) = self
            .windows
            .iter()
            .position(|(_, w)| w.st.toolbar.color_palette.is_some())
        {
            let w = &mut self.windows[i].1;
            // The system color panel dismisses a transient popover. Drop
            // the old one before opening the panel so it cannot dismiss
            // the new palette when the color editor returns.
            if matches!(id, "new_color" | "edit_color") {
                w.tool_popover = None;
            }
            w.st.tool_palette_press(id, choice.map(|(_, double, _)| double));
            w.window.request_redraw();
        }
    }

    /// A control in a native Windows dialog changed or was pressed.
    #[cfg(windows)]
    fn windows_dialog(&mut self, el: &ActiveEventLoop, panel: usize, id: &'static str) {
        let window = self.dialog_window(panel);
        if let Some((_, w)) = self
            .windows
            .iter_mut()
            .find(|(_, w)| w.dialog.as_ref().is_some_and(|d| d.panel_id() == panel))
            && let (Some(native), Some((_, dialog))) = (&w.dialog, w.st.dialogs.last_mut())
        {
            // A box or button of the color palette is not an item of
            // the dialog.
            let popped = if dialog.popout.is_some() {
                quill_widgets::palette::pop_outcome(id, false)
            } else {
                None
            };
            let outcome = if let Some(outcome) = popped {
                outcome
            } else {
                native.apply_to_model(dialog, id);
                quill_widgets::win_dialog::NativeDialog::outcome(dialog, id)
            };
            let clip = self.clipboard.get_or_insert_with(Clipboard::new);
            w.st.dialog_outcome(outcome, clip);
            w.window.request_redraw();
        }
        if let Some(window) = window {
            self.handle_effect(el, window, Effect::None);
        }
    }

    #[cfg(windows)]
    fn windows_popout_closed(&mut self, panel: usize) {
        if let Some((_, w)) = self
            .windows
            .iter_mut()
            .find(|(_, w)| w.dialog.as_ref().is_some_and(|d| d.panel_id() == panel))
            && let Some((_, dialog)) = w.st.dialogs.last_mut()
        {
            dialog.popout = None;
            w.st.color_pop = None;
            w.window.request_redraw();
        }
    }
}

/// Quill's icon (assets/quill-64.png) for window title bars and task bars.
#[cfg(not(target_os = "macos"))]
pub(super) fn window_icon() -> Option<winit::window::Icon> {
    #[cfg(windows)]
    if option_env!("QUILL_WINDOWS_DEBUG_ICON").is_some() {
        use winit::platform::windows::IconExtWindows;
        if let Ok(icon) = winit::window::Icon::from_resource(1, None) {
            return Some(icon);
        }
    }
    let png = include_bytes!("../../../../assets/quill-64.png");
    let (w, h, rgba) = quill_base::image::decode_rgba(png, quill_core::ImageFormat::Png)?;
    winit::window::Icon::from_rgba(rgba, w, h).ok()
}
