//! Find and Replace, Go To, and Edit > Advanced: Grep, Regex Search and
//! Sed.

use crate::app::WinState;
use crate::find_dialog as fd;
use crate::format_dialogs;
use crate::format_dialogs::Which;
use quill_view::docview::Clipboard;
use quill_widgets::dialog::Outcome;

impl WinState {
    /// Find, and Replace when its part is showing.
    pub(super) fn find_outcome(&mut self, o: &Outcome, clip: &mut Clipboard) {
        let Some((Which::Find(st), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Button("mode") => {
                let replace = !st.replace;
                fd::switch_mode(st, d, &self.view, replace);
            }
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            Outcome::Changed(id) => fd::changed(st, d, &self.view, id),
            Outcome::Ok | Outcome::Button("findnext") => {
                fd::update(st, d, &self.view);
                let s = st.search.clone();
                let r = quill_view::docview::search::find_next(&mut self.view, &s);
                self.after_search(r, &s);
            }
            Outcome::Button("replace") if st.replace => {
                fd::update(st, d, &self.view);
                let s = st.search.clone();
                let r = fd::replace(st, &mut self.view, clip);
                self.after_search(r, &s);
            }
            Outcome::Button("replaceall") if st.replace => {
                fd::update(st, d, &self.view);
                let (_, in_selection) = fd::replace_all(st, &mut self.view, clip);
                fd::update(st, d, &self.view);
                if in_selection {
                    self.alert("End of selection reached.", format_dialogs::Alert::Info);
                }
            }
            _ => {}
        }
    }

    pub(super) fn go_to_outcome(&mut self, o: &Outcome) {
        let Some((_, d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Ok => {
                if let Some(page) = fd::go_to_page(d, &self.view) {
                    self.dialogs.pop();
                    self.view.go_to_page(page);
                }
            }
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }

    pub(super) fn grep_outcome(&mut self, o: &Outcome) {
        let Some((Which::Grep(st), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Ok | Outcome::Button("search") => {
                crate::advanced_dialog::grep_search(st, d, &self.view);
            }
            Outcome::Changed("hits") | Outcome::Button("go") => {
                crate::advanced_dialog::grep_go(st, d, &mut self.view);
            }
            Outcome::Changed(_) => {
                crate::advanced_dialog::grep_search(st, d, &self.view);
            }
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }

    /// Regex Search; its Replace part shows when the flag is true.
    pub(super) fn regex_search_outcome(&mut self, o: &Outcome) {
        let Some((Which::RegexSearch(replace), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Ok | Outcome::Button("findnext") => {
                if d.is_enabled("findnext") {
                    crate::advanced_dialog::rx_find_next(d, &mut self.view, *replace);
                }
            }
            Outcome::Button("mode") => {
                *replace = !*replace;
                crate::advanced_dialog::rx_switch(d, *replace);
            }
            Outcome::Button("replace") if *replace => {
                crate::advanced_dialog::rx_replace(d, &mut self.view);
            }
            Outcome::Button("replaceall") if *replace => {
                crate::advanced_dialog::rx_replace_all(d, &mut self.view);
            }
            Outcome::Changed(_) => crate::advanced_dialog::rx_check(d, *replace),
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }

    /// Sed; it holds the command of the script Replace Next is at.
    pub(super) fn sed_outcome(&mut self, o: &Outcome) {
        let Some((Which::Sed(index), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Ok | Outcome::Button("replace") => {
                if d.is_enabled("replace") {
                    crate::advanced_dialog::sed_replace_next(d, &mut self.view, index);
                }
            }
            Outcome::Button("replaceall") => {
                *index = 0;
                crate::advanced_dialog::sed_replace_all(d, &mut self.view);
            }
            Outcome::Changed("script") => {
                *index = 0;
                crate::advanced_dialog::sed_check(d);
            }
            Outcome::Cancel => {
                self.dialogs.pop();
            }
            _ => {}
        }
    }
}
