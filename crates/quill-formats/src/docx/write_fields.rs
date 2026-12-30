//! The fields of a form (`quill_core::control`) in a file that is written whole.
//! Each is one content control (`w:sdt`) with the runs of its text.

use super::sources::{BIBLIOGRAPHY_ID, BIBLIOGRAPHY_PART_ID, citation_control_id};
use super::write::whole_mark;
use crate::export::escape_attr;
use quill_core::contents::{EntrySpan, marked_entry_spans};
use quill_core::control::{Control, ControlId, Field};
use quill_core::{Document, Paragraph};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

/// The fields of `p` that a control can be written for, in order. One that is
/// partly in a citation, a picture or an index entry has none: those are several
/// runs that belong together.
pub(crate) fn kept(p: &Paragraph) -> Vec<Field> {
    if p.controls.is_empty() {
        return Vec::new();
    }
    let mut marks = marked_entry_spans(p);
    marks.retain(|mark| whole_mark(p, mark));
    let fields = p.controls.fields();
    fields.filter(|field| is_apart(p, *field, &marks)).collect()
}

/// Whether nothing with an end outside `field` is in it or around it.
fn is_apart(p: &Paragraph, field: Field, marks: &[EntrySpan]) -> bool {
    let (start, end) = (field.start, field.end);
    let crosses = |mark: &EntrySpan| mark.start < end && start < mark.end;
    if marks.iter().any(crosses) {
        return false;
    }
    if field.is_empty() {
        // The two sides can be of one citation.
        let sides = (0 < start && start < p.len()).then(|| {
            (
                p.chp_of_char(start - before(p, start)),
                p.chp_of_char(start),
            )
        });
        return sides.is_none_or(|(a, b)| a.zotero == 0 || a.zotero != b.zotero);
    }
    let mut looks = p.run_bounds().filter(|(s, e, _)| *s < end && start < *e);
    looks.all(|(_, _, look)| look.zotero == 0 && look.object == 0 && !look.field_marker)
}

/// The bytes of the character before `at`.
fn before(p: &Paragraph, at: usize) -> usize {
    let last = p.text[..at].chars().next_back();
    last.map_or(0, char::len_utf8)
}

/// Whether `doc` has a field that a whole .docx has only the text of.
pub(crate) fn leaves_any_out(doc: &Document) -> bool {
    let mut paras = doc.main.paras.iter();
    paras.any(|p| kept(p).len() < p.controls.fields().count())
}

/// The number that each control of the file has. A number is there only once, so
/// one that another control has already is left out: a control needs none.
pub(super) fn numbers(doc: &Document) -> HashMap<ControlId, i32> {
    let mut used = HashSet::from([BIBLIOGRAPHY_ID, BIBLIOGRAPHY_PART_ID]);
    used.extend(doc.citations.keys().map(|id| citation_control_id(*id)));
    let ids = doc.controls_in_text().into_iter();
    ids.filter_map(|id| Some((id, doc.control(id)?.number?)))
        .filter(|(_, number)| used.insert(*number))
        .collect()
}

/// The run bounds `from..to` cut at each of `cuts`, which are in order.
pub(super) fn cut(cuts: &[usize], (from, to): (usize, usize)) -> Vec<(usize, usize)> {
    let mut at = vec![from];
    at.extend(cuts.iter().filter(|cut| from < **cut && **cut < to));
    at.push(to);
    at.dedup();
    at.windows(2).map(|pair| (pair[0], pair[1])).collect()
}

/// Begins a control: all of it up to its text. `look` is how text typed in it
/// looks, as the properties of a run.
pub(super) fn begin(control: &Control, number: Option<i32>, look: &str, out: &mut String) {
    out.push_str("<w:sdt><w:sdtPr>");
    if !look.is_empty() {
        let _ = write!(out, "<w:rPr>{look}</w:rPr>");
    }
    for (name, value) in [("alias", &control.name), ("tag", &control.tag)] {
        if !value.is_empty() {
            let _ = write!(out, r#"<w:{name} w:val="{}"/>"#, escape_attr(value));
        }
    }
    if let Some(number) = number {
        let _ = write!(out, r#"<w:id w:val="{number}"/>"#);
    }
    if let Some(lock) = control.lock.name() {
        let _ = write!(out, r#"<w:lock w:val="{lock}"/>"#);
    }
    out.push_str("<w:text/></w:sdtPr><w:sdtContent>");
}

pub(super) fn end(out: &mut String) {
    out.push_str("</w:sdtContent></w:sdt>");
}
