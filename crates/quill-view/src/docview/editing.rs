//! Keyboard commands, selection mutation, formatting, and ruler edits.

use super::autocorrect::ends_word;
use super::clipboard::Clipboard;
use super::{DocView, Effect, MAIN, Repeatable, SIZE_STEPS, table_edit};
use quill_base::commands::Cmd;
use quill_core::APP_NAME;
use quill_core::para::{Mark, chars};
use quill_core::props::{Align, CharProps, LineSpacing, ParaProps, Underline};
use quill_core::{Position, Selection, table};

mod exec;

/// Plain user text that cannot smuggle Quill's object, field, note or
/// annotation sentinels into an ordinary character run.
fn service_text(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|&c| {
            (!c.is_control() || matches!(c, '\n' | '\t'))
                && !matches!(
                    c,
                    chars::OBJECT
                        | chars::FIELD_PAGE
                        | chars::FIELD_PAGES
                        | chars::FIELD_DATE
                        | chars::FIELD_TIME
                        | chars::FOOTNOTE
                        | chars::CITATION
                        | chars::ANNOTATION
                )
        })
        .collect()
}

impl DocView {
    // ----- keyboard -----

    /// Insert typed text, replacing the selection.
    pub fn type_text(&mut self, text: &str) {
        let text: String = text
            .chars()
            .filter(|c| !c.is_control() || *c == '\t')
            .collect();
        if text.is_empty() || (self.sel.is_empty() && self.on_row_mark()) {
            return;
        }
        let heading = self.outline_heading_to_come();
        self.doc.begin_typing(self.sel);
        let (at, mut chp) = self.delete_for_text();
        if let Some(h) = heading {
            self.doc.apply_style(MAIN, 0, 0, h);
            self.editing.typing_chp = None;
            chp = self.doc.main.paras[at.para].chp_at(at.offset);
        }
        self.outline_state.outline_start = false;
        let text = if quill_base::settings::with(|s| s.smart_quotes) {
            let before = self.doc.main.paras[at.para].text[..at.offset]
                .chars()
                .next_back();
            smart_quotes(&text, before)
        } else {
            text
        };
        // A letter that starts a sentence is typed as typed and then made a
        // capital as a step of its own, so Undo brings back the lowercase.
        let capital = if quill_base::settings::with(|s| s.auto_capitalize) {
            capitalized(&text, &self.doc.main.paras[at.para].text[..at.offset])
        } else {
            text.clone()
        };
        let end = self.doc.insert_text(MAIN, at, &text, chp);
        self.editing.caret_formats.clear();
        if !self.finish_edit(Selection::caret(end)) {
            return;
        }
        if capital != text {
            self.doc.begin("Capitalization", self.sel);
            self.doc.delete(MAIN, at, end);
            let end = self.doc.insert_text(MAIN, at, &capital, chp);
            self.finish_edit(Selection::caret(end));
        }
        let mut typed = text.chars();
        let at = match (typed.next(), typed.next()) {
            (Some(c), None) if ends_word(c) => self.autocorrect(at),
            _ => at,
        };
        if text == " " {
            self.auto_link(at);
            self.auto_list(at);
        }
        match &mut self.editing.repeat {
            Some(Repeatable::Text(t)) => t.push_str(&text),
            _ => self.editing.repeat = Some(Repeatable::Text(text)),
        }
    }

    /// After a space, tab or Return: if the word ending at `end` is a web
    /// or mail address the person typed, make it a link. It is an undo
    /// step of its own, so Command-Z takes the link off and keeps the text.
    pub(super) fn auto_link(&mut self, end: Position) {
        if !quill_base::settings::with(|s| s.auto_links) {
            return;
        }
        let p = &self.doc.main.paras[end.para];
        let before = &p.text[..end.offset];
        let start = before
            .char_indices()
            .rev()
            .find(|(_, c)| c.is_whitespace())
            .map_or(0, |(i, c)| i + c.len_utf8());
        let Some((range, url)) = typed_address(&before[start..]) else {
            return;
        };
        let (s, e) = (start + range.start, start + range.end);
        let (from, to) = (Position::new(end.para, s), Position::new(end.para, e));
        if p.run_bounds()
            .any(|(a, b, c)| c.link != 0 && a < e && b > s)
            || self.doc.has_control_in(MAIN, from, to)
        {
            return;
        }
        let id = quill_core::link::intern(quill_core::Link::new(&url));
        let sel = self.sel;
        self.doc.begin("Link", sel);
        let color = self
            .doc
            .styles
            .find_character("Hyperlink")
            .and_then(|id| self.doc.styles.character(id))
            .map_or(quill_core::link::BROWSER_BLUE, |s| {
                s.format
                    .resolved(self.doc.styles.get(self.current_pap().style).chp)
                    .color
            });
        self.doc.set_link(MAIN, from, to, id, color);
        self.editing.typing_chp = None;
        self.finish_edit(sel);
    }

    /// Whether the document has room for `extra` more within Quill's size
    /// limit. If not, the status line says so.
    pub(super) fn room_for(&mut self, extra: quill_core::limits::Size) -> bool {
        self.room_for_action(extra, "paste")
    }

    fn room_for_action(&mut self, extra: quill_core::limits::Size, what: &str) -> bool {
        let now = self.doc.size();
        let after = quill_core::limits::Size {
            paragraphs: now.paragraphs.saturating_add(extra.paragraphs),
            characters: now.characters.saturating_add(extra.characters),
            runs: now.runs.saturating_add(extra.runs),
            cells: now.cells.saturating_add(extra.cells),
            pictures: now.pictures.saturating_add(extra.pictures),
            picture_bytes: now.picture_bytes.saturating_add(extra.picture_bytes),
            headers: now.headers.saturating_add(extra.headers),
            word_settings: now.word_settings.saturating_add(extra.word_settings),
        };
        match after.too_large() {
            Some(why) => {
                self.status = Some(format!(
                    "{APP_NAME} didn't {what}: the document would be too large ({why})."
                ));
                false
            }
            None => true,
        }
    }

