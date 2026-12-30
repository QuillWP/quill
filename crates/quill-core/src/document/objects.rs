//! Pictures and other objects the text refers to by id.

use super::history::History;
use super::{Document, StoryId};
use crate::numbering::Numbering;
use crate::para::{Paragraph, chars};
use crate::picture::{Object, Picture};
use crate::props::CharProps;
use crate::story::{Position, Story};

/// `Document::add_object`, for a caller that holds the stories too.
fn add_to(objects: &mut Vec<Object>, o: Object) -> u32 {
    if o == Object::Vacant {
        return 0;
    }
    if let Some(i) = objects.iter().position(|x| *x == o) {
        return i as u32 + 1;
    }
    if let Some(i) = objects.iter().position(|x| *x == Object::Vacant) {
        objects[i] = o;
        return i as u32 + 1;
    }
    objects.push(o);
    objects.len() as u32
}

impl Document {
    /// Assign ids in paste order, reusing equal pictures and vacant slots
    /// as add_object does, without searching the document for every picture.
    pub(super) fn paste_objects(
        &mut self,
        objects: &[(u32, Object)],
    ) -> std::collections::HashMap<u32, u32> {
        use std::collections::HashMap;
        let mut ids = HashMap::new();
        if objects.len() <= 1 {
            for (old, obj) in objects {
                ids.insert(*old, self.add_object(obj.clone()));
            }
            return ids;
        }
        let mut known = HashMap::new();
        let mut vacant = Vec::new();
        for (i, obj) in self.objects.iter().enumerate() {
            match obj {
                Object::Picture(pic) => {
                    known.entry(pic).or_insert(i);
                }
                Object::Vacant => vacant.push(i),
            }
        }
        let mut slots = vacant.into_iter().chain(self.objects.len()..);
        let mut additions = Vec::new();
        for (old, obj) in objects {
            let id = match obj {
                Object::Vacant => 0,
                Object::Picture(pic) => {
                    let i = known.entry(pic).or_insert_with(|| {
                        let i = slots.next().unwrap();
                        additions.push((i, obj));
                        i
                    });
                    *i as u32 + 1
                }
            };
            ids.insert(*old, id);
        }
        for (i, obj) in additions {
            if i == self.objects.len() {
                self.objects.push(obj.clone());
            } else {
                self.objects[i] = obj.clone();
            }
        }
        ids
    }

    /// Call `change` on the paragraphs of every story, the sections' own
    /// headers and footers included: any of those counts as
    /// `StoryId::Header`. For readers: nothing is recorded to undo.
    pub fn for_each_story(
        &mut self,
        change: &mut dyn FnMut(&crate::StyleSheet, crate::StoryId, &mut [crate::Paragraph]),
    ) {
        use crate::StoryId;
        let styles = &self.styles;
        let stories = [
            (StoryId::Main, &mut self.main),
            (StoryId::Notes, &mut self.notes),
            (StoryId::Annotations, &mut self.annotations),
        ]
        .into_iter()
        .chain(self.headers.iter_mut().map(|h| (StoryId::Header, h)));
        let mut own = Vec::new();
        for (id, story) in stories {
            change(styles, id, &mut story.paras);
            let sections = story.paras.iter_mut().filter_map(|p| p.section.as_mut());
            own.extend(sections.filter_map(|s| s.headers.as_mut()));
        }
        own.extend(self.section.headers.as_mut());
        for story in own.into_iter().flat_map(std::sync::Arc::make_mut) {
            change(styles, StoryId::Header, &mut story.paras);
        }
    }

