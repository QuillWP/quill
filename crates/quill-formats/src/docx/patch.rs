//! Puts edits of the text into the .docx a document was opened from, leaving
//! every other byte of its parts alone, or says why an edit is more than that.
//!
//! What changed is not taken from the undo history, which records only
//! edits made through it. The letters say which text is which (see `align`),
//! and nothing more is taken on trust: the document is compared whole with the file read
//! again, and the finished package is read back and compared with the
//! document. A change that neither writes is a refusal, never a silent loss.

use super::align::{self, Known, are_as_they_were, is_as_it_was};
use super::bookmarks::Followed;
use super::cells::are_as_many;
use super::changes;
use super::cited;
use super::fields::{blanks, filled, held_open, keeps_locked};
use super::headers::{self, MAIN, NOTES, Place, parts_of};
use super::history;
use super::namespaces::is_strict;
use super::new_lists;
use super::new_styles;
use super::numbers::{self, Numbers};
use super::paragraph_format::{Change, Rest};
use super::parts::{Parts, same_but, with_parts};
use super::relink::relinked;
use super::restored::Restored;
use super::source::{DocxSource, SourceMap, Unmapped};
use super::together::relinked_and_typed;
use super::toggle;
use super::track_setting;
use super::weave::{Block, Weaver, with_properties};
use super::word_settings::{self, settled_paragraph};
use crate::zip::{self, Archive};
use quill_core::notes::note_ids;
use quill_core::numbering::Numbering;
use quill_core::para::{Mark, chars};
use quill_core::props::{CharProps, ParaProps};
use quill_core::story::Story;
use quill_core::{Document, Paragraph, StoryId};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// Why an edited document cannot be written into its source. Paragraphs are
/// numbered from 0 in the main text, or in the header or footer they are in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uncovered {
    /// Nothing in this file can be changed in place.
    File(Unmapped),
    /// Paragraphs were added, removed, split or joined in a way that has no
    /// place in the file.
    Paragraphs,
    /// A paragraph changed whose text has no place of its own in the file.
    Text(usize, Unmapped),
    /// All the text of a field of a form was replaced, in or near this
    /// paragraph. The field would go, and the new text would not be in it.
    Field(usize),
    /// A paragraph's formatting changed, or that of some of its text.
    Formatting(usize),
    /// Text was added that the format writes as more than characters.
    Characters(usize),
    /// Something other than the main text changed.
    Other(&'static str),
    /// More than one edit gives this text, and the file would differ in what
    /// does not show, such as which of two equal words is in a bookmark.
    Unclear(usize),
    /// The result did not read back as the document.
    NotReproduced,
}

/// Bytes of the main part to replace, and with what.
pub(super) type Splice = (Range<usize>, String);

/// The package of `source` with the edits of `doc`, which was opened from
/// it. The source itself when nothing it holds has changed. New archive
/// entries are dated `secs` (Unix time).
pub fn patched<'a>(
    source: &'a DocxSource,
    doc: &Document,
    secs: u64,
) -> Result<Cow<'a, [u8]>, Uncovered> {
    let done = with_edits(source, doc, secs);
    let restored = || with_restored(source, doc, secs).map(Cow::Owned);
    match done {
        // Undo may have brought one back that the last save took out.
        Err(refused @ Uncovered::Other("citations")) => restored().ok_or(refused),
        // A link may go somewhere else, or where it went before the last save.
        Err(refused @ Uncovered::Formatting(_)) => relinked(source, doc, secs)
            .map(Cow::Owned)
            .or_else(restored)
            // Or there is typing in another paragraph too.
            .or_else(|| relinked_and_typed(source, doc, secs).map(Cow::Owned))
            .ok_or(refused),
        // What the last save added for a link that is as it was before is of
        // no use now, and goes too. If it has gone, this is the file that Undo
        // went back to, to the byte.
        Ok(Cow::Owned(bytes))
            if source.history().has_revision() && has_same_links(source, &bytes) =>
        {
            Ok(restored().unwrap_or(Cow::Owned(bytes)))
        }
        _ => done,
    }
}

/// Whether the main part has the same relationships in `bytes`, which a save
/// made of `source`.
fn has_same_links(source: &DocxSource, bytes: &[u8]) -> bool {
    let links = source.map().ok().and_then(|map| {
        let name = &map.package().links_of_main()?.name;
        Some((name, map.beside().get(name)?))
    });
    links.is_some_and(|(name, was)| {
        let is = Archive::open(bytes).ok();
        let is = is.and_then(|zip| zip.read(name).ok().flatten());
        is.is_some_and(|is| is == was.as_bytes())
    })
}

/// The package of `source` with the edits of `doc`, if those are typing in what
/// there was before the last save, which Undo went back to (`Restored`).
fn with_restored(source: &DocxSource, doc: &Document, secs: u64) -> Option<Vec<u8>> {
    let restored = Restored::of(source, doc, secs)?;
    let bytes = with_edits(&restored.earlier, doc, secs).ok()?.into_owned();
    restored.accounts_for(&bytes).then_some(bytes)
}

