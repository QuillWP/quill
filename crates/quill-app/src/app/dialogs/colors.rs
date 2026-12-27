//! The color pop-out, the palette and its editor, and what changing or
//! deleting a color does to the dialogs that show it.

use super::Deleted;
use crate::app::WinState;
use crate::format_dialogs;
use crate::format_dialogs::Which;
use quill_widgets::dialog::{Dialog, Outcome};

impl WinState {
    /// Open or close the color palette beside color box `anchor`, for
    /// example the Character dialog's.
    pub(super) fn toggle_color_popout(&mut self, anchor: &'static str) {
        let Some((which, d)) = self.dialogs.last_mut() else {
            return;
        };
        if d.popout.take().is_some() {
            let same = self.color_pop.as_ref().is_some_and(|(a, _)| *a == anchor);
            self.color_pop = None;
            if same {
                return;
            }
        }
        let start = if let Which::Border(st) = which {
            crate::border_dialog::color_start(st, anchor)
        } else {
            let Some(rgb) = d.swatch_rgb(anchor) else {
                return;
            };
            Some(quill_core::props::Rgb(rgb))
        };
        let st = quill_widgets::palette::PaletteState::new(start, &self.view.doc);
        d.popout = Some(quill_widgets::palette::popout(&st, anchor));
        self.color_pop = Some((anchor, st));
    }

    /// Show the pop-out again after its state changed.
    fn refresh_color_popout(&mut self) {
        let (Some((_, d)), Some((anchor, st))) = (self.dialogs.last_mut(), &self.color_pop) else {
            return;
        };
        d.popout = Some(quill_widgets::palette::popout(st, anchor));
    }

    /// Show color `c` in the box `anchor` and the HTML code beside it.
    pub(in crate::app) fn show_chosen_color(
        &mut self,
        anchor: &'static str,
        c: quill_core::props::Rgb,
    ) {
        match self.dialogs.last_mut() {
            Some((Which::Border(st), d)) => crate::border_dialog::set_color(st, d, anchor, Some(c)),
            Some((_, d)) => {
                d.set_swatch(anchor, c.0);
                d.set_label(&format!("{anchor}_hex"), &quill_base::units::hex(c));
            }
            None => {}
        }
    }

    /// A box of the color pop-out was pressed: choose its color, or on a
    /// double-click edit it.
    fn color_popout_box(&mut self, id: &'static str, double: bool) {
        let Some((anchor, st)) = &mut self.color_pop else {
            return;
        };
        let anchor = *anchor;
        let Some(pick) = quill_widgets::palette::pop_swatch(st, id, double) else {
            return;
        };
        match pick {
            quill_widgets::palette::Pick::Chose(c) => {
                self.show_chosen_color(anchor, c);
                self.refresh_color_popout();
            }
            quill_widgets::palette::Pick::Edit(slot) => {
                let (start, target) = quill_widgets::palette::edit_of(st, Some(slot));
                self.open_color_editor(start, target);
            }
        }
    }

    /// The pop-out's Edit Color… button: edit the color chosen.
    fn color_popout_edit(&mut self) {
        let Some((_, st)) = &self.color_pop else {
            return;
        };
        let (start, target) = quill_widgets::palette::edit_of(st, None);
        self.open_color_editor(start, target);
    }

    /// Delete custom color `c`, chosen in any color palette. A color the
    /// document's text uses asks first whether that text keeps it or takes
    /// another, and Cancel changes nothing. Any other just leaves the palette.
    pub(in crate::app) fn delete_palette_color(
        &mut self,
        c: quill_core::props::Rgb,
        anchor: &'static str,
    ) -> Deleted {
        if !quill_widgets::palette::uses(&self.view.doc, c) {
            unsave_color(c);
            return Deleted::Gone;
        }
        if let Some((_, d)) = self.dialogs.last_mut() {
            d.popout = None;
        }
        self.color_pop = None;
        let message = format!(
            "Some text in this document is in color {}. Keep that text as it is, or \
             replace its color?",
            quill_base::units::hex(c)
        );
        let d = Dialog::alert(
            &message,
            &[("ok", "Keep"), ("choose", "Replace…"), ("cancel", "Cancel")],
        );
        self.dialogs.push((
            Which::Alert(format_dialogs::Alert::DeleteColor(c, anchor)),
            d,
        ));
        Deleted::Asked
    }