    /// Mark as direct formatting whatever about text in a character style
    /// neither that style nor the paragraph's gives it. A file can set such
    /// a thing in a place Quill has no layer for, a table style say, and
    /// text must keep its look when its styles are worked out again.
    /// Readers call this.
    pub fn settle_direct_formats(&mut self) {
        self.for_each_story(&mut |styles, _, paras| {
            let settle = |paragraph: crate::CharProps, c: &mut crate::CharProps| {
                if let Some(style) = styles.character(c.character_style) {
                    c.direct_format |= crate::character_styles::CharacterFormat::difference(
                        style.format.resolved(paragraph),
                        *c,
                    );
                }
            };
            // And the look a tracked change of format has it going back to.
            let settle_both = |paragraph, c: &mut crate::CharProps| {
                settle(paragraph, c);
                let styled = crate::revision::get(c.rev).and_then(|r| {
                    r.formatted
                        .as_ref()
                        .map(|(_, old)| old.character_style != 0)
                });
                if styled == Some(true) {
                    c.rev = crate::revision::update(c.rev, |r| {
                        if let Some((_, old)) = &mut r.formatted {
                            settle(paragraph, old);
                        }
                    });
                }
            };
            let mut last_mark = crate::CharProps::default();
            for p in paras {
                let base = styles.get(p.pap.style).chp;
                settle_both(base, &mut p.mark_chp);
                // A row's end looks as its last cell's does, whatever style
                // that cell's paragraph is in.
                let as_cell = crate::CharProps {
                    direct_format: last_mark.direct_format,
                    ..p.mark_chp
                };
                if p.mark == crate::Mark::RowEnd && as_cell == last_mark {
                    p.mark_chp = as_cell;
                }
                last_mark = p.mark_chp;
                let styled = |c: &crate::CharProps| c.character_style != 0 || c.rev != 0;
                if p.runs.iter().any(|r| styled(&r.chp)) {
                    p.format_range(0, p.len(), &mut |c| settle_both(base, c));
                }
            }
        });
    }

    /// A picture that sits inside linked text keeps the link on the picture
    /// itself, so copying the picture takes the link with it. A picture
    /// that already has a link of its own keeps that one. Readers call this
    /// for formats that only link text.
    pub fn move_picture_links(&mut self) {
        let Document {
            main,
            notes,
            annotations,
            headers,
            objects,
            ..
        } = self;
        let stories = [main, notes, annotations]
            .into_iter()
            .chain(headers.iter_mut());
        for story in stories {
            for para in &mut story.paras {
                let mut moved = Vec::new();
                for (offset, c) in para.text.char_indices() {
                    if c != crate::para::chars::OBJECT {
                        continue;
                    }
                    let chp = para.chp_of_char(offset);
                    if chp.link == 0 {
                        continue;
                    }
                    if let Some(Object::Picture(pic)) =
                        objects.get((chp.object as usize).wrapping_sub(1))
                        && pic.link.is_empty()
                        && pic.kept.is_none()
                    {
                        // Equal pictures share one object, and the others
                        // are not linked: this place gets its own.
                        let mut linked = pic.clone();
                        linked.link = crate::link::url(chp.link);
                        let id = add_to(objects, Object::Picture(linked));
                        moved.push((offset, id));
                    }
                }
                for (offset, id) in moved {
                    para.format_range(
                        offset,
                        offset + crate::para::chars::OBJECT.len_utf8(),
                        &mut |c| {
                            c.link = 0;
                            c.object = id;
                        },
                    );
                }
            }
        }
    }

    /// The object an object character names.
    pub fn object(&self, id: u32) -> Option<&Object> {
        match self.objects.get((id as usize).checked_sub(1)?)? {
            Object::Vacant => None,
            object => Some(object),
        }
    }

    pub fn picture(&self, id: u32) -> Option<&Picture> {
        match self.object(id)? {
            Object::Picture(p) => Some(p),
            Object::Vacant => None,
        }
    }

    /// Whether the text holds an object from Word that Quill keeps but cannot
    /// show, which only .qwp and .docx can hold.
    pub fn has_kept_objects(&self) -> bool {
        let mut found = false;
        self.each_paragraph(&mut |p| {
            found = found
                || object_runs(p)
                    .filter_map(|(_, chp)| self.picture(chp.object))
                    .any(|pic| pic.kept.is_some());
        });
        found
    }