    /// Say in the status line which fonts pasted text gave up.
    fn note_dropped_fonts(&mut self, dropped: &[String], font: &str) {
        if self.status.is_none() && !dropped.is_empty() {
            let names = dropped.join(", ");
            let verb = if dropped.len() == 1 {
                "isn't"
            } else {
                "aren't"
            };
            self.status = Some(format!(
                "{names} {verb} installed, so the pasted text is in {font}."
            ));
        }
    }

    /// Take back the edit just made (`what`, such as "paste") if it left
    /// the document over Quill's size limit, so it can always be saved.
    pub(super) fn undo_if_too_large(&mut self, what: &str) {
        if let Some(why) = self.doc.size().too_large()
            && let Some(sel) = self.doc.undo()
        {
            self.sel = sel;
            self.status = Some(format!(
                "{APP_NAME} didn't {what}: the document would be too large ({why})."
            ));
        }
    }

    pub(super) fn delete_selection(&mut self) -> Position {
        if let Some(block) = self.cell_block()
            && !block.whole_table(&self.doc.main.paras)
        {
            return self.clear_cells(&block);
        }
        let (s, e) = self.sel.range();
        if s != e {
            self.delete_range(s, e)
        } else {
            // What comes here goes after the mark of a note.
            self.doc.past_own_mark(MAIN, s)
        }
    }

    /// Delete the selection for text to take its place: where that goes,
    /// and its format (see `format_to_type`).
    pub(super) fn delete_for_text(&mut self) -> (Position, CharProps) {
        let replaced = self.replaced_format();
        let at = self.delete_selection();
        (at, self.format_to_type(at, replaced))
    }

    /// The look text typed over the selection takes: its first character's,
    /// as the toolbar shows. None with nothing selected, or where that look
    /// is not the text's own: a link's or citation's, a picture's or note
    /// mark's, or that of hidden text the person cannot see.
    pub(super) fn replaced_format(&self) -> Option<CharProps> {
        let (s, _) = self.sel.range();
        let p = &self.doc.main.paras[s.para];
        if self.sel.is_empty() || s.offset >= p.len() || self.cell_block().is_some() {
            return None;
        }
        let chp = p.chp_of_char(s.offset);
        let own = chp.link == 0
            && chp.zotero == 0
            && chp.object == 0
            && !chp.field_marker
            && (!chp.hidden || self.hidden_text_shown());
        own.then_some(chp)
    }

    /// The format of text typed at `at`: one chosen for it at the insertion
    /// point, or else as `format_in_place`.
    pub(super) fn format_to_type(&self, at: Position, replaced: Option<CharProps>) -> CharProps {
        self.editing
            .typing_chp
            .unwrap_or_else(|| self.format_in_place(at, replaced))
    }

    /// The format of text put at `at`: that of the text it replaced, or
    /// else of the text around it. What the text belongs to (a link, a
    /// comment) always comes from around it.
    fn format_in_place(&self, at: Position, replaced: Option<CharProps>) -> CharProps {
        let around = || self.doc.main.paras[at.para].chp_at(at.offset);
        let here = self.doc.look_in_control(at).unwrap_or_else(around);
        match replaced {
            Some(look) if here.link == 0 && here.zotero == 0 => CharProps {
                comment: here.comment,
                rev: here.rev,
                ..look
            },
            _ => here,
        }
    }

    /// Paste `text` without formatting in place of the selection.
    /// Returns the end of it.
    pub(super) fn paste_plain(&mut self, text: &str) -> Position {
        let replaced = self.replaced_format();
        let at = self.delete_selection();
        let chp = self.format_in_place(at, replaced);
        self.doc.insert_plain(MAIN, at, text, chp)
    }

    /// Delete `s..e`, keeping tables in shape: across cell or row marks,
    /// or between a table and the text around it, only the text goes, as
    /// in the original (so Backspace at the start of a cell does nothing).
    pub(super) fn crosses_table(&self, s: Position, e: Position) -> bool {
        let paras = &self.doc.main.paras;
        (s.para..e.para).any(|p| matches!(paras[p].mark, Mark::CellEnd | Mark::RowEnd))
            || paras[s.para].pap.in_table != paras[e.para].pap.in_table
    }

    pub(super) fn delete_range(&mut self, s: Position, e: Position) -> Position {
        if !self.crosses_table(s, e) {
            return self.doc.delete(MAIN, s, e);
        }
        if let Some(at) = self.doc.delete_whole_tables(MAIN, s, e) {
            return at;
        }
        for p in (s.para..=e.para).rev() {
            let len = self.doc.main.paras[p].len();
            let a = if p == s.para { s.offset } else { 0 };
            let b = if p == e.para { e.offset } else { len };
            if a < b {
                self.doc
                    .delete(MAIN, Position::new(p, a), Position::new(p, b));
            }
        }
        s
    }

    /// Whether Delete and Backspace pass over everything in `s..e`: comment
    /// marks that aren't shown and, with `deletions`, text (or a paragraph
    /// mark) already deleted with Track Changes.
    pub(super) fn passed_over(&self, s: Position, e: Position, deletions: bool) -> bool {
        let paras = &self.doc.main.paras;
        let mut at = s;
        while at < e {
            let p = &paras[at.para];
            let rev = if at.offset < p.len() {
                p.chp_of_char(at.offset).rev
            } else {
                p.mark_chp.rev
            };
            let unseen_mark =
                !self.comments_shown() && p.text[at.offset..].starts_with(chars::ANNOTATION);
            if !(unseen_mark || (deletions && quill_core::revision::is_deleted(rev))) {
                return false;
            }
            let next = self.doc.main.next_char(at);
            if next == at {
                break;
            }
            at = next;
        }
        true
    }

    /// Whether the insertion point is on a row's end mark, where nothing
    /// can be typed.
    pub(super) fn on_row_mark(&self) -> bool {
        self.doc.main.paras[self.sel.focus.para].mark == Mark::RowEnd
    }

