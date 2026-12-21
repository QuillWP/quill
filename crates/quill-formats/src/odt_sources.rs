//! Sources in OpenDocument Text.
//!
//! OpenDocument has no list of sources: each citation is a
//! `text:bibliography-mark` that carries its source's fields, named as
//! BibTeX names them (`text:author`, `text:title`, `text:year` and so on).
//! Quill saves uncited sources as user-defined metadata and reads cited
//! sources from the first mark that names them. What a mark has no place for (the
//! pages, prefix and suffix of the citation, and which parts to leave out)
//! goes in attributes of Quill's own namespace, which other programs skip.

use crate::xml::Element;
use quill_core::limits;
use quill_core::sources::{Citation, CitationEntry, Name, Source, SourceKind, person_from_parts};

const UNCITED_SOURCE: &str = "Quill uncited source ";

pub(crate) fn uncited_metadata(
    doc: &quill_core::Document,
    marked: &std::collections::HashSet<&str>,
) -> String {
    use std::fmt::Write;

    let mut metadata = String::new();
    for (index, source) in doc.sources.iter().enumerate() {
        if !marked.contains(source.tag.as_str()) {
            let value = crate::export::base64(&crate::native::encode_source(source));
            let _ = write!(
                metadata,
                r#"<meta:user-defined meta:name="{UNCITED_SOURCE}{index}" meta:value-type="string">{value}</meta:user-defined>"#
            );
        }
    }
    metadata
}

pub(crate) fn read_uncited_metadata(doc: &mut quill_core::Document, meta: &Element) {
    let mut tags: std::collections::HashSet<_> = doc
        .sources
        .iter()
        .map(|source| source.tag.clone())
        .collect();
    for entry in meta.children_named("user-defined") {
        if doc.sources.len() >= limits::MAX_SOURCES {
            break;
        }
        if entry
            .attr("name")
            .is_some_and(|name| name.starts_with(UNCITED_SOURCE))
            && let Some(bytes) = crate::odt_read::base64_decode(&entry.text())
            && let Some(source) = crate::native::decode_source(&bytes)
            && tags.insert(source.tag.clone())
        {
            doc.sources.push(source);
        }
    }
}

fn type_name(k: SourceKind) -> &'static str {
    match k {
        SourceKind::Book => "book",
        SourceKind::JournalArticle => "article",
        SourceKind::BookChapter => "incollection",
        SourceKind::Conference => "inproceedings",
        SourceKind::Report => "techreport",
        SourceKind::Website => "www",
        SourceKind::Misc => "misc",
    }
}

/// The kind a `bibliography-type` names. ODT uses BibTeX's type names, so
/// they are read as BibTeX reads them, except that ODT also calls an
/// article "journal". ODT has no "a misc entry with an address is a web
/// page" rule, so a source's address is not looked at.
fn kind_from(t: &str) -> SourceKind {
    let t = if t == "journal" { "article" } else { t };
    crate::bibtex::kind_from(t, false)
}

/// Names as BibTeX has them: "Last, First Middle", joined by " and ". An
/// organization, or any name with a comma or " and " in it, is in braces.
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
                if rest.is_empty() {
                    // Alone, a family name would read back as an
                    // organization, which shows the same.
                    last.clone()
                } else {
                    format!("{last}, {rest}")
                }
            }
            // Braced when `parse_names` would otherwise split it.
            Name::Org(o)
                if o.contains([',', '{', '}']) || crate::bibtex::split_names(o).len() > 1 =>
            {
                format!("{{{o}}}")
            }
            Name::Org(o) => o.clone(),
        })
        .collect::<Vec<_>>()
        .join(" and ")
}

/// Names written as `format_names` does, or by hand: "Last, First" is a
/// person, anything else (no comma) an organization. Split at " and " as
/// BibTeX does, since the ODF bibliography takes BibTeX's names.
pub fn parse_names(text: &str) -> Vec<Name> {
    let mut out = Vec::new();
    for part in crate::bibtex::split_names(text) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some(org) = part.strip_prefix('{').and_then(|p| p.strip_suffix('}')) {
            out.push(Name::Org(org.trim().to_string()));
        } else if let Some((last, rest)) = part.split_once(',') {
            out.push(person_from_parts(last, rest));
        } else {
            out.push(Name::Org(part.to_string()));
        }
        if out.len() >= limits::MAX_SOURCE_NAMES {
            break;
        }
    }
    out
}

