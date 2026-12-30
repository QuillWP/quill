//! Sources and citations in .docx, the way Word keeps them.
//!
//! The sources are a custom XML part (`customXml/item1.xml`, with its
//! `itemProps1.xml` and relationships) whose root is `b:Sources` in the
//! bibliography namespace. A citation is a `CITATION` field, inside a
//! content control with `w:citation`, whose stored result is the text it
//! shows. The bibliography is a `BIBLIOGRAPHY` field inside a content
//! control, in another that is a Bibliographies document part with the
//! heading. This was checked against files Word saved: the element names and
//! the `\p` and `\l` switches are from them. The `\f`, `\s`, `\n`, `\y`,
//! `\t` and `\m` switches are from the file format's description and were
//! not seen in a Word file.

use crate::export::escape as esc;
use crate::xml::Element;
use quill_core::bibstyle::BibStyle;
use quill_core::limits;
use quill_core::sources::{Citation, CitationEntry, Name, Source, SourceKind};

pub const NAMESPACE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/bibliography";

/// The ids of the content controls Quill writes.
pub const BIBLIOGRAPHY_PART_ID: i32 = 910_001;
pub const BIBLIOGRAPHY_ID: i32 = 910_002;
const CITATION_ID_BASE: i32 = 700_000;

pub fn citation_control_id(citation: u32) -> i32 {
    CITATION_ID_BASE.saturating_add(citation.min(200_000_000) as i32)
}

/// Word's name for the element that holds a source's container (the
/// journal, the book, the proceedings or the web site).
fn container_element(k: SourceKind) -> Option<&'static str> {
    match k {
        SourceKind::JournalArticle => Some("JournalName"),
        SourceKind::BookChapter => Some("BookTitle"),
        SourceKind::Conference => Some("ConferenceName"),
        SourceKind::Website => Some("InternetSiteTitle"),
        _ => None,
    }
}

/// The attributes of `b:Sources` for a style, and whether a file's mean
/// this style. Only APA is supported so far, all editions of it read as
/// APA 7.
fn style_attributes(style: BibStyle) -> &'static str {
    match style {
        BibStyle::Apa => {
            r#"SelectedStyle="\APASixthEditionOfficeOnline.xsl" StyleName="APA" Version="6""#
        }
        BibStyle::Mla => r#"SelectedStyle="\MLA.XSL" StyleName="MLA""#,
        BibStyle::Chicago => r#"SelectedStyle="\CHICAGO.XSL" StyleName="Chicago""#,
        BibStyle::Ieee => {
            r#"SelectedStyle="\IEEE2006OfficeOnline.xsl" StyleName="IEEE" Version="2006""#
        }
    }
}

fn style_from(selected: &str, name: &str) -> Option<BibStyle> {
    let _ = selected;
    let name = name.trim().to_ascii_uppercase();
    [
        ("APA", BibStyle::Apa),
        ("MLA", BibStyle::Mla),
        ("CHICAGO", BibStyle::Chicago),
        ("IEEE", BibStyle::Ieee),
    ]
    .into_iter()
    .find(|(prefix, _)| name.starts_with(prefix))
    .map(|x| x.1)
}

/// A GUID made from the tag, so saving a document again writes the same
/// ones.
fn guid_for(tag: &str) -> String {
    fn fnv(seed: u64, s: &str) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64 ^ seed;
        for b in s.bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        h
    }
    let (a, b) = (fnv(0, tag), fnv(0x9e37_79b9, tag));
    format!(
        "{{{:08X}-{:04X}-{:04X}-{:04X}-{:012X}}}",
        (a >> 32) as u32,
        (a >> 16) as u16,
        ((a as u16) & 0x0fff) | 0x4000,
        ((b >> 48) as u16 & 0x3fff) | 0x8000,
        b & 0xffff_ffff_ffff
    )
}

pub const ITEM_PROPS_ID: &str = "{5C1B2A4E-1D3F-4B6A-9E21-7A0F3D8C9B10}";

