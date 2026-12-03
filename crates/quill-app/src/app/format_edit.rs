//! Editable Font and Size fields in the formatting toolbar.

use super::WinState;
use crate::dialog::DKey;
use quill_layout::FontFamilyInfo;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Font,
    Size,
}

pub(super) struct Edit {
    pub kind: Kind,
    pub text: String,
    pub anchor: usize,
    pub caret: usize,
    fonts: Vec<String>,
}

fn previous_boundary(text: &str, at: usize) -> usize {
    text[..at].char_indices().next_back().map_or(0, |(i, _)| i)
}

fn next_boundary(text: &str, at: usize) -> usize {
    text[at..]
        .char_indices()
        .nth(1)
        .map_or(text.len(), |(i, _)| at + i)
}

impl Edit {
    fn replace(&mut self, value: &str, complete: bool) {
        let (a, b) = (self.anchor.min(self.caret), self.anchor.max(self.caret));
        let value: String = value
            .chars()
            .filter(|c| match self.kind {
                Kind::Font => !c.is_control(),
                Kind::Size => c.is_ascii_digit() || matches!(c, '.' | ' ' | 'p' | 't'),
            })
            .collect();
        let limit = if self.kind == Kind::Font { 128 } else { 12 };
        if self.text.len() - (b - a) + value.len() > limit {
            return;
        }
        self.text.replace_range(a..b, &value);
        self.caret = a + value.len();
        self.anchor = self.caret;
        if complete && self.kind == Kind::Font {
            self.complete_font();
        }
    }

    fn complete_font(&mut self) {
        // What was typed, spaces and all: "Avenir " goes on to "Avenir
        // Book", and trimming it would put back "Avenir" and lose the space.
        let prefix = self.text[..self.caret].to_string();
        if prefix.trim().is_empty() {
            return;
        }
        let Some(found) = self
            .fonts
            .iter()
            .find(|name| {
                name.get(..prefix.len())
                    .is_some_and(|p| p.eq_ignore_ascii_case(&prefix))
            })
            .cloned()
        else {
            return;
        };
        let typed = prefix.len();
        self.text.clone_from(&found);
        if found.eq_ignore_ascii_case(&prefix) {
            self.anchor = found.len();
            self.caret = found.len();
        } else {
            self.anchor = typed;
            self.caret = found.len();
        }
    }
}

/// The names the font field takes: every family, then the faces named
/// apart from their family ("Avenir Light", "Avenir Book"), which a
/// document can use and the Font menu sets. Families come first, so typing
/// completes to a family before one of its faces.
fn font_names(families: &[FontFamilyInfo]) -> Vec<String> {
    let mut names: Vec<String> = families.iter().map(|f| f.name.clone()).collect();
    let mut seen: std::collections::HashSet<String> =
        names.iter().map(|n| n.to_lowercase()).collect();
    for face in families.iter().flat_map(|f| &f.faces) {
        if seen.insert(face.font.to_lowercase()) {
            names.push(face.font.clone());
        }
    }
    names
}

impl WinState {
    pub(super) fn begin_format_edit(&mut self, kind: Kind, fonts: &[FontFamilyInfo]) {
        let text = match kind {
            Kind::Font => {
                let chp = self.view.current_chp();
                self.view.doc.font_name(chp.font).to_string()
            }
            Kind::Size => crate::bars::format_size(self.view.current_chp().size),
        };
        let end = text.len();
        self.toolbar.field_edit = Some(Edit {
            kind,
            text,
            anchor: 0,
            caret: end,
            fonts: font_names(fonts),
        });
        for (_, dialog) in &mut self.dialogs {
            if dialog.modeless {
                dialog.inactive = true;
            }
        }
    }

    pub(super) fn commit_format_edit(&mut self) -> bool {
        let Some(edit) = &self.toolbar.field_edit else {
            return true;
        };
        match edit.kind {
            Kind::Font => {
                let Some(name) = edit
                    .fonts
                    .iter()
                    .find(|name| name.eq_ignore_ascii_case(edit.text.trim()))
                    .cloned()
                else {
                    self.view.status = Some("Choose an installed font.".into());
                    return false;
                };
                let id = self.view.doc.font_id(&name);
                self.view.format_chars("Formatting", move |c| c.font = id);
            }
            Kind::Size => {
                let Some(size) = crate::format_dialogs::parse_font_size(&edit.text) else {
                    self.view.status = Some("Enter a font size from 1 to 1638 points.".into());
                    return false;
                };
                self.view.set_size(size);
            }
        }
        self.toolbar.field_edit = None;
        self.view.status = None;
        true
    }

    pub(super) fn format_edit_text(&mut self, text: &str) {
        if let Some(edit) = &mut self.toolbar.field_edit {
            edit.replace(text, true);
        }
    }

    pub(super) fn format_edit_selection(&self) -> Option<String> {
        let edit = self.toolbar.field_edit.as_ref()?;
        let (a, b) = (edit.anchor.min(edit.caret), edit.anchor.max(edit.caret));
        (a != b).then(|| edit.text[a..b].to_string())
    }

