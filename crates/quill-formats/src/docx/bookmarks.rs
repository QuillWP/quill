//! Bookmarks of the file that a document says the edges of
//! (`quill_core::bookmark`). A save takes what the document says only if all
//! of it is sound: the file has the very same edges in the paragraphs as they
//! were, and the new text has them in the same order. Anything else is left to
//! the letters alone. What was written is looked at in the same way.
//!
//! Only documents opened with `Opening::reads_bookmarks` have them.

use super::headers::{self, ENDNOTES, MAIN, NOTES, Place};
use super::namespaces::is_word;
use super::source::{DocxSource, ParagraphSpan, SourceMap, Unmapped};
use super::weave::Block;
use crate::zip::Archive;
use quick_xml::NsReader;
use quick_xml::events::{BytesStart, Event};
use quill_core::bookmark::{Bookmark, Edge, Owner, Side, are_sound};
use quill_core::{Document, Paragraph};
use std::collections::{HashMap, HashSet};

/// A `w:bookmarkStart` or `w:bookmarkEnd`.
#[derive(Clone, Debug)]
struct Tag {
    side: Side,
    /// As the file spells it.
    number: String,
    /// The same for all spellings of one number. None if it is not a number.
    number_key: Option<String>,
    /// As the file spells it. Empty for an end.
    name: String,
    /// The same for all names that a program takes for one.
    name_key: String,
    /// It says nothing more, such as which columns of a table are meant.
    is_plain: bool,
    /// The number of the note it is in, if it is in one.
    note: Option<String>,
}

/// What of the bookmarks in a file the document that was read from it does not have,
/// from the least to the most.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum LeftOut {
    #[default]
    Nothing,
    /// Only ones that Word does not list, such as those of a table of contents.
    Hidden,
    /// One that someone gave a name.
    Named,
    /// A part cannot be read, so there may be more.
    Unknown,
}

/// The `Tag::name_key` of the bookmark that Word puts where the last edit was.
const LAST_PLACE: &str = "_goback";

/// All of a part, by where each begins.
type Tags = HashMap<usize, Tag>;

/// What the attribute `raw` says. None if it has a reference to nothing known.
fn said(raw: &str) -> Option<String> {
    // Such characters are spaces, unless they are spelled as references.
    let raw = raw.replace(['\t', '\n', '\r'], " ");
    Some(quick_xml::escape::unescape(&raw).ok()?.into_owned())
}

/// The whole number `said` in one spelling, however long it is: a minus if it is
/// under zero, and its digits from the first that counts. None if it is not one.
fn number_key(said: &str) -> Option<String> {
    // What XML takes for space around a number. A character reference can spell it.
    let said = said.trim_matches([' ', '\t', '\n', '\r']);
    let (is_under, digits) = match said.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, said.strip_prefix('+').unwrap_or(said)),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(match digits.trim_start_matches('0') {
        "" => "0".to_string(),
        digits if is_under => format!("-{digits}"),
        digits => digits.to_string(),
    })
}

/// The tag of `e`. None if what it says cannot be told, so that it could have any
/// name or number.
fn tag_of(reader: &NsReader<&[u8]>, e: &BytesStart, side: Side) -> Option<Tag> {
    let mut tag = Tag {
        side,
        number: String::new(),
        number_key: None,
        name: String::new(),
        name_key: String::new(),
        is_plain: true,
        note: None,
    };
    for attr in e.attributes() {
        let attr = attr.ok()?;
        let (space, local) = reader.resolver().resolve_attribute(attr.key);
        match local.as_ref() {
            "id" if is_word(&space) => {
                tag.number = attr.value.to_string();
                tag.number_key = number_key(&said(&tag.number)?);
            }
            "name" if is_word(&space) && side == Side::Start => {
                tag.name = attr.value.to_string();
                tag.name_key = said(&tag.name)?.to_lowercase();
            }
            _ if attr.key.as_ref().starts_with("xmlns") => {}
            _ => tag.is_plain = false,
        }
    }
    // One in another spelling counts for the others that are the same, and is
    // left as it is itself.
    let is_usual = tag.number_key.as_ref() == Some(&tag.number) && !tag.number.starts_with('-');
    let is_named = !tag.name.is_empty() && !tag.name.contains(['&', '\t', '\n', '\r']);
    tag.is_plain &= is_usual && (side == Side::End || is_named);
    Some(tag)
}

