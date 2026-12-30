//! The content controls of a document (`crate::control`), and which edits they
//! allow. An edit that is not allowed changes nothing: the functions that take
//! text out or put it in ask first, `splice` looks at what all others do, and
//! `commit` takes back the whole of a step that had one.

use super::{Document, StoryId};
use crate::control::{
    Control, ControlId, Destination, Field, MAX_CONTROLS, Refusal, is_for_field, is_same_value,
};
use crate::para::Paragraph;
use crate::props::CharProps;
use crate::story::{Position, Selection};
use std::collections::HashMap;
use std::sync::Arc;

impl Document {
    /// Keep what `control` is, for anchors with the number returned. None if
    /// there are as many as there can be.
    pub fn add_control(&mut self, control: Control) -> Option<ControlId> {
        let id = ControlId::next().filter(|_| self.controls.len() < MAX_CONTROLS)?;
        self.controls.insert(id, Arc::new(control));
        Some(id)
    }

    pub fn control(&self, id: ControlId) -> Option<&Control> {
        self.controls.get(&id).map(|control| &**control)
    }

    /// Whether there may be controls in the main text.
    pub fn has_controls(&self) -> bool {
        !self.controls.is_empty()
    }

    /// The controls in the main text, in order.
    pub fn controls_in_text(&self) -> Vec<ControlId> {
        let paras = if self.controls.is_empty() {
            &[]
        } else {
            &self.main.paras[..]
        };
        let fields = paras.iter().flat_map(|p| p.controls.fields());
        fields.map(|field| field.id).collect()
    }

    /// Whether the controls in the text are the same as in `other`, by what they
    /// are and their order. Where they are is part of the text. One that is not
    /// in the text any more does not count.
    pub fn has_same_controls(&self, other: &Document) -> bool {
        let of = |doc: &Document| -> Vec<Option<Arc<Control>>> {
            let ids = doc.controls_in_text().into_iter();
            ids.map(|id| doc.controls.get(&id).cloned()).collect()
        };
        of(self) == of(other)
    }

    /// What those in the text are, for a copy that has no history.
    pub(super) fn kept_controls(&self) -> HashMap<ControlId, Arc<Control>> {
        let ids = self.controls_in_text().into_iter();
        ids.filter_map(|id| Some((id, self.controls.get(&id)?.clone())))
            .collect()
    }

    /// Set right how text in controls begins to look, where a file has it wrong.
    pub fn mend_looks(&mut self, mend: impl Fn(&mut CharProps)) {
        let controls = self.controls.values_mut();
        controls.for_each(|control| mend(&mut Arc::make_mut(control).look.0));
    }

    /// Forget which text is in controls, for a file that will not say it.
    pub fn forget_controls(&mut self) {
        let paras = self.main.paras.iter_mut();
        paras.for_each(|p| p.controls = Default::default());
        self.controls.clear();
    }

    /// The open step may take controls out.
    pub(super) fn let_controls_go(&mut self) {
        if let Some(step) = &mut self.history.open {
            step.handled.may_go = true;
        }
    }

    /// Why the edit just finished was not made, and the selection from before
    /// it. The text is as it was then.
    pub fn take_refusal(&mut self) -> Option<(Refusal, Selection)> {
        self.refusal.take()
    }

    /// The open step is not to be.
    pub(super) fn refuse(&mut self, why: Refusal) {
        if self.history.open.is_none() {
            self.begin("Edit", Selection::default());
        }
        if let Some(step) = &mut self.history.open {
            step.handled.refused.get_or_insert(why);
        }
    }

    /// Whether the open step has done what is not allowed, and will be taken back.
    pub fn is_refused(&self) -> bool {
        let step = self.history.open.as_ref();
        step.is_some_and(|step| step.handled.refused.is_some())
    }

