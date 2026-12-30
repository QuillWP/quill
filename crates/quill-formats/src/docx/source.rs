//! The DOCX a document was opened from, kept as it was, and whether Quill
//! can write that file again without losing anything in it.

use super::bookmarks;
pub use super::bookmarks::LeftOut;
use super::cells::Unders;
use super::changes;
use super::commented;
use super::controls;
use super::headers::{self, ENDNOTES, MAIN, NOTES, Place};
use super::history::{self, History};
use super::package::Package;
use super::parts::{self, Parts};
use super::patch::settled_as;
use super::read::{Names, Shown};
use super::spans::{self, Solid};
use super::weave::name;
use crate::{Format, zip};
use quill_core::bookmark::Edges;
use quill_core::control::ControlId;
use quill_core::identity::{self, Identity};
use quill_core::props::CharProps;
use quill_core::story::Story;
use quill_core::{Document, Paragraph};
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::path::Path;
use std::sync::OnceLock;

/// The bytes of an opened .docx. An import report lists only the losses a
/// reader knows about, so it cannot say that a file is safe to replace.
/// Writing the unedited document again and comparing the packages can.
pub struct DocxSource {
    bytes: Vec<u8>,
    survives_rewrite: OnceLock<bool>,
    /// It is read with the fields of its forms.
    reads_fields: bool,
    /// The text of it that is to change. It is the main one but for the time
    /// that a save changes another.
    place: Place,
    map: OnceLock<Result<SourceMap, Unmapped>>,
    /// Which letters that text is, once a document has them, and which those
    /// of the headers and footers are.
    letters: OnceLock<Identities>,
    headers: OnceLock<Vec<(Place, Identities)>>,
    /// Tracked changes are left out of the documents it is read as, for the
    /// time that a save sees to the words and looks alone.
    leaves_changes: bool,
    /// Which list of this file each list of that document is, by their
    /// places.
    lists: OnceLock<Vec<Option<u32>>>,
    /// What the saves since the file was opened took out of it.
    history: History,
}

/// The letters of the main text of a source.
#[derive(Clone)]
pub(super) struct Identities {
    /// Stands for that text.
    texts: u64,
    /// Stands for these letters, and how they look in the document.
    pub state: u64,
    pub paragraphs: Vec<Identity>,
    /// A letter with a number below this that is not in the source was
    /// taken out of it, or out of the document, and is back.
    pub newest: u64,
    /// The controls that the document has there, in order.
    pub controls: Vec<ControlId>,
    /// The edges of bookmarks that the document has there, by paragraph.
    pub bookmarks: Vec<(usize, Edges)>,
}

/// All that is known of the letters of a source, for when a save has made
/// another of it.
pub(super) struct Revision {
    main: Identities,
    headers: Vec<(Place, Identities)>,
    lists: Vec<Option<u32>>,
}

impl Revision {
    pub fn owned_bytes(&self) -> usize {
        let headers = self.headers.iter().map(|(_, letters)| letters);
        let paras = [&self.main].into_iter().chain(headers);
        let paras = paras.flat_map(|letters| &letters.paragraphs);
        let paras = paras.map(|p| size_of::<Identity>() + size_of_val(p.letters()));
        paras.sum::<usize>() + size_of_val(&self.lists[..])
    }
}

fn edges_in(paras: &[Paragraph]) -> impl Iterator<Item = (usize, Edges)> {
    let all = paras.iter().enumerate();
    let all = all.filter(|(_, para)| !para.bookmarks.is_empty());
    all.map(|(i, para)| (i, para.bookmarks.clone()))
}

impl Identities {
    /// Give `paras`, which have this text, these letters.
    pub fn give(&self, paras: &mut [Paragraph]) {
        for (para, identity) in paras.iter_mut().zip(&self.paragraphs) {
            para.identity = identity.clone();
        }
        for (i, edges) in &self.bookmarks {
            if let Some(para) = paras.get_mut(*i) {
                para.bookmarks = edges.clone();
            }
        }
    }

    /// Those of `story`, if all are known. Its state is not worked out.
    fn of(story: &Story) -> Option<Identities> {
        let paras = &story.paras;
        let fits = |p: &Paragraph| p.identity.fits(p.text.len());
        paras.iter().all(fits).then(|| Identities {
            texts: history::texts(paras),
            state: 0,
            paragraphs: paras.iter().map(|p| p.identity.clone()).collect(),
            newest: identity::newest(),
            controls: Vec::new(),
            bookmarks: edges_in(paras).collect(),
        })
    }
}

impl DocxSource {
    pub fn new(bytes: Vec<u8>) -> DocxSource {
        DocxSource {
            bytes,
            survives_rewrite: OnceLock::new(),
            reads_fields: false,
            place: MAIN,
            map: OnceLock::new(),
            letters: OnceLock::new(),
            headers: OnceLock::new(),
            leaves_changes: false,
            lists: OnceLock::new(),
            history: History::default(),
        }
    }

    /// The same, as a file that is read with the fields of its forms if
    /// `reads_fields`. The document is read in the same way.
    pub fn reading_fields(mut self, reads_fields: bool) -> DocxSource {
        self.reads_fields = reads_fields;
        self
    }