    /// The pop-out's Delete: the color chosen in its custom row.
    fn color_popout_delete(&mut self) {
        let Some((anchor, st)) = &self.color_pop else {
            return;
        };
        let anchor = *anchor;
        let Some(c) = quill_widgets::palette::deletable(st) else {
            return;
        };
        if self.delete_palette_color(c, anchor) == Deleted::Asked {
            return;
        }
        let Some((_, st)) = &mut self.color_pop else {
            return;
        };
        quill_widgets::palette::forget(st, c, &self.view.doc);
        let now = st.current;
        self.refresh_color_popout();
        // The box showed the color just deleted: it shows the one chosen now.
        if self
            .dialogs
            .last()
            .is_some_and(|(_, d)| d.swatch_rgb(anchor) == Some(c.0))
        {
            self.show_chosen_color(anchor, now);
        }
    }

    /// Delete color `c` from the palette; the text in it keeps it.
    pub(super) fn keep_color(&mut self, c: quill_core::props::Rgb, anchor: &'static str) {
        unsave_color(c);
        quill_widgets::palette::drop_edits_of(c);
        if !self.view.doc.palette_hidden.contains(&c) {
            self.view.doc.palette_hidden.push(c);
        }
        self.back_to_popout(anchor);
    }

    /// Delete color `old` the document uses: text in it takes `new`, as one
    /// step to undo, and the dialog shows `new` where it showed `old`.
    pub(super) fn delete_color(
        &mut self,
        old: quill_core::props::Rgb,
        new: quill_core::props::Rgb,
        anchor: &'static str,
    ) {
        unsave_color(old);
        self.view.replace_color(old, new, "Delete Color");
        self.color_changed_everywhere(old, new);
        self.back_to_popout(anchor);
    }

    /// Back to a dialog's pop-out, without the deleted color.
    fn back_to_popout(&mut self, anchor: &'static str) {
        if matches!(
            self.dialogs.last(),
            Some((
                Which::Preferences { .. }
                    | Which::Border(_)
                    | Which::PageBorders(_)
                    | Which::Character(_)
                    | Which::Style(_)
                    | Which::CharacterStyleEdit(_)
                    | Which::Hyperlink(_),
                _
            ))
        ) {
            self.toggle_color_popout(anchor);
        }
    }

    pub(super) fn open_replacement_color(&mut self, old: quill_core::Rgb, anchor: &'static str) {
        let d = quill_widgets::palette::replacement_dialog(&self.view.doc, old);
        self.dialogs.push((Which::ReplaceColor { old, anchor }, d));
        self.show_replacement_color(quill_core::Rgb::BLACK);
    }

    fn show_replacement_color(&mut self, color: quill_core::Rgb) {
        if let Some((Which::ReplaceColor { old, .. }, d)) = self.dialogs.last_mut() {
            d.set_swatch("replacement", color.0);
            d.set_label("replacement_hex", &quill_base::units::hex(color));
            d.enable("ok", *old != color);
        }
    }