    /// Tab in a table: select the next cell's text (Shift+Tab: the
    /// previous one). Tab in the last cell adds a row, as in the original.
    pub(super) fn next_cell(&mut self, back: bool) {
        let paras = &self.doc.main.paras;
        let p = self.sel.focus.para;
        let Some(row) = table::row_at(paras, p) else {
            return;
        };
        // Tab stays in this table: the rows beside this one are the ones
        // as deep.
        let level = paras[row.end].pap.level();
        let k = row.cell_of(p).unwrap_or(row.cells.len());
        let target = if back {
            if k > 0 {
                Some(row.cells[k - 1])
            } else {
                row.first
                    .checked_sub(1)
                    .and_then(|q| table::row_at_level(paras, q, level))
                    .filter(|r| paras[r.end].pap.level() == level)
                    .and_then(|r| r.cells.last().copied())
            }
        } else if k + 1 < row.cells.len() {
            Some(row.cells[k + 1])
        } else if let Some(r) = table::row_at_level(paras, row.end + 1, level) {
            r.cells.first().copied()
        } else {
            let props = table::row_props(paras, &row, self.column_twips(row.first));
            if !self.room_for_action(
                quill_core::limits::Size {
                    paragraphs: row.cells.len() + 1,
                    cells: row.cells.len(),
                    ..Default::default()
                },
                "insert a row",
            ) {
                return;
            }
            self.doc.begin("Insert Row", self.sel);
            self.doc.insert_rows(MAIN, &row, true, 1, &props);
            let sel = Selection::caret(Position::new(row.end + 1, 0));
            self.finish_edit(sel);
            return;
        };
        if let Some((a, b)) = target {
            let len = self.doc.main.paras[b].len();
            self.sel = Selection::new(Position::new(a, 0), Position::new(b, len));
            self.editing.goal_x = None;
            self.editing.typing_chp = None;
            self.doc.break_typing();
            self.reset_blink();
        }
    }

    /// Finish the step, or take it back if a form field does not allow it: then the
    /// selection is what it was, the status line says why, and this returns
    /// false.
    pub(super) fn commit_edit(&mut self, sel: Selection) -> bool {
        self.doc.commit(sel);
        let Some((why, before)) = self.doc.take_refusal() else {
            return true;
        };
        self.sel = before;
        self.clamp_selection();
        self.editing.typing_chp = None;
        self.status = Some(why.text().into());
        false
    }

    /// `commit_edit`, with the insertion point where the edit left it.
    pub(super) fn finish_edit(&mut self, sel: Selection) -> bool {
        self.status = None;
        let sel = self.renumber_list_near(sel);
        let sel = self.doc.placed(sel);
        self.sel = sel;
        let is_done = self.commit_edit(sel);
        if is_done {
            self.note_edit(sel.focus);
        }
        self.upstream = false;
        self.editing.goal_x = None;
        self.reset_blink();
        is_done
    }

    /// Whether a run takes no room because what it is isn't shown: deleted
    /// text or a comment's mark.
    fn collapsed(&self, run: &str, rev: u32) -> bool {
        (!self.show_changes && quill_core::revision::is_deleted(rev))
            || (!self.comments_shown() && super::is_comment_mark(run))
    }

    /// Hidden deleted runs and comment marks have two logical ends at one visual caret stop.
    /// Use their right edge consistently so reversing Shift+Arrow can collapse
    /// a selection instead of leaving a selection containing only hidden text.
    pub(super) fn revision_edge(&self, mut pos: Position, forward: bool) -> Position {
        if self.show_changes && self.comments_shown() {
            return pos;
        }
        let p = &self.doc.main.paras[pos.para];
        if forward {
            for (a, b, chp) in p.run_bounds() {
                if b <= pos.offset {
                    continue;
                }
                if a <= pos.offset && self.collapsed(&p.text[a..b], chp.rev) {
                    pos.offset = b;
                } else {
                    break;
                }
            }
        } else {
            let mut b = p.len();
            for run in p.runs.iter().rev() {
                let a = b - run.len;
                if a < pos.offset {
                    if self.collapsed(&p.text[a..b], run.chp.rev) {
                        pos.offset = a;
                    } else {
                        break;
                    }
                }
                b = a;
            }
        }
        pos
    }

    fn move_character(&mut self, forward: bool, extend: bool) {
        if !extend && self.step_over_edge(forward) {
            return;
        }
        let from = self.revision_edge(self.sel.focus, true);
        let next = if forward {
            self.doc.main.next_char(from)
        } else {
            self.doc.main.prev_char(self.revision_edge(from, false))
        };
        let next = self.revision_edge(next, true);
        let next = self.past_list_mark(next, forward);
        if extend {
            self.sel.anchor = self.revision_edge(self.sel.anchor, true);
        }
        self.set_caret(next, extend);
        if !extend {
            self.stop_at_edge(forward);
        }
    }

    pub(super) fn set_caret(&mut self, pos: Position, extend: bool) {
        // Outline view steps over collapsed paragraphs.
        let pos = if self.outline_hidden(pos.para) {
            let n = self.doc.main.paras.len();
            let down = pos.para > self.sel.focus.para;
            let next = if down {
                (pos.para..n).find(|&j| !self.outline_hidden(j))
            } else {
                (0..pos.para).rev().find(|&j| !self.outline_hidden(j))
            };
            match next {
                Some(j) if down => Position::new(j, 0),
                Some(j) => Position::new(j, self.doc.main.paras[j].len()),
                None => self.sel.focus,
            }
        } else {
            pos
        };
        self.sel = if extend {
            Selection::new(self.sel.anchor, pos)
        } else {
            self.doc.moved_to(pos, self.sel)
        };
        self.editing.typing_chp = None;
        self.doc.break_typing();
        self.status = None;
        self.reset_blink();
    }