/// The same, with only `source` itself and what saves noted of its text to
/// go by.
pub(super) fn with_edits<'a>(
    source: &'a DocxSource,
    doc: &Document,
    secs: u64,
) -> Result<Cow<'a, [u8]>, Uncovered> {
    let opened = opened_as(source, source.bytes(), &doc.fonts);
    let opened = opened.ok_or(Uncovered::File(Unmapped::Damaged))?;
    let mut baseline = settled(&opened, &opened.styles.numbering, &all_of(&opened));
    // The lists of the file stay in it, also those that nothing uses now, and
    // any others come after them.
    let file = std::mem::take(&mut baseline.styles.numbering);
    let state = history::state(doc);
    let is = doc;
    let doc = settled(doc, &file, source.lists());
    baseline.styles.numbering = doc.styles.numbering.clone();
    source.identify_beside(&mut baseline);
    // The main text first, and then each header and footer.
    let mut next = doc.clone();
    next.take_headers_of(&baseline);
    if next.notes != baseline.notes {
        // The text of a note can change, but not which there are.
        if note_ids(&is.main.paras) != note_ids(&opened.main.paras) {
            return Err(Uncovered::Other("footnotes"));
        }
    }
    next.notes.clone_from(&baseline.notes);
    // Those are looked at below, once it is known which letters are which.
    next.citations.clone_from(&baseline.citations);
    let is_tracking = opened.props.track_changes;
    let keeps_tracking = std::mem::replace(&mut next.props.track_changes, is_tracking);
    if let Some(part) = baseline.saved_difference(&next) {
        return Err(Uncovered::Other(part));
    }
    next.props.track_changes = keeps_tracking;
    let keeps_tracking = keeps_tracking == is_tracking;
    next.citations.extend(doc.citations.clone());
    next.forget_unused_citations();
    let has_same_beside = is_same(&next, &doc) && are_beside_as_they_were(source, &baseline, &doc);
    let known = align::settle(source, &mut baseline.main.paras, &mut next.main.paras);
    let (old, new) = (&baseline.main.paras, &next.main.paras);
    let mut both = old.iter().zip(new);
    let has_same_text =
        old.len() == new.len() && both.all(|(old, new)| is_as_it_was(old, new, source.newest()));
    if has_same_text && has_same_beside && keeps_tracking {
        return Ok(Cow::Borrowed(source.bytes()));
    }
    let map = source.map().map_err(Uncovered::File)?;
    let has_changes = changes::has_any(&opened) || changes::has_any(is);
    if known.is_some() {
        // Undo back to an earlier save, or to the file as opened.
        let written = |parts: Parts| written((source, map), &parts, &doc, secs);
        let before = source.history().parts(state, map.parts());
        if let Some(bytes) = before.take(MOST_STATES).filter_map(written).next() {
            return Ok(Cow::Owned(bytes));
        }
    }
    let (main, notes) = (&next.main.paras, &doc.notes.paras);
    // Who took one out among tracked changes is not worked out.
    let is_plain = keeps_tracking && !has_changes;
    if !cited::are_the_same_or_gone(source, &baseline, (main, notes), is_plain) {
        return Err(Uncovered::Other("citations"));
    }
    if !is_plain {
        are_apart_from_comments(source, map, (old, new))?;
        return with_changes(source, (&opened, is, &doc), secs).map(Cow::Owned);
    }
    let more = with_more(source, map, (&file, &baseline, &doc), secs)?;
    let source = more.as_ref().unwrap_or(source);
    if more.is_some() {
        // It can have headers that were not there.
        let more = settled_as(source, source.bytes(), &doc.fonts);
        baseline = more.ok_or(Uncovered::NotReproduced)?;
        source.identify_beside(&mut baseline);
        next.take_headers_of(&baseline);
        next.notes.clone_from(&baseline.notes);
    }
    let mut bytes = Cow::Borrowed(source.bytes());
    if !has_same_text {
        bytes = Cow::Owned(with_text(source, (&baseline, next.clone()), secs)?);
    }
    with_headers(source, bytes, (&baseline, next, &doc), secs).map(Cow::Owned)
}

/// Refuses an edit of a paragraph that has a comment and tracked changes, before
/// or after it: whose words are in the comment then is not worked out.
fn are_apart_from_comments(
    source: &DocxSource,
    map: &SourceMap,
    (old, new): (&[Paragraph], &[Paragraph]),
) -> Result<(), Uncovered> {
    let has_comment = |i: &usize| {
        let span = map.paragraphs().get(*i).and_then(|span| span.as_ref().ok());
        span.is_some_and(|span| span.pieces.iter().any(|piece| piece.is_comment))
    };
    let is_tracked = |para: &Paragraph| {
        para.mark_chp.rev != 0 || para.run_bounds().any(|(_, _, look)| look.rev != 0)
    };
    for block in align::blocks(source, old, new) {
        let mut both = old[block.old.clone()].iter().chain(&new[block.new]);
        if let Some(i) = block.old.clone().find(has_comment)
            && both.any(is_tracked)
        {
            return Err(Uncovered::Text(i, Unmapped::Tracked));
        }
    }
    Ok(())
}

/// The package of `source` with the edits of `is`, some of which are tracked:
/// first the words and looks, and then who changed what. `opened` is what the
/// file has, and `doc` is what `is` is in it.
fn with_changes(
    source: &DocxSource,
    (opened, is, doc): (&Document, &Document, &Document),
    secs: u64,
) -> Result<Vec<u8>, Uncovered> {
    let mut plain = is.clone();
    changes::leave_out(&mut plain);
    plain.props.track_changes = opened.props.track_changes;
    let mut bytes = with_edits(&source.without_changes(), &plain, secs)?.into_owned();
    let now = source.turned_to(MAIN, bytes);
    let places = places_to_mark(source, &now, doc)?;
    // Bookmarks and the like are numbered with the changes.
    let package = now.map().map_err(Uncovered::File)?.package();
    let ids = Numbers::in_texts(now.bytes(), package, |_, name| name == "id");
    let mut ids = ids.ok_or(Uncovered::NotReproduced)?;
    let main = marked(source, (&now, &mut ids), doc, secs)?;
    bytes = main.unwrap_or_else(|| now.into_bytes());
    for place in places {
        let now = source.turned_to(place, bytes);
        let marked = marked(source, (&now, &mut ids), doc, secs)?;
        bytes = marked.unwrap_or_else(|| now.into_bytes());
    }
    let back = settled_as(source, &bytes, &doc.fonts).ok_or(Uncovered::NotReproduced)?;
    if is_same_in_file(back.clone(), doc) {
        return Ok(bytes);
    }
    Err(match back.saved_difference(doc) {
        Some(part) if back.main == doc.main => Uncovered::Other(part),
        _ => Uncovered::NotReproduced,
    })
}

