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

        /// Every command, for scripting and command search.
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
    ShowComments,
    /// Show or hide the Stylesheets palette.
    ShowStylesheets,
    NormalView,
    PageLayoutView,
    OutlineView,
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
    TrackChanges,
    ReviewChanges,
    AcceptChange,
    RejectChange,
    NextChange,
    PreviousChange,
    AcceptAllChanges,
    RejectAllChanges,
    ChangeCase,
    CycleCase,
    Sort,
    SortDescending,
    Calculate,
    ZoomIn,
    ZoomOut,
    Zoom100,
    ZoomFillHorizontal,
    ZoomFillVertical,
    Renumber,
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
    Preferences,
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
    /// Word's Normal style and Heading 1 to 3, by shortcut.
    ApplyNormalStyle,
    ApplyHeading1,
    ApplyHeading2,
    ApplyHeading3,
    RevertToStyle,
    ClearFormatting,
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
    /// Open the header or footer pane (View > Header, the ribbon).
    Header,
    Footer,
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
    /// Show or hide the Zotero tab and menu.
    UseZotero,
    ZoteroCitation,
    ZoteroBibliography,
    ZoteroRefresh,
    ZoteroPreferences,
    ZoteroUnlink,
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
    /// Help > Quill Help: the user guide in the browser. F1.
    Help,
}

impl Cmd {
    /// Whether the command does anything on this platform. A command is
    /// everywhere by default; list one in `missing` (by `std::env::consts::OS`
    /// name, or "wasi" for the browser) only when the system service behind
    /// it is not there (Check Grammar off the Mac). It keeps its name in the
    /// table, but menus and command lists leave it out. When another platform
    /// gets the feature, remove that platform from the list.
    pub fn is_it_available_for_this_os(self) -> bool {
        let missing: &[&str] = match self {
            Cmd::Grammar => &["windows", "linux", "wasi"],
            // A page cannot reach a program on the computer.
            Cmd::UseZotero
            | Cmd::ZoteroCitation
            | Cmd::ZoteroBibliography
            | Cmd::ZoteroRefresh
            | Cmd::ZoteroPreferences
            | Cmd::ZoteroUnlink => &["wasi"],
            // Linux's Help menu has no page items yet (a known menu gap,
            // not a missing service), so F1 does nothing there for now.
            Cmd::Help => &["linux"],
            _ => &[],
        };
        // Rust has no name for the browser's system.
        let os = if cfg!(target_os = "wasi") {
            "wasi"
        } else {
            std::env::consts::OS
        };
        !missing.contains(&os)
    }

    /// Whether the command belongs to the main text only: breaks, comments
    /// and the table of contents and index. In a header, footer, footnote
    /// or comments pane they are greyed and do nothing. A comment made
    /// there would leave its mark without its text, and a break or a
    /// table of contents has no place in a header or a note.
    pub fn main_text_only(self) -> bool {
        use Cmd::*;
        matches!(
            self,
            PageBreak
                | ColumnBreak
                | SectionBreak
                | SectionBreakNextPage
                | SectionBreakContinuous
                | SectionBreakOddPage
                | SectionBreakEvenPage
                | ChangeBreakNextPage
                | ChangeBreakContinuous
                | ChangeBreakOddPage
                | ChangeBreakEvenPage
                | InsertAnnotation
                | InsertToc
                | InsertIndex
                | ZoteroCitation
                | ZoteroBibliography
                | ZoteroRefresh
                | ZoteroPreferences
                | ZoteroUnlink
        )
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
        (K::Named(NamedKey::Space), false, false, false) => Some(ClearFormatting),
        (K::Ch('-'), true, false, false) => Some(NonbreakingHyphen),
        (K::Ch('/'), true, false, false) => Some(Strikethru),
        (K::Ch('p'), true, false, false) => Some(NormalParagraph),
        (K::Ch('t'), true, false, false) => Some(StyleDialog),
        (K::Ch('v'), true, false, false) => Some(PasteSpecial),
        (K::Ch('m'), false, true, false) => Some(Nest),
        // Word's key on Windows, Ctrl+hyphen; Option-hyphen types an en
        // dash, so it stays free.
        (K::Ch('-'), false, false, false) => Some(OptionalHyphen),
        _ => None,
    }
}

