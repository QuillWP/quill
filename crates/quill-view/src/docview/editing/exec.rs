//! Running a command, by family. Each family's function returns the
//! effect of a command it takes, or `None` for one that is not its own,
//! or that it takes only in some places, so the next family can try.

use crate::docview::clipboard::{Clip, Clipboard, Form};
use crate::docview::{DialogId, DocView, Effect, MAIN, Repeatable, table_edit};
use quill_base::commands::Cmd;
use quill_core::control::Refusal;
use quill_core::document::{Fragment, StoryId};
use quill_core::para::{Paragraph, chars};
use quill_core::{Position, Selection};

/// One family of commands. Takes the command, whether it extends the
/// selection and the clipboard, and returns what the application should
/// do next if the command was one of the family's.
type Commands = fn(&mut DocView, Cmd, bool, &mut Clipboard) -> Option<Effect>;

/// No command is in two families, so their order does not change what a
/// command does. One that none takes is formatting.
const FAMILIES: [Commands; 10] = [
    DocView::window_command,
    DocView::document_command,
    DocView::tool_command,
    DocView::move_command,
    DocView::delete_command,
    DocView::typing_command,
    DocView::edit_command,
    DocView::view_command,
    DocView::outline_command,
    DocView::review_command,
];

impl DocView {
    pub(super) fn exec_inner(&mut self, cmd: Cmd, extend: bool, clip: &mut Clipboard) -> Effect {
        for family in FAMILIES {
            if let Some(effect) = family(self, cmd, extend, clip) {
                return effect;
            }
        }
        if self.format(cmd) {
            self.editing.repeat = Some(Repeatable::Command(cmd));
        }
        Effect::None
    }

