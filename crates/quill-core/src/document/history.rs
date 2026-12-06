//! Undo, redo and the record of changes: the steps each edit keeps,
//! what they cost, and whether the document differs from its saved state.

use super::{Change, Document, DocumentProps, SectionProps, StoryId, SummaryInfo, TYPING};
use crate::para::{Paragraph, chars};
use crate::picture::{Object, Picture};
use crate::story::{Selection, Story};
use crate::styles::StyleSheet;

#[derive(Clone, Debug)]
pub(super) struct Record {
    pub(super) story: StoryId,
    pub(super) first: usize,
    pub(super) old: Vec<Paragraph>,
    pub(super) new_len: usize,
    /// The style sheet as it was, when the step changed it.
    pub(super) sheet: Option<Box<StyleSheet>>,
    /// The last section's settings as they were, when the step changed
    /// them.
    pub(super) section: Option<Box<SectionProps>>,
    /// Page, margin, and document-wide settings as they were.
    pub(super) props: Option<Box<DocumentProps>>,
    /// Summary metadata as it was.
    pub(super) summary: Option<Box<SummaryInfo>>,
    /// The source list and citations as they were, when the step changed
    /// them.
    pub(super) refs: Option<Box<Refs>>,
    /// For a header or footer: the section whose it is.
    pub(super) hf_section: usize,
}

/// What a step changed about the sources and citations, to put back on
/// Undo: the whole source list, and the citations it touched.
#[derive(Clone, Debug, Default)]
pub(crate) struct Refs {
    pub(crate) sources: Option<Vec<crate::sources::Source>>,
    /// Each touched citation as it was; None if it did not exist.
    pub(crate) citations: Vec<(u32, Option<crate::sources::Citation>)>,
}

#[derive(Clone, Debug)]
pub(super) struct Step {
    pub(super) label: &'static str,
    pub(super) records: Vec<Record>,
    pub(super) before: Selection,
    pub(super) after: Selection,
    /// Identifies the document state this step produces, for "modified".
    pub(super) id: u64,
}

#[derive(Clone, Debug, Default)]
pub(super) struct History {
    pub(super) undo: Vec<Step>,
    redo: Vec<Step>,
    pub(super) open: Option<Step>,
    /// The top undo step may be extended by more typing.
    can_coalesce: bool,
    next_id: u64,
    /// State before the oldest retained undo step. This stops a document
    /// whose early history was trimmed from looking like a new empty file
    /// after every remaining step is undone.
    pub(super) base_id: u64,
}

const MIN_UNDO_STEPS: usize = 25;

const MAX_UNDO_STEPS: usize = 100;

const MAX_UNDO_BYTES: usize = 32 * 1024 * 1024;

fn story_owned_bytes(story: &Story) -> usize {
    story.paras.capacity() * std::mem::size_of::<Paragraph>()
        + story.paras.iter().map(paragraph_owned_bytes).sum::<usize>()
}

fn section_owned_bytes(section: &SectionProps) -> usize {
    let borders = section.page_borders.as_ref().map_or(0, |borders| {
        std::mem::size_of::<crate::document::PageBorders>()
            + borders
                .sides
                .iter()
                .flatten()
                .map(|side| side.style.capacity())
                .sum::<usize>()
    });
    borders
        + section.headers.as_ref().map_or(0, |headers| {
            headers.capacity() * std::mem::size_of::<Story>()
                + headers.iter().map(story_owned_bytes).sum::<usize>()
        })
}

fn paragraph_owned_bytes(p: &Paragraph) -> usize {
    p.text.capacity()
        + p.runs.capacity() * std::mem::size_of::<crate::para::Run>()
        + p.pap.tabs.capacity() * std::mem::size_of::<crate::props::TabStop>()
        + p.row.as_ref().map_or(0, |row| {
            std::mem::size_of::<crate::props::RowProps>()
                + row.cells.capacity() * std::mem::size_of::<crate::props::CellProps>()
        })
        + p.section.as_ref().map_or(0, |section| {
            std::mem::size_of::<SectionProps>() + section_owned_bytes(section)
        })
}

