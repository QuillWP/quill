//! Running a command, by family. Each family's function returns the
//! effect of a command it takes, or `None` for one that is not its own,
//! or that it takes only in some places, so the next family can try.

use crate::commands::Cmd;
use crate::docview::clipboard::{Clip, Clipboard};
use crate::docview::{DialogId, DocView, Effect, MAIN, Repeatable};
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
            Close => Effect::Close,
            Save => Effect::Save,
            SaveAs => Effect::SaveAs,
            SummaryInfo => Effect::Dialog(DialogId::SummaryInfo),
            CharacterDialog => Effect::Dialog(DialogId::Character),
            ParagraphDialog => Effect::Dialog(DialogId::Paragraph),
            SectionDialog => Effect::Dialog(DialogId::Section),
            PrintPreview => Effect::NativePreview,
            Print => Effect::Print,
            SavePdf => Effect::SavePdf,
            PageSetup => Effect::Dialog(DialogId::PageSetup),
            DocumentDialog => Effect::Dialog(DialogId::Document),
            BorderDialog => Effect::Dialog(DialogId::Border),
            BorderCells => Effect::Dialog(DialogId::BorderCells),
            InsertTable => Effect::Dialog(DialogId::InsertTable),
            TableCells => Effect::Dialog(DialogId::TableCells),
            TableLayout => Effect::Dialog(DialogId::TableLayout),
            ZoomIn => Effect::Zoom(1),
            LookUp => Effect::LookUp,
            ZoomOut => Effect::Zoom(-1),
            Zoom100 => Effect::Zoom(0),
            StyleDialog => Effect::Dialog(DialogId::Style),
            CharacterStylesDialog => Effect::Dialog(DialogId::CharacterStyles),
            Preferences => Effect::Dialog(DialogId::Preferences),
            DefaultFont => Effect::Dialog(DialogId::DefaultFont),
            Find => Effect::Dialog(DialogId::Find),
            Replace => Effect::Dialog(DialogId::Replace),
            GoTo => Effect::Dialog(DialogId::GoTo),
            Grep => Effect::Dialog(DialogId::Grep),
            RegexSearch => Effect::Dialog(DialogId::RegexSearch),
            Sed => Effect::Dialog(DialogId::Sed),
            WordCount => Effect::Dialog(DialogId::WordCount),
            ChangeCase if !self.sel.is_empty() => Effect::Dialog(DialogId::ChangeCase),
            Renumber => Effect::Dialog(DialogId::Renumber),
            ShowClipboard => Effect::Dialog(DialogId::ShowClipboard),
            FindAgain => Effect::FindAgain,
            FindPrevious => Effect::FindPrevious,
            SplitWindow => Effect::Split,
            InsertFootnote => Effect::Dialog(DialogId::Footnote),
            Hyperlink => Effect::Dialog(DialogId::Hyperlink),
            PictureProperties if self.selected_picture().is_some() => {
                Effect::Dialog(DialogId::Picture)
            }
            PictureMetadata if self.selected_picture().is_some() => {
                Effect::Dialog(DialogId::PictureMetadata)
            }
            PictureProperties | PictureMetadata => Effect::None,
            ReplaceFonts => Effect::ReplaceFonts,
            #[cfg(target_os = "macos")]
            Grammar => Effect::Dialog(DialogId::Grammar),
            Spelling => Effect::Dialog(DialogId::Spelling),
            PrintMerge => Effect::Dialog(DialogId::PrintMerge),
            PrintMergeHelper => {
                if crate::merge_dialogs::data_needs_picker(self) {
                    Effect::ChooseMergeData
                } else {
                    Effect::Dialog(DialogId::MergeHelper)
                }
            }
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
            ViewFootnotes => Effect::Pane(StoryId::Notes),
            InsertPageNumber => Effect::InsertField(chars::FIELD_PAGE),
            InsertPageCount => Effect::InsertField(chars::FIELD_PAGES),
            // In the annotations pane a second click would nest a new
            // annotation inside the one being read, so it does nothing.
            InsertAnnotation if self.captions => Effect::None,
            InsertAnnotation => {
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
            CropInPlace => self.crop_in_place(true),
            ResizeInPlace => self.crop_in_place(false),
            RemoveHyperlink => self.remove_links(),
            ConvertCitationToText => self.convert_citation_to_text(),
            ConvertCitationsToText => self.convert_all_citations(),
            UpdateBibliography => self.update_bibliography(),
            IndexEntry => self.insert_entry('i'),
            TocEntry => self.insert_entry('c'),
            InsertFrame => {
                // Frame the selected paragraphs where they are. The view
                // stays as it is: Normal view outlines a frame (see
                // `draw_frame`) so it can be seen there.
                self.format_paras("Insert Frame", |p| {
                    if p.frame.is_none() && !p.in_table {
                        p.frame = Some(quill_core::Frame::default());
                    }
                });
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
            RepaginateNow => self.invalidate_layout(),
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
            Uppercase => self.change_case(quill_core::tools::Case::Upper),
            Lowercase => self.change_case(quill_core::tools::Case::Lower),
            TitleCase => self.change_case(quill_core::tools::Case::Title),
            SentenceCase => self.change_case(quill_core::tools::Case::Sentence),
            ToggleCase => self.change_case(quill_core::tools::Case::Toggle),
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

    /// Backspace, Delete and deleting a word.
    fn delete_command(&mut self, cmd: Cmd, _: bool, _: &mut Clipboard) -> Option<Effect> {
        use Cmd::*;
        let story = &self.doc.main;
        match cmd {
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
                            return Some(Effect::None);
                        }
                    }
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
                self.doc.begin("New Paragraph", self.sel);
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
            NewParagraph => {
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
                self.finish_edit(Selection::caret(at));
                self.auto_link(word_end);
            }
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
                    ("Page Break", chars::PAGE_BREAK)
                } else {
                    ("Column Break", chars::COLUMN_BREAK)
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
            // Word starts a list from "1." or "*" with Tab as well as with
            // a space. Option-Tab (TabChar) types a plain tab.
            Tab => {
                let at = self.type_text_raw(&chars::TAB.to_string());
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
                if let Some(sel) = self.doc.undo() {
                    self.sel = sel;
                    self.editing.typing_chp = None;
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
                    return Some(Effect::None);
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
            Paste => return Some(self.paste(clip)),
            PasteSpecial => return Some(Effect::Dialog(DialogId::PasteSpecial)),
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
            _ => return None,
        }
        Some(Effect::None)
    }

    /// Paste what the clipboard holds, in cells if cells are selected.
    /// Rich text whose fonts are missing asks first, and may go on to
    /// Replace Missing Fonts.
    fn paste(&mut self, clip: &mut Clipboard) -> Effect {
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
                if !private.is_empty() && !crate::replace_fonts::confirm_private_paste(&private) {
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
            MarkdownSource => Effect::MarkdownSource,
            MarkdownWysiwyg => Effect::MarkdownWysiwyg,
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
            ShowAllHeadings if self.outline => self.show_level(9),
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
                self.show_changes = !self.show_changes;
                self.invalidate_layout();
            }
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
