//! Whether a file tracks changes, in the settings that go with it.
//! `w:trackRevisions` is edited where it stands, so that what other programs
//! put on it stays, and the rest of the settings is not touched.

use super::elements::{tag_end, values};
use super::namespaces::{WORD, is_word};
use super::parts::{Parts, add_part};
use super::patch::spliced;
use super::source::SourceMap;
use super::weave::name;
use quick_xml::NsReader;
use quick_xml::events::{BytesStart, Event};
use std::ops::Range;

const NAME: &str = "trackRevisions";

/// What a file has in its settings before `w:trackRevisions`.
const BEFORE: &str = "writeProtection view zoom removePersonalInformation removeDateAndTime \
    doNotDisplayPageBoundaries displayBackgroundShape printPostScriptOverText \
    printFractionalCharacterWidth printFormsData embedTrueTypeFonts embedSystemFonts \
    saveSubsetFonts saveFormsData mirrorMargins alignBordersAndEdges bordersDoNotSurroundHeader \
    bordersDoNotSurroundFooter gutterAtTop hideSpellingErrors hideGrammaticalErrors \
    activeWritingStyle proofState formsDesign attachedTemplate linkStyles stylePaneFormatFilter \
    stylePaneSortMethod documentType mailMerge revisionView";
/// A `w:trackRevisions`.
struct Setting {
    at: Range<usize>,
    /// What its value is called, if it has one.
    val: Option<String>,
    is_on: bool,
    /// It has nothing but that.
    is_plain: bool,
}

/// What the settings say, and where a new element goes.
#[derive(Default)]
struct Found {
    settings: Vec<Setting>,
    /// The tag of the whole, and what its name has before it.
    root: Range<usize>,
    prefix: String,
    place: usize,
}

/// Have the settings in `parts` say whether changes are tracked. None if it
/// is not clear how.
pub(super) fn track(parts: &mut Parts, map: &SourceMap, on: bool) -> Option<()> {
    let package = map.package();
    let Some(part) = package.beside_main("settings") else {
        let main = &package.main().name;
        let dir = &main[..main.rfind('/').map_or(0, |at| at + 1)];
        let own = format!("{dir}settings.xml");
        if !on || package.part(&own).is_some() || package.has_link_beside_main("settings") {
            return None;
        }
        add_part((&mut parts.beside, package), ("settings.xml", "settings"))?;
        let settings = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:settings xmlns:w="{WORD}"><w:trackRevisions/></w:settings>"#
        );
        parts.beside.insert(own, settings);
        return Some(());
    };
    let xml = parts.beside.get_mut(&part.name)?;
    *xml = tracked(xml, on)?;
    Some(())
}

