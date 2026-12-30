//! The properties of a run or of a paragraph as a file spells them, taken
//! apart to change some of what is in them and leave the rest.

use super::patch::{Splice, spliced};
use super::weave::name;
use super::word_settings::{Place, order};
use quick_xml::Reader;
use quick_xml::events::Event;
use std::ops::Range;

/// The elements in a `w:rPr` or `w:pPr`.
pub(super) struct Elements<'a> {
    /// The prefix of the names in it, with its colon.
    pub prefix: &'a str,
    /// As the file has them; nothing if it has none.
    pub given: &'a str,
    /// `rPr` or `pPr`.
    local: &'static str,
    /// The same, as an element with a start and an end tag.
    whole: String,
    /// Where its first element goes in that.
    inside: usize,
    /// The elements in it: the place of each in the order that a file has
    /// them in, its name, and where it is.
    children: Vec<(usize, String, Range<usize>)>,
}

/// Something to replace in them, with the place of its element in the order.
pub(super) type Edit = (usize, Splice);

impl<'a> Elements<'a> {
    /// The properties `given`, with names that begin with `prefix`, of a run
    /// or a paragraph. An element called `own.0`, with any prefix, counts as
    /// `own.1`.
    pub fn read(
        (prefix, given): (&'a str, &'a str),
        place: Place,
        own: Option<(&str, &str)>,
    ) -> Option<Elements<'a>> {
        if given.contains("xmlns") {
            return None;
        }
        let local = match place {
            Place::Paragraph => "pPr",
            _ => "rPr",
        };
        let whole = match given.strip_suffix("/>").filter(|_| !given.contains("</")) {
            _ if given.is_empty() => format!("<{prefix}{local}></{prefix}{local}>"),
            Some(open) => format!("{}></{}>", open.trim_end(), name(given)),
            None => given.to_string(),
        };
        let mut elements = Elements {
            prefix,
            given,
            local,
            whole,
            inside: 0,
            children: Vec::new(),
        };
        elements.find(place, own)?;
        Some(elements)
    }

    fn find(&mut self, place: Place, own: Option<(&str, &str)>) -> Option<()> {
        let mut reader = Reader::from_str(&self.whole);
        let mut depth = 0;
        let mut child = (0, String::new());
        loop {
            let from = usize::try_from(reader.buffer_position()).ok()?;
            let event = reader.read_event().ok()?;
            let to = usize::try_from(reader.buffer_position()).ok()?;
            let ended = match event {
                Event::Start(e) => {
                    depth += 1;
                    match depth {
                        1 => self.inside = to,
                        2 => child = (from, e.name().as_ref().to_string()),
                        _ => {}
                    }
                    false
                }
                Event::Empty(e) => {
                    if depth == 1 {
                        child = (from, e.name().as_ref().to_string());
                    }
                    depth == 1
                }
                Event::End(_) => {
                    depth -= 1;
                    depth == 1
                }
                Event::Eof => return Some(()),
                _ => false,
            };
            if !ended {
                continue;
            }
            // One in a namespace of its own.
            let other = own.filter(|(end, _)| child.1.ends_with(end));
            let other = other.map(|(_, name)| name);
            let Some(local) = other.or_else(|| child.1.strip_prefix(self.prefix)) else {
                continue;
            };
            let child = (rank(place, local), local.to_string(), child.0..to);
            self.children.push(child);
        }
    }

    /// Where the elements called `name` are. There is one at most, but some
    /// programs write it again.
    pub fn found(&self, name: &str) -> impl Iterator<Item = Range<usize>> {
        let named = self.children.iter().filter(move |(_, n, _)| n == name);
        named.map(|(.., at)| at.clone())
    }

    /// The name of each element, and the element.
    pub fn all(&self) -> impl Iterator<Item = (&str, &str)> {
        let all = self.children.iter();
        all.filter_map(|(_, name, at)| Some((name.as_str(), self.whole.get(at.clone())?)))
    }

    /// The first element called `name`, or nothing.
    pub fn first(&self, name: &str) -> &str {
        let at = self.found(name).next();
        at.and_then(|at| self.whole.get(at)).unwrap_or("")
    }

    /// The attributes that another program put on the element at `at`, each
    /// with a space before it.
    pub fn added(&self, at: Range<usize>) -> Option<String> {
        let mut added = String::new();
        for (key, value) in attributes(self.whole.get(at)?)? {
            if key.contains(':') && !key.starts_with(self.prefix) {
                added.push_str(&format!(r#" {key}="{value}""#));
            }
        }
        Some(added)
    }

    /// `said`, an element or nothing, for the one called `name` that is
    /// there: with what another program put on that.
    pub fn keeping(&self, name: &str, mut said: String) -> Option<String> {
        if let Some(at) = self.found(name).next()
            && !said.is_empty()
        {
            said.insert_str(1 + self::name(&said).len(), &self.added(at)?);
        }
        Some(said)
    }

    /// The edits that put `said` in place of the elements called `name`, or
    /// where one goes if there is none. None if something of another program
    /// would go with them.
    pub fn put(&self, rank: usize, name: &str, mut said: String) -> Option<Vec<Edit>> {
        let mut kept = others(&said, self.prefix)?;
        for at in self.found(name) {
            for other in others(self.whole.get(at)?, self.prefix)? {
                kept.swap_remove(kept.iter().position(|kept| *kept == other)?);
            }
        }
        let mut found = self.found(name).peekable();
        if found.peek().is_none() {
            // After all that comes before it.
            let before = self.children.iter().filter(|(r, ..)| *r < rank);
            let at = before.map(|(.., at)| at.end).max();
            let at = at.unwrap_or(self.inside);
            return Some(vec![(rank, (at..at, said))]);
        }
        let edits = found.map(|at| (rank, (at, std::mem::take(&mut said))));
        Some(edits.collect())
    }

    /// The properties with `edits` made; nothing if none are left.
    pub fn with(&self, mut edits: Vec<Edit>) -> Option<String> {
        // Attributes are in no namespace without a prefix.
        if self.prefix.is_empty() && edits.iter().any(|(_, (_, said))| said.contains('=')) {
            return None;
        }
        // What goes in at the start of an element is before it.
        edits.sort_by_key(|(rank, (at, _))| (at.start, at.end, *rank));
        let edits: Vec<Splice> = edits.into_iter().map(|(_, edit)| edit).collect();
        let (p, local) = (self.prefix, self.local);
        let with = spliced(&self.whole, &edits)?;
        let nothing = with == format!("<{p}{local}></{p}{local}>");
        Some(if nothing { String::new() } else { with })
    }
}

/// The attributes and elements of other programs in `xml`, whose own names
/// begin with `prefix`.
fn others(xml: &str, prefix: &str) -> Option<Vec<String>> {
    let is_other = |name: &str| {
        let end = name.find(':').map_or(0, |at| at + 1);
        end > 0 && &name[..end] != prefix
    };
    let mut reader = Reader::from_str(xml);
    let mut out = Vec::new();
    loop {
        let event = reader.read_event().ok()?;
        let (Event::Start(e) | Event::Empty(e)) = event else {
            match event {
                Event::Eof => return Some(out),
                _ => continue,
            }
        };
        if is_other(e.name().as_ref()) {
            out.push(e.name().as_ref().to_string());
        }
        for attr in e.attributes() {
            let attr = attr.ok()?;
            if is_other(attr.key.as_ref()) {
                let value = attr.value.replace('"', "&quot;");
                out.push(format!("{}={value}", attr.key.as_ref()));
            }
        }
    }
}

/// The attributes of the first tag in `xml`, as they are spelled, but for a
/// quotation mark: they are written again between those.
pub(super) fn attributes(xml: &str) -> Option<Vec<(String, String)>> {
    let mut reader = Reader::from_str(xml);
    let mut out = Vec::new();
    if let Event::Start(e) | Event::Empty(e) = reader.read_event().ok()? {
        for attr in e.attributes() {
            let attr = attr.ok()?;
            let value = attr.value.replace('"', "&quot;");
            out.push((attr.key.as_ref().to_string(), value));
        }
    }
    Some(out)
}

/// Where the first tag in `xml` ends. A value in it can have a `>` too.
pub(super) fn tag_end(xml: &str) -> Option<usize> {
    let mut open = None;
    let mut chars = xml.char_indices();
    chars.find_map(|(at, c)| {
        match (open, c) {
            (None, '>') => return Some(at + 1),
            (None, '"' | '\'') => open = Some(c),
            (Some(quote), _) if quote == c => open = None,
            _ => {}
        }
        None
    })
}

/// The name of each attribute in `tag`, a tag that parses and nothing after
/// it, and where its value is.
pub(super) fn values(tag: &str) -> Vec<(&str, Range<usize>)> {
    let mut out = Vec::new();
    let mut from = tag.find(char::is_whitespace).unwrap_or(tag.len());
    while let Some(open) = tag[from..].find(['"', '\'']).map(|at| from + at) {
        let Some(len) = tag[open + 1..].find(&tag[open..=open]) else {
            break;
        };
        let end = open + 1 + len;
        let key = tag[from..open].trim().trim_end_matches('=').trim_end();
        out.push((key, open + 1..end));
        from = end + 1;
    }
    out
}

/// Where the properties of the mark go in `props`, a `w:pPr` that has none:
/// only the settings of a section and what the format was before come after
/// them. None if that has no end tag.
pub(super) fn mark_place(props: &str, p: &str) -> Option<usize> {
    let after = ["sectPr", "pPrChange"].map(|name| props.find(&format!("<{p}{name}")));
    let first = after.into_iter().flatten().min();
    first.or_else(|| props.rfind("</"))
}

/// The place of the element `name` in the order that a file has them in.
pub(super) fn rank(place: Place, name: &str) -> usize {
    let mut names = order(place).split_whitespace();
    names.position(|n| n == name).unwrap_or(usize::MAX)
}
