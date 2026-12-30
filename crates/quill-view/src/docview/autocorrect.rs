//! Fixing typos as words are typed. The corrections are the system spelling
//! service's own; this decides which of them to take and applies each as an
//! Undo step of its own.

use super::{DocView, MAIN};
use quill_core::para::{Paragraph, chars};
use quill_core::{Position, Selection};

/// The Undo step's name, which Undo looks for to remember a refusal.
const STEP: &str = "Autocorrect";

/// What autocorrect has done in this view.
#[derive(Default)]
pub(super) struct AutoCorrect {
    /// The words replaced, newest last.
    made: Vec<String>,
    /// Words whose correction was undone: they are left as typed from then on.
    refused: Vec<String>,
    /// The words whose correction Redo can make again, newest last.
    undone: Vec<String>,
}

/// Whether typing `c` ends the word before it. An apostrophe does not: it
/// may be inside the word.
pub(super) fn ends_word(c: char) -> bool {
    matches!(
        c,
        ' ' | chars::NONBREAKING_SPACE
            | chars::TAB
            | chars::LINE_BREAK
            | '.'
            | ','
            | ';'
            | ':'
            | '!'
            | '?'
            | ')'
            | ']'
            | '"'
            | '\u{201D}'
    )
}

/// Where the word to check starts in `before`, the paragraph's text up to the
/// character that ended it. Only plain words qualify, so addresses, paths,
/// numbers, abbreviations with periods and acronyms are left alone.
fn word_start(before: &str) -> Option<usize> {
    let token = before
        .rfind(|c: char| c.is_whitespace() || c == chars::LINE_BREAK)
        .map_or(0, |i| {
            i + before[i..].chars().next().map_or(0, char::len_utf8)
        });
    let word = before[token..].trim_start_matches(['(', '[', '"', '\'', '\u{201C}', '\u{2018}']);
    let letters = |c: char| c.is_alphabetic() || matches!(c, '\'' | '\u{2019}');
    let plain = word.starts_with(char::is_alphabetic)
        && word.chars().all(letters)
        && !word.chars().skip(1).any(char::is_uppercase);
    plain.then(|| before.len() - word.len())
}

/// `fix` with the capital and the apostrophes the typed `word` calls for.
fn dressed(word: &str, fix: &str) -> String {
    let mut out = if quill_base::settings::with(|s| s.smart_quotes) {
        fix.replace('\'', "\u{2019}")
    } else {
        fix.to_string()
    };
    if word.starts_with(char::is_uppercase)
        && let Some(first) = out.chars().next()
    {
        let upper: String = first.to_uppercase().collect();
        out.replace_range(..first.len_utf8(), &upper);
    }
    out
}

/// Whether bytes `start..end` are visible plain text in one format, which a
/// replacement can keep.
fn replaceable(p: &Paragraph, start: usize, end: usize) -> bool {
    let mut runs = p.run_bounds().filter(|&(a, b, _)| a < end && b > start);
    let Some((_, _, first)) = runs.next() else {
        return false;
    };
    first.link == 0 && quill_core::spell::is_seen(first, false) && runs.all(|(_, _, c)| c == first)
}

/// The Mac only: elsewhere nothing is corrected.
fn correction(word: &str) -> Option<String> {
    if !quill_base::system_reach::allowed() {
        return test_correction(word);
    }
    #[cfg(target_os = "macos")]
    if !crate::language::word_added(word) {
        return crate::spellcheck::correction(word);
    }
    None
}

/// Tests must not depend on what this machine's spell checker knows.
fn test_correction(word: &str) -> Option<String> {
    let fix = match word {
        "teh" | "Teh" => "the",
        "dont" => "don't",
        "i" => "I",
        _ => return None,
    };
    Some(fix.to_string())
}

impl DocView {
    /// Correct the word that the character at `boundary` (or a paragraph
    /// break about to go there) has just ended. Returns where the boundary
    /// is afterwards.
    pub(super) fn autocorrect(&mut self, boundary: Position) -> Position {
        if !quill_base::settings::with(|s| s.auto_correct) {
            return boundary;
        }
        let p = &self.doc.main.paras[boundary.para];
        let before = &p.text[..boundary.offset];
        let Some(start) = word_start(before) else {
            return boundary;
        };
        let word = before[start..].to_string();
        let after = p.text[boundary.offset..].chars().next();
        // A lone letter before ")" or "." is more likely a list marker.
        let marker = word.chars().count() == 1 && matches!(after, Some(')' | '.'));
        if marker
            || self.editing.autocorrect.refused.contains(&word)
            || !replaceable(p, start, boundary.offset)
        {
            return boundary;
        }
        let Some(fix) = correction(&word).map(|fix| dressed(&word, &fix)) else {
            return boundary;
        };
        if fix == word {
            return boundary;
        }
        let chp = p.chp_at(start + 1);
        let at = Position::new(boundary.para, start);
        if self.doc.why_not_deleted(MAIN, at, boundary).is_some() {
            return boundary;
        }
        let caret = self.sel.focus;
        self.doc.begin(STEP, self.sel);
        self.doc.delete(MAIN, at, boundary);
        let end = self.doc.insert_text(MAIN, at, &fix, chp);
        let caret = Position::new(caret.para, caret.offset - boundary.offset + end.offset);
        self.finish_edit(Selection::caret(caret));
        self.editing.autocorrect.made.push(word);
        // A new edit leaves nothing to redo.
        self.editing.autocorrect.undone.clear();
        end
    }

