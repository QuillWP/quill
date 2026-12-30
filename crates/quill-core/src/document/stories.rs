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
    /// Same as Previous header does in the original.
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
    /// set. A section that shows the one before's (Same as Previous) stores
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

    /// Same as Previous: section `k` gives up its own headers and footers
    /// and shows the section before's, as one undoable change.
    pub fn link_headers(&mut self, k: usize) {
        if k == 0 || !self.has_own_headers(k) {
            return;
        }
        let at = *self.sections()[k.min(self.sections().len() - 1)].start();
        self.format_sections(at, at, |s| s.headers = None);
        for id in StoryId::HEADERS {
            let n = self.header_story(k, id).paras.len();
            self.log_change(Change {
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
        let story = self.own_story(story.clone(), fonts, objects);
        self.set_story(id, story);
    }

    /// `story` with this document's numbers for its fonts and pictures.
    pub(crate) fn own_story(
        &mut self,
        mut story: Story,
        fonts: &[String],
        objects: &[Object],
    ) -> Story {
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
        story
    }

    /// Whether a header or footer has nothing in it.
    pub fn story_is_empty(&self, id: StoryId) -> bool {
        let s = self.story(id);
        s.paras.len() == 1 && s.paras[0].text.is_empty()
    }

    /// Replace a story wholesale, outside the history. Steps made for the
    /// story as it was are forgotten: see `replaced`. For a pane's text there
    /// is `take_pane_story`, which Undo takes back.
    pub fn set_story(&mut self, id: StoryId, story: Story) {
        if self.story(id).is_the_very(&story) || story.paras.is_empty() {
            return;
        }
        self.end_visit();
        self.put_story(id, story);
        self.forget_outdated_steps(id);
        self.touch();
    }

    /// Put `story` in place of story `id` and have it laid out again. The
    /// caller sees to the history.
    pub(super) fn put_story(&mut self, id: StoryId, story: Story) {
        if self.story(id).is_the_very(&story) || story.paras.is_empty() {
            return;
        }
        let removed = self.story(id).paras.len();
        let inserted = story.paras.len();
        *self.story_mut(id) = story;
        self.log_change(Change {
            story: id,
            first: 0,
            removed,
            inserted,
        });
    }

    /// `set_story`, for a section that has headers and footers of its own
    /// even while they say what the section before's do.
    pub fn set_own_story(&mut self, id: StoryId, story: Story) {
        self.story_mut(id);
        self.set_story(id, story);
    }

    /// The headers and footers that section `k` has of its own, to change in
    /// place outside undo, in `StoryId::HEADERS` order.
    pub fn own_headers_mut(&mut self, k: usize) -> Option<&mut Vec<Story>> {
        if k == 0 {
            return Some(&mut self.headers);
        }
        if k >= self.sections().len() || !self.has_own_headers(k) {
            return None;
        }
        let set = self.nth_section_mut(k).headers.as_mut()?;
        Some(std::sync::Arc::make_mut(set))
    }

    /// Give each section the headers and footers it has in `other`. False,
    /// with nothing changed, if that has not as many sections.
    pub fn take_headers_of(&mut self, other: &Document) -> bool {
        let sets = |doc: &Document| -> Vec<_> {
            let sections = doc.sections();
            let sections = (0..sections.len()).zip(&sections);
            let last = sections.len() - 1;
            let props = sections.map(|(k, at)| match k {
                k if k == last => Some(doc.section.headers.clone()),
                _ => {
                    let section = doc.main.paras[*at.end()].section.as_deref();
                    section.map(|section| section.headers.clone())
                }
            });
            props.collect()
        };
        let (own, others) = (sets(self), sets(other));
        let alike = |(a, b): (&Option<_>, &Option<_>)| a.is_some() == b.is_some();
        if own.len() != others.len() || !own.iter().zip(&others).all(alike) {
            return false;
        }
        for (at, set) in self.sections().iter().zip(others) {
            let Some(set) = set else {
                continue;
            };
            if *at.end() + 1 == self.main.paras.len() {
                self.section.headers = set;
            } else if let Some(section) = &mut self.main.paras[*at.end()].section {
                section.headers = set;
            }
        }
        self.headers.clone_from(&other.headers);
        true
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