pub fn item_props_xml() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="no"?>
<ds:datastoreItem ds:itemID="{ITEM_PROPS_ID}" xmlns:ds="http://schemas.openxmlformats.org/officeDocument/2006/customXml"><ds:schemaRefs><ds:schemaRef ds:uri="{NAMESPACE}"/></ds:schemaRefs></ds:datastoreItem>"#
    )
}

pub const ITEM_RELS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXmlProps" Target="itemProps1.xml"/></Relationships>"#;

/// A name list as Word has it. An organization among people has no place
/// in a list, so it goes in as a person with only a family name, which
/// every style shows as the name alone.
fn name_list(names: &[Name]) -> String {
    let mut out = String::from("<b:NameList>");
    for n in names {
        out.push_str("<b:Person>");
        match n {
            Name::Person {
                last,
                first,
                middle,
            } => {
                out.push_str(&format!("<b:Last>{}</b:Last>", esc(last)));
                if !first.is_empty() {
                    out.push_str(&format!("<b:First>{}</b:First>", esc(first)));
                }
                if !middle.is_empty() {
                    out.push_str(&format!("<b:Middle>{}</b:Middle>", esc(middle)));
                }
            }
            Name::Org(o) => out.push_str(&format!("<b:Last>{}</b:Last>", esc(o))),
        }
        out.push_str("</b:Person>");
    }
    out.push_str("</b:NameList>");
    out
}

/// The day, month and year of the date a source was looked at, which Word
/// keeps apart. Any but the plain "3 February 2021" is all given as the
/// year, so that it reads back, and Word shows it, as it was typed.
fn accessed_parts(date: &str) -> (&str, &str, &str) {
    let number = |s: &str, len: std::ops::RangeInclusive<usize>| {
        len.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
    };
    match date.split(' ').collect::<Vec<_>>()[..] {
        [day, month, year] if number(day, 1..=2) && !month.is_empty() && number(year, 4..=4) => {
            (day, month, year)
        }
        _ => ("", "", date),
    }
}

/// The `b:Sources` part for `sources`.
pub fn sources_xml(sources: &[Source], style: BibStyle) -> String {
    let mut out = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<b:Sources {} xmlns:b="{NAMESPACE}" xmlns="{NAMESPACE}">"#,
        style_attributes(style)
    );
    for (k, s) in sources.iter().enumerate() {
        out.push_str("<b:Source>");
        let mut put = |name: &str, value: &str| {
            if !value.is_empty() {
                out.push_str(&format!("<b:{name}>{}</b:{name}>", esc(value)));
            }
        };
        put("Tag", &s.tag);
        put("SourceType", s.kind.docx_name());
        put("Guid", &guid_for(&s.tag));
        put("Title", &s.title);
        put("Year", &s.year);
        put("Month", &s.month);
        put("Day", &s.day);
        put("City", &s.city);
        put("Publisher", &s.publisher);
        put("Pages", &s.pages);
        put("Volume", &s.volume);
        put("Issue", &s.issue);
        put("Edition", &s.edition);
        put("DOI", &s.doi);
        put("URL", &s.url);
        let (day, month, year) = accessed_parts(&s.accessed);
        put("YearAccessed", year);
        put("MonthAccessed", month);
        put("DayAccessed", day);
        if let Some(name) = container_element(s.kind) {
            put(name, &s.container);
        }
        if !s.authors.is_empty() || !s.editors.is_empty() {
            out.push_str("<b:Author>");
            match s.authors.as_slice() {
                [] => {}
                [Name::Org(o)] => out.push_str(&format!(
                    "<b:Author><b:Corporate>{}</b:Corporate></b:Author>",
                    esc(o)
                )),
                authors => out.push_str(&format!("<b:Author>{}</b:Author>", name_list(authors))),
            }
            if !s.editors.is_empty() {
                out.push_str(&format!("<b:Editor>{}</b:Editor>", name_list(&s.editors)));
            }
            out.push_str("</b:Author>");
        }
        out.push_str(&format!("<b:RefOrder>{}</b:RefOrder>", k + 1));
        out.push_str("</b:Source>");
    }
    out.push_str("</b:Sources>");
    out
}

