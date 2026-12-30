//! Reading and writing Quill documents.

#![deny(unsafe_code)]

use quill_core::APP_NAME;
pub mod bibtex;
mod character_styles;
mod comments;
mod document_path;
pub mod docx;
mod export;
mod gbk;
mod gbk_table;
pub mod html;
mod html_entities;
mod html_read;
pub mod images;
pub mod markdown;
mod math;
pub mod native;
use quill_core::numfmt;
pub mod odt;
pub mod odt_read;
mod odt_sources;
pub mod png;
pub mod report;
pub mod ris;
pub mod rtf;
pub mod save_warning;
mod table_float;
pub mod xml;
pub mod zip;

mod atomic;
pub use atomic::{copy_atomic, set_save_folder, write_atomic};
use atomic::{file_error, sync_parent};
pub use document_path::local_document_reference;
/// Base64 as pictures use it in HTML and ODT, for the app's own small files.
pub use export::base64;
pub use odt_read::base64_decode;

use quill_core::Document;
use quill_core::limits::Size;
use quill_core::para::Paragraph;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::AtomicU64;

static TEMP_NUMBER: AtomicU64 = AtomicU64::new(0);

/// Counts allocations while a format reader builds a document. The first
/// paragraph that crosses a limit is retained so the caller can report the
/// ordinary document-size error, but no later paragraph is built.
#[derive(Default)]
struct ReadBudget {
    size: Size,
    /// Package path and retained bytes for each picture file charged so far.
    /// A map both shares repeated placements and lets a converted image replace
    /// its source size with the bytes Quill actually keeps.
    pictures: HashMap<String, usize>,
    /// Table rows and cells gone through, whether or not they made text.
    table_steps: usize,
    full: bool,
}

impl ReadBudget {
    fn add_paragraph(&mut self, paragraph: &Paragraph) -> bool {
        if self.full {
            return false;
        }
        self.size.paragraphs = self.size.paragraphs.saturating_add(1);
        self.size.characters = self
            .size
            .characters
            .saturating_add(paragraph.text.chars().count());
        self.size.runs = self.size.runs.saturating_add(paragraph.runs.len());
        let cells = paragraph.row.as_ref().map_or(0, |r| r.cells.len());
        self.size.cells = self.size.cells.saturating_add(cells);
        self.full = self.size.too_large().is_some();
        true
    }

    /// Whether `more` cells, not yet charged, still fit. For a reader that
    /// builds a row's cells before the paragraph that holds them is added:
    /// once they would not, the budget is full and reading stops.
    fn cells_fit(&mut self, more: usize) -> bool {
        let after = self.size.cells.saturating_add(more);
        if after > quill_core::limits::MAX_CELLS {
            self.size.cells = after;
            self.full = true;
        }
        !self.full
    }

    /// Notes that a paragraph list now holds `n` paragraphs. For readers that
    /// build paragraphs in bulk (repeated table cells), where charging each
    /// one is not practical. Returns false once a limit is crossed.
    fn note_paragraph_count(&mut self, n: usize) -> bool {
        if n > self.size.paragraphs {
            self.size.paragraphs = n;
            self.full = self.size.too_large().is_some();
        }
        !self.full
    }

    /// Counts one row or cell of a table being read. Repeated rows of
    /// tables inside tables multiply, and empty ones make no paragraphs to
    /// charge. Returns false once there are more than a document can hold.
    fn table_step(&mut self) -> bool {
        self.table_steps += 1;
        if self.table_steps > quill_core::limits::MAX_CELLS {
            self.size.cells = self.size.cells.max(self.table_steps);
            self.full = true;
        }
        !self.full
    }

    fn add_picture(&mut self, key: &str, bytes: usize) -> bool {
        if self.pictures.contains_key(key) {
            return true;
        }
        if self.full {
            return false;
        }
        self.pictures.insert(key.to_string(), bytes);
        self.size.pictures = self.size.pictures.saturating_add(1);
        self.size.picture_bytes = self.size.picture_bytes.saturating_add(bytes);
        self.full = self.size.too_large().is_some();
        !self.full
    }

    /// Charge a file, or text, kept for an object Quill cannot show, if there
    /// is room. Unlike a picture, one with no room is only left out.
    fn keep_file(&mut self, key: &str, bytes: usize) -> bool {
        let mut after = self.size;
        // One for this, and one for the picture that stands for the object.
        after.pictures = after.pictures.saturating_add(2);
        after.picture_bytes = after.picture_bytes.saturating_add(bytes);
        self.pictures.contains_key(key)
            || (after.too_large().is_none() && self.add_picture(key, bytes))
    }

    /// Replace a package picture's source size with the encoded bytes Quill
    /// retained after conversion.
    fn set_picture_bytes(&mut self, key: &str, bytes: usize) -> bool {
        let Some(old) = self.pictures.get_mut(key) else {
            return false;
        };
        self.size.picture_bytes = self
            .size
            .picture_bytes
            .saturating_sub(*old)
            .saturating_add(bytes);
        *old = bytes;
        self.full = self.size.too_large().is_some();
        !self.full
    }

    /// Undo a charge when an entry is missing or does not decode as a picture.
    fn remove_picture(&mut self, key: &str) {
        let Some(bytes) = self.pictures.remove(key) else {
            return;
        };
        self.size.pictures = self.size.pictures.saturating_sub(1);
        self.size.picture_bytes = self.size.picture_bytes.saturating_sub(bytes);
        self.full = self.size.too_large().is_some();
    }

    fn full(&self) -> bool {
        self.full
    }

    fn too_large(&self) -> Option<String> {
        self.size.too_large()
    }
}

/// Largest document Quill will read into memory. File formats may impose
/// tighter limits on individual parts after the container is opened.
// Room for Quill's own RTF of the largest document it holds, whose text
// may be written as escapes several bytes long.
const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;

/// File formats Quill can save, in the order Save As offers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// Quill's own format: keeps everything exactly.
    Quill,
    /// A Quill template (.qwt): a .qwp file marked as a template, which
    /// opens as a new Untitled copy of itself.
    Template,
    /// Word document, the default for new files.
    Docx,
    /// Interchange Format (RTF).
    Rtf,
    /// OpenDocument Text.
    Odt,
    /// A self-contained HTML document.
    Html,
    /// Markdown: headings, emphasis, lists, quotes, code, links, tables and
    /// pictures.
    Markdown,
    /// Plain text.
    Text,
}

