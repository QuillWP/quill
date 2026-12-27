//! Keeps the GTK windows for a document window's dialogs in step with them.

use super::doc_windows::DocWindow;
use super::{App, UserEvent};
use crate::format_dialogs;
use quill_base::canvas::Label;
use quill_view::docview::{Clipboard, Effect};
use quill_widgets::linux_dialog::{NativeDialog, POPOUT_CLOSED};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoopProxy};

/// Open, change and close GTK windows to match the open dialogs. Without
/// GTK (a native Wayland window) Quill draws them all.
pub(super) fn sync(w: &mut DocWindow, proxy: &EventLoopProxy<UserEvent>, label: &mut Label) {
    let Some(host) = w.window.gtk_window() else {
        return;
    };
    let dialogs = &w.st.dialogs;
    let had = !w.gtk_dialogs.is_empty();
    // One that cannot show what is now in its place goes, with those over it.
    let keep = w
        .gtk_dialogs
        .iter()
        .zip(dialogs)
        .take_while(|(native, (_, d))| native.can_show(d))
        .count();
    // The top one first: each belongs to the one under it.
    while w.gtk_dialogs.len() > keep {
        w.gtk_dialogs.pop();
    }
    for (native, (_, d)) in w.gtk_dialogs.iter_mut().zip(dialogs) {
        native.sync_from_model(d);
    }
    for (_, d) in &dialogs[keep..] {
        let parent = w.gtk_dialogs.last().map_or(host, |under| under.window());
        let native = NativeDialog::show(parent, d, super::widget_events(proxy));
        w.gtk_dialogs.push(native);
    }
    for (native, (which, _)) in w.gtk_dialogs.iter().zip(dialogs) {
        native.paint_drawn(&mut |id, r, c| format_dialogs::draw_custom(which, id, r, c, label));
    }
    w.st.native.dialogs = !w.gtk_dialogs.is_empty();
    if had && w.gtk_dialogs.is_empty() {
        w.window.focus_window();
    }
}

impl App {
    /// A control in a GTK dialog changed or was pressed.
    pub(super) fn linux_dialog(&mut self, el: &ActiveEventLoop, panel: usize, id: &'static str) {
        let Some((window, w)) = self
            .windows
            .iter_mut()
            .find(|(_, w)| w.gtk_dialogs.iter().any(|d| d.panel_id() == panel))
        else {
            return;
        };
        let window = *window;
        let Some(native) = w.gtk_dialogs.last().filter(|d| d.panel_id() == panel) else {
            // Another dialog opened over it before this arrived.
            for native in w.gtk_dialogs.iter().filter(|d| d.panel_id() == panel) {
                native.change_arrived();
            }
            return;
        };
        // A dialog may have closed or opened since the windows were last in
        // step, as after the first press of a double-click on OK. The change
        // was not meant for the one on top now.
        let in_step = w.st.dialogs.len() == w.gtk_dialogs.len();
        let top = w.st.dialogs.last_mut();
        let Some((_, dialog)) = top.filter(|(_, d)| in_step && native.can_show(d)) else {
            native.change_arrived();
            return;
        };
        dialog.inactive = false;
        if id == POPOUT_CLOSED {
            native.change_arrived();
            dialog.popout = None;
            w.st.color_pop = None;
            w.window.request_redraw();
            return;
        }
        // A box or button of the color palette is not an item of the dialog.
        let popped = dialog
            .popout
            .as_ref()
            .and_then(|_| quill_widgets::palette::pop_outcome(id, native.palette_double()));
        let outcome = if popped.is_some() {
            native.change_arrived();
            popped
        } else {
            native.apply_to_model(dialog, id)
        };
        if let Some(outcome) = outcome {
            let clip = self.clipboard.get_or_insert_with(Clipboard::new);
            w.st.dialog_outcome(outcome, clip);
        }
        w.window.request_redraw();
        // A button may leave work for the app (choose a dictionary).
        self.handle_effect(el, window, Effect::None);
    }

    /// Whether window `i` waits for a GTK dialog to be answered.
    pub(super) fn gtk_modal_open(&self, i: usize) -> bool {
        let w = &self.windows[i].1;
        !w.gtk_dialogs.is_empty() && w.st.modal_dialog_open()
    }

    /// While a GTK dialog must be answered first, a key or click in the
    /// document window behind it, or closing that window, brings the dialog
    /// forward instead. True when the event is used up. GTK holds back its
    /// own windows, but the document inside is winit's.
    pub(super) fn gtk_modal_swallows(&self, i: usize, event: &WindowEvent) -> bool {
        if !self.gtk_modal_open(i) {
            return false;
        }
        match event {
            WindowEvent::MouseInput { .. } | WindowEvent::CloseRequested => {
                if let Some(top) = self.windows[i].1.gtk_dialogs.last() {
                    top.raise();
                }
            }
            WindowEvent::KeyboardInput { .. }
            | WindowEvent::Ime(_)
            | WindowEvent::MouseWheel { .. }
            | WindowEvent::DroppedFile(_) => {}
            _ => return false,
        }
        true
    }
}
