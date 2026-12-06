//! BibTeX (.bib) files: reading them into sources, and writing sources out.
//!
//! The reader handles what reference managers (Zotero, Mendeley, JabRef)
//! and LaTeX users produce: `@type{key, field = {value}, ...}` with values
//! in braces or quotes, numbers, `@string` macros, `#` joins, and the
//! month macros. Braces that protect capitals are dropped, and the common
//! LaTeX accents and symbols become the characters they stand for. Entries
//! that cannot be read are counted, not fatal.

use crate::Imported;
use quill_core::limits;
use quill_core::sources::{Name, Source, SourceKind};
use std::collections::HashMap;

const EN_DASH: char = '\u{2013}';
const EM_DASH: char = '\u{2014}';

const MONTHS: [&str; 12] = [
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

/// The longest value or entry read: a field far past this is damage or
/// abuse, not a reference.
const MAX_VALUE_CHARS: usize = 64 * 1024;

fn month_from(text: &str) -> String {
    let t = text.trim();
    let lower = t.to_lowercase();
    if let Ok(n) = lower.parse::<usize>()
        && (1..=12).contains(&n)
    {
        return MONTHS[n - 1].to_string();
    }
    for m in MONTHS {
        let ml = m.to_lowercase();
        if lower == ml || (lower.len() >= 3 && lower.trim_end_matches('.') == &ml[..3]) {
            return m.to_string();
        }
    }
    t.to_string()
}

/// A letter with an accent: `accent` is the LaTeX accent command's
/// character (`"`, `'`, `` ` ``, `^`, `~`, `=`, `.`, or the letter of
/// `\c`, `\v`, `\u`, `\H`, `\r`, `\k`).
fn accented(accent: char, base: char) -> Option<char> {
    let table: &[(&str, &str)] = match accent {
        '"' => &[("aeiouyAEIOU", "äëïöüÿÄËÏÖÜ")],
        '\'' => &[("aeiouyAEIOUcnszCNSZ", "áéíóúýÁÉÍÓÚćńśźĆŃŚŹ")],
        '`' => &[("aeiouAEIOU", "àèìòùÀÈÌÒÙ")],
        '^' => &[("aeiouAEIOU", "âêîôûÂÊÎÔÛ")],
        '~' => &[("anoANO", "ãñõÃÑÕ")],
        'c' => &[("cCsSgG", "çÇşŞģĢ")],
        'v' => &[("cCsSzZrReEnNdDtT", "čČšŠžŽřŘěĚňŇďĎťŤ")],
        'u' => &[("gGaA", "ğĞăĂ")],
        'H' => &[("oOuU", "őŐűŰ")],
        '=' => &[("aeiouAEIOU", "āēīōūĀĒĪŌŪ")],
        '.' => &[("zZ", "żŻ")],
        'r' => &[("aAuU", "åÅůŮ")],
        'k' => &[("aAeE", "ąĄęĘ")],
        _ => return None,
    };
    for (from, to) in table {
        if let Some(i) = from.chars().position(|c| c == base) {
            return to.chars().nth(i);
        }
    }
    None
}

/// A LaTeX macro with no argument that is a letter or symbol.
fn symbol(name: &str) -> Option<&'static str> {
    Some(match name {
        "ss" => "ß",
        "o" => "ø",
        "O" => "Ø",
        "ae" => "æ",
        "AE" => "Æ",
        "oe" => "œ",
        "OE" => "Œ",
        "aa" => "å",
        "AA" => "Å",
        "l" => "ł",
        "L" => "Ł",
        "i" => "i",
        "j" => "j",
        "textendash" => "\u{2013}",
        "textemdash" => "\u{2014}",
        "textquoteleft" => "\u{2018}",
        "textquoteright" => "\u{2019}",
        "textquotedblleft" => "\u{201C}",
        "textquotedblright" => "\u{201D}",
        "ldots" | "dots" | "textellipsis" => "\u{2026}",
        "textampersand" => "&",
        "copyright" | "textcopyright" => "\u{A9}",
        _ => return None,
    })
}

