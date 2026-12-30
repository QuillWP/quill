//! The numbers that a file calls things by, such as its tracked changes and
//! its lists, and new ones that nothing in it has.

use super::elements::values;
use super::namespaces::is_word;
use super::package::{Package, Part};
use super::patch::spliced;
use super::spans::is_tracked;
use crate::zip::Archive;
use quick_xml::NsReader;
use quick_xml::events::Event;
use quick_xml::name::QName;
use std::borrow::BorrowMut;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// The greatest number that programs read.
const GREATEST: i64 = i32::MAX as i64;
/// Numbers go on after the greatest there is, but for those that some
/// programs make up, which leave little room after them.
const MADE_UP: i64 = 1 << 30;

/// Numbers that are taken, and what the next new one is tried from.
#[derive(Debug)]
pub(super) struct Numbers {
    used: HashSet<i64>,
    next: Option<i64>,
    greatest: i64,
}

impl Default for Numbers {
    fn default() -> Self {
        Numbers {
            used: HashSet::new(),
            next: None,
            greatest: GREATEST,
        }
    }
}

impl Numbers {
    /// Those in the texts, the styles and the lists of the package `bytes`,
    /// which `package` is of, in the attributes that [`Numbers::note`] takes.
    /// None if one of these parts cannot be read.
    pub fn in_texts(
        bytes: &[u8],
        package: &Package,
        is: impl Fn(&str, &str) -> bool,
    ) -> Option<Numbers> {
        const KINDS: [&str; 8] = [
            "main",
            "header",
            "footer",
            "footnotes",
            "endnotes",
            "comments",
            "styles",
            "numbering",
        ];
        let is_text = |part: &&Part| {
            let kind = part.content_type.as_deref().unwrap_or_default();
            let kind = kind.strip_suffix("+xml").unwrap_or_default();
            KINDS.contains(&kind.rsplit('.').next().unwrap_or_default())
        };
        let zip = Archive::open(bytes).ok()?;
        let mut numbers = Numbers::default();
        for part in package.parts.iter().filter(is_text) {
            let xml = String::from_utf8(zip.read(&part.name).ok()??).ok()?;
            numbers.note(&xml, &is)?;
        }
        Some(numbers)
    }

    /// Never hand out `number`.
    pub fn keep(&mut self, number: i64) {
        self.used.insert(number);
    }

    /// Take the numbers in the part `xml` that are in an attribute `is` is
    /// true for, by the names of its element and its own, both Word's. None
    /// if the part cannot be read.
    pub fn note(&mut self, xml: &str, is: impl Fn(&str, &str) -> bool) -> Option<()> {
        let mark = xml.len() - crate::xml::without_mark(xml.as_bytes()).len();
        let mut reader = NsReader::from_str(xml.get(mark..)?);
        loop {
            let (Event::Start(e) | Event::Empty(e)) = (match reader.read_event().ok()? {
                Event::Eof => return Some(()),
                event => event,
            }) else {
                continue;
            };
            let (space, element) = reader.resolver().resolve_element(e.name());
            if !is_word(&space) {
                continue;
            }
            for attr in e.attributes() {
                let attr = attr.ok()?;
                let (space, name) = reader.resolver().resolve_attribute(attr.key);
                if !is_word(&space) || !is(element.as_ref(), name.as_ref()) {
                    continue;
                }
                let value = quick_xml::escape::unescape(&attr.value).ok()?;
                self.used.extend(value.trim().parse::<i64>());
            }
        }
    }

    /// A number that nothing has, which is taken from now on. None if there
    /// are none left.
    pub fn take(&mut self) -> Option<u32> {
        let after = || {
            let known = self.used.iter().filter(|n| (0..MADE_UP).contains(*n));
            known.max().map_or(1, |n| n + 1)
        };
        let from = self.next.unwrap_or_else(after);
        let mut all = (from..=self.greatest).chain(0..from.min(self.greatest + 1));
        let new = all.find(|n| !self.used.contains(n))?;
        self.used.insert(new);
        self.next = Some(new + 1);
        u32::try_from(new).ok()
    }
}

