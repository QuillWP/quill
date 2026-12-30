//! Writes what the fields of a form hold now into them. Which text is in which
//! field is known from the document (`quill_core::control`), so all of it can be
//! new, or none of it can be left. The letters cannot say that: none that were
//! there have to be there still.

use super::headers::MAIN;
use super::parts::{Parts, with_parts};
use super::patch::{settled_as, spliced_in};
use super::source::{DocxSource, Inside, SourceMap, TextSpan};
use super::weave::{blank_splices, split_text_splices};
use quill_core::control::{ControlId, Field};
use quill_core::{Document, Paragraph};
use std::collections::HashMap;

/// A field of the file, and what the document has in it now.
struct Value {
    field: Field,
    /// Which it is in the document.
    id: ControlId,
    /// Its text, with what is known of its letters.
    now: Paragraph,
}

/// The fields in each paragraph of `old`, which is what `source` has, with what
/// `doc` has in them. None if there are none, or if `doc` does not have the same.
fn values(source: &DocxSource, old: &[Paragraph], doc: &Document) -> Option<Vec<Vec<Value>>> {
    let ids = &source.letters(old)?.controls;
    if ids.is_empty() {
        return None;
    }
    let mut ids = ids.iter();
    let mut now: HashMap<ControlId, (&Paragraph, Field)> = HashMap::new();
    for para in &doc.main.paras {
        now.extend(
            para.controls
                .fields()
                .map(|field| (field.id, (para, field))),
        );
    }
    let mut value = |field: Field| {
        let id = *ids.next()?;
        let (there, own) = now.get(&id)?;
        let now = there.slice(own.start, own.end);
        Some(Value { field, id, now })
    };
    let paras = old.iter();
    let values = paras.map(|para| para.controls.fields().map(&mut value).collect());
    let values = values.collect::<Option<Vec<Vec<Value>>>>()?;
    ids.next().is_none().then_some(values)
}

/// Whether `doc` leaves what is locked in `source` as it is. What a lock says is
/// not always clear, and then the file is more careful than the document.
pub(super) fn keeps_locked(source: &DocxSource, old: &[Paragraph], doc: &Document) -> bool {
    let is_kept = |map: &SourceMap, i: usize, values: &[Value]| {
        let is_new =
            |value: &Value| old[i].text[value.field.start..value.field.end] != value.now.text;
        !values.iter().any(is_new)
            || places(map, i, values).is_some_and(|places| {
                let mut both = places.iter().zip(values);
                both.all(|((piece, _), value)| !piece.is_fixed || !is_new(value))
            })
    };
    source.map().is_ok_and(|map| {
        values(source, old, doc)
            .is_some_and(|all| (0..).zip(&all).all(|(i, values)| is_kept(map, i, values)))
    })
}

/// `source` with the text that `doc` has in each field of a form, and all else as
/// it was: what is left to do is the same as if that had been the file. `old`
/// is what is in the file. One of `blanks` with nothing in it becomes what is there.
/// None if they have that already, or if any of them has no place of its own for it.
pub(super) fn filled(
    (source, old): (&DocxSource, &[Paragraph]),
    doc: &Document,
    blanks: &HashMap<ControlId, String>,
    secs: u64,
) -> Option<DocxSource> {
    if source.place() != MAIN {
        return None;
    }
    let map = source.map().ok()?;
    let mut splices = Vec::new();
    // Each paragraph that changes, as it will be.
    let mut wanted: HashMap<usize, Paragraph> = HashMap::new();
    for ((i, para), values) in old.iter().enumerate().zip(values(source, old, doc)?) {
        // The same words can have been typed again.
        let is_new = |value: &Value| {
            let was = para.slice(value.field.start, value.field.end);
            let now = &value.now;
            was.text != now.text || !was.identity.numbers().eq(now.identity.numbers())
        };
        if values.iter().any(is_new) {
            for ((piece, inside), value) in places(map, i, &values)?.into_iter().zip(&values) {
                let was = &para.text[value.field.start..value.field.end];
                let now = value.now.text.as_str();
                let blank = blanks.get(&value.id).filter(|_| now.is_empty());
                match (blank, inside) {
                    (Some(blank), _) => splices.push((piece.text.clone(), blank.clone())),
                    _ if was == now => {}
                    (None, Inside::Text(text, more)) => {
                        split_text_splices(map, (text, more), (was, now), i, &mut splices).ok()?;
                    }
                    (None, Inside::Blank(blank)) => {
                        blank_splices((map.xml(), blank), now, i, &mut splices).ok()?;
                    }
                }
            }
            wanted.insert(i, with_values(para, &values));
        }
    }
    if wanted.is_empty() {
        return None;
    }
    let parts = Parts {
        main: spliced_in(map, splices)?,
        beside: map.beside().clone(),
    };
    let filled = source.with(with_parts(source.bytes(), map, &parts, secs)?);
    let mut read = settled_as(&filled, filled.bytes(), &doc.fonts)?;
    if read.main.paras.len() != old.len() {
        return None;
    }
    for (i, para) in read.main.paras.iter_mut().enumerate() {
        let want = wanted.get(&i).unwrap_or(&old[i]);
        if (&para.text, &para.controls) != (&want.text, &want.controls) {
            return None;
        }
        para.identity = want.identity.clone();
    }
    filled.note_letters_as(source, &read)?;
    Some(filled)
}

