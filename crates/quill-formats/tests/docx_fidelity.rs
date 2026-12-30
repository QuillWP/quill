//! Round-trip stress tests over the DOCX fidelity corpus: twenty small
//! Word-saved documents, each built round one feature (formatting, lists,
//! styles and contents, sections, pictures, notes, citations, comments,
//! tracked changes, merged and floating tables, and the shapes, equations
//! and content controls Quill warns about).
//!
//! For each document the tests check that Quill reads it with the features
//! the corpus is about kept as live structure, and with the warnings it
//! should give; that saving it as .docx and reading that back changes
//! nothing, and a second save changes nothing more; and that the same holds
//! after edits made right next to each feature, after accepting or
//! rejecting every tracked change, and after a run of random edits.
//!
//! The corpus lives outside the repository, so the tests only run when
//! QUILL_DOCX_FIDELITY names its folder:
//!
//!   QUILL_DOCX_FIDELITY=".../test-documents/DOCX fidelity corpus" \
//!     cargo test --release -p quill-formats --test docx_fidelity
//!
//! QUILL_MATCH=text checks only the files whose name has that text in it.
//! QUILL_STRESS_ROUNDS=n runs n rounds of ten random edits on each file
//! (5 when not set), with a round trip after each round.
//! `survey` (run with --nocapture) prints what Quill reads from each file.

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

use quill_core::para::chars;
use quill_core::props::VMerge;
use quill_core::{CharProps, Document, Object, Position, Story, StoryId};
use quill_formats::zip::Archive;
use quill_formats::{docx, native, report, rtf};

mod common;

/// The corpus files, by name, or None when QUILL_DOCX_FIDELITY is not set.
fn corpus() -> Option<Vec<(String, Vec<u8>)>> {
    let Some(root) = std::env::var_os("QUILL_DOCX_FIDELITY").map(PathBuf::from) else {
        eprintln!("QUILL_DOCX_FIDELITY is not set, so the DOCX fidelity corpus was not checked");
        return None;
    };
    let only = std::env::var("QUILL_MATCH").ok();
    let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(&root)
        .unwrap_or_else(|e| panic!("{}: {e}", root.display()))
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".docx") && !n.starts_with("._") && !n.starts_with("~$"))
        .filter(|n| only.as_ref().is_none_or(|o| n.contains(o.as_str())))
        .map(|n| {
            let bytes = std::fs::read(root.join(&n)).unwrap_or_else(|e| panic!("{n}: {e}"));
            (n, bytes)
        })
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no .docx files in {}", root.display());
    Some(files)
}

