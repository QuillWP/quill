//! Bulleted paragraphs as you type: Return carries the bullet on or ends
//! the list, Backspace takes it off, and "* " or "- " starts one. A bullet
//! is typed text (see `tools::bullet`), a mark and a tab that act as one.
//! In a Markdown file numbered items work the same way, and Return on an
//! empty paragraph in a quote takes it out of the quote.

use super::cells::CellBlock;
use super::{Clipboard, DocView, MAIN};
use quill_base::commands::Cmd;
use quill_core::numbering::ListDefinition;
use quill_core::tools::{
    can_change_list_level, change_list_level, convert_list, end_list, is_list_item, list_mark_len,
    next_list_mark, numbered_mark_len, renumber_list,
};
use quill_core::{CharProps, Document};
use quill_core::{Position, Selection};

/// What Bullets and Numbering asks for.
pub struct ListChoice {
    /// The look, or None to take the paragraphs out of their list.
    pub def: Option<ListDefinition>,
    /// Whether the look sets every level (Outline) or the first.
    pub whole: bool,
    /// Restart Numbering rather than continue the list above.
    pub restart: bool,
}

impl DocView {
    /// Put the selection on the clipboard, and say which cells it was when
    /// it was a block of them. The plain text has each list item's number or
    /// bullet written in, as in Word: not for text copied from inside one
    /// paragraph, nor for an item the copy starts partway through.
    pub(super) fn copy_selection(&self, clip: &mut Clipboard) -> Option<CellBlock> {
        let (s, e) = self.sel.range();
        let block = self
            .cell_block()
            .filter(|b| !b.whole_table(&self.doc.main.paras));
        let width = self.column_twips(s.para);
        let copy = |doc: &Document, s, e| match &block {
            Some(b) => doc.copy_cells(MAIN, &b.rows, b.from, b.to, width),
            None => doc.copy(MAIN, s, e),
        };
        let frag = copy(&self.doc, s, e);
        let paras = &self.doc.main.paras;
        let (first, last) = block.as_ref().map_or((s.para, e.para), |block| {
            (block.rows[0].first, block.rows.last().unwrap().end)
        });
        if paras[first..=last].iter().all(|p| p.pap.list.is_none()) {
            clip.put(&self.doc, frag);
            return block;
        }
        let labels = quill_core::numbering::labels(&self.doc.styles.numbering, &paras[..=last]);
        let mut plain = quill_core::document::Fragment {
            paras: frag.paras.clone(),
            ends_with_mark: frag.ends_with_mark,
            ..Default::default()
        };
        let mut copied = plain.paras.iter_mut();
        let mut number = |at: usize, include: bool| {
            if let Some(p) = copied.next()
                && include
                && let Some(label) = &labels[at]
            {
                quill_core::numbering::write_list_label(p, label);
            }
        };
        if let Some(block) = &block {
            for row in &block.rows {
                for (a, b) in block.columns(row).map(|k| row.cells[k]) {
                    for at in a..=b {
                        number(at, true);
                    }
                }
                number(row.end, false);
            }
        } else if s.para != e.para {
            for at in s.para..=e.para {
                number(at, at != s.para || s.offset == 0);
            }
        }
        clip.put_with_text(&self.doc, frag, plain.plain_text());
        block
    }

    /// The length of the list mark of paragraph `para`, if it has one.
    fn list_mark(&self, para: usize) -> Option<usize> {
        let p = &self.doc.main.paras[para];
        let text = &p.text;
        list_mark_len(text).or_else(|| {
            // A number and a tab is a list mark in a Markdown file and in a
            // paragraph the list took over (the List Paragraph style).
            (self.is_markdown_file() || is_list_item(&self.doc, p))
                .then(|| numbered_mark_len(text))
                .flatten()
        })
    }

    /// Count the numbered lists round the caret again after an edit, keeping
    /// the selection on its text. Part of the edit's own undo step.
    pub(super) fn renumber_list_near(&mut self, sel: Selection) -> Selection {
        let at = sel.focus;
        if at.para >= self.doc.main.paras.len() || self.list_mark(at.para).is_none() {
            return sel;
        }
        let before = self.mark_lengths(sel);
        if !renumber_list(&mut self.doc, MAIN, at.para) {
            return sel;
        }
        self.after_marks_changed(sel, before)
    }

