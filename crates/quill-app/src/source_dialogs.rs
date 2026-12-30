//! Insert > Citation, Insert > Manage Sources and Insert > Bibliography.
//!
//! Manage Sources lists the document's sources with New, Edit and Delete.
//! New and Edit open the source editor. Insert Citation picks a source from
//! that list and adds the pages, prefix and suffix. Insert Bibliography
//! asks which sources to include and which style to use. The layouts are
//! Quill's own: the
//! original had nothing like them.

use crate::build_info::{APP_NAME, app_text};
use quill_base::canvas::Rect;
use quill_base::commands::Cmd;
use quill_core::bibstyle::BibStyle;
use quill_core::sources::{self, BibliographyOptions, Citation, CitationEntry, Source, SourceKind};
use quill_view::docview::DocView;
use quill_widgets::dialog::Dialog;

const KIND_NAMES: [&str; 7] = [
    "Book",
    "Journal Article",
    "Book Section",
    "Conference Paper",
    "Report",
    "Web Site",
    "Other",
];

fn kind_index(kind: SourceKind) -> usize {
    SourceKind::ALL
        .iter()
        .position(|k| *k == kind)
        .unwrap_or_default()
}

/// The text fields of a `Source`, in the order `Source::fields_mut` has them,
/// by dialog item id. Fields the dialog does not show keep their value.
const FIELD_IDS: [&str; 14] = [
    "title",
    "container",
    "year",
    "month",
    "day",
    "volume",
    "issue",
    "pages",
    "edition",
    "publisher",
    "city",
    "url",
    "doi",
    "accessed",
];

/// What the source editor started from.
#[derive(Clone, Debug)]
pub struct SourceEdit {
    /// The source being changed, or None for a new one.
    pub original: Option<Source>,
}

/// What Insert Citation started from, and what it has gathered so far.
#[derive(Clone, Debug)]
pub struct CitationState {
    /// The citation being changed, if this edits one already in the text.
    pub editing: Option<u32>,
    /// The tag of each source in the list, in the order shown.
    pub tags: Vec<String>,
    /// Sources already added to this citation with Add Another, each with
    /// the details typed for it. The one in the fields comes after them.
    pub staged: Vec<CitationEntry>,
    /// The entry whose details the fields were filled from, to keep text
    /// the person did not change exactly as it was.
    pub loaded: Option<CitationEntry>,
}

/// The sources in the order the lists show them: by first author, then
/// year, then title.
pub fn sorted_sources(view: &DocView) -> Vec<&Source> {
    let style = view.doc.props.citation_style;
    let mut v: Vec<&Source> = view.doc.sources.iter().collect();
    v.sort_by_cached_key(|s| quill_core::bibstyle::sort_key(style, &[], s));
    v
}

/// One source as a row of a list.
fn row(view: &DocView, s: &Source) -> String {
    let who = match s.authors.first() {
        Some(n) => n.family().to_string(),
        None if !s.title.is_empty() => s.title.clone(),
        None => s.tag.clone(),
    };
    let year = if s.year.trim().is_empty() {
        "n.d."
    } else {
        s.year.trim()
    };
    let title = if s.authors.is_empty() || s.title.is_empty() {
        String::new()
    } else {
        format!(" - {}", s.title)
    };
    let cited = if view.doc.is_cited(&s.tag) {
        "  (cited)"
    } else {
        ""
    };
    format!("{who}, {year}{title}  [{}]{cited}", s.tag)
}

fn rows(view: &DocView) -> (Vec<String>, Vec<String>) {
    let sorted = sorted_sources(view);
    (
        sorted.iter().map(|s| row(view, s)).collect(),
        sorted.iter().map(|s| s.tag.clone()).collect(),
    )
}

// ---- Manage Sources ----

pub fn manage(view: &DocView) -> Dialog {
    let mut d = Dialog::new(Cmd::ManageSources.title(), 470.0, 270.0);
    d.list(
        "list",
        Vec::new(),
        0,
        Rect::new(12.0, 12.0, 446.0, 190.0),
        Some("edit"),
    );
    d.button("new", "New\u{2026}", 12.0, 210.0, 84.0, false);
    d.button("edit", "Edit\u{2026}", 102.0, 210.0, 84.0, false);
    d.button("delete", "Delete", 192.0, 210.0, 84.0, false);
    d.button("import", "Import\u{2026}", 282.0, 210.0, 84.0, false);
    d.button("export", "Export\u{2026}", 372.0, 210.0, 84.0, false);
    d.text("Style:", 12.0, 241.0);
    let styles: Vec<&str> = BibStyle::ALL.iter().map(|s| s.name()).collect();
    let at = BibStyle::ALL
        .iter()
        .position(|&s| s == view.doc.props.citation_style)
        .unwrap_or(0);
    d.popup("style", &styles, at, 56.0, 238.0, 170.0);
    d.action_buttons(&[("ok", "Close", 84.0, true)]);
    refresh_manage(&mut d, view, None);
    d
}

/// List the sources again, on the one tagged `keep` when it is there.
pub fn refresh_manage(d: &mut Dialog, view: &DocView, keep: Option<&str>) {
    let (rows, tags) = rows(view);
    let was = selected_tag(d, view);
    let want = keep.map(str::to_string).or(was);
    let at = want
        .and_then(|t| tags.iter().position(|x| *x == t))
        .unwrap_or(0);
    d.set_rows("list", rows, at);
    let any = !tags.is_empty();
    d.enable("edit", any);
    d.enable("delete", any);
    d.enable("export", any);
}

/// The style chosen in Manage Sources.
pub fn chosen_style(d: &Dialog) -> BibStyle {
    BibStyle::ALL
        .get(d.selected("style"))
        .copied()
        .unwrap_or_default()
}