    pub(super) fn line_move(&mut self, down: bool, extend: bool) {
        let pos = self.sel.focus;
        let (x, _, _) = self.caret_geometry(pos, self.upstream);
        let goal = *self.editing.goal_x.get_or_insert(x);
        let p = pos.para;
        let l = self.layout(p);
        let li = l.line_of(pos.offset, self.upstream);
        let cell =
            table::row_at(&self.doc.main.paras, p).and_then(|r| r.cell_of(p).map(|k| r.cells[k]));
        let (new, up) = if down && li + 1 < l.lines.len() {
            let (o, up) = l.hit(li + 1, goal - self.layout_cache.xs[p]);
            (Position::new(p, o), up)
        } else if !down && li > 0 {
            let (o, up) = l.hit(li - 1, goal - self.layout_cache.xs[p]);
            (Position::new(p, o), up)
        } else if let Some((a, b)) = cell.filter(|&(a, b)| if down { p < b } else { p > a }) {
            // Another paragraph in the same cell.
            let _ = (a, b);
            let q = if down { p + 1 } else { p - 1 };
            let ql = self.layout(q);
            let line = if down { 0 } else { ql.lines.len() - 1 };
            let (o, up) = ql.hit(line, goal - self.layout_cache.xs[q]);
            (Position::new(q, o), up)
        } else {
            // Across to the next block down the column, under the same x:
            // in a table that is the row above or below.
            let (blocks, block) = self.rows_holding(p);
            let b = &blocks[block];
            let y = if down {
                let below = b.top + b.height + 0.5;
                // A section guide can leave a gap before the next block.
                // Hit that block instead of landing back in this one.
                blocks
                    .get(block + 1)
                    .map_or(below, |next| below.max(next.top))
            } else {
                b.top - 0.5
            };
            if y < 0.0 {
                (Position::new(0, 0), false)
            } else if y >= self.layout_cache.tops[self.layout_cache.layouts.len()] {
                (self.doc.main.end(), false)
            } else {
                self.hit_doc(goal, y)
            }
        };
        let keep = self.editing.goal_x;
        self.set_caret(new, extend);
        self.upstream = up;
        self.editing.goal_x = keep;
    }

    pub(super) fn line_edge(&mut self, end: bool, extend: bool) {
        let pos = self.sel.focus;
        let l = self.layout(pos.para);
        let li = l.line_of(pos.offset, self.upstream);
        let line = &l.lines[li];
        let last = li + 1 == l.lines.len();
        let offset = if !end {
            line.start
        } else if last {
            self.doc.main.paras[pos.para].len()
        } else {
            line.end
        };
        self.set_caret(Position::new(pos.para, offset), extend);
        self.upstream = end && !last;
    }

    /// Run a command. Returns what the application should do next.
    pub fn exec(&mut self, cmd: Cmd, extend: bool, clip: &mut Clipboard) -> Effect {
        if self.in_pane && cmd.main_text_only() {
            self.status = Some(
                "Breaks, comments, contents and indexes belong to the main text. \
                 Click in the main text first."
                    .into(),
            );
            return Effect::None;
        }
        if !self.captions {
            return self.exec_inner(cmd, extend, clip);
        }
        // The comments pane: a comment's box holds only its own text.
        if matches!(cmd, Cmd::SelectAll) {
            let (start, end) = self.comment_body(self.sel.focus.para);
            self.sel = Selection::new(start, end);
            self.reset_blink();
            return Effect::None;
        }
        let Some(cmd) = self.contain_delete(cmd) else {
            return Effect::None;
        };
        let ids = self.comment_ids();
        let effect = self.exec_inner(cmd, extend, clip);
        if matches!(cmd, Cmd::Paste | Cmd::PasteText) && self.comment_ids() != ids {
            // Pasted text carried comment marks: put it back as it was.
            self.exec_inner(Cmd::Undo, false, clip);
        }
        self.confine_to_comment();
        effect
    }

    pub(super) fn type_special(&mut self, c: char) {
        let at = self.type_text_raw(&c.to_string());
        if let Some(at) = at
            && (c == chars::TAB || c == chars::LINE_BREAK)
        {
            let at = self.autocorrect(at);
            self.auto_link(at);
        }
    }

    /// Like `type_text` but keeps control characters such as line breaks.
    /// Returns where the text went in, if it did.
    pub(super) fn type_text_raw(&mut self, text: &str) -> Option<Position> {
        self.doc.begin_typing(self.sel);
        let (at, chp) = self.delete_for_text();
        let end = self.doc.insert_text(MAIN, at, text, chp);
        self.finish_edit(Selection::caret(end)).then_some(at)
    }

    /// Text from a Mac text service such as Dictation or Emoji & Symbols.
    /// Unlike a key press it may contain a whole phrase and paragraph
    /// breaks, and it is untrusted input from outside Quill.
    pub(super) fn insert_service_text(&mut self, text: &str) {
        let text = service_text(text);
        if text.is_empty()
            || !self.room_for_action(quill_core::limits::Size::of_text(&text), "insert text")
        {
            return;
        }
        self.doc.break_typing();
        self.doc.begin("Insert Text", self.sel);
        let (at, chp) = self.delete_for_text();
        let end = self.doc.insert_plain(MAIN, at, &text, chp);
        self.editing.caret_formats.clear();
        self.finish_edit(Selection::caret(end));
        self.undo_if_too_large("insert text");
    }

    pub(super) fn repeat_last(&mut self, clip: &mut Clipboard) {
        match self.editing.repeat.clone() {
            Some(Repeatable::Text(t)) => {
                self.doc.break_typing();
                self.type_text_raw(&t);
            }
            Some(Repeatable::Command(c)) => {
                self.exec(c, false, clip);
            }
            None => {}
        }
    }

    /// Label for the Edit menu's first item.
    /// Whether a format chosen at the insertion point is waiting to be
    /// undone before the document's own history.
    fn caret_format_pending(&self) -> bool {
        self.editing.typing_chp.is_some() && !self.editing.caret_formats.is_empty()
    }

    pub fn can_undo(&self) -> bool {
        self.caret_format_pending() || self.doc.undo_label().is_some()
    }

    pub fn undo_label(&self) -> String {
        if self.caret_format_pending() {
            return "Undo Formatting".to_string();
        }
        match self.doc.undo_label() {
            Some(l) => format!("Undo {l}"),
            None => "Can't Undo".to_string(),
        }
    }

    pub fn can_redo(&self) -> bool {
        self.doc.redo_label().is_some()
    }

    pub fn redo_label(&self) -> String {
        match self.doc.redo_label() {
            Some(l) => format!("Redo {l}"),
            None => "Can't Redo".to_string(),
        }
    }