/// The headers and footers of `now`, which has the words and looks of `doc`,
/// that may have to change to have its tracked changes too. Each takes some
/// readings of the whole file, and a long one can have hundreds, so those
/// that `source` has the same part for, with the same in it, are left out.
fn places_to_mark(
    source: &DocxSource,
    now: &DocxSource,
    doc: &Document,
) -> Result<Vec<Place>, Uncovered> {
    let refused = Uncovered::NotReproduced;
    let map = now.map().map_err(Uncovered::File)?;
    let there = settled_as(now, now.bytes(), &doc.fonts).ok_or(refused)?;
    let there: HashMap<Place, &Story> = headers::stories(&there).collect();
    let open = |bytes| Archive::open(bytes).map_err(|_| refused);
    let (old, new) = (open(source.bytes())?, open(now.bytes())?);
    let is_done = |place: Place, story: &Story| {
        // One without a part is as the section before has it.
        map.header(place).is_none_or(|part| {
            let read = |zip: &Archive| zip.read(part).ok().flatten();
            let has = match place.1 {
                StoryId::Notes => there.get(&NOTES),
                _ => there.get(&place),
            };
            has == Some(&story) && read(&old) == read(&new)
        })
    };
    let places = headers::stories(doc)
        .flat_map(|(place, story)| parts_of(place).map(move |part| (part, story)));
    let places = places.filter(|(place, story)| !is_done(*place, story));
    Ok(places.map(|(place, _)| place).collect())
}

/// The package of `now`, which has the words and looks of `doc`, with the
/// tracked changes in the text that it is turned to. None if it has them.
/// `source` is the file before the save, and new changes are numbered from
/// `ids`.
fn marked(
    source: &DocxSource,
    (now, ids): (&DocxSource, &mut Numbers),
    doc: &Document,
    secs: u64,
) -> Result<Option<Vec<u8>>, Uncovered> {
    let place = now.place();
    let map = match now.map() {
        Ok(map) => map,
        // The section has none of its own.
        Err(_) if place != MAIN => return Ok(None),
        Err(why) => return Err(Uncovered::File(why)),
    };
    let refused = Uncovered::NotReproduced;
    let mut is = headers::turned_to(doc.clone(), place).ok_or(refused)?;
    let was = settled_as(now, now.bytes(), &doc.fonts).ok_or(refused)?;
    if place.1 == StoryId::Notes {
        // The other notes are in another part.
        let (was, all) = (&was.main.paras, &is.main.paras);
        is.main.paras = headers::with_notes_at((map, place), was, all).ok_or(refused)?;
    }
    let source = source.turned_to(place, source.bytes().to_vec());
    let mut old = settled_as(&source, source.bytes(), &doc.fonts);
    let (mut before, mut same) = (changes::Before::default(), HashSet::new());
    if let (Ok(map), Some(old)) = (source.map(), &mut old) {
        // The letters that stayed have the same numbers in both.
        align::settle(&source, &mut old.main.paras, &mut is.main.paras);
        before = changes::Before::of(map, &old.main.paras, &is.main.paras);
        same.extend(map.spellings().flatten());
    }
    let marker = changes::Marker {
        map,
        now: &was.main.paras,
        doc: &is,
        before: &before,
        same: &same,
    };
    let mut parts = map.parts();
    let main = marker.marked(ids)?;
    let main = numbers::apart(map.xml(), main, || Some(ids));
    parts.main = main.ok_or(refused)?;
    let tracks = is.props.track_changes;
    if place == MAIN && tracks != was.props.track_changes {
        let tracked = track_setting::track(&mut parts, map, tracks);
        tracked.ok_or(Uncovered::Other("document settings"))?;
    }
    if parts == map.parts() {
        return Ok(None);
    }
    let bytes = with_parts(now.bytes(), map, &parts, secs);
    bytes.ok_or(refused).map(Some)
}

/// `source` with the styles, the lists and the parts for headers and footers
/// that `doc` needs and it does not have; `was` is what it has, and `file` the
/// lists. None if it has all.
fn with_more(
    source: &DocxSource,
    map: &SourceMap,
    (file, was, doc): (&Numbering, &Document, &Document),
    secs: u64,
) -> Result<Option<DocxSource>, Uncovered> {
    let mut parts = map.parts();
    let added = headers::add(&mut parts, map, doc)?;
    let is_there =
        |place| parts_of(place).any(|part| map.header(part).is_some()) || added.contains(&place);
    // A note that did not change needs no style that the file does not have.
    let changed = changed_notes(was, doc);
    let headers = headers::stories(doc).filter(|(place, _)| is_there(*place));
    let text = headers.map(|(place, story)| if place == NOTES { &changed } else { story });
    let text: Vec<&Story> = text.chain([&doc.main]).collect();
    new_styles::add(&mut parts, map, doc, &text)?;
    new_lists::add(&mut parts, (source.bytes(), map), file, doc)?;
    if parts == map.parts() {
        return Ok(None);
    }
    let bytes = with_parts(source.bytes(), map, &parts, secs);
    let bytes = bytes.ok_or(Uncovered::NotReproduced)?;
    Ok(Some(source.with_more_parts(bytes)))
}

/// The paragraphs of the notes of `doc` that are not in `was`.
fn changed_notes(was: &Document, doc: &Document) -> Story {
    let there = was.notes.paras.iter();
    let there: HashMap<u64, &Paragraph> = there.map(|para| (para.identity.mark(), para)).collect();
    let is_there = |para: &&Paragraph| there.get(&para.identity.mark()) == Some(para);
    let paras = doc.notes.paras.iter().filter(|para| !is_there(para));
    Story {
        paras: paras.cloned().collect(),
    }
}

/// The package of `source` with the text that it is turned to as in `doc`,
/// which has all else as the file does. `old` is what the file has.
fn with_text(
    source: &DocxSource,
    (old, mut doc): (&Document, Document),
    secs: u64,
) -> Result<Vec<u8>, Uncovered> {
    let mut old = old.main.paras.clone();
    let known = align::settle(source, &mut old, &mut doc.main.paras);
    if !are_as_many(&old, &doc.main.paras) {
        return Err(Uncovered::Paragraphs);
    }
    let edit = Edit {
        source,
        map: source.map().map_err(Uncovered::File)?,
        old: &old,
        doc: &doc,
        secs,
        places: Vec::new(),
    };
    let main = edit.main_part(known.as_ref())?;
    let numbers = || Numbers::in_texts(source.bytes(), edit.map.package(), |_, name| name == "id");
    let main = numbers::apart(edit.map.xml(), main, numbers).ok_or(Uncovered::NotReproduced)?;
    let bytes = edit.written(&edit.with_main(&main));
    bytes.ok_or(Uncovered::NotReproduced)
}