/// What an import did, in words.
pub fn import_summary(o: &quill_core::sources::ImportOutcome, unreadable: usize) -> String {
    let n = |count: usize, one: &str, many: &str| {
        format!("{count} {}", if count == 1 { one } else { many })
    };
    let mut text = if o.added == 0 {
        "No new sources were added.".to_string()
    } else {
        format!("Added {}.", n(o.added, "source", "sources"))
    };
    if o.duplicates > 0 {
        text.push_str(&format!(
            " {} already in the list.",
            n(o.duplicates, "was", "were")
        ));
    }
    if o.renamed > 0 {
        text.push_str(&format!(
            " {} a new tag, because its tag was taken.",
            n(o.renamed, "source got", "sources got")
        ));
    }
    if o.refused > 0 {
        text.push_str(&format!(
            " The list is full, so {} not added.",
            n(o.refused, "source was", "sources were")
        ));
    }
    if unreadable > 0 {
        text.push_str(&format!(
            " {} could not be read.",
            n(unreadable, "entry", "entries")
        ));
    }
    text
}

/// The tag of the source chosen in Manage Sources.
pub fn selected_tag(d: &Dialog, view: &DocView) -> Option<String> {
    let row = d.list_selected("list")?;
    sorted_sources(view).get(row).map(|s| s.tag.clone())
}

// ---- the source editor ----

fn kind_of(d: &Dialog) -> SourceKind {
    SourceKind::ALL
        .get(d.selected("kind"))
        .copied()
        .unwrap_or_default()
}

/// Which fields a kind of source uses; the others are grayed.
fn used(kind: SourceKind, id: &str) -> bool {
    use SourceKind::*;
    match id {
        "editors" => kind == BookChapter,
        "container" => matches!(kind, JournalArticle | BookChapter | Conference | Website),
        "month" | "day" => matches!(kind, Website | Conference | Misc),
        "volume" => kind == JournalArticle,
        // A report's number, as BibTeX keeps it.
        "issue" => matches!(kind, JournalArticle | Report),
        "pages" => matches!(kind, JournalArticle | BookChapter | Conference),
        "edition" => matches!(kind, Book | BookChapter),
        "publisher" => !matches!(kind, JournalArticle | Website),
        "city" => !matches!(kind, JournalArticle | Website),
        "accessed" => kind == Website,
        _ => true,
    }
}

fn container_label(kind: SourceKind) -> &'static str {
    match kind {
        SourceKind::JournalArticle => "Journal:",
        SourceKind::BookChapter => "Book:",
        SourceKind::Conference => "Proceedings:",
        SourceKind::Website => "Web Site:",
        _ => "Container:",
    }
}

/// Gray the fields the chosen kind does not use, and name the container.
pub fn kind_changed(d: &mut Dialog) {
    let kind = kind_of(d);
    for id in [
        "editors",
        "container",
        "month",
        "day",
        "volume",
        "issue",
        "pages",
        "edition",
        "publisher",
        "city",
        "accessed",
    ] {
        d.enable(id, used(kind, id));
    }
    d.set_label("container_label", container_label(kind));
    d.set_label(
        "issue_label",
        if kind == SourceKind::Report {
            "Number:"
        } else {
            "Issue:"
        },
    );
}

/// New Source and Edit Source. `original` is the source to change.
pub fn source_editor(original: Option<&Source>) -> (Dialog, SourceEdit) {
    let blank = Source::default();
    let s = original.unwrap_or(&blank);
    let mut d = Dialog::new(
        if original.is_some() {
            Cmd::EditCitationSource.title()
        } else {
            "New Source"
        },
        500.0,
        368.0,
    );
    d.text("Type:", 12.0, 15.0);
    d.popup("kind", &KIND_NAMES, kind_index(s.kind), 70.0, 12.0, 160.0);
    d.text("Tag:", 250.0, 15.0);
    d.field("tag", &s.tag, 284.0, 12.0, 204.0);
    let row = |d: &mut Dialog, y: f32, label: &str, id: &'static str, text: &str| {
        d.text(label, 12.0, y + 3.0);
        d.field(id, text, 70.0, y, 418.0);
    };
    row(
        &mut d,
        40.0,
        "Authors:",
        "authors",
        &sources::format_names(&s.authors),
    );
    d.note(
        "hint",
        "Last, First Middle; Last, First. A name with no comma is an organization.",
        70.0,
        62.0,
        418.0,
    );
    row(
        &mut d,
        82.0,
        "Editors:",
        "editors",
        &sources::format_names(&s.editors),
    );
    row(&mut d, 110.0, "Title:", "title", &s.title);
    d.text_as("container_label", "Container:", 12.0, 141.0);
    d.field("container", &s.container, 70.0, 138.0, 418.0);
    let small =
        |d: &mut Dialog, y: f32, x: f32, label: &str, id: &'static str, text: &str, w: f32| {
            d.text(label, x, y + 3.0);
            d.field(id, text, x + 58.0, y, w);
        };
    small(&mut d, 166.0, 12.0, "Year:", "year", &s.year, 64.0);
    small(&mut d, 166.0, 146.0, "Month:", "month", &s.month, 90.0);
    small(&mut d, 166.0, 330.0, "Day:", "day", &s.day, 40.0);
    small(&mut d, 194.0, 12.0, "Volume:", "volume", &s.volume, 64.0);
    d.text_as("issue_label", "Issue:", 146.0, 197.0);
    d.field("issue", &s.issue, 204.0, 194.0, 64.0);
    small(&mut d, 194.0, 292.0, "Pages:", "pages", &s.pages, 90.0);
    small(&mut d, 222.0, 12.0, "Edition:", "edition", &s.edition, 64.0);
    small(
        &mut d,
        222.0,
        146.0,
        "Publisher:",
        "publisher",
        &s.publisher,
        214.0,
    );
    small(&mut d, 250.0, 12.0, "City:", "city", &s.city, 120.0);
    small(
        &mut d,
        250.0,
        212.0,
        "Accessed:",
        "accessed",
        &s.accessed,
        150.0,
    );
    row(&mut d, 278.0, "URL:", "url", &s.url);
    row(&mut d, 306.0, "DOI:", "doi", &s.doi);
    d.action_buttons(&[("cancel", "Cancel", 74.0, false), ("ok", "OK", 74.0, true)]);
    kind_changed(&mut d);
    d.focus(if original.is_some() {
        "title"
    } else {
        "authors"
    });
    (
        d,
        SourceEdit {
            original: original.cloned(),
        },
    )
}