    /// Commands the application carries out: files, printing, dialogs,
    /// panes, zoom and windows.
    fn window_command(&mut self, cmd: Cmd, _: bool, _: &mut Clipboard) -> Option<Effect> {
        use Cmd::*;
        let focus = self.sel.focus;
        let effect = match cmd {
            New => Effect::NewWindow,
            Open => Effect::Open,
            OpenAsTemplate => Effect::OpenAsTemplate,
            Close => Effect::Close,
            Save => Effect::Save,
            SaveAs => Effect::SaveAs,
            SummaryInfo => Effect::Dialog(DialogId::SummaryInfo),
            CharacterDialog => Effect::Dialog(DialogId::Character),
            ParagraphDialog => Effect::Dialog(DialogId::Paragraph),
            SectionDialog => Effect::Dialog(DialogId::Section),
            ColumnsDialog => Effect::Dialog(DialogId::Columns),
            PageBordersDialog => Effect::Dialog(DialogId::PageBorders),
            PrintPreview => Effect::NativePreview,
            Print => Effect::Print,
            SavePdf => Effect::SavePdf,
            PageSetup => Effect::Dialog(DialogId::PageSetup),
            DocumentDialog => Effect::Dialog(DialogId::Document),
            BorderDialog => Effect::Dialog(DialogId::Border),
            BorderCells => Effect::Dialog(DialogId::BorderCells),
            InsertTable => Effect::Dialog(DialogId::InsertTable),
            TableProperties => Effect::Dialog(DialogId::TableProperties),
            TableLayout => Effect::Dialog(DialogId::TableLayout),
            ZoomIn => Effect::Zoom(1),
            LookUp => Effect::LookUp,
            ZoomOut => Effect::Zoom(-1),
            Zoom100 => Effect::Zoom(0),
            StyleDialog => Effect::Dialog(DialogId::Style),
            Preferences => Effect::Dialog(DialogId::Preferences),
            // F1. Does nothing on Linux, whose Help menu has no page items
            // yet (see `is_it_available_for_this_os`).
            Help if Cmd::Help.is_it_available_for_this_os() => Effect::Help,
            Find => Effect::Dialog(DialogId::Find),
            Replace => Effect::Dialog(DialogId::Replace),
            GoTo => Effect::Dialog(DialogId::GoTo),
            Grep => Effect::Dialog(DialogId::Grep),
            RegexSearch => Effect::Dialog(DialogId::RegexSearch),
            Sed => Effect::Dialog(DialogId::Sed),
            ChangeCase if !self.sel.is_empty() => Effect::Dialog(DialogId::ChangeCase),
            Renumber => Effect::Dialog(DialogId::Renumber),
            ShowClipboard => Effect::Dialog(DialogId::ShowClipboard),
            FindAgain => Effect::FindAgain,
            FindPrevious => Effect::FindPrevious,
            SplitWindow => Effect::Split,
            InsertFootnote => Effect::Dialog(DialogId::Footnote),
            Hyperlink => Effect::Dialog(DialogId::Hyperlink),
            PictureProperties if self.selected_editable_picture().is_some() => {
                Effect::Dialog(DialogId::Picture)
            }
            PictureMetadata if self.selected_editable_picture().is_some() => {
                Effect::Dialog(DialogId::PictureMetadata)
            }
            PictureProperties | PictureMetadata => Effect::None,
            ReplaceFonts => Effect::ReplaceFonts,
            // The dialog exists only where the system checker does.
            #[cfg(target_os = "macos")]
            Grammar => Effect::Dialog(DialogId::Grammar),
            #[cfg(not(target_os = "macos"))]
            Grammar => Effect::None,
            Spelling => Effect::Dialog(DialogId::Spelling),
            PrintMerge => Effect::Dialog(DialogId::PrintMerge),
            PrintMergeHelper => Effect::MergeHelper,
            Hyphenation => Effect::Dialog(DialogId::Hyphenation),
            #[cfg(target_os = "macos")]
            Thesaurus => Effect::LookUp,
            #[cfg(not(target_os = "macos"))]
            Thesaurus => Effect::Dialog(DialogId::Thesaurus),
            // Contents are a section of their own, which can't go inside a
            // table cell. Ones already made are replaced where they are.
            InsertToc
                if self.doc.existing_toc().is_none()
                    && self.doc.main.paras[focus.para].pap.in_table =>
            {
                self.status = Some("A table of contents can't go inside a table.".into());
                Effect::None
            }
            InsertToc => Effect::Dialog(DialogId::Toc),
            InsertIndex => Effect::Dialog(DialogId::Index),
            InsertCitation => Effect::Dialog(DialogId::Citation),
            EditCitationSource => Effect::Dialog(DialogId::CitationSource),
            ManageSources => Effect::Dialog(DialogId::Sources),
            InsertBibliography => Effect::Dialog(DialogId::Bibliography),
            #[cfg(not(target_os = "wasi"))]
            ZoteroCitation | ZoteroBibliography | ZoteroRefresh | ZoteroPreferences
            | ZoteroUnlink => super::super::zotero::effect(cmd),
            // Left out of the browser (see `is_it_available_for_this_os`).
            #[cfg(target_os = "wasi")]
            ZoteroCitation | ZoteroBibliography | ZoteroRefresh | ZoteroPreferences
            | ZoteroUnlink => Effect::None,
            ViewFootnotes => Effect::Pane(StoryId::Notes),
            InsertPageNumber => Effect::InsertField(chars::FIELD_PAGE),
            InsertPageCount => Effect::InsertField(chars::FIELD_PAGES),
            // In the annotations pane a second click would nest a new
            // annotation inside the one being read, so it does nothing.
            InsertAnnotation if self.captions => Effect::None,
            InsertAnnotation => {
                // A new comment is not left where it can't be seen.
                self.show_markup(self.show_changes, true);
                let id = self.insert_annotation();
                Effect::OpenNote(StoryId::Annotations, id)
            }
            ReplyToAnnotation => Effect::ReplyToAnnotation,
            ResolveAnnotation => Effect::ResolveAnnotation,
            DeleteAnnotation => Effect::DeleteAnnotation,
            ViewAnnotations => match self.next_annotation() {
                Some(id) => Effect::OpenNote(StoryId::Annotations, id),
                None => Effect::Pane(StoryId::Annotations),
            },
            NewWindow => Effect::Mirror,
            InsertPicture => Effect::InsertPicture,
            FrameDialog => Effect::Dialog(DialogId::Frame),
            DropCap => Effect::Dialog(DialogId::DropCap),
            SetNumberingValue => Effect::Dialog(DialogId::SetNumberingValue),
            BulletsAndNumbering => Effect::Dialog(DialogId::BulletsAndNumbering),
            Quit => Effect::Quit,
            _ => return None,
        };
        Some(effect)
    }

