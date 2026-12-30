//! Reading .docx files.
//!
//! The reader keeps what the original can express. Modern extras either map to
//! the nearest feature of the original (list numbering becomes literal numbers
//! and a tab, as the original's Renumber would leave them) or are dropped
//! (comments, content controls' chrome). Text is never dropped on purpose.

use super::cells::{Under, Unders};
use super::controls::Known;
use crate::report::ImportReport;
use crate::xml::{self, Element};
use crate::zip::Archive;
use quill_core::para::{Paragraph, chars};
use quill_core::props::{CharProps, ParaProps, StyleId};
use quill_core::{Document, StoryId};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

mod drawings;
mod fields;
mod formatting;
mod numbering;
mod package;
mod runs;
mod sections;
mod styles;
mod tables;

pub(crate) use fields::{button_text, hyperlink_field, known_field, ruby_brackets};
pub(crate) use formatting::{alignment, read_shading, underline};
pub(crate) use numbering::empty_level;
pub(crate) use sections::columns;
use styles::Theme;

struct XmlParts<'a> {
    zip: &'a Archive<'a>,
    parsed: HashMap<String, Option<Arc<Element>>>,
    budget: xml::Budget,
}

impl<'a> XmlParts<'a> {
    fn new(zip: &'a Archive<'a>) -> XmlParts<'a> {
        XmlParts {
            zip,
            parsed: HashMap::new(),
            budget: xml::Budget::new(),
        }
    }

    fn get(&mut self, name: &str) -> Result<Option<Arc<Element>>, String> {
        if let Some(part) = self.parsed.get(name) {
            return Ok(part.clone());
        }
        let part = match self.zip.read(name).map_err(|e| e.to_string())? {
            Some(bytes) => Some(Arc::new(xml::parse_with_budget(&bytes, &mut self.budget)?)),
            None => None,
        };
        self.parsed.insert(name.to_string(), part.clone());
        Ok(part)
    }
}

pub fn read(data: &[u8]) -> Result<Document, String> {
    read_reported(data).map(|(doc, _)| doc)
}

/// Like `read`, with the fields of forms (`quill_core::control`).
pub fn read_fields(data: &[u8]) -> Result<Document, String> {
    let read = quill_core::revision::strict(|| read_classified(data, true));
    match read {
        Ok(Ok((doc, _))) => Ok(doc),
        Ok(Err(ReadError::Invalid(why))) => Err(why),
        Ok(Err(ReadError::MissingDocumentPart)) | Err(_) => Err("not a document".into()),
    }
}

/// Like `read`, with what could not be kept exactly.
pub fn read_reported(data: &[u8]) -> Result<(Document, ImportReport), String> {
    read_classified(data, false).map_err(|error| match error {
        ReadError::MissingDocumentPart => "the file has no document part".into(),
        ReadError::Invalid(message) => message,
    })
}

pub(crate) enum ReadError {
    MissingDocumentPart,
    Invalid(String),
}

impl From<String> for ReadError {
    fn from(message: String) -> Self {
        Self::Invalid(message)
    }
}

/// The text that an element of a paragraph stands for there: the element's
/// first byte, and where the text begins and ends in the paragraph.
pub(super) type Shown = (u32, Range<usize>);

/// Where a paragraph directly in the body or in a cell came from.
pub(super) struct Origin {
    /// Its place in the main text, or in the header or footer it is in.
    pub para: usize,
    /// Its element's first byte, after any byte order mark.
    pub at: u32,
    /// What is under its style in the cell, in `Origins::unders`.
    pub under: Option<usize>,
    /// What all there is in it but text stands for.
    pub shown: Vec<Shown>,
}

impl Origin {
    /// What the paragraph begins with was changed, and it is `is` bytes long
    /// and not `was`. What was in that stands for nothing now.
    fn move_shown(&mut self, was: usize, is: usize) {
        self.shown.retain_mut(|(_, text)| {
            let ends = [text.start, text.end].map(|at| (at + is).checked_sub(was));
            let [Some(start), Some(end)] = ends else {
                return false;
            };
            *text = start..end;
            true
        });
    }
}

/// Where those paragraphs began in the file.
pub(super) struct Origins {
    /// The main document part's path.
    pub part: String,
    /// Those of the main text, in the order of the file.
    pub paragraphs: Vec<Origin>,
    pub headers: HeaderOrigins,
    pub unders: Unders,
    pub names: Names,
}

/// Where the headers and footers came from.
#[derive(Default)]
pub(super) struct HeaderOrigins {
    /// The path of the part each is in, by its section and which it is. That
    /// of one the file names but does not have is empty.
    pub parts: Vec<((usize, StoryId), String)>,
    /// The paragraphs of each part, by its path.
    pub paragraphs: HashMap<String, Vec<Origin>>,
    /// Which of these parts each note is in, by its number in the document.
    pub notes: HashMap<u32, (usize, StoryId)>,
}

/// What the file calls the styles of the document, by their numbers. One it
/// does not have is not there.
#[derive(Debug, Default)]
pub(super) struct Names {
    pub styles: HashMap<StyleId, String>,
    pub characters: HashMap<u16, String>,
    /// The lists, numbered from one as paragraphs have them.
    pub lists: HashMap<u32, String>,
    /// The definitions of lists, in order.
    pub definitions: Vec<String>,
}

impl Names {
    fn of(reader: &Reader) -> Names {
        // The first of several, in the order of their letters.
        fn turned<N: Copy + Eq + std::hash::Hash>(ids: &HashMap<String, N>) -> HashMap<N, String> {
            let mut all: Vec<_> = ids.iter().collect();
            all.sort_unstable_by(|a, b| b.0.cmp(a.0));
            all.into_iter()
                .map(|(name, n)| (*n, name.clone()))
                .collect()
        }
        Names {
            styles: turned(&reader.styles),
            characters: turned(&reader.character_ids),
            lists: turned(&reader.list_ids),
            definitions: reader.definition_ids.clone(),
        }
    }
}

/// Like `read`, with where each body paragraph came from, and with the fields of
/// forms if `reads_fields`.
pub(super) fn read_with_origins(
    data: &[u8],
    reads_fields: bool,
) -> Result<(Document, Origins), String> {
    match read_package(data, reads_fields) {
        Ok((doc, _, origins)) => Ok((doc, origins)),
        Err(ReadError::MissingDocumentPart) => Err("the file has no document part".into()),
        Err(ReadError::Invalid(message)) => Err(message),
    }
}

pub(crate) fn read_classified(
    data: &[u8],
    reads_fields: bool,
) -> Result<(Document, ImportReport), ReadError> {
    read_package(data, reads_fields).map(|(doc, report, _)| (doc, report))
}

fn read_package(
    data: &[u8],
    reads_fields: bool,
) -> Result<(Document, ImportReport, Origins), ReadError> {
    let zip = Archive::open(data).map_err(|e| e.to_string())?;
    let mut parts = XmlParts::new(&zip);
    let main_path = main_part_path(&mut parts)?;
    let dir = main_path
        .rsplit_once('/')
        .map(|(d, _)| format!("{d}/"))
        .unwrap_or_default();
    let document = parts
        .get(&main_path)?
        .ok_or(ReadError::MissingDocumentPart)?;
    let mut r = Reader::new(&zip);
    r.reads_fields = reads_fields;
    if reads_fields {
        let main = zip.read(&main_path).map_err(|e| e.to_string())?;
        r.known_controls = main.and_then(|xml| super::controls::known(&xml));
    }
    let file = main_path.rsplit('/').next().unwrap_or("document.xml");
    let main_rels = parts.get(&format!("{dir}_rels/{file}.rels"))?;
    let main_rels = main_rels.as_ref();
    // The font table first, so the document's fonts keep its order.
    r.read_font_table(&mut parts, main_rels, &dir)?;
    r.read_side_parts(&mut parts, &dir)?;
    let body = document
        .child("body")
        .ok_or_else(|| ReadError::Invalid("the document has no body".into()))?;
    r.keeper.part = main_path.clone();
    r.images = load_images(main_rels, &dir);
    r.links = load_links(main_rels);
    r.read_body(body)?;
    let main_text = r.take_origins();
    r.read_headers_and_footers(&mut parts, main_rels, &dir)?;
    r.read_notes(&mut parts, main_rels, &dir)?;
    r.read_comments(&mut parts, main_rels, &dir)?;
    let origins = Origins {
        part: main_path,
        paragraphs: main_text,
        headers: std::mem::take(&mut r.header_origins),
        unders: Unders {
            all: std::mem::take(&mut r.unders),
            fonts: r.doc.fonts.clone(),
        },
        names: Names::of(&r),
    };
    let (doc, report) = r.finish().map_err(ReadError::Invalid)?;
    Ok((doc, report, origins))
}

/// The main document part's path, from the package relationships.
fn main_part_path(parts: &mut XmlParts) -> Result<String, String> {
    Ok(parts
        .get("_rels/.rels")?
        .and_then(|rels| {
            rels.children_named("Relationship")
                .find(|r| {
                    r.attr("Type")
                        .is_some_and(|t| t.ends_with("/officeDocument"))
                })
                .and_then(|r| {
                    r.attr("Target")
                        .map(|t| t.trim_start_matches('/').to_string())
                })
        })
        .unwrap_or_else(|| "word/document.xml".to_string()))
}

fn indent_fields(ind: Option<&Element>) -> (bool, bool) {
    (
        ind.is_some_and(|i| i.int("left").or_else(|| i.int("start")).is_some()),
        ind.is_some_and(|i| i.int("hanging").or_else(|| i.int("firstLine")).is_some()),
    )
}

struct StyleNumbering {
    num_id: String,
    level: Option<usize>,
    /// Left and first-line indents explicitly set by the style chain.
    indents: (bool, bool),
}

struct Reader<'a, 'data> {
    zip: &'a Archive<'data>,
    doc: Document,
    /// Fields of forms are kept as such, and not only their text.
    reads_fields: bool,
    /// What the main part says of its content controls, by where each begins, if those
    /// are kept. None if that cannot be told.
    known_controls: Option<HashMap<u32, Known>>,
    /// The paragraph that is read is directly in the body.
    in_body: bool,
    /// The authors and dates of tracked changes seen, to keep a hostile
    /// file from filling the revision table (see `stamp`).
    stamps: HashSet<quill_core::revision::Stamp>,
    /// .docx style id -> our style id.
    styles: HashMap<String, StyleId>,
    /// Character styles: id -> their rPr, resolved through basedOn.
    char_styles: HashMap<String, Vec<Element>>,
    /// The ids of the Hyperlink and FollowedHyperlink character styles.
    link_styles: HashSet<String>,
    /// Inside the result of a TOC field, which can run over many
    /// paragraphs: Word draws its links without the Hyperlink style's
    /// color and underline there.
    in_contents: bool,
    character_ids: HashMap<String, u16>,
    rpr_depth: u8,
    theme: Theme,
    /// The lists, by the file's numId.
    list_ids: HashMap<String, u32>,
    /// The abstractNumId of each list definition, in order.
    definition_ids: Vec<String>,
    /// The list numbering each paragraph style gives its paragraphs, by
    /// the file's style id: the numId, and the level when it says.
    style_nums: HashMap<String, StyleNumbering>,
    /// The ids in `style_nums`, in the order of styles.xml.
    numbered_styles: Vec<String>,
    /// Numbering styles, by the file's style id, and the numId each uses.
    list_styles: HashMap<String, String>,
    /// Table styles by the file's id: each one's w:style element and those
    /// of the styles it is based on, base first.
    table_styles: HashMap<String, Arc<[Arc<Element>]>>,
    /// The table style tables without one of their own use.
    default_table_style: Option<String>,
    /// The fonts the file lists, in its order.
    declared_fonts: Vec<String>,
    /// The document's default paragraph and character format.
    defaults: (ParaProps, CharProps),
    /// While a table cell is read: what its table style puts under the styles
    /// of its paragraphs, in `unders`.
    cell_under: Option<usize>,
    unders: Vec<Under>,
    /// A table of contents, index or sequence number made elsewhere is open:
    /// its start is marked and its end is not yet.
    foreign_depth: usize,
    /// The Zotero field open where a paragraph starts or ends: a
    /// bibliography, which runs on over its entries.
    zotero_open: u32,
    /// The file has sources Quill took (APA), so its CITATION fields are
    /// citations and its BIBLIOGRAPHY field is a bibliography.
    citing: bool,
    /// A BIBLIOGRAPHY field was met in the main text.
    saw_bibliography: bool,
    /// The pictures the part being read refers to, by relationship id.
    images: HashMap<String, String>,
    /// Cuts out the objects Quill keeps but cannot show.
    keeper: super::kept::Keeper,
    /// Converted pictures by their package path, shared by every placement.
    picture_cache: HashMap<String, Option<quill_core::Picture>>,
    /// The hyperlink targets the part being read refers to, by
    /// relationship id.
    links: HashMap<String, String>,
    /// Footnote and endnote references met so far: (endnote, the file's
    /// id) to our note id.
    note_ids: HashMap<(bool, String), u32>,
    /// Comment references met so far: the file's id to our note id.
    comment_ids: HashMap<String, u32>,
    /// The comments whose text is being read (`w:commentRangeStart`), by
    /// our id; the last is the innermost.
    open_comments: Vec<u32>,
    /// Provisional numbers for comment ranges, by Word's id (see
    /// `crate::comments`).
    range_keys: HashMap<String, u32>,
    /// The note being read from footnotes.xml or endnotes.xml.
    reading_note: u32,
    /// Which part of the package is being read.
    part: Part,
    /// Comments made in a footnote: (the note, the comment). Quill keeps
    /// comments only in the main text, so these go on the note's mark.
    note_comments: Vec<(u32, u32)>,
    /// A custom mark's text follows the reference just read.
    custom_mark: Option<u32>,
    /// Each section's header and footer references, in order: the kind
    /// and the relationship id.
    section_refs: Vec<Vec<(StoryId, String)>>,
    report: ImportReport,
    /// The page setup of each section before the last.
    page_sizes: Vec<[Option<i32>; 2]>,
    section_margin_fields: Vec<[Option<i32>; 5]>,
    /// Text box paragraphs, to follow the paragraph being read.
    pending: Vec<Paragraph>,
    /// Floating pictures and text boxes as framed paragraphs, to go before
    /// the paragraph they are anchored to.
    floating: Vec<Paragraph>,
    /// Counts what has been built, so a small file that asks for
    /// millions of paragraphs stops at Quill's limits.
    budget: crate::ReadBudget,
    /// Reading the text of a text box, whose own drawings stay in it.
    in_box: u32,
    /// See `Origins::paragraphs`.
    origins: Vec<Origin>,
    header_origins: HeaderOrigins,
    /// See `Origin::shown`, for the paragraph being read or just read.
    shown: Vec<Shown>,
    /// The paragraph being read is in a table.
    in_table: bool,
    /// The cells of the table being read, if it is directly in the body, that can
    /// have fields of a form in them.
    plain_cells: HashSet<*const Element>,
    /// How many tables deep the cell being read is: 0 outside any table.
    table_depth: u8,
}
impl<'a, 'data> Reader<'a, 'data> {
    fn new(zip: &'a Archive<'data>) -> Reader<'a, 'data> {
        Reader {
            zip,
            doc: Document::for_import(),
            stamps: HashSet::new(),
            styles: HashMap::new(),
            char_styles: HashMap::new(),
            link_styles: HashSet::new(),
            in_contents: false,
            character_ids: HashMap::new(),
            rpr_depth: 0,
            theme: Theme::default(),
            list_ids: HashMap::new(),
            definition_ids: Vec::new(),
            style_nums: HashMap::new(),
            numbered_styles: Vec::new(),
            list_styles: HashMap::new(),
            images: HashMap::new(),
            keeper: Default::default(),
            picture_cache: HashMap::new(),
            links: HashMap::new(),
            note_ids: HashMap::new(),
            comment_ids: HashMap::new(),
            open_comments: Vec::new(),
            range_keys: HashMap::new(),
            reading_note: 0,
            part: Part::Main,
            note_comments: Vec::new(),
            custom_mark: None,
            section_refs: Vec::new(),
            report: ImportReport::default(),
            page_sizes: Vec::new(),
            section_margin_fields: Vec::new(),
            pending: Vec::new(),
            floating: Vec::new(),
            in_box: 0,
            origins: Vec::new(),
            header_origins: HeaderOrigins::default(),
            shown: Vec::new(),
            in_table: false,
            plain_cells: HashSet::new(),
            table_depth: 0,
            table_styles: HashMap::new(),
            default_table_style: None,
            declared_fonts: Vec::new(),
            defaults: (ParaProps::default(), CharProps::default()),
            cell_under: None,
            unders: Vec::new(),
            foreign_depth: 0,
            zotero_open: 0,
            citing: false,
            saw_bibliography: false,
            reads_fields: false,
            known_controls: None,
            in_body: false,
            budget: crate::ReadBudget::default(),
        }
    }
}

