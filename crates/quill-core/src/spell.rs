//! The word-boundary handling shared by spelling, thesaurus and word tools.

use crate::para::Paragraph;
use crate::props::CharProps;
use unicode_segmentation::UnicodeSegmentation;

/// Whether a character is part of the text a reader sees: not deleted by a
/// tracked change, and not hidden unless hidden text is being shown. Both
/// spelling checkers ask this, so they read the same text.
pub fn is_seen(chp: &CharProps, hidden_shown: bool) -> bool {
    (hidden_shown || !chp.hidden) && !crate::revision::is_deleted(chp.rev)
}

/// Whether `fix` is `word` with a typing slip put right: two neighboring
/// letters swapped ("teh"), or apostrophes, spaces or capitals changed
/// ("dont", "alot").
pub fn is_slip(word: &str, fix: &str) -> bool {
    let letters = |s: &str| {
        s.chars()
            .filter(|c| !matches!(c, ' ' | '\'' | '\u{2019}'))
            .flat_map(char::to_lowercase)
            .collect::<Vec<char>>()
    };
    let (word, fix) = (letters(word), letters(fix));
    if word.len() != fix.len() {
        return false;
    }
    let differ: Vec<usize> = (0..word.len()).filter(|&i| word[i] != fix[i]).collect();
    match differ[..] {
        [] => true,
        [a, b] => b == a + 1 && word[a] == fix[b] && word[b] == fix[a],
        _ => false,
    }
}

/// A word as a reader sees it, and where it is in the paragraph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeenWord {
    /// Byte offset of its first seen character.
    pub start: usize,
    /// Byte offset after its last seen character. Text between them that
    /// is not seen (a hidden letter inside the word) lies inside the range.
    pub end: usize,
    /// The word without the characters that are not seen.
    pub text: String,
}

/// Resume at a scalar boundary, even if a live spelling time slice ended
/// between an apostrophe and the next visible letter. Reset on any change
/// to the paragraph or its visibility settings.
#[derive(Default, Clone, Debug)]
pub struct WordScan {
    cursor: usize,
    run: usize,
    run_end: usize,
    start: Option<usize>,
    end: usize,
    word: String,
    apostrophe: Option<char>,
    too_long: bool,
    cluster: String,
    cluster_start: usize,
    cluster_end: usize,
    cluster_overflow: bool,
}

impl WordScan {
    pub fn finished(&self, p: &Paragraph) -> bool {
        self.cursor == p.len() && self.cluster.is_empty()
    }

    // The cluster may span hidden runs or several live spelling time slices.
    fn consume_cluster(&mut self, limit: usize) -> Option<SeenWord> {
        let overflow = std::mem::take(&mut self.cluster_overflow);
        if !overflow && !self.cluster.chars().any(char::is_alphanumeric) {
            let apostrophe = self.start.is_some()
                && self.apostrophe.is_none()
                && matches!(self.cluster.as_str(), "'" | "’");
            let first = self.cluster.chars().next();
            self.cluster.clear();
            if apostrophe {
                self.apostrophe = first;
                return None;
            }
            return self.take_word();
        }
        self.start.get_or_insert(self.cluster_start);
        self.end = self.cluster_end;
        let apostrophe = self.apostrophe.take();
        if overflow
            || self.word.len() + apostrophe.map_or(0, char::len_utf8) + self.cluster.len() > limit
        {
            self.too_long = true;
            self.word.clear();
        } else if !self.too_long {
            if let Some(c) = apostrophe {
                self.word.push(c);
            }
            self.word.push_str(&self.cluster);
        }
        self.cluster.clear();
        None
    }

    fn push_scalar(&mut self, i: usize, c: char, limit: usize) -> Option<SeenWord> {
        let at = self.cluster.len();
        self.cluster.push(c);
        // Query only the new boundary, so long chains of accents stay linear.
        let boundary = at != 0
            && unicode_segmentation::GraphemeCursor::new(at, self.cluster.len(), true)
                .is_boundary(&self.cluster, 0)
                .expect("complete cluster");
        let mut found = None;
        if boundary {
            self.cluster.truncate(at);
            found = self.consume_cluster(limit);
            self.cluster.push(c);
        }
        if at == 0 || boundary {
            self.cluster_start = i;
        }
        self.cluster_end = self.cursor;
        if self.cluster.len() > limit {
            // The live checker discards this token. Keep the last scalar
            // for detecting the next separator without storing the chain.
            self.cluster_overflow = true;
            self.cluster.clear();
            self.cluster.push(c);
        }
        if c.is_ascii_whitespace() {
            return found.or_else(|| self.consume_cluster(limit));
        }
        found
    }