    /// Number the letters of `doc`, which was just read from this source or
    /// saved into it, so that a later edit of it can be told from another
    /// that gives the same text.
    pub fn identify(&self, doc: &mut Document) {
        doc.identify_text();
        self.note_letters(doc);
        let lists = 0..doc.styles.numbering.lists.len() as u32;
        self.lists.get_or_init(|| lists.map(Some).collect());
    }

    /// Which list of this file each list of the document in it is. One of a
    /// file that no document was opened from has none.
    pub(super) fn lists(&self) -> &[Option<u32>] {
        self.lists.get().map_or(&[], Vec::as_slice)
    }

    /// `identify` with the bookmarks followed that are clear in every way, so that
    /// a save knows what is in them by more than the letters. Returns how many
    /// those are. Only for `Opening::reads_bookmarks`.
    pub fn identify_with_bookmarks(&self, doc: &mut Document) -> usize {
        let count = bookmarks::follow(self, doc);
        self.identify(doc);
        count
    }

    /// What of the bookmarks in this file `doc`, which was just read from it, does
    /// not have.
    pub fn bookmarks_left_out(&self, doc: &Document) -> LeftOut {
        bookmarks::left_out(self, doc)
    }

    pub(super) fn note_letters(&self, doc: &Document) {
        if let Some(letters) = Identities::of(&doc.main) {
            self.letters.get_or_init(|| Identities {
                state: history::state(doc),
                controls: doc.controls_in_text(),
                ..letters
            });
        }
        if self.place == MAIN {
            let known = |(place, story)| Some((place, Identities::of(story)?));
            let all = || headers::stories(doc).filter_map(known).collect();
            self.headers.get_or_init(all);
        }
    }

    /// Note the letters of `doc`, which this is on the way from `source` to
    /// another document. The controls are those of `source`.
    pub(super) fn note_letters_as(&self, source: &DocxSource, doc: &Document) -> Option<()> {
        let was = source.letters.get()?;
        let letters = Identities {
            state: history::state(doc),
            newest: was.newest,
            controls: was.controls.clone(),
            ..Identities::of(&doc.main)?
        };
        self.letters.set(letters).ok()
    }

    /// This source with `bytes`, where the paragraphs `back` are as they were before
    /// a save and have the letters given for each. Those from `newest` on were typed
    /// since. It has no history of its own.
    /// None for one whose tracked changes are left out: who made those is not
    /// worked out.
    pub(super) fn with_paragraphs_back(
        &self,
        bytes: Vec<u8>,
        (back, newest): (&[(usize, Identity)], u64),
        fonts: &[String],
    ) -> Option<DocxSource> {
        if self.leaves_changes {
            return None;
        }
        let mut letters = self.letters.get()?.clone();
        for (i, identity) in back {
            *letters.paragraphs.get_mut(*i)? = identity.clone();
        }
        // Where they were in those is not kept.
        letters.bookmarks.clear();
        letters.newest = newest;
        let source = self.with(bytes);
        let paras = settled_as(&source, source.bytes(), fonts)?.main.paras;
        letters.texts = history::texts(&paras);
        let both = paras.iter().zip(&letters.paragraphs);
        let is_sound = paras.len() == letters.paragraphs.len()
            && both
                .into_iter()
                .all(|(p, letters)| letters.fits(p.text.len()));
        source.letters.set(letters).ok().filter(|()| is_sound)?;
        Some(source)
    }

    /// Number the letters of the headers, footers and notes of `doc`, each if it
    /// is that of this file.
    pub(super) fn identify_beside(&self, doc: &mut Document) {
        for (place, known) in self.headers.get().into_iter().flatten() {
            let story = headers::story_mut(doc, *place);
            let Some(story) = story.filter(|story| known.texts == history::texts(&story.paras))
            else {
                continue;
            };
            known.give(&mut story.paras);
        }
    }

    /// This source with `bytes`, and nothing known of them yet.
    pub(super) fn with(&self, bytes: Vec<u8>) -> DocxSource {
        DocxSource {
            place: self.place,
            reads_fields: self.reads_fields,
            leaves_changes: self.leaves_changes,
            ..DocxSource::new(bytes)
        }
    }

    /// `bytes`, which this source came to be in a save, for changing the text
    /// at `place`.
    pub(super) fn turned_to(&self, place: Place, bytes: Vec<u8>) -> DocxSource {
        let source = DocxSource {
            place,
            reads_fields: self.reads_fields,
            leaves_changes: self.leaves_changes,
            ..DocxSource::new(bytes)
        };
        if let Some(letters) = self
            .letters_at(place)
            .or(self.letters.get().filter(|_| place == MAIN))
        {
            source.letters.get_or_init(|| letters.clone());
        }
        source
    }

