//! Keyboard commands, selection mutation, formatting, and ruler edits.

use super::*;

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
                        | chars::FIELD_DATE
                        | chars::FIELD_TIME
                        | chars::FOOTNOTE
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
        let at = self.delete_selection();
        if let Some(h) = heading {
            self.doc.apply_style(MAIN, 0, 0, h);
            self.typing_chp = None;
        }
        self.outline_start = false;
        let chp = self
            .typing_chp
            .unwrap_or_else(|| self.doc.main.paras[at.para].chp_at(at.offset));
        let text = if crate::settings::with(|s| s.smart_quotes) {
            let before = self.doc.main.paras[at.para].text[..at.offset]
                .chars()
                .next_back();
            smart_quotes(&text, before)
        } else {
            text
        };
        let end = self.doc.insert_text(MAIN, at, &text, chp);
        self.caret_formats.clear();
        self.finish_edit(Selection::caret(end));
        if text == " " {
            self.auto_link(at);
            self.auto_list(at);
        }
        match &mut self.repeat {
            Some(Repeatable::Text(t)) => t.push_str(&text),
            _ => self.repeat = Some(Repeatable::Text(text)),
        }
    }

    /// After a space, tab or Return: if the word ending at `end` is a web
    /// or mail address the person typed, make it a link. It is an undo
    /// step of its own, so Command-Z takes the link off and keeps the text.
    pub(super) fn auto_link(&mut self, end: Position) {
        if !crate::settings::with(|s| s.auto_links) {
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
        if p.run_bounds()
            .any(|(a, b, c)| c.link != 0 && a < e && b > s)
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
        self.doc.set_link(
            MAIN,
            Position::new(end.para, s),
            Position::new(end.para, e),
            id,
            color,
        );
        self.typing_chp = None;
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
            pictures: now.pictures.saturating_add(extra.pictures),
            picture_bytes: now.picture_bytes.saturating_add(extra.picture_bytes),
            headers: now.headers.saturating_add(extra.headers),
        };
        match after.too_large() {
            Some(why) => {
                self.status = Some(format!(
                    "Quill didn't {what}: the document would be too large ({why})."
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
                "Quill didn't {what}: the document would be too large ({why})."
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
        if s != e { self.delete_range(s, e) } else { s }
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

    /// Whether everything in `s..e` is text (or a paragraph mark) already
    /// deleted with Track Changes.
    pub(super) fn deleted(&self, s: Position, e: Position) -> bool {
        let paras = &self.doc.main.paras;
        let mut at = s;
        while at < e {
            let p = &paras[at.para];
            let rev = if at.offset < p.len() {
                p.chp_of_char(at.offset).rev
            } else {
                p.mark_chp.rev
            };
            if !quill_core::revision::is_deleted(rev) {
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
            self.doc.begin("Insert Row", self.sel);
            self.doc.insert_rows(MAIN, &row, true, 1, &props);
            let sel = Selection::caret(Position::new(row.end + 1, 0));
            self.finish_edit(sel);
            return;
        };
        if let Some((a, b)) = target {
            let len = self.doc.main.paras[b].len();
            self.sel = Selection::new(Position::new(a, 0), Position::new(b, len));
            self.goal_x = None;
            self.typing_chp = None;
            self.doc.break_typing();
            self.reset_blink();
        }
    }

    pub(super) fn finish_edit(&mut self, sel: Selection) {
        self.status = None;
        let sel = self.renumber_list_near(sel);
        self.note_edit(sel.focus);
        self.sel = sel;
        self.doc.commit(sel);
        self.upstream = false;
        self.goal_x = None;
        self.reset_blink();
    }

    /// Hidden deleted runs have two logical ends at one visual caret stop.
    /// Use their right edge consistently so reversing Shift+Arrow can collapse
    /// a selection instead of leaving a selection containing only hidden text.
    fn revision_edge(&self, mut pos: Position, forward: bool) -> Position {
        if self.show_changes {
            return pos;
        }
        let p = &self.doc.main.paras[pos.para];
        if forward {
            for (a, b, chp) in p.run_bounds() {
                if b <= pos.offset {
                    continue;
                }
                if a <= pos.offset && quill_core::revision::is_deleted(chp.rev) {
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
                    if quill_core::revision::is_deleted(run.chp.rev) {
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
            Selection::caret(pos)
        };
        self.typing_chp = None;
        self.doc.break_typing();
        self.status = None;
        self.reset_blink();
    }

    pub(super) fn line_move(&mut self, down: bool, extend: bool) {
        let pos = self.sel.focus;
        let (x, _, _) = self.caret_geometry(pos, self.upstream);
        let goal = *self.goal_x.get_or_insert(x);
        let p = pos.para;
        let l = self.layout(p);
        let li = l.line_of(pos.offset, self.upstream);
        let cell =
            table::row_at(&self.doc.main.paras, p).and_then(|r| r.cell_of(p).map(|k| r.cells[k]));
        let (new, up) = if down && li + 1 < l.lines.len() {
            let (o, up) = l.hit(li + 1, goal - self.xs[p]);
            (Position::new(p, o), up)
        } else if !down && li > 0 {
            let (o, up) = l.hit(li - 1, goal - self.xs[p]);
            (Position::new(p, o), up)
        } else if let Some((a, b)) = cell.filter(|&(a, b)| if down { p < b } else { p > a }) {
            // Another paragraph in the same cell.
            let _ = (a, b);
            let q = if down { p + 1 } else { p - 1 };
            let ql = self.layout(q);
            let line = if down { 0 } else { ql.lines.len() - 1 };
            let (o, up) = ql.hit(line, goal - self.xs[q]);
            (Position::new(q, o), up)
        } else {
            // Across to the next block down the column, under the same x:
            // in a table that is the row above or below.
            let block = self.block_at(self.tops[p]);
            let b = &self.blocks[block];
            let y = if down {
                let below = b.top + b.height + 0.5;
                // A section guide can leave a gap before the next block.
                // Hit that block instead of landing back in this one.
                self.blocks
                    .get(block + 1)
                    .map_or(below, |next| below.max(next.top))
            } else {
                b.top - 0.5
            };
            if y < 0.0 {
                (Position::new(0, 0), false)
            } else if y >= self.tops[self.layouts.len()] {
                (self.doc.main.end(), false)
            } else {
                self.hit_doc(goal, y)
            }
        };
        let keep = self.goal_x;
        self.set_caret(new, extend);
        self.upstream = up;
        self.goal_x = keep;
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
        if self.in_markdown_source() && cmd.changes_format() {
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

    fn exec_inner(&mut self, cmd: Cmd, extend: bool, clip: &mut Clipboard) -> Effect {
        use Cmd::*;
        let story = &self.doc.main;
        let focus = self.sel.focus;
        let collapse_to =
            |sel: Selection, forward: bool| if forward { sel.end() } else { sel.start() };
        match cmd {
            New => return Effect::NewWindow,
            Open => return Effect::Open,
            Close => return Effect::Close,
            Save => return Effect::Save,
            SaveAs => return Effect::SaveAs,
            SummaryInfo => return Effect::Dialog(DialogId::SummaryInfo),
            CharacterDialog => return Effect::Dialog(DialogId::Character),
            ParagraphDialog => return Effect::Dialog(DialogId::Paragraph),
            SectionDialog => return Effect::Dialog(DialogId::Section),
            PrintPreview => return Effect::NativePreview,
            Print => return Effect::Print,
            SavePdf => return Effect::SavePdf,
            PageSetup => return Effect::Dialog(DialogId::PageSetup),
            DocumentDialog => return Effect::Dialog(DialogId::Document),
            BorderDialog => return Effect::Dialog(DialogId::Border),
            BorderCells => return Effect::Dialog(DialogId::BorderCells),
            InsertTable => return Effect::Dialog(DialogId::InsertTable),
            TableCells => return Effect::Dialog(DialogId::TableCells),
            TableLayout => return Effect::Dialog(DialogId::TableLayout),
            SelectTable => self.select_table(),
            ZoomIn => return Effect::Zoom(1),
            LookUp => return Effect::LookUp,
            ZoomOut => return Effect::Zoom(-1),
            Zoom100 => return Effect::Zoom(0),
            InsertRowAbove => crate::table_dialogs::insert_rows(self, false),
            InsertRowBelow => crate::table_dialogs::insert_rows(self, true),
            InsertColumnLeft => crate::table_dialogs::insert_columns(self, false),
            InsertColumnRight => crate::table_dialogs::insert_columns(self, true),
            InsertCellBefore => crate::table_dialogs::change_cells(self, "insert", "cells"),
            InsertCellAfter => crate::table_dialogs::change_cells(self, "after", "cells"),
            DeleteRows => crate::table_dialogs::change_cells(self, "delete", "row"),
            DeleteColumns => crate::table_dialogs::change_cells(self, "delete", "column"),
            DeleteCells => crate::table_dialogs::change_cells(self, "delete", "cells"),
            MergeCells => crate::table_dialogs::change_cells(self, "merge", "cells"),
            SplitCell => crate::table_dialogs::change_cells(self, "split", "cells"),
            ConvertToTable => crate::table_dialogs::convert_command(self),
            UpdateToc => self.update_toc(),
            MakeTocEditable => self.make_toc_editable(),
            StyleDialog => return Effect::Dialog(DialogId::Style),
            CharacterStylesDialog => return Effect::Dialog(DialogId::CharacterStyles),
            FontSizeDialog => return Effect::Dialog(DialogId::FontSize),
            Preferences => return Effect::Dialog(DialogId::Preferences),
            DefaultFont => return Effect::Dialog(DialogId::DefaultFont),
            Find => return Effect::Dialog(DialogId::Find),
            Replace => return Effect::Dialog(DialogId::Replace),
            GoTo => return Effect::Dialog(DialogId::GoTo),
            Grep => return Effect::Dialog(DialogId::Grep),
            RegexSearch => return Effect::Dialog(DialogId::RegexSearch),
            Sed => return Effect::Dialog(DialogId::Sed),
            WordCount => return Effect::Dialog(DialogId::WordCount),
            ChangeCase if !self.sel.is_empty() => return Effect::Dialog(DialogId::ChangeCase),
            Renumber => return Effect::Dialog(DialogId::Renumber),
            ShowClipboard => return Effect::Dialog(DialogId::ShowClipboard),
            FindAgain => return Effect::FindAgain,
            SplitWindow => return Effect::Split,
            InsertFootnote => return Effect::Dialog(DialogId::Footnote),
            Hyperlink => return Effect::Dialog(DialogId::Hyperlink),
            PictureProperties if self.selected_picture().is_some() => {
                return Effect::Dialog(DialogId::Picture);
            }
            PictureMetadata if self.selected_picture().is_some() => {
                return Effect::Dialog(DialogId::PictureMetadata);
            }
            PictureProperties | PictureMetadata => {}
            CropInPlace => self.crop_in_place(true),
            ResizeInPlace => self.crop_in_place(false),
            ReplaceFonts => return Effect::ReplaceFonts,
            RemoveHyperlink => self.remove_links(),
            Spelling => return Effect::Dialog(DialogId::Spelling),
            PrintMerge => return Effect::Dialog(DialogId::PrintMerge),
            PrintMergeHelper => {
                return if quill_core::merge::data_instruction(&self.doc).is_some() {
                    Effect::Dialog(DialogId::MergeHelper)
                } else {
                    Effect::ChooseMergeData
                };
            }
            Hyphenation => return Effect::Dialog(DialogId::Hyphenation),
            Thesaurus => return Effect::Dialog(DialogId::Thesaurus),
            // Contents are a section of their own, which can't go inside a
            // table cell. Ones already made are replaced where they are.
            InsertToc
                if self.doc.existing_toc().is_none()
                    && self.doc.main.paras[focus.para].pap.in_table =>
            {
                self.status = Some("A table of contents can't go inside a table.".into());
            }
            InsertToc => return Effect::Dialog(DialogId::Toc),
            InsertIndex => return Effect::Dialog(DialogId::Index),
            IndexEntry => self.insert_entry('i'),
            TocEntry => self.insert_entry('c'),
            ViewFootnotes => return Effect::Pane(StoryId::Notes),
            InsertAnnotation => {
                let id = self.insert_annotation();
                return Effect::OpenNote(StoryId::Annotations, id);
            }
            ReplyToAnnotation => return Effect::ReplyToAnnotation,
            ResolveAnnotation => return Effect::ResolveAnnotation,
            DeleteAnnotation => return Effect::DeleteAnnotation,
            ViewAnnotations => {
                return match self.next_annotation() {
                    Some(id) => Effect::OpenNote(StoryId::Annotations, id),
                    None => Effect::Pane(StoryId::Annotations),
                };
            }
            NewWindow => return Effect::Mirror,
            InsertPicture => return Effect::InsertPicture,
            FrameDialog => return Effect::Dialog(DialogId::Frame),
            DropCap => return Effect::Dialog(DialogId::DropCap),
            InsertFrame => {
                // Frame the selected paragraphs where they are, and show
                // them placed.
                self.format_paras("Insert Frame", |p| {
                    if p.frame.is_none() && !p.in_table {
                        p.frame = Some(quill_core::Frame::default());
                    }
                });
                self.page_view = true;
            }
            GoBack => self.go_back(),
            InsertDate => {
                let t = crate::clock::now().date_normal();
                self.type_text_raw(&t);
            }
            InsertTime => {
                let t = crate::clock::now().time();
                self.type_text_raw(&t);
            }
            Bullet => self.bullet(),
            NumberedList => self.numbered_list(),
            ListToNumbered => self.convert_list_here(true),
            ListToBulleted => self.convert_list_here(false),
            Uppercase => self.change_case(quill_core::tools::Case::Upper),
            Lowercase => self.change_case(quill_core::tools::Case::Lower),
            TitleCase => self.change_case(quill_core::tools::Case::Title),
            SentenceCase => self.change_case(quill_core::tools::Case::Sentence),
            ToggleCase => self.change_case(quill_core::tools::Case::Toggle),
            CycleCase => self.cycle_case(),
            Sort | SortDescending => self.sort(cmd == SortDescending),
            Calculate => self.calculate(clip),
            RepaginateNow => self.invalidate_layout(),
            Quit => return Effect::Quit,

            Left if !extend && !self.sel.is_empty() => self.set_caret(
                self.revision_edge(collapse_to(self.sel, false), true),
                false,
            ),
            Right if !extend && !self.sel.is_empty() => {
                self.set_caret(self.revision_edge(collapse_to(self.sel, true), true), false)
            }
            Left => self.move_character(false, extend),
            Right => self.move_character(true, extend),
            WordLeft => self.set_caret(story.prev_word(focus), extend),
            WordRight => self.set_caret(story.next_word(focus), extend),
            ParaUp => self.set_caret(story.prev_paragraph(focus), extend),
            ParaDown => self.set_caret(story.next_paragraph(focus), extend),
            DocStart => self.set_caret(story.start(), extend),
            DocEnd => self.set_caret(story.end(), extend),
            Up => self.line_move(false, extend),
            Down => self.line_move(true, extend),
            LineStart => self.line_edge(false, extend),
            LineEnd => self.line_edge(true, extend),
            PageUp | PageDown => {
                let page = (self.area.h - 24.0).max(24.0);
                let dy = if cmd == PageUp { -page } else { page };
                let (x, y, _) = self.caret_geometry(focus, self.upstream);
                let (wx, wy) = self.to_window(x, y);
                self.scroll_by(dy);
                let (pos, up) = self.hit(wx, (wy + dy).max(self.area.y));
                self.set_caret(pos, extend);
                self.upstream = up;
                return Effect::None;
            }

            SelectAll => {
                self.sel = Selection::new(story.start(), story.end());
                self.reset_blink();
            }
            Backspace | DeleteForward if self.on_list_mark(cmd == Backspace) => {
                self.end_list_here();
            }
            Backspace | DeleteForward | DeletePrevWord | DeleteNextWord => {
                let (mut s, mut e) = self.sel.range();
                let tracking = self.doc.props.track_changes;
                if s == e {
                    match cmd {
                        Backspace => s = story.prev_char(s),
                        DeletePrevWord => s = story.prev_word(s),
                        DeleteForward => e = story.next_char(e),
                        _ => e = story.next_word(e),
                    }
                    // Text deleted with Track Changes stays where it was,
                    // struck through or hidden. Step over it while tracking
                    // (it is deleted already) or while it is hidden (the
                    // key would do nothing you can see), so the key reaches
                    // text that is still there.
                    let step_over = tracking || !self.show_changes;
                    while step_over && cmd == Backspace && s != story.start() && self.deleted(s, e)
                    {
                        s = story.prev_char(s);
                    }
                    while step_over
                        && cmd == DeleteForward
                        && e != story.end()
                        && self.deleted(s, e)
                    {
                        e = story.next_char(e);
                    }
                    // Without tracking, that one character goes for good
                    // and the hidden deletion beside it stays as it was.
                    if step_over && !tracking {
                        match cmd {
                            Backspace => e = story.next_char(s),
                            DeleteForward => s = story.prev_char(e),
                            _ => {}
                        }
                        if self.deleted(s, e) {
                            return Effect::None;
                        }
                    }
                }
                // One key over a cell or table edge does nothing.
                if s == e || (self.sel.is_empty() && self.crosses_table(s, e)) {
                    return Effect::None;
                }
                self.doc.begin_typing(self.sel);
                let forward = matches!(cmd, DeleteForward | DeleteNextWord);
                let at = if tracking && forward && !self.crosses_table(s, e) {
                    // The deleted text is still there: carry on after it.
                    self.doc.delete_and_end(MAIN, s, e)
                } else if self.sel.is_empty() {
                    self.delete_range(s, e)
                } else {
                    self.delete_selection()
                };
                self.typing_chp = None;
                self.finish_edit(Selection::caret(at));
            }
            NewParagraph if self.on_row_mark() => {}
            // A table that begins the document has no line above it to put
            // the insertion point on, so Return at the start of its first
            // cell opens one, as it does in Word.
            NewParagraph
                if self.sel.is_empty()
                    && self.sel.focus == Position::new(0, 0)
                    && self.doc.main.paras[0].pap.in_table =>
            {
                self.doc.begin("New Paragraph", self.sel);
                let normal = self.doc.styles.get(0);
                let above = Fragment {
                    paras: vec![Paragraph::new(normal.pap.clone(), normal.chp)],
                    ends_with_mark: true,
                    ..Fragment::default()
                };
                self.doc.insert_fragment(MAIN, Position::new(0, 0), &above);
                self.typing_chp = None;
                self.finish_edit(Selection::caret(Position::new(0, 0)));
            }
            NewParagraph if self.on_empty_list_item() => self.leave_list_item(),
            NewParagraph if self.on_empty_quote() => self.leave_quote_here(),
            NewParagraph => {
                self.doc.begin_typing(self.sel);
                let at = self.delete_selection();
                let list_mark = self.list_mark_to_carry(at);
                let style = self.doc.main.paras[at.para].pap.style;
                let typing = self
                    .typing_chp
                    .unwrap_or_else(|| self.doc.main.paras[at.para].chp_at(at.offset));
                let word_end = at;
                let at = self.doc.split_paragraph_typing(MAIN, at, Some(typing));
                // In Outline view a new paragraph after a heading is a
                // heading of the same level.
                if self.outline
                    && self.doc.styles.heading_level(style).is_some()
                    && self.doc.main.paras[at.para].pap.style != style
                {
                    self.doc.apply_style(MAIN, at.para, at.para, style);
                }
                let at = match list_mark {
                    Some((mark, chp)) => self.doc.insert_text(MAIN, at, &mark, chp),
                    None => at,
                };
                self.finish_edit(Selection::caret(at));
                self.auto_link(word_end);
            }
            LineBreak => self.type_special(chars::LINE_BREAK),
            // A break can't go inside a table cell: say so rather than
            // do nothing, or break only the line.
            PageBreak
            | SectionBreak
            | SectionBreakNextPage
            | SectionBreakContinuous
            | SectionBreakOddPage
            | SectionBreakEvenPage
                if self.doc.main.paras[focus.para].pap.in_table =>
            {
                self.status = Some(format!(
                    "A {} can't go inside a table.",
                    if cmd == PageBreak {
                        "page break"
                    } else {
                        "section break"
                    }
                ));
            }
            PageBreak => {
                // One step. At the end of a paragraph the break is followed
                // by an empty line on the next page, as a line break is, so
                // the insertion point lands on the new page and typing goes
                // there.
                self.doc.begin("Page Break", self.sel);
                let at = self.delete_selection();
                let chp = self
                    .typing_chp
                    .unwrap_or_else(|| self.doc.main.paras[at.para].chp_at(at.offset));
                let end = self
                    .doc
                    .insert_text(MAIN, at, &chars::PAGE_BREAK.to_string(), chp);
                self.finish_edit(Selection::caret(end));
            }
            ChangeBreakNextPage
            | ChangeBreakContinuous
            | ChangeBreakOddPage
            | ChangeBreakEvenPage => {
                use quill_core::SectionStart;
                let start = match cmd {
                    ChangeBreakNextPage => SectionStart::NewPage,
                    ChangeBreakContinuous => SectionStart::NoBreak,
                    ChangeBreakOddPage => SectionStart::OddPage,
                    _ => SectionStart::EvenPage,
                };
                // The caret is in the section the break starts.
                self.format_sections(|s| s.start = start);
            }
            SectionBreak
            | SectionBreakNextPage
            | SectionBreakContinuous
            | SectionBreakOddPage
            | SectionBreakEvenPage => {
                use quill_core::SectionStart;
                // The new section starts as the kind asked for; plain
                // Section Break leaves it as the section before has it.
                let start = match cmd {
                    SectionBreakNextPage => Some(SectionStart::NewPage),
                    SectionBreakContinuous => Some(SectionStart::NoBreak),
                    SectionBreakOddPage => Some(SectionStart::OddPage),
                    SectionBreakEvenPage => Some(SectionStart::EvenPage),
                    _ => None,
                };
                self.doc.begin("Section Break", self.sel);
                let at = self.delete_selection();
                let at = self.doc.insert_section_break(at);
                if let Some(start) = start {
                    self.doc
                        .format_sections(at.para, at.para, |s| s.start = start);
                }
                self.finish_edit(Selection::caret(at));
            }
            Tab | PrevCell if self.list_level_key(cmd == Tab) => {
                self.change_list_level_here(cmd == Tab);
            }
            Tab | PrevCell if self.doc.main.paras[focus.para].pap.in_table => {
                self.next_cell(cmd == PrevCell);
            }
            Tab | TabChar => self.type_special(chars::TAB),
            PrevCell => {}
            NonbreakingSpace => self.type_special(chars::NONBREAKING_SPACE),
            OptionalHyphen => self.type_special(chars::OPTIONAL_HYPHEN),
            NonbreakingHyphen => self.type_special(chars::NONBREAKING_HYPHEN),

            Undo => {
                // A format chosen at the insertion point, with nothing
                // typed in it yet, is undone first.
                if self.caret_format_pending()
                    && let Some(before) = self.caret_formats.pop()
                {
                    self.typing_chp = before;
                    return Effect::None;
                }
                self.caret_formats.clear();
                if let Some(sel) = self.doc.undo() {
                    self.sel = sel;
                    self.typing_chp = None;
                    self.reset_blink();
                }
            }
            Redo => {
                if let Some(sel) = self.doc.redo() {
                    self.sel = sel;
                    self.reset_blink();
                }
            }
            Repeat => self.repeat_last(clip),
            Cut | Copy => {
                if self.sel.is_empty() {
                    return Effect::None;
                }
                let (s, e) = self.sel.range();
                let block = self
                    .cell_block()
                    .filter(|b| !b.whole_table(&self.doc.main.paras));
                let frag = match &block {
                    Some(b) => {
                        let tw = self.column_twips(s.para);
                        self.doc.copy_cells(MAIN, &b.rows, b.from, b.to, tw)
                    }
                    None => self.doc.copy(MAIN, s, e),
                };
                clip.put(&self.doc, frag);
                if cmd == Cut {
                    self.doc.begin("Cut", self.sel);
                    let at = match &block {
                        Some(b) => self.clear_cells(b),
                        None => self.delete_range(s, e),
                    };
                    self.finish_edit(Selection::caret(at));
                }
            }
            // Markdown source is plain text in one fixed-width font, so
            // whatever is pasted goes in as text in that font. A Markdown
            // file shown formatted takes text only too: its fonts come from
            // Markdown, not from what was copied, so there are no missing
            // fonts to ask about.
            Paste if self.in_markdown_source() || self.is_markdown_file() => {
                self.paste_as(crate::paste_special::Form::Unformatted, clip);
            }
            Paste => {
                let Some(mut content) = clip.get() else {
                    return Effect::None;
                };
                let font_here = {
                    let (s, _) = self.sel.range();
                    let chp = self.doc.main.paras[s.para].chp_at(s.offset);
                    self.doc.font_name(chp.font).to_string()
                };
                // The person may ask to choose replacements: the text goes in
                // with its font names, then Replace Missing Fonts opens.
                let mut choose_fonts = false;
                let mut warned: Vec<String> = Vec::new();
                let dropped = match &mut content {
                    Clip::Rich(rich) => {
                        let private = rich.private_fonts();
                        if !private.is_empty()
                            && !crate::replace_fonts::confirm_private_paste(&private)
                        {
                            return Effect::None;
                        }
                        let Some(dropped) = rich.resolve_missing_fonts(
                            &font_here,
                            |name| name.starts_with('.') || crate::font_names::is_installed(name),
                            |missing, font| {
                                choose_fonts = crate::replace_fonts::confirm_paste(missing, font)?;
                                warned = missing.to_vec();
                                Some(false)
                            },
                        ) else {
                            return Effect::None;
                        };
                        dropped
                    }
                    _ => Vec::new(),
                };
                if let Clip::Picture(bytes) = content {
                    // Bytes that are not a picture Quill can read paste
                    // nothing, and leave the selection alone.
                    if let Some(pic) = quill_formats::images::picture(bytes) {
                        self.insert_picture(pic);
                    }
                    return Effect::None;
                }
                if let Clip::Plain(text) = &content
                    && !self.room_for(quill_core::limits::Size::of_text(text))
                {
                    return Effect::None;
                }
                self.doc.begin("Paste", self.sel);
                if let Some(block) = self
                    .cell_block()
                    .filter(|b| !b.whole_table(&self.doc.main.paras))
                {
                    let at = self.paste_into_cells(&block, content);
                    self.finish_edit(Selection::caret(at));
                    self.undo_if_too_large("paste");
                    self.note_dropped_fonts(&dropped, &font_here);
                    self.pasted_missing = warned;
                    return if choose_fonts {
                        Effect::ReplaceFonts
                    } else {
                        Effect::None
                    };
                }
                let at = self.delete_selection();
                let end = match content {
                    Clip::Rich(rich) => {
                        let fragment = rich.prepare(&mut self.doc);
                        self.doc.insert_fragment(MAIN, at, &fragment)
                    }
                    Clip::Plain(text) => {
                        // Plain text takes the format of the insertion point.
                        let chp = self.doc.main.paras[at.para].chp_at(at.offset);
                        self.doc.insert_plain(MAIN, at, &text, chp)
                    }
                    Clip::Picture(_) => at,
                };
                self.finish_edit(Selection::caret(end));
                self.undo_if_too_large("paste");
                self.note_dropped_fonts(&dropped, &font_here);
                if choose_fonts {
                    self.pasted_missing = warned;
                    return Effect::ReplaceFonts;
                }
            }
            PasteSpecial => return Effect::Dialog(DialogId::PasteSpecial),
            PasteText => {
                self.paste_as(crate::paste_special::Form::Unformatted, clip);
            }
            Clear => {
                if !self.sel.is_empty() {
                    self.doc.begin("Clear", self.sel);
                    let at = self.delete_selection();
                    self.finish_edit(Selection::caret(at));
                }
            }
            NormalView | PageLayoutView => {
                self.set_outline(false);
                self.page_view = cmd != NormalView;
                self.scroll_to_caret();
                return Effect::None;
            }
            OutlineView => {
                self.set_outline(true);
                self.scroll_to_caret();
                return Effect::None;
            }
            MarkdownSource => return Effect::MarkdownSource,
            MarkdownWysiwyg => return Effect::MarkdownWysiwyg,
            OutlinePrefix => self.outline_prefix = true,
            PromoteHeading => self.promote(),
            DemoteHeading => self.demote(),
            MakeBodyText => self.demote_to_body(),
            MoveHeadingUp | MoveHeadingDown if self.outline => {
                self.move_paragraphs(cmd == MoveHeadingDown)
            }
            ExpandSubtext if self.outline => self.expand(),
            CollapseSubtext if self.outline => self.collapse(),
            ShowHeading1 | ShowHeading2 | ShowHeading3 | ShowHeading4 | ShowHeading5
            | ShowHeading6 | ShowHeading7 | ShowHeading8 | ShowHeading9
                if self.outline =>
            {
                let n = format!("{cmd:?}")
                    .trim_start_matches("ShowHeading")
                    .parse()
                    .unwrap_or(1);
                self.show_level(n);
            }
            ShowAllHeadings if self.outline => self.show_level(9),
            ShowBodyText if self.outline => self.show_level(0),
            FirstLineOnly if self.outline => {
                self.first_line_only = !self.first_line_only;
                self.outline_dirty = true;
            }
            ShowFormatting if self.outline => {
                self.show_formatting = !self.show_formatting;
                self.invalidate_layout();
            }
            ShowMarks => {
                self.show_marks = !self.show_marks;
                self.invalidate_layout();
            }
            ShowChanges => {
                self.show_changes = !self.show_changes;
                self.invalidate_layout();
            }
            TrackChanges => self.toggle_tracking(),
            ReviewChanges => return Effect::Dialog(DialogId::ReviewChanges),
            NextChange | PreviousChange => {
                if !self.go_to_change(cmd == PreviousChange) {
                    self.status = Some("There are no more tracked changes that way.".into());
                }
            }
            AcceptChange | RejectChange => {
                if !self.resolve_change(cmd == AcceptChange) {
                    self.status = Some("There's no tracked change here.".into());
                }
            }
            AcceptAllChanges | RejectAllChanges => self.resolve_all(cmd == AcceptAllChanges),
            _ => {
                if self.format(cmd) {
                    self.repeat = Some(Repeatable::Command(cmd));
                }
            }
        }
        if cmd.is_movement() {
            if !matches!(cmd, Up | Down) {
                self.goal_x = None;
            }
            if !matches!(cmd, LineEnd | Up | Down) {
                self.upstream = false;
            }
        }
        Effect::None
    }

    pub(super) fn type_special(&mut self, c: char) {
        let at = self.type_text_raw(&c.to_string());
        if c == chars::TAB || c == chars::LINE_BREAK {
            self.auto_link(at);
        }
    }

    /// Like `type_text` but keeps control characters such as line breaks.
    /// Returns where the text went in.
    pub(super) fn type_text_raw(&mut self, text: &str) -> Position {
        self.doc.begin_typing(self.sel);
        let at = self.delete_selection();
        let chp = self
            .typing_chp
            .unwrap_or_else(|| self.doc.main.paras[at.para].chp_at(at.offset));
        let end = self.doc.insert_text(MAIN, at, text, chp);
        self.finish_edit(Selection::caret(end));
        at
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
        let at = self.delete_selection();
        let chp = self
            .typing_chp
            .unwrap_or_else(|| self.doc.main.paras[at.para].chp_at(at.offset));
        let end = self.doc.insert_plain(MAIN, at, &text, chp);
        self.caret_formats.clear();
        self.finish_edit(Selection::caret(end));
        self.undo_if_too_large("insert text");
    }

    pub(super) fn repeat_last(&mut self, clip: &mut Clipboard) {
        match self.repeat.clone() {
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
        self.typing_chp.is_some() && !self.caret_formats.is_empty()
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
        match &self.repeat {
            Some(Repeatable::Text(_)) => "Repeat Typing".to_string(),
            Some(Repeatable::Command(c)) => format!("Repeat {}", c.name()),
            None => "Can't Repeat".to_string(),
        }
    }

    // ----- formatting -----

    /// The character format the selection shows in the formatting toolbar
    /// and menus: its first character's, or the insertion format.
    pub fn current_chp(&self) -> CharProps {
        if let Some(c) = self.typing_chp {
            return c;
        }
        let s = self.sel.start();
        let p = &self.doc.main.paras[s.para];
        if self.sel.is_empty() {
            p.chp_at(s.offset)
        } else {
            p.chp_of_char(s.offset)
        }
    }

    pub fn current_pap(&self) -> &ParaProps {
        &self.doc.main.paras[self.sel.start().para].pap
    }

    /// Apply a character change to the selection, or to the insertion
    /// format when nothing is selected.
    /// Replace Missing Fonts: each (old, new) pair of font names, as one
    /// undo step.
    pub fn replace_fonts(&mut self, pairs: &[(String, String)]) {
        self.doc.begin("Replace Fonts", self.sel);
        for (old, new) in pairs {
            let from: Vec<u16> = (0..self.doc.fonts.len())
                .filter_map(|id| u16::try_from(id).ok())
                .filter(|&id| self.doc.font_name(id).eq_ignore_ascii_case(old))
                .collect();
            let to = self.doc.font_id(new);
            self.doc.replace_font(&from, to);
        }
        self.typing_chp = None;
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
        self.typing_chp = None;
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
            self.caret_formats.push(self.typing_chp);
            self.typing_chp = Some(c);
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
        let (first, last) = self.selected_paras();
        self.doc.begin(label, self.sel);
        match self.cell_block() {
            Some(block) => {
                for (a, b) in block.cells() {
                    self.doc.format_paras(MAIN, a, b, &mut f);
                }
            }
            None => self.doc.format_paras(MAIN, first, last, f),
        }
        let sel = self.sel;
        self.finish_edit(sel);
    }

    /// Formatting commands. Returns false for commands it does not handle.
    pub(super) fn format(&mut self, cmd: Cmd) -> bool {
        use Cmd::*;
        let cur = self.current_chp();
        const F: &str = "Formatting";
        const P: &str = "Paragraph Formatting";
        match cmd {
            Bold => self.format_chars(F, move |c| c.bold = !cur.bold),
            Italic => self.format_chars(F, move |c| c.italic = !cur.italic),
            Underline => toggle_underline(self, cur, quill_core::Underline::Single),
            WordUnderline => toggle_underline(self, cur, quill_core::Underline::Word),
            DoubleUnderline => toggle_underline(self, cur, quill_core::Underline::Double),
            DottedUnderline => toggle_underline(self, cur, quill_core::Underline::Dotted),
            Strikethru => self.format_chars(F, move |c| c.strike = !cur.strike),
            Outline => self.format_chars(F, move |c| c.outline = !cur.outline),
            Shadow => self.format_chars(F, move |c| c.shadow = !cur.shadow),
            SmallCaps => self.format_chars(F, move |c| c.small_caps = !cur.small_caps),
            AllCaps => self.format_chars(F, move |c| c.all_caps = !cur.all_caps),
            Hidden => self.format_chars(F, move |c| c.hidden = !cur.hidden),
            Superscript => self.format_chars(F, move |c| {
                c.script = if cur.script == quill_core::Script::Super {
                    quill_core::Script::None
                } else {
                    quill_core::Script::Super
                }
            }),
            Subscript => self.format_chars(F, move |c| {
                c.script = if cur.script == quill_core::Script::Sub {
                    quill_core::Script::None
                } else {
                    quill_core::Script::Sub
                }
            }),
            PlainText => self.format_chars(F, |c| c.clear_styles()),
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
            AlignCenter => self.format_paras(P, |p| p.align = Align::Center),
            AlignRight => self.format_paras(P, |p| p.align = Align::Right),
            Justify => self.format_paras(P, |p| p.align = Align::Justify),
            DoubleSpace => self.format_paras(P, |p| p.line = LineSpacing::AtLeast(480)),
            SpaceBefore12 => {
                self.format_paras(P, |p| p.before = if p.before == 240 { 0 } else { 240 })
            }
            FirstLineIndent => {
                self.format_paras(P, |p| p.first = if p.first == 720 { 0 } else { 720 })
            }
            HangingIndent => self.format_paras(P, |p| {
                p.left += 720;
                p.first = -720;
            }),
            Nest => self.format_paras(P, |p| p.left = (p.left / 720 + 1) * 720),
            Unnest => self.format_paras(P, |p| p.left = ((p.left - 1).max(0) / 720) * 720),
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
                    self.typing_chp = Some(self.doc.styles.get(style).chp);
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
        self.typing_chp = caret;
        self.caret_formats.clear();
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
            self.caret_formats.push(self.typing_chp);
            self.typing_chp = Some(c);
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
        self.typing_chp = None;
        self.finish_edit(self.sel);
    }

    pub fn set_size(&mut self, half_points: u16) {
        self.format_chars("Formatting", move |c| c.size = half_points);
    }

    pub fn set_color(&mut self, color: quill_core::props::Rgb) {
        self.format_chars("Formatting", move |c| c.color = color);
    }

    pub fn set_style(&mut self, style: u16) {
        let (first, last) = self.selected_paras();
        self.doc.begin("Style", self.sel);
        self.doc.apply_style(MAIN, first, last, style);
        let sel = self.sel;
        self.finish_edit(sel);
    }

    /// The Style Sheets palette's paragraph "No Style": the selected
    /// paragraphs go back to Normal and lose their character styles, as one
    /// undoable step. Manual formatting stays.
    pub fn clear_styles(&mut self) {
        let (first, last) = self.selected_paras();
        self.doc.begin("Style", self.sel);
        self.doc.apply_style(MAIN, first, last, 0);
        let end = Position::new(last, self.doc.main.paras[last].len());
        self.doc
            .apply_character_style(MAIN, Position::new(first, 0), end, 0);
        self.typing_chp = None;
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

    /// Clear Formatting in the Character Styles list: the selected text
    /// loses its character styles and hand formatting, and its paragraphs
    /// stay as they are. With only a caret, the next text typed is plain.
    pub fn clear_character_formatting(&mut self) {
        let (s, e) = self.sel.range();
        if s == e {
            let style = self.doc.main.paras[s.para].pap.style;
            self.typing_chp = Some(self.doc.styles.get(style).chp);
            return;
        }
        self.doc.begin("Clear Formatting", self.sel);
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
        self.doc.begin("Clear Formatting", self.sel);
        let end = Position::new(last, self.doc.main.paras[last].len());
        self.doc
            .apply_character_style(MAIN, Position::new(first, 0), end, 0);
        self.doc.apply_style(MAIN, first, last, 0);
        self.doc.revert_to_style(MAIN, first, last);
        self.typing_chp = None;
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
        if !pap.in_table || pap.nest > 0 || self.blocks.is_empty() {
            return None;
        }
        let b = &self.blocks[self.block_at(self.tops[p])];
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
        let Some(ts) = crate::table_dialogs::table_selection(self) else {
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
            } else if let Some(c) = p.cells.get_mut(edge - 1) {
                c.width = (start.cells[edge - 1].width + dx)
                    .max(quill_core::props::MIN_CELL_WIDTH)
                    .max(p.gap + quill_core::props::MIN_CELL_TEXT);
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

fn toggle_underline(view: &mut DocView, current: CharProps, kind: Underline) {
    let next = if current.underline == kind {
        Underline::None
    } else {
        kind
    };
    view.format_chars("Formatting", move |props| props.underline = next);
}
