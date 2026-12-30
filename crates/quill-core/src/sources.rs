//! Sources, citations and the bibliography, as Word's References tab has
//! them.
//!
//! A document keeps a list of `Source`s (the works it cites). A citation in
//! the text is one `chars::CITATION` character whose run's `CharProps::object`
//! names an entry in `Document::citations`, the way a footnote mark names
//! its note. What a citation shows is worked out from its sources and the
//! document's style each time (see `bibstyle`), like a page number, so
//! editing a source changes every citation of it with nothing to update.
//! The bibliography is ordinary paragraphs made from the sources and placed
//! at the end, as the index is.

use std::collections::{HashMap, HashSet};

use crate::bibstyle::{self, Context, Piece};
use crate::document::{Document, DocumentProps, StoryId};
use crate::limits;
use crate::para::{Mark, Paragraph, chars};
use crate::props::{Align, CharProps, ParaProps};
use crate::story::Position;

mod paste;
pub use paste::{CitationCopy, copied_citation_ids};

/// What kind of work a source is. This decides which fields a style uses
/// and how it lays them out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SourceKind {
    #[default]
    Book,
    JournalArticle,
    /// A chapter or essay in an edited book.
    BookChapter,
    /// A paper in conference proceedings.
    Conference,
    Report,
    Website,
    Misc,
}

impl SourceKind {
    pub const ALL: [SourceKind; 7] = [
        SourceKind::Book,
        SourceKind::JournalArticle,
        SourceKind::BookChapter,
        SourceKind::Conference,
        SourceKind::Report,
        SourceKind::Website,
        SourceKind::Misc,
    ];

    /// The value of b:SourceType in a Word bibliography.
    pub fn docx_name(self) -> &'static str {
        match self {
            SourceKind::Book => "Book",
            SourceKind::JournalArticle => "JournalArticle",
            SourceKind::BookChapter => "BookSection",
            SourceKind::Conference => "ConferenceProceedings",
            SourceKind::Report => "Report",
            SourceKind::Website => "InternetSite",
            SourceKind::Misc => "Misc",
        }
    }

    /// The kind Quill has for one of Word's source types. Types Quill has no
    /// kind for are "Other".
    pub fn from_docx_name(name: &str) -> SourceKind {
        match name {
            "Book" => SourceKind::Book,
            "JournalArticle" | "ArticleInAPeriodical" => SourceKind::JournalArticle,
            "BookSection" => SourceKind::BookChapter,
            "ConferenceProceedings" => SourceKind::Conference,
            "Report" => SourceKind::Report,
            "InternetSite" | "DocumentFromInternetSite" => SourceKind::Website,
            _ => SourceKind::Misc,
        }
    }
}

/// An author or editor: a person, or an organization named as one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Name {
    Person {
        last: String,
        first: String,
        middle: String,
    },
    Org(String),
}

impl Name {
    pub fn person(last: &str, first: &str) -> Name {
        Name::Person {
            last: last.into(),
            first: first.into(),
            middle: String::new(),
        }
    }

    /// The part sorting and in-text citations use: a person's family
    /// name, or the organization's name.
    pub fn family(&self) -> &str {
        match self {
            Name::Person { last, .. } => last,
            Name::Org(n) => n,
        }
    }
}

/// One work the document may cite. Every field is text, so "n.d.", "2020a"
/// and "12-15" are kept as typed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Source {
    /// What citations call it. Unique in a document.
    pub tag: String,
    pub kind: SourceKind,
    pub authors: Vec<Name>,
    pub editors: Vec<Name>,
    pub title: String,
    /// The journal, the book a chapter is in, the proceedings or the
    /// website, depending on the kind.
    pub container: String,
    pub year: String,
    pub month: String,
    pub day: String,
    pub volume: String,
    pub issue: String,
    pub pages: String,
    pub edition: String,
    pub publisher: String,
    pub city: String,
    pub url: String,
    pub doi: String,
    pub accessed: String,
}

impl Source {
    pub fn new(tag: &str, kind: SourceKind) -> Source {
        Source {
            tag: tag.into(),
            kind,
            ..Source::default()
        }
    }

    /// Text fields in the order used by the source editor.
    pub fn fields_mut(&mut self) -> [&mut String; 14] {
        [
            &mut self.title,
            &mut self.container,
            &mut self.year,
            &mut self.month,
            &mut self.day,
            &mut self.volume,
            &mut self.issue,
            &mut self.pages,
            &mut self.edition,
            &mut self.publisher,
            &mut self.city,
            &mut self.url,
            &mut self.doi,
            &mut self.accessed,
        ]
    }

    /// Cut every field to the limits.
    pub fn keep_in_bounds(&mut self) {
        clip(&mut self.tag, limits::MAX_NAME);
        for f in self.fields_mut() {
            clip(f, limits::MAX_SOURCE_FIELD);
        }
        for list in [&mut self.authors, &mut self.editors] {
            list.truncate(limits::MAX_SOURCE_NAMES);
            for n in list.iter_mut() {
                match n {
                    Name::Person {
                        last,
                        first,
                        middle,
                    } => {
                        for s in [last, first, middle] {
                            clip(s, limits::MAX_NAME);
                        }
                    }
                    Name::Org(o) => clip(o, limits::MAX_SOURCE_FIELD),
                }
            }
        }
    }
}

fn clip(s: &mut String, max_chars: usize) {
    if let Some((at, _)) = s.char_indices().nth(max_chars) {
        s.truncate(at);
    }
}

/// One source named by a citation, with what this citation adds to it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct CitationEntry {
    pub tag: String,
    /// Text before the citation, such as "see".
    pub prefix: String,
    /// Text after it.
    pub suffix: String,
    /// The pages cited.
    pub pages: String,
    pub no_author: bool,
    pub no_year: bool,
    pub no_title: bool,
}

impl CitationEntry {
    pub fn new(tag: &str) -> CitationEntry {
        CitationEntry {
            tag: tag.into(),
            ..CitationEntry::default()
        }
    }
}

/// A citation in the text: one or more sources shown together.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Citation {
    pub entries: Vec<CitationEntry>,
}

/// Insert > Bibliography settings, kept so the bibliography can be made
/// again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BibliographyOptions {
    /// A heading above the entries, or none.
    pub title: String,
    /// Only the sources the text cites, not every source in the list.
    pub cited_only: bool,
}