impl Format {
    pub const ALL: [Format; 8] = [
        Format::Docx,
        Format::Quill,
        Format::Template,
        Format::Rtf,
        Format::Odt,
        Format::Html,
        Format::Markdown,
        Format::Text,
    ];

    /// The formats Save As offers: every one, in this order.
    pub const SAVE_AS: [Format; 8] = Format::ALL;

    /// The name the Save As dialog shows.
    pub fn name(self) -> &'static str {
        match self {
            Format::Quill => "Quill Document",
            Format::Template => "Quill Template",
            Format::Docx => "Word Document",
            Format::Rtf => "Interchange Format (RTF)",
            Format::Odt => "OpenDocument Text",
            Format::Html => "HTML Document",
            Format::Markdown => "Markdown",
            Format::Text => "Text Only",
        }
    }

    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Format::Quill => &["qwp"],
            Format::Template => &["qwt"],
            Format::Docx => &["docx"],
            Format::Rtf => &["rtf"],
            Format::Odt => &["odt"],
            Format::Html => &["html", "htm"],
            Format::Markdown => &["md", "markdown"],
            Format::Text => &["txt", "text"],
        }
    }

    /// The format a file name implies, if any. A backup is the format it
    /// is a copy of: Report.docx-backup is a .docx.
    pub fn from_path(path: &Path) -> Option<Format> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        let ext = ext.strip_suffix(BACKUP_SUFFIX).unwrap_or(&ext);
        Format::ALL
            .into_iter()
            .find(|f| f.extensions().contains(&ext))
    }

    /// Quill's own format, a document or a template: keeps everything.
    pub fn is_native(self) -> bool {
        matches!(self, Format::Quill | Format::Template)
    }
}

/// What a backup adds to the extension of the document it copies.
pub const BACKUP_SUFFIX: &str = "-backup";

/// Where the backup of `document` goes: beside it, with "-backup" after its
/// extension (Report.qwp-backup). The name differs from the document's only
/// in its extension, which is what lets the Mac's App Sandbox allow it as a
/// related file of the document. None for a document that is itself a
/// backup, or a name with no extension Quill saves.
pub fn backup_path(document: &Path) -> Option<std::path::PathBuf> {
    let ext = document.extension()?.to_str()?;
    if ext.to_ascii_lowercase().ends_with(BACKUP_SUFFIX) {
        return None;
    }
    Format::from_path(document)?;
    Some(document.with_extension(format!("{ext}{BACKUP_SUFFIX}")))
}

/// Every extension Open can read, backups included.
pub const READABLE: &[&str] = &[
    "qwp",
    "qwt",
    "docx",
    "docm",
    "dotx",
    "dotm",
    "rtf",
    "odt",
    "ott",
    "odm",
    "fodt",
    "html",
    "htm",
    "md",
    "markdown",
    "txt",
    "text",
    "qwp-backup",
    "qwt-backup",
    "docx-backup",
    "rtf-backup",
    "odt-backup",
    "html-backup",
    "htm-backup",
    "md-backup",
    "markdown-backup",
    "txt-backup",
    "text-backup",
];

/// Why a document could not be opened. Display preserves the detail shown
/// to the person opening the file.
#[derive(Debug)]
pub enum LoadError {
    Io {
        message: String,
        source: std::io::Error,
    },
    TooLarge(String),
    InvalidDocument(String),
    Unsupported(String),
    PlainTextInstead(String),
    RevisionLimit(quill_core::revision::RevisionLimit),
    /// A reader panicked on the file: a bug in Quill, caught so it costs
    /// only that file. Test tools count it as a panic.
    ReaderFault(String),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io { message, .. }
            | Self::TooLarge(message)
            | Self::InvalidDocument(message)
            | Self::Unsupported(message)
            | Self::PlainTextInstead(message)
            | Self::ReaderFault(message) => f.write_str(message),
            Self::RevisionLimit(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            Self::RevisionLimit(error) => Some(error),
            _ => None,
        }
    }
}

/// Open a file, deciding the format from its contents first and its name
/// second, the way Word's "Readable Files" does.
pub fn load(path: &Path) -> Result<Document, LoadError> {
    load_with(path, true)
}

/// Like `load`, but with `interpret_rtf` false RTF opens as its plain
/// codes, as Word does with Always Interpret RTF turned off.
pub fn load_with(path: &Path, interpret_rtf: bool) -> Result<Document, LoadError> {
    load_reported(path, interpret_rtf).map(|(doc, _)| doc)
}

/// Like `load_with`, with what the reader could not keep exactly (empty
/// for Quill's own files and plain text).
pub fn load_reported(
    path: &Path,
    interpret_rtf: bool,
) -> Result<(Document, report::ImportReport), LoadError> {
    load_reported_trusting(path, interpret_rtf, false)
}

/// `load_reported`, with `trust_outside_pictures` true to also load the
/// pictures a Markdown file names outside its own folder. The report of a
/// normal load lists those (`outside_pictures`) so the person can be asked.
pub fn load_reported_trusting(
    path: &Path,
    interpret_rtf: bool,
    trust_outside_pictures: bool,
) -> Result<(Document, report::ImportReport), LoadError> {
    let opening = Opening {
        interpret_rtf,
        trust_outside_pictures,
        ..Opening::default()
    };
    load_as(path, opening)
}

/// How to open a file.
#[derive(Clone, Copy, Debug)]
pub struct Opening {
    /// As in `load_with`.
    pub interpret_rtf: bool,
    /// As in `load_reported_trusting`.
    pub trust_outside_pictures: bool,
    /// The fields of a form in a .docx stay fields (`quill_core::control`).
    /// Not for everyone yet, so nothing sets it by itself.
    pub reads_fields: bool,
    /// The bookmarks of a .docx that are clear stay in the text
    /// (`quill_core::bookmark`). Not for everyone yet either.
    pub reads_bookmarks: bool,
}

impl Default for Opening {
    fn default() -> Opening {
        Opening {
            interpret_rtf: true,
            trust_outside_pictures: false,
            reads_fields: false,
            reads_bookmarks: false,
        }
    }
}

