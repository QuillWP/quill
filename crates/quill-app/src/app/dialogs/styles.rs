//! The paragraph style editor and list, the character styles, and the
//! Character and Paragraph dialogs the style editor opens over itself.

use crate::app::WinState;
use crate::dialog::Outcome;
use crate::format_dialogs;
use crate::format_dialogs::Which;
use crate::styles_palette::{Entry, Tab};

impl WinState {
    /// The paragraph style editor, from Paragraph Styles or the Style Sheets
    /// palette.
    pub(super) fn style_outcome(&mut self, o: &Outcome) {
        // The manual formatting's color box pops out the palette, as in
        // Format > Character.
        if matches!(o, Outcome::Button("color")) {
            self.toggle_color_popout("color");
            return;
        }
        if self.color_popout_outcome(o) {
            if let Some((Which::Style(st), d)) = self.dialogs.last_mut() {
                crate::style_dialog::manual_edited(st, d, &self.view);
            }
            return;
        }
        let Some((Which::Style(st), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Apply => {
                crate::style_dialog::apply(st, d, &mut self.view);
            }
            // The last Character Style choice makes a new one.
            Outcome::Changed("character_style")
                if d.selected("character_style") == st.style_ids.len() =>
            {
                let at = st.style_ids.iter().position(|&id| id == st.character);
                d.set_selected("character_style", at.unwrap_or(0));
                let editor =
                    crate::character_style_dialog::editor(&self.view, &self.font_families, None);
                self.dialogs.push((Which::CharacterStyleEdit(None), editor));
            }
            Outcome::Button("numbering") => {
                let (dialog, choices) =
                    crate::list_dialog::style_picker(&self.view, st.pap.list, st.numbering);
                self.dialogs.push((Which::StyleNumbering(choices), dialog));
            }
            Outcome::Button("paragraph") => {
                let base = st.pap.clone();
                let mut editor = format_dialogs::paragraph_properties(&base);
                editor.title = format!("Paragraph Style: {}", d.field_text("name"));
                editor.items.retain(|item| {
                    !matches!(item.id, "apply" | "dropcap" | "tabs" | "border" | "frame")
                });
                self.dialogs.push((Which::StyleParagraph(base), editor));
            }
            _ => self.form_outcome(o),
        }
    }

    pub(super) fn style_numbering_outcome(&mut self, o: &Outcome) {
        let Some((Which::StyleNumbering(choices), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Ok => {
                let choice = crate::list_dialog::read_style_picker(d, choices);
                self.dialogs.pop();
                if let Some((Which::Style(st), parent)) = self.dialogs.last_mut() {
                    st.numbering = choice;
                    crate::style_dialog::update_description(st, parent, &self.view);
                }
            }
            Outcome::Changed(id) => crate::list_dialog::style_picker_changed(d, choices, id),
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }

    /// The Paragraph dialog over the style editor.
    pub(super) fn style_paragraph_outcome(&mut self, o: &Outcome) {
        let Some((Which::StyleParagraph(base), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Ok => {
                let Some(pap) = format_dialogs::read_paragraph(d, base) else {
                    return;
                };
                self.dialogs.pop();
                if let Some((Which::Style(st), parent)) = self.dialogs.last_mut() {
                    st.pap = pap;
                    crate::style_dialog::update_description(st, parent, &self.view);
                }
            }
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }

    /// Edit Character Style, from the Character Styles list, the style
    /// editor or the Style Sheets palette.
    pub(super) fn character_style_edit_outcome(&mut self, o: &Outcome) {
        if self.color_popout_outcome(o) {
            return;
        }
        let Some((Which::CharacterStyleEdit(id), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Button("color") => self.toggle_color_popout("color"),
            Outcome::Button("color_clear") => {
                d.set_label("color_hex", "");
                d.popout = None;
                self.color_pop = None;
            }
            Outcome::Ok => {
                let id = *id;
                let n = self.dialogs.len();
                let (rest, last) = self.dialogs.split_at_mut(n - 1);
                // Opened from the Style Sheets palette there is no list
                // underneath; a stand-in takes the list's refresh.
                let mut stand_in;
                let list = match rest.last_mut() {
                    Some((Which::CharacterStyles, list)) => list,
                    _ => {
                        stand_in = crate::character_style_dialog::dialog(&self.view);
                        &mut stand_in
                    }
                };
                match crate::character_style_dialog::finish_editor(
                    &last[0].1,
                    list,
                    &mut self.view,
                    id,
                ) {
                    Ok(saved) => {
                        self.close_color_dialog();
                        self.refresh_style_list(Some(Entry::Character(saved)));
                        // Back in the Style dialog, which now lists the new
                        // style and links the style to it.
                        if let Some((Which::Style(st), style)) = self.dialogs.last_mut() {
                            crate::style_dialog::character_saved(st, style, &self.view, saved);
                        }
                    }
                    Err(why) => self.alert(why, format_dialogs::Alert::Info),
                }
            }
            Outcome::Changed(id) => format_dialogs::character_changed(d, id),
            Outcome::Cancel => self.close_color_dialog(),
            _ => {}
        }
    }

    /// Format > Paragraph Styles: the list of styles.
    pub(super) fn paragraph_styles_outcome(&mut self, o: &Outcome) {
        let Some((Which::ParagraphStyles(st), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Apply => {
                crate::style_dialog::list_button(st, d, &mut self.view, "apply");
            }
            Outcome::Button(id @ ("new" | "edit")) => {
                let chosen = crate::style_dialog::list_selected(st, d);
                let new_kind = st.tab;
                if id == "edit" && !crate::styles_palette::can_edit(chosen) {
                    return;
                }
                match (id, chosen) {
                    ("edit", Some(Entry::Character(style))) => {
                        self.open_character_editor(Some(style))
                    }
                    ("edit", Some(Entry::Paragraph(style))) => self.open_style_editor(Some(style)),
                    ("new", _) if new_kind == Tab::Character => self.open_character_editor(None),
                    _ => self.open_style_editor(None),
                }
            }
            Outcome::Button(id @ ("apply" | "remove" | "update" | "duplicate" | "clear")) => {
                crate::style_dialog::list_button(st, d, &mut self.view, id);
            }
            Outcome::Button("delete") => match crate::style_dialog::list_selected(st, d) {
                Some(Entry::Paragraph(style)) => self.delete_style_asking(style),
                Some(Entry::Character(style))
                    if crate::character_style_dialog::delete(&mut self.view, style) =>
                {
                    self.refresh_style_list(None);
                }
                _ => {}
            },
            _ => self.form_outcome(o),
        }
    }

    /// The list of character styles.
    pub(super) fn character_styles_outcome(&mut self, o: &Outcome) {
        let Some((_, d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Apply => crate::character_style_dialog::button(d, &mut self.view, "apply"),
            Outcome::Button(id @ ("new" | "edit")) => {
                let style = crate::character_style_dialog::selected_style(d);
                let edit = (id == "edit" && style != 0).then_some(style);
                if id == "edit" && edit.is_none() {
                    return;
                }
                self.open_character_editor(edit);
            }
            Outcome::Button(id) => crate::character_style_dialog::button(d, &mut self.view, id),
            _ => self.form_outcome(o),
        }
    }
}