fn text_of(e: &Element, name: &str) -> String {
    e.child(name)
        .map(|c| c.text().trim().to_string())
        .unwrap_or_default()
}

fn read_names(list: &Element) -> Vec<Name> {
    let mut out = Vec::new();
    if let Some(corp) = list.child("Corporate") {
        out.push(Name::Org(corp.text().trim().to_string()));
    }
    for names in list.children_named("NameList") {
        for p in names.children_named("Person") {
            out.push(Name::Person {
                last: text_of(p, "Last"),
                first: text_of(p, "First"),
                middle: text_of(p, "Middle"),
            });
        }
    }
    out.truncate(limits::MAX_SOURCE_NAMES);
    out
}

/// Sources read from a file, and the style it uses if Quill has it.
pub struct ParsedSources {
    pub sources: Vec<Source>,
    pub style: Option<BibStyle>,
}

/// The sources in a `b:Sources` element, or None if `root` is something
/// else.
pub fn parse_sources(root: &Element) -> Option<ParsedSources> {
    if root.name != "Sources" {
        return None;
    }
    let style = style_from(
        root.attr("SelectedStyle").unwrap_or_default(),
        root.attr("StyleName").unwrap_or_default(),
    );
    let mut sources = Vec::new();
    for e in root.children_named("Source") {
        if sources.len() >= limits::MAX_SOURCES {
            break;
        }
        let kind_text = text_of(e, "SourceType");
        let kind = SourceKind::from_docx_name(&kind_text);
        let mut s = Source::new(&text_of(e, "Tag"), kind);
        s.title = text_of(e, "Title");
        s.year = text_of(e, "Year");
        s.month = text_of(e, "Month");
        s.day = text_of(e, "Day");
        s.city = text_of(e, "City");
        s.publisher = text_of(e, "Publisher");
        s.pages = text_of(e, "Pages");
        s.volume = text_of(e, "Volume");
        s.issue = text_of(e, "Issue");
        s.edition = text_of(e, "Edition");
        s.doi = text_of(e, "DOI");
        s.url = text_of(e, "URL");
        let accessed = ["DayAccessed", "MonthAccessed", "YearAccessed"].map(|n| text_of(e, n));
        s.accessed = accessed.join(" ").trim().to_string();
        s.container = [
            container_element(kind),
            Some("PeriodicalTitle"),
            Some("JournalName"),
        ]
        .into_iter()
        .flatten()
        .map(|n| text_of(e, n))
        .find(|t| !t.is_empty())
        .unwrap_or_default();
        if let Some(by) = e.child("Author") {
            if let Some(a) = by.child("Author") {
                s.authors = read_names(a);
            }
            // Editors; a chapter's may be called the book's authors.
            let tags: &[&str] = if kind == SourceKind::BookChapter {
                &["Editor", "BookAuthor"]
            } else {
                &["Editor"]
            };
            if let Some(ed) = tags.iter().find_map(|t| by.child(t)) {
                s.editors = read_names(ed);
            }
        }
        if s.tag.is_empty() {
            continue;
        }
        s.keep_in_bounds();
        sources.push(s);
    }
    Some(ParsedSources { sources, style })
}

/// The words of a field instruction, text in double quotes kept together.
fn words(instr: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut quoted, mut any) = (false, false);
    for c in instr.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The citation a `CITATION` field instruction makes: its tag, `\p` pages,
