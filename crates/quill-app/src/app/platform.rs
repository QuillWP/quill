//! macOS control callbacks translated into platform-neutral application state.

use super::{App, native_scroll_value};
use quill_view::docview::Clipboard;

impl App {
    pub(super) fn native_scroll(&mut self, sender: usize, part: usize, value: f64) {
        let Some((i, pane)) = self
            .windows
            .iter()
            .enumerate()
            .find_map(|(i, (_, w))| w.scrollbars.as_ref()?.owns(sender).map(|p| (i, p)))
        else {
            return;
        };
        if self.windows[i].1.group != 0 {
            self.take_doc(i);
            self.redraw_group(i);
        }
        let w = &mut self.windows[i].1;
        if w.st.modal_dialog_open() {
            return;
        }
        if pane == 2 {
            let v = w.st.main_view_mut();
            v.scroll_x = native_scroll_value(
                v.scroll_x,
                v.max_scroll_x(),
                (v.area.w - 24.0).max(16.0),
                part,
                value as f32,
            );
            w.window.request_redraw();
            return;
        }
        if pane != 0 && w.st.pane.is_some() {
            if let Some(v) = w.st.pane_view_mut() {
                let max = v.max_scroll();
                let page = (v.area.h - 24.0).max(16.0);
                v.scroll_y = native_scroll_value(v.scroll_y, max, page, part, value as f32);
            }
            w.window.request_redraw();
            return;
        }
        let max = w.st.main_view().max_scroll();
        let page = (w.st.main_view().area.h - 24.0).max(16.0);
        let current = if pane == 0 {
            w.st.main_view().scroll_y
        } else {
            w.st.split
                .panes
                .as_ref()
                .map_or(0.0, |split| split.other_scroll)
        };
        let next = native_scroll_value(current, max, page, part, value as f32);
        if pane == 0 {
            w.st.main_view_mut().scroll_y = next;
        } else if let Some(split) = &mut w.st.split.panes {
            split.other_scroll = next;
        }
        w.window.request_redraw();
    }

    pub(super) fn native_dialog(
        &mut self,
        panel: usize,
        id: &'static str,
        choice: Option<(usize, bool, bool)>,
    ) {
        if let Some(preferences) = &mut self.preferences
            && preferences.owns(panel)
        {
            // Sizes that change how every window draws.
            let sizes = || quill_base::settings::with(|s| (s.interface_scale, s.ribbon_size));
            let old_sizes = sizes();
            let clip = self.clipboard.get_or_insert_with(Clipboard::new);
            preferences.action(id, choice, clip);
            if sizes() != old_sizes {
                for (_, w) in &self.windows {
                    w.window.request_redraw();
                }
            }
            self.sync_appearance();
            return;
        }
        let Some(i) = self.windows.iter().position(|(_, w)| {
            w.dialog
                .as_ref()
                .is_some_and(|dialog| dialog.panel_id() == panel)
        }) else {
            return;
        };
        let clip = self.clipboard.get_or_insert_with(Clipboard::new);
        // Sizes that change how every window draws, not only this one.
        let sizes = || quill_base::settings::with(|s| (s.interface_scale, s.ribbon_size));
        let old_sizes = sizes();
        let w = &mut self.windows[i].1;
        let Some(native) = w.dialog.as_ref() else {
            return;
        };
        let Some((_, dialog)) = w.st.dialogs.last_mut() else {
            return;
        };
        // A row chosen in a list, or a double-click on one.
        if let Some(outcome) =
            quill_widgets::mac_dialog::NativeDialog::list_outcome(dialog, id, choice)
        {
            native.apply_to_model(dialog, id, None);
            w.st.dialog_outcome(outcome, clip);
            w.window.request_redraw();
            return;
        }
        // A box or the button of the color pop-out, which are not items of
        // the dialog.
        if dialog.popout.is_some()
            && let Some(outcome) =
                quill_widgets::palette::pop_outcome(id, choice.is_some_and(|(_, double, _)| double))
        {
            w.st.dialog_outcome(outcome, clip);
            w.window.request_redraw();
            return;
        }
        dialog.inactive = false;
        native.apply_to_model(dialog, id, choice);
        let outcome = quill_widgets::mac_dialog::NativeDialog::outcome(dialog, id);
        w.st.dialog_outcome(outcome, clip);
        w.window.request_redraw();
        self.sync_appearance();
        if sizes() != old_sizes {
            for (j, (_, w)) in self.windows.iter().enumerate() {
                if j != i {
                    w.window.request_redraw();
                }
            }
        }
    }
}