/// `bytes`, which are `source` with the main text of `doc`, with each header
/// and footer as there too. `next` is what they have now, and `was` what
/// `source` has.
fn with_headers(
    source: &DocxSource,
    bytes: Cow<[u8]>,
    (was, mut next, doc): (&Document, Document, &Document),
    secs: u64,
) -> Result<Vec<u8>, Uncovered> {
    let refused = Uncovered::Other("headers and footers");
    let mut bytes = bytes.into_owned();
    if is_same(&next, doc) && are_beside_as_they_were(source, was, doc) {
        return Ok(bytes);
    }
    let map = source.map().map_err(Uncovered::File)?;
    let sets = doc.header_sets();
    let was = headers::stories(was).collect::<HashMap<_, _>>();
    for (place, story) in headers::stories(doc) {
        // One without a part is as the section before has it.
        let is_there = was.get(&place);
        let newest = source.newest_at(place);
        let is_there =
            is_there.is_some_and(|was| are_as_they_were(&was.paras, &story.paras, newest));
        if is_there || place != NOTES && map.header(place).is_none() {
            continue;
        }
        // The sections after it that name no other show it too.
        let sections = if place == NOTES { &[][..] } else { &sets[..] };
        for (k, set) in sections.iter().enumerate().skip(place.0) {
            let place_there = (k, place.1);
            if k > place.0 && map.header(place_there).is_some() {
                break;
            }
            if set.0 == k {
                *headers::story_mut(&mut next, place_there).ok_or(refused)? = story.clone();
            }
        }
        for place in parts_of(place) {
            let source = if place.1 == StoryId::Notes {
                let (was, is) = (&next.notes.paras, &story.paras);
                let notes = headers::with_notes_at((map, place), was, is);
                let notes = notes.ok_or(Uncovered::Other("footnotes"))?;
                if are_as_they_were(was, &notes, newest) {
                    continue;
                }
                let was = std::mem::replace(&mut next.notes, Story { paras: notes });
                next.forget_unused_citations();
                source.turned_to_notes(place, bytes, &was)
            } else {
                source.turned_to(place, bytes)
            };
            let old = settled_as(&source, source.bytes(), &doc.fonts).ok_or(refused)?;
            let new = headers::turned_to(next.clone(), place).ok_or(refused)?;
            bytes = with_text(&source, (&old, new), secs)?;
        }
    }
    if next.notes != doc.notes {
        return Err(Uncovered::Other("footnotes"));
    }
    is_same(&next, doc).then_some(bytes).ok_or(refused)
}

/// The document in `bytes` as Open has it, turned as `source` is and with its
/// fonts numbered as in `fonts`.
fn opened_as(source: &DocxSource, bytes: &[u8], fonts: &[String]) -> Option<Document> {
    let mut doc = source.read(bytes)?;
    doc.number_fonts_as(fonts);
    cited::number_by_content(&mut doc);
    headers::turned_to(doc, source.place())
}

/// The same as a save sees it.
pub(super) fn settled_as(source: &DocxSource, bytes: &[u8], fonts: &[String]) -> Option<Document> {
    let mut doc = source.read(bytes)?;
    doc.number_fonts_as(fonts);
    let doc = settled(&doc, &doc.styles.numbering, &all_of(&doc));
    headers::turned_to(doc, source.place())
}

/// Each list of `doc`, as one of the file that `doc` was read from.
fn all_of(doc: &Document) -> Vec<Option<u32>> {
    let lists = 0..doc.styles.numbering.lists.len() as u32;
    lists.map(Some).collect()
}

/// `doc` as a save sees it, without the settings that Quill keeps for Word and
/// that a change of the look of text or a paragraph has since left behind. Its
/// lists are numbered as a file with those of `file` has them, by `known`.
pub(super) fn settled(doc: &Document, file: &Numbering, known: &[Option<u32>]) -> Document {
    let mut doc = doc.compact_in_file(file, known);
    doc.props.template = false;
    // All that it takes to say what a look is.
    let mut fonts = Document::new();
    fonts.fonts.clone_from(&doc.fonts);
    doc.each_paragraph_mut(&mut |para| settle(para, &fonts));
    cited::number_by_content(&mut doc);
    doc
}

/// The same for one paragraph of a document with these `fonts`.
fn settle(para: &mut Paragraph, fonts: &Document) {
    if para.mark == Mark::RowEnd {
        // A file has no format for that: it takes after the last cell.
        let level = para.pap.level();
        para.pap = ParaProps::default();
        para.pap.set_level(level);
        para.mark_chp = CharProps::default();
    }
    let settle = |look: &mut CharProps| look.word = word_settings::settled(fonts, look);
    let len = para.text.len();
    let kept =
        |look: &CharProps| look.word == 0 || word_settings::settled(fonts, look) == look.word;
    if !para.runs.iter().all(|run| kept(&run.chp)) {
        para.format_range(0, len, &mut { settle });
    }
    settle(&mut para.mark_chp);
    let format = &mut para.pap;
    format.before_is_auto = format.auto_before();
    format.after_is_auto = format.auto_after();
    if format.word != 0 {
        format.word = settled_paragraph(format);
    }
}

/// How many earlier states with the same text to try. The file can have said
/// that in other ways, and each is read whole.
const MOST_STATES: usize = 4;

/// A document to write into its source.
struct Edit<'a> {
    source: &'a DocxSource,
    map: &'a SourceMap,
    /// The text of the source that changes, and the document as it is now.
    old: &'a [Paragraph],
    doc: &'a Document,
    secs: u64,
    /// Where the source has places made for new text.
    places: Vec<usize>,
}

/// The kinds of style that are put into the main part before other looks.
#[derive(Clone, Copy)]
enum Step {
    Paragraphs,
    Characters,
}

/// A source on the way to the document, with some of the changes made.
struct Stage {
    source: DocxSource,
    old: Vec<Paragraph>,
    doc: Document,
    known: Known,
}

impl Stage {
    fn edit(&self, secs: u64, places: Vec<usize>) -> Option<Edit<'_>> {
        Some(Edit {
            source: &self.source,
            map: self.source.map().ok()?,
            old: &self.old,
            doc: &self.doc,
            secs,
            places,
        })
    }
}

