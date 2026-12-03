//! The stories: the main text, headers and footers by section, and
//! notes.

use super::formatting::intern;
use super::{Change, Document, StoryId};
use crate::para::Mark;
use crate::picture::Object;
use crate::props::CharProps;
use crate::story::Story;

impl Document {
    pub fn story(&self, id: StoryId) -> &Story {
        match id {
            StoryId::Main => &self.main,
            StoryId::Notes => &self.notes,
            StoryId::Annotations => &self.annotations,
            _ => self.header_story(self.header_section, id),
        }
    }

    /// A header or footer story to change, for `header_section`. A section
    /// sharing the one before's gets its own copy first, as typing into a
    /// Same As Previous header does in the original.
    pub(super) fn story_mut(&mut self, id: StoryId) -> &mut Story {
        match id {
            StoryId::Main => &mut self.main,
            StoryId::Notes => &mut self.notes,
            StoryId::Annotations => &mut self.annotations,
            _ => {
                let k = self.header_section.min(self.sections().len() - 1);
                if k == 0 {
                    return &mut self.headers[id.header_index()];
                }
                if self.nth_section(k).headers.is_none() {
                    let own = self.headers_of(k).to_vec();
                    self.nth_section_mut(k).headers = Some(std::sync::Arc::new(own));
                }
                let set = self.nth_section_mut(k).headers.as_mut().unwrap();
                &mut std::sync::Arc::make_mut(set)[id.header_index()]
            }
        }
    }

    /// The section whose headers and footers section `k` shows: itself if
    /// it has its own, otherwise the nearest one before that has.
    pub fn header_source(&self, k: usize) -> usize {
        let paras = &self.main.paras;
        let mut source = 0;
        let mut s = 0;
        for (i, p) in paras.iter().enumerate() {
            if s > k {
                return source;
            }
            if p.mark == Mark::SectionBreak && i + 1 < paras.len() {
                let props = p.section.as_deref().unwrap_or(&self.section);
                if s > 0 && props.headers.is_some() {
                    source = s;
                }
                s += 1;
            }
        }
        if s > 0 && s <= k && self.section.headers.is_some() {
            source = s;
        }
        source
    }

    /// For each section, the section whose headers and footers it shows and
    /// those headers and footers: `header_source` and `headers_of` for every
    /// section in one pass over the text, for loops that ask about each page.
    pub fn header_sets(&self) -> Vec<(usize, &[Story])> {
        let paras = &self.main.paras;
        let breaks = paras
            .iter()
            .enumerate()
            .filter(|(i, p)| p.mark == Mark::SectionBreak && i + 1 < paras.len())
            .map(|(_, p)| p.section.as_deref().unwrap_or(&self.section));
        let mut current: (usize, &[Story]) = (0, &self.headers);
        let mut out = Vec::new();
        for (s, props) in breaks.chain(std::iter::once(&self.section)).enumerate() {
            if s > 0
                && let Some(own) = props.headers.as_deref()
            {
                current = (s, own.as_slice());
            }
            out.push(current);
        }
        out
    }

    /// Every header and footer story the document stores, for scans of the
    /// whole document: the first section's, then each later section's own
    /// set. A section that shows the one before's (Same As Previous) stores
    /// none, and a set shared between sections is visited once.
    /// `story` and `header_story` show one section's headers instead.
    pub fn stored_header_stories(&self) -> impl Iterator<Item = &Story> {
        let mut seen: Vec<*const Vec<Story>> = Vec::new();
        let own = self
            .main
            .paras
            .iter()
            .filter_map(|p| p.section.as_deref())
            .chain(std::iter::once(&self.section))
            .filter_map(|section| section.headers.as_ref())
            .filter(move |set| {
                let at = std::sync::Arc::as_ptr(set);
                let first = !seen.contains(&at);
                if first {
                    seen.push(at);
                }
                first
            })
            .flat_map(|set| set.iter());
        self.headers.iter().chain(own)
    }

    /// `stored_header_stories` to change in place, for a rewrite over the
    /// whole document. A set that other sections share is copied first, so
    /// each section's set is changed.
    pub fn for_each_stored_header_story_mut(&mut self, mut f: impl FnMut(&mut Story)) {
        self.headers.iter_mut().for_each(&mut f);
        let sections = self
            .main
            .paras
            .iter_mut()
            .filter_map(|p| p.section.as_deref_mut())
            .chain(std::iter::once(&mut self.section));
        for section in sections {
            if let Some(set) = section.headers.as_mut() {
                std::sync::Arc::make_mut(set).iter_mut().for_each(&mut f);
            }
        }
    }