/// The attributes of a `text:bibliography-mark` for `s`, each with its
/// leading space.
pub fn mark_attributes(s: &Source) -> String {
    let mut out = String::new();
    let mut put = |name: &str, value: &str| {
        if !value.is_empty() {
            out.push_str(&format!(
                " text:{name}=\"{}\"",
                crate::export::escape(value)
            ));
        }
    };
    put("identifier", &s.tag);
    put("bibliography-type", type_name(s.kind));
    put("author", &format_names(&s.authors));
    put("editor", &format_names(&s.editors));
    put("title", &s.title);
    put("year", &s.year);
    put("month", &s.month);
    put("volume", &s.volume);
    put("number", &s.issue);
    put("pages", &s.pages);
    put("edition", &s.edition);
    put("publisher", &s.publisher);
    put("address", &s.city);
    put("url", &s.url);
    put("custom1", &s.doi);
    let container = match s.kind {
        SourceKind::JournalArticle => Some("journal"),
        SourceKind::BookChapter | SourceKind::Conference => Some("booktitle"),
        SourceKind::Website => Some("howpublished"),
        _ => None,
    };
    if let Some(name) = container {
        put(name, &s.container);
    }
    out
}

/// The attributes only Quill reads, for a citation entry: the
/// pages, prefix and suffix, and what is left out.
pub fn citation_attributes(e: &CitationEntry, style: quill_core::bibstyle::BibStyle) -> String {
    let mut out = format!(" qref:cite-style=\"{}\"", style.key());
    for (name, value) in [
        ("cite-pages", &e.pages),
        ("cite-prefix", &e.prefix),
        ("cite-suffix", &e.suffix),
    ] {
        if !value.is_empty() {
            out.push_str(&format!(
                " qref:{name}=\"{}\"",
                crate::export::escape(value)
            ));
        }
    }
    let omit: Vec<&str> = [
        (e.no_author, "author"),
        (e.no_year, "year"),
        (e.no_title, "title"),
    ]
    .into_iter()
    .filter(|x| x.0)
    .map(|x| x.1)
    .collect();
    if !omit.is_empty() {
        out.push_str(&format!(" qref:cite-omit=\"{}\"", omit.join(" ")));
    }
    out
}

fn attr(e: &Element, name: &str) -> String {
    e.attr(name).unwrap_or_default().trim().to_string()
}

/// The source a `text:bibliography-mark` describes, or None if it names no
/// source.
pub fn source_from_mark(e: &Element) -> Option<Source> {
    let tag = attr(e, "identifier");
    if tag.is_empty() {
        return None;
    }
    let kind = kind_from(&attr(e, "bibliography-type"));
    let mut s = Source::new(&tag, kind);
    s.authors = parse_names(&attr(e, "author"));
    s.editors = parse_names(&attr(e, "editor"));
    s.title = attr(e, "title");
    s.year = attr(e, "year");
    s.month = attr(e, "month");
    s.volume = attr(e, "volume");
    s.issue = attr(e, "number");
    s.pages = attr(e, "pages");
    s.edition = attr(e, "edition");
    s.publisher = ["publisher", "institution", "school", "organizations"]
        .into_iter()
        .map(|n| attr(e, n))
        .find(|v| !v.is_empty())
        .unwrap_or_default();
    s.city = attr(e, "address");
    s.url = attr(e, "url");
    let custom = attr(e, "custom1");
    if custom.starts_with("10.")
        || custom.to_lowercase().starts_with("doi:")
        || custom.contains("doi.org/")
    {
        s.doi = custom;
    }
    s.container = match kind {
        SourceKind::JournalArticle => attr(e, "journal"),
        SourceKind::BookChapter | SourceKind::Conference => attr(e, "booktitle"),
        SourceKind::Website => attr(e, "howpublished"),
        _ => String::new(),
    };
    s.keep_in_bounds();
    Some(s)
}

