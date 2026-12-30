//! What a reader could not keep exactly, worded for the warning Quill shows
//! after opening a file. Each note is one line of that warning.

use crate::docx::source::LeftOut;
use quill_core::app_text;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
    notes: Vec<&'static str>,
    /// The file's format has no page size or margins (HTML, Markdown, plain
    /// text), so the ones it came with are only Quill's built-in defaults.
    pub no_page: bool,
    /// The format the file's contents were read as, which is not always
    /// the one its name says.
    pub source: Option<crate::Format>,
    /// The file itself when it is a .docx, so a save can keep what Quill
    /// did not read from it.
    pub docx: Option<std::sync::Arc<crate::docx::source::DocxSource>>,
    /// What of the bookmarks of a .docx the document does not have. A save in the
    /// file keeps those, but a copy that Quill writes cannot.
    pub bookmarks: LeftOut,
    /// Pictures a Markdown file names outside its own folder (and its
    /// subfolders), as the files they resolve to. They are left out unless
    /// the person chose to load them (`load_reported_trusting`).
    pub outside_pictures: Vec<std::path::PathBuf>,
}

impl ImportReport {
    /// Note `what`, once however often it happens.
    pub fn note(&mut self, what: &'static str) {
        if !self.notes.contains(&what) {
            self.notes.push(what);
        }
    }

    /// Take back a note that turned out not to apply.
    pub fn forget(&mut self, what: &'static str) {
        self.notes.retain(|n| *n != what);
    }

    /// Note what became of the bookmarks of a .docx, of which the document has some
    /// if `has_some`.
    pub(crate) fn say_of_bookmarks(&mut self, has_some: bool) {
        if !has_some || !self.notes.contains(&BOOKMARKS) {
            return;
        }
        self.forget(BOOKMARKS);
        if self.bookmarks >= LeftOut::Named {
            self.note(SOME_BOOKMARKS);
        }
    }

    pub fn notes(&self) -> &[&'static str] {
        &self.notes
    }

    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }
}

/// A .qwp file in a newer minor version of the format: shown on its own,
/// before the other notes.
pub const NEWER_QUILL: &str = app_text!(
    "This document was created by a newer version of ",
    ". This version shows what it recognizes, but could lose features the \
     document uses. Save changes to it at your own risk, or better yet, \
     upgrade ",
    "."
);
pub const TRACKED_CHANGES: &str = "Tracked changes were accepted; their history was not kept.";
pub const COMMENT_CHANGES: &str = app_text!(
    "Tracked changes inside comments were accepted; ",
    " does not track changes in comments."
);
pub const FORMAT_CHANGES: &str = app_text!(
    "Tracked changes to paragraph, table and section formatting or table structure were \
     accepted; ",
    " keeps tracked insertions, deletions and character formatting."
);
pub const CHARACTER_STYLES: &str =
    "Some character styles could not be kept as editable named styles.";
pub const SHADING_COLORS: &str = "Some shading colors became gray patterns.";
pub const NUMBERING: &str =
    "Automatic numbering and bullets were kept as typed text and will not renumber.";
pub const TEXT_BOXES: &str =
    "Text boxes became frames, or where that was not possible their text follows its paragraph.";
pub const TEXT_BOXES_LOST: &str = "Text boxes were left out, along with their text.";
pub const KEPT: &str = app_text!(
    "Charts, SmartArt, and some shapes and pictures show as labeled boxes. ",
    " cannot edit them, but keeps them in documents saved as DOCX or QWP."
);
pub const DRAWINGS: &str = "Drawings and shapes were left out.";
pub const PICTURES: &str = app_text!(
    "Some pictures are in a format ",
    " cannot show (such as EMF, WMF or SVG) and were left out."
);
pub const OBJECTS: &str = "Embedded objects such as charts and spreadsheets were left out, or kept only as their picture.";
pub const EQUATIONS: &str = "Equations were kept as a line of text, such as (a+b)/2, and can no longer be edited as equations.";
pub const ANCHORED: &str =
    "Floating pictures became frames, which may not sit exactly where they did.";
pub const NESTED_TABLES: &str = "Tables nested more than five deep, or inside a paragraph, were flattened into the cell they are in.";
pub const WIDE_ROWS: &str =
    "Table rows with more than 255 cells had the extra cells' text put in the last cell.";
pub const FIELDS: &str =
    "Fields other than page number, date and time were kept as their current text.";