/// Open a file in the way that `opening` says.
pub fn load_as(
    path: &Path,
    opening: Opening,
) -> Result<(Document, report::ImportReport), LoadError> {
    // Whatever the file says, its measurements end up within Word's range,
    // and it's no bigger than Quill can save and open again.
    // A file with more tracked changes than the table can keep is refused
    // rather than opened with changes missing or re-dated.
    // Reclaim a refused file's links and changes when no other thread
    // could have acquired their IDs from the shared tables.
    let links = quill_core::link::mark();
    let revisions = quill_core::revision::mark();
    let codes = quill_core::zotero::mark();
    let settings = quill_core::word_settings::mark();
    let dropped = quill_core::link::dropped();
    let settings_dropped = quill_core::word_settings::dropped();
    let read = quill_core::revision::strict(|| read_caught(path, opening))
        .map_err(LoadError::RevisionLimit)
        .and_then(|read| read)
        .and_then(|(doc, report)| too_large(path, doc.size()).map(|()| (doc, report)));
    let (mut doc, mut report) = match read {
        Ok(read) => read,
        Err(e) => {
            quill_core::link::rollback(links);
            quill_core::revision::rollback(revisions);
            quill_core::zotero::rollback(codes);
            quill_core::word_settings::rollback(settings);
            return Err(e);
        }
    };
    // A link with too long an address, or one the table had no room for,
    // came in as plain text. Say so, since saving over the file would make
    // that permanent.
    if quill_core::link::dropped() != dropped {
        report.note(report::LINKS_DROPPED);
    }
    if quill_core::word_settings::dropped() != settings_dropped {
        report.note(report::WORD_SETTINGS_DROPPED);
    }
    doc.keep_in_bounds();
    Ok((doc, report))
}

/// `read_any`, with a panic in a reader turned into an error, so a reader
/// bug costs the file it was reading and not every open window. The
/// panic is still written to the crash log first. It is caught here,
/// inside `revision::strict`, so that its per-thread state is put back;
/// `load_reported` then rolls the shared link and change tables back as
/// for any refused file.
fn read_caught(
    path: &Path,
    opening: Opening,
) -> Result<(Document, report::ImportReport), LoadError> {
    caught(path, || read_any(path, opening))
}

/// Run `read` for the file at `path`; a panic becomes `ReaderFault`.
fn caught<T>(path: &Path, read: impl FnOnce() -> Result<T, LoadError>) -> Result<T, LoadError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)).unwrap_or_else(|_| {
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        Err(LoadError::ReaderFault(format!(
            "Something in \u{201c}{name}\u{201d} tripped a fault in {APP_NAME}, which \
             stopped reading it. Nothing else was affected. The details are in \
             {APP_NAME}'s crash log."
        )))
    })
}

/// Open a file as plain text, whatever its name says: for a file named as
/// a document that holds text instead (`holds_text_not_its_format`).
pub fn load_as_text(path: &Path) -> Result<Document, LoadError> {
    let bytes = read_bounded(path, MAX_FILE_BYTES)?;
    plain_text(path, bytes)
}

/// The start of an old Word 97-2003 (.doc) file, and of other Office
/// files of that time.
const OLD_OFFICE: &[u8] = b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1";

/// A password-protected .docx is not a zip: Office wraps the encrypted
/// package in the same container as an old .doc. The container's table of
/// contents names the package `EncryptedPackage`, in UTF-16.
fn has_password(bytes: &[u8]) -> bool {
    let name: Vec<u8> = "EncryptedPackage"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    bytes.windows(name.len()).any(|w| w == name)
}

/// Names that promise a zip package: Word's, OpenDocument's and Quill's.
fn named_as_package(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "docx" | "docm" | "dotx" | "dotm" => Some("Word"),
        "odt" | "ott" | "odm" => Some("OpenDocument"),
        "qwp" | "qwt" => Some("Quill"),
        _ => None,
    }
}

/// Text rather than some other kind of file: no zero bytes, and hardly
/// any control characters besides tabs, line ends, line breaks (Word's
/// Text Only writes a manual line break as a vertical tab, which Quill
/// reads as its own line break) and page breaks. The zero bytes rule out
/// nearly every other kind of file; a few stray control characters are
/// let through, since in a small file one is already more than 1%.
fn looks_like_text(bytes: &[u8]) -> bool {
    if utf16_form(bytes).is_some() {
        return true;
    }
    let head = &bytes[..bytes.len().min(8192)];
    let control = head
        .iter()
        .filter(|&&b| b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0B | 0x0C))
        .count();
    !head.contains(&0) && (control <= 8 || control * 100 <= head.len())
}

/// How a UTF-16 file is laid out: where its text starts, and whether the
/// high byte comes first.
#[derive(Clone, Copy)]
struct Utf16Form {
    start: usize,
    big: bool,
}

/// Whether the bytes are UTF-16: with its byte-order mark, as Windows
/// Notepad saves "Unicode" text, or without one, as some Windows programs
/// write it, told by the zero byte beside nearly every letter of English
/// and other Latin-script text.
fn utf16_form(bytes: &[u8]) -> Option<Utf16Form> {
    match bytes.get(..2)? {
        [0xFF, 0xFE] => {
            return Some(Utf16Form {
                start: 2,
                big: false,
            });
        }
        [0xFE, 0xFF] => {
            return Some(Utf16Form {
                start: 2,
                big: true,
            });
        }
        _ => {}
    }
    let head = &bytes[..bytes.len().min(8192) & !1];
    if head.len() < 4 || !bytes.len().is_multiple_of(2) {
        return None;
    }
    let pairs = head.len() / 2;
    let zero_at = |k: usize| head.iter().skip(k).step_by(2).filter(|&&b| b == 0).count();
    let (even, odd) = (zero_at(0), zero_at(1));
    let big = if odd * 10 >= pairs * 7 && even * 10 <= pairs {
        false
    } else if even * 10 >= pairs * 7 && odd * 10 <= pairs {
        true
    } else {
        return None;
    };
    Some(Utf16Form { start: 0, big })
}

fn decode_utf16(bytes: &[u8], form: Utf16Form) -> Result<String, LoadError> {
    let invalid = || LoadError::InvalidDocument("Incomplete or invalid UTF-16 text.".into());
    if !bytes.len().is_multiple_of(2) {
        return Err(invalid());
    }
    let units: Vec<u16> = bytes[form.start..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&b| {
            if form.big {
                u16::from_be_bytes(b)
            } else {
                u16::from_le_bytes(b)
            }
        })
        .collect();
    String::from_utf16(&units).map_err(|_| invalid())
}

fn too_large(path: &Path, size: quill_core::limits::Size) -> Result<(), LoadError> {
    match size.too_large() {
        Some(why) => Err(LoadError::TooLarge(format!(
            "\u{201c}{}\u{201d} is too large for {APP_NAME}: {why}.",
            path.display()
        ))),
        None => Ok(()),
    }
}

