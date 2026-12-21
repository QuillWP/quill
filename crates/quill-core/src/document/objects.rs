//! Pictures and other objects the text refers to by id.

use super::history::History;
use super::{Document, StoryId};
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

    /// A small, history-free document for editing one story in a pane.
    /// Picture bytes remain shared through `Arc`; unrelated body, note and
    /// header text is not copied into the pane merely to supply its fonts and
    /// page settings.
    pub fn copy_story_for_edit(&self, id: StoryId) -> Document {
        let mut out = Document::new();
        out.main = self.story(id).clone();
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
            author: self.author.clone(),
            palette_hidden: self.palette_hidden.clone(),
            history: History::default(),
            changes: Vec::new(),
            main_story_revision: super::history::next_main_story_revision(),
            saved_state: 0,
            pruning: false,
        }
    }

    /// A history-free copy containing only objects reachable from the text.
    /// Saving uses this so an image retained solely by Undo is not kept in
    /// the file after its last placement has been deleted.
    pub fn compact_for_save(&self) -> Document {
        self.snapshot_for_save().compact_owned_for_save()
    }

    /// Compact a document the caller owns without cloning its stories.
    pub fn compact_owned_for_save(self) -> Document {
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
        out.forget_unused_citations();
        out.forget_unused_note_details();
        out.prune_lists();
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
    pub(crate) fn each_paragraph_mut(&mut self, f: &mut impl FnMut(&mut Paragraph)) {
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