impl Edit<'_> {
    /// The package with `parts`, if that is the document.
    fn written(&self, parts: &Parts) -> Option<Vec<u8>> {
        written((self.source, self.map), parts, self.doc, self.secs)
    }

    /// Whether the package with `xml` as its main part is the document.
    fn is_written_by(&self, xml: &str) -> bool {
        self.written(&self.with_main(xml))
            .is_some_and(|bytes| self.has_bookmarks_in_place(bytes))
    }

    /// Whether the bookmarks that the document says the edges of are where it
    /// has them in `bytes`, which are this file with another text.
    fn has_bookmarks_in_place(&self, bytes: Vec<u8>) -> bool {
        Followed::of(self.map, self.old, self.doc).is_none_or(|followed| {
            let written = self.source.with(bytes);
            written.map().is_ok_and(|map| followed.are_in(map))
        })
    }

    fn with_main(&self, xml: &str) -> Parts {
        Parts {
            main: xml.to_string(),
            beside: self.map.beside().clone(),
        }
    }

    /// The main part with the edits in it.
    fn main_part(&self, known: Option<&Known>) -> Result<String, Uncovered> {
        let (old, new) = (self.old, &self.doc.main.paras[..]);
        let blocks = align::blocks(self.source, old, new);
        if let Some(known) = known {
            if let Some(xml) = self.with_fields() {
                return Ok(xml);
            }
            return self.in_one(&blocks, known).or_else(|why| {
                // The words and paragraphs first, and then how they look.
                let next = self.unformatted(known).ok_or(why)?;
                let edit = next.edit(self.secs, Vec::new()).ok_or(why)?;
                let blocks = align::blocks(edit.source, edit.old, &edit.doc.main.paras);
                edit.in_one(&blocks, &next.known).map_err(|_| why)
            });
        }
        let xml = self.with_blocks(&blocks, None)?;
        let later = align::later_blocks(self.source, old, new);
        if later != blocks {
            align::are_alike(self.map, (old, new), &blocks, &later)?;
            if self.with_blocks(&later, None).as_ref() != Ok(&xml) {
                return Err(Uncovered::Unclear(blocks[0].new.start));
            }
        }
        Ok(xml)
    }

    /// The main part when the fields of a form have other text: that comes first,
    /// and then the text around them. None if there are no such fields, or if it
    /// cannot be done so.
    fn with_fields(&self) -> Option<String> {
        if !keeps_locked(self.source, self.old, self.doc) {
            return None;
        }
        let around = |doc: &Document| {
            let edit = Edit {
                doc,
                places: Vec::new(),
                ..*self
            };
            let next = filled((self.source, self.old), doc, &HashMap::new(), self.secs)?;
            let next = edit.stage_of(next)?;
            let edit = next.edit(self.secs, Vec::new())?;
            edit.main_part(Some(&next.known)).ok()
        };
        let is_right = |xml: &String| self.is_written_by(xml);
        around(self.doc).filter(is_right).or_else(|| {
            // Text beside a field with nothing in it could be on either side.
            let held = held_open(self.doc)?;
            let source = self.source.with(self.package(&around(&held)?)?);
            source.note_letters(&held);
            let there = settled_as(&source, source.bytes(), &held.fonts)?;
            let mut paras = there.main.paras;
            align::settle(&source, &mut paras, &mut held.main.paras.clone())?;
            // Those with nothing in them before are as they were.
            let blanks = blanks(self.source, self.old)?;
            let source = filled((&source, &paras), self.doc, &blanks, self.secs)?;
            Some(source.map().ok()?.xml().to_string()).filter(is_right)
        })
    }

    fn in_one(&self, blocks: &[Block], known: &Known) -> Result<String, Uncovered> {
        let looks = self.with_looks(blocks, &[Step::Paragraphs, Step::Characters]);
        looks.map_or_else(|| self.with_blocks(blocks, Some(known)), Ok)
    }

    /// The file with the words and paragraphs of the document, that look as
    /// what they come from did. None if that is the document.
    fn unformatted(&self, known: &Known) -> Option<Stage> {
        let mut doc = self.doc.clone();
        doc.main.paras = as_they_looked(self.old, &self.doc.main.paras);
        if doc.main == self.doc.main {
            return None;
        }
        let edit = Edit {
            doc: &doc,
            places: Vec::new(),
            ..*self
        };
        let blocks = align::blocks(self.source, self.old, &doc.main.paras);
        let xml = edit.with_blocks(&blocks, Some(known)).ok()?;
        let source = self.source.with(self.package(&xml)?);
        source.note_letters(&doc);
        self.stage_of(source)
    }

    /// The main part when text or a paragraph looks other than it did,
    /// besides what else changed: that is an edit of the file with it so. Its
    /// styles come first, by each of `steps`, as the rest depends on them.
    fn with_looks(&self, blocks: &[Block], steps: &[Step]) -> Option<String> {
        if let [step, rest @ ..] = steps {
            let xml = match step {
                Step::Paragraphs => self.in_styles(blocks),
                Step::Characters => self.in_character_styles(blocks),
            };
            let Some(xml) = xml else {
                return self.with_looks(blocks, rest);
            };
            let next = self.stage(&xml)?;
            let edit = next.edit(self.secs, Vec::new())?;
            let blocks = align::blocks(edit.source, edit.old, &edit.doc.main.paras);
            let looks = edit.with_looks(&blocks, rest);
            return looks.or_else(|| edit.with_blocks(&blocks, Some(&next.known)).ok());
        }
        let new = &self.doc.main.paras[..];
        let read = |xml: &str| opened_as(self.source, &self.package(xml)?, &self.doc.fonts);
        let toggled = toggle::toggled(self.map, (self.old, new), blocks, self.around()?, read)?;
        let next = self.stage(&toggled.xml)?;
        let edit = next.edit(self.secs, toggled.places)?;
        let blocks = align::blocks(edit.source, edit.old, &edit.doc.main.paras);
        edit.with_blocks(&blocks, Some(&next.known)).ok()
    }

    fn package(&self, xml: &str) -> Option<Vec<u8>> {
        with_parts(
            self.source.bytes(),
            self.map,
            &self.with_main(xml),
            self.secs,
        )
    }

    fn around(&self) -> Option<toggle::Around<'_>> {
        Some(toggle::Around {
            doc: self.doc,
            styles: &self.map.names().characters,
            has_fills: parts_have(self.source.bytes(), &[":textFill"])?,
        })
    }

    /// The file with `xml` as its main part, which has the same text.
    fn stage(&self, xml: &str) -> Option<Stage> {
        self.stage_of(self.source.restyled(self.package(xml)?))
    }

    fn stage_of(&self, source: DocxSource) -> Option<Stage> {
        let mut doc = self.doc.clone();
        let old = settled_as(&source, source.bytes(), &doc.fonts)?;
        let mut old = old.main.paras;
        let known = align::settle(&source, &mut old, &mut doc.main.paras)?;
        Some(Stage {
            source,
            old,
            doc,
            known,
        })
    }

    /// The main part with the paragraphs that stayed in the styles they have
    /// now. None if that is so already.
    fn in_styles(&self, blocks: &[Block]) -> Option<String> {
        let mut splices = Vec::new();
        // Looked up once, as it searches the whole file.
        let rest = self.rest()?;
        for block in blocks {
            let new = &self.doc.main.paras[block.new.clone()];
            let marks = new.iter().filter(|para| para.identity.mark() != 0);
            let by_mark: HashMap<u64, &Paragraph> =
                marks.map(|para| (para.identity.mark(), para)).collect();
            for i in block.old.clone() {
                let was = &self.old[i];
                let is = by_mark.get(&was.identity.mark());
                let Some(is) = is.filter(|is| is.pap.style != was.pap.style) else {
                    continue;
                };
                let Ok(span) = &self.map.paragraphs()[i] else {
                    continue;
                };
                let xml = self.map.xml();
                let prefix = self.map.prefix(i)?;
                let unders = self.map.unders();
                let change = Change {
                    was: &was.pap,
                    is: &is.pap,
                    base: &unders.base(self.doc, is.pap.style, self.map.under(i)).0,
                    doc: self.doc,
                    rest,
                };
                let given = span.props.clone().map_or("", |at| &xml[at]);
                let props = change.written(prefix, given)?;
                splices.push(with_properties(xml, span, &props, prefix));
            }
        }
        (!splices.is_empty()).then(|| spliced_in(self.map, splices))?
    }

    /// The same for the character styles of text.
    fn in_character_styles(&self, blocks: &[Block]) -> Option<String> {
        let new = &self.doc.main.paras[..];
        toggle::restyled(self.map, (self.old, new), blocks, self.around()?)
    }

    fn rest(&self) -> Option<Rest<'_>> {
        Some(Rest {
            has_units: parts_have(self.source.bytes(), &["Chars=", "Lines="])?,
            is_strict: is_strict(self.map.xml()),
            names: self.map.names(),
        })
    }

    /// The main part when Undo brought letters back that a save took out, and there
    /// were more edits since. The file does not say where those letters were, but
    /// the paragraphs from before that save do, so the edits are made in those: that is
    /// what a save between Undo and the edits gives. None if there is no such paragraph
    /// with all that came back to one, or if there are other bookmarks in it now.
    fn over_earlier(&self, blocks: &[Block], known: &Known) -> Option<String> {
        let new = &self.doc.main.paras[..];
        let (mut splices, mut back, mut newest) = (Vec::new(), Vec::new(), known.newest);
        for block in blocks {
            let Some(pairs) = pairs(block) else {
                // Which of those is which is not worked out for what came back.
                let (old, new) = (&self.old[block.old.clone()], &new[block.new.clone()]);
                if align::has_returned(old, new, known) {
                    return None;
                }
                continue;
            };
            for pair in pairs {
                let (i, n) = (pair.old.start, pair.new.start);
                let now = &new[n].identity;
                if align::says_where(&self.old[i].identity, known.newest, now) {
                    continue;
                }
                let was = self.source.history().paragraph_for(i, now)?;
                splices.push((self.map.element(i)?.clone(), was.xml.to_string()));
                back.push((i, was.identity.clone()));
                newest = newest.min(was.newest);
            }
        }
        if back.is_empty() {
            return None;
        }
        let bytes = self.package(&spliced_in(self.map, splices)?)?;
        let back = (&back[..], newest);
        let source = self
            .source
            .with_paragraphs_back(bytes, back, &self.doc.fonts)?;
        let edges = |map: &SourceMap, i: usize| -> Option<Vec<String>> {
            let span = map.paragraphs().get(i)?.as_ref().ok()?;
            let edges = span
                .edges
                .iter()
                .map(|edge| map.xml()[edge.clone()].to_string());
            Some(edges.collect())
        };
        let there = source.map().ok()?;
        let is_same = |(i, _): &(usize, _)| {
            let now = edges(self.map, *i);
            now.is_some() && now == edges(there, *i)
        };
        if !back.0.iter().all(is_same) {
            return None;
        }
        let stage = self.stage_of(source)?;
        let edit = stage.edit(self.secs, Vec::new())?;
        // That has no history, so this is not done again for it.
        let xml = edit.main_part(Some(&stage.known)).ok()?;
        self.is_written_by(&xml).then_some(xml)
    }

    fn with_blocks(&self, blocks: &[Block], known: Option<&Known>) -> Result<String, Uncovered> {
        self.with_blocks_here(blocks, known).or_else(|why| {
            let known = known.filter(|_| matches!(why, Uncovered::Unclear(_)));
            let over = known.and_then(|known| self.over_earlier(blocks, known));
            over.ok_or(why)
        })
    }

    /// The same with only the file itself to say where the text goes, or a paragraph
    /// that is just as it was.
    fn with_blocks_here(
        &self,
        blocks: &[Block],
        known: Option<&Known>,
    ) -> Result<String, Uncovered> {
        let (old, new) = (self.old, &self.doc.main.paras[..]);
        let looks = empty_looks(self.source, self.map, blocks, &self.doc.fonts)?;
        let mut weaver = Weaver::new(self.map, old, self.doc, looks);
        weaver.places = &self.places;
        let followed = known.and_then(|_| Followed::of(self.map, old, self.doc));
        weaver.followed = followed.as_ref();
        weaver.rest = self.rest().ok_or(Uncovered::NotReproduced)?;
        let check = |blocks: &[Block]| match known {
            Some(known) => {
                align::check_letters(self.map, known, (old, new), (blocks, followed.as_ref()))
            }
            None => Ok(()),
        };
        if known.is_some() {
            // Undo past a save gives a paragraph the letters it had before.
            // The file cannot tell which of them were in a bookmark the save
            // left empty, so it is put back as it was spelled then.
            if let Some(splices) = with_earlier(self.source, new, blocks, &weaver)
                && let Some(xml) = spliced_in(self.map, splices)
                && self.is_written_by(&xml)
            {
                return Ok(xml);
            }
            check(blocks)?;
        }
        let all = |weaver: &Weaver| {
            let mut splices = Vec::new();
            for block in blocks {
                splices.extend(woven(block, (self.source, old, new), weaver, &check)?);
            }
            let xml = spliced_in(self.map, splices).ok_or(Uncovered::NotReproduced)?;
            let same = self.is_written_by(&xml);
            same.then_some(xml).ok_or(Uncovered::NotReproduced)
        };
        let saved = all(&weaver);
        if !matches!(saved, Err(Uncovered::NotReproduced)) || old.len() == new.len() {
            return saved;
        }
        // Text joined to a paragraph of another style can look different there.
        weaver.restyles = true;
        all(&weaver).or(saved)
    }
}