/// Read a corpus file, with what Quill would warn about.
fn open(name: &str, bytes: &[u8]) -> (Document, Vec<&'static str>) {
    let (doc, report) = docx::read::read_reported(bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
    (doc, report.notes().to_vec())
}

/// Save as .docx and read it back.
fn through_docx(doc: &Document) -> Result<Document, String> {
    docx::read(&docx::write(doc, 0))
}

/// Run `check` on every corpus file, each on its own so one failing file
/// does not hide the others, and fail listing every file that failed.
fn each_file(check: impl Fn(&str, &[u8]) -> Vec<String>) {
    let Some(files) = corpus() else { return };
    let mut failed = Vec::new();
    for (name, bytes) in &files {
        let problems = match catch_unwind(AssertUnwindSafe(|| check(name, bytes))) {
            Ok(p) => p,
            Err(e) => vec![format!("panicked: {}", panic_text(&e))],
        };
        if !problems.is_empty() {
            failed.push(format!("{name}:\n  {}", problems.join("\n  ")));
        }
    }
    assert!(
        failed.is_empty(),
        "{} of {} files failed:\n{}",
        failed.len(),
        files.len(),
        failed.join("\n")
    );
}

fn panic_text(e: &Box<dyn std::any::Any + Send>) -> String {
    e.downcast_ref::<String>()
        .cloned()
        .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_default()
}

/// What changed between `before` and `after`, both as every line
/// round_trip.rs compares and as the feature profile below, at most a
/// screenful.
fn changes(before: &Document, after: &Document) -> Vec<String> {
    let mut out = common::differences(before, after);
    let (a, b) = (profile(before), profile(after));
    for (k, v) in &a {
        let w = b.get(k).map_or("<none>", |s| s.as_str());
        if w != v {
            out.push(format!("profile   {k}: was {v}, now {w}"));
        }
    }
    let n = out.len();
    if n > 12 {
        out.truncate(12);
        out.push(format!("... and {} more", n - 12));
    }
    out
}

// The feature profile: counts of what the corpus is about, in every story.

type Profile = BTreeMap<&'static str, String>;

/// The main text, notes, comments, and every section's own headers and
/// footers.
fn stories(doc: &Document) -> Vec<&Story> {
    let mut out = vec![&doc.main, &doc.notes, &doc.annotations];
    for k in 0..doc.sections().len() {
        if doc.has_own_headers(k) {
            out.extend(StoryId::HEADERS.iter().map(|&id| doc.header_story(k, id)));
        }
    }
    out
}

/// Every character in every story, with its format.
fn each_char(doc: &Document, mut f: impl FnMut(char, CharProps)) {
    for story in stories(doc) {
        for p in &story.paras {
            for (k, c) in p.text.char_indices() {
                f(c, p.chp_of_char(k));
            }
        }
    }
}

fn profile(doc: &Document) -> Profile {
    let mut p = Profile::new();
    text_profile(doc, &mut p);
    table_profile(doc, &mut p);
    list_profile(doc, &mut p);
    note_profile(doc, &mut p);
    section_profile(doc, &mut p);
    p
}

fn text_profile(doc: &Document, p: &mut Profile) {
    let mut count: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut links = std::collections::BTreeSet::new();
    each_char(doc, |c, chp| {
        // The hidden marks round a kept field are not the document's words.
        if chp.field_marker {
            return;
        }
        let kind = match c {
            chars::FIELD_PAGE => Some("page fields"),
            chars::FIELD_PAGES => Some("pages fields"),
            chars::FIELD_DATE | chars::FIELD_TIME => Some("date fields"),
            chars::CITATION => Some("citations"),
            chars::OBJECT => match doc.object(chp.object) {
                Some(Object::Picture(_)) => Some("pictures"),
                _ => Some("missing pictures"),
            },
            c if c.is_alphanumeric() => Some("letters"),
            _ => None,
        };
        if let Some(kind) = kind {
            *count.entry(kind).or_default() += 1;
        }
        if chp.link != 0 {
            links.insert(quill_core::link::url(chp.link).to_string());
        }
        if let Some(r) = quill_core::revision::get(chp.rev) {
            for (on, kind) in [
                (r.inserted.is_some(), "inserted chars"),
                (r.deleted.is_some(), "deleted chars"),
                (r.formatted.is_some(), "reformatted chars"),
            ] {
                if on {
                    *count.entry(kind).or_default() += 1;
                }
            }
        }
    });
    for (k, n) in count {
        p.insert(k, n.to_string());
    }
    p.insert("links", links.len().to_string());
    // Pictures in the text: a deleted one stays in `objects` for Undo.
    let mut described = 0;
    each_char(doc, |c, chp| {
        if c == chars::OBJECT
            && matches!(doc.object(chp.object), Some(Object::Picture(pic)) if !pic.description.is_empty())
        {
            described += 1;
        }
    });
    p.insert("described pictures", described.to_string());
    let framed = stories(doc)
        .iter()
        .flat_map(|s| &s.paras)
        .filter(|q| q.pap.frame.is_some())
        .count();
    p.insert("framed paragraphs", framed.to_string());
    p.insert("live contents", doc.props.live_toc.is_some().to_string());
    p.insert("bibliography", doc.props.bibliography.is_some().to_string());
    p.insert("sources", doc.sources.len().to_string());
    let mut styles: Vec<&str> = doc
        .main
        .paras
        .iter()
        .map(|q| doc.styles.get(q.pap.style).name.as_str())
        .collect();
    styles.sort_unstable();
    styles.dedup();
    p.insert("paragraph styles used", styles.join(", "));
}

fn table_profile(doc: &Document, p: &mut Profile) {
    let mut count: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut add = |k: &'static str, on: bool| {
        if on {
            *count.entry(k).or_default() += 1;
        }
    };
    let mut deepest = 0;
    for story in stories(doc) {
        for q in &story.paras {
            let Some(row) = &q.row else { continue };
            deepest = deepest.max(q.pap.nest);
            add("table rows", true);
            add("nested rows", q.pap.nest > 0);
            add("header rows", row.repeat_header);
            add("unsplit rows", row.keep_whole);
            add("floating rows", row.float.is_some());
            for c in &row.cells {
                add("cells", true);
                add("merge tops", c.vmerge == VMerge::Restart);
                add("merged below", c.vmerge == VMerge::Continue);
            }
        }
    }
    for (k, n) in count {
        p.insert(k, n.to_string());
    }
    p.insert("deepest table", deepest.to_string());
}

