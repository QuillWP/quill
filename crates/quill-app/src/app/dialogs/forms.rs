//! The dialogs that read their values and apply them through
//! `format_dialogs`: Format, Page Setup, Section, tables, Print, Paste
//! Special, Replace Missing Fonts and Settings. Each handles its own
//! buttons and passes the rest to `form_outcome`.

use crate::app::WinState;
use crate::build_info::app_text;
use crate::format_dialogs;
use crate::format_dialogs::Which;
use quill_view::docview::{Clipboard, DialogId, Effect};
use quill_widgets::dialog::Outcome;

impl WinState {
    /// OK, Apply, Cancel and changed values in a dialog that applies what
    /// it shows, and Use as Default.
    pub(super) fn form_outcome(&mut self, o: &Outcome) {
        let Some((which, d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Ok => {
                let next = match which {
                    Which::ReplaceFonts(st) => st.next_page(),
                    _ => None,
                };
                if format_dialogs::apply(which, d, &mut self.view) {
                    // The list under the style editor goes to the style saved.
                    let saved = match which {
                        Which::Style(st) => crate::style_dialog::editing(st),
                        _ => None,
                    };
                    self.dialogs.pop();
                    if let Some((d, st)) = next {
                        self.dialogs.push((Which::ReplaceFonts(st), d));
                    }
                    self.refresh_style_list(saved.map(crate::styles_palette::Entry::Paragraph));
                } else if let Some(m) = refusal_of(which, d) {
                    self.alert(&m, format_dialogs::Alert::Info);
                } else if matches!(which, Which::Document) {
                    // Say why OK did nothing, as the original does.
                    self.alert(
                        app_text!(
                            "",
                            " can't use these settings. Check that each measurement is a \
                         number, and that the margins leave at least half an inch for text."
                        ),
                        format_dialogs::Alert::Info,
                    );
                }
            }
            Outcome::Apply => {
                if format_dialogs::apply(which, d, &mut self.view) {
                    // Later changes compare against what is now applied.
                    match which {
                        Which::Character(base) => *base = self.view.current_chp(),
                        Which::Paragraph(base) => *base = self.view.current_pap().clone(),
                        _ => {}
                    }
                } else if let Some(m) = refusal_of(which, d) {
                    self.alert(&m, format_dialogs::Alert::Info);
                }
            }
            Outcome::Cancel => {
                quill_widgets::palette::drop_edits();
                match which {
                    Which::Style(st) => crate::style_dialog::discard_preview(st, &mut self.view),
                    Which::TableProperties(st) => st.discard_insert(&mut self.view),
                    _ => {}
                }
                self.dialogs.pop();
                // Apply's changes to the document were taken back; the list still refreshes.
                self.refresh_style_list(None);
            }
            Outcome::Changed(id) => format_dialogs::changed(which, d, &self.view, id),
            Outcome::Button("usedefault") => {
                if format_dialogs::use_as_default(which, d, &mut self.view) {
                    self.dialogs.pop();
                }
            }
            Outcome::Button(_) | Outcome::Clicked(..) | Outcome::Swatch { .. } | Outcome::None => {}
        }
    }

    /// Format > Character, with its color box.
    pub(super) fn character_outcome(&mut self, o: &Outcome) {
        if self.color_popout_outcome(o) {
            return;
        }
        match *o {
            Outcome::Button("color") => self.toggle_color_popout("color"),
            _ => self.form_outcome(o),
        }
    }

    /// Format > Paragraph, which opens Tabs, Drop Cap, Frame and Border.
    pub(super) fn paragraph_outcome(&mut self, o: &Outcome) {
        let next = match *o {
            Outcome::Button("tabs") => {
                let (d, which) = format_dialogs::tabs(&self.view, None);
                (which, d)
            }
            Outcome::Button("dropcap") => (
                Which::DropCap,
                crate::frame_dialog::drop_cap(&self.view, &self.font_names),
            ),
            Outcome::Button("frame") => (Which::Frame, crate::frame_dialog::frame(&self.view)),
            Outcome::Button("border") => {
                let (d, st) = crate::border_dialog::border(&self.view);
                (Which::Border(st), d)
            }
            _ => return self.form_outcome(o),
        };
        self.dialogs.push(next);
    }

    /// Format > Borders and Shading, for paragraphs or table cells, with color boxes
    /// for its lines and shading.
    pub(super) fn border_outcome(&mut self, o: &Outcome) {
        if self.color_popout_outcome(o) {
            return;
        }
        if *o == Outcome::Ok
            && let [
                ..,
                (Which::TableProperties(parent), _),
                (Which::Border(st), d),
            ] = self.dialogs.as_mut_slice()
        {
            if let Some(edit) = crate::border_dialog::read_edit(st, d) {
                if edit.changed() {
                    parent.border_edits.push(edit);
                }
                self.dialogs.pop();
            } else if let Some(message) = crate::border_dialog::refusal(st, d) {
                self.alert(&message, format_dialogs::Alert::Info);
            }
            return;
        }
        match *o {
            Outcome::Changed("applyto")
                if let [
                    ..,
                    (Which::TableProperties(parent), _),
                    (Which::Border(st), d),
                ] = self.dialogs.as_mut_slice() =>
            {
                let draft = parent.border_view(&self.view);
                crate::border_dialog::target_changed(st, d, draft.as_ref().unwrap_or(&self.view));
            }
            Outcome::Button(id @ ("line_color" | "shading_color")) => self.toggle_color_popout(id),
            Outcome::Button("shading_clear") => {
                if let Some((Which::Border(st), d)) = self.dialogs.last_mut() {
                    crate::border_dialog::set_color(st, d, "shading_color", None);
                    d.popout = None;
                }
                self.color_pop = None;
            }
            _ => self.form_outcome(o),
        }
    }

    pub(super) fn tabs_outcome(&mut self, o: &Outcome) {
        match *o {
            Outcome::Button(id) | Outcome::Changed(id) => {
                if let Some((which, d)) = self.dialogs.last_mut() {
                    format_dialogs::tabs_event(which, d, id);
                }
            }
            _ => self.form_outcome(o),
        }
    }

    pub(super) fn page_setup_outcome(&mut self, o: &Outcome) {
        match *o {
            Outcome::Button("document") => {
                let d = crate::page_dialogs::document(&self.view);
                self.dialogs.push((Which::Document, d));
            }
            _ => self.form_outcome(o),
        }
    }

    /// Format > Document.
    pub(super) fn document_outcome(&mut self, o: &Outcome) {
        match *o {
            // Manage Custom Sizes…: the system's Page Setup panel is where
            // those are kept. Leave this dialog and open it; its Document
            // Setup… button comes back here.
            Outcome::Changed("paper")
                if self
                    .dialogs
                    .last()
                    .is_some_and(|(_, d)| crate::page_dialogs::manage_picked(d)) =>
            {
                self.dialogs.pop();
                self.pending_dialog_effect = Some(Effect::Dialog(DialogId::PageSetup));
            }
            _ => self.form_outcome(o),
        }
    }

    pub(super) fn section_outcome(&mut self, o: &Outcome) {
        match *o {
            Outcome::Button("linenumbers") => {
                let d = crate::contents_dialogs::line_numbers(&self.view);
                self.dialogs.push((Which::LineNumbers, d));
            }
            _ => self.form_outcome(o),
        }
    }

    pub(super) fn insert_table_outcome(&mut self, o: &Outcome) {
        match *o {
            // Format…: insert the table, then go on to Table Properties,
            // whose Cancel takes the table away again.
            Outcome::Button("format") => {
                let Some((which, d)) = self.dialogs.last_mut() else {
                    return;
                };
                let before = Box::new((self.view.doc.clone(), self.view.sel));
                if format_dialogs::apply(which, d, &mut self.view) {
                    self.dialogs.pop();
                    let next = crate::table_properties::table_properties(&self.view);
                    if let Some((d, mut st)) = next {
                        st.before_insert = Some(before);
                        self.dialogs.push((Which::TableProperties(st), d));
                    }
                }
            }
            _ => self.form_outcome(o),
        }
    }

    /// Format > Table Properties. Its other buttons are placeholders.
    pub(super) fn table_properties_outcome(&mut self, o: &Outcome) {
        let Some((Which::TableProperties(st), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Changed(id @ "tab") | Outcome::Button(id @ ("prev" | "next")) => {
                st.turn(d, id);
                if let Some(m) = st.refusal.take() {
                    self.alert(&m, format_dialogs::Alert::Info);
                }
            }
            Outcome::Changed(id) => st.changed(d, id),
            Outcome::Button("border") => {
                let draft = st.border_view(&self.view);
                let (d, st) =
                    crate::border_dialog::border_at(draft.as_ref().unwrap_or(&self.view), 2);
                self.dialogs.push((Which::Border(st), d));
            }
            Outcome::Button(id @ ("options" | "positioning")) => match st.options(d, id) {
                Some((d, which)) => self.dialogs.push((Which::TableOptions(which), d)),
                None => {
                    if let Some(m) = st.refusal.take() {
                        self.alert(&m, format_dialogs::Alert::Info);
                    }
                }
            },
            _ => self.form_outcome(o),
        }
    }

    /// Table Options, Cell Options and Table Positioning, whose OK goes to
    /// the Table Properties dialog under them.
    pub(super) fn table_options_outcome(&mut self, o: &Outcome) {
        match (o, self.dialogs.as_mut_slice()) {
            (
                Outcome::Changed(id @ ("same" | "spaced" | "h_menu" | "v_menu" | "v")),
                [.., (_, d)],
            ) => {
                crate::table_properties::options_changed(d, id);
            }
            (
                Outcome::Ok,
                [
                    ..,
                    (Which::TableProperties(st), _),
                    (Which::TableOptions(which), d),
                ],
            ) => {
                if st.take_options(d, *which) {
                    self.dialogs.pop();
                } else if let Some(m) = st.refusal.take() {
                    self.alert(&m, format_dialogs::Alert::Info);
                }
            }
            _ => self.form_outcome(o),
        }
    }

    /// Table Layout's buttons each do their change and close it.
    pub(super) fn table_layout_outcome(&mut self, o: &Outcome) {
        match *o {
            Outcome::Button(id) => {
                if let Some((_, d)) = self.dialogs.last_mut() {
                    crate::table_dialogs::table_layout_button(d, &mut self.view, id);
                }
                self.dialogs.pop();
            }
            _ => self.form_outcome(o),
        }
    }

    /// A page of Replace Missing Fonts.
    pub(super) fn replace_fonts_outcome(&mut self, o: &Outcome) {
        match *o {
            Outcome::Button(id) if crate::replace_fonts::is_link(id) => {
                if let Some((Which::ReplaceFonts(st), _)) = self.dialogs.last_mut() {
                    crate::replace_fonts::follow_link(st, id);
                }
            }
            Outcome::Button("locate") => {
                self.dialogs.pop();
                self.pending_dialog_effect = Some(Effect::LocateFont);
            }
            _ => self.form_outcome(o),
        }
    }

    /// File > Print, and Save as PDF.
    #[cfg(any(test, target_os = "linux"))]
    pub(super) fn print_outcome(&mut self, o: &Outcome) {
        match *o {
            Outcome::Ok | Outcome::Button("savepdf") => {
                let pdf = *o == Outcome::Button("savepdf");
                let job = self
                    .dialogs
                    .last()
                    .and_then(|(_, d)| crate::page_dialogs::print_job(d, pdf));
                if let Some(job) = job {
                    self.pending_print = Some(job);
                    self.dialogs.pop();
                }
            }
            _ => self.form_outcome(o),
        }
    }

    /// Paste Special: paste the Clipboard in the form chosen.
    pub(super) fn paste_special_outcome(&mut self, o: &Outcome, clip: &mut Clipboard) {
        match *o {
            Outcome::Ok => {
                if let Some((Which::PasteSpecial(forms), d)) = self.dialogs.last()
                    && let Some(form) = crate::paste_special::chosen(d, forms)
                {
                    self.dialogs.pop();
                    let effect = self.view.paste_as(form, clip);
                    self.pending_dialog_effect = (effect != Effect::None).then_some(effect);
                }
            }
            _ => self.form_outcome(o),
        }
    }

    /// Settings. Its changes stay in a draft until Save or OK.
    pub(super) fn preferences_outcome(&mut self, o: &Outcome) {
        let Some((
            Which::Preferences {
                panel,
                original,
                draft,
                families,
                reset_ignored,
            },
            d,
        )) = self.dialogs.last_mut()
        else {
            return;
        };
        match *o {
            Outcome::Ok | Outcome::Button("save") => {
                crate::prefs_dialog::changed_in(*panel, d, "save", draft);
                // The face in the Style pop-up, which only the family list
                // can turn into a font name.
                if *panel == crate::prefs_dialog::DEFAULT_FONT_PANEL {
                    crate::prefs_dialog::style_changed(families, d, draft);
                }
                crate::prefs_dialog::save(original, draft);
                if std::mem::take(reset_ignored) {
                    quill_view::language::reset_ignored();
                }
                if *o == Outcome::Ok {
                    self.dialogs.pop();
                }
            }
            Outcome::Button(id) if crate::prefs_dialog::is_source_item(id) => {
                crate::prefs_dialog::changed_in(*panel, d, id, draft);
                crate::prefs_dialog::font_sources_event(id, d, draft);
            }
            Outcome::Button("saved_color_add") => {
                if draft.named_colors.len() < quill_base::settings::MAX_NAMED_COLORS {
                    let editor = crate::prefs_dialog::saved_color_editor(None);
                    self.dialogs.push((Which::SavedColor(None), editor));
                }
            }
            Outcome::Button("saved_color_edit") => {
                if let Some(row) = d.list_selected("saved_colors")
                    && let Some(color) = draft.named_colors.get(row)
                {
                    let editor = crate::prefs_dialog::saved_color_editor(Some(color));
                    self.dialogs.push((Which::SavedColor(Some(row)), editor));
                }
            }
            Outcome::Button("saved_color_remove") => {
                if let Some(row) = d.list_selected("saved_colors")
                    && row < draft.named_colors.len()
                {
                    draft.named_colors.remove(row);
                    crate::prefs_dialog::sync_colors(d, draft, row);
                }
            }
            Outcome::Button("reset") => {
                *reset_ignored = true;
                d.enable("reset", false);
            }
            #[cfg(target_os = "linux")]
            Outcome::Button("app_menu") => self.add_to_app_menu(),
            Outcome::Button("reset_warnings") => crate::prefs_dialog::reset_warnings(d, draft),
            Outcome::Button(id @ ("dictionary_new" | "dictionary_choose")) => {
                crate::prefs_dialog::changed_in(*panel, d, id, draft);
                match crate::prefs_dialog::choose_dictionary(id == "dictionary_new") {
                    Ok(Some(path)) => {
                        draft.custom_dictionary = Some(path);
                        draft.words_to_system = false;
                    }
                    Ok(None) => {}
                    Err(error) => crate::app::alert(
                        app_text!("", " could not select the custom dictionary."),
                        &error,
                    ),
                }
                crate::prefs_dialog::rebuild(d, *panel, families, draft, *reset_ignored);
            }
            _ => self.form_outcome(o),
        }
    }
}

#[cfg(target_os = "linux")]
impl WinState {
    /// Settings > Advanced > Add Icon to App Menu.
    fn add_to_app_menu(&mut self) {
        let message = match crate::linux_install::install() {
            Ok(program) => format!(
                "Quill is in your app menu, which opens {}. If you move that file, add it \
                 again. If the icon does not show, log out and back in.",
                program.display()
            ),
            Err(error) => format!("Quill could not be added to your app menu. {error}"),
        };
        self.alert(&message, crate::format_dialogs::Alert::Info);
    }
}

/// Take the reason a table dialog gave for doing nothing.
fn refusal_of(which: &mut Which, d: &quill_widgets::dialog::Dialog) -> Option<String> {
    match which {
        Which::TableProperties(st) => st.refusal.take(),
        Which::Border(st) => crate::border_dialog::refusal(st, d),
        Which::Columns => crate::page_dialogs::columns_refusal(d),
        Which::PageBorders(st) => crate::page_border_dialog::refusal(st, d),
        _ => None,
    }
}
