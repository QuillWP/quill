//! Plain text in and out, and the counts the status bar shows.

use crate::document::{Document, StoryId};
use crate::para::chars;
use crate::story::Position;

/// A new document holding `text`, one paragraph per line, in Normal.
pub fn from_plain_text(text: &str) -> Document {
    let mut doc = Document::new();
    let chp = doc.styles.get(0).chp;
    // Strip a byte-order mark if the file had one.
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    doc.insert_plain(StoryId::Main, Position::new(0, 0), text, chp);
    doc.commit(Default::default());
    // Loading is not an edit the user can undo.
    doc.forget_history();
    doc
}

/// The document's main text with each paragraph mark written as `eol`.
/// Line breaks become `eol` too; page breaks become form feeds.
///
/// Tracked changes are taken as accepted: deleted text is left out.
/// Quill's own marks never reach the text: a footnote reference is its
/// number or mark, a citation is the text it shows, a field is named in
/// brackets as HTML export writes it (plain text has no pages to number,
/// and a date written now would be out of date when read), and comment
/// marks and pictures are left out.
pub fn to_plain_text(doc: &Document, eol: &str) -> String {
    let mut out = String::new();
    let accepted;
    let paras = if crate::tracking::any_changes(&doc.main.paras) {
        accepted = crate::tracking::accepted(&doc.main.paras);
        &accepted
    } else {
        &doc.main.paras
    };
    let notes = doc.note_labels(None);
    let citations = if doc.has_citations() {
        doc.citation_labels()
    } else {
        Default::default()
    };
    for (i, p) in paras.iter().enumerate() {
        for (at, c) in p.text.char_indices() {
            match c {
                '\u{000B}' => out.push_str(eol),
                '\u{00AD}' | chars::OBJECT | chars::ANNOTATION => {}
                '\u{00A0}' => out.push(' '),
                '\u{2011}' => out.push('-'),
                chars::FOOTNOTE => {
                    let id = p.chp_of_char(at).object;
                    out.push_str(notes.get(&id).map_or("", String::as_str));
                }
                chars::CITATION => {
                    let id = p.chp_of_char(at).object;
                    out.push_str(citations.get(&id).map_or("(?)", String::as_str));
                }
                chars::FIELD_PAGE => out.push_str("[Page]"),
                chars::FIELD_PAGES => out.push_str("[Pages]"),
                chars::FIELD_DATE => out.push_str("[Date]"),
                chars::FIELD_TIME => out.push_str("[Time]"),
                c => out.push(c),
            }
        }
        if i + 1 < paras.len() {
            out.push_str(eol);
        }
    }
    out
}

/// The document counts the status bar shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WordCount {
    /// Every character, counting each paragraph, cell and row mark as one.
    pub characters: usize,
    /// Runs of characters between spaces, tabs and marks.
    pub words: usize,
    /// Paragraphs containing something other than whitespace.
    pub paragraphs: usize,
}

pub fn word_count(doc: &Document) -> WordCount {
    // Deleted text doesn't count.
    let accepted;
    let story = if crate::tracking::any_changes(&doc.main.paras) {
        accepted = crate::story::Story {
            paras: crate::tracking::accepted(&doc.main.paras),
        };
        &accepted
    } else {
        &doc.main
    };
    WordCount {
        characters: story.char_count(),
        words: story.paras.iter().map(|p| words_in_text(&p.text)).sum(),
        paragraphs: story
            .paras
            .iter()
            .filter(|p| p.text.chars().any(|c| !c.is_whitespace()))
            .count(),
    }
}

fn words_in_text(text: &str) -> usize {
    text.split_whitespace().count()
}

/// What one paragraph adds to the document's counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ParaCount {
    pub characters: usize,
    pub words: usize,
    /// Holds something other than whitespace, so it counts as a paragraph.
    pub counted: bool,
    /// Holds a tracked change, so the paragraph cannot be counted alone: a
    /// deleted mark joins it to the next one.
    pub revised: bool,
}

pub fn para_count(p: &crate::para::Paragraph) -> ParaCount {
    ParaCount {
        characters: p.text.chars().count() + 1,
        words: words_in_text(&p.text),
        counted: p.text.chars().any(|c| !c.is_whitespace()),
        revised: crate::tracking::has_changes(p),
    }
}