/// Text as LaTeX wrote it, as plain text: protecting braces dropped,
/// accents and symbols made into characters, `--` a dash, `~` a space and
/// runs of white space one space.
pub fn clean(raw: &str) -> String {
    let cs: Vec<char> = raw.chars().collect();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        match c {
            '{' | '}' => i += 1,
            '~' => {
                out.push(' ');
                i += 1;
            }
            '-' if cs.get(i + 1) == Some(&'-') => {
                if cs.get(i + 2) == Some(&'-') {
                    out.push(EM_DASH);
                    i += 3;
                } else {
                    out.push(EN_DASH);
                    i += 2;
                }
            }
            '`' if cs.get(i + 1) == Some(&'`') => {
                out.push('\u{201C}');
                i += 2;
            }
            '\'' if cs.get(i + 1) == Some(&'\'') => {
                out.push('\u{201D}');
                i += 2;
            }
            '\\' => {
                i += 1;
                let Some(&n) = cs.get(i) else {
                    break;
                };
                // A symbol that is escaped: \& \% \_ \# \$ \{ \}.
                if matches!(n, '&' | '%' | '_' | '#' | '$' | '{' | '}' | ' ') {
                    out.push(n);
                    i += 1;
                    continue;
                }
                // An accent over a letter, with or without braces:
                // \'e \'{e} \'{\i}.
                if matches!(n, '"' | '\'' | '`' | '^' | '~' | '=' | '.') {
                    i += 1;
                    if let Some(base) = accent_base(&cs, &mut i) {
                        out.push(accented(n, base).unwrap_or(base));
                    }
                    continue;
                }
                if n.is_ascii_alphabetic() {
                    let start = i;
                    while i < cs.len() && cs[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    let name: String = cs[start..i].iter().collect();
                    // \c \v \u \H \r \k take a letter, after a space.
                    if matches!(name.as_str(), "c" | "v" | "u" | "H" | "r" | "k") {
                        while cs.get(i) == Some(&' ') {
                            i += 1;
                        }
                        if let Some(base) = accent_base(&cs, &mut i) {
                            out.push(accented(name.chars().next().unwrap(), base).unwrap_or(base));
                        }
                        continue;
                    }
                    if let Some(s) = symbol(&name) {
                        out.push_str(s);
                        // A space after a macro only ends its name.
                        while cs.get(i) == Some(&' ') {
                            i += 1;
                        }
                    }
                    // Another command (\textit, \emph, \url ...): its text
                    // stays, its name goes.
                    continue;
                }
                // Any other escaped character is itself.
                out.push(n);
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The letter an accent command is over, from `cs[*i]`: `e`, `{e}` or
/// `{\i}`. Moves past it.
fn accent_base(cs: &[char], i: &mut usize) -> Option<char> {
    match cs.get(*i)? {
        '{' => {
            *i += 1;
            let mut base = None;
            while let Some(&c) = cs.get(*i) {
                *i += 1;
                match c {
                    '}' => break,
                    '\\' => {
                        // \i and \j are the dotless letters.
                        if let Some(&l) = cs.get(*i)
                            && l.is_ascii_alphabetic()
                        {
                            *i += 1;
                            if base.is_none() {
                                base = Some(l);
                            }
                        }
                    }
                    c if base.is_none() && !c.is_whitespace() => base = Some(c),
                    _ => {}
                }
            }
            base
        }
        '\\' => {
            *i += 1;
            let l = *cs.get(*i)?;
            *i += 1;
            Some(l)
        }
        &c => {
            *i += 1;
            Some(c)
        }
    }
}

/// `text` split at " and " that is not inside braces.
fn split_names(text: &str) -> Vec<String> {
    let cs: Vec<char> = text.chars().collect();
    let (mut parts, mut cur, mut depth, mut i) = (Vec::new(), String::new(), 0i32, 0);
    while i < cs.len() {
        match cs[i] {
            '{' => depth += 1,
            '}' => depth = (depth - 1).max(0),
            _ => {}
        }
        let at_and = depth == 0
            && cs[i].is_whitespace()
            && cs
                .get(i + 1..i + 4)
                .is_some_and(|w| w.iter().collect::<String>().eq_ignore_ascii_case("and"))
            && cs.get(i + 4).is_some_and(|c| c.is_whitespace());
        if at_and {
            parts.push(std::mem::take(&mut cur));
            i += 4;
            continue;
        }
        cur.push(cs[i]);
        i += 1;
    }
    parts.push(cur);
    parts
}

/// A name written "First Middle Last" (BibTeX allows both orders).
fn first_last(text: &str) -> Name {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.len() < 2 {
        return Name::Org(text.trim().to_string());
    }
    // The family name is the last word and any lower-case words before it
    // ("van", "de la").
    let mut at = words.len() - 1;
    while at > 1 && words[at - 1].chars().next().is_some_and(char::is_lowercase) {
        at -= 1;
    }
    Name::Person {
        last: words[at..].join(" "),
        first: words[0].to_string(),
        middle: words[1..at].join(" "),
    }
}

/// Names from a BibTeX author or editor value.
pub fn names(raw: &str) -> Vec<Name> {
    let mut out = Vec::new();
    for part in split_names(raw) {
        let part = part.trim();
        if part.is_empty() || part.eq_ignore_ascii_case("others") {
            continue;
        }
        // One braced name is an organization: "{World Health Organization}".
        if let Some(inner) = part.strip_prefix('{').and_then(|p| p.strip_suffix('}'))
            && !inner.contains(['{', '}'])
        {
            out.push(Name::Org(clean(inner)));
        } else if let Some((last, rest)) = part.split_once(',') {
            // "Last, First Middle" and "Last, Jr, First" (the last part).
            let rest = rest.rsplit(',').next().unwrap_or(rest);
            let mut words = clean(rest);
            let first = words
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .to_string();
            let middle = words
                .split_once(' ')
                .map(|x| x.1.to_string())
                .unwrap_or_default();
            words.clear();
            out.push(Name::Person {
                last: clean(last),
                first,
                middle,
            });
        } else {
            out.push(first_last(&clean(part)));
        }
        if out.len() >= limits::MAX_SOURCE_NAMES {
            break;
        }
    }
    out
}

fn kind_from(entry_type: &str, has_url: bool) -> SourceKind {
    match entry_type {
        "book" | "booklet" | "mvbook" | "collection" => SourceKind::Book,
        "article" | "periodical" | "suppperiodical" => SourceKind::JournalArticle,
        "incollection" | "inbook" | "bookinbook" | "suppbook" => SourceKind::BookChapter,
        "inproceedings" | "conference" | "proceedings" => SourceKind::Conference,
        "techreport" | "report" | "manual" | "phdthesis" | "mastersthesis" | "thesis" => {
            SourceKind::Report
        }
        "online" | "electronic" | "www" | "webpage" => SourceKind::Website,
        // A miscellany with an address is most often a web page.
        "misc" if has_url => SourceKind::Website,
        _ => SourceKind::Misc,
    }
}

type Fields = Vec<(String, String)>;

fn field(fields: &Fields, names: &[&str]) -> String {
    for n in names {
        if let Some((_, v)) = fields.iter().find(|(k, _)| k == n) {
            let c = clean(v);
            if !c.is_empty() {
                return c;
            }
        }
    }
    String::new()
}

fn raw_field<'a>(fields: &'a Fields, name: &str) -> Option<&'a str> {
    fields
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

/// The source an entry describes.
fn source_from(entry_type: &str, key: &str, fields: &Fields) -> Source {
    let url_field = field(fields, &["url"]);
    let howpublished = field(fields, &["howpublished"]);
    // A web address in "howpublished" (\url{...}) is the entry's address.
    let url = if !url_field.is_empty() {
        url_field
    } else if howpublished.starts_with("http") {
        howpublished.clone()
    } else {
        String::new()
    };
    let kind = kind_from(entry_type, !url.is_empty());
    let mut s = Source::new(key.trim(), kind);
    s.url = url;
    s.authors = raw_field(fields, "author").map(names).unwrap_or_default();
    s.editors = raw_field(fields, "editor").map(names).unwrap_or_default();
    s.title = field(fields, &["title"]);
    let subtitle = field(fields, &["subtitle"]);
    if !s.title.is_empty() && !subtitle.is_empty() {
        s.title = format!("{}: {subtitle}", s.title.trim_end_matches([':', '.']));
    }
    s.container = match kind {
        SourceKind::JournalArticle => field(fields, &["journal", "journaltitle"]),
        SourceKind::BookChapter | SourceKind::Conference => field(fields, &["booktitle"]),
        SourceKind::Website => {
            let site = field(
                fields,
                &["organization", "website", "journal", "journaltitle"],
            );
            if site.is_empty() && !howpublished.starts_with("http") {
                howpublished.clone()
            } else {
                site
            }
        }
        _ => String::new(),
    };
    s.year = field(fields, &["year"]);
    s.month = month_from(&field(fields, &["month"]));
    s.day = field(fields, &["day"]);
    // A biblatex date: 2020, 2020-03 or 2020-03-05.
    let date = field(fields, &["date"]);
    if s.year.is_empty() && !date.is_empty() {
        let mut parts = date.split('-');
        s.year = parts.next().unwrap_or_default().to_string();
        if s.month.is_empty()
            && let Some(m) = parts.next()
        {
            s.month = month_from(m);
        }
        if s.day.is_empty()
            && let Some(d) = parts.next()
        {
            s.day = d.trim_start_matches('0').to_string();
        }
    }
    s.volume = field(fields, &["volume"]);
    s.issue = field(fields, &["number", "issue"]);
    s.pages = field(fields, &["pages"])
        .replace([EN_DASH, EM_DASH], "-")
        .replace(" - ", "-");
    s.edition = field(fields, &["edition"]);
    s.publisher = if kind == SourceKind::Website {
        field(fields, &["publisher"])
    } else {
        field(
            fields,
            &["publisher", "institution", "school", "organization"],
        )
    };
    s.city = field(fields, &["address", "location"]);
    s.doi = field(fields, &["doi"])
        .trim_start_matches("https://doi.org/")
        .trim_start_matches("http://dx.doi.org/")
        .to_string();
    s.accessed = field(fields, &["urldate", "accessed"]);
    s.keep_in_bounds();
    s
}

struct Scanner {
    cs: Vec<char>,
    at: usize,
}

impl Scanner {
    fn peek(&self) -> Option<char> {
        self.cs.get(self.at).copied()
    }

    fn skip_space(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.at += 1;
        }
    }

    /// Text up to the `}` or `)` that closes what was opened, with braces
    /// balanced and `\` taking the next character. Moves past the closer.
    fn balanced(&mut self, open: char, close: char) -> String {
        let mut depth = 1;
        let mut out = String::new();
        while let Some(c) = self.peek() {
            self.at += 1;
            if c == '\\' {
                out.push(c);
                if let Some(n) = self.peek() {
                    out.push(n);
                    self.at += 1;
                }
                continue;
            }
            if c == open {
                depth += 1;
            } else if c == close {
                depth -= 1;
                if depth == 0 {
                    return out;
                }
            }
            out.push(c);
            if out.chars().count() > MAX_VALUE_CHARS {
                break;
            }
        }
        out
    }

    fn word(&mut self) -> String {
        let mut out = String::new();
        while let Some(c) = self.peek() {
            if c.is_alphanumeric() || matches!(c, '_' | ':' | '-' | '.' | '+' | '/' | '\'') {
                out.push(c);
                self.at += 1;
            } else {
                break;
            }
        }
        out
    }

    /// A field's value: braced, quoted, a number or a macro, joined by `#`.
    fn value(&mut self, macros: &HashMap<String, String>) -> String {
        let mut out = String::new();
        loop {
            self.skip_space();
            match self.peek() {
                Some('{') => {
                    self.at += 1;
                    out.push_str(&self.balanced('{', '}'));
                }
                Some('"') => {
                    self.at += 1;
                    let mut depth = 0;
                    while let Some(c) = self.peek() {
                        self.at += 1;
                        match c {
                            '\\' => {
                                out.push(c);
                                if let Some(n) = self.peek() {
                                    out.push(n);
                                    self.at += 1;
                                }
                                continue;
                            }
                            '{' => depth += 1,
                            '}' => depth = (depth - 1).max(0),
                            '"' if depth == 0 => break,
                            _ => {}
                        }
                        out.push(c);
                        if out.chars().count() > MAX_VALUE_CHARS {
                            break;
                        }
                    }
                }
                Some(c) if c.is_alphanumeric() => {
                    let w = self.word();
                    match macros.get(&w.to_lowercase()) {
                        Some(v) => out.push_str(v),
                        None => out.push_str(&w),
                    }
                }
                _ => break,
            }
            self.skip_space();
            if self.peek() == Some('#') {
                self.at += 1;
                continue;
            }
            break;
        }
        out
    }
}

/// The sources in a .bib file's text.
pub fn parse(text: &str) -> Imported {
    let mut macros: HashMap<String, String> = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ]
    .iter()
    .zip(MONTHS)
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let mut sc = Scanner {
        cs: text.trim_start_matches('\u{feff}').chars().collect(),
        at: 0,
    };
    let mut out = Imported::default();
    while let Some(c) = sc.peek() {
        sc.at += 1;
        if c != '@' {
            continue;
        }
        sc.skip_space();
        let kind = sc.word().to_lowercase();
        sc.skip_space();
        let (open, close) = match sc.peek() {
            Some('{') => ('{', '}'),
            Some('(') => ('(', ')'),
            _ => {
                out.skipped += 1;
                continue;
            }
        };
        sc.at += 1;
        match kind.as_str() {
            "comment" | "preamble" => {
                sc.balanced(open, close);
                continue;
            }
            "string" => {
                sc.skip_space();
                let name = sc.word().to_lowercase();
                sc.skip_space();
                if sc.peek() == Some('=') {
                    sc.at += 1;
                    let value = sc.value(&macros);
                    if !name.is_empty() {
                        macros.insert(name, clean(&value));
                    }
                }
                // Up to the closing brace.
                while let Some(c) = sc.peek() {
                    sc.at += 1;
                    if c == close {
                        break;
                    }
                }
                continue;
            }
            _ => {}
        }
        // The key, then the fields.
        sc.skip_space();
        let mut key = String::new();
        while let Some(c) = sc.peek() {
            if c == ',' || c == close {
                break;
            }
            key.push(c);
            sc.at += 1;
        }
        let mut fields: Fields = Vec::new();
        let mut closed = false;
        while let Some(c) = sc.peek() {
            sc.skip_space();
            match sc.peek() {
                Some(',') => sc.at += 1,
                Some(c) if c == close => {
                    sc.at += 1;
                    closed = true;
                    break;
                }
                Some(_) => {
                    let name = sc.word().to_lowercase();
                    sc.skip_space();
                    if name.is_empty() || sc.peek() != Some('=') {
                        // Not a field: give up on this entry.
                        break;
                    }
                    sc.at += 1;
                    let value = sc.value(&macros);
                    fields.push((name, value));
                }
                None => break,
            }
            let _ = c;
        }
        if !closed && sc.peek().is_none() && fields.is_empty() {
            out.skipped += 1;
            continue;
        }
        let key = key.trim();
        if out.sources.len() >= limits::MAX_SOURCES {
            out.skipped += 1;
            continue;
        }
        let s = source_from(&kind, key, &fields);
        if s.title.is_empty() && s.authors.is_empty() {
            out.skipped += 1;
            continue;
        }
        out.sources.push(s);
    }
    out
}

// ---- writing ----

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' | '%' | '_' | '#' | '$' | '{' | '}' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
    }
    out
}