/// Whether the body holds tracked changes Quill accepts rather than
/// keeps: formatting or table structure.
fn has_unkept_changes(e: &Element) -> bool {
    e.elements().any(|c| {
        matches!(
            c.name.as_str(),
            "pPrChange"
                | "sectPrChange"
                | "tblPrChange"
                | "tblPrExChange"
                | "tblGridChange"
                | "trPrChange"
                | "tcPrChange"
                | "numberingChange"
                | "cellIns"
                | "cellDel"
                | "cellMerge"
        ) || (c.name == "trPr" && (c.child("ins").is_some() || c.child("del").is_some()))
            || has_unkept_changes(c)
    })
}

/// The children named `name`, including those Word wraps in content
/// controls (`w:sdt`) or custom XML, as it can wrap a table's rows and
/// cells.
fn wrapped<'e>(e: &'e Element, name: &str) -> Vec<&'e Element> {
    let mut out = Vec::new();
    for c in e.elements() {
        if c.name == name {
            out.push(c);
        } else if c.name == "sdt" {
            if let Some(content) = c.child("sdtContent") {
                out.extend(wrapped(content, name));
            }
        } else if matches!(c.name.as_str(), "customXml" | "ins" | "moveTo") {
            out.extend(wrapped(c, name));
        }
    }
    out
}

/// The first element named `name` anywhere inside `e`.
fn descendant<'a>(e: &'a Element, name: &str) -> Option<&'a Element> {
    for c in e.elements() {
        if c.name == name {
            return Some(c);
        }
        if let Some(d) = descendant(c, name) {
            return Some(d);
        }
    }
    None
}

/// Hyperlink relationships: id to target.
fn load_links(rels: Option<&Arc<Element>>) -> HashMap<String, String> {
    let Some(rels) = rels else {
        return HashMap::new();
    };
    rels.children_named("Relationship")
        .filter(|rel| rel.attr("Type").is_some_and(|t| t.ends_with("/hyperlink")))
        .filter_map(|rel| Some((rel.attr("Id")?.to_string(), rel.attr("Target")?.to_string())))
        .collect()
}

/// The image relationships of a part. Their package entries stay compressed
/// until the document actually refers to them.
fn load_images(rels: Option<&Arc<Element>>, dir: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Some(rels) = rels else {
        return out;
    };
    for rel in rels.children_named("Relationship") {
        if !rel.attr("Type").is_some_and(|t| t.ends_with("/image")) {
            continue;
        }
        let (Some(id), Some(target)) = (rel.attr("Id"), rel.attr("Target")) else {
            continue;
        };
        let path = match target.strip_prefix('/') {
            Some(abs) => abs.to_string(),
            None => format!("{dir}{target}"),
        };
        out.insert(id.to_string(), path);
    }
    out
}

fn twips_or(e: &Element, name: &str, default: i32) -> i32 {
    e.int(name).unwrap_or(default)
}

/// The parts of a package that hold text.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Main,
    Header,
    Note,
    Comment,
}

/// The words of the notes, to put in place of the marks that refer to them
/// where Quill keeps no notes: in headers, footers and other notes.
struct AsideNotes {
    words: HashMap<u32, String>,
    /// The notes with a mark of their own in place of a number, and it.
    own_marks: HashMap<u32, String>,
    /// How much more text may be put in. A small file can refer to one long
    /// note any number of times.
    room: usize,
    /// Whether there were any such marks.
    any: bool,
}

impl AsideNotes {
    /// `labels` is what each citation shows.
    fn of(
        notes: &HashMap<u32, Vec<Paragraph>>,
        own_marks: HashMap<u32, String>,
        labels: &HashMap<u32, String>,
    ) -> AsideNotes {
        // A mark or picture among the words would have nothing to say what
        // it is where they go.
        let shown = |p: &Paragraph| {
            let mut out = String::with_capacity(p.text.len());
            for (at, c) in p.text.char_indices() {
                match c {
                    chars::FOOTNOTE | chars::ANNOTATION | chars::OBJECT => {}
                    chars::CITATION => {
                        let label = labels.get(&p.chp_of_char(at).object);
                        out.push_str(label.map_or("", String::as_str));
                    }
                    c => out.push(c),
                }
            }
            out
        };
        let words = |paras: &Vec<Paragraph>| {
            let texts = paras.iter().map(shown);
            let texts: Vec<String> = texts
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect();
            texts.join(" ")
        };
        AsideNotes {
            words: notes.iter().map(|(&id, n)| (id, words(n))).collect(),
            own_marks,
            room: 4_000_000,
            any: false,
        }
    }

