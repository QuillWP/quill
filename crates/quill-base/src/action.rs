//! What choosing a menu item does.

use crate::commands::Cmd;

/// The zoom presets that fit the page to the window, for `Action::Zoom`.
pub const ZOOM_FILL_HORIZONTAL: u8 = 6;
pub const ZOOM_FILL_VERTICAL: u8 = 7;

/// What choosing a menu item does.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    None,
    /// Toolbar zoom preset, custom entry or current-page fit.
    Zoom(u8),
    Cmd(Cmd),
    FontVariant(String, bool, bool),
    /// Font size in half-points.
    Size(u16),
    /// The color behind the text, or none.
    Highlight(Option<quill_core::props::Rgb>),
    Style(u16),
    /// The style pop-up's No Style: back to Normal, with no character styles.
    NoStyle,
    /// The style pop-up's Clear Formatting: the paragraphs go back to plain Normal.
    ClearFormatting,
    CharacterStyle(u16),
    /// Open a header or footer in the pane.
    Pane(quill_core::StoryId),
    /// View > Ribbon: show or hide the ribbon.
    ToggleToolbar,
    ToggleRuler,
    ToggleMissingFonts,
    /// View > Hidden Text: show hidden text on screen and print it.
    ToggleHidden,
    ToggleFullScreen,
    About,
    CheckForUpdates,
    Licenses,
    /// Help > Quill Help or Report a Problem: open this page in the browser.
    OpenPage(&'static str),
    #[cfg(target_os = "macos")]
    ReadAloud,
    #[cfg(target_os = "macos")]
    StopReading,
    #[cfg(target_os = "macos")]
    SizeWindow,
    #[cfg(target_os = "macos")]
    MoveWindow,
    /// Open an entry from File > Open Recent.
    Recent(usize),
    /// Take one entry out of the recent list (Open Recent > Remove from List).
    RemoveRecent(usize),
    ClearRecent,
    /// Bring the n-th window to the front.
    Window(usize),
    /// Line up the selected cells' text: an index into CELL_ALIGNMENTS.
    CellAlign(usize),
    /// Edit Source on a citation of several sources: the n-th source it
    /// names.
    EditSource(usize),
}