    pub fn repeat_label(&self) -> String {
        match &self.editing.repeat {
            Some(Repeatable::Text(_)) => "Repeat Typing".to_string(),
            // The command's full name, without a dialog's "…": repeating
            // runs it again without its dialog.
            Some(Repeatable::Command(c)) => format!("Repeat {}", c.full_name()),
            None => "Can't Repeat".to_string(),
        }
    }

    // ----- formatting -----

    /// The character format the selection shows in the formatting toolbar
    /// and menus: its first character's, or the insertion format.
    pub fn current_chp(&self) -> CharProps {
        if let Some(c) = self.editing.typing_chp {
            return c;
        }
        let s = self.sel.start();
        let p = &self.doc.main.paras[s.para];
        if self.sel.is_empty() {
            let own = self.doc.look_at_edge(self.sel);
            own.unwrap_or_else(|| p.chp_at(s.offset))
        } else {
            p.chp_of_char(s.offset)
        }
    }

    /// Whether every selected character has `has`, which decides a
    /// toggle: Word turns a format off only where the whole selection
    /// already has it. With nothing selected, the insertion format decides.
    fn whole_selection(&self, has: impl Fn(&CharProps) -> bool) -> bool {
        if self.sel.is_empty() || self.editing.typing_chp.is_some() {
            return has(&self.current_chp());
        }
        let (s, e) = (self.sel.start(), self.sel.end());
        (s.para..=e.para).all(|i| {
            let p = &self.doc.main.paras[i];
            let from = if i == s.para { s.offset } else { 0 };
            let to = if i == e.para { e.offset } else { p.len() };
            p.run_bounds()
                .filter(|&(a, b, _)| b > from && a < to)
                .all(|(_, _, c)| has(c))
        })
    }

    /// Align the selected paragraphs `align`, or to the left when all of
    /// them are aligned so already.
    fn toggle_align(&mut self, align: Align) {
        let (first, last) = self.selected_paras();
        let all = (first..=last).all(|i| self.doc.main.paras[i].pap.align == align);
        let next = if all { Align::Left } else { align };
        self.format_paras("Paragraph Formatting", move |p| p.align = next);
    }

    pub fn current_pap(&self) -> &ParaProps {
        &self.doc.main.paras[self.sel.start().para].pap
    }

    /// Apply a character change to the selection, or to the insertion
    /// format when nothing is selected.
    /// Replace Missing Fonts: each (old, new) pair of font names, as one
    /// undo step.
    pub fn replace_fonts(&mut self, pairs: &[(String, String)]) {
        self.doc.begin(Cmd::ReplaceFonts.title(), self.sel);
        for (old, new) in pairs {
            let from: Vec<u16> = (0..self.doc.fonts.len())
                .filter_map(|id| u16::try_from(id).ok())
                .filter(|&id| self.doc.font_name(id).eq_ignore_ascii_case(old))
                .collect();
            let to = self.doc.font_id(new);
            self.doc.replace_font(&from, to);
        }
        self.editing.typing_chp = None;
        let sel = self.sel;
        self.finish_edit(sel);
    }

    /// Delete Color or Change Color: text and styles in color `from` take
    /// `to`, as one undo step named `label`.
    pub fn replace_color(
        &mut self,
        from: quill_core::Rgb,
        to: quill_core::Rgb,
        label: &'static str,
    ) {
        self.doc.begin(label, self.sel);
        self.doc.replace_color(from, to);
        self.editing.typing_chp = None;
        let sel = self.sel;
        self.finish_edit(sel);
    }

    pub fn format_chars(&mut self, label: &'static str, f: impl Fn(&mut CharProps)) {
        self.format_chars_with(label, &f);
    }

    // Not generic inside: `format` calls this with dozens of closures, and a
    // copy of this whole path for each made the binary much larger.
    fn format_chars_with(&mut self, label: &'static str, f: &dyn Fn(&mut CharProps)) {
        if self.sel.is_empty() {
            let mut c = self.current_chp();
            let before = c;
            f(&mut c);
            if c.character_style != 0 {
                c.direct_format |=
                    quill_core::character_styles::CharacterFormat::difference(before, c);
            }
            self.editing.caret_formats.push(self.editing.typing_chp);
            self.editing.typing_chp = Some(c);
            return;
        }
        let (s, e) = self.sel.range();
        self.doc.begin(label, self.sel);
        match self.cell_block() {
            Some(block) => {
                for (a, b) in block.cells() {
                    let len = self.doc.main.paras[b].len();
                    self.doc
                        .format_chars(MAIN, Position::new(a, 0), Position::new(b, len), &f);
                }
            }
            None => self.doc.format_chars(MAIN, s, e, f),
        }
        self.finish_edit(self.sel);
    }

    /// Apply a paragraph change to the selected paragraphs. A selection
    /// that ends at the very start of a paragraph leaves that one alone.
    pub fn format_paras(&mut self, label: &'static str, mut f: impl FnMut(&mut ParaProps)) {
        self.format_paras_with(label, &mut f);
    }

    fn format_paras_with(&mut self, label: &'static str, mut f: &mut dyn FnMut(&mut ParaProps)) {
        self.doc.begin(label, self.sel);
        self.format_selected_paras(&mut f);
        let sel = self.sel;
        self.finish_edit(sel);
    }

    /// Format the selection within the caller's undo step.
    pub fn format_selected_paras(&mut self, mut f: impl FnMut(&mut ParaProps)) {
        let (first, last) = self.selected_paras();
        match self.cell_block() {
            Some(block) => {
                for (a, b) in block.cells() {
                    self.doc.format_paras(MAIN, a, b, &mut f);
                }
            }
            None => self.doc.format_paras(MAIN, first, last, f),
        }
    }