    /// The headers and footers section `k` shows.
    pub fn headers_of(&self, k: usize) -> &[Story] {
        match self.header_source(k) {
            0 => &self.headers,
            s => self
                .nth_section(s)
                .headers
                .as_deref()
                .map_or(&self.headers, |v| v),
        }
    }

    /// Header or footer `id` as section `k` shows it.
    pub fn header_story(&self, k: usize, id: StoryId) -> &Story {
        &self.headers_of(k)[id.header_index()]
    }

    /// Whether section `k` has headers and footers of its own (the first
    /// always has).
    pub fn has_own_headers(&self, k: usize) -> bool {
        k == 0 || self.nth_section(k).headers.is_some()
    }

    /// Same As Previous: section `k` gives up its own headers and footers
    /// and shows the section before's, as one undoable change.
    pub fn link_headers(&mut self, k: usize) {
        if k == 0 || !self.has_own_headers(k) {
            return;
        }
        let at = *self.sections()[k.min(self.sections().len() - 1)].start();
        self.format_sections(at, at, |s| s.headers = None);
        for id in StoryId::HEADERS {
            let n = self.header_story(k, id).paras.len();
            self.changes.push(Change {
                story: id,
                first: 0,
                removed: n,
                inserted: n,
            });
        }
    }

    /// Copy a story from another document of the same text (the header
    /// pane's copy), mapping its fonts by name into this document's table
    /// and bringing over the pictures it shows from that document's
    /// `objects`.
    pub fn import_story(
        &mut self,
        id: StoryId,
        story: &Story,
        fonts: &[String],
        objects: &[Object],
    ) {
        let mut story = story.clone();
        for p in &mut story.paras {
            let mut map = |c: &mut CharProps| {
                if let Some(name) = fonts.get(c.font as usize) {
                    c.font = intern(&mut self.fonts, name);
                }
            };
            let len = p.len();
            p.format_range(0, len, &mut map);
            map(&mut p.mark_chp);
            // A picture's number is its place in the other document's
            // list; give it one here (the same if it is already here). Only
            // pictures have one: on a footnote or comment mark the same
            // field is the note's id, and stays as it is.
            let pictures: Vec<(usize, usize)> = p
                .run_bounds()
                .filter(|&(a, b, _)| p.text[a..b].contains(crate::para::chars::OBJECT))
                .map(|(a, b, _)| (a, b))
                .collect();
            for (a, b) in pictures {
                p.format_range(a, b, &mut |c: &mut CharProps| {
                    if c.object != 0
                        && let Some(o) = objects.get(c.object as usize - 1)
                    {
                        c.object = self.add_object(o.clone());
                    }
                });
            }
        }
        self.set_story(id, story);
    }

    /// Whether a header or footer has nothing in it.
    pub fn story_is_empty(&self, id: StoryId) -> bool {
        let s = self.story(id);
        s.paras.len() == 1 && s.paras[0].text.is_empty()
    }

    /// Replace a header or footer wholesale, as the header pane does after
    /// editing its own copy. Not undoable here; the pane keeps its own undo.
    pub fn set_story(&mut self, id: StoryId, story: Story) {
        if *self.story(id) == story || story.paras.is_empty() {
            return;
        }
        let removed = self.story(id).paras.len();
        let inserted = story.paras.len();
        *self.story_mut(id) = story;
        self.changes.push(Change {
            story: id,
            first: 0,
            removed,
            inserted,
        });
        self.touch();
    }

    /// Every story there is, each once: the body, the notes, the
    /// annotations, and the headers and footers of each section that has
    /// its own (the first always does). A header is named by its section
    /// as well, since `StoryId::Header` alone means the one the header
    /// pane shows. Run a change to one in `in_header_section`.
    pub(crate) fn every_story(&self) -> Vec<(usize, StoryId)> {
        let mut out = vec![
            (0, StoryId::Main),
            (0, StoryId::Notes),
            (0, StoryId::Annotations),
        ];
        for k in 0..self.sections().len() {
            if self.has_own_headers(k) {
                out.extend(StoryId::HEADERS.map(|id| (k, id)));
            }
        }
        out
    }

    /// Run `f` with the header stories standing for section `k`'s, then
    /// put the pane's section back. Changes made in `f` are recorded
    /// against section `k`, so undo puts them back there.
    pub(crate) fn in_header_section<R>(&mut self, k: usize, f: impl FnOnce(&mut Self) -> R) -> R {
        let shown = std::mem::replace(&mut self.header_section, k);
        let out = f(self);
        self.header_section = shown;
        out
    }
}
