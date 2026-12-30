//! The bookmarks of a document (`quill_core::bookmark`) in a file that is written
//! whole: a `w:bookmarkStart` and a `w:bookmarkEnd` between the runs of the text
//! that each is in. A bookmark goes with its text, into whatever part that is
//! written to. Its number there can be a new one: nothing else goes by it.

use super::write::{header_parts, whole_mark};
use crate::export::escape_attr;
use quill_core::bookmark::{BookmarkId, Edge, Side};
use quill_core::contents::{EntrySpan, marked_entry_spans};
use quill_core::control::Field;
use quill_core::{Document, Paragraph};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

/// The number and the name of each bookmark in the file being written.
pub(super) type Written = HashMap<BookmarkId, (u32, String)>;

/// The largest number that Word has for one.
const MAX_NUMBER: u32 = i32::MAX as u32;

/// The paragraphs of `doc` that a file has, by the part they are in.
fn parts(doc: &Document) -> Vec<Vec<&Paragraph>> {
    let mut parts = vec![doc.main.paras.iter().collect()];
    for (section, id, ..) in header_parts(doc) {
        parts.push(doc.header_story(section, id).paras.iter().collect());
    }
    // A note is there if the text has its mark.
    let ranges = doc.note_ranges();
    let mut seen = HashSet::new();
    let ids = quill_core::notes::note_ids(&doc.main.paras).into_iter();
    let notes = ids
        .filter(|id| seen.insert(*id))
        .filter_map(|id| ranges.get(&id));
    parts.push(
        notes
            .flat_map(|range| &doc.notes.paras[range.clone()])
            .collect(),
    );
    parts
}

/// The bookmarks that a file has of `doc`, whose bookmarks are settled. The rest
/// have an edge in the middle of what is one field there, or a name that another
/// has already, which Word would take out.
pub(super) fn written(doc: &Document) -> Written {
    let mut out = Written::new();
    if !doc.has_bookmarks() {
        return out;
    }
    let mut names = HashSet::new();
    for paras in parts(doc) {
        let mut all = Vec::new();
        let mut split = HashSet::new();
        for p in paras.into_iter().filter(|p| !p.bookmarks.is_empty()) {
            let mut marks = marked_entry_spans(p);
            marks.retain(|mark| whole_mark(p, mark));
            // What begins or ends a field kept from Word is one thing too.
            let is_marker = |at: usize| p.chp_of_char(at).field_marker;
            for edge in p.bookmarks.all() {
                let inside = 0 < edge.at && edge.at < p.len();
                let is_split = |m: &EntrySpan| m.start < edge.at && edge.at < m.end;
                if marks.iter().any(is_split)
                    || inside && is_marker(before(p, edge.at)) && is_marker(edge.at)
                {
                    split.insert(edge.id);
                }
                if edge.side == Side::Start {
                    all.push(edge.id);
                }
            }
        }
        let all = all.into_iter().filter(|id| !split.contains(id));
        let all: Vec<_> = all
            .filter_map(|id| Some((id, doc.bookmark(id)?)))
            .filter(|(_, known)| names.insert(known.name.to_lowercase()))
            .collect();
        // Each keeps its number if no other in the part has that.
        let mut used = HashSet::new();
        let mut others = Vec::new();
        for (id, known) in all {
            let number = known.number.parse().ok().filter(|n| *n <= MAX_NUMBER);
            match number.filter(|number| used.insert(*number)) {
                Some(number) => {
                    out.insert(id, (number, known.name.clone()));
                }
                None => others.push((id, known)),
            }
        }
        let mut free = (1..=MAX_NUMBER).filter(|number| !used.contains(number));
        for ((id, known), number) in others.into_iter().zip(&mut free) {
            out.insert(id, (number, known.name.clone()));
        }
    }
    out
}

/// Where the character before `at` begins.
fn before(p: &Paragraph, at: usize) -> usize {
    let last = p.text[..at].chars().next_back();
    at - last.map_or(0, char::len_utf8)
}

/// Whether a whole .docx would not have some bookmark that is in the text of `doc`.
pub(crate) fn leaves_any_out(doc: &Document) -> bool {
    if !doc.has_bookmarks() {
        return false;
    }
    let mut settled = doc.snapshot_for_save();
    settled.settle_bookmarks();
    let written = written(&settled);
    let mut has_other = false;
    doc.each_edge(&mut |edge| has_other |= !written.contains_key(&edge.id));
    has_other
}

/// A number for the first tracked change, after those of the bookmarks: Word has one
/// row of numbers for both.
pub(super) fn first_change(written: &Written) -> u32 {
    let last = written.values().map(|(number, _)| *number).max();
    last.filter(|last| *last < MAX_NUMBER / 2)
        .map_or(1, |last| last + 1)
}

/// The edges in `p` that the file has, in order.
pub(super) fn edges(p: &Paragraph, written: &Written) -> Vec<Edge> {
    let all = p.bookmarks.all().iter();
    all.filter(|edge| written.contains_key(&edge.id))
        .copied()
        .collect()
}

/// Where the runs of a paragraph are cut for its fields and bookmarks, in order.
pub(super) fn cuts(fields: &[Field], edges: &[Edge]) -> Vec<usize> {
    let mut at: Vec<usize> = fields.iter().flat_map(|f| [f.start, f.end]).collect();
    at.extend(edges.iter().map(|edge| edge.at));
    at.sort_unstable();
    at
}

pub(super) fn mark(edge: &Edge, written: &Written, out: &mut String) {
    let Some((number, name)) = written.get(&edge.id) else {
        return;
    };
    let _ = match edge.side {
        Side::Start => write!(
            out,
            r#"<w:bookmarkStart w:id="{number}" w:name="{}"/>"#,
            escape_attr(name)
        ),
        Side::End => write!(out, r#"<w:bookmarkEnd w:id="{number}"/>"#),
    };
}
