//! Chicago author-date (17th edition): citations like (Smith 2020, 12) and a
//! reference list of Author. Year. Title. Place: Publisher.

use crate::bibstyle::{
    Context, Piece, Rich, Shorten, curly, edition_text, ends_with_stop, link_text,
    plain_first_last, plain_last_first, short_page_range, short_title, stop, title_key,
};
use crate::sources::{CitationEntry, Name, Source, SourceKind};

pub(crate) fn sort_key(s: &Source) -> (String, String, String) {
    let who = if s.authors.is_empty() {
        title_key(&s.title)
    } else {
        crate::bibstyle::author_key(s).replace('\t', " ")
    };
    (who, s.year.trim().to_lowercase(), title_key(&s.title))
}

/// Smith and Lee; Smith, Lee, and Park; Smith et al.
fn cite_authors(list: &[Name]) -> String {
    match list {
        [] => String::new(),
        [a] => a.family().to_string(),
        [a, b] => format!("{} and {}", a.family(), b.family()),
        [a, b, c] => format!("{}, {}, and {}", a.family(), b.family(), c.family()),
        [a, ..] => format!("{} et al.", a.family()),
    }
}

/// Reference list names: the first inverted, the rest as written; past ten,
/// the first seven and "et al.".
fn authors(list: &[Name]) -> String {
    let shown: Vec<String> = if list.len() > 10 {
        list.iter()
            .take(7)
            .enumerate()
            .map(|(k, n)| {
                if k == 0 {
                    plain_last_first(n)
                } else {
                    plain_first_last(n)
                }
            })
            .collect()
    } else {
        list.iter()
            .enumerate()
            .map(|(k, n)| {
                if k == 0 {
                    plain_last_first(n)
                } else {
                    plain_first_last(n)
                }
            })
            .collect()
    };
    let more = list.len() > 10;
    match (shown.len(), more) {
        (0, _) => String::new(),
        (1, _) => shown[0].clone(),
        (2, false) => format!("{}, and {}", shown[0], shown[1]),
        (n, false) => format!("{}, and {}", shown[..n - 1].join(", "), shown[n - 1]),
        (_, true) => format!("{}, et al.", shown.join(", ")),
    }
}

fn editors(list: &[Name]) -> String {
    let names: Vec<String> = list.iter().map(plain_first_last).collect();
    match names.len() {
        0 => String::new(),
        1 => names[0].clone(),
        2 => format!("{} and {}", names[0], names[1]),
        n => format!("{}, and {}", names[..n - 1].join(", "), names[n - 1]),
    }
}

pub(crate) fn citation(ctx: &Context, entries: &[(&CitationEntry, Option<&Source>)]) -> String {
    if entries.is_empty() {
        return "(?)".into();
    }
    let mut shown = Vec::new();
    for (e, src) in entries {
        let Some(s) = src else {
            shown.push(format!("{}?", e.tag));
            continue;
        };
        let mut head: Vec<String> = Vec::new();
        if !e.prefix.trim().is_empty() {
            head.push(e.prefix.trim().to_string());
        }
        if !e.no_author {
            head.push(if s.authors.is_empty() {
                short_title(s)
            } else {
                cite_authors(&s.authors)
            });
        }
        if !e.no_year {
            head.push(crate::bibstyle::marked_year(ctx, s));
        }
        let mut text = head.join(" ");
        if !e.pages.trim().is_empty() {
            text = format!("{text}, {}", short_page_range(&e.pages, Shorten::Chicago));
        }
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

pub(crate) fn entry(ctx: &Context, s: &Source) -> Vec<Piece> {
    let mut r = Rich::default();
    let by = authors(&s.authors);
    let title = s.title.trim();
    let whole = matches!(
        s.kind,
        SourceKind::Book | SourceKind::Report | SourceKind::Misc
    );
    let mut title_done = false;
    // With no author the title takes its place, before the year.
    if !by.is_empty() {
        r.t(&stop(&by));
    } else if !title.is_empty() {
        if whole {
            r.i(title);
            if !ends_with_stop(title) {
                r.t(".");
            }
        } else {
            r.t(&curly(&stop(title)));
        }
        title_done = true;
    }
    r.t(&format!(" {}.", crate::bibstyle::marked_year(ctx, s)));
    let place = {
        let (city, publisher) = (s.city.trim(), s.publisher.trim());
        match (city.is_empty(), publisher.is_empty()) {
            (false, false) => format!("{city}: {publisher}"),
            (true, false) => publisher.to_string(),
            (false, true) => city.to_string(),
            _ => String::new(),
        }
    };
    let pages = short_page_range(&s.pages, Shorten::Chicago);
    match s.kind {
        SourceKind::Book | SourceKind::Report | SourceKind::Misc => {
            if !title_done && !title.is_empty() {
                r.t(" ");
                r.i(title);
                if !ends_with_stop(title) {
                    r.t(".");
                }
            }
            let ed = edition_text(&s.edition);
            if !ed.is_empty() {
                r.t(&format!(" {ed}"));
            }
            if !place.is_empty() {
                r.t(&format!(" {}", stop(&place)));
            }
        }
        SourceKind::JournalArticle => {
            if !title_done && !title.is_empty() {
                r.t(&format!(" {}", curly(&stop(title))));
            }
            if !s.container.trim().is_empty() {
                r.t(" ");
                r.i(s.container.trim());
                if !s.volume.trim().is_empty() {
                    r.t(&format!(" {}", s.volume.trim()));
                }
                if !s.issue.trim().is_empty() {
                    r.t(&format!(" ({})", s.issue.trim()));
                }
                if !pages.is_empty() {
                    r.t(&format!(": {pages}"));
                }
                r.t(".");
            }
        }
        SourceKind::BookChapter | SourceKind::Conference => {
            if !title_done && !title.is_empty() {
                r.t(&format!(" {}", curly(&stop(title))));
            }
            if !s.container.trim().is_empty() {
                r.t(" In ");
                r.i(s.container.trim());
                if s.kind == SourceKind::BookChapter && !s.editors.is_empty() {
                    r.t(&format!(", edited by {}", editors(&s.editors)));
                }
                let ed = edition_text(&s.edition);
                if s.kind == SourceKind::BookChapter && !ed.is_empty() {
                    r.t(&format!(", {ed}"));
                }
                if !pages.is_empty() {
                    r.t(&format!(", {pages}"));
                }
                // "2nd ed." already ends with its period.
                if !r
                    .0
                    .last()
                    .is_some_and(|p| !p.italic && ends_with_stop(&p.text))
                {
                    r.t(".");
                }
            }
            if !place.is_empty() {
                r.t(&format!(" {}", stop(&place)));
            }
        }
        SourceKind::Website => {
            if !title_done && !title.is_empty() {
                r.t(&format!(" {}", curly(&stop(title))));
            }
            let site = s.container.trim();
            if !site.is_empty() && stop(site) != stop(&by) {
                r.t(&format!(" {}", stop(site)));
            }
            if !s.accessed.trim().is_empty() {
                r.t(&format!(" Accessed {}.", s.accessed.trim()));
            }
        }
    }
    let link = link_text(s, false);
    if !link.is_empty() {
        r.t(&format!(" {link}."));
    }
    let mut out = r.finish();
    if let Some(first) = out.first_mut() {
        first.text = first.text.trim_start().to_string();
    }
    out
}