    /// Commands that change the document's tables, contents, index,
    /// citations, frames, pictures and links, or insert the date or time.
    fn document_command(&mut self, cmd: Cmd, _: bool, _: &mut Clipboard) -> Option<Effect> {
        use Cmd::*;
        match cmd {
            SelectTable => self.select_table(),
            InsertRowAbove => table_edit::insert_rows(self, false),
            InsertRowBelow => table_edit::insert_rows(self, true),
            InsertColumnLeft => table_edit::insert_columns(self, false),
            InsertColumnRight => table_edit::insert_columns(self, true),
            InsertCellBefore => table_edit::change_cells(self, "insert", "cells"),
            InsertCellAfter => table_edit::change_cells(self, "after", "cells"),
            DeleteRows => table_edit::change_cells(self, "delete", "row"),
            DeleteColumns => table_edit::change_cells(self, "delete", "column"),
            DeleteCells => table_edit::change_cells(self, "delete", "cells"),
            MergeCells => table_edit::change_cells(self, "merge", "cells"),
            SplitCell => table_edit::change_cells(self, "split", "cells"),
            ConvertToTable => table_edit::convert_command(self),
            UpdateToc => self.update_toc(),
            MakeTocEditable => self.make_toc_editable(),
            CropInPlace => self.crop_in_place(true),
            ResizeInPlace => self.crop_in_place(false),
            RemoveHyperlink => self.remove_links(),
            ConvertCitationToText => self.convert_citation_to_text(),
            ConvertCitationsToText => self.convert_all_citations(),
            UpdateBibliography => self.update_bibliography(),
            IndexEntry => self.insert_entry('i'),
            TocEntry => self.insert_entry('c'),
            InsertFrame if !self.can_insert_frame() => {
                // Nothing to frame: say so rather than do nothing.
                self.status = Some("The selected paragraphs are framed already.".into());
            }
            InsertFrame => {
                // Frame the selected paragraphs where they are. The view
                // stays as it is: Normal view outlines a frame (see
                // `draw_frame`) so it can be seen there.
                self.format_paras(Cmd::InsertFrame.full_name(), |p| {
                    if p.frame.is_none() && !p.in_table {
                        p.frame = Some(quill_core::Frame::default());
                    }
                });
            }
            GoBack => self.go_back(),
            InsertDate => {
                let t = quill_base::clock::now().date_normal();
                self.type_text_raw(&t);
            }
            InsertTime => {
                let t = quill_base::clock::now().time();
                self.type_text_raw(&t);
            }
            _ => return None,
        }
        Some(Effect::None)
    }

    /// Lists, changing case, sorting and calculating.
    fn tool_command(&mut self, cmd: Cmd, _: bool, clip: &mut Clipboard) -> Option<Effect> {
        use Cmd::*;
        match cmd {
            Bullet => self.bullet(),
            NumberedList => self.numbered_list(),
            ListToNumbered => self.convert_list_here(true),
            ListToBulleted => self.convert_list_here(false),
            RestartNumbering => self.restart_numbering_here(None),
            ContinueNumbering => self.continue_numbering_here(),
            CycleCase => self.cycle_case(),
            Sort | SortDescending => self.sort(cmd == SortDescending),
            Calculate => self.calculate(clip),
            _ => return None,
        }
        Some(Effect::None)
    }