/// The tags of bookmarks in the part `xml`. None if it cannot be read.
fn tags(xml: &str) -> Option<Tags> {
    let mark = xml.len() - crate::xml::without_mark(xml.as_bytes()).len();
    let mut reader = NsReader::from_str(xml.get(mark..)?);
    let (mut out, mut note) = (Tags::new(), None);
    loop {
        let at = usize::try_from(reader.buffer_position()).ok()? + mark;
        let event = reader.read_event().ok()?;
        match &event {
            Event::Start(e) | Event::Empty(e) => {
                let (space, name) = reader.resolver().resolve_element(e.name());
                if !is_word(&space) {
                    continue;
                }
                let side = match name.as_ref() {
                    "bookmarkStart" => Side::Start,
                    "bookmarkEnd" => Side::End,
                    "footnote" | "endnote" => {
                        note = super::spans::word_attr(&reader, e, "id");
                        continue;
                    }
                    _ => continue,
                };
                let mut tag = tag_of(&reader, e, side)?;
                tag.note.clone_from(&note);
                out.insert(at, tag);
            }
            Event::Eof => return Some(out),
            _ => {}
        }
    }
}

/// Whether nothing but bookmarks divides the text of `span`, such as a link.
fn is_divided_by_edges(span: &ParagraphSpan) -> bool {
    span.within.zone - span.enters == span.edges.len()
}

/// The bookmark edges in paragraph `i` of the file and right before it, each with its
/// place in the text.
fn edges_at<'t>(map: &SourceMap, tags: &'t Tags, i: usize) -> Option<Vec<(usize, &'t Tag)>> {
    let span = map.paragraphs().get(i)?.as_ref().ok()?;
    let mut pieces = span.pieces.iter().peekable();
    let mut at = 0;
    let before = span
        .before
        .iter()
        .map(|edge| Some((0, tags.get(&edge.start)?)));
    let edges = span.edges.iter().map(|edge| {
        while let Some(piece) = pieces.next_if(|piece| piece.text.start < edge.start) {
            at += piece.decoded(map.xml())?.len();
        }
        Some((at, tags.get(&edge.start)?))
    });
    before.chain(edges).collect()
}

fn sequence(paras: &[Paragraph]) -> impl Iterator<Item = (Side, quill_core::bookmark::BookmarkId)> {
    let all = paras.iter().flat_map(|para| para.bookmarks.all());
    all.map(|edge| (edge.side, edge.id))
}

/// Where a letter can be: in the first of these zones, the last, or one between.
pub(super) type Zones = (usize, usize);

/// The bookmarks of an edited text, where all that is said of them holds.
pub(super) struct Followed<'a> {
    map: &'a SourceMap,
    tags: Tags,
    /// The numbers of those that the document has. Others can be beside them.
    numbers: HashSet<&'a str>,
    old: &'a [Paragraph],
    doc: &'a Document,
}

