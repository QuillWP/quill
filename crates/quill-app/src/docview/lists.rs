//! Bulleted paragraphs as you type: Return carries the bullet on or ends
//! the list, Backspace takes it off, and "* " or "- " starts one. A bullet
//! is typed text (see `tools::bullet`), a mark and a tab that act as one.
//! In a Markdown file numbered items work the same way, and Return on an
//! empty paragraph in a quote takes it out of the quote.

use super::*;
use quill_core::CharProps;
use quill_core::tools::{
    can_change_list_level, change_list_level, convert_list, end_list, is_list_item, list_mark_len,
    next_list_mark, numbered_mark_len, renumber_list, start_list,
};

impl DocView {
    /// The length of the list mark of paragraph `para`, if it has one.
    fn list_mark(&self, para: usize) -> Option<usize> {
        if self.in_markdown_source() {
            return None;
        }
        let p = &self.doc.main.paras[para];
        let text = &p.text;
        list_mark_len(text).or_else(|| {
            // A number and a tab is a list mark in a Markdown file and in a
            // paragraph the list took over (the List Item style).
            (self.is_markdown_file() || is_list_item(&self.doc, p))
                .then(|| numbered_mark_len(text))
                .flatten()
        })
    }

    /// Count the numbered lists round the caret again after an edit, keeping
    /// the selection on its text. Part of the edit's own undo step.
    pub(super) fn renumber_list_near(&mut self, sel: Selection) -> Selection {
        let at = sel.focus;
        if self.in_markdown_source()
            || at.para >= self.doc.main.paras.len()
            || self.list_mark(at.para).is_none()
        {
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
        Selection::new(shift(sel.anchor, before[0]), shift(sel.focus, before[1]))
    }

    /// Whether the caret is in a paragraph of a list.
    pub fn in_list(&self) -> bool {
        !self.in_markdown_source() && self.list_mark(self.sel.focus.para).is_some()
    }

    /// Whether the list the caret is in is numbered rather than bulleted.
    pub fn list_is_numbered(&self) -> bool {
        numbered_mark_len(&self.doc.main.paras[self.sel.focus.para].text).is_some()
    }

    /// Right-click on a list: make the list round the caret numbered, or
    /// bulleted.
    pub(super) fn convert_list_here(&mut self, numbered: bool) {
        if !self.in_list() {
            return;
        }
        let para = self.sel.focus.para;
        let before = self.mark_lengths(self.sel);
        self.doc.begin(
            if numbered {
                "Numbered List"
            } else {
                "Bulleted List"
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
        self.typing_chp = None;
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
        if self.in_markdown_source() {
            return false;
        }
        let at = self.sel.focus;
        let (first, last) = self.selected_paras();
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
        let before = self.mark_lengths(self.sel);
        self.doc.begin("List Level", self.sel);
        change_list_level(&mut self.doc, MAIN, first, last, deeper);
        self.finish_list_change(before);
    }

    /// Return on an empty item: an item of a nested list moves out a level,
    /// into the list round it; an item of an outer list ends the list.
    pub(super) fn leave_list_item(&mut self) {
        let para = self.sel.focus.para;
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
        self.sel.is_empty()
            && self.list_mark(at.para) == Some(self.doc.main.paras[at.para].len())
            && at.offset > 0
    }

    /// Take the list mark off the caret's paragraph, keeping its text. The
    /// caret stays where it was in that text.
    pub(super) fn end_list_here(&mut self) {
        let at = self.sel.focus;
        self.doc.begin("Bullet", self.sel);
        let len = end_list(&mut self.doc, MAIN, at.para);
        self.typing_chp = None;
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
            && !self.in_markdown_source()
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
        if !crate::settings::with(|s| s.auto_lists) || self.in_markdown_source() {
            return;
        }
        // "* " and "- " start a bulleted list, "1. " and "1) " a numbered
        // one, only at the start of a paragraph.
        let typed = &self.doc.main.paras[at.para].text;
        let (mark, len) = match (at.offset, typed.get(..at.offset)) {
            (1, Some("*")) => ("•", 2),
            (1, Some("-")) => ("-", 2),
            (2, Some("1.")) | (2, Some("1)")) => ("1.", 3),
            _ => return,
        };
        let sel = self.sel;
        self.doc.begin("List", sel);
        start_list(&mut self.doc, MAIN, at.para, len, mark);
        self.typing_chp = None;
        let end = self.list_mark(at.para).unwrap_or(0);
        self.finish_edit(Selection::caret(Position::new(at.para, end)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(text: &str) -> DocView {
        DocView::new(quill_core::text::from_plain_text(text), "Lists".into())
    }

    fn texts(v: &DocView) -> Vec<&str> {
        v.doc.main.paras.iter().map(|p| p.text.as_str()).collect()
    }

    #[test]
    fn typing_a_star_or_hyphen_starts_a_list_and_undo_leaves_the_typing() {
        let mut clip = Clipboard::without_system();
        let mut v = view("");
        v.type_text("*");
        v.type_text(" ");
        v.type_text("one");
        assert_eq!(texts(&v), ["•\tone"]);
        assert_eq!(v.doc.main.paras[0].pap.first, -360);

        let mut v = view("");
        v.type_text("-");
        v.type_text(" ");
        assert_eq!(texts(&v), ["-\t"]);
        v.exec(Cmd::Undo, false, &mut clip);
        assert_eq!(texts(&v), ["- "]);

        // Only at the start of a paragraph.
        let mut v = view("a");
        v.sel = Selection::caret(Position::new(0, 1));
        v.type_text("-");
        v.type_text(" ");
        assert_eq!(texts(&v), ["a- "]);
    }

    #[test]
    fn return_carries_the_bullet_and_ends_the_list_on_an_empty_one() {
        let mut clip = Clipboard::without_system();
        let mut v = view("");
        v.type_text("*");
        v.type_text(" ");
        v.type_text("one");
        v.exec(Cmd::NewParagraph, false, &mut clip);
        assert_eq!(texts(&v), ["•\tone", "•\t"]);
        assert_eq!(v.sel.focus, Position::new(1, 4));
        assert_eq!(v.doc.main.paras[1].pap.first, -360);
        v.exec(Cmd::NewParagraph, false, &mut clip);
        assert_eq!(texts(&v), ["•\tone", ""]);
        assert_eq!(v.sel.focus, Position::new(1, 0));
        assert_eq!(v.doc.main.paras[1].pap.first, 0);
        assert_eq!(v.doc.main.paras[1].pap.left, 0);
        v.type_text("after");
        assert_eq!(texts(&v), ["•\tone", "after"]);
    }

    #[test]
    fn a_numbered_list_continues_until_return_on_an_empty_item_and_the_style_comes_back() {
        let mut clip = Clipboard::without_system();
        let mut v = view("");
        let item = v.doc.styles.find("List Item").unwrap();
        v.type_text("1");
        v.type_text(".");
        v.type_text(" ");
        v.type_text("one");
        assert_eq!(texts(&v), ["1.\tone"]);
        assert_eq!(v.doc.main.paras[0].pap.style, item);
        v.exec(Cmd::NewParagraph, false, &mut clip);
        v.type_text("two");
        v.exec(Cmd::NewParagraph, false, &mut clip);
        assert_eq!(texts(&v), ["1.\tone", "2.\ttwo", "3.\t"]);
        assert!(v.doc.main.paras.iter().all(|p| p.pap.style == item));
        // Return on the empty item ends the list: Normal text again.
        v.exec(Cmd::NewParagraph, false, &mut clip);
        assert_eq!(texts(&v), ["1.\tone", "2.\ttwo", ""]);
        assert_eq!(v.doc.main.paras[2].pap.style, 0);
        assert_eq!(v.doc.main.paras[2].pap.left, 0);
        v.type_text("after");
        assert_eq!(texts(&v), ["1.\tone", "2.\ttwo", "after"]);
        // Right-click on the list switches its kind, one undo step.
        v.sel = Selection::caret(Position::new(1, 3));
        assert!(v.in_list() && v.list_is_numbered());
        v.exec(Cmd::ListToBulleted, false, &mut clip);
        assert_eq!(texts(&v), ["•\tone", "•\ttwo", "after"]);
        assert!(!v.list_is_numbered());
        v.exec(Cmd::Undo, false, &mut clip);
        assert_eq!(texts(&v), ["1.\tone", "2.\ttwo", "after"]);
    }

    #[test]
    fn changing_a_list_keeps_the_selection_on_its_text_when_the_marks_change_length() {
        let mut clip = Clipboard::without_system();
        // "•\t" is four bytes and "1.\t" three: a caret after the bullet
        // must not land inside the "é" that follows it.
        let mut v = view("éa\nb");
        v.sel = Selection::new(Position::new(0, 0), Position::new(1, 1));
        v.exec(Cmd::Bullet, false, &mut clip);
        assert_eq!(texts(&v), ["•\téa", "•\tb"]);
        v.sel = Selection::caret(Position::new(0, 4));
        v.exec(Cmd::ListToNumbered, false, &mut clip);
        assert_eq!(texts(&v), ["1.\téa", "2.\tb"]);
        assert_eq!(v.sel, Selection::caret(Position::new(0, 3)));
        v.type_text("x");
        assert_eq!(texts(&v), ["1.\txéa", "2.\tb"]);
        v.exec(Cmd::Undo, false, &mut clip);
        v.exec(Cmd::Undo, false, &mut clip);
        assert_eq!(texts(&v), ["•\téa", "•\tb"]);
        v.exec(Cmd::Redo, false, &mut clip);
        assert_eq!(texts(&v), ["1.\téa", "2.\tb"]);

        // Both ends of a selection stay on the same text, in different
        // items whose marks change by different amounts.
        let lines: Vec<String> = (1..=10).map(|n| format!("“{n}")).collect();
        let mut v = view(&lines.join("\n"));
        v.sel = Selection::new(Position::new(0, 0), Position::new(9, 5));
        v.exec(Cmd::NumberedList, false, &mut clip);
        assert_eq!(v.doc.main.paras[9].text, "10.\t“10");
        // From after the quote in item 2 to after the quote in item 10.
        v.sel = Selection::new(Position::new(1, 6), Position::new(9, 7));
        v.exec(Cmd::ListToBulleted, false, &mut clip);
        assert_eq!(v.doc.main.paras[1].text, "•\t“2");
        assert_eq!(v.doc.main.paras[9].text, "•\t“10");
        assert_eq!(
            v.sel,
            Selection::new(Position::new(1, 7), Position::new(9, 7))
        );
        let chosen = v.doc.main.text_of(v.sel.anchor, v.sel.focus);
        assert!(chosen.starts_with("2\n") && chosen.ends_with("\n•\t“"));
        v.exec(Cmd::ListToNumbered, false, &mut clip);
        assert_eq!(
            v.sel,
            Selection::new(Position::new(1, 6), Position::new(9, 7))
        );
    }

    #[test]
    fn tab_shift_tab_and_return_move_items_between_nested_lists() {
        let mut clip = Clipboard::without_system();
        let mut v = view("item 1\nitem 2\nitem 3");
        v.sel = Selection::new(Position::new(0, 0), Position::new(2, 1));
        v.exec(Cmd::NumberedList, false, &mut clip);
        // Return after item 3, then Tab just after the new mark: a list
        // nested under item 3, numbered from 1.
        v.sel = Selection::caret(Position::new(2, 9));
        v.exec(Cmd::NewParagraph, false, &mut clip);
        assert_eq!(
            texts(&v),
            ["1.\titem 1", "2.\titem 2", "3.\titem 3", "4.\t"]
        );
        v.exec(Cmd::Tab, false, &mut clip);
        assert_eq!(texts(&v)[3], "1.\t");
        assert_eq!(v.sel, Selection::caret(Position::new(3, 3)));
        v.type_text("item 3a");
        v.exec(Cmd::NewParagraph, false, &mut clip);
        v.type_text("item 3b");
        assert_eq!(
            texts(&v),
            [
                "1.\titem 1",
                "2.\titem 2",
                "3.\titem 3",
                "1.\titem 3a",
                "2.\titem 3b"
            ]
        );
        // Right-click the nested list to bullets: the outer one stays.
        v.exec(Cmd::ListToBulleted, false, &mut clip);
        assert_eq!(
            texts(&v)[2..],
            ["3.\titem 3", "\u{25E6}\titem 3a", "\u{25E6}\titem 3b"]
        );
        // Return on an empty nested item moves it out to the outer list;
        // Return again ends the list.
        v.sel = Selection::caret(Position::new(4, 11));
        v.exec(Cmd::NewParagraph, false, &mut clip);
        assert_eq!(texts(&v)[5], "\u{25E6}\t");
        v.exec(Cmd::NewParagraph, false, &mut clip);
        assert_eq!(texts(&v)[5], "4.\t");
        v.exec(Cmd::NewParagraph, false, &mut clip);
        assert_eq!(texts(&v)[5], "");
        // Shift-Tab after the mark of 3a moves it out, and Undo puts it back.
        v.sel = Selection::caret(Position::new(3, 4));
        v.exec(Cmd::PrevCell, false, &mut clip);
        assert_eq!(
            texts(&v)[2..5],
            ["3.\titem 3", "4.\titem 3a", "\u{25E6}\titem 3b"]
        );
        v.exec(Cmd::Undo, false, &mut clip);
        assert_eq!(
            texts(&v)[2..5],
            ["3.\titem 3", "\u{25E6}\titem 3a", "\u{25E6}\titem 3b"]
        );
        // Tab on the first item has nothing to nest under: it types a tab,
        // as before. Inside an item's text Tab types a tab too.
        v.sel = Selection::caret(Position::new(0, 3));
        v.exec(Cmd::Tab, false, &mut clip);
        assert_eq!(texts(&v)[0], "1.\t\titem 1");
        v.exec(Cmd::Undo, false, &mut clip);
        v.sel = Selection::caret(Position::new(1, 5));
        v.exec(Cmd::Tab, false, &mut clip);
        assert_eq!(texts(&v)[1], "2.\tit\tem 2");
    }

    #[test]
    fn a_numbered_list_counts_again_when_an_item_is_added_or_taken_out() {
        let mut clip = Clipboard::without_system();
        let mut v = view("one\ntwo\nthree");
        v.sel = Selection::new(Position::new(0, 0), Position::new(2, 5));
        v.exec(Cmd::NumberedList, false, &mut clip);
        assert_eq!(texts(&v), ["1.\tone", "2.\ttwo", "3.\tthree"]);
        // Return at the end of the first item makes a new 2 and moves the rest on.
        v.sel = Selection::caret(Position::new(0, 6));
        v.exec(Cmd::NewParagraph, false, &mut clip);
        v.type_text("new");
        assert_eq!(texts(&v), ["1.\tone", "2.\tnew", "3.\ttwo", "4.\tthree"]);
        assert_eq!(v.sel.focus, Position::new(1, 6));
        // Ending an item in the middle leaves the rest as a list of its own,
        // keeping the numbers it has.
        v.sel = Selection::caret(Position::new(1, 3));
        v.exec(Cmd::Backspace, false, &mut clip);
        assert_eq!(texts(&v), ["1.\tone", "new", "3.\ttwo", "4.\tthree"]);
        // Undo puts back the whole step, numbers included.
        v.exec(Cmd::Undo, false, &mut clip);
        assert_eq!(texts(&v), ["1.\tone", "2.\tnew", "3.\ttwo", "4.\tthree"]);
    }

    #[test]
    fn return_before_the_bullet_is_an_ordinary_return() {
        let mut clip = Clipboard::without_system();
        let mut v = view("•\tone");
        v.exec(Cmd::NewParagraph, false, &mut clip);
        assert_eq!(texts(&v), ["", "•\tone"]);
    }

    #[test]
    fn backspace_and_delete_take_the_bullet_and_tab_together() {
        let mut clip = Clipboard::without_system();
        let mut v = view("");
        v.type_text("*");
        v.type_text(" ");
        v.type_text("one");
        v.exec(Cmd::Left, false, &mut clip);
        v.exec(Cmd::Left, false, &mut clip);
        v.exec(Cmd::Left, false, &mut clip);
        assert_eq!(v.sel.focus, Position::new(0, 4));
        v.exec(Cmd::Backspace, false, &mut clip);
        assert_eq!(texts(&v), ["one"]);
        assert_eq!(v.sel.focus, Position::new(0, 0));
        assert_eq!(v.doc.main.paras[0].pap.first, 0);
        v.exec(Cmd::Undo, false, &mut clip);
        assert_eq!(texts(&v), ["•\tone"]);
        v.sel = Selection::caret(Position::new(0, 0));
        v.exec(Cmd::DeleteForward, false, &mut clip);
        assert_eq!(texts(&v), ["one"]);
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
        crate::settings::update(|s| s.auto_lists = false);
        let mut v = view("");
        v.type_text("*");
        v.type_text(" ");
        crate::settings::update(|s| s.auto_lists = true);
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
        // Return carries the next number.
        v.exec(Cmd::NewParagraph, false, &mut clip);
        assert_eq!(v.doc.main.paras[last + 1].text, "2.\t");
        // On the empty item it ends the list, still in the quote.
        v.exec(Cmd::NewParagraph, false, &mut clip);
        assert_eq!(v.doc.main.paras.len(), last + 2);
        assert_eq!(v.doc.main.paras[last + 1].text, "");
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