/// Find the command bound to a key press. Shift is part of the binding for
/// non-movement commands; for movement it means "extend".
pub fn lookup(key: &Key, physical_char: Option<char>, mods: Mods) -> Option<Cmd> {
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
    if let Some(found) = movement_key(k, cmd, shift, opt) {
        return Some(found);
    }
    if let Some(found) = editing_key(k, cmd, shift, opt) {
        return Some(found);
    }
    if cmd { letter_key(k, shift, opt) } else { None }
}

/// Movement keys: arrows, Home, End and paging. Shift is ignored here and
/// extends the selection instead.
fn movement_key(k: K, cmd: bool, shift: bool, opt: bool) -> Option<Cmd> {
    use Cmd::*;
    use NamedKey as N;
    const WINDOWS: bool = cfg!(target_os = "windows");
    Some(match (k, cmd, shift, opt) {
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

        _ => return None,
    })
}

/// Named editing keys: Backspace, Delete, Enter, Tab, Space and the F keys.
fn editing_key(k: K, cmd: bool, shift: bool, opt: bool) -> Option<Cmd> {
    use Cmd::*;
    use NamedKey as N;
    const MAC: bool = cfg!(target_os = "macos");
    const WINDOWS: bool = cfg!(target_os = "windows");
    Some(match (k, cmd, shift, opt) {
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
        // Ctrl+Space, Word's key; on the Mac it is Control-Space (see
        // mac_control_shortcut).
        (K::Named(N::Space), true, false, false) if !MAC => ClearFormatting,
        (K::Named(N::Space), true, true, false) => RevertToStyle,
        (K::Named(N::F3), false, false, false) if WINDOWS => FindAgain,
        (K::Named(N::F3), false, true, false) => CycleCase,
        (K::Named(N::F4), false, false, false) => Repeat,
        // Word's F keys (Lucas 2026-12-19): spelling, thesaurus and help.
        (K::Named(N::F7), false, false, false) => Spelling,
        (K::Named(N::F7), false, true, false) => Thesaurus,
        (K::Named(N::F1), false, false, false) => Help,

        _ => return None,
    })
}

