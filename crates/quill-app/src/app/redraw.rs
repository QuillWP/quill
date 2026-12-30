//! Drawing a window and putting the picture on screen.

#[cfg(any(target_os = "macos", windows))]
use super::doc_windows::DocWindow;
use super::doc_windows::WindowContext;
use super::{App, ui_scale};
use quill_base::canvas::Canvas;
#[cfg(target_os = "macos")]
use quill_widgets::chrome::BAR;
use std::num::NonZeroU32;
use winit::window::WindowId;

impl App {
    pub(super) fn redraw(&mut self, id: WindowId) {
        quill_base::ev_all!("redraw");
        self.sync_appearance();
        let mut titles = Vec::new();
        let Some(WindowContext {
            window: w,
            env,
            fonts,
            cache,
            #[cfg(any(target_os = "linux", windows))]
            proxy,
            ..
        }) = self.window_context(id, &mut titles)
        else {
            return;
        };
        // VoiceOver moved the caret in the text mirror: move Quill's to
        // match and bring it into view, before this frame is drawn.
        #[cfg(target_os = "macos")]
        follow_text_mirror(w);
        #[cfg(target_os = "macos")]
        sync_native_dialog(w);
        #[cfg(windows)]
        sync_native_dialog(w, proxy);
        #[cfg(target_os = "linux")]
        super::linux_dialogs::sync(
            w,
            proxy,
            &mut quill_base::canvas::Label {
                fonts: &mut *fonts,
                cache: &mut *cache,
            },
        );
        let size = w.window.inner_size();
        let (Some(pw), Some(ph)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return;
        };
        if w.surface.resize(pw, ph).is_err() {
            return;
        }
        let Ok(mut buffer) = w.surface.buffer_mut() else {
            return;
        };
        let scale = w.window.scale_factor() as f32;
        w.st.ui = ui_scale(scale);
        let mut c = Canvas::new(&mut buffer, size.width, size.height, scale);
        w.st.paint(&mut c, fonts, cache, &env, w.focused);
        if buffer.present().is_err() {
            return;
        }
        // Parsing alone is not enough to trust a recovered document: layout
        // and drawing also consume its contents. Only now may it return to
        // the automatic recovery queue.
        if let Some(opening) = w.recovery_opening.as_ref() {
            match crate::recovery::finish(opening) {
                Ok(path) => {
                    w.recovery = Some(path);
                    w.recovery_opening = None;
                }
                Err(e) => eprintln!("quill: {e}"),
            }
        }
        // An input method shows its choices by the insertion point.
        if w.focused
            && let Some(area) = w.st.ime_cursor_area()
        {
            w.window.set_ime_cursor_area(
                winit::dpi::LogicalPosition::new(area.x, area.y),
                winit::dpi::LogicalSize::new(area.w, area.h),
            );
        }
        // The page's screen reader has only the name of what is typed in.
        #[cfg(target_os = "wasi")]
        if w.focused {
            let is_text = w.st.text_target() == super::input::TextTarget::Document;
            let label = w.st.view.field_label().filter(|_| is_text);
            quill_web_host::typing_in(&label.unwrap_or_default());
        }
        #[cfg(target_os = "macos")]
        sync_scrollbars(w);
        #[cfg(target_os = "macos")]
        if let Some(mirror) = &mut w.text_mirror {
            mirror.sync(w.st.main_view(), w.st.view_zoom());
        }
    }
}

/// VoiceOver moved the caret in the text mirror: move Quill's to
/// match and bring it into view, before the next frame is drawn.
#[cfg(target_os = "macos")]
fn follow_text_mirror(w: &mut DocWindow) {
    if let Some(sel) = w
        .text_mirror
        .as_ref()
        .and_then(|mirror| mirror.take_request(w.st.main_view()))
    {
        let view = w.st.main_view_mut();
        view.set_selection(sel);
        view.scroll_to_caret();
    }
}

/// Shows, rebuilds or closes the window's native dialog to match the
/// dialog on top of Quill's own stack.
#[cfg(target_os = "macos")]
fn sync_native_dialog(w: &mut DocWindow) {
    let depth = w.st.dialogs.len();
    let top = w.st.dialogs.last().map(|(_, d)| d);
    let keep = match (&w.dialog, top) {
        (Some(native), Some(dialog)) => native.matches(depth, dialog),
        _ => false,
    };
    let keep = keep
        || match (&mut w.dialog, top) {
            (Some(native), Some(dialog)) => native.resize_find(depth, dialog),
            _ => false,
        };
    if !keep {
        // A window rebuilt in place stays where the person put it.
        let top_left = match (&w.dialog, top) {
            (Some(native), Some(dialog)) => native.top_left_for(dialog),
            _ => None,
        };
        w.dialog = None;
        if let Some(dialog) = top {
            w.dialog =
                quill_widgets::mac_dialog::NativeDialog::show(&w.window, depth, dialog, top_left);
        }
    }
    if let (Some(native), Some(dialog)) = (&mut w.dialog, top) {
        native.sync_from_model(dialog);
    }
    // A press outside the color pop-out put it away: forget it.
    if let Some(native) = &mut w.dialog
        && native.popover_dismissed()
    {
        if let Some((_, d)) = w.st.dialogs.last_mut() {
            d.popout = None;
        }
        w.st.color_pop = None;
    }
    w.st.native.dialogs = w.dialog.is_some();
    w.sync_tool_popover();
}

