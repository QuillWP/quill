//! Citations in copied and pasted text. A citation mark names an entry in
//! its own document's citation table, so a copy carries the citations its
//! marks name, the sources those cite and the text each showed. Pasting
//! gives every citation a new id in the document it lands in, adds the
//! sources it lacks, and turns a citation into the text it showed where a
//! citation cannot be (a header, footer or annotation) or when the document
//! holds the most citations it can.

use std::collections::{HashMap, HashSet};

use super::{Citation, Source, same_work};
use crate::document::{Document, StoryId};
use crate::limits;
use crate::notes::NoteCopy;
use crate::para::{Paragraph, chars};
use crate::props::CharProps;

/// A citation as it was copied: its id in the document it came from, what
/// it names, and the text it showed there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CitationCopy {
    pub id: u32,
    pub citation: Citation,
    pub shown: String,
}

/// The ids the citation marks in `paras` name, each once, in text order.
pub fn copied_citation_ids<'a>(paras: impl IntoIterator<Item = &'a Paragraph>) -> Vec<u32> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for p in paras {
        if !p.text.contains(chars::CITATION) {
            continue;
        }
        for (off, c) in p.text.char_indices() {
            if c == chars::CITATION {
                let id = p.chp_of_char(off).object;
                if seen.insert(id) {
                    out.push(id);
                }
            }
        }
    }
    out
}

/// Each citation mark in `p` that `shown` gives text for becomes that text,
/// in the mark's format.
pub(crate) fn marks_to_text(p: &mut Paragraph, mut shown: impl FnMut(u32) -> Option<String>) {
    if !p.text.contains(chars::CITATION) {
        return;
    }
    let marks: Vec<usize> = p
        .text
        .char_indices()
        .filter(|&(_, c)| c == chars::CITATION)
        .map(|(at, _)| at)
        .collect();
    // From the end, so earlier offsets stay right.
    for at in marks.into_iter().rev() {
        let chp = p.chp_of_char(at);
        let Some(text) = shown(chp.object) else {
            continue;
        };
        p.remove(at, at + chars::CITATION.len_utf8());
        p.insert(at, &text, CharProps { object: 0, ..chp });
    }
}

/// Each citation mark in `p` whose id `map` names gets the new id.
fn renumber_marks(p: &mut Paragraph, map: &HashMap<u32, u32>) {
    if !p.text.contains(chars::CITATION) {
        return;
    }
    let spans: Vec<(usize, usize)> = p
        .run_bounds()
        .filter(|(s, e, _)| p.text[*s..*e].contains(chars::CITATION))
        .map(|(s, e, _)| (s, e))
        .collect();
    for (s, e) in spans {
        p.format_range(s, e, &mut |c| {
            if let Some(new) = map.get(&c.object) {
                c.object = *new;
            }
        });
    }
}

impl Document {
    /// The citations the marks in `paras` and `notes` name, with the text
    /// each shows here, and the sources they cite: what a copy of that text
    /// needs to show the same citations in another document.
    pub(crate) fn citations_for(
        &self,
        paras: &[Paragraph],
        notes: &[NoteCopy],
    ) -> (Vec<CitationCopy>, Vec<Source>) {
        let ids = copied_citation_ids(paras.iter().chain(notes.iter().flat_map(|n| &n.paras)));
        if ids.is_empty() || self.citations.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let labels = self.citation_labels();
        let mut copies = Vec::new();
        let mut tags = HashSet::new();
        let mut sources = Vec::new();
        for id in ids {
            let Some(c) = self.citations.get(&id) else {
                continue;
            };
            for e in &c.entries {
                if tags.insert(e.tag.clone())
                    && let Some(s) = self.source(&e.tag)
                {
                    sources.push(s.clone());
                }
            }
            copies.push(CitationCopy {
                id,
                citation: c.clone(),
                shown: labels.get(&id).cloned().unwrap_or_default(),
            });
        }
        (copies, sources)
    }

