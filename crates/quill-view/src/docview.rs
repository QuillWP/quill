//! A document window's text area in Normal view: layout cache, drawing,
//! selection, and the commands that edit the text.

use quill_base::canvas::Rect;
use quill_base::commands::Cmd;
use quill_core::document::StoryId;
use quill_core::para::chars;
use quill_core::props::CharProps;
use quill_core::{Document, Position, Selection};
use quill_layout::paginate::{self, PageStart};
use quill_layout::{LayoutOptions, ParaLayout};
use std::sync::Arc;
use std::time::{Duration, Instant};

mod autocorrect;
mod availability;
pub use availability::Availability;
pub mod cell_borders;
mod cells;
mod changes;
mod comment_cards;
pub use cells::CELL_ALIGNMENTS;
mod clipboard;
pub mod clipboard_rich;
mod compose;
mod contents;
mod draft;
mod drawing;
pub use draft::Draft;
pub use drawing::Painter;
mod editing;
mod floating_tables;
mod forms;
mod frames;
mod language;
mod layout_engine;
mod link;
pub use link::follow as follow_link;
mod lists;
mod live_spelling;
mod markdown;
mod memory;
pub use language::HyphenSpot;
mod borders;
mod notes;
mod outline;
mod page_editor;
pub use page_editor::{HeaderHit, flows_on_page};
mod page_border;
mod picture;
pub mod search;
mod sections;
mod sources;
pub mod table_edit;
mod table_move;
mod tools;
#[cfg(any(test, target_os = "wasi"))]
mod touch;
mod word_toc;
#[cfg(not(target_os = "wasi"))]
pub mod zotero;

pub use borders::BorderKind;
pub use clipboard::{Clipboard, Form};
pub use comment_cards::{LINK, PANE_BACKGROUND, dotted_line, draw_comment_icon};
pub use drawing::set_review_emphasis;
pub use link::{LinkTarget, follow, is_file_link};
pub use lists::ListChoice;
pub use picture::Handle;
pub use tools::DropCap;

const MAIN: StoryId = StoryId::Main;

/// Space between the left edge of the text area and the left margin of the
/// text. The selection bar lives in it.
pub const TEXT_LEFT: f32 = 12.0;
/// Gray between pages in Page Layout view, and above the first.
pub const PAGE_GAP: f32 = 36.0;
/// Space above the first line.
const TEXT_TOP: f32 = 6.0;
/// Normal view's room above a section break mark, in points: enough for
/// its label between the section's last line and the next paragraph.
const SECTION_PAD: f32 = 14.0;
/// How long the caret stays on and off.
pub const BLINK: Duration = Duration::from_millis(530);
/// Clicks closer together than this make double and triple clicks.
const MULTI_CLICK: Duration = Duration::from_millis(450);

/// Font sizes that Larger/Smaller Font Size step through.
const SIZE_STEPS: [u16; 11] = [7, 9, 10, 12, 14, 18, 24, 36, 48, 60, 72];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragUnit {
    Char,
    Word,
    Para,
    Line,
}

/// Something a command asks the application to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    NewWindow,
    Open,
    OpenAsTemplate,
    Close,
    Save,
    SaveAs,
    Quit,
    About,
    CheckForUpdates,
    /// Help > Licenses…: every license Quill carries.
    Licenses,
    /// Help > Quill Help: the user guide in the browser.
    Help,
    /// Edit > Missing Fonts > Replace Missing Fonts…, which needs the installed fonts.
    ReplaceFonts,
    /// Replace Missing Fonts' Locate Font…: add a font source, then list
    /// what is still missing.
    LocateFont,
    OpenRecent(usize),
    RemoveRecent(usize),
    ClearRecent,
    Dialog(DialogId),
    NativePreview,
    Print,
    SavePdf,
    /// View > Normal, Outline or Page Layout given in a pane, for the main
    /// text.
    MainView(Cmd),
    /// Search again for what Find last looked for.
    FindAgain,
    FindPrevious,
    /// Split the window into two panes, or join them.
    Split,
    /// Open another window on the same document.
    Mirror,
    /// Insert > Picture: choose a file.
    InsertPicture,
    /// Open a story in the pane: View > Footnotes.
    Pane(StoryId),
    /// Open the footnote or annotation pane at a note.
    OpenNote(StoryId, u32),
    /// Put a field (page number or page count) in the header or footer the
    /// window has open, or open the footer for it.
    InsertField(char),
    /// Mail Merge Helper. With no data document yet, one is chosen first.
    MergeHelper,
    /// Reply to the annotation at the insertion point, or resolve it (or
    /// open it again). The window finds which: it may be in the pane.
    ReplyToAnnotation,
    ResolveAnnotation,
    /// Delete the annotation here and its replies.
    DeleteAnnotation,
    /// Fill the screen with the window, or put it back.
    FullScreen,
    /// Zoom in (1) or out (-1) a step, or back to 100% (0).
    Zoom(i8),
    LookUp,
    /// Ask Zotero for something.
    #[cfg(not(target_os = "wasi"))]
    Zotero(crate::zotero::Command),
}

/// What each window on a shared document keeps for itself: where it is
/// scrolled and what is selected in it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Port {
    pub scroll_y: f32,
    pub scroll_x: f32,
    pub sel: Selection,
    pub upstream: bool,
}

/// Dialogs a command can open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogId {
    InsertTable,
    PasteSpecial,
    PrintMerge,
    MergeHelper,
    Spelling,
    Hyphenation,
    #[cfg(not(target_os = "macos"))]
    Thesaurus,
    #[cfg(target_os = "macos")]
    Grammar,
    Footnote,
    Toc,
    Index,
    Citation,
    CitationSource,
    Sources,
    Bibliography,
    TableProperties,
    TableLayout,
    PageSetup,
    Print,
    Character,
    Paragraph,
    SummaryInfo,
    Section,
    Columns,
    PageBorders,
    Document,
    Border,
    /// Border with Apply To: Cells chosen.
    BorderCells,
    /// Border with Apply To: Table chosen.
    BorderTable,
    Style,
    Preferences,
    Find,
    Replace,
    GoTo,
    Grep,
    RegexSearch,
    Sed,
    ChangeCase,
    Renumber,
    ShowClipboard,
    Frame,
    DropCap,
    Hyperlink,
    Picture,
    /// The description, caption and link of a picture on their own.
    PictureMetadata,
    ReviewChanges,
    /// Set Numbering Value, for the list item at the caret.
    SetNumberingValue,
    BulletsAndNumbering,
}

/// A run of the column: one paragraph, or a table row.
#[derive(Clone, Debug)]
struct Block {
    first: usize,
    last: usize,
    top: f32,
    height: f32,
    row: Option<RowGeom>,
    /// The room above a row that floating tables have pushed down.
    gap: paginate::Gap,
}

/// Where a table row's cells sit, in points from the left margin.
#[derive(Clone, Debug)]
struct RowGeom {
    /// Each cell: its first and last paragraph and its left and right
    /// boundary.
    cells: Vec<(usize, usize, f32, f32)>,
    props: quill_core::RowProps,
    /// The rows of tables in this row's cells, at any depth.
    nested: Vec<NestedRow>,
    /// Cells merged with the cell under them, or the one above, which
    /// draw no line between.
    joined_below: Vec<bool>,
    joined_above: Vec<bool>,
    /// Cells whose top or bottom line gives way to the heavier line of
    /// the row above or below, which draws it: the width of that line.
    yields_above: Vec<Option<f32>>,
    yields_below: Vec<Option<f32>>,
    /// Set when the row has cell spacing: its cells stand apart in boxes.
    boxed: Option<BoxedRow>,
    merged_diagonals: Vec<MergedDiagonals>,
    /// How much taller than its height setting the row is drawn: the
    /// padding and lines a set height leaves out, and the room cell
    /// spacing adds. Dragging the row's bottom takes it off, so the row
    /// follows the pointer.
    over_setting: f32,
}

