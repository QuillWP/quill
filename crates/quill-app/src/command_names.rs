//! Every command's names, in one place: the label its menu item shows,
//! the full name a tooltip, the shortcut list and command search show, and
//! the caption under its ribbon button. Menus, the ribbon and tooltips all
//! read them from here, so a command is called the same thing everywhere,
//! and a translation would have one table to change.
//!
//! The names are Word's where Word has the command, since that is what
//! people coming to Quill know.

use crate::commands::Cmd;

impl Cmd {
    /// The label of the command's menu item. A command whose menu sits under
    /// a heading that says the rest (Insert > Row Above) is named for that
    /// place; `full_name` names it on its own. A command that opens a dialog
    /// ends in "…".
    // A table: one exhaustive match, so a command added without a name does
    // not compile. Splitting it would scatter the table and lose that check.
    #[allow(clippy::too_many_lines)]
    pub fn name(self) -> &'static str {
        use Cmd::*;
        match self {
            New => "New",
            Open => "Open…",
            OpenAsTemplate => "Open as Template…",
            Close => "Close",
            Save => "Save",
            SaveAs => "Save As…",
            SummaryInfo => "Properties…",
            PrintPreview => "Print Preview…",
            PageSetup => "Page Setup…",
            Print => "Print…",
            SavePdf => "Save as PDF…",
            CharacterDialog => "Character…",
            ParagraphDialog => "Paragraph…",
            SectionDialog => "Section…",
            ColumnsDialog => "Columns…",
            PageBordersDialog => "Page Borders…",
            DocumentDialog => "Document Setup…",
            BorderDialog => "Borders and Shading…",
            BorderCells => "Borders and Shading…",
            InsertTable => "Table…",
            TableProperties => "Table Properties…",
            TableLayout => "Table Layout…",
            SelectTable => "Select Table",
            InsertRowAbove => "Row Above",
            InsertRowBelow => "Row Below",
            InsertColumnLeft => "Column Left",
            InsertColumnRight => "Column Right",
            InsertCellBefore => "Cell Before",
            InsertCellAfter => "Cell After",
            DeleteRows => "Row",
            DeleteColumns => "Column",
            DeleteCells => "Cell",
            MergeCells => "Merge Cells",
            SplitCell => "Split Cell",
            ReplaceFonts => "Replace Missing Fonts…",
            ConvertToTable => "Convert to Table",
            UpdateToc => "Update Table of Contents",
            MakeTocEditable => "Make Editable",
            StyleDialog => "Stylesheet…",
            Preferences => "Settings…",
            Quit => "Quit",
            Undo => "Undo",
            Redo => "Redo",
            Repeat => "Repeat",
            Cut => "Cut",
            Copy => "Copy",
            Paste => "Paste",
            PasteText => "Paste as Text",
            PasteSpecial => "Paste Special…",
            Clear => "Clear",
            SelectAll => "Select All",
            Find => "Find…",
            Replace => "Replace…",
            FindAgain => "Find Again",
            FindPrevious => "Find Previous",
            GoTo => "Go To…",
            Grep => "Grep…",
            RegexSearch => "Regex Search…",
            Sed => "Sed…",
            GoBack => "Go Back",
            SplitWindow => "Split Window",
            NewWindow => "New Window",
            ShowClipboard => "Show Clipboard",
            InsertDate => "Date",
            InsertTime => "Time",
            InsertPageNumber => "Page Number",
            InsertPageCount => "Page Count",
            Bullet => "Bullets",
            NumberedList => "Numbering",
            ListToNumbered => "Change to Numbered List",
            ListToBulleted => "Change to Bulleted List",
            RestartNumbering => "Restart Numbering",
            ContinueNumbering => "Continue Numbering",
            SetNumberingValue => "Set Numbering Value…",
            BulletsAndNumbering => "Bullets and Numbering…",
            InsertPicture => "Picture…",
            InsertFrame => "Frame",
            DropCap => "Drop Cap…",
            FrameDialog => "Frame…",
            TrackChanges => "Track Changes",
            ReviewChanges => "Review Changes…",
            AcceptChange => "Accept Change",
            RejectChange => "Reject Change",
            NextChange => "Next Change",
            PreviousChange => "Previous Change",
            AcceptAllChanges => "Accept All Changes",
            RejectAllChanges => "Reject All Changes",
            ChangeCase => "Change Case…",
            CycleCase => "Cycle Case",
            Sort => "Sort",
            SortDescending => "Sort Descending",
            Calculate => "Calculate",
            ZoomIn => "Zoom In",
            ZoomOut => "Zoom Out",
            Zoom100 => "Zoom 100%",
            ZoomFillHorizontal => "Fill Horizontally",
            ZoomFillVertical => "Fill Vertically",
            Renumber => "Renumber…",
            ShowMarks => "Show/Hide ¶",
            ShowChanges => "Show Changes",
            // Also the palette's title.
            ShowStylesheets => "Stylesheets",
            NormalView => "Normal",
            PageLayoutView => "Page Layout",
            OutlineView => "Outline",
            PromoteHeading => "Promote Heading",
            DemoteHeading => "Demote Heading",
            MakeBodyText => "Make Body Text",
            MoveHeadingUp => "Move Heading Up",
            MoveHeadingDown => "Move Heading Down",
            ExpandSubtext => "Expand Subtext",
            CollapseSubtext => "Collapse Subtext",
            ShowHeading1 => "Show Heading 1",
            ShowHeading2 => "Show Heading 2",
            ShowHeading3 => "Show Heading 3",
            ShowHeading4 => "Show Heading 4",
            ShowHeading5 => "Show Heading 5",
            ShowHeading6 => "Show Heading 6",
            ShowHeading7 => "Show Heading 7",
            ShowHeading8 => "Show Heading 8",
            ShowHeading9 => "Show Heading 9",
            ShowBodyText => "Show Body Text",
            FirstLineOnly => "Show First Line Only",
            ShowFormatting => "Show Formatting",
            OutlinePrefix => "Outline Command Prefix",
            Bold => "Bold",
            Italic => "Italic",
            Underline => "Underline",
            WordUnderline => "Word Underline",
            DoubleUnderline => "Double Underline",
            DottedUnderline => "Dotted Underline",
            Strikethru => "Strikethrough",
            SmallCaps => "Small Caps",
            AllCaps => "All Caps",
            Hidden => "Hidden Text",
            Superscript => "Superscript",
            Subscript => "Subscript",
            FontSizeUp => "Increase Font Size",
            FontSizeDown => "Decrease Font Size",
            LargerFontSize => "Larger Font Size",
            SmallerFontSize => "Smaller Font Size",
            AlignLeft => "Align Left",
            AlignCenter => "Center",
            AlignRight => "Align Right",
            Justify => "Justify",
            DoubleSpace => "Line Spacing: Double",
            SpaceBefore12 => "Space Before ¶: 12 points",
            NormalParagraph => "Normal Paragraph",
            ApplyNormalStyle => "Apply Normal Style",
            Header => "Header",
            Footer => "Footer",
            ApplyHeading1 => "Apply Heading 1",
            ApplyHeading2 => "Apply Heading 2",
            ApplyHeading3 => "Apply Heading 3",
            RevertToStyle => "Revert to Style",
            ClearFormatting => "Clear Formatting",
            HangingIndent => "Hanging Indent",
            Nest => "Increase Indent",
            Unnest => "Decrease Indent",
            Left => "Move to Previous Character",
            Right => "Move to Next Character",
            Up => "Move to Previous Line",
            Down => "Move to Next Line",
            WordLeft => "Move to Previous Word",
            WordRight => "Move to Next Word",
            ParaUp => "Move to Previous Paragraph",
            ParaDown => "Move to Next Paragraph",
            LineStart => "Move to Start of Line",
            LineEnd => "Move to End of Line",
            DocStart => "Move to Start of Document",
            DocEnd => "Move to End of Document",
            PageUp => "Scroll Screen Up",
            PageDown => "Scroll Screen Down",
            Backspace => "Backspace",
            DeleteForward => "Delete Forward",
            DeletePrevWord => "Delete Previous Word",
            DeleteNextWord => "Delete Next Word",
            NewParagraph => "New Paragraph",
            LineBreak => "Line Break",
            PageBreak => "Page Break",
            ColumnBreak => "Column Break",
            SectionBreak => "Section Break",
            SectionBreakNextPage => "Section Break (Next Page)",
            SectionBreakContinuous => "Section Break (Continuous)",
            SectionBreakOddPage => "Section Break (Odd Page)",
            SectionBreakEvenPage => "Section Break (Even Page)",
            ChangeBreakNextPage => "Next Page",
            ChangeBreakContinuous => "Continuous",
            ChangeBreakOddPage => "Odd Page",
            ChangeBreakEvenPage => "Even Page",
            InsertFootnote => "Footnote…",
            PictureProperties => "Picture…",
            PictureMetadata => "Picture Metadata…",
            CropInPlace => "Crop in Place",
            ResizeInPlace => "Resize in Place",
            Hyperlink => "Hyperlink…",
            RemoveHyperlink => "Remove Link",
            InsertAnnotation => "New Comment",
            ReplyToAnnotation => "Reply to Comment",
            ResolveAnnotation => "Resolve Comment",
            DeleteAnnotation => "Delete Comment",
            PrintMerge => "Mail Merge…",
            PrintMergeHelper => "Mail Merge Helper…",
            ViewAnnotations => "Comments",
            Spelling => "Spelling…",
            Grammar => "Check Grammar…",
            Hyphenation => "Hyphenation…",
            // On the Mac it opens the system's Look Up panel, not a dialog.
            Thesaurus => "Thesaurus…",
            LookUp => "Look Up",
            InsertToc => "Table of Contents…",
            InsertIndex => "Index…",
            InsertCitation => "Citation…",
            EditCitationSource => "Edit Source…",
            ConvertCitationToText => "Convert Citation to Text",
            ConvertCitationsToText => "Convert Citations to Text",
            ManageSources => "Manage Sources…",
            InsertBibliography => "Bibliography…",
            UpdateBibliography => "Update Bibliography",
            IndexEntry => "Index Entry",
            TocEntry => "Table of Contents Entry",
            ViewFootnotes => "Footnotes",
            Tab => "Insert Tab",
            PrevCell => "Previous Cell",
            TabChar => "Tab Character",
            NonbreakingSpace => "Nonbreaking Space",
            OptionalHyphen => "Optional Hyphen",
            NonbreakingHyphen => "Nonbreaking Hyphen",
            Help => "Help",
        }
    }

    /// `name` without the "…": the title of the dialog the command opens, and
    /// what Undo calls the change it makes.
    pub fn title(self) -> &'static str {
        self.name().trim_end_matches('…')
    }

    /// The command named on its own, for a tooltip, the shortcut list or a
    /// command search: its menu label without "…", unless that label needs
    /// its menu to make sense.
    pub fn full_name(self) -> &'static str {
        use Cmd::*;
        match self {
            NormalView => "Normal View",
            Header => "Edit Header",
            Footer => "Edit Footer",
            PageLayoutView => "Page Layout View",
            OutlineView => "Outline View",
            InsertTable => "Insert Table",
            InsertPicture => "Insert Picture",
            InsertFrame => "Insert Frame",
            InsertDate => "Insert Date",
            InsertTime => "Insert Time",
            InsertPageNumber => "Insert Page Number",
            InsertPageCount => "Insert Page Count",
            InsertFootnote => "Insert Footnote",
            InsertToc => "Insert Table of Contents",
            InsertIndex => "Insert Index",
            InsertCitation => "Insert Citation",
            InsertBibliography => "Insert Bibliography",
            NonbreakingSpace => "Insert Nonbreaking Space",
            NonbreakingHyphen => "Insert Nonbreaking Hyphen",
            OptionalHyphen => "Insert Optional Hyphen",
            InsertRowAbove => "Insert Row Above",
            InsertRowBelow => "Insert Row Below",
            InsertColumnLeft => "Insert Column Left",
            InsertColumnRight => "Insert Column Right",
            InsertCellBefore => "Insert Cell Before",
            InsertCellAfter => "Insert Cell After",
            DeleteRows => "Delete Rows",
            DeleteColumns => "Delete Columns",
            DeleteCells => "Delete Cells",
            MakeTocEditable => "Make Table of Contents Editable",
            ViewFootnotes => "View Footnotes",
            ViewAnnotations => "View Comments",
            PictureProperties => "Picture Properties",
            other => other.title(),
        }
    }

    /// The caption under the command's ribbon button: short, since the
    /// tooltip gives `full_name`.
    pub fn caption(self) -> &'static str {
        use Cmd::*;
        match self {
            ParagraphDialog => "Paragraph",
            ColumnsDialog => "More Columns",
            BorderDialog => "Borders",
            DocumentDialog => "Document",
            ReviewChanges => "Review",
            AcceptChange => "Accept",
            RejectChange => "Reject",
            ReplyToAnnotation => "Reply",
            ViewAnnotations => "Comments",
            ResolveAnnotation => "Resolve",
            InsertAnnotation => "Comment",
            InsertCitation => "Add Citation",
            ManageSources => "Sources",
            UpdateBibliography | UpdateToc => "Update",
            TocEntry => "Add Entry",
            IndexEntry => "Mark Entry",
            InsertIndex => "Build Index",
            ShowMarks => "Marks",
            Zoom100 => "100%",
            SplitWindow => "Split",
            PictureProperties => "Properties",
            PictureMetadata => "Metadata",
            CropInPlace => "Crop",
            ResizeInPlace => "Resize",
            InsertTable => "Table",
            SelectTable => "Select",
            TableProperties => "Properties",
            InsertRowAbove => "Insert Above",
            InsertRowBelow => "Insert Below",
            InsertColumnLeft => "Insert Left",
            InsertColumnRight => "Insert Right",
            DeleteRows => "Delete Rows",
            DeleteColumns => "Delete Columns",
            BorderCells => "Borders",
            PrintMergeHelper => "Merge Helper",
            PasteText => "Paste Text",
            InsertPicture => "Picture",
            Thesaurus => "Thesaurus",
            other => other.title(),
        }
    }

    /// The menu label of a command that has an editing form, for an item
    /// shown on what the command would edit (a link, a citation).
    pub fn edit_name(self) -> Option<&'static str> {
        match self {
            Cmd::Hyperlink => Some("Edit Hyperlink…"),
            Cmd::InsertCitation => Some("Edit Citation…"),
            _ => None,
        }
    }

    /// `edit_name` without the "…", for the dialog's title and for Undo.
    pub fn edit_title(self) -> &'static str {
        self.edit_name()
            .unwrap_or(self.name())
            .trim_end_matches('…')
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn every_command_has_its_own_full_name() {
        // Two commands do one job from different places: Borders and
        // Shading on a paragraph and on table cells.
        let shared = [Cmd::BorderDialog, Cmd::BorderCells];
        let mut seen: HashMap<&str, Cmd> = HashMap::new();
        for &cmd in crate::commands::ALL {
            let name = cmd.full_name();
            assert!(!name.is_empty() && !name.ends_with('…'), "{cmd:?}");
            if let Some(other) = seen.insert(name, cmd) {
                assert!(
                    shared.contains(&cmd) && shared.contains(&other),
                    "{cmd:?} and {other:?} are both called {name}"
                );
            }
        }
    }

    #[test]
    fn undo_calls_a_list_command_what_its_menu_does() {
        use crate::docview::{Clipboard, DocView};
        let mut clip = Clipboard::without_system();
        for cmd in [Cmd::Bullet, Cmd::NumberedList] {
            let mut view = DocView::new(quill_core::Document::new(), "t".into());
            view.exec(cmd, false, &mut clip);
            assert_eq!(view.undo_label(), format!("Undo {}", cmd.name()));
        }
        assert_eq!(Cmd::Hyperlink.title(), "Hyperlink");
        assert_eq!(Cmd::Hyperlink.edit_title(), "Edit Hyperlink");
    }

    #[test]
    fn names_use_words_people_know_from_word() {
        assert_eq!(Cmd::Strikethru.name(), "Strikethrough");
        assert_eq!(Cmd::Nest.full_name(), "Increase Indent");
        assert_eq!(Cmd::Unnest.full_name(), "Decrease Indent");
        assert_eq!(Cmd::ZoomFillHorizontal.name(), "Fill Horizontally");
        assert_eq!(Cmd::ZoomFillVertical.name(), "Fill Vertically");
        assert_eq!(Cmd::PrintMerge.name(), "Mail Merge…");
        assert_eq!(Cmd::SummaryInfo.name(), "Properties…");
        // A submenu item's label leans on its menu; its full name does not.
        assert_eq!(Cmd::InsertRowAbove.name(), "Row Above");
        assert_eq!(Cmd::InsertRowAbove.full_name(), "Insert Row Above");
    }
}
