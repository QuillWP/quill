//! IEEE: numbered citations like [1], and a reference list in the order the
//! text first cites the works, each with its number in brackets.

use crate::bibstyle::{
    Context, Piece, Rich, curly, edition_text, ends_with_stop, initials, link_text, page_range,
    short_title, title_key,
};
use crate::sources::{CitationEntry, Name, Source, SourceKind};

const EN_DASH: char = '\u{2013}';

/// Cited sources in the order of their first citation, the others after
/// them by author.
pub(crate) fn sort_key(order: &[String], s: &Source) -> (String, String, String) {
    let at = order.iter().position(|t| *t == s.tag).unwrap_or(99_999_999);
    let who = if s.authors.is_empty() {
        title_key(&s.title)
    } else {
        crate::bibstyle::author_key(s).replace('\t', " ")
    };
    (format!("{at:08}"), who, title_key(&s.title))
}

fn number(ctx: &Context, tag: &str) -> Option<usize> {
    ctx.order.iter().position(|t| t == tag).map(|i| i + 1)
}

/// IEEE's abbreviation of a month name.
fn month(m: &str) -> String {
    match m.trim().to_lowercase().as_str() {
        "january" => "Jan.",
        "february" => "Feb.",
        "march" => "Mar.",
        "april" => "Apr.",
        "june" => "Jun.",
        "july" => "Jul.",
        "august" => "Aug.",
        "september" => "Sep.",
        "october" => "Oct.",
        "november" => "Nov.",
        "december" => "Dec.",
        _ => return m.trim().to_string(),
    }
    .to_string()
}

/// "J. A. Smith".
fn name(n: &Name) -> String {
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
                format!("{i} {last}")
            }
        }
        Name::Org(o) => o.clone(),
    }
}

fn names_list(list: &[Name]) -> String {
    let all: Vec<String> = list.iter().map(name).collect();
    match all.len() {
        0 => String::new(),
        1 => all[0].clone(),
        2 => format!("{} and {}", all[0], all[1]),
        n if n <= 6 => format!("{}, and {}", all[..n - 1].join(", "), all[n - 1]),
        _ => format!("{} et al.", all[0]),
    }
}

/// [1], [1, p. 12], [1], [2] or [1]\u{2013}[3] for several.
pub(crate) fn citation(ctx: &Context, entries: &[(&CitationEntry, Option<&Source>)]) -> String {
    if entries.is_empty() {
        return "[?]".into();
    }
    if let [(e, Some(s))] = entries {
        let Some(n) = number(ctx, &s.tag) else {
            return "[?]".into();
        };
        let mut inner = n.to_string();
        if !e.pages.trim().is_empty() {
            let p = page_range(&e.pages);
            let label = if p.contains([EN_DASH, '-', ',']) {
                "pp."
            } else {
                "p."
            };
            inner = format!("{inner}, {label} {p}");
        }
        let suffix = e.suffix.trim();
        if !suffix.is_empty() {
            let glue = if suffix.starts_with([',', ';', '.']) {
                ""
            } else {
                ", "
            };
            inner = format!("{inner}{glue}{suffix}");
        }
        let text = format!("[{inner}]");
        return if e.prefix.trim().is_empty() {
            text
        } else {
            format!("{} {text}", e.prefix.trim())
        };
    }
    let mut nums: Vec<usize> = entries
        .iter()
        .filter_map(|(_, s)| s.and_then(|s| number(ctx, &s.tag)))
        .collect();
    let missing = entries.len() - nums.len();
    nums.sort_unstable();
    nums.dedup();
    let mut parts: Vec<String> = Vec::new();
    let mut i = 0;
    while i < nums.len() {
        let mut j = i;
        while j + 1 < nums.len() && nums[j + 1] == nums[j] + 1 {
            j += 1;
        }
        if j - i >= 2 {
            parts.push(format!("[{}]{EN_DASH}[{}]", nums[i], nums[j]));
        } else {
            parts.extend(nums[i..=j].iter().map(|n| format!("[{n}]")));
        }
        i = j + 1;
    }
    parts.extend((0..missing).map(|_| "[?]".to_string()));
    parts.join(", ")
}

/// A title in quotation marks with the comma that follows it inside.
fn quoted(title: &str) -> String {
    if title.ends_with(['?', '!']) {
        curly(title)
    } else {
        curly(&format!("{},", title.trim_end_matches([',', '.'])))
    }
}

/// The values every IEEE entry computes before its kind's own layout.
struct Parts<'a> {
    title: &'a str,
    date: String,
    pages: String,
    pp: &'static str,
    place: String,
    edition: String,
}