    /// The picture `id` as other formats write it: none for the mark of an
    /// object that floats over the text in Word, which only .docx can hold.
    pub fn exported_picture(&self, id: u32) -> Option<&Picture> {
        self.picture(id).filter(|p| !p.is_floating_mark())
    }

    /// A small, history-free document for editing one story in a pane.
    /// Picture bytes remain shared through `Arc`; unrelated body, note and
    /// header text is not copied into the pane merely to supply its fonts and
    /// page settings.
    pub fn copy_story_for_edit(&self, id: StoryId) -> Document {
        let mut out = Document::new();
        out.main = self.story(id).clone();
        out.main_is = id;
        out.fonts = self.fonts.clone();
        out.styles = self.styles.clone();
        out.props = self.props.clone();
        // Edits to annotations are never tracked (see `tracking`), and here
        // the annotations are this copy's main text.
        if id == StoryId::Annotations {
            out.props.track_changes = false;
        }
        out.section = self.section.clone();
        out.section.headers = None;
        out.header_section = self.header_section;
        out.objects = self.objects.clone();
        out.note_marks = self.note_marks.clone();
        out.annotation_info = self.annotation_info.clone();
        out.sources = self.sources.clone();
        out.citations = self.citations.clone();
        out.next_note = self.next_note;
        out.bookmarks = self.bookmarks.clone();
        out.forget_history();
        out
    }

    /// Add an object (or find the same one already there) and return its
    /// id.
    pub fn add_object(&mut self, o: Object) -> u32 {
        add_to(&mut self.objects, o)
    }

    /// Copy the live document for a background save without copying undo,
    /// redo, deleted-note storage, or pending layout notifications.
    /// Object numbers are preserved until the writer compacts the copy.
    pub fn snapshot_for_save(&self) -> Document {
        Document {
            main: self.main.clone(),
            fonts: self.fonts.clone(),
            font_alternates: self.font_alternates.clone(),
            styles: self.styles.clone(),
            props: self.props.clone(),
            section: self.section.clone(),
            headers: self.headers.clone(),
            header_section: 0,
            main_is: self.main_is,
            summary: self.summary.clone(),
            objects: self.objects.clone(),
            notes: self.notes.clone(),
            note_marks: self.note_marks.clone(),
            annotations: self.annotations.clone(),
            annotation_info: self.annotation_info.clone(),
            sources: self.sources.clone(),
            citations: self.citations.clone(),
            note_bank: Default::default(),
            next_note: self.next_note,
            controls: self.kept_controls(),
            bookmarks: self.bookmarks.clone(),
            author: self.author.clone(),
            palette_hidden: self.palette_hidden.clone(),
            history: History::default(),
            changes: Vec::new(),
            main_story_revision: super::history::next_main_story_revision(),
            saved_state: 0,
            pruning: false,
            refusal: None,
        }
    }

    /// A history-free copy containing only objects reachable from the text.
    /// Saving uses this so an image retained solely by Undo is not kept in
    /// the file after its last placement has been deleted.
    pub fn compact_for_save(&self) -> Document {
        self.snapshot_for_save().compact_owned_for_save()
    }

    /// The same with its lists as a file that has those of `file` needs them:
    /// see `place_lists`.
    pub fn compact_in_file(&self, file: &Numbering, known: &[Option<u32>]) -> Document {
        let mut out = self.snapshot_for_save();
        out.place_lists(file, known);
        out.compacted(true)
    }

    /// Compact a document the caller owns without cloning its stories.
    pub fn compact_owned_for_save(self) -> Document {
        let mut out = self.compacted(false);
        out.settle_bookmarks();
        out
    }

