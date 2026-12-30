//! The document and every edit that changes it.
//!
//! All changes go through `splice`, which replaces a range of paragraphs in
//! a story. That one primitive gives undo, redo and the change log the
//! layout cache uses, so no edit can forget either.

use crate::bookmark::Bookmarks;
use crate::control::{Control, ControlId, Refusal};
use crate::para::{Mark, Paragraph};
use crate::picture::Object;
use crate::props::{Rgb, Twips};
use crate::story::{Selection, Story};
use crate::styles::StyleSheet;

mod controls;
mod formatting;
mod history;
mod objects;
mod pane;
mod replaced;
mod saved;
mod sections;
mod stories;
mod style_sheet;
mod text;

use formatting::intern;
use history::History;

/// Which story an edit applies to: the main text, one of the headers and
/// footers, or the footnotes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum StoryId {
    #[default]
    Main,
    Header,
    Footer,
    FirstHeader,
    FirstFooter,
    EvenHeader,
    EvenFooter,
    /// Every footnote's text, in the order of the references.
    Notes,
    /// Every annotation's text, in the order of the marks.
    Annotations,
}

impl StoryId {
    /// The headers and footers, in the order `Document::headers` keeps them.
    pub const HEADERS: [StoryId; 6] = [
        StoryId::Header,
        StoryId::Footer,
        StoryId::FirstHeader,
        StoryId::FirstFooter,
        StoryId::EvenHeader,
        StoryId::EvenFooter,
    ];

    pub fn is_footer(self) -> bool {
        matches!(
            self,
            StoryId::Footer | StoryId::FirstFooter | StoryId::EvenFooter
        )
    }

    /// The name the original gives the pane, as in "Untitled1:Header".
    pub fn name(self) -> &'static str {
        match self {
            StoryId::Main => "",
            StoryId::Header => "Header",
            StoryId::Footer => "Footer",
            StoryId::FirstHeader => "First Header",
            StoryId::FirstFooter => "First Footer",
            StoryId::EvenHeader => "Even Header",
            StoryId::EvenFooter => "Even Footer",
            StoryId::Notes => "Footnotes",
            StoryId::Annotations => "Comments",
        }
    }

    /// The place of a header or footer in `HEADERS`, None for the other
    /// stories.
    pub fn header_index_checked(self) -> Option<usize> {
        StoryId::HEADERS.iter().position(|&s| s == self)
    }

    pub fn header_index(self) -> usize {
        StoryId::HEADERS
            .iter()
            .position(|&s| s == self)
            .unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FootnotePosition {
    #[default]
    BottomOfPage,
    BeneathText,
    EndOfSection,
    EndOfDocument,
}

/// Where a section starts (Format > Section > Start).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SectionStart {
    #[default]
    NoBreak,
    NewColumn,
    NewPage,
    EvenPage,
    OddPage,
}

/// Section > Line Numbers: when the count starts again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LineNumbering {
    #[default]
    Off,
    ByPage,
    BySection,
    Continuous,
}

/// How page numbers are written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PageNumberFormat {
    #[default]
    Arabic,
    UpperRoman,
    LowerRoman,
    UpperLetter,
    LowerLetter,
}

impl PageNumberFormat {
    /// Page number `n` written in this format.
    pub fn text(self, n: u32) -> String {
        use PageNumberFormat as F;
        let letters = |upper: bool| {
            // A..Z, then AA..ZZ, as the original counts.
            let n = n.max(1) - 1;
            let c = (b'A' + (n % 26) as u8) as char;
            let s: String = std::iter::repeat_n(c, (n / 26 + 1) as usize).collect();
            if upper { s } else { s.to_lowercase() }
        };
        let roman = |upper: bool| {
            let mut n = n.max(1);
            let mut s = String::new();
            for (v, r) in [
                (1000, "M"),
                (900, "CM"),
                (500, "D"),
                (400, "CD"),
                (100, "C"),
                (90, "XC"),
                (50, "L"),
                (40, "XL"),
                (10, "X"),
                (9, "IX"),
                (5, "V"),
                (4, "IV"),
                (1, "I"),
            ] {
                while n >= v {
                    s.push_str(r);
                    n -= v;
                }
            }
            if upper { s } else { s.to_lowercase() }
        };
        match self {
            F::Arabic => n.to_string(),
            F::UpperRoman => roman(true),
            F::LowerRoman => roman(false),
            F::UpperLetter => letters(true),
            F::LowerLetter => letters(false),
        }
    }
}