    /// The same for the part at `place` with some of the notes, once a save has
    /// written those in the other part: `notes` is the text of all now.
    pub(super) fn turned_to_notes(
        &self,
        place: Place,
        bytes: Vec<u8>,
        notes: &Story,
    ) -> DocxSource {
        let mut source = self.turned_to(place, bytes);
        if let Some(before) = source.letters.take() {
            // What was taken out of the file is still what it was.
            let newest = before.newest;
            if let Some(now) = Identities::of(notes) {
                let _ = source.letters.set(Identities { newest, ..now });
            }
        }
        source
    }

    /// The document in `bytes` as Open has it, turned to the text that is to
    /// change here.
    pub(super) fn opened(&self, bytes: &[u8]) -> Option<Document> {
        headers::turned_to(self.read(bytes)?, self.place)
    }

    /// The same with the main text in its place.
    pub(super) fn read(&self, bytes: &[u8]) -> Option<Document> {
        let mut doc = opened_with(bytes, self.reads_fields)?;
        if self.leaves_changes {
            changes::leave_out(&mut doc);
        }
        Some(doc)
    }

    /// This source as one without tracked changes.
    pub(super) fn without_changes(&self) -> DocxSource {
        let mut source = DocxSource {
            leaves_changes: true,
            ..self.with_more_parts(self.bytes.clone())
        };
        source.lists.clone_from(&self.lists);
        source
    }

    pub(super) fn place(&self) -> Place {
        self.place
    }

    /// This source with `bytes`, which have the same text in another look.
    pub(super) fn restyled(&self, bytes: Vec<u8>) -> DocxSource {
        let restyled = self.with(bytes);
        if let Some(letters) = self.letters.get() {
            restyled.letters.get_or_init(|| letters.clone());
        }
        if let Some(headers) = self.headers.get() {
            restyled.headers.get_or_init(|| headers.clone());
        }
        restyled
    }

    /// The same with `bytes`, which have more styles or lists.
    pub(super) fn with_more_parts(&self, bytes: Vec<u8>) -> DocxSource {
        let mut source = self.restyled(bytes);
        source.history = self.history.clone();
        source
    }

    /// A letter with a number below this that the text to change does not have
    /// was taken out of it (`Identities::newest`).
    pub(super) fn newest(&self) -> u64 {
        self.letters.get().map_or(0, |letters| letters.newest)
    }

    /// The same for the text at `place`, which is not the main one.
    pub(super) fn newest_at(&self, place: Place) -> u64 {
        self.letters_at(place).map_or(0, |letters| letters.newest)
    }

    /// The letters of the header, footer or notes at `place`. A header that is
    /// new says what that of the section before did.
    fn letters_at(&self, place: Place) -> Option<&Identities> {
        let headers = self.headers.get().map_or(&[][..], Vec::as_slice);
        let here = |((k, id), _): &&(Place, Identities)| *id == place.1 && *k <= place.0;
        headers.iter().rev().find(here).map(|(_, letters)| letters)
    }

    /// The letters of the text that is to change, if that is `paras`.
    pub(super) fn letters(&self, paras: &[Paragraph]) -> Option<&Identities> {
        let letters = self.letters.get()?;
        (letters.texts == history::texts(paras)).then_some(letters)
    }

    /// This source with the text of `doc` in it: `bytes`, from `docx::patch`. A file
    /// Quill cannot write again does not become one by an edit of its text,
    /// so that is not worked out anew after every save.
    pub fn edited(&self, bytes: Vec<u8>, doc: &Document) -> DocxSource {
        let mut edited = DocxSource::new(bytes).reading_fields(self.reads_fields);
        edited.note_letters(doc);
        let letters = (self.letters.get(), edited.letters.get());
        edited.history = match (self.map(), edited.map(), letters) {
            (Ok(old), Ok(new), (Some(was), Some(is))) => {
                let revision = || self.revision();
                self.history.after_save((old, was), (new, is), revision)
            }
            _ => History::default(),
        };
        // The paragraphs of the two are the same, and so are their lists. One
        // with none in the main text is where it was.
        let mut places = self.lists().to_vec();
        if let Ok(new) = edited.map() {
            for (own, there) in lists(doc).into_iter().zip(&new.lists) {
                let Some(own) = own.map(|own| own as usize) else {
                    continue;
                };
                if places.len() <= own {
                    places.resize(own + 1, None);
                }
                places[own] = *there;
            }
        }
        let _ = edited.lists.set(places);
        if self.survives_rewrite.get() == Some(&false) {
            let _ = edited.survives_rewrite.set(false);
        }
        edited
    }

    pub(super) fn revision(&self) -> Option<Revision> {
        Some(Revision {
            main: self.letters.get()?.clone(),
            headers: self.headers.get()?.clone(),
            lists: self.lists().to_vec(),
        })
    }

    /// `bytes`, which this source was before a save or is on the way to one, with
    /// what `was` known of them. It has no history of its own.
    pub(super) fn as_at(&self, bytes: Vec<u8>, was: &Revision) -> DocxSource {
        let source = self.with(bytes);
        let _ = source.letters.set(was.main.clone());
        let _ = source.headers.set(was.headers.clone());
        let _ = source.lists.set(was.lists.clone());
        source
    }