/// A file's text: UTF-16 or UTF-8 as it says, Simplified Chinese (GBK) when
/// it is clearly that (see gbk.rs), otherwise Windows' Western encoding.
fn decode_text(bytes: Vec<u8>) -> Result<String, LoadError> {
    if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        return String::from_utf8(bytes).map_err(|_| {
            LoadError::InvalidDocument("Invalid UTF-8 after the byte order mark.".into())
        });
    }
    // UTF-16 first: its zero bytes can pass for UTF-8.
    let text = match utf16_form(&bytes) {
        Some(form) => return decode_utf16(&bytes, form),
        None => String::from_utf8(bytes),
    };
    Ok(match text {
        Ok(s) => s,
        Err(e) => {
            let bytes = e.into_bytes();
            if let Some(chinese) = gbk::decode(&bytes) {
                return Ok(chinese);
            }
            // Otherwise Windows' Western encoding (Windows-1252), which is
            // Latin-1 with curly quotes, dashes and the euro sign in 0x80-0x9F.
            bytes
                .iter()
                .map(|&b| match b {
                    0x80..=0x9F => crate::rtf::read::CP1252[(b - 0x80) as usize],
                    b => b as char,
                })
                .collect()
        }
    })
}

/// A file read as plain text, checked for size before any paragraphs are
/// made, since a huge file of short lines would otherwise fill memory.
fn plain_text(path: &Path, bytes: Vec<u8>) -> Result<Document, LoadError> {
    let text = decode_text(bytes)?;
    too_large(path, quill_core::limits::Size::of_text(&text))?;
    Ok(quill_core::text::from_plain_text(&text))
}

/// Make `doc`, which was just read from `source`, known to it, with the bookmarks that
/// are clear if `reads_bookmarks`.
fn remember_source(
    source: docx::source::DocxSource,
    reads_bookmarks: bool,
    doc: &mut Document,
    report: &mut report::ImportReport,
) {
    // The source knows the document by its look too, so that has to be final.
    doc.keep_in_bounds();
    if reads_bookmarks {
        source.identify_with_bookmarks(doc);
    } else {
        source.identify(doc);
    }
    report.bookmarks = source.bookmarks_left_out(doc);
    report.say_of_bookmarks(doc.has_bookmarks());
    report.docx = Some(std::sync::Arc::new(source));
}

fn read_any(path: &Path, opening: Opening) -> Result<(Document, report::ImportReport), LoadError> {
    let Opening {
        interpret_rtf,
        trust_outside_pictures,
        reads_fields,
        reads_bookmarks,
    } = opening;
    let plain = |doc: Document| (doc, report::ImportReport::default());
    let bytes = read_bounded(path, MAX_FILE_BYTES)?;
    let name = || {
        path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        )
    };
    if bytes.starts_with(OLD_OFFICE) {
        if has_password(&bytes) {
            return Err(LoadError::Unsupported(format!(
                "\u{201c}{}\u{201d} is protected by a password, which {APP_NAME} can't open. \
                 Remove the password in Word or LibreOffice and save it again.",
                name()
            )));
        }
        return Err(LoadError::Unsupported(format!(
            "\u{201c}{}\u{201d} is an old Word 97-2003 document (.doc), which {APP_NAME} can't open. \
             Open it in Word or LibreOffice and save it as .docx.",
            name()
        )));
    }
    if !bytes.starts_with(b"PK\x03\x04")
        && let Some(kind) = named_as_package(path)
    {
        return Err(if looks_like_text(&bytes) {
            let message = format!(
                "\u{201c}{}\u{201d} isn't a {kind} document: it holds plain text.",
                name()
            );
            if bytes.is_empty() {
                LoadError::InvalidDocument(message)
            } else {
                LoadError::PlainTextInstead(message)
            }
        } else {
            LoadError::InvalidDocument(format!(
                "\u{201c}{}\u{201d} isn't a {kind} document.",
                name()
            ))
        });
    }
    if bytes.starts_with(b"PK\x03\x04") {
        if native::is_quill(&bytes) {
            return native::read_reported(&bytes)
                .map(|r| read_as(r, Format::Quill))
                .map_err(|e| document_error(path, "Quill", e));
        }
        if odt::is_odt(&bytes) {
            return odt_read::read_reported(&bytes)
                .map(|r| read_as(r, Format::Odt))
                .map_err(|e| document_error(path, "ODT", e));
        }
        return docx::read::read_classified(&bytes, reads_fields)
            .map(|r| {
                let (mut doc, mut report) = read_as(r, Format::Docx);
                let source = docx::source::DocxSource::new(bytes).reading_fields(reads_fields);
                remember_source(source, reads_bookmarks, &mut doc, &mut report);
                (doc, report)
            })
            .map_err(|error| match error {
                docx::read::ReadError::MissingDocumentPart => LoadError::Unsupported(format!(
                    "\u{201c}{}\u{201d} is a zip archive, not a document {APP_NAME} can open.",
                    name()
                )),
                docx::read::ReadError::Invalid(message) => document_error(path, "DOCX", message),
            });
    }
    // A file named as plain text is text, whatever it looks like: tags and
    // RTF codes are its characters, so saving Text Only and opening again
    // gives back what was saved.
    let named_text = Format::from_path(path) == Some(Format::Text);
    if !named_text && interpret_rtf && bytes.starts_with(b"{\\rtf") {
        return rtf::read::read_reported(&bytes)
            .map(|r| read_as(r, Format::Rtf))
            .map_err(|e| document_error(path, "RTF", e));
    }
    // Markdown is plain text, so only its name says what it is.
    if Format::from_path(path) == Some(Format::Markdown) && looks_like_text(&bytes) {
        let text = decode_text(bytes)?;
        too_large(path, quill_core::limits::Size::of_text(&text))?;
        let (doc, mut report) =
            markdown::read_trusting(&text, path.parent(), trust_outside_pictures);
        report.no_page = true;
        return Ok(read_as((doc, report), Format::Markdown));
    }
    if !named_text && odt_read::is_flat(&bytes) {
        return odt_read::read_flat_reported(&bytes)
            .map(|r| read_as(r, Format::Odt))
            .map_err(|e| document_error(path, "ODT", e));
    }
    if !named_text && (html_read::is_html(&bytes) || Format::from_path(path) == Some(Format::Html))
    {
        return html_read::read_file(&bytes)
            .map(|(doc, mut report)| {
                report.no_page = true;
                read_as((doc, report), Format::Html)
            })
            .map_err(|e| document_error(path, "HTML", e));
    }
    if Format::from_path(path) == Some(Format::Odt) {
        return Err(LoadError::Unsupported(format!(
            "\u{201c}{}\u{201d} is not an OpenDocument Text file {APP_NAME} can read.",
            path.display()
        )));
    }
    // Anything else is read as text, if it is text.
    if !looks_like_text(&bytes) {
        return Err(LoadError::Unsupported(format!(
            "\u{201c}{}\u{201d} isn't a document {APP_NAME} can read.",
            name()
        )));
    }
    plain_text(path, bytes).map(|doc| {
        let (doc, mut report) = plain(doc);
        report.no_page = true;
        read_as((doc, report), Format::Text)
    })
}

