//! MLA 9: citations like (Smith 12) and a Works Cited list of entries made
//! of the author, the title and the "container" (journal, book, web site)
//! with its details, separated by commas.

use crate::bibstyle::{
    Context, Piece, Rich, Shorten, curly, edition_text, ends_with_stop, link_text,
    plain_first_last, plain_last_first, short_page_range, short_title, title_key,
};
use crate::sources::{CitationEntry, Name, Source, SourceKind};

const EN_DASH: char = '\u{2013}';

pub(crate) fn sort_key(s: &Source) -> (String, String, String) {
    let who = if s.authors.is_empty() {
        title_key(&s.title)
    } else {
        crate::bibstyle::author_key(s).replace('\t', " ")
    };
    (who, String::new(), title_key(&s.title))
}

/// MLA's abbreviation of a month name (May, June and July are in full).
fn month(m: &str) -> String {
    match m.trim().to_lowercase().as_str() {
        "january" => "Jan.",
        "february" => "Feb.",
        "march" => "Mar.",
        "april" => "Apr.",
        "august" => "Aug.",
        "september" => "Sept.",
        "october" => "Oct.",
        "november" => "Nov.",
        "december" => "Dec.",
        _ => return m.trim().to_string(),
    }
    .to_string()
}

/// "5 Mar. 2021", "Mar. 2021" or "2021".
fn date(s: &Source, with_day: bool) -> String {
    let mut parts = Vec::new();
    if with_day && !s.day.trim().is_empty() && !s.month.trim().is_empty() {
        parts.push(s.day.trim().to_string());
    }
    if !s.month.trim().is_empty() {
        parts.push(month(&s.month));
    }
    if !s.year.trim().is_empty() {
        parts.push(s.year.trim().to_string());
    }
    parts.join(" ")
}

fn authors(list: &[Name]) -> String {
    match list {
        [] => String::new(),
        [a] => plain_last_first(a),
        [a, b] => format!("{}, and {}", plain_last_first(a), plain_first_last(b)),
        [a, ..] => format!("{}, et al.", plain_last_first(a)),
    }
}

fn cite_authors(list: &[Name]) -> String {
    match list {
        [] => String::new(),
        [a] => a.family().to_string(),
        [a, b] => format!("{} and {}", a.family(), b.family()),
        [a, ..] => format!("{} et al.", a.family()),
    }
}

/// "Sam Park and Joo Kim" for the editors of a book.
fn editors(list: &[Name]) -> String {
    match list {
        [] => String::new(),
        [a] => plain_first_last(a),
        [a, b] => format!("{} and {}", plain_first_last(a), plain_first_last(b)),
        [a, ..] => format!("{} et al.", plain_first_last(a)),
    }
}

pub(crate) fn citation(entries: &[(&CitationEntry, Option<&Source>)]) -> String {
    if entries.is_empty() {
        return "(?)".into();
    }
    let mut shown = Vec::new();
    for (e, src) in entries {
        let Some(s) = src else {
            shown.push(format!("{}?", e.tag));
            continue;
        };
        let mut words: Vec<String> = Vec::new();
        if !e.prefix.trim().is_empty() {
            words.push(e.prefix.trim().to_string());
        }
        if !e.no_author {
            if s.authors.is_empty() {
                words.push(short_title(s));
            } else {
                words.push(cite_authors(&s.authors));
            }
        }
        if !e.pages.trim().is_empty() {
            words.push(short_page_range(&e.pages, Shorten::Mla));
        }
        let mut text = words.join(" ");
        let suffix = e.suffix.trim();
        if !suffix.is_empty() {
            let glue = if suffix.starts_with([',', ';', '.']) {
                ""
            } else {
                ", "
            };
            text = format!("{text}{glue}{suffix}");
        }
        shown.push(text);
    }
    format!("({})", shown.join("; "))
}

/// The container's details, one after another with commas, ending the
/// entry with a period.
fn elements(r: &mut Rich, items: Vec<Vec<Piece>>) {
    let mut first = true;
    for item in items
        .into_iter()
        .filter(|i| i.iter().any(|p| !p.text.is_empty()))
    {
        if !first {
            r.t(", ");
        }
        first = false;
        for p in item {
            if p.italic {
                r.i(&p.text);
            } else {
                r.t(&p.text);
            }
        }
    }
}

