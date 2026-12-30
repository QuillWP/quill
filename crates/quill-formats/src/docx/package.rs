//! What an opened .docx package holds: its parts, their content types and
//! the relationships between them. Nothing outside the file is looked at.

use super::kept::resolve;
use super::source::Unmapped;
use crate::xml::{self, Element};
use crate::zip::Archive;
use std::collections::HashMap;

const CONTENT_TYPES: &str = "[content_types].xml";
const DOCUMENT_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";

/// One file in the package.
#[derive(Debug, PartialEq, Eq)]
pub struct Part {
    /// The name as the archive spells it.
    pub name: String,
    /// None for `[Content_Types].xml`, folders and undeclared files.
    pub content_type: Option<String>,
}

/// What a relationship points to.
#[derive(Debug, PartialEq, Eq)]
pub enum Target {
    /// A part of this package, by its place in `Package::parts`.
    Part(usize),
    /// A part the package does not hold, as some programs leave behind.
    Missing(String),
    /// An address outside the file, kept only as text.
    External(String),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Relationship {
    pub kind: String,
    pub target: Target,
}

/// An index of a package whose names and relationships have one meaning.
#[derive(Debug)]
pub struct Package {
    pub parts: Vec<Part>,
    /// Places in `parts` by name in lower case, as part names compare.
    by_name: HashMap<String, usize>,
    /// Relationships by the owning part's name in lower case (empty for the
    /// package itself) and their id, which is unique only within its owner.
    links: HashMap<String, HashMap<String, Relationship>>,
    main: usize,
}

impl Package {
    pub(super) fn index(zip: &Archive) -> Result<Package, Unmapped> {
        let mut parts = Vec::new();
        let mut by_name = HashMap::new();
        for name in zip.names() {
            if !is_safe(name) {
                return Err(Unmapped::UnsafeName);
            }
            if by_name
                .insert(name.to_ascii_lowercase(), parts.len())
                .is_some()
            {
                return Err(Unmapped::DuplicateParts);
            }
            parts.push(Part {
                name: name.to_string(),
                content_type: None,
            });
        }
        let mut budget = xml::Budget::new();
        let mut parse = |name: &str| -> Option<Element> {
            xml::parse_with_budget(&zip.read(name).ok()??, &mut budget).ok()
        };
        let types = parse(CONTENT_TYPES).ok_or(Unmapped::Damaged)?;
        set_content_types(&mut parts, &types);
        let mut links = HashMap::new();
        for (name, _) in by_name.iter().filter(|(name, _)| name.ends_with(".rels")) {
            let Some(owner) = owner_of(name) else {
                continue;
            };
            let root = parse(name).ok_or(Unmapped::Relationships)?;
            links.insert(owner.clone(), relationships(&owner, &root, &by_name)?);
        }
        let main = main_part(&links)?;
        let package = Package {
            parts,
            by_name,
            links,
            main,
        };
        package.check_kind()?;
        Ok(package)
    }

    /// The part holding the main text.
    pub fn main(&self) -> &Part {
        &self.parts[self.main]
    }

    pub fn part(&self, name: &str) -> Option<&Part> {
        let place = self.by_name.get(&name.to_ascii_lowercase())?;
        self.parts.get(*place)
    }

    /// The part with the content types.
    pub(super) fn types(&self) -> Option<&Part> {
        self.part(CONTENT_TYPES)
    }

    /// The part with the relationships of the main one.
    pub(super) fn links_of_main(&self) -> Option<&Part> {
        self.part(&links_of(&self.main().name))
    }

    /// Whether the main part has a relationship for `kind`, wherever that
    /// goes.
    pub(super) fn has_link_beside_main(&self, kind: &str) -> bool {
        let links = self.links.get(&self.main().name.to_ascii_lowercase());
        let mut links = links.into_iter().flat_map(HashMap::values);
        links.any(|link| link.kind.rsplit('/').next() == Some(kind))
    }

    /// The part that the main one has for `kind`, such as "styles".
    pub(super) fn beside_main(&self, kind: &str) -> Option<&Part> {
        let links = self.links.get(&self.main().name.to_ascii_lowercase())?;
        let mut links = links.values();
        let link = links.find(|link| link.kind.rsplit('/').next() == Some(kind))?;
        match link.target {
            Target::Part(place) => self.parts.get(place),
            _ => None,
        }
    }

    /// The package's one extended properties part. An ambiguous or broken
    /// relationship must not authorize changing a different part.
    pub(super) fn application_part(&self) -> Result<Option<&str>, ()> {
        let mut links = self.links.get("").ok_or(())?.values().filter(|r| matches!(
            r.kind.as_str(),
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties"
            | "http://purl.oclc.org/ooxml/officeDocument/relationships/extendedProperties"
        ));
        let Some(link) = links.next() else {
            return Ok(None);
        };
        let Target::Part(index) = link.target else {
            return Err(());
        };
        let part = &self.parts[index];
        if links.next().is_some() || part.content_type.as_deref() != Some(super::application::TYPE)
        {
            return Err(());
        }
        Ok(Some(&part.name))
    }

    /// Whether a relationship is to a part called `name` that is not there.
    pub(super) fn lacks(&self, name: &str) -> bool {
        let is = |link: &Relationship| matches!(&link.target, Target::Missing(own) if own.eq_ignore_ascii_case(name));
        self.links.values().flat_map(HashMap::values).any(is)
    }