/// What the editor holds as a source, or why it cannot be one. Only what
/// the person changed differs from the original.
pub fn read_source(st: &SourceEdit, d: &Dialog, view: &DocView) -> Result<Source, String> {
    let mut s = st.original.clone().unwrap_or_default();
    s.kind = kind_of(d);
    let same = |a: &str, b: &str| a.trim() == b.trim();
    for (k, id) in FIELD_IDS.into_iter().enumerate() {
        if d.item_center(id).is_none() {
            continue;
        }
        let text = d.field_text(id);
        let slot = &mut s.fields_mut()[k];
        if !same(slot, &text) {
            **slot = text.trim().to_string();
        }
    }
    for (id, names) in [("authors", &mut s.authors), ("editors", &mut s.editors)] {
        let text = d.field_text(id);
        if !same(&sources::format_names(names), &text) {
            *names = sources::parse_names(&text);
        }
    }
    let tag = d.field_text("tag");
    let tag = tag.trim();
    if tag.is_empty() {
        if st.original.is_none() {
            s.tag = view.doc.suggest_tag(&s);
        }
    } else if tag != s.tag {
        if !sources::is_valid_tag(tag) {
            return Err(
                "A tag can't contain spaces, quotation marks or backslashes. Use a hyphen or an underscore instead."
                    .into(),
            );
        }
        s.tag = tag.to_string();
    }
    let old = st.original.as_ref().map(|o| o.tag.as_str());
    if Some(s.tag.as_str()) != old && view.doc.source(&s.tag).is_some() {
        return Err(format!(
            "Another source already has the tag \u{201c}{}\u{201d}. Give this one a different tag.",
            s.tag
        ));
    }
    if s.title.is_empty() && s.authors.is_empty() {
        return Err("A source needs at least an author or a title.".into());
    }
    Ok(s)
}

/// OK in the source editor: add or change the source. Returns its tag.
pub fn save_source(st: &SourceEdit, d: &Dialog, view: &mut DocView) -> Result<String, String> {
    let s = read_source(st, d, view)?;
    let tag = s.tag.clone();
    match &st.original {
        // Nothing changed: no Undo step, and the document stays as it was.
        Some(old) if *old == s => {}
        Some(old) => view
            .edit_source(&old.tag, s)
            .map_err(|e| format!("{APP_NAME} could not change the source ({e:?})."))?,
        None => view.add_source(s).map_err(|e| match e {
            quill_core::sources::SourceError::TooMany => format!(
                "A document can hold {} sources.",
                quill_core::limits::MAX_SOURCES
            ),
            _ => app_text!("", " could not add the source.").to_string(),
        })?,
    }
    Ok(tag)
}

// ---- Insert Citation ----

/// Whether source `s` matches every word of `query`: in its authors, title,
/// year, tag, container or publisher, ignoring case.
fn matches(s: &Source, query: &str) -> bool {
    let mut hay = String::new();
    for n in s.authors.iter().chain(&s.editors) {
        match n {
            quill_core::sources::Name::Person {
                last,
                first,
                middle,
            } => {
                hay.push_str(&format!("{last} {first} {middle} "));
            }
            quill_core::sources::Name::Org(o) => hay.push_str(&format!("{o} ")),
        }
    }
    hay.push_str(&format!(
        "{} {} {} {} {}",
        s.title, s.year, s.tag, s.container, s.publisher
    ));
    let hay = hay.to_lowercase();
    query
        .split_whitespace()
        .all(|w| hay.contains(&w.to_lowercase()))
}

/// A short name for an entry in the note: "Smith 2020, p. 12".
pub fn short_entry(view: &DocView, e: &CitationEntry) -> String {
    let Some(s) = view.doc.source(&e.tag) else {
        return format!("{}?", e.tag);
    };
    let who = match s.authors.first() {
        Some(n) => n.family().to_string(),
        None if !s.title.is_empty() => s.title.clone(),
        None => s.tag.clone(),
    };
    let year = if s.year.trim().is_empty() {
        "n.d."
    } else {
        s.year.trim()
    };
    let mut out = format!("{who} {year}");
    if !e.pages.trim().is_empty() {
        out.push_str(&format!(", p. {}", e.pages.trim()));
    }
    out
}