    /// Formatting commands. Returns false for commands it does not handle.
    pub(super) fn format(&mut self, cmd: Cmd) -> bool {
        use Cmd::*;
        const F: &str = "Formatting";
        const P: &str = "Paragraph Formatting";
        match cmd {
            // Each turns its format on for the whole selection, or off
            // when all of it has it already, as Word's toggles do.
            Bold => {
                let on = !self.whole_selection(|c| c.bold);
                self.format_chars(F, move |c| c.bold = on)
            }
            Italic => {
                let on = !self.whole_selection(|c| c.italic);
                self.format_chars(F, move |c| c.italic = on)
            }
            Underline => toggle_underline(self, quill_core::Underline::Single),
            WordUnderline => toggle_underline(self, quill_core::Underline::Word),
            DoubleUnderline => toggle_underline(self, quill_core::Underline::Double),
            DottedUnderline => toggle_underline(self, quill_core::Underline::Dotted),
            Strikethru => {
                let on = !self.whole_selection(|c| c.strike);
                self.format_chars(F, move |c| c.strike = on)
            }
            SmallCaps => {
                let on = !self.whole_selection(|c| c.small_caps);
                self.format_chars(F, move |c| c.small_caps = on)
            }
            AllCaps => {
                let on = !self.whole_selection(|c| c.all_caps);
                self.format_chars(F, move |c| c.all_caps = on)
            }
            Hidden => {
                let on = !self.whole_selection(|c| c.hidden);
                self.format_chars(F, move |c| c.hidden = on)
            }
            Superscript => toggle_script(self, quill_core::Script::Super),
            Subscript => toggle_script(self, quill_core::Script::Sub),
            FontSizeUp => self.format_chars(F, |c| c.size = (c.size + 2).min(3200)),
            FontSizeDown => self.format_chars(F, |c| c.size = c.size.saturating_sub(2).max(8)),
            LargerFontSize => self.format_chars(F, |c| {
                let pt = c.size / 2;
                c.size = SIZE_STEPS
                    .iter()
                    .find(|&&s| s > pt)
                    .map_or(c.size, |s| s * 2);
            }),
            SmallerFontSize => self.format_chars(F, |c| {
                let pt = c.size.div_ceil(2);
                c.size = SIZE_STEPS
                    .iter()
                    .rev()
                    .find(|&&s| s < pt)
                    .map_or(c.size, |s| s * 2);
            }),
            AlignLeft => self.format_paras(P, |p| p.align = Align::Left),
            // Center, Align Right and Justify return paragraphs already
            // aligned that way to the left, as Word's keys do.
            AlignCenter => self.toggle_align(Align::Center),
            AlignRight => self.toggle_align(Align::Right),
            Justify => self.toggle_align(Align::Justify),
            DoubleSpace => self.format_paras(P, |p| p.line = LineSpacing::AtLeast(480)),
            SpaceBefore12 => {
                self.format_paras(P, |p| p.before = if p.before == 240 { 0 } else { 240 })
            }
            HangingIndent => self.format_paras(P, |p| {
                p.left += 720;
                p.first = -720;
            }),
            Nest => self.format_paras(P, |p| p.left = (p.left / 720 + 1) * 720),
            Unnest => self.format_paras(P, |p| p.left = ((p.left - 1).max(0) / 720) * 720),
            ApplyNormalStyle => self.set_style(quill_core::styles::NORMAL),
            ApplyHeading1 | ApplyHeading2 | ApplyHeading3 => {
                let level = match cmd {
                    ApplyHeading1 => 1,
                    ApplyHeading2 => 2,
                    _ => 3,
                };
                // A document without that heading style is left as it is.
                if let Some(id) = self.doc.styles.find(&format!("heading {level}")) {
                    self.set_style(id);
                }
            }
            NormalParagraph => {
                let (first, last) = self.selected_paras();
                let styles = self.doc.styles.clone();
                self.doc.begin(P, self.sel);
                self.doc.format_paras(MAIN, first, last, |p| {
                    let style = p.style;
                    *p = styles.get(style).pap.clone();
                });
                let sel = self.sel;
                self.finish_edit(sel);
            }
            ClearFormatting => {
                self.clear_formatting();
                return true;
            }
            RevertToStyle => {
                let (s, e) = self.sel.range();
                if s == e {
                    let style = self.doc.main.paras[s.para].pap.style;
                    self.editing.typing_chp = Some(self.doc.styles.get(style).chp);
                    return true;
                }
                self.doc.begin(F, self.sel);
                self.revert_chars_to_style(s, e);
                let sel = self.sel;
                self.finish_edit(sel);
            }
            _ => return false,
        }
        true
    }

    pub fn finish_character_style_edit(&mut self, caret: Option<CharProps>) {
        self.editing.typing_chp = caret;
        self.editing.caret_formats.clear();
        self.finish_edit(self.sel);
    }

    pub fn set_character_style(&mut self, id: u16) {
        if id != 0 && self.doc.styles.character(id).is_none() {
            return;
        }
        if self.sel.is_empty() {
            let base = self.doc.styles.get(self.current_pap().style).chp;
            let c = self
                .doc
                .styles
                .with_character_style(self.current_chp(), base, id);
            self.editing.caret_formats.push(self.editing.typing_chp);
            self.editing.typing_chp = Some(c);
            return;
        }
        self.doc.begin("Character Style", self.sel);
        match self.cell_block() {
            Some(block) => {
                for (a, b) in block.cells() {
                    let end = Position::new(b, self.doc.main.paras[b].len());
                    self.doc
                        .apply_character_style(MAIN, Position::new(a, 0), end, id);
                }
            }
            None => {
                let (a, b) = self.sel.range();
                self.doc.apply_character_style(MAIN, a, b, id);
            }
        }
        self.editing.typing_chp = None;
        self.finish_edit(self.sel);
    }

    pub fn set_size(&mut self, half_points: u16) {
        self.format_chars("Formatting", move |c| c.size = half_points);
    }

    pub fn set_color(&mut self, color: quill_core::props::Rgb) {
        self.format_chars("Formatting", move |c| c.color = color);
    }

    pub fn set_highlight(&mut self, color: Option<quill_core::props::Rgb>) {
        self.format_chars("Highlight", move |c| c.highlight = color);
    }

    pub fn set_style(&mut self, style: u16) {
        let (first, last) = self.selected_paras();
        self.doc.begin("Style", self.sel);
        self.doc.apply_style(MAIN, first, last, style);
        let sel = self.sel;
        self.finish_edit(sel);
    }