/// A row with cell spacing: its cells' boxes run from `top` to `bottom`
/// below the row's top (the row's `cells` give their left and right), and
/// the table's outline runs down `outline_x` (the middles of its left and
/// right lines), with its top line on the first row and its bottom line,
/// `tail` below the boxes, on the last.
#[derive(Clone, Copy, Debug)]
struct BoxedRow {
    top: f32,
    bottom: f32,
    tail: f32,
    outline_x: (f32, f32),
    first: bool,
    last: bool,
}

/// The full diagonal of a vertically merged cell, painted one row at a time.
#[derive(Clone, Copy, Debug)]
struct MergedDiagonals {
    cell: usize,
    top: f32,
    bottom: f32,
    down: quill_core::props::BorderLine,
    up: quill_core::props::BorderLine,
}

/// A row of a table inside a cell: where it sits, in points from the left
/// margin and the top of the text.
#[derive(Clone, Debug)]
struct NestedRow {
    /// Its first paragraph and its end mark.
    first: usize,
    last: usize,
    /// How many tables deep it is: 2 for a table in a cell.
    level: u8,
    top: f32,
    height: f32,
    geom: RowGeom,
}

/// Remembered for Edit > Repeat.
#[derive(Clone, Debug)]
enum Repeatable {
    Command(Cmd),
    Text(String),
}

/// One laid-out line as the Mac accessibility mirror sees it, in view
/// coordinates before the UI scale and before scrolling: add
/// `mirror_shift` for window coordinates.
#[cfg(target_os = "macos")]
pub struct LineBox {
    /// Byte range of the line in its paragraph's text.
    pub start: usize,
    pub end: usize,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// The settings printing goes by.
#[derive(Clone, Copy, Debug)]
pub struct PrintSettings {
    pub ligatures: bool,
    /// Whether hidden text prints: View > Hidden Text.
    pub hidden_text: bool,
}

impl PrintSettings {
    /// This thread's settings.
    fn now() -> PrintSettings {
        quill_base::settings::with(|s| PrintSettings {
            ligatures: s.ligatures,
            hidden_text: s.show_hidden,
        })
    }
}

impl Default for PrintSettings {
    fn default() -> Self {
        PrintSettings {
            ligatures: true,
            hidden_text: false,
        }
    }
}

/// How a window shows its text, copied to what it prints so that paper
/// matches the screen.
#[derive(Clone, Copy, Debug)]
pub struct PrintLook {
    pub settings: PrintSettings,
    /// Show Changes and Show Comments.
    pub changes: bool,
    pub comments: bool,
}

/// What a view leaves out of its text.
#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hides {
    pub hidden_text: bool,
    pub deletions: bool,
    pub comment_marks: bool,
}

/// Whether a run of text is only comments' marks. A mark is always a run
/// of its own, since each has its own id.
pub fn is_comment_mark(run: &str) -> bool {
    !run.is_empty()
        && run
            .chars()
            .all(|c| c == quill_core::para::chars::ANNOTATION)
}

/// The .docx a document was opened from.
#[derive(Clone, Debug)]
pub struct DocxOrigin {
    pub source: std::sync::Arc<quill_formats::docx::source::DocxSource>,
    /// The files known to hold exactly `source`: the one opened or last
    /// saved in place, and any copied from it.
    pub paths: Vec<std::path::PathBuf>,
    /// Files that hold `source` as it was before an edit was saved
    /// somewhere else. They stay as they are.
    pub earlier: Vec<std::path::PathBuf>,
    /// What the reader said it could not keep.
    pub notes: Vec<&'static str>,
    /// `source` has bookmarks that the document does not, or may have. A save in
    /// the file keeps them, but a recovery copy cannot.
    pub leaves_bookmarks: bool,
    /// The document has been saved with its changes since, in another
    /// format or as a converted copy, so `source` is no longer what an
    /// unmodified window shows.
    pub superseded: bool,
    /// One of those saves was a converted copy: the person was told what
    /// that means, and the document is Quill's own from then on.
    pub converted: bool,
    /// An edit has been saved in this session, even if the application
    /// properties were opaque and could not be updated.
    pub saved_here: bool,
}

