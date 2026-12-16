//! Citation styles: what a citation and a bibliography entry say. Each
//! style is written by hand in Rust: APA 7 here, and MLA 9, Chicago
//! author-date and IEEE in their own files.
//!
//! Titles keep the capitals the person typed: no style here changes case.
//! Page ranges get an en dash (written as an escape below) where the
//! source has a hyphen between numbers, as the styles ask.

use std::collections::HashMap;

use crate::sources::{CitationEntry, Name, Source, SourceKind};

const EN_DASH: char = '\u{2013}';

/// The citation and bibliography style a document uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BibStyle {
    #[default]
    Apa,
    Mla,
    Chicago,
    Ieee,
}

impl BibStyle {
    pub const ALL: [BibStyle; 4] = [
        BibStyle::Apa,
        BibStyle::Mla,
        BibStyle::Chicago,
        BibStyle::Ieee,
    ];

    pub fn name(self) -> &'static str {
        match self {
            BibStyle::Apa => "APA 7",
            BibStyle::Mla => "MLA 9",
            BibStyle::Chicago => "Chicago (Author-Date)",
            BibStyle::Ieee => "IEEE",
        }
    }

    /// A short name for files that keep the style by name.
    pub fn key(self) -> &'static str {
        match self {
            BibStyle::Apa => "apa",
            BibStyle::Mla => "mla",
            BibStyle::Chicago => "chicago",
            BibStyle::Ieee => "ieee",
        }
    }

    pub fn from_key(key: &str) -> Option<BibStyle> {
        Self::ALL
            .into_iter()
            .find(|s| s.key() == key.trim().to_ascii_lowercase())
    }

    /// The number .qwp files keep it as.
    pub fn code(self) -> u8 {
        Self::ALL.iter().position(|&s| s == self).unwrap_or(0) as u8
    }

    /// An unknown number (a style a newer Quill added) is APA.
    pub fn from_code(n: u64) -> BibStyle {
        Self::ALL.get(n as usize).copied().unwrap_or_default()
    }
}

/// A piece of a bibliography entry: text, in italics or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub italic: bool,
}

impl Piece {
    pub fn plain(text: &str) -> Piece {
        Piece {
            text: text.into(),
            italic: false,
        }
    }

    pub fn italic(text: &str) -> Piece {
        Piece {
            text: text.into(),
            italic: true,
        }
    }
}

/// What a style needs to know about the whole document.
#[derive(Clone, Debug, Default)]
pub struct Context {
    /// The letter after the year (2020a, 2020b) for sources by the same
    /// authors in the same year, by tag.
    pub marks: HashMap<String, char>,
    /// Tags in the order of the bibliography: the sources the text cites, in
    /// the order it first does, then the rest. Numbered styles number by it.
    pub order: Vec<String>,
}

/// The key bibliography entries sort by.
pub fn sort_key(style: BibStyle, order: &[String], s: &Source) -> (String, String, String) {
    match style {
        BibStyle::Apa => apa_sort_key(s),
        BibStyle::Mla => crate::bibstyle_mla::sort_key(s),
        BibStyle::Chicago => crate::bibstyle_chicago::sort_key(s),
        BibStyle::Ieee => crate::bibstyle_ieee::sort_key(order, s),
    }
}

/// The letter each source in `scope` gets after its year where it shares
/// authors and year with another, in title order.
pub fn year_marks(scope: &[&Source]) -> HashMap<String, char> {
    let mut groups: HashMap<(String, String), Vec<&Source>> = HashMap::new();
    for s in scope {
        let who = author_key(s);
        if who.is_empty() {
            continue;
        }
        groups
            .entry((who, source_year(s).to_string()))
            .or_default()
            .push(s);
    }
    let mut out = HashMap::new();
    for (_, mut group) in groups {
        if group.len() < 2 {
            continue;
        }
        group.sort_by_cached_key(|s| (title_key(&s.title), s.tag.clone()));
        for (s, letter) in group.into_iter().zip('a'..='z') {
            out.insert(s.tag.clone(), letter);
        }
    }
    out
}

/// What a citation shows, from its entries and the sources they name.
pub fn citation_text(
    style: BibStyle,
    ctx: &Context,
    entries: &[(&CitationEntry, Option<&Source>)],
) -> String {
    match style {
        BibStyle::Apa => apa_citation(ctx, entries),
        BibStyle::Mla => crate::bibstyle_mla::citation(entries),
        BibStyle::Chicago => crate::bibstyle_chicago::citation(ctx, entries),
        BibStyle::Ieee => crate::bibstyle_ieee::citation(ctx, entries),
    }
}

/// A bibliography entry for `s`.
pub fn bibliography_entry(style: BibStyle, ctx: &Context, s: &Source) -> Vec<Piece> {
    match style {
        BibStyle::Apa => apa_entry(ctx, s),
        BibStyle::Mla => crate::bibstyle_mla::entry(ctx, s),
        BibStyle::Chicago => crate::bibstyle_chicago::entry(ctx, s),
        BibStyle::Ieee => crate::bibstyle_ieee::entry(ctx, s),
    }
}

// ---- shared helpers ----

pub(crate) fn author_key(s: &Source) -> String {
    s.authors
        .iter()
        .map(|n| match n {
            Name::Person {
                last,
                first,
                middle,
            } => format!("{last}\t{first}\t{middle}"),
            Name::Org(o) => o.clone(),
        })
        .collect::<Vec<_>>()
        .join("\n")
        .to_lowercase()
}

/// A title as sorting sees it: lower case, no leading article.
pub(crate) fn title_key(t: &str) -> String {
    let t = t.trim().to_lowercase();
    for a in ["a ", "an ", "the "] {
        if let Some(rest) = t.strip_prefix(a) {
            return rest.trim_start().to_string();
        }
    }
    t
}

pub(crate) fn ends_with_stop(s: &str) -> bool {
    s.trim_end().ends_with(['.', '?', '!'])
}

/// `s` with a full stop unless it ends in one already.
pub(crate) fn stop(s: &str) -> String {
    let s = s.trim();
    if s.is_empty() || ends_with_stop(s) {
        s.to_string()
    } else {
        format!("{s}.")
    }
}

/// "12-15" as "12<en dash>15": a hyphen between two numbers is a range.
pub(crate) fn page_range(p: &str) -> String {
    let chars: Vec<char> = p.trim().chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let between = i > 0
            && i + 1 < chars.len()
            && chars[i - 1].is_alphanumeric()
            && chars[i + 1].is_alphanumeric();
        out.push(if c == '-' && between { EN_DASH } else { c });
    }
    out
}