impl Default for BibliographyOptions {
    fn default() -> Self {
        BibliographyOptions {
            title: String::new(),
            cited_only: true,
        }
    }
}

/// Why a source could not be added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceError {
    /// The tag is empty.
    NoTag,
    /// Another source already has this tag.
    Duplicate,
    /// The document holds `limits::MAX_SOURCES` already.
    TooMany,
    /// No source has this tag.
    Missing,
}

/// What `Document::import_sources` did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImportOutcome {
    pub added: usize,
    /// Already in the list, under this or another tag.
    pub duplicates: usize,
    /// Added under a new tag, because another source had the tag.
    pub renamed: usize,
    /// Not added, because the list was full.
    pub refused: usize,
}

/// The months in English, as sources keep them ("March", not "3" or
/// "Mar.") and the date fields show them.
pub const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// A name written "Last, First Middle", from the text before its first
/// comma and the text after it. In "Last, Jr, First" (BibTeX and RIS write
/// suffixes there) the given names are the part after the last comma.
pub fn person_from_parts(last: &str, rest: &str) -> Name {
    let given = rest.rsplit(',').next().unwrap_or(rest);
    let mut words = given.split_whitespace();
    let first = words.next().unwrap_or_default().to_string();
    Name::Person {
        last: last.trim().to_string(),
        first,
        middle: words.collect::<Vec<_>>().join(" "),
    }
}

/// A DOI as itself ("10.1000/xyz"), without the doi.org address or "doi:"
/// that reference managers and people put in front of it. Anything else is
/// returned trimmed.
pub fn bare_doi(doi: &str) -> &str {
    let doi = doi.trim();
    for prefix in [
        "https://doi.org/",
        "http://doi.org/",
        "https://dx.doi.org/",
        "http://dx.doi.org/",
        "doi:",
    ] {
        if doi.len() >= prefix.len()
            && doi.is_char_boundary(prefix.len())
            && doi[..prefix.len()].eq_ignore_ascii_case(prefix)
        {
            return doi[prefix.len()..].trim();
        }
    }
    doi
}

/// A DOI as the address that resolves it, "https://doi.org/10.1000/xyz".
/// A web address of another kind is kept as it is, and no DOI is "".
pub fn doi_link(doi: &str) -> String {
    let bare = bare_doi(doi);
    if bare.is_empty() || bare.to_ascii_lowercase().starts_with("http") {
        bare.to_string()
    } else {
        format!("https://doi.org/{bare}")
    }
}

/// Whether `tag` can name a source in every format Quill writes: it has no
/// white space, quotation marks or backslashes, which a Word citation field
/// reads as the end of the tag or the start of a switch.
pub fn is_valid_tag(tag: &str) -> bool {
    !tag.is_empty() && !tag.contains(|c: char| c.is_whitespace() || matches!(c, '"' | '\\'))
}

/// `tag` made valid (`is_valid_tag`): each character a field cannot hold
/// becomes `_`.
pub fn clean_tag(tag: &str) -> String {
    tag.trim()
        .chars()
        .map(|c| {
            if c.is_whitespace() || matches!(c, '"' | '\\') {
                '_'
            } else {
                c
            }
        })
        .collect()
}

/// Whether two sources are the same work, whatever their tags.
fn same_work(a: &Source, b: &Source) -> bool {
    Source {
        tag: String::new(),
        ..a.clone()
    } == Source {
        tag: String::new(),
        ..b.clone()
    }
}

pub(crate) const BIBLIOGRAPHY: &str = "bibliography";
const BIBLIOGRAPHY_HEADING: &str = "bibliography heading";

impl Document {
    pub fn source(&self, tag: &str) -> Option<&Source> {
        self.sources.iter().find(|s| s.tag == tag)
    }

    /// A tag for `s` that no source has: its first author's family name and
    /// year, as "smith2020", with a letter after it if that is taken.
    pub fn suggest_tag(&self, s: &Source) -> String {
        let name: String = s
            .authors
            .first()
            .map(|n| n.family())
            .filter(|f| !f.is_empty())
            .unwrap_or(&s.title)
            .chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .take(12)
            .collect();
        let year: String = s
            .year
            .chars()
            .filter(char::is_ascii_digit)
            .take(4)
            .collect();
        let base = if name.is_empty() {
            format!("source{}", self.sources.len() + 1)
        } else {
            format!("{name}{year}")
        };
        self.free_tag(&base)
    }

    /// `base`, or `base` with a letter and then a number after it, whichever
    /// no source has as a tag first.
    pub fn free_tag(&self, base: &str) -> String {
        let taken = |t: &str| self.source(t).is_some();
        if !taken(base) {
            return base.to_string();
        }
        ('a'..='z')
            .map(|c| format!("{base}{c}"))
            .find(|t| !taken(t))
            .unwrap_or_else(|| {
                (2..)
                    .map(|n| format!("{base}{n}"))
                    .find(|t| !taken(t))
                    .unwrap_or_else(|| base.to_string())
            })
    }

    /// Add sources read from elsewhere (a .bib or RIS file). One with no tag
    /// gets one; one that is the same work as a source already in the list is
    /// skipped; one whose tag is taken by a different work is added under a
    /// new tag. All in the open step, so they undo together.
    pub fn import_sources(&mut self, list: Vec<Source>) -> ImportOutcome {
        let mut out = ImportOutcome::default();
        for mut s in list {
            s.keep_in_bounds();
            s.tag = clean_tag(&s.tag);
            if self.sources.iter().any(|x| same_work(x, &s)) {
                out.duplicates += 1;
                continue;
            }
            if s.tag.trim().is_empty() {
                s.tag = self.suggest_tag(&s);
            } else if self.source(&s.tag).is_some() {
                s.tag = self.free_tag(&s.tag.clone());
                out.renamed += 1;
            }
            match self.add_source(s) {
                Ok(()) => out.added += 1,
                Err(SourceError::TooMany) => out.refused += 1,
                Err(_) => out.refused += 1,
            }
        }
        out
    }