pub struct DocView {
    pub doc: Document,
    /// How picture captions are drawn: the Caption style as of the last
    /// layout.
    pub caption_look: drawing::CaptionLook,
    /// How many lines each object's caption takes (none for no caption),
    /// by id less one, as of the last layout.
    pub caption_lines: Vec<usize>,
    /// Whole-document counts for the status bar, refreshed with main-text
    /// layout changes rather than recomputed on every repaint and scroll.
    pub status_count: quill_core::text::WordCount,
    /// `status_count`, kept per paragraph so an edit recounts only what it touched.
    pub status_paras: quill_core::text::StatusCounts,
    pub title: String,
    /// Where the document was opened from or last saved to.
    pub path: Option<std::path::PathBuf>,
    /// The data file chosen for this view and the instruction that names it.
    pub chosen_merge_data: Option<(String, std::path::PathBuf)>,
    /// The file's name and format were chosen in Save As, so Save may
    /// write there directly even if it is not a .qwp file.
    pub path_chosen: bool,
    /// The format the file's contents were read as when it was opened, or
    /// the format of the name it was last saved under. Save asks before
    /// writing a different one over the file.
    pub opened_as: Option<quill_formats::Format>,
    /// The file's modified time and size when it was opened or last saved,
    /// so Save can tell when something else changed it since.
    pub disk_stamp: Option<(std::time::SystemTime, u64)>,
    /// The .docx the document was opened from, which a save must not
    /// replace with less than it held.
    pub docx_origin: Option<DocxOrigin>,
    /// The document came back from a recovery file, which does not say what
    /// file it was opened from.
    pub recovered: bool,
    pub sel: Selection,
    #[cfg(target_os = "macos")]
    pub grammar_mark: Option<(u64, Selection)>,
    /// At a line wrap, show the caret at the end of the upper line.
    pub upstream: bool,
    pub show_marks: bool,
    /// Show tracked changes marked up (View > Show Changes), or the text
    /// as it would be with every change accepted.
    pub show_changes: bool,
    /// Show comments' marks and shade the text they are about (View > Show
    /// Comments). The comments pane shows its own marks either way.
    pub show_comments: bool,
    /// This is the annotations pane: marks show who wrote each one.
    pub captions: bool,
    /// This is a pane (annotations, footnotes, a header or footer). A pane
    /// always shows its text in Normal view; the view commands given while
    /// it has the keyboard change the main text's view.
    pub in_pane: bool,
    /// For a header or footer edited in place: how its page lays it out.
    on_page: Option<page_editor::PagePlace>,
    /// The page and header or footer not to draw, while its own view does.
    pub edited_header: Option<(usize, StoryId)>,
    /// For the comments pane: how large its own text is drawn compared with
    /// its nominal size, so the document's zoom does not enlarge comments.
    pub comment_scale: f32,
    spelling: live_spelling::LiveSpelling,
    /// Each main-text paragraph's list number or bullet, as last counted.
    list_labels: Vec<Option<quill_core::numbering::ListLabel>>,
    /// What each citation shows, by id.
    citation_labels: std::sync::Arc<std::collections::HashMap<u32, String>>,
    /// A double-click on a citation asks for its dialog.
    citation_edit: bool,
    /// Outline view, which paragraphs it has collapsed out of sight, and
    /// its display options.
    pub outline: bool,
    /// A table of contents just made, to make again with its own pages.
    toc_refresh: Option<quill_core::contents::TocOptions>,
    /// The same for contents made in Word.
    word_toc_refresh: Option<word_toc::WordTocRefresh>,
    /// The pages were worked out again, so a live table of contents may
    /// need catching up; and how many times running it has just done so.
    toc_stale: bool,
    toc_rounds: u8,
    /// How many times running footnotes numbered by page have been laid
    /// out again.
    note_rounds: u8,
    /// Hyphenate All under way.
    hyph_job: Option<language::HyphenJob>,
    /// Page Layout view: pages drawn as sheets, text placed on them.
    pub page_view: bool,
    /// What Markdown cannot carry that the person has already been warned of
    /// on saving as Markdown, so Save does not ask again.
    pub md_warned: Vec<&'static str>,
    /// Told that RTF keeps a citation as plain text.
    pub rtf_citations_warned: bool,
    /// Headers and footers the person accepted leaving out of the last ODT save.
    pub odt_warned_headers: Vec<(usize, usize, quill_core::Story)>,
    /// Lay out headers and footers even outside Page Layout view (for
    /// Print Preview and printing).
    pub headers_wanted: bool,
    /// A copy laid out for paper, with no Show ¶ marks.
    printing: bool,
    /// The settings a printing copy goes by. Settings belong to the
    /// window's thread, so the print job copies the choices in before it
    /// hands the copy to its own thread.
    pub print_settings: PrintSettings,
    pub scroll_y: f32,
    pub scroll_x: f32,
    /// The text area on screen, set each frame.
    pub area: Rect,
    drag: Option<(DragUnit, Selection)>,
    /// A message shown where the page number goes, like Calculate's
    /// answer. Cleared by the next edit or move.
    pub status: Option<String>,
    /// Fonts a paste warned about, for Replace Missing Fonts to list even if the
    /// layout's font catalog counts one as present.
    pub pasted_missing: Vec<String>,
    /// A picture handle being dragged.
    pic_drag: Option<picture::PicDrag>,
    /// The picture Crop in Place is on for.
    pic_crop: Option<Position>,
    /// Control is held, so a picture's handles crop.
    pub crop_held: bool,
    table_drag: Option<table_move::TableDrag>,
    /// A click on a selected table's handle asks for its Border dialog.
    pub border_for_table: bool,
    /// A cell border being dragged.
    border_drag: Option<borders::BorderDrag>,
    /// The context menu was opened on a section break mark, with the
    /// caret placed in the section it starts.
    pub break_menu: bool,
    /// Changes whenever the main text, or which of it is hidden, may have
    /// changed. Taken from `next_generation`, so two views never share one.
    pub text_generation: u64,
    /// The same for where the main text's lines are.
    pub geometry_generation: u64,
    layout_cache: ParagraphCache,
    pagination: PaginationState,
    story_layout: StoryLayout,
    editing: EditingState,
    pub outline_state: OutlineState,
    /// Whether the text had any of Zotero's citations, at this revision.
    zotero_seen: std::cell::Cell<Option<(u64, bool)>>,
}

/// The pages of a paragraph's Page Number fields: each field's text
/// offset and page number, and how its section writes page numbers.
#[derive(Clone, Debug, PartialEq)]
struct FieldPages {
    numbers: Vec<(u32, u32)>,
    format: quill_core::PageNumberFormat,
}

/// Main-story layouts and the geometry and settings that make them current.
#[derive(Clone)]
struct ParagraphCache {
    // Unchanged paragraphs share their glyphs with a formatting preview.
    layouts: Vec<Option<Arc<ParaLayout>>>,
    /// The paragraphs last drawn, first and past the last: a few ranges,
    /// newest first, for the two panes of a split window and Print Preview.
    drawn: Vec<(usize, usize)>,
    tops: Vec<f32>,
    /// Where each paragraph's text starts across, from the left margin:
    /// 0 outside tables, the cell's text edge inside them.
    xs: Vec<f32>,
    /// The width each paragraph was laid out at.
    widths: Vec<f32>,
    /// Paragraphs and table rows down the column, for finding and drawing.
    blocks: Vec<Block>,
    /// The rows of each floating table, which are not in the column.
    floats: Vec<Vec<Block>>,
    laid_out_width: f32,
    display_fonts: Vec<String>,
    /// Whether hidden text was laid out, so a change re-lays everything.
    laid_out_hidden: bool,
    /// The same for tracked changes.
    laid_out_changes: bool,
    laid_out_comments: bool,
    laid_out_page_count: u32,
    /// The page numbers each main-text paragraph holding a Page Number
    /// field was laid out with, by paragraph: the page each such field
    /// fell on in the pass before (see `settle_page_fields`).
    field_pages: std::collections::HashMap<usize, FieldPages>,
    /// The view the paragraphs were last placed for: Normal view leaves
    /// room for section marks, Page Layout does not.
    placed_page_view: bool,
    /// Normal view's room for section break marks: where each starts,
    /// down the text. Page counting leaves it out (see `unpad`).
    section_pads: Vec<f32>,
    /// Keep every paragraph's glyphs (printing): see `memory`.
    pub keep_all: bool,
}

/// Page and column placement, section settings and frame wrapping.
#[derive(Clone, Default)]
struct PaginationState {
    /// Where each page starts, from the last repagination.
    pub pages: Vec<PageStart>,
    /// Each column's share of the text and where it goes on its page.
    bands: Vec<paginate::Band>,
    /// Extra top and bottom room claimed by tall headers and footers on
    /// pages whose corresponding document margin is At Least.
    page_body_extra: Vec<(f32, f32)>,
    /// Each section's first paragraph and settings, when last laid out.
    secs: Vec<(usize, quill_core::SectionProps)>,
    /// Page height, top and bottom margins and widow control when the
    /// pages were worked out, to repaginate when they change.
    laid_out_page: (i32, i32, i32),
    /// Frames placed on the pages (Page Layout view and printing).
    frames: Vec<frames::FrameBox>,
    /// The areas each paragraph's lines were laid out to keep clear of,
    /// and the areas the placed frames now ask for.
    wraps: Vec<Vec<quill_layout::Clear>>,
    want_wrap: Vec<Vec<quill_layout::Clear>>,
    /// The room each paragraph with a page break needs after it, to keep
    /// its page's floating objects there.
    want_break_pad: Vec<(usize, f32)>,
    /// What the floating tables placed last keep clear, for the table rows
    /// that come before them in the text.
    table_clears: Vec<floating_tables::TableClear>,
    /// The same for places a floating table keeps leaving and coming back
    /// to, which the rows stay clear of all the same.
    held_clears: Vec<floating_tables::TableClear>,
    /// Whether frames were placed (rather than left in the text) when the
    /// paragraphs were last placed.
    placed_frames_on: bool,
}