fn list_profile(doc: &Document, p: &mut Profile) {
    let labels = quill_core::numbering::labels(&doc.styles.numbering, &doc.main.paras);
    let mut lists = std::collections::BTreeSet::new();
    let mut deepest = 0;
    let mut shown = Vec::new();
    for (q, label) in doc.main.paras.iter().zip(&labels) {
        if let Some(r) = q.pap.list {
            lists.insert(r.list);
            deepest = deepest.max(r.level);
            shown.push(label.as_ref().map_or("?".into(), |l| l.text.clone()));
        }
    }
    p.insert("list items", shown.len().to_string());
    p.insert("lists", lists.len().to_string());
    p.insert("deepest list level", deepest.to_string());
    p.insert("list numbers", shown.join(" "));
}

fn note_profile(doc: &Document, p: &mut Profile) {
    // References in the text, not the marks that start each note's own
    // text in the notes and comments.
    let marks = |c: char| {
        doc.main
            .paras
            .iter()
            .map(|q| q.text.matches(c).count())
            .sum::<usize>()
    };
    p.insert("footnotes", marks(chars::FOOTNOTE).to_string());
    p.insert("comments", marks(chars::ANNOTATION).to_string());
    let live = quill_core::notes::annotation_ids(&doc.main.paras);
    let info: Vec<_> = live
        .iter()
        .filter_map(|id| doc.annotation_info.get(id))
        .collect();
    let replies = info.iter().filter(|i| i.parent.is_some()).count();
    p.insert("comment replies", replies.to_string());
    p.insert(
        "resolved comments",
        info.iter().filter(|i| i.done).count().to_string(),
    );
    let mut authors: Vec<&str> = info.iter().map(|i| i.author.as_str()).collect();
    authors.sort_unstable();
    authors.dedup();
    p.insert("comment authors", authors.join(", "));
    p.insert("custom note marks", doc.note_marks.len().to_string());
}

fn section_profile(doc: &Document, p: &mut Profile) {
    let n = doc.sections().len();
    p.insert("sections", n.to_string());
    let columns: Vec<String> = (0..n)
        .map(|k| doc.nth_section(k).columns.to_string())
        .collect();
    p.insert("columns", columns.join(" "));
    let own = (1..n).filter(|&k| doc.has_own_headers(k)).count();
    p.insert("sections with own headers", own.to_string());
    let used = (0..n)
        .filter(|&k| doc.has_own_headers(k))
        .flat_map(|k| StoryId::HEADERS.map(|id| doc.header_story(k, id)))
        .filter(|s| s.paras.len() > 1 || !s.paras[0].text.is_empty())
        .count();
    p.insert("headers and footers in use", used.to_string());
}

#[test]
fn survey() {
    each_file(|name, bytes| {
        let (doc, warnings) = open(name, bytes);
        eprintln!("== {name}");
        for (k, v) in profile(&doc) {
            eprintln!("  {k}: {v}");
        }
        for w in warnings {
            eprintln!("  warning: {w}");
        }
        Vec::new()
    });
}