/// Which way a style shortens the second number of a page range.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Shorten {
    /// The Chicago Manual's rule (9.64): in full under 100 or from a
    /// multiple of 100 (96-117, 100-104); only the changed digits from 101
    /// to 109 of a hundred (101-8, 1103-4); two digits or more from 110 to
    /// 199 (321-28, 1496-500).
    Chicago,
    /// MLA's: in full under 100, else the last two digits or more if more
    /// change (395-401, 2042-45).
    Mla,
}

/// `page_range`, with the second number of each range shortened as the
/// style asks. A range that is not two plain numbers, the first smaller,
/// with as many digits, stays in full.
pub(crate) fn short_page_range(p: &str, rule: Shorten) -> String {
    page_range(p)
        .split(", ")
        .map(|part| match part.split_once(EN_DASH) {
            Some((a, b)) => format!("{a}{EN_DASH}{}", shorten(a, b, rule)),
            None => part.to_string(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn shorten(a: &str, b: &str, rule: Shorten) -> String {
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|c| c.is_ascii_digit());
    if !digits(a) || !digits(b) || a.len() != b.len() {
        return b.to_string();
    }
    let (Ok(first), Ok(second)) = (a.parse::<u64>(), b.parse::<u64>()) else {
        return b.to_string();
    };
    if second <= first || first < 100 || (rule == Shorten::Chicago && first % 100 == 0) {
        return b.to_string();
    }
    let same = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    let keep = if rule == Shorten::Chicago && first % 100 < 10 {
        1
    } else {
        2
    };
    b[same.min(b.len() - keep)..].to_string()
}

/// "p. 5" or "pp. 5-10" for a citation.
fn page_label(p: &str) -> String {
    let p = page_range(p);
    if p.contains([EN_DASH, ',', '-']) {
        format!("pp. {p}")
    } else {
        format!("p. {p}")
    }
}

/// A builder for an entry's pieces: plain text runs together, italic text
/// is its own piece.
#[derive(Default)]
pub(crate) struct Rich(pub Vec<Piece>);

impl Rich {
    pub fn t(&mut self, text: &str) {
        match self.0.last_mut() {
            Some(last) if !last.italic => last.text.push_str(text),
            _ => self.0.push(Piece::plain(text)),
        }
    }

    pub fn i(&mut self, text: &str) {
        self.0.push(Piece::italic(text));
    }

    pub fn finish(mut self) -> Vec<Piece> {
        self.0.retain(|p| !p.text.is_empty());
        self.0
    }
}

/// "Jane Ann Smith", or the organization's name.
pub(crate) fn plain_first_last(n: &Name) -> String {
    match n {
        Name::Person {
            last,
            first,
            middle,
        } => [first.as_str(), middle.as_str(), last.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" "),
        Name::Org(o) => o.clone(),
    }
}

/// "Smith, Jane Ann", or the organization's name.
pub(crate) fn plain_last_first(n: &Name) -> String {
    match n {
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
            if rest.is_empty() {
                last.clone()
            } else {
                format!("{last}, {rest}")
            }
        }
        Name::Org(o) => o.clone(),
    }
}

/// `s` in curly double quotation marks.
pub(crate) fn curly(s: &str) -> String {
    format!("\u{201C}{s}\u{201D}")
}

/// The DOI as an address, or the address, with its "https://" left off
/// when `strip_scheme` (a DOI keeps its).
pub(crate) fn link_text(s: &Source, strip_scheme: bool) -> String {
    let doi = crate::sources::doi_link(&s.doi);
    if !doi.is_empty() {
        return doi;
    }
    let url = s.url.trim();
    if strip_scheme {
        url.trim_start_matches("https://")
            .trim_start_matches("http://")
            .to_string()
    } else {
        url.to_string()
    }
}

// ---- APA 7 ----

fn apa_sort_key(s: &Source) -> (String, String, String) {
    let who = if s.authors.is_empty() {
        title_key(&s.title)
    } else {
        author_key(s).replace('\t', " ")
    };
    (who, s.year.trim().to_lowercase(), title_key(&s.title))
}

/// "J. A." from "Jane Ann"; a hyphenated name gives "J.-P.".
pub(crate) fn initials(first: &str, middle: &str) -> String {
    first
        .split_whitespace()
        .chain(middle.split_whitespace())
        .map(|word| {
            word.split('-')
                .filter_map(|part| part.chars().next())
                .map(|c| format!("{}.", c.to_uppercase()))
                .collect::<Vec<_>>()
                .join("-")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// "Smith, J. A." or the organization's name.
fn apa_author(n: &Name) -> String {
    match n {
        Name::Person {
            last,
            first,
            middle,
        } => {
            let i = initials(first, middle);
            if i.is_empty() {
                last.clone()
            } else {
                format!("{last}, {i}")
            }
        }
        Name::Org(o) => o.clone(),
    }
}

/// The author list of a reference: up to twenty names, the last after an
/// ampersand; past twenty, the first nineteen, an ellipsis and the last.
fn apa_authors(list: &[Name]) -> String {
    let names: Vec<String> = list.iter().map(apa_author).collect();
    match names.len() {
        0 => String::new(),
        1 => names[0].clone(),
        2 => format!("{}, & {}", names[0], names[1]),
        n if n <= 20 => format!("{}, & {}", names[..n - 1].join(", "), names[n - 1]),
        n => format!("{}, . . . {}", names[..19].join(", "), names[n - 1]),
    }
}

/// "J. Smith & B. Jones (Eds.)": editors in the order initials first.
fn apa_editors(list: &[Name]) -> String {
    let names: Vec<String> = list
        .iter()
        .map(|n| match n {
            Name::Person {
                last,
                first,
                middle,
            } => {
                let i = initials(first, middle);
                if i.is_empty() {
                    last.clone()
                } else {
                    format!("{i} {last}")
                }
            }
            Name::Org(o) => o.clone(),
        })
        .collect();
    let joined = match names.len() {
        0 => return String::new(),
        1 => names[0].clone(),
        2 => format!("{} & {}", names[0], names[1]),
        n => format!("{}, & {}", names[..n - 1].join(", "), names[n - 1]),
    };
    format!(
        "{joined} ({})",
        if names.len() == 1 { "Ed." } else { "Eds." }
    )
}

/// The authors as an in-text citation gives them: one family name, two
/// joined by an ampersand, or the first and "et al.".
fn apa_cite_authors(list: &[Name]) -> String {
    match list {
        [] => String::new(),
        [a] => a.family().to_string(),
        [a, b] => format!("{} & {}", a.family(), b.family()),
        [a, ..] => format!("{} et al.", a.family()),
    }
}

/// The year with its letter, or "n.d.".
fn source_year(s: &Source) -> &str {
    match s.year.trim() {
        "" => "n.d.",
        year => year,
    }
}

pub(crate) fn marked_year(ctx: &Context, s: &Source) -> String {
    let y = source_year(s);
    match ctx.marks.get(&s.tag) {
        Some(m) if y == "n.d." => format!("{y}-{m}"),
        Some(m) => format!("{y}{m}"),
        None => y.to_string(),
    }
}

/// The title a citation uses where there is no author: its first words,
/// in quotation marks unless it is a whole work.
pub(crate) fn short_title(s: &Source) -> String {
    let words: Vec<&str> = s.title.split_whitespace().collect();
    let mut t = words.iter().take(4).copied().collect::<Vec<_>>().join(" ");
    t = t.trim_end_matches([',', ';', ':', '.']).to_string();
    if t.is_empty() {
        return t;
    }
    match s.kind {
        SourceKind::Book | SourceKind::Report | SourceKind::Misc | SourceKind::Conference => t,
        _ => format!("\u{201C}{t}\u{201D}"),
    }
}

fn apa_citation(ctx: &Context, entries: &[(&CitationEntry, Option<&Source>)]) -> String {
    if entries.is_empty() {
        return "(?)".into();
    }
    // Each entry as (author part, year part, the rest).
    struct Part {
        author: String,
        year: String,
        extra: String,
        lead: String,
        sort: (String, String),
    }
    let mut parts: Vec<Part> = Vec::new();
    for (e, src) in entries {
        let Some(s) = src else {
            parts.push(Part {
                author: format!("{}?", e.tag),
                year: String::new(),
                extra: String::new(),
                lead: String::new(),
                sort: (e.tag.to_lowercase(), String::new()),
            });
            continue;
        };
        let author = if e.no_author {
            String::new()
        } else if s.authors.is_empty() {
            short_title(s)
        } else {
            apa_cite_authors(&s.authors)
        };
        let year = if e.no_year {
            String::new()
        } else {
            marked_year(ctx, s)
        };
        let mut extra = String::new();
        if !e.pages.trim().is_empty() {
            extra = page_label(&e.pages);
        }
        let suffix = e.suffix.trim();
        if !suffix.is_empty() {
            let glue = if suffix.starts_with([',', ';', '.']) {
                ""
            } else {
                ", "
            };
            extra = if extra.is_empty() {
                suffix.trim_start_matches([',', ' ']).to_string()
            } else {
                format!("{extra}{glue}{suffix}")
            };
        }
        let lead = e.prefix.trim().to_string();
        let sort = (
            if s.authors.is_empty() {
                title_key(&s.title)
            } else {
                author_key(s)
            },
            s.year.trim().to_string(),
        );
        parts.push(Part {
            author,
            year,
            extra,
            lead,
            sort,
        });
    }
    parts.sort_by(|a, b| a.sort.cmp(&b.sort));
    // Works by the same authors run together: "Smith, 2018, 2020".
    let mut shown: Vec<String> = Vec::new();
    let mut i = 0;
    while i < parts.len() {
        let mut j = i + 1;
        while j < parts.len()
            && !parts[i].author.is_empty()
            && parts[j].author == parts[i].author
            && parts[j].lead.is_empty()
            && parts[i].extra.is_empty()
        {
            j += 1;
        }
        let years: Vec<String> = parts[i..j]
            .iter()
            .filter(|p| !p.year.is_empty())
            .map(|p| {
                if p.extra.is_empty() {
                    p.year.clone()
                } else {
                    format!("{}, {}", p.year, p.extra)
                }
            })
            .collect();
        let mut piece = Vec::new();
        if !parts[i].author.is_empty() {
            piece.push(parts[i].author.clone());
        }
        if j - i == 1 {
            if !parts[i].year.is_empty() {
                piece.push(parts[i].year.clone());
            }
            if !parts[i].extra.is_empty() {
                piece.push(parts[i].extra.clone());
            }
        } else {
            piece.push(years.join(", "));
        }
        let mut text = piece.join(", ");
        if !parts[i].lead.is_empty() {
            text = format!("{} {text}", parts[i].lead);
        }
        shown.push(text);
        i = j;
    }
    format!("({})", shown.join("; "))
}

/// "2nd ed." from "2", "2nd" or "2nd ed.".
/// "Report No. 12" for a report with a number (kept in the issue field,
/// where BibTeX's number goes).
fn report_number(s: &Source) -> String {
    let n = s.issue.trim();
    if s.kind == SourceKind::Report && !n.is_empty() {
        format!("Report No. {n}")
    } else {
        String::new()
    }
}

pub(crate) fn edition_text(e: &str) -> String {
    let e = e.trim();
    if e.is_empty() {
        return String::new();
    }
    if let Ok(n) = e.parse::<u32>() {
        let suffix = match (n % 100, n % 10) {
            (11..=13, _) => "th",
            (_, 1) => "st",
            (_, 2) => "nd",
            (_, 3) => "rd",
            _ => "th",
        };
        return format!("{n}{suffix} ed.");
    }
    if e.to_lowercase().ends_with("ed.") || e.to_lowercase().ends_with("ed") {
        e.to_string()
    } else {
        format!("{e} ed.")
    }
}

/// The date in a reference: "(2020)" or "(2020, March 5)".
fn apa_date(ctx: &Context, s: &Source) -> String {
    let mut d = marked_year(ctx, s);
    let dated = matches!(
        s.kind,
        SourceKind::Website | SourceKind::Conference | SourceKind::Misc
    );
    if dated && !s.month.trim().is_empty() {
        d = format!("{d}, {}", s.month.trim());
        if !s.day.trim().is_empty() {
            d = format!("{d} {}", s.day.trim());
        }
    }
    format!("({d}).")
}

/// Sentences laid end to end with a space between: each one is pieces that
/// already end the way it should.
#[derive(Default)]
struct Entry {
    pieces: Vec<Piece>,
}

impl Entry {
    fn space(&mut self) {
        if !self.pieces.is_empty() {
            self.pieces.push(Piece::plain(" "));
        }
    }

    fn plain(&mut self, t: &str) {
        if !t.is_empty() {
            self.space();
            self.pieces.push(Piece::plain(t));
        }
    }

    fn italic(&mut self, t: &str) {
        if !t.is_empty() {
            self.space();
            self.pieces.push(Piece::italic(t));
        }
    }

    /// More text straight after the last piece, no space.
    fn join(&mut self, p: Piece) {
        self.pieces.push(p);
    }

    /// End the entry's last sentence with a full stop.
    fn close(&mut self) {
        let Some(last) = self.pieces.last_mut() else {
            return;
        };
        if ends_with_stop(&last.text) {
            return;
        }
        // The stop after an italic title is not itself italic.
        if last.italic {
            self.pieces.push(Piece::plain("."));
        } else {
            last.text.push('.');
        }
    }
}

fn apa_entry(ctx: &Context, s: &Source) -> Vec<Piece> {
    let mut e = Entry::default();
    // With no author the title takes its place before the date.
    let whole_work = matches!(
        s.kind,
        SourceKind::Book | SourceKind::Report | SourceKind::Misc | SourceKind::Website
    );
    let title = s.title.trim();
    let by = if s.authors.is_empty() && s.kind == SourceKind::BookChapter {
        apa_editors(&s.editors)
    } else {
        apa_authors(&s.authors)
    };
    let mut title_done = false;
    if !by.is_empty() {
        e.plain(&stop(&by));
    } else if !title.is_empty() {
        if whole_work {
            e.italic(title);
            e.close();
        } else {
            e.plain(&stop(title));
        }
        title_done = true;
    }
    e.plain(&apa_date(ctx, s));
    let edition = edition_text(&s.edition);
    match s.kind {
        SourceKind::Book | SourceKind::Report | SourceKind::Misc => {
            if !title_done && !title.is_empty() {
                e.italic(title);
                let number = report_number(s);
                let notes: Vec<&str> = [edition.as_str(), number.as_str()]
                    .into_iter()
                    .filter(|n| !n.is_empty())
                    .collect();
                if !notes.is_empty() {
                    e.join(Piece::plain(&format!(" ({})", notes.join(", "))));
                }
                e.close();
            }
            let publisher = s.publisher.trim();
            if !publisher.is_empty() && publisher != by {
                e.plain(&stop(publisher));
            }
        }
        SourceKind::JournalArticle => {
            if !title_done && !title.is_empty() {
                e.plain(&stop(title));
            }
            let journal = s.container.trim();
            if !journal.is_empty() {
                e.italic(journal);
                let (volume, issue) = (s.volume.trim(), s.issue.trim());
                if !volume.is_empty() {
                    e.join(Piece::plain(", "));
                    e.join(Piece::italic(volume));
                }
                if !issue.is_empty() {
                    e.join(Piece::plain(&format!("({issue})")));
                }
                if !s.pages.trim().is_empty() {
                    e.join(Piece::plain(&format!(", {}", page_range(&s.pages))));
                }
                e.close();
            }
        }
        SourceKind::BookChapter | SourceKind::Conference => {
            if !title_done && !title.is_empty() {
                e.plain(&stop(title));
            }
            let book = s.container.trim();
            let editors = if s.kind == SourceKind::BookChapter && !s.authors.is_empty() {
                apa_editors(&s.editors)
            } else {
                String::new()
            };
            if !book.is_empty() {
                e.plain("In");
                if !editors.is_empty() {
                    e.plain(&format!("{editors},"));
                }
                e.italic(book);
                let mut tail = Vec::new();
                if !edition.is_empty() {
                    tail.push(edition.clone());
                }
                if !s.pages.trim().is_empty() {
                    tail.push(format!(
                        "{} {}",
                        if s.pages.contains([EN_DASH, ',', '-']) {
                            "pp."
                        } else {
                            "p."
                        },
                        page_range(&s.pages)
                    ));
                }
                if !tail.is_empty() {
                    e.join(Piece::plain(&format!(" ({})", tail.join(", "))));
                }
                e.close();
            }
            let publisher = s.publisher.trim();
            if !publisher.is_empty() {
                e.plain(&stop(publisher));
            }
        }
        SourceKind::Website => {
            if !title_done && !title.is_empty() {
                e.italic(title);
                e.close();
            }
            let site = s.container.trim();
            if !site.is_empty() && site != by.trim_end_matches('.') {
                e.plain(&stop(site));
            }
        }
    }
    let link = link_text(s, false);
    if !link.is_empty() {
        e.plain(&link);
    } else {
        e.close();
    }
    e.pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> Source {
        Source {
            tag: "smith20".into(),
            kind: SourceKind::Book,
            authors: vec![Name::person("Smith", "Jane Ann")],
            title: "The Craft of Writing".into(),
            year: "2020".into(),
            publisher: "Penguin".into(),
            ..Source::default()
        }
    }

    fn flat(p: &[Piece]) -> String {
        p.iter().map(|x| x.text.as_str()).collect()
    }

    fn cite(ctx: &Context, items: &[(CitationEntry, Source)]) -> String {
        let v: Vec<(&CitationEntry, Option<&Source>)> =
            items.iter().map(|(e, s)| (e, Some(s))).collect();
        apa_citation(ctx, &v)
    }

    #[test]
    fn apa_book_entry() {
        let e = apa_entry(&Context::default(), &book());
        assert_eq!(
            flat(&e),
            "Smith, J. A. (2020). The Craft of Writing. Penguin."
        );
        assert!(
            e.iter()
                .any(|p| p.italic && p.text == "The Craft of Writing")
        );
    }

    #[test]
    fn apa_book_edition() {
        let mut b = book();
        b.edition = "2".into();
        assert_eq!(
            flat(&apa_entry(&Context::default(), &b)),
            "Smith, J. A. (2020). The Craft of Writing (2nd ed.). Penguin."
        );
    }

    #[test]
    fn apa_journal_entry_with_doi() {
        let s = Source {
            tag: "j".into(),
            kind: SourceKind::JournalArticle,
            authors: vec![Name::person("Smith", "Jane"), Name::person("Jones", "Bo")],
            title: "On writing well".into(),
            container: "Journal of Prose".into(),
            volume: "12".into(),
            issue: "3".into(),
            pages: "45-67".into(),
            year: "2019".into(),
            doi: "10.1000/xyz".into(),
            ..Source::default()
        };
        let e = apa_entry(&Context::default(), &s);
        assert_eq!(
            flat(&e),
            format!(
                "Smith, J., & Jones, B. (2019). On writing well. Journal of Prose, 12(3), 45{EN_DASH}67. https://doi.org/10.1000/xyz"
            )
        );
        // The journal and the volume are italic; the issue is not.
        assert!(e.iter().any(|p| p.italic && p.text == "Journal of Prose"));
        assert!(e.iter().any(|p| p.italic && p.text == "12"));
        assert!(e.iter().any(|p| !p.italic && p.text == "(3)"));
    }

    #[test]
    fn apa_chapter_entry() {
        let s = Source {
            tag: "c".into(),
            kind: SourceKind::BookChapter,
            authors: vec![Name::person("Lee", "Ann")],
            editors: vec![Name::person("Park", "Sam"), Name::person("Kim", "Joo-Won")],
            title: "Voice".into(),
            container: "Handbook of Style".into(),
            pages: "10-20".into(),
            year: "2018".into(),
            publisher: "Routledge".into(),
            ..Source::default()
        };
        assert_eq!(
            flat(&apa_entry(&Context::default(), &s)),
            format!(
                "Lee, A. (2018). Voice. In S. Park & J.-W. Kim (Eds.), Handbook of Style (pp. 10{EN_DASH}20). Routledge."
            )
        );
    }

    #[test]
    fn apa_website_organization_author_and_no_date() {
        let s = Source {
            tag: "w".into(),
            kind: SourceKind::Website,
            authors: vec![Name::Org("World Health Organization".into())],
            title: "Healthy diet".into(),
            container: "World Health Organization".into(),
            url: "https://example.org/diet".into(),
            ..Source::default()
        };
        assert_eq!(
            flat(&apa_entry(&Context::default(), &s)),
            "World Health Organization. (n.d.). Healthy diet. https://example.org/diet"
        );
    }

    #[test]
    fn apa_no_author_moves_title_first() {
        let mut b = book();
        b.authors.clear();
        assert_eq!(
            flat(&apa_entry(&Context::default(), &b)),
            "The Craft of Writing. (2020). Penguin."
        );
    }

    #[test]
    fn apa_many_authors() {
        let names: Vec<Name> = (1..=22)
            .map(|i| Name::person(&format!("Author{i}"), "A"))
            .collect();
        let list = apa_authors(&names);
        assert!(list.starts_with("Author1, A., Author2, A."));
        assert!(list.contains("Author19, A., . . . Author22, A."));
        assert!(!list.contains("Author20"));
    }

    #[test]
    fn apa_citations() {
        let ctx = Context::default();
        let one = (CitationEntry::new("smith20"), book());
        assert_eq!(cite(&ctx, std::slice::from_ref(&one)), "(Smith, 2020)");

        let mut two = book();
        two.authors.push(Name::person("Jones", "Bo"));
        assert_eq!(
            cite(&ctx, &[(CitationEntry::new("t"), two.clone())]),
            "(Smith & Jones, 2020)"
        );
        two.authors.push(Name::person("Lee", "Ann"));
        assert_eq!(
            cite(&ctx, &[(CitationEntry::new("t"), two)]),
            "(Smith et al., 2020)"
        );
    }

    #[test]
    fn apa_citation_pages_prefix_and_suppression() {
        let ctx = Context::default();
        let mut e = CitationEntry::new("smith20");
        e.pages = "5".into();
        e.prefix = "see".into();
        assert_eq!(
            cite(&ctx, &[(e.clone(), book())]),
            "(see Smith, 2020, p. 5)"
        );
        e.prefix.clear();
        e.pages = "5-7".into();
        assert_eq!(
            cite(&ctx, &[(e.clone(), book())]),
            format!("(Smith, 2020, pp. 5{EN_DASH}7)")
        );
        e.pages.clear();
        e.no_author = true;
        assert_eq!(cite(&ctx, &[(e.clone(), book())]), "(2020)");
        e.no_author = false;
        e.no_year = true;
        assert_eq!(cite(&ctx, &[(e, book())]), "(Smith)");
    }

    #[test]
    fn apa_citation_no_author_uses_title_and_missing_year_is_nd() {
        let mut b = book();
        b.authors.clear();
        b.year.clear();
        assert_eq!(
            cite(&Context::default(), &[(CitationEntry::new("x"), b)]),
            "(The Craft of Writing, n.d.)"
        );
    }

    #[test]
    fn apa_several_sources_sort_and_join() {
        let mut other = book();
        other.tag = "adams".into();
        other.authors = vec![Name::person("Adams", "Rae")];
        other.year = "2015".into();
        let got = cite(
            &Context::default(),
            &[
                (CitationEntry::new("smith20"), book()),
                (CitationEntry::new("adams"), other),
            ],
        );
        assert_eq!(got, "(Adams, 2015; Smith, 2020)");
    }

    #[test]
    fn apa_same_author_works_run_together() {
        let mut a = book();
        a.year = "2018".into();
        let got = cite(
            &Context::default(),
            &[
                (CitationEntry::new("smith20"), book()),
                (CitationEntry::new("smith18"), a),
            ],
        );
        assert_eq!(got, "(Smith, 2018, 2020)");
    }

    #[test]
    fn undated_works_by_the_same_author_have_matching_citation_and_reference_letters() {
        let mut first = book();
        first.year.clear();
        first.title = "The Apple".into();
        let mut second = first.clone();
        second.tag = "zebras".into();
        second.title = "Zebras".into();
        second.year = "n.d.".into();
        let ctx = Context {
            marks: year_marks(&[&second, &first]),
            ..Context::default()
        };
        assert_eq!(
            cite(&ctx, &[(CitationEntry::new(&first.tag), first.clone())]),
            "(Smith, n.d.-a)"
        );
        assert_eq!(
            cite(&ctx, &[(CitationEntry::new(&second.tag), second.clone())]),
            "(Smith, n.d.-b)"
        );
        assert!(flat(&apa_entry(&ctx, &first)).contains("(n.d.-a). The Apple."));
        assert!(flat(&apa_entry(&ctx, &second)).contains("(n.d.-b). Zebras."));
        assert!(year_marks(&[&first]).is_empty());
    }

    #[test]
    fn year_letters_follow_title_order() {
        let mut a = book();
        a.tag = "a".into();
        a.title = "Zebras".into();
        let mut b = book();
        b.tag = "b".into();
        b.title = "The Apple".into();
        let marks = year_marks(&[&a, &b]);
        assert_eq!(marks["b"], 'a');
        assert_eq!(marks["a"], 'b');
        let ctx = Context {
            marks,
            order: vec![],
        };
        assert_eq!(
            cite(&ctx, &[(CitationEntry::new("a"), a.clone())]),
            "(Smith, 2020b)"
        );
        assert_eq!(
            flat(&apa_entry(&ctx, &a)),
            "Smith, J. A. (2020b). Zebras. Penguin."
        );
        // One work alone has no letter.
        assert!(year_marks(&[&a]).is_empty());
    }

    #[test]
    fn a_source_with_no_author_and_no_title_adds_nothing_but_its_year() {
        let b = Source::new("bare", SourceKind::Misc);
        assert_eq!(
            cite(&Context::default(), &[(CitationEntry::new("bare"), b)]),
            "(n.d.)"
        );
    }

    #[test]
    fn missing_source_shows_its_tag() {
        let e = CitationEntry::new("gone");
        let got = apa_citation(&Context::default(), &[(&e, None)]);
        assert_eq!(got, "(gone?)");
    }

    #[test]
    fn sorting_ignores_case_and_articles() {
        let mut a = book();
        a.authors.clear();
        a.title = "The Zoo".into();
        let mut b = book();
        b.authors = vec![Name::person("Young", "Al")];
        assert!(apa_sort_key(&b) < apa_sort_key(&a));
    }

    #[test]
    fn style_codes_round_trip() {
        for s in BibStyle::ALL {
            assert_eq!(BibStyle::from_code(s.code() as u64), s);
        }
        assert_eq!(BibStyle::from_code(200), BibStyle::Apa);
        for k in SourceKind::ALL {
            assert_eq!(SourceKind::from_code(k.code() as u64), k);
        }
    }

    // ---- the other styles ----

    fn journal() -> Source {
        Source {
            tag: "j".into(),
            kind: SourceKind::JournalArticle,
            authors: vec![Name::person("Smith", "Jane Ann"), Name::person("Lee", "Bo")],
            title: "On writing".into(),
            container: "Journal of Prose".into(),
            volume: "12".into(),
            issue: "3".into(),
            pages: "45-67".into(),
            year: "2020".into(),
            doi: "10.1000/xyz".into(),
            ..Source::default()
        }
    }

    fn chapter() -> Source {
        Source {
            tag: "c".into(),
            kind: SourceKind::BookChapter,
            authors: vec![Name::person("Lee", "Bo")],
            editors: vec![Name::person("Park", "Sam"), Name::person("Kim", "Joo-Won")],
            title: "Voice".into(),
            container: "Handbook of Style".into(),
            pages: "10-20".into(),
            year: "2019".into(),
            publisher: "Routledge".into(),
            city: "London".into(),
            ..Source::default()
        }
    }

    fn website() -> Source {
        Source {
            tag: "w".into(),
            kind: SourceKind::Website,
            authors: vec![Name::Org("World Health Organization".into())],
            title: "Healthy diet".into(),
            container: "World Health Organization".into(),
            month: "March".into(),
            day: "5".into(),
            year: "2021".into(),
            url: "https://example.org/diet".into(),
            accessed: "3 Feb. 2021".into(),
            ..Source::default()
        }
    }

    fn entry_of(style: BibStyle, ctx: &Context, s: &Source) -> String {
        flat(&bibliography_entry(style, ctx, s))
    }

    fn ctx_of(tags: &[&str]) -> Context {
        Context {
            marks: HashMap::new(),
            order: tags.iter().map(|t| t.to_string()).collect(),
        }
    }

    fn cited(style: BibStyle, ctx: &Context, e: CitationEntry, s: &Source) -> String {
        citation_text(style, ctx, &[(&e, Some(s))])
    }

    /// The style guides' own examples.
    #[test]
    fn entries_match_the_style_guides_examples() {
        // MLA Handbook 9: a web page with a publisher apart from the site.
        let web = Source {
            tag: "r".into(),
            kind: SourceKind::Website,
            authors: vec![Name::person("Romano", "Aja")],
            title: "The Year in Streaming".into(),
            container: "Vox".into(),
            publisher: "Vox Media".into(),
            day: "12".into(),
            month: "January".into(),
            year: "2021".into(),
            url: "https://www.vox.com/streaming".into(),
            ..Source::default()
        };
        assert_eq!(
            entry_of(BibStyle::Mla, &Context::default(), &web),
            "Romano, Aja. \u{201C}The Year in Streaming.\u{201D} Vox, Vox Media, 12 Jan. 2021, www.vox.com/streaming."
        );
        // IEEE Reference Guide: a report with its number.
        let report = Source {
            tag: "reber".into(),
            kind: SourceKind::Report,
            authors: vec![
                Name::person("Reber", "E. E."),
                Name::person("Michell", "R. L."),
                Name::person("Carter", "C. J."),
            ],
            title: "Oxygen absorption in the atmosphere".into(),
            publisher: "Aerospace Corp.".into(),
            city: "Los Angeles, CA, USA".into(),
            issue: "TR-0200 (4230-46)-3".into(),
            year: "1988".into(),
            ..Source::default()
        };
        assert_eq!(
            entry_of(BibStyle::Ieee, &ctx_of(&["reber"]), &report),
            "[1] E. E. Reber, R. L. Michell, and C. J. Carter, \u{201C}Oxygen absorption in the atmosphere,\u{201D} Aerospace Corp., Los Angeles, CA, USA, Rep. TR-0200 (4230-46)-3, 1988."
        );
        assert_eq!(
            entry_of(BibStyle::Apa, &Context::default(), &report),
            "Reber, E. E., Michell, R. L., & Carter, C. J. (1988). Oxygen absorption in the atmosphere (Report No. TR-0200 (4230-46)-3). Aerospace Corp."
        );
        // Chicago Manual 17, 15.36: a chapter, its pages shortened.
        let essay = Source {
            tag: "t".into(),
            kind: SourceKind::BookChapter,
            authors: vec![Name::person("Thoreau", "Henry David")],
            editors: vec![Name::person("D'Agata", "John")],
            title: "Walking".into(),
            container: "The Making of the American Essay".into(),
            pages: "167-195".into(),
            year: "2016".into(),
            publisher: "Graywolf Press".into(),
            city: "Minneapolis".into(),
            ..Source::default()
        };
        let chicago = |s: &Source| entry_of(BibStyle::Chicago, &Context::default(), s);
        assert_eq!(
            chicago(&essay),
            format!(
                "Thoreau, Henry David. 2016. \u{201C}Walking.\u{201D} In The Making of the American Essay, edited by John D'Agata, 167{EN_DASH}95. Minneapolis: Graywolf Press."
            )
        );
        let second = Source {
            edition: "2".into(),
            ..essay
        };
        assert!(
            chicago(&second).contains(&format!("D'Agata, 2nd ed., 167{EN_DASH}95.")),
            "{}",
            chicago(&second)
        );
    }

    #[test]
    fn page_ranges_shorten_as_each_style_asks() {
        let chicago = |p: &str| short_page_range(p, Shorten::Chicago).replace(EN_DASH, "-");
        let mla = |p: &str| short_page_range(p, Shorten::Mla).replace(EN_DASH, "-");
        // Chicago Manual 9.64's own examples.
        for (full, short) in [
            ("3-10", "3-10"),
            ("71-72", "71-72"),
            ("96-117", "96-117"),
            ("100-104", "100-104"),
            ("1100-1113", "1100-1113"),
            ("101-108", "101-8"),
            ("808-833", "808-33"),
            ("1103-1104", "1103-4"),
            ("321-328", "321-28"),
            ("498-532", "498-532"),
            ("1087-1089", "1087-89"),
            ("1496-1500", "1496-500"),
            ("11564-11615", "11564-615"),
            ("12991-13001", "12991-3001"),
            ("xi-xv", "xi-xv"),
            ("12, 130-139", "12, 130-39"),
        ] {
            assert_eq!(chicago(full), short, "{full}");
        }
        for (full, short) in [
            ("21-32", "21-32"),
            ("395-401", "395-401"),
            ("2042-2045", "2042-45"),
            ("101-108", "101-08"),
        ] {
            assert_eq!(mla(full), short, "{full}");
        }
    }

    #[test]
    fn mla_entries() {
        let ctx = Context::default();
        let mut b = book();
        b.edition = "2".into();
        let e = |s: &Source| entry_of(BibStyle::Mla, &ctx, s);
        assert_eq!(
            e(&b),
            "Smith, Jane Ann. The Craft of Writing. 2nd ed., Penguin, 2020."
        );
        assert_eq!(
            e(&journal()),
            format!(
                "Smith, Jane Ann, and Bo Lee. \u{201C}On writing.\u{201D} Journal of Prose, vol. 12, no. 3, 2020, pp. 45{EN_DASH}67, https://doi.org/10.1000/xyz."
            )
        );
        assert_eq!(
            e(&chapter()),
            format!(
                "Lee, Bo. \u{201C}Voice.\u{201D} Handbook of Style, edited by Sam Park and Joo-Won Kim, Routledge, 2019, pp. 10{EN_DASH}20."
            )
        );
        assert_eq!(
            e(&website()),
            "World Health Organization. \u{201C}Healthy diet.\u{201D} 5 Mar. 2021, example.org/diet. Accessed 3 Feb. 2021."
        );
        let mut three = journal();
        three.authors.push(Name::person("Park", "Sam"));
        assert!(e(&three).starts_with("Smith, Jane Ann, et al. \u{201C}"));
        // A book with nothing but a title is the title and a period.
        let bare = Source {
            title: "Bare".into(),
            ..Source::default()
        };
        assert_eq!(e(&bare), "Bare.");
        // No author: the title leads.
        let mut anon = book();
        anon.authors.clear();
        assert_eq!(e(&anon), "The Craft of Writing. Penguin, 2020.");
    }

    #[test]
    fn mla_citations() {
        let ctx = Context::default();
        let e = |pages: &str| CitationEntry {
            pages: pages.into(),
            ..CitationEntry::new("x")
        };
        assert_eq!(cited(BibStyle::Mla, &ctx, e("12"), &book()), "(Smith 12)");
        assert_eq!(cited(BibStyle::Mla, &ctx, e(""), &book()), "(Smith)");
        assert_eq!(
            cited(BibStyle::Mla, &ctx, e("5-7"), &book()),
            format!("(Smith 5{EN_DASH}7)")
        );
        assert_eq!(
            cited(BibStyle::Mla, &ctx, e("12"), &journal()),
            "(Smith and Lee 12)"
        );
        let mut three = journal();
        three.authors.push(Name::person("Park", "Sam"));
        assert_eq!(
            cited(BibStyle::Mla, &ctx, e("12"), &three),
            "(Smith et al. 12)"
        );
        let mut anon = journal();
        anon.authors.clear();
        assert_eq!(
            cited(BibStyle::Mla, &ctx, e("5"), &anon),
            "(\u{201C}On writing\u{201D} 5)"
        );
        let mut see = e("12");
        see.prefix = "see".into();
        assert_eq!(cited(BibStyle::Mla, &ctx, see, &book()), "(see Smith 12)");
        let (a, b2) = (
            e("12"),
            CitationEntry {
                pages: "5".into(),
                ..CitationEntry::new("y")
            },
        );
        let mut lee = book();
        lee.authors = vec![Name::person("Lee", "Bo")];
        assert_eq!(
            citation_text(
                BibStyle::Mla,
                &ctx,
                &[(&a, Some(&book())), (&b2, Some(&lee))]
            ),
            "(Smith 12; Lee 5)"
        );
    }

    #[test]
    fn chicago_entries() {
        let ctx = Context::default();
        let mut b = book();
        b.edition = "2".into();
        b.city = "London".into();
        let e = |s: &Source| entry_of(BibStyle::Chicago, &ctx, s);
        assert_eq!(
            e(&b),
            "Smith, Jane Ann. 2020. The Craft of Writing. 2nd ed. London: Penguin."
        );
        assert_eq!(
            e(&journal()),
            format!(
                "Smith, Jane Ann, and Bo Lee. 2020. \u{201C}On writing.\u{201D} Journal of Prose 12 (3): 45{EN_DASH}67. https://doi.org/10.1000/xyz."
            )
        );
        assert_eq!(
            e(&chapter()),
            format!(
                "Lee, Bo. 2019. \u{201C}Voice.\u{201D} In Handbook of Style, edited by Sam Park and Joo-Won Kim, 10{EN_DASH}20. London: Routledge."
            )
        );
        assert_eq!(
            e(&website()),
            "World Health Organization. 2021. \u{201C}Healthy diet.\u{201D} Accessed 3 Feb. 2021. https://example.org/diet."
        );
        let mut anon = b.clone();
        anon.authors.clear();
        assert_eq!(
            e(&anon),
            "The Craft of Writing. 2020. 2nd ed. London: Penguin."
        );
        let mut five = journal();
        five.authors = (1..=11)
            .map(|i| Name::person(&format!("A{i}"), "X"))
            .collect();
        assert!(
            e(&five).starts_with("A1, X, X A2, X A3, X A4, X A5, X A6, X A7, et al. 2020."),
            "{}",
            e(&five)
        );
    }

    #[test]
    fn chicago_citations() {
        let mut ctx = Context::default();
        let e = |pages: &str| CitationEntry {
            pages: pages.into(),
            ..CitationEntry::new("x")
        };
        assert_eq!(
            cited(BibStyle::Chicago, &ctx, e("12"), &book()),
            "(Smith 2020, 12)"
        );
        assert_eq!(
            cited(BibStyle::Chicago, &ctx, e(""), &journal()),
            "(Smith and Lee 2020)"
        );
        let mut three = journal();
        three.authors.push(Name::person("Park", "Sam"));
        assert_eq!(
            cited(BibStyle::Chicago, &ctx, e(""), &three),
            "(Smith, Lee, and Park 2020)"
        );
        three.authors.push(Name::person("Kim", "Joo"));
        assert_eq!(
            cited(BibStyle::Chicago, &ctx, e(""), &three),
            "(Smith et al. 2020)"
        );
        let mut nd = book();
        nd.year.clear();
        assert_eq!(cited(BibStyle::Chicago, &ctx, e(""), &nd), "(Smith n.d.)");
        ctx.marks.insert("smith20".into(), 'b');
        assert_eq!(
            cited(BibStyle::Chicago, &ctx, e(""), &book()),
            "(Smith 2020b)"
        );
        let mut flags = e("12");
        flags.no_author = true;
        assert_eq!(
            cited(BibStyle::Chicago, &ctx, flags, &book()),
            "(2020b, 12)"
        );
        let mut see = e("");
        see.prefix = "see".into();
        see.no_year = true;
        assert_eq!(cited(BibStyle::Chicago, &ctx, see, &book()), "(see Smith)");
    }

    #[test]
    fn ieee_entries_are_numbered_by_the_order() {
        let ctx = ctx_of(&["j", "smith20", "c", "w"]);
        let e = |s: &Source| entry_of(BibStyle::Ieee, &ctx, s);
        assert_eq!(
            e(&journal()),
            format!(
                "[1] J. A. Smith and B. Lee, \u{201C}On writing,\u{201D} Journal of Prose, vol. 12, no. 3, pp. 45{EN_DASH}67, 2020, doi: 10.1000/xyz."
            )
        );
        let mut b = book();
        b.city = "London".into();
        assert_eq!(
            e(&b),
            "[2] J. A. Smith, The Craft of Writing. London: Penguin, 2020."
        );
        b.edition = "2".into();
        assert_eq!(
            e(&b),
            "[2] J. A. Smith, The Craft of Writing, 2nd ed. London: Penguin, 2020."
        );
        assert_eq!(
            e(&chapter()),
            format!(
                "[3] B. Lee, \u{201C}Voice,\u{201D} in Handbook of Style, S. Park and J.-W. Kim, Eds. London: Routledge, 2019, pp. 10{EN_DASH}20."
            )
        );
        let mut w = website();
        w.container = "WHO".into();
        assert_eq!(
            e(&w),
            "[4] World Health Organization, \u{201C}Healthy diet,\u{201D} WHO. https://example.org/diet (accessed 3 Feb. 2021)."
        );
        let mut six = journal();
        six.authors = (1..=7)
            .map(|i| Name::person(&format!("A{i}"), "X"))
            .collect();
        assert!(e(&six).starts_with("[1] X. A1 et al., "), "{}", e(&six));
        // A source the order does not have is marked.
        assert!(entry_of(BibStyle::Ieee, &Context::default(), &book()).starts_with("[?] "));
    }

    #[test]
    fn ieee_citations_are_numbers() {
        let ctx = ctx_of(&["a", "b", "c", "d", "e"]);
        let src = |t: &str| Source {
            tag: t.into(),
            ..book()
        };
        let c = |tags: &[&str], pages: &str| {
            let entries: Vec<CitationEntry> = tags
                .iter()
                .enumerate()
                .map(|(k, t)| CitationEntry {
                    pages: if k == 0 { pages.into() } else { String::new() },
                    ..CitationEntry::new(t)
                })
                .collect();
            let sources: Vec<Source> = tags.iter().map(|t| src(t)).collect();
            let pairs: Vec<(&CitationEntry, Option<&Source>)> = entries
                .iter()
                .zip(&sources)
                .map(|(e, s)| (e, Some(s)))
                .collect();
            citation_text(BibStyle::Ieee, &ctx, &pairs)
        };
        assert_eq!(c(&["a"], ""), "[1]");
        assert_eq!(c(&["b"], "12"), "[2, p. 12]");
        assert_eq!(c(&["b"], "5-7"), format!("[2, pp. 5{EN_DASH}7]"));
        assert_eq!(c(&["a", "c"], ""), "[1], [3]");
        assert_eq!(c(&["a", "b"], ""), "[1], [2]");
        assert_eq!(c(&["c", "a", "b"], ""), format!("[1]{EN_DASH}[3]"));
        assert_eq!(
            c(&["e", "a", "b", "c", "d"], ""),
            format!("[1]{EN_DASH}[5]")
        );
        assert_eq!(c(&["a", "b", "d", "e"], ""), "[1], [2], [4], [5]");
        let mut see = CitationEntry::new("a");
        see.prefix = "see".into();
        assert_eq!(
            citation_text(BibStyle::Ieee, &ctx, &[(&see, Some(&src("a")))]),
            "see [1]"
        );
        let gone = CitationEntry::new("zzz");
        assert_eq!(citation_text(BibStyle::Ieee, &ctx, &[(&gone, None)]), "[?]");
    }

    #[test]
    fn ieee_sorts_cited_sources_first_in_citation_order() {
        let order = vec!["b".to_string(), "a".to_string()];
        let mk = |t: &str, last: &str| Source {
            tag: t.into(),
            authors: vec![Name::person(last, "X")],
            ..Source::default()
        };
        let mut list = [mk("a", "Zed"), mk("c", "Adams"), mk("b", "Young")];
        list.sort_by_cached_key(|s| sort_key(BibStyle::Ieee, &order, s));
        assert_eq!(
            list.iter().map(|s| s.tag.as_str()).collect::<Vec<_>>(),
            ["b", "a", "c"]
        );
        // The other styles sort by author.
        list.sort_by_cached_key(|s| sort_key(BibStyle::Mla, &order, s));
        assert_eq!(
            list.iter().map(|s| s.tag.as_str()).collect::<Vec<_>>(),
            ["c", "b", "a"]
        );
    }

    #[test]
    fn every_style_copes_with_any_source() {
        let ctx = ctx_of(&["x"]);
        for style in BibStyle::ALL {
            for kind in SourceKind::ALL {
                for filled in [false, true] {
                    let mut s = Source::new("x", kind);
                    if filled {
                        s.authors = vec![Name::person("A", "B"), Name::Org("O".into())];
                        s.editors = vec![Name::person("E", "F")];
                        for f in s.fields_mut() {
                            *f = "v-1".into();
                        }
                    }
                    let e = entry_of(style, &ctx, &s);
                    assert!(!e.contains("  "), "{style:?} {kind:?} {filled}: {e:?}");
                    assert!(!e.contains(" ."), "{style:?} {kind:?} {filled}: {e:?}");
                    let entry = CitationEntry {
                        pages: "1-2".into(),
                        prefix: "p".into(),
                        suffix: "s".into(),
                        ..CitationEntry::new("x")
                    };
                    let c = citation_text(style, &ctx, &[(&entry, Some(&s))]);
                    assert!(!c.is_empty());
                }
            }
        }
    }
}