    /// What `after_marks_changed` needs of each end of `sel`, before an
    /// edit that rewrites the starts of paragraphs: its paragraph's length,
    /// and whether a position at the paragraph's very start moves with the
    /// text. It does where the paragraph has no list mark yet, so a mark
    /// put there goes in front of the caret; where it has one, the start
    /// stays the start.
    pub(super) fn mark_lengths(&self, sel: Selection) -> [(usize, bool); 2] {
        let at = |p: Position| match self.doc.main.paras.get(p.para) {
            Some(q) => (q.len(), self.list_mark(p.para).is_none()),
            None => (0, false),
        };
        [at(sel.anchor), at(sel.focus)]
    }

    /// `sel` kept on the same text after an edit rewrote the starts of
    /// paragraphs (list marks, or Tools > Renumber's numbers), given
    /// `mark_lengths` from before it. A start can grow or shrink ("9." to
    /// "10.", "•" to "1."), so each end moves by as much and lands on a
    /// character boundary. Insert > Bullet, Insert > Numbered List, Tools >
    /// Renumber, the list conversions, Tab and Shift-Tab and renumbering
    /// after an edit all come here.
    pub(super) fn after_marks_changed(
        &self,
        sel: Selection,
        before: [(usize, bool); 2],
    ) -> Selection {
        let paras = &self.doc.main.paras;
        let shift = |p: Position, (len, start_moves): (usize, bool)| {
            let Some(text) = paras.get(p.para).map(|q| q.text.as_str()) else {
                return p;
            };
            if p.offset == 0 && !start_moves {
                return p;
            }
            let grew = text.len() as isize - len as isize;
            let mut off = ((p.offset as isize + grew).max(0) as usize).min(text.len());
            while !text.is_char_boundary(off) {
                off -= 1;
            }
            Position::new(p.para, off)
        };
        Selection::new(shift(sel.anchor, before[0]), shift(sel.focus, before[1])).within(sel.inside)
    }

    /// The list paragraph `para` is in, as Word's lists are: its number is
    /// drawn, not typed. Lists typed as text are the older kind.
    fn real_list(&self, para: usize) -> Option<quill_core::numbering::ListRef> {
        self.doc.main.paras.get(para)?.pap.list
    }

    /// Whether the caret is in a paragraph of a list.
    pub fn in_list(&self) -> bool {
        self.real_list(self.sel.focus.para).is_some()
            || self.list_mark(self.sel.focus.para).is_some()
    }

    /// Whether the caret is in a numbered list of the kind Word keeps
    /// (not one typed as text).
    pub fn in_numbered_list(&self) -> bool {
        self.real_list(self.sel.focus.para)
            .is_some_and(|r| !self.doc.is_bulleted(r))
    }

    /// Whether the caret is in a bulleted list of that kind.
    pub fn in_bulleted_list(&self) -> bool {
        self.real_list(self.sel.focus.para)
            .is_some_and(|r| self.doc.is_bulleted(r))
    }

    /// The number of the list item at the caret.
    pub fn list_number_here(&self) -> Option<i32> {
        let para = self.sel.focus.para;
        quill_core::numbering::labels(&self.doc.styles.numbering, &self.doc.main.paras)
            .get(para)?
            .as_ref()
            .map(|l| l.number)
    }

    /// Restart Numbering, or Set Numbering Value with `start`, at the
    /// caret's item.
    pub fn restart_numbering_here(&mut self, start: Option<i32>) {
        let para = self.sel.focus.para;
        if self.real_list(para).is_none() {
            return;
        }
        self.doc.begin(
            if start.is_some() {
                Cmd::SetNumberingValue.title()
            } else {
                Cmd::RestartNumbering.title()
            },
            self.sel,
        );
        self.doc.restart_numbering(MAIN, para, start);
        self.finish_edit(self.sel);
    }

    /// Bullets and Numbering's OK, for the selected paragraphs.
    pub fn apply_list_look(&mut self, choice: ListChoice) {
        let (first, last) = self.selected_paras();
        self.doc.begin(Cmd::BulletsAndNumbering.title(), self.sel);
        self.doc
            .apply_list_look(MAIN, first, last, choice.def, choice.whole);
        if choice.restart {
            self.doc.restart_numbering(MAIN, first, None);
        }
        self.editing.typing_chp = None;
        self.finish_edit(self.sel);
    }