/// The document's counts, kept per paragraph so an edit recounts only the
/// paragraphs it touched. The result is always what `word_count` gives.
///
/// Follow the document's change journal with `splice` (one call per
/// `Change` of the main story, in order, as the journal gives them), then
/// call `refresh` once before reading `count`. The paragraphs a splice adds
/// are counted at `refresh`, from the document as it is then, because the
/// journal's earlier steps no longer exist to be read.
#[derive(Clone, Debug, Default)]
pub struct StatusCounts {
    /// One per main paragraph; None until counted.
    paras: Vec<Option<ParaCount>>,
    /// The sum of the counted paragraphs.
    sum: WordCount,
    /// Counted paragraphs holding a tracked change.
    revised: usize,
    /// Every uncounted paragraph is in `first..end`.
    pending: (usize, usize),
}

impl StatusCounts {
    pub fn new(doc: &Document) -> Self {
        let mut counts = StatusCounts::default();
        counts.rebuild(doc);
        counts
    }

    fn rebuild(&mut self, doc: &Document) {
        *self = StatusCounts {
            paras: vec![None; doc.main.paras.len()],
            pending: (0, doc.main.paras.len()),
            ..StatusCounts::default()
        };
        self.refresh(doc);
    }

    fn add(&mut self, c: ParaCount, sign: isize) {
        let apply = |total: usize, n: usize| total.wrapping_add_signed(sign * n as isize);
        self.sum.characters = apply(self.sum.characters, c.characters);
        self.sum.words = apply(self.sum.words, c.words);
        self.sum.paragraphs = apply(self.sum.paragraphs, usize::from(c.counted));
        self.revised = apply(self.revised, usize::from(c.revised));
    }

    /// The main story's paragraphs `first..first + removed` were replaced
    /// by `inserted` new ones.
    pub fn splice(&mut self, first: usize, removed: usize, inserted: usize) {
        let len = self.paras.len();
        let first = first.min(len);
        let end = (first + removed).min(len);
        for c in self.paras[first..end]
            .iter()
            .flatten()
            .copied()
            .collect::<Vec<_>>()
        {
            self.add(c, -1);
        }
        self.paras
            .splice(first..end, std::iter::repeat_n(None, inserted));
        // Move the uncounted span with the paragraphs after the change.
        let (mut lo, mut hi) = self.pending;
        let shift = |at: usize| {
            if at >= end {
                at + inserted - (end - first)
            } else {
                at.min(first)
            }
        };
        if lo < hi {
            (lo, hi) = (shift(lo), shift(hi));
        }
        if inserted > 0 {
            if lo >= hi {
                (lo, hi) = (first, first + inserted);
            } else {
                (lo, hi) = (lo.min(first), hi.max(first + inserted));
            }
        }
        self.pending = if lo < hi { (lo, hi) } else { (0, 0) };
    }

    /// Count the paragraphs `splice` left uncounted, from `doc`.
    pub fn refresh(&mut self, doc: &Document) {
        if self.paras.len() != doc.main.paras.len() {
            // The journal and the document disagree: start again.
            *self = StatusCounts {
                paras: vec![None; doc.main.paras.len()],
                pending: (0, doc.main.paras.len()),
                ..StatusCounts::default()
            };
        }
        let (lo, hi) = self.pending;
        for i in lo..hi.min(self.paras.len()) {
            if self.paras[i].is_none() {
                let c = para_count(&doc.main.paras[i]);
                self.paras[i] = Some(c);
                self.add(c, 1);
            }
        }
        self.pending = (0, 0);
    }

    /// Whether the kept sum equals a recount of every paragraph (a test
    /// check: `count` hides a wrong sum while tracked changes exist).
    #[cfg(test)]
    fn sum_matches_paragraphs(&self, doc: &Document) -> bool {
        let mut total = WordCount::default();
        for p in &doc.main.paras {
            let c = para_count(p);
            total.characters += c.characters;
            total.words += c.words;
            total.paragraphs += usize::from(c.counted);
        }
        self.sum == total
    }