/// The details a mark gives its citation: what `citation_attributes` wrote.
pub fn style_from_mark(e: &Element) -> Option<quill_core::bibstyle::BibStyle> {
    quill_core::bibstyle::BibStyle::from_key(e.attr("cite-style")?)
}

pub fn entry_from_mark(e: &Element) -> CitationEntry {
    let mut entry = CitationEntry::new(&attr(e, "identifier"));
    entry.pages = attr(e, "cite-pages");
    entry.prefix = attr(e, "cite-prefix");
    entry.suffix = attr(e, "cite-suffix");
    let omit = attr(e, "cite-omit");
    for word in omit.split_whitespace() {
        match word {
            "author" => entry.no_author = true,
            "year" => entry.no_year = true,
            "title" => entry.no_title = true,
            _ => {}
        }
    }
    entry
}

/// A citation of one entry, for `entry_from_mark`.
pub fn citation_of(entry: CitationEntry) -> Citation {
    Citation {
        entries: vec![entry],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(attrs: &str) -> Element {
        let xml = format!(
            r#"<text:bibliography-mark xmlns:text="t" xmlns:qref="q" {attrs}>[x]</text:bibliography-mark>"#
        );
        crate::xml::parse(xml.as_bytes()).unwrap()
    }

    fn sample() -> Source {
        Source {
            tag: "smith20".into(),
            kind: SourceKind::BookChapter,
            authors: vec![
                Name::Person {
                    last: "Smith".into(),
                    first: "Jane".into(),
                    middle: "Ann".into(),
                },
                Name::Org("Smith and Sons, Ltd".into()),
            ],
            editors: vec![Name::person("Park", "Sam")],
            title: "On <writing> & reading".into(),
            container: "Handbook".into(),
            year: "2020".into(),
            month: "March".into(),
            pages: "10-20".into(),
            edition: "2".into(),
            publisher: "Routledge".into(),
            city: "London".into(),
            url: "https://example.org/a?b=1&c=2".into(),
            doi: "10.1000/xyz".into(),
            ..Source::default()
        }
    }

    #[test]
    fn every_bibliography_type_reads_as_bibtex_reads_it() {
        use SourceKind::*;
        for (t, kind) in [
            ("book", Book),
            ("booklet", Book),
            ("mvbook", Book),
            ("collection", Book),
            ("article", JournalArticle),
            ("journal", JournalArticle),
            ("periodical", JournalArticle),
            ("suppperiodical", JournalArticle),
            ("incollection", BookChapter),
            ("inbook", BookChapter),
            ("bookinbook", BookChapter),
            ("suppbook", BookChapter),
            ("inproceedings", Conference),
            ("conference", Conference),
            ("proceedings", Conference),
            ("techreport", Report),
            ("report", Report),
            ("manual", Report),
            ("mastersthesis", Report),
            ("phdthesis", Report),
            ("thesis", Report),
            ("www", Website),
            ("online", Website),
            ("electronic", Website),
            ("webpage", Website),
            ("misc", Misc),
            ("email", Misc),
            ("unpublished", Misc),
            ("", Misc),
        ] {
            assert_eq!(kind_from(t), kind, "{t:?}");
        }
    }

    #[test]
    fn a_misc_source_with_an_address_stays_misc_in_odt() {
        // BibTeX reads this as a web page; ODT has never done so.
        let m = mark(
            r#"text:identifier="x" text:bibliography-type="misc" text:url="https://example.org/""#,
        );
        assert_eq!(source_from_mark(&m).unwrap().kind, SourceKind::Misc);
    }

    #[test]
    fn each_source_kind_survives_the_type_it_is_written_as() {
        use SourceKind::*;
        for kind in [
            Book,
            JournalArticle,
            BookChapter,
            Conference,
            Report,
            Website,
            Misc,
        ] {
            let s = Source::new("t", kind);
            let m = mark(&mark_attributes(&s));
            assert_eq!(source_from_mark(&m).unwrap().kind, kind, "{kind:?}");
        }
    }

    #[test]
    fn a_source_round_trips_through_a_mark() {
        let s = sample();
        let m = mark(&mark_attributes(&s));
        assert_eq!(source_from_mark(&m), Some(s));
    }

    #[test]
    fn every_kind_has_its_own_type_and_container_field() {
        for kind in SourceKind::ALL {
            let mut s = Source::new("k", kind);
            s.container = "C".into();
            s.title = "T".into();
            let attrs = mark_attributes(&s);
            let back = source_from_mark(&mark(&attrs)).unwrap();
            assert_eq!(back.kind, kind, "{attrs}");
            let keeps_container = matches!(
                kind,
                SourceKind::JournalArticle
                    | SourceKind::BookChapter
                    | SourceKind::Conference
                    | SourceKind::Website
            );
            assert_eq!(back.container == "C", keeps_container, "{attrs}");
        }
    }

    #[test]
    fn names_follow_bibtex() {
        let names = parse_names("Kramer, James D and Chen, Jackey and {World Health Organization}");
        assert_eq!(
            names,
            vec![
                Name::Person {
                    last: "Kramer".into(),
                    first: "James".into(),
                    middle: "D".into()
                },
                Name::person("Chen", "Jackey"),
                Name::Org("World Health Organization".into()),
            ]
        );
        assert_eq!(parse_names(&format_names(&names)), names);
        // No comma: an organization; braces keep " and " together.
        assert_eq!(parse_names("Author1"), vec![Name::Org("Author1".into())]);
        assert_eq!(
            parse_names("{Smith and Sons}"),
            vec![Name::Org("Smith and Sons".into())]
        );
        assert!(parse_names("  ").is_empty());
        // The given name follows the last comma, as BibTeX and RIS read it.
        assert_eq!(
            parse_names("Smith, Jr., John"),
            vec![Name::person("Smith", "John")]
        );
        // An organization the splitter would break up is braced.
        let org = vec![Name::Org("Smith AND Sons".into())];
        assert_eq!(parse_names(&format_names(&org)), org);
    }

    #[test]
    fn marks_from_libreoffice_read_with_what_they_have() {
        let m = mark(
            r#"text:identifier="ABC" text:bibliography-type="article" text:author="Author1" text:title="Title1" text:year="2017""#,
        );
        let s = source_from_mark(&m).unwrap();
        assert_eq!(s.kind, SourceKind::JournalArticle);
        assert_eq!(s.authors, vec![Name::Org("Author1".into())]);
        assert_eq!((s.title.as_str(), s.year.as_str()), ("Title1", "2017"));
        // A thesis is a report; an institution stands for the publisher; a
        // custom field that is not a DOI is not one.
        let m = mark(
            r#"text:identifier="T" text:bibliography-type="phdthesis" text:school="MIT" text:custom1="notes""#,
        );
        let s = source_from_mark(&m).unwrap();
        assert_eq!(s.kind, SourceKind::Report);
        assert_eq!((s.publisher.as_str(), s.doi.as_str()), ("MIT", ""));
        // No identifier, no source.
        assert!(source_from_mark(&mark(r#"text:title="x""#)).is_none());
    }

    #[test]
    fn a_citations_own_details_round_trip() {
        let mut e = CitationEntry::new("smith20");
        e.pages = "5-7".into();
        e.prefix = "see".into();
        e.suffix = ", emphasis & more".into();
        e.no_author = true;
        e.no_title = true;
        let attrs = format!(
            r#"text:identifier="smith20"{}"#,
            citation_attributes(&e, quill_core::bibstyle::BibStyle::Apa)
        );
        assert_eq!(entry_from_mark(&mark(&attrs)), e);
        assert_eq!(
            citation_attributes(
                &CitationEntry::new("x"),
                quill_core::bibstyle::BibStyle::Ieee
            ),
            r#" qref:cite-style="ieee""#
        );
        assert_eq!(
            style_from_mark(&mark(r#"qref:cite-style="mla""#)),
            Some(quill_core::bibstyle::BibStyle::Mla)
        );
    }
}