    fn take_word(&mut self) -> Option<SeenWord> {
        self.apostrophe = None;
        self.too_long = false;
        Some(SeenWord {
            start: self.start.take()?,
            end: self.end,
            text: std::mem::take(&mut self.word),
        })
    }

    /// Consume at most budget scalars. Overlong live words return an empty
    /// spelling so the caller can skip them without buffering the whole line.
    pub fn next_word(
        &mut self,
        p: &Paragraph,
        shown: bool,
        budget: &mut usize,
        limit: usize,
    ) -> Option<SeenWord> {
        while self.cursor < p.len() && *budget > 0 {
            let i = self.cursor;
            let c = p.text[i..].chars().next()?;
            self.cursor += c.len_utf8();
            *budget -= 1;
            if self.run_end == 0 {
                self.run_end = p.runs.first().map_or(p.len(), |r| r.len);
            }
            while i >= self.run_end && self.run + 1 < p.runs.len() {
                self.run += 1;
                self.run_end += p.runs[self.run].len;
            }
            let chp = p.runs.get(self.run).map_or(&p.mark_chp, |r| &r.chp);
            if !is_seen(chp, shown) {
                continue;
            }
            if let Some(word) = self.push_scalar(i, c, limit) {
                return Some(word);
            }
        }
        if self.cursor != p.len() {
            return None;
        }
        if !self.cluster.is_empty()
            && let Some(word) = self.consume_cluster(limit)
        {
            return Some(word);
        }
        self.take_word()
    }
}

pub fn seen_words(p: &Paragraph, shown: bool) -> impl Iterator<Item = SeenWord> + '_ {
    let mut scan = WordScan::default();
    std::iter::from_fn(move || {
        let mut budget = usize::MAX;
        scan.next_word(p, shown, &mut budget, usize::MAX)
    })
}