    fn fields_of(&self, story: StoryId, para: usize) -> impl Iterator<Item = Field> + '_ {
        // Those of a pane's copy are in the main text of another document.
        let is_here = story == StoryId::Main && !self.controls.is_empty();
        let paras = if is_here { &self.main.paras[..] } else { &[] };
        paras
            .get(para)
            .into_iter()
            .flat_map(|p| p.controls.fields())
    }

    /// The control that text put in at `at` goes in: the one around that, or at
    /// an edge the one that the person is in or that the open step took text
    /// out of there.
    pub(super) fn owner(&self, story: StoryId, at: Position) -> Option<ControlId> {
        let step = self.history.open.as_ref();
        let to = step.and_then(|step| step.handled.destination);
        // Tracked deletions leave text there, so either end of it will do.
        let to = to.filter(|to| to.at.para == at.para).map(|to| to.id);
        let mut fields = self.fields_of(story, at.para);
        let is_around = |f: &Field| f.start < at.offset && at.offset < f.end;
        let field = fields.find(|f| is_around(f) || f.touches(at.offset) && to == Some(f.id));
        field.map(|field| field.id)
    }

    /// How text looks that goes in the control at `at`, as `owner` has it. None if
    /// it goes in none.
    pub fn look_in_control(&self, at: Position) -> Option<CharProps> {
        let id = self.owner(StoryId::Main, at)?;
        let step = self.history.open.as_ref();
        let to = step.and_then(|step| step.handled.destination);
        let to = to.filter(|to| to.id == id).map(|to| to.look);
        to.or_else(|| self.look_of(id, at))
    }

    /// The look of the text in control `id` at `at`, or the one it began with if
    /// there is none.
    fn look_of(&self, id: ControlId, at: Position) -> Option<CharProps> {
        let p = self.main.paras.get(at.para)?;
        let field = p.controls.field(id)?;
        Some(if field.is_empty() {
            self.control(id)?.look.0
        } else if at.offset <= field.start {
            p.chp_of_char(field.start)
        } else {
            p.chp_at(at.offset)
        })
    }

    /// How text typed at the insertion point `sel` looks, if that is in a
    /// control by more than its place.
    pub fn look_at_edge(&self, sel: Selection) -> Option<CharProps> {
        let id = sel.inside.filter(|_| sel.is_empty())?;
        self.look_of(id, sel.focus)
    }

    /// What the first text of a step that begins at `sel` goes in.
    pub(super) fn destination_of(&self, sel: Selection) -> Option<Destination> {
        let look = self.look_at_edge(sel)?;
        let (id, at) = (sel.inside?, sel.focus);
        let mut fields = self.fields_of(StoryId::Main, at.para);
        let is_there = fields.any(|f| f.id == id && f.touches(at.offset));
        is_there.then_some(Destination { id, at, look })
    }

    /// Text that the open step puts in the control `id` next to what it just did
    /// goes in at `at`.
    pub(super) fn go_on_in(&mut self, to: Option<Destination>) {
        if let Some(step) = &mut self.history.open {
            step.handled.destination = to;
        }
    }

    /// `sel`, once an edit put the insertion point there: in the control that the
    /// edit was in, if it is at an edge of that.
    pub fn placed(&self, sel: Selection) -> Selection {
        let step = self.history.open.as_ref();
        let to = step.and_then(|step| step.handled.destination);
        let is_there = |at: Position| at.para == sel.focus.para;
        let to = to.filter(|to| sel.is_empty() && sel.inside.is_none() && is_there(to.at));
        let field = to.and_then(|to| {
            let mut fields = self.fields_of(StoryId::Main, to.at.para);
            fields.find(|field| field.id == to.id)
        });
        let at_edge = |f: &Field| f.start == sel.focus.offset || f.end == sel.focus.offset;
        match field.filter(at_edge) {
            Some(field) => sel.within(Some(field.id)),
            None => sel,
        }
    }

    /// The insertion point `at` when the person moved it there from `from`: still
    /// in a control they were in, if it is at an edge of that, and in one with
    /// nothing in it, which has no other place to go to.
    pub fn moved_to(&self, at: Position, from: Selection) -> Selection {
        let (start, end) = from.range();
        let is_here = start.para == at.para && end.para == at.para;
        let was_in = |f: &Field| {
            let is_between = f.start < start.offset && start.offset < f.end;
            let is_selected = !from.is_empty() && f.holds(start.offset, end.offset);
            from.inside == Some(f.id) || is_here && (is_between || is_selected)
        };
        let mut fields = self.fields_of(StoryId::Main, at.para);
        let own = fields.find(|f| f.touches(at.offset) && (f.is_empty() || was_in(f)));
        Selection::caret(at).within(own.map(|field| field.id))
    }

    /// The control that the insertion point `sel` is in, or that has all of what
    /// `sel` selects.
    pub fn form_field_at(&self, sel: Selection) -> Option<Field> {
        let (start, end) = sel.range();
        let mut fields = self.fields_of(StoryId::Main, sel.focus.para);
        fields.find(|f| {
            if start != end {
                return start.para == end.para && f.holds(start.offset, end.offset);
            }
            f.start < start.offset && start.offset < f.end || Some(f.id) == sel.inside
        })
    }

    /// The text of the control that the insertion point `sel` is in.
    pub fn range_inside(&self, sel: Selection) -> Option<(Position, Position)> {
        let at = |offset| Position::new(sel.focus.para, offset);
        let field = self.form_field_at(Selection::caret(sel.focus).within(sel.inside))?;
        Some((at(field.start), at(field.end)))
    }

    /// The controls that begin or end at `at`, and None for what is typed there
    /// in none of them, in the order that the insertion point goes through them.
    /// Nothing if there are no such controls.
    pub fn places_at(&self, at: Position) -> Vec<Option<ControlId>> {
        let ends = |f: &Field| f.start == at.offset || f.end == at.offset;
        let fields = self.fields_of(StoryId::Main, at.para).filter(ends);
        // Text in none goes in after all that end there (`Anchors::insert`).
        let (mut before, after): (Vec<Field>, Vec<Field>) =
            fields.partition(|f| f.end == at.offset);
        if before.is_empty() && after.is_empty() {
            return Vec::new();
        }
        let after = after.iter().map(|f| Some(f.id));
        let before = before.drain(..).map(|f| Some(f.id));
        before.chain([None]).chain(after).collect()
    }

    /// Why `text` cannot go in control `id`.
    pub(super) fn why_not_put(&self, id: ControlId, text: &str) -> Option<Refusal> {
        let is_fixed = self.control(id).is_none_or(|control| control.lock.is_fixed);
        let is_line = text.chars().all(is_for_field);
        is_fixed
            .then_some(Refusal::Locked)
            .or((!is_line).then_some(Refusal::PlainText))
    }

    /// Why `start..end` of the text cannot be taken out: what there is in a field
    /// can go, but not with text next to it.
    pub fn why_not_deleted(
        &self,
        story: StoryId,
        start: Position,
        end: Position,
    ) -> Option<Refusal> {
        let (start, end) = (start.min(end), start.max(end));
        if start == end || self.controls.is_empty() {
            return None;
        }
        for para in start.para..=end.para {
            // Past the end of all in a paragraph that is joined to the next.
            let from = if para == start.para {
                Some(start.offset)
            } else {
                None
            };
            let to = if para == end.para {
                Some(end.offset)
            } else {
                None
            };
            for field in self.fields_of(story, para) {
                let is_beside = from.is_some_and(|from| field.end <= from)
                    || to.is_some_and(|to| to <= field.start);
                let holds = from.zip(to).is_some_and(|(from, to)| field.holds(from, to));
                if holds && !field.is_empty() {
                    return self.why_not_put(field.id, "");
                } else if !is_beside {
                    return Some(Refusal::Boundary);
                }
            }
        }
        None
    }

    /// Why `text` cannot take the place of `start..end`.
    pub fn why_not_replaced(
        &self,
        story: StoryId,
        (start, end): (Position, Position),
        text: &str,
    ) -> Option<Refusal> {
        let put = || {
            let control = self.destination_for(story, start, end).map(|to| to.id);
            self.why_not_put(control.or_else(|| self.owner(story, start))?, text)
        };
        self.why_not_deleted(story, start, end).or_else(put)
    }

    /// Whether there is a control with some of `start..end`, or with nothing in it
    /// between them.
    pub fn has_control_in(&self, story: StoryId, start: Position, end: Position) -> bool {
        !self.controls.is_empty()
            && (start.para..=end.para).any(|para| {
                let from = if para == start.para { start.offset } else { 0 };
                let to = if para == end.para {
                    end.offset
                } else {
                    usize::MAX
                };
                self.fields_of(story, para).any(|f| !f.is_beside(from, to))
            })
    }

    /// Where text goes that replaces `start..end`, if that is all in a control.
    pub(super) fn destination_for(
        &self,
        story: StoryId,
        start: Position,
        end: Position,
    ) -> Option<Destination> {
        let mut fields = self.fields_of(story, start.para);
        let holds = |f: &Field| !f.is_empty() && f.holds(start.offset, end.offset);
        let field = fields.find(|f| start.para == end.para && start < end && holds(f))?;
        Some(Destination {
            id: field.id,
            at: start,
            look: self.main.paras[start.para].chp_of_char(start.offset),
        })
    }

    /// Why the characters `start..end` cannot look another way.
    pub(super) fn why_not_formatted(
        &self,
        story: StoryId,
        start: Position,
        end: Position,
    ) -> Option<Refusal> {
        for para in start.para..=end.para {
            let from = if para == start.para { start.offset } else { 0 };
            let to = if para == end.para {
                end.offset
            } else {
                usize::MAX
            };
            let mut fields = self.fields_of(story, para);
            let is_fixed =
                |f: &Field| !f.is_beside(from, to) && self.why_not_put(f.id, "").is_some();
            if !self.controls.is_empty() && fields.any(|field| is_fixed(&field)) {
                return Some(Refusal::Locked);
            }
        }
        None
    }

    /// Look at what `new` in place of the paragraphs `first..first + remove` does to
    /// controls. Each is to be in one place, and what is in a locked one is to
    /// be the same. One can go to another place in more than one change of a step.
    pub(super) fn check_controls(
        &mut self,
        story: StoryId,
        (first, remove): (usize, usize),
        new: &[Paragraph],
    ) {
        if self.controls.is_empty() || story != StoryId::Main {
            return;
        }
        let old = &self.main.paras[first..first + remove];
        if old.iter().chain(new).all(|p| p.controls.is_empty()) {
            return;
        }
        let Some(step) = &mut self.history.open else {
            return;
        };
        let handled = &mut step.handled;
        let mut why = new
            .iter()
            .any(|p| !p.controls.fits(&p.text))
            .then_some(Refusal::Boundary);
        let mut was: HashMap<ControlId, (&Paragraph, Field)> = HashMap::new();
        for p in old {
            was.extend(p.controls.fields().map(|field| (field.id, (p, field))));
        }
        for (p, field) in new
            .iter()
            .flat_map(|p| p.controls.fields().map(move |f| (p, f)))
        {
            let is_fixed = (self.controls.get(&field.id)).is_none_or(|c| c.lock.is_fixed);
            let is_same = if let Some(old) = was.remove(&field.id) {
                !is_fixed || is_same_value(old, (p, field))
            } else if let Some(k) = handled.missing.iter().position(|(id, _)| *id == field.id) {
                let (id, value) = handled.missing.swap_remove(k);
                let end = value.len();
                let whole = Field { id, start: 0, end };
                !is_fixed || is_same_value((&value, whole), (p, field))
            } else {
                // It is in two places, or nothing is known of it.
                why = why.or(Some(Refusal::Boundary));
                true
            };
            why = why.or((!is_same).then_some(Refusal::Locked));
        }
        let gone = was.into_values();
        let gone = gone.map(|(p, field)| (field.id, p.slice(field.start, field.end)));
        handled.missing.extend(gone);
        handled.refused = handled.refused.or(why);
    }
}

#[cfg(test)]
mod tests;