/// The paragraphs `new` with each letter and mark as it looked in `old`. New
/// ones look like those before them in the paragraph, or else after.
fn as_they_looked(old: &[Paragraph], new: &[Paragraph]) -> Vec<Paragraph> {
    let (mut letters, mut marks) = (HashMap::new(), HashMap::new());
    for para in old {
        letters.extend(toggle::letters(para).map(|(_, id, look)| (id, (look, para))));
        marks.insert(para.identity.mark(), para);
    }
    let mut out = new.to_vec();
    for para in &mut out {
        let own = marks.get(&para.identity.mark()).copied();
        let was: Vec<_> = toggle::letters(para)
            .map(|(at, id, _)| (at, letters.get(&id).copied()))
            .collect();
        let first = was.iter().find_map(|(_, was)| *was);
        let Some(from) = own.or(first.map(|(_, para)| para)) else {
            continue;
        };
        para.pap = from.pap.clone();
        para.mark_chp = from.mark_chp;
        let mut look = first.map_or(from.mark_chp, |(look, _)| look);
        // Where each look begins.
        let mut looks = vec![(0, look)];
        for (at, was) in was {
            look = was.map_or(look, |(look, _)| look);
            if looks.last().is_some_and(|(_, last)| *last != look) {
                looks.push((at, look));
            }
        }
        let ends = looks.iter().skip(1).map(|(at, _)| *at);
        let ends: Vec<usize> = ends.chain([para.text.len()]).collect();
        for ((at, look), end) in looks.into_iter().zip(ends) {
            para.format_range(at, end, &mut |now| *now = look);
        }
    }
    out
}