    /// Moving the insertion point, or extending the selection.
    fn move_command(&mut self, cmd: Cmd, extend: bool, _: &mut Clipboard) -> Option<Effect> {
        use Cmd::*;
        let story = &self.doc.main;
        let focus = self.sel.focus;
        let collapse_to =
            |sel: Selection, forward: bool| if forward { sel.end() } else { sel.start() };
        match cmd {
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
            // Not a movement: it keeps the column and the side of the line
            // the hit test chose.
            PageUp | PageDown => {
                let page = (self.area.h - 24.0).max(24.0);
                let dy = if cmd == PageUp { -page } else { page };
                let (x, y, _) = self.caret_geometry(focus, self.upstream);
                let (wx, wy) = self.to_window(x, y);
                self.scroll_by(dy);
                let (pos, up) = self.hit(wx, (wy + dy).max(self.area.y));
                self.set_caret(pos, extend);
                self.upstream = up;
                return Some(Effect::None);
            }
            _ => return None,
        }
        debug_assert!(cmd.is_movement());
        if !matches!(cmd, Up | Down) {
            self.editing.goal_x = None;
        }
        if !matches!(cmd, LineEnd | Up | Down) {
            self.upstream = false;
        }
        Some(Effect::None)
    }

    /// What Backspace, Delete or deleting a word at `at` takes out, or None
    /// when there is nothing there the key should delete.
    fn key_deletes(&self, cmd: Cmd, at: Position) -> Option<(Position, Position)> {
        use Cmd::*;
        let story = &self.doc.main;
        let (mut s, mut e) = (at, at);
        // Comment marks that aren't shown are passed over: nobody means to
        // delete a comment they can't see.
        let marks_hidden = !self.comments_shown();
        match cmd {
            DeletePrevWord | DeleteNextWord => {
                let forward = cmd == DeleteNextWord;
                let from = if marks_hidden {
                    self.revision_edge(at, forward)
                } else {
                    at
                };
                return Some(if forward {
                    (from, story.next_word(from))
                } else {
                    (story.prev_word(from), from)
                });
            }
            Backspace => s = story.prev_char(s),
            _ => e = story.next_char(e),
        }
        // Text deleted with Track Changes stays where it was, struck
        // through or hidden. Step over it while tracking (it is deleted
        // already) or while it is hidden (the key would do nothing you can
        // see), so the key reaches text that is still there.
        let tracking = self.doc.props.track_changes;
        let deletions = tracking || !self.show_changes;
        while cmd == Backspace && s != story.start() && self.passed_over(s, e, deletions) {
            s = story.prev_char(s);
        }
        while cmd == DeleteForward && e != story.end() && self.passed_over(s, e, deletions) {
            e = story.next_char(e);
        }
        // Without tracking, that one character goes for good and the hidden
        // deletion beside it stays as it was. So does a hidden comment.
        if (deletions && !tracking) || marks_hidden {
            if cmd == Backspace {
                e = story.next_char(s);
            } else {
                s = story.prev_char(e);
            }
            if self.passed_over(s, e, deletions) {
                return None;
            }
        }
        Some((s, e))
    }