    #[cfg(test)]
    pub(super) fn with_history(mut self, history: History) -> DocxSource {
        self.history = history;
        self
    }

    pub(super) fn history(&self) -> &History {
        &self.history
    }

    pub(super) fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// True when Quill's own writer gives back this package, so nothing in
    /// the file is unknown to the document that was read from it. Worked
    /// out once, when a save first needs it.
    pub fn survives_rewrite(&self) -> bool {
        *self
            .survives_rewrite
            .get_or_init(|| survives_rewrite(&self.bytes, self.reads_fields))
    }

    /// Where the opened document's text stands in the file, worked out once
    /// when first asked for, so opening a file costs nothing more.
    pub fn map(&self) -> Result<&SourceMap, Unmapped> {
        self.map
            .get_or_init(|| {
                std::panic::catch_unwind(|| {
                    SourceMap::of(&self.bytes, self.place, self.reads_fields)
                })
                .unwrap_or(Err(Unmapped::Damaged))
            })
            .as_ref()
            .map_err(|why| *why)
    }

    /// True for an ordinary document. A template or a document with macros
    /// needs another extension, so its bytes cannot be saved as .docx.
    pub fn is_plain_document(&self) -> bool {
        const DOCUMENT: &[u8] =
            b"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";
        zip::Archive::open(&self.bytes)
            .ok()
            .and_then(|zip| zip.read("[Content_Types].xml").ok().flatten())
            .is_some_and(|types| types.windows(DOCUMENT.len()).any(|at| at == DOCUMENT))
    }
}

// The bytes can be a whole book with its pictures: only their size is shown.
impl std::fmt::Debug for DocxSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DocxSource({} bytes)", self.bytes.len())
    }
}

impl PartialEq for DocxSource {
    fn eq(&self, other: &DocxSource) -> bool {
        self.bytes == other.bytes
    }
}

impl Eq for DocxSource {}

/// Why a paragraph's text, or a whole file, has no place of its own in the
/// source that could be changed without touching anything else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Unmapped {
    // The file.
    Damaged,
    /// Two entries of one name: programs differ on which one counts.
    DuplicateParts,
    /// An entry name that leaves the package or reads differently elsewhere.
    UnsafeName,
    /// Relationships that do not parse, share an id or name no one document.
    Relationships,
    /// A template or a document with macros.
    NotPlainDocument,
    /// Any change would break the signature.
    Signed,
    /// Not UTF-8, or with declarations that change what references mean.
    Encoding,
    // One paragraph.
    /// In a content control or other container, the end of a table row, or
    /// not in the file.
    Contained,
    /// What Quill does not know, and comments but for one on words of the
    /// paragraph alone.
    OtherMarkup,
    Tracked,
    /// In a comment, move or permission begun earlier.
    InRange,
    /// In a field begun earlier, such as a table of contents.
    InField,
    /// Spaces or line ends that Word may read in another way.
    UnclearSpace,
    /// The document holds something else than the file's text here.
    Differs,
}

/// The bytes of a simple paragraph in the main document part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParagraphSpan {
    /// The whole `w:p` element.
    pub paragraph: Range<usize>,
    /// Its start tag, which is all of a paragraph written as `<w:p/>`.
    pub(super) open: Range<usize>,
    /// Its end tag; nothing, at its end, for `<w:p/>`.
    pub(super) close: Range<usize>,
    /// Its `w:pPr`, and in that the `w:rPr` of the paragraph mark.
    pub(super) props: Option<Range<usize>>,
    pub(super) mark_props: Option<Range<usize>>,
    /// Its text and all else that stands in it, in order. Word divides text that looks all the
    /// same, so there can be many, and an edit can leave one empty. An
    /// empty paragraph has none.
    pub pieces: Vec<TextSpan>,
    /// The tags in it that start and end bookmarks.
    pub(super) edges: Vec<Range<usize>>,
    /// The start tags of those right before it, after the paragraph or cell that
    /// is before it. They are at the start of its text.
    pub(super) before: Vec<Range<usize>>,
    /// The zone it begins in (`Within`).
    pub(super) enters: usize,
    /// The bookmarks and links around its end.
    pub(super) within: Within,
    /// It is the last of a section and holds its settings.
    pub(super) ends_section: bool,
    /// What is next to it in the body or the cell is a paragraph too.
    pub(super) after_paragraph: bool,
    pub(super) before_paragraph: bool,
}

/// What a piece of a paragraph is in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Holds {
    /// The text of a `w:t`.
    Text,
    /// An element for one character: a tab, a break or a special hyphen. Text
    /// can go beside it in its run.
    Character,
    /// Another element of a run, such as a picture or the mark of a note, which
    /// can be words. It stays as it is, or goes.
    Thing,
    /// The same for one or more whole elements of the paragraph: a field, a
    /// content control or an equation.
    Stretch,
    /// A field that begins or ends in a run with more in it. It stays.
    Cut,
}