    /// The relationship the part `owner` calls `id`; "" is the package.
    pub fn relationship(&self, owner: &str, id: &str) -> Option<&Relationship> {
        self.links.get(&owner.to_ascii_lowercase())?.get(id)
    }

    /// Refuses packages an edit would break or that are not saved as .docx.
    fn check_kind(&self) -> Result<(), Unmapped> {
        let signed = self
            .links
            .values()
            .flat_map(HashMap::values)
            .any(|link| link.kind.ends_with("/digital-signature/origin"));
        if signed
            || self
                .by_name
                .keys()
                .any(|n| n.starts_with("_xmlsignatures/"))
        {
            return Err(Unmapped::Signed);
        }
        let macros = self.by_name.keys().any(|n| n.ends_with("vbaproject.bin"));
        if macros || self.main().content_type.as_deref() != Some(DOCUMENT_TYPE) {
            return Err(Unmapped::NotPlainDocument);
        }
        Ok(())
    }
}

/// The name of the part with the relationships of the part `name`.
pub(super) fn links_of(name: &str) -> String {
    let (dir, file) = name.split_at(name.rfind('/').map_or(0, |at| at + 1));
    format!("{dir}_rels/{file}.rels")
}

/// Whether `name` stays inside the package and reads the same everywhere.
/// One slash may end it: some programs list folders.
fn is_safe(name: &str) -> bool {
    let path = name.strip_suffix('/').unwrap_or(name);
    !path.contains(|c: char| c == '\\' || c == char::REPLACEMENT_CHARACTER || c.is_control())
        && path
            .split('/')
            .all(|piece| !matches!(piece, "" | "." | ".."))
}

/// The part whose relationships `rels` holds, both in lower case.
fn owner_of(rels: &str) -> Option<String> {
    let (dir, file) = rels.rsplit_once('/')?;
    let file = file.strip_suffix(".rels")?;
    match dir.strip_suffix("_rels")? {
        "" => Some(file.to_string()),
        dir => dir.ends_with('/').then(|| format!("{dir}{file}")),
    }
}

fn set_content_types(parts: &mut [Part], types: &Element) {
    let table = |element: &str, key: &str| -> HashMap<String, String> {
        types
            .children_named(element)
            .filter_map(|e| {
                let name = e.attr(key)?.trim_start_matches('/').to_ascii_lowercase();
                Some((name, e.attr("ContentType")?.to_string()))
            })
            .collect()
    };
    let (defaults, overrides) = (table("Default", "Extension"), table("Override", "PartName"));
    for part in parts {
        let name = part.name.to_ascii_lowercase();
        if name == CONTENT_TYPES {
            continue;
        }
        let extension = name.rsplit_once('.').map_or("", |(_, e)| e);
        part.content_type = overrides
            .get(&name)
            .or_else(|| defaults.get(extension))
            .cloned();
    }
}

fn relationships(
    owner: &str,
    root: &Element,
    parts: &HashMap<String, usize>,
) -> Result<HashMap<String, Relationship>, Unmapped> {
    let mut found = HashMap::new();
    for link in root.children_named("Relationship") {
        let (Some(id), Some(kind), Some(target)) =
            (link.attr("Id"), link.attr("Type"), link.attr("Target"))
        else {
            return Err(Unmapped::Relationships);
        };
        let target = if link.attr("TargetMode") == Some("External") {
            Target::External(target.to_string())
        } else {
            let name = resolve(owner, target);
            match parts.get(&name) {
                Some(&place) => Target::Part(place),
                None => Target::Missing(name),
            }
        };
        let kind = kind.to_string();
        if found
            .insert(id.to_string(), Relationship { kind, target })
            .is_some()
        {
            return Err(Unmapped::Relationships);
        }
    }
    Ok(found)
}

/// The one part the package names as its document.
fn main_part(links: &HashMap<String, HashMap<String, Relationship>>) -> Result<usize, Unmapped> {
    let mut mains = links
        .get("")
        .into_iter()
        .flat_map(HashMap::values)
        .filter(|link| link.kind.ends_with("/officeDocument"));
    match (mains.next(), mains.next()) {
        (Some(link), None) => match link.target {
            Target::Part(place) => Ok(place),
            _ => Err(Unmapped::Relationships),
        },
        _ => Err(Unmapped::Relationships),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsafe_names_are_told_from_ordinary_ones() {
        for name in ["word/document.xml", "[Content_Types].xml", "word/", "a..b"] {
            assert!(is_safe(name), "{name}");
        }
        for name in ["../a", "/word/a", "word//a", "word\\a", "a/./b", "", "a\0"] {
            assert!(!is_safe(name), "{name:?}");
        }
    }

    #[test]
    fn relationship_parts_belong_to_the_part_they_name() {
        assert_eq!(owner_of("_rels/.rels").as_deref(), Some(""));
        assert_eq!(
            owner_of("word/_rels/document.xml.rels").as_deref(),
            Some("word/document.xml")
        );
        assert_eq!(owner_of("word/my_rels/document.xml.rels"), None);
        assert_eq!(owner_of("loose.rels"), None);
    }
}