pub const HYPERLINKS: &str = "Links to places within the document were kept as plain text.";
pub const LINKS_DROPPED: &str = app_text!(
    "Some links were kept as plain text, because their addresses were too long or ",
    " had no room for more links."
);
pub const BOOKMARKS: &str = "Bookmarks were left out.";
pub const SOME_BOOKMARKS: &str = "Some bookmarks were left out.";
pub const INDEX_ENTRIES: &str = "Index and table of contents entries were left out.";
pub const GENERATED_INDEXES: &str =
    "Tables of contents and indexes were kept as text and will not update.";
pub const CONTENTS_FOR_WORD: &str = concat!(
    "Indexes from Word, and tables of contents that are locked or use settings only Word has, ",
    "keep their saved entries here. To update these, save as DOCX and update them in Word."
);
pub const CONTROLS: &str = "Content controls and form fields were kept as plain text.";
pub const DAMAGED_FIELDS: &str = "Some form fields in the file are damaged. Their text was kept as ordinary text, without the field and its lock. To keep the damaged file as it is, save this document under another name.";
pub const DAMAGED_BOOKMARKS: &str = "The bookmarks in the file are damaged and were left out. All of its text was kept. To keep the damaged file as it is, save this document under another name.";
pub const FIELD_SETTINGS: &str = "The placeholders and colors of form fields were left out.";
pub const PAGE_SIZES: &str =
    "Sections use different paper sizes; one paper size is used throughout.";
pub const PAGE_STYLES: &str =
    "Parts of the document use other page sizes or margins; one set is used throughout.";
pub const TABLE_CONDITIONS: &str =
    "Some table formatting may differ where the file explicitly marks parts of a table style.";
pub const CELL_FIT_TEXT: &str =
    "Text that should shrink to fit its table cell shows at its full size.";
pub const PAGE_BORDERS: &str = "Page borders were left out.";
pub const PAGE_GRID: &str = "Text is not lined up with the page grid the file sets.";
pub const WORD_SETTINGS_DROPPED: &str = app_text!(
    "Some formatting only Word shows was left out, because ",
    " had no room to keep it."
);
pub const LINK_LOCATIONS: &str =
    "Some links still open the target file, but may no longer go to a specific place in it.";
pub const SUPPRESSED_NOTE_MARKS: &str = "Some notes may show a reference mark hidden by the file.";
/// In a document with both. An OpenDocument file's all go under the page.
pub const ENDNOTES: &str = "Endnotes were kept as footnotes.";
/// A Word file's all go to the end.
pub const FOOTNOTES: &str = "Footnotes were kept as endnotes, as the document has both.";
pub const RUBY: &str =
    "Ruby text (small reading guides above characters) was put in brackets after its characters.";
pub const ASIDE_NOTES: &str =
    "Footnotes in headers, footers or other notes were kept as ordinary text.";
pub const ASIDE_COMMENTS: &str = "Comments in headers, footers or other comments were left out.";
pub const NOTE_COMMENTS: &str =
    "Comments in footnotes were moved to the footnote's mark in the text.";
pub const EMBEDDED_DOCUMENTS: &str = "Embedded documents were left out.";
pub const MACROS: &str = "Macros were left out.";
pub const LINKED_SECTIONS: &str = "Sections linked to other files (as in a master document) show the copy saved in this file; the linked files were not opened.";
pub const STYLE_SHEETS: &str =
    "Style sheets the page links to were not read, so some of its formatting may be missing.";
pub const STYLE_LIMIT: &str = app_text!(
    "Some HTML formatting was left out because the styles exceeded ",
    "'s import limits."
);
pub const LINKED_PICTURES: &str = app_text!(
    "Pictures the page links to were left out; ",
    " never fetches them."
);
pub const MARKDOWN_LINKED_PICTURES: &str = app_text!(
    "Pictures the Markdown links to on the web were kept as links; ",
    " never fetches them."
);
pub const MARKDOWN_HTML: &str = "HTML written in the Markdown was kept as text, apart from underline, superscript, subscript and line breaks.";
pub const MARKDOWN_NOTES: &str = "Footnotes written as [^1] were kept as ordinary text.";
pub const MARKDOWN_OUTSIDE_PICTURES: &str =
    "Pictures the file names outside its own folder were left out until you choose to load them.";
pub const MARKDOWN_PICTURES: &str = app_text!(
    "Pictures the file names were left out where ",
    " could not find them beside the file."
);
pub const ENCODING: &str = app_text!(
    "The page uses a character set ",
    " does not read, so some characters may be wrong."
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_note_is_kept_once_in_order() {
        let mut r = ImportReport::default();
        assert!(r.is_empty());
        r.note(FIELDS);
        r.note(DRAWINGS);
        r.note(FIELDS);
        assert_eq!(r.notes(), [FIELDS, DRAWINGS]);
    }
}