/// `xml`, a part that a save made of `was`, with a number of its own for each
/// tracked change. Dividing a paragraph or a run copies what its properties say
/// of one, and the first keeps the number. Those that were alike already stay.
/// `numbers` is asked for only if there are any. None if one of the parts
/// cannot be read, or no number is left.
pub(super) fn apart<N: BorrowMut<Numbers>>(
    was: &str,
    xml: String,
    numbers: impl FnOnce() -> Option<N>,
) -> Option<String> {
    let all = changes(&xml)?;
    let mut seen = HashSet::new();
    if all.iter().all(|(id, _)| seen.insert(*id)) {
        return Some(xml);
    }
    let mut had: HashMap<i64, usize> = HashMap::new();
    for (id, _) in changes(was)? {
        *had.entry(id).or_default() += 1;
    }
    let mut copies = Vec::new();
    let mut has: HashMap<i64, usize> = HashMap::new();
    for (id, at) in all {
        let count = has.entry(id).or_default();
        *count += 1;
        if *count > had.get(&id).copied().unwrap_or(1) {
            copies.push(at);
        }
    }
    if copies.is_empty() {
        return Some(xml);
    }
    let mut numbers = numbers()?;
    let new = copies.into_iter();
    let new = new.map(|at| Some((at, numbers.borrow_mut().take()?.to_string())));
    spliced(&xml, &new.collect::<Option<Vec<_>>>()?)
}

/// The number of each tracked change in the part `xml`, and where it is.
fn changes(xml: &str) -> Option<Vec<(i64, Range<usize>)>> {
    let mark = xml.len() - crate::xml::without_mark(xml.as_bytes()).len();
    let mut reader = NsReader::from_str(xml.get(mark..)?);
    let mut out = Vec::new();
    loop {
        let start = mark + usize::try_from(reader.buffer_position()).ok()?;
        let (Event::Start(e) | Event::Empty(e)) = (match reader.read_event().ok()? {
            Event::Eof => return Some(out),
            event => event,
        }) else {
            continue;
        };
        let (space, element) = reader.resolver().resolve_element(e.name());
        if !is_word(&space) || !is_tracked(element.as_ref()) {
            continue;
        }
        let end = mark + usize::try_from(reader.buffer_position()).ok()?;
        for (key, at) in values(xml.get(start..end)?) {
            let (space, name) = reader.resolver().resolve_attribute(QName(key));
            if !is_word(&space) || name.as_ref() != "id" {
                continue;
            }
            let at = start + at.start..start + at.end;
            let value = quick_xml::escape::unescape(xml.get(at.clone())?).ok()?;
            if let Ok(id) = value.trim().parse() {
                out.push((id, at));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docx::namespaces::WORD;

    fn ids(inside: &str) -> Numbers {
        let mut numbers = Numbers::default();
        let xml = format!(r#"<w:body xmlns:w="{WORD}" xmlns:q="urn:q">{inside}</w:body>"#);
        numbers.note(&xml, |_, name| name == "id").unwrap();
        numbers
    }

    #[test]
    fn numbers_are_found_however_they_are_spelled() {
        for (inside, next) in [
            ("", 1),
            (r#"<w:ins w:id="4"/>"#, 5),
            (r#"<w:ins w:id = "4"/>"#, 5),
            ("<w:ins w:id\n=\n'4'/>", 5),
            (r#"<w:ins w:id="&#52;"/>"#, 5),
            (r#"<w:ins w:id="&#x34;"/>"#, 5),
            (r#"<w:ins w:id=" 004 "/>"#, 5),
            (r#"<w:ins w:id="+4"/>"#, 5),
            (r#"<w:ins w:id="-4"/>"#, 1),
            (&format!(r#"<x:ins xmlns:x="{WORD}" x:id="4"/>"#), 5),
            // Not Word's, or no number, or no attribute at all.
            (r#"<w:ins q:id="4"/>"#, 1),
            (r#"<w:ins w:id="four"/>"#, 1),
            (r#"<w:t>w:id="4"</w:t><!-- <w:ins w:id="4"/> -->"#, 1),
        ] {
            assert_eq!(ids(inside).take(), Some(next), "{inside}");
        }
    }

    #[test]
    fn great_numbers_leave_room_for_others() {
        let mut numbers = ids(r#"<w:ins w:id="7"/><w:ins w:id="2147483647"/>"#);
        assert_eq!((numbers.take(), numbers.take()), (Some(8), Some(9)));
        let mut numbers = ids(r#"<w:ins w:id="99999999999999999999"/><w:ins w:id="1073741823"/>"#);
        assert_eq!(numbers.take(), Some(1 << 30));
    }

    #[test]
    fn numbers_between_others_are_the_last_to_go() {
        let mut numbers = ids(r#"<w:ins w:id="1"/><w:ins w:id="3"/>"#);
        numbers.greatest = 5;
        let taken: Vec<_> = std::iter::from_fn(|| numbers.take()).collect();
        assert_eq!(taken, [4, 5, 0, 2]);
        assert_eq!(numbers.take(), None);
    }

    #[test]
    fn a_damaged_part_has_no_numbers_to_trust() {
        let is = |_: &str, name: &str| name == "id";
        assert!(Numbers::default().note("<a><b></a>", is).is_none());
        assert!(Numbers::default().note("", is).is_some());
    }
}
