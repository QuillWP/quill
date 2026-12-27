//! Mail Merge: its dialog, the questions a merge asks, and the Merge
//! Helper.

use crate::app::WinState;
use crate::format_dialogs;
use crate::format_dialogs::Which;
use quill_widgets::dialog::Outcome;

impl WinState {
    pub(super) fn print_merge_outcome(&mut self, o: &Outcome) {
        let Some((_, d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Changed(id) => crate::merge_dialogs::print_merge_changed(d, id),
            Outcome::Ok => {
                let result = crate::merge_dialogs::start(d, &self.view);
                self.dialogs.pop();
                match result {
                    Err(m) => self.alert(&m, format_dialogs::Alert::Info),
                    Ok(session) => self.continue_merge(Box::new(session)),
                }
            }
            Outcome::Button("helper") => {
                self.dialogs.pop();
                match crate::merge_dialogs::helper(&self.view) {
                    Ok((d, fields)) => self.dialogs.push((Which::MergeHelper(fields), d)),
                    Err(m) => self.alert(&m, format_dialogs::Alert::Info),
                }
            }
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }

    /// A question the merge document asks, answered once per record.
    pub(super) fn print_merge_ask_outcome(&mut self, o: &Outcome) {
        let Some((Which::PrintMergeAsk(session, request), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Ok => {
                crate::merge_dialogs::answer(session, request, d.field_text("answer"));
                match crate::merge_dialogs::advance(session) {
                    crate::merge_dialogs::Progress::Ask(next) => {
                        let origin = d.origin;
                        *request = next;
                        *d = crate::merge_dialogs::ask(request);
                        d.origin = origin;
                    }
                    crate::merge_dialogs::Progress::Done(outcome) => {
                        self.dialogs.pop();
                        self.finish_merge(*outcome);
                    }
                }
            }
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }

    pub(super) fn merge_helper_outcome(&mut self, o: &Outcome) {
        let Some((Which::MergeHelper(fields), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Changed(id) => {
                let fields = fields.clone();
                crate::merge_dialogs::helper_changed(&fields, d, &mut self.view, id);
            }
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }

    fn finish_merge(&mut self, outcome: crate::merge_dialogs::Outcome) {
        use crate::merge_dialogs::Outcome as M;
        match outcome {
            M::NewFile(doc) => {
                self.form_letters += 1;
                self.pending_window = Some((doc, format!("Form Letters{}", self.form_letters)));
            }
            M::Print(doc) => {
                self.print_doc = Some(doc);
                self.pending_print = Some(crate::page_dialogs::PrintJob {
                    copies: 1,
                    pages: None,
                    pdf: false,
                });
            }
            M::Checked(errors) => {
                let message = crate::merge_dialogs::check_message(&errors);
                self.alert(&message, format_dialogs::Alert::Info);
            }
        }
    }

    fn continue_merge(&mut self, mut session: Box<crate::merge_dialogs::Session>) {
        match crate::merge_dialogs::advance(&mut session) {
            crate::merge_dialogs::Progress::Ask(request) => {
                let dialog = crate::merge_dialogs::ask(&request);
                self.dialogs
                    .push((Which::PrintMergeAsk(session, request), dialog));
            }
            crate::merge_dialogs::Progress::Done(outcome) => self.finish_merge(*outcome),
        }
    }
}