/// Layout and labels for notes, annotations, headers and footers.
#[derive(Clone)]
struct StoryLayout {
    /// The footnotes' paragraphs laid out, the width of each, and which
    /// paragraphs each note has.
    note_layouts: Vec<ParaLayout>,
    note_widths: Vec<f32>,
    note_ranges: std::collections::HashMap<u32, std::ops::Range<usize>>,
    /// What each footnote reference shows, by note id.
    note_labels: std::sync::Arc<std::collections::HashMap<u32, String>>,
    /// The initials in each annotation mark.
    annotation_labels: std::sync::Arc<std::collections::HashMap<u32, String>>,
    notes_dirty: bool,
    /// Notes gathered at the ends of sections, placed in the text.
    endnotes: Vec<notes::EndNotes>,
    /// Header and footer layouts for Page Layout view, by story and page
    /// number (0 when the story has no page number field, so one layout
    /// serves every page).
    hf: std::collections::HashMap<(StoryId, usize, u32, i32), Vec<ParaLayout>>,
    hf_dirty: bool,
    /// What the headers in `hf` were laid out with, besides their text:
    /// when it changes they are laid out again.
    hf_basis: Option<layout_engine::HfBasis>,
    /// The page number and its format each header in `hf` was laid out
    /// with, for the ones that show it.
    hf_numbers:
        std::collections::HashMap<(StoryId, usize, u32, i32), (u32, quill_core::PageNumberFormat)>,
}

/// Transient caret formatting, composition, and editing history for this view.
struct EditingState {
    /// Format for text typed at the insertion point after a formatting
    /// command with nothing selected.
    typing_chp: Option<CharProps>,
    /// What `typing_chp` was before each formatting command at the
    /// insertion point, so Undo can take those back before anything is
    /// typed.
    caret_formats: Vec<Option<CharProps>>,
    goal_x: Option<f32>,
    caret_since: Instant,
    /// What an input method is composing at the insertion point.
    composing: Option<compose::Composing>,
    last_click: Option<(Instant, f32, f32, u32)>,
    repeat: Option<Repeatable>,
    /// Where the last few edits were, newest last, for Go Back.
    back: Vec<Position>,
    autocorrect: autocorrect::AutoCorrect,
}

/// Collapse and display state retained when switching out of Outline view.
pub struct OutlineState {
    collapsed: Vec<bool>,
    outline_dirty: bool,
    /// An empty document opened in Outline: its one paragraph shows as a
    /// heading and becomes Heading 1 when typed in, so merely looking
    /// leaves the document unchanged.
    outline_start: bool,
    /// Collapsed flags for paragraphs just moved, from the first one.
    collapse_after: Option<(usize, Vec<bool>)>,
    pub first_line_only: bool,
    pub show_formatting: bool,
    /// ⌘⌥T was pressed: the next key is an outline command.
    pub outline_prefix: bool,
}

