//! Extended properties identify the writing application, never the author.
//! They are a hint for the first-save question, not permission to replace a file.
use super::{package::Package, parts, source::DocxSource, write::APP_XML};
use crate::zip::{Archive, Writer};
use quick_xml::{NsReader, events::Event, name::ResolveResult};
use std::ops::Range;

pub(super) const TYPE: &str =
    "application/vnd.openxmlformats-officedocument.extended-properties+xml";
const APP: &str = "docProps/app.xml";
const NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties";
const STRICT: &str = "http://purl.oclc.org/ooxml/officeDocument/extendedProperties";

/// ECMA-376 22.2.2.2 requires XX.YYYY. 0.43.0 becomes 00.4300.
fn version() -> String {
    format!(
        "{:0>2}.{:0>2}{:0>2}",
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH")
    )
}

pub(super) fn properties() -> String {
    APP_XML.replace(
        "</Properties>",
        &format!("<AppVersion>{}</AppVersion></Properties>", version()),
    )
}

/// Only ignore version changes in the exact layout our own writer produces.
pub(super) fn own_properties(bytes: &[u8]) -> bool {
    let Some(before) = APP_XML.strip_suffix("</Properties>") else {
        return false;
    };
    let Some(number) = std::str::from_utf8(bytes)
        .ok()
        .and_then(|s| s.strip_prefix(before))
        .and_then(|s| s.strip_prefix("<AppVersion>"))
        .and_then(|s| s.strip_suffix("</AppVersion></Properties>"))
    else {
        return bytes == APP_XML.as_bytes();
    };
    number.len() == 7
        && number.bytes().enumerate().all(|(i, b)| {
            if i == 2 {
                b == b'.'
            } else {
                b.is_ascii_digit()
            }
        })
}

// Find direct children in the root namespace. Preserve prefixes, unrelated
// properties and whitespace by changing just the two scalar values.
struct Properties {
    application: Option<Range<usize>>,
    version: Option<Range<usize>>,
    end: usize,
    prefix: String,
}

fn fields(xml: &str) -> Option<Properties> {
    let bom = xml.len() - crate::xml::without_mark(xml.as_bytes()).len();
    let mut r = NsReader::from_str(&xml[bom..]);
    let mut depth = 0usize;
    let mut root = None;
    let mut found = Properties {
        application: None,
        version: None,
        end: 0,
        prefix: String::new(),
    };
    let mut value: Option<(bool, usize)> = None;
    loop {
        let start = r.buffer_position() as usize + bom;
        let event = r.read_event().ok()?;
        match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                if value.is_some() {
                    return None;
                }
                let (ns, local) = r.resolver().resolve_element(e.name());
                let space = match &ns {
                    ResolveResult::Bound(n) => Some(n.as_ref()),
                    _ => None,
                };
                if depth == 0 {
                    if root.is_some()
                        || local.as_ref() != "Properties"
                        || !matches!(space, Some(NS | STRICT))
                    {
                        return None;
                    }
                    root = Some(space?.to_string());
                    if let Some((prefix, _)) = e.name().as_ref().split_once(':') {
                        found.prefix = format!("{prefix}:");
                    }
                } else if depth == 1
                    && space == root.as_deref()
                    && matches!(local.as_ref(), "Application" | "AppVersion")
                {
                    if matches!(event, Event::Empty(_)) {
                        return None;
                    }
                    value = Some((
                        local.as_ref() == "Application",
                        r.buffer_position() as usize + bom,
                    ));
                }
                if matches!(event, Event::Start(_)) {
                    depth += 1;
                }
            }
            Event::End(_) => {
                depth = depth.checked_sub(1)?;
                if let Some((is_app, from)) = value.take() {
                    let slot = if is_app {
                        &mut found.application
                    } else {
                        &mut found.version
                    };
                    if slot.replace(from..start).is_some() {
                        return None;
                    }
                }
                if depth == 0 {
                    found.end = start
                }
            }
            Event::Eof => return (found.end > 0 && depth == 0).then_some(found),
            Event::DocType(_) => return None,
            Event::Text(t) if depth == 0 && !t.as_ref().trim().is_empty() => return None,
            Event::Text(_) => {}
            _ if value.is_some() => return None,
            _ => {}
        }
    }
}

fn updated(mut xml: String) -> Option<String> {
    let f = fields(&xml)?;
    let prefix = f.prefix;
    let mut changes = Vec::new();
    let mut extra = String::new();
    let version = version();
    for (range, name, text) in [
        (f.application, "Application", "Quill"),
        (f.version, "AppVersion", &version),
    ] {
        if let Some(range) = range {
            changes.push((range, text))
        } else {
            extra += &format!("<{prefix}{name}>{text}</{prefix}{name}>")
        }
    }
    xml.insert_str(f.end, &extra);
    changes.sort_by_key(|(range, _)| range.start);
    for (range, text) in changes.into_iter().rev() {
        xml.replace_range(range, text)
    }
    Some(xml)
}

impl DocxSource {
    /// Only the first-save warning uses this. The save guard still tests the package.
    pub fn names_quill(&self) -> bool {
        let Some(name) = self
            .map()
            .ok()
            .and_then(|m| m.package().application_part().ok().flatten())
        else {
            return false;
        };
        let Some(xml) = Archive::open(self.bytes())
            .ok()
            .and_then(|z| z.read(name).ok().flatten())
            .and_then(|b| String::from_utf8(b).ok())
        else {
            return false;
        };
        fields(&xml)
            .and_then(|f| f.application)
            .is_some_and(|range| &xml[range] == "Quill")
    }