#[test]
fn docx_round_trip_changes_nothing() {
    each_file(|name, bytes| {
        let (doc, _) = open(name, bytes);
        match through_docx(&doc) {
            Ok(back) => changes(&doc, &back),
            Err(e) => vec![format!("could not read its own .docx: {e}")],
        }
    });
}

#[test]
fn second_save_changes_nothing_more() {
    each_file(|name, bytes| {
        let (doc, _) = open(name, bytes);
        let Ok(once) = through_docx(&doc) else {
            return vec!["could not read its own .docx".into()];
        };
        match through_docx(&once) {
            Ok(twice) => changes(&once, &twice),
            Err(e) => vec![format!("could not read its second .docx: {e}")],
        }
    });
}

/// Saving what was read back from Quill's own .docx writes the same bytes
/// again: nothing is renumbered, reordered, dropped or added.
#[test]
fn second_save_writes_the_same_bytes() {
    each_file(|name, bytes| {
        let (doc, _) = open(name, bytes);
        let first = docx::write(&doc, 0);
        match docx::read(&first) {
            Ok(once) => differing_parts(&first, &docx::write(&once, 0)),
            Err(e) => vec![format!("could not read its own .docx: {e}")],
        }
    });
}

/// The package parts that differ between two saves, each with the first
/// place it differs.
fn differing_parts(a: &[u8], b: &[u8]) -> Vec<String> {
    let (Ok(za), Ok(zb)) = (Archive::open(a), Archive::open(b)) else {
        return vec!["a save is not a readable package".into()];
    };
    let mut names: Vec<&str> = za.names().chain(zb.names()).collect();
    names.sort_unstable();
    names.dedup();
    let mut out = Vec::new();
    for name in names {
        let (pa, pb) = (za.read(name).ok().flatten(), zb.read(name).ok().flatten());
        let (pa, pb) = (pa.unwrap_or_default(), pb.unwrap_or_default());
        if pa == pb {
            continue;
        }
        let at = pa.iter().zip(&pb).take_while(|(x, y)| x == y).count();
        let around = |p: &[u8]| {
            let s = at.saturating_sub(60);
            String::from_utf8_lossy(&p[s..(at + 60).min(p.len())]).into_owned()
        };
        out.push(format!(
            "second save differs in {name} at byte {at}:\n    first  {}\n    second {}",
            around(&pa),
            around(&pb)
        ));
    }
    out
}

#[test]
fn native_round_trip_changes_nothing() {
    each_file(|name, bytes| {
        let (doc, _) = open(name, bytes);
        match native::read(&native::write(&doc, 0)) {
            Ok(back) => changes(&doc, &back),
            Err(e) => vec![format!("could not read its own .qwp: {e}")],
        }
    });
}

#[test]
fn rtf_round_trip_changes_nothing() {
    each_file(|name, bytes| {
        let (doc, _) = open(name, bytes);
        match rtf::read(&rtf::write(&doc)) {
            Ok(back) => changes(&doc, &back),
            Err(e) => vec![format!("could not read its own .rtf: {e}")],
        }
    });
}

// Edits next to each feature, then a round trip.

/// The format typed text takes at `at`: the character before's, or the
/// first character's at the start, without its picture, note or tracked
/// change.
fn typing_format(doc: &Document, at: Position) -> CharProps {
    let p = &doc.main.paras[at.para];
    let chp = match p.text[..at.offset].chars().next_back() {
        Some(c) => p.chp_of_char(at.offset - c.len_utf8()),
        None if p.text.is_empty() => p.mark_chp,
        None => p.chp_of_char(0),
    };
    CharProps {
        object: 0,
        rev: 0,
        ..chp
    }
}

/// Whether `c` stands for a feature: a note or comment reference, a
/// citation, a picture or a field.
fn is_feature_mark(c: char) -> bool {
    matches!(
        c,
        chars::FOOTNOTE
            | chars::ANNOTATION
            | chars::CITATION
            | chars::OBJECT
            | chars::FIELD_PAGE
            | chars::FIELD_PAGES
            | chars::FIELD_DATE
            | chars::FIELD_TIME
    )
}