    fn compacted(self, keeps_lists: bool) -> Document {
        let mut ids = std::collections::BTreeSet::new();
        self.each_paragraph(&mut |p| {
            ids.extend(object_runs(p).map(|(_, chp)| chp.object));
        });
        ids.remove(&0);

        let mut map = vec![0; self.objects.len() + 1];
        let mut objects = Vec::new();
        for old in ids {
            if let Some(object) = self.object(old) {
                objects.push(object.clone());
                map[old as usize] = objects.len() as u32;
            }
        }
        let mut out = self;
        out.header_section = 0;
        out.objects = objects;
        out.note_bank.clear();
        out.history = History::default();
        out.changes.clear();
        out.saved_state = 0;
        out.pruning = false;
        out.refusal = None;
        out.forget_unused_citations();
        out.forget_unused_note_details();
        if !keeps_lists {
            out.prune_lists();
        }
        out.each_paragraph_mut(&mut |p| {
            let mut at: usize = 0;
            for r in &mut p.runs {
                let end = at.saturating_add(r.len).min(p.text.len());
                if p.text
                    .get(at..end)
                    .is_some_and(|t| t.contains(chars::OBJECT))
                {
                    r.chp.object = map.get(r.chp.object as usize).copied().unwrap_or(0);
                }
                at = end;
            }
        });
        out
    }

    /// Run `f` on every paragraph of every story: the body, notes,
    /// annotations, the headers and footers, and those of each section.
    pub(crate) fn each_paragraph(&self, f: &mut impl FnMut(&Paragraph)) {
        fn story(s: &Story, f: &mut impl FnMut(&Paragraph)) {
            for p in &s.paras {
                f(p);
                if let Some(section) = &p.section
                    && let Some(headers) = &section.headers
                {
                    headers.iter().for_each(|h| story(h, f));
                }
            }
        }
        for s in [&self.main, &self.notes, &self.annotations]
            .into_iter()
            .chain(&self.headers)
        {
            story(s, f);
        }
        if let Some(headers) = &self.section.headers {
            headers.iter().for_each(|h| story(h, f));
        }
    }

    /// `each_paragraph`, able to change them. Section headers shared with
    /// another copy of the document are copied first.
    pub fn each_paragraph_mut(&mut self, f: &mut impl FnMut(&mut Paragraph)) {
        fn story(s: &mut Story, f: &mut impl FnMut(&mut Paragraph)) {
            for p in &mut s.paras {
                f(p);
                if let Some(section) = &mut p.section
                    && let Some(headers) = &mut section.headers
                {
                    std::sync::Arc::make_mut(headers)
                        .iter_mut()
                        .for_each(|h| story(h, f));
                }
            }
        }
        for s in [&mut self.main, &mut self.notes, &mut self.annotations]
            .into_iter()
            .chain(&mut self.headers)
        {
            story(s, f);
        }
        if let Some(headers) = &mut self.section.headers {
            std::sync::Arc::make_mut(headers)
                .iter_mut()
                .for_each(|h| story(h, f));
        }
    }

    /// Insert a picture at `at` in the format `chp`. Returns the position
    /// after it.
    pub fn insert_picture(
        &mut self,
        story: StoryId,
        at: Position,
        pic: Picture,
        chp: CharProps,
    ) -> Position {
        let id = self.add_object(Object::Picture(pic));
        let chp = CharProps { object: id, ..chp };
        self.insert_text(story, at, &chars::OBJECT.to_string(), chp)
    }

    /// Replace the picture whose character starts at `at` (after scaling
    /// or cropping it).
    pub fn set_picture(&mut self, story: StoryId, at: Position, pic: Picture) {
        let id = self.add_object(Object::Picture(pic));
        let end = Position::new(at.para, at.offset + chars::OBJECT.len_utf8());
        self.format_chars(story, at, end, |c| c.object = id);
    }
}

/// The runs of `p` that hold an object character, with their format.
fn object_runs(p: &Paragraph) -> impl Iterator<Item = (std::ops::Range<usize>, &CharProps)> {
    p.run_bounds()
        .filter(|(s, e, _)| {
            p.text
                .get(*s..*e)
                .is_some_and(|t| t.contains(chars::OBJECT))
        })
        .map(|(s, e, chp)| (s..e, chp))
}
