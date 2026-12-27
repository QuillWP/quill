//! One line of text being typed in a box of the ribbon: the font, size and
//! zoom boxes. What each box accepts and does with it is its own.

use quill_widgets::dialog::DKey;

pub(super) struct LineEdit {
    pub text: String,
    /// The selection runs from here to the caret. Both are byte offsets.
    pub anchor: usize,
    pub caret: usize,
    /// The most bytes the text may have.
    limit: usize,
}

impl LineEdit {
    /// Start on `text` with all of it selected.
    pub fn new(text: String, limit: usize) -> LineEdit {
        LineEdit {
            anchor: 0,
            caret: text.len(),
            text,
            limit,
        }
    }

    /// The selection, first end first.
    pub fn range(&self) -> (usize, usize) {
        (self.anchor.min(self.caret), self.anchor.max(self.caret))
    }

    pub fn selected(&self) -> Option<String> {
        let (a, b) = self.range();
        (a != b).then(|| self.text[a..b].to_string())
    }

    /// Put `value` in place of the selection. False, with nothing changed,
    /// if the text would be too long.
    pub fn replace(&mut self, value: &str) -> bool {
        let (a, b) = self.range();
        if self.text.len() - (b - a) + value.len() > self.limit {
            return false;
        }
        self.text.replace_range(a..b, value);
        self.caret = a + value.len();
        self.anchor = self.caret;
        true
    }

    /// A key that selects, deletes or moves the caret. Others do nothing.
    pub fn key(&mut self, key: DKey) {
        match key {
            DKey::SelectAll => {
                self.anchor = 0;
                self.caret = self.text.len();
            }
            DKey::Backspace => {
                if self.anchor == self.caret {
                    self.anchor = self.before_caret();
                }
                self.replace("");
            }
            DKey::Delete => {
                if self.anchor == self.caret {
                    self.anchor = self.after_caret();
                }
                self.replace("");
            }
            DKey::Left => {
                self.caret = if self.anchor != self.caret {
                    self.range().0
                } else {
                    self.before_caret()
                };
                self.anchor = self.caret;
            }
            DKey::Right => {
                self.caret = if self.anchor != self.caret {
                    self.range().1
                } else {
                    self.after_caret()
                };
                self.anchor = self.caret;
            }
            _ => {}
        }
    }

    fn before_caret(&self) -> usize {
        self.text[..self.caret]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn after_caret(&self) -> usize {
        self.text[self.caret..]
            .char_indices()
            .nth(1)
            .map_or(self.text.len(), |(i, _)| self.caret + i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_move_and_delete_whole_characters() {
        let mut e = LineEdit::new("Caf\u{e9} 2".into(), 12);
        assert_eq!(e.selected().as_deref(), Some("Caf\u{e9} 2"));
        // Left goes to the start of a selection, Right to its end.
        e.key(DKey::Right);
        assert_eq!((e.anchor, e.caret), (7, 7));
        e.key(DKey::Left);
        e.key(DKey::Left);
        e.key(DKey::Backspace);
        assert_eq!(e.text, "Caf 2");
        e.key(DKey::Left);
        e.key(DKey::Delete);
        assert_eq!((e.text.as_str(), e.caret), ("Ca 2", 2));
        e.key(DKey::SelectAll);
        e.key(DKey::Left);
        assert_eq!((e.anchor, e.caret), (0, 0));
    }

    #[test]
    fn text_past_the_limit_is_refused() {
        let mut e = LineEdit::new("100%".into(), 5);
        e.key(DKey::Right);
        assert!(!e.replace("00"));
        assert_eq!(e.text, "100%");
        // What it replaces makes room.
        e.key(DKey::SelectAll);
        assert!(e.replace("12.5%"));
        assert_eq!((e.text.as_str(), e.caret), ("12.5%", 5));
    }
}
