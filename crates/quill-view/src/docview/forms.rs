//! The fields of a form in the window: which one the insertion point is in, one
//! with nothing in it, and which side of an edge a click is on. All of it is
//! drawn over the text and takes no room in it, and none of it is printed.

use super::DocView;
use quill_base::canvas::{Canvas, Rect, color};
use quill_core::control::Field;
use quill_core::{Position, Selection};

/// How wide the box of a field with nothing in it is.
const EMPTY_WIDTH: f32 = 6.0;
/// How far beside such a box a click is still on it.
const NEAR: f32 = 2.0;

impl DocView {
    /// Where `field` of paragraph `para`, which has some text, is in document
    /// coordinates, by line.
    fn field_boxes(&self, para: usize, field: &Field) -> Vec<Rect> {
        let caret = |offset, upstream| self.caret_geometry(Position::new(para, offset), upstream);
        let lines = self.layout(para).lines.iter();
        let lines = lines.filter(|line| field.start < line.end && line.start < field.end);
        let boxes = lines.map(|line| {
            let (x0, y, h) = caret(field.start.max(line.start), false);
            let (x1, _, _) = caret(field.end.min(line.end), true);
            Rect::new(x0, y, x1 - x0, h)
        });
        boxes.filter(|at| at.w > 0.0).collect()
    }

    /// The fields of paragraph `para` with nothing in them, in order, each with a
    /// box around its place. If there are more in one place, those are side by
    /// side. All are worked out together, as there can be very many.
    fn empty_boxes(&self, para: usize) -> Vec<(Field, Rect)> {
        let fields = self.doc.main.paras[para].controls.fields();
        let empty: Vec<Field> = fields.filter(Field::is_empty).collect();
        let mut out = Vec::with_capacity(empty.len());
        for here in empty.chunk_by(|a, b| a.start == b.start) {
            let (x, y, h) = self.caret_geometry(Position::new(para, here[0].start), false);
            let left = x - here.len() as f32 / 2.0 * EMPTY_WIDTH;
            out.extend(here.iter().enumerate().map(|(k, field)| {
                let left = left + k as f32 * EMPTY_WIDTH;
                (*field, Rect::new(left, y, EMPTY_WIDTH, h))
            }));
        }
        out
    }

    /// Outline the field that has the insertion point, and the place of each that
    /// has nothing in it, in the paragraphs that `prepare` found in view.
    pub(super) fn draw_fields(&self, c: &mut Canvas, focused: bool) {
        if !self.doc.has_controls() {
            return;
        }
        let n = self
            .layout_cache
            .layouts
            .len()
            .min(self.doc.main.paras.len());
        let (from, to) = self.layout_cache.drawn.first().copied().unwrap_or_default();
        let active = self.doc.form_field_at(self.sel).map(|field| field.id);
        for para in from..to.min(n) {
            if self.layout_cache.layouts[para].is_none() || self.outline_hidden(para) {
                continue;
            }
            let mut empty = self.empty_boxes(para).into_iter();
            for field in self.doc.main.paras[para].controls.fields() {
                let is_active = active == Some(field.id);
                let boxes = match field.is_empty() {
                    true => empty.next().map(|(_, at)| at).into_iter().collect(),
                    false if is_active => self.field_boxes(para, &field),
                    false => continue,
                };
                let edge = if is_active && focused {
                    color::CELL_OUTLINE
                } else {
                    color::GRAY_DARK
                };
                let control = self.doc.control(field.id);
                let is_fixed = control.is_some_and(|control| control.lock.is_fixed);
                for (k, at) in boxes.into_iter().enumerate() {
                    let (x, y) = self.to_window(at.x, at.y);
                    // Beside the text and the insertion point, not on them.
                    let beside = if field.is_empty() { 0.0 } else { 1.0 };
                    let at = Rect::new(x - beside, y, at.w + 2.0 * beside, at.h);
                    if at.bottom() < self.area.y || at.y > self.area.bottom() {
                        continue;
                    }
                    c.frame(at, edge);
                    if is_fixed && k == 0 {
                        draw_padlock(c, at.x, at.y, edge);
                    }
                }
            }
        }
    }