/// `\f` prefix, `\s` suffix, `\n` no author, `\y` no year, `\t` no title,
/// and `\m` more tags. The details belong to the first source.
pub fn parse_citation(instr: &str) -> Option<Citation> {
    let w = words(instr);
    let mut it = w.iter();
    if !it.next()?.eq_ignore_ascii_case("CITATION") {
        return None;
    }
    let tag = it.next().filter(|t| !t.starts_with('\\'))?;
    let mut first = CitationEntry::new(tag);
    let mut more: Vec<String> = Vec::new();
    let mut it = w.iter().skip(2).peekable();
    while let Some(word) = it.next() {
        match word.to_ascii_lowercase().as_str() {
            "\\p" => first.pages = it.next().cloned().unwrap_or_default(),
            "\\f" => first.prefix = it.next().cloned().unwrap_or_default(),
            "\\s" => first.suffix = it.next().cloned().unwrap_or_default(),
            "\\n" => first.no_author = true,
            "\\y" => first.no_year = true,
            "\\t" => first.no_title = true,
            "\\l" | "\\v" => {
                it.next();
            }
            "\\m" => {
                while let Some(t) = it.peek() {
                    if t.starts_with('\\') {
                        break;
                    }
                    more.push(it.next().cloned().unwrap_or_default());
                }
            }
            _ => {}
        }
    }
    let mut entries = vec![first];
    entries.extend(more.iter().map(|t| CitationEntry::new(t)));
    entries.truncate(limits::MAX_CITATION_ENTRIES);
    Some(Citation { entries })
}

fn quoted(s: &str) -> String {
    // The field has no way to say a double quote.
    let s = s.replace('"', "'");
    if s.contains(char::is_whitespace) || s.is_empty() {
        format!("\"{s}\"")
    } else {
        s
    }
}