/// A number no view has had before, for `text_generation` and
/// `geometry_generation`. The Mac accessibility mirror keeps what it built
/// until these change, and a split window's two panes must not look alike.
pub fn next_generation() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl DocView {
    pub fn new(doc: Document, title: String) -> Self {
        let status_paras = quill_core::text::StatusCounts::new(&doc);
        let status_count = status_paras.count(&doc);
        DocView {
            doc,
            status_count,
            status_paras,
            title,
            path: None,
            chosen_merge_data: None,
            path_chosen: false,
            opened_as: None,
            disk_stamp: None,
            docx_origin: None,
            recovered: false,
            sel: Selection::default(),
            upstream: false,
            show_marks: false,
            show_changes: true,
            show_comments: true,
            captions: false,
            in_pane: false,
            on_page: None,
            edited_header: None,
            caption_look: Default::default(),
            caption_lines: Vec::new(),
            comment_scale: 1.0,
            spelling: live_spelling::LiveSpelling::default(),
            list_labels: Vec::new(),
            citation_labels: Default::default(),
            citation_edit: false,
            outline: false,
            toc_refresh: None,
            word_toc_refresh: None,
            toc_stale: false,
            toc_rounds: 0,
            note_rounds: 0,
            hyph_job: None,
            page_view: false,
            md_warned: Vec::new(),
            rtf_citations_warned: false,
            odt_warned_headers: Vec::new(),
            headers_wanted: false,
            printing: false,
            print_settings: PrintSettings::default(),
            scroll_y: 0.0,
            scroll_x: 0.0,
            area: Rect::default(),
            drag: None,
            status: None,
            pasted_missing: Vec::new(),
            zotero_seen: std::cell::Cell::new(None),
            pic_drag: None,
            pic_crop: None,
            crop_held: false,
            table_drag: None,
            border_for_table: false,
            border_drag: None,
            break_menu: false,
            #[cfg(target_os = "macos")]
            grammar_mark: None,
            text_generation: next_generation(),
            geometry_generation: next_generation(),
            layout_cache: ParagraphCache {
                layouts: Vec::new(),
                drawn: Vec::new(),
                tops: Vec::new(),
                xs: Vec::new(),
                widths: Vec::new(),
                blocks: Vec::new(),
                floats: Vec::new(),
                laid_out_width: 0.0,
                display_fonts: Vec::new(),
                laid_out_hidden: false,
                laid_out_changes: true,
                laid_out_comments: true,
                laid_out_page_count: 1,
                field_pages: std::collections::HashMap::new(),
                placed_page_view: false,
                section_pads: Vec::new(),
                keep_all: false,
            },
            pagination: PaginationState::default(),
            story_layout: StoryLayout {
                note_layouts: Vec::new(),
                note_widths: Vec::new(),
                note_ranges: Default::default(),
                note_labels: Default::default(),
                annotation_labels: Default::default(),
                notes_dirty: true,
                endnotes: Vec::new(),
                hf: std::collections::HashMap::new(),
                hf_dirty: true,
                hf_basis: None,
                hf_numbers: std::collections::HashMap::new(),
            },
            editing: EditingState {
                typing_chp: None,
                caret_formats: Vec::new(),
                goal_x: None,
                caret_since: Instant::now(),
                composing: None,
                last_click: None,
                repeat: None,
                back: Vec::new(),
                autocorrect: Default::default(),
            },
            outline_state: OutlineState {
                collapsed: Vec::new(),
                outline_dirty: false,
                outline_start: false,
                collapse_after: None,
                first_line_only: false,
                show_formatting: true,
                outline_prefix: false,
            },
        }
    }

    /// Whether text draws with ligatures: Preferences on screen, the copied
    /// choice when printing.
    pub fn ligatures(&self) -> bool {
        if self.printing {
            self.print_settings.ligatures
        } else {
            quill_base::settings::with(|s| s.ligatures)
        }
    }

    /// How this window shows its text, for a copy to print the same way.
    pub fn print_look(&self) -> PrintLook {
        PrintLook {
            settings: PrintSettings::now(),
            changes: self.show_changes,
            comments: self.show_comments,
        }
    }

    /// A view that prints `doc` as the window `look` came from shows it.
    /// Call `update_layout` before drawing it.
    pub fn for_print(doc: Document, title: String, look: PrintLook) -> DocView {
        let mut view = DocView::new(doc, title).into_print();
        view.print_settings = look.settings;
        view.show_changes = look.changes;
        view.show_comments = look.comments;
        view
    }

    /// Turn an owned view into a print view without cloning its document.
    /// Call `update_layout` before drawing it. Background PDF jobs already
    /// own a stable document snapshot.
    pub fn into_print(mut self) -> DocView {
        // Print uses physical page geometry without Normal view's break markers.
        self.page_view = true;
        self.printing = true;
        self.headers_wanted = true;
        self
    }

    /// Scroll Page Layout view to the top of page `k`.
    pub fn show_page(&mut self, k: usize) {
        self.scroll_y = (self.page_top(k) - PAGE_GAP / 2.0).max(0.0);
        if self.facing_pages() {
            let left = self.page_left(k);
            if left < 0.0 || left >= self.area.w {
                self.scroll_sideways(left - PAGE_GAP);
            }
        }
    }

    /// The page (from 0) the insertion point is on.
    pub fn caret_page(&self) -> usize {
        if self.pagination.pages.is_empty()
            || self
                .layout_cache
                .layouts
                .get(self.sel.focus.para)
                .is_none_or(Option::is_none)
        {
            return 0;
        }
        let (_, top, _) = self.caret_geometry(self.sel.focus, self.upstream);
        self.on_page(top).0
    }

    /// The pages (from 1) holding a table wider than its column in a
    /// section of several columns, reaching past the space between columns
    /// so it runs over the text beside it. Quill lays a table out at its own
    /// width, so these pages may not look as the document's author meant.
    /// Needs the layout.
    pub fn wide_table_pages(&self) -> Vec<usize> {
        let doc = &self.doc;
        let mut pages: Vec<usize> = Vec::new();
        if self.pagination.pages.is_empty() || self.layout_cache.layouts.is_empty() {
            return pages;
        }
        for (k, range) in doc.sections().into_iter().enumerate() {
            let s = doc.nth_section(k);
            if s.columns < 2 {
                continue;
            }
            let column = s.column_width(self.section_text_width(s));
            for i in range {
                let p = &doc.main.paras[i];
                let Some(row) = &p.row else {
                    continue;
                };
                if p.pap.nest != 0 {
                    continue;
                }
                let right = row.indent.saturating_add(row.width());
                if right <= column + s.column_spacing {
                    continue;
                }
                let (_, top, _) = self.caret_geometry(Position::new(i, 0), false);
                let page = paginate::page_at(&self.pagination.pages, top) + 1;
                if pages.last() != Some(&page) {
                    pages.push(page);
                }
            }
        }
        pages
    }

    /// Page at the top of the viewport, independent of the insertion point.
    pub fn visible_page(&self) -> usize {
        if self.page_view {
            let (_, height) = self.page_size();
            let row = (self.scroll_y / (height + PAGE_GAP)).floor().max(0.0) as usize;
            self.page_in_row(row, self.area.w / 2.0)
        } else {
            paginate::page_at(&self.pagination.pages, self.scroll_y)
        }
        .min(self.pagination.pages.len().saturating_sub(1))
    }

    /// Select `sel`, as a dialog does after changing the text.
    pub fn set_selection(&mut self, sel: Selection) {
        self.sel = sel;
        self.clamp_selection();
        self.confine_to_comment();
        self.editing.goal_x = None;
        self.editing.typing_chp = None;
        self.reset_blink();
    }

    /// Trade this window's scroll position and selection for another
    /// window's, when the document moves between windows.
    pub fn swap_port(&mut self, port: &mut Port) {
        std::mem::swap(&mut self.scroll_y, &mut port.scroll_y);
        std::mem::swap(&mut self.scroll_x, &mut port.scroll_x);
        std::mem::swap(&mut self.sel, &mut port.sel);
        std::mem::swap(&mut self.upstream, &mut port.upstream);
        self.clamp_selection();
        self.editing.goal_x = None;
        self.drag = None;
        self.doc.break_typing();
    }

    /// Keep the selection inside the text after it was replaced underneath.
    pub fn clamp_selection(&mut self) {
        let story = &self.doc.main;
        let sel = Selection::new(story.clamp(self.sel.anchor), story.clamp(self.sel.focus));
        self.sel = sel.within(self.sel.inside);
    }

    /// Re-lay out everything, for example after Show ¶ changes hidden text.
    pub fn invalidate_layout(&mut self) {
        self.layout_cache.layouts.iter_mut().for_each(|l| *l = None);
    }

    /// Replace document-wide settings without letting callers forget undo,
    /// modified-state tracking, or layout invalidation.
    pub fn set_document_props(&mut self, label: &'static str, props: quill_core::DocumentProps) {
        if self.doc.set_document_props(label, props, self.sel) {
            self.invalidate_layout();
        }
    }

    /// Change document-wide settings through the same guarded path.
    pub fn edit_document_props(
        &mut self,
        label: &'static str,
        edit: impl FnOnce(&mut quill_core::DocumentProps),
    ) {
        let mut props = self.doc.props.clone();
        edit(&mut props);
        self.set_document_props(label, props);
    }

    /// Replace summary metadata as one undoable action.
    pub fn set_summary(&mut self, summary: quill_core::SummaryInfo) {
        self.doc.set_summary(summary, self.sel);
    }

    /// Replace the final section's settings and invalidate dependent layout.
    pub fn set_last_section(&mut self, label: &'static str, section: quill_core::SectionProps) {
        if self.doc.set_last_section(label, section, self.sel) {
            self.invalidate_layout();
        }
    }

    fn layout(&self, para: usize) -> &ParaLayout {
        self.layout_cache.layouts[para]
            .as_ref()
            .expect("layout is up to date")
    }

    pub fn page_count(&self) -> usize {
        self.pagination.pages.len()
    }

    pub fn total_height(&self) -> f32 {
        if self.page_view {
            let (_, ph) = self.page_size();
            return self.page_top(self.pagination.pages.len().saturating_sub(1)) + ph + PAGE_GAP;
        }
        self.layout_cache.tops.last().copied().unwrap_or(0.0) + TEXT_TOP + 24.0
    }

    // ----- coordinates -----
    //
    // Text is laid out in one continuous column ("document" coordinates:
    // x from the left margin, y down the column). The view places it: in
    // Normal view the column runs down the window; in Page Layout view
    // each page's share sits inside that page's margins. "View"
    // coordinates are the scrollable content's, before scrolling.

    /// Page size in points.
    pub fn page_size(&self) -> (f32, f32) {
        let p = &self.doc.props;
        (p.page_width as f32 / 20.0, p.page_height as f32 / 20.0)
    }

    /// Page Layout shows facing pairs, the first page on the right, when the
    /// document uses facing pages (Format > Document).
    pub fn facing_pages(&self) -> bool {
        self.page_view && !self.printing && self.doc.props.mirror_margins
    }

    /// Width occupied by the page or the two slots of a spread.
    pub fn page_row_width(&self) -> f32 {
        let width = self.page_size().0;
        if self.facing_pages() {
            2.0 * width
        } else {
            width
        }
    }

    /// View x of page `k`'s left edge. The first page is on the right.
    fn page_left(&self, k: usize) -> f32 {
        let edge = ((self.area.w - self.page_row_width()) / 2.0)
            .max(PAGE_GAP)
            .floor();
        let right = self.facing_pages() && k.is_multiple_of(2);
        edge + if right { self.page_size().0 } else { 0.0 } - self.scroll_x
    }

    /// View y of page `k`'s top edge.
    fn page_top(&self, k: usize) -> f32 {
        let (_, ph) = self.page_size();
        let row = if self.facing_pages() {
            k.div_ceil(2)
        } else {
            k
        };
        PAGE_GAP + row as f32 * (ph + PAGE_GAP)
    }

    fn page_in_row(&self, row: usize, x: f32) -> usize {
        if self.facing_pages() && row != 0 {
            row * 2 - usize::from(x < self.page_left(0))
        } else {
            row
        }
    }

    fn page_near(&self, x: f32, y: f32) -> usize {
        let (_, ph) = self.page_size();
        let row = ((y - PAGE_GAP / 2.0) / (ph + PAGE_GAP)).floor().max(0.0) as usize;
        self.page_in_row(row, x)
            .min(self.pagination.pages.len().saturating_sub(1))
    }

    fn page_at_window(&self, wx: f32, wy: f32) -> Option<usize> {
        if !self.page_view || self.pagination.pages.is_empty() {
            return None;
        }
        let x = wx - self.area.x;
        let y = wy - self.area.y + self.scroll_y;
        let k = self.page_near(x, y);
        let (pw, ph) = self.page_size();
        let left = self.page_left(k);
        let top = self.page_top(k);
        ((left..left + pw).contains(&x) && (top..top + ph).contains(&y)).then_some(k)
    }

    /// View x of the text's left margin.
    fn text_x(&self, page: usize) -> f32 {
        if self.page_view {
            self.page_left(page) + self.page_horizontal_margins(page).0 as f32 / 20.0
        } else {
            self.on_page.map_or(TEXT_LEFT, |p| p.left) - self.scroll_x
        }
    }

    /// The window x coordinates of the caret page's paper edges.
    pub fn paper_edges_window(&self) -> Option<(f32, f32)> {
        self.page_view.then(|| {
            let left = self.area.x + self.page_left(self.caret_page());
            (left, left + self.page_size().0)
        })
    }

    /// The window x of the caret page's left text margin, for the ruler.
    pub fn text_left_window(&self) -> f32 {
        self.area.x + self.text_x(self.caret_page())
    }

    /// View y of document y `y`.
    fn to_view(&self, y: f32) -> f32 {
        if !self.page_view || self.pagination.pages.is_empty() {
            return TEXT_TOP + y;
        }
        let (k, _, local) = self.on_page(y);
        self.page_top(k) + self.page_body_top(k) + local
    }

    /// The document point at a window position.
    fn doc_at(&self, wx: f32, wy: f32) -> (f32, f32) {
        let x = wx - self.area.x;
        let vy = wy - self.area.y + self.scroll_y;
        if !self.page_view || self.pagination.pages.is_empty() {
            return (x - self.text_x(0), vy - TEXT_TOP);
        }
        let k = self.page_near(x, vy);
        let local = vy - self.page_top(k) - self.page_body_top(k);
        self.doc_at_page(k, x - self.text_x(k), local)
    }

    /// Window position of document point (x, y).
    fn to_window(&self, x: f32, y: f32) -> (f32, f32) {
        let (k, dx) = if self.page_view {
            let (k, dx, _) = self.on_page(y);
            (k, dx)
        } else {
            (0, 0.0)
        };
        (
            self.area.x + self.text_x(k) + x + dx,
            self.area.y - self.scroll_y + self.to_view(y),
        )
    }

    /// Caret position for `pos` in document coordinates: x, line top, height.
    fn caret_geometry(&self, pos: Position, upstream: bool) -> (f32, f32, f32) {
        let l = self.layout(pos.para);
        let (li, x) = l.caret(pos.offset, upstream);
        let line = &l.lines[li];
        let mut top = self.layout_cache.tops[pos.para] + line.top;
        // Pagination omits the empty line after a trailing page break
        // when another paragraph follows. Its spacing can leave the
        // caret on the old page, so put it at the next block's start.
        if self.page_view
            && pos.para + 1 < self.layout_cache.layouts.len()
            && li + 1 == l.lines.len()
            && line.start == line.end
            && li > 0
            && l.lines[li - 1].hard_break
        {
            top = self.layout_cache.tops[pos.para + 1];
        }
        (self.layout_cache.xs[pos.para] + x, top, line.height)
    }

    /// What turns the mirror's unscrolled view coordinates into window
    /// coordinates: the text area's corner less the scroll.
    #[cfg(target_os = "macos")]
    pub fn mirror_shift(&self) -> (f32, f32) {
        (self.area.x - self.scroll_x, self.area.y - self.scroll_y)
    }

    /// What the mirror's line positions depend on besides the layout: the
    /// view's width (pages are centered in it) and how pages are shown.
    #[cfg(target_os = "macos")]
    pub fn mirror_basis(&self) -> (u64, u32, bool, bool) {
        (
            self.geometry_generation,
            self.area.w.to_bits(),
            self.page_view,
            self.facing_pages(),
        )
    }

    /// What layout leaves out just now, and so the mirror must too.
    #[cfg(target_os = "macos")]
    pub fn mirror_hides(&self) -> Hides {
        Hides {
            hidden_text: !self.layout_cache.laid_out_hidden,
            deletions: !self.layout_cache.laid_out_changes,
            comment_marks: !self.layout_cache.laid_out_comments,
        }
    }

    /// The paragraphs last drawn, for the mirror's glyph positions.
    #[cfg(target_os = "macos")]
    pub fn drawn_paragraphs(&self) -> &[(usize, usize)] {
        &self.layout_cache.drawn
    }

    /// Window position of document point (x, y) before scrolling.
    #[cfg(target_os = "macos")]
    fn to_unscrolled(&self, x: f32, y: f32) -> (f32, f32) {
        let (wx, wy) = self.to_window(x, y);
        let (sx, sy) = self.mirror_shift();
        (wx - sx, wy - sy)
    }

    /// The laid-out lines of paragraph `para`, for the Mac accessibility
    /// mirror. None while the paragraph has no layout.
    #[cfg(target_os = "macos")]
    pub fn line_boxes(&self, para: usize) -> Option<impl Iterator<Item = LineBox> + '_> {
        let l = self.layout_cache.layouts.get(para)?.as_ref()?;
        Some(l.lines.iter().map(move |line| {
            let (x, y) = self.to_unscrolled(
                self.layout_cache.xs[para] + line.left,
                self.layout_cache.tops[para] + line.top,
            );
            let (end_x, _) = self.to_unscrolled(
                self.layout_cache.xs[para] + line.end_x,
                self.layout_cache.tops[para] + line.top,
            );
            LineBox {
                start: line.start,
                end: line.end,
                x,
                y,
                width: (end_x - x).max(1.0),
                height: line.height,
            }
        }))
    }

    /// Each glyph's byte offset and unscrolled x on line `line` of paragraph
    /// `para`. Empty when the paragraph's glyphs were dropped to save memory.
    #[cfg(target_os = "macos")]
    pub fn line_glyph_xs(&self, para: usize, line: usize) -> Vec<(usize, f32)> {
        let Some(Some(l)) = self.layout_cache.layouts.get(para) else {
            return Vec::new();
        };
        let Some(ln) = l.lines.get(line) else {
            return Vec::new();
        };
        l.line_glyphs(ln)
            .iter()
            .map(|g| {
                let (gx, _) = self.to_unscrolled(
                    self.layout_cache.xs[para] + g.x,
                    self.layout_cache.tops[para] + ln.top,
                );
                (g.offset as usize, gx)
            })
            .collect()
    }

    /// The text position under a point in window coordinates.
    pub fn hit(&self, wx: f32, wy: f32) -> (Position, bool) {
        let (x, y) = self.doc_at(wx, wy);
        self.hit_doc(x, y)
    }

    /// The paragraph of block `bi` at document point (x, y): in a table
    /// row, the one in the cell under the point.
    fn para_in_block(&self, blocks: &[Block], bi: usize, x: f32, y: f32) -> usize {
        let b = &blocks[bi];
        match &b.row {
            None => b.first,
            Some(row) => {
                // The cell under x (or the nearest), then its paragraph.
                let k = row
                    .cells
                    .iter()
                    .position(|c| x < c.3)
                    .unwrap_or(row.cells.len() - 1);
                let (mut a, mut last, _, _) = row.cells[k];
                // Under the top of a vertical merge: the top cell, which
                // holds the text.
                if row.joined_above.get(k).copied().unwrap_or(false) {
                    let left = row.cells[k].2;
                    for above in blocks[..bi].iter().rev() {
                        let Some(r) = &above.row else {
                            break;
                        };
                        let Some(j) = r.cells.iter().position(|c| (c.2 - left).abs() < 1.0) else {
                            break;
                        };
                        (a, last) = (r.cells[j].0, r.cells[j].1);
                        if !r.joined_above.get(j).copied().unwrap_or(false) {
                            break;
                        }
                    }
                }
                // A table in that cell, under the point: its cell instead,
                // and so on inwards.
                let mut level = 1;
                while let Some(inner) = row.nested.iter().find(|n| {
                    n.level == level + 1
                        && n.first >= a
                        && n.last <= last
                        && n.top <= y
                        && y < n.top + n.height
                }) {
                    let cells = &inner.geom.cells;
                    let k = cells
                        .iter()
                        .position(|c| x < c.3)
                        .unwrap_or(cells.len() - 1);
                    (a, last) = (cells[k].0, cells[k].1);
                    level += 1;
                }
                (a..=last)
                    .rev()
                    .find(|&p| self.layout_cache.tops[p] <= y)
                    .unwrap_or(a)
            }
        }
    }

    /// The text position at document point (x, y).
    fn hit_doc(&self, x: f32, y: f32) -> (Position, bool) {
        if y < 0.0 {
            return (Position::new(0, 0), false);
        }
        let n = self.layout_cache.layouts.len();
        if let Some(para) = self.frame_at(x, y) {
            let l = self.layout(para);
            let li = l.line_at_y(y - self.layout_cache.tops[para]);
            let (offset, upstream) = l.hit(li, x - self.layout_cache.xs[para]);
            return (Position::new(para, offset), upstream);
        }
        let bi = self.block_at(y);
        let para = self.para_in_block(&self.layout_cache.blocks, bi, x, y);
        let l = self.layout(para);
        let ly = y - self.layout_cache.tops[para];
        if ly > l.height && para == n - 1 {
            let end = self.doc.main.end();
            return (end, false);
        }
        let li = l.line_at_y(ly);
        let (offset, upstream) = l.hit(li, x - self.layout_cache.xs[para]);
        (Position::new(para, offset), upstream)
    }

    // ----- scrolling -----

    /// How wide the page or text is to be shown, in view units.
    pub fn content_width(&self) -> f32 {
        if self.page_view {
            self.page_row_width() + 2.0 * PAGE_GAP
        } else {
            self.layout_cache.laid_out_width + TEXT_LEFT + 24.0
        }
    }

    pub fn max_scroll_x(&self) -> f32 {
        (self.content_width() - self.area.w).max(0.0)
    }

    pub fn scroll_sideways(&mut self, dx: f32) {
        if dx.is_finite() {
            self.scroll_x = (self.scroll_x + dx).clamp(0.0, self.max_scroll_x());
        }
    }

    pub fn scroll_by(&mut self, dy: f32) {
        let max = (self.total_height() - self.area.h).max(0.0);
        self.scroll_y = (self.scroll_y + dy).clamp(0.0, max);
    }

    pub fn max_scroll(&self) -> f32 {
        (self.total_height() - self.area.h).max(0.0)
    }

    /// Scroll so the middle of the window stays on the same spot of the
    /// document when the zoom goes from `old` to `new`. The area is still
    /// the old zoom's: the window is the same size, so it covers
    /// `old / new` as much of the document afterwards.
    pub fn zoom_around_center(&mut self, old: f32, new: f32) {
        if !(old > 0.0 && new > 0.0 && old.is_finite() && new.is_finite()) || self.area.h <= 0.0 {
            return;
        }
        let ratio = old / new;
        self.scroll_y = (self.scroll_y + self.area.h / 2.0 * (1.0 - ratio)).max(0.0);
        if self.page_view {
            let pw = self.page_row_width();
            let centered = |w: f32| ((w - pw) / 2.0).max(PAGE_GAP).floor();
            let (before, after) = (self.area.w, self.area.w * ratio);
            // How far the middle of the window is from the page's left edge.
            let from_edge = before / 2.0 - (centered(before) - self.scroll_x);
            let most = (pw + 2.0 * PAGE_GAP - after).max(0.0);
            self.scroll_x = (centered(after) - after / 2.0 + from_edge).clamp(0.0, most);
        }
    }

    /// Scroll so the selection's moving end is on screen.
    pub fn scroll_to_caret(&mut self) {
        if self.layout_cache.layouts.is_empty()
            || self.layout_cache.layouts.iter().any(Option::is_none)
            || self.area.h <= 0.0
        {
            return;
        }
        // Geometry excludes scrolling. Reveal the moving endpoint horizontally too.
        let (x, y, h) = self.caret_geometry(self.sel.focus, self.upstream);
        self.scroll_sideways(0.0);
        let visible_x = self.to_window(x, y).0;
        if visible_x < self.area.x + 8.0 {
            self.scroll_sideways(visible_x - self.area.x - 8.0);
        } else if visible_x > self.area.right() - 8.0 {
            self.scroll_sideways(visible_x - self.area.right() + 8.0);
        }
        let y = self.to_view(y);
        let top = self.scroll_y;
        let view = self.area.h;
        if y < top {
            self.scroll_y = (y - view / 3.0).max(0.0);
        } else if y + h > top + view {
            self.scroll_y = y + h - view * 2.0 / 3.0;
        }
        self.scroll_y = self.scroll_y.clamp(0.0, self.max_scroll());
    }

    /// Whether the insertion point's line is in the part of the document that
    /// shows. Text not laid out yet has no insertion point to see.
    pub fn caret_in_sight(&self) -> bool {
        if self.layout_cache.layouts.is_empty()
            || self.layout_cache.layouts.iter().any(Option::is_none)
        {
            return false;
        }
        let (_, y, h) = self.caret_geometry(self.sel.focus, self.upstream);
        let y = self.to_view(y);
        y + h > self.scroll_y && y < self.scroll_y + self.area.h
    }

    // ----- mouse -----

    /// A secondary click keeps a selection when invoked inside it and never
    /// participates in the primary button's double/triple-click sequence.
    pub fn context_at(&mut self, pos: Position, upstream: bool) {
        let (start, end) = self.sel.range();
        let inside = match self.selected_cells() {
            Some(_) => self.in_selected_cells(pos),
            None => !self.sel.is_empty() && start <= pos && pos < end,
        };
        if !inside {
            self.sel = self.doc.moved_to(pos, Selection::caret(pos));
            self.upstream = upstream;
            self.editing.typing_chp = None;
            self.editing.goal_x = None;
            self.doc.break_typing();
        }
        self.editing.last_click = None;
        self.drag = None;
        self.reset_blink();
    }

    pub fn mouse_down(&mut self, wx: f32, wy: f32, shift: bool, cmd: bool) {
        self.mouse_down_inner(wx, wy, shift, cmd);
        self.confine_to_comment();
    }

    fn mouse_down_inner(&mut self, wx: f32, wy: f32, shift: bool, cmd: bool) {
        self.status = None;
        let now = Instant::now();
        let count = match self.editing.last_click {
            Some((t, x, y, n))
                if now - t < MULTI_CLICK && (x - wx).abs() < 4.0 && (y - wy).abs() < 4.0 =>
            {
                n + 1
            }
            _ => 1,
        };
        self.editing.last_click = Some((now, wx, wy, count));
        // ⌘-click on a picture's own link follows it, as on linked text
        // below; the picture is not selected.
        if count == 1 && cmd && !shift && self.picture_link_click(wx, wy) {
            return;
        }
        if count == 1
            && (self.picture_mouse_down(wx, wy, cmd)
                || self.table_mouse_down(wx, wy)
                || self.border_mouse_down(wx, wy))
        {
            return;
        }
        if self.outline {
            let (x, y) = self.doc_at(wx, wy);
            if let Some(i) = self.symbol_at(x, y) {
                self.drag = None;
                self.symbol_click(i, count >= 2);
                return;
            }
        }
        self.editing.goal_x = None;
        self.editing.typing_chp = None;
        self.doc.break_typing();
        let (pos, upstream) = self.hit(wx, wy);
        // A double-click on a citation selects it and asks for its dialog.
        if count == 2
            && !shift
            && !cmd
            && let Some((_, at)) = self.citation_at_point(wx, wy, pos)
        {
            let end = Position::new(at.para, at.offset + chars::CITATION.len_utf8());
            self.sel = Selection::new(at, end);
            self.citation_edit = true;
            self.drag = None;
            self.reset_blink();
            return;
        }
        let in_bar = !self.captions
            && wx
                < self.area.x
                    + self
                        .text_x(self.page_near(wx - self.area.x, wy - self.area.y + self.scroll_y))
                    - 2.0;
        // A live table of contents is one object: a click selects it all.
        if count == 1
            && !shift
            && !cmd
            && self.doc.props.live_toc.is_some()
            && let Some(range) = self.doc.existing_toc()
            && range.contains(&pos.para)
        {
            self.sel = Selection::new(Position::new(range.start, 0), Position::new(range.end, 0));
            self.drag = None;
            self.status = Some("Table of contents: right-click for options".into());
            self.reset_blink();
            return;
        }
        // ⌘-click on a link follows it, as in today's Word; anywhere else
        // it selects the sentence, as in the original.
        if cmd
            && !shift
            && !in_bar
            && count == 1
            && let Some(url) = self.link_url_near(pos)
        {
            self.open_link(&url);
            self.drag = None;
            return;
        }
        let story = &self.doc.main;
        let (unit, range) = if in_bar {
            if cmd {
                (DragUnit::Line, (story.start(), story.end()))
            } else if count >= 2 {
                (DragUnit::Para, story.paragraph_range(pos.para))
            } else {
                (DragUnit::Line, self.line_range(pos, upstream))
            }
        } else if cmd {
            (DragUnit::Word, story.sentence_at(pos))
        } else {
            // Decided 2026-10-30 (Lucas): dragging after a double or triple
            // click grows the selection a character at a time, not a word or
            // paragraph at a time; the word or paragraph stays selected.
            match count {
                1 => (DragUnit::Char, (pos, pos)),
                2 => {
                    let word = self.word_clicked(pos, upstream, (wx, wy));
                    (DragUnit::Char, word.range())
                }
                _ => (DragUnit::Char, story.paragraph_range(pos.para)),
            }
        };
        if shift {
            let anchor = self.sel.anchor;
            let focus = if range.0 < anchor { range.0 } else { range.1 };
            self.sel = Selection::new(anchor, focus);
            self.drag = Some((unit, Selection::caret(anchor)));
        } else {
            self.sel = Selection::new(range.0, range.1);
            self.drag = Some((unit, self.sel));
            if self.sel.is_empty() {
                self.sel = self.clicked_at(range.0, upstream, (wx, wy));
                self.drag = Some((unit, Selection::caret(self.sel.focus)));
            }
        }
        self.upstream = upstream && self.sel.is_empty();
        self.reset_blink();
    }

    pub fn mouse_drag(&mut self, wx: f32, wy: f32) {
        self.mouse_drag_inner(wx, wy);
        self.confine_to_comment();
    }

    fn mouse_drag_inner(&mut self, wx: f32, wy: f32) {
        if self.picture_drag(wx, wy)
            || self.table_mouse_drag(wx, wy)
            || self.border_mouse_drag(wx, wy)
        {
            return;
        }
        let Some((unit, origin)) = self.drag else {
            return;
        };
        let (pos, upstream) = self.hit(wx, wy);
        // Over the box of a field with nothing in it, that is the place.
        let at = self.clicked_at(pos, upstream, (wx, wy));
        let pos = if unit == DragUnit::Char {
            at.focus
        } else {
            pos
        };
        let story = &self.doc.main;
        let (s, e) = match unit {
            DragUnit::Char => (pos, pos),
            DragUnit::Word => self.word_clicked(pos, upstream, (wx, wy)).range(),
            DragUnit::Para => story.paragraph_range(pos.para),
            DragUnit::Line => self.line_range(pos, upstream),
        };
        let (os, oe) = origin.range();
        self.sel = if s < os {
            Selection::new(oe, s)
        } else {
            Selection::new(os, e.max(oe))
        };
        // A press that moved a little is still a click.
        if self.sel.is_empty() {
            self.sel = self.sel.within(at.inside);
        }
        self.upstream = upstream && self.sel.is_empty();
        self.reset_blink();
    }

    pub fn mouse_up(&mut self) {
        self.drag = None;
        self.picture_mouse_up();
        self.table_mouse_up();
        self.border_mouse_up();
        self.confine_to_comment();
    }

    /// Whether a picture's handle is being dragged.
    pub fn picture_dragging(&self) -> bool {
        self.pic_drag.is_some()
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some()
            || self.pic_drag.is_some()
            || self.table_drag.is_some()
            || self.border_drag.is_some()
    }

    /// The whole line around `pos`, as clicking in the selection bar picks.
    fn line_range(&self, pos: Position, upstream: bool) -> (Position, Position) {
        let l = self.layout(pos.para);
        let li = l.line_of(pos.offset, upstream);
        let line = &l.lines[li];
        let start = Position::new(pos.para, line.start);
        let end = if li + 1 == l.lines.len() {
            self.doc
                .main
                .next_char(Position::new(pos.para, self.doc.main.paras[pos.para].len()))
        } else {
            Position::new(pos.para, line.end)
        };
        (start, end)
    }
}

/// A page number as Section > Page Numbers > Format writes it.
/// Layout options for the fields on page `page`: its number, and today's
/// date and time.
pub fn fields(page: u32) -> LayoutOptions {
    let now = quill_base::clock::now();
    LayoutOptions {
        page_number: page,
        date: now.date(),
        time: now.time(),
        ..LayoutOptions::default()
    }
}

#[cfg(test)]
mod tests;