    /// Add `source` to the list.
    pub fn add_source(&mut self, mut source: Source) -> Result<(), SourceError> {
        source.keep_in_bounds();
        if source.tag.trim().is_empty() {
            return Err(SourceError::NoTag);
        }
        if self.source(&source.tag).is_some() {
            return Err(SourceError::Duplicate);
        }
        if self.sources.len() >= limits::MAX_SOURCES {
            return Err(SourceError::TooMany);
        }
        self.record_sources();
        self.sources.push(source);
        Ok(())
    }

    /// Replace the source tagged `old` with `source`. A new tag carries the
    /// citations of the old one with it.
    pub fn replace_source(&mut self, old: &str, mut source: Source) -> Result<(), SourceError> {
        source.keep_in_bounds();
        if source.tag.trim().is_empty() {
            return Err(SourceError::NoTag);
        }
        let at = self
            .sources
            .iter()
            .position(|s| s.tag == old)
            .ok_or(SourceError::Missing)?;
        if source.tag != old && self.source(&source.tag).is_some() {
            return Err(SourceError::Duplicate);
        }
        self.record_sources();
        if source.tag != old {
            let touched: Vec<u32> = self
                .citations
                .iter()
                .filter(|(_, c)| c.entries.iter().any(|e| e.tag == old))
                .map(|(id, _)| *id)
                .collect();
            for id in touched {
                self.record_citation(id);
                if let Some(c) = self.citations.get_mut(&id) {
                    for e in c.entries.iter_mut().filter(|e| e.tag == old) {
                        e.tag = source.tag.clone();
                    }
                }
            }
        }
        self.sources[at] = source;
        Ok(())
    }

    /// Take the source tagged `tag` out of the list. Citations of it stay
    /// and show a question mark until it is added again.
    pub fn remove_source(&mut self, tag: &str) -> bool {
        if self.source(tag).is_none() {
            return false;
        }
        self.record_sources();
        self.sources.retain(|s| s.tag != tag);
        true
    }

    /// Whether any citation names `tag`.
    pub fn is_cited(&self, tag: &str) -> bool {
        self.cited_tags().iter().any(|t| t == tag)
    }

    /// The ids of the citations in the text, in text order (the main text,
    /// then the notes).
    pub fn citation_ids(&self) -> Vec<u32> {
        let mut out = Vec::new();
        // No table, no citations to show: skip reading all the text, which
        // every layout pass would otherwise do.
        if self.citations.is_empty() {
            return out;
        }
        for p in self.main.paras.iter().chain(&self.notes.paras) {
            for (off, c) in p.text.char_indices() {
                if c == chars::CITATION {
                    out.push(p.chp_of_char(off).object);
                }
            }
        }
        out
    }

    /// The tags the text cites, each once, in the order it first does.
    pub fn cited_tags(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for id in self.citation_ids() {
            if let Some(c) = self.citations.get(&id) {
                for e in &c.entries {
                    if seen.insert(e.tag.clone()) {
                        out.push(e.tag.clone());
                    }
                }
            }
        }
        out
    }

    /// The sources a bibliography made with `o` lists, in the order the
    /// style sorts them.
    fn bibliography_sources(&self, o: &BibliographyOptions) -> Vec<&Source> {
        let cited_order = self.cited_tags();
        let cited: HashSet<&String> = cited_order.iter().collect();
        let mut list: Vec<&Source> = self
            .sources
            .iter()
            .filter(|s| !o.cited_only || cited.contains(&s.tag))
            .collect();
        let style = self.props.citation_style;
        list.sort_by_cached_key(|s| bibstyle::sort_key(style, &cited_order, s));
        list
    }

    /// What the style needs to know about the whole document to show one
    /// citation: which sources get a letter after the year, and the
    /// bibliography's order, which numbered styles number by.
    fn citation_context(&self) -> Context {
        let o = self.props.bibliography.clone().unwrap_or_default();
        let scope = self.bibliography_sources(&o);
        Context {
            marks: bibstyle::year_marks(&scope),
            order: scope.iter().map(|s| s.tag.clone()).collect(),
        }
    }

    /// What each citation in the text shows, by id. A citation of a source
    /// that is not in the list shows a question mark.
    pub fn citation_labels(&self) -> HashMap<u32, String> {
        let ctx = self.citation_context();
        let style = self.props.citation_style;
        let mut out = HashMap::new();
        for id in self.citation_ids() {
            if out.contains_key(&id) {
                continue;
            }
            let label = match self.citations.get(&id) {
                Some(c) => {
                    let found: Vec<(&CitationEntry, Option<&Source>)> =
                        c.entries.iter().map(|e| (e, self.source(&e.tag))).collect();
                    bibstyle::citation_text(style, &ctx, &found)
                }
                None => "(?)".to_string(),
            };
            out.insert(id, label);
        }
        out
    }

    /// Whether the text holds any citation.
    pub fn has_citations(&self) -> bool {
        self.main
            .paras
            .iter()
            .chain(&self.notes.paras)
            .any(|p| p.text.contains(chars::CITATION))
    }

    /// A copy with every citation turned into the text it shows, for the
    /// formats that have no citations of their own: they keep what a
    /// reader sees. The bibliography is already ordinary paragraphs.
    pub fn with_citations_as_text(&self) -> Document {
        let labels = self.citation_labels();
        let mut out = self.clone();
        for story in [&mut out.main, &mut out.notes] {
            for p in &mut story.paras {
                paste::marks_to_text(p, |id| {
                    Some(labels.get(&id).cloned().unwrap_or_else(|| "(?)".into()))
                });
            }
        }
        out.citations.clear();
        out
    }

    /// Turn the citation at `at` into the text it shows, so it no longer
    /// follows its sources. Returns the position after the text, or None if
    /// `at` is not a citation mark. Call it inside an undo step.
    pub fn citation_to_text(&mut self, at: Position) -> Option<Position> {
        let labels = self.citation_labels();
        self.citation_to_text_with(at, &labels)
    }

    fn citation_to_text_with(
        &mut self,
        at: Position,
        labels: &HashMap<u32, String>,
    ) -> Option<Position> {
        let para = self.main.paras.get(at.para)?;
        if !para.text.get(at.offset..)?.starts_with(chars::CITATION) {
            return None;
        }
        let chp = CharProps {
            object: 0,
            ..para.chp_of_char(at.offset)
        };
        let id = para.chp_of_char(at.offset).object;
        let shown = labels.get(&id).cloned().unwrap_or_else(|| "(?)".into());
        let end = Position::new(at.para, at.offset + chars::CITATION.len_utf8());
        self.delete(StoryId::Main, at, end);
        Some(self.insert_text(StoryId::Main, at, &shown, chp))
    }