/// Where to type next to the features in the main text: either side of
/// every feature mark, and at the start and end of every table cell, list
/// item and framed paragraph. Row ends hold no text, so they are skipped.
fn feature_spots(doc: &Document) -> Vec<Position> {
    let mut spots = Vec::new();
    for (i, p) in doc.main.paras.iter().enumerate() {
        if p.row.is_some() {
            continue;
        }
        if p.pap.in_table || p.pap.list.is_some() || p.pap.frame.is_some() {
            spots.push(Position::new(i, 0));
            spots.push(Position::new(i, p.text.len()));
        }
        for (k, c) in p.text.char_indices().filter(|&(_, c)| is_feature_mark(c)) {
            spots.push(Position::new(i, k));
            spots.push(Position::new(i, k + c.len_utf8()));
        }
    }
    spots.sort_unstable();
    spots.dedup();
    spots
}

/// Type a word at every spot `feature_spots` finds, last first so the
/// earlier positions stay where they were, and split every third list item
/// in two, as inserting an item would. Returns how many edits were made.
fn edit_next_to_features(doc: &mut Document) -> usize {
    let spots = feature_spots(doc);
    for &at in spots.iter().rev() {
        let chp = typing_format(doc, at);
        doc.insert_text(StoryId::Main, at, "edit", chp);
    }
    let items: Vec<usize> = (0..doc.main.paras.len())
        .filter(|&i| doc.main.paras[i].pap.list.is_some())
        .step_by(3)
        .collect();
    for &i in items.iter().rev() {
        let text = &doc.main.paras[i].text;
        let middle = text
            .char_indices()
            .map(|(k, _)| k)
            .find(|&k| k >= text.len() / 2)
            .unwrap_or(text.len());
        doc.split_paragraph(StoryId::Main, Position::new(i, middle));
    }
    spots.len() + items.len()
}

#[test]
fn edits_next_to_features_survive_a_round_trip() {
    each_file(|name, bytes| {
        let (mut doc, _) = open(name, bytes);
        let edits = edit_next_to_features(&mut doc);
        let mut out = match through_docx(&doc) {
            Ok(back) => changes(&doc, &back),
            Err(e) => vec![format!("could not read its own .docx: {e}")],
        };
        if !out.is_empty() {
            out.insert(0, format!("after {edits} edits next to its features:"));
        }
        out
    });
}

#[test]
fn accepting_or_rejecting_every_change_survives_a_round_trip() {
    each_file(|name, bytes| {
        let (doc, _) = open(name, bytes);
        if !doc.has_changes() {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (accept, what) in [(true, "Accept All"), (false, "Reject All")] {
            let mut d = doc.clone();
            d.resolve_all_changes(accept);
            if d.has_changes() {
                out.push(format!("{what} left tracked changes"));
            }
            let found = match through_docx(&d) {
                Ok(back) => changes(&d, &back),
                Err(e) => vec![format!("could not read its own .docx: {e}")],
            };
            if !found.is_empty() {
                out.push(format!("after {what}:"));
                out.extend(found);
            }
        }
        out
    });
}

// Random edits, with a round trip after every few.

/// A small seeded generator, so a failure can be repeated.
struct Lcg(u64);

impl Lcg {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % n.max(1)
    }
}

/// One random edit in the main text: type a word, start a new paragraph,
/// or delete a few characters, somewhere in a paragraph that is not a row
/// end. Returns what it did.
fn random_edit(doc: &mut Document, rng: &mut Lcg) -> String {
    let editable: Vec<usize> = (0..doc.main.paras.len())
        .filter(|&i| doc.main.paras[i].row.is_none())
        .collect();
    let i = editable[rng.below(editable.len())];
    let text = &doc.main.paras[i].text;
    let bounds: Vec<usize> = text
        .char_indices()
        .map(|(k, _)| k)
        .chain([text.len()])
        .collect();
    let b = rng.below(bounds.len());
    let at = Position::new(i, bounds[b]);
    match rng.below(3) {
        0 => {
            let chp = typing_format(doc, at);
            doc.insert_text(StoryId::Main, at, "stress", chp);
            format!("typed at {at:?}")
        }
        1 => {
            doc.split_paragraph(StoryId::Main, at);
            format!("split at {at:?}")
        }
        _ => {
            let end = Position::new(i, bounds[(b + 1 + rng.below(5)).min(bounds.len() - 1)]);
            doc.delete(StoryId::Main, at, end);
            format!("deleted {at:?} to {end:?}")
        }
    }
}