    /// Customize's OK: list `list` numbers with `def`, for the whole list
    /// or from paragraph `from` on.
    pub fn set_list_definition_here(
        &mut self,
        list: u32,
        def: quill_core::numbering::ListDefinition,
        from: Option<usize>,
    ) {
        self.doc.begin("Customize List", self.sel);
        self.doc.set_list_definition(MAIN, list, def, from);
        self.finish_edit(self.sel);
    }

    /// Continue Numbering at the caret's item.
    pub fn continue_numbering_here(&mut self) {
        let para = self.sel.focus.para;
        if self.real_list(para).is_none() {
            return;
        }
        self.doc.begin(Cmd::ContinueNumbering.title(), self.sel);
        if !self.doc.continue_numbering(MAIN, para) {
            self.status = Some("There is no list above to continue.".into());
        }
        self.finish_edit(self.sel);
    }

    /// Whether the list the caret is in is numbered rather than bulleted.
    pub fn list_is_numbered(&self) -> bool {
        match self.real_list(self.sel.focus.para) {
            Some(r) => !self.doc.is_bulleted(r),
            None => numbered_mark_len(&self.doc.main.paras[self.sel.focus.para].text).is_some(),
        }
    }

    /// Right-click on a list: make the list round the caret numbered, or
    /// bulleted.
    pub(super) fn convert_list_here(&mut self, numbered: bool) {
        if !self.in_list() {
            return;
        }
        let para = self.sel.focus.para;
        if let Some(r) = self.real_list(para) {
            self.doc.begin(
                if numbered {
                    Cmd::ListToNumbered.title()
                } else {
                    Cmd::ListToBulleted.title()
                },
                self.sel,
            );
            self.doc.convert_list(MAIN, r.list, !numbered);
            self.finish_edit(self.sel);
            return;
        }
        let before = self.mark_lengths(self.sel);
        self.doc.begin(
            if numbered {
                Cmd::ListToNumbered.title()
            } else {
                Cmd::ListToBulleted.title()
            },
            self.sel,
        );
        convert_list(&mut self.doc, MAIN, para, numbered);
        self.finish_list_change(before);
    }

    /// End a change to list marks begun with `before` from `mark_lengths`.
    /// A bullet and a number are not the same length, so the selection
    /// moves with its text, and the caret stays after its mark.
    fn finish_list_change(&mut self, before: [(usize, bool); 2]) {
        self.editing.typing_chp = None;
        let sel = self.after_marks_changed(self.sel, before);
        let at = sel.focus;
        let len = self.list_mark(at.para).unwrap_or(0);
        let focus = Position::new(at.para, at.offset.max(len));
        let sel = if sel.is_empty() {
            Selection::caret(focus)
        } else {
            Selection::new(sel.anchor, focus)
        };
        self.finish_edit(sel);
    }

    /// Whether Tab (`deeper`) or Shift-Tab moves list items a level here:
    /// with the caret just after an item's mark, or a selection across
    /// paragraphs, where they can move that way.
    pub(super) fn list_level_key(&self, deeper: bool) -> bool {
        let at = self.sel.focus;
        let (first, last) = self.selected_paras();
        // A list item moves a level with the caret at its start, or with
        // items selected, as in Word.
        if (first..=last).any(|i| self.real_list(i).is_some()) {
            return if self.sel.is_empty() {
                at.offset == 0
            } else {
                first != last || self.sel.range().0.offset == 0
            };
        }
        let placed = if self.sel.is_empty() {
            self.list_mark(at.para) == Some(at.offset)
        } else {
            first != last
        };
        placed && can_change_list_level(&self.doc, MAIN, first, last, deeper)
    }

    /// Tab (`deeper`) or Shift-Tab in a list: move the selected items a
    /// level in or out (see `tools::change_list_level`).
    pub(super) fn change_list_level_here(&mut self, deeper: bool) {
        let (first, last) = self.selected_paras();
        if (first..=last).any(|i| self.real_list(i).is_some()) {
            self.doc.begin("List Level", self.sel);
            self.doc.change_list_level(MAIN, first, last, deeper);
            self.finish_edit(self.sel);
            return;
        }
        let before = self.mark_lengths(self.sel);
        self.doc.begin("List Level", self.sel);
        change_list_level(&mut self.doc, MAIN, first, last, deeper);
        self.finish_list_change(before);
    }