    /// `citation_to_text` for every citation in the main text, each as it
    /// showed before any was changed. Returns how many. In an undo step.
    pub fn all_citations_to_text(&mut self) -> usize {
        let labels = self.citation_labels();
        let mut marks = Vec::new();
        for (i, p) in self.main.paras.iter().enumerate() {
            for (off, c) in p.text.char_indices() {
                if c == chars::CITATION {
                    marks.push(Position::new(i, off));
                }
            }
        }
        let mut done = 0;
        // From the end, so the marks before keep their places.
        for at in marks.into_iter().rev() {
            if self.citation_to_text_with(at, &labels).is_some() {
                done += 1;
            }
        }
        done
    }

    /// The citation with this id.
    pub fn citation(&self, id: u32) -> Option<&Citation> {
        self.citations.get(&id)
    }

    /// Change the citation `id`, as when a person edits its pages.
    pub fn set_citation(&mut self, id: u32, mut c: Citation) -> bool {
        c.entries.truncate(limits::MAX_CITATION_ENTRIES);
        if !self.citations.contains_key(&id) {
            return false;
        }
        self.record_citation(id);
        self.citations.insert(id, c);
        true
    }

    /// A citation id not used yet.
    fn fresh_citation_id(&self) -> u32 {
        let used = self.citations.keys().copied().max().unwrap_or(0);
        let in_text = self.citation_ids().into_iter().max().unwrap_or(0);
        used.max(in_text).saturating_add(1).max(1)
    }

    /// Insert > Citation: put a citation of `c` at `at`, formatted from
    /// `chp`. Returns its id, or `None` if the document holds the most
    /// citations allowed or `c` names nothing.
    pub fn insert_citation(
        &mut self,
        at: Position,
        chp: CharProps,
        mut c: Citation,
    ) -> Option<u32> {
        c.entries.truncate(limits::MAX_CITATION_ENTRIES);
        if c.entries.is_empty() || self.citation_ids().len() >= limits::MAX_CITATIONS {
            return None;
        }
        let id = self.fresh_citation_id();
        self.record_citation(id);
        self.citations.insert(id, c);
        let mark = CharProps {
            object: id,
            link: 0,
            comment: 0,
            zotero: 0,
            ..chp
        };
        self.insert_text(StoryId::Main, at, &chars::CITATION.to_string(), mark);
        Some(id)
    }

    /// Drop citations no text names. Run before saving so deleted marks do
    /// not leave entries behind.
    pub fn forget_unused_citations(&mut self) {
        let used: HashSet<u32> = self.citation_ids().into_iter().collect();
        self.citations.retain(|id, _| used.contains(id));
    }

    /// Make a "bibliography" and a "bibliography heading" style if the
    /// document has none (files from other programs often do not).
    pub fn ensure_bibliography_styles(&mut self) {
        if self.styles.find(BIBLIOGRAPHY).is_none() {
            let normal = self.styles.get(0);
            let mut pap = ParaProps {
                left: 720,
                first: -720,
                ..normal.pap.clone()
            };
            pap.style = 0;
            let chp = normal.chp;
            let id = self.styles.add(BIBLIOGRAPHY, 0, pap, chp);
            self.styles.styles[id as usize].builtin = true;
        }
        if self.styles.find(BIBLIOGRAPHY_HEADING).is_none() {
            let normal = self.styles.get(0);
            let pap = ParaProps {
                align: Align::Center,
                ..normal.pap.clone()
            };
            let chp = CharProps {
                bold: true,
                ..normal.chp
            };
            let id = self.styles.add(BIBLIOGRAPHY_HEADING, 0, pap, chp);
            self.styles.styles[id as usize].builtin = true;
        }
    }

    /// A paragraph in the style named `name` holding `pieces`.
    fn bibliography_paragraph(&self, name: &str, pieces: &[Piece]) -> Paragraph {
        let id = self.styles.find(name).unwrap_or(0);
        let st = self.styles.get(id);
        let mut p = Paragraph::new(st.pap.clone(), st.chp);
        p.pap.style = id;
        for piece in pieces.iter().filter(|x| !x.text.is_empty()) {
            let at = p.len();
            p.insert(
                at,
                &piece.text,
                CharProps {
                    italic: st.chp.italic != piece.italic,
                    ..st.chp
                },
            );
        }
        p
    }

    /// The generated entries. Any heading belongs to the document text.
    pub fn bibliography_paragraphs(&self, o: &BibliographyOptions) -> Vec<Paragraph> {
        let style = self.props.citation_style;
        let ctx = self.citation_context();
        let mut out = Vec::new();
        for s in self.bibliography_sources(o) {
            let pieces = bibstyle::bibliography_entry(style, &ctx, s);
            out.push(self.bibliography_paragraph(BIBLIOGRAPHY, &pieces));
        }
        if out.is_empty() {
            let none = [Piece::plain("No sources found.")];
            out.push(self.bibliography_paragraph(BIBLIOGRAPHY, &none));
        }
        for p in &mut out {
            p.bibliography_entry = true;
        }
        out
    }

    /// Insert > Bibliography: put a bibliography at the end of the document,
    /// or make the one there again in its place, and keep `o` so Update
    /// Bibliography can do it later. The generated entries form a field. At the end
    /// of the document an empty paragraph follows, to write on in. Returns
    /// where it starts.
    pub fn make_bibliography(&mut self, o: BibliographyOptions) -> usize {
        self.ensure_bibliography_styles();
        let old = self.existing_bibliography();
        // The options first: which sources get a letter after the year
        // depends on them.
        self.change_document_props(DocumentProps {
            bibliography: Some(o.clone()),
            ..self.props.clone()
        });
        let mut paras = self.bibliography_paragraphs(&o);
        if let Some(old) = old {
            let start = old.start;
            self.splice(StoryId::Main, old.start, old.len(), paras);
            return start;
        }
        let normal = self.styles.get(0);
        paras.push(Paragraph::new(normal.pap.clone(), normal.chp));
        // An empty last paragraph, such as a new document's, is replaced.
        let n = self.main.paras.len();
        let last = &self.main.paras[n - 1];
        let (at, replace) = if last.is_empty() && !last.pap.in_table && last.mark == Mark::Paragraph
        {
            (n - 1, 1)
        } else {
            (n, 0)
        };
        self.splice(StoryId::Main, at, replace, paras);
        at
    }