/// `doc` as a .docx save of it should read back. A bibliography whose
/// entries an edit has split into separate blocks can no longer be updated
/// (`existing_bibliography` will not take the text between them), so it is
/// saved as plain text, with no BIBLIOGRAPHY field round it.
fn as_saved(doc: &Document) -> std::borrow::Cow<'_, Document> {
    let mut d = doc.clone();
    // Nor is one end of a kept field whose other end was edited away.
    d.drop_loose_field_marks();
    if d.existing_bibliography().is_none() {
        d.props.bibliography = None;
    }
    std::borrow::Cow::Owned(d)
}

/// Edits between round trips.
const EDITS_PER_ROUND: usize = 10;

/// Rounds of random edits per file: QUILL_STRESS_ROUNDS, or 5.
fn rounds() -> usize {
    std::env::var("QUILL_STRESS_ROUNDS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(5)
}

#[test]
fn random_edits_survive_repeated_round_trips() {
    each_file(|name, bytes| {
        let (doc, _) = open(name, bytes);
        // Start from Quill's own save, so what the first save loses (which
        // docx_round_trip_changes_nothing reports) does not hide what the
        // edits break.
        let Ok(mut doc) = through_docx(&doc) else {
            return vec!["could not read its own .docx".into()];
        };
        let seed = name
            .bytes()
            .fold(0u64, |h, b| h.wrapping_mul(31) ^ b as u64);
        let mut rng = Lcg(seed);
        for round in 0..rounds() {
            let mut log = Vec::new();
            for _ in 0..EDITS_PER_ROUND {
                log.push(random_edit(&mut doc, &mut rng));
            }
            let back = match through_docx(&doc) {
                Ok(back) => back,
                Err(e) => return vec![format!("round {round}: could not read its own .docx: {e}")],
            };
            let found = changes(&as_saved(&doc), &back);
            if !found.is_empty() {
                let mut out = vec![format!(
                    "round {round}, seed {seed}, after: {}",
                    log.join("; ")
                )];
                out.extend(found);
                return out;
            }
            // Go on editing what was read back, as a person reopening the
            // file would.
            doc = back;
        }
        Vec::new()
    });
}

// What each corpus file must read as: the features it is about, kept as
// live structure, and the warnings Quill must (or must not) give.

struct Expected {
    file: &'static str,
    profile: &'static [(&'static str, &'static str)],
    warns: &'static [&'static str],
    never_warns: &'static [&'static str],
}