/// Record the format a file was read as.
fn read_as(
    (doc, mut report): (Document, report::ImportReport),
    format: Format,
) -> (Document, report::ImportReport) {
    report.source = Some(format);
    (doc, report)
}

/// How far superscript text of `size` half-points is raised: a third of
/// its size, in whole half-points, the unit .docx and RTF measure it in,
/// so the shift comes back the same after saving.
pub(crate) fn superscript_rise(size: u16) -> i32 {
    (size as i32 + 1) / 3 * 10
}

/// How far subscript text of `size` half-points is lowered: a sixth of its
/// size, in whole half-points.
pub(crate) fn subscript_drop(size: u16) -> i32 {
    (size as i32 + 3) / 6 * 10
}

/// A baseline shift in twips as the nearest whole half-point.
pub(crate) fn half_points(twips: i32) -> i32 {
    (twips + 5 * twips.signum()) / 10
}

fn document_error(path: &Path, feature: &str, error: String) -> LoadError {
    LoadError::InvalidDocument(format!(
        "Could not read the {feature} document data in \u{201c}{}\u{201d}: {error}",
        path.display()
    ))
}

/// Open `path` for reading only if it is a regular file. Opening a named
/// pipe for reading waits for a writer, so on Unix the file is opened
/// without waiting (O_NONBLOCK, which changes nothing for a regular file)
/// and the opened file itself is checked, so a path swapped for a pipe or
/// device between a check and the open cannot block either. Anything but a
/// regular file is refused with `ErrorKind::InvalidInput`.
pub fn open_regular_file(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    #[cfg(not(unix))]
    {
        // Without O_NONBLOCK, refuse what is plainly not a file first.
        if !std::fs::metadata(path)?.is_file() {
            return Err(not_a_file(path));
        }
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(not_a_file(path));
    }
    Ok(file)
}

fn not_a_file(path: &Path) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        format!("Not a regular file: {}", path.display()),
    )
}

/// Read a whole file of at most `limit` bytes. Anything but a regular file
/// (a pipe, a device, a directory) is refused without waiting on it (see
/// `open_regular_file`), and the size is checked both from the file and
/// from the bytes read, in case the file grows while it is read.
pub fn read_file_with_limit(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    read_bounded(path, limit).map_err(|error| error.to_string())
}

fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>, LoadError> {
    let file = open_regular_file(path).map_err(|source| {
        let shown = path.display();
        let message = match source.kind() {
            std::io::ErrorKind::InvalidInput => source.to_string(),
            // The usual cause is a recent document that was moved, so say
            // that plainly instead of the system's "os error 2".
            std::io::ErrorKind::NotFound => format!(
                "\u{201c}{shown}\u{201d} could not be found. \
                 It may have been moved, renamed or deleted."
            ),
            std::io::ErrorKind::PermissionDenied => {
                format!("You do not have permission to open \u{201c}{shown}\u{201d}.")
            }
            _ => format!("Could not open \u{201c}{shown}\u{201d}: {source}"),
        };
        LoadError::Io { message, source }
    })?;
    let io = |operation, source| LoadError::Io {
        message: format!(
            "Could not {operation} \u{201c}{}\u{201d}: {source}",
            path.display()
        ),
        source,
    };
    let oversized = || {
        LoadError::TooLarge(format!(
            "\u{201c}{}\u{201d} is too large for {APP_NAME} to open ({} MB maximum).",
            path.display(),
            limit / (1024 * 1024)
        ))
    };
    let len = file.metadata().map_err(|e| io("inspect", e))?.len();
    if len > limit {
        return Err(oversized());
    }
    let mut bytes = Vec::with_capacity(len as usize);
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| io("read", e))?;
    if bytes.len() as u64 > limit {
        return Err(oversized());
    }
    Ok(bytes)
}

/// Save a document. Writes a temporary file next to the target and
/// renames it into place, so a failed save never damages the old file.
pub fn save(doc: &Document, path: &Path, format: Format) -> Result<(), String> {
    save_checked(doc, path, format).map_err(|error| error.to_string())
}

#[derive(Debug, PartialEq, Eq)]
pub enum SaveFailure {
    TooLarge(String),
    ReadBack(String),
    /// The system refused access to a Markdown document's pictures folder.
    PictureFolderDenied(String),
    Other(String),
}