/// Section margin distances in twips. Negative top and bottom values
/// are exact distances, allowing headers or footers to overlap the body.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SectionMargins {
    pub left: Twips,
    pub right: Twips,
    pub top: Twips,
    pub bottom: Twips,
    pub gutter: Twips,
}

impl SectionMargins {
    pub fn page_margins(self, mirror: bool, page: usize) -> (Twips, Twips) {
        let inside = self.left.saturating_add(self.gutter);
        if mirror && page % 2 == 1 {
            (self.right, inside)
        } else {
            (inside, self.right)
        }
    }

    pub fn text_width(self, page_width: Twips) -> Twips {
        page_width
            .saturating_sub(self.left)
            .saturating_sub(self.right)
            .saturating_sub(self.gutter)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PageBorderDisplay {
    #[default]
    All,
    First,
    ExceptFirst,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PageBorderLine {
    /// The DOCX style name. Decorative styles can survive a save even
    /// when the renderer has no artwork for them.
    pub style: String,
    /// None uses the automatic color.
    pub color: Option<Rgb>,
    /// Eighths of a point for line styles, whole points for art.
    pub size: u16,
    /// Distance from the reference edge, in points.
    pub space: u16,
    pub shadow: bool,
}

impl PageBorderLine {
    /// A page border side drawn like a paragraph or table line: the same
    /// styles, in the same eighths of a point.
    pub fn from_style(
        style: crate::props::BorderStyle,
        eighths: u8,
        color: Option<Rgb>,
        space: u16,
        shadow: bool,
    ) -> Self {
        PageBorderLine {
            style: style.docx_name().to_owned(),
            color,
            size: u16::from(eighths),
            space,
            shadow,
        }
    }

    /// The line style, or None for a decorative art border.
    pub fn line_style(&self) -> Option<crate::props::BorderStyle> {
        crate::props::BorderStyle::from_docx_name(&self.style)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PageBorders {
    /// Top, left, bottom and right sides, in DOCX order.
    pub sides: [Option<PageBorderLine>; 4],
    pub display: PageBorderDisplay,
    pub from_page_edge: bool,
    pub behind_text: bool,
}

/// Format > Section settings. Each section break carries the settings of
/// the section it ends; the last section's are `Document::section`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SectionProps {
    pub start: SectionStart,
    pub columns: u16,
    pub column_spacing: Twips,
    /// None uses the document margins.
    pub margins: Option<SectionMargins>,
    pub page_borders: Option<Box<PageBorders>>,
    /// Header distance from the top of the page, footer from the bottom.
    pub header_from_top: Twips,
    pub footer_from_bottom: Twips,
    pub different_first_page: bool,
    pub page_number_format: PageNumberFormat,
    pub restart_page_numbers: bool,
    pub page_number_start: u32,
    /// Page numbers printed in the margin without a header or footer.
    pub margin_page_numbers: bool,
    pub page_number_from_top: Twips,
    pub page_number_from_right: Twips,
    /// Line numbers in the left margin, every `line_count_by` lines,
    /// `line_from_text` from the text (None for the original's automatic 0.25 in).
    pub line_numbers: LineNumbering,
    pub line_count_by: u16,
    pub line_from_text: Option<Twips>,
    /// This section's own headers and footers, in `StoryId::HEADERS`
    /// order, or None for Same as Previous: the nearest section before
    /// with its own. The first section's are `Document::headers`, so this
    /// is None there.
    pub headers: Option<std::sync::Arc<Vec<Story>>>,
    /// Word's settings for the section that Quill has nothing for: their number
    /// in `crate::word_settings`, or zero.
    pub word: u32,
}

impl SectionProps {
    pub fn effective_margins(&self, doc: &DocumentProps) -> SectionMargins {
        self.margins.unwrap_or_else(|| doc.margins())
    }

    /// The width of one of this section's columns, in a text area `width`
    /// wide.
    pub fn column_width(&self, width: Twips) -> Twips {
        let n = self.columns.max(1) as Twips;
        ((width - (n - 1) * self.column_spacing) / n).max(144)
    }
}

impl Default for SectionProps {
    /// The original's defaults, as its Section dialog shows them.
    fn default() -> Self {
        SectionProps {
            start: SectionStart::NoBreak,
            columns: 1,
            column_spacing: 720,
            margins: None,
            page_borders: None,
            header_from_top: 720,
            footer_from_bottom: 720,
            different_first_page: false,
            page_number_format: PageNumberFormat::Arabic,
            restart_page_numbers: false,
            page_number_start: 1,
            margin_page_numbers: false,
            page_number_from_top: 720,
            page_number_from_right: 720,
            line_numbers: LineNumbering::Off,
            line_count_by: 1,
            line_from_text: None,
            headers: None,
            word: 0,
        }
    }
}

/// Format > Document settings, plus the page size from Page Setup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentProps {
    pub page_width: Twips,
    pub page_height: Twips,
    pub margin_left: Twips,
    pub margin_right: Twips,
    pub margin_top: Twips,
    pub margin_bottom: Twips,
    /// "Exactly" instead of "At Least" for the top and bottom margins.
    pub top_exact: bool,
    pub bottom_exact: bool,
    pub gutter: Twips,
    /// Facing pages (Format > Document): the margins are inside and outside,
    /// and Page Layout shows facing pairs.
    pub mirror_margins: bool,
    pub default_tab: Twips,
    pub even_odd_headers: bool,
    pub footnote_position: FootnotePosition,
    pub footnote_restart_each_page: bool,
    pub footnote_start: u16,
    /// Record insertions, deletions and format changes as tracked changes
    /// (Tools > Track Changes).
    pub track_changes: bool,
    /// The table of contents at the start is live: Quill keeps its entries
    /// and page numbers up to date, made with these settings. None once it
    /// is made editable, or when there is none.
    pub live_toc: Option<crate::contents::TocOptions>,
    /// The style citations and the bibliography follow.
    pub citation_style: crate::bibstyle::BibStyle,
    /// The bibliography at the end is live: Update Bibliography makes it
    /// again with these settings. None when there is none.
    pub bibliography: Option<crate::sources::BibliographyOptions>,
    /// Zotero's own settings for the document (its citation style and
    /// preferences), kept for it as it gave them. Empty when there are none.
    pub zotero_data: String,
    /// The version of Word whose layout rules Word follows for the document
    /// (`compatibilityMode` in a .docx): 11 for Word 2003, 12, 14 or 15.
    /// Kept so that Word lays the document out as it did before. Quill's own
    /// layout does not use it.
    pub word_mode: u8,
    /// The view the document was saved in, to open it in again. None for
    /// a new document, or a file that does not say.
    pub view: Option<SavedView>,
    /// A template, saved as .qwt: opening it starts a new Untitled copy, and
    /// the file itself is left as it was.
    pub template: bool,
    /// The window the document was saved from, to open it in again. None
    /// for a new document, or a file that does not say: only .qwp and .qwt
    /// keep it.
    pub window: Option<SavedWindow>,
    /// Word's settings for the document that Quill has nothing for: their number
    /// in `crate::word_settings`, or zero.
    pub word: u32,
}

/// Where a document's window was and how it was zoomed when it was saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SavedWindow {
    /// Left, top, width and height in points, from the window's outer
    /// corner. None for a full-screen window, whose size is the screen's.
    pub frame: Option<[i32; 4]>,
    /// The zoom, in hundredths of a percent (15000 is 150%).
    pub zoom: u32,
}

/// A view a document can be saved in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SavedView {
    Normal,
    Outline,
    PageLayout,
}

impl DocumentProps {
    /// Word 2003's layout, the oldest `word_mode`.
    pub const OLDEST_WORD_MODE: u8 = 11;
    /// The layout of Word 2007, which Word gives a .docx that names none.
    pub const UNNAMED_WORD_MODE: u8 = 12;
    /// The layout of Word 2013 and every later Word: what a new document has.
    pub const NEWEST_WORD_MODE: u8 = 15;