    /// The insertion point at `pos` for a click at (`wx`, `wy`): in the field that
    /// the click is on, or beside it. `upstream` is as `hit` has it.
    pub(super) fn clicked_at(
        &self,
        pos: Position,
        upstream: bool,
        (wx, wy): (f32, f32),
    ) -> Selection {
        if !self.doc.has_controls() {
            return Selection::caret(pos);
        }
        let (x, y) = self.doc_at(wx, wy);
        // The box of one with nothing in it covers some of the text beside it.
        let empty = self.empty_boxes(pos.para);
        if let Some((field, _)) = empty.iter().find(|(_, at)| at.contains(x, y)) {
            return Selection::caret(Position::new(pos.para, field.start)).within(Some(field.id));
        }
        // The nearest of some with nothing in them, whose edges are shared.
        let near = empty.iter().filter(|(field, at)| {
            field.start == pos.offset && at.x - NEAR <= x && x < at.right() + NEAR
        });
        let far = |at: &Rect| (at.x + at.w / 2.0 - x).abs();
        let nearest = near.min_by(|(_, a), (_, b)| far(a).total_cmp(&far(b)));
        let (edge, _, _) = self.caret_geometry(pos, upstream);
        let is_on = |field: &Field| {
            let is_there =
                (field.start == pos.offset && x >= edge) || (field.end == pos.offset && x < edge);
            is_there && !field.is_empty()
        };
        let on = || self.doc.main.paras[pos.para].controls.fields().find(is_on);
        let own = nearest.map(|(field, _)| *field).or_else(on);
        Selection::caret(pos).within(own.map(|field| field.id))
    }

    /// The word at `pos` for a click at (`wx`, `wy`): the part of it that is in the
    /// field the click is on, or that is in none. Typing over more than that would go
    /// over the edge of a field, which is not let in.
    pub(super) fn word_clicked(
        &self,
        pos: Position,
        upstream: bool,
        (wx, wy): (f32, f32),
    ) -> Selection {
        let story = &self.doc.main;
        let at = self.clicked_at(pos, upstream, (wx, wy));
        let own = self.doc.range_inside(at);
        if own.is_some_and(|(start, end)| start == end) {
            return at;
        }
        let fields = || story.paras[pos.para].controls.fields();
        // On the last half of the last letter before an edge the place is after it.
        let is_edge = |field: Field| !field.is_empty() && field.start == pos.offset;
        let is_after = match own {
            Some((_, end)) => pos == end,
            None => pos.offset > 0 && fields().any(is_edge),
        };
        let on = if is_after { story.prev_char(pos) } else { pos };
        let (mut from, mut to) = story.word_at(on);
        for edge in fields().flat_map(|field| [field.start, field.end]) {
            let edge = Position::new(pos.para, edge);
            if edge <= on {
                from = from.max(edge);
            } else {
                to = to.min(edge);
            }
        }
        Selection::new(from, to)
    }

    /// Move the insertion point to the next of the places at its offset, which are
    /// in a field that begins or ends there or in none. Says whether there was one.
    pub(super) fn step_over_edge(&mut self, forward: bool) -> bool {
        let places = self.doc.places_at(self.sel.focus);
        let now = places.iter().position(|id| *id == self.sel.inside);
        let next = now.and_then(|k| {
            if forward {
                k.checked_add(1)
            } else {
                k.checked_sub(1)
            }
        });
        let Some(next) = next.and_then(|k| places.get(k)) else {
            return false;
        };
        let to = Selection::caret(self.sel.focus).within(*next);
        self.set_caret(self.sel.focus, false);
        self.sel = to;
        true
    }

    /// Put the insertion point, which came to its offset by a step of one
    /// character, in the first of the places there on its way.
    pub(super) fn stop_at_edge(&mut self, forward: bool) {
        let places = self.doc.places_at(self.sel.focus);
        let first = if forward {
            places.first()
        } else {
            places.last()
        };
        if let Some(id) = first {
            self.sel = self.sel.within(*id);
        }
    }

    /// What to say of the field that has the insertion point: its name, and
    /// whether it is empty or cannot be changed.
    pub fn field_label(&self) -> Option<String> {
        let field = self.doc.form_field_at(self.sel)?;
        let control = self.doc.control(field.id)?;
        let name = [&control.name, &control.tag];
        let name = name.into_iter().map(|name| name.trim());
        let name = name.into_iter().find(|name| !name.is_empty());
        let state = match (field.is_empty(), control.lock.is_fixed) {
            (true, true) => " (empty, read-only)",
            (true, false) => " (empty)",
            (false, true) => " (read-only)",
            (false, false) => "",
        };
        Some(match name {
            Some(name) => format!("Form field: {name}{state}"),
            None => format!("Form field{state}"),
        })
    }
}