fn plain(t: &str) -> Vec<Piece> {
    if t.is_empty() {
        Vec::new()
    } else {
        vec![Piece::plain(t)]
    }
}

fn labeled(label: &str, value: &str) -> Vec<Piece> {
    if value.trim().is_empty() {
        Vec::new()
    } else {
        plain(&format!("{label} {}", value.trim()))
    }
}

pub(crate) fn entry(_ctx: &Context, s: &Source) -> Vec<Piece> {
    let mut r = Rich::default();
    let by = authors(&s.authors);
    let title = s.title.trim();
    let whole = matches!(
        s.kind,
        SourceKind::Book | SourceKind::Report | SourceKind::Misc
    );
    let mut title_done = false;
    if !by.is_empty() {
        r.t(&crate::bibstyle::stop(&by));
        r.t(" ");
    }
    // The title of a whole work is italic; a part's is in quotation marks
    // with its period inside.
    if !title.is_empty() {
        if whole {
            r.i(title);
            if !ends_with_stop(title) {
                r.t(".");
            }
        } else {
            r.t(&curly(&crate::bibstyle::stop(title)));
        }
        r.t(" ");
        title_done = true;
    }
    let _ = title_done;
    let url = link_text(s, true);
    let publisher = s.publisher.trim();
    let year = date(s, false);
    let mut items: Vec<Vec<Piece>> = Vec::new();
    match s.kind {
        SourceKind::Book | SourceKind::Report | SourceKind::Misc => {
            items.push(plain(&edition_text(&s.edition)));
            items.push(plain(publisher));
            items.push(plain(&year));
            items.push(plain(&url));
        }
        SourceKind::JournalArticle => {
            items.push(if s.container.trim().is_empty() {
                vec![]
            } else {
                vec![Piece::italic(s.container.trim())]
            });
            items.push(labeled("vol.", &s.volume));
            items.push(labeled("no.", &s.issue));
            items.push(plain(&date(s, false)));
            items.push(labeled(
                if s.pages.contains(['-', EN_DASH, ',']) {
                    "pp."
                } else {
                    "p."
                },
                &short_page_range(&s.pages, Shorten::Mla),
            ));
            items.push(plain(&url));
        }
        SourceKind::BookChapter | SourceKind::Conference => {
            items.push(if s.container.trim().is_empty() {
                vec![]
            } else {
                vec![Piece::italic(s.container.trim())]
            });
            if s.kind == SourceKind::BookChapter && !s.editors.is_empty() {
                items.push(plain(&format!("edited by {}", editors(&s.editors))));
            }
            items.push(plain(&edition_text(&s.edition)));
            items.push(plain(publisher));
            items.push(plain(&year));
            items.push(labeled(
                if s.pages.contains(['-', EN_DASH, ',']) {
                    "pp."
                } else {
                    "p."
                },
                &short_page_range(&s.pages, Shorten::Mla),
            ));
            items.push(plain(&url));
        }
        SourceKind::Website => {
            let site = s.container.trim();
            let same = !by.is_empty() && crate::bibstyle::stop(site) == crate::bibstyle::stop(&by);
            if !site.is_empty() && !same {
                items.push(vec![Piece::italic(site)]);
            }
            // The publisher too, unless it is the site or the author again.
            let shown = |t: &str| crate::bibstyle::stop(t).to_lowercase();
            if !publisher.is_empty()
                && shown(publisher) != shown(site)
                && shown(publisher) != shown(&by)
            {
                items.push(plain(publisher));
            }
            items.push(plain(&date(s, true)));
            items.push(plain(&url));
        }
    }
    elements(&mut r, items);
    let mut pieces = r.finish();
    if let Some(last) = pieces.last_mut() {
        last.text = last.text.trim_end().to_string();
    }
    // Close the entry: a period, outside any italics.
    match pieces.last_mut() {
        Some(last) if last.italic => pieces.push(Piece::plain(".")),
        Some(last) if !ends_with_stop(&last.text) => last.text.push('.'),
        _ => {}
    }
    let mut r = Rich(pieces);
    if s.kind == SourceKind::Website && !s.accessed.trim().is_empty() {
        r.t(&format!(" Accessed {}.", s.accessed.trim()));
    }
    let mut out = r.finish();
    // A trailing space before an empty list of details.
    if let Some(last) = out.last_mut() {
        last.text = last.text.trim_end().to_string();
    }
    out
}
