//! A comment on some words of one paragraph: where they start and end, and the
//! run with its reference right after. Text can change beside all that, which
//! stays as it is and is taken as one piece. Any other comment is unknown markup,
//! such as one that goes over the end of a paragraph, has others in it or is
//! named twice.

use super::namespaces::{WORD, WORD_STRICT, is_word};
use crate::xml;
use quick_xml::NsReader;
use quick_xml::events::Event;
use quick_xml::name::{Namespace, ResolveResult};
use std::collections::{HashMap, HashSet};

/// The three elements in the text that belong to a comment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edge {
    Start,
    End,
    Reference,
}

impl Edge {
    pub fn of(name: &str) -> Option<Edge> {
        Some(match name {
            "commentRangeStart" => Edge::Start,
            "commentRangeEnd" => Edge::End,
            "commentReference" => Edge::Reference,
            _ => return None,
        })
    }
}

/// How much was read of a comment in the paragraph being read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    /// Its words, which can be none.
    Words,
    /// The words have ended. The run with the reference is next.
    Ended,
    /// That run, which may have had the reference.
    Reference { seen: bool },
}

/// The comments of a part, by the number each has.
#[derive(Default)]
pub(super) struct Comments {
    /// How often there is a start, an end and a reference.
    edges: HashMap<u64, [usize; 3]>,
    /// One has no number, so any could be meant.
    is_unclear: bool,
}

/// The number that `id` stands for, as Word writes it.
pub(super) fn number(id: &str) -> Option<u64> {
    let number: u64 = id.parse().ok()?;
    (number.to_string() == id).then_some(number)
}

impl Comments {
    /// Note an edge of the comment `id`, wherever it stands.
    pub fn add(&mut self, edge: Edge, id: Option<u64>) {
        match id {
            Some(id) => self.edges.entry(id).or_default()[edge as usize] += 1,
            None => self.is_unclear = true,
        }
    }

    /// Whether the part has each edge of the comment `id` once.
    pub fn has_once(&self, id: u64) -> bool {
        !self.is_unclear && self.edges.get(&id) == Some(&[1; 3])
    }
}

/// The comments that `part`, which has their own text, has once. They are right
/// in its root and in one namespace of Word's with that, their numbers too: only
/// those are comments to Word.
pub(super) fn known(part: &[u8]) -> HashSet<u64> {
    let ids = || {
        // Within the limits that every part is read in.
        xml::parse(part).ok()?;
        ids(std::str::from_utf8(xml::without_mark(part)).ok()?)
    };
    let (mut once, mut twice) = (HashSet::new(), HashSet::new());
    for id in ids().unwrap_or_default() {
        if !once.insert(id) {
            twice.insert(id);
        }
    }
    &once - &twice
}

/// Which of the namespaces of Word's text `space` is.
fn word_space(space: &ResolveResult) -> Option<&'static str> {
    let is_strict = matches!(space, ResolveResult::Bound(Namespace(uri)) if *uri == WORD_STRICT);
    is_word(space).then_some(if is_strict { WORD_STRICT } else { WORD })
}

/// The number of each of Word's comments in `xml`. None if one has no number, or
/// is not where one belongs.
fn ids(xml: &str) -> Option<Vec<u64>> {
    let mut reader = NsReader::from_str(xml);
    let (mut root, mut depth, mut ids) = (None, 0, Vec::new());
    loop {
        let event = reader.read_event().ok()?;
        let (Event::Start(e) | Event::Empty(e)) = &event else {
            match event {
                Event::End(_) => depth -= 1,
                Event::Eof => return Some(ids),
                _ => {}
            }
            continue;
        };
        let (space, name) = reader.resolver().resolve_element(e.name());
        let space = word_space(&space);
        match (depth, name.as_ref()) {
            (0, name) => root = Some(space.filter(|_| name == "comments")?),
            (_, "comment") if space.is_some() => {
                let mut own = e.attributes().flatten().filter(|attr| {
                    let (space, name) = reader.resolver().resolve_attribute(attr.key);
                    name.as_ref() == "id" && word_space(&space) == root
                });
                let id = own.next().filter(|_| depth == 1 && space == root)?;
                if own.next().is_some() {
                    return None;
                }
                ids.push(number(&id.value)?);
            }
            _ => {}
        }
        if matches!(event, Event::Start(_)) {
            depth += 1;
        }
    }
}
