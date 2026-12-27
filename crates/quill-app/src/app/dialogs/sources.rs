//! Citations: Insert > Citation, the source editor, Manage Sources and
//! Insert > Bibliography.

use crate::app::WinState;
use crate::format_dialogs;
use crate::format_dialogs::Which;
use quill_widgets::dialog::Outcome;

impl WinState {
    /// Any of the citation dialogs. The source editor's OK saves the source
    /// and brings the source lists under it up to date; the others apply
    /// what they show.
    pub(super) fn sources_outcome(&mut self, o: &Outcome) {
        let Some((which, d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Ok if matches!(which, Which::SourceEditor(_)) => {
                let Which::SourceEditor(st) = which else {
                    return;
                };
                match crate::source_dialogs::save_source(st, d, &mut self.view) {
                    Ok(tag) => {
                        self.dialogs.pop();
                        self.refresh_source_lists(Some(&tag));
                    }
                    Err(message) => self.alert(&message, format_dialogs::Alert::Info),
                }
            }
            Outcome::Ok => {
                if format_dialogs::apply(which, d, &mut self.view) {
                    self.dialogs.pop();
                }
            }
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            Outcome::Changed("style") if matches!(which, Which::ManageSources) => {
                let style = crate::source_dialogs::chosen_style(d);
                self.view.set_citation_style(style);
                self.refresh_source_lists(None);
            }
            Outcome::Changed(id) => format_dialogs::changed(which, d, &self.view, id),
            Outcome::Button(id) => self.sources_button(id),
            _ => {}
        }
    }

    /// A button in Manage Sources or Insert > Citation.
    fn sources_button(&mut self, id: &str) {
        let Some((which, d)) = self.dialogs.last_mut() else {
            return;
        };
        match which {
            Which::ManageSources if matches!(id, "new" | "edit") => {
                let original = if id == "edit" {
                    crate::source_dialogs::selected_tag(d, &self.view)
                        .and_then(|t| self.view.doc.source(&t).cloned())
                } else {
                    None
                };
                if id == "edit" && original.is_none() {
                    return;
                }
                let (ed, st) = crate::source_dialogs::source_editor(original.as_ref());
                self.dialogs.push((Which::SourceEditor(st), ed));
            }
            Which::ManageSources if id == "delete" => {
                if let Some(tag) = crate::source_dialogs::selected_tag(d, &self.view) {
                    self.view.delete_source(&tag);
                    self.refresh_source_lists(None);
                }
            }
            Which::ManageSources if id == "import" => {
                let dialog = quill_widgets::file_dialog::FileDialog::new()
                    .set_title("Import Sources")
                    .add_filter("References", &["bib", "bibtex", "ris", "enw", "txt"]);
                let file =
                    quill_base::events::timed("Import Sources dialog", || dialog.pick_file());
                let Some(path) = file else {
                    return;
                };
                match quill_formats::import_sources(&path) {
                    Ok(found) => {
                        let outcome = self.view.import_sources(found.sources);
                        let message =
                            crate::source_dialogs::import_summary(&outcome, found.skipped);
                        self.refresh_source_lists(None);
                        self.alert(&message, format_dialogs::Alert::Info);
                    }
                    Err(e) => self.alert(&e, format_dialogs::Alert::Info),
                }
            }
            Which::ManageSources if id == "export" => {
                if self.view.doc.sources.is_empty() {
                    return;
                }
                let dialog = quill_widgets::file_dialog::FileDialog::new()
                    .set_title("Export Sources")
                    .add_filter("BibTeX", &["bib"])
                    .set_file_name("sources.bib");
                let file =
                    quill_base::events::timed("Export Sources dialog", || dialog.save_file());
                let Some(path) = file else {
                    return;
                };
                if let Err(e) = quill_formats::save_bibtex(&self.view.doc.sources, &path) {
                    self.alert(&e, format_dialogs::Alert::Info);
                }
            }
            Which::Citation(st) if id == "add" => {
                crate::source_dialogs::add_another(st, d, &self.view);
            }
            Which::Citation(st) if id == "back" => {
                crate::source_dialogs::back(st, d, &self.view);
            }
            Which::Citation(_) if id == "newsource" => {
                let (ed, st) = crate::source_dialogs::source_editor(None);
                self.dialogs.push((Which::SourceEditor(st), ed));
            }
            _ => {}
        }
    }
}