/// Web addresses and DOIs are written as they are, but a brace in one would
/// unbalance the field and split the entry when the file is read back, and a
/// backslash would turn the escape in front of the next brace into text.
fn escape_braces(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '{' | '}' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn bib_names(names: &[Name]) -> String {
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
                    // Alone, a name would read as an organization (below).
                    format!("{{{}}}", escape(last))
                } else {
                    format!("{}, {}", escape(last), escape(&rest))
                }
            }
            Name::Org(o) => format!("{{{}}}", escape(o)),
        })
        .collect::<Vec<_>>()
        .join(" and ")
}

fn entry_type(k: SourceKind) -> &'static str {
    match k {
        SourceKind::Book => "book",
        SourceKind::JournalArticle => "article",
        SourceKind::BookChapter => "incollection",
        SourceKind::Conference => "inproceedings",
        SourceKind::Report => "techreport",
        SourceKind::Website | SourceKind::Misc => "misc",
    }
}

/// A key BibTeX can read: no white space, commas, braces, quotes or `#%=`.
fn key(tag: &str) -> String {
    tag.chars()
        .map(|c| {
            if c.is_whitespace() || matches!(c, ',' | '{' | '}' | '"' | '#' | '%' | '=' | '\\') {
                '_'
            } else {
                c
            }
        })
        .collect()
}