    pub(super) fn format_edit_key(&mut self, key: DKey, text: Option<&str>) {
        match key {
            DKey::Return | DKey::Tab { .. } => {
                self.commit_format_edit();
            }
            DKey::Escape => self.toolbar.field_edit = None,
            _ => {
                let Some(edit) = &mut self.toolbar.field_edit else {
                    return;
                };
                match key {
                    DKey::SelectAll => {
                        edit.anchor = 0;
                        edit.caret = edit.text.len();
                    }
                    DKey::Backspace => {
                        if edit.anchor == edit.caret {
                            edit.anchor = previous_boundary(&edit.text, edit.caret);
                        }
                        edit.replace("", false);
                    }
                    DKey::Delete => {
                        if edit.anchor == edit.caret {
                            edit.anchor = next_boundary(&edit.text, edit.caret);
                        }
                        edit.replace("", false);
                    }
                    DKey::Left => {
                        edit.caret = if edit.anchor != edit.caret {
                            edit.anchor.min(edit.caret)
                        } else {
                            previous_boundary(&edit.text, edit.caret)
                        };
                        edit.anchor = edit.caret;
                    }
                    DKey::Right => {
                        edit.caret = if edit.anchor != edit.caret {
                            edit.anchor.max(edit.caret)
                        } else {
                            next_boundary(&edit.text, edit.caret)
                        };
                        edit.anchor = edit.caret;
                    }
                    DKey::Char => {
                        if let Some(text) = text {
                            edit.replace(text, true);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docview::DocView;
    use quill_core::Document;
    fn family(name: &str) -> FontFamilyInfo {
        FontFamilyInfo {
            draws_name: true,
            ..FontFamilyInfo::missing(name)
        }
    }

    #[test]
    fn font_input_completes_a_family_and_size_input_accepts_half_points() {
        let mut state = WinState::new(DocView::new(Document::new(), "Edit fields".into()));
        state.begin_format_edit(Kind::Font, &[family("Georgia"), family("Gill Sans")]);
        state.format_edit_text("Gi");
        let edit = state.toolbar.field_edit.as_ref().unwrap();
        assert_eq!(&edit.text, "Gill Sans");
        assert_eq!(&edit.text[edit.anchor..edit.caret], "ll Sans");
        state.format_edit_key(DKey::Backspace, None);
        assert_eq!(state.toolbar.field_edit.as_ref().unwrap().text, "Gi");
        state.format_edit_text("ll");
        assert!(state.commit_format_edit());
        assert_eq!(
            state.view.doc.font_name(state.view.current_chp().font),
            "Gill Sans"
        );

        state.begin_format_edit(Kind::Size, &[]);
        state.format_edit_text("10.5 pt");
        assert!(state.commit_format_edit());
        assert_eq!(state.view.current_chp().size, 21);
    }

    #[test]
    fn the_font_field_takes_a_face_named_apart_from_its_family() {
        let face = |label: &str, font: &str, italic| quill_layout::FaceChoice {
            label: label.into(),
            font: font.into(),
            bold: false,
            italic,
            postscript: String::new(),
        };
        let avenir = FontFamilyInfo {
            name: "Avenir".into(),
            draws_name: true,
            faces: vec![
                face("Book", "Avenir Book", false),
                face("Light", "Avenir Light", false),
                face("Light Oblique", "Avenir Light", true),
                face("Roman", "Avenir", false),
            ],
        };
        let families = [avenir];
        assert_eq!(
            font_names(&families),
            ["Avenir", "Avenir Book", "Avenir Light"]
        );
        let mut state = WinState::new(DocView::new(Document::new(), "Edit fields".into()));
        // A face's name completes, and is taken.
        state.begin_format_edit(Kind::Font, &families);
        state.format_edit_text("Avenir L");
        assert_eq!(
            state.toolbar.field_edit.as_ref().unwrap().text,
            "Avenir Light"
        );
        assert!(state.commit_format_edit());
        let font = |s: &WinState| s.view.doc.font_name(s.view.current_chp().font).to_string();
        assert_eq!(font(&state), "Avenir Light");
        // The field opens on it, and Return with nothing typed keeps it.
        state.begin_format_edit(Kind::Font, &families);
        assert!(state.commit_format_edit());
        assert_eq!(font(&state), "Avenir Light");
        // The family still comes first.
        state.begin_format_edit(Kind::Font, &families);
        state.format_edit_text("Ave");
        assert_eq!(state.toolbar.field_edit.as_ref().unwrap().text, "Avenir");
        state.toolbar.field_edit = None;
        // Typed a key at a time, as from the keyboard: the space after
        // "Avenir" stays, and "L" goes on to Avenir Light.
        state.begin_format_edit(Kind::Font, &families);
        for key in ["A", "v", "e", "n", "i", "r", " ", "L"] {
            state.format_edit_text(key);
        }
        let edit = state.toolbar.field_edit.as_ref().unwrap();
        assert_eq!(edit.text, "Avenir Light");
        assert_eq!(&edit.text[edit.anchor..edit.caret], "ight");
        assert!(state.commit_format_edit());
        assert_eq!(font(&state), "Avenir Light");
    }

    #[test]
    fn invalid_font_and_size_leave_the_field_open() {
        let mut state = WinState::new(DocView::new(Document::new(), "Edit fields".into()));
        state.begin_format_edit(Kind::Font, &[family("Georgia")]);
        state.format_edit_text("Missing");
        assert!(!state.commit_format_edit());
        assert!(state.toolbar.field_edit.is_some());
        state.toolbar.field_edit = None;

        state.begin_format_edit(Kind::Size, &[]);
        state.format_edit_text("0");
        assert!(!state.commit_format_edit());
        assert!(state.toolbar.field_edit.is_some());
    }
}
