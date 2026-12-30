//! The parts of a package that a save can change, and the package with them
//! changed. All other parts are copied as they are.

use super::package::{Package, links_of};
use super::source::SourceMap;
use crate::export::escape_attr;
use crate::xml;
use crate::zip::{Archive, Writer};
use quick_xml::Reader;
use quick_xml::events::Event;
use std::collections::BTreeMap;

/// The parts of a file that a save can change, as text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Parts {
    /// The one with the text of a source, which is a header or footer while
    /// a save changes that.
    pub main: String,
    /// The styles, the lists and the settings, the two that name the parts of a file and
    /// those with its other text, by their names in the archive. A part that
    /// the file does not have, or that is not text, is not there.
    pub beside: BTreeMap<String, String>,
}

/// What `zip` has of the parts beside the one called `main` that a save can
/// change. `headers` are the names of those with headers and footers.
pub(super) fn beside<'a>(
    zip: &Archive,
    package: &'a Package,
    main: &str,
    headers: impl Iterator<Item = &'a str>,
) -> BTreeMap<String, String> {
    let kinds = ["styles", "numbering", "settings"].into_iter();
    let parts = kinds.filter_map(|kind| package.beside_main(kind));
    let named = [package.types(), package.links_of_main()];
    let headers = headers.flat_map(|name| [package.part(name), package.part(&links_of(name))]);
    let text = [Some(package.main())].into_iter().chain(headers);
    let names = parts.chain(named.into_iter().chain(text).flatten());
    let read = |name: &str| String::from_utf8(zip.read(name).ok()??).ok();
    names
        .filter(|part| part.name != main)
        .filter_map(|part| Some((part.name.clone(), read(&part.name)?)))
        .collect()
}

/// The package `bytes`, which `map` is of, with these `parts`. New archive
/// entries are dated `secs`.
pub(super) fn with_parts(
    bytes: &[u8],
    map: &SourceMap,
    parts: &Parts,
    secs: u64,
) -> Option<Vec<u8>> {
    let zip = Archive::open(bytes).ok()?;
    let mut out = Writer::new(secs);
    for name in names(&zip, map, parts) {
        match text(name, map, parts) {
            Some(text) => out.add(name, text.as_bytes()),
            None => out.add(name, &zip.read(name).ok()??),
        }
    }
    Some(out.finish())
}

/// Whether `written` is `source`, which `map` is of, with no more than
/// `parts` different.
pub(super) fn same_but(
    source: &[u8],
    written: &[u8],
    map: &SourceMap,
    parts: &Parts,
) -> Option<bool> {
    let (source, written) = (Archive::open(source).ok()?, Archive::open(written).ok()?);
    let names = names(&source, map, parts);
    if !names.iter().copied().eq(written.names()) {
        return Some(false);
    }
    for name in names {
        let is = written.read(name).ok()??;
        let same = match text(name, map, parts) {
            Some(text) => is == text.as_bytes(),
            None => is == source.read(name).ok()??,
        };
        if !same {
            return Some(false);
        }
    }
    Some(true)
}

/// Have a file with the parts `beside` name one more, `name` in the folder
/// of the main part, by its `kind`: "header" for one. Returns the id that
/// the main part calls it by. None if the file has it otherwise.
pub(super) fn add_part(
    (beside, package): (&mut BTreeMap<String, String>, &Package),
    (name, kind): (&str, &str),
) -> Option<String> {
    let main = &package.main().name;
    let dir = &main[..main.rfind('/').map_or(0, |at| at + 1)];
    let types = beside.get_mut(&package.types()?.name)?;
    let part = format!("/{dir}{name}");
    let content =
        format!("application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml");
    let known = xml::parse(types.as_bytes()).ok()?;
    let mut known = known.children_named("Override");
    // One that is left of a part that is gone will do, if it says the same.
    match known.find(|e| {
        e.attr("PartName")
            .is_some_and(|p| p.eq_ignore_ascii_case(&part))
    }) {
        Some(own) if own.attr("ContentType") != Some(&content) => return None,
        Some(_) => {}
        None => {
            let entry = format!(r#"Override PartName="{part}" ContentType="{content}""#);
            *types = with_entry(types, &entry)?;
        }
    }
    let links = beside.get_mut(&package.links_of_main()?.name)?;
    // Those of the file, and those that this save added.
    let known = xml::parse(links.as_bytes()).ok()?;
    let used: Vec<&str> = known
        .children_named("Relationship")
        .filter_map(|link| link.attr("Id"))
        .collect();
    let mut letters = kind.chars();
    let first = letters.next()?.to_ascii_uppercase();
    let mut id = format!("rId{first}{}", letters.as_str());
    while used.contains(&id.as_str()) {
        id.push('1');
    }
    let entry = format!(
        r#"Relationship Id="{id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}" Target="{name}""#
    );
    *links = with_entry(links, &entry)?;
    Some(id)
}

/// `links`, the relationships of a part, with one more of this `kind`, called
/// `id`, to `url` outside the file.
pub(super) fn add_link(links: &str, (id, kind): (&str, &str), url: &str) -> Option<String> {
    let [id, kind, url] = [id, kind, url].map(escape_attr);
    let entry =
        format!(r#"Relationship Id="{id}" Type="{kind}" Target="{url}" TargetMode="External""#);
    with_entry(links, &entry)
}

/// `xml`, a list of parts or of relationships, with one more `entry`, an
/// element without what is around it. The names in it have the prefix that
/// the whole has.
pub(super) fn with_entry(xml: &str, entry: &str) -> Option<String> {
    let mark = xml.len() - xml::without_mark(xml.as_bytes()).len();
    let mut reader = Reader::from_str(xml.get(mark..)?);
    let (mut depth, mut from) = (0, mark);
    loop {
        let event = reader.read_event().ok()?;
        let to = usize::try_from(reader.buffer_position()).ok()? + mark;
        match event {
            Event::Start(_) => depth += 1,
            Event::Empty(e) if depth == 0 => {
                let whole = e.name().as_ref().to_string();
                let open = xml.get(..to)?.strip_suffix("/>")?.trim_end();
                let p = &whole[..whole.find(':').map_or(0, |at| at + 1)];
                let rest = &xml[to..];
                return Some(format!("{open}><{p}{entry}/></{whole}>{rest}"));
            }
            Event::End(e) => {
                depth -= 1;
                if depth == 0 {
                    let whole = e.name().as_ref().to_string();
                    let p = &whole[..whole.find(':').map_or(0, |at| at + 1)];
                    return Some(format!("{}<{p}{entry}/>{}", &xml[..from], &xml[from..]));
                }
            }
            Event::Eof => return None,
            _ => {}
        }
        from = to;
    }
}

/// The names of the package with `parts`: those of `zip`, without one that
/// a save added and `parts` does not have, and then what it has more.
fn names<'a>(zip: &'a Archive, map: &SourceMap, parts: &'a Parts) -> Vec<&'a str> {
    let stays = |name: &&str| !map.beside().contains_key(*name) || parts.beside.contains_key(*name);
    let mut names: Vec<&str> = zip.names().filter(stays).collect();
    let more = parts.beside.keys().map(String::as_str);
    let more: Vec<&str> = more.filter(|name| !names.contains(name)).collect();
    names.extend(more);
    names
}

/// What `parts` has for the part called `name`.
fn text<'a>(name: &str, map: &SourceMap, parts: &'a Parts) -> Option<&'a str> {
    if name == map.part() {
        return Some(&parts.main);
    }
    parts.beside.get(name).map(String::as_str)
}
