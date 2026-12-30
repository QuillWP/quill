//! Puts lists that a document uses and its file does not have into the file.
//! Those of the file stay as they are, also when nothing uses them any more.

use super::names;
use super::namespaces::is_strict;
use super::numbers::Numbers;
use super::package::Package;
use super::parts::{Parts, add_part};
use super::patch::Uncovered;
use super::source::SourceMap;
use super::write::{list_definition_xml, list_xml, no_lists};
use quill_core::Document;
use quill_core::numbering::Numbering;
use quill_core::props::StyleId;
use std::collections::BTreeMap;

const END: &str = "</w:numbering>";

/// Put the lists of `doc` that are not in the file into `parts`, which are
/// what the file has or will have. `file` has the lists of the file, and
/// those of `doc` begin with them. The file is `bytes`.
pub(super) fn add(
    parts: &mut Parts,
    (bytes, map): (&[u8], &SourceMap),
    file: &Numbering,
    doc: &Document,
) -> Result<(), Uncovered> {
    let numbering = &doc.styles.numbering;
    let lists = &numbering.lists[file.lists.len()..];
    if lists.is_empty() {
        return Ok(());
    }
    added(&mut parts.beside, (bytes, map), (file, doc)).ok_or(Uncovered::Other("styles"))
}

fn added(
    beside: &mut BTreeMap<String, String>,
    (bytes, map): (&[u8], &SourceMap),
    (file, doc): (&Numbering, &Document),
) -> Option<()> {
    let package = map.package();
    let name = match package.beside_main("numbering") {
        Some(part) => part.name.clone(),
        None => new_part(beside, package)?,
    };
    let part = beside.get_mut(&name)?;
    // An empty one can be a single tag.
    if !part.contains(END) {
        let at = part.trim_end().strip_suffix("/>")?.len();
        part.replace_range(at.., &format!(">{END}"));
    }
    // The strict form has other words for an indent.
    if is_strict(part) || is_strict(map.xml()) {
        return None;
    }
    let (definitions, lists) = written(bytes, map, (file, doc))?;
    // Definitions come first, then lists, and then what Word keeps for itself.
    let last = part.rfind(END)?;
    let end = part.rfind("<w:numIdMacAtCleanup").unwrap_or(last);
    let is_list = |at: &usize| part[at + "<w:num".len()..].starts_with(char::is_whitespace);
    let mut lists_there = part.match_indices("<w:num").map(|(at, _)| at);
    let first = lists_there.find(is_list).unwrap_or(end);
    let with = [
        &part[..first],
        &definitions,
        &part[first..end],
        &lists,
        &part[end..],
    ]
    .concat();
    beside.insert(name, with);
    Some(())
}

/// The new definitions and the new lists, for the package `bytes`.
fn written(
    bytes: &[u8],
    map: &SourceMap,
    (file, doc): (&Numbering, &Document),
) -> Option<(String, String)> {
    let numbering = &doc.styles.numbering;
    let mut ids = names::style_ids(doc);
    for (id, name) in &map.names().styles {
        if let Some(own) = ids.get_mut(usize::from(*id)) {
            own.clone_from(name);
        }
    }
    // A paragraph can name a list that is not there, which a new one must
    // not become.
    let used = |is: fn(&str, &str) -> bool| Numbers::in_texts(bytes, map.package(), is);
    let mut definition_ids = used(|element, name| {
        name == "abstractNumId" || (element, name) == ("abstractNumId", "val")
    })?;
    let mut list_ids =
        used(|element, name| name == "numId" || (element, name) == ("numId", "val"))?;
    // That stands for no list.
    list_ids.keep(0);
    let mut on = map.names().definitions.clone();
    let mut definitions = String::new();
    let new = numbering.definitions[file.definitions.len()..].iter();
    for definition in new {
        let id = definition_ids.take()?.to_string();
        list_definition_xml(doc, &ids, (&id, definition), &mut definitions);
        on.push(id);
    }
    let mut lists = String::new();
    for list in &numbering.lists[file.lists.len()..] {
        let id = list_ids.take()?.to_string();
        let on = on.get(list.definition as usize)?;
        list_xml(doc, &ids, ((&id, on), list), &mut lists);
    }
    // Styles that the levels name have to be in the file, and other prefixes
    // may not be declared.
    let mut new = numbering.definitions[file.definitions.len()..].iter();
    let is_there = |style: &StyleId| map.names().styles.contains_key(style);
    let known = new.all(|d| {
        d.levels
            .iter()
            .all(|l| l.style.as_ref().is_none_or(is_there))
    });
    let is_plain = |xml: &str| !xml.contains("<w14:");
    (known && is_plain(&definitions) && is_plain(&lists)).then_some((definitions, lists))
}

/// Make a part for lists, with none in it, and have the file name it. None if
/// there is something in its place.
fn new_part(beside: &mut BTreeMap<String, String>, package: &Package) -> Option<String> {
    let main = &package.main().name;
    let dir = main.rfind('/').map_or("", |at| &main[..at + 1]);
    let name = format!("{dir}numbering.xml");
    if package.part(&name).is_some() || package.has_link_beside_main("numbering") {
        return None;
    }
    add_part((beside, package), ("numbering.xml", "numbering"))?;
    beside.insert(name.clone(), no_lists());
    Some(name)
}