fn step_owned_bytes(step: &Step) -> usize {
    step.records.capacity() * std::mem::size_of::<Record>()
        + step
            .records
            .iter()
            .map(|record| {
                record.old.capacity() * std::mem::size_of::<Paragraph>()
                    + record.old.iter().map(paragraph_owned_bytes).sum::<usize>()
                    + record.sheet.as_ref().map_or(0, |sheet| {
                        std::mem::size_of::<StyleSheet>()
                            + sheet.characters.capacity()
                                * std::mem::size_of::<crate::character_styles::CharacterStyle>()
                            + sheet
                                .characters
                                .iter()
                                .map(|s| s.name.capacity())
                                .sum::<usize>()
                            + sheet.styles.capacity() * std::mem::size_of::<crate::styles::Style>()
                            + sheet
                                .styles
                                .iter()
                                .map(|style| {
                                    style.name.capacity()
                                        + style.pap.tabs.capacity()
                                            * std::mem::size_of::<crate::props::TabStop>()
                                })
                                .sum::<usize>()
                    })
                    + record.section.as_ref().map_or(0, |section| {
                        std::mem::size_of::<SectionProps>() + section_owned_bytes(section)
                    })
                    + record.summary.as_ref().map_or(0, |summary| {
                        summary.title.capacity()
                            + summary.subject.capacity()
                            + summary.author.capacity()
                            + summary.version.capacity()
                            + summary.keywords.capacity()
                    })
            })
            .sum::<usize>()
}

fn visit_object_ids(paras: &[Paragraph], ids: &mut std::collections::BTreeSet<u32>) {
    for p in paras {
        for (start, end, chp) in p.run_bounds() {
            if p.text[start..end].contains(chars::OBJECT) && chp.object != 0 {
                ids.insert(chp.object);
            }
        }
        if let Some(section) = &p.section {
            visit_section_object_ids(section, ids);
        }
    }
}

fn visit_section_object_ids(section: &SectionProps, ids: &mut std::collections::BTreeSet<u32>) {
    if let Some(headers) = &section.headers {
        for story in headers.iter() {
            visit_object_ids(&story.paras, ids);
        }
    }
}

fn visit_step_object_ids(step: &Step, ids: &mut std::collections::BTreeSet<u32>) {
    for record in &step.records {
        visit_object_ids(&record.old, ids);
        if let Some(section) = &record.section {
            visit_section_object_ids(section, ids);
        }
    }
}

impl Document {
    /// Whether `match_saved` can make the document `saved` as a step undo
    /// can take back.
    pub fn can_match_saved(&self, saved: &Document) -> bool {
        saved.fonts == self.fonts
            && saved.objects == self.objects
            && saved.headers.len() == self.headers.len()
    }

    /// Make the document what `saved` is, as one undoable step, after a
    /// save that did not keep it exactly. Only the paragraphs that differ
    /// are replaced. Returns false, changing nothing, when the fonts or
    /// pictures differ, since undo cannot put those back.
    pub fn match_saved(&mut self, saved: &Document, label: &'static str, sel: Selection) -> bool {
        if !self.can_match_saved(saved) {
            return false;
        }
        self.commit_open();
        self.begin(label, sel);
        if saved.styles != self.styles {
            self.record_sheet();
            self.styles = saved.styles.clone();
        }
        if saved.section != self.section {
            self.record_section();
            self.section = saved.section.clone();
        }
        self.change_document_props(saved.props.clone());
        let shown = std::mem::take(&mut self.header_section);
        let stories = [StoryId::Main, StoryId::Notes, StoryId::Annotations]
            .into_iter()
            .chain(StoryId::HEADERS.into_iter().take(saved.headers.len()));
        for id in stories {
            let want = match id {
                StoryId::Main => &saved.main,
                StoryId::Notes => &saved.notes,
                StoryId::Annotations => &saved.annotations,
                _ => &saved.headers[id.header_index()],
            };
            let have = &self.story(id).paras;
            let same = |(a, b): &(&Paragraph, &Paragraph)| a == b;
            let front = have.iter().zip(&want.paras).take_while(same).count();
            if front == have.len() && front == want.paras.len() {
                continue;
            }
            let room = have.len().min(want.paras.len()) - front;
            let back = have
                .iter()
                .rev()
                .zip(want.paras.iter().rev())
                .take(room)
                .take_while(same)
                .count();
            let remove = have.len() - front - back;
            let new = want.paras[front..want.paras.len() - back].to_vec();
            self.splice(id, front, remove, new);
        }
        self.header_section = shown;
        self.commit(sel);
        true
    }