/// The `CITATION` field instruction for `c`. Word's field holds one set of
/// details, for the first source, so those of the others are not written.
pub fn citation_instruction(c: &Citation) -> String {
    let Some(first) = c.entries.first() else {
        return " CITATION ".into();
    };
    // A tag with a space (allowed before tags were checked) is quoted, so
    // it reads back as one word.
    let mut s = format!(" CITATION {}", quoted(&first.tag));
    if !first.pages.is_empty() {
        s.push_str(&format!(" \\p {}", quoted(&first.pages)));
    }
    if !first.prefix.is_empty() {
        s.push_str(&format!(" \\f {}", quoted(&first.prefix)));
    }
    if !first.suffix.is_empty() {
        s.push_str(&format!(" \\s {}", quoted(&first.suffix)));
    }
    for (on, switch) in [
        (first.no_author, "\\n"),
        (first.no_year, "\\y"),
        (first.no_title, "\\t"),
    ] {
        if on {
            s.push(' ');
            s.push_str(switch);
        }
    }
    if c.entries.len() > 1 {
        s.push_str(" \\m");
        for e in &c.entries[1..] {
            s.push(' ');
            s.push_str(&quoted(&e.tag));
        }
    }
    s.push_str(" \\l 1033 ");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Source {
        Source {
            tag: "smith20".into(),
            kind: SourceKind::JournalArticle,
            authors: vec![
                Name::Person {
                    last: "Smith".into(),
                    first: "Jane".into(),
                    middle: "Ann".into(),
                },
                Name::person("Lee", "Bo"),
            ],
            title: "On <writing> & reading".into(),
            container: "Journal of Prose".into(),
            year: "2020".into(),
            volume: "12".into(),
            issue: "3".into(),
            pages: "45-67".into(),
            doi: "10.1000/xyz".into(),
            ..Source::default()
        }
    }

    #[test]
    fn sources_round_trip_through_word_xml() {
        let mut chapter = Source::new("ch", SourceKind::BookChapter);
        chapter.authors = vec![Name::Org("World Health Organization".into())];
        chapter.editors = vec![Name::person("Park", "Sam")];
        chapter.title = "Voice".into();
        chapter.container = "Handbook".into();
        chapter.publisher = "Routledge".into();
        chapter.edition = "2".into();
        let site = |tag: &str, accessed: &str| Source {
            accessed: accessed.into(),
            ..Source::new(tag, SourceKind::Website)
        };
        let list = vec![
            sample(),
            chapter,
            site("w", "3 February 2021"),
            site("x", "2026-12-03"),
        ];
        let xml = sources_xml(&list, BibStyle::Apa);
        let root = crate::xml::parse(xml.as_bytes()).unwrap();
        let back = parse_sources(&root).unwrap();
        assert_eq!(back.style, Some(BibStyle::Apa));
        assert_eq!(back.sources, list);
        // What Word reads: its own element names.
        assert!(xml.contains("<b:SourceType>JournalArticle</b:SourceType>"));
        assert!(xml.contains("<b:JournalName>Journal of Prose</b:JournalName>"));
        assert!(xml.contains("<b:Corporate>World Health Organization</b:Corporate>"));
        assert!(xml.contains("&lt;writing&gt; &amp; reading"));
        assert!(xml.contains("<b:RefOrder>3</b:RefOrder>"));
        assert!(xml.contains(
            "<b:YearAccessed>2021</b:YearAccessed><b:MonthAccessed>February</b:MonthAccessed><b:DayAccessed>3</b:DayAccessed>"
        ));
    }

    #[test]
    fn a_tag_with_a_space_reads_back_whole() {
        let c = Citation {
            entries: vec![
                CitationEntry::new("Smith 2020"),
                CitationEntry::new("Lee 2019"),
            ],
        };
        let back = parse_citation(&citation_instruction(&c)).unwrap();
        let tags: Vec<&str> = back.entries.iter().map(|e| e.tag.as_str()).collect();
        assert_eq!(tags, ["Smith 2020", "Lee 2019"]);
    }

    #[test]
    fn the_same_sources_write_the_same_part() {
        let list = vec![sample()];
        assert_eq!(
            sources_xml(&list, BibStyle::Apa),
            sources_xml(&list, BibStyle::Apa)
        );
        assert_eq!(guid_for("a"), guid_for("a"));
        assert_ne!(guid_for("a"), guid_for("b"));
        let g = guid_for("smith20");
        assert_eq!(
            (g.len(), g.starts_with('{'), g.ends_with('}')),
            (38, true, true)
        );
    }

    #[test]
    fn word_sources_of_other_types_read_into_quills_kinds() {
        let xml = format!(
            r#"<b:Sources SelectedStyle="\APA.XSL" StyleName="APA" xmlns:b="{NAMESPACE}">
<b:Source><b:Tag>P1</b:Tag><b:SourceType>ArticleInAPeriodical</b:SourceType><b:Title>Bcd</b:Title><b:PeriodicalTitle>Bcd Articles</b:PeriodicalTitle><b:Month>June</b:Month><b:Day>23</b:Day><b:Pages>445</b:Pages><b:Year>2006</b:Year><b:Author><b:Author><b:NameList><b:Person><b:Last>DG</b:Last></b:Person><b:Person><b:Last>D</b:Last><b:Middle>G</b:Middle><b:First>A</b:First></b:Person></b:NameList></b:Author></b:Author></b:Source>
<b:Source><b:Tag>S1</b:Tag><b:SourceType>BookSection</b:SourceType><b:Title>Racism</b:Title><b:BookTitle>Exploring Society</b:BookTitle><b:Author><b:Author><b:NameList><b:Person><b:Last>McIntosh</b:Last><b:First>Tracey</b:First></b:Person></b:NameList></b:Author><b:BookAuthor><b:NameList><b:Person><b:Last>McManus</b:Last><b:First>Ruth</b:First></b:Person></b:NameList></b:BookAuthor></b:Author></b:Source>
<b:Source><b:Tag>I1</b:Tag><b:SourceType>Interview</b:SourceType><b:Title>Business Interview</b:Title></b:Source>
<b:Source><b:SourceType>Book</b:SourceType><b:Title>No tag</b:Title></b:Source>
</b:Sources>"#
        );
        let root = crate::xml::parse(xml.as_bytes()).unwrap();
        let got = parse_sources(&root).unwrap();
        assert_eq!(got.style, Some(BibStyle::Apa));
        assert_eq!(got.sources.len(), 3, "a source with no tag is dropped");
        let p = &got.sources[0];
        assert_eq!(p.kind, SourceKind::JournalArticle);
        assert_eq!(p.container, "Bcd Articles");
        assert_eq!(p.authors.len(), 2);
        assert_eq!(
            p.authors[1],
            Name::Person {
                last: "D".into(),
                first: "A".into(),
                middle: "G".into()
            }
        );
        let s = &got.sources[1];
        assert_eq!(s.kind, SourceKind::BookChapter);
        assert_eq!(s.container, "Exploring Society");
        assert_eq!(s.editors, vec![Name::person("McManus", "Ruth")]);
        assert_eq!(got.sources[2].kind, SourceKind::Misc);
    }

    #[test]
    fn other_styles_are_not_taken() {
        let xml = format!(
            r#"<b:Sources SelectedStyle="\MLA.XSL" StyleName="ISO 690" xmlns:b="{NAMESPACE}"><b:Source><b:Tag>a</b:Tag></b:Source></b:Sources>"#
        );
        let root = crate::xml::parse(xml.as_bytes()).unwrap();
        assert_eq!(parse_sources(&root).unwrap().style, None);
        let apa5 =
            r#"<b:Sources SelectedStyle="\APA.XSL" StyleName="APA Fifth Edition" xmlns:b="x"/>"#;
        let root = crate::xml::parse(apa5.as_bytes()).unwrap();
        assert_eq!(parse_sources(&root).unwrap().style, Some(BibStyle::Apa));
        let not = crate::xml::parse(b"<a/>").unwrap();
        assert!(parse_sources(&not).is_none());
    }

    #[test]
    fn citation_instructions_read_what_word_writes() {
        let c = parse_citation(" CITATION Kra06 \\l 1033 ").unwrap();
        assert_eq!(c.entries, vec![CitationEntry::new("Kra06")]);
        let c = parse_citation(" CITATION Tur50 \\p 433 \\l en-US ").unwrap();
        assert_eq!(c.entries[0].tag, "Tur50");
        assert_eq!(c.entries[0].pages, "433");
        assert!(parse_citation(" CITATION ").is_none());
        assert!(parse_citation(" PAGE ").is_none());
        let c =
            parse_citation(r#" CITATION A \f "see also" \s ", emphasis" \n \y \t \m B C \l 1033 "#)
                .unwrap();
        let e = &c.entries[0];
        assert_eq!(
            (e.prefix.as_str(), e.suffix.as_str()),
            ("see also", ", emphasis")
        );
        assert!(e.no_author && e.no_year && e.no_title);
        assert_eq!(
            c.entries.iter().map(|e| e.tag.as_str()).collect::<Vec<_>>(),
            ["A", "B", "C"]
        );
    }

    #[test]
    fn citation_instructions_round_trip() {
        let mut first = CitationEntry::new("smith20");
        first.pages = "5-7".into();
        first.prefix = "see also".into();
        first.suffix = ", emphasis added".into();
        first.no_year = true;
        let c = Citation {
            entries: vec![first, CitationEntry::new("lee18")],
        };
        let instr = citation_instruction(&c);
        assert_eq!(parse_citation(&instr), Some(c));
        // Word's own form for a plain one.
        assert_eq!(
            citation_instruction(&Citation {
                entries: vec![CitationEntry::new("Kra06")]
            }),
            " CITATION Kra06 \\l 1033 "
        );
    }

    #[test]
    fn every_style_is_named_so_word_and_quill_agree() {
        for style in BibStyle::ALL {
            let xml = sources_xml(&[sample()], style);
            let root = crate::xml::parse(xml.as_bytes()).unwrap();
            assert_eq!(
                parse_sources(&root).unwrap().style,
                Some(style),
                "{style:?}"
            );
        }
        // The names Word writes.
        for (selected, name, want) in [
            ("\\MLA.XSL", "MLA", Some(BibStyle::Mla)),
            (
                "\\CHICAGO.XSL",
                "Chicago Fifteenth Edition",
                Some(BibStyle::Chicago),
            ),
            ("\\IEEE2006OfficeOnline.xsl", "IEEE", Some(BibStyle::Ieee)),
            ("\\GB.XSL", "GB7714", None),
            ("", "", None),
        ] {
            assert_eq!(style_from(selected, name), want, "{name}");
        }
    }
}
