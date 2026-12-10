//! RIS files, the plain-text format EndNote, Zotero, Mendeley and library
//! databases export: `TY  - JOUR`, `AU  - Smith, Jane`, ... `ER  - `.

use crate::Imported;
use quill_core::limits;
use quill_core::sources::{MONTHS, Name, Source, SourceKind, person_from_parts};

fn kind_from(ty: &str) -> SourceKind {
    match ty {
        "BOOK" | "EBOOK" | "EDBOOK" | "SER" => SourceKind::Book,
        "JOUR" | "EJOUR" | "MGZN" | "NEWS" | "JFULL" | "ABST" => SourceKind::JournalArticle,
        "CHAP" | "ECHAP" => SourceKind::BookChapter,
        "CONF" | "CPAPER" => SourceKind::Conference,
        "RPRT" | "THES" | "STAND" | "GOVDOC" => SourceKind::Report,
        "ELEC" | "WEB" | "BLOG" | "COMP" => SourceKind::Website,
        _ => SourceKind::Misc,
    }
}

/// "Smith, Jane A." is a person. RIS writes people that way, so a name with
/// no comma is an organization ("World Health Organization").
fn name(text: &str) -> Name {
    let t = text.trim();
    match t.split_once(',') {
        // "Last, First" and "Last, Jr., First".
        Some((last, rest)) => person_from_parts(last, rest),
        None => Name::Org(t.to_string()),
    }
}

/// The year, month and day in "2020/03/05/other", "2020-03-05" or "2020".
fn date(text: &str) -> (String, String, String) {
    let mut parts = text.split(['/', '-']).map(str::trim);
    let year = parts.next().unwrap_or_default().to_string();
    let month = parts
        .next()
        .and_then(|m| m.parse::<usize>().ok())
        .filter(|n| (1..=12).contains(n))
        .map(|n| MONTHS[n - 1].to_string())
        .unwrap_or_default();
    let day = parts
        .next()
        .filter(|d| d.chars().all(|c| c.is_ascii_digit()))
        .map(|d| d.trim_start_matches('0').to_string())
        .unwrap_or_default();
    (year, month, day)
}

/// The longest value kept from continuation lines, in bytes. A source's
/// fields are cut far shorter (`limits::MAX_SOURCE_FIELD` characters); this
/// only stops a file of endless continuation lines from growing one value.
/// It is checked in bytes so each line costs no more than its own length.
const MAX_VALUE_BYTES: usize = 64 * 1024;

/// One record's tags and values, in order.
type Record = Vec<(String, String)>;

fn first(record: &Record, tags: &[&str]) -> String {
    for t in tags {
        if let Some((_, v)) = record.iter().find(|(k, v)| k == t && !v.trim().is_empty()) {
            return v.trim().to_string();
        }
    }
    String::new()
}

fn all<'a>(record: &'a Record, tags: &'a [&str]) -> impl Iterator<Item = &'a str> + 'a {
    record
        .iter()
        .filter(move |(k, v)| tags.contains(&k.as_str()) && !v.trim().is_empty())
        .map(|(_, v)| v.as_str())
}

fn source_from(record: &Record) -> Source {
    let kind = kind_from(&first(record, &["TY"]));
    let mut s = Source::new(&first(record, &["ID"]), kind);
    s.authors = all(record, &["AU", "A1"])
        .map(name)
        .take(limits::MAX_SOURCE_NAMES)
        .collect();
    s.editors = all(record, &["ED", "A2"])
        .map(name)
        .take(limits::MAX_SOURCE_NAMES)
        .collect();
    // A chapter's A2 is the book's editors; for other kinds it is not.
    if kind != SourceKind::BookChapter {
        s.editors = all(record, &["ED"])
            .map(name)
            .take(limits::MAX_SOURCE_NAMES)
            .collect();
    }
    s.title = first(record, &["TI", "T1"]);
    if s.title.is_empty() && kind == SourceKind::Book {
        s.title = first(record, &["BT"]);
    }
    s.container = match kind {
        SourceKind::JournalArticle => first(record, &["JO", "JF", "T2", "JA", "J1", "J2"]),
        SourceKind::BookChapter => first(record, &["T2", "BT"]),
        SourceKind::Conference => first(record, &["T2", "BT", "JO"]),
        SourceKind::Website => first(record, &["T2", "JO", "PB"]),
        _ => String::new(),
    };
    let (year, month, day) = {
        let primary = date(&first(record, &["PY", "Y1"]));
        if primary.0.is_empty() {
            date(&first(record, &["DA"]))
        } else {
            primary
        }
    };
    s.year = year;
    s.month = month;
    s.day = day;
    s.volume = first(record, &["VL"]);
    s.issue = first(record, &["IS", "CP"]);
    let (start, end) = (first(record, &["SP"]), first(record, &["EP"]));
    s.pages = match (start.is_empty(), end.is_empty()) {
        (false, false) => format!("{start}-{end}"),
        (false, true) => start,
        _ => String::new(),
    };
    s.publisher = if kind == SourceKind::Website {
        String::new()
    } else {
        first(record, &["PB"])
    };
    s.city = first(record, &["CY"]);
    s.edition = first(record, &["ET"]);
    s.url = first(record, &["UR", "L1", "L2"]);
    let doi = first(record, &["DO"]);
    s.doi = quill_core::sources::bare_doi(&doi).to_string();
    s.keep_in_bounds();
    s
}