    pub fn margins(&self) -> SectionMargins {
        SectionMargins {
            left: self.margin_left,
            right: self.margin_right,
            top: if self.top_exact {
                -self.margin_top
            } else {
                self.margin_top
            },
            bottom: if self.bottom_exact {
                -self.margin_bottom
            } else {
                self.margin_bottom
            },
            gutter: self.gutter,
        }
    }

    /// Take the paper and margins from `from`: for a file whose format has
    /// no page of its own, which opens on the person's default paper.
    pub fn take_paper(&mut self, from: &DocumentProps) {
        self.page_width = from.page_width;
        self.page_height = from.page_height;
        self.margin_left = from.margin_left;
        self.margin_right = from.margin_right;
        self.margin_top = from.margin_top;
        self.margin_bottom = from.margin_bottom;
        self.top_exact = from.top_exact;
        self.bottom_exact = from.bottom_exact;
        self.gutter = from.gutter;
        self.mirror_margins = from.mirror_margins;
    }
}

impl Default for DocumentProps {
    /// The original's defaults: US Letter, 1.25 in left and right margins, 1 in
    /// top and bottom, tabs every half inch.
    fn default() -> Self {
        DocumentProps {
            page_width: 12240,
            page_height: 15840,
            margin_left: 1800,
            margin_right: 1800,
            margin_top: 1440,
            margin_bottom: 1440,
            top_exact: false,
            bottom_exact: false,
            gutter: 0,
            mirror_margins: false,
            default_tab: 720,
            even_odd_headers: false,
            footnote_position: FootnotePosition::BottomOfPage,
            footnote_restart_each_page: false,
            footnote_start: 1,
            track_changes: false,
            live_toc: None,
            citation_style: Default::default(),
            bibliography: None,
            zotero_data: String::new(),
            word_mode: Self::NEWEST_WORD_MODE,
            view: None,
            template: false,
            window: None,
            word: 0,
        }
    }
}

impl DocumentProps {
    /// Physical left and right margins including the binding gutter, for a
    /// zero-based page index. The first sheet is a right-hand page.
    pub fn page_margins(&self, page: usize) -> (Twips, Twips) {
        self.margins().page_margins(self.mirror_margins, page)
    }