    /// The Stylesheet palette's paragraph "No Style": the selected
    /// paragraphs go back to Normal and lose their character styles, as one
    /// undoable step. Manual formatting stays.
    pub fn clear_styles(&mut self) {
        let (first, last) = self.selected_paras();
        self.doc.begin("Style", self.sel);
        self.doc.apply_style(MAIN, first, last, 0);
        let end = Position::new(last, self.doc.main.paras[last].len());
        self.doc
            .apply_character_style(MAIN, Position::new(first, 0), end, 0);
        self.editing.typing_chp = None;
        let sel = self.sel;
        self.finish_edit(sel);
    }

    /// Drop hand formatting from the text between `s` and `e`, so it looks
    /// like the style of each paragraph it is in. Inside the caller's step.
    fn revert_chars_to_style(&mut self, s: Position, e: Position) {
        for para in s.para..=e.para {
            let style = self.doc.styles.get(self.doc.main.paras[para].pap.style).chp;
            let ps = if para == s.para {
                s
            } else {
                Position::new(para, 0)
            };
            let pe = if para == e.para {
                e
            } else {
                Position::new(para, self.doc.main.paras[para].len())
            };
            self.doc.format_chars(MAIN, ps, pe, |c| {
                let object = c.object;
                *c = style;
                c.object = object;
            });
        }
    }

    /// Clear Formatting on a character style in the Stylesheet list: the selected text
    /// loses its character styles and hand formatting, and its paragraphs
    /// stay as they are. With only a caret, the next text typed is plain.
    pub fn clear_character_formatting(&mut self) {
        let (s, e) = self.sel.range();
        if s == e {
            let style = self.doc.main.paras[s.para].pap.style;
            self.editing.typing_chp = Some(self.doc.styles.get(style).chp);
            return;
        }
        self.doc.begin(Cmd::ClearFormatting.title(), self.sel);
        self.doc.apply_character_style(MAIN, s, e, 0);
        self.revert_chars_to_style(s, e);
        let sel = self.sel;
        self.finish_edit(sel);
    }

    /// Clear Formatting: the selected paragraphs go back to Normal with
    /// nothing set by hand and no character styles, as one undoable step.
    /// Where they sit (in a table, say) and what they hold stays.
    pub fn clear_formatting(&mut self) {
        let (first, last) = self.selected_paras();
        self.doc.begin(Cmd::ClearFormatting.title(), self.sel);
        let end = Position::new(last, self.doc.main.paras[last].len());
        self.doc
            .apply_character_style(MAIN, Position::new(first, 0), end, 0);
        self.doc.apply_style(MAIN, first, last, 0);
        self.doc.revert_to_style(MAIN, first, last);
        self.editing.typing_chp = None;
        let sel = self.sel;
        self.finish_edit(sel);
    }

    /// Start dragging something on the ruler. Returns the formats of the
    /// selected paragraphs as they are now, to apply the drag to.
    pub fn begin_ruler_drag(&mut self) -> Vec<ParaProps> {
        let (first, last) = self.selected_paras();
        self.doc.begin("Paragraph Formatting", self.sel);
        self.doc.main.paras[first..=last]
            .iter()
            .map(|p| p.pap.clone())
            .collect()
    }

    /// Show the ruler drag so far: each paragraph gets its starting format
    /// with `f` applied.
    pub fn ruler_drag(&mut self, start: &[ParaProps], f: impl Fn(&mut ParaProps, &ParaProps)) {
        let (first, last) = self.selected_paras();
        let mut i = 0;
        self.doc.format_paras(MAIN, first, last, |p| {
            if let Some(st) = start.get(i) {
                f(p, st);
            }
            i += 1;
        });
    }

    pub fn end_ruler_drag(&mut self) {
        let sel = self.sel;
        self.finish_edit(sel);
    }

    /// In a table: the current cell's text edge and width, and the row's
    /// cell boundaries, as window x positions (for the table ruler).
    pub fn table_ruler(&self) -> Option<(f32, f32, Vec<f32>)> {
        let p = self.sel.focus.para;
        // A table inside a cell has no table ruler of its own yet.
        let pap = &self.doc.main.paras.get(p)?.pap;
        if !pap.in_table || pap.nest > 0 || self.layout_cache.blocks.is_empty() {
            return None;
        }
        let (blocks, k) = self.rows_holding(p);
        let b = &blocks[k];
        let row = b.row.as_ref()?;
        let k = row
            .cells
            .iter()
            .position(|c| (c.0..=c.1).contains(&p))
            .unwrap_or(row.cells.len() - 1);
        let (_, _, x0, x1) = row.cells[k];
        let pad = row.props.gap as f32 / 40.0;
        let wx = |x: f32| self.to_window(x, b.top).0;
        let mut edges: Vec<f32> = row.cells.iter().map(|c| wx(c.2)).collect();
        edges.push(wx(row.cells.last().map_or(0.0, |c| c.3)));
        Some((wx(x0 + pad), (x1 - x0 - 2.0 * pad).max(1.0), edges))
    }

    /// Start dragging a column boundary on the table ruler: the rows it
    /// changes, with their settings now.
    pub fn begin_column_drag(&mut self) -> Vec<(usize, quill_core::RowProps)> {
        let Some(ts) = table_edit::table_selection(self) else {
            return Vec::new();
        };
        self.doc.begin("Column Width", self.sel);
        let tw = self.column_twips(self.sel.focus.para);
        ts.rows
            .iter()
            .map(|r| (r.end, table::row_props(&self.doc.main.paras, r, tw)))
            .collect()
    }

    /// Move boundary `edge` (0 is the row's left edge) `dx` twips from
    /// where it started, in each row: the cell to its left grows, the ones
    /// to its right move along. The left edge moves the whole row.
    pub fn column_drag(&mut self, rows: &[(usize, quill_core::RowProps)], edge: usize, dx: i32) {
        for (end, start) in rows {
            let mut p = start.clone();
            if edge == 0 {
                p.indent = start.indent + dx;
            } else if let Some(width) = start.cells.get(edge - 1).map(|c| c.width) {
                let least = start.narrowest(edge - 1).min(width);
                p.cells[edge - 1].width = (width + dx).max(least);
            }
            self.doc.set_row(MAIN, *end, p);
        }
    }