/// The bytes of one piece: of a `w:t` element's text, or of all of another
/// element or several.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextSpan {
    /// The start tag of the element. For a stretch, nothing at its start.
    pub text_tag: Range<usize>,
    /// The text between that tag and its end tag, still escaped. For what is
    /// not text, all of it.
    pub text: Range<usize>,
    /// The tag has `xml:space="preserve"`.
    pub preserves_space: bool,
    pub holds: Holds,
    /// The text that it stands for in the document, if it is not text.
    pub(super) shows: String,
    /// The runs in a stretch that can look another way.
    pub(super) runs: Vec<RunSpan>,
    /// There is more in it than shows, so it cannot go.
    pub(super) stays: bool,
    /// It is a comment, with the words it is on.
    pub(super) is_comment: bool,
    /// What in it can change though the rest stays as it is.
    pub(super) inside: Option<Box<Inside>>,
    /// What is in it is locked, its look too.
    pub(super) is_fixed: bool,
    /// It has a field of a form, which is not to go for what is typed over it.
    pub(super) is_form: bool,
    /// The bookmarks and links it is in.
    pub(super) within: Within,
    pub(super) run: RunSpan,
}

/// What a content control has in it, if text can go there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Inside {
    /// Its text, and the rest of it where Word has that in more runs, all of one
    /// look.
    Text(TextSpan, Vec<TextSpan>),
    Blank(Blank),
}

/// Where the text goes in a control that has none. It gets a run for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Blank {
    /// The start tag of its `w:sdtContent`, and all of that element.
    pub tag: Range<usize>,
    pub content: Range<usize>,
    /// What Word shows there for now, still escaped. Only spaces will do.
    pub shows: Range<usize>,
    /// The `w:showingPlcHdr` that says so.
    pub placeholder: Option<Range<usize>>,
    /// The `w:rPr` for what is typed there.
    pub look: Option<Range<usize>>,
}

/// The run a piece is in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct RunSpan {
    /// Its start tag.
    pub tag: Range<usize>,
    /// Its `w:rPr`.
    pub props: Option<Range<usize>>,
    /// The start tag of the link around it.
    pub link: Option<Range<usize>>,
    /// Those of all links and tracked changes around it, the outer first.
    pub around: Vec<Range<usize>>,
}

/// Where a piece stands among the edges of bookmarks and links, which can
/// hold text that looks no different.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Within {
    /// The same for pieces with no edge between them.
    pub zone: usize,
    /// How many bookmarks and links are around it.
    pub depth: usize,
    /// The zone that the last of those bookmarks begins with, and the link. Zero
    /// for none.
    pub bookmarked: usize,
    pub linked: usize,
}

impl Within {
    /// Whether text typed between a piece here and one in `to` is in a bookmark
    /// that begins there, as it is in Word. It is not put in a link.
    pub(super) fn enters(self, to: Within) -> bool {
        to.bookmarked > self.zone && to.linked <= self.zone
    }
}

impl ParagraphSpan {
    /// Whether it is written as `<w:p/>`.
    pub(super) fn is_one_tag(&self, xml: &str) -> bool {
        let tag = xml.get(self.open.clone());
        self.close.is_empty() && tag.is_some_and(|tag| tag.ends_with("/>"))
    }

    /// This span, if its text means the same to every program.
    pub(super) fn checked(self, xml: &str) -> Result<ParagraphSpan, Unmapped> {
        for piece in self.pieces.iter().filter(|piece| piece.is_text()) {
            let text = piece.decoded(xml).ok_or(Unmapped::Damaged)?;
            let edge_space = text.starts_with(' ') || text.ends_with(' ');
            if text.contains(char::is_control) || (edge_space && !piece.preserves_space) {
                return Err(Unmapped::UnclearSpace);
            }
        }
        Ok(self)
    }
}

impl TextSpan {
    pub fn is_text(&self) -> bool {
        self.holds == Holds::Text
    }

    /// Whether new text can go in it or beside it in its run.
    pub(super) fn takes_text(&self) -> bool {
        matches!(self.holds, Holds::Text | Holds::Character)
    }

    /// The text, with its references read. None if one is unknown.
    pub fn decoded(&self, xml: &str) -> Option<String> {
        if !self.is_text() {
            return Some(self.shows.clone());
        }
        spans::characters(xml.get(self.text.clone())?)
            .map(|c| c.map(|(c, _)| c))
            .collect()
    }
}

/// An opened package's index and the place of each simple paragraph.
#[derive(Debug)]
pub struct SourceMap {
    package: Package,
    /// The name of the part with the text that is to change, most often the
    /// main one, and that part, unchanged.
    part: String,
    xml: String,
    /// The part that each header and footer is in. That of one the file names
    /// but does not have is empty.
    headers: Vec<(Place, String)>,
    /// Which of these each note is in, by its number in the document.
    notes: HashMap<u32, Place>,
    /// By the paragraph's place in that text of the document as opened.
    paragraphs: Vec<Result<ParagraphSpan, Unmapped>>,
    /// The element of each paragraph directly in the body or a cell, in the
    /// same way, and what is under its style there.
    elements: Vec<Option<Range<usize>>>,
    under: Vec<Option<u32>>,
    unders: Unders,
    names: Names,
    /// The other parts that a save can change, by name.
    beside: BTreeMap<String, String>,
    /// The list each paragraph is in, as `lists` has them.
    lists: Vec<Option<u32>>,
}