const EXPECTED: &[Expected] = &[
    Expected {
        file: "01-formatting",
        profile: &[("letters", "4922"), ("framed paragraphs", "2")],
        warns: &[report::SHADING_COLORS],
        never_warns: &[report::CHARACTER_STYLES],
    },
    Expected {
        file: "02-styles-and-toc",
        profile: &[
            ("letters", "3705"),
            (
                "paragraph styles used",
                "Body Follow, Code Block, Lead Paragraph, Normal, Pull Quote, Subtitle, \
                 Title, heading 1, heading 2, heading 3, heading 4, toc 1, toc 2, toc 3, toc 4",
            ),
            ("header rows", "1"),
        ],
        warns: &[],
        never_warns: &[report::CHARACTER_STYLES],
    },
    Expected {
        file: "03-lists",
        profile: &[
            ("list items", "30"),
            ("lists", "5"),
            ("deepest list level", "3"),
            (
                "list numbers",
                "1. • • o ■ • 1.1. 1. 1.1. 1.2. 1.2.1. 1.2.2. 1.3. 2. 2.1. 3. \
                 a) b) i) ii) I) A) c) e) f) g) • • • 2.",
            ),
        ],
        warns: &[],
        never_warns: &[report::NUMBERING],
    },
    Expected {
        file: "04-tables",
        profile: &[
            ("table rows", "71"),
            ("cells", "149"),
            ("nested rows", "1"),
            ("header rows", "1"),
            ("unsplit rows", "60"),
            ("floating rows", "1"),
            ("merge tops", "1"),
            ("merged below", "1"),
        ],
        warns: &[],
        never_warns: &[report::NESTED_TABLES],
    },
    Expected {
        file: "05-sections",
        profile: &[
            ("sections", "5"),
            ("columns", "1 1 3 2 1"),
            ("headers and footers in use", "6"),
            ("page fields", "2"),
            ("pages fields", "1"),
        ],
        warns: &[],
        never_warns: &[],
    },
    Expected {
        file: "06-images",
        profile: &[
            ("pictures", "13"),
            ("described pictures", "5"),
            ("framed paragraphs", "5"),
            ("headers and footers in use", "1"),
        ],
        warns: &[report::ANCHORED],
        never_warns: &[report::PICTURES],
    },
    Expected {
        file: "07-fields-and-forms",
        profile: &[
            ("date fields", "1"),
            ("pages fields", "1"),
            ("letters", "429"),
        ],
        warns: &[report::FIELDS],
        never_warns: &[],
    },
    Expected {
        file: "08-notes-and-references",
        profile: &[
            ("footnotes", "6"),
            ("custom note marks", "1"),
            ("links", "3"),
            ("pictures", "2"),
            ("sections", "3"),
            ("columns", "1 2 1"),
        ],
        warns: &[report::FOOTNOTES],
        never_warns: &[report::ENDNOTES],
    },
    Expected {
        file: "09-tracked-changes",
        profile: &[
            ("inserted chars", "99"),
            ("deleted chars", "95"),
            ("reformatted chars", "35"),
            ("comments", "3"),
            ("comment authors", "Ada Lovelace, Bo Diddley, Cy Twombly"),
            ("footnotes", "1"),
        ],
        warns: &[],
        never_warns: &[report::TRACKED_CHANGES],
    },
    Expected {
        file: "10-comment-threads",
        profile: &[
            ("comments", "5"),
            ("comment replies", "2"),
            ("comment authors", "Ada Lovelace, Bo Diddley, Cy Twombly"),
        ],
        warns: &[],
        never_warns: &[report::ASIDE_COMMENTS],
    },
    Expected {
        file: "11-citations",
        profile: &[
            ("citations", "2"),
            ("sources", "2"),
            ("bibliography", "true"),
        ],
        warns: &[],
        never_warns: &[report::FIELDS],
    },
    Expected {
        file: "12-shapes-warning",
        profile: &[("framed paragraphs", "4"), ("letters", "901")],
        warns: &[report::DRAWINGS, report::TEXT_BOXES],
        never_warns: &[report::TEXT_BOXES_LOST],
    },
    Expected {
        file: "13-content-controls-warning",
        profile: &[("letters", "333"), ("table rows", "1")],
        warns: &[report::CONTROLS],
        never_warns: &[],
    },
    Expected {
        file: "14-long-document",
        profile: &[
            ("letters", "24007"),
            ("footnotes", "24"),
            ("headers and footers in use", "2"),
            ("page fields", "1"),
        ],
        warns: &[],
        never_warns: &[],
    },
    Expected {
        file: "15-equations-warning",
        profile: &[("letters", "175")],
        warns: &[report::EQUATIONS],
        never_warns: &[],
    },
    Expected {
        file: "16-merged-cell-borders",
        profile: &[
            ("table rows", "3"),
            ("cells", "8"),
            ("merge tops", "1"),
            ("merged below", "2"),
        ],
        warns: &[],
        never_warns: &[],
    },
    Expected {
        file: "17-repeating-headers",
        profile: &[
            ("table rows", "70"),
            ("cells", "210"),
            ("header rows", "1"),
            ("unsplit rows", "35"),
        ],
        warns: &[],
        never_warns: &[],
    },
    Expected {
        file: "18-floating-nested-table",
        profile: &[
            ("table rows", "2"),
            ("nested rows", "1"),
            ("floating rows", "1"),
            ("framed paragraphs", "3"),
        ],
        warns: &[],
        never_warns: &[report::NESTED_TABLES],
    },
    Expected {
        file: "19-margins-float-and-table",
        profile: &[
            ("sections", "3"),
            ("floating rows", "1"),
            ("table rows", "3"),
        ],
        warns: &[],
        never_warns: &[report::PAGE_STYLES],
    },
    Expected {
        file: "20-line-metrics",
        profile: &[("letters", "3746"), ("page fields", "1")],
        warns: &[],
        never_warns: &[],
    },
];