/// `block` as one for each paragraph, if it has as many new ones as old.
fn pairs(block: &Block) -> Option<impl Iterator<Item = Block> + use<>> {
    let both = block.old.clone().zip(block.new.clone());
    (block.old.len() == block.new.len()).then(|| {
        both.map(|(i, n)| Block {
            old: i..i + 1,
            new: n..n + 1,
        })
    })
}

/// The splices of `block`. Text can move between a few paragraphs next to
/// each other, but many that all changed are taken one by one first, if
/// `check` allows it.
fn woven(
    block: &Block,
    (source, old, new): (&DocxSource, &[Paragraph], &[Paragraph]),
    weaver: &Weaver,
    check: &dyn Fn(&[Block]) -> Result<(), Uncovered>,
) -> Result<Vec<Splice>, Uncovered> {
    const FEW: usize = 8;
    let one_by_one = || -> Result<Vec<Splice>, Uncovered> {
        let pairs = pairs(block).ok_or(Uncovered::Paragraphs)?;
        let changed = pairs.filter(|pair| {
            !is_as_it_was(&old[pair.old.start], &new[pair.new.start], source.newest())
        });
        let changed: Vec<Block> = changed.collect();
        check(&changed)?;
        let mut out = Vec::new();
        for pair in &changed {
            out.extend(weaver.splices(pair)?);
        }
        Ok(out)
    };
    if block.old.len() != block.new.len() || block.old.len() == 1 {
        weaver.splices(block)
    } else if block.old.len() <= FEW {
        weaver.splices(block).or_else(|why| match why {
            Uncovered::Unclear(_) | Uncovered::Field(_) => Err(why),
            _ => one_by_one(),
        })
    } else {
        one_by_one().or_else(|why| weaver.splices(block).map_err(|_| why))
    }
}

/// The splices where paragraphs that are as they were before a save are
/// spelled as they were then. None if there are no such paragraphs, or the
/// others cannot be written.
fn with_earlier(
    source: &DocxSource,
    new: &[Paragraph],
    blocks: &[Block],
    weaver: &Weaver,
) -> Option<Vec<Splice>> {
    let earlier = |i: usize, n: usize| source.history().paragraph(i, &new[n].identity);
    let (mut found, mut out) = (false, Vec::new());
    for block in blocks {
        let Some(pairs) = pairs(block) else {
            out.extend(weaver.splices(block).ok()?);
            continue;
        };
        for pair in pairs {
            let (i, n) = (pair.old.start, pair.new.start);
            if let Some(xml) = earlier(i, n) {
                found = true;
                out.push((source.map().ok()?.element(i)?.clone(), xml.to_string()));
            } else {
                out.extend(weaver.splices(&pair).ok()?);
            }
        }
    }
    found.then_some(out)
}