/// A small padlock over the corner (`x`, `y`) of what cannot be changed.
fn draw_padlock(c: &mut Canvas, x: f32, y: f32, ink: u32) {
    let (x, y) = (x - 2.0, y - 4.0);
    c.frame(Rect::new(x + 1.0, y, 3.0, 4.0), ink);
    c.fill(Rect::new(x, y + 3.0, 5.0, 3.0), ink);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docview::Clipboard;
    use quill_base::commands::Cmd;
    use quill_core::control::{Control, ControlId, Lock, Look};
    use quill_layout::{Fonts, GlyphCache};

    /// A document of one paragraph, `text` with a field around each of `fields`.
    fn form(text: &str, fields: &[(usize, usize, &str)]) -> Option<(DocView, Fonts)> {
        let mut fonts = crate::test_support::test_fonts()?;
        let mut doc = quill_core::text::from_plain_text(text);
        let look = Look(doc.main.paras[0].mark_chp);
        for &(start, end, lock) in fields {
            let id = doc.add_control(Control {
                number: None,
                name: format!("At {start}"),
                tag: String::new(),
                lock: Lock::of(Some(lock)),
                look,
            });
            assert!(doc.main.paras[0].controls.push(id?, start, end));
        }
        let mut view = DocView::new(doc, "Form".into());
        view.area = Rect::new(0.0, 0.0, 400.0, 300.0);
        view.update_layout(&mut fonts);
        view.prepare(&mut fonts);
        Some((view, fonts))
    }

    /// Where `field` is, also with nothing in it.
    fn boxes(view: &DocView, para: usize, field: &Field) -> Vec<Rect> {
        if !field.is_empty() {
            return view.field_boxes(para, field);
        }
        let mut all = view.empty_boxes(para).into_iter();
        let own = all.find(|(other, _)| other.id == field.id);
        vec![own.unwrap().1]
    }

    fn ids(view: &DocView) -> Vec<ControlId> {
        view.doc.controls_in_text()
    }

    /// The window as it is drawn, without the insertion point.
    fn drawn(view: &mut DocView, fonts: &Fonts) -> Vec<u32> {
        let mut pixels = vec![0; 400 * 300];
        let mut c = Canvas::new(&mut pixels, 400, 300, 1.0);
        let (page_view, sel) = (view.page_view, view.sel);
        view.draw(&mut c, fonts, &mut GlyphCache::default(), false);
        assert!(view.page_view == page_view && view.sel == sel);
        pixels
    }

    /// The offsets and fields that Right goes through from the start, and then
    /// Left back.
    fn walk(view: &mut DocView) -> Vec<(usize, Option<usize>)> {
        let all = ids(view);
        let place = |view: &DocView| {
            let of = |id| all.iter().position(|other| *other == id);
            (view.sel.focus.offset, view.sel.inside.and_then(of))
        };
        let mut clip = Clipboard::without_system();
        view.set_selection(Selection::caret(Position::new(0, 0)));
        if let Some(first) = view.doc.places_at(Position::new(0, 0)).first() {
            view.sel = view.sel.within(*first);
        }
        let mut steps = vec![place(view)];
        for _ in 0..40 {
            view.exec(Cmd::Right, false, &mut clip);
            if steps.last() == Some(&place(view)) {
                break;
            }
            steps.push(place(view));
        }
        let mut back = vec![place(view)];
        for _ in 1..steps.len() {
            view.exec(Cmd::Left, false, &mut clip);
            back.push(place(view));
        }
        back.reverse();
        assert_eq!(steps, back);
        steps
    }

    /// Every place that text can go in is reached with the arrows, both ways, and
    /// what is typed goes there.
    #[test]
    fn arrows_stop_on_both_sides_of_an_edge() {
        // One of a letter, one right after it, and two with nothing in them.
        let fields = [
            (1, 2, "unlocked"),
            (2, 3, "unlocked"),
            (4, 4, "unlocked"),
            (4, 4, "unlocked"),
        ];
        let Some((mut view, _)) = form("aBCdef", &fields) else {
            return;
        };
        let steps = walk(&mut view);
        let want = [
            (0, None),
            (1, None),
            (1, Some(0)),
            (2, Some(0)),
            (2, None),
            (2, Some(1)),
            (3, Some(1)),
            (3, None),
            (4, Some(2)),
            (4, Some(3)),
            (4, None),
            (5, None),
            (6, None),
        ];
        assert_eq!(steps, want);
        assert!(!view.doc.is_modified() && !view.can_undo());
        for (offset, field) in want {
            let (mut view, _) = form("aBCdef", &fields).unwrap();
            let all = ids(&view);
            let was = view.doc.main.clone();
            let own = field.map(|k| all[k]);
            view.set_selection(Selection::caret(Position::new(0, offset)).within(own));
            view.type_text("x");
            let has = |id| {
                let field = view.doc.main.paras[0].controls.field(id).unwrap();
                view.doc.main.paras[0].text[field.start..field.end].contains(['x', 'X'])
            };
            let got: Vec<usize> = (0..4).filter(|k| has(all[*k])).collect();
            assert_eq!(
                got,
                field.into_iter().collect::<Vec<_>>(),
                "{offset} {field:?}"
            );
            // Only the typing is taken back, and the capital that Quill made of it.
            assert!(view.doc.undo_depth() <= 2);
            while view.can_undo() {
                view.exec(Cmd::Undo, false, &mut Clipboard::without_system());
            }
            assert!(view.doc.main == was);
        }
    }

    /// A click is in the field that it is on, as that is drawn, scrolled and in
    /// both views.
    #[test]
    fn a_click_is_on_the_side_that_it_is_on() {
        let fields = [
            (1, 2, "unlocked"),
            (2, 3, "unlocked"),
            (4, 4, "unlocked"),
            (4, 4, "unlocked"),
        ];
        let Some((mut view, mut fonts)) = form("aBCd  ef", &fields) else {
            return;
        };
        for page_view in [false, true] {
            view.page_view = page_view;
            view.invalidate_layout();
            view.update_layout(&mut fonts);
            view.prepare(&mut fonts);
            view.scroll_by(10.0);
            for (k, id) in ids(&view).into_iter().enumerate() {
                let field = view.doc.main.paras[0].controls.field(id).unwrap();
                let at = boxes(&view, 0, &field)[0];
                let y = at.y + at.h / 2.0;
                for x in [at.x + 1.0, at.x + at.w - 1.0] {
                    let (wx, wy) = view.to_window(x, y);
                    view.editing.last_click = None;
                    view.mouse_down(wx, wy, false, false);
                    // A hand is not steady.
                    view.mouse_drag(wx + 0.3, wy + 0.3);
                    view.mouse_up();
                    assert_eq!(view.sel.inside, Some(id), "{page_view} {k} {x}");
                    assert!(field.touches(view.sel.focus.offset));
                }
            }
            // Before the first, and past the end of the line.
            for (offset, by) in [(1, -1.0), (8, 40.0)] {
                let (x, y, h) = view.caret_geometry(Position::new(0, offset), false);
                let (wx, wy) = view.to_window(x + by, y + h / 2.0);
                view.editing.last_click = None;
                view.mouse_down(wx, wy, false, false);
                view.mouse_up();
                let at = Selection::caret(Position::new(0, offset));
                assert_eq!(view.sel, at);
            }
        }
        assert!(!view.can_undo());
    }

    /// The field that is typed in is outlined, one with nothing in it always is,
    /// and none of it is there for a page that is printed.
    #[test]
    fn the_window_shows_fields_and_a_page_does_not() {
        let Some((mut view, mut fonts)) =
            form("Name: Ada, ", &[(6, 9, "unlocked"), (11, 11, "unlocked")])
        else {
            return;
        };
        let all = ids(&view);
        let at = |id| Selection::caret(Position::new(0, 6)).within(id);
        view.set_selection(at(None));
        assert_eq!(view.field_label(), None);
        let beside = drawn(&mut view, &fonts);
        view.set_selection(at(Some(all[0])));
        assert_eq!(view.field_label().unwrap(), "Form field: At 6");
        let inside = drawn(&mut view, &fonts);
        assert_ne!(beside, inside);
        // Its value is one field when it is all selected.
        let value = Selection::new(Position::new(0, 6), Position::new(0, 9));
        view.set_selection(value);
        assert_eq!(view.field_label().unwrap(), "Form field: At 6");
        let end = Position::new(0, 11);
        view.set_selection(Selection::caret(end).within(Some(all[1])));
        assert_eq!(view.field_label().unwrap(), "Form field: At 11 (empty)");

        // The same text without the fields, laid out and drawn.
        let Some((mut plain, _)) = form("Name: Ada, ", &[]) else {
            return;
        };
        plain.set_selection(at(None));
        assert_ne!(beside, drawn(&mut plain, &fonts), "the empty one shows");
        view.set_selection(at(Some(all[0])));
        let mut pages = Vec::new();
        for view in [&mut view, &mut plain] {
            view.page_view = true;
            view.update_layout(&mut fonts);
            view.prepare(&mut fonts);
            let mut pixels = vec![0; 700 * 900];
            let c = &mut Canvas::new(&mut pixels, 700, 900, 1.0);
            let cache = &mut GlyphCache::default();
            let paint = &mut crate::docview::drawing::Painter {
                c,
                fonts: &fonts,
                cache,
            };
            view.draw_page(paint, false, 0, 0.0, 0.0);
            pages.push((pixels, view.page_count(), view.total_height()));
        }
        assert!(pages[0] == pages[1]);
    }

    /// What is only kept from going is not shown as one that cannot be changed.
    #[test]
    fn a_lock_is_shown_only_for_what_is_in_a_field() {
        let label = |lock| {
            let (mut view, fonts) = form("Ada", &[(0, 3, lock)])?;
            view.set_selection(Selection::caret(Position::new(0, 1)));
            Some((view.field_label()?, drawn(&mut view, &fonts)))
        };
        let Some(open) = label("unlocked") else {
            return;
        };
        assert_eq!(open.0, "Form field: At 0");
        assert!(label("sdtLocked").unwrap() == open);
        for lock in ["contentLocked", "sdtContentLocked"] {
            let (name, shown) = label(lock).unwrap();
            assert_eq!(name, "Form field: At 0 (read-only)");
            assert_ne!(shown, open.1);
        }
    }

    /// A long value has a box on each of its lines, and they are where its letters
    /// are.
    #[test]
    fn a_value_on_some_lines_has_a_box_on_each() {
        let text = format!("Name: {} end", "word ".repeat(60).trim_end());
        let end = text.len() - 4;
        let Some((mut view, _)) = form(&text, &[(6, end, "unlocked")]) else {
            return;
        };
        let field = view.doc.main.paras[0].controls.fields().next().unwrap();
        let boxes = view.field_boxes(0, &field);
        assert!(boxes.len() > 2 && boxes.len() == view.layout(0).lines.len());
        assert!(boxes.is_sorted_by(|a, b| a.y + a.h <= b.y + 0.01));
        for at in &boxes {
            let (wx, wy) = view.to_window(at.x + 2.0, at.y + at.h / 2.0);
            view.editing.last_click = None;
            view.mouse_down(wx, wy, false, false);
            view.mouse_up();
            assert_eq!(view.doc.form_field_at(view.sel), Some(field));
        }
    }

    /// An input method and Undo leave the insertion point in the field.
    #[test]
    fn composing_and_undo_stay_in_the_field() {
        let Some((mut view, mut fonts)) = form("ab", &[(1, 1, "unlocked")]) else {
            return;
        };
        let own = ids(&view)[0];
        view.set_selection(Selection::caret(Position::new(0, 1)).within(Some(own)));
        view.set_composing("\u{304B}", &mut fonts);
        view.end_composing();
        assert_eq!((view.sel.inside, view.can_undo()), (Some(own), false));
        view.set_composing("\u{304B}", &mut fonts);
        view.end_composing();
        view.type_text("\u{304B}");
        assert_eq!(view.doc.form_field_at(view.sel).map(|f| f.id), Some(own));
        assert_eq!(view.doc.main.paras[0].controls.field(own).unwrap().end, 4);
        view.exec(Cmd::Undo, false, &mut Clipboard::without_system());
        assert_eq!(view.doc.form_field_at(view.sel).map(|f| f.id), Some(own));
        view.type_text("x");
        assert_eq!(view.doc.main.paras[0].controls.field(own).unwrap().end, 2);
    }

    /// A table of two columns and three rows with fields in some cells: one with a
    /// value, one that is locked, one with nothing in it and one that Word keeps.
    fn form_in_cells() -> DocView {
        let mut doc = quill_core::text::from_plain_text("End");
        doc.insert_table(quill_core::StoryId::Main, Position::new(0, 0), 3, 2, 2000);
        let look = Look(doc.main.paras[0].mark_chp);
        let cells = [
            (0, "Zoe", "unlocked"),
            (1, "QX-17", "contentLocked"),
            (3, "", "unlocked"),
            (4, "Ada", "sdtLocked"),
        ];
        for (para, value, lock) in cells {
            let at = Position::new(para, 0);
            doc.insert_text(quill_core::StoryId::Main, at, value, look.0);
            let id = doc.add_control(Control {
                number: None,
                name: format!("Cell {para}"),
                tag: String::new(),
                lock: Lock::of(Some(lock)),
                look,
            });
            assert!(
                doc.main.paras[para]
                    .controls
                    .push(id.unwrap(), 0, value.len())
            );
        }
        doc.commit(Selection::default());
        doc.forget_history();
        DocView::new(doc, "Form".into())
    }

    /// In a cell a click is in the field that it is on, one with nothing in it too,
    /// and what is typed goes there.
    #[test]
    fn a_click_in_a_cell_is_in_its_field() {
        let Some(mut fonts) = crate::test_support::test_fonts() else {
            return;
        };
        let mut view = form_in_cells();
        view.area = Rect::new(0.0, 0.0, 600.0, 300.0);
        for (para, is_fixed) in [(0, false), (1, true), (3, false), (4, false)] {
            view.update_layout(&mut fonts);
            view.prepare(&mut fonts);
            let field = view.doc.main.paras[para].controls.fields().next().unwrap();
            let at = boxes(&view, para, &field)[0];
            let (wx, wy) = view.to_window(at.x + at.w / 2.0, at.y + at.h / 2.0);
            view.editing.last_click = None;
            view.mouse_down(wx, wy, false, false);
            view.mouse_up();
            assert_eq!(view.doc.form_field_at(view.sel), Some(field), "{para}");
            let was = view.doc.main.clone();
            view.type_text("7");
            let now = view.doc.main.paras[para].controls.field(field.id).unwrap();
            assert_eq!(
                now.end - now.start,
                field.end - field.start + usize::from(!is_fixed)
            );
            assert_eq!(view.status.is_some(), is_fixed, "{para}");
            assert_eq!(view.doc.main == was, is_fixed);
        }
    }

    /// A letter of some characters is one step and one click, in a field as beside it.
    #[test]
    fn a_letter_with_marks_is_not_taken_apart_in_a_field() {
        // An e with an accent of its own, in a field between two of the same.
        let e = "e\u{301}";
        let fields = [(3, 6, "unlocked")];
        let Some((mut view, _)) = form(&e.repeat(3), &fields) else {
            return;
        };
        let want = [
            (0, None),
            (3, None),
            (3, Some(0)),
            (6, Some(0)),
            (6, None),
            (9, None),
        ];
        assert_eq!(walk(&mut view), want);
        let own = ids(&view)[0];
        let field = view.doc.main.paras[0].controls.field(own).unwrap();
        let at = boxes(&view, 0, &field)[0];
        for x in [at.x + 1.0, at.right() - 1.0] {
            let (wx, wy) = view.to_window(x, at.y + at.h / 2.0);
            view.editing.last_click = None;
            view.mouse_down(wx, wy, false, false);
            view.mouse_up();
            assert_eq!(view.sel.inside, Some(own));
            assert!([3, 6].contains(&view.sel.focus.offset));
        }
    }

    /// A double click on a value selects the word there and nothing outside the field,
    /// wherever on it that is, so that typing replaces it.
    #[test]
    fn a_double_click_on_a_value_stays_in_its_field() {
        for (value, part, want) in [
            ("Ada", 0.05, "Ada"),
            ("Ada", 0.5, "Ada"),
            ("Ada", 0.97, "Ada"),
            ("Ada Lee", 0.2, "Ada "),
            ("Ada Lee", 0.97, "Lee"),
            ("", 0.5, ""),
        ] {
            let text = format!("Name: {value} end");
            let end = 6 + value.len();
            let Some((mut view, _)) = form(&text, &[(6, end, "unlocked")]) else {
                return;
            };
            let field = view.doc.main.paras[0].controls.fields().next().unwrap();
            let at = boxes(&view, 0, &field)[0];
            let (wx, wy) = view.to_window(at.x + at.w * part, at.y + at.h / 2.0);
            for _ in 0..2 {
                view.mouse_down(wx, wy, false, false);
                view.mouse_drag(wx + 0.3, wy);
                view.mouse_up();
            }
            let (from, to) = view.sel.range();
            assert_eq!(&text[from.offset..to.offset], want, "{value} {part}");
            assert_eq!(view.doc.form_field_at(view.sel), Some(field));
            view.type_text("7");
            let now = view.doc.main.paras[0].controls.field(field.id).unwrap();
            assert_eq!(now.end - now.start, value.len() - want.len() + 1);
        }
    }

    /// Nor does one beside a field take any of it, though they are one word.
    #[test]
    fn a_double_click_beside_a_field_stays_out_of_it() {
        let fields = [(8, 10, "unlocked"), (13, 13, "unlocked")];
        for (offset, by, want) in [
            (1, 1.0, "Name"),
            (7, 1.0, "x"),
            // The right half of the letter before the field.
            (8, -1.0, "x"),
            (11, 1.0, "end"),
            (12, 1.0, "end"),
            (14, 1.0, "of"),
        ] {
            let text = "Name:  xINendof it";
            let Some((mut view, _)) = form(text, &fields) else {
                return;
            };
            let (x, y, h) = view.caret_geometry(Position::new(0, offset), false);
            let (wx, wy) = view.to_window(x + by, y + h / 2.0);
            for _ in 0..2 {
                view.mouse_down(wx, wy, false, false);
                view.mouse_up();
            }
            let (from, to) = view.sel.range();
            assert_eq!(text[from.offset..to.offset].trim_end(), want, "{offset}");
            view.type_text("7");
            assert_eq!(view.status, None, "{offset}");
            assert_eq!(view.doc.controls_in_text().len(), 2);
        }
    }

    /// A finger that rests on a value selects the word there, and typing over that
    /// stays in the field.
    #[test]
    fn a_word_chosen_by_touch_is_typed_over_in_its_field() {
        let fields = [(6, 9, "unlocked"), (10, 13, "contentLocked")];
        for (k, (start, end, _)) in fields.into_iter().enumerate() {
            let (mut view, _) = match form("Name: Ada QX1 end", &fields) {
                Some(form) => form,
                None => return,
            };
            let field = view.doc.main.paras[0]
                .controls
                .field(ids(&view)[k])
                .unwrap();
            let at = boxes(&view, 0, &field)[0];
            let (wx, wy) = view.to_window(at.x + at.w / 2.0, at.y + at.h / 2.0);
            view.drag_word_at(wx, wy);
            view.mouse_drag(wx + 0.5, wy);
            view.mouse_up();
            let word = view.sel.range();
            assert_eq!((word.0.offset, word.1.offset), (start, end));
            assert_eq!(view.doc.form_field_at(view.sel), Some(field));
            view.type_text("7");
            let now = view.doc.main.paras[0].controls.field(field.id).unwrap();
            let is_fixed = k == 1;
            assert_eq!(now.end - now.start, if is_fixed { 3 } else { 1 });
            assert_eq!(view.status.is_some(), is_fixed);
        }
    }

    /// Whatever is done with a table, a field is not lost, not there twice, and has
    /// the value that a lock keeps. What cannot be done so is not done, and said.
    #[test]
    fn a_table_command_keeps_the_fields_or_does_nothing() {
        use super::super::table_edit::{change_cells, insert_columns, insert_rows};
        type Act = (&'static str, fn(&mut DocView, &mut Clipboard));
        fn cmd(view: &mut DocView, cmd: Cmd, clip: &mut Clipboard) {
            view.exec(cmd, false, clip);
        }
        let acts: [Act; 22] = [
            ("above", |v, _| insert_rows(v, false)),
            ("below", |v, _| insert_rows(v, true)),
            ("left", |v, _| insert_columns(v, false)),
            ("right", |v, _| insert_columns(v, true)),
            ("cell before", |v, _| change_cells(v, "insert", "cells")),
            ("cell after", |v, _| change_cells(v, "after", "cells")),
            ("delete row", |v, _| change_cells(v, "delete", "row")),
            ("delete column", |v, _| change_cells(v, "delete", "column")),
            ("delete cells", |v, _| change_cells(v, "delete", "cells")),
            ("merge", |v, _| change_cells(v, "merge", "cells")),
            ("split", |v, _| change_cells(v, "split", "cells")),
            ("sort", |v, _| v.sort(false)),
            ("sort down", |v, _| v.sort(true)),
            ("cut", |v, c| cmd(v, Cmd::Cut, c)),
            ("copy and paste", |v, c| {
                cmd(v, Cmd::Copy, c);
                cmd(v, Cmd::Paste, c);
            }),
            ("copy to the end", |v, c| {
                cmd(v, Cmd::Copy, c);
                let last = v.doc.main.paras.len() - 1;
                v.set_selection(Selection::caret(Position::new(last, 0)));
                cmd(v, Cmd::Paste, c);
            }),
            ("backspace", |v, c| cmd(v, Cmd::Backspace, c)),
            ("clear", |v, c| cmd(v, Cmd::DeleteForward, c)),
            ("type", |v, _| v.type_text("x")),
            ("return", |v, c| cmd(v, Cmd::NewParagraph, c)),
            ("bold", |v, c| cmd(v, Cmd::Bold, c)),
            ("to text", |v, c| cmd(v, Cmd::ConvertToTable, c)),
        ];
        // Cells are paragraphs 0, 1, 3, 4, 6 and 7, after which the rows end.
        let cells = [0, 1, 3, 4, 6, 7];
        let (mut done, mut refused) = (0, 0);
        for (name, act) in acts {
            for (i, &a) in cells.iter().enumerate() {
                for &b in &cells[i..] {
                    for tracked in [false, true] {
                        let mut view = form_in_cells();
                        view.doc.props.track_changes = tracked;
                        let was = view.doc.main.clone();
                        let all = ids(&view);
                        let end = Position::new(b, was.paras[b].len());
                        view.set_selection(Selection::new(Position::new(a, 0), end));
                        act(&mut view, &mut Clipboard::without_system());
                        let what = format!("{name} {a}..{b} {tracked} {:?}", view.status);
                        let now = ids(&view);
                        let is_there = all.iter().all(|id| now.contains(id));
                        assert!(is_there && now.len() == all.len(), "{what}");
                        for p in &view.doc.main.paras {
                            assert!(p.controls.fits(&p.text), "{what}");
                            if let Some(field) = p.controls.field(all[1]) {
                                assert_eq!(&p.text[field.start..field.end], "QX-17", "{what}");
                            }
                        }
                        if view.doc.main != was {
                            done += 1;
                            while view.doc.undo().is_some() {}
                            assert!(view.doc.main == was, "{what}");
                        } else if view.status.is_some() {
                            refused += 1;
                        }
                    }
                }
            }
        }
        assert!(done > 100 && refused > 100, "{done} {refused}");
    }

    /// The commands that take no field away are not refused for one.
    #[test]
    fn a_table_with_fields_can_still_grow() {
        use super::super::table_edit::{change_cells, insert_columns, insert_rows};
        for k in [0, 1, 3, 4, 6, 7] {
            let grows: [fn(&mut DocView); 5] = [
                |v| insert_rows(v, false),
                |v| insert_rows(v, true),
                |v| insert_columns(v, false),
                |v| insert_columns(v, true),
                |v| change_cells(v, "after", "cells"),
            ];
            for grow in grows {
                let mut view = form_in_cells();
                let paras = view.doc.main.paras.len();
                view.set_selection(Selection::caret(Position::new(k, 0)));
                grow(&mut view);
                assert!(view.doc.main.paras.len() > paras, "{k} {:?}", view.status);
            }
            // A row with no field in it can go.
            let mut view = form_in_cells();
            let paras = view.doc.main.paras.len();
            view.set_selection(Selection::caret(Position::new(k, 0)));
            change_cells(&mut view, "delete", "row");
            assert_eq!(view.doc.main.paras.len() < paras, k > 4, "{k}");
            assert_eq!(view.status.is_some(), k <= 4);
        }
    }

    /// Those in one place are side by side around it in their order, also beside
    /// one with text that begins there, and a click finds each.
    #[test]
    fn many_with_nothing_in_them_are_side_by_side() {
        let mut fields = vec![(2, 2, "unlocked"); 5];
        fields.push((2, 4, "unlocked"));
        fields.extend([(8, 8, "unlocked"); 2]);
        let Some((view, _)) = form("ab cd ef gh", &fields) else {
            return;
        };
        let all = view.empty_boxes(0);
        let empty = view.doc.main.paras[0].controls.fields();
        let empty: Vec<ControlId> = empty.filter(Field::is_empty).map(|f| f.id).collect();
        assert_eq!(all.iter().map(|(f, _)| f.id).collect::<Vec<_>>(), empty);
        for (offset, count) in [(2, 5), (8, 2)] {
            let (x, _, _) = view.caret_geometry(Position::new(0, offset), false);
            let here = all.iter().filter(|(field, _)| field.start == offset);
            let here: Vec<_> = here.collect();
            assert_eq!(here.len(), count);
            for (k, (field, at)) in here.into_iter().enumerate() {
                let left = x + (k as f32 - count as f32 / 2.0) * EMPTY_WIDTH;
                assert!((at.x - left).abs() < 0.01 && at.w == EMPTY_WIDTH);
                let place = view.to_window(at.x + at.w / 2.0, at.y + at.h / 2.0);
                let sel = view.clicked_at(Position::new(0, offset), false, place);
                assert_eq!((sel.focus.offset, sel.inside), (offset, Some(field.id)));
            }
        }
    }
}