    /// Return on an empty item: an item of a nested list moves out a level,
    /// into the list round it; an item of an outer list ends the list.
    pub(super) fn leave_list_item(&mut self) {
        let para = self.sel.focus.para;
        if self.real_list(para).is_some() {
            self.doc.begin("List", self.sel);
            self.doc.leave_list(MAIN, para);
            self.finish_edit(self.sel);
            return;
        }
        if can_change_list_level(&self.doc, MAIN, para, para, false) {
            self.change_list_level_here(false);
        } else {
            self.end_list_here();
        }
    }

    /// Where the caret lands moving to `next`: never between a list mark
    /// and its tab.
    pub(super) fn past_list_mark(&self, next: Position, forward: bool) -> Position {
        match self.list_mark(next.para) {
            Some(len) if next.offset > 0 && next.offset < len => {
                Position::new(next.para, if forward { len } else { 0 })
            }
            _ => next,
        }
    }

    /// Whether Backspace, or Delete with `back` false, would hit the list
    /// mark at the caret, which goes as a whole.
    pub(super) fn on_list_mark(&self, back: bool) -> bool {
        let at = self.sel.focus;
        // Backspace at the start of an item takes its number off.
        if self.real_list(at.para).is_some() {
            return back && self.sel.is_empty() && at.offset == 0;
        }
        self.sel.is_empty()
            && self.list_mark(at.para).is_some_and(|len| {
                if back {
                    at.offset > 0 && at.offset <= len
                } else {
                    at.offset < len
                }
            })
    }

    /// Whether the caret is in a list paragraph with nothing after its mark.
    pub(super) fn on_empty_list_item(&self) -> bool {
        let at = self.sel.focus;
        if self.real_list(at.para).is_some() {
            return self.sel.is_empty() && self.doc.main.paras[at.para].is_empty();
        }
        self.sel.is_empty()
            && self.list_mark(at.para) == Some(self.doc.main.paras[at.para].len())
            && at.offset > 0
    }

    /// Take the list mark off the caret's paragraph, keeping its text. The
    /// caret stays where it was in that text.
    pub(super) fn end_list_here(&mut self) {
        let at = self.sel.focus;
        if self.real_list(at.para).is_some() {
            self.doc.begin("Remove Number", self.sel);
            self.doc.remove_list_number(MAIN, at.para);
            self.finish_edit(self.sel);
            return;
        }
        self.doc.begin(Cmd::Bullet.title(), self.sel);
        let len = end_list(&mut self.doc, MAIN, at.para);
        self.editing.typing_chp = None;
        let offset = at.offset.saturating_sub(len);
        self.finish_edit(Selection::caret(Position::new(at.para, offset)));
    }

    /// The mark and tab to start the next paragraph with, when Return at
    /// `at` splits a list paragraph after its mark.
    pub(super) fn list_mark_to_carry(&self, at: Position) -> Option<(String, CharProps)> {
        let len = self.list_mark(at.para).filter(|len| at.offset >= *len)?;
        let p = &self.doc.main.paras[at.para];
        Some((next_list_mark(&p.text[..len]), p.chp_of_char(0)))
    }

    /// Whether the caret is in an empty paragraph of a quote, in a Markdown
    /// file.
    pub(super) fn on_empty_quote(&self) -> bool {
        let p = &self.doc.main.paras[self.sel.focus.para];
        self.sel.is_empty()
            && self.is_markdown_file()
            && p.is_empty()
            && !p.pap.in_table
            && p.pap.borders.left.style != quill_core::props::BorderStyle::None
    }

    /// Take the caret's paragraph out of one level of quote.
    pub(super) fn leave_quote_here(&mut self) {
        let para = self.sel.focus.para;
        self.doc.begin("Quote", self.sel);
        self.doc.format_paras(MAIN, para, para, |pap| {
            quill_formats::markdown::leave_quote(pap);
        });
        self.finish_edit(self.sel);
    }