/// The look text would have in each piece of the old paragraphs of `blocks`
/// that has none, as a deletion leaves it: Undo can bring the text back. The
/// reader says, given a letter in each. Fonts are numbered as in `fonts`.
fn empty_looks(
    source: &DocxSource,
    map: &SourceMap,
    blocks: &[Block],
    fonts: &[String],
) -> Result<HashMap<usize, Vec<Option<CharProps>>>, Uncovered> {
    let mut spans = Vec::new();
    for i in blocks.iter().flat_map(|block| block.old.clone()) {
        match map.paragraphs().get(i) {
            Some(Ok(span)) => spans.push((i, span)),
            Some(Err(why)) => return Err(Uncovered::Text(i, *why)),
            None => return Err(Uncovered::Text(i, Unmapped::Contained)),
        }
    }
    let empty = spans.iter().flat_map(|(_, span)| &span.pieces);
    let letters: Vec<Splice> = empty
        .filter(|piece| piece.text.is_empty())
        .map(|piece| (piece.text.clone(), "x".to_string()))
        .collect();
    let mut looks = HashMap::new();
    if letters.is_empty() {
        return Ok(looks);
    }
    let Some(read) = spliced(map.xml(), &letters)
        .and_then(|xml| {
            with_parts(
                source.bytes(),
                map,
                &Parts {
                    main: xml,
                    ..map.parts()
                },
                0,
            )
        })
        .and_then(|bytes| source.opened(&bytes))
    else {
        return Ok(looks);
    };
    for (i, span) in spans {
        let Some(para) = read.main.paras.get(i) else {
            continue;
        };
        let mut at = 0;
        let pieces = span.pieces.iter().map(|piece| {
            if !piece.text.is_empty() {
                at += piece.decoded(map.xml()).map_or(0, |text| text.len());
                return None;
            }
            // The letter's own look, which has the link it is in.
            let (_, _, own) = para.run_bounds().find(|(_, end, _)| *end > at)?;
            at += 1;
            let name = read.fonts.get(usize::from(own.font))?;
            let font = fonts.iter().position(|font| font == name)?;
            Some(CharProps {
                font: font.try_into().ok()?,
                ..*own
            })
        });
        looks.insert(i, pieces.collect());
    }
    Ok(looks)
}

/// Whether `c` can be typed into a file as itself. Quill's own marks, tabs,
/// breaks and special hyphens are elements of their own.
pub(super) fn is_plain(c: char) -> bool {
    !c.is_control()
        && !matches!(
            c,
            chars::OPTIONAL_HYPHEN | chars::NONBREAKING_HYPHEN | chars::OBJECT | chars::FIELD_PAGE
                ..=chars::FIELD_PAGES | '\u{fffe}' | '\u{ffff}'
        )
}

/// The text of `map` with each splice made. None unless they are apart. They
/// can be in another order than the file, which can have its notes in any.
pub(super) fn spliced_in(map: &SourceMap, mut splices: Vec<Splice>) -> Option<String> {
    // Those at the same place stay in the order they are in.
    splices.sort_by_key(|(range, _)| range.start);
    spliced(map.xml(), &splices)
}

/// `xml` with each splice made. None unless they are in order and apart.
pub(super) fn spliced(xml: &str, splices: &[Splice]) -> Option<String> {
    let mut out = String::with_capacity(xml.len() + 64);
    let mut done = 0;
    for (range, text) in splices {
        out.push_str(xml.get(done..range.start)?);
        out.push_str(text);
        done = range.end;
    }
    out.push_str(xml.get(done..)?);
    Some(out)
}

/// Whether the styles or lists in the package `bytes` have any of `words`.
fn parts_have(bytes: &[u8], words: &[&str]) -> Option<bool> {
    let zip = zip::Archive::open(bytes).ok()?;
    let is_one = |name: &&str| name.contains("styles") || name.contains("numbering");
    let mut names = zip.names().filter(is_one);
    let has = |name: &str| {
        let part = zip.read(name).ok()??;
        let text = String::from_utf8_lossy(&part);
        Some(words.iter().any(|word| text.contains(word)))
    };
    names.try_fold(false, |any, name| Some(any | has(name)?))
}

/// The package of `source`, which `map` is of, with `parts`, if that opens as
/// `doc` and nothing else in it is different.
pub(super) fn written(
    (source, map): (&DocxSource, &SourceMap),
    parts: &Parts,
    doc: &Document,
    secs: u64,
) -> Option<Vec<u8>> {
    let bytes = with_parts(source.bytes(), map, parts, secs)?;
    if !same_but(source.bytes(), &bytes, map, parts)? {
        return None;
    }
    let back = settled_as(source, &bytes, &doc.fonts)?;
    is_same_in_file(back, doc).then_some(bytes)
}

/// Whether `back`, which was read from a file, is `doc`.
fn is_same_in_file(mut back: Document, doc: &Document) -> bool {
    if back.styles.numbering == doc.styles.numbering {
        return is_same(&back, doc);
    }
    // An earlier state of the file has only the lists it had then.
    let mut doc = doc.clone();
    back.number_lists_as_used();
    doc.number_lists_as_used();
    is_same(&back, &doc)
}

fn is_same(a: &Document, b: &Document) -> bool {
    a.main == b.main && a.saved_difference(b).is_none()
}

/// Whether the headers, footers and notes of `doc`, which read as those of
/// `was`, which `source` has, do, are the very same. One that `was` has no
/// text of its own for is.
fn are_beside_as_they_were(source: &DocxSource, was: &Document, doc: &Document) -> bool {
    let there: HashMap<Place, &Story> = headers::stories(was).collect();
    let mut all = headers::stories(doc).filter_map(|(at, is)| Some((at, there.get(&at)?, is)));
    all.all(|(at, was, is)| are_as_they_were(&was.paras, &is.paras, source.newest_at(at)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_core::Position;

    /// A header that did not change is not read again, which in a file with
    /// one for each of hundreds of sections takes most of a minute.
    #[test]
    fn only_the_headers_that_changed_are_marked() {
        let mut doc = Document::new();
        let look = CharProps::default();
        for id in [StoryId::Main, StoryId::Header, StoryId::Footer] {
            doc.insert_text(id, Position::new(0, 0), "Text", look);
        }
        let bytes = crate::docx::write(&doc, 0);
        let source = DocxSource::new(bytes.clone());
        let mut doc = super::super::source::opened_with(&bytes, false).unwrap();
        source.identify(&mut doc);
        doc.props.track_changes = true;
        doc.insert_text(StoryId::Main, Position::new(0, 4), "!", look);
        let places = |doc: &Document| places_to_mark(&source, &source, doc).unwrap();
        assert_eq!(places(&settled_doc(&doc)), []);
        doc.insert_text(StoryId::Footer, Position::new(0, 4), "!", look);
        assert_eq!(places(&settled_doc(&doc)), [(0, StoryId::Footer)]);
    }

    fn settled_doc(doc: &Document) -> Document {
        settled(doc, &doc.styles.numbering, &all_of(doc))
    }
}