impl std::fmt::Display for SaveFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge(message)
            | Self::ReadBack(message)
            | Self::PictureFolderDenied(message)
            | Self::Other(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for SaveFailure {}

impl From<String> for SaveFailure {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}

/// `save`, saying which way it failed.
pub fn save_checked(doc: &Document, path: &Path, format: Format) -> Result<(), SaveFailure> {
    save_reading_back(doc, path, format, false).map(drop)
}

/// Save a whole .docx package: the one a document was opened from, or that
/// with the document's edits in it (`docx::patch`). `replaces` is what the
/// file at `path` should hold now. If it holds anything else, something else
/// wrote to it since, and it is left alone.
pub fn save_docx_package(
    package: &docx::source::DocxSource,
    path: &Path,
    replaces: Option<&docx::source::DocxSource>,
) -> Result<(), SaveFailure> {
    replace_if_expected(path, package.bytes(), replaces).map_err(SaveFailure::Other)
}

/// `save_checked` as .docx, with `replaces` as in `save_docx_package`.
/// Returns what the file now holds.
pub fn save_docx(
    doc: &Document,
    path: &Path,
    replaces: Option<&docx::source::DocxSource>,
) -> Result<docx::source::DocxSource, SaveFailure> {
    let written = checked_bytes(doc, path, Format::Docx, false)?;
    replace_if_expected(path, &written.bytes, replaces)?;
    let reads_fields = !doc.controls_in_text().is_empty();
    Ok(docx::source::DocxSource::new(written.bytes).reading_fields(reads_fields))
}

/// Replace `path` with `bytes`, unless it holds something else than
/// `replaces` at the last moment.
fn replace_if_expected(
    path: &Path,
    bytes: &[u8],
    replaces: Option<&docx::source::DocxSource>,
) -> Result<(), String> {
    atomic::write_atomic_with(path, bytes, |staged, to| {
        if std::fs::read(staged)? != bytes {
            return Err(std::io::Error::other(
                "the disk did not keep what was written",
            ));
        }
        // The last moment before the old file goes.
        if let Some(expected) = replaces {
            match std::fs::read(to) {
                Ok(now) if now != expected.bytes() => {
                    return Err(std::io::Error::other(
                        "something else has changed the file since it was opened or saved",
                    ));
                }
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
                Ok(_) | Err(_) => {}
            }
        }
        atomic::replace_path(staged, to)
    })
}

/// Save as .qwp even though the file does not read back exactly as the
/// document is (see `native_check`). The file must still open. Returns
/// the document as it reads back, which is what the file now holds.
pub fn save_anyway(doc: &Document, path: &Path) -> Result<Document, String> {
    let format = match Format::from_path(path) {
        Some(Format::Template) => Format::Template,
        _ => Format::Quill,
    };
    save_reading_back(doc, path, format, true)
        .map(|back| back.expect("a .qwp save reads back"))
        .map_err(|error| error.to_string())
}

/// The document as `format` saves it: a template marked or unmarked, the
/// formats other than .qwp compacted, exports with changes accepted, and
/// formats without citations as their text.
fn prepared_for_save(doc: &Document, format: Format) -> std::borrow::Cow<'_, Document> {
    use std::borrow::Cow;
    let mut owned: Option<Document> = None;
    // A .qwt is a .qwp marked as a template, and only a .qwt is marked:
    // saving the copy a template opened as as .qwp makes a document.
    if doc.props.template != (format == Format::Template) {
        let mut d = doc.clone();
        d.props.template = format == Format::Template;
        owned = Some(d);
    }
    let format = if format == Format::Template {
        Format::Quill
    } else {
        format
    };
    // Only a .qwp and a .docx have the fields of a form. The other formats get their
    // text, and Quill says so.
    if !matches!(format, Format::Quill | Format::Docx) && !doc.controls_in_text().is_empty() {
        let mut d = owned.take().unwrap_or_else(|| doc.clone());
        d.forget_controls();
        owned = Some(d);
    }
    // Every format saves what a .qwp keeps (whose writer compacts for
    // itself): no unused pictures or lists. Thousands of lists left over
    // from editing would otherwise make a .docx too large to open again.
    if format != Format::Quill {
        let d = owned.take().unwrap_or_else(|| doc.clone());
        owned = Some(d.compact_for_save());
    }
    // Text and Markdown show only the cached result of an imported field.
    // Remove paired markers backwards so earlier byte offsets stay valid.
    if matches!(format, Format::Text | Format::Markdown)
        && let Some(d) = owned.as_mut()
    {
        let mut bounds = Vec::new();
        for pair in quill_core::contents::field_pairs(&d.main.paras) {
            bounds.push((pair.first, pair.start.start, pair.start.end));
            bounds.push((pair.last, pair.end.start, pair.end.end));
        }
        bounds.sort_unstable();
        for (i, start, end) in bounds.into_iter().rev() {
            d.main.paras[i].remove(start, end);
        }
    }
    // The exports and plain text carry no tracked changes: they get the
    // text with every change accepted.
    if matches!(
        format,
        Format::Odt | Format::Html | Format::Markdown | Format::Text
    ) && owned.as_ref().unwrap_or(doc).has_changes()
    {
        let mut d = owned.take().unwrap_or_else(|| doc.clone());
        d.resolve_all_changes(true);
        owned = Some(d);
    }
    // Only .qwp keeps citations as such; the others get the text they show.
    if !matches!(format, Format::Quill | Format::Docx | Format::Odt)
        && owned.as_ref().unwrap_or(doc).has_citations()
    {
        let d = owned.take().unwrap_or_else(|| doc.clone());
        owned = Some(d.with_citations_as_text());
    }
    match owned {
        Some(d) => Cow::Owned(d),
        None => Cow::Borrowed(doc),
    }
}

/// Read the written bytes back and check what they give: the saved
/// document for .qwp, or that another format's result is still within
/// what Quill opens. Returns the document read back for .qwp.
fn read_back_check(
    doc: &Document,
    format: Format,
    bytes: &[u8],
    accept_loss: bool,
) -> Result<Option<Document>, String> {
    match format {
        // Quill's own format keeps everything, so what comes back must be
        // what was saved. A difference means a bug in the writer or the
        // reader, and the file on disk is better left as it was, unless
        // the person chose to save anyway.
        Format::Quill | Format::Template => {
            let back = native::read(bytes)?;
            match native_loss(doc, &back) {
                Some(loss) if !accept_loss => return Err(loss.to_string()),
                _ => {}
            }
            // What Open will show is the file's contents kept in bounds, so
            // that must be what was saved too: a value Open would change
            // is a loss now, not a surprise later.
            let mut opened = back.clone();
            opened.keep_in_bounds();
            match native_loss(doc, &opened) {
                Some(loss) if !accept_loss => return Err(loss.to_string()),
                _ => {}
            }
            Ok(Some(back))
        }
        // These readers put the text of a row's cells past the 255th into
        // its last cell, so a wider row would come back with different cells.
        Format::Docx => docx::read::read_reported(bytes)
            .and_then(no_wide_rows)
            .map(|_| None),
        Format::Rtf => rtf::read(bytes).map(|_| None),
        Format::Odt => odt_read::read_reported(bytes)
            .and_then(no_wide_rows)
            .map(|_| None),
        Format::Html => html_read::read_file(bytes)
            .and_then(no_wide_rows)
            .map(|_| None),
        // Markdown is read back from a file, so the result must still be
        // within what Quill opens.
        Format::Markdown => match markdown::read(&String::from_utf8_lossy(bytes), None)
            .0
            .size()
            .too_large()
        {
            Some(why) => Err(format!("the result is too large: {why}")),
            None => Ok(None),
        },
        // Text is read back as it is opened: a soft line break in a
        // paragraph becomes a new one, so the lines can outnumber what Open
        // allows.
        Format::Text => {
            match quill_core::limits::Size::of_text(&String::from_utf8_lossy(bytes)).too_large() {
                Some(why) => Err(format!("the result is too large: {why}")),
                None => Ok(None),
            }
        }
    }
}