pub fn citation(view: &DocView) -> (Dialog, CitationState) {
    let here = view
        .citation_here()
        .and_then(|(id, _)| view.doc.citation(id).map(|c| (id, c.clone())));
    let mut d = Dialog::new(
        if here.is_some() {
            Cmd::InsertCitation.edit_title()
        } else {
            Cmd::InsertCitation.title()
        },
        470.0,
        346.0,
    );
    d.text("Search:", 12.0, 15.0);
    d.field("search", "", 64.0, 12.0, 394.0);
    d.list(
        "list",
        Vec::new(),
        0,
        Rect::new(12.0, 40.0, 446.0, 112.0),
        Some("ok"),
    );
    d.button("newsource", "New Source\u{2026}", 12.0, 158.0, 110.0, false);
    d.button("add", "Add Another", 128.0, 158.0, 100.0, false);
    d.button("back", "Back", 234.0, 158.0, 60.0, false);
    d.note("staged", "", 12.0, 186.0, 446.0);
    d.text("Pages:", 12.0, 214.0);
    d.field("pages", "", 70.0, 211.0, 120.0);
    d.text("Prefix:", 12.0, 242.0);
    d.field("prefix", "", 70.0, 239.0, 160.0);
    d.text("Suffix:", 244.0, 242.0);
    d.field("suffix", "", 292.0, 239.0, 166.0);
    d.check("noauthor", "Omit Author", 12.0, 270.0, false);
    d.check("noyear", "Omit Year", 130.0, 270.0, false);
    d.check("notitle", "Omit Title", 236.0, 270.0, false);
    d.action_buttons(&[("cancel", "Cancel", 74.0, false), ("ok", "OK", 74.0, true)]);
    let mut st = CitationState {
        editing: here.as_ref().map(|h| h.0),
        tags: Vec::new(),
        staged: Vec::new(),
        loaded: None,
    };
    // An existing citation: its last source is in the fields, the ones
    // before it are already added.
    let mut keep = None;
    if let Some((_, c)) = &here {
        let mut entries = c.entries.clone();
        if let Some(last) = entries.pop() {
            load_entry(&mut d, &last);
            keep = Some(last.tag.clone());
            st.loaded = Some(last);
        }
        st.staged = entries;
    }
    refresh_citation(&mut st, &mut d, view, keep.as_deref());
    d.focus("search");
    (d, st)
}

/// Put an entry's details in the fields.
fn load_entry(d: &mut Dialog, e: &CitationEntry) {
    d.set_field("pages", &e.pages);
    d.set_field("prefix", &e.prefix);
    d.set_field("suffix", &e.suffix);
    d.set_on("noauthor", e.no_author);
    d.set_on("noyear", e.no_year);
    d.set_on("notitle", e.no_title);
}

/// List the sources matching the search again. With something typed, the
/// first match is chosen, so Enter cites it; otherwise the source tagged
/// `keep` is, if it is there.
pub fn refresh_citation(
    st: &mut CitationState,
    d: &mut Dialog,
    view: &DocView,
    keep: Option<&str>,
) {
    let query = d.field_text("search");
    let all = sorted_sources(view);
    let shown: Vec<&Source> = all.into_iter().filter(|s| matches(s, &query)).collect();
    let rows: Vec<String> = shown.iter().map(|s| row(view, s)).collect();
    let tags: Vec<String> = shown.iter().map(|s| s.tag.clone()).collect();
    let was = d
        .list_selected("list")
        .and_then(|r| st.tags.get(r).cloned());
    let want = keep.map(str::to_string).or(was);
    let at = if query.trim().is_empty() {
        want.and_then(|t| tags.iter().position(|x| *x == t))
            .unwrap_or(0)
    } else {
        0
    };
    d.set_rows("list", rows, at);
    d.enable("ok", !tags.is_empty());
    d.enable("add", !tags.is_empty());
    st.tags = tags;
    show_staged(st, d, view);
}

/// The sources already added, in the note, and whether Back can take one
/// out again.
fn show_staged(st: &CitationState, d: &mut Dialog, view: &DocView) {
    let text = if st.staged.is_empty() {
        "Add Another cites more than one source together.".to_string()
    } else {
        let list: Vec<String> = st.staged.iter().map(|e| short_entry(view, e)).collect();
        format!("Also citing: {}", list.join("; "))
    };
    d.set_label("staged", &text);
    d.enable("back", !st.staged.is_empty());
}

/// Typing in the search box.
pub fn search_changed(st: &mut CitationState, d: &mut Dialog, view: &DocView) {
    refresh_citation(st, d, view, None);
}

/// What the fields hold as an entry for the source chosen in the list.
fn current_entry(st: &CitationState, d: &Dialog) -> Option<CitationEntry> {
    let tag = st.tags.get(d.list_selected("list")?)?.clone();
    let old = st.loaded.as_ref().filter(|o| o.tag == tag);
    // Only what the person changed: a field left as it was keeps its text.
    let text = |id: &str, was: Option<&String>| {
        let now = d.field_text(id);
        match was {
            Some(w) if w.trim() == now.trim() => w.clone(),
            _ => now.trim().to_string(),
        }
    };
    Some(CitationEntry {
        tag,
        prefix: text("prefix", old.map(|e| &e.prefix)),
        suffix: text("suffix", old.map(|e| &e.suffix)),
        pages: text("pages", old.map(|e| &e.pages)),
        no_author: d.is_on("noauthor"),
        no_year: d.is_on("noyear"),
        no_title: d.is_on("notitle"),
    })
}

/// Add Another: keep the source chosen, with its details, and start on the
/// next one.
pub fn add_another(st: &mut CitationState, d: &mut Dialog, view: &DocView) {
    let Some(entry) = current_entry(st, d) else {
        return;
    };
    if st.staged.len() + 1 >= quill_core::limits::MAX_CITATION_ENTRIES {
        return;
    }
    st.staged.push(entry);
    st.loaded = None;
    load_entry(d, &CitationEntry::default());
    d.set_field("search", "");
    // Start on the first source not cited yet, so Enter does not cite the
    // one just added a second time.
    let next = sorted_sources(view)
        .into_iter()
        .find(|s| st.staged.iter().all(|e| e.tag != s.tag))
        .map(|s| s.tag.clone());
    refresh_citation(st, d, view, next.as_deref());
    d.focus("search");
}

