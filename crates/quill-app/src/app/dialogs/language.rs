//! Spelling, Hyphenation, the Mac's Grammar and the Thesaurus elsewhere.

use crate::app::WinState;
use crate::format_dialogs;
use crate::format_dialogs::Which;
use crate::lang_dialogs::{self as lang, Action};
use quill_widgets::dialog::Outcome;

impl WinState {
    pub(super) fn spelling_outcome(&mut self, o: &Outcome) {
        let Some((Which::Spelling(st), d)) = self.dialogs.last_mut() else {
            return;
        };
        let action = match *o {
            Outcome::Cancel => Action::Close(None),
            Outcome::Button(id) => lang::spelling_button(st, d, &mut self.view, id),
            Outcome::Ok => lang::spelling_button(st, d, &mut self.view, "ignore"),
            Outcome::Changed(id) => {
                lang::spelling_changed(st, d, id);
                Action::None
            }
            _ => Action::None,
        };
        self.language_action(action);
    }

    pub(super) fn hyphenation_outcome(&mut self, o: &Outcome) {
        let Some((Which::Hyphenation(st), d)) = self.dialogs.last_mut() else {
            return;
        };
        let action = match *o {
            Outcome::Cancel => Action::Close(None),
            Outcome::Button(id) => lang::hyphenation_button(st, d, &mut self.view, id),
            Outcome::Ok => lang::hyphenation_button(st, d, &mut self.view, "nochange"),
            Outcome::Changed(id) => {
                lang::hyphenation_changed(st, d, &mut self.view, id);
                Action::None
            }
            _ => Action::None,
        };
        self.language_action(action);
    }

    /// What Spelling or Hyphenation asked for: to close, perhaps saying
    /// why, or to show the Spelling settings.
    fn language_action(&mut self, action: Action) {
        match action {
            Action::None => {}
            Action::Close(message) => {
                self.dialogs.pop();
                if let Some(m) = message {
                    self.alert(m, format_dialogs::Alert::Info);
                }
            }
            Action::Options => {
                let d = crate::prefs_dialog::preferences(
                    crate::prefs_dialog::SPELLING_PANEL,
                    &self.font_families,
                );
                self.dialogs.push((
                    Which::Preferences {
                        panel: crate::prefs_dialog::SPELLING_PANEL,
                        families: self.font_families.clone(),
                        original: Box::new(quill_base::settings::get()),
                        draft: Box::new(quill_base::settings::get()),
                        reset_ignored: false,
                    },
                    d,
                ));
            }
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn grammar_outcome(&mut self, o: &Outcome) {
        let Some((Which::Grammar(st), d)) = self.dialogs.last_mut() else {
            return;
        };
        match *o {
            Outcome::Cancel | Outcome::Button("close") => {
                self.view.grammar_mark = None;
                self.dialogs.pop();
            }
            Outcome::Button("previous") => st.step(d, &mut self.view, -1),
            Outcome::Button("next") | Outcome::Ok => st.step(d, &mut self.view, 1),
            Outcome::Button("wrap") => st.wrap(d, &mut self.view),
            _ => {}
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub(super) fn thesaurus_outcome(&mut self, o: &Outcome) {
        let Some((Which::Thesaurus(st), d)) = self.dialogs.last_mut() else {
            return;
        };
        let action = match *o {
            Outcome::Cancel => Action::Close(None),
            Outcome::Button(id) => lang::thesaurus_button(st, d, &mut self.view, id),
            Outcome::Ok => lang::thesaurus_button(st, d, &mut self.view, "lookup"),
            Outcome::Changed(id) => {
                lang::thesaurus_changed(st, d, id);
                Action::None
            }
            _ => Action::None,
        };
        if matches!(action, Action::Close(_)) {
            self.dialogs.pop();
        }
    }
}