    /// Make the pasted citations in `paras` and `notes` this document's
    /// own, for text going into `story`. Call it inside the paste's undo
    /// step: the sources and citations it adds undo with the paste.
    pub(crate) fn adopt_citations(
        &mut self,
        story: StoryId,
        paras: &mut [Paragraph],
        notes: &mut [NoteCopy],
        copies: &[CitationCopy],
        sources: &[Source],
    ) {
        let ids = copied_citation_ids(paras.iter().chain(notes.iter().flat_map(|n| &n.paras)));
        if ids.is_empty() {
            return;
        }
        let story = match story {
            StoryId::Main => self.main_is,
            _ => story,
        };
        let live = matches!(story, StoryId::Main | StoryId::Notes);
        let tags = if live {
            self.adopt_sources(sources)
        } else {
            HashMap::new()
        };
        // An entry may only name a source here that is the work it named
        // there: one the paste brought or matched, or, for a tag that named
        // nothing there, a tag that names nothing here either. A source this
        // document had no room for leaves its citations as text.
        let pasted: HashSet<&str> = sources.iter().map(|s| s.tag.as_str()).collect();
        let keeps = |c: &Citation| {
            c.entries.iter().all(|e| {
                tags.contains_key(&e.tag)
                    || (!pasted.contains(e.tag.as_str()) && self.source(&e.tag).is_none())
            })
        };
        let kept: HashSet<u32> = copies
            .iter()
            .filter(|c| keeps(&c.citation))
            .map(|c| c.id)
            .collect();
        let mut room = limits::MAX_CITATIONS.saturating_sub(self.citation_ids().len());
        let mut next = self.fresh_citation_id();
        let mut map = HashMap::new();
        let mut shown = HashMap::new();
        for id in ids {
            let copy = copies.iter().find(|c| c.id == id);
            match copy {
                Some(copy) if live && room > 0 && kept.contains(&id) => {
                    let mut c = copy.citation.clone();
                    for e in &mut c.entries {
                        if let Some(t) = tags.get(&e.tag) {
                            e.tag.clone_from(t);
                        }
                    }
                    self.record_citation(next);
                    self.citations.insert(next, c);
                    map.insert(id, next);
                    next = next.saturating_add(1);
                    room -= 1;
                }
                // A mark that named nothing where it came from shows what
                // it showed there: a question mark.
                _ => {
                    let text = copy
                        .map(|c| c.shown.clone())
                        .filter(|t| !t.is_empty())
                        .unwrap_or_else(|| "(?)".into());
                    shown.insert(id, text);
                }
            }
        }
        let fix = |p: &mut Paragraph| {
            marks_to_text(p, |id| shown.get(&id).cloned());
            renumber_marks(p, &map);
        };
        paras.iter_mut().for_each(fix);
        for n in notes.iter_mut() {
            n.paras.iter_mut().for_each(fix);
        }
    }