    /// Width available for text between the margins.
    pub fn text_width(&self) -> Twips {
        self.margins().text_width(self.page_width)
    }

    /// Turn facing pages on or off. Turning it off makes the two margins
    /// equal and folds the gutter into them, so the text width is the same
    /// and the text does not reflow. Turning it on keeps the margins as they
    /// are, which leaves the text width unchanged too.
    pub fn set_facing_pages(&mut self, on: bool) {
        if self.mirror_margins == on {
            return;
        }
        if !on {
            // Split the total across both sides. An odd twip goes to the
            // left, so the total, and with it the text width, stays exact.
            let total = self
                .margin_left
                .saturating_add(self.margin_right)
                .saturating_add(self.gutter);
            let half = total / 2;
            self.margin_left = total - half;
            self.margin_right = half;
            self.gutter = 0;
        }
        self.mirror_margins = on;
    }
}

/// File > Properties.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SummaryInfo {
    pub title: String,
    pub subject: String,
    pub author: String,
    pub version: String,
    pub keywords: String,
}

/// A run of paragraphs that changed: `removed` paragraphs starting at
/// `first` were replaced by `inserted` new ones. The layout cache replays
/// these to stay in step with the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    pub story: StoryId,
    pub first: usize,
    pub removed: usize,
    pub inserted: usize,
}

