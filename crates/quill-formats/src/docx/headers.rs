//! Headers and footers in a save. Each has a part of its own in the file,
//! which a save changes as it does the main one: the document is turned so
//! that the header is its main text. One that the file does not have yet
//! gets a part first.

use super::namespaces::{RELATIONSHIPS, WORD, is_strict};
use super::package::{Package, links_of};
use super::parts::{Parts, add_part};
use super::patch::Uncovered;
use super::source::SourceMap;
use quick_xml::Reader;
use quick_xml::events::Event;
use quill_core::notes::note_start;
use quill_core::story::Story;
use quill_core::{Document, Paragraph, StoryId};
use std::collections::BTreeMap;
use std::ops::Range;

/// A text of a document: the main one, or a header or footer of its own that
/// a section has.
pub(super) type Place = (usize, StoryId);

pub(super) const MAIN: Place = (0, StoryId::Main);
/// The text of all notes, in the order of the text that refers to them. It is
/// in two parts, and this is the one with the footnotes.
pub(super) const NOTES: Place = (0, StoryId::Notes);
/// The same text as it is in the part with the endnotes.
pub(super) const ENDNOTES: Place = (1, StoryId::Notes);

/// Each header and footer of `doc`, with where it is, and then the text of its
/// notes if it has any.
pub(super) fn stories(doc: &Document) -> impl Iterator<Item = (Place, &Story)> {
    let sets = doc.header_sets().into_iter().enumerate();
    let own = sets.filter(|(k, (source, _))| k == source);
    let own = own.flat_map(|(k, (_, set))| {
        let places = StoryId::HEADERS.into_iter().map(move |id| (k, id));
        places.zip(set)
    });
    let has_notes = doc.notes.paras.iter().any(|p| note_start(p).is_some());
    own.chain(has_notes.then_some((NOTES, &doc.notes)))
}

/// The parts that the text at `place`, one of `stories`, is in.
pub(super) fn parts_of(place: Place) -> impl Iterator<Item = Place> {
    [place]
        .into_iter()
        .chain((place == NOTES).then_some(ENDNOTES))
}

/// The text `was` of all notes with those in the part at `place` as they are in
/// `is`. None if the two do not have the same notes in the same order.
pub(super) fn with_notes_at(
    (map, place): (&SourceMap, Place),
    was: &[Paragraph],
    is: &[Paragraph],
) -> Option<Vec<Paragraph>> {
    let starts = |paras: &[Paragraph]| -> Vec<(usize, u32)> {
        let all = paras.iter().enumerate();
        all.filter_map(|(i, para)| Some((i, note_start(para)?)))
            .collect()
    };
    let (old, new) = (starts(was), starts(is));
    let ids = |all: &[(usize, u32)]| all.iter().map(|(_, id)| *id).collect::<Vec<_>>();
    if ids(&old) != ids(&new)
        || [was, is]
            .iter()
            .any(|all| all.first().is_some_and(|p| note_start(p).is_none()))
    {
        return None;
    }
    let mut out = Vec::with_capacity(is.len());
    for (k, (_, id)) in old.iter().enumerate() {
        let (paras, all) = match map.note(*id) == Some(place) {
            true => (is, &new),
            false => (was, &old),
        };
        let end = all.get(k + 1).map_or(paras.len(), |(at, _)| *at);
        out.extend_from_slice(&paras[all[k].0..end]);
    }
    Some(out)
}

/// `doc` with the text at `place` as its main text. The main text is then
/// after the headers, so that all there is can still be compared.
pub(super) fn turned_to(mut doc: Document, place: Place) -> Option<Document> {
    if place == MAIN {
        return Some(doc);
    }
    let story = std::mem::replace(story_mut(&mut doc, place)?, Story { paras: Vec::new() });
    let text = std::mem::replace(&mut doc.main, story);
    doc.headers.push(text);
    Some(doc)
}

/// The header or footer at `place`, if that section has its own, or the notes.
pub(super) fn story_mut(doc: &mut Document, (k, id): Place) -> Option<&mut Story> {
    if id == StoryId::Notes {
        return Some(&mut doc.notes);
    }
    let at = StoryId::HEADERS.iter().position(|other| *other == id)?;
    doc.own_headers_mut(k)?.get_mut(at)
}

/// Put a part into `parts` for each header and footer of `doc` that needs
/// one of its own and has none in the file. It says what the section had
/// until now, so that only what is new there remains to be written. Returns
/// which those are.
pub(super) fn add(
    parts: &mut Parts,
    map: &SourceMap,
    doc: &Document,
) -> Result<Vec<Place>, Uncovered> {
    let refused = Uncovered::Other("headers and footers");
    let sets = doc.header_sets();
    let blank = |id| quill_core::document::blank_header(&doc.styles, id);
    // What the sections name more.
    let mut named: BTreeMap<usize, String> = BTreeMap::new();
    let mut added = Vec::new();
    for ((k, id), story) in stories(doc) {
        if id == StoryId::Notes || map.header((k, id)).is_some() {
            continue;
        }
        let at = StoryId::HEADERS.iter().position(|other| *other == id);
        // Without one a section shows what the one before does.
        let shown = match k.checked_sub(1) {
            Some(before) => at.and_then(|at| sets[before].1.get(at)).cloned(),
            None => Some(blank(id)),
        };
        if shown.as_ref() == Some(story) {
            continue;
        }
        let from = (0..k).rev().find_map(|k| map.header((k, id)));
        let reference = add_one(parts, map, id, from).ok_or(refused)?;
        named.entry(k).or_default().push_str(&reference);
        added.push((k, id));
    }
    if named.is_empty() {
        return Ok(added);
    }
    let main = with_references(&parts.main, sets.len(), &named);
    parts.main = main.ok_or(refused)?;
    Ok(added)
}