    /// Add the pasted `sources` this document does not have. Returns, for
    /// each pasted tag, the tag the same work has here: its own, the tag of
    /// the same work already here, or a new one when another work has it.
    fn adopt_sources(&mut self, sources: &[Source]) -> HashMap<String, String> {
        let mut tags = HashMap::new();
        for s in sources {
            if let Some(here) = self.sources.iter().find(|x| same_work(x, s)) {
                tags.insert(s.tag.clone(), here.tag.clone());
                continue;
            }
            let mut added = s.clone();
            if self.source(&s.tag).is_some() {
                added.tag = self.free_tag(&s.tag);
            }
            let tag = added.tag.clone();
            if self.add_source(added).is_ok() {
                tags.insert(s.tag.clone(), tag);
            }
        }
        tags
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::{CitationEntry, Name, SourceKind};
    use crate::story::Position;
    use crate::{Selection, document::Fragment};

    fn source(tag: &str, last: &str) -> Source {
        let mut s = Source::new(tag, SourceKind::Book);
        s.title = format!("{last} on writing");
        s.year = "2020".into();
        s.authors = vec![Name::person(last, "Ann")];
        s
    }

    /// "Text here" citing `s` after "Text".
    fn citing(s: Source) -> Document {
        let mut d = crate::text::from_plain_text("Text here");
        let tag = s.tag.clone();
        d.add_source(s).unwrap();
        let chp = d.main.paras[0].chp_at(0);
        d.insert_citation(
            Position::new(0, 4),
            chp,
            Citation {
                entries: vec![CitationEntry::new(&tag)],
            },
        )
        .unwrap();
        d.forget_history();
        d
    }

    fn all(d: &Document) -> Fragment {
        let last = d.main.paras.len() - 1;
        d.copy(
            StoryId::Main,
            Position::new(0, 0),
            Position::new(last, d.main.paras[last].len()),
        )
    }

    fn paste(d: &mut Document, story: StoryId, frag: &Fragment) {
        d.begin("Paste", Selection::default());
        d.insert_fragment(story, Position::new(0, 0), frag);
        d.commit(Selection::default());
    }

    fn shown(d: &Document) -> Vec<String> {
        let labels = d.citation_labels();
        d.citation_ids()
            .iter()
            .map(|id| labels.get(id).cloned().unwrap_or_default())
            .collect()
    }

    #[test]
    fn a_pasted_citation_shows_its_own_source_in_another_document() {
        let from = citing(source("smith", "Smith"));
        let mut to = citing(source("jones", "Jones"));
        paste(&mut to, StoryId::Main, &all(&from));
        assert_eq!(shown(&to), ["(Smith, 2020)", "(Jones, 2020)"]);
        assert_eq!(to.sources.len(), 2);
        to.undo();
        assert_eq!(shown(&to), ["(Jones, 2020)"]);
        assert_eq!(
            to.sources.len(),
            1,
            "the added source undoes with the paste"
        );
    }

    #[test]
    fn a_taken_tag_gets_a_new_one_and_the_same_work_is_reused() {
        let from = citing(source("smith", "Smith"));
        // Another work under the same tag.
        let mut to = citing(source("smith", "Other"));
        paste(&mut to, StoryId::Main, &all(&from));
        assert_eq!(shown(&to), ["(Smith, 2020)", "(Other, 2020)"]);
        assert!(to.source("smitha").is_some());
        // The same work under another tag: no second copy of it.
        let mut same = citing({
            let mut s = source("smith", "Smith");
            s.tag = "s20".into();
            s
        });
        paste(&mut same, StoryId::Main, &all(&from));
        assert_eq!(same.sources.len(), 1);
        assert_eq!(shown(&same), ["(Smith, 2020)", "(Smith, 2020)"]);
    }

    #[test]
    fn a_copy_in_the_same_document_is_a_citation_of_its_own() {
        let mut d = citing(source("smith", "Smith"));
        let frag = all(&d);
        paste(&mut d, StoryId::Main, &frag);
        let ids = d.citation_ids();
        assert_eq!(ids.len(), 2);
        assert_ne!(ids[0], ids[1], "editing one must not edit the other");
        assert_eq!(d.sources.len(), 1);
    }

    #[test]
    fn where_citations_cannot_be_they_become_their_text() {
        let from = citing(source("smith", "Smith"));
        let mut to = crate::text::from_plain_text("Body");
        paste(&mut to, StoryId::Header, &all(&from));
        let header = &to.story(StoryId::Header).paras[0].text;
        assert!(header.contains("(Smith, 2020)"), "{header:?}");
        assert!(!header.contains(chars::CITATION));
        assert!(to.sources.is_empty() && to.citations.is_empty());
    }

    #[test]
    fn a_citation_of_a_missing_source_does_not_take_a_source_here() {
        let mut from = citing(source("smith", "Smith"));
        from.sources.clear();
        let mut to = citing(source("smith", "Jones"));
        paste(&mut to, StoryId::Main, &all(&from));
        let text = &to.main.paras[0].text;
        assert!(text.contains("(smith?)"), "{text:?}");
        assert_eq!(shown(&to), ["(Jones, 2020)"]);
    }

    #[test]
    fn a_source_with_no_room_leaves_its_citation_as_text() {
        let from = citing(source("smith", "Smith"));
        let mut to = citing(source("smith", "Jones"));
        while to.sources.len() < limits::MAX_SOURCES {
            let tag = format!("s{}", to.sources.len());
            to.sources.push(Source::new(&tag, SourceKind::Book));
        }
        paste(&mut to, StoryId::Main, &all(&from));
        assert!(to.main.paras[0].text.contains("(Smith, 2020)"));
        assert_eq!(shown(&to), ["(Jones, 2020)"]);
    }
}
