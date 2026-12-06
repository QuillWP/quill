//! Word Count, Footnote, Change Case, lists and numbering, Show Clipboard
//! and Review Changes.

use crate::app::WinState;
use crate::dialog::Outcome;
use crate::format_dialogs;
use crate::format_dialogs::Which;

impl WinState {
    /// The counts and which of them are shown.
    pub(super) fn word_count_outcome(&mut self, o: &Outcome) {
        let Some((Which::WordCount(counts, checks), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Changed(_) => {
                *checks = crate::tool_dialogs::count_checks(d);
                crate::tool_dialogs::update_count_labels(d, counts, *checks);
            }
            Outcome::Cancel | Outcome::Ok => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }

    pub(super) fn footnote_outcome(&mut self, o: &Outcome) {
        let Some((_, d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Changed(id) => crate::tool_dialogs::footnote_changed(d, id),
            Outcome::Ok => {
                let mark = crate::tool_dialogs::footnote_mark(d);
                self.dialogs.pop();
                self.close_pane();
                let id = self.view.insert_footnote(mark);
                self.open_note(id);
            }
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }

    pub(super) fn change_case_outcome(&mut self, o: &Outcome) {
        let Some((_, d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Ok => {
                let case = crate::tool_dialogs::chosen_case(d);
                self.dialogs.pop();
                self.view.change_case(case);
            }
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }

    /// Bullets and Numbering: the gallery of list looks.
    pub(super) fn lists_outcome(&mut self, o: &Outcome) {
        let Some((Which::Lists(st), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Ok | Outcome::Button("ok") => {
                let choice = crate::list_dialog::read(d, st);
                self.dialogs.pop();
                self.view.apply_list_look(choice);
            }
            Outcome::Clicked("gallery", x, y, _) => crate::list_dialog::clicked(st, x, y),
            Outcome::Changed(id) => crate::list_dialog::tab_changed(d, st, id),
            // Customize takes the gallery's place, as in Word.
            Outcome::Button("customize") => {
                if let Some((editor, st)) = crate::list_dialog::customize(&self.view) {
                    self.dialogs.pop();
                    self.dialogs.push((Which::CustomizeList(st), editor));
                }
            }
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }

    pub(super) fn customize_list_outcome(&mut self, o: &Outcome) {
        let Some((Which::CustomizeList(st), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Ok => {
                let (mut def, from) = crate::list_dialog::read_customize(d, st);
                let list = st.list;
                for level in &mut def.levels {
                    if level.chp.mask & 1 != 0
                        && let Some(name) = st.fonts.get(level.chp.props.font as usize)
                    {
                        level.chp.props.font = self.view.doc.font_id(name);
                    }
                }
                self.dialogs.pop();
                self.view.set_list_definition_here(list, def, from);
            }
            Outcome::Changed(id) => crate::list_dialog::customize_changed(d, st, id),
            Outcome::Button("label_font") => {
                let pending = crate::list_dialog::label_font_view(st, self.view.current_chp());
                let base = pending.current_chp();
                let (mut editor, _) = format_dialogs::character(&pending, &self.font_families);
                editor.title = "List Label Font".into();
                editor.items.retain(|item| item.id != "apply");
                self.dialogs.push((Which::ListLabelFont(base), editor));
            }
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }

    pub(super) fn list_label_font_outcome(&mut self, o: &Outcome) {
        use quill_core::character_styles::CharacterFormat;

        if self.color_popout_outcome(o) {
            return;
        }
        let Some((Which::ListLabelFont(base), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Button("color") => self.toggle_color_popout("color"),
            Outcome::Ok => {
                let base = *base;
                let Some((Which::CustomizeList(st), _)) = self.dialog_below() else {
                    return;
                };
                let mut pending = crate::list_dialog::label_font_view(st, base);
                let Some((_, d)) = self.dialogs.last() else {
                    return;
                };
                let Some(props) = format_dialogs::read_character(d, &base, &mut pending) else {
                    return;
                };
                self.close_color_dialog();
                if let Some((Which::CustomizeList(st), dialog)) = self.dialogs.last_mut() {
                    let format = &mut st.def.levels[st.level].chp;
                    let changed = CharacterFormat::difference(base, props);
                    let mut own = format.props;
                    CharacterFormat::copy_fields(&mut own, props, changed);
                    *format = CharacterFormat::new(own, format.mask | changed);
                    st.fonts = pending.doc.fonts;
                    crate::list_dialog::refresh_customize_preview(dialog, st);
                }
            }
            Outcome::Changed(id) => format_dialogs::character_changed(d, id),
            Outcome::Cancel => self.close_color_dialog(),
            _ => {}
        }
    }

    pub(super) fn set_numbering_value_outcome(&mut self, o: &Outcome) {
        let Some((_, d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Ok => {
                if let Ok(value) = crate::tool_dialogs::read_numbering_value(d) {
                    self.dialogs.pop();
                    match value {
                        Some(v) => self.view.restart_numbering_here(Some(v)),
                        None => self.view.continue_numbering_here(),
                    }
                }
            }
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }

    pub(super) fn renumber_outcome(&mut self, o: &Outcome) {
        let Some((_, d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Ok => {
                if let Some(opts) = crate::tool_dialogs::read_renumber(d) {
                    self.dialogs.pop();
                    self.view.renumber(&opts);
                }
            }
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }

    /// Show Clipboard, which only closes.
    pub(super) fn clipboard_outcome(&mut self, o: &Outcome) {
        if *o == Outcome::Cancel {
            self.dialogs.pop();
        }
    }

    /// Review Changes: step through the tracked changes and accept or
    /// reject them.
    pub(super) fn review_changes_outcome(&mut self, o: &Outcome) {
        let note = match *o {
            Outcome::Cancel => {
                self.dialogs.pop();
                return;
            }
            Outcome::Ok | Outcome::Button("next") => (!self.view.go_to_change(false))
                .then_some("There are no more changes after this point."),
            Outcome::Button("previous") => (!self.view.go_to_change(true))
                .then_some("There are no more changes before this point."),
            Outcome::Button("accept") => {
                self.view.resolve_change(true);
                None
            }
            Outcome::Button("reject") => {
                self.view.resolve_change(false);
                None
            }
            Outcome::Button("acceptall") => {
                self.view.resolve_all(true);
                None
            }
            Outcome::Button("rejectall") => {
                self.view.resolve_all(false);
                None
            }
            _ => None,
        };
        if let Some((_, d)) = self.dialogs.last_mut() {
            crate::review_dialog::update(d, &self.view, note);
        }
    }
}
