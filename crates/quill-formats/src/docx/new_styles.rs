//! Puts styles that a document uses and its file does not have into the file.
//! Quill has built-in ones, such as the headings, that a file need not define.

use super::names;
use super::namespaces::is_strict;
use super::parts::Parts;
use super::patch::Uncovered;
use super::source::SourceMap;
use super::write::{character_style, paragraph_style};
use quick_xml::Reader;
use quick_xml::escape::unescape;
use quick_xml::events::Event;
use quill_core::props::StyleId;
use quill_core::story::Story;
use quill_core::{Document, Paragraph};
use std::collections::HashSet;

const END: &str = "</w:styles>";

/// Put the styles that `text`, which is what `doc` has in the file, is in and
/// the file does not have into `parts`, which are what it has, with those they
/// refer to.
pub(super) fn add(
    parts: &mut Parts,
    map: &SourceMap,
    doc: &Document,
    text: &[&Story],
) -> Result<(), Uncovered> {
    let refused = Err(Uncovered::Other("styles"));
    let paras = || text.iter().flat_map(|story| &story.paras);
    let paragraphs = missing(map, doc, paras());
    let characters = missing_characters(map, doc, paras());
    if paragraphs.is_empty() && characters.is_empty() {
        return Ok(());
    }
    let styles = map.styles();
    let part = map.package().beside_main("styles");
    let part = part.and_then(|part| parts.beside.get_mut(&part.name));
    let (Some(end), Some(part)) = (styles.rfind(END), part) else {
        return refused;
    };
    // A list is in another part.
    let is_listed = |id: &StyleId| doc.styles.get(*id).pap.list.is_some();
    if paragraphs.iter().any(is_listed) {
        return refused;
    }
    // Nor may its name be one that something in the file has already.
    let (Some(there), Some(named)) = (all_values(styles), all_values(map.xml())) else {
        return refused;
    };
    let is_taken = |name: &str| there.contains(name) || named.contains(name);
    let mut ids = names::style_ids(doc);
    for (id, name) in &map.names().styles {
        if let Some(own) = ids.get_mut(usize::from(*id)) {
            own.clone_from(name);
        }
    }
    for &id in &paragraphs {
        let base = ids[usize::from(id)].clone();
        let mut name = base.clone();
        let mut n = 2;
        while is_taken(&name) || name != base && ids.contains(&name) {
            name = format!("{base}{n}");
            n += 1;
        }
        ids[usize::from(id)] = name;
    }
    let mut own = String::new();
    let style_names = names::style_names(doc);
    for &id in &paragraphs {
        paragraph_style(doc, (&ids, &style_names), id, &mut own);
        // Without a default style text looks as all text does to begin with,
        // and one that is added must say no more.
        if id == 0 && (own.contains("<w:pPr>") || own.contains("<w:rPr>")) {
            return refused;
        }
    }
    for &id in &characters {
        // Quill numbers them in the order of their names in the file, where
        // these come after the others.
        let last = |name: &str| map.names().characters.values().all(|other| **other < *name);
        let mut name = names::character_id(id);
        while !last(&name) && name.len() < 40 {
            name.insert(0, 'z');
        }
        if is_taken(&name) {
            return refused;
        }
        character_style(doc, (usize::from(id) - 1, &name), &mut own);
    }
    // The strict form has other words for an indent, and other prefixes may
    // not be declared.
    if own.contains("<w14:") || is_strict(styles) && own.contains("<w:ind ") {
        return refused;
    }
    part.insert_str(end, &own);
    Ok(())
}

/// The values of all attributes in `xml`, of which some are names of styles.
fn all_values(xml: &str) -> Option<HashSet<String>> {
    let mark = xml.len() - crate::xml::without_mark(xml.as_bytes()).len();
    let mut reader = Reader::from_str(xml.get(mark..)?);
    let mut values = HashSet::new();
    loop {
        match reader.read_event().ok()? {
            Event::Start(e) | Event::Empty(e) => {
                for attr in e.attributes() {
                    let value = attr.ok()?.value;
                    values.insert(unescape(&value).ok()?.into_owned());
                }
            }
            Event::Eof => return Some(values),
            _ => {}
        }
    }
}

/// The paragraph styles to add, in order. The default one is only there for
/// the others to name.
fn missing<'a>(
    map: &SourceMap,
    doc: &Document,
    paras: impl Iterator<Item = &'a Paragraph>,
) -> Vec<StyleId> {
    let mut new: Vec<StyleId> = Vec::new();
    let add = |id: StyleId, new: &mut Vec<StyleId>| {
        if !map.names().styles.contains_key(&id) && !new.contains(&id) {
            new.push(id);
        }
    };
    let used = paras.map(|para| para.pap.style);
    for id in used.filter(|id| *id != 0) {
        add(id, &mut new);
    }
    let mut at = 0;
    while let Some(style) = new.get(at).map(|&id| doc.styles.get(id)) {
        for id in style.based_on.into_iter().chain([style.next]) {
            add(id, &mut new);
        }
        at += 1;
    }
    new.sort_unstable();
    new
}

/// The character styles to add.
fn missing_characters<'a>(
    map: &SourceMap,
    doc: &Document,
    paras: impl Iterator<Item = &'a Paragraph>,
) -> Vec<u16> {
    let looks = paras.flat_map(|para| {
        let runs = para.runs.iter().map(|run| &run.chp);
        runs.chain([&para.mark_chp])
    });
    let used = looks.map(|look| look.character_style);
    let known = &map.names().characters;
    let mut new: Vec<u16> = used
        .filter(|id| *id != 0 && !known.contains_key(id))
        .filter(|id| doc.styles.character(*id).is_some())
        .collect();
    new.sort_unstable();
    new.dedup();
    new
}