/// Back: take the last source added out of the citation and into the fields.
pub fn back(st: &mut CitationState, d: &mut Dialog, view: &DocView) {
    let Some(entry) = st.staged.pop() else {
        return;
    };
    load_entry(d, &entry);
    d.set_field("search", "");
    let tag = entry.tag.clone();
    st.loaded = Some(entry);
    refresh_citation(st, d, view, Some(&tag));
}

/// What the dialog holds as a citation: the sources added, then the one
/// chosen.
pub fn read_citation(st: &CitationState, d: &Dialog) -> Option<Citation> {
    let mut c = Citation {
        entries: st.staged.clone(),
    };
    c.entries.push(current_entry(st, d)?);
    Some(c)
}

/// OK in Insert Citation. Returns false if nothing could be inserted.
pub fn apply_citation(st: &CitationState, d: &Dialog, view: &mut DocView) -> bool {
    let Some(c) = read_citation(st, d) else {
        return false;
    };
    match st.editing {
        Some(id) => view.edit_citation(id, c),
        None => view.insert_citation(c).is_some(),
    }
}

// ---- Insert Bibliography ----

pub fn bibliography(view: &DocView) -> Dialog {
    let o = view.doc.props.bibliography.clone().unwrap_or_default();
    let styles: Vec<&str> = BibStyle::ALL.iter().map(|s| s.name()).collect();
    let at = BibStyle::ALL
        .iter()
        .position(|&s| s == view.doc.props.citation_style)
        .unwrap_or(0);
    let mut d = Dialog::new(Cmd::InsertBibliography.title(), 340.0, 114.0);
    d.text("Style:", 12.0, 15.0);
    d.popup("style", &styles, at, 70.0, 12.0, 160.0);
    d.check("cited", "Cited Sources Only", 70.0, 43.0, o.cited_only);
    d.action_buttons(&[("cancel", "Cancel", 74.0, false), ("ok", "OK", 74.0, true)]);
    d
}