    /// Update Bibliography: make it again from the saved options. `None` if
    /// the document has no bibliography.
    pub fn update_bibliography(&mut self) -> Option<usize> {
        self.existing_bibliography()?;
        let o = self.props.bibliography.clone().unwrap_or_default();
        Some(self.make_bibliography(o))
    }

    /// The contiguous generated entries, excluding any preceding heading.
    /// Older documents identify their entries by style.
    pub fn existing_bibliography(&self) -> Option<std::ops::Range<usize>> {
        let options = self.props.bibliography.as_ref()?;
        let paras = &self.main.paras;
        let marked = paras.iter().any(|p| p.bibliography_entry);
        let style = self.styles.find(BIBLIOGRAPHY);
        let is_entry = |p: &Paragraph| {
            !p.pap.in_table
                && p.mark == Mark::Paragraph
                && if marked {
                    p.bibliography_entry
                } else {
                    Some(p.pap.style) == style
                }
        };
        let start = paras.iter().position(is_entry)?;
        let end = paras[start..]
            .iter()
            .position(|p| !is_entry(p))
            .map_or(paras.len(), |len| start + len);
        // If the entries have been broken into separate blocks, neither is
        // safe to replace. In particular, never take text between them.
        if paras[end..].iter().any(is_entry) {
            return None;
        }
        if !marked {
            let expected = self.bibliography_paragraphs(options);
            if !paras[start..end]
                .iter()
                .map(|p| &p.text)
                .eq(expected.iter().map(|p| &p.text))
            {
                return None;
            }
        }
        Some(start..end)
    }
}

/// Authors or editors as typed: "Last, First Middle" separated by ";". A
/// name with no comma is an organization, and `{...}` makes one of anything.
pub fn parse_names(text: &str) -> Vec<Name> {
    let mut out = Vec::new();
    for entry in text.split([';', '\n']) {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        if let Some(org) = entry.strip_prefix('{').and_then(|e| e.strip_suffix('}')) {
            out.push(Name::Org(org.trim().to_string()));
        } else if let Some((last, rest)) = entry.split_once(',') {
            out.push(person_from_parts(last, rest));
        } else {
            out.push(Name::Org(entry.to_string()));
        }
        if out.len() >= limits::MAX_SOURCE_NAMES {
            break;
        }
    }
    out
}

/// `names` as `parse_names` reads them.
pub fn format_names(names: &[Name]) -> String {
    names
        .iter()
        .map(|n| match n {
            Name::Person {
                last,
                first,
                middle,
            } => {
                let rest = [first.as_str(), middle.as_str()]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                if rest.is_empty() && !last.contains([',', ';', '{']) {
                    last.clone()
                } else {
                    format!("{last}, {rest}")
                }
            }
            Name::Org(o) if o.contains([',', ';']) => format!("{{{o}}}"),
            Name::Org(o) => o.clone(),
        })
        .collect::<Vec<_>>()
        .join("; ")
}

