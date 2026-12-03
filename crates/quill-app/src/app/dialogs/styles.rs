//! The paragraph style editor and list, the character styles, and the
//! Character and Paragraph dialogs the style editor opens over itself.

use crate::app::WinState;
use crate::dialog::Outcome;
use crate::format_dialogs;
use crate::format_dialogs::Which;

impl WinState {
    /// The paragraph style editor, from Paragraph Styles or the Style Sheets
    /// palette.
    pub(super) fn style_outcome(&mut self, o: &Outcome) {
        let Some((Which::Style(st), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Apply => {
                crate::style_dialog::apply(st, d, &mut self.view);
            }
            // The last Character Style choice makes a new one.
            Outcome::Changed("character_style")
                if d.selected("character_style") == self.view.doc.styles.characters.len() =>
            {
                d.set_selected("character_style", st.character.saturating_sub(1) as usize);
                let editor =
                    crate::character_style_dialog::editor(&self.view, &self.font_families, None);
                self.dialogs.push((Which::CharacterStyleEdit(None), editor));
            }
            Outcome::Button("character") => {
                let pending = crate::style_dialog::character_view(st);
                // The same Character dialog as Format > Character, so its
                // color uses the palette.
                let (mut editor, _) = format_dialogs::character(&pending, &self.font_families);
                editor.title = format!("Character: {}", d.field_text("name"));
                editor.items.retain(|item| item.id != "apply");
                let base = st.chp;
                self.dialogs.push((Which::StyleCharacter(base), editor));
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

    /// The Character dialog over the style editor: the style's manual
    /// character formatting. Its color box works as in Format > Character.
    pub(super) fn style_character_outcome(&mut self, o: &Outcome) {
        if self.color_popout_outcome(o) {
            return;
        }
        let Some((Which::StyleCharacter(base), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Button("color") => self.toggle_color_popout("color"),
            Outcome::Ok => {
                let base = *base;
                let Some((Which::Style(st), _)) = self.dialog_below() else {
                    return;
                };
                let mut pending = crate::style_dialog::character_view(st);
                let Some((_, d)) = self.dialogs.last() else {
                    return;
                };
                let Some(chp) = format_dialogs::read_character(d, &base, &mut pending) else {
                    return;
                };
                self.close_color_dialog();
                if let Some((Which::Style(st), parent)) = self.dialogs.last_mut() {
                    st.chp = chp;
                    st.fonts = pending.doc.fonts;
                    crate::style_dialog::update_description(st, parent, &self.view);
                }
            }
            Outcome::Changed(id) => format_dialogs::character_changed(d, id),
            Outcome::Cancel => self.close_color_dialog(),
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
                let style = crate::style_dialog::list_selected(st, d);
                if id == "edit" && style.is_none() {
                    return;
                }
                let style = if id == "edit" { style } else { None };
                self.open_style_editor(style);
            }
            Outcome::Button(id @ ("apply" | "remove" | "update" | "duplicate" | "clear")) => {
                crate::style_dialog::list_button(st, d, &mut self.view, id);
            }
            Outcome::Button("delete") => {
                if let Some(style) = crate::style_dialog::list_selected(st, d) {
                    self.delete_style_asking(style);
                }
            }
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
                let editor =
                    crate::character_style_dialog::editor(&self.view, &self.font_families, edit);
                self.dialogs.push((Which::CharacterStyleEdit(edit), editor));
            }
            Outcome::Button(id) => crate::character_style_dialog::button(d, &mut self.view, id),
            _ => self.form_outcome(o),
        }
    }
}