    /// Paragraph changes since the last call.
    pub fn take_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.changes)
    }

    /// Start an undoable step. Every edit until `commit` undoes as one.
    pub fn begin(&mut self, label: &'static str, sel: Selection) {
        if self.history.open.is_some() {
            return;
        }
        self.history.can_coalesce = false;
        self.history.open = Some(Step {
            label,
            records: Vec::new(),
            before: sel,
            after: sel,
            id: 0,
        });
    }

    /// Start a typing step, joining the previous one if the user has kept
    /// typing at the same place.
    pub fn begin_typing(&mut self, sel: Selection) {
        if self.history.open.is_some() {
            return;
        }
        let joins = self.history.can_coalesce
            && self
                .history
                .undo
                .last()
                .is_some_and(|s| s.label == TYPING && s.after == sel);
        if joins {
            self.history.open = self.history.undo.pop();
        } else {
            self.begin(TYPING, sel);
        }
    }

    /// Finish the open step. Steps that changed nothing are dropped.
    pub fn commit(&mut self, sel: Selection) {
        let Some(mut step) = self.history.open.take() else {
            return;
        };
        if step.records.is_empty() {
            return;
        }
        step.after = sel;
        let continuing_typing = step.id != 0;
        if step.id == 0 {
            self.history.next_id += 1;
            step.id = self.history.next_id;
        }
        self.history.can_coalesce = step.label == TYPING;
        self.history.undo.push(step);
        let reclaim_redo_objects = self.history.redo.iter().any(|step| {
            let mut ids = std::collections::BTreeSet::new();
            visit_step_object_ids(step, &mut ids);
            !ids.is_empty()
        });
        self.history.redo.clear();
        if !continuing_typing || reclaim_redo_objects {
            self.trim_history(
                MIN_UNDO_STEPS,
                MAX_UNDO_STEPS,
                MAX_UNDO_BYTES,
                reclaim_redo_objects,
            );
        }
    }

    /// Bound history by both action count and owned memory. The newest
    /// `minimum` steps are unconditional, so even large edits remain useful;
    /// after that the byte budget decides how far back Undo can reach.
    pub(super) fn trim_history(
        &mut self,
        minimum: usize,
        maximum: usize,
        byte_budget: usize,
        mut reclaim_objects: bool,
    ) {
        while self.history.undo.len() > maximum.max(minimum) {
            let discarded = self.history.undo.remove(0);
            let mut ids = std::collections::BTreeSet::new();
            visit_step_object_ids(&discarded, &mut ids);
            reclaim_objects |= !ids.is_empty();
            self.history.base_id = discarded.id;
        }
        while self.history.undo.len() > minimum && self.undo_owned_bytes() > byte_budget {
            let discarded = self.history.undo.remove(0);
            let mut ids = std::collections::BTreeSet::new();
            visit_step_object_ids(&discarded, &mut ids);
            reclaim_objects |= !ids.is_empty();
            self.history.base_id = discarded.id;
        }
        if reclaim_objects {
            self.reclaim_unreachable_objects();
        }
    }

    fn live_object_ids(&self) -> std::collections::BTreeSet<u32> {
        let mut ids = std::collections::BTreeSet::new();
        visit_object_ids(&self.main.paras, &mut ids);
        visit_object_ids(&self.notes.paras, &mut ids);
        visit_object_ids(&self.annotations.paras, &mut ids);
        for story in &self.headers {
            visit_object_ids(&story.paras, &mut ids);
        }
        visit_section_object_ids(&self.section, &mut ids);
        for paras in self.note_bank.values() {
            visit_object_ids(paras, &mut ids);
        }
        ids
    }

    fn history_object_ids(&self) -> std::collections::BTreeSet<u32> {
        let mut ids = std::collections::BTreeSet::new();
        for step in self.history.undo.iter().chain(&self.history.redo) {
            visit_step_object_ids(step, &mut ids);
        }
        if let Some(step) = &self.history.open {
            visit_step_object_ids(step, &mut ids);
        }
        ids
    }

    pub(super) fn undo_owned_bytes(&self) -> usize {
        let mut total = self
            .history
            .undo
            .iter()
            .map(step_owned_bytes)
            .fold(0usize, usize::saturating_add);
        let history_ids = self.history_object_ids();
        let mut allocated = std::collections::HashSet::<(usize, usize)>::new();
        let mut remember = |picture: &Picture| {
            for bytes in std::iter::once(&picture.data).chain(picture.preview.iter()) {
                let allocation = (bytes.as_ptr() as usize, bytes.len());
                if allocated.insert(allocation) {
                    total = total.saturating_add(bytes.len());
                }
            }
        };
        for id in history_ids {
            if let Some(Object::Picture(picture)) = self.object(id) {
                remember(picture);
            }
        }
        total
    }

    pub(super) fn reclaim_unreachable_objects(&mut self) {
        let mut keep = self.live_object_ids();
        keep.extend(self.history_object_ids());
        for (index, object) in self.objects.iter_mut().enumerate() {
            if !keep.contains(&(index as u32 + 1)) {
                *object = Object::Vacant;
            }
        }
    }

    /// Stop the next typing from joining the last typing step, for example
    /// because the insertion point moved.
    pub fn break_typing(&mut self) {
        self.history.can_coalesce = false;
    }

    /// How many steps Undo can take back.
    pub fn undo_depth(&self) -> usize {
        self.history.undo.len()
    }

    pub fn undo_label(&self) -> Option<&'static str> {
        self.history.undo.last().map(|s| s.label)
    }

    pub fn redo_label(&self) -> Option<&'static str> {
        self.history.redo.last().map(|s| s.label)
    }

    /// Reopen the last undoable step, so edits made now undo with it. Used
    /// for changes that follow from an edit, like a live table of contents
    /// catching up. Starts a new step labeled `label` when there is none.
    pub fn continue_last(&mut self, label: &'static str, sel: Selection) {
        if self.history.open.is_some() {
            return;
        }
        match self.history.undo.pop() {
            Some(step) => self.history.open = Some(step),
            None => self.begin(label, sel),
        }
    }

    /// Undo the last step and return the selection from before it.
    pub fn undo(&mut self) -> Option<Selection> {
        self.commit_open();
        let step = self.history.undo.pop()?;
        let sel = step.before;
        let inverse = self.apply_inverse(step);
        self.history.redo.push(inverse);
        self.history.can_coalesce = false;
        Some(sel)
    }

    /// Redo the last undone step and return the selection after it.
    pub fn redo(&mut self) -> Option<Selection> {
        self.commit_open();
        let step = self.history.redo.pop()?;
        let inverse = self.apply_inverse(step);
        let sel = inverse.after;
        self.history.undo.push(inverse);
        self.history.can_coalesce = false;
        Some(sel)
    }

    /// Take back everything in the open step and drop it, leaving Undo
    /// and Redo as they were before `begin`. For a change that turns out
    /// not to be allowed partway through. A typing step that joined the
    /// last one is taken back whole, so call this only on a step begun
    /// with `begin`.
    pub fn abandon(&mut self) {
        if let Some(step) = self.history.open.take() {
            self.apply_inverse(step);
            self.history.can_coalesce = false;
        }
    }

    pub(super) fn commit_open(&mut self) {
        if let Some(step) = &self.history.open {
            let sel = step.after;
            self.commit(sel);
        }
    }

    /// Apply a step's records backwards, returning the step that reverses
    /// it. Undo turns an undo step into a redo step and vice versa.
    fn apply_inverse(&mut self, step: Step) -> Step {
        // A step can change the headers of several sections; the pane
        // stays on the one it showed.
        let shown = self.header_section;
        let mut records = Vec::with_capacity(step.records.len());
        for r in step.records.into_iter().rev() {
            if let Some(sheet) = r.sheet {
                let now = std::mem::replace(&mut self.styles, *sheet);
                records.push(Record {
                    story: r.story,
                    first: 0,
                    old: Vec::new(),
                    new_len: 0,
                    sheet: Some(Box::new(now)),
                    section: None,
                    props: None,
                    summary: None,
                    refs: None,
                    hf_section: 0,
                });
                continue;
            }
            if let Some(sec) = r.section {
                let now = std::mem::replace(&mut self.section, *sec);
                records.push(Record {
                    story: r.story,
                    first: 0,
                    old: Vec::new(),
                    new_len: 0,
                    sheet: None,
                    section: Some(Box::new(now)),
                    props: None,
                    summary: None,
                    refs: None,
                    hf_section: 0,
                });
                continue;
            }
            if let Some(props) = r.props {
                let now = std::mem::replace(&mut self.props, *props);
                records.push(Record {
                    story: r.story,
                    first: 0,
                    old: Vec::new(),
                    new_len: 0,
                    sheet: None,
                    section: None,
                    props: Some(Box::new(now)),
                    summary: None,
                    refs: None,
                    hf_section: 0,
                });
                continue;
            }
            if let Some(refs) = r.refs {
                let now = self.swap_refs(*refs);
                records.push(Record {
                    story: r.story,
                    first: 0,
                    old: Vec::new(),
                    new_len: 0,
                    sheet: None,
                    section: None,
                    props: None,
                    summary: None,
                    refs: Some(Box::new(now)),
                    hf_section: 0,
                });
                continue;
            }
            if let Some(summary) = r.summary {
                let now = std::mem::replace(&mut self.summary, *summary);
                records.push(Record {
                    story: r.story,
                    first: 0,
                    old: Vec::new(),
                    new_len: 0,
                    sheet: None,
                    section: None,
                    props: None,
                    summary: Some(Box::new(now)),
                    refs: None,
                    hf_section: 0,
                });
                continue;
            }
            // A header or footer goes back into the section it came from.
            if r.story != StoryId::Main && r.story.header_index_checked().is_some() {
                self.header_section = r.hf_section;
            }
            let story = self.story_mut(r.story);
            let new_len = r.old.len();
            let old: Vec<Paragraph> = story
                .paras
                .splice(r.first..r.first + r.new_len, r.old)
                .collect();
            self.changes.push(Change {
                story: r.story,
                first: r.first,
                removed: old.len(),
                inserted: new_len,
            });
            records.push(Record {
                story: r.story,
                first: r.first,
                old,
                new_len,
                sheet: None,
                section: None,
                props: None,
                summary: None,
                refs: None,
                hf_section: r.hf_section,
            });
        }
        self.header_section = shown;
        Step {
            label: step.label,
            records,
            before: step.before,
            after: step.after,
            id: step.id,
        }
    }

    /// Drop all undo history and count the document as unmodified. Used
    /// after loading a file.
    pub fn forget_history(&mut self) {
        self.history = History::default();
        self.saved_state = 0;
        self.changes.clear();
        self.reclaim_unreachable_objects();
    }

    /// Count the document as changed by something outside the undo
    /// history, such as its summary info.
    pub fn touch(&mut self) {
        self.saved_state = u64::MAX - 1;
    }

    /// True when the document differs from the last `mark_saved`.
    pub fn is_modified(&self) -> bool {
        self.state_id() != self.saved_state
    }

    pub fn mark_saved(&mut self) {
        self.commit_open();
        // Further typing must have its own state, rather than reuse the
        // saved typing step's identity and appear unchanged.
        self.break_typing();
        self.saved_state = self.state_id();
    }

    fn state_id(&self) -> u64 {
        let open = self
            .history
            .open
            .as_ref()
            .is_some_and(|s| !s.records.is_empty());
        if open {
            return u64::MAX;
        }
        self.history
            .undo
            .last()
            .map_or(self.history.base_id, |s| s.id)
    }

    /// Put back what `refs` saved and return what was there, for the
    /// opposite step.
    fn swap_refs(&mut self, refs: Refs) -> Refs {
        let mut now = Refs::default();
        if let Some(sources) = refs.sources {
            now.sources = Some(std::mem::replace(&mut self.sources, sources));
        }
        for (id, old) in refs.citations.into_iter().rev() {
            let current = match old {
                Some(c) => self.citations.insert(id, c),
                None => self.citations.remove(&id),
            };
            now.citations.push((id, current));
        }
        now
    }

    /// The open step's record of sources and citations, made if it has
    /// none, so the first change to them in a step saves what it was.
    fn refs_record(&mut self) -> &mut Refs {
        if self.history.open.is_none() {
            self.begin("Sources", Selection::default());
        }
        let step = self.history.open.as_mut().unwrap();
        let at = match step.records.iter().position(|r| r.refs.is_some()) {
            Some(at) => at,
            None => {
                step.records.push(Record {
                    story: StoryId::Main,
                    first: 0,
                    old: Vec::new(),
                    new_len: 0,
                    sheet: None,
                    section: None,
                    props: None,
                    summary: None,
                    refs: Some(Box::default()),
                    hf_section: 0,
                });
                step.records.len() - 1
            }
        };
        step.records[at].refs.as_mut().unwrap()
    }

    /// Save the source list in the open step before it changes.
    pub(crate) fn record_sources(&mut self) {
        let now = self.sources.clone();
        let refs = self.refs_record();
        if refs.sources.is_none() {
            refs.sources = Some(now);
        }
    }

    /// Save citation `id` in the open step before it changes or is made.
    pub(crate) fn record_citation(&mut self, id: u32) {
        let now = self.citations.get(&id).cloned();
        let refs = self.refs_record();
        if !refs.citations.iter().any(|(i, _)| *i == id) {
            refs.citations.push((id, now));
        }
    }

    /// Save the last section's settings in the open undo step, before
    /// changing them.
    pub(crate) fn record_section(&mut self) {
        if self.history.open.is_none() {
            self.begin("Section", Selection::default());
        }
        let sec = Box::new(self.section.clone());
        let step = self.history.open.as_mut().unwrap();
        if step.records.iter().any(|r| r.section.is_some()) {
            return;
        }
        step.records.push(Record {
            story: StoryId::Main,
            first: 0,
            old: Vec::new(),
            new_len: 0,
            sheet: None,
            section: Some(sec),
            props: None,
            summary: None,
            refs: None,
            hf_section: 0,
        });
    }

    /// Take the newest undo step out of the history without undoing it,
    /// for a change that belongs to the view rather than the document.
    /// The document then counts as modified only if it was before.
    pub fn forget_last_step(&mut self, was_modified: bool) {
        self.commit_open();
        self.history.undo.pop();
        self.history.can_coalesce = false;
        if was_modified {
            self.touch();
        } else {
            self.mark_saved();
        }
    }

    /// Save the style sheet in the open undo step, before changing it.
    pub(crate) fn record_sheet(&mut self) {
        if self.history.open.is_none() {
            self.begin("Style", Selection::default());
        }
        if self
            .history
            .open
            .as_ref()
            .unwrap()
            .records
            .iter()
            .any(|r| r.sheet.is_some())
        {
            return;
        }
        let sheet = Box::new(self.styles.clone());
        let step = self.history.open.as_mut().unwrap();
        step.records.push(Record {
            story: StoryId::Main,
            first: 0,
            old: Vec::new(),
            new_len: 0,
            sheet: Some(sheet),
            section: None,
            props: None,
            summary: None,
            refs: None,
            hf_section: 0,
        });
    }
}