    /// After a space: "* " or "- " at the start of a paragraph starts a
    /// list. It is an undo step of its own, so Command-Z leaves what was
    /// typed. `at` is where the space went.
    pub(super) fn auto_list(&mut self, at: Position) {
        if !quill_base::settings::with(|s| s.auto_lists) {
            return;
        }
        // "* ", "- " or "> " starts a bulleted list, and "1. ", "a) ",
        // "i. " and the like a numbered one, at the start of a paragraph
        // that is not in a list yet, as Word's AutoFormat does.
        let p = &self.doc.main.paras[at.para];
        if p.pap.list.is_some() {
            return;
        }
        let Some(kind) = p
            .text
            .get(..at.offset)
            .and_then(quill_core::numbering::TypedList::parse)
        else {
            return;
        };
        if self.doc.has_control_in(MAIN, Position::new(at.para, 0), at) {
            return;
        }
        let sel = self.sel;
        self.doc.begin("Automatic List", sel);
        self.doc
            .start_typed_list(MAIN, at.para, at.offset + 1, &kind);
        self.editing.typing_chp = None;
        self.finish_edit(Selection::caret(Position::new(at.para, 0)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docview::Clipboard;
    use quill_base::commands::Cmd;

    fn view(text: &str) -> DocView {
        DocView::new(quill_core::text::from_plain_text(text), "Lists".into())
    }

    fn texts(v: &DocView) -> Vec<&str> {
        v.doc.main.paras.iter().map(|p| p.text.as_str()).collect()
    }

    /// Each paragraph as it shows: its list number or bullet, a tab, and
    /// its text.
    fn shown(v: &DocView) -> Vec<String> {
        quill_core::numbering::labels(&v.doc.styles.numbering, &v.doc.main.paras)
            .into_iter()
            .zip(&v.doc.main.paras)
            .map(|(l, p)| match l {
                Some(l) => format!("{}\t{}", l.text, p.text),
                None => p.text.clone(),
            })
            .collect()
    }

    #[test]
    fn typing_a_star_or_a_number_starts_a_real_list_and_undo_leaves_the_typing() {
        let mut clip = Clipboard::without_system();
        let mut v = view("");
        v.type_text("*");
        v.type_text(" ");
        v.type_text("one");
        // The bullet is not text: the paragraph holds only what was typed
        // after it, and hangs half an inch in, as Word's lists do.
        assert_eq!(texts(&v), ["one"]);
        assert_eq!(shown(&v), ["\u{2022}\tone"]);
        assert_eq!(
            (v.doc.main.paras[0].pap.left, v.doc.main.paras[0].pap.first),
            (720, -360)
        );
        let mut v = view("");
        v.type_text("a)");
        v.type_text(" ");
        v.type_text("first");
        v.exec(Cmd::NewParagraph, false, &mut clip);
        v.type_text("second");
        assert_eq!(shown(&v), ["a)\tfirst", "b)\tsecond"]);
        let mut v = view("");
        v.type_text("-");
        v.type_text(" ");
        v.exec(Cmd::Undo, false, &mut clip);
        assert_eq!(texts(&v), ["- "]);
        assert!(v.doc.main.paras[0].pap.list.is_none());
    }

    #[test]
    fn a_normal_paragraph_in_a_list_takes_list_paragraph_and_gives_it_back() {
        let mut clip = Clipboard::without_system();
        let mut v = view("One\nTwo");
        let list_style = v.doc.styles.find("List Paragraph").unwrap();
        let heading = v.doc.styles.find("heading 1").unwrap();
        v.doc.apply_style(MAIN, 1, 1, heading);
        v.exec(Cmd::SelectAll, false, &mut clip);
        v.exec(Cmd::NumberedList, false, &mut clip);
        let styles =
            |v: &DocView| -> Vec<u16> { v.doc.main.paras.iter().map(|p| p.pap.style).collect() };
        // A heading keeps its style, as in Word.
        assert_eq!(styles(&v), [list_style, heading]);
        assert_eq!(v.doc.main.paras[0].pap.left, 720);
        v.exec(Cmd::NumberedList, false, &mut clip);
        assert_eq!(styles(&v), [0, heading]);
        assert_eq!(v.doc.main.paras[0].pap.left, 0);
        // So does a list typed at the start of a paragraph.
        let mut v = view("");
        v.type_text("1.");
        v.type_text(" ");
        assert_eq!(v.doc.main.paras[0].pap.style, list_style);
    }

    #[test]
    fn a_tab_after_a_number_or_a_star_starts_a_real_list_too() {
        let mut clip = Clipboard::without_system();
        let mut v = view("");
        v.type_text("1.");
        v.exec(Cmd::Tab, false, &mut clip);
        v.type_text("one");
        v.exec(Cmd::NewParagraph, false, &mut clip);
        v.type_text("two");
        assert_eq!(texts(&v), ["one", "two"]);
        assert_eq!(shown(&v), ["1.\tone", "2.\ttwo"]);
        let mut v = view("");
        v.type_text("*");
        v.exec(Cmd::Tab, false, &mut clip);
        assert_eq!(shown(&v), ["\u{2022}\t"]);
        // Option-Tab types a plain tab and starts nothing.
        let mut v = view("");
        v.type_text("1.");
        v.exec(Cmd::TabChar, false, &mut clip);
        assert_eq!(texts(&v), ["1.\t"]);
        assert!(v.doc.main.paras[0].pap.list.is_none());
    }

    #[test]
    fn return_carries_the_list_and_an_empty_item_steps_out() {
        let mut clip = Clipboard::without_system();
        let mut v = view("One");
        v.exec(Cmd::NumberedList, false, &mut clip);
        v.set_selection(Selection::caret(Position::new(0, 3)));
        v.exec(Cmd::NewParagraph, false, &mut clip);
        v.type_text("Two");
        v.exec(Cmd::NewParagraph, false, &mut clip);
        assert_eq!(shown(&v), ["1.\tOne", "2.\tTwo", "3.\t"]);
        // Return on the empty item ends the list.
        v.exec(Cmd::NewParagraph, false, &mut clip);
        assert_eq!(shown(&v), ["1.\tOne", "2.\tTwo", ""]);
        assert_eq!(v.doc.main.paras[2].pap.left, 0);
    }

    #[test]
    fn tab_and_shift_tab_change_an_item_s_level_and_numbers_follow() {
        let mut clip = Clipboard::without_system();
        let mut v = view("One\nTwo\nThree");
        v.exec(Cmd::SelectAll, false, &mut clip);
        v.exec(Cmd::NumberedList, false, &mut clip);
        assert_eq!(shown(&v), ["1.\tOne", "2.\tTwo", "3.\tThree"]);
        v.set_selection(Selection::caret(Position::new(1, 0)));
        v.exec(Cmd::Tab, false, &mut clip);
        assert_eq!(shown(&v), ["1.\tOne", "a.\tTwo", "2.\tThree"]);
        assert_eq!(v.doc.main.paras[1].pap.left, 1440);
        // A Tab in the text is an ordinary tab.
        v.set_selection(Selection::caret(Position::new(1, 3)));
        v.exec(Cmd::Tab, false, &mut clip);
        assert_eq!(texts(&v)[1], "Two\t");
        v.set_selection(Selection::caret(Position::new(1, 0)));
        v.exec(Cmd::PrevCell, false, &mut clip);
        assert_eq!(shown(&v)[1], "2.\tTwo\t");
        // Return on an empty nested item moves it out a level first.
        v.set_selection(Selection::caret(Position::new(2, 5)));
        v.exec(Cmd::NewParagraph, false, &mut clip);
        v.exec(Cmd::Tab, false, &mut clip);
        assert_eq!(shown(&v)[3], "a.\t");
        v.exec(Cmd::NewParagraph, false, &mut clip);
        assert_eq!(shown(&v)[3], "4.\t");
    }

    #[test]
    fn numbers_count_again_when_items_come_and_go_and_lists_convert() {
        let mut clip = Clipboard::without_system();
        let mut v = view("One\nTwo\nThree");
        v.exec(Cmd::SelectAll, false, &mut clip);
        v.exec(Cmd::NumberedList, false, &mut clip);
        // Take the middle paragraph out of the list: the third becomes 2.
        v.set_selection(Selection::caret(Position::new(1, 0)));
        v.exec(Cmd::NumberedList, false, &mut clip);
        assert_eq!(shown(&v), ["1.\tOne", "Two", "2.\tThree"]);
        // Back in, it joins the list above.
        v.exec(Cmd::NumberedList, false, &mut clip);
        assert_eq!(shown(&v), ["1.\tOne", "2.\tTwo", "3.\tThree"]);
        v.exec(Cmd::ListToBulleted, false, &mut clip);
        assert_eq!(
            shown(&v),
            ["\u{2022}\tOne", "\u{2022}\tTwo", "\u{2022}\tThree"]
        );
        v.exec(Cmd::Undo, false, &mut clip);
        assert_eq!(shown(&v), ["1.\tOne", "2.\tTwo", "3.\tThree"]);
    }

    #[test]
    fn list_items_pasted_into_another_document_keep_their_own_list() {
        let mut clip = Clipboard::without_system();
        let mut a = view("One\nTwo");
        a.exec(Cmd::SelectAll, false, &mut clip);
        a.exec(Cmd::NumberedList, false, &mut clip);
        a.exec(Cmd::SelectAll, false, &mut clip);
        a.exec(Cmd::Copy, false, &mut clip);
        // The other document's first list is a bulleted one, with the
        // same number the copied list has in its own document.
        let mut b = view("Dot\n");
        b.set_selection(Selection::caret(Position::new(0, 0)));
        b.exec(Cmd::Bullet, false, &mut clip);
        b.set_selection(Selection::caret(Position::new(1, 0)));
        b.exec(Cmd::Paste, false, &mut clip);
        // The copied list comes in as a numbered list of its own. The copy
        // ran to the end of its document, so its last paragraph keeps its
        // format on the empty line it lands on, as a Select All copy does
        // in Word.
        assert_eq!(shown(&b), ["\u{2022}\tDot", "1.\tOne", "2.\tTwo"]);
        // Within one document, a copy stays in its list and counts on.
        a.set_selection(Selection::caret(Position::new(1, 3)));
        a.exec(Cmd::NewParagraph, false, &mut clip);
        a.exec(Cmd::Paste, false, &mut clip);
        assert_eq!(shown(&a), ["1.\tOne", "2.\tTwo", "3.\tOne", "4.\tTwo"]);
    }

    #[test]
    fn copied_plain_text_has_the_list_numbers() {
        let mut clip = Clipboard::without_system();
        let mut v = view("One\nTwo\nThree");
        v.exec(Cmd::SelectAll, false, &mut clip);
        v.exec(Cmd::NumberedList, false, &mut clip);
        let mut copied = |v: &mut DocView, from: (usize, usize), to: (usize, usize)| {
            v.set_selection(Selection::new(
                Position::new(from.0, from.1),
                Position::new(to.0, to.1),
            ));
            v.exec(Cmd::Copy, false, &mut clip);
            // Copied text has Windows' line ends on Windows.
            clip.plain_text_copied().unwrap().replace("\r\n", "\n")
        };
        assert_eq!(
            copied(&mut v, (0, 0), (2, 5)),
            "1.\tOne\n2.\tTwo\n3.\tThree"
        );
        // The numbers are the ones shown, not counted from the copy's start.
        assert_eq!(copied(&mut v, (1, 0), (2, 0)), "2.\tTwo\n");
        // An item the copy starts partway through has no number.
        assert_eq!(copied(&mut v, (0, 1), (1, 2)), "ne\n2.\tTw");
        // Nor has text from inside one paragraph, even from its start.
        assert_eq!(copied(&mut v, (1, 0), (1, 3)), "Two");
        // The document itself is as it was.
        assert_eq!(texts(&v), ["One", "Two", "Three"]);
    }

    #[test]
    fn restart_and_continue_numbering_at_an_item() {
        let mut clip = Clipboard::without_system();
        let mut v = view("One\nTwo\nThree");
        v.exec(Cmd::SelectAll, false, &mut clip);
        v.exec(Cmd::NumberedList, false, &mut clip);
        v.set_selection(Selection::caret(Position::new(1, 1)));
        assert!(v.in_numbered_list());
        assert_eq!(v.list_number_here(), Some(2));
        v.exec(Cmd::RestartNumbering, false, &mut clip);
        assert_eq!(shown(&v), ["1.\tOne", "1.\tTwo", "2.\tThree"]);
        v.exec(Cmd::ContinueNumbering, false, &mut clip);
        assert_eq!(shown(&v), ["1.\tOne", "2.\tTwo", "3.\tThree"]);
        v.restart_numbering_here(Some(10));
        assert_eq!(shown(&v), ["1.\tOne", "10.\tTwo", "11.\tThree"]);
        v.exec(Cmd::Undo, false, &mut clip);
        assert_eq!(shown(&v), ["1.\tOne", "2.\tTwo", "3.\tThree"]);
    }

    #[test]
    fn backspace_at_an_item_s_start_takes_its_number_off_and_keeps_the_text() {
        let mut clip = Clipboard::without_system();
        let mut v = view("One\nTwo");
        v.exec(Cmd::SelectAll, false, &mut clip);
        v.exec(Cmd::Bullet, false, &mut clip);
        v.set_selection(Selection::caret(Position::new(1, 0)));
        v.exec(Cmd::Backspace, false, &mut clip);
        assert_eq!(texts(&v), ["One", "Two"]);
        assert_eq!(shown(&v), ["\u{2022}\tOne", "Two"]);
        // The text stays where it was, its first line no longer hanging.
        assert_eq!(
            (v.doc.main.paras[1].pap.left, v.doc.main.paras[1].pap.first),
            (720, 0)
        );
        // Then Backspace joins it to the paragraph above, as usual.
        v.exec(Cmd::Backspace, false, &mut clip);
        assert_eq!(texts(&v), ["OneTwo"]);
    }

    #[test]
    fn return_before_the_bullet_is_an_ordinary_return() {
        let mut clip = Clipboard::without_system();
        let mut v = view("•\tone");
        v.exec(Cmd::NewParagraph, false, &mut clip);
        assert_eq!(texts(&v), ["", "•\tone"]);
    }

    #[test]
    fn arrows_step_over_the_bullet_and_tab_as_one() {
        let mut clip = Clipboard::without_system();
        let mut v = view("•\tone");
        v.exec(Cmd::Right, false, &mut clip);
        assert_eq!(v.sel.focus, Position::new(0, 4));
        v.exec(Cmd::Left, false, &mut clip);
        assert_eq!(v.sel.focus, Position::new(0, 0));
    }

    #[test]
    fn the_setting_turns_typed_lists_off() {
        quill_base::settings::update(|s| s.auto_lists = false);
        let mut v = view("");
        v.type_text("*");
        v.type_text(" ");
        quill_base::settings::update(|s| s.auto_lists = true);
        assert_eq!(texts(&v), ["* "]);
    }

    #[test]
    fn return_on_empty_items_and_quotes_steps_out_of_a_markdown_file_s_blocks() {
        let mut clip = Clipboard::without_system();
        let (doc, _) = quill_formats::markdown::read("> Quoted\n>\n> 1. one\n", None);
        let mut v = DocView::new(doc, "Notes".into());
        v.path = Some("notes.md".into());
        let last = v.doc.main.paras.len() - 1;
        let end = v.doc.main.paras[last].len();
        v.sel = Selection::caret(Position::new(last, end));
        // Markdown's lists are lists. Return carries the next number.
        assert_eq!(shown(&v)[last], "1.\tone");
        v.exec(Cmd::NewParagraph, false, &mut clip);
        assert_eq!(shown(&v)[last + 1], "2.\t");
        // On the empty item it ends the list, still in the quote.
        v.exec(Cmd::NewParagraph, false, &mut clip);
        assert_eq!(v.doc.main.paras.len(), last + 2);
        assert_eq!(shown(&v)[last + 1], "");
        assert_ne!(
            v.doc.main.paras[last + 1].pap.borders.left.style,
            quill_core::props::BorderStyle::None
        );
        // Once more and it is out of the quote, back to normal text.
        v.exec(Cmd::NewParagraph, false, &mut clip);
        v.type_text("Plain");
        let md = quill_formats::markdown::write(&v.doc);
        assert!(md.contains("> 1. one"), "{md}");
        assert!(md.trim_end().ends_with("\n\nPlain"), "{md}");
        // Not in an ordinary document: there a numbered line is just text.
        let mut v = view("1.\tone");
        v.sel = Selection::caret(Position::new(0, 6));
        v.exec(Cmd::NewParagraph, false, &mut clip);
        assert_eq!(texts(&v), ["1.\tone", ""]);
    }
}