/// Copied or cut content, ready to paste.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fragment {
    pub paras: Vec<Paragraph>,
    /// True when the last paragraph's mark is part of the fragment. When
    /// false, the last paragraph is a piece of text that joins whatever it
    /// is pasted into.
    pub ends_with_mark: bool,
    /// True when the copy ran to the end of its story and so took the
    /// whole of the last paragraph, whose mark cannot be selected. Pasted
    /// on an empty paragraph, that paragraph keeps its own format, as a
    /// Select All copy does in Word.
    pub to_end: bool,
    /// The pictures its object characters name, by their id in the
    /// document they came from.
    pub objects: Vec<(u32, Object)>,
    /// The footnotes and annotations its references name.
    pub notes: Vec<crate::notes::NoteCopy>,
    /// The citations its citation marks name, by their id in the document
    /// they came from, and the sources those cite.
    pub citations: Vec<crate::sources::CitationCopy>,
    pub sources: Vec<crate::sources::Source>,
}

impl Fragment {
    /// The text, with tracked changes taken as accepted.
    pub fn plain_text(&self) -> String {
        let mut out = String::new();
        let paras = crate::tracking::accepted(&self.paras);
        for (i, p) in paras.iter().enumerate() {
            out.push_str(&p.text);
            if i + 1 < paras.len() || self.ends_with_mark {
                // A table copies as tab-separated rows, the way a
                // spreadsheet takes it; a second paragraph in a cell
                // gives way to a space so the row stays on one line.
                match p.mark {
                    // A table in a cell reads as part of the cell's text.
                    Mark::CellEnd | Mark::RowEnd if p.pap.nest > 0 => out.push(' '),
                    Mark::CellEnd => {
                        if paras.get(i + 1).is_none_or(|n| n.mark != Mark::RowEnd) {
                            out.push('\t');
                        }
                    }
                    Mark::RowEnd => out.push('\n'),
                    _ if p.pap.in_table => out.push(' '),
                    _ => out.push('\n'),
                }
            }
        }
        out
    }
}

pub const TYPING: &str = "Typing";

#[derive(Clone, Debug)]
pub struct Document {
    pub main: Story,
    /// Font names; `CharProps::font` indexes this.
    pub fonts: Vec<String>,
    /// Display-only alternatives from a Word font table or for code (see
    /// `code_font_id`), keyed by the original font name in lowercase. Character runs still use fonts.
    pub font_alternates: std::collections::BTreeMap<String, String>,
    pub styles: StyleSheet,
    pub props: DocumentProps,
    pub section: SectionProps,
    /// The first section's headers and footers, in `StoryId::HEADERS`
    /// order (later sections have their own, or share; see
    /// `SectionProps::headers`). An unused one is a single empty paragraph.
    pub headers: Vec<Story>,
    /// The section whose headers and footers `StoryId::Header` and the
    /// rest stand for: the one the header pane shows. Not saved.
    pub header_section: usize,
    /// The story the main text is: itself, or in a pane's copy the one that
    /// is edited there (`copy_story_for_edit`). Not saved.
    pub(crate) main_is: StoryId,
    pub summary: SummaryInfo,
    /// Pictures; `CharProps::object` is an index into this plus one.
    /// Entries are only ever added.
    pub objects: Vec<Object>,
    /// The footnotes' text (see `notes`).
    pub notes: Story,
    /// Footnotes with a mark of their own instead of a number, by id.
    pub note_marks: std::collections::HashMap<u32, String>,
    /// The annotations' text, and who wrote each, by id.
    pub annotations: Story,
    pub annotation_info: std::collections::HashMap<u32, crate::notes::AnnotationInfo>,
    /// The works the document may cite (Insert > Citation).
    pub sources: Vec<crate::sources::Source>,
    /// The citations in the text, by id; `CharProps::object` of a
    /// `chars::CITATION` run is the id.
    pub citations: std::collections::HashMap<u32, crate::sources::Citation>,
    /// The text of notes whose reference was deleted, by id, in case it
    /// is pasted back.
    pub(crate) note_bank: std::collections::HashMap<u32, Vec<Paragraph>>,
    pub(crate) next_note: u32,
    /// What the content controls in the main text are, also those that only Undo
    /// has. Where they are is in its paragraphs.
    pub(crate) controls: std::collections::HashMap<ControlId, std::sync::Arc<Control>>,
    /// The same for the bookmarks that the paragraphs of any story have edges of.
    pub(crate) bookmarks: Bookmarks,
    /// Who is editing, for tracked changes. Empty means the app's choice
    /// (`revision::set_author_source`: Preferences' Your Name). Not saved.
    pub author: String,
    /// Colors the text uses that were deleted from the color palette, which
    /// no longer lists them as the document's own. Not saved.
    pub palette_hidden: Vec<crate::props::Rgb>,
    history: History,
    changes: Vec<Change>,
    main_story_revision: u64,
    saved_state: u64,
    /// Removing replies whose annotation went, so the removal's own edits
    /// do not start another round.
    pruning: bool,
    /// Why the last step was not made, and the selection from before it.
    refusal: Option<(Refusal, Selection)>,
}