/// A document as a file holds it, before it is one.
struct Written {
    bytes: Vec<u8>,
    /// Markdown keeps its pictures as files in a folder beside it.
    pictures: Vec<markdown::PictureFile>,
    /// For .qwp, the document as it reads back.
    read_back: Option<Document>,
}

/// `doc` as `format`, once it is known to open again. With `accept_loss`
/// a .qwp is taken even when it then differs from `doc`.
fn checked_bytes(
    doc: &Document,
    path: &Path,
    format: Format,
    accept_loss: bool,
) -> Result<Written, SaveFailure> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let file = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    if let Some(why) = doc.size().too_large() {
        return Err(SaveFailure::TooLarge(format!(
            "{APP_NAME} didn't save \u{201c}{file}\u{201d}: {why}."
        )));
    }
    let prepared = prepared_for_save(doc, format);
    let doc = prepared.as_ref();
    let format = if format == Format::Template {
        Format::Quill
    } else {
        format
    };
    let mut pictures: Vec<markdown::PictureFile> = Vec::new();
    let bytes = match format {
        // A template was turned into a marked .qwp above.
        Format::Quill | Format::Template => native::write(doc, now),
        Format::Docx => docx::write(doc, now),
        Format::Rtf => rtf::write(doc),
        Format::Odt => odt::write(doc, now),
        Format::Html => html::write(doc),
        Format::Markdown => {
            let (text, files) = markdown::write_with_pictures(doc, &markdown_pictures_folder(path));
            pictures = files;
            text.into_bytes()
        }
        Format::Text => {
            let eol = if cfg!(windows) { "\r\n" } else { "\n" };
            quill_core::text::to_plain_text(&doc.with_list_numbers_as_text(), eol).into_bytes()
        }
    };
    // Read the result back before it replaces anything, so a save that
    // couldn't be opened again never reaches the disk.
    let read_back = match read_back_check(doc, format, &bytes, accept_loss) {
        Ok(back) => back,
        Err(e) => {
            return Err(SaveFailure::ReadBack(format!(
                "{APP_NAME} didn't save \u{201c}{file}\u{201d}, because it couldn't read the result back \
                 correctly ({e}). The file on disk is unchanged.{}",
                if format == Format::Quill {
                    " Saving a copy in another format may work."
                } else {
                    " Saving in Quill's own format may work."
                }
            )));
        }
    };
    Ok(Written {
        bytes,
        pictures,
        read_back,
    })
}

/// `save`, and for .qwp the document as it reads back. With `accept_loss`
/// a .qwp is saved even when that differs from `doc`.
fn save_reading_back(
    doc: &Document,
    path: &Path,
    format: Format,
    accept_loss: bool,
) -> Result<Option<Document>, SaveFailure> {
    let Written {
        bytes,
        pictures,
        read_back,
    } = checked_bytes(doc, path, format, accept_loss)?;
    if !pictures.is_empty() {
        // The pictures go in first, so the Markdown never names a file that
        // is not there.
        let folder = path.with_file_name(markdown_pictures_folder(path));
        std::fs::create_dir_all(&folder).map_err(|e| picture_folder_error("create", &folder, e))?;
        if !std::fs::symlink_metadata(&folder)
            .map_err(|e| picture_folder_error("inspect", &folder, e))?
            .file_type()
            .is_dir()
        {
            return Err(format!(
                "Picture folder is not a regular directory: {}",
                folder.display()
            )
            .into());
        }
        for picture in &pictures {
            write_picture_file(&folder.join(&picture.name), &picture.bytes)?;
        }
    }
    write_atomic(path, &bytes)?;
    Ok(read_back)
}

/// Where a .qwp read back differs from the document that was saved.
#[derive(Clone, Debug, PartialEq)]
pub struct NativeLoss {
    /// The part of the document, such as "text" or "styles".
    pub part: &'static str,
    /// In the main text, the first paragraph that differs, so the app can
    /// show it.
    pub para: Option<usize>,
    /// Which paragraph and what changed in it, for the message.
    pub detail: String,
}

impl std::fmt::Display for NativeLoss {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "the {} came back different", self.part)?;
        if !self.detail.is_empty() {
            write!(f, " {}", self.detail)?;
        }
        Ok(())
    }
}

/// Refuses a read-back whose reader had to merge the cells of a row wider
/// than 255 cells.
fn no_wide_rows((_, report): (Document, report::ImportReport)) -> Result<(), String> {
    if report.notes().contains(&report::WIDE_ROWS) {
        Err("a table row has more than 255 cells".into())
    } else {
        Ok(())
    }
}

/// Save `doc` as .qwp in memory and read it back, and say where the result
/// differs, if it does, with the document as it reads back. The app asks
/// this after a refused save so it can select the paragraph at fault and
/// offer to save anyway.
pub fn native_check(doc: &Document) -> Option<(NativeLoss, Document)> {
    let back = native::read(&native::write(doc, 0)).ok()?;
    native_loss(doc, &back).map(|loss| (loss, back))
}

/// Where a .qwp read back as `back` does not keep `doc`, or None if it kept
/// every part. The save time and other details the writer fills in are
/// left out.
fn native_loss(doc: &Document, back: &Document) -> Option<NativeLoss> {
    // The file keeps only the pictures the text uses, renumbered from 1
    // (`compact_for_save`), so that is what must come back. A picture kept
    // only for Undo is not a loss.
    let kept = doc.compact_for_save();
    let doc = &kept;
    let whole = |part| NativeLoss {
        part,
        para: None,
        detail: String::new(),
    };
    if let Some((para, detail)) = story_loss(&doc.main.paras, &back.main.paras) {
        return Some(NativeLoss {
            part: "text",
            para: Some(para),
            detail,
        });
    }
    if let Some((_, detail)) = story_loss(&doc.notes.paras, &back.notes.paras) {
        return Some(NativeLoss {
            detail,
            ..whole("footnotes")
        });
    }
    if doc.headers.len() != back.headers.len() {
        return Some(whole("headers and footers"));
    }
    for (a, b) in doc.headers.iter().zip(&back.headers) {
        if let Some((_, detail)) = story_loss(&a.paras, &b.paras) {
            return Some(NativeLoss {
                detail,
                ..whole("headers and footers")
            });
        }
    }
    if let Some((_, detail)) = story_loss(&doc.annotations.paras, &back.annotations.paras) {
        return Some(NativeLoss {
            detail,
            ..whole("comments")
        });
    }
    [
        ("styles", back.styles == doc.styles),
        ("document settings", back.props == doc.props),
        ("sources", back.sources == doc.sources),
        ("citations", back.citations == doc.citations),
        ("section settings", back.section == doc.section),
        ("pictures", back.objects == doc.objects),
        ("bookmarks", back.has_same_bookmarks(doc)),
        (
            "fonts",
            back.fonts == doc.fonts && back.font_alternates == doc.font_alternates,
        ),
    ]
    .into_iter()
    .find(|(_, same)| !same)
    .map(|(part, _)| whole(part))
}