/// Each corpus file reads with the features it is about, and warns about
/// what it should and only that.
#[test]
fn opens_with_its_features_and_warnings() {
    each_file(|name, bytes| {
        let Some(want) = EXPECTED.iter().find(|e| name.starts_with(e.file)) else {
            return vec!["has no entry in EXPECTED".into()];
        };
        let (doc, warnings) = open(name, bytes);
        let have = profile(&doc);
        let mut out = Vec::new();
        for (k, v) in want.profile {
            let got = have.get(k).map_or("0", |s| s.as_str());
            if got != *v {
                out.push(format!("{k}: want {v}, have {got}"));
            }
        }
        for w in want.warns.iter().filter(|w| !warnings.contains(w)) {
            out.push(format!("did not warn: {w}"));
        }
        for w in want.never_warns.iter().filter(|w| warnings.contains(w)) {
            out.push(format!("warned: {w}"));
        }
        out
    });
}

/// Quill has one kind of note in a document. What it says of a file with both is
/// what a converted copy has.
#[test]
fn footnotes_beside_endnotes_are_said_to_become_endnotes() {
    use quill_formats::{docx, zip::Archive};
    const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    const RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
    const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let note = |kind: &str| {
        format!(
            r#"<w:{kind}s xmlns:w="{W}"><w:{kind} w:id="1"><w:p><w:r><w:t>The {kind}</w:t></w:r></w:p></w:{kind}></w:{kind}s>"#
        )
    };
    for kinds in [&["endnote"][..], &["footnote"], &["footnote", "endnote"]] {
        let mut file = quill_formats::zip::Writer::new(0);
        let (mut marks, mut links) = (String::new(), String::new());
        for kind in kinds {
            marks += &format!(r#"<w:r><w:{kind}Reference w:id="1"/></w:r>"#);
            links += &format!(
                r#"<Relationship Id="{kind}" Type="{OFFICE}/{kind}s" Target="{kind}s.xml"/>"#
            );
            file.add(&format!("word/{kind}s.xml"), note(kind).as_bytes());
        }
        let main = format!(
            r#"<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t>Ada</w:t></w:r>{marks}</w:p></w:body></w:document>"#
        );
        let links = format!(r#"<Relationships xmlns="{RELS}">{links}</Relationships>"#);
        file.add("word/document.xml", main.as_bytes());
        file.add("word/_rels/document.xml.rels", links.as_bytes());
        let path = std::env::temp_dir().join(format!("quill-notes-{}.docx", std::process::id()));
        std::fs::write(&path, file.finish()).unwrap();
        let (doc, said) = quill_formats::load_reported(&path, true).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert!(!said.notes().contains(&report::ENDNOTES));
        let has_both = kinds.len() == 2;
        assert_eq!(said.notes().contains(&report::FOOTNOTES), has_both);
        let copy = docx::write(&doc, 0);
        let copy = Archive::open(&copy).unwrap();
        let part = |name: &str| {
            let bytes = copy.read(name).unwrap().unwrap_or_default();
            String::from_utf8(bytes).unwrap()
        };
        let (last, other) = match kinds {
            ["footnote"] => ("word/footnotes.xml", "word/endnotes.xml"),
            _ => ("word/endnotes.xml", "word/footnotes.xml"),
        };
        for kind in kinds {
            assert!(part(last).contains(&format!("The {kind}")), "{kinds:?}");
        }
        assert!(!part(other).contains("The "), "{kinds:?}");
    }
}