/// The settings `xml` with changes tracked or not.
fn tracked(xml: &str, on: bool) -> Option<String> {
    let found = find(xml)?;
    let is_same = |pair: &[Setting]| pair[0].is_on == pair[1].is_on;
    // Programs would not agree on which of them counts.
    if !found.settings.windows(2).all(is_same) {
        return None;
    }
    let mut edits = Vec::new();
    for setting in found.settings.iter().filter(|setting| setting.is_on != on) {
        edits.push(match &setting.val {
            _ if !on && setting.is_plain => (setting.at.clone(), String::new()),
            Some(val) => {
                let tag = xml.get(setting.at.clone())?;
                let tag = &tag[..tag_end(tag)?];
                let (_, at) = values(tag).into_iter().find(|(key, _)| key == val)?;
                let start = setting.at.start;
                let is = u8::from(on).to_string();
                (start + at.start..start + at.end, is)
            }
            None => {
                let tag = xml.get(setting.at.clone())?;
                let p = name(tag).strip_suffix(NAME)?;
                // An attribute is in no namespace without one.
                if p.is_empty() {
                    return None;
                }
                let at = setting.at.start + 1 + name(tag).len();
                (at..at, format!(r#" {p}val="0""#))
            }
        });
    }
    if on && found.settings.is_empty() {
        let p = &found.prefix;
        let new = format!("<{p}{NAME}/>");
        let root = xml.get(found.root.clone())?;
        edits.push(match root.strip_suffix("/>") {
            Some(open) => {
                let at = found.root.start + open.trim_end().len()..found.root.end;
                (at, format!(">{new}</{}>", name(root)))
            }
            None => (found.place..found.place, new),
        });
    }
    spliced(xml, &edits)
}

fn find(xml: &str) -> Option<Found> {
    // The mark that some programs begin a part with is not counted.
    let mark = xml.len() - crate::xml::without_mark(xml.as_bytes()).len();
    let mut reader = NsReader::from_str(xml.get(mark..)?);
    let place_of = |at: u64| usize::try_from(at).ok().map(|at| at + mark);
    let mut found = Found::default();
    let mut depth = 0;
    // Whether what is open in the whole goes before the new element, or is
    // one of those that say it.
    let (mut is_before, mut is_open) = (false, false);
    loop {
        let from = place_of(reader.buffer_position())?;
        let event = reader.read_event().ok()?;
        let to = place_of(reader.buffer_position())?;
        let ends = matches!(event, Event::Empty(_) | Event::End(_));
        match &event {
            Event::Start(e) | Event::Empty(e) => {
                let (space, local) = reader.resolver().resolve_element(e.name());
                let (is_ours, local) = (is_word(&space), local.as_ref());
                depth += 1;
                if depth == 1 {
                    if !is_ours || local != "settings" {
                        return None;
                    }
                    found.root = from..to;
                    found.prefix = e.name().as_ref().strip_suffix(local)?.to_string();
                    found.place = to;
                } else if is_ours && local == NAME {
                    // One in a choice may count or not.
                    if depth != 2 {
                        return None;
                    }
                    found.settings.push(setting(&reader, e, from..to)?);
                } else if is_open {
                    found.settings.last_mut()?.is_plain = false;
                }
                if depth == 2 {
                    is_open = is_ours && local == NAME;
                    is_before = is_ours && BEFORE.split_whitespace().any(|name| name == local);
                }
            }
            Event::End(_) => {}
            Event::Eof => return (depth == 0 && !found.root.is_empty()).then_some(found),
            Event::DocType(_) => return None,
            _ if is_open => found.settings.last_mut()?.is_plain = false,
            _ => {}
        }
        if ends {
            if depth == 2 {
                if is_open {
                    found.settings.last_mut()?.at.end = to;
                }
                if is_before {
                    found.place = to;
                }
                (is_before, is_open) = (false, false);
            }
            depth -= 1;
        }
    }
}

/// The setting that begins with `e`, at `at`.
fn setting(reader: &NsReader<&[u8]>, e: &BytesStart, at: Range<usize>) -> Option<Setting> {
    let mut setting = Setting {
        at,
        val: None,
        is_on: true,
        is_plain: true,
    };
    for attr in e.attributes() {
        let attr = attr.ok()?;
        let (space, local) = reader.resolver().resolve_attribute(attr.key);
        if is_word(&space) && local.as_ref() == "val" {
            let value = quick_xml::escape::unescape(&attr.value).ok()?;
            setting.is_on = match value.trim() {
                "1" | "true" | "on" => true,
                "0" | "false" | "off" => false,
                _ => return None,
            };
            setting.val = Some(attr.key.as_ref().to_string());
        } else {
            setting.is_plain = false;
        }
    }
    Some(setting)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docx::namespaces::WORD_STRICT;

    fn of(inside: &str) -> String {
        format!(
            r#"<?xml version="1.0"?><w:settings xmlns:w="{WORD}" xmlns:q="urn:q"><w:zoom w:percent="90"/><!-- <w:trackRevisions/> -->{inside}<w:rsids/></w:settings>"#
        )
    }

    /// Settings that say it, or do not, are changed there and nowhere else.
    #[test]
    fn a_setting_is_edited_where_it_stands() {
        for (off, on) in [
            (
                r#"<w:trackRevisions w:val="0" q:m="keep"/>"#,
                r#"<w:trackRevisions w:val="1" q:m="keep"/>"#,
            ),
            (
                "<w:trackRevisions q:m='a>b' w:val = '0'></w:trackRevisions>",
                "<w:trackRevisions q:m='a>b' w:val = '1'></w:trackRevisions>",
            ),
            (
                r#"<w:trackRevisions w:val="0"><!-- why --></w:trackRevisions>"#,
                r#"<w:trackRevisions w:val="1"><!-- why --></w:trackRevisions>"#,
            ),
            (
                r#"<w:trackRevisions w:val="0" xmlns:z="urn:z" z:m="1"/>"#,
                r#"<w:trackRevisions w:val="1" xmlns:z="urn:z" z:m="1"/>"#,
            ),
            // Two that say the same.
            (
                r#"<w:trackRevisions w:val="0" q:m="1"/><w:trackRevisions w:val="0" q:m="2"/>"#,
                r#"<w:trackRevisions w:val="1" q:m="1"/><w:trackRevisions w:val="1" q:m="2"/>"#,
            ),
        ] {
            assert_eq!(tracked(&of(off), true), Some(of(on)));
            assert_eq!(tracked(&of(on), false), Some(of(off)));
        }
        let local = |val: &str| {
            of(&format!(
                r#"<x:trackRevisions xmlns:x="{WORD}" x:val="{val}" q:m="1"/>"#
            ))
        };
        for (off, was_on) in [("0", "1"), ("0", "on"), ("0", "true"), ("0", "&#49;")] {
            assert_eq!(tracked(&local(was_on), false), Some(local(off)));
        }
        assert_eq!(tracked(&local("false"), true), Some(local("1")));
        // Nothing is lost with these.
        for plain in ["<w:trackRevisions/>", r#"<w:trackRevisions w:val="true"/>"#] {
            assert_eq!(tracked(&of(plain), false), Some(of("")));
        }
        // One without a value gets one where it would.
        assert_eq!(
            tracked(&of(r#"<w:trackRevisions q:m="1"/>"#), false),
            Some(of(r#"<w:trackRevisions w:val="0" q:m="1"/>"#))
        );
    }

    #[test]
    fn a_new_setting_goes_in_its_place() {
        let new = of("").replace("90\"/>", "90\"/><w:trackRevisions/>");
        assert_eq!(tracked(&of(""), true), Some(new));
        for word in [WORD, WORD_STRICT] {
            for (empty, filled) in [
                ("<x:settings NS/>", "<x:settings NS>|</x:settings>"),
                ("<x:settings NS />", "<x:settings NS>|</x:settings>"),
                (
                    "<x:settings NS></x:settings>",
                    "<x:settings NS>|</x:settings>",
                ),
                (
                    "\u{feff}<x:settings NS/>",
                    "\u{feff}<x:settings NS>|</x:settings>",
                ),
            ] {
                let ns = format!(r#"xmlns:x="{word}""#);
                let filled = filled.replace('|', "<x:trackRevisions/>");
                let is = tracked(&empty.replace("NS", &ns), true);
                assert_eq!(is, Some(filled.replace("NS", &ns)));
            }
        }
    }

    #[test]
    fn settings_that_are_not_clear_are_left() {
        let choice = "<q:choice><w:trackRevisions/></q:choice>";
        for unclear in [
            r#"<w:trackRevisions w:val="0"/><w:trackRevisions/>"#,
            r#"<w:trackRevisions w:val="perhaps"/>"#,
            choice,
        ] {
            assert_eq!(tracked(&of(unclear), true), None, "{unclear}");
            assert_eq!(tracked(&of(unclear), false), None, "{unclear}");
        }
        let default = format!(
            r#"<settings xmlns="{WORD}" xmlns:q="urn:q"><trackRevisions q:m="1"/></settings>"#
        );
        assert_eq!(tracked(&default, false), None);
        assert_eq!(tracked("<settings/>", true), None);
        assert_eq!(tracked("", true), None);
        // One that is not Word's is no setting.
        let other = of("<q:trackRevisions/>");
        let is = tracked(&other, true).unwrap();
        assert_eq!(is.replacen("<w:trackRevisions/>", "", 1), other);
    }
}