/// Where the words are in a paragraph's text, from `from`: byte ranges of
/// runs of letters (with apostrophes inside them).
pub fn words(text: &str, from: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut clusters = text[from..].grapheme_indices(true).peekable();
    let letter = |s: &str| s.chars().next().is_some_and(char::is_alphanumeric);
    while let Some((offset, g)) = clusters.next() {
        let i = from + offset;
        let inner_apostrophe = matches!(g, "'" | "’")
            && start.is_some()
            && clusters.peek().is_some_and(|(_, g)| letter(g));
        if letter(g) || inner_apostrophe {
            start.get_or_insert(i);
        } else if let Some(s) = start.take() {
            out.push((s, i));
        }
    }
    if let Some(s) = start {
        out.push((s, text.len()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swapped_letters_and_missing_marks_are_slips_but_other_changes_are_not() {
        assert!(is_slip("teh", "the"));
        assert!(is_slip("Taht", "that"));
        assert!(is_slip("dont", "don't"));
        assert!(is_slip("dosen\u{2019}t", "dosen't"));
        assert!(is_slip("alot", "a lot"));
        assert!(!is_slip("ect", "eat"));
        assert!(!is_slip("wre", "are"));
        assert!(!is_slip("abc", "cba"));
    }

    /// A one-paragraph document whose `hidden` ranges (byte offsets) are
    /// hidden text and whose `deleted` ranges are tracked deletions.
    fn paragraph(text: &str, hidden: &[(usize, usize)], deleted: &[(usize, usize)]) -> Paragraph {
        use crate::{Position, StoryId};
        let mut doc = crate::text::from_plain_text(text);
        for &(a, b) in hidden {
            doc.format_chars(
                StoryId::Main,
                Position::new(0, a),
                Position::new(0, b),
                |c| c.hidden = true,
            );
        }
        let rev = crate::revision::intern(crate::revision::Revision {
            deleted: Some(crate::revision::Stamp::new(
                "Editor",
                "2026-10-26T12:00:00Z",
            )),
            ..Default::default()
        });
        for &(a, b) in deleted {
            doc.format_chars(
                StoryId::Main,
                Position::new(0, a),
                Position::new(0, b),
                |c| c.rev = rev,
            );
        }
        doc.main.paras[0].clone()
    }

    fn seen(p: &Paragraph, shown: bool) -> Vec<(usize, usize, String)> {
        seen_words(p, shown)
            .map(|w| (w.start, w.end, w.text))
            .collect()
    }

    #[test]
    fn a_hidden_word_is_checked_only_while_hidden_text_is_shown() {
        let p = paragraph("one qzxwv three", &[(4, 9)], &[]);
        assert_eq!(
            seen(&p, false),
            [(0, 3, "one".into()), (10, 15, "three".into())]
        );
        assert_eq!(
            seen(&p, true),
            [
                (0, 3, "one".into()),
                (4, 9, "qzxwv".into()),
                (10, 15, "three".into())
            ]
        );
    }

    #[test]
    fn a_word_with_hidden_letters_is_the_letters_that_show() {
        // "ab" + hidden "cd" + "ef".
        let p = paragraph("abcdef", &[(2, 4)], &[]);
        assert_eq!(seen(&p, false), [(0, 6, "abef".into())]);
        assert_eq!(seen(&p, true), [(0, 6, "abcdef".into())]);
        // Only its tail hidden: the range ends where the last seen letter does.
        let p = paragraph("foobar", &[(3, 6)], &[]);
        assert_eq!(seen(&p, false), [(0, 3, "foo".into())]);
        assert_eq!(seen(&p, true), [(0, 6, "foobar".into())]);
    }

    #[test]
    fn hidden_text_between_words_joins_them_when_no_space_shows() {
        // "foo", a hidden space, "bar": it reads "foobar" until shown.
        let p = paragraph("foo bar", &[(3, 4)], &[]);
        assert_eq!(seen(&p, false), [(0, 7, "foobar".into())]);
        assert_eq!(seen(&p, true), [(0, 3, "foo".into()), (4, 7, "bar".into())]);
    }

    #[test]
    fn deleted_text_is_never_seen_whether_or_not_hidden_text_is() {
        let p = paragraph("keep gone", &[], &[(5, 9)]);
        for shown in [false, true] {
            assert_eq!(seen(&p, shown), [(0, 4, "keep".into())]);
        }
    }

    #[test]
    fn words_keep_inner_apostrophes() {
        let t = "Don't stop, it's 'quoted' text.";
        let w: Vec<&str> = words(t, 0).into_iter().map(|(s, e)| &t[s..e]).collect();
        assert_eq!(w, ["Don't", "stop", "it's", "quoted", "text"]);
    }

    #[test]
    fn apostrophe_and_accent_survive_single_scalar_budgets() {
        let p = paragraph("can' t cafe\u{301}", &[(4, 5)], &[]);
        let mut scan = WordScan::default();
        let mut found = Vec::new();
        for _ in p.text.chars() {
            if let Some(w) = scan.next_word(&p, false, &mut 1, 256) {
                found.push((w.start, w.end, w.text));
            }
        }
        assert_eq!(
            found,
            [(0, 6, "can't".into()), (7, 13, "cafe\u{301}".into())]
        );
        assert_eq!(found, seen(&p, false));
        assert_eq!(words("cafe\u{301}x", 0), [(0, 7)]);
    }

    #[test]
    fn spelling_keeps_prepend_and_letter_in_one_cluster() {
        let p = paragraph("\u{600}qzxwv", &[], &[]);
        assert_eq!(seen(&p, false), [(0, 7, p.text.clone())]);
        let p = paragraph("\u{600}Xqz", &[(2, 3)], &[]);
        let mut scan = WordScan::default();
        let words: Vec<_> = p
            .text
            .chars()
            .filter_map(|_| scan.next_word(&p, false, &mut 1, 256))
            .collect();
        assert_eq!(
            words,
            [SeenWord {
                start: 0,
                end: 5,
                text: "\u{600}qz".into()
            }]
        );
        assert!(scan.finished(&p));
    }

    #[test]
    fn one_budget_covers_the_entire_ignore_sequence() {
        let p = paragraph(&"qzxwv ".repeat(2000), &[], &[]);
        let mut budget = p.len();
        let mut scan = WordScan::default();
        for _ in 0..2000 {
            assert_eq!(
                scan.next_word(&p, false, &mut budget, 256).unwrap().text,
                "qzxwv"
            );
        }
        assert_eq!(budget, 0);
        assert!(scan.finished(&p));
    }
}