impl<'a> Followed<'a> {
    /// Those of the main text of `doc`, which was `old` in the file. None if
    /// there are none, or one was lost or is in two places.
    pub fn of(map: &'a SourceMap, old: &'a [Paragraph], doc: &'a Document) -> Option<Followed<'a>> {
        let new = &doc.main.paras[..];
        if !doc.has_bookmarks() || old.iter().all(|para| para.bookmarks.is_empty()) {
            return None;
        }
        let known = old.iter().flat_map(|para| para.bookmarks.all());
        let known = known.filter_map(|edge| doc.bookmark(edge.id));
        let known = known.filter(|own| own.part == map.part());
        let followed = Followed {
            map,
            tags: tags(map.xml())?,
            numbers: known.map(|own| &*own.number).collect(),
            old,
            doc,
        };
        let mut marked = old.iter().enumerate();
        let is_there = |(i, para)| followed.agrees((map, &followed.tags), i, para);
        let is_sound = are_sound(new) && sequence(old).eq(sequence(new)) && marked.all(is_there);
        is_sound.then_some(followed)
    }

    /// Whether `tag` is of a bookmark that the document has.
    fn has(&self, tag: &Tag) -> bool {
        tag.is_plain && self.numbers.contains(&*tag.number)
    }

    /// Whether the edges in paragraph `para` are, of those that the document has,
    /// just the ones in paragraph `i` of the file. One of a note in the other part
    /// is, as that part is not changed.
    fn agrees(&self, (map, tags): (&SourceMap, &Tags), i: usize, para: &Paragraph) -> bool {
        let all = para.bookmarks.all();
        if all.is_empty() {
            return true;
        }
        let of_other = |edge: &Edge| {
            let own = self.doc.bookmark(edge.id);
            own.is_some_and(|own| own.part != map.part())
        };
        let is_beside = matches!(map.paragraphs().get(i), Some(Err(Unmapped::Contained)));
        if is_beside && all.iter().all(of_other) {
            return true;
        }
        let is_that = |((at, tag), edge): (&(usize, &Tag), &Edge)| {
            let own = self.doc.bookmark(edge.id);
            (*at, tag.side) == (edge.at, edge.side)
                && own.is_some_and(|own| {
                    let is_named = tag.side == Side::End || tag.name == own.name;
                    own.part == map.part() && own.number == tag.number && is_named
                })
        };
        edges_at(map, tags, i).is_some_and(|mut there| {
            there.retain(|(_, tag)| self.has(tag));
            there.len() == all.len() && there.iter().zip(all).all(is_that)
        })
    }

    /// The zones of the paragraphs `block.old`, and for each edge there that the
    /// document has, the zone it begins. None if something else divides those, or
    /// the document has none or another one there now.
    fn begun(&self, block: &Block) -> Option<(Zones, Vec<usize>)> {
        let (old, new) = (
            &self.old[block.old.clone()],
            &self.doc.main.paras[block.new.clone()],
        );
        let (mut zones, mut begun) = (None, Vec::new());
        for i in block.old.clone() {
            let span = self.map.paragraphs().get(i)?.as_ref().ok()?;
            let enters = span.enters - span.before.len();
            let is_next = zones.is_none_or(|(_, last)| last == enters);
            if !is_next || !is_divided_by_edges(span) {
                return None;
            }
            for (zone, edge) in (enters + 1..).zip(span.before.iter().chain(&span.edges)) {
                begun.extend(self.has(self.tags.get(&edge.start)?).then_some(zone));
            }
            let first = zones.map_or(enters, |(first, _)| first);
            zones = Some((first, span.within.zone));
        }
        let is_whole = sequence(old).count() == begun.len() && sequence(old).eq(sequence(new));
        (is_whole && !begun.is_empty()).then_some((zones?, begun))
    }

    /// Whether the document has all the edges in the old paragraphs of `block`, so
    /// that nothing else says where a letter is.
    pub fn has_all(&self, block: &Block) -> bool {
        self.begun(block)
            .is_some_and(|((first, last), begun)| begun.len() == last - first)
    }

    /// The zones that each letter and mark of the new paragraphs of `block` can be
    /// in (`Within`): one, unless an edge that the document does not have is
    /// between the same two of its own. None if it says nothing of those.
    pub fn zones(&self, block: &Block) -> Option<Vec<Zones>> {
        let ((first, last), begun) = self.begun(block)?;
        let after = |count: usize| {
            let from = count.checked_sub(1).map_or(first, |edge| begun[edge]);
            (from, begun.get(count).map_or(last, |next| next - 1))
        };
        let (mut out, mut before) = (Vec::new(), 0);
        for para in &self.doc.main.paras[block.new.clone()] {
            let all = para.bookmarks.all();
            let up_to = |at: usize| before + all.partition_point(|edge| edge.at <= at);
            out.extend(para.text.char_indices().map(|(at, _)| after(up_to(at))));
            before += all.len();
            out.push(after(before));
        }
        debug_assert_eq!(before, begun.len());
        Some(out)
    }

    /// Whether `map`, which is of what a save wrote, has each bookmark where
    /// the document does.
    pub fn are_in(&self, map: &SourceMap) -> bool {
        let Some(tags) = tags(map.xml()) else {
            return false;
        };
        let new = &self.doc.main.paras;
        let mut marked = new.iter().enumerate();
        map.paragraphs().len() == new.len()
            && marked.all(|(n, para)| self.agrees((map, &tags), n, para))
    }
}

/// Whether a part of the package has the start of a bookmark, as far as its bytes
/// tell. None if that is in letters of two bytes, which are not read here.
fn has_starts(bytes: &[u8]) -> Option<bool> {
    const START: &[u8] = b"bookmarkStart";
    let is_wide = matches!(
        bytes,
        [0xFF, 0xFE, ..] | [0xFE, 0xFF, ..] | [b'<', 0, ..] | [0, b'<', ..]
    );
    if !is_wide {
        return Some(bytes.windows(START.len()).any(|at| at == START));
    }
    let narrow: Vec<u8> = bytes.iter().copied().filter(|byte| *byte != 0).collect();
    let is_there = narrow.windows(START.len()).any(|at| at == START);
    (!is_there).then_some(false)
}

/// Whether the file of `source` has a bookmark that `doc`, which was just read from
/// it, does not. The one where Word was last is no loss.
pub(super) fn left_out(source: &DocxSource, doc: &Document) -> LeftOut {
    let known: HashSet<(&str, &str)> = doc
        .bookmarks_in_text()
        .into_iter()
        .filter_map(|id| doc.bookmark(id))
        .map(|own| (&*own.part, &*own.number))
        .collect();
    let all = || {
        let zip = Archive::open(source.bytes()).ok()?;
        let mut out = LeftOut::Nothing;
        for part in zip.names() {
            let bytes = zip.read(part).ok()??;
            if !has_starts(&bytes)? {
                continue;
            }
            for tag in tags(std::str::from_utf8(&bytes).ok()?)?.into_values() {
                let is_known = known.contains(&(part, &*tag.number));
                if tag.side == Side::Start && !is_known && tag.name_key != LAST_PLACE {
                    let is_hidden = tag.name_key.starts_with('_');
                    out = out.max(if is_hidden {
                        LeftOut::Hidden
                    } else {
                        LeftOut::Named
                    });
                }
            }
        }
        Some(out)
    };
    all().unwrap_or(LeftOut::Unknown)
}

/// The names (`Tag::name_key`) that are given once in all of the package. None if
/// some part with bookmarks cannot be read.
fn names(zip: &Archive) -> Option<HashSet<String>> {
    let (mut once, mut more) = (HashSet::new(), HashSet::new());
    for part in zip.names() {
        let bytes = zip.read(part).ok().flatten()?;
        if !has_starts(&bytes)? {
            continue;
        }
        for tag in tags(std::str::from_utf8(&bytes).ok()?)?.into_values() {
            if tag.side == Side::Start && !once.insert(tag.name_key.clone()) {
                more.insert(tag.name_key);
            }
        }
    }
    Some(&once - &more)
}

/// Which text of the file bookmark `start` is in.
fn owner(place: Place, start: &Tag) -> Option<Owner> {
    Some(match place {
        MAIN => Owner::Body,
        NOTES => Owner::Footnote(start.note.clone()?),
        ENDNOTES => Owner::Endnote(start.note.clone()?),
        _ => Owner::Header,
    })
}

/// Give `doc`, which was just read from `source`, the edges of the bookmarks
/// that are clear in every way: with a name and number that no other has, that say
/// no more, and with both edges in paragraphs that nothing else divides there.
/// Returns how many there are.
pub(super) fn follow(source: &DocxSource, doc: &mut Document) -> usize {
    let zip = Archive::open(source.bytes()).ok();
    let (Some(names), Ok(map)) = (zip.as_ref().and_then(names), source.map()) else {
        return 0;
    };
    let mut places = vec![MAIN];
    places.extend(map.headers().filter_map(|(place, part)| {
        // One that is there for two sections is in the document twice.
        let same = map.headers().filter(|(_, other)| *other == part);
        // Looking for those of a part takes as long as opening the file.
        let bytes = zip.as_ref()?.read(part).ok().flatten()?;
        (same.count() == 1 && has_starts(&bytes) != Some(false)).then_some(place)
    }));
    let mut count = 0;
    for place in places {
        let turned = source.turned_to(place, source.bytes().to_vec());
        if let Ok(map) = turned.map() {
            count += follow_in((map, place), &names, doc).unwrap_or(0);
        }
    }
    count
}

fn follow_in(
    (map, place): (&SourceMap, Place),
    names: &HashSet<String>,
    doc: &mut Document,
) -> Option<usize> {
    let tags = tags(map.xml())?;
    let mut numbers: HashMap<(Side, &str), usize> = HashMap::new();
    for tag in tags.values() {
        if let Some(number) = &tag.number_key {
            *numbers.entry((tag.side, number)).or_default() += 1;
        }
    }
    let is_own = |tag: &Tag| {
        let once = |side: &Side| numbers.get(&(*side, &*tag.number)) == Some(&1);
        tag.is_plain && [Side::Start, Side::End].iter().all(once)
    };
    // All edges, in the order of the file, with the paragraph each is in.
    let in_one = |i: usize| {
        let span = map.paragraphs()[i].as_ref().ok();
        span.filter(|span| is_divided_by_edges(span))?;
        Some((i, edges_at(map, &tags, i)?))
    };
    let edges: Vec<(usize, usize, &Tag)> = (0..map.paragraphs().len())
        .filter_map(in_one)
        .flat_map(|(i, edges)| edges.into_iter().map(move |(at, tag)| (i, at, tag)))
        .filter(|(.., tag)| is_own(tag))
        .collect();
    // The starts that an end comes after, in the same note if they are in one.
    let mut open: HashMap<&str, &Tag> = HashMap::new();
    let mut starts: Vec<&Tag> = Vec::new();
    for (.., tag) in &edges {
        if tag.side == Side::Start && names.contains(&tag.name_key) {
            open.insert(&tag.number, tag);
        } else if let Some(start) = open.remove(&*tag.number) {
            starts.extend((start.note == tag.note).then_some(start));
        }
    }
    let mut ids = HashMap::new();
    for start in &starts {
        let id = doc.add_bookmark(Bookmark {
            part: map.part().to_string(),
            number: start.number.clone(),
            name: start.name.clone(),
            owner: owner(place, start)?,
        })?;
        ids.insert(start.number.as_str(), id);
    }
    let story = match place {
        MAIN => &mut doc.main,
        _ => headers::story_mut(doc, place)?,
    };
    for (i, at, tag) in edges {
        if let Some(id) = ids.get(&*tag.number) {
            let para = story.paras.get_mut(i)?;
            para.bookmarks.push(at, tag.side, *id).then_some(())?;
        }
    }
    Some(starts.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spellings_of_one_number_have_one_key() {
        let same = |all: &[&str], key: Option<&str>| {
            for said in all {
                assert_eq!(number_key(said).as_deref(), key, "{said}");
            }
        };
        same(&["4", "04", "+4", " 4 ", "+0004"], Some("4"));
        same(&["\t4", "4\n", "\r4", "\r\n +4\t"], Some("4"));
        same(&["0", "-0", "+00"], Some("0"));
        same(&["-4", "-04"], Some("-4"));
        // Far more than any program counts to, and not the same as less.
        same(&["4294967300"], Some("4294967300"));
        same(
            &["", "abc", "4x", "0x4", "4.0", "- 4", "+-4", "\u{664}"],
            None,
        );
        // Another kind of space, and one between the digits.
        same(
            &["\u{a0}4", "4\u{2003}", "\u{b}4", "4\n2", "4 2", "+ 4", " "],
            None,
        );
    }
}