    /// Before an Undo: if it takes back a correction, do not make it again.
    pub(super) fn note_refused_correction(&mut self) {
        if self.doc.undo_label() == Some(STEP)
            && let Some(word) = self.editing.autocorrect.made.pop()
        {
            self.editing.autocorrect.undone.push(word.clone());
            self.editing.autocorrect.refused.push(word);
        }
    }

    /// Before a Redo: if it makes a correction again, the word is no longer
    /// refused, and the next Undo is about that word.
    pub(super) fn note_redone_correction(&mut self) {
        let words = &mut self.editing.autocorrect;
        if self.doc.redo_label() == Some(STEP)
            && let Some(word) = words.undone.pop()
        {
            words.refused.retain(|w| *w != word);
            words.made.push(word);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docview::Clipboard;
    use quill_base::commands::Cmd;

    fn view() -> DocView {
        DocView::new(quill_core::text::from_plain_text(""), "Autocorrect".into())
    }

    fn type_keys(v: &mut DocView, keys: &str) {
        for c in keys.chars() {
            v.type_text(&c.to_string());
        }
    }

    fn texts(v: &DocView) -> Vec<&str> {
        v.doc.main.paras.iter().map(|p| p.text.as_str()).collect()
    }

    #[test]
    fn a_finished_word_is_corrected_and_the_caret_stays_after_it() {
        let mut v = view();
        type_keys(&mut v, "See teh, (teh) teh");
        assert_eq!(texts(&v), ["See the, (the) teh"]);
        type_keys(&mut v, ". ");
        assert_eq!(texts(&v), ["See the, (the) the. "]);
        assert_eq!(v.sel.focus.offset, v.doc.main.paras[0].len());
    }

    #[test]
    fn undo_brings_back_the_typing_and_the_word_is_then_left_alone() {
        let mut clip = Clipboard::without_system();
        let mut v = view();
        type_keys(&mut v, "so teh ");
        assert_eq!(v.undo_label(), "Undo Autocorrect");
        v.exec(Cmd::Undo, false, &mut clip);
        assert_eq!(texts(&v), ["So teh "]);
        type_keys(&mut v, "teh ");
        assert_eq!(texts(&v), ["So teh teh "]);
    }

    #[test]
    fn redo_accepts_the_correction_again_and_undo_refuses_the_same_word() {
        let mut clip = Clipboard::without_system();
        let mut v = view();
        type_keys(&mut v, "so teh dont ");
        assert_eq!(texts(&v), ["So the don\u{2019}t "]);
        v.exec(Cmd::Undo, false, &mut clip);
        assert_eq!(v.editing.autocorrect.refused, ["dont"]);
        v.exec(Cmd::Redo, false, &mut clip);
        assert!(v.editing.autocorrect.refused.is_empty());
        v.exec(Cmd::Undo, false, &mut clip);
        assert_eq!(v.editing.autocorrect.refused, ["dont"]);
        type_keys(&mut v, "teh dont ");
        assert_eq!(texts(&v), ["So the dont the dont "]);
    }

    #[test]
    fn return_corrects_the_last_word_of_the_paragraph() {
        let mut clip = Clipboard::without_system();
        let mut v = view();
        type_keys(&mut v, "I dont");
        v.exec(Cmd::NewParagraph, false, &mut clip);
        assert_eq!(texts(&v), ["I don\u{2019}t", ""]);
        assert_eq!(v.sel.focus, Position::new(1, 0));
    }

    #[test]
    fn a_capital_is_kept_and_a_lone_i_is_capitalized_but_not_as_a_list_marker() {
        let mut v = view();
        type_keys(&mut v, "Teh end i know");
        assert_eq!(texts(&v), ["The end I know"]);
        assert_eq!(word_start("see www.teh"), None);
        assert_eq!(word_start("a teh@"), None);
        assert_eq!(word_start("NASa"), None);
        assert_eq!(word_start("(\u{201C}teh"), Some(4));
        let mut v = view();
        type_keys(&mut v, "a i)");
        assert_eq!(texts(&v), ["A i)"]);
    }

    #[test]
    fn nothing_changes_when_the_setting_is_off() {
        quill_base::settings::update(|s| s.auto_correct = false);
        let mut v = view();
        type_keys(&mut v, "so teh ");
        quill_base::settings::update(|s| s.auto_correct = true);
        assert_eq!(texts(&v), ["So teh "]);
    }
}