impl SourceMap {
    fn of(bytes: &[u8], place: Place, reads_fields: bool) -> Result<SourceMap, Unmapped> {
        let zip = zip::Archive::open(bytes).map_err(|_| Unmapped::Damaged)?;
        let package = Package::index(&zip)?;
        // The document as Open reads it, with where each paragraph began.
        let Ok(Ok((doc, mut origins))) =
            quill_core::revision::strict(|| super::read::read_with_origins(bytes, reads_fields))
        else {
            return Err(Unmapped::Damaged);
        };
        if !origins.part.eq_ignore_ascii_case(&package.main().name) {
            return Err(Unmapped::Relationships);
        }
        let headers = std::mem::take(&mut origins.headers.parts).into_iter();
        let named = |path: String| package.part(&path).map(|part| part.name.clone());
        let headers = headers.map(|(place, path)| (place, named(path).unwrap_or_default()));
        let headers: Vec<(Place, String)> = headers.collect();
        let part = match headers.iter().find(|(at, _)| *at == place) {
            _ if place == MAIN => package.main().name.clone(),
            Some((_, name)) => name.clone(),
            None => return Err(Unmapped::Contained),
        };
        if place != MAIN {
            let mut texts = std::mem::take(&mut origins.headers.paragraphs).into_iter();
            let own = texts.find(|(path, _)| path.eq_ignore_ascii_case(&part));
            origins.paragraphs = own.map(|(_, paragraphs)| paragraphs).unwrap_or_default();
        }
        let xml = zip.read(&part).ok().flatten().ok_or(Unmapped::Damaged)?;
        let xml = String::from_utf8(xml).map_err(|_| Unmapped::Encoding)?;
        let names = headers.iter().map(|(_, name)| name.as_str());
        let beside = parts::beside(&zip, &package, &part, names);
        let lists = lists(&doc);
        let doc = headers::turned_to(doc, place).ok_or(Unmapped::Contained)?;
        let mark = xml.len() - crate::xml::without_mark(xml.as_bytes()).len();
        let found = spans::find(&xml, mark)?;
        let has_comments = found.iter().any(|at| !at.comments.is_empty());
        let comments = package.beside_main("comments").filter(|_| has_comments);
        let comments = comments.and_then(|part| zip.read(&part.name).ok().flatten());
        let comments = comments.map(|part| commented::known(&part));
        let comments = comments.unwrap_or_default();
        let mut found = found.into_iter().peekable();
        let mut paragraphs = vec![Err(Unmapped::Contained); doc.main.paras.len()];
        let mut elements = vec![None; doc.main.paras.len()];
        let mut under = vec![None; doc.main.paras.len()];
        // Both lists are in the order of the file.
        for origin in origins.paragraphs {
            let (index, start) = (origin.para, origin.at as usize + mark);
            while found.next_if(|at| at.element.start < start).is_some() {}
            let here = found.next_if(|at| at.element.start == start);
            if let (Some(mut here), Some(para)) = (here, doc.main.paras.get(index)) {
                if !here.comments.iter().all(|id| comments.contains(id)) {
                    here.span = Err(Unmapped::OtherMarkup);
                }
                if let Ok(span) = &mut here.span {
                    show(span, &here.solids, &origin.shown, &para.text, mark);
                    controls::settle(span, &xml);
                    let own = quill_core::notes::note_start(para);
                    if let Some(own) = own.and_then(|id| doc.note_marks.get(&id)) {
                        hold_own_mark(span, &xml, own, &para.text);
                    }
                }
                paragraphs[index] = here.span.and_then(|span| agrees(span, &xml, para));
                elements[index] = Some(here.element);
                under[index] = origin.under.map(|k| k as u32);
            }
        }
        Ok(SourceMap {
            package,
            part,
            xml,
            headers,
            notes: origins.headers.notes,
            paragraphs,
            elements,
            under,
            unders: origins.unders,
            names: origins.names,
            beside,
            lists,
        })
    }

    pub fn package(&self) -> &Package {
        &self.package
    }

    pub(super) fn names(&self) -> &Names {
        &self.names
    }

    /// The part with the styles, or nothing if there is none to change.
    pub(super) fn styles(&self) -> &str {
        let part = self.package.beside_main("styles");
        part.and_then(|part| self.beside.get(&part.name))
            .map_or("", String::as_str)
    }

    /// All parts but the main one that a save can change.
    pub(super) fn beside(&self) -> &BTreeMap<String, String> {
        &self.beside
    }

    pub(super) fn parts(&self) -> Parts {
        Parts {
            main: self.xml.clone(),
            beside: self.beside.clone(),
        }
    }

    /// The name of the part with the text that is to change.
    pub(super) fn part(&self) -> &str {
        &self.part
    }

    /// The name of the part with the header or footer at `place`. It is empty
    /// if the file names one that is not there.
    pub(super) fn header(&self, place: Place) -> Option<&str> {
        let mut headers = self.headers.iter();
        let found = headers.find(|(at, _)| *at == place);
        found.map(|(_, name)| name.as_str())
    }