/// The first paragraph of `a` that `b` does not match, with a description
/// of it and of what changed, or None if they match.
fn story_loss(a: &[quill_core::Paragraph], b: &[quill_core::Paragraph]) -> Option<(usize, String)> {
    let i = (0..a.len().max(b.len())).find(|&i| a.get(i) != b.get(i))?;
    let what = match (a.get(i), b.get(i)) {
        (Some(x), Some(y)) if x.text != y.text => "its text changed",
        (Some(x), Some(y)) if x.runs != y.runs || x.mark_chp != y.mark_chp => {
            "its character formatting changed"
        }
        (Some(x), Some(y)) if x.pap != y.pap || x.mark != y.mark => {
            "its paragraph formatting changed"
        }
        (Some(x), Some(y)) if x.row != y.row => "its table row settings changed",
        (Some(_), Some(_)) => "its section settings changed",
        (Some(_), None) => "it was missing",
        (None, _) => "an extra paragraph came after it",
    };
    let shown: String = a
        .get(i)
        .or(a.last())
        .map(|p| p.text.as_str())
        .unwrap_or("")
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let shown = shown.trim();
    let quote = if shown.is_empty() {
        "an empty paragraph".to_string()
    } else if shown.chars().count() > 40 {
        let cut: String = shown.chars().take(40).collect();
        format!("\u{201c}{}\u{2026}\u{201d}", cut.trim_end())
    } else {
        format!("\u{201c}{shown}\u{201d}")
    };
    let at = i.min(a.len().saturating_sub(1));
    Some((at, format!("at paragraph {} ({quote}): {what}", at + 1)))
}

// Assets are immutable once published: even an unlikely checksum collision
// or a user-owned file must not overwrite pictures used by an older save.
fn write_picture_file(path: &Path, bytes: &[u8]) -> Result<(), SaveFailure> {
    // Already published pictures need no new disk space.
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => return check_picture_file(path, bytes, metadata),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(picture_folder_error("inspect", path, e)),
    }
    let tmp = stage_picture(path, |file| file.write_all(bytes))?;
    let source = tmp
        .path
        .as_deref()
        .ok_or_else(|| "Missing picture path".to_owned())?;
    // Publish without replacing an existing asset, even in a concurrent save.
    match std::fs::hard_link(source, path) {
        Ok(()) => (),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let metadata =
                std::fs::symlink_metadata(path).map_err(|e| file_error("inspect", path, e))?;
            return check_picture_file(path, bytes, metadata);
        }
        Err(e) => return Err(picture_folder_error("create", path, e)),
    };
    Ok(sync_parent(path)?)
}

fn check_picture_file(
    path: &Path,
    bytes: &[u8],
    metadata: std::fs::Metadata,
) -> Result<(), SaveFailure> {
    if metadata.file_type().is_file() && metadata.len() == bytes.len() as u64 {
        let mut existing = Vec::new();
        std::fs::File::open(path)
            .and_then(|file| file.take(bytes.len() as u64 + 1).read_to_end(&mut existing))
            .map_err(|e| picture_folder_error("read", path, e))?;
        if existing == bytes {
            return Ok(());
        }
    }
    Err(format!(
        "{APP_NAME} did not replace the existing picture file: {}",
        path.display()
    )
    .into())
}

fn stage_picture(
    path: &Path,
    write: impl FnOnce(&mut std::fs::File) -> std::io::Result<()>,
) -> Result<atomic::TempCleanup, SaveFailure> {
    let mut tmp =
        atomic::picture_temp(path).map_err(|e| picture_folder_error("create", path, e))?;
    let mut file = tmp
        .file
        .take()
        .ok_or_else(|| "Missing picture file".to_owned())?;
    write(&mut file).map_err(|e| file_error("write", path, e))?;
    file.sync_all().map_err(|e| file_error("sync", path, e))?;
    Ok(tmp)
}

fn picture_folder_error(operation: &str, path: &Path, error: std::io::Error) -> SaveFailure {
    let kind = error.kind();
    let message = file_error(operation, path, error);
    if kind == std::io::ErrorKind::PermissionDenied {
        SaveFailure::PictureFolderDenied(message)
    } else {
        SaveFailure::Other(message)
    }
}

/// The folder a Markdown file's pictures are saved in, beside it: its name
/// with "_images" added, and anything but letters, digits, "-" and "_" in
/// the name made "_" so the file's links need no escaping.
pub fn markdown_pictures_folder(path: &Path) -> String {
    let stem = path
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let safe: String = stem
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let safe = safe.trim_matches('_');
    if safe.is_empty() {
        "images".into()
    } else {
        format!("{safe}_images")
    }
}

#[cfg(test)]
mod tests;

/// Sources read from a reference file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Imported {
    pub sources: Vec<quill_core::sources::Source>,
    /// Entries that could not be read as a source.
    pub skipped: usize,
}

/// The largest reference file Quill reads: far more than the most sources
/// a document holds could take.
const MAX_REFERENCE_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// Read the sources in a .bib (BibTeX) or RIS file, whichever its contents
/// are, with the extension as the tie-breaker.
pub fn import_sources(path: &Path) -> Result<Imported, String> {
    let bytes = read_file_with_limit(path, MAX_REFERENCE_FILE_BYTES)?;
    let text = String::from_utf8_lossy(&bytes);
    let head = text.trim_start_matches('\u{feff}').trim_start();
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let ris = head.starts_with("TY  -")
        || head.starts_with("TY -")
        || (!head.starts_with('@') && matches!(ext.as_str(), "ris" | "enw"));
    let found = if ris {
        ris::parse(&text)
    } else {
        bibtex::parse(&text)
    };
    if found.sources.is_empty() && found.skipped == 0 {
        return Err(format!(
            "{} has no BibTeX or RIS references in it.",
            path.file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
        ));
    }
    Ok(found)
}

/// Save `sources` as a .bib file at `path`.
pub fn save_bibtex(sources: &[quill_core::sources::Source], path: &Path) -> Result<(), String> {
    write_atomic(path, bibtex::write(sources).as_bytes())
}