/// Command-letter shortcuts; `cmd` is already known to be held.
fn letter_key(k: K, shift: bool, opt: bool) -> Option<Cmd> {
    use Cmd::*;
    const MAC: bool = cfg!(target_os = "macos");
    const WINDOWS: bool = cfg!(target_os = "windows");
    Some(match (k, shift, opt) {
        (K::Ch('n'), false, false) => New,
        (K::Ch('o'), false, false) => Open,
        (K::Ch('w'), false, false) => Close,
        (K::Ch('s'), false, false) => Save,
        // Decided 2026-10-30 (Lucas): ⌘⇧S is Save As, as in other Mac apps.
        // ⌘⌥S stays Split Window.
        (K::Ch('s'), true, false) => SaveAs,
        (K::Ch('q'), false, false) => Quit,
        (K::Ch('z'), false, false) => Undo,
        (K::Ch('y'), false, false) => Redo,
        (K::Ch('x'), false, false) => Cut,
        (K::Ch('c'), false, false) => Copy,
        (K::Ch('v'), false, false) => Paste,
        (K::Ch('v'), true, opt) if opt == MAC => PasteText,
        (K::Ch('v'), false, true) if !MAC => PasteSpecial,
        (K::Ch('a'), false, false) => SelectAll,
        (K::Ch('f'), false, false) => Find,
        (K::Ch('h'), false, false) if !MAC => Replace,
        (K::Ch('f'), true, false) if !WINDOWS => Replace,
        (K::Ch('g'), false, false) if MAC => FindAgain,
        (K::Ch('g'), true, false) if MAC => FindPrevious,
        (K::Ch('g'), false, opt) if opt == MAC => GoTo,
        (K::Ch('f'), false, true) => InsertFootnote,
        (K::Ch('e'), true, false) => TrackChanges,
        (K::Ch('l'), false, true) => Spelling,
        (K::Ch('s'), true, true) => ViewFootnotes,
        (K::Ch('a'), false, true) if !MAC && !WINDOWS => FindAgain,
        (K::Ch('z'), false, true) => GoBack,
        (K::Ch('k'), false, false) => Hyperlink,
        (K::Ch('c'), false, true) => InsertCitation,
        (K::Ch('s'), false, true) => SplitWindow,
        (K::Ch('='), false, false) => ZoomIn,
        (K::Ch('0'), false, false) => Zoom100,
        (K::Ch('8'), true, false) => ShowMarks,
        (K::Ch('n'), false, true) => NormalView,
        (K::Ch('i'), false, true) => PrintPreview,
        (K::Ch('p'), false, false) => Print,
        (K::Ch('p'), false, true) => PageLayoutView,
        (K::Ch('o'), false, true) => OutlineView,
        (K::Ch('t'), false, true) => OutlinePrefix,
        (K::Ch('d'), false, false) => CharacterDialog,
        (K::Ch('m'), false, opt) if opt == (MAC || WINDOWS) => ParagraphDialog,
        (K::Ch('t'), false, false) if !MAC => StyleDialog,
        (K::Ch(','), false, false) => Preferences,
        (K::Ch('b'), false, false) => Bold,
        (K::Ch('i'), false, false) => Italic,
        (K::Ch('u'), false, false) => Underline,
        (K::Ch(']'), false, false) => FontSizeUp,
        (K::Ch('['), false, false) => FontSizeDown,
        (K::Ch('-'), false, false) => ZoomOut,
        // Ctrl+hyphen, Word's key, is Zoom Out off the Mac.
        (K::Ch('-'), false, true) if !MAC => OptionalHyphen,
        (K::Ch('`'), false, false) if !MAC => NonbreakingHyphen,

        (K::Ch('z'), true, false) => Redo,
        (K::Ch('w'), true, false) => WordUnderline,
        (K::Ch('d'), true, false) => DoubleUnderline,
        (K::Ch('\\'), true, false) => DottedUnderline,
        (K::Ch('/'), true, false) if !MAC => Strikethru,
        (K::Ch('k'), true, false) => SmallCaps,
        (K::Ch('a'), true, false) => AllCaps,
        (K::Ch('h'), true, false) => Hidden,
        (K::Ch('='), true, false) => Superscript,
        (K::Ch('-'), true, false) => Subscript,
        (K::Ch('.'), true, false) | (K::Ch('>'), true, false) => LargerFontSize,
        (K::Ch(','), true, false) | (K::Ch('<'), true, false) => SmallerFontSize,
        (K::Ch('l'), false, false) => AlignLeft,
        (K::Ch('e'), false, false) => AlignCenter,
        (K::Ch('r'), false, false) => AlignRight,
        (K::Ch('j'), false, false) => Justify,
        (K::Ch('l'), true, false) => Bullet,
        (K::Ch('n'), true, false) => ApplyNormalStyle,
        (K::Ch('1'), false, true) => ApplyHeading1,
        (K::Ch('2'), false, true) => ApplyHeading2,
        (K::Ch('3'), false, true) => ApplyHeading3,
        (K::Ch('y'), true, false) => DoubleSpace,
        (K::Ch('o'), true, false) => SpaceBefore12,
        (K::Ch('p'), true, false) if !MAC => NormalParagraph,
        (K::Ch('t'), true, false) => HangingIndent,
        // Word's Increase Indent: Ctrl+M on Windows, Control-Shift-M on
        // the Mac (in `mac_control_shortcut`, since Command-M minimizes).
        (K::Ch('m'), false, false) if WINDOWS => Nest,
        (K::Ch('m'), true, true) if !MAC && !WINDOWS => Nest,
        (K::Ch('m'), true, false) => Unnest,
        _ => return None,
    })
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
        "↩" => "Enter",
        // ⌅ is the keypad's Enter key, which input.rs tells apart from
        // the main Enter key (Shift+Enter there is a line break).
        "⌅" => "Num Enter",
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
        // Redo also takes ⌘⇧Z, unlisted.
        Redo => "⌘Y",
        // Word's key on Windows.
        Repeat => "F4",
        Cut => "⌘X",
        Copy => "⌘C",
        Paste => "⌘V",
        PasteText if cfg!(target_os = "macos") => "⌥⇧⌘V",
        PasteText => "⌘⇧V",
        PasteSpecial if cfg!(target_os = "macos") => "⌃⌘V",
        PasteSpecial => "⌘⌥V",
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
        InsertFootnote => "⌥⌘F",
        InsertCitation => "⌘⌥C",
        ViewFootnotes => "⌘⇧⌥S",
        Preferences => "⌘,",
        // The keypad's Enter key, which input.rs tells apart.
        PageBreak => "⇧⌅",
        ColumnBreak => "⌘⇧↩",
        // Word's F keys, shown in the menus (Lucas 2026-12-19). The former
        // keys still work, unlisted: ⌥⌘L runs Spelling, and on the Mac
        // ⌃⌘D opens Look Up, which is what Thesaurus runs there.
        Spelling => "F7",
        Thesaurus => "⇧F7",
        Hyperlink => "⌘K",
        ZoomIn => "⌘=",
        ZoomOut => "⌘-",
        Zoom100 => "⌘0",
        ShowMarks => "⌘⇧8",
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
        SmallCaps => "⌘⇧K",
        AllCaps => "⌘⇧A",
        Hidden => "⌘⇧H",
        WordUnderline => "⌘⇧W",
        DoubleUnderline => "⌘⇧D",
        Bullet => "⌘⇧L",
        ApplyNormalStyle => "⌘⇧N",
        ApplyHeading1 => "⌥⌘1",
        ApplyHeading2 => "⌥⌘2",
        ApplyHeading3 => "⌥⌘3",
        Nest if cfg!(target_os = "macos") => "⌃⇧M",
        Nest if cfg!(target_os = "windows") => "⌘M",
        Nest => "⌘⇧⌥M",
        Unnest => "⌘⇧M",
        RevertToStyle => "⌘⇧␣",
        // Control-Space on the Mac, Ctrl+Space elsewhere.
        ClearFormatting if cfg!(target_os = "macos") => "⌃␣",
        ClearFormatting => "⌘␣",
        NonbreakingSpace if cfg!(target_os = "macos") => "⌥␣",
        NonbreakingHyphen if cfg!(target_os = "macos") => "⌃⌘-",
        OptionalHyphen if cfg!(target_os = "macos") => "⌃-",
        OptionalHyphen => "⌘⌥-",
        NonbreakingHyphen => "⌘`",
        AlignLeft => "⌘L",
        AlignCenter => "⌘E",
        AlignRight => "⌘R",
        Justify => "⌘J",
        CycleCase => "⇧F3",
        LargerFontSize => "⌘⇧>",
        SmallerFontSize => "⌘⇧<",
        FontSizeUp => "⌘]",
        FontSizeDown => "⌘[",
        Help => "F1",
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
        assert_eq!(pc_key("⌘↩"), "Ctrl+Enter");
        assert_eq!(pc_key("⇧⌅"), "Shift+Num Enter");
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
        // Word's keys: alignment on L, E, R and J, Show/Hide ¶ on Shift-8,
        // Hyperlink on K.
        assert_eq!(lookup(&ch("j"), None, cmd()), Some(Cmd::Justify));
        assert_eq!(lookup(&ch("e"), None, cmd()), Some(Cmd::AlignCenter));
        assert_eq!(
            lookup(&ch("*"), Some('8'), cmd_shift()),
            Some(Cmd::ShowMarks)
        );
        assert_eq!(lookup(&ch("k"), None, cmd()), Some(Cmd::Hyperlink));
        assert_eq!(
            lookup(&ch("K"), Some('k'), cmd_shift()),
            Some(Cmd::SmallCaps)
        );
        assert_eq!(lookup(&ch("A"), Some('a'), cmd_shift()), Some(Cmd::AllCaps));
        assert_eq!(lookup(&ch("H"), Some('h'), cmd_shift()), Some(Cmd::Hidden));
        assert_eq!(lookup(&ch("y"), None, cmd()), Some(Cmd::Redo));
        assert_eq!(
            lookup(&Key::Named(NamedKey::F4), None, Mods::default()),
            Some(Cmd::Repeat)
        );
        // Word's F keys: F7 Spelling, Shift+F7 Thesaurus, F1 Help.
        let shift = Mods {
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            lookup(&Key::Named(NamedKey::F7), None, Mods::default()),
            Some(Cmd::Spelling)
        );
        assert_eq!(
            lookup(&Key::Named(NamedKey::F7), None, shift),
            Some(Cmd::Thesaurus)
        );
        assert_eq!(
            lookup(&Key::Named(NamedKey::F1), None, Mods::default()),
            Some(Cmd::Help)
        );
        assert_eq!(
            lookup(&Key::Named(NamedKey::F3), None, shift),
            Some(Cmd::CycleCase)
        );
        assert_eq!(lookup(&ch("Z"), Some('z'), cmd_shift()), Some(Cmd::Redo));
        // Bold, Italic and Underline take the plain key only.
        for c in ["b", "i", "u"] {
            let shifted = lookup(&ch(&c.to_uppercase()), c.chars().next(), cmd_shift());
            assert!(
                !matches!(shifted, Some(Cmd::Bold | Cmd::Italic | Cmd::Underline)),
                "{c}"
            );
        }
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
            (
                "-",
                Mods {
                    ctrl: true,
                    ..Mods::default()
                },
                Some(Cmd::OptionalHyphen),
            ),
            (
                "-",
                Mods {
                    opt: true,
                    ..Mods::default()
                },
                None,
            ),
            ("/", control, Some(Cmd::Strikethru)),
            ("p", control, Some(Cmd::NormalParagraph)),
            ("t", control, Some(Cmd::StyleDialog)),
            ("v", control, Some(Cmd::PasteSpecial)),
            ("v", option, None),
            ("m", option, Some(Cmd::ParagraphDialog)),
            // Command-M minimizes; Word's Increase Indent is Control-Shift-M.
            ("m", cmd(), None),
            (
                "m",
                Mods {
                    shift: true,
                    ..Mods {
                        ctrl: true,
                        ..Mods::default()
                    }
                },
                Some(Cmd::Nest),
            ),
            ("1", option, Some(Cmd::ApplyHeading1)),
            ("f", option, Some(Cmd::InsertFootnote)),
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

    /// Every shortcut a menu or tooltip shows is the key that runs it, so
    /// the label table and the keymap cannot drift apart.
    #[test]
    fn every_shown_shortcut_runs_its_command() {
        let mut checked = 0;
        for &command in ALL {
            let label = shortcut_label(command);
            let mut mods = Mods::default();
            let mut key = None;
            for c in label.chars() {
                match c {
                    '⌘' => mods.cmd = true,
                    '⇧' => mods.shift = true,
                    '⌥' => mods.opt = true,
                    '⌃' => mods.ctrl = true,
                    c => key = Some(c),
                }
            }
            // The F keys (F1, F3, F4, F7) are checked by their own tests,
            // and the keypad's Enter (⌅) is told apart from Return by
            // input.rs, before lookup.
            let Some(c) =
                key.filter(|_| label.chars().filter(|c| !"⌘⇧⌥⌃".contains(*c)).count() == 1)
            else {
                continue;
            };
            let runs = match c {
                '⌅' => continue,
                '↩' => lookup(&Key::Named(NamedKey::Enter), None, mods),
                '␣' => lookup(&Key::Named(NamedKey::Space), None, mods),
                c => {
                    let c = c.to_ascii_lowercase();
                    let shown = if mods.shift && c == '8' { '*' } else { c };
                    lookup(&ch(&shown.to_string()), Some(c), mods)
                }
            };
            assert_eq!(runs, Some(command), "{label} runs {runs:?}");
            checked += 1;
        }
        assert!(checked > 40);
    }
}