    /// Put the words of each note `p` refers to in place of its mark. `own`
    /// is the note `p` is in, if any, and whether `p` is its first: the
    /// note's number stays wherever its text has it, but for the start of a
    /// later paragraph, and a mark of its own is text anywhere but at the
    /// start of the note.
    fn put_in(&mut self, p: &mut Paragraph, own: Option<(u32, bool)>) {
        let starts = own.and_then(|(id, first)| first.then_some(id));
        let marks: Vec<usize> = p
            .text
            .char_indices()
            .filter(|&(_, c)| c == chars::FOOTNOTE)
            .map(|(at, _)| at)
            .filter(|&at| at != 0 || Some(p.chp_of_char(at).object) != starts)
            .collect();
        for &at in marks.iter().rev() {
            let id = p.chp_of_char(at).object;
            let chp = CharProps {
                object: 0,
                ..p.chp_at(at)
            };
            let end = at + chars::FOOTNOTE.len_utf8();
            if own.is_some_and(|(note, _)| note == id) {
                if let Some(mark) = self.own_marks.get(&id) {
                    p.remove(at, end);
                    p.insert(at, mark, chp);
                }
                continue;
            }
            p.remove(at, end);
            self.any = true;
            if let Some(words) = self.words.get(&id).filter(|w| w.len() <= self.room) {
                self.room -= words.len();
                p.insert(at, words, chp);
            }
        }
        // First in a later paragraph, a mark would start a note and cut this
        // one short, however many there are. A field's mark before it may yet
        // be dropped.
        while own.is_some_and(|(_, first)| !first)
            && let Some((at, c)) = p
                .text
                .char_indices()
                .find(|&(at, _)| !p.chp_of_char(at).field_marker)
            && c == chars::FOOTNOTE
        {
            p.remove(at, at + c.len_utf8());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::formatting::parse_color;
    use super::sections::read_note_properties;
    use super::styles::canonical_paragraph_style_name;
    use super::tables::style_layers;
    use super::*;
    use crate::docx::read::drawings::{read_frame, vml_length};
    use crate::report as notes;
    use quill_core::document::FootnotePosition;
    use quill_core::para::Mark;
    use quill_core::props::{BorderStyle, LineSpacing, Rgb};

    /// Another program's file may name two styles alike. Each keeps its own
    /// formatting; the second used to replace the first, Normal included.
    #[test]
    fn styles_of_one_name_stay_two_styles() {
        let style = |id: &str, name: &str, color: &str| {
            format!(
                r#"<w:style w:type="paragraph" w:styleId="{id}"><w:name w:val="{name}"/><w:rPr><w:color w:val="{color}"/></w:rPr></w:style>"#
            )
        };
        let styles = format!(
            r#"<w:styles xmlns:w="w">{}{}{}{}{}</w:styles>"#,
            style("Normal", "Normal", "FF0000"),
            style("Other", "normal", "00FF00"),
            style("Own", "Own", "0000FF"),
            style("Own", "Own", "0000FF"),
            style("Third", "Normal 2", "112233"),
        );
        let mut z = crate::zip::Writer::new(0);
        z.add(
            "word/document.xml",
            br#"<w:document xmlns:w="w"><w:body><w:p><w:pPr><w:pStyle w:val="Other"/></w:pPr><w:r><w:t>a</w:t></w:r></w:p></w:body></w:document>"#,
        );
        z.add("word/styles.xml", styles.as_bytes());
        let doc = crate::docx::read(&z.finish()).unwrap();
        let color = |name: &str| doc.styles.get(doc.styles.find(name).unwrap()).chp.color;
        assert_eq!(color("Normal"), Rgb(0xFF0000));
        assert_eq!(color("normal 3"), Rgb(0x00FF00));
        assert_eq!(color("Normal 2"), Rgb(0x112233));
        assert_eq!(color("Own"), Rgb(0x0000FF));
        assert!(doc.styles.find("Own 2").is_none());
        assert_eq!(doc.styles.get(doc.main.paras[0].pap.style).name, "normal 3");
    }

    #[test]
    fn xml_parts_are_parsed_once_by_path() {
        let mut writer = crate::zip::Writer::new(0);
        writer.add("word/header1.xml", b"<w:hdr xmlns:w=\"w\"><w:p/></w:hdr>");
        let bytes = writer.finish();
        let archive = Archive::open(&bytes).unwrap();
        let mut parts = XmlParts::new(&archive);
        let first = parts.get("word/header1.xml").unwrap().unwrap();
        let second = parts.get("word/header1.xml").unwrap().unwrap();
        assert!(Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn image_relationships_keep_paths_without_loading_entries() {
        let rels = Arc::new(
            xml::parse(
                br#"<Relationships><Relationship Id="pic" Type="x/image" Target="media/p.png"/></Relationships>"#,
            )
            .unwrap(),
        );
        let images = load_images(Some(&rels), "word/");
        assert_eq!(
            images.get("pic").map(String::as_str),
            Some("word/media/p.png")
        );
    }

    #[test]
    fn table_style_layers_share_the_parsed_xml() {
        let style = Arc::new(Element {
            name: "style".into(),
            children: vec![crate::xml::Node::Element(Element {
                name: "tblStylePr".into(),
                attrs: vec![("type".into(), "wholeTable".into())],
                children: vec![crate::xml::Node::Element(Element {
                    name: "tcPr".into(),
                    ..Default::default()
                })],
                ..Default::default()
            })],
            ..Default::default()
        });
        let layers = style_layers(std::slice::from_ref(&style), &["wholeTable"]);
        assert_eq!(layers.len(), 2);
        assert!(layers.iter().all(|layer| Arc::ptr_eq(&layer.owner, &style)));
        assert_eq!(layers[1].element().name, "tblStylePr");
    }

    /// A .docx with just this body.
    fn docx(body: &str) -> Vec<u8> {
        let xml = format!(
            r#"<?xml version="1.0"?><w:document xmlns:w="w" xmlns:wps="s" xmlns:wp="p" xmlns:mc="m" xmlns:v="v"><w:body>{body}</w:body></w:document>"#
        );
        let mut zip = crate::zip::Writer::new(0);
        zip.add("word/document.xml", xml.as_bytes());
        zip.finish()
    }

    #[test]
    fn a_huge_list_label_pattern_is_cut_short() {
        let ns = r#"xmlns:w="w""#;
        let text = "%1".repeat(100_000);
        let mut zip = crate::zip::Writer::new(0);
        zip.add(
            "word/document.xml",
            format!(r#"<w:document {ns}><w:body><w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>x</w:t></w:r></w:p></w:body></w:document>"#).as_bytes(),
        );
        zip.add(
            "word/numbering.xml",
            format!(r#"<w:numbering {ns}><w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:start w:val="1000000"/><w:numFmt w:val="chicago"/><w:lvlText w:val="{text}"/></w:lvl></w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num></w:numbering>"#).as_bytes(),
        );
        let doc = read(&zip.finish()).unwrap();
        assert!(doc.main.paras[0].text.chars().count() < 2_000);
    }

    #[test]
    fn a_docx_with_too_many_paragraphs_is_refused() {
        let body = "<w:p/>".repeat(quill_core::limits::MAX_PARAGRAPHS + 1000);
        let err = read(&docx(&body)).unwrap_err();
        assert!(err.contains("too large"), "{err}");
    }

    #[test]
    fn extreme_numbers_in_a_docx_read_without_panicking() {
        for n in ["-2147483648", "2147483647", "1e308", "-1e308", "NaN", "inf"] {
            let body = format!(
                r#"<w:p><w:pPr><w:ind w:hanging="{n}" w:left="{n}" w:firstLine="{n}"/><w:spacing w:line="{n}" w:lineRule="exact" w:before="{n}" w:after="{n}"/><w:pBdr><w:top w:val="single" w:space="{n}" w:sz="{n}"/></w:pBdr></w:pPr><w:r><w:rPr><w:position w:val="{n}"/><w:spacing w:val="{n}"/></w:rPr><w:t>x</w:t></w:r></w:p><w:sectPr><w:pgMar w:top="{n}" w:bottom="{n}" w:left="{n}" w:right="{n}"/></w:sectPr>"#
            );
            let _ = read(&docx(&body));
        }
        let body =
            r#"<w:p><w:pPr><w:ind w:hanging="-2147483648"/></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#;
        assert!(read(&docx(body)).is_ok());
        let grid = r#"<w:gridCol w:w="1000000"/>"#.repeat(3_000);
        let body = format!(
            r#"<w:tbl><w:tblGrid>{grid}</w:tblGrid><w:tr><w:trPr><w:gridBefore w:val="3000"/></w:trPr><w:tc><w:p/></w:tc></w:tr><w:tr><w:tc><w:tcPr><w:gridSpan w:val="3000"/></w:tcPr><w:p/></w:tc></w:tr></w:tbl>"#
        );
        assert!(read(&docx(&body)).is_ok());
    }

    #[test]
    fn a_row_with_no_cells_is_left_out() {
        let body = r#"<w:tbl><w:tr></w:tr><w:tr><w:tc><w:p><w:r><w:t>A</w:t></w:r></w:p></w:tc></w:tr><w:tr/></w:tbl><w:p/>"#;
        let doc = read(&docx(body)).unwrap();
        let rows: Vec<_> = doc
            .main
            .paras
            .iter()
            .filter_map(|p| p.row.as_ref())
            .collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].cells.len(), 1);
    }

    #[test]
    fn cells_past_the_row_limit_join_the_last_cell() {
        let cells: String = (0..300)
            .map(|i| format!("<w:tc><w:p><w:r><w:t>c{i}</w:t></w:r></w:p></w:tc>"))
            .collect();
        let body = format!("<w:tbl><w:tr>{cells}</w:tr></w:tbl><w:p/>");
        let (doc, report) = read_reported(&docx(&body)).unwrap();
        assert!(report.notes().contains(&notes::WIDE_ROWS));
        let paras = &doc.main.paras;
        let row = paras.iter().find_map(|p| p.row.as_ref()).unwrap();
        assert_eq!(row.cells.len(), 255);
        let ends = paras.iter().filter(|p| p.mark == Mark::CellEnd).count();
        assert_eq!(ends, 255);
        let last = paras.iter().position(|p| p.text == "c299").unwrap();
        assert_eq!(paras[last].mark, Mark::CellEnd);
        assert_eq!(paras[last - 1].text, "c298");
        assert_eq!(paras[last - 1].mark, Mark::Paragraph);
    }

    #[test]
    fn empty_cells_count_toward_the_size_limit() {
        // Each empty cell becomes a paragraph of its own.
        let row = format!("<w:tr>{}</w:tr>", "<w:tc/>".repeat(255));
        let body = format!("<w:tbl>{}</w:tbl>", row.repeat(1_000));
        let err = read_reported(&docx(&body)).unwrap_err();
        assert!(err.contains("too large"), "{err}");

        // One row of far more empty cells than the paragraph limit stops
        // inside the row.
        let cells = "<w:tc/>".repeat(quill_core::limits::MAX_PARAGRAPHS + 10_000);
        let body = format!("<w:tbl><w:tr>{cells}</w:tr></w:tbl>");
        let err = read_reported(&docx(&body)).unwrap_err();
        assert!(err.contains("too large"), "{err}");
    }

    #[test]
    fn a_page_number_inside_a_link_stays_a_field() {
        let field = |instr: &str, shown: &str, lock: &str| {
            format!(
                r#"<w:r><w:fldChar w:fldCharType="begin"{lock}/></w:r><w:r><w:instrText>{instr}</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>{shown}</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#
            )
        };
        let body = format!(
            r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> HYPERLINK "https://example.com" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t xml:space="preserve">p </w:t></w:r>{}<w:r><w:t xml:space="preserve"> </w:t></w:r>{}{}<w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:t xml:space="preserve"> after</w:t></w:r></w:p>"#,
            field(" PAGE ", "7", ""),
            field(" PAGE ", "9", r#" w:fldLock="1""#),
            field(" AUTHOR ", "Ada", ""),
        );
        let doc = read(&docx(&body)).unwrap();
        let p = &doc.main.paras[0];
        // The page number is Quill's field; a locked one and one Quill
        // does not have keep the result Word stored.
        assert_eq!(p.text, "p \u{E000} 9Ada after");
        assert_ne!(p.chp_of_char(2).link, 0);
        assert_ne!(p.chp_of_char("p \u{E000} 9Ad".len()).link, 0);
        assert_eq!(p.chp_of_char(p.text.len() - 1).link, 0);
    }

    #[test]
    fn a_symbol_keeps_its_own_font() {
        let doc = read(&docx(
            r#"<w:p><w:r><w:rPr><w:rFonts w:ascii="Arial"/></w:rPr><w:t>ok </w:t><w:sym w:font="Wingdings" w:char="F04A"/><w:t> done</w:t></w:r></w:p>"#,
        ))
        .unwrap();
        let p = &doc.main.paras[0];
        assert_eq!(p.text, "ok J done");
        assert_eq!(doc.font_name(p.chp_of_char(0).font), "Arial");
        assert_eq!(doc.font_name(p.chp_of_char(3).font), "Wingdings");
        assert_eq!(doc.font_name(p.chp_of_char(5).font), "Arial");
    }

    #[test]
    fn colors_take_exactly_six_digits() {
        let doc = read(&docx(
            r#"<w:p><w:pPr><w:pBdr><w:top w:val="none" w:color="FF000000"/><w:bottom w:val="single" w:color="1234567"/></w:pBdr></w:pPr><w:r><w:rPr><w:color w:val="FFC0FFEE"/></w:rPr><w:t>x</w:t></w:r></w:p>"#,
        ))
        .unwrap();
        let p = &doc.main.paras[0];
        assert_eq!(p.pap.borders.top.color, Rgb::BLACK);
        assert_eq!(p.pap.borders.bottom.color, Rgb::BLACK);
        assert_eq!(p.runs[0].chp.color, Rgb::BLACK);
        assert_eq!(parse_color("C0FFEE"), Some(Rgb(0xC0FFEE)));
    }

    #[test]
    fn other_script_hints_in_character_styles_do_not_freeze_latin_font_and_size() {
        let mut zip = crate::zip::Writer::new(0);
        zip.add("word/document.xml", br#"<w:document xmlns:w="w"><w:body><w:p><w:r><w:rPr><w:rStyle w:val="OtherScript"/></w:rPr><w:t>Latin</w:t></w:r></w:p></w:body></w:document>"#);
        zip.add("word/styles.xml", br#"<w:styles xmlns:w="w"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:rPr><w:rFonts w:ascii="Georgia"/><w:sz w:val="42"/></w:rPr></w:style><w:style w:type="character" w:styleId="OtherScript"><w:name w:val="Other Script"/><w:rPr><w:rFonts w:eastAsia="MS Mincho" w:cs="Arial"/><w:szCs w:val="40"/></w:rPr></w:style></w:styles>"#);
        let mut doc = read(&zip.finish()).unwrap();
        let id = doc.styles.find_character("Other Script").unwrap();
        assert_eq!(doc.styles.character(id).unwrap().format.mask & 3, 0);
        let normal = doc.styles.get(0).clone();
        let font = doc.font_id("Helvetica");
        doc.redefine_style(
            0,
            normal.pap,
            CharProps {
                font,
                size: 36,
                ..normal.chp
            },
        );
        assert_eq!(
            (
                doc.main.paras[0].chp_of_char(0).font,
                doc.main.paras[0].chp_of_char(0).size
            ),
            (font, 36)
        );
    }

    #[test]
    fn thin_thick_borders_are_as_thick_as_words() {
        // Measured in Word 16.115: a 3 pt double line is two 3 pt strokes
        // 3 pt apart (9 pt); a 3 pt thin-thick line with a small gap is the
        // 3 pt stroke, a 0.75 pt gap and a 0.75 pt stroke (4.5 pt).
        let para = |val: &str| {
            format!(
                r#"<w:p><w:pPr><w:pBdr><w:bottom w:val="{val}" w:sz="24" w:space="1"/></w:pBdr></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#
            )
        };
        let body: String = ["single", "double", "thinThickSmallGap", "thickThinSmallGap"]
            .map(para)
            .concat();
        let mut zip = crate::zip::Writer::new(0);
        let xml = format!(r#"<w:document xmlns:w="w"><w:body>{body}</w:body></w:document>"#);
        zip.add("word/document.xml", xml.as_bytes());
        let doc = read(&zip.finish()).unwrap();
        let widths: Vec<_> = doc
            .main
            .paras
            .iter()
            .map(|p| (p.pap.borders.bottom.style, p.pap.borders.bottom.points()))
            .collect();
        assert_eq!(
            widths,
            [
                (BorderStyle::Single, 3.0),
                (BorderStyle::Double, 9.0),
                (BorderStyle::ThinThickSmallGap, 4.5),
                (BorderStyle::ThickThinSmallGap, 4.5),
            ]
        );
    }

    /// A document whose body is `body`, read.
    fn read_body(body: &str) -> (Document, crate::report::ImportReport) {
        let mut zip = crate::zip::Writer::new(0);
        let xml = format!(r#"<w:document xmlns:w="w"><w:body>{body}</w:body></w:document>"#);
        zip.add("word/document.xml", xml.as_bytes());
        super::read_reported(&zip.finish()).unwrap()
    }

    /// The document.xml of a saved file.
    fn part_xml(bytes: &[u8]) -> String {
        let part = crate::zip::Archive::open(bytes)
            .unwrap()
            .read("word/document.xml")
            .unwrap()
            .unwrap();
        String::from_utf8(part).unwrap()
    }

    fn twice_through_docx(mut doc: Document, check: impl Fn(&str, &Document)) {
        for _ in 0..2 {
            let bytes = crate::docx::write(&doc, 0);
            doc = crate::docx::read(&bytes).unwrap();
            check(&part_xml(&bytes), &doc);
            // The second DOCX save goes through a native save and reopen.
            doc = crate::native::read(&crate::native::write(&doc, 0)).unwrap();
        }
    }

    #[test]
    fn hidden_text_and_unpaired_boundaries_stay_literal() {
        for t in [
            ".e.;",
            ".f.memo;",
            ".e.note;",
            ".f.SEQ Table;1.e.;",
            ".quill-field.begin.SEQ Table;",
            ".quill-field.end;",
            ".quill-field.begin.SEQ Table;1.quill-field.end;",
            ".quill-field.begin.memo;.quill-field.end;",
        ] {
            let doc = read_body(&format!(r#"<w:p><w:r><w:rPr><w:vanish/></w:rPr><w:t>{t}</w:t></w:r><w:r><w:t>Body</w:t></w:r></w:p>"#)).0;
            twice_through_docx(doc, |xml, back| {
                assert!(!xml.contains("<w:fldChar"));
                let p = &back.main.paras[0];
                assert_eq!(p.text, format!("{t}Body"));
                assert_eq!(quill_core::contents::visible_text(p), "Body");
            });
        }
    }

    const FIELD_END: &str = r#"<w:r><w:fldChar w:fldCharType="end"/></w:r>"#;
    const CAPTION: &str =
        r#"<w:fldSimple w:instr="SEQ Table"><w:r><w:t>1</w:t></w:r></w:fldSimple>"#;

    #[test]
    fn deleting_one_imported_boundary_leaves_the_other_out_of_the_file() {
        for remove_start in [true, false] {
            let mut doc = read_body(&format!("<w:p>{CAPTION}</w:p>")).0;
            let pair = quill_core::contents::field_pairs(&doc.main.paras)
                .pop()
                .unwrap();
            let span = if remove_start { pair.start } else { pair.end };
            let p = &mut doc.main.paras[0];
            p.remove(span.start, span.end);
            twice_through_docx(doc, |xml, back| {
                assert!(!xml.contains("<w:fldChar"));
                assert_eq!(back.main.paras[0].text, "1");
            });
        }
    }

    #[test]
    fn locked_generated_fields_keep_the_lock_and_cached_result() {
        for instr in ["SEQ Table", r"TOC \h", "INDEX"] {
            for field in [
                format!(
                    r#"<w:fldSimple w:fldLock="true" w:instr="{instr}"><w:r><w:t>7</w:t></w:r></w:fldSimple>"#
                ),
                format!(
                    r#"<w:r><w:fldChar w:fldCharType="begin" w:fldLock="1"/></w:r><w:r><w:instrText>{instr}</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>7</w:t></w:r>{FIELD_END}"#
                ),
            ] {
                let doc = read_body(&format!("<w:p>{field}</w:p>")).0;
                twice_through_docx(doc, |xml, back| {
                    assert_eq!(
                        xml.matches(r#"fldCharType="begin" w:fldLock="1""#).count(),
                        1
                    );
                    assert!(xml.contains(&format!(" {instr} ")));
                    assert_eq!(quill_core::contents::visible_text(&back.main.paras[0]), "7");
                });
            }
        }
    }

    #[test]
    fn nested_caption_does_not_close_the_outer_contents_field() {
        let body = format!(
            r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>TOC \h</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>A</w:t></w:r></w:p><w:p>{CAPTION}</w:p><w:p>{FIELD_END}</w:p>"#
        );
        twice_through_docx(read_body(&body).0, |xml, back| {
            for kind in ["begin", "separate", "end"] {
                assert_eq!(xml.matches(&format!("fldCharType=\"{kind}\"")).count(), 2);
            }
            let pairs = quill_core::contents::field_pairs(&back.main.paras);
            assert_eq!(
                pairs.iter().map(|p| (p.first, p.last)).collect::<Vec<_>>(),
                [(1, 1), (0, 2)]
            );
        });
    }

    #[test]
    fn caption_before_a_native_index_keeps_both_fields() {
        for spacer in ["", "<w:p/>"] {
            let mut doc = read_body(&format!(r#"<w:p><w:r><w:rPr><w:vanish/></w:rPr><w:t>.i.cat;</w:t></w:r>{CAPTION}</w:p>{spacer}"#)).0;
            let pages = doc
                .index_entries()
                .into_iter()
                .map(|e| (e, 1, "1".to_string()))
                .collect::<Vec<_>>();
            let rows = doc.index_paragraphs(&pages, &Default::default());
            doc.place_index(rows);
            twice_through_docx(doc, |xml, back| {
                assert_eq!(xml.matches(" INDEX ").count(), 1);
                assert_eq!(xml.matches(" SEQ Table ").count(), 1);
                assert!(back.existing_index().is_some());
            });
        }
    }

    /// Quill's own index stays its own when a blank paragraph, not the last
    /// entry, ends the section, so opening the file has nothing to report.
    #[test]
    fn an_index_closed_by_a_blank_paragraph_is_still_quills() {
        let mut doc = read_body(
            r#"<w:p><w:r><w:rPr><w:vanish/></w:rPr><w:t>.i.cat;</w:t></w:r><w:r><w:t>Text</w:t></w:r></w:p>"#,
        )
        .0;
        let pages: Vec<_> = doc
            .index_entries()
            .into_iter()
            .map(|e| (e, 1, "1".to_string()))
            .collect();
        let rows = doc.index_paragraphs(&pages, &Default::default());
        doc.place_index(rows);
        let last = doc.existing_index().unwrap().end - 1;
        let mut blank = doc.main.paras[last].clone();
        blank.remove(0, blank.len());
        blank.pap.style = 0;
        doc.main.paras[last].mark = quill_core::para::Mark::Paragraph;
        doc.main.paras.insert(last + 1, blank);
        let range = doc.existing_index();
        assert_eq!(range.as_ref().map(|r| r.end), Some(last + 2));
        for _ in 0..2 {
            let bytes = crate::docx::write(&doc, 0);
            assert_eq!(part_xml(&bytes).matches(" INDEX ").count(), 1);
            let (back, report) = read_reported(&bytes).unwrap();
            assert!(report.notes().is_empty(), "{:?}", report.notes());
            assert_eq!(back.existing_index(), range);
            assert!(quill_core::contents::field_pairs(&back.main.paras).is_empty());
            doc = back;
        }
    }

    #[test]
    fn a_contents_index_and_sequence_number_from_word_stay_fields() {
        let field = |instr: &str, result: &str| {
            format!(
                r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve">{instr}</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>{result}"#
            )
        };
        let end = r#"<w:r><w:fldChar w:fldCharType="end"/></w:r>"#;
        // A contents list ending in a paragraph of its own, as Word's does,
        // with no section break after it, and an index with a tab in its
        // separator switch.
        let body = format!(
            r#"<w:sdt><w:sdtPr><w:docPartObj><w:docPartGallery w:val="Table of Contents"/></w:docPartObj></w:sdtPr><w:sdtContent><w:p><w:r><w:t>Contents</w:t></w:r></w:p><w:p>{}<w:r><w:t>One</w:t></w:r></w:p><w:p><w:r><w:t>Two</w:t></w:r></w:p><w:p>{end}</w:p></w:sdtContent></w:sdt><w:p><w:r><w:t xml:space="preserve">Table </w:t></w:r><w:fldSimple w:instr=" SEQ Table \* ARABIC "><w:r><w:t>1</w:t></w:r></w:fldSimple></w:p><w:p>{}<w:r><w:t>cat</w:t></w:r><w:r><w:tab/><w:t>4</w:t></w:r>{end}</w:p>"#,
            field(r#" TOC \o "1-3" "#, ""),
            field(
                r#" INDEX \e "</w:instrText><w:tab/><w:instrText>" \c "1" "#,
                ""
            ),
        );
        let (doc, report) = read_body(&body);
        assert_eq!(report.notes(), [crate::report::CONTENTS_FOR_WORD]);
        assert!(doc.props.live_toc.is_none());
        let visible: Vec<_> = doc
            .main
            .paras
            .iter()
            .map(quill_core::contents::visible_text)
            .collect();
        assert_eq!(visible, ["Contents", "One", "Two", "", "Table 1", "cat 4"]);
        let bytes = crate::docx::write(&doc, 0);
        let xml = part_xml(&bytes);
        for instr in [r#" TOC \o &quot;1-3&quot; "#, " SEQ Table \\* ARABIC "] {
            assert!(xml.contains(instr), "{instr} missing");
        }
        assert!(xml.contains(r#" INDEX \e &quot;</w:instrText><w:tab/><w:instrText xml:space="preserve">&quot; \c &quot;1&quot; </w:instrText>"#));
        assert_eq!(xml.matches(r#"fldCharType="begin""#).count(), 3);
        assert_eq!(xml.matches(r#"fldCharType="separate""#).count(), 3);
        assert_eq!(xml.matches(r#"fldCharType="end""#).count(), 3);
        // Saved and read again it is the same.
        let again = crate::docx::read(&bytes).unwrap();
        assert_eq!(part_xml(&crate::docx::write(&again, 0)), xml);
    }

    #[test]
    fn a_toc_in_a_quill_shaped_section_keeps_word_specific_switches() {
        let body = r#"
            <w:p>
                <w:pPr><w:pStyle w:val="TOC1"/><w:sectPr/></w:pPr>
                <w:fldSimple w:instr=' TOC \o "1-3" \t "Custom,1" \h '>
                    <w:r><w:t>Custom heading</w:t></w:r>
                </w:fldSimple>
            </w:p>
            <w:p><w:r><w:t>Body</w:t></w:r></w:p>
        "#;
        let mut zip = crate::zip::Writer::new(0);
        let xml = format!(r#"<w:document xmlns:w="w"><w:body>{body}</w:body></w:document>"#);
        zip.add("word/document.xml", xml.as_bytes());
        zip.add("word/styles.xml", br#"<w:styles xmlns:w="w"><w:style w:type="paragraph" w:styleId="TOC1"><w:name w:val="toc 1"/></w:style></w:styles>"#);
        let (doc, report) = super::read_reported(&zip.finish()).unwrap();
        assert_eq!(doc.existing_toc(), Some(0..1));
        assert!(doc.props.live_toc.is_none());
        // Quill can update it, so there is nothing to report.
        assert!(report.notes().is_empty());
        let xml = part_xml(&crate::docx::write(&doc, 0));
        assert!(xml.contains(r#" TOC \o &quot;1-3&quot; \t &quot;Custom,1&quot; \h "#));
    }

    #[test]
    fn contents_links_lose_the_hyperlink_style_look() {
        // Word draws the links of a TOC field's result without the
        // Hyperlink style's blue and underline, but keeps direct
        // formatting and draws links outside the field as usual.
        let link = |text: &str, direct: &str| {
            format!(
                r#"<w:hyperlink w:anchor="_Toc1"><w:r><w:rPr><w:rStyle w:val="Hyperlink"/>{direct}</w:rPr><w:t>{text}</w:t></w:r></w:hyperlink>"#
            )
        };
        let body = [
            format!("<w:p>{}</w:p>", link("before", "")),
            format!(
                r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> TOC \o "1-3" \h </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>{}</w:p>"#,
                link("first", "")
            ),
            format!("<w:p>{}</w:p>", link("red", r#"<w:color w:val="FF0000"/>"#)),
            format!(
                r#"<w:p>{}<w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#,
                link("last", "")
            ),
            format!("<w:p>{}</w:p>", link("after", "")),
        ]
        .concat();
        let mut zip = crate::zip::Writer::new(0);
        let xml = format!(r#"<w:document xmlns:w="w"><w:body>{body}</w:body></w:document>"#);
        zip.add("word/document.xml", xml.as_bytes());
        zip.add("word/styles.xml", br#"<w:styles xmlns:w="w"><w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:rPr><w:color w:val="0000FF"/><w:u w:val="single"/></w:rPr></w:style></w:styles>"#);
        let doc = read(&zip.finish()).unwrap();
        let looks: Vec<_> = doc
            .main
            .paras
            .iter()
            .map(|p| {
                let c = p.chp_of_char(0);
                (c.color, c.underline != quill_core::props::Underline::None)
            })
            .collect();
        let blue = Rgb(0x0000FF);
        let plain = doc.main.paras[1].chp_of_char(0).color;
        assert_ne!(plain, blue);
        assert_eq!(
            looks,
            [
                (blue, true),
                (plain, false),
                (Rgb(0xFF0000), false),
                (plain, false),
                (blue, true),
            ]
        );
    }

    #[test]
    fn recursive_character_style_properties_are_bounded() {
        let mut zip = crate::zip::Writer::new(0);
        zip.add("word/document.xml", br#"<w:document xmlns:w="w"><w:body><w:p><w:r><w:rPr><w:rStyle w:val="Loop"/></w:rPr><w:t>kept</w:t></w:r></w:p></w:body></w:document>"#);
        zip.add("word/styles.xml", br#"<w:styles xmlns:w="w"><w:style w:type="character" w:styleId="Loop"><w:name w:val="Loop"/><w:rPr><w:rStyle w:val="Loop"/><w:b/></w:rPr></w:style></w:styles>"#);
        let (doc, report) = read_reported(&zip.finish()).unwrap();
        assert_eq!(doc.main.paras[0].text, "kept");
        assert!(report.notes().contains(&notes::CHARACTER_STYLES));
    }

    #[test]
    fn latin_text_keeps_the_default_font_past_other_scripts_fonts() {
        let ns = r#"xmlns:w="w""#;
        let styles = format!(
            r#"<w:styles {ns}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:eastAsia="MS Mincho" w:cs="Times New Roman"/></w:rPr></w:rPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:rPr><w:rFonts w:eastAsia="Times New Roman" w:cs="Times New Roman"/></w:rPr></w:style></w:styles>"#
        );
        let xml = format!(
            r#"<?xml version="1.0"?><w:document {ns}><w:body><w:p><w:r><w:t>Hello</w:t></w:r></w:p></w:body></w:document>"#
        );
        let mut zip = crate::zip::Writer::new(0);
        zip.add("word/document.xml", xml.as_bytes());
        zip.add("word/styles.xml", styles.as_bytes());
        let doc = read(&zip.finish()).unwrap();
        let font = doc.main.paras[0].chp_of_char(0).font;
        assert_eq!(doc.font_name(font), "Calibri");
    }

    #[test]
    fn tables_take_their_style() {
        let ns = r#"xmlns:w="w""#;
        let line = |side: &str| format!(r#"<w:{side} w:val="single" w:sz="4"/>"#);
        let grid: String = ["top", "left", "bottom", "right", "insideH", "insideV"]
            .iter()
            .map(|s| line(s))
            .collect();
        let styles = format!(
            r#"<w:styles {ns}><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri"/><w:sz w:val="22"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:tblPr><w:tblCellMar><w:left w:w="108" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style><w:style w:type="table" w:styleId="Grid"><w:name w:val="Grid"/><w:basedOn w:val="TableNormal"/><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr><w:tblPr><w:tblBorders>{grid}</w:tblBorders></w:tblPr><w:tblStylePr w:type="firstRow"><w:rPr><w:b/></w:rPr><w:tcPr><w:shd w:val="clear" w:fill="000000"/></w:tcPr></w:tblStylePr></w:style></w:styles>"#
        );
        let cell = |t: &str| format!(r#"<w:tc><w:p><w:r><w:t>{t}</w:t></w:r></w:p></w:tc>"#);
        let row = |a: &str, b: &str| format!("<w:tr>{}{}</w:tr>", cell(a), cell(b));
        let table = |style: &str, look: &str| {
            format!(
                r#"<w:tbl><w:tblPr>{style}{look}</w:tblPr><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid>{}{}</w:tbl><w:p/>"#,
                row("H1", "H2"),
                row("a", "b")
            )
        };
        let body = table(r#"<w:tblStyle w:val="Grid"/>"#, "")
            + &table("", "")
            + &table(
                r#"<w:tblStyle w:val="Grid"/>"#,
                r#"<w:tblLook w:firstRow="0"/>"#,
            );
        let xml = format!(
            r#"<?xml version="1.0"?><w:document {ns}><w:body>{body}</w:body></w:document>"#
        );
        let mut zip = crate::zip::Writer::new(0);
        zip.add("word/document.xml", xml.as_bytes());
        zip.add("word/styles.xml", styles.as_bytes());
        let doc = read(&zip.finish()).unwrap();
        let paras = &doc.main.paras;
        // Each table: H1 H2 row-end a b row-end, then the paragraph after.
        let (grid, plain, no_header) = (0, 7, 14);
        let row = |p: usize| paras[p + 2].row.as_ref().unwrap();
        // The style's borders go round every cell; the default style has none.
        let b = &row(grid).cells[0].borders;
        assert!(!b.top.is_none() && !b.left.is_none() && !b.bottom.is_none() && !b.right.is_none());
        assert!(row(plain).cells[0].borders.is_none());
        // Its paragraph spacing replaces the document default.
        assert_eq!(paras[grid + 3].pap.after, 0);
        assert_eq!(paras[grid + 3].pap.line, LineSpacing::Auto);
        assert_eq!(paras[plain + 3].pap.after, 160);
        // The header row is bold and shaded, unless the table turns it off.
        assert!(paras[grid].chp_of_char(0).bold);
        assert!(row(grid).cells[0].shading_color.is_some());
        assert!(!paras[grid + 3].chp_of_char(0).bold);
        assert!(!paras[no_header].chp_of_char(0).bold);
        assert_eq!(row(no_header).cells[0].shading_color, None);
        // The default style's cell margins: 108 a side.
        assert_eq!(row(plain).gap, 216);
    }

    #[test]
    fn alternate_font_names_round_trip_without_replacing_the_run_font() {
        let mut zip = crate::zip::Writer::new(0);
        zip.add("word/document.xml", br#"<w:document xmlns:w="w"><w:body><w:p><w:r><w:rPr><w:rFonts w:ascii="Missing Example Face"/></w:rPr><w:t>Example</w:t></w:r></w:p></w:body></w:document>"#);
        zip.add("word/_rels/document.xml.rels", br#"<Relationships><Relationship Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/fontTable" Target="fonts/custom.xml"/></Relationships>"#);
        zip.add("word/fonts/custom.xml", br#"<w:fonts xmlns:w="w"><w:font w:name="Missing Example Face"><w:altName w:val="Alternate Example Face"/></w:font></w:fonts>"#);
        let imported = read(&zip.finish()).unwrap();
        let qwp = crate::native::read(&crate::native::write(&imported, 0)).unwrap();
        let exported = read(&crate::docx::write::write(&qwp, 0)).unwrap();
        for doc in [&imported, &qwp, &exported] {
            let run = &doc.main.paras[0].runs[0];
            assert_eq!(doc.font_name(run.chp.font), "Missing Example Face");
            assert_eq!(
                doc.font_alternates["missing example face"],
                "Alternate Example Face"
            );
        }
    }

    #[test]
    fn an_empty_font_name_is_not_a_font() {
        let mut zip = crate::zip::Writer::new(0);
        zip.add("word/document.xml", br#"<w:document xmlns:w="w"><w:body><w:p><w:r><w:rPr><w:rFonts w:ascii="" w:hAnsi=""/></w:rPr><w:t>Example</w:t></w:r></w:p></w:body></w:document>"#);
        let mut imported = read(&zip.finish()).unwrap();
        assert!(imported.fonts.iter().all(|f| !f.is_empty()));
        // One that got in some other way is not written either.
        imported.main.paras[0].runs[0].chp.font = imported.font_id("");
        let bytes = crate::docx::write::write(&imported, 0);
        let parts = crate::zip::Archive::open(&bytes).unwrap();
        for name in ["word/document.xml", "word/fontTable.xml"] {
            let xml = String::from_utf8(parts.read(name).unwrap().unwrap()).unwrap();
            assert!(!xml.contains(r#"w:ascii="""#) && !xml.contains(r#"w:name="""#));
        }
    }

    #[test]
    fn repeat_header_flags_survive_qwp_and_docx_saves() {
        let row = |flag: &str| {
            format!(
                "<w:tr><w:trPr>{flag}</w:trPr><w:tc><w:p><w:r><w:t>Cell</w:t></w:r></w:p></w:tc></w:tr>"
            )
        };
        let input = docx(&format!(
            "<w:tbl>{}{}</w:tbl>",
            row("<w:tblHeader/>"),
            row(r#"<w:tblHeader w:val="0"/>"#)
        ));
        let (doc, report) = read_reported(&input).unwrap();
        assert!(report.notes().is_empty());
        let flags = |d: &Document| {
            d.main
                .paras
                .iter()
                .filter_map(|p| p.row.as_ref().map(|r| r.repeat_header))
                .collect::<Vec<_>>()
        };
        assert_eq!(flags(&doc), [true, false]);
        let qwp = crate::native::read(&crate::native::write(&doc, 0)).unwrap();
        assert_eq!(flags(&qwp), [true, false]);
        let saved = read(&crate::docx::write::write(&qwp, 0)).unwrap();
        assert_eq!(flags(&saved), [true, false]);
    }

    #[test]
    fn cell_spacing_boxes_each_cell_inside_the_outline_in_every_format() {
        let line = |side: &str, color: &str| {
            format!(r#"<w:{side} w:val="single" w:sz="4" w:color="{color}"/>"#)
        };
        let borders: String = [
            ("top", "FF0000"),
            ("left", "FF0000"),
            ("bottom", "FF0000"),
            ("right", "FF0000"),
            ("insideH", "0000FF"),
            ("insideV", "00FF00"),
        ]
        .iter()
        .map(|(side, color)| line(side, color))
        .collect();
        let cell = r#"<w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc>"#;
        let input = docx(&format!(
            concat!(
                r#"<w:tbl><w:tblPr><w:tblCellSpacing w:w="15" w:type="dxa"/><w:tblBorders>{}</w:tblBorders></w:tblPr>"#,
                r#"<w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid>"#,
                r#"<w:tr>{c}{c}</w:tr>"#,
                r#"<w:tr><w:trPr><w:tblCellSpacing w:w="30" w:type="dxa"/></w:trPr>{c}{c}</w:tr>"#,
                r#"</w:tbl><w:p/>"#
            ),
            borders,
            c = cell
        ));
        let rows = |doc: &Document| -> Vec<quill_core::RowProps> {
            doc.main
                .paras
                .iter()
                .filter_map(|p| p.row.as_deref().cloned())
                .collect()
        };
        let imported = read(&input).unwrap();
        let qwp = crate::native::read(&crate::native::write(&imported, 0)).unwrap();
        let docx_back = read(&crate::docx::write::write(&qwp, 0)).unwrap();
        let rtf_back = crate::rtf::read(&crate::rtf::write(&qwp)).unwrap();
        let red = Rgb(0xFF0000);
        for (name, doc) in [
            ("docx", &imported),
            ("qwp", &qwp),
            ("docx saved", &docx_back),
            ("rtf", &rtf_back),
        ] {
            let rows = rows(doc);
            assert_eq!(rows.len(), 2, "{name}");
            assert_eq!(
                rows.iter().map(|r| r.cell_spacing).collect::<Vec<_>>(),
                [15, 30],
                "{name}"
            );
            for row in &rows {
                let o = &row.outline;
                for side in [o.top, o.bottom, o.left, o.right] {
                    assert_eq!(
                        (side.style, side.color),
                        (BorderStyle::Single, red),
                        "{name}"
                    );
                }
                // Every cell is boxed in the inside lines, edge cells too.
                for c in &row.cells {
                    let b = &c.borders;
                    assert_eq!([b.top.color, b.bottom.color], [Rgb(0xFF); 2], "{name}");
                    assert_eq!([b.left.color, b.right.color], [Rgb(0xFF00); 2], "{name}");
                }
            }
        }
        // HTML keeps the spacing in Word's own name for it.
        let html = String::from_utf8(crate::html::write(&qwp)).unwrap();
        assert!(html.contains("mso-cellspacing:0.75pt"), "{html}");
        let (html_back, _) = crate::html_read::read_file(html.as_bytes()).unwrap();
        assert_eq!(rows(&html_back)[0].cell_spacing, 15);
        let clip = crate::html::write_clipboard(&qwp, false);
        let clip_back = crate::html_read::read_clipboard(&clip).unwrap();
        assert_eq!(rows(&clip_back)[0].cell_spacing, 15);
        // OpenDocument has no spacing: the outline goes on the edge cells.
        let odt_back = crate::odt_read::read(&crate::odt::write(&qwp, 0)).unwrap();
        let first = &rows(&odt_back)[0];
        assert_eq!(first.cell_spacing, 0);
        assert_eq!(first.cells[0].borders.top.color, red);
        assert_eq!(first.cells[0].borders.left.color, red);
        assert_eq!(first.cells[0].borders.right.color, Rgb(0xFF00));
    }

    #[test]
    fn a_cells_hidden_end_mark_is_kept_in_every_format() {
        let cell = |hide: &str| format!(r#"<w:tc><w:tcPr>{hide}</w:tcPr><w:p/></w:tc>"#);
        let input = docx(&format!(
            concat!(
                r#"<w:tbl><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid>"#,
                r#"<w:tr>{}{}</w:tr></w:tbl><w:p/>"#
            ),
            cell("<w:hideMark/>"),
            cell(""),
        ));
        let imported = read(&input).unwrap();
        let qwp = crate::native::read(&crate::native::write(&imported, 0)).unwrap();
        let docx_back = read(&crate::docx::write::write(&qwp, 0)).unwrap();
        let rtf_back = crate::rtf::read(&crate::rtf::write(&qwp)).unwrap();
        for (name, doc) in [
            ("docx", &imported),
            ("qwp", &qwp),
            ("docx saved", &docx_back),
            ("rtf", &rtf_back),
        ] {
            let row = doc
                .main
                .paras
                .iter()
                .find_map(|p| p.row.as_deref())
                .unwrap();
            let hidden: Vec<bool> = row.cells.iter().map(|c| c.hide_mark).collect();
            assert_eq!(hidden, [true, false], "{name}");
        }
        // Word's own RTF names it \clhidemark.
        let rtf = br"{\rtf1 \trowd\clhidemark\cellx2000\cellx4000 \pard\intbl a\cell b\cell\row \pard end\par}";
        let doc = crate::rtf::read(rtf).unwrap();
        let row = doc
            .main
            .paras
            .iter()
            .find_map(|p| p.row.as_deref())
            .unwrap();
        assert!(row.cells[0].hide_mark && !row.cells[1].hide_mark);
    }

    #[test]
    fn diagonal_cell_borders_survive_qwp_and_docx_saves() {
        let input = docx(concat!(
            r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="2400"/><w:gridCol w:w="2400"/></w:tblGrid>"#,
            r#"<w:tr><w:trPr><w:trHeight w:val="1440" w:hRule="exact"/></w:trPr>"#,
            r#"<w:tc><w:tcPr><w:tcBorders><w:tl2br w:val="single" w:sz="12" w:color="C02020"/></w:tcBorders></w:tcPr><w:p/></w:tc>"#,
            r#"<w:tc><w:tcPr><w:tcBorders><w:tr2bl w:val="double" w:color="2040C0"/></w:tcBorders></w:tcPr><w:p/></w:tc>"#,
            r#"</w:tr></w:tbl><w:p/>"#
        ));
        let (imported, report) = read_reported(&input).unwrap();
        assert!(report.notes().is_empty());
        let qwp = crate::native::read(&crate::native::write(&imported, 0)).unwrap();
        let exported = read(&crate::docx::write::write(&qwp, 0)).unwrap();
        for doc in [&imported, &qwp, &exported] {
            let cells = &doc
                .main
                .paras
                .iter()
                .find_map(|p| p.row.as_ref())
                .unwrap()
                .cells;
            assert_eq!(cells.len(), 2);
            assert_eq!(cells[0].diagonal_down.points(), 1.5);
            assert_eq!(cells[0].diagonal_down.color, Rgb(0xC02020));
            assert!(cells[0].diagonal_up.is_none());
            assert_eq!(cells[1].diagonal_up.style, BorderStyle::Double);
            assert_eq!(cells[1].diagonal_up.color, Rgb(0x2040C0));
            assert!(cells[1].diagonal_down.is_none());
            assert!(cells.iter().all(|c| c.borders.is_none()));
        }
    }

    #[test]
    fn page_borders_are_read_per_section_and_survive_a_round_trip() {
        let input = docx(concat!(
            r#"<w:p><w:r><w:t>First page of section one</w:t><w:br w:type="page"/></w:r></w:p>"#,
            r#"<w:p><w:pPr><w:sectPr><w:type w:val="nextPage"/><w:pgBorders w:display="firstPage" w:offsetFrom="page">"#,
            r#"<w:top w:val="single" w:sz="24" w:space="18" w:color="C02020"/>"#,
            r#"<w:left w:val="single" w:sz="24" w:space="18" w:color="C02020"/>"#,
            r#"<w:bottom w:val="single" w:sz="24" w:space="18" w:color="C02020"/>"#,
            r#"<w:right w:val="single" w:sz="24" w:space="18" w:color="C02020"/>"#,
            r#"</w:pgBorders></w:sectPr></w:pPr><w:r><w:t>Second page of section one</w:t></w:r></w:p>"#,
            r#"<w:p><w:r><w:t>First page of section two</w:t><w:br w:type="page"/></w:r></w:p>"#,
            r#"<w:p><w:r><w:t>Second page of section two</w:t></w:r></w:p>"#,
            r#"<w:sectPr><w:pgMar w:left="2000"/><w:pgBorders w:display="notFirstPage" w:zOrder="back">"#,
            r#"<w:top w:val="double" w:sz="36" w:space="8" w:color="2040C0"/>"#,
            r#"<w:left w:val="dashed" w:sz="12" w:space="10" w:color="2040C0"/>"#,
            r#"</w:pgBorders></w:sectPr>"#
        ));
        let (imported, report) = read_reported(&input).unwrap();
        assert!(report.notes().is_empty());
        let qwp = crate::native::read(&crate::native::write(&imported, 0)).unwrap();
        let (exported, report) = read_reported(&crate::docx::write::write(&qwp, 0)).unwrap();
        assert!(report.notes().is_empty());
        for doc in [&imported, &qwp, &exported] {
            assert_eq!(doc.section_props_iter().count(), 2);
            let first = doc.nth_section(0).page_borders.as_ref().unwrap();
            assert_eq!(
                first.display,
                quill_core::document::PageBorderDisplay::First
            );
            assert!(first.from_page_edge && !first.behind_text);
            assert!(first.sides.iter().all(Option::is_some));
            let top = first.sides[0].as_ref().unwrap();
            assert_eq!(
                (top.size, top.space, top.color),
                (24, 18, Some(Rgb(0xC02020)))
            );
            let second = doc.nth_section(1).page_borders.as_ref().unwrap();
            assert!(second.behind_text);
            assert!(second.sides[0].is_some() && second.sides[2].is_none());
            assert_eq!(second.sides[1].as_ref().unwrap().style, "dashed");
            assert_eq!(doc.nth_section(1).effective_margins(&doc.props).left, 2000);
        }
    }

    #[test]
    fn disabled_page_border_edges_need_no_warning() {
        let (_, report) = read_reported(&docx(
            r#"<w:p/><w:sectPr><w:pgBorders><w:top w:val="nil"/><w:left w:val="none"/></w:pgBorders></w:sectPr>"#,
        ))
        .unwrap();
        assert!(report.notes().is_empty());
    }

    #[test]
    fn unsupported_table_and_page_formatting_is_reported() {
        let (_, report) = read_reported(&docx(concat!(
            r#"<w:tbl><w:tr><w:trPr><w:cnfStyle w:val="100000000000"/></w:trPr>"#,
            r#"<w:tc><w:tcPr>"#,
            r#"<w:tcFitText/></w:tcPr><w:p/></w:tc></w:tr></w:tbl>"#,
            r#"<w:sectPr><w:pgBorders><w:top w:val="apples"/></w:pgBorders>"#,
            r#"<w:docGrid w:type="lines" w:linePitch="360"/></w:sectPr>"#
        )))
        .unwrap();
        assert_eq!(
            report.notes(),
            [
                crate::report::TABLE_CONDITIONS,
                crate::report::CELL_FIT_TEXT,
                crate::report::PAGE_GRID,
                crate::report::PAGE_BORDERS,
            ]
        );
    }

    #[test]
    fn a_break_outside_any_run_is_kept() {
        let doc = read(&docx(
            r#"<w:p><w:r><w:t>First</w:t></w:r><w:br/><w:r><w:t>Second</w:t></w:r><w:br w:type="page"/><w:r><w:t>Third</w:t></w:r></w:p>"#,
        ))
        .unwrap();
        assert_eq!(
            doc.main.paras[0].text,
            format!("First{}Second{}Third", chars::LINE_BREAK, chars::PAGE_BREAK)
        );
    }

    /// Each paragraph as it shows: its list number, a tab and its text.
    fn listed(doc: &Document) -> Vec<String> {
        quill_core::numbering::labels(&doc.styles.numbering, &doc.main.paras)
            .into_iter()
            .zip(&doc.main.paras)
            .map(|(l, p)| match l {
                Some(l) => format!("{}\t{}", l.text, p.text),
                None => p.text.clone(),
            })
            .collect()
    }

    #[test]
    fn headings_numbered_through_their_styles() {
        let ns = r#"xmlns:w="w""#;
        let styles = format!(
            r#"<w:styles {ns}><w:style w:type="paragraph" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:pPr><w:numPr><w:numId w:val="5"/></w:numPr></w:pPr></w:style><w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Heading1"/></w:style></w:styles>"#
        );
        let numbering = format!(
            r#"<w:numbering {ns}><w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="upperRoman"/><w:pStyle w:val="Heading1"/><w:lvlText w:val="CH %1"/></w:lvl><w:lvl w:ilvl="1"><w:start w:val="1"/><w:isLgl/><w:numFmt w:val="decimalZero"/><w:pStyle w:val="Heading2"/><w:lvlText w:val="Sect %1.%2"/></w:lvl></w:abstractNum><w:num w:numId="5"><w:abstractNumId w:val="1"/></w:num></w:numbering>"#
        );
        let body = r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>One</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="Heading2"/><w:numPr><w:ilvl w:val="1"/></w:numPr></w:pPr><w:r><w:t>Foo</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Two</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="Heading1"/><w:numPr><w:numId w:val="0"/></w:numPr></w:pPr><w:r><w:t>Plain</w:t></w:r></w:p>"#;
        let xml = format!(
            r#"<?xml version="1.0"?><w:document {ns}><w:body>{body}</w:body></w:document>"#
        );
        let mut zip = crate::zip::Writer::new(0);
        zip.add("word/document.xml", xml.as_bytes());
        zip.add("word/styles.xml", styles.as_bytes());
        zip.add("word/numbering.xml", numbering.as_bytes());
        let doc = read(&zip.finish()).unwrap();
        // Legal numbering shows the level above in Arabic numerals; this
        // level's "01" format already is.
        assert_eq!(
            listed(&doc),
            ["CH I\tOne", "Sect 1.01\tFoo", "CH II\tTwo", "Plain"]
        );
    }

    #[test]
    fn styles_one_in_quill_each_keep_their_list_every_time() {
        // LibreOffice's tdf169413: "Indent 2" and "indent 2" are one name
        // in Quill, and each names a list. The later one gets a number and
        // each keeps its list, however the reader's maps are ordered.
        let ns = r#"xmlns:w="w""#;
        let styles = format!(
            r#"<w:styles {ns}><w:style w:type="paragraph" w:styleId="Indent20"><w:name w:val="Indent 2"/><w:pPr><w:numPr><w:numId w:val="7"/></w:numPr></w:pPr></w:style><w:style w:type="paragraph" w:styleId="indent2"><w:name w:val="indent 2"/><w:pPr><w:numPr><w:numId w:val="14"/></w:numPr></w:pPr></w:style></w:styles>"#
        );
        let level = r#"<w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl>"#;
        let numbering = format!(
            r#"<w:numbering {ns}><w:abstractNum w:abstractNumId="1">{level}</w:abstractNum><w:abstractNum w:abstractNumId="2">{level}</w:abstractNum><w:num w:numId="7"><w:abstractNumId w:val="1"/></w:num><w:num w:numId="14"><w:abstractNumId w:val="2"/></w:num></w:numbering>"#
        );
        let xml = format!(
            r#"<?xml version="1.0"?><w:document {ns}><w:body><w:p><w:r><w:t>Text</w:t></w:r></w:p></w:body></w:document>"#
        );
        let mut zip = crate::zip::Writer::new(0);
        zip.add("word/document.xml", xml.as_bytes());
        zip.add("word/styles.xml", styles.as_bytes());
        zip.add("word/numbering.xml", numbering.as_bytes());
        let file = zip.finish();
        for _ in 0..20 {
            let doc = read(&file).unwrap();
            let list = |name| {
                let style = doc.styles.get(doc.styles.find(name).unwrap());
                style.pap.list.map(|l| l.list)
            };
            // Lists are numbered from 1 in the order of numbering.xml, so
            // numId 7 is list 1 and numId 14 is list 2.
            assert_eq!(list("Indent 2"), Some(1));
            assert_eq!(list("indent 2 2"), Some(2));
        }
    }

    #[test]
    fn a_list_paragraph_s_own_left_indent_keeps_the_level_s_hanging_one() {
        // Word's lists.docx: a paragraph that sets only its left indent
        // still hangs its number as its level does, as Word's own RTF of
        // the same file says (`\fi-360`).
        let ns = r#"xmlns:w="w""#;
        let numbering = format!(
            r#"<w:numbering {ns}><w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/><w:pPr><w:ind w:left="360" w:hanging="360"/></w:pPr></w:lvl></w:abstractNum><w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num></w:numbering>"#
        );
        let item = |ind: &str| {
            format!(
                r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr>{ind}</w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#
            )
        };
        let body = [
            item(r#"<w:ind w:left="720"/>"#),
            item(r#"<w:ind w:firstLine="0"/>"#),
            item(""),
        ]
        .concat();
        let xml = format!(
            r#"<?xml version="1.0"?><w:document {ns}><w:body>{body}</w:body></w:document>"#
        );
        let mut zip = crate::zip::Writer::new(0);
        zip.add("word/document.xml", xml.as_bytes());
        zip.add("word/numbering.xml", numbering.as_bytes());
        let doc = read(&zip.finish()).unwrap();
        let indents: Vec<_> = doc
            .main
            .paras
            .iter()
            .map(|p| (p.pap.left, p.pap.first))
            .collect();
        assert_eq!(indents, [(720, -360), (360, 0), (360, -360)]);
    }

    #[test]
    fn style_numbering_keeps_explicit_indents_from_its_style_chain() {
        let body = concat!(
            r#"<w:p><w:pPr><w:pStyle w:val="Bullets"/></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#,
            r#"<w:p><w:pPr><w:pStyle w:val="Bullets"/><w:ind w:left="900"/></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#,
            r#"<w:p><w:pPr><w:pStyle w:val="Bullets"/><w:numPr><w:numId w:val="2"/></w:numPr></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#
        );
        let mut zip = crate::zip::Writer::new(0);
        let document = format!(r#"<w:document xmlns:w="w"><w:body>{body}</w:body></w:document>"#);
        zip.add("word/document.xml", document.as_bytes());
        zip.add(
            "word/styles.xml",
            br#"<w:styles xmlns:w="w">
                <w:style w:type="paragraph" w:styleId="Base"><w:pPr><w:ind w:left="720"/></w:pPr></w:style>
                <w:style w:type="paragraph" w:styleId="Bullets"><w:basedOn w:val="Base"/>
                    <w:pPr><w:numPr><w:numId w:val="2"/></w:numPr><w:ind w:hanging="360"/></w:pPr>
                </w:style>
            </w:styles>"#,
        );
        zip.add(
            "word/numbering.xml",
            br#"<w:numbering xmlns:w="w">
                <w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0">
                    <w:numFmt w:val="bullet"/><w:lvlText w:val="*"/><w:pPr><w:ind w:left="1080" w:hanging="720"/></w:pPr>
                </w:lvl></w:abstractNum>
                <w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num>
            </w:numbering>"#,
        );
        let doc = read(&zip.finish()).unwrap();
        let indents: Vec<_> = doc
            .main
            .paras
            .iter()
            .map(|p| (p.pap.left, p.pap.first))
            .collect();
        assert_eq!(indents, [(720, -360), (900, -360), (1080, -720)]);
    }

    #[test]
    fn lists_count_the_way_word_does() {
        let ns = r#"xmlns:w="w" xmlns:mc="m""#;
        // Heading 2 takes heading 1's list at its own level; the Steps
        // numbering style points at list 2.
        let styles = format!(
            r#"<w:styles {ns}><w:style w:type="paragraph" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="H1"><w:name w:val="H1"/><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr></w:pPr></w:style><w:style w:type="paragraph" w:styleId="H2"><w:name w:val="H2"/><w:basedOn w:val="H1"/><w:pPr><w:numPr><w:ilvl w:val="1"/></w:numPr></w:pPr></w:style><w:style w:type="numbering" w:styleId="Steps"><w:name w:val="Steps"/><w:pPr><w:numPr><w:numId w:val="2"/></w:numPr></w:pPr></w:style></w:styles>"#
        );
        // The first level has no start, so starts at 0. The second has
        // a newer format in a compatibility block.
        let numbering = format!(
            r#"<w:numbering {ns}><w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0"><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/></w:lvl><w:lvl w:ilvl="1"><w:start w:val="1"/><mc:AlternateContent><mc:Choice><w:numFmt w:val="custom" w:format="001, 002, 003, ..."/></mc:Choice><mc:Fallback><w:numFmt w:val="decimal"/></mc:Fallback></mc:AlternateContent><w:lvlText w:val="%1.%2"/></w:lvl></w:abstractNum><w:abstractNum w:abstractNumId="4"><w:numStyleLink w:val="Steps"/></w:abstractNum><w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num><w:num w:numId="3"><w:abstractNumId w:val="1"/><w:lvlOverride w:ilvl="0"><w:startOverride w:val="5"/></w:lvlOverride></w:num><w:num w:numId="7"><w:abstractNumId w:val="4"/></w:num></w:numbering>"#
        );
        let item = |num: u32, level: u32, text: &str| {
            format!(
                r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{num}"/></w:numPr></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
            )
        };
        let body = [
            item(2, 1, "a"),
            item(2, 0, "b"),
            item(3, 0, "c"),
            item(2, 0, "d"),
            item(7, 0, "e"),
            r#"<w:p><w:pPr><w:pStyle w:val="H2"/></w:pPr><w:r><w:t>f</w:t></w:r></w:p>"#.into(),
        ]
        .concat();
        let xml = format!(
            r#"<?xml version="1.0"?><w:document {ns}><w:body>{body}</w:body></w:document>"#
        );
        let mut zip = crate::zip::Writer::new(0);
        zip.add("word/document.xml", xml.as_bytes());
        zip.add("word/styles.xml", styles.as_bytes());
        zip.add("word/numbering.xml", numbering.as_bytes());
        let doc = read(&zip.finish()).unwrap();
        let texts = listed(&doc);
        // The level above "a" shows its start and counts as used, so "b"
        // is one on. List 3 restarts at 5 where it's first used and list 2
        // counts on from there, as does list 7 through the Steps style.
        assert_eq!(
            texts,
            ["0.001\ta", "1.\tb", "5.\tc", "6.\td", "7.\te", "7.001\tf"]
        );
    }

    #[test]
    fn dates_keep_word_s_text_unless_quill_shows_them_the_same_way() {
        let field = |begin: &str, instr: &str, result: &str| {
            format!(
                r#"<w:p><w:r><w:fldChar w:fldCharType="begin"{begin}/></w:r><w:r><w:instrText xml:space="preserve">{instr}</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>{result}</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#
            )
        };
        let body = [
            field(r#" w:fldLock="1""#, r#"DATE \@"M/d/yy""#, "07/24/14"),
            field("", r#" DATE \@ "dd MMMM yyyy" "#, "21 October 2026"),
            field("", r#" TIME \@ "dd MMMM yyyy" "#, "21 October 2026"),
            field("", r#" DATE \@ "M/d/yy" "#, "10/22/26"),
            field("", " TIME ", "4:05 PM"),
            r#"<w:p><w:fldSimple w:instr=" DATE \@ &quot;yyyy&quot; "/></w:p>"#.into(),
            r#"<w:p><w:fldSimple w:instr=" DATE \@ &quot;yyyy&quot; "><w:r><w:t>2026</w:t></w:r></w:fldSimple></w:p>"#.into(),
            r#"<w:p><w:fldSimple w:instr=" PAGE \* roman "><w:r><w:t>iii</w:t></w:r></w:fldSimple></w:p>"#.into(),
        ]
        .concat();
        let doc = read(&docx(&body)).unwrap();
        let texts: Vec<&str> = doc.main.paras.iter().map(|p| p.text.as_str()).collect();
        let (date, time, page) = (
            chars::FIELD_DATE.to_string(),
            chars::FIELD_TIME.to_string(),
            chars::FIELD_PAGE.to_string(),
        );
        assert_eq!(
            texts,
            [
                "07/24/14",
                "21 October 2026",
                "21 October 2026",
                &date,
                &time,
                &date,
                "2026",
                &page
            ]
        );
    }

    #[test]
    fn character_styles_toggle_what_the_paragraph_style_turns_on() {
        let ns = r#"xmlns:w="w""#;
        let styles = format!(
            r#"<w:styles {ns}><w:style w:type="paragraph" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="Loud"><w:name w:val="Loud"/><w:rPr><w:b/><w:caps/></w:rPr></w:style><w:style w:type="character" w:styleId="Strong"><w:name w:val="Strong"/><w:rPr><w:b/><w:i/></w:rPr></w:style></w:styles>"#
        );
        let body = r#"<w:p><w:pPr><w:pStyle w:val="Loud"/></w:pPr><w:r><w:t>a</w:t></w:r><w:r><w:rPr><w:rStyle w:val="Strong"/></w:rPr><w:t>b</w:t></w:r><w:r><w:rPr><w:rStyle w:val="Strong"/><w:b/></w:rPr><w:t>c</w:t></w:r></w:p>"#;
        let xml = format!(
            r#"<?xml version="1.0"?><w:document {ns}><w:body>{body}</w:body></w:document>"#
        );
        let mut zip = crate::zip::Writer::new(0);
        zip.add("word/document.xml", xml.as_bytes());
        zip.add("word/styles.xml", styles.as_bytes());
        let doc = read(&zip.finish()).unwrap();
        let p = &doc.main.paras[0];
        let (a, b, c) = (p.chp_of_char(0), p.chp_of_char(1), p.chp_of_char(2));
        assert!(a.bold && a.all_caps && !a.italic);
        assert!(!b.bold, "bold twice is not bold");
        assert!(b.italic && b.all_caps);
        assert!(c.bold, "direct formatting sets it outright");
    }

    #[test]
    fn borders_replace_only_the_sides_they_name() {
        let ns = r#"xmlns:w="w""#;
        let styles = format!(
            r#"<w:styles {ns}><w:style w:type="paragraph" w:styleId="Normal"><w:name w:val="Normal"/><w:pPr><w:pBdr><w:top w:val="single" w:sz="4"/><w:bottom w:val="single" w:sz="4"/></w:pBdr></w:pPr></w:style><w:style w:type="paragraph" w:styleId="Boxed"><w:name w:val="Boxed"/><w:basedOn w:val="Normal"/><w:pPr><w:pBdr><w:top w:val="nil"/><w:left w:val="double"/></w:pBdr></w:pPr></w:style></w:styles>"#
        );
        let body = r#"<w:p><w:pPr><w:pStyle w:val="Boxed"/></w:pPr><w:r><w:t>a</w:t></w:r></w:p>"#;
        let xml = format!(
            r#"<?xml version="1.0"?><w:document {ns}><w:body>{body}</w:body></w:document>"#
        );
        let mut zip = crate::zip::Writer::new(0);
        zip.add("word/document.xml", xml.as_bytes());
        zip.add("word/styles.xml", styles.as_bytes());
        let doc = read(&zip.finish()).unwrap();
        let b = &doc.main.paras[0].pap.borders;
        assert_eq!(b.top.style, BorderStyle::None);
        assert_eq!(b.bottom.style, BorderStyle::Single, "kept from Normal");
        assert_eq!(b.left.style, BorderStyle::Double);

        // Saved and read again, a style without Normal's borders keeps
        // having none.
        let back = read(&crate::docx::write(&doc, 0)).unwrap();
        let boxed = back.styles.find("Boxed").unwrap();
        assert_eq!(back.styles.get(boxed).pap.borders, *b);
    }

    #[test]
    fn a_list_s_list_paragraph_style_is_word_s_and_comes_back_once() {
        let mut doc = Document::new();
        let normal = doc.styles.get(0).clone();
        doc.main.paras = vec![Paragraph::with_text("One", normal.chp, normal.pap)];
        doc.toggle_list(StoryId::Main, 0, 0, false);
        let style = doc.styles.find("List Paragraph").unwrap();
        assert_eq!(doc.main.paras[0].pap.style, style);
        let bytes = crate::docx::write(&doc, 0);
        let styles = crate::zip::Archive::open(&bytes)
            .unwrap()
            .read("word/styles.xml")
            .unwrap()
            .unwrap();
        let styles = String::from_utf8(styles).unwrap();
        assert!(styles.contains(r#"w:styleId="ListParagraph"><w:name w:val="List Paragraph"/>"#));
        let back = read(&bytes).unwrap();
        let named = back
            .styles
            .styles
            .iter()
            .filter(|s| s.name == "List Paragraph")
            .count();
        assert_eq!(named, 1);
        assert_eq!(
            back.styles.get(back.main.paras[0].pap.style).name,
            "List Paragraph"
        );
        assert!(back.main.paras[0].pap.list.is_some());
    }

    #[test]
    fn empty_headers_keep_the_document_s_header_style() {
        let mut doc = Document::new();
        let arial = doc.font_id("Arial");
        let header = doc.styles.find("header").unwrap();
        doc.styles.styles[header as usize].chp.font = arial;
        doc.headers = StoryId::HEADERS
            .iter()
            .map(|&id| quill_core::document::blank_header(&doc.styles, id))
            .collect();
        // One with formatting of its own is written even though it's empty.
        doc.headers[1].paras[0].pap.left = 720;
        let back = read(&crate::docx::write(&doc, 0)).unwrap();
        for (k, id) in StoryId::HEADERS.iter().enumerate() {
            let (p, q) = (&doc.headers[k].paras[0], &back.headers[k].paras[0]);
            assert_eq!(
                back.font_name(q.mark_chp.font),
                doc.font_name(p.mark_chp.font),
                "{id:?}"
            );
            assert_eq!(q.pap.left, p.pap.left, "{id:?}");
        }
    }

    #[test]
    fn a_row_keeps_its_own_space_between_cells() {
        use quill_core::Position;
        let mut doc = quill_core::text::from_plain_text("x");
        doc.insert_table(StoryId::Main, Position::new(0, 0), 2, 2, 2000);
        let ends: Vec<usize> = (0..doc.main.paras.len())
            .filter(|&i| doc.main.paras[i].mark == Mark::RowEnd)
            .collect();
        let row = doc.main.paras[ends[1]].row.as_mut().unwrap();
        row.gap = 400;
        row.indent = 200;
        let rows = |d: &Document| -> Vec<quill_core::RowProps> {
            d.main
                .paras
                .iter()
                .filter_map(|p| p.row.as_deref().cloned())
                .collect()
        };
        let back = read(&crate::docx::write(&doc, 0)).unwrap();
        assert_eq!(rows(&back), rows(&doc));
    }

    #[test]
    fn rows_and_cells_in_content_controls_are_read() {
        let doc = read(&docx(
            "<w:tbl><w:sdt><w:sdtContent><w:tr><w:sdt><w:sdtContent><w:tc><w:p><w:r><w:t>wrapped</w:t></w:r></w:p></w:tc></w:sdtContent></w:sdt></w:tr></w:sdtContent></w:sdt></w:tbl>",
        ))
        .unwrap();
        assert_eq!(doc.main.paras[0].text, "wrapped");
        assert!(doc.main.paras[1].row.is_some());
    }

    #[test]
    fn text_box_text_follows_its_paragraph_once_and_is_reported() {
        let (doc, report) = read_reported(&docx(
            "<w:p><w:r><w:t>Before</w:t></w:r><w:r><mc:AlternateContent><mc:Choice><w:drawing><wps:txbx><w:txbxContent><w:p><w:r><w:t>Boxed</w:t></w:r></w:p></w:txbxContent></wps:txbx></w:drawing></mc:Choice><mc:Fallback><w:pict><v:textbox><w:txbxContent><w:p><w:r><w:t>Boxed</w:t></w:r></w:p></w:txbxContent></v:textbox></w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p><w:p><w:r><w:t>After</w:t></w:r></w:p>",
        ))
        .unwrap();
        let texts: Vec<&str> = doc.main.paras.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["Before", "Boxed", "After"]);
        assert_eq!(report.notes(), [notes::TEXT_BOXES]);
    }

    #[test]
    fn button_fields_show_the_text_in_their_instruction() {
        let (doc, report) = read_reported(&docx(
            r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> MACROBUTTON  NoMacro [Click here] </w:instrText></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:t xml:space="preserve"> then </w:t></w:r><w:fldSimple w:instr="GOTOBUTTON top Back to top"/></w:p>"#,
        ))
        .unwrap();
        assert_eq!(doc.main.paras[0].text, "[Click here] then Back to top");
        assert_eq!(report.notes(), [notes::FIELDS]);
        assert_eq!(button_text("MACROBUTTON NoMacro"), None);
        assert_eq!(button_text("REF x"), None);
    }

    #[test]
    fn comments_in_notes_move_to_the_mark_and_notes_in_headers_stay_in_place() {
        let w = r#"xmlns:w="w" xmlns:r="r""#;
        let part = |name: &str, body: &str| format!(r#"<w:{name} {w}>{body}</w:{name}>"#);
        let mut zip = crate::zip::Writer::new(0);
        zip.add(
            "word/document.xml",
            part(
                "document",
                r#"<w:body><w:p><w:r><w:t>Main</w:t></w:r><w:r><w:footnoteReference w:id="2"/></w:r></w:p><w:sectPr><w:headerReference w:type="default" r:id="h"/></w:sectPr></w:body>"#,
            )
            .as_bytes(),
        );
        zip.add(
            "word/footnotes.xml",
            part(
                "footnotes",
                r#"<w:footnote w:id="2"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t>Note</w:t></w:r><w:r><w:commentReference w:id="5"/></w:r></w:p></w:footnote><w:footnote w:id="3"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t> Aside</w:t></w:r></w:p></w:footnote>"#,
            )
            .as_bytes(),
        );
        zip.add(
            "word/header1.xml",
            part(
                "hdr",
                r#"<w:p><w:r><w:t xml:space="preserve">Head </w:t></w:r><w:r><w:footnoteReference w:id="3"/></w:r><w:r><w:commentReference w:id="6"/></w:r></w:p>"#,
            )
            .as_bytes(),
        );
        zip.add(
            "word/comments.xml",
            part(
                "comments",
                r#"<w:comment w:id="5" w:author="A"><w:p><w:r><w:t>Comment</w:t></w:r></w:p></w:comment>"#,
            )
            .as_bytes(),
        );
        zip.add(
            "word/_rels/document.xml.rels",
            br#"<Relationships><Relationship Id="h" Type="x/header" Target="header1.xml"/><Relationship Id="f" Type="x/footnotes" Target="footnotes.xml"/><Relationship Id="c" Type="x/comments" Target="comments.xml"/></Relationships>"#,
        );
        let (doc, report) = read_reported(&zip.finish()).unwrap();
        let text = |story| doc.story(story).paras[0].text.clone();
        assert_eq!(text(StoryId::Main), "Main\u{E003}\u{E004}");
        assert_eq!(text(StoryId::Notes), "\u{E003}Note");
        assert_eq!(text(StoryId::Annotations), "\u{E004} Comment");
        assert_eq!(text(StoryId::Header), "Head Aside");
        assert_eq!(
            report.notes(),
            [
                notes::ASIDE_COMMENTS,
                notes::ASIDE_NOTES,
                notes::NOTE_COMMENTS
            ]
        );
    }

    #[test]
    fn blank_positioned_header_boxes_do_not_add_paragraphs() {
        let mut zip = crate::zip::Writer::new(0);
        zip.add(
            "word/document.xml",
            br#"<w:document xmlns:w="w" xmlns:r="r"><w:body><w:p/><w:sectPr><w:headerReference w:type="default" r:id="h"/></w:sectPr></w:body></w:document>"#,
        );
        zip.add(
            "word/_rels/document.xml.rels",
            br#"<Relationships><Relationship Id="h" Type="x/header" Target="header1.xml"/></Relationships>"#,
        );
        zip.add(
            "word/header1.xml",
            br#"<w:hdr xmlns:w="w" xmlns:v="v">
                <w:p><w:r><w:t>Header</w:t><w:pict>
                  <v:shape style="position:absolute"><v:textbox><w:txbxContent><w:p/><w:p/></w:txbxContent></v:textbox></v:shape>
                  <v:shape style="position:absolute"><v:textbox><w:txbxContent><w:p><w:r><w:t>Label</w:t></w:r></w:p></w:txbxContent></v:textbox></v:shape>
                  <v:shape><v:textbox><w:txbxContent><w:p/></w:txbxContent></v:textbox></v:shape>
                </w:pict></w:r></w:p>
                </w:hdr>"#,
        );
        let (doc, _) = read_reported(&zip.finish()).unwrap();
        let text: Vec<_> = doc
            .story(StoryId::Header)
            .paras
            .iter()
            .map(|p| p.text.as_str())
            .collect();
        assert_eq!(text, ["Header", "Label", ""]);
    }

    #[test]
    fn ruby_guide_text_follows_its_base_in_brackets() {
        let (doc, report) = read_reported(&docx(
            "<w:p><w:r><w:ruby><w:rubyPr/><w:rt><w:r><w:t>\u{304B}\u{3093}\u{3058}</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>\u{6F22}\u{5B57}</w:t></w:r></w:rubyBase></w:ruby></w:r><w:r><w:ruby><w:rt><w:r><w:t>guide</w:t></w:r></w:rt><w:rubyBase><w:r><w:t>base</w:t></w:r></w:rubyBase></w:ruby></w:r></w:p>",
        ))
        .unwrap();
        assert_eq!(
            doc.main.paras[0].text,
            "\u{6F22}\u{5B57}\u{FF08}\u{304B}\u{3093}\u{3058}\u{FF09}base(guide)"
        );
        assert_eq!(report.notes(), [notes::RUBY]);
    }

    #[test]
    fn floating_pictures_and_text_boxes_become_frames_before_their_paragraph() {
        use quill_core::{FrameH, FrameRel, FrameV};
        let anchor = |pos: &str, inner: &str| {
            format!(
                r#"<w:r><mc:AlternateContent><mc:Choice><w:drawing><wp:anchor distL="114300" distR="114300"><wp:positionH relativeFrom="{pos}"><wp:align>right</wp:align></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx="1828800" cy="914400"/>{inner}</wp:anchor></w:drawing></mc:Choice><mc:Fallback/></mc:AlternateContent></w:r>"#
            )
        };
        let boxed = anchor(
            "margin",
            "<wps:txbx><w:txbxContent><w:p><w:r><w:t>Boxed</w:t></w:r></w:p></w:txbxContent></wps:txbx>",
        );
        let doc = read(&docx(&format!(
            r#"<w:p><w:r><w:t>Text</w:t></w:r>{boxed}</w:p><w:tbl><w:tr><w:tc><w:p>{boxed}</w:p></w:tc></w:tr></w:tbl>"#
        )))
        .unwrap();
        let texts: Vec<&str> = doc.main.paras.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts[..4], ["Boxed", "Text", "", "Boxed"]);
        let frame = doc.main.paras[0].pap.frame.unwrap();
        assert_eq!(
            (frame.h, frame.h_rel, frame.v, frame.width, frame.from_text),
            (
                FrameH::Right,
                FrameRel::Margin,
                FrameV::InLine,
                Some(2880),
                180
            )
        );
        // Not in a table, where the original has no frames.
        assert!(doc.main.paras[3].pap.frame.is_none());
    }

    #[test]
    fn no_wrap_drawing_retains_its_paragraph_offset_in_quill() {
        use quill_core::{FrameRel, FrameV};
        let doc = read(&docx(
            r#"<w:p><w:r><w:t>Anchor</w:t><w:drawing><wp:anchor>
              <wp:positionV relativeFrom="paragraph"><wp:posOffset>12700</wp:posOffset></wp:positionV>
              <wp:extent cx="1828800" cy="914400"/><wp:wrapNone/>
              <wps:txbx><w:txbxContent><w:p><w:r><w:t>Overlay</w:t></w:r></w:p></w:txbxContent></wps:txbx>
            </wp:anchor></w:drawing></w:r></w:p>"#,
        )).unwrap();
        let frame = doc.main.paras[0].pap.frame.unwrap();
        assert!(frame.overlay);
        assert_eq!((frame.v_rel, frame.v), (FrameRel::Column, FrameV::At(20)));
        assert_eq!(doc.main.paras[0].text, "Overlay");
        assert_eq!(doc.main.paras[1].text, "Anchor");
        let back = read(&super::super::write(&doc, 0)).unwrap();
        assert_eq!(back.main.paras[0].pap.frame, Some(frame));
    }

    #[test]
    fn old_vml_text_boxes_float_when_placed_absolutely() {
        use quill_core::{FrameH, FrameRel, FrameV};
        let shape = |style: &str, wrap: &str| {
            format!(
                r#"<w:r><w:pict><v:shape style="{style}">{wrap}<v:textbox><w:txbxContent><w:p><w:r><w:t>Box</w:t></w:r></w:p></w:txbxContent></v:textbox></v:shape></w:pict></w:r>"#
            )
        };
        let doc = read(&docx(&format!(
            "<w:p><w:r><w:t>Text</w:t></w:r>{}</w:p><w:p>{}</w:p>",
            shape("position:absolute;margin-left:1in;margin-top:36pt;width:2in;height:1in;mso-position-horizontal-relative:page;mso-position-vertical-relative:page;mso-wrap-distance-left:9pt", r#"<w10:wrap type="square"/>"#),
            shape("width:2in;height:1in", ""),
        )))
        .unwrap();
        let texts: Vec<&str> = doc.main.paras.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["Box", "Text", "", "Box"]);
        let f = doc.main.paras[0].pap.frame.unwrap();
        assert_eq!(
            (f.h, f.h_rel, f.v, f.v_rel, f.width, f.from_text),
            (
                FrameH::At(1440),
                FrameRel::Page,
                FrameV::At(720),
                FrameRel::Page,
                Some(2880),
                180
            )
        );
        assert!(doc.main.paras[3].pap.frame.is_none());
        // In front of the text, which runs under it: it stays in the text.
        let doc = read(&docx(&format!(
            "<w:p>{}</w:p>",
            shape(
                "position:absolute;margin-left:1in;width:2in;height:1in;z-index:-1",
                ""
            )
        )))
        .unwrap();
        assert!(doc.main.paras.iter().all(|p| p.pap.frame.is_none()));
        assert_eq!(vml_length("2.54cm"), Some(1440));
        assert_eq!(vml_length("96"), Some(1440));
        assert_eq!(vml_length("wide"), None);
    }

    #[test]
    fn list_numbers_with_a_leading_zero_or_as_ordinals() {
        assert_eq!(crate::numfmt::format_number(1, "decimalZero", None), "01");
        assert_eq!(crate::numfmt::format_number(12, "decimalZero", None), "12");
        assert_eq!(
            [1, 2, 3, 4, 11, 12, 13, 21, 102]
                .map(|n| crate::numfmt::format_number(n, "ordinal", None)),
            [
                "1st", "2nd", "3rd", "4th", "11th", "12th", "13th", "21st", "102nd"
            ]
        );
    }

    #[test]
    fn solid_shading_preserves_colors_without_a_conversion_warning() {
        let body = "<w:p><w:pPr><w:shd w:fill='EBF0FA'/></w:pPr><w:r><w:t>blue</w:t></w:r></w:p>\
            <w:tbl><w:tblGrid><w:gridCol w:w='3000'/></w:tblGrid><w:tr><w:tc>\
            <w:tcPr><w:shd w:fill='FF0000'/></w:tcPr><w:p><w:r><w:t>red cell</w:t></w:r></w:p>\
            </w:tc></w:tr></w:tbl>";
        let (doc, report) = read_reported(&docx(body)).unwrap();
        assert!(report.is_empty());
        assert_eq!(doc.main.paras[0].pap.shading_color, Some(Rgb(0xEBF0FA)));
        let cell = doc.main.paras.iter().find_map(|p| p.row.as_ref()).unwrap();
        assert_eq!(cell.cells[0].shading_color, Some(Rgb(0xFF0000)));
        let gray = "<w:p><w:pPr><w:shd w:fill='808080'/></w:pPr></w:p>";
        assert!(read_reported(&docx(gray)).unwrap().1.is_empty());
    }

    #[test]
    fn a_percentage_over_a_fill_becomes_a_flat_color_and_other_color_patterns_still_warn() {
        // Black dots over a fill: 25% black over red.
        let kept = "<w:p><w:pPr><w:shd w:val='pct25' w:fill='FF0000'/></w:pPr></w:p>";
        let (doc, report) = read_reported(&docx(kept)).unwrap();
        assert!(report.is_empty());
        assert_eq!(doc.main.paras[0].pap.shading_color, Some(Rgb(0xBF0000)));
        // A pattern in a color of its own, and a fill known only by theme,
        // are not.
        let body = "<w:p><w:pPr><w:shd w:val='pct25' w:color='FF0000'/></w:pPr></w:p>\
            <w:p><w:pPr><w:shd w:themeFill='accent1'/></w:pPr></w:p>";
        let (doc, report) = read_reported(&docx(body)).unwrap();
        assert_eq!(report.notes(), [notes::SHADING_COLORS]);
        assert_eq!(doc.main.paras[0].pap.shading_color, Some(Rgb(0xBFBFBF)));
        // A solid pattern in a color is that color as the background.
        let solid = "<w:p><w:pPr><w:shd w:val='solid' w:color='00FF00'/></w:pPr></w:p>";
        let doc = read(&docx(solid)).unwrap();
        assert_eq!(doc.main.paras[0].pap.shading_color, Some(Rgb(0x00FF00)));
    }

    #[test]
    fn excessive_shading_percentages_are_bounded_before_multiplication() {
        for (pattern, expected) in [
            ("pct65535", Some(Rgb::BLACK)),
            ("pct100", Some(Rgb::BLACK)),
            ("pct12", Some(Rgb(0xDFDFDF))),
            ("pct0", None),
        ] {
            let body = format!(
                "<w:p><w:pPr><w:shd w:val='{pattern}'/></w:pPr><w:r><w:t>kept</w:t></w:r></w:p>"
            );
            let doc = read(&docx(&body)).unwrap();
            assert_eq!(doc.main.paras[0].pap.shading_color, expected);
            assert_eq!(doc.main.paras[0].text, "kept");
        }
    }

    #[test]
    fn macros_are_reported() {
        let xml = br#"<?xml version="1.0"?><w:document xmlns:w="w"><w:body><w:p><w:r><w:t>text</w:t></w:r></w:p></w:body></w:document>"#;
        let mut zip = crate::zip::Writer::new(0);
        zip.add("word/document.xml", xml);
        zip.add("word/vbaProject.bin", b"macros");
        let (doc, report) = read_reported(&zip.finish()).unwrap();
        assert_eq!(doc.main.paras[0].text, "text");
        assert_eq!(report.notes(), [notes::MACROS]);
    }

    #[test]
    fn equations_are_reported_and_deleted_text_stays_a_tracked_change() {
        let (doc, report) = read_reported(&docx(
            "<w:p><w:r><w:t>kept</w:t></w:r><w:del w:author=\"Ada\" w:date=\"2026-10-23T10:00:00Z\"><w:r><w:delText>gone</w:delText></w:r></w:del><m:oMath xmlns:m=\"m\"><m:r><m:t>a=1</m:t></m:r></m:oMath></w:p>",
        ))
        .unwrap();
        let p = &doc.main.paras[0];
        assert_eq!(p.text, "keptgonea = 1");
        let gone = quill_core::revision::get(p.chp_of_char(4).rev).unwrap();
        assert_eq!(gone.deleted.as_ref().unwrap().author, "Ada");
        assert_eq!(quill_core::text::to_plain_text(&doc, "\n"), "kepta = 1");
        assert_eq!(report.notes(), [notes::EQUATIONS]);
    }

    #[test]
    fn paragraph_format_changes_are_accepted_and_said_so() {
        let (_, report) = read_reported(&docx(
            "<w:p><w:pPr><w:jc w:val=\"center\"/><w:pPrChange w:id=\"1\" w:author=\"Ada\"><w:pPr/></w:pPrChange></w:pPr><w:r><w:t>x</w:t></w:r></w:p>",
        ))
        .unwrap();
        assert_eq!(report.notes(), [notes::FORMAT_CHANGES]);
    }

    #[test]
    fn tracked_cell_changes_are_reported() {
        for change in ["cellIns", "cellDel", "cellMerge"] {
            let body = format!(
                r#"<w:tbl><w:tr><w:tc><w:tcPr><w:{change} w:id="1" w:author="Ada"/></w:tcPr><w:p/></w:tc></w:tr></w:tbl>"#
            );
            let (_, report) = read_reported(&docx(&body)).unwrap();
            assert_eq!(report.notes(), [notes::FORMAT_CHANGES]);
        }
    }

    #[test]
    fn word_generated_paragraph_style_names_are_canonical() {
        assert_eq!(
            canonical_paragraph_style_name("FootnoteReference1", "Footnote Reference1"),
            "Footnote Reference"
        );
        assert_eq!(
            canonical_paragraph_style_name("PageNumber1", "Page Number1"),
            "Page Number"
        );
        assert_eq!(
            canonical_paragraph_style_name("UserStyle1", "User Style1"),
            "User Style1"
        );
    }

    #[test]
    fn separator_references_do_not_reset_note_settings() {
        let xml = br#"<w:settings xmlns:w="w"><w:footnotePr><w:footnote w:id="-1"/></w:footnotePr></w:settings>"#;
        let element = xml::parse(xml).unwrap();
        let mut props = quill_core::DocumentProps {
            footnote_position: FootnotePosition::BeneathText,
            footnote_restart_each_page: true,
            footnote_start: 7,
            ..Default::default()
        };
        read_note_properties(&element, &mut props);
        assert_eq!(props.footnote_position, FootnotePosition::BeneathText);
        assert!(props.footnote_restart_each_page);
        assert_eq!(props.footnote_start, 7);
    }

    #[test]
    fn omitted_frame_anchors_follow_microsoft_words_text_default() {
        let xml = br#"<w:framePr xmlns:w="w" w:x="100" w:y="200"/>"#;
        let element = xml::parse(xml).unwrap();
        let frame = read_frame(&element);
        assert_eq!(frame.h_rel, quill_core::FrameRel::Column);
        assert_eq!(frame.v_rel, quill_core::FrameRel::Column);
    }

    #[test]
    fn automatic_spacing_comes_from_the_style_and_is_kept_on_saving() {
        let ns = r#"xmlns:w="w""#;
        let styles = format!(
            r#"<w:styles {ns}><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="NormalWeb"><w:name w:val="Normal (Web)"/><w:basedOn w:val="Normal"/><w:pPr><w:spacing w:before="100" w:beforeAutospacing="1" w:after="100" w:afterAutospacing="1"/></w:pPr></w:style></w:styles>"#
        );
        let web = |spacing: &str| {
            format!(
                r#"<w:p><w:pPr><w:pStyle w:val="NormalWeb"/>{spacing}</w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#
            )
        };
        let body = [
            web(""),
            // The paragraph's own value is ignored while the style's
            // automatic spacing is on, as in Word.
            web(r#"<w:spacing w:before="0" w:line="360" w:lineRule="auto"/>"#),
            web(r#"<w:spacing w:before="40" w:beforeAutospacing="0"/>"#),
        ]
        .concat();
        let xml = format!(r#"<w:document {ns}><w:body>{body}</w:body></w:document>"#);
        let mut zip = crate::zip::Writer::new(0);
        zip.add("word/document.xml", xml.as_bytes());
        zip.add("word/styles.xml", styles.as_bytes());
        let doc = read(&zip.finish()).unwrap();
        let spacing = |doc: &Document| -> Vec<_> {
            doc.main
                .paras
                .iter()
                .map(|p| {
                    (
                        p.pap.before,
                        p.pap.auto_before(),
                        p.pap.after,
                        p.pap.auto_after(),
                    )
                })
                .collect()
        };
        let expected = [
            (280, true, 280, true),
            (280, true, 280, true),
            (40, false, 280, true),
        ];
        assert_eq!(spacing(&doc), expected);
        // Saved and reopened it is the same, with automatic spacing turned
        // off where the style has it on.
        let bytes = super::super::write::write(&doc, 0);
        let back = read(&bytes).unwrap();
        assert_eq!(spacing(&back), expected);
        let parts = Archive::open(&bytes).unwrap();
        let written = String::from_utf8(parts.read("word/document.xml").unwrap().unwrap()).unwrap();
        assert!(written.contains(r#"w:beforeAutospacing="0""#), "{written}");
    }

    #[test]
    fn character_styles_that_name_each_other_are_read_once() {
        // Twenty styles in a ring, each naming the next as its own style:
        // followed, that is 20 to the power 20 steps.
        let styles: String = (0..20)
            .map(|i| {
                let next = (i + 1) % 20;
                format!(
                    r#"<w:style w:type="character" w:styleId="S{i}"><w:name w:val="Style {i}"/><w:basedOn w:val="S{next}"/><w:rPr><w:rStyle w:val="S{next}"/><w:b/></w:rPr></w:style>"#
                )
            })
            .collect();
        let mut zip = crate::zip::Writer::new(0);
        zip.add("word/document.xml", br#"<w:document xmlns:w="w"><w:body><w:p><w:r><w:rPr><w:rStyle w:val="S0"/></w:rPr><w:t>Text</w:t></w:r></w:p></w:body></w:document>"#);
        zip.add(
            "word/styles.xml",
            format!(r#"<w:styles xmlns:w="w">{styles}</w:styles>"#).as_bytes(),
        );
        let doc = read(&zip.finish()).unwrap();
        let chp = doc.main.paras[0].chp_of_char(0);
        assert!(chp.bold);
        assert_eq!(
            doc.styles.character(chp.character_style).unwrap().name,
            "Style 0"
        );
    }

    #[test]
    fn a_picture_named_in_other_letter_cases_is_decoded_once() {
        let names = ["image1.png", "IMAGE1.PNG", "Image1.Png"];
        let (mut body, mut rels) = (String::new(), String::new());
        for (i, name) in names.iter().enumerate() {
            let size = 914_400 * (i + 1);
            body += &format!(
                r#"<w:p><w:r><w:drawing><wp:inline><wp:extent cx="{size}" cy="{size}"/><a:graphic><a:graphicData><pic:pic><pic:blipFill><a:blip r:embed="r{i}"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#
            );
            rels += &format!(
                r#"<Relationship Id="r{i}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/{name}"/>"#
            );
        }
        let mut zip = crate::zip::Writer::new(0);
        zip.add("word/document.xml", format!(r#"<w:document xmlns:w="w" xmlns:wp="p" xmlns:a="a" xmlns:pic="i" xmlns:r="r"><w:body>{body}</w:body></w:document>"#).as_bytes());
        zip.add(
            "word/_rels/document.xml.rels",
            format!("<Relationships>{rels}</Relationships>").as_bytes(),
        );
        zip.add("word/media/image1.png", &crate::tests::png());
        let doc = read(&zip.finish()).unwrap();
        let data: Vec<_> = (doc.objects.iter())
            .filter_map(|o| match o {
                quill_core::Object::Picture(p) => Some(p.data.clone()),
                quill_core::Object::Vacant => None,
            })
            .collect();
        // Three sizes, one copy of the file.
        assert_eq!(data.len(), 3);
        assert!(data.iter().all(|d| std::sync::Arc::ptr_eq(d, &data[0])));
    }
}