/// The sources in a RIS file's text.
pub fn parse(text: &str) -> Imported {
    let mut out = Imported::default();
    let mut record: Record = Vec::new();
    let finish = |record: &mut Record, out: &mut Imported| {
        if record.is_empty() {
            return;
        }
        let r = std::mem::take(record);
        if out.sources.len() >= limits::MAX_SOURCES {
            out.skipped += 1;
            return;
        }
        let s = source_from(&r);
        if s.title.is_empty() && s.authors.is_empty() {
            out.skipped += 1;
        } else {
            out.sources.push(s);
        }
    };
    for line in text.trim_start_matches('\u{feff}').lines() {
        let bytes = line.as_bytes();
        // "XX  - value": two characters, a hyphen after white space.
        let tagged = bytes.len() >= 5
            && line.is_char_boundary(2)
            && bytes[0].is_ascii_alphanumeric()
            && bytes[1].is_ascii_alphanumeric()
            && line[2..].trim_start().starts_with('-');
        if !tagged {
            // A value that goes on to the next line.
            if let Some((_, v)) = record.last_mut()
                && !line.trim().is_empty()
                && v.len() < MAX_VALUE_BYTES
            {
                v.push(' ');
                v.push_str(line.trim());
            }
            continue;
        }
        let tag = line[..2].to_ascii_uppercase();
        let value = line[2..]
            .trim_start()
            .trim_start_matches('-')
            .trim()
            .to_string();
        match tag.as_str() {
            "ER" => finish(&mut record, &mut out),
            "TY" => {
                // A record with no ER before the next one.
                finish(&mut record, &mut out);
                record.push((tag, value.to_ascii_uppercase()));
            }
            _ if record.is_empty() => {}
            _ => record.push((tag, value)),
        }
    }
    finish(&mut record, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\u{feff}TY  - JOUR
ID  - smith20
AU  - Smith, Jane A.
AU  - Lee, Bo
TI  - On writing
  and reading
T2  - Journal of Prose
PY  - 2020/03/05/
VL  - 12
IS  - 3
SP  - 45
EP  - 67
DO  - https://doi.org/10.1000/xyz
UR  - https://example.org/a
ER  -

TY  - CHAP
AU  - Writer, Ann
A2  - Park, Sam
A2  - Kim Joo
TI  - Voice
T2  - Handbook of Style
PY  - 2019
SP  - 10
PB  - Routledge
CY  - London
ER  - 
TY  - BOOK
A1  - World Health Organization
BT  - The book title only
Y1  - 2018///
ER  -
TY  - ELEC
TI  - A web page
T2  - Site Name
DA  - 2021-02-03
UR  - https://example.org
TY  - GEN
TI  - A record with no ER before the next
ER  -
TY  - JOUR
ER  -
";

    #[test]
    fn a_ris_file_is_read() {
        let got = parse(SAMPLE);
        assert_eq!(got.sources.len(), 5);
        assert_eq!(got.skipped, 1, "the empty record");
        let s = &got.sources[0];
        assert_eq!(
            (s.tag.as_str(), s.kind),
            ("smith20", SourceKind::JournalArticle)
        );
        assert_eq!(s.title, "On writing and reading", "a value on two lines");
        assert_eq!(s.container, "Journal of Prose");
        assert_eq!(
            (s.year.as_str(), s.month.as_str(), s.day.as_str()),
            ("2020", "March", "5")
        );
        assert_eq!(
            (s.volume.as_str(), s.issue.as_str(), s.pages.as_str()),
            ("12", "3", "45-67")
        );
        assert_eq!(s.doi, "10.1000/xyz");
        assert_eq!(
            s.authors[0],
            Name::Person {
                last: "Smith".into(),
                first: "Jane".into(),
                middle: "A.".into()
            }
        );
        let c = &got.sources[1];
        assert_eq!(c.kind, SourceKind::BookChapter);
        assert_eq!(
            c.editors,
            vec![Name::person("Park", "Sam"), Name::Org("Kim Joo".into())]
        );
        assert_eq!(
            (c.pages.as_str(), c.publisher.as_str(), c.city.as_str()),
            ("10", "Routledge", "London")
        );
        let b = &got.sources[2];
        assert_eq!(
            b.authors,
            vec![Name::Org("World Health Organization".into())]
        );
        assert_eq!(
            (b.title.as_str(), b.year.as_str()),
            ("The book title only", "2018")
        );
        let w = &got.sources[3];
        assert_eq!(w.kind, SourceKind::Website);
        assert_eq!(
            (w.container.as_str(), w.year.as_str(), w.day.as_str()),
            ("Site Name", "2021", "3")
        );
        assert_eq!(got.sources[4].kind, SourceKind::Misc);
    }

    #[test]
    fn damaged_ris_never_panics() {
        for bad in [
            "",
            "TY",
            "TY  -",
            "TY  - JOUR",
            "ER  -",
            "é\u{301}é  - x",
            "AU  - x\nTY  - BOOK\nTI  - a",
            "T\u{e9}  - x",
        ] {
            let _ = parse(bad);
        }
        let text: String = (0..limits::MAX_SOURCES + 3)
            .map(|i| format!("TY  - BOOK\nTI  - t{i}\nER  -\n"))
            .collect();
        let got = parse(&text);
        assert_eq!((got.sources.len(), got.skipped), (limits::MAX_SOURCES, 3));
    }

    #[test]
    fn endless_continuation_lines_stop_growing_a_value() {
        let mut text = format!("TY  - BOOK\nTI  - {}\n", "é".repeat(40_000));
        for _ in 0..20_000 {
            text += "more words\n";
        }
        text += "ER  - \n";
        let got = parse(&text);
        assert_eq!(got.sources.len(), 1);
        assert!(got.sources[0].title.chars().count() <= limits::MAX_SOURCE_FIELD);
    }
}