/// The sources as a .bib file, in UTF-8: biber, Zotero, JabRef and recent
/// BibTeX setups read that.
pub fn write(sources: &[Source]) -> String {
    let mut out = String::new();
    for s in sources {
        out.push_str(&format!("@{}{{{},\n", entry_type(s.kind), key(&s.tag)));
        let mut put = |name: &str, value: String| {
            if !value.is_empty() {
                out.push_str(&format!("  {name} = {{{value}}},\n"));
            }
        };
        put("author", bib_names(&s.authors));
        put("editor", bib_names(&s.editors));
        put("title", escape(&s.title));
        let container = escape(&s.container);
        match s.kind {
            SourceKind::JournalArticle => put("journal", container),
            SourceKind::BookChapter | SourceKind::Conference => put("booktitle", container),
            SourceKind::Website => put("howpublished", container),
            _ => {}
        }
        put("year", escape(&s.year));
        put("month", escape(&s.month));
        put("day", escape(&s.day));
        put("volume", escape(&s.volume));
        put("number", escape(&s.issue));
        let pages = escape(&s.pages).replace('-', "--");
        put("pages", pages);
        put("edition", escape(&s.edition));
        let publisher = escape(&s.publisher);
        if s.kind == SourceKind::Report {
            put("institution", publisher);
        } else {
            put("publisher", publisher);
        }
        put("address", escape(&s.city));
        put("url", escape_braces(&s.url));
        put("doi", escape_braces(&s.doi));
        put("urldate", escape(&s.accessed));
        out.push_str("}\n\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latex_becomes_text() {
        assert_eq!(clean("{The} Art of \\emph{Writing}"), "The Art of Writing");
        assert_eq!(
            clean(r#"Sch{\"o}n and Se\~{n}or, Jos\'e, {\v S}koda, \c{C}elik"#),
            "Schön and Señor, José, Škoda, Çelik"
        );
        assert_eq!(
            clean(r"Stra\ss e \& caf\'{\i} 50\% off \$5"),
            "Straße & cafí 50% off $5"
        );
        assert_eq!(
            clean("pages 45--67 and a---b"),
            format!("pages 45{EN_DASH}67 and a{EM_DASH}b")
        );
        assert_eq!(
            clean("``Quoted'' text~here"),
            "\u{201C}Quoted\u{201D} text here"
        );
        assert_eq!(clean("  many \n  spaces\t here "), "many spaces here");
        assert_eq!(clean(r"\o{} and \l ód\'z"), "ø and łódź");
    }

    #[test]
    fn names_come_in_either_order_and_organizations_in_braces() {
        let n = names(
            "Smith, Jane Ann and John van der Berg and {World Health Organization} and others",
        );
        assert_eq!(
            n,
            vec![
                Name::Person {
                    last: "Smith".into(),
                    first: "Jane".into(),
                    middle: "Ann".into()
                },
                Name::Person {
                    last: "van der Berg".into(),
                    first: "John".into(),
                    middle: "".into()
                },
                Name::Org("World Health Organization".into()),
            ]
        );
        assert_eq!(names("Plato"), vec![Name::Org("Plato".into())]);
        assert_eq!(
            names("Doe, Jr, John"),
            vec![Name::person("Doe", "John")],
            "Last, Jr, First"
        );
        assert_eq!(names("Sch{\\\"o}n, Ann")[0], Name::person("Schön", "Ann"));
    }

    const SAMPLE: &str = r#"
% a comment line, and text before entries
@comment{ignored @book{notanentry, title={x}}}
@preamble{"\newcommand{\noop}[1]{}"}
@string{jp = "Journal of Prose"}
@string{pub = {Big} # " Press"}

@article{smith20,
  author  = {Smith, Jane A. and Lee, Bo},
  title   = {On {Writing} and \emph{Reading}: a study},
  journal = jp,
  year    = 2020,
  month   = mar,
  volume  = {12},
  number  = "3",
  pages   = {45--67},
  doi     = {https://doi.org/10.1000/xyz},
}

@book{craft,
  author = "Ann Writer",
  title = {The Craft},
  publisher = pub,
  address = {Boston},
  date = {2018-05-04},
  edition = {2},
}

@incollection(chap,
  author = {Lee, Bo},
  editor = {Park, Sam and Kim, Joo},
  title = {Voice},
  booktitle = {Handbook of Style},
  pages = {10--20}, year = {2019}
)

@online{site,
  author = {{World Health Organization}},
  title = {Healthy diet},
  url = {https://example.org/diet},
  urldate = {2021-02-03},
  organization = {WHO}
}

@misc{web, title = {A page}, howpublished = {\url{https://example.org/p}}}
@misc{plain, title = {Just a note}}
@phdthesis{thesis, author = {Doe, Jan}, title = {A thesis}, school = {MIT}, year = {2010}}
@book{broken, author = {No close
"#;

    #[test]
    fn a_real_looking_file_is_read() {
        let got = parse(SAMPLE);
        let by = |k: &str| {
            got.sources.iter().find(|s| s.tag == k).unwrap_or_else(|| {
                panic!(
                    "{k} missing in {:?}",
                    got.sources.iter().map(|s| &s.tag).collect::<Vec<_>>()
                )
            })
        };
        let s = by("smith20");
        assert_eq!(s.kind, SourceKind::JournalArticle);
        assert_eq!(s.title, "On Writing and Reading: a study");
        assert_eq!(s.container, "Journal of Prose", "a macro");
        assert_eq!((s.year.as_str(), s.month.as_str()), ("2020", "March"));
        assert_eq!(
            (s.volume.as_str(), s.issue.as_str(), s.pages.as_str()),
            ("12", "3", "45-67")
        );
        assert_eq!(s.doi, "10.1000/xyz");
        assert_eq!(s.authors.len(), 2);
        let b = by("craft");
        assert_eq!(b.kind, SourceKind::Book);
        assert_eq!(b.publisher, "Big Press", "a join of a brace and a quote");
        assert_eq!(
            (b.year.as_str(), b.month.as_str(), b.day.as_str()),
            ("2018", "May", "4")
        );
        assert_eq!(b.authors, vec![Name::person("Writer", "Ann")]);
        let c = by("chap");
        assert_eq!(
            c.kind,
            SourceKind::BookChapter,
            "parentheses open an entry too"
        );
        assert_eq!(c.container, "Handbook of Style");
        assert_eq!(c.editors.len(), 2);
        let w = by("site");
        assert_eq!(w.kind, SourceKind::Website);
        assert_eq!(
            w.authors,
            vec![Name::Org("World Health Organization".into())]
        );
        assert_eq!(
            (w.container.as_str(), w.accessed.as_str()),
            ("WHO", "2021-02-03")
        );
        let m = by("web");
        assert_eq!(m.kind, SourceKind::Website, "a misc with an address");
        assert_eq!(m.url, "https://example.org/p");
        assert_eq!(by("plain").kind, SourceKind::Misc);
        let t = by("thesis");
        assert_eq!((t.kind, t.publisher.as_str()), (SourceKind::Report, "MIT"));
        // The comment and preamble are not entries, and the broken last one
        // is still read as far as it goes or counted.
        assert!(!got.sources.iter().any(|s| s.tag == "notanentry"));
        assert!(got.sources.len() >= 8);
    }

    #[test]
    fn damaged_input_never_panics_and_counts_what_it_skips() {
        for bad in [
            "",
            "@",
            "@article",
            "@article{",
            "@article{k,",
            "@article{k, title",
            "@article{k, title =",
            "@article{k, title = {unclosed",
            "@article{k, title = \"unclosed",
            "@{x}",
            "@article{,}",
            "@string{",
            "@string{a = }",
            "}}}}{{{{",
            "@book{k, title = {a} # }",
            "\u{feff}@book{k, title={bom}}",
        ] {
            let _ = parse(bad);
        }
        let got = parse("\u{feff}@book{k, title={bom}}");
        assert_eq!(got.sources.len(), 1);
        let got = parse("@article{,}\n@book{k, title={ok}}");
        assert_eq!(got.sources.len(), 1);
        assert_eq!(got.skipped, 1);
        // A huge value is cut, not slow.
        let huge = format!("@book{{k, title = {{{}}}}}", "x".repeat(2_000_000));
        let got = parse(&huge);
        assert!(
            got.sources
                .iter()
                .all(|s| s.title.chars().count() <= limits::MAX_SOURCE_FIELD)
        );
    }

    #[test]
    fn the_source_limit_is_kept() {
        let text: String = (0..limits::MAX_SOURCES + 5)
            .map(|i| format!("@misc{{k{i}, title={{t}}}}\n"))
            .collect();
        let got = parse(&text);
        assert_eq!(got.sources.len(), limits::MAX_SOURCES);
        assert_eq!(got.skipped, 5);
    }

    #[test]
    fn sources_survive_writing_and_reading_a_bib_file() {
        let sources = parse(SAMPLE).sources;
        let text = write(&sources);
        let back = parse(&text);
        assert_eq!(back.skipped, 0, "{text}");
        assert_eq!(back.sources.len(), sources.len());
        for (a, b) in sources.iter().zip(&back.sources) {
            assert_eq!(a.tag, b.tag);
            assert_eq!(a.kind, b.kind, "{}", a.tag);
            assert_eq!(a.authors, b.authors, "{}", a.tag);
            assert_eq!(a.title, b.title, "{}", a.tag);
            assert_eq!(
                (&a.year, &a.pages, &a.volume),
                (&b.year, &b.pages, &b.volume)
            );
            assert_eq!(
                (&a.container, &a.publisher, &a.doi),
                (&b.container, &b.publisher, &b.doi)
            );
        }
    }

    #[test]
    fn special_characters_are_escaped_and_keys_are_safe() {
        let mut s = Source::new("a b,c{d}", SourceKind::Book);
        s.title = "R&D 100% of {braces} #1 $5 a_b".into();
        s.authors = vec![
            Name::Org("Smith, Jones & Co".into()),
            Name::person("Plato", ""),
        ];
        s.pages = "1-2".into();
        let text = write(&[s.clone()]);
        assert!(text.starts_with("@book{a_b_c_d_,"), "{text}");
        assert!(text.contains(r"R\&D 100\% of \{braces\} \#1 \$5 a\_b"));
        assert!(text.contains("pages = {1--2}"));
        let back = parse(&text);
        assert_eq!(back.sources.len(), 1);
        let b = &back.sources[0];
        assert_eq!(b.title, s.title);
        assert_eq!(b.authors[0], Name::Org("Smith, Jones & Co".into()));
        assert_eq!(b.pages, "1-2");
    }

    #[test]
    fn braces_in_an_address_or_doi_keep_the_entry_whole() {
        let mut s = Source::new("web", SourceKind::Website);
        s.title = "A page".into();
        s.url = "https://example.org/a{b".into();
        s.doi = "10.1000/x}y @misc{z, title = {q".into();
        let text = write(&[s.clone()]);
        let back = parse(&text);
        assert_eq!(back.sources.len(), 1, "{text}");
        assert_eq!(back.sources[0].url, "https://example.org/a{b");

        // A backslash before a brace must not read as an escaped backslash.
        s.title = r"a\}b".into();
        s.url = r"x\}".into();
        let back = parse(&write(&[s.clone()]));
        assert_eq!(back.sources.len(), 1);
        assert_eq!(back.sources[0].title, s.title);
        assert_eq!(back.sources[0].url, s.url);
    }
}