/// Add a part for `id`, the same as the one called `from` if there is that.
/// Returns the element that names it in a section.
fn add_one(parts: &mut Parts, map: &SourceMap, id: StoryId, from: Option<&str>) -> Option<String> {
    let package = map.package();
    let kind = if id.is_footer() { "footer" } else { "header" };
    let main = &package.main().name;
    let dir = &main[..main.rfind('/').map_or(0, |at| at + 1)];
    let is_free = |file: &String| {
        let name = format!("{dir}{file}");
        let has_none =
            |name: &str| package.part(name).is_none() && !parts.beside.contains_key(name);
        has_none(&name) && has_none(&links_of(&name)) && !package.lacks(&name)
    };
    let mut files =
        (1..=package.parts.len() + parts.beside.len() + 1).map(|n| format!("{kind}{n}.xml"));
    let file = files.find(is_free)?;
    let (text, links) = match from {
        Some(from) => (
            parts.beside.get(from)?.clone(),
            links_of_part(parts, package, from)?,
        ),
        None => {
            let tag = if id.is_footer() { "ftr" } else { "hdr" };
            let head = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
            let spaces = format!(r#"xmlns:w="{WORD}" xmlns:r="{RELATIONSHIPS}""#);
            (format!("{head}\n<w:{tag} {spaces}><w:p/></w:{tag}>"), None)
        }
    };
    let name = format!("{dir}{file}");
    if let Some(links) = links {
        parts.beside.insert(links_of(&name), links);
    }
    parts.beside.insert(name, text);
    let link = add_part((&mut parts.beside, package), (&file, kind))?;
    let which = match id {
        StoryId::FirstHeader | StoryId::FirstFooter => "first",
        StoryId::EvenHeader | StoryId::EvenFooter => "even",
        _ => "default",
    };
    Some(format!(
        r#"<w:{kind}Reference xmlns:w="{WORD}" xmlns:r="{RELATIONSHIPS}" w:type="{which}" r:id="{link}"/>"#
    ))
}

/// The relationships of the part `name`, if it has any. None if they cannot
/// be read.
fn links_of_part(parts: &Parts, package: &Package, name: &str) -> Option<Option<String>> {
    match package.part(&links_of(name)) {
        Some(part) => Some(Some(parts.beside.get(&part.name)?.clone())),
        None => Some(None),
    }
}

/// `xml`, the main part, with the references `named` in its sections, of
/// which there are `count`.
fn with_references(xml: &str, count: usize, named: &BTreeMap<usize, String>) -> Option<String> {
    if is_strict(xml) {
        return None;
    }
    let (mut tags, end) = sections(xml)?;
    let mut out = xml.to_string();
    if tags.is_empty() && count == 1 {
        // There are no settings at all. How the only section starts makes no
        // difference, but Quill has it so when nothing says it.
        let prefix = xml[end..].strip_prefix("</")?.split("body").next()?;
        let open = format!("<{prefix}sectPr>");
        let start = format!(r#"<{prefix}type {prefix}val="continuous"/>"#);
        out.insert_str(end, &format!("{open}{start}</{prefix}sectPr>"));
        tags.push(end..end + open.len());
    }
    if tags.len() != count {
        return None;
    }
    // What the names in the references mean need not be said twice.
    let root = &xml[..xml.find("body").unwrap_or(0)];
    let known = [("w", WORD), ("r", RELATIONSHIPS)]
        .map(|(prefix, space)| format!(r#" xmlns:{prefix}="{space}""#));
    for (k, references) in named.iter().rev() {
        let mut references = references.clone();
        for space in known.iter().filter(|space| root.contains(&space[1..])) {
            references = references.replace(space.as_str(), "");
        }
        let tag = tags.get(*k)?.clone();
        match out[tag.clone()].strip_suffix("/>") {
            Some(open) => {
                let name = open[1..].split_whitespace().next()?.to_string();
                let with = format!("{open}>{references}</{name}>");
                out.replace_range(tag, &with);
            }
            None => out.insert_str(tag.end, &references),
        }
    }
    Some(out)
}

/// The start tags of the settings of the sections of the main part `xml`, in
/// order, and where the end tag of its body is.
fn sections(xml: &str) -> Option<(Vec<Range<usize>>, usize)> {
    let mut reader = Reader::from_str(xml);
    let mut open: Vec<String> = Vec::new();
    let (mut found, mut end) = (Vec::new(), None);
    loop {
        let from = usize::try_from(reader.buffer_position()).ok()?;
        let event = reader.read_event().ok()?;
        let at = from..usize::try_from(reader.buffer_position()).ok()?;
        let is_empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(e) | Event::Empty(e) => {
                let name = e.local_name().as_ref().to_string();
                let mut around = open.iter().rev().map(String::as_str);
                let is_own = match around.next() {
                    Some("body") => true,
                    Some("pPr") => around.next() == Some("p"),
                    _ => false,
                };
                let in_box = || open.iter().any(|name| name == "txbxContent");
                if name == "sectPr" && is_own && !in_box() {
                    found.push(at);
                }
                if !is_empty {
                    open.push(name);
                }
            }
            Event::End(_) => {
                if open.pop().as_deref() == Some("body") {
                    end = Some(at.start);
                }
            }
            Event::Eof => return Some((found, end?)),
            _ => {}
        }
    }
}