    /// The counts of the whole main story. Tracked changes are counted as
    /// if accepted, which needs the paragraphs together, so while any
    /// exist this counts the document in full.
    pub fn count(&self, doc: &Document) -> WordCount {
        if self.revised > 0 {
            word_count(doc)
        } else {
            self.sum
        }
    }
}

/// Words in a selection of the main story, with the same rules as the status bar's counts.
pub fn selected_words(doc: &Document, selection: crate::Selection) -> usize {
    let (start, end) = selection.range();
    let paras = &doc.main.paras[start.para..=end.para];
    if crate::tracking::any_changes(paras) {
        let frag = doc.copy(crate::StoryId::Main, start, end);
        return crate::tracking::accepted(&frag.paras)
            .iter()
            .map(|p| words_in_text(&p.text))
            .sum();
    }
    paras
        .iter()
        .enumerate()
        .map(|(i, para)| {
            let from = if i == 0 { start.offset } else { 0 };
            let to = if i + 1 == paras.len() {
                end.offset
            } else {
                para.text.len()
            };
            words_in_text(&para.text[from..to])
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::para::{Mark, Paragraph};
    use crate::props::{CharProps, ParaProps};

    /// Drive `StatusCounts` from the document's own change journal through
    /// edits, Undo and Redo, and compare it with a full recount each time.
    fn status_counts_match_a_full_recount(tracking: bool) {
        use crate::{Position, Selection};
        let mut doc = from_plain_text("alpha beta\n\n  \ngamma delta epsilon\nzeta");
        doc.props.track_changes = tracking;
        doc.take_changes();
        let mut counts = StatusCounts::new(&doc);
        let mut seed = 12345u32;
        let mut next = |n: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as usize % n.max(1)
        };
        let mut revised_seen = false;
        let words = ["a", " ", "two words", "  ", "x\ty", "end "];
        for step in 0..400 {
            let at = |next: &mut dyn FnMut(usize) -> usize, doc: &Document| {
                let para = next(doc.main.paras.len());
                Position::new(para, next(doc.main.paras[para].text.len() + 1))
            };
            let sel = Selection::default();
            doc.begin("t", sel);
            match next(6) {
                0 | 1 => {
                    let p = at(&mut next, &doc);
                    doc.insert_text(
                        StoryId::Main,
                        p,
                        words[next(words.len())],
                        CharProps::default(),
                    );
                }
                2 => {
                    let p = at(&mut next, &doc);
                    doc.split_paragraph(StoryId::Main, p);
                }
                3 | 4 => {
                    let (a, b) = (at(&mut next, &doc), at(&mut next, &doc));
                    doc.delete(StoryId::Main, a, b);
                }
                _ => {
                    doc.commit(sel);
                    if step % 2 == 0 {
                        doc.undo();
                    } else {
                        doc.redo();
                    }
                    doc.begin("t", sel);
                }
            }
            doc.commit(sel);
            // Several edits between refreshes, as a layout pass sees them.
            if step % 4 != 3 {
                continue;
            }
            for ch in doc.take_changes() {
                if ch.story == StoryId::Main {
                    counts.splice(ch.first, ch.removed, ch.inserted);
                }
            }
            // The journal alone must keep the vector in step, or `refresh`
            // would quietly start over and hide a wrong splice.
            assert_eq!(counts.paras.len(), doc.main.paras.len(), "step {step}");
            counts.refresh(&doc);
            assert_eq!(counts.count(&doc), word_count(&doc), "step {step}");
            assert!(counts.sum_matches_paragraphs(&doc), "step {step}");
            revised_seen |= counts.revised > 0;
        }
        assert_eq!(revised_seen, tracking, "tracked changes were exercised");
    }

    #[test]
    fn status_counts_match_a_full_recount_while_editing() {
        status_counts_match_a_full_recount(false);
    }

    #[test]
    fn status_counts_match_a_full_recount_with_tracked_changes() {
        status_counts_match_a_full_recount(true);
    }

    #[test]
    fn status_counts_start_over_when_the_journal_and_document_disagree() {
        let mut doc = from_plain_text("one two\nthree");
        let mut counts = StatusCounts::new(&doc);
        doc.main.paras.push(doc.main.paras[0].clone());
        counts.refresh(&doc);
        assert_eq!(counts.count(&doc), word_count(&doc));
    }

    #[test]
    fn selected_words_counts_partial_words_and_paragraphs() {
        use crate::{Position, Selection};

        let doc = from_plain_text("déjà deux\nthree four five");
        let start = Position::new(0, "dé".len());
        let end = Position::new(1, "three fo".len());
        assert_eq!(selected_words(&doc, Selection::new(end, start)), 4);
        assert_eq!(selected_words(&doc, Selection::caret(start)), 0);
    }

    #[test]
    fn plain_text_writes_what_quill_s_own_marks_show() {
        use crate::notes::AnnotationInfo;
        use crate::sources::{Citation, CitationEntry, Source, SourceKind};
        let mut doc = from_plain_text("Ab cd ef gh");
        let chp = doc.main.paras[0].chp_of_char(0);
        let at = |o: usize| Position::new(0, o);
        // From the end back, so each offset is still in the typed text.
        doc.insert_text(StoryId::Main, at(11), &chars::FIELD_TIME.to_string(), chp);
        doc.insert_text(StoryId::Main, at(9), &chars::FIELD_DATE.to_string(), chp);
        doc.insert_text(StoryId::Main, at(8), &chars::FIELD_PAGES.to_string(), chp);
        doc.insert_text(StoryId::Main, at(6), &chars::FIELD_PAGE.to_string(), chp);
        let mut source = Source::new("smith20", SourceKind::Book);
        source.title = "Writing".into();
        doc.add_source(source).unwrap();
        let cited = Citation {
            entries: vec![CitationEntry::new("smith20")],
        };
        let id = doc.insert_citation(at(5), chp, cited).unwrap();
        doc.insert_annotation(at(4), chp, AnnotationInfo::default());
        doc.insert_note(at(2), chp, Some("*".into()));
        doc.insert_note(at(1), chp, None);
        let shown = doc.citation_labels()[&id].clone();
        assert!(!shown.is_empty());
        assert_eq!(
            to_plain_text(&doc, "\n"),
            format!("A1b* cd{shown} [Page]ef[Pages] [Date]gh[Time]")
        );
    }

    #[test]
    fn round_trip_lines() {
        let doc = from_plain_text("One\r\nTwo\rThree\nFour");
        let texts: Vec<_> = doc.main.paras.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["One", "Two", "Three", "Four"]);
        assert_eq!(to_plain_text(&doc, "\n"), "One\nTwo\nThree\nFour");
        assert!(!doc.is_modified());
        assert!(doc.undo_label().is_none());
    }

    #[test]
    fn trailing_newline_makes_final_empty_paragraph() {
        let doc = from_plain_text("One\n");
        assert_eq!(doc.main.paras.len(), 2);
        assert_eq!(to_plain_text(&doc, "\n"), "One\n");
    }

    /// The same document counted by the original: 100
    /// characters, 17 words, 7 nonblank paragraphs.
    #[test]
    fn matches_original_count() {
        let mut doc = from_plain_text(
            "Hello Text. The Quick brown fox!\nSecond paragraph, with 123 numbers.\n\tTabbed text.",
        );
        let cell = |t: &str, mark| {
            let mut p = Paragraph::with_text(t, CharProps::default(), ParaProps::default());
            p.mark = mark;
            p
        };
        // A 2 x 2 table, then the final empty paragraph. The B2 cell held
        // two extra symbol characters when the original counted it.
        let table = [
            cell("A1", Mark::CellEnd),
            cell("B1", Mark::CellEnd),
            cell("", Mark::RowEnd),
            cell("A2", Mark::CellEnd),
            cell("B2\u{2022}\u{2022}", Mark::CellEnd),
            cell("", Mark::RowEnd),
            cell("", Mark::Paragraph),
        ];
        doc.main.paras.extend(table);
        let wc = word_count(&doc);
        assert_eq!(wc.words, 17);
        assert_eq!(wc.paragraphs, 7);
        assert_eq!(wc.characters, 100);
    }

    #[test]
    fn blank_and_whitespace_only_paragraphs_do_not_count() {
        let doc = from_plain_text("One\n\n \t\u{a0}\nTwo");
        let wc = word_count(&doc);
        assert_eq!(wc.words, 2);
        assert_eq!(wc.paragraphs, 2);
    }
}