pub(crate) fn entry(ctx: &Context, s: &Source) -> Vec<Piece> {
    let mut r = Rich::default();
    r.t(&match number(ctx, &s.tag) {
        Some(n) => format!("[{n}] "),
        None => "[?] ".into(),
    });
    let by = names_list(&s.authors);
    if !by.is_empty() {
        r.t(&by);
        r.t(", ");
    }
    let title = s.title.trim();
    let date = [month(&s.month), s.year.trim().to_string()]
        .into_iter()
        .filter(|x| !x.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let pages = page_range(&s.pages);
    let pp = if pages.contains([EN_DASH, '-', ',']) {
        "pp."
    } else {
        "p."
    };
    let place = match (s.city.trim(), s.publisher.trim()) {
        ("", "") => String::new(),
        ("", p) => p.to_string(),
        (c, "") => c.to_string(),
        (c, p) => format!("{c}: {p}"),
    };
    let edition = edition_text(&s.edition);
    let mut link = if s.kind == SourceKind::JournalArticle && !s.doi.trim().is_empty() {
        String::new()
    } else {
        link_text(s, false)
    };
    let p = &Parts {
        title,
        date,
        pages,
        pp,
        place,
        edition,
    };
    match s.kind {
        SourceKind::Book | SourceKind::Misc => book_or_misc(ctx, &mut r, s, p),
        SourceKind::Report => report(&mut r, s, p),
        SourceKind::JournalArticle => journal_article(&mut r, s, p),
        SourceKind::BookChapter => book_chapter(&mut r, s, p),
        SourceKind::Conference => conference(&mut r, s, p),
        SourceKind::Website => website(&mut r, s, p, &mut link),
    }
    if !link.is_empty() {
        r.t(&format!(
            "{}{link}",
            if r.0
                .last()
                .is_some_and(|p| !p.italic && ends_with_stop(&p.text))
            {
                " "
            } else {
                ", "
            }
        ));
        if !s.accessed.trim().is_empty() {
            r.t(&format!(" (accessed {})", s.accessed.trim()));
        }
    }
    let mut out = r.finish();
    match out.last_mut() {
        Some(last) if last.italic => out.push(Piece::plain(".")),
        Some(last) => {
            last.text = last.text.trim_end().to_string();
            if !ends_with_stop(&last.text) {
                last.text.push('.');
            }
        }
        None => {}
    }
    let _ = short_title;
    out
}

fn book_or_misc(ctx: &Context, r: &mut Rich, s: &Source, p: &Parts) {
    if p.title.is_empty() {
        r.0.clear();
        r.t(&format!(
            "[{}] ",
            number(ctx, &s.tag).map_or("?".into(), |n| n.to_string())
        ));
    } else {
        r.i(p.title);
    }
    let tail = match (p.place.is_empty(), p.date.is_empty()) {
        (true, true) => String::new(),
        (false, true) => p.place.clone(),
        (true, false) => p.date.clone(),
        (false, false) => format!("{}, {}", p.place, p.date),
    };
    if !p.edition.is_empty() {
        r.t(&format!(", {}", p.edition));
        if !tail.is_empty() {
            r.t(&format!(" {tail}"));
        }
    } else if !tail.is_empty() {
        r.t(&format!(". {tail}"));
    }
}

fn report(r: &mut Rich, s: &Source, p: &Parts) {
    if !p.title.is_empty() {
        r.t(&format!("{} ", quoted(p.title)));
    }
    let mut bits: Vec<String> = [s.publisher.trim(), s.city.trim()]
        .into_iter()
        .filter(|b| !b.is_empty())
        .map(str::to_string)
        .collect();
    bits.push(match s.issue.trim() {
        "" => "Rep.".into(),
        n => format!("Rep. {n}"),
    });
    if !p.date.is_empty() {
        bits.push(p.date.clone());
    }
    r.t(&bits.join(", "));
}

fn journal_article(r: &mut Rich, s: &Source, p: &Parts) {
    if !p.title.is_empty() {
        r.t(&format!("{} ", quoted(p.title)));
    }
    if !s.container.trim().is_empty() {
        r.i(s.container.trim());
    }
    for (label, value) in [("vol.", s.volume.trim()), ("no.", s.issue.trim())] {
        if !value.is_empty() {
            r.t(&format!(", {label} {value}"));
        }
    }
    if !p.pages.is_empty() {
        r.t(&format!(", {} {}", p.pp, p.pages));
    }
    if !p.date.is_empty() {
        r.t(&format!(", {}", p.date));
    }
    if !s.doi.trim().is_empty() {
        r.t(&format!(", doi: {}", crate::sources::bare_doi(&s.doi)));
    }
}

fn book_chapter(r: &mut Rich, s: &Source, p: &Parts) {
    if !p.title.is_empty() {
        r.t(&format!("{} ", quoted(p.title)));
    }
    r.t("in ");
    r.i(s.container.trim());
    if !s.editors.is_empty() {
        let eds = if s.editors.len() == 1 { "Ed." } else { "Eds." };
        r.t(&format!(", {}, {eds}", names_list(&s.editors)));
    }
    if !p.edition.is_empty() {
        r.t(&format!(", {}", p.edition));
    }
    if !p.place.is_empty() {
        // "Eds." already has its period.
        let stopped =
            r.0.last()
                .is_some_and(|p| !p.italic && ends_with_stop(&p.text));
        r.t(&format!("{} {}", if stopped { "" } else { "." }, p.place));
    }
    if !p.date.is_empty() {
        r.t(&format!(", {}", p.date));
    }
    if !p.pages.is_empty() {
        r.t(&format!(", {} {}", p.pp, p.pages));
    }
}

fn conference(r: &mut Rich, s: &Source, p: &Parts) {
    if !p.title.is_empty() {
        r.t(&format!("{} ", quoted(p.title)));
    }
    r.t("in ");
    r.i(s.container.trim());
    for b in [s.city.trim(), p.date.as_str()] {
        if !b.is_empty() {
            r.t(&format!(", {b}"));
        }
    }
    if !p.pages.is_empty() {
        r.t(&format!(", {} {}", p.pp, p.pages));
    }
}

fn website(r: &mut Rich, s: &Source, p: &Parts, link: &mut String) {
    if !p.title.is_empty() {
        r.t(&format!("{} ", quoted(p.title)));
    }
    let site = s.container.trim();
    if !site.is_empty() {
        r.t(&crate::bibstyle::stop(site));
        r.t(" ");
    }
    // The address follows the site name directly.
    r.t(&std::mem::take(link));
    if !s.accessed.trim().is_empty() {
        r.t(&format!(" (accessed {})", s.accessed.trim()));
    }
}