    pub(super) fn headers(&self) -> impl Iterator<Item = (Place, &str)> {
        let all = self.headers.iter();
        all.map(|(place, part)| (*place, part.as_str()))
    }

    /// Whether this part has notes.
    pub(super) fn has_notes(&self) -> bool {
        let mut notes = [NOTES, ENDNOTES].into_iter();
        notes.any(|place| self.header(place) == Some(&self.part))
    }

    /// Which part the note `id` of the document is in, if that has it once.
    pub(super) fn note(&self, id: u32) -> Option<Place> {
        self.notes.get(&id).copied()
    }

    /// The part with the text that is to change, which spans count bytes in.
    pub fn xml(&self) -> &str {
        &self.xml
    }

    /// Each paragraph of that text as opened, in order.
    pub fn paragraphs(&self) -> &[Result<ParagraphSpan, Unmapped>] {
        &self.paragraphs
    }

    /// What is under the style of paragraph `index` in its cell.
    pub(super) fn under(&self, index: usize) -> Option<u32> {
        self.under.get(index).copied().flatten()
    }

    pub(super) fn unders(&self) -> &Unders {
        &self.unders
    }

    /// The element of paragraph `index`, if that is directly in the body or
    /// a cell.
    pub(super) fn element(&self, index: usize) -> Option<&Range<usize>> {
        self.elements.get(index)?.as_ref()
    }

    /// What the names in paragraph `index` have before them. None if that is
    /// not all there is to them.
    pub(super) fn prefix(&self, index: usize) -> Option<&str> {
        let tag = &self.xml[self.element(index)?.clone()];
        let prefix = name(tag).strip_suffix('p')?;
        let start = &tag[..tag.find('>').unwrap_or(0)];
        (!start.contains("xmlns")).then_some(prefix)
    }

    /// The whole of each paragraph's element; none for one in a container.
    pub(super) fn spellings(
        &self,
    ) -> impl DoubleEndedIterator<Item = Option<&str>> + ExactSizeIterator + Clone {
        self.elements
            .iter()
            .map(|at| at.as_ref().and_then(|at| self.xml.get(at.clone())))
    }

    /// The place in `xml` of byte `at` of the text of `span`; its length
    /// gives the end. None inside a character or past the end.
    pub fn place_of(&self, span: &TextSpan, at: usize) -> Option<usize> {
        if !span.is_text() {
            let ends = [(0, span.text.start), (span.shows.len(), span.text.end)];
            return ends.iter().find(|(k, _)| *k == at).map(|(_, place)| *place);
        }
        let (mut decoded, mut place) = (0, span.text.start);
        let mut characters = spans::characters(self.xml.get(span.text.clone())?);
        while decoded < at {
            let (c, bytes) = characters.next()??;
            decoded += c.len_utf8();
            place += bytes;
        }
        (decoded == at).then_some(place)
    }
}

/// The list each paragraph of the main text, the headers and the footers is
/// in, from 0.
fn lists(doc: &Document) -> Vec<Option<u32>> {
    let headers = headers::stories(doc).map(|(_, story)| story);
    let paras = [&doc.main].into_iter().chain(headers);
    let paras = paras.flat_map(|story| &story.paras);
    paras
        .map(|para| para.pap.list?.list.checked_sub(1))
        .collect()
}

/// Note what the pieces `solids` of `span` that are not text stand for in the
/// paragraph's `text`, as the reader has `shown` it. The part begins `mark`
/// bytes in.
fn show(span: &mut ParagraphSpan, solids: &[Solid], shown: &[Shown], text: &str, mark: usize) {
    if solids.is_empty() {
        return;
    }
    let places = shown.iter().map(|(at, text)| (*at as usize + mark, text));
    let places: HashMap<usize, &Range<usize>> = places.collect();
    for solid in solids {
        let ends = places.get(&solid.first).zip(places.get(&solid.last));
        let shows = ends.and_then(|(first, last)| text.get(first.start..last.end));
        if let (Some(piece), Some(shows)) = (span.pieces.get_mut(solid.piece), shows) {
            piece.shows = shows.to_string();
        }
    }
}

/// Take the words that a note begins with, if they are the mark `own` that its
/// reference has, for the mark that Quill shows in the note's `text`. It then
/// stays or goes as a whole. Only a run with just that will do. Where more of
/// the same follows, nobody can tell where the mark ends.
fn hold_own_mark(span: &mut ParagraphSpan, xml: &str, own: &str, text: &str) {
    let Some(piece) = span.pieces.first_mut().filter(|piece| piece.is_text()) else {
        return;
    };
    let start = piece.run.props.as_ref().unwrap_or(&piece.run.tag).end;
    let before = xml.get(start..piece.text_tag.start);
    let after = xml.get(piece.text.end..).unwrap_or_default();
    let ends = after.find('>').map(|at| after.split_at(at + 1));
    let Some((_, rest)) = ends.filter(|(tag, _)| tag.starts_with("</")) else {
        return;
    };
    let is_alone =
        before.is_some_and(|xml| xml.trim().is_empty()) && rest.trim_start().starts_with("</");
    let mark = quill_core::para::chars::FOOTNOTE;
    let is_clear = text
        .strip_prefix(mark)
        .is_some_and(|text| !text.starts_with(own));
    if own.is_empty() || !is_alone || !is_clear || piece.decoded(xml).as_deref() != Some(own) {
        return;
    }
    let whole = piece.text_tag.start..xml.len() - rest.len();
    piece.text_tag = whole.clone();
    piece.text = whole;
    piece.holds = Holds::Thing;
    piece.shows = mark.to_string();
}