pub fn apply_bibliography(d: &Dialog, view: &mut DocView) {
    let style = BibStyle::ALL
        .get(d.selected("style"))
        .copied()
        .unwrap_or_default();
    let o = BibliographyOptions {
        title: String::new(),
        cited_only: d.is_on("cited"),
    };
    view.insert_bibliography(o, style);
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_core::sources::Name;

    fn view() -> DocView {
        DocView::new(quill_core::Document::new(), "Test".into())
    }

    fn smith() -> Source {
        Source {
            tag: "smith20".into(),
            kind: SourceKind::Book,
            authors: vec![Name::person("Smith", "Jane Ann")],
            title: "Writing".into(),
            year: "2020".into(),
            publisher: "Penguin".into(),
            ..Source::default()
        }
    }

    #[test]
    fn a_tag_with_a_space_or_quote_is_refused() {
        let mut v = view();
        for bad in ["Smith 2020", "a\"b", r"a\b"] {
            let (mut d, st) = source_editor(None);
            d.set_field("title", "Writing");
            d.set_field("tag", bad);
            assert!(save_source(&st, &d, &mut v).is_err(), "{bad}");
        }
        assert!(v.doc.sources.is_empty());
        let (mut d, st) = source_editor(None);
        d.set_field("title", "Writing");
        d.set_field("tag", "smith_2020");
        assert_eq!(save_source(&st, &d, &mut v).unwrap(), "smith_2020");
    }

    #[test]
    fn a_new_source_gets_a_tag_and_is_one_undo_step() {
        let mut v = view();
        let (mut d, st) = source_editor(None);
        d.set_field("authors", "Smith, Jane Ann");
        d.set_field("title", "Writing");
        d.set_field("year", "2020");
        let tag = save_source(&st, &d, &mut v).unwrap();
        assert_eq!(tag, "smith2020");
        let s = v.doc.source("smith2020").unwrap();
        assert_eq!(
            s.authors,
            vec![Name::Person {
                last: "Smith".into(),
                first: "Jane".into(),
                middle: "Ann".into()
            }]
        );
        assert_eq!(s.kind, SourceKind::Book);
        // A second with the same author and year gets a letter.
        let (mut d, st) = source_editor(None);
        d.set_field("authors", "Smith, Jane Ann");
        d.set_field("title", "More");
        d.set_field("year", "2020");
        assert_eq!(save_source(&st, &d, &mut v).unwrap(), "smith2020a");
        v.doc.undo();
        assert_eq!(v.doc.sources.len(), 1);
    }

    #[test]
    fn a_source_needs_an_author_or_a_title_and_a_free_tag() {
        let mut v = view();
        v.add_source(smith()).unwrap();
        let (d, st) = source_editor(None);
        assert!(save_source(&st, &d, &mut v).is_err());
        let (mut d, st) = source_editor(None);
        d.set_field("title", "X");
        d.set_field("tag", "smith20");
        let err = save_source(&st, &d, &mut v).unwrap_err();
        assert!(err.contains("smith20"), "{err}");
        assert_eq!(v.doc.sources.len(), 1);
    }

    #[test]
    fn editing_changes_only_what_the_person_changed() {
        let mut v = view();
        let mut s = smith();
        // Text the dialog would show differently if it rewrote it.
        s.authors = vec![Name::Person {
            last: "Smith".into(),
            first: String::new(),
            middle: String::new(),
        }];
        s.month = " March ".into();
        s.city = "Boston".into();
        v.add_source(s.clone()).unwrap();
        v.doc.mark_saved();
        let (mut d, st) = source_editor(Some(&s));
        // OK with nothing changed: nothing happens, and no Undo step.
        let tag = save_source(&st, &d, &mut v).unwrap();
        assert_eq!(tag, "smith20");
        assert_eq!(v.doc.source("smith20").unwrap(), &s);
        assert!(!v.doc.is_modified());
        // Changing the year alone leaves the author as a person, the month
        // with its spaces, and the city the dialog never shows.
        d.set_field("year", "2021");
        save_source(&st, &d, &mut v).unwrap();
        let now = v.doc.source("smith20").unwrap();
        assert_eq!(now.year, "2021");
        assert_eq!(now.authors, s.authors);
        assert_eq!(now.month, " March ");
        assert_eq!(now.city, "Boston");
    }

    #[test]
    fn renaming_a_tag_keeps_the_citation_attached() {
        let mut v = view();
        v.add_source(smith()).unwrap();
        v.doc.main.paras[0].insert(0, "Text ", Default::default());
        v.set_selection(quill_core::Selection::caret(quill_core::Position::new(
            0, 5,
        )));
        let id = v
            .insert_citation(Citation {
                entries: vec![CitationEntry::new("smith20")],
            })
            .unwrap();
        let s = v.doc.source("smith20").unwrap().clone();
        let (mut d, st) = source_editor(Some(&s));
        d.set_field("tag", "new");
        save_source(&st, &d, &mut v).unwrap();
        assert_eq!(v.doc.citation(id).unwrap().entries[0].tag, "new");
        v.doc.undo();
        assert_eq!(v.doc.citation(id).unwrap().entries[0].tag, "smith20");
    }

    #[test]
    fn the_kind_decides_which_fields_are_used() {
        let (mut d, _) = source_editor(None);
        // A book: no volume, no pages.
        assert!(!d.is_enabled("volume") && !d.is_enabled("pages"));
        assert!(d.is_enabled("publisher") && d.is_enabled("edition") && d.is_enabled("city"));
        assert!(!d.is_enabled("accessed"));
        d.set_selected("kind", kind_index(SourceKind::JournalArticle));
        kind_changed(&mut d);
        assert!(d.is_enabled("volume") && d.is_enabled("pages") && d.is_enabled("container"));
        assert!(!d.is_enabled("publisher"));
        assert_eq!(d.item_label("container_label"), "Journal:");
        assert_eq!(d.item_label("issue_label"), "Issue:");
        // A report's number goes where a journal's issue does.
        d.set_selected("kind", kind_index(SourceKind::Report));
        kind_changed(&mut d);
        assert!(d.is_enabled("issue") && !d.is_enabled("volume"));
        assert_eq!(d.item_label("issue_label"), "Number:");
    }

    #[test]
    fn insert_citation_lists_sources_and_inserts_the_chosen_one() {
        let mut v = view();
        v.add_source(smith()).unwrap();
        let mut b = smith();
        b.tag = "adams15".into();
        b.authors = vec![Name::person("Adams", "Rae")];
        b.year = "2015".into();
        v.add_source(b).unwrap();
        let (mut d, st) = citation(&v);
        assert_eq!(st.tags, vec!["adams15", "smith20"], "sorted by author");
        d.select_row("list", 1);
        d.set_field("pages", "12");
        d.set_field("prefix", "see");
        assert!(apply_citation(&st, &d, &mut v));
        let ids = v.doc.citation_ids();
        assert_eq!(ids.len(), 1);
        let c = v.doc.citation(ids[0]).unwrap();
        assert_eq!(c.entries[0].tag, "smith20");
        assert_eq!(c.entries[0].pages, "12");
        assert_eq!(v.doc.citation_labels()[&ids[0]], "(see Smith, 2020, p. 12)");
        v.doc.undo();
        assert!(!v.doc.has_citations());
    }

    fn two_sources() -> DocView {
        let mut v = view();
        v.add_source(smith()).unwrap();
        let mut b = smith();
        b.tag = "adams15".into();
        b.authors = vec![Name::person("Adams", "Rae")];
        b.title = "Reading".into();
        b.year = "2015".into();
        v.add_source(b).unwrap();
        v.doc.main.paras[0].insert(0, "Text ", Default::default());
        v.set_selection(quill_core::Selection::caret(quill_core::Position::new(
            0, 5,
        )));
        v
    }

    #[test]
    fn the_dialog_on_a_citation_edits_its_last_source_and_keeps_the_ones_before() {
        let mut v = two_sources();
        let id = v
            .insert_citation(Citation {
                entries: vec![
                    CitationEntry {
                        pages: "1".into(),
                        ..CitationEntry::new("smith20")
                    },
                    CitationEntry::new("adams15"),
                ],
            })
            .unwrap();
        // The caret is just after the mark.
        let (mut d, st) = citation(&v);
        assert_eq!(st.editing, Some(id));
        assert_eq!(d.title, "Edit Citation");
        assert_eq!(st.staged.len(), 1, "smith20 is already added");
        assert_eq!(st.tags[d.list_selected("list").unwrap()], "adams15");
        d.set_field("pages", "3");
        assert!(apply_citation(&st, &d, &mut v));
        let c = v.doc.citation(id).unwrap();
        assert_eq!(c.entries.len(), 2);
        assert_eq!(
            (c.entries[0].tag.as_str(), c.entries[0].pages.as_str()),
            ("smith20", "1")
        );
        assert_eq!(
            (c.entries[1].tag.as_str(), c.entries[1].pages.as_str()),
            ("adams15", "3")
        );
        // Nothing changed: no new step.
        let before = v.doc.undo_label();
        let (d, st) = citation(&v);
        assert!(apply_citation(&st, &d, &mut v));
        assert_eq!(v.doc.undo_label(), before);
        v.doc.undo();
        assert_eq!(v.doc.citation(id).unwrap().entries[1].pages, "");
    }

    #[test]
    fn typing_in_the_search_box_narrows_the_list_and_chooses_the_first_match() {
        let v = two_sources();
        let (mut d, mut st) = citation(&v);
        assert_eq!(st.tags, vec!["adams15", "smith20"]);
        d.set_field("search", "writ");
        search_changed(&mut st, &mut d, &v);
        assert_eq!(st.tags, vec!["smith20"]);
        assert_eq!(d.list_selected("list"), Some(0));
        // Words match anywhere, in any order, ignoring case.
        for q in ["WRITING jane", "2020 penguin", "smith20", "Smith 2020"] {
            d.set_field("search", q);
            search_changed(&mut st, &mut d, &v);
            assert_eq!(st.tags, vec!["smith20"], "{q}");
        }
        d.set_field("search", "nothing like it");
        search_changed(&mut st, &mut d, &v);
        assert!(st.tags.is_empty());
        assert!(!d.is_enabled("ok") && !d.is_enabled("add"));
        // Empty again: everything, and the first is chosen when typing started.
        d.set_field("search", "");
        search_changed(&mut st, &mut d, &v);
        assert_eq!(st.tags.len(), 2);
        assert!(d.is_enabled("ok"));
    }

    #[test]
    fn typing_then_enter_cites_the_first_match() {
        let mut v = two_sources();
        let (mut d, mut st) = citation(&v);
        d.set_field("search", "adams");
        search_changed(&mut st, &mut d, &v);
        assert!(apply_citation(&st, &d, &mut v));
        let id = v.doc.citation_ids()[0];
        assert_eq!(v.doc.citation(id).unwrap().entries[0].tag, "adams15");
    }

    #[test]
    fn add_another_cites_several_sources_with_their_own_details() {
        let mut v = two_sources();
        let (mut d, mut st) = citation(&v);
        d.set_field("search", "smith");
        search_changed(&mut st, &mut d, &v);
        d.set_field("pages", "12");
        d.set_on("noyear", true);
        add_another(&mut st, &mut d, &v);
        // The fields and search are clear, and the note names the first.
        assert_eq!(d.field_text("pages"), "");
        assert_eq!(d.field_text("search"), "");
        assert!(!d.is_on("noyear"));
        assert!(
            d.item_label("staged")
                .starts_with("Also citing: Smith 2020, p. 12")
        );
        assert!(d.is_enabled("back"));
        d.set_field("search", "adams");
        search_changed(&mut st, &mut d, &v);
        d.set_field("pages", "5");
        assert!(apply_citation(&st, &d, &mut v));
        let id = v.doc.citation_ids()[0];
        let c = v.doc.citation(id).unwrap();
        assert_eq!(c.entries.len(), 2);
        assert_eq!(
            (
                c.entries[0].tag.as_str(),
                c.entries[0].pages.as_str(),
                c.entries[0].no_year
            ),
            ("smith20", "12", true)
        );
        assert_eq!(
            (c.entries[1].tag.as_str(), c.entries[1].pages.as_str()),
            ("adams15", "5")
        );
        assert_eq!(
            v.doc.citation_labels()[&id],
            "(Adams, 2015, p. 5; Smith, p. 12)"
        );
    }

    #[test]
    fn edit_source_reaches_every_source_of_a_citation() {
        use crate::app_menus::context_menu;
        use quill_base::action::Action;
        let mut v = two_sources();
        let edit_source = |v: &DocView| {
            let (menu, actions) = context_menu(v, false, false);
            let item = menu
                .items
                .iter()
                .find(|i| i.label.starts_with("Edit Source"))
                .cloned()
                .unwrap();
            let subs: Vec<_> = item
                .submenu
                .map(|m| {
                    m.items
                        .iter()
                        .map(|i| (i.label.clone(), actions[i.id as usize].clone()))
                        .collect()
                })
                .unwrap_or_default();
            (item.label, subs)
        };
        v.insert_citation(Citation {
            entries: vec![CitationEntry::new("smith20")],
        })
        .unwrap();
        // One source: one plain item.
        assert_eq!(edit_source(&v), ("Edit Source\u{2026}".to_string(), vec![]));
        v.insert_citation(Citation {
            entries: vec![
                CitationEntry {
                    pages: "4".into(),
                    ..CitationEntry::new("smith20")
                },
                CitationEntry::new("adams15"),
            ],
        })
        .unwrap();
        // Two: a submenu with one item for each, by author as the lists
        // show them, each opening its own source.
        assert_eq!(
            edit_source(&v),
            (
                "Edit Source".to_string(),
                vec![
                    ("Adams 2015\u{2026}".to_string(), Action::EditSource(1)),
                    (
                        "Smith 2020, p. 4\u{2026}".to_string(),
                        Action::EditSource(0)
                    ),
                ]
            )
        );
    }

    #[test]
    fn add_another_moves_on_to_a_source_not_cited_yet() {
        let mut v = two_sources();
        let (mut d, mut st) = citation(&v);
        d.set_field("search", "smith");
        search_changed(&mut st, &mut d, &v);
        add_another(&mut st, &mut d, &v);
        assert_eq!(st.tags[d.list_selected("list").unwrap()], "adams15");
        // Enter straight away cites the other source, not Smith twice.
        assert!(apply_citation(&st, &d, &mut v));
        let id = v.doc.citation_ids()[0];
        let tags: Vec<_> = v
            .doc
            .citation(id)
            .unwrap()
            .entries
            .iter()
            .map(|e| e.tag.clone())
            .collect();
        assert_eq!(tags, ["smith20", "adams15"]);
    }

    #[test]
    fn back_takes_the_last_added_source_back_into_the_fields() {
        let v = two_sources();
        let (mut d, mut st) = citation(&v);
        d.set_field("search", "smith");
        search_changed(&mut st, &mut d, &v);
        d.set_field("pages", "12");
        add_another(&mut st, &mut d, &v);
        assert!(!d.is_enabled("back") || !st.staged.is_empty());
        back(&mut st, &mut d, &v);
        assert!(st.staged.is_empty());
        assert_eq!(d.field_text("pages"), "12");
        assert_eq!(st.tags[d.list_selected("list").unwrap()], "smith20");
        assert!(!d.is_enabled("back"));
        // Nothing to take back: nothing happens.
        back(&mut st, &mut d, &v);
        assert_eq!(d.field_text("pages"), "12");
    }

    #[test]
    fn manage_sources_lists_marks_cited_and_deletes() {
        let mut v = view();
        v.add_source(smith()).unwrap();
        let mut d = manage(&v);
        assert_eq!(selected_tag(&d, &v).as_deref(), Some("smith20"));
        assert!(d.is_enabled("edit"));
        assert!(v.delete_source("smith20"));
        refresh_manage(&mut d, &v, None);
        assert_eq!(selected_tag(&d, &v), None);
        assert!(!d.is_enabled("edit") && !d.is_enabled("delete"));
        v.doc.undo();
        refresh_manage(&mut d, &v, None);
        assert_eq!(selected_tag(&d, &v).as_deref(), Some("smith20"));
    }

    #[test]
    fn bibliography_dialog_makes_and_remakes_one() {
        let mut v = view();
        v.add_source(smith()).unwrap();
        v.doc.main.paras[0].insert(0, "Text ", Default::default());
        v.set_selection(quill_core::Selection::caret(quill_core::Position::new(
            0, 5,
        )));
        v.insert_citation(Citation {
            entries: vec![CitationEntry::new("smith20")],
        })
        .unwrap();
        let d = bibliography(&v);
        apply_bibliography(&d, &mut v);
        let entries = v.doc.existing_bibliography().unwrap();
        assert_eq!(entries, 1..2);
        assert!(
            v.doc.main.paras[entries.start]
                .text
                .contains("Smith, J. A. (2020)")
        );

        let chp = v.doc.main.paras[0].mark_chp;
        let end = v.doc.main.paras[0].len();
        v.doc.main.paras[0].insert(end, " My own heading", chp);
        let heading = v.doc.main.paras[0].clone();
        let d = bibliography(&v);
        apply_bibliography(&d, &mut v);
        assert_eq!(v.doc.main.paras[0], heading);
        assert_eq!(v.doc.existing_bibliography(), Some(1..2));
    }

    #[test]
    fn import_is_one_undo_step_and_is_described() {
        let mut v = view();
        v.add_source(smith()).unwrap();
        let mut list = vec![smith()];
        let mut b = smith();
        b.tag = "adams15".into();
        b.title = "Other".into();
        list.push(b);
        let o = v.import_sources(list);
        assert_eq!((o.added, o.duplicates), (1, 1));
        assert_eq!(v.doc.sources.len(), 2);
        v.doc.undo();
        assert_eq!(v.doc.sources.len(), 1);
        assert_eq!(
            import_summary(&o, 0),
            "Added 1 source. 1 was already in the list."
        );
        let o = quill_core::sources::ImportOutcome {
            added: 3,
            duplicates: 2,
            renamed: 1,
            refused: 0,
        };
        assert_eq!(
            import_summary(&o, 4),
            "Added 3 sources. 2 were already in the list. 1 source got a new tag, because its tag was taken. 4 entries could not be read."
        );
        assert_eq!(
            import_summary(&Default::default(), 1),
            "No new sources were added. 1 entry could not be read."
        );
    }

    #[test]
    fn changing_the_style_changes_every_citation_and_the_bibliography_and_undoes() {
        let mut v = view();
        v.add_source(smith()).unwrap();
        v.doc.main.paras[0].insert(0, "Text ", Default::default());
        v.set_selection(quill_core::Selection::caret(quill_core::Position::new(
            0, 5,
        )));
        let id = v
            .insert_citation(Citation {
                entries: vec![CitationEntry::new("smith20")],
            })
            .unwrap();
        v.insert_bibliography(BibliographyOptions::default(), BibStyle::Apa);
        assert_eq!(v.doc.citation_labels()[&id], "(Smith, 2020)");
        let mut d = manage(&v);
        assert_eq!(chosen_style(&d), BibStyle::Apa);
        d.set_selected("style", BibStyle::Ieee as usize);
        v.set_citation_style(chosen_style(&d));
        assert_eq!(v.doc.citation_labels()[&id], "[1]");
        let all: String = v
            .doc
            .main
            .paras
            .iter()
            .map(|p| p.text.clone())
            .collect::<Vec<_>>()
            .join("|");
        assert!(all.contains("[1] J. A. Smith, Writing."), "{all}");
        assert_eq!(v.doc.undo_label(), Some("Citation Style"));
        v.doc.undo();
        assert_eq!(v.doc.citation_labels()[&id], "(Smith, 2020)");
        let all: String = v
            .doc
            .main
            .paras
            .iter()
            .map(|p| p.text.clone())
            .collect::<Vec<_>>()
            .join("|");
        assert!(all.contains("Smith, J. A. (2020)"), "{all}");
        // The same style again is no step.
        let before = v.doc.undo_label();
        v.set_citation_style(BibStyle::Apa);
        assert_eq!(v.doc.undo_label(), before);
    }
}