    pub(super) fn replacement_color_outcome(&mut self, o: &Outcome) {
        let Some((Which::ReplaceColor { old, anchor }, d)) = self.dialogs.last() else {
            return;
        };
        let current = quill_core::Rgb(d.swatch_rgb("replacement").unwrap_or(0));
        match *o {
            Outcome::Button("new_color" | "replacement") => {
                self.edit_color(current, quill_widgets::palette::Target::Replacement);
            }
            Outcome::Button(id) => {
                if let Some(rgb) = d.swatch_rgb(id) {
                    self.show_replacement_color(quill_core::Rgb(rgb));
                }
            }
            Outcome::Ok if current != *old => {
                let (old, anchor) = (*old, *anchor);
                self.dialogs.pop();
                self.delete_color(old, current, anchor);
            }
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }

    /// Color `old` became `new` in the document: what the open dialog
    /// compares against and shows follows.
    fn color_changed_everywhere(
        &mut self,
        old: quill_core::props::Rgb,
        new: quill_core::props::Rgb,
    ) {
        quill_widgets::palette::drop_edits_of(old);
        let Some((which, d)) = self.dialogs.last_mut() else {
            return;
        };
        match which {
            Which::Character(base) if base.color == old => base.color = new,
            Which::Style(st) if st.chp.color == old => st.chp.color = new,
            _ => {}
        }
        for anchor in ["color", "hover", "visited"] {
            if d.swatch_rgb(anchor) == Some(old.0) {
                d.set_swatch(anchor, new.0);
                d.set_label(&format!("{anchor}_hex"), &quill_base::units::hex(new));
            }
        }
    }

    /// Modify color `old` into `new` wherever it is used: in Preferences'
    /// saved colors, which belong to every document, or in this document.
    fn modify_color(&mut self, old: quill_core::props::Rgb, new: quill_core::props::Rgb) {
        if quill_widgets::palette::is_saved(old) {
            quill_base::settings::update(|s| {
                for (rgb, _) in &mut s.named_colors {
                    if *rgb == old.0 {
                        *rgb = new.0;
                    }
                }
            });
        } else if quill_widgets::palette::uses(&self.view.doc, old) {
            self.view.replace_color(old, new, "Change Color");
            self.color_changed_everywhere(old, new);
        }
    }

    fn open_color_editor(
        &mut self,
        start: quill_core::props::Rgb,
        target: quill_widgets::palette::Target,
    ) {
        if let Some((_, d)) = self.dialogs.last_mut() {
            d.popout = None;
        }
        self.edit_color(start, target);
    }

    /// Edit a color: the macOS Colors panel in a real window on the Mac,
    /// Quill's own Edit Color dialog elsewhere and in tests.
    pub(in crate::app) fn edit_color(
        &mut self,
        start: quill_core::props::Rgb,
        target: quill_widgets::palette::Target,
    ) {
        #[cfg(all(target_os = "macos", not(test)))]
        if self.native.on_screen {
            match quill_widgets::mac_color_panel::pick(start) {
                Some(color) => self.color_edited(target, color),
                // Cancelled: the palette that asked comes back as it was.
                None if std::mem::take(&mut self.toolbar.return_to_color) => {
                    self.reopen_tool_palette(None)
                }
                None => {}
            }
            return;
        }
        let (editor, es) = quill_widgets::palette::editor(start, target);
        self.dialogs.push((Which::EditColor(es), editor));
    }

    /// Edit Color's OK: the color goes back to whatever asked for it.
    pub(in crate::app) fn color_edited(
        &mut self,
        target: quill_widgets::palette::Target,
        color: quill_core::props::Rgb,
    ) {
        let back = std::mem::take(&mut self.toolbar.return_to_color);
        self.color_edited_to(target, color);
        // The Font Color palette comes back with the new color marked.
        if back {
            self.reopen_tool_palette(Some(color));
        }
    }

    fn color_edited_to(
        &mut self,
        target: quill_widgets::palette::Target,
        color: quill_core::props::Rgb,
    ) {
        if target == quill_widgets::palette::Target::Text {
            // A new color joins the saved ones, so it stays in the palette.
            quill_base::settings::update(|s| {
                if s.named_colors.len() < quill_base::settings::MAX_NAMED_COLORS
                    && !s.named_colors.iter().any(|(rgb, _)| *rgb == color.0)
                {
                    s.named_colors.push((color.0, String::new()));
                }
            });
            return;
        }
        if target == quill_widgets::palette::Target::Replacement {
            self.show_replacement_color(color);
            return;
        }
        // Modify: the color changes wherever it is used.
        let mut changed_in_text = false;
        if let quill_widgets::palette::Target::Replace(_, old) = target
            && old != color
        {
            changed_in_text = quill_widgets::palette::is_saved(old)
                || quill_widgets::palette::uses(&self.view.doc, old);
            self.modify_color(old, color);
        }
        let anchor = self.color_pop.take().map(|(a, _)| a);
        match self.dialogs.last_mut() {
            Some((Which::Border(st), d)) => {
                if let Some(anchor) = anchor {
                    crate::border_dialog::set_color(st, d, anchor, Some(color));
                }
            }
            // From the pop-out beside a color: it becomes the
            // dialog's, and is remembered if the dialog's OK is.
            Some((_, cd)) if cd.swatch_rgb("color").is_some() => {
                if !changed_in_text {
                    quill_widgets::palette::hold_edit(target, color);
                }
                cd.set_swatch("color", color.0);
                cd.set_label("color_hex", &quill_base::units::hex(color));
            }
            _ => {}
        }
    }

    /// The pop-out's own outcomes in a dialog with a color box: a box
    /// pressed, Edit… and Delete. True when `o` was one of them.
    pub(super) fn color_popout_outcome(&mut self, o: &Outcome) -> bool {
        match *o {
            Outcome::Swatch { id, double } => self.color_popout_box(id, double),
            Outcome::Button("edit") => self.color_popout_edit(),
            Outcome::Button("delete_color") => self.color_popout_delete(),
            _ => return false,
        }
        true
    }

    /// Close the front dialog, which has a color box: its pop-out closes
    /// and the colors edited from it are forgotten.
    pub(super) fn close_color_dialog(&mut self) {
        quill_widgets::palette::drop_edits();
        self.color_pop = None;
        self.dialogs.pop();
    }

    /// The editor for one color, from the palette or a pop-out.
    pub(super) fn edit_color_outcome(&mut self, o: &Outcome) {
        let Some((Which::EditColor(st), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Changed(id) => quill_widgets::palette::edit_changed(st, d, id),
            Outcome::Ok => {
                let (target, color) = (st.target, quill_widgets::palette::edit_color(d));
                self.dialogs.pop();
                self.color_edited(target, color);
            }
            Outcome::Cancel => {
                self.dialogs.pop();
                if std::mem::take(&mut self.toolbar.return_to_color) {
                    self.reopen_tool_palette(None);
                }
            }
            _ => {}
        }
    }

    /// Settings' editor for one saved color, a new one when the index is
    /// None.
    pub(super) fn saved_color_outcome(&mut self, o: &Outcome) {
        let Some((Which::SavedColor(index), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Changed("hex") => crate::prefs_dialog::update_saved_color_editor(d),
            #[cfg(all(target_os = "macos", not(test)))]
            Outcome::Button("pick_color") if self.native.on_screen => {
                let rgb = quill_core::props::Rgb(d.swatch_rgb("pick_color").unwrap_or(0));
                if let Some(color) = quill_widgets::mac_color_panel::pick(rgb) {
                    d.set_field("hex", &quill_base::units::hex(color));
                    crate::prefs_dialog::update_saved_color_editor(d);
                }
            }
            Outcome::Ok => {
                let Some(color) = quill_widgets::palette::parse_hex(&d.field_text("hex")) else {
                    return;
                };
                let index = *index;
                let name = d.field_text("name").trim().replace(['\r', '\n'], " ");
                self.dialogs.pop();
                if let Some((Which::Preferences { draft, .. }, parent)) = self.dialogs.last_mut() {
                    let entry = (color.0, name);
                    if let Some(row) = index {
                        if let Some(color) = draft.named_colors.get_mut(row) {
                            *color = entry;
                            crate::prefs_dialog::sync_colors(parent, draft, row);
                        }
                    } else if draft.named_colors.len() < quill_base::settings::MAX_NAMED_COLORS {
                        draft.named_colors.push(entry);
                        crate::prefs_dialog::sync_colors(
                            parent,
                            draft,
                            draft.named_colors.len() - 1,
                        );
                    }
                }
            }
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }
}

/// Take `c` out of the colors Preferences saves for every document.
fn unsave_color(c: quill_core::props::Rgb) {
    if quill_widgets::palette::is_saved(c) {
        quill_base::settings::update(|s| s.named_colors.retain(|(rgb, _)| *rgb != c.0));
    }
}