/// `span`, if `para` holds just what is in it, with the text in plain runs or
/// in links.
fn agrees(span: ParagraphSpan, xml: &str, para: &Paragraph) -> Result<ParagraphSpan, Unmapped> {
    let is_plain = |chp: &CharProps| {
        chp.comment == 0 && chp.zotero == 0 && chp.object == 0 && !chp.field_marker
    };
    let mut looks = para.run_bounds().peekable();
    let mut end = 0;
    for piece in &span.pieces {
        let text = piece.decoded(xml).ok_or(Unmapped::Damaged)?;
        let start = end;
        end += text.len();
        if para.text.get(start..end) != Some(text.as_str())
            || piece.holds == Holds::Character && text.chars().count() != 1
        {
            return Err(Unmapped::Differs);
        }
        while let Some((_, until, look)) = looks.peek()
            && start < end
        {
            if piece.takes_text() && !is_plain(look) {
                return Err(Unmapped::Differs);
            }
            if *until > end {
                break;
            }
            let is_last = *until == end;
            looks.next();
            if is_last {
                break;
            }
        }
    }
    if end == para.text.len() {
        Ok(span)
    } else {
        Err(Unmapped::Differs)
    }
}

/// Whether the file at `path` is a .docx holding something a rewrite would
/// lose. False when there is no such file, or it holds another format.
pub fn is_at_risk(path: &Path) -> bool {
    match crate::load_reported(path, true) {
        Ok((_, report)) => report.docx.is_some_and(|source| !source.survives_rewrite()),
        // A package Quill cannot read is not one it could write again.
        Err(_) => crate::read_file_with_limit(path, crate::MAX_FILE_BYTES)
            .is_ok_and(|bytes| bytes.starts_with(b"PK\x03\x04")),
    }
}

/// The document as Open has it before anything is changed, with the fields of its
/// forms if `reads_fields`. None when the bytes do not open, a fault in the reader
/// included.
pub(super) fn opened_with(bytes: &[u8], reads_fields: bool) -> Option<quill_core::Document> {
    std::panic::catch_unwind(|| {
        let read = || super::read::read_classified(bytes, reads_fields);
        let (mut doc, _) = quill_core::revision::strict(read).ok()?.ok()?;
        doc.keep_in_bounds();
        Some(doc)
    })
    .unwrap_or(None)
}

/// Read `bytes` as Open does, write them as Save does, and compare.
fn survives_rewrite(bytes: &[u8], reads_fields: bool) -> bool {
    std::panic::catch_unwind(|| {
        let Some(doc) = opened_with(bytes, reads_fields) else {
            return false;
        };
        let doc = crate::prepared_for_save(&doc, Format::Docx);
        same_parts(bytes, &super::write(&doc, 0)).unwrap_or(false)
    })
    .unwrap_or(false)
}

/// Whether two packages hold the same parts with the same contents, apart
/// from the time each was saved. None when either is damaged.
fn same_parts(source: &[u8], written: &[u8]) -> Option<bool> {
    let (source, written) = (
        zip::Archive::open(source).ok()?,
        zip::Archive::open(written).ok()?,
    );
    let names = |zip: &zip::Archive| {
        let mut names: Vec<String> = zip.names().map(str::to_string).collect();
        names.sort_unstable();
        names
    };
    let all = names(&source);
    if all != names(&written) {
        return Some(false);
    }
    for name in all {
        let (mut was, mut is) = (source.read(&name).ok()??, written.read(&name).ok()??);
        if name == "docProps/core.xml" {
            (was, is) = (without_save_time(was), without_save_time(is));
        }
        if name == "docProps/app.xml"
            && super::application::own_properties(&was)
            && super::application::own_properties(&is)
        {
            continue;
        }
        if was != is {
            return Some(false);
        }
    }
    Some(true)
}

/// Quill's core properties without the time in `dcterms:modified`, which
/// every save sets.
fn without_save_time(xml: Vec<u8>) -> Vec<u8> {
    const OPEN: &str = r#"<dcterms:modified xsi:type="dcterms:W3CDTF">"#;
    let Ok(text) = std::str::from_utf8(&xml) else {
        return xml;
    };
    let Some((before, rest)) = text.split_once(OPEN) else {
        return xml;
    };
    let Some((_, after)) = rest.split_once("</dcterms:modified>") else {
        return xml;
    };
    format!("{before}{after}").into_bytes()
}
