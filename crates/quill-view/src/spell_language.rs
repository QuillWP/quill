//! Which language each word is checked in, on systems that work it out from
//! the text. The Mac asked about a lone word accepts what is right in any of
//! its languages, so "teh" and "dont" passed. The sentence around the word
//! says which language it is in.

use std::ops::Range;
use std::sync::Arc;

/// How much of a paragraph is read to find its language, in bytes.
const SAMPLE: usize = 1000;
/// How far a sentence is followed each way from a word, in bytes.
const REACH: usize = 300;
/// A shorter text, in words, says too little to be sure of a language
/// other than the person's main one: "Apache POI" passes for Italian.
#[cfg(any(target_os = "macos", test))]
const SHORT: usize = 4;

/// The languages a word may be right in, as the spelling service names
/// them. Empty when they are not known: the service then decides.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Languages(Arc<[String]>);

impl Languages {
    #[cfg(any(target_os = "macos", test))]
    pub fn names(&self) -> &[String] {
        &self.0
    }

    /// The person's own kinds of the language `found` in `text` ("en" may be
    /// "en_GB" in `preferred`), or none when they do not use that language
    /// or the text is too short to trust.
    #[cfg(any(target_os = "macos", test))]
    pub fn chosen(found: &str, preferred: &[String], text: &str) -> Self {
        let base = |name: &str| name.split(['_', '-']).next().map(str::to_string);
        let main = preferred.first().and_then(|name| base(name));
        if base(found) != main && text.split_whitespace().take(SHORT).count() < SHORT {
            return Self::default();
        }
        preferred
            .iter()
            .filter(|name| base(name) == base(found))
            .cloned()
            .collect()
    }

    fn and(&self, other: &Self) -> Self {
        let more = other.0.iter().filter(|name| !self.0.contains(name));
        self.0.iter().chain(more).cloned().collect()
    }
}

impl FromIterator<String> for Languages {
    fn from_iter<I: IntoIterator<Item = String>>(names: I) -> Self {
        Self(names.into_iter().collect())
    }
}

/// Finds the languages of one paragraph's words, asking once for the
/// paragraph and once for each sentence. Start a new one after any edit.
#[derive(Default)]
pub struct LanguageScan {
    paragraph: Option<Languages>,
    sentence: Range<usize>,
    languages: Languages,
}

impl LanguageScan {
    /// The languages for the word at byte `at` of the paragraph `text`: its
    /// sentence's and its paragraph's. A short sentence can be mistaken for
    /// another language, and a quotation is not in the paragraph's.
    pub fn at(
        &mut self,
        text: &str,
        at: usize,
        mut detect: impl FnMut(&str) -> Languages,
    ) -> &Languages {
        if !self.sentence.contains(&at) {
            let paragraph = self
                .paragraph
                .get_or_insert_with(|| detect(&text[..text.floor_char_boundary(SAMPLE)]));
            self.sentence = sentence_around(text, at);
            self.languages = if self.sentence == (0..text.len()) {
                paragraph.clone()
            } else {
                detect(&text[self.sentence.clone()]).and(paragraph)
            };
        }
        &self.languages
    }
}

/// The sentence around byte `at`, no further than `REACH` each way.
fn sentence_around(text: &str, at: usize) -> Range<usize> {
    let from = text.ceil_char_boundary(at.saturating_sub(REACH));
    let to = text.floor_char_boundary(at.saturating_add(REACH));
    let start = sentence_ends(&text[from..at]).last();
    let end = sentence_ends(&text[at..to]).next();
    start.map_or(from, |i| from + i)..end.map_or(to, |i| at + i)
}

/// Where `text` goes on after the space that follows a sentence's end.
fn sentence_ends(text: &str) -> impl Iterator<Item = usize> + '_ {
    let mut ended = false;
    text.char_indices().filter_map(move |(i, c)| {
        let ends = ended && c.is_whitespace();
        // A closing quotation mark or bracket belongs to the sentence.
        ended = matches!(c, '.' | '!' | '?')
            || ended
                && matches!(
                    c,
                    '"' | '\'' | ')' | ']' | '\u{2019}' | '\u{201D}' | '\u{BB}'
                );
        ends.then_some(i + c.len_utf8())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Languages {
        list.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn a_language_is_checked_as_the_person_writes_it() {
        let preferred = ["en_GB", "fr", "en_AU"].map(str::to_string);
        let choose = |found, text| Languages::chosen(found, &preferred, text);
        assert_eq!(choose("en", "Colour"), names(&["en_GB", "en_AU"]));
        assert_eq!(choose("fr", "le chat est noir"), names(&["fr"]));
        assert_eq!(choose("fr", "Apache POI"), names(&[]), "too short to trust");
        assert_eq!(choose("ja", "one two three four"), names(&[]), "not used");
        assert_eq!(choose("und", "one two three four"), names(&[]));
    }

    #[test]
    fn sentences_end_at_a_stop_and_a_space() {
        let text = "It is 3.5 long. \u{201C}Is it?\u{201D} \u{C9}t\u{E9} ici";
        let of = |word: &str| &text[sentence_around(text, text.find(word).unwrap())];
        assert_eq!(of("It is"), "It is 3.5 long. ");
        assert_eq!(of("long"), "It is 3.5 long. ");
        assert_eq!(of("Is it"), "\u{201C}Is it?\u{201D} ");
        assert_eq!(of("ici"), "\u{C9}t\u{E9} ici");
        let long = "\u{E9}a".repeat(2000);
        assert!(sentence_around(&long, 3000).len() <= 2 * REACH);
    }

    #[test]
    fn a_word_gets_its_sentences_language_and_its_paragraphs() {
        let text = "Good day to you. Le chat dort. And good night.";
        let mut asked = Vec::new();
        let mut scan = LanguageScan::default();
        let mut at = |word: &str| {
            let detect = |s: &str| {
                asked.push(s.to_string());
                names(if s.starts_with("Le") {
                    &["fr"]
                } else {
                    &["en"]
                })
            };
            scan.at(text, text.find(word).unwrap(), detect).clone()
        };
        assert_eq!(at("Good"), names(&["en"]));
        assert_eq!(at("day"), names(&["en"]));
        assert_eq!(at("chat"), names(&["fr", "en"]));
        assert_eq!(at("dort"), names(&["fr", "en"]));
        assert_eq!(at("night"), names(&["en"]));
        assert_eq!(asked.len(), 4, "the paragraph and its three sentences");
    }
}