impl Default for Document {
    fn default() -> Self {
        Document::new()
    }
}

/// An empty header or footer in the "header" or "footer" style, as a new
/// document has and as one a file leaves out reads.
pub fn blank_header(styles: &StyleSheet, id: StoryId) -> Story {
    let name = if id.is_footer() { "footer" } else { "header" };
    let st = styles.get(styles.find(name).unwrap_or(0));
    Story::new(Paragraph::new(st.pap.clone(), st.chp))
}

/// An empty notes story in the "footnote text" style, as a new document has
/// and as a file with no notes reads.
pub fn blank_notes(styles: &StyleSheet) -> Story {
    let text = styles.find("footnote text").unwrap_or(0);
    let st = styles.get(text);
    let mut p = Paragraph::new(st.pap.clone(), st.chp);
    p.pap.style = text;
    Story::new(p)
}

/// An empty comments story in the Normal style, as a new document has and
/// as a file with no comments reads.
pub fn blank_annotations(styles: &StyleSheet) -> Story {
    let normal = styles.get(0);
    Story::new(Paragraph::new(normal.pap.clone(), normal.chp))
}

/// The font new documents start in: one every copy of the system has, so a
/// document opens the same on the machine it came from and on another.
pub fn default_font() -> &'static str {
    if cfg!(target_os = "macos") {
        "Helvetica"
    } else if cfg!(windows) {
        "Arial"
    } else if cfg!(target_os = "wasi") {
        // It comes with the browser page (docs/web.md).
        "Arimo"
    } else {
        "Liberation Sans"
    }
}

impl Document {
    /// A new, empty document: one Normal paragraph in the system's default
    /// document font (see `default_font`), 12 pt.
    pub fn new() -> Self {
        Document::with_default_font(default_font(), 24)
    }

    /// Start decoding before installing the built-in style, so file style
    /// IDs and definitions can be read in their original order.
    pub fn for_import() -> Self {
        let mut doc = Self::new();
        doc.styles.characters.clear();
        for style in &mut doc.styles.styles {
            style.character = 0;
        }
        doc
    }

    pub fn with_default_font(font: &str, size: u16) -> Self {
        let mut fonts = vec![font.to_string()];
        let styles = StyleSheet::standard(0, size, &mut |name| intern(&mut fonts, name));
        let normal = styles.get(0);
        let first = Paragraph::new(normal.pap.clone(), normal.chp);
        let headers = StoryId::HEADERS
            .iter()
            .map(|&id| blank_header(&styles, id))
            .collect();
        let notes = blank_notes(&styles);
        let annotations = blank_annotations(&styles);
        Document {
            main: Story::new(first),
            fonts,
            font_alternates: Default::default(),
            styles,
            props: DocumentProps::default(),
            section: SectionProps::default(),
            headers,
            header_section: 0,
            main_is: StoryId::Main,
            summary: SummaryInfo::default(),
            objects: Vec::new(),
            notes,
            note_marks: Default::default(),
            annotations,
            annotation_info: Default::default(),
            sources: Vec::new(),
            citations: Default::default(),
            note_bank: Default::default(),
            next_note: 1,
            controls: Default::default(),
            bookmarks: Default::default(),
            author: String::new(),
            palette_hidden: Vec::new(),
            history: History::default(),
            changes: Vec::new(),
            main_story_revision: history::next_main_story_revision(),
            saved_state: 0,
            pruning: false,
            refusal: None,
        }
    }

    // ----- undo -----

    // ----- edits -----

    // ----- sections -----

    // ----- the style sheet -----
}

#[cfg(test)]
mod tests;