impl Document {
    /// The citation a selection is on: one whose mark is selected, or
    /// beside the insertion point. Returns its id and where its mark is.
    pub fn citation_in(&self, start: Position, end: Position) -> Option<(u32, Position)> {
        let width = chars::CITATION.len_utf8();
        let at = |p: Position| -> Option<(u32, Position)> {
            let para = self.main.paras.get(p.para)?;
            para.text
                .get(p.offset..)?
                .starts_with(chars::CITATION)
                .then(|| (para.chp_of_char(p.offset).object, p))
        };
        if start != end {
            let one = start.para == end.para && end.offset == start.offset + width;
            return one.then(|| at(start)).flatten();
        }
        if let Some(found) = at(start) {
            return Some(found);
        }
        let before = Position::new(start.para, start.offset.checked_sub(width)?);
        at(before)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::StoryId::Main;

    fn smith() -> Source {
        Source {
            tag: "smith20".into(),
            kind: SourceKind::Book,
            authors: vec![Name::person("Smith", "Jane")],
            title: "Writing".into(),
            year: "2020".into(),
            publisher: "Penguin".into(),
            ..Source::default()
        }
    }

    fn doc_with_text(text: &str) -> Document {
        crate::text::from_plain_text(text)
    }

    fn cite(doc: &mut Document, offset: usize, tag: &str) -> u32 {
        let chp = doc.main.paras[0].chp_at(0);
        doc.insert_citation(
            Position::new(0, offset),
            chp,
            Citation {
                entries: vec![CitationEntry::new(tag)],
            },
        )
        .unwrap()
    }

    #[test]
    fn sources_are_added_replaced_and_removed() {
        let mut d = Document::new();
        assert_eq!(
            d.add_source(Source::new("", SourceKind::Book)),
            Err(SourceError::NoTag)
        );
        d.add_source(smith()).unwrap();
        assert_eq!(d.add_source(smith()), Err(SourceError::Duplicate));
        let mut other = smith();
        other.tag = "b".into();
        d.add_source(other).unwrap();
        // Renaming onto another tag is refused; to a free one it works.
        let mut renamed = smith();
        renamed.tag = "b".into();
        assert_eq!(
            d.replace_source("smith20", renamed),
            Err(SourceError::Duplicate)
        );
        let mut renamed = smith();
        renamed.tag = "smith2020".into();
        d.replace_source("smith20", renamed).unwrap();
        assert!(d.source("smith2020").is_some() && d.source("smith20").is_none());
        assert_eq!(d.replace_source("nope", smith()), Err(SourceError::Missing));
        assert!(d.remove_source("b"));
        assert!(!d.remove_source("b"));
    }

    #[test]
    fn source_limits() {
        let mut d = Document::new();
        for i in 0..limits::MAX_SOURCES {
            d.sources
                .push(Source::new(&format!("s{i}"), SourceKind::Misc));
        }
        assert_eq!(d.add_source(smith()), Err(SourceError::TooMany));
        let mut long = Source::new("x", SourceKind::Misc);
        long.title = "t".repeat(limits::MAX_SOURCE_FIELD + 50);
        long.authors = (0..limits::MAX_SOURCE_NAMES + 5)
            .map(|i| Name::person(&format!("A{i}"), "B"))
            .collect();
        d.sources.clear();
        d.add_source(long).unwrap();
        assert_eq!(d.sources[0].title.chars().count(), limits::MAX_SOURCE_FIELD);
        assert_eq!(d.sources[0].authors.len(), limits::MAX_SOURCE_NAMES);
    }

    #[test]
    fn reading_repairs_duplicate_and_empty_tags() {
        let mut d = Document::new();
        d.sources = vec![smith(), smith(), Source::new(" ", SourceKind::Misc)];
        d.keep_sources_in_bounds();
        assert_eq!(d.sources.len(), 1);
    }

    #[test]
    fn a_citation_shows_its_sources_text_and_follows_edits() {
        let mut d = doc_with_text("As shown ");
        d.add_source(smith()).unwrap();
        let id = cite(&mut d, 9, "smith20");
        assert!(d.main.paras[0].text.contains(chars::CITATION));
        assert_eq!(d.citation_labels()[&id], "(Smith, 2020)");
        // Editing the source changes the citation with nothing else done.
        let mut s = smith();
        s.year = "2021".into();
        d.replace_source("smith20", s).unwrap();
        assert_eq!(d.citation_labels()[&id], "(Smith, 2021)");
        // Renaming the tag keeps the citation attached.
        let mut s = smith();
        s.tag = "new".into();
        d.replace_source("smith20", s).unwrap();
        assert_eq!(d.citation_labels()[&id], "(Smith, 2020)");
        // A removed source shows its tag and a question mark.
        d.remove_source("new");
        assert_eq!(d.citation_labels()[&id], "(new?)");
    }

    #[test]
    fn citation_ids_are_fresh_and_unused_ones_are_forgotten() {
        let mut d = doc_with_text("A B");
        d.add_source(smith()).unwrap();
        let a = cite(&mut d, 1, "smith20");
        let end = d.main.paras[0].len();
        let b = cite(&mut d, end, "smith20");
        assert_ne!(a, b);
        assert_eq!(d.citation_ids(), vec![a, b]);
        assert!(d.is_cited("smith20"));
        // Deleting the first mark leaves its entry until it is cleaned up.
        d.delete(
            Main,
            Position::new(0, 1),
            Position::new(0, 1 + chars::CITATION.len_utf8()),
        );
        assert_eq!(d.citation_ids(), vec![b]);
        d.forget_unused_citations();
        assert!(d.citation(a).is_none() && d.citation(b).is_some());
    }

    #[test]
    fn a_citation_naming_nothing_is_refused() {
        let mut d = doc_with_text("A");
        let chp = d.main.paras[0].chp_at(0);
        assert!(
            d.insert_citation(Position::new(0, 1), chp, Citation::default())
                .is_none()
        );
    }

    #[test]
    fn the_bibliography_lists_cited_sources_sorted_and_remakes_in_place() {
        let mut d = doc_with_text("Body text");
        d.add_source(smith()).unwrap();
        let mut adams = smith();
        adams.tag = "adams".into();
        adams.authors = vec![Name::person("Adams", "Rae")];
        adams.title = "Reading".into();
        d.add_source(adams).unwrap();
        let mut unused = smith();
        unused.tag = "unused".into();
        unused.authors = vec![Name::person("Zed", "Al")];
        d.add_source(unused).unwrap();
        cite(&mut d, 4, "smith20");
        let end = d.main.paras[0].len();
        cite(&mut d, end, "adams");

        d.make_bibliography(BibliographyOptions::default());
        let texts: Vec<String> = d.main.paras.iter().map(|p| p.text.clone()).collect();
        let joined = texts.join("|");
        assert!(!joined.contains("References"));
        let adams_at = joined.find("Adams, R.").unwrap();
        let smith_at = joined.find("Smith, J.").unwrap();
        assert!(adams_at < smith_at, "sorted by author");
        assert!(!joined.contains("Zed"), "only cited sources");
        let entry = d.styles.find("bibliography").unwrap();
        let hanging = d.main.paras.iter().find(|p| p.pap.style == entry).unwrap();
        assert!(hanging.pap.first < 0 && hanging.pap.left > 0);

        // An empty paragraph follows it, to write on in; what is typed there
        // is kept when the bibliography is made again.
        let n = d.main.paras.len();
        assert!(d.main.paras[n - 1].is_empty());
        d.insert_text(
            Main,
            Position::new(n - 1, 0),
            "After",
            d.main.paras[n - 1].chp_at(0),
        );
        let before = d.main.paras.len();
        let mut s = smith();
        s.year = "1999".into();
        d.replace_source("smith20", s).unwrap();
        assert!(d.update_bibliography().is_some());
        assert_eq!(d.main.paras.len(), before);
        let all: String = d
            .main
            .paras
            .iter()
            .map(|p| p.text.clone())
            .collect::<Vec<_>>()
            .join("|");
        assert!(all.contains("(1999)"));
        assert!(all.contains("After"));
        assert!(!all.contains("References"));
    }

    #[test]
    fn bibliography_updates_only_marked_entries_even_with_matching_styles_around_it() {
        let mut d = doc_with_text("References");
        d.add_source(smith()).unwrap();
        let options = BibliographyOptions {
            title: "References".into(),
            cited_only: false,
        };
        assert_eq!(d.make_bibliography(options), 1);
        let entry_style = d.main.paras[1].pap.style;
        let after = d.main.paras.last_mut().unwrap();
        after.pap.style = entry_style;
        after.insert(0, "Text after the field", after.mark_chp);
        let after = after.clone();
        let before = d.main.paras[0].clone();
        assert_eq!(d.update_bibliography(), Some(1));
        assert_eq!(d.main.paras[0], before);
        assert_eq!(d.main.paras[2], after);
        assert_eq!(d.existing_bibliography(), Some(1..2));
    }

    #[test]
    fn a_legacy_bibliography_with_ambiguous_boundaries_is_left_alone() {
        let mut d = doc_with_text("Heading");
        d.make_bibliography(BibliographyOptions::default());
        d.main.paras[1].bibliography_entry = false;
        assert_eq!(d.existing_bibliography(), Some(1..2));
        d.main.paras[2].pap.style = d.main.paras[1].pap.style;
        let chp = d.main.paras[2].mark_chp;
        d.main.paras[2].insert(0, "Do not overwrite.", chp);
        let original = d.main.clone();
        assert_eq!(d.update_bibliography(), None);
        assert_eq!(d.main, original);
    }

    #[test]
    fn other_formats_get_the_citation_as_text() {
        let mut d = doc_with_text("As shown ");
        d.add_source(smith()).unwrap();
        cite(&mut d, 9, "smith20");
        let end = d.main.paras[0].len();
        d.insert_text(
            Main,
            Position::new(0, end),
            " here.",
            d.main.paras[0].chp_at(0),
        );
        let plain = d.with_citations_as_text();
        assert_eq!(plain.main.paras[0].text, "As shown (Smith, 2020) here.");
        assert!(!plain.has_citations());
        assert!(d.has_citations(), "the original keeps its marks");
    }

    #[test]
    fn update_with_no_bibliography_does_nothing() {
        let mut d = Document::new();
        assert!(d.update_bibliography().is_none());
    }

    #[test]
    fn an_empty_list_says_so() {
        let mut d = Document::new();
        d.make_bibliography(BibliographyOptions::default());
        let all: String = d
            .main
            .paras
            .iter()
            .map(|p| p.text.clone())
            .collect::<Vec<_>>()
            .join("|");
        assert!(all.contains("No sources found."));
    }

    #[test]
    fn years_get_letters_across_the_cited_set() {
        let mut d = doc_with_text("A B");
        let mut a = smith();
        a.tag = "a".into();
        a.title = "Alpha".into();
        let mut b = smith();
        b.tag = "b".into();
        b.title = "Beta".into();
        d.add_source(a).unwrap();
        d.add_source(b).unwrap();
        let ia = cite(&mut d, 1, "a");
        let end = d.main.paras[0].len();
        let ib = cite(&mut d, end, "b");
        let labels = d.citation_labels();
        assert_eq!(labels[&ia], "(Smith, 2020a)");
        assert_eq!(labels[&ib], "(Smith, 2020b)");
    }

    #[test]
    fn names_read_and_write_back() {
        let names =
            parse_names("Smith, Jane Ann; Lee, Bo; World Health Organization; {Smith, Jones & Co}");
        assert_eq!(
            names,
            vec![
                Name::Person {
                    last: "Smith".into(),
                    first: "Jane".into(),
                    middle: "Ann".into()
                },
                Name::person("Lee", "Bo"),
                Name::Org("World Health Organization".into()),
                Name::Org("Smith, Jones & Co".into()),
            ]
        );
        assert_eq!(
            format_names(&names),
            "Smith, Jane Ann; Lee, Bo; World Health Organization; {Smith, Jones & Co}"
        );
        assert_eq!(parse_names(&format_names(&names)), names);
        assert!(parse_names("  ;; ").is_empty());
    }

    #[test]
    fn a_citation_is_found_beside_the_caret_or_when_selected() {
        let mut d = doc_with_text("A B");
        d.add_source(smith()).unwrap();
        let id = cite(&mut d, 1, "smith20");
        let w = chars::CITATION.len_utf8();
        let (a, b) = (Position::new(0, 1), Position::new(0, 1 + w));
        assert_eq!(d.citation_in(a, a), Some((id, a)));
        assert_eq!(d.citation_in(b, b), Some((id, a)));
        assert_eq!(d.citation_in(a, b), Some((id, a)));
        // Two characters selected, or the caret elsewhere: none.
        assert_eq!(d.citation_in(a, Position::new(0, 2 + w)), None);
        assert_eq!(
            d.citation_in(Position::new(0, 0), Position::new(0, 0)),
            None
        );
    }

    #[test]
    fn source_and_citation_changes_undo_and_redo() {
        let mut d = doc_with_text("A ");
        let sel = crate::story::Selection::default();
        d.begin("Add Source", sel);
        d.add_source(smith()).unwrap();
        d.commit(sel);
        assert_eq!(d.sources.len(), 1);

        let id = {
            d.begin("Citation", sel);
            let chp = d.main.paras[0].chp_at(0);
            let id = d
                .insert_citation(
                    Position::new(0, 2),
                    chp,
                    Citation {
                        entries: vec![CitationEntry::new("smith20")],
                    },
                )
                .unwrap();
            d.commit(sel);
            id
        };
        // Editing the source and renaming its tag is one step.
        d.begin("Edit Source", sel);
        let mut s = smith();
        s.tag = "smith2020".into();
        s.year = "2021".into();
        d.replace_source("smith20", s).unwrap();
        d.commit(sel);
        assert_eq!(d.citation_labels()[&id], "(Smith, 2021)");
        assert_eq!(d.citation(id).unwrap().entries[0].tag, "smith2020");

        d.undo();
        assert_eq!(d.sources[0].tag, "smith20");
        assert_eq!(d.citation(id).unwrap().entries[0].tag, "smith20");
        assert_eq!(d.citation_labels()[&id], "(Smith, 2020)");
        d.redo();
        assert_eq!(d.citation_labels()[&id], "(Smith, 2021)");
        d.undo();

        // Editing a citation's pages, and deleting the source.
        d.begin("Edit Citation", sel);
        let mut c = d.citation(id).unwrap().clone();
        c.entries[0].pages = "9".into();
        assert!(d.set_citation(id, c));
        d.commit(sel);
        assert_eq!(d.citation_labels()[&id], "(Smith, 2020, p. 9)");
        d.undo();
        assert_eq!(d.citation_labels()[&id], "(Smith, 2020)");

        d.begin("Delete Source", sel);
        assert!(d.remove_source("smith20"));
        d.commit(sel);
        assert!(d.sources.is_empty());
        d.undo();
        assert_eq!(d.sources.len(), 1);

        // Undoing the citation takes its mark and its entry away.
        d.undo();
        d.undo();
        assert!(!d.has_citations());
        assert!(d.citation(id).is_none());
        // The first Undo took the citation, the second the source.
        assert!(d.sources.is_empty());
        d.redo();
        d.redo();
        assert!(d.has_citations() && d.citation(id).is_some());
        assert_eq!(d.sources.len(), 1);
    }

    #[test]
    fn making_a_bibliography_undoes_with_its_options() {
        let mut d = doc_with_text("Body");
        d.add_source(smith()).unwrap();
        let sel = crate::story::Selection::default();
        let n = d.main.paras.len();
        d.begin("Bibliography", sel);
        d.make_bibliography(BibliographyOptions {
            title: "Works".into(),
            cited_only: false,
        });
        d.commit(sel);
        assert!(d.props.bibliography.is_some());
        assert!(d.main.paras.len() > n);
        d.undo();
        assert!(d.props.bibliography.is_none());
        assert_eq!(d.main.paras.len(), n);
    }

    #[test]
    fn a_suffix_before_the_given_names_is_not_a_given_name() {
        assert_eq!(
            parse_names("Doe, Jr, John Paul"),
            vec![Name::Person {
                last: "Doe".into(),
                first: "John".into(),
                middle: "Paul".into(),
            }]
        );
    }

    #[test]
    fn dois_are_read_however_they_are_written() {
        for written in [
            "10.1000/xyz",
            " https://doi.org/10.1000/xyz",
            "HTTP://DX.DOI.ORG/10.1000/xyz",
            "doi: 10.1000/xyz",
        ] {
            assert_eq!(bare_doi(written), "10.1000/xyz", "{written}");
            assert_eq!(doi_link(written), "https://doi.org/10.1000/xyz");
        }
        assert_eq!(
            doi_link("https://example.org/paper"),
            "https://example.org/paper"
        );
        assert_eq!(doi_link("  "), "");
        assert_eq!(bare_doi("é"), "é");
    }

    #[test]
    fn imported_tags_lose_what_a_citation_field_cannot_hold() {
        assert!(is_valid_tag("smith2020") && !is_valid_tag("a b") && !is_valid_tag(""));
        let mut d = Document::new();
        let mut s = smith();
        s.tag = " Smith 2020\"x\\y ".into();
        d.begin("Import", crate::story::Selection::default());
        d.import_sources(vec![s]);
        d.commit(crate::story::Selection::default());
        assert_eq!(d.sources[0].tag, "Smith_2020_x_y");
    }

    #[test]
    fn imported_sources_are_added_renamed_or_skipped() {
        let mut d = Document::new();
        d.add_source(smith()).unwrap();
        let mut other = smith();
        other.title = "Another book".into();
        let mut bare = smith();
        bare.tag.clear();
        bare.authors = vec![Name::person("Zed", "Al")];
        bare.year = "1999".into();
        let list = vec![
            smith(), // the same work
            Source {
                tag: "smith20".into(),
                ..other
            }, // a tag taken by another
            bare,    // no tag
            Source {
                tag: String::new(),
                ..smith()
            }, // same work, no tag
        ];
        let o = d.import_sources(list);
        assert_eq!(
            o,
            ImportOutcome {
                added: 2,
                duplicates: 2,
                renamed: 1,
                refused: 0
            }
        );
        assert!(d.source("smith20a").is_some(), "renamed");
        assert!(d.source("zed1999").is_some(), "tag made");
        assert_eq!(d.sources.len(), 3);
        // Undo takes them all back.
        let mut d = Document::new();
        let sel = crate::story::Selection::default();
        d.begin("Import Sources", sel);
        d.import_sources(vec![smith(), Source::new("b", SourceKind::Misc)]);
        d.commit(sel);
        assert_eq!(d.sources.len(), 2);
        d.undo();
        assert!(d.sources.is_empty());
    }

    #[test]
    fn tags_are_suggested_from_the_author_and_year() {
        let mut d = Document::new();
        let mut s = smith();
        s.tag.clear();
        assert_eq!(d.suggest_tag(&s), "smith2020");
        d.add_source(smith()).unwrap();
        d.add_source(Source::new("smith2020", SourceKind::Misc))
            .unwrap();
        assert_eq!(d.suggest_tag(&s), "smith2020a");
        let titled = Source {
            title: "The Craft & Art".into(),
            ..Source::default()
        };
        assert_eq!(d.suggest_tag(&titled), "thecraftart");
    }

    #[test]
    fn a_citation_becomes_the_text_it_shows_and_it_undoes() {
        let mut d = doc_with_text("A B");
        d.add_source(smith()).unwrap();
        let first = cite(&mut d, 1, "smith20");
        let end = d.main.paras[0].len();
        cite(&mut d, end, "smith20");
        assert_eq!(d.citation_ids().len(), 2);
        let sel = crate::story::Selection::default();
        d.commit(sel);
        d.begin("Convert", sel);
        let after = d.citation_to_text(Position::new(0, 1)).unwrap();
        d.commit(sel);
        assert_eq!(
            d.main.paras[0].text,
            format!("A(Smith, 2020) B{}", chars::CITATION)
        );
        assert_eq!(after, Position::new(0, 1 + "(Smith, 2020)".len()));
        assert_eq!(d.citation_ids().len(), 1);
        assert!(d.citation(first).is_some(), "kept for Undo");
        // The text is ordinary: it has no citation in its format.
        assert_eq!(d.main.paras[0].chp_of_char(1).object, 0);
        d.undo();
        assert_eq!(d.citation_ids().len(), 2);
        // Where there is no mark nothing happens.
        assert!(d.citation_to_text(Position::new(0, 0)).is_none());
    }

    #[test]
    fn all_citations_become_text_as_they_showed_before() {
        let mut d = doc_with_text("A B");
        d.props.citation_style = crate::bibstyle::BibStyle::Ieee;
        let mut other = smith();
        other.tag = "lee".into();
        d.add_source(smith()).unwrap();
        d.add_source(other).unwrap();
        // Cited in the order lee, smith: [1], [2].
        cite(&mut d, 1, "lee");
        let end = d.main.paras[0].len();
        cite(&mut d, end, "smith20");
        let sel = crate::story::Selection::default();
        d.commit(sel);
        d.begin("Convert", sel);
        assert_eq!(d.all_citations_to_text(), 2);
        d.commit(sel);
        assert_eq!(d.main.paras[0].text, "A[1] B[2]");
        assert!(!d.has_citations());
        d.undo();
        assert_eq!(d.citation_ids().len(), 2);
        assert_eq!(d.all_citations_to_text(), 2);
    }
}