/// The controls of `source` that have no text and no run for it, as they are there.
/// `old` is what is in the file.
pub(super) fn blanks(source: &DocxSource, old: &[Paragraph]) -> Option<HashMap<ControlId, String>> {
    let map = source.map().ok()?;
    let mut ids = source.letters(old)?.controls.iter();
    let mut out = HashMap::new();
    for (i, para) in old.iter().enumerate() {
        let fields: Vec<Field> = para.controls.fields().collect();
        if fields.is_empty() {
            continue;
        }
        for (piece, inside) in places_of(map, i, &fields)? {
            let id = *ids.next()?;
            if matches!(inside, Inside::Blank(_)) {
                out.insert(id, map.xml().get(piece.text.clone())?.to_string());
            }
        }
    }
    Some(out)
}

/// `doc` with a letter in each field that has nothing in it, so that it can be told
/// which side of one the text beside it is on. None if there are no such fields.
pub(super) fn held_open(doc: &Document) -> Option<Document> {
    let mut fields = doc
        .main
        .paras
        .iter()
        .flat_map(|para| para.controls.fields());
    if !fields.any(|field| field.is_empty()) {
        return None;
    }
    let mut held = doc.clone();
    for para in &mut held.main.paras {
        let empty = para.controls.fields().filter(|field| field.is_empty());
        let empty: Vec<Field> = empty.collect();
        for field in empty.iter().rev() {
            let look = doc.control(field.id)?.look.0;
            para.insert_in(Some(field.id), field.start, "x", look);
        }
    }
    Some(held)
}

/// The control of a field, and where the text in it is or goes.
type Place<'a> = (&'a TextSpan, &'a Inside);

fn places<'a>(map: &'a SourceMap, i: usize, values: &[Value]) -> Option<Vec<Place<'a>>> {
    let fields: Vec<Field> = values.iter().map(|value| value.field).collect();
    places_of(map, i, &fields)
}

/// The place of each of the `fields` of old paragraph `i`. None if they are not all
/// known as such in the file.
fn places_of<'a>(map: &'a SourceMap, i: usize, fields: &[Field]) -> Option<Vec<Place<'a>>> {
    let span = map.paragraphs().get(i)?.as_ref().ok()?;
    let mut at = 0;
    let mut out = Vec::new();
    let mut found = Vec::new();
    for piece in &span.pieces {
        let start = at;
        at += piece.decoded(map.xml())?.len();
        if let Some(inside) = piece.inside.as_deref() {
            found.push((start, at));
            out.push((piece, inside));
        }
    }
    // One that is not known as a field could stand next to one with nothing in
    // it, and look the same.
    let fields = fields.iter().map(|field| (field.start, field.end));
    found.into_iter().eq(fields).then_some(out)
}

/// `para` with each field's value in it, letters and all.
fn with_values(para: &Paragraph, values: &[Value]) -> Paragraph {
    let mut out = para.clone();
    for Value { field, now, .. } in values.iter().rev() {
        out.remove(field.start, field.end);
        out.insert_in(Some(field.id), field.start, &now.text, para.mark_chp);
        // The same with the numbers of the letters.
        let end = field.start + now.text.len();
        let mut letters = out.slice(0, field.start);
        letters.append(now);
        letters.append(&out.slice(end, out.len()));
        letters.identity.take_mark(&out.identity);
        out.identity = letters.identity;
    }
    out
}