/// Shows, rebuilds or closes the window's native dialog to match the
/// dialog on top of Quill's own stack.
#[cfg(windows)]
fn sync_native_dialog(
    w: &mut DocWindow,
    proxy: &winit::event_loop::EventLoopProxy<super::UserEvent>,
) {
    let depth = w.st.dialogs.len();
    let top = w.st.dialogs.last().map(|(_, d)| d);
    // A dialog opened over another leaves the first showing, held
    // until the one above is closed.
    if let (Some(native), Some(dialog)) = (&w.dialog, top)
        && depth > native.depth()
        && quill_widgets::win_dialog::supported(dialog)
        && let Some(lower) = w.dialog.take()
    {
        lower.hold();
        w.dialog_below.push(lower);
    }
    // Back to the one below: it is still there.
    if w.dialog
        .as_ref()
        .is_some_and(|native| native.depth() > depth)
    {
        w.dialog = None;
        if w.dialog_below.last().is_some_and(|b| b.same_level(depth)) {
            w.dialog = w.dialog_below.pop();
        }
    }
    w.dialog_below.retain(|b| b.depth() < depth);
    if let Some(native) = &w.dialog {
        native.release();
    } else if let Some(lower) = w.dialog_below.last() {
        lower.release();
    }
    if !matches!((&w.dialog, top), (Some(native), Some(dialog)) if native.matches(depth, dialog)) {
        // The same dialog showing another page (a Preferences tab)
        // keeps its window and swaps the controls in it.
        let reused = match (&mut w.dialog, top) {
            (Some(native), Some(dialog))
                if native.same_level(depth) && quill_widgets::win_dialog::supported(dialog) =>
            {
                native.rebuild(depth, dialog)
            }
            _ => false,
        };
        if !reused {
            w.dialog = None;
        }
    }
    if w.dialog.is_none()
        && let Some(dialog) = top
    {
        w.dialog = quill_widgets::win_dialog::NativeDialog::show(
            &w.window,
            depth,
            dialog,
            super::widget_events(proxy),
            w.dialog_below.last().map(|b| b.hwnd()),
        );
    }
    if let (Some(native), Some(dialog)) = (&mut w.dialog, top) {
        native.sync_from_model(dialog);
    }
    w.st.native.dialogs = w.dialog.is_some();
}

/// Brings the AppKit scroll bars into line with the document's scroll
/// positions.
#[cfg(target_os = "macos")]
fn sync_scrollbars(w: &mut DocWindow) {
    if let Some(scrollbars) = &w.scrollbars {
        // The scroll bars are AppKit views above everything Quill draws,
        // so they must be hidden while a drawn dialog covers the document.
        let hidden = w.st.dialogs.iter().any(|(_, dialog)| {
            !w.st.native.dialogs || !quill_widgets::mac_dialog::supported(dialog)
        });
        let max = w.st.main_view().max_scroll();
        let state = quill_widgets::mac_widgets::ScrollbarState {
            frame: w.st.vscroll,
            value: if max > 0.0 {
                w.st.main_view().scroll_y / max
            } else {
                0.0
            },
            proportion: if max > 0.0 {
                w.st.main_view().area.h / (w.st.main_view().area.h + max)
            } else {
                1.0
            },
            hidden,
            enabled: max > 0.0,
        };
        let other = if let Some(v) = w.st.pane_view() {
            let max = v.max_scroll();
            Some(quill_widgets::mac_widgets::ScrollbarState {
                frame: w.st.split.other_scrollbar,
                value: if max > 0.0 { v.scroll_y / max } else { 0.0 },
                proportion: v.area.h / (v.area.h + max).max(1.0),
                hidden,
                enabled: max > 0.0,
            })
        } else {
            w.st.split
                .panes
                .as_ref()
                .map(|split| quill_widgets::mac_widgets::ScrollbarState {
                    frame: w.st.split.other_scrollbar,
                    value: if max > 0.0 {
                        split.other_scroll / max
                    } else {
                        0.0
                    },
                    proportion: state.proportion,
                    hidden,
                    enabled: max > 0.0,
                })
        };
        let v = w.st.main_view();
        let max = v.max_scroll_x();
        let horizontal = quill_widgets::mac_widgets::ScrollbarState {
            frame: w.st.horizontal_bar(),
            value: if max > 0.0 { v.scroll_x / max } else { 0.0 },
            proportion: v.area.w / (v.area.w + max).max(1.0),
            hidden: hidden || max <= 0.0 || w.st.horizontal_bar().w < 3.0 * BAR,
            enabled: max > 0.0,
        };
        scrollbars.set_dark(w.st.dark);
        scrollbars.sync(state, other, horizontal, w.st.ui);
    }
}