    /// Backspace, Delete and deleting a word.
    fn delete_command(&mut self, cmd: Cmd, _: bool, _: &mut Clipboard) -> Option<Effect> {
        use Cmd::*;
        match cmd {
            Backspace | DeleteForward
                if self.sel.inside.is_none() && self.on_list_mark(cmd == Backspace) =>
            {
                self.end_list_here();
            }
            Backspace | DeleteForward | DeletePrevWord | DeleteNextWord => {
                let (mut s, mut e) = self.sel.range();
                let own = self.sel.is_empty();
                let own = own.then(|| self.doc.range_inside(self.sel)).flatten();
                let tracking = self.doc.props.track_changes;
                if s == e {
                    let Some(range) = self.key_deletes(cmd, s) else {
                        return Some(Effect::None);
                    };
                    (s, e) = range;
                }
                // A key takes no more than what is in the field it is in.
                if let Some((start, end)) = own {
                    (s, e) = (s.max(start), e.min(end));
                    if s >= e {
                        return Some(Effect::None);
                    }
                }
                if self.sel.is_empty() {
                    // One key does not go over the mark of a note.
                    let back = matches!(cmd, Backspace | DeletePrevWord);
                    let pieces = self.doc.deletable(MAIN, s, e);
                    let near = pieces.into_iter().find(|piece| match back {
                        true => piece.1 == e,
                        false => piece.0 == s,
                    });
                    let Some(near) = near else {
                        return Some(Effect::None);
                    };
                    (s, e) = near;
                }
                // One key over a cell or table edge does nothing.
                if s == e || (self.sel.is_empty() && self.crosses_table(s, e)) {
                    return Some(Effect::None);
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
                self.editing.typing_chp = None;
                self.finish_edit(Selection::caret(at));
            }
            _ => return None,
        }
        Some(Effect::None)
    }

    /// Break the current paragraph at the insertion point, carrying a list
    /// mark, keeping an Outline heading's style, and auto-linking the word
    /// before.
    fn new_paragraph_break(&mut self) {
        if self.sel.is_empty() && self.doc.range_inside(self.sel).is_some() {
            self.status = Some(Refusal::PlainText.text().into());
            return;
        }
        if self.sel.is_empty() {
            self.autocorrect(self.sel.focus);
        }
        self.doc.begin_typing(self.sel);
        let at = self.delete_selection();
        let list_mark = self.list_mark_to_carry(at);
        let style = self.doc.main.paras[at.para].pap.style;
        let typing = self
            .editing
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
        if self.finish_edit(Selection::caret(at)) {
            self.auto_link(word_end);
        }
    }

    /// Keys that type something other than text: Return, breaks, Tab and
    /// the special characters.
    fn typing_command(&mut self, cmd: Cmd, _: bool, _: &mut Clipboard) -> Option<Effect> {
        use Cmd::*;
        let focus = self.sel.focus;
        match cmd {
            NewParagraph if self.on_row_mark() => {}
            // A table that begins the document has no line above it to put
            // the insertion point on, so Return at the start of its first
            // cell opens one, as it does in Word.
            NewParagraph
                if self.sel.is_empty()
                    && self.sel.focus == Position::new(0, 0)
                    && self.doc.main.paras[0].pap.in_table =>
            {
                self.doc.begin(Cmd::NewParagraph.title(), self.sel);
                let normal = self.doc.styles.get(0);
                let above = Fragment {
                    paras: vec![Paragraph::new(normal.pap.clone(), normal.chp)],
                    ends_with_mark: true,
                    ..Fragment::default()
                };
                self.doc.insert_fragment(MAIN, Position::new(0, 0), &above);
                self.editing.typing_chp = None;
                self.finish_edit(Selection::caret(Position::new(0, 0)));
            }
            NewParagraph if self.on_empty_list_item() => self.leave_list_item(),
            NewParagraph if self.on_empty_quote() => self.leave_quote_here(),
            NewParagraph if self.on_empty_frame() => self.leave_frame_here(),
            NewParagraph => self.new_paragraph_break(),
            LineBreak => self.type_special(chars::LINE_BREAK),
            // A break can't go inside a table cell: say so rather than
            // do nothing, or break only the line.
            PageBreak
            | ColumnBreak
            | SectionBreak
            | SectionBreakNextPage
            | SectionBreakContinuous
            | SectionBreakOddPage
            | SectionBreakEvenPage
                if self.doc.main.paras[focus.para].pap.in_table =>
            {
                self.status = Some(format!(
                    "A {} can't go inside a table.",
                    match cmd {
                        PageBreak => "page break",
                        ColumnBreak => "column break",
                        _ => "section break",
                    }
                ));
            }
            PageBreak | ColumnBreak => {
                // One step. At the end of a paragraph the break is followed
                // by an empty line on the next page, as a line break is, so
                // the insertion point lands on the new page and typing goes
                // there.
                let (name, ch) = if cmd == PageBreak {
                    (Cmd::PageBreak.title(), chars::PAGE_BREAK)
                } else {
                    (Cmd::ColumnBreak.title(), chars::COLUMN_BREAK)
                };
                self.doc.begin(name, self.sel);
                let at = self.delete_selection();
                let chp = self
                    .editing
                    .typing_chp
                    .unwrap_or_else(|| self.doc.main.paras[at.para].chp_at(at.offset));
                let end = self.doc.insert_text(MAIN, at, &ch.to_string(), chp);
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
                self.doc.begin(Cmd::SectionBreak.title(), self.sel);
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
            // Word starts a list from "1." or "*" with Tab as well as with
            // a space. Option-Tab (TabChar) types a plain tab.
            Tab => {
                let Some(at) = self.type_text_raw(&chars::TAB.to_string()) else {
                    return Some(Effect::None);
                };
                self.auto_link(at);
                self.auto_list(at);
            }
            TabChar => self.type_special(chars::TAB),
            PrevCell => {}
            NonbreakingSpace => self.type_special(chars::NONBREAKING_SPACE),
            OptionalHyphen => self.type_special(chars::OPTIONAL_HYPHEN),
            NonbreakingHyphen => self.type_special(chars::NONBREAKING_HYPHEN),
            _ => return None,
        }
        Some(Effect::None)
    }

    /// Select All, Undo, Redo, Repeat, the clipboard and Clear.
    fn edit_command(&mut self, cmd: Cmd, _: bool, clip: &mut Clipboard) -> Option<Effect> {
        use Cmd::*;
        match cmd {
            SelectAll => {
                let story = &self.doc.main;
                self.sel = Selection::new(story.start(), story.end());
                self.reset_blink();
            }
            Undo => {
                // A format chosen at the insertion point, with nothing
                // typed in it yet, is undone first.
                if self.caret_format_pending()
                    && let Some(before) = self.editing.caret_formats.pop()
                {
                    self.editing.typing_chp = before;
                    return Some(Effect::None);
                }
                self.editing.caret_formats.clear();
                self.note_refused_correction();
                if let Some(sel) = self.doc.undo() {
                    self.sel = sel;
                    self.editing.typing_chp = None;
                    // A count such as Replace All's no longer describes
                    // the text, so the status bar shows the counts again.
                    self.status = None;
                    self.reset_blink();
                }
            }
            Redo => {
                self.note_redone_correction();
                if let Some(sel) = self.doc.redo() {
                    self.sel = sel;
                    self.status = None;
                    self.reset_blink();
                }
            }
            Repeat => self.repeat_last(clip),
            Cut | Copy => {
                if self.sel.is_empty() {
                    return Some(Effect::None);
                }
                let (s, e) = self.sel.range();
                // Before anything is on the Clipboard.
                if cmd == Cut
                    && let Some(why) = self.doc.why_not_deleted(MAIN, s, e)
                {
                    self.status = Some(why.text().into());
                    return Some(Effect::None);
                }
                let block = self.copy_selection(clip);
                if cmd == Cut {
                    self.doc.begin(Cmd::Cut.title(), self.sel);
                    let at = match &block {
                        Some(b) => self.clear_cells(b),
                        None => self.delete_range(s, e),
                    };
                    self.finish_edit(Selection::caret(at));
                }
            }
            Paste => {
                clip.refresh();
                return Some(self.paste(clip));
            }
            PasteSpecial => {
                clip.refresh();
                return Some(Effect::Dialog(DialogId::PasteSpecial));
            }
            PasteText => {
                clip.refresh();
                self.paste_as(Form::Unformatted, clip);
            }
            Clear => {
                if !self.sel.is_empty() {
                    self.doc.begin(Cmd::Clear.title(), self.sel);
                    let at = self.delete_selection();
                    self.finish_edit(Selection::caret(at));
                }
            }
            _ => return None,
        }
        Some(Effect::None)
    }

    /// Paste what the clipboard holds, in cells if cells are selected.
    /// Rich text whose fonts are missing asks first, and may go on to
    /// Replace Missing Fonts.
    fn paste(&mut self, clip: &mut Clipboard) -> Effect {
        let Some(mut content) = clip.get() else {
            self.status = Some("The Clipboard is empty.".into());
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
                if !private.is_empty() && !confirm_private_paste(&private) {
                    return Effect::None;
                }
                let Some(dropped) = rich.resolve_missing_fonts(
                    &font_here,
                    |name| name.starts_with('.') || crate::font_names::is_installed(name),
                    |missing, font| {
                        choose_fonts = crate::questions::missing_fonts(missing, font)?;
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
        self.doc.begin(Cmd::Paste.title(), self.sel);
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
        let end = match content {
            Clip::Rich(rich) => {
                let at = self.delete_selection();
                let fragment = rich.prepare(&mut self.doc);
                self.doc.insert_fragment(MAIN, at, &fragment)
            }
            Clip::Plain(text) => self.paste_plain(&text),
            Clip::Picture(_) => self.delete_selection(),
        };
        self.finish_edit(Selection::caret(end));
        self.undo_if_too_large("paste");
        self.note_dropped_fonts(&dropped, &font_here);
        if choose_fonts {
            self.pasted_missing = warned;
            return Effect::ReplaceFonts;
        }
        Effect::None
    }

    /// The views, Markdown source, and showing paragraph marks.
    fn view_command(&mut self, cmd: Cmd, _: bool, _: &mut Clipboard) -> Option<Effect> {
        use Cmd::*;
        let effect = match cmd {
            NormalView | PageLayoutView | OutlineView if self.in_pane => Effect::MainView(cmd),
            NormalView | PageLayoutView | OutlineView => {
                self.set_view(cmd);
                Effect::None
            }
            ShowMarks => {
                self.show_marks = !self.show_marks;
                self.invalidate_layout();
                Effect::None
            }
            _ => return None,
        };
        Some(effect)
    }

    /// Outline view's commands. Most of them count only in Outline view.
    fn outline_command(&mut self, cmd: Cmd, _: bool, _: &mut Clipboard) -> Option<Effect> {
        use Cmd::*;
        match cmd {
            OutlinePrefix => self.outline_state.outline_prefix = true,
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
            ShowBodyText if self.outline => self.show_level(0),
            FirstLineOnly if self.outline => {
                self.outline_state.first_line_only = !self.outline_state.first_line_only;
                self.outline_state.outline_dirty = true;
            }
            ShowFormatting if self.outline => {
                self.outline_state.show_formatting = !self.outline_state.show_formatting;
                self.invalidate_layout();
            }
            _ => return None,
        }
        Some(Effect::None)
    }

    /// Tracked changes: showing, tracking, reviewing and resolving them.
    fn review_command(&mut self, cmd: Cmd, _: bool, _: &mut Clipboard) -> Option<Effect> {
        use Cmd::*;
        match cmd {
            ShowChanges => {
                self.show_markup(!self.show_changes, self.show_comments);
            }
            ShowComments => self.show_markup(self.show_changes, !self.show_comments),
            TrackChanges => self.toggle_tracking(),
            ReviewChanges => return Some(Effect::Dialog(DialogId::ReviewChanges)),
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
            _ => return None,
        }
        Some(Effect::None)
    }
}

/// Pasting text set in the Mac's private system fonts keeps them, so the
/// paste is faithful, but other systems do not have them. False cancels.
fn confirm_private_paste(names: &[String]) -> bool {
    let shown = names
        .iter()
        .take(10)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    crate::questions::ask(
        "The pasted text uses private system fonts.",
        &format!(
            "{shown}\n\nThese fonts belong to this Mac. They will not be available on other platforms, where the text will show in another font."
        ),
        "Paste",
    )
}
