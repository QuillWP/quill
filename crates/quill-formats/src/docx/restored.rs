//! What a save did and Undo took back, with typing in the main text since: a
//! citation that it took out of the file is there again, or a link that it gave
//! another address goes where it went. The file as it was before that save is
//! made again in memory, and the typing is an edit of that. What the save did is
//! worked out from the two files, for each of the two in its own way. Nothing
//! here says that something is back because it looks like what went: the letters
//! have to be the very same.

use super::changes;
use super::cited;
use super::headers::{self, NOTES, Place};
use super::parts::{Parts, same_but, with_parts};
use super::patch::{is_plain, settled, settled_as};
use super::relink::only_relinked;
use super::source::{DocxSource, SourceMap};
use super::together::only_relinked_and_typed;
use super::toggle::letters;
use crate::zip::Archive;
use quill_core::props::CharProps;
use quill_core::{Document, Paragraph, Story};
use std::collections::HashMap;
use std::ops::Range;

/// The file before the last save, if `doc` is that with no more than typing in
/// its main text, and all the save did was to take one citation out of a
/// footnote, or to give one link another address, also with typing in another
/// paragraph. `source` is what the save made, and what is on disk.
pub(super) struct Restored<'a> {
    source: &'a DocxSource,
    map: &'a SourceMap,
    pub earlier: DocxSource,
    parts: Parts,
}

impl<'a> Restored<'a> {
    pub fn of(source: &'a DocxSource, doc: &Document, secs: u64) -> Option<Restored<'a>> {
        // Who took one out or typed among tracked changes is not worked out.
        if doc.props.track_changes || changes::has_any(doc) {
            return None;
        }
        let map = source.map().ok()?;
        if !source.history().has_revision() {
            return None;
        }
        let (parts, revision) = source.history().before_last(map.parts())?;
        let bytes = with_parts(source.bytes(), map, &parts, secs)?;
        let earlier = source.as_at(bytes, revision);
        let was = known(&earlier, &doc.fonts)?;
        let doc = settled(doc, &was.styles.numbering, earlier.lists());
        let newest = earlier.newest();
        let is_restored = are_the_very_same_beside(&was, &doc)
            && is_typing(&was.main.paras, &doc.main.paras, newest);
        // What the save did takes longer to work out, so it comes after that.
        let is_known = is_restored
            && (only_relinked(earlier.map().ok()?, map)
                || only_a_citation_went((&earlier, &was, &parts), (source, map)).is_some()
                || only_relinked_and_typed(&earlier, source, secs));
        is_known.then_some(Restored {
            source,
            map,
            earlier,
            parts,
        })
    }

    /// Whether `bytes`, which `earlier` with the typing came to be, is the
    /// file on disk with what the save did beside the main text taken back, and
    /// another main text.
    pub fn accounts_for(mut self, bytes: &[u8]) -> bool {
        let main = Archive::open(bytes).ok();
        let main = main.and_then(|zip| zip.read(self.map.part()).ok().flatten());
        let Some(main) = main.and_then(|main| String::from_utf8(main).ok()) else {
            return false;
        };
        self.parts.main = main;
        same_but(self.source.bytes(), bytes, self.map, &self.parts) == Some(true)
    }
}

/// None unless `source` is `earlier` without one citation of its footnotes, and
/// not a byte more went. `was` and `parts` are what that has.
fn only_a_citation_went(
    (earlier, was, parts): (&DocxSource, &Document, &Parts),
    (source, map): (&DocxSource, &SourceMap),
) -> Option<()> {
    let is = known(source, &was.fonts)?;
    let all_that_went = went(earlier, was, &is)?;
    let mut left = earlier_notes(earlier, parts)?.to_string();
    left.replace_range(all_that_went, "");
    let is_all = parts.main == map.xml() && left == earlier_notes(earlier, &map.parts())?;
    is_all.then_some(())
}

/// The document in `source` with the letters it had, all known.
pub(super) fn known(source: &DocxSource, fonts: &[String]) -> Option<Document> {
    let mut doc = settled_as(source, source.bytes(), fonts)?;
    source.identify_beside(&mut doc);
    let letters = source.letters(&doc.main.paras)?.paragraphs.iter();
    for (para, identity) in doc.main.paras.iter_mut().zip(letters) {
        para.identity = identity.clone();
    }
    Some(doc)
}

/// Where the one citation that `was` has and `is` does not stands in the
/// footnotes of `earlier`, if it can go from there as a whole.
fn went(earlier: &DocxSource, was: &Document, is: &Document) -> Option<Range<usize>> {
    let footnotes = earlier.turned_to(NOTES, earlier.bytes().to_vec());
    cited::only_one_gone(footnotes.map().ok()?, was, &is.notes.paras)
}

/// The footnotes in `parts`, some parts of `earlier` or of what a save made
/// of that.
fn earlier_notes<'p>(earlier: &DocxSource, parts: &'p Parts) -> Option<&'p str> {
    let name = earlier.map().ok()?.header(NOTES)?;
    parts.beside.get(name).map(String::as_str)
}

/// Whether `is` has the headers, footers and notes that `was` has and no
/// others, each the very same to the letter.
pub(super) fn are_the_very_same_beside(was: &Document, is: &Document) -> bool {
    let there: HashMap<Place, &Story> = headers::stories(was).collect();
    let mut all = headers::stories(is);
    let same = |(place, is): (Place, &Story)| {
        let was = there.get(&place);
        was.is_some_and(|was| are_the_very_same(&was.paras, &is.paras))
    };
    headers::stories(is).count() == there.len() && all.all(same)
}

fn are_the_very_same(was: &[Paragraph], is: &[Paragraph]) -> bool {
    let same = |(a, b): (&Paragraph, &Paragraph)| a == b && a.identity.is_same(&b.identity);
    was.len() == is.len() && was.iter().zip(is).all(same)
}

/// Whether `is` is `was` with no more than words typed or deleted: the same
/// paragraphs, and what stayed in them looks as it did. New letters are from
/// `newest` on. One before that is back from before `was`.
pub(super) fn is_typing(was: &[Paragraph], is: &[Paragraph], newest: u64) -> bool {
    let is_word = |c: char, look: &CharProps| is_plain(c) && look.object == 0;
    let in_one = |(was, is): (&Paragraph, &Paragraph)| {
        let same_paragraph = was.identity.fits(was.text.len())
            && is.identity.fits(is.text.len())
            && was.identity.mark() == is.identity.mark()
            && (was.mark, &was.pap, was.mark_chp) == (is.mark, &is.pap, is.mark_chp);
        let mut gone: HashMap<u64, (char, CharProps)> = with_characters(was).collect();
        same_paragraph
            && with_characters(is).all(|(id, (c, look))| match gone.remove(&id) {
                Some(before) => before == (c, look),
                None => id >= newest && is_word(c, &look),
            })
            && gone.values().all(|(c, look)| is_word(*c, look))
    };
    was.len() == is.len() && was.iter().zip(is).all(in_one)
}

/// Each letter of `para` by its number, with its look.
fn with_characters(para: &Paragraph) -> impl Iterator<Item = (u64, (char, CharProps))> {
    let letters = para.text.chars().zip(letters(para));
    letters.map(|(c, (_, id, look))| (id, (c, look)))
}