    pub fn style_name(&self) -> String {
        let id = self.current_pap().style;
        self.doc.styles.get(id).display_name()
    }
}

/// Curl straight quotes, as Preferences > "Smart" Quotes does.
/// If `word` is a web or mail address someone typed, the part of it the
/// link covers (as a byte range) and the address to link to. It starts
/// with http://, https://, www. or mailto: (with an @), or a mail address. Opening brackets
/// and quotes before it stay out of the link, as do punctuation that ends
/// a sentence and a closing bracket the address did not open.
pub(super) fn typed_address(word: &str) -> Option<(std::ops::Range<usize>, String)> {
    let start = word.len()
        - word
            .trim_start_matches(['(', '[', '<', '"', '\'', '\u{201C}', '\u{2018}'])
            .len();
    let word = &word[start..];
    let mut end = word.len();
    loop {
        let last = word[..end].chars().next_back()?;
        // A closing bracket with no opening one left for it.
        let unopened = |open: char| {
            let count = |c| word[..end].chars().filter(|&x| x == c).count();
            count(last) > count(open)
        };
        let trim = match last {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '"' | '\u{2019}' | '\u{201D}' => true,
            ')' => unopened('('),
            ']' => unopened('['),
            '>' => unopened('<'),
            _ => false,
        };
        if !trim {
            break;
        }
        end -= last.len_utf8();
    }
    let text = &word[..end];
    // Quill's own marks (pictures, fields, notes, optional hyphens) can't
    // be part of an address.
    let mark = |c: char| {
        c.is_control()
            || c.is_whitespace()
            || c == chars::OBJECT
            || c == chars::OPTIONAL_HYPHEN
            || ('\u{E000}'..='\u{F8FF}').contains(&c)
    };
    if text.chars().any(mark) {
        return None;
    }
    let lower = text.to_ascii_lowercase();
    let rest = |prefix: &str| lower.strip_prefix(prefix).filter(|r| !r.is_empty());
    let url = if rest("http://").or(rest("https://")).is_some() {
        text.to_string()
    } else if rest("www.").is_some_and(|r| r.contains('.')) {
        format!("https://{text}")
    } else if rest("mailto:").is_some_and(|r| r.contains('@')) {
        text.to_string()
    } else if is_mail_address(text) {
        format!("mailto:{text}")
    } else {
        return None;
    };
    Some((start..start + end, url))
}

/// A bare mail address: name@domain.tld, with no spaces or odd characters.
fn is_mail_address(text: &str) -> bool {
    let Some((name, domain)) = text.split_once('@') else {
        return false;
    };
    let in_name = |c: char| c.is_alphanumeric() || "._%+-".contains(c);
    let in_domain = |c: char| c.is_alphanumeric() || ".-".contains(c);
    !name.is_empty()
        && name.chars().all(in_name)
        && domain.chars().all(in_domain)
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains("..")
}

/// Words that end in a period without ending a sentence.
const ABBREVIATIONS: [&str; 14] = [
    "e.g", "i.e", "etc", "vs", "mr", "mrs", "ms", "dr", "prof", "st", "no", "inc", "jr", "sr",
];

/// Whether a letter typed after `before` (the paragraph's text up to the
/// caret) starts a sentence: it is the first thing in the paragraph, or it
/// follows a space after a period, exclamation mark or question mark. A period after a single letter, an abbreviation
/// or another period ("J. Smith", "e.g. this", "wait...") does not end one.
fn starts_sentence(before: &str) -> bool {
    let words = before.trim_end_matches([' ', chars::NONBREAKING_SPACE]);
    if words.is_empty() {
        return true;
    }
    // A sentence's first letter needs a space after the mark, so a letter
    // typed straight after one ("a.b") is not a start.
    if words.len() == before.len() {
        return false;
    }
    let closers: &[char] = &['"', '\'', ')', ']', '\u{201D}', '\u{2019}'];
    let words = words.trim_end_matches(closers);
    let Some(mark) = words.chars().next_back() else {
        return false;
    };
    if !matches!(mark, '.' | '!' | '?') {
        return false;
    }
    if mark != '.' {
        return true;
    }
    let stem = &words[..words.len() - 1];
    if stem.ends_with('.') {
        return false;
    }
    let word = stem
        .rsplit(|c: char| c.is_whitespace())
        .next()
        .unwrap_or_default()
        .trim_start_matches(['(', '"', '\'']);
    let letters = word.chars().filter(|c| c.is_alphabetic()).count();
    letters > 1 && !ABBREVIATIONS.contains(&word.to_lowercase().as_str())
}

/// A single lowercase letter typed at the start of a paragraph or sentence,
/// as a capital. Anything else comes back as it was.
pub(super) fn capitalized(text: &str, before: &str) -> String {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_lowercase() && c.is_alphabetic() && starts_sentence(before) => {
            c.to_uppercase().collect()
        }
        _ => text.to_string(),
    }
}

pub(super) fn smart_quotes(text: &str, mut before: Option<char>) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let opens = before.is_none_or(|b| b.is_whitespace() || "([{\u{201C}\u{2018}".contains(b));
        let quote = match c {
            '"' if opens => '\u{201C}',
            '"' => '\u{201D}',
            '\'' if opens => '\u{2018}',
            '\'' => '\u{2019}',
            c => c,
        };
        out.push(quote);
        before = Some(quote);
    }
    out
}

fn toggle_underline(view: &mut DocView, kind: Underline) {
    let next = if view.whole_selection(|c| c.underline == kind) {
        Underline::None
    } else {
        kind
    };
    view.format_chars("Formatting", move |props| props.underline = next);
}

fn toggle_script(view: &mut DocView, script: quill_core::Script) {
    let next = if view.whole_selection(|c| c.script == script) {
        quill_core::Script::None
    } else {
        script
    };
    view.format_chars("Formatting", move |props| props.script = next);
}
