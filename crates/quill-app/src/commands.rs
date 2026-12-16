//! Commands and the original's default key bindings.
//!
//! Names match the original's own command names, so the menus and the keymap
//! talk about the same things.

use winit::keyboard::{Key, ModifiersState, NamedKey};

/// Defines `Cmd` and `ALL` together so the list of every command can never
/// miss one.
macro_rules! commands {
    ($($(#[$attr:meta])* $name:ident,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Cmd {
            $($(#[$attr])* $name,)*
        }

        /// Every command, for scripting and the toolbar customizer.
        #[allow(unused_doc_comments, reason = "The enum documents each command; the list needs its cfg attributes.")]
        pub const ALL: &[Cmd] = &[$($(#[$attr])* Cmd::$name,)*];
    };
}

commands! {
    // File
    New,
    Open,
    OpenAsTemplate,
    Close,
    Save,
    SaveAs,
    SummaryInfo,
    PrintPreview,
    PageSetup,
    Print,
    SavePdf,
    Quit,
    // Edit
    Undo,
    Redo,
    Repeat,
    Cut,
    Copy,
    Paste,
    PasteSpecial,
    Clear,
    SelectAll,
    Find,
    Replace,
    FindAgain,
    FindPrevious,
    GoTo,
    Grep,
    RegexSearch,
    Sed,
    GoBack,
    // View
    ShowMarks,
    ShowChanges,
    NormalView,
    PageLayoutView,
    OutlineView,
    MarkdownSource,
    MarkdownWysiwyg,
    PromoteHeading,
    DemoteHeading,
    MakeBodyText,
    MoveHeadingUp,
    MoveHeadingDown,
    ExpandSubtext,
    CollapseSubtext,
    ShowHeading1,
    ShowHeading2,
    ShowHeading3,
    ShowHeading4,
    ShowHeading5,
    ShowHeading6,
    ShowHeading7,
    ShowHeading8,
    ShowHeading9,
    ShowAllHeadings,
    ShowBodyText,
    FirstLineOnly,
    ShowFormatting,
    OutlinePrefix,
    SplitWindow,
    NewWindow,
    ShowClipboard,
    // Insert
    InsertDate,
    InsertTime,
    /// The page number and page count fields: in a header or footer they
    /// go at the insertion point; from the text they open the footer.
    InsertPageNumber,
    InsertPageCount,
    Bullet,
    /// Insert > Numbered List.
    NumberedList,
    /// Right-click on a list: make it numbered, or bulleted.
    ListToNumbered,
    ListToBulleted,
    RestartNumbering,
    ContinueNumbering,
    SetNumberingValue,
    BulletsAndNumbering,
    InsertPicture,
    InsertFrame,
    DropCap,
    FrameDialog,
    // Tools
    WordCount,
    TrackChanges,
    ReviewChanges,
    AcceptChange,
    RejectChange,
    NextChange,
    PreviousChange,
    AcceptAllChanges,
    RejectAllChanges,
    ChangeCase,
    Uppercase,
    Lowercase,
    TitleCase,
    SentenceCase,
    ToggleCase,
    CycleCase,
    Sort,
    SortDescending,
    Calculate,
    ZoomIn,
    ZoomOut,
    Zoom100,
    ZoomFitWidth,
    Renumber,
    RepaginateNow,
    // Dialogs
    CharacterDialog,
    ParagraphDialog,
    SectionDialog,
    ColumnsDialog,
    PageBordersDialog,
    DocumentDialog,
    BorderDialog,
    /// Borders and shading for the cell the insertion point is in (the
    /// cell right-click menu).
    BorderCells,
    InsertTable,
    TableProperties,
    TableLayout,
    SelectTable,
    InsertRowAbove,
    InsertRowBelow,
    InsertColumnLeft,
    InsertColumnRight,
    InsertCellBefore,
    InsertCellAfter,
    DeleteRows,
    DeleteColumns,
    DeleteCells,
    MergeCells,
    SplitCell,
    ReplaceFonts,
    ConvertToTable,
    UpdateToc,
    MakeTocEditable,
    StyleDialog,
    CharacterStylesDialog,
    Preferences,
    DefaultFont,
    // Character formatting
    Bold,
    Italic,
    Underline,
    WordUnderline,
    DoubleUnderline,
    DottedUnderline,
    Strikethru,
    SmallCaps,
    AllCaps,
    Hidden,
    Superscript,
    Subscript,
    PlainText,
    FontSizeUp,
    FontSizeDown,
    LargerFontSize,
    SmallerFontSize,
    // Paragraph formatting
    AlignLeft,
    AlignCenter,
    AlignRight,
    Justify,
    DoubleSpace,
    SpaceBefore12,
    NormalParagraph,
    RevertToStyle,
    ClearFormatting,
    FirstLineIndent,
    HangingIndent,
    Nest,
    Unnest,
    // Movement (extend with Shift)
    Left,
    Right,
    Up,
    Down,
    WordLeft,
    WordRight,
    ParaUp,
    ParaDown,
    LineStart,
    LineEnd,
    DocStart,
    DocEnd,
    PageUp,
    PageDown,
    // Typing
    Backspace,
    DeleteForward,
    DeletePrevWord,
    DeleteNextWord,
    NewParagraph,
    LineBreak,
    PageBreak,
    ColumnBreak,
    SectionBreak,
    SectionBreakNextPage,
    SectionBreakContinuous,
    SectionBreakOddPage,
    SectionBreakEvenPage,
    /// Right-click on a section break: change the kind it makes.
    ChangeBreakNextPage,
    ChangeBreakContinuous,
    ChangeBreakOddPage,
    ChangeBreakEvenPage,
    InsertFootnote,
    ViewFootnotes,
    /// Format > Picture…: the selected picture's size and crop.
    PictureProperties,
    PictureMetadata,
    /// Right-click on a picture: its handles crop, without Control.
    CropInPlace,
    /// Right-click on a picture: its handles scale again.
    ResizeInPlace,
    /// Edit > Hyperlink…: make or edit a link.
    Hyperlink,
    /// Take the link off the text the cursor is in or the selection holds.
    RemoveHyperlink,
    InsertAnnotation,
    ReplyToAnnotation,
    ResolveAnnotation,
    DeleteAnnotation,
    ViewAnnotations,
    PrintMerge,
    PrintMergeHelper,
    Spelling,
    #[cfg(target_os = "macos")]
    Grammar,
    Hyphenation,
    Thesaurus,
    LookUp,
    InsertToc,
    InsertIndex,
    InsertCitation,
    EditCitationSource,
    ConvertCitationToText,
    ConvertCitationsToText,
    ManageSources,
    InsertBibliography,
    UpdateBibliography,
    IndexEntry,
    TocEntry,
    Tab,
    /// Shift+Tab: the previous table cell.
    PrevCell,
    /// Option+Tab: a tab character, even in a table.
    TabChar,
    NonbreakingSpace,
    OptionalHyphen,
    NonbreakingHyphen,
    /// Paste using only text and the insertion point's formatting.
    PasteText,
}

impl Cmd {
    /// Whether the command changes formatting: the Format, Font and style
    /// commands and the dialogs they open. Markdown source is plain text in
    /// one font, so these do nothing there.
    pub fn changes_format(self) -> bool {
        use Cmd::*;
        matches!(
            self,
            CharacterDialog
                | ParagraphDialog
                | SectionDialog
                | ColumnsDialog
                | PageBordersDialog
                | DocumentDialog
                | BorderDialog
                | BorderCells
                | TableProperties
                | TableLayout
                | InsertRowAbove
                | InsertRowBelow
                | InsertColumnLeft
                | InsertColumnRight
                | InsertCellBefore
                | InsertCellAfter
                | DeleteRows
                | DeleteColumns
                | DeleteCells
                | MergeCells
                | SplitCell
                | ReplaceFonts
                | FrameDialog
                | PictureProperties
                | PictureMetadata
                | DropCap
                | StyleDialog
                | CharacterStylesDialog
                | Bold
                | Italic
                | Underline
                | WordUnderline
                | DoubleUnderline
                | DottedUnderline
                | Strikethru
                | SmallCaps
                | AllCaps
                | Hidden
                | Superscript
                | Subscript
                | PlainText
                | FontSizeUp
                | FontSizeDown
                | LargerFontSize
                | SmallerFontSize
                | AlignLeft
                | AlignCenter
                | AlignRight
                | Justify
                | DoubleSpace
                | SpaceBefore12
                | NormalParagraph
                | RevertToStyle
                | ClearFormatting
                | FirstLineIndent
                | HangingIndent
                | Nest
                | Unnest
        )
    }

    /// The command's name as the original lists it.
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
            SummaryInfo => "Summary Info…",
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
            InsertRowAbove => "Insert Row Above",
            InsertRowBelow => "Insert Row Below",
            InsertColumnLeft => "Insert Column Left",
            InsertColumnRight => "Insert Column Right",
            InsertCellBefore => "Insert Cell Before",
            InsertCellAfter => "Insert Cell After",
            DeleteRows => "Delete Rows",
            DeleteColumns => "Delete Columns",
            DeleteCells => "Delete Cells",
            MergeCells => "Merge Cells",
            SplitCell => "Split Cell",
            ReplaceFonts => "Replace Missing Fonts…",
            ConvertToTable => "Convert to Table",
            UpdateToc => "Update Table of Contents",
            MakeTocEditable => "Make Table of Contents Editable",
            StyleDialog => "Stylesheet…",
            CharacterStylesDialog => "Character Styles…",
            DefaultFont => "Default Font…",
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
            Bullet => "Bullet",
            NumberedList => "Numbered List",
            ListToNumbered => "Change to Numbered List",
            ListToBulleted => "Change to Bulleted List",
            RestartNumbering => "Restart Numbering",
            ContinueNumbering => "Continue Numbering",
            SetNumberingValue => "Set Numbering Value…",
            BulletsAndNumbering => "Bullets and Numbering…",
            InsertPicture => "Picture…",
            InsertFrame => "Insert Frame",
            DropCap => "Drop Cap…",
            FrameDialog => "Frame…",
            WordCount => "Word Count…",
            TrackChanges => "Track Changes",
            ReviewChanges => "Review Changes…",
            AcceptChange => "Accept Change",
            RejectChange => "Reject Change",
            NextChange => "Next Change",
            PreviousChange => "Previous Change",
            AcceptAllChanges => "Accept All Changes",
            RejectAllChanges => "Reject All Changes",
            ChangeCase => "Change Case…",
            Uppercase => "Uppercase",
            Lowercase => "Lowercase",
            TitleCase => "Title Case",
            SentenceCase => "Sentence Case",
            CycleCase => "Cycle Case",
            ToggleCase => "Toggle Case",
            Sort => "Sort",
            SortDescending => "Sort Descending",
            Calculate => "Calculate",
            ZoomIn => "Zoom In",
            ZoomOut => "Zoom Out",
            Zoom100 => "Zoom 100%",
            ZoomFitWidth => "Fit Width",
            Renumber => "Renumber…",
            RepaginateNow => "Repaginate Now",
            ShowMarks => "Show/Hide ¶",
            ShowChanges => "Show Changes",
            NormalView => "Normal",
            PageLayoutView => "Page Layout",
            OutlineView => "Outline",
            MarkdownSource => "Source",
            MarkdownWysiwyg => "WYSIWYG",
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
            ShowAllHeadings => "Show All Headings",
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
            Strikethru => "Strikethru",
            SmallCaps => "Small Caps",
            AllCaps => "All Caps",
            Hidden => "Hidden Text",
            Superscript => "Superscript 3 pt",
            Subscript => "Subscript 2 pt",
            PlainText => "Plain Text",
            FontSizeUp => "Up",
            FontSizeDown => "Down",
            LargerFontSize => "Larger Font Size",
            SmallerFontSize => "Smaller Font Size",
            AlignLeft => "Left",
            AlignCenter => "Centered",
            AlignRight => "Right",
            Justify => "Justified",
            DoubleSpace => "Line Spacing: Double",
            SpaceBefore12 => "Space Before ¶: 12 points",
            NormalParagraph => "Normal Paragraph",
            RevertToStyle => "Revert to Style",
            ClearFormatting => "Clear Formatting",
            FirstLineIndent => "First Line Indent",
            HangingIndent => "Hanging Indent",
            Nest => "Nest Paragraph",
            Unnest => "Unnest Paragraph",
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
            InsertAnnotation => "Comment",
            ReplyToAnnotation => "Reply to Comment",
            ResolveAnnotation => "Resolve Comment",
            DeleteAnnotation => "Delete Comment",
            PrintMerge => "Print Merge…",
            PrintMergeHelper => "Print Merge Helper…",
            ViewAnnotations => "Comments",
            Spelling => "Spelling…",
            #[cfg(target_os = "macos")]
            Grammar => "Check Grammar…",
            Hyphenation => "Hyphenation…",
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
            NonbreakingSpace => "Insert Nonbreaking Space",
            OptionalHyphen => "Insert Optional Hyphen",
            NonbreakingHyphen => "Insert Nonbreaking Hyphen",
        }
    }

    /// Movement commands extend the selection when Shift is held.
    pub fn is_movement(self) -> bool {
        use Cmd::*;
        matches!(
            self,
            Left | Right
                | Up
                | Down
                | WordLeft
                | WordRight
                | ParaUp
                | ParaDown
                | LineStart
                | LineEnd
                | DocStart
                | DocEnd
        )
    }
}

/// Modifier keys in Mac terms. On Windows and Linux, Control plays the
/// part of Command.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Mods {
    pub cmd: bool,
    pub shift: bool,
    pub opt: bool,
    pub ctrl: bool,
}

impl Mods {
    pub fn from_winit(m: ModifiersState) -> Mods {
        if cfg!(target_os = "macos") {
            Mods {
                cmd: m.super_key(),
                shift: m.shift_key(),
                opt: m.alt_key(),
                ctrl: m.control_key(),
            }
        } else {
            Mods {
                cmd: m.control_key(),
                shift: m.shift_key(),
                opt: m.alt_key(),
                ctrl: false,
            }
        }
    }
}

/// A key as the keymap sees it: a named key or a lower-case character.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum K {
    Ch(char),
    Named(NamedKey),
}

#[cfg(target_os = "macos")]
fn mac_control_shortcut(key: K, mods: Mods) -> Option<Cmd> {
    use Cmd::*;
    match (key, mods.cmd, mods.shift, mods.opt) {
        (K::Ch('d'), true, false, false) => Some(LookUp),
        (K::Ch('-'), true, false, false) => Some(NonbreakingHyphen),
        (K::Ch('/'), true, false, false) => Some(Strikethru),
        (K::Ch('p'), true, false, false) => Some(NormalParagraph),
        (K::Ch('t'), true, false, false) => Some(StyleDialog),
        _ => None,
    }
}

/// Find the command bound to a key press. Shift is part of the binding for
/// non-movement commands; for movement it means "extend".
pub fn lookup(key: &Key, physical_char: Option<char>, mods: Mods) -> Option<Cmd> {
    use Cmd::*;
    use NamedKey as N;
    let k = match key {
        Key::Named(n) => K::Named(*n),
        Key::Character(s) => {
            // With Command held, use the unshifted key so ⌘⇧> works the
            // same as ⌘⇧. regardless of keyboard layout quirks.
            let c = physical_char.or_else(|| s.chars().next())?;
            K::Ch(c.to_ascii_lowercase())
        }
        _ => return None,
    };
    let (cmd, shift, opt) = (mods.cmd, mods.shift, mods.opt);
    #[cfg(target_os = "macos")]
    if mods.ctrl {
        return mac_control_shortcut(k, mods);
    }
    const MAC: bool = cfg!(target_os = "macos");
    const WINDOWS: bool = cfg!(target_os = "windows");
    let found = match (k, cmd, shift, opt) {
        // Movement: Shift is ignored here and extends instead.
        (K::Named(N::ArrowLeft), false, _, false) => Left,
        (K::Named(N::ArrowRight), false, _, false) => Right,
        (K::Named(N::ArrowUp), false, _, false) => Up,
        (K::Named(N::ArrowDown), false, _, false) => Down,
        // Decided 2026-10-27 (Lucas): ⌘←/→ move by word, as in the original, and
        // ⌘⇧←/→ go to the start or end of the line (selecting, as Shift always
        // extends). This differs from other Mac apps on purpose; do not change it.
        (K::Named(N::ArrowLeft), true, true, false) if !WINDOWS => LineStart,
        (K::Named(N::ArrowRight), true, true, false) if !WINDOWS => LineEnd,
        // The original moves by word with ⌘; Option and (off the Mac) Control do
        // the same, as modern systems expect.
        (K::Named(N::ArrowLeft), true, _, false) | (K::Named(N::ArrowLeft), false, _, true) => {
            WordLeft
        }
        (K::Named(N::ArrowRight), true, _, false) | (K::Named(N::ArrowRight), false, _, true) => {
            WordRight
        }
        // Preserve the same deliberate Command-arrow behavior vertically:
        // Command-Up/Down move by paragraph, and Shift extends the selection.
        (K::Named(N::ArrowUp), true, _, _) | (K::Named(N::ArrowUp), false, _, true) => ParaUp,
        (K::Named(N::ArrowDown), true, _, _) | (K::Named(N::ArrowDown), false, _, true) => ParaDown,
        (K::Named(N::Home), false, _, _) => LineStart,
        (K::Named(N::End), false, _, _) => LineEnd,
        (K::Named(N::Home), true, _, _) => DocStart,
        (K::Named(N::End), true, _, _) => DocEnd,
        (K::Named(N::PageUp), _, _, _) => PageUp,
        (K::Named(N::PageDown), _, _, _) => PageDown,

        (K::Named(N::Backspace), true, false, false) if WINDOWS => DeletePrevWord,
        (K::Named(N::Delete), true, false, false) if WINDOWS => DeleteNextWord,
        (K::Named(N::Backspace), true, false, true)
        | (K::Named(N::Backspace), false, false, true) => DeletePrevWord,
        (K::Named(N::Backspace), _, _, _) => Backspace,
        (K::Named(N::Delete), false, _, true) => DeleteNextWord,
        (K::Named(N::Delete), _, _, _) => DeleteForward,
        (K::Named(N::Enter), false, true, false) => LineBreak,
        (K::Named(N::Enter), true, true, false) => ColumnBreak,
        (K::Named(N::Enter), _, _, _) => NewParagraph,
        (K::Named(N::Tab), true, false, false) if WINDOWS => TabChar,
        (K::Named(N::Tab), false, false, true) if !WINDOWS => TabChar,
        (K::Named(N::Tab), false, false, false) => Tab,
        (K::Named(N::Tab), false, true, false) => PrevCell,
        (K::Named(N::Space), false, false, true) if !WINDOWS => NonbreakingSpace,
        (K::Named(N::Space), true, false, false) if !MAC && !WINDOWS => NonbreakingSpace,
        (K::Named(N::Space), true, true, false) => RevertToStyle,
        (K::Named(N::F3), false, false, false) if WINDOWS => FindAgain,
        (K::Named(N::F3), false, true, false) => CycleCase,

        (K::Ch('n'), true, false, false) => New,
        (K::Ch('o'), true, false, false) => Open,
        (K::Ch('w'), true, false, false) => Close,
        (K::Ch('s'), true, false, false) => Save,
        // Decided 2026-10-30 (Lucas): ⌘⇧S is Save As, as in other Mac apps.
        // ⌘⌥S stays Split Window.
        (K::Ch('s'), true, true, false) => SaveAs,
        (K::Ch('q'), true, false, false) => Quit,
        (K::Ch('z'), true, false, false) => Undo,
        (K::Ch('y'), true, false, false) if !MAC => Repeat,
        (K::Ch('x'), true, false, false) => Cut,
        (K::Ch('c'), true, false, false) => Copy,
        (K::Ch('v'), true, false, false) => Paste,
        (K::Ch('v'), true, true, opt) if opt == MAC => PasteText,
        (K::Ch('a'), true, false, false) => SelectAll,
        (K::Ch('f'), true, false, false) => Find,
        (K::Ch('h'), true, false, false) if !MAC => Replace,
        (K::Ch('f'), true, true, false) if !WINDOWS => Replace,
        (K::Ch('g'), true, false, false) if MAC => FindAgain,
        (K::Ch('g'), true, true, false) if MAC => FindPrevious,
        (K::Ch('g'), true, false, opt) if opt == MAC => GoTo,
        (K::Ch('e'), true, false, opt) if !WINDOWS && opt == MAC => InsertFootnote,
        (K::Ch('e'), true, true, false) => TrackChanges,
        (K::Ch('l'), true, false, opt) if opt == (MAC || WINDOWS) => Spelling,
        (K::Ch('s'), true, true, true) => ViewFootnotes,
        (K::Ch('a'), true, false, true) if !MAC && !WINDOWS => FindAgain,
        (K::Ch('z'), true, false, true) => GoBack,
        (K::Ch('k'), true, false, true) => Hyperlink,
        (K::Ch('c'), true, false, true) => InsertCitation,
        (K::Ch('s'), true, false, true) => SplitWindow,
        (K::Ch('='), true, false, false) => ZoomIn,
        (K::Ch('0'), true, false, false) => Zoom100,
        (K::Ch('j'), true, false, opt) if opt == (MAC || WINDOWS) => ShowMarks,
        (K::Ch('n'), true, false, true) => NormalView,
        (K::Ch('i'), true, false, true) => PrintPreview,
        (K::Ch('p'), true, false, false) => Print,
        (K::Ch('p'), true, false, true) => PageLayoutView,
        (K::Ch('o'), true, false, true) => OutlineView,
        (K::Ch('t'), true, false, true) => OutlinePrefix,
        (K::Ch('d'), true, false, false) => CharacterDialog,
        (K::Ch('m'), true, false, opt) if opt == (MAC || WINDOWS) => ParagraphDialog,
        (K::Ch('t'), true, false, false) if !MAC => StyleDialog,
        (K::Ch(','), true, false, false) => Preferences,
        (K::Ch('b'), true, _, false) => Bold,
        (K::Ch('i'), true, _, false) => Italic,
        (K::Ch('u'), true, _, false) => Underline,
        (K::Ch(']'), true, false, false) => FontSizeUp,
        (K::Ch('['), true, false, false) => FontSizeDown,
        (K::Ch('-'), true, false, false) => ZoomOut,
        (K::Ch('`'), true, false, false) if !MAC => NonbreakingHyphen,

        (K::Ch('z'), true, true, false) => Redo,
        (K::Ch(']'), true, true, false) => WordUnderline,
        (K::Ch('['), true, true, false) => DoubleUnderline,
        (K::Ch('\\'), true, true, false) => DottedUnderline,
        (K::Ch('/'), true, true, false) if !MAC => Strikethru,
        (K::Ch('h'), true, true, false) => SmallCaps,
        (K::Ch('k'), true, true, false) => AllCaps,
        (K::Ch('x'), true, true, false) => Hidden,
        (K::Ch('='), true, true, false) => Superscript,
        (K::Ch('-'), true, true, false) => Subscript,
        (K::Ch('.'), true, true, false) | (K::Ch('>'), true, true, false) => LargerFontSize,
        (K::Ch(','), true, true, false) | (K::Ch('<'), true, true, false) => SmallerFontSize,
        (K::Ch('l'), true, false, false) if WINDOWS => AlignLeft,
        (K::Ch('e'), true, false, false) if WINDOWS => AlignCenter,
        (K::Ch('r'), true, false, false) if WINDOWS => AlignRight,
        (K::Ch('j'), true, false, false) if WINDOWS => Justify,
        (K::Ch('l'), true, true, false) if !WINDOWS => AlignLeft,
        (K::Ch('c'), true, true, false) if !WINDOWS => AlignCenter,
        (K::Ch('r'), true, true, false) if !WINDOWS => AlignRight,
        (K::Ch('j'), true, true, false) if !WINDOWS => Justify,
        (K::Ch('y'), true, true, false) => DoubleSpace,
        (K::Ch('o'), true, true, false) => SpaceBefore12,
        (K::Ch('p'), true, true, false) if !MAC => NormalParagraph,
        (K::Ch('t'), true, true, false) => HangingIndent,
        (K::Ch('n'), true, true, false) => Nest,
        (K::Ch('m'), true, true, false) => Unnest,
        _ => return None,
    };
    Some(found)
}

/// A key spec as this system writes shortcuts: "⌘⇧V" on the Mac and
/// "Ctrl+Shift+V" elsewhere. Specs keep the Mac symbols in settings, so
/// only the text shown changes.
pub fn display_key(spec: &str) -> String {
    if cfg!(target_os = "macos") {
        spec.to_string()
    } else {
        pc_key(spec)
    }
}

/// The Windows/Linux spelling of a key spec.
fn pc_key(spec: &str) -> String {
    let (mut ctrl, mut shift, mut alt) = (false, false, false);
    let mut key = spec;
    // ⌘ is Control here, so a stray ⌃ means the same thing.
    while let Some(c) = key.chars().next() {
        match c {
            '⌘' | '⌃' => ctrl = true,
            '⇧' => shift = true,
            '⌥' => alt = true,
            _ => break,
        }
        key = &key[c.len_utf8()..];
    }
    let key = match key {
        "↩" | "⌅" => "Enter",
        "⇥" => "Tab",
        "⌫" => "Backspace",
        "⌦" => "Delete",
        "␣" => "Space",
        "←" => "Left",
        "→" => "Right",
        "↑" => "Up",
        "↓" => "Down",
        other => other,
    };
    let mut out = String::new();
    for (on, name) in [(ctrl, "Ctrl+"), (alt, "Alt+"), (shift, "Shift+")] {
        if on {
            out.push_str(name);
        }
    }
    out.push_str(key);
    out
}

/// Tooltip text for a toolbar or ruler control: its name and, if
/// the command has one, its first shortcut, as "Bold (Ctrl+B)".
pub fn tip(name: &str, cmd: Option<Cmd>) -> String {
    let key = cmd.map(shortcut_label).filter(|k| !k.is_empty());
    match key {
        Some(k) => format!("{name} ({})", display_key(k)),
        None => name.to_string(),
    }
}

/// A command's name for a tooltip. Most use their menu name without the
/// "…"; a few menu names need their menu to make sense on their own.
pub fn tip_name(cmd: Cmd) -> &'static str {
    use Cmd::*;
    match cmd {
        FontSizeUp => "Increase Font Size",
        FontSizeDown => "Decrease Font Size",
        NormalView => "Normal View",
        PageLayoutView => "Page Layout View",
        InsertTable => "Insert Table",
        InsertPicture => "Insert Picture",
        Superscript => "Superscript",
        Subscript => "Subscript",
        other => other.name().trim_end_matches('…'),
    }
}

/// Shortcut text for menus, like "⌘B" or "⌘⇧Z".
pub fn shortcut_label(cmd: Cmd) -> &'static str {
    use Cmd::*;
    match cmd {
        New => "⌘N",
        Open => "⌘O",
        Close => "⌘W",
        Save => "⌘S",
        SaveAs => "⌘⇧S",
        Quit => "⌘Q",
        Undo => "⌘Z",
        Redo => "⌘⇧Z",
        Repeat if !cfg!(target_os = "macos") => "⌘Y",
        Cut => "⌘X",
        Copy => "⌘C",
        Paste => "⌘V",
        PasteText if cfg!(target_os = "macos") => "⌥⇧⌘V",
        PasteText => "⌘⇧V",
        SelectAll => "⌘A",
        Find => "⌘F",
        Replace if cfg!(target_os = "windows") => "⌘H",
        Replace => "⌘⇧F",
        FindAgain if cfg!(target_os = "macos") => "⌘G",
        FindAgain if cfg!(target_os = "windows") => "F3",
        FindAgain => "⌘⌥A",
        FindPrevious if cfg!(target_os = "macos") => "⇧⌘G",
        GoTo if cfg!(target_os = "macos") => "⌥⌘G",
        GoTo => "⌘G",
        InsertFootnote if cfg!(target_os = "macos") => "⌥⌘E",
        InsertFootnote if !cfg!(target_os = "windows") => "⌘E",
        Spelling if cfg!(any(target_os = "macos", target_os = "windows")) => "⌥⌘L",
        Spelling => "⌘L",
        Thesaurus if cfg!(target_os = "macos") => "⌃⌘D",
        Hyperlink => "⌘⌥K",
        ZoomIn => "⌘=",
        ZoomOut => "⌘-",
        Zoom100 => "⌘0",
        ShowMarks if cfg!(any(target_os = "macos", target_os = "windows")) => "⌥⌘J",
        ShowMarks => "⌘J",
        TrackChanges => "⌘⇧E",
        NormalView => "⌘⌥N",
        SplitWindow => "⌘⌥S",
        PrintPreview => "⌘⌥I",
        Print => "⌘P",
        PageLayoutView => "⌘⌥P",
        OutlineView => "⌘⌥O",
        CharacterDialog => "⌘D",
        ParagraphDialog if cfg!(any(target_os = "macos", target_os = "windows")) => "⌥⌘M",
        ParagraphDialog => "⌘M",
        StyleDialog if cfg!(target_os = "macos") => "⌃⌘T",
        StyleDialog => "⌘T",
        Bold => "⌘B",
        Italic => "⌘I",
        Underline => "⌘U",
        AllCaps => "⌘⇧K",
        SmallCaps => "⌘⇧H",
        RevertToStyle => "⌘⇧␣",
        NonbreakingSpace if cfg!(target_os = "macos") => "⌥␣",
        NonbreakingHyphen if cfg!(target_os = "macos") => "⌃⌘-",
        NonbreakingHyphen => "⌘`",
        AlignLeft if cfg!(target_os = "windows") => "⌘L",
        AlignCenter if cfg!(target_os = "windows") => "⌘E",
        AlignRight if cfg!(target_os = "windows") => "⌘R",
        Justify if cfg!(target_os = "windows") => "⌘J",
        CycleCase => "⇧F3",
        LargerFontSize => "⌘⇧>",
        SmallerFontSize => "⌘⇧<",
        FontSizeUp => "⌘]",
        FontSizeDown => "⌘[",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pc_shortcuts_spell_out_modifiers_and_keys() {
        assert_eq!(pc_key("⌘V"), "Ctrl+V");
        assert_eq!(pc_key("⌘⇧V"), "Ctrl+Shift+V");
        assert_eq!(pc_key("⌘⇧⌥C"), "Ctrl+Alt+Shift+C");
        assert_eq!(pc_key("⌘⌅"), "Ctrl+Enter");
        assert_eq!(pc_key("⇧⌅"), "Shift+Enter");
        assert_eq!(pc_key("⌘⇧␣"), "Ctrl+Shift+Space");
        assert_eq!(pc_key("⌘⇧>"), "Ctrl+Shift+>");
        assert_eq!(pc_key("⌘⌃⌫"), "Ctrl+Backspace");
        assert_eq!(pc_key("F5"), "F5");
        assert_eq!(pc_key("Page Up"), "Page Up");
        if cfg!(target_os = "macos") {
            assert_eq!(display_key("⌘⇧V"), "⌘⇧V");
        } else {
            assert_eq!(display_key("⌘⇧V"), "Ctrl+Shift+V");
        }
    }

    fn cmd() -> Mods {
        Mods {
            cmd: true,
            ..Default::default()
        }
    }

    fn cmd_shift() -> Mods {
        Mods {
            cmd: true,
            shift: true,
            ..Default::default()
        }
    }

    fn ch(c: &str) -> Key {
        Key::Character(c.into())
    }

    #[test]
    fn default_shortcuts() {
        assert_eq!(lookup(&ch("f"), None, cmd()), Some(Cmd::Find));
        let (replace_key, replace_mods) = if cfg!(target_os = "windows") {
            ("h", cmd())
        } else {
            ("f", cmd_shift())
        };
        assert_eq!(
            lookup(&ch(replace_key), None, replace_mods),
            Some(Cmd::Replace)
        );
        assert_eq!(lookup(&ch("b"), None, cmd()), Some(Cmd::Bold));
        // Command-Shift-Z is Redo, as on every other Mac app, and no longer
        // strips formatting from the selection.
        assert_eq!(lookup(&ch("Z"), Some('z'), cmd_shift()), Some(Cmd::Redo));
        assert_eq!(lookup(&ch("z"), None, cmd()), Some(Cmd::Undo));
        assert_eq!(lookup(&ch("s"), None, cmd()), Some(Cmd::Save));
        assert_eq!(lookup(&ch("S"), Some('s'), cmd_shift()), Some(Cmd::SaveAs));
        let justify = if cfg!(target_os = "windows") {
            cmd()
        } else {
            cmd_shift()
        };
        assert_eq!(lookup(&ch("j"), None, justify), Some(Cmd::Justify));
        let show_marks = Mods {
            opt: cfg!(any(target_os = "macos", target_os = "windows")),
            ..cmd()
        };
        assert_eq!(lookup(&ch("j"), None, show_marks), Some(Cmd::ShowMarks));
        assert_eq!(lookup(&ch("]"), None, cmd()), Some(Cmd::FontSizeUp));
        assert_eq!(
            lookup(&ch(">"), Some('.'), cmd_shift()),
            Some(Cmd::LargerFontSize)
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_shortcuts_use_exact_modifiers() {
        let option = Mods { opt: true, ..cmd() };
        let control = Mods {
            ctrl: true,
            ..cmd()
        };
        for (key, mods, expected) in [
            ("g", cmd(), Some(Cmd::FindAgain)),
            ("g", cmd_shift(), Some(Cmd::FindPrevious)),
            ("g", option, Some(Cmd::GoTo)),
            ("d", cmd(), Some(Cmd::CharacterDialog)),
            ("d", control, Some(Cmd::LookUp)),
            ("-", control, Some(Cmd::NonbreakingHyphen)),
            ("/", control, Some(Cmd::Strikethru)),
            ("p", control, Some(Cmd::NormalParagraph)),
            ("t", control, Some(Cmd::StyleDialog)),
            ("m", option, Some(Cmd::ParagraphDialog)),
            ("m", cmd(), None),
            ("g", control, None),
            (
                "v",
                Mods {
                    opt: true,
                    ..cmd_shift()
                },
                Some(Cmd::PasteText),
            ),
            ("v", cmd_shift(), None),
            ("h", cmd(), None),
            ("e", cmd(), None),
            ("`", cmd(), None),
            ("/", cmd_shift(), None),
        ] {
            assert_eq!(lookup(&ch(key), None, mods), expected, "{key} {mods:?}");
        }
        let space = Key::Named(NamedKey::Space);
        assert_eq!(lookup(&space, None, cmd()), None);
        assert_eq!(
            lookup(
                &space,
                None,
                Mods {
                    opt: true,
                    ..Mods::default()
                }
            ),
            Some(Cmd::NonbreakingSpace)
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_shortcuts_preserve_the_commands_with_colliding_proposals() {
        let option = Mods { opt: true, ..cmd() };
        for (key, mods, expected) in [
            (Key::Named(NamedKey::F3), Mods::default(), Cmd::FindAgain),
            (
                Key::Named(NamedKey::F3),
                Mods {
                    shift: true,
                    ..Mods::default()
                },
                Cmd::CycleCase,
            ),
            (Key::Named(NamedKey::Space), cmd_shift(), Cmd::RevertToStyle),
            (Key::Named(NamedKey::Tab), cmd(), Cmd::TabChar),
            (Key::Named(NamedKey::Backspace), cmd(), Cmd::DeletePrevWord),
            (Key::Named(NamedKey::Delete), cmd(), Cmd::DeleteNextWord),
            (ch("t"), option, Cmd::OutlinePrefix),
            (ch("r"), cmd(), Cmd::AlignRight),
        ] {
            assert_eq!(lookup(&key, None, mods), Some(expected), "{key:?} {mods:?}");
        }
    }

    #[test]
    fn plain_letters_are_not_commands() {
        assert_eq!(lookup(&ch("b"), None, Mods::default()), None);
    }

    #[test]
    fn shift_return_is_a_line_break() {
        let shift = Mods {
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            lookup(&Key::Named(NamedKey::Enter), None, shift),
            Some(Cmd::LineBreak)
        );
        assert_eq!(
            lookup(&Key::Named(NamedKey::Enter), None, Mods::default()),
            Some(Cmd::NewParagraph)
        );
    }

    #[test]
    fn arrows_extend_with_shift() {
        let shift = Mods {
            shift: true,
            ..Default::default()
        };
        let c = lookup(&Key::Named(NamedKey::ArrowLeft), None, shift).unwrap();
        assert!(c.is_movement());
    }

    #[test]
    fn command_arrows_move_by_word_and_with_shift_to_the_line_ends() {
        let cmd = Mods {
            cmd: true,
            ..Default::default()
        };
        let cmd_shift = Mods {
            cmd: true,
            shift: true,
            ..Default::default()
        };
        let left = Key::Named(NamedKey::ArrowLeft);
        let right = Key::Named(NamedKey::ArrowRight);
        assert_eq!(lookup(&left, None, cmd), Some(Cmd::WordLeft));
        assert_eq!(lookup(&right, None, cmd), Some(Cmd::WordRight));
        let (left_selection, right_selection) = if cfg!(target_os = "windows") {
            (Cmd::WordLeft, Cmd::WordRight)
        } else {
            (Cmd::LineStart, Cmd::LineEnd)
        };
        assert_eq!(lookup(&left, None, cmd_shift), Some(left_selection));
        assert_eq!(lookup(&right, None, cmd_shift), Some(right_selection));
    }
}