    /// Record the application after a real edit, before the atomic write.
    /// Unrecognized metadata stays opaque. Exact copies never take this path.
    pub fn edited_for_save(&self, bytes: Vec<u8>, doc: &quill_core::Document, secs: u64) -> Self {
        let stamped = self
            .map()
            .ok()
            .and_then(|m| stamp(&bytes, m.package(), secs));
        self.edited(stamped.unwrap_or(bytes), doc)
    }
}

fn stamp(bytes: &[u8], package: &Package, secs: u64) -> Option<Vec<u8>> {
    let zip = Archive::open(bytes).ok()?;
    let read = |name: &str| String::from_utf8(zip.read(name).ok()??).ok();
    let mut changes = std::collections::BTreeMap::new();
    if let Some(name) = package.application_part().ok()? {
        let old = read(name)?;
        let new = updated(old.clone())?;
        if old == new {
            return None;
        }
        changes.insert(name, new);
    } else {
        // No properties part. Only add one if neither its name nor its
        // relationship id can resolve anything that was already there.
        let types = package.types()?.name.as_str();
        let rels = package.part("_rels/.rels")?.name.as_str();
        let content = read(types)?;
        let links = read(rels)?;
        if package.part(APP).is_some()
            || package.lacks(APP)
            || package.relationship("", "rIdQuillApp").is_some()
            || links.contains("purl.oclc.org")
            || links.contains("extended-properties")
            || crate::xml::parse(content.as_bytes())
                .ok()?
                .children_named("Override")
                .any(|e| {
                    e.attr("PartName")
                        .is_some_and(|p| p.eq_ignore_ascii_case("/docProps/app.xml"))
                })
        {
            return None;
        }
        changes.insert(
            types,
            parts::with_entry(
                &content,
                &format!(r#"Override PartName="/{APP}" ContentType="{TYPE}""#),
            )?,
        );
        let link = r#"Relationship Id="rIdQuillApp" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties" Target="docProps/app.xml""#;
        changes.insert(rels, parts::with_entry(&links, link)?);
        changes.insert(APP, properties());
    }
    let mut out = Writer::new(secs);
    for name in zip.names() {
        if let Some(new) = changes.remove(name) {
            out.add(name, new.as_bytes())
        } else {
            out.add(name, &zip.read(name).ok()??)
        }
    }
    for (name, text) in changes {
        out.add(name, text.as_bytes())
    }
    let bytes = out.finish();
    let check = Archive::open(&bytes).ok()?;
    Package::index(&check).ok()?.application_part().ok()??;
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_core::Document;

    #[test]
    fn editing_only_changes_the_two_properties() {
        let xml = format!(
            r#"<p:Properties xmlns:p="{NS}" xmlns:x="urn:example"><x:Application>Other</x:Application><p:Company>Company &amp; Co.</p:Company><p:Application>Microsoft Office Word</p:Application></p:Properties>"#
        );
        let want = xml.replace("Microsoft Office Word", "Quill").replace(
            "</p:Properties>",
            &format!("<p:AppVersion>{}</p:AppVersion></p:Properties>", version()),
        );
        assert_eq!(updated(xml), Some(want.clone()));
        assert_eq!(updated(want.clone()), Some(want));
        assert!(
            updated("<Properties><Application>Quill</Application></Properties>".into()).is_none()
        );
        assert!(updated(format!(r#"<Properties xmlns="{NS}"><Application>One</Application><Application>Two</Application></Properties>"#)).is_none());
        assert!(
            updated(format!(
                r#"<Properties xmlns="{NS}"><Application><Other/></Application></Properties>"#
            ))
            .is_none()
        );
    }

    #[test]
    fn old_and_new_quill_properties_are_reproducible() {
        assert!(own_properties(APP_XML.as_bytes()));
        assert!(own_properties(properties().as_bytes()));
        assert!(own_properties(
            APP_XML
                .replace(
                    "</Properties>",
                    "<AppVersion>00.4100</AppVersion></Properties>"
                )
                .as_bytes()
        ));
        assert!(!own_properties(
            APP_XML
                .replace("</Properties>", "<Company>Test</Company></Properties>")
                .as_bytes()
        ));
        let source = DocxSource::new(crate::docx::write(&Document::new(), 0));
        assert!(source.names_quill());
        assert!(source.survives_rewrite());
    }

    #[test]
    fn an_absent_properties_part_gets_a_relationship_and_type() {
        let bytes = crate::docx::write(&Document::new(), 0);
        let zip = Archive::open(&bytes).unwrap();
        let mut out = Writer::new(0);
        for name in zip.names().filter(|n| *n != APP) {
            let mut data = zip.read(name).unwrap().unwrap();
            if matches!(name, "_rels/.rels" | "[Content_Types].xml") {
                let mut xml = String::from_utf8(data).unwrap();
                let at = xml.find(APP).unwrap();
                let start = xml[..at].rfind('<').unwrap();
                let end = at + xml[at..].find('>').unwrap() + 1;
                xml.replace_range(start..end, "");
                data = xml.into_bytes();
            }
            out.add(name, &data);
        }
        let bare = out.finish();
        let source = DocxSource::new(bare.clone());
        assert!(!source.names_quill());
        let restored = source.edited_for_save(bare, &Document::new(), 0);
        assert!(restored.names_quill());
        let written = Archive::open(restored.bytes()).unwrap();
        assert_eq!(written.read(APP).unwrap().unwrap(), properties().as_bytes());
        for name in zip
            .names()
            .filter(|n| !matches!(*n, APP | "_rels/.rels" | "[Content_Types].xml"))
        {
            assert_eq!(
                written.read(name).unwrap(),
                zip.read(name).unwrap(),
                "{name}"
            );
        }
    }
}
