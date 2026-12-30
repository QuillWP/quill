//! Bookmarks of a file, as far as an edit has to keep them where they are.
//! A paragraph says where each begins and ends (`Edges`), and the document
//! which one of the file it is (`Bookmark`). A save can then tell a letter in
//! a bookmark from the same letter beside it, also when the file does not
//! have the letters any more that it was typed next to.
//!
//! The two edges of one are apart: bookmarks can cross, be in one another,
//! hold nothing, and begin and end in different paragraphs of one story. That
//! is not so for content controls (`crate::control`).
//!
//! Nothing in Quill makes or shows these. A .docx puts them in its document only if
//! it is opened to (`Opening::reads_bookmarks`), as for now a test does and Quill
//! started with `QUILL_BOOKMARKS=1`. A .qwp has those of its document, and
//! so has a .docx that is written whole.
//! Where edges are lost or do not fit, a save does without: it goes by the
//! letters alone, and refuses what those leave open.

use crate::document::Document;
use crate::notes::note_start;
use crate::para::Paragraph;
use crate::story::Story;
use std::collections::{HashMap, HashSet};
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicU64, Ordering};

/// The most bookmarks a document can have, and bytes in anything said of one.
pub const MAX_BOOKMARKS: usize = 100_000;
pub const MAX_BYTES: usize = 1024;

/// Stands for one bookmark for as long as Quill runs. It is not the number that
/// a file gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BookmarkId(NonZeroU32);

impl BookmarkId {
    /// One that was never given before. None when there are no more.
    fn next() -> Option<BookmarkId> {
        static LAST: AtomicU64 = AtomicU64::new(0);
        let id = LAST.fetch_add(1, Ordering::Relaxed).saturating_add(1);
        NonZeroU32::new(u32::try_from(id).ok()?).map(BookmarkId)
    }
}

/// The text of a file that a bookmark is in. Two parts can give the same number
/// to different bookmarks, and two notes of different kinds have the same one.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Owner {
    Body,
    /// A header or footer, which some sections can share. Its part is which.
    Header,
    /// With the number the file has for the note.
    Footnote(String),
    Endnote(String),
}

/// What a bookmark is, besides its place.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Bookmark {
    /// The part of the file with it, and the `w:id` and `w:name` it has there.
    pub part: String,
    pub number: String,
    pub name: String,
    pub owner: Owner,
}

impl Bookmark {
    /// Whether each thing said of it says something, and can be in a file.
    fn is_sound(&self) -> bool {
        let note = match &self.owner {
            Owner::Body | Owner::Header => None,
            Owner::Footnote(note) | Owner::Endnote(note) => Some(note),
        };
        let mut all = [&self.part, &self.number, &self.name]
            .into_iter()
            .chain(note);
        all.all(|said| {
            let is_odd = |c: char| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}');
            (1..=MAX_BYTES).contains(&said.len()) && !said.contains(is_odd)
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Start,
    End,
}

/// Where a bookmark begins or ends in a paragraph, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Edge {
    pub at: usize,
    pub side: Side,
    pub id: BookmarkId,
}

/// Where the text goes that an undo step puts in place of what it took out.
#[derive(Clone, Copy, Debug)]
struct Gap {
    at: usize,
    /// How many edges are before it: from after the first letter that went to
    /// before the last one.
    first: usize,
    last: usize,
}

#[derive(Clone, Debug, Default)]
struct Kept {
    /// In the order of the file, which counts where some are at one offset.
    edges: Vec<Edge>,
    gap: Option<Gap>,
}

/// The edges of bookmarks in a paragraph. Not part of what the paragraph is,
/// like its `Identity`: all are equal, and `is_same` compares them.
#[derive(Clone, Default)]
pub struct Edges(Option<Box<Kept>>);

impl PartialEq for Edges {
    fn eq(&self, _: &Edges) -> bool {
        true
    }
}

impl Eq for Edges {}

impl std::hash::Hash for Edges {
    fn hash<H: std::hash::Hasher>(&self, _: &mut H) {}
}

impl std::fmt::Debug for Edges {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Edges")
    }
}

impl Edges {
    fn of(edges: Vec<Edge>) -> Edges {
        let gap = None;
        Edges((!edges.is_empty()).then(|| Box::new(Kept { edges, gap })))
    }

    pub fn all(&self) -> &[Edge] {
        self.0.as_ref().map_or(&[], |kept| &kept.edges)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// Whether the same bookmarks begin and end in the same places.
    pub fn is_same(&self, other: &Edges) -> bool {
        self.all() == other.all()
    }

    pub(crate) fn owned_bytes(&self) -> usize {
        self.0.as_ref().map_or(0, |kept| {
            size_of::<Kept>() + kept.edges.capacity() * size_of::<Edge>()
        })
    }

    /// Put one after all that are there. Returns false, changing nothing, if
    /// one of those is after `at`.
    pub fn push(&mut self, at: usize, side: Side, id: BookmarkId) -> bool {
        let fits = self.all().last().is_none_or(|last| last.at <= at);
        if fits {
            let kept = self.0.get_or_insert_default();
            kept.edges.push(Edge { at, side, id });
        }
        fits
    }

    /// Whether they are in order and between letters of `text`.
    pub fn fits(&self, text: &str) -> bool {
        let all = self.all();
        all.is_sorted_by_key(|edge| edge.at) && all.iter().all(|e| text.is_char_boundary(e.at))
    }
}

impl Kept {
    /// How many bookmarks begin before edge `place`, less those that end.
    fn depth(&self, place: usize) -> isize {
        let sides = self.edges[..place].iter().map(|edge| match edge.side {
            Side::Start => 1,
            Side::End => -1,
        });
        sides.sum()
    }

    /// Of two places among the edges, the one in fewer bookmarks. The first if
    /// it makes no difference.
    fn outer(&self, first: usize, last: usize) -> usize {
        if self.depth(first) <= self.depth(last) {
            first
        } else {
            last
        }
    }

    /// Which bookmarks of this paragraph's edges are around edge `place`.
    fn around(&self, place: usize) -> HashSet<BookmarkId> {
        let (before, after) = self.edges.split_at(place);
        let ids = |edges: &[Edge], side: Side| -> HashSet<BookmarkId> {
            let edges = edges.iter().filter(|edge| edge.side == side);
            edges.map(|edge| edge.id).collect()
        };
        let begun = &ids(before, Side::Start) - &ids(before, Side::End);
        // Those from a paragraph before this one end here, or go through it.
        let ending = &ids(after, Side::End) - &ids(after, Side::Start);
        &begun | &ending
    }

    /// The place for text instead of what went: in each bookmark that had
    /// all of that, and in no other.
    fn in_place_of(&self, gap: Gap) -> usize {
        let (first, last) = (gap.first, gap.last);
        let both = &self.around(first) & &self.around(last);
        let near = self.before(gap.at)..=self.up_to(gap.at);
        let mut places = [first, last].into_iter().chain(near);
        let found = places.find(|place| self.around(*place) == both);
        found.unwrap_or_else(|| self.outer(first, last))
    }

    fn before(&self, at: usize) -> usize {
        self.edges.partition_point(|edge| edge.at < at)
    }

    fn up_to(&self, at: usize) -> usize {
        self.edges.partition_point(|edge| edge.at <= at)
    }

    /// Whether a bookmark with some text begins at `at`.
    fn begins(&self, at: usize) -> bool {
        let here = &self.edges[self.before(at)..self.up_to(at)];
        let ends = |id| here.iter().any(|e| e.side == Side::End && e.id == id);
        let mut starts = here.iter().filter(|edge| edge.side == Side::Start);
        starts.any(|edge| !ends(edge.id))
    }

    /// How many edges are before what is typed at `at`. As in Word it is in a
    /// bookmark that begins there and not in one that ends there.
    fn place_for(&self, at: usize) -> usize {
        match self.gap.filter(|gap| gap.at == at) {
            Some(gap) => self.in_place_of(gap),
            // The start of a paragraph is in what begins there.
            None if at == 0 || self.begins(at) => self.up_to(at),
            None => self.outer(self.before(at), self.up_to(at)),
        }
    }
}

/// What text does to the edges in its paragraph.
impl Edges {
    pub(crate) fn insert(&mut self, at: usize, len: usize) {
        let Some(kept) = &mut self.0 else {
            return;
        };
        let place = kept.place_for(at);
        kept.edges[place..].iter_mut().for_each(|e| e.at += len);
        // What is typed next goes after it.
        let gap = kept.gap.filter(|gap| gap.at == at);
        kept.gap = gap.map(|_| Gap {
            at: at + len,
            first: place,
            last: place,
        });
    }

    /// The bytes `start..end` go. A bookmark stays, around nothing if it had
    /// no more than those.
    pub(crate) fn remove(&mut self, start: usize, end: usize) {
        let Some(kept) = self.0.as_mut().filter(|_| start < end) else {
            return;
        };
        // More can go next to what went before in the same step.
        let old = kept.gap.filter(|gap| (start..=end).contains(&gap.at));
        let first = old.filter(|gap| gap.at == start).map(|gap| gap.first);
        let last = old.filter(|gap| gap.at == end).map(|gap| gap.last);
        kept.gap = Some(Gap {
            at: start,
            first: first.unwrap_or_else(|| kept.up_to(start)),
            last: last.unwrap_or_else(|| kept.before(end)),
        });
        for edge in &mut kept.edges {
            edge.at = match edge.at {
                at if at >= end => at - (end - start),
                at => at.min(start),
            };
        }
    }

    /// The text from `at` on, of a paragraph of `len` bytes, is now that of
    /// another one, whose edges are returned.
    pub(crate) fn split_off(&mut self, at: usize, len: usize) -> Edges {
        let Some(kept) = self.0.take() else {
            return Edges::default();
        };
        let place = match kept.gap {
            Some(gap) if gap.at == at => kept.place_for(at),
            // A paragraph put before or after another has none of that.
            _ if at == len => kept.edges.len(),
            _ if at == 0 => 0,
            // A bookmark goes along with its text.
            _ => kept.outer(kept.before(at), kept.up_to(at)),
        };
        let mut stay = kept.edges;
        let mut go = stay.split_off(place);
        go.iter_mut().for_each(|edge| edge.at -= at);
        *self = Edges::of(stay);
        Edges::of(go)
    }

    /// Those of a text that comes after one of `len` bytes.
    pub(crate) fn append(&mut self, other: &Edges, len: usize) {
        for edge in other.all() {
            self.push(edge.at + len, edge.side, edge.id);
        }
    }

    pub(crate) fn has_gap(&self) -> bool {
        self.0.as_ref().is_some_and(|kept| kept.gap.is_some())
    }

    fn close_gap(&mut self) {
        if let Some(kept) = &mut self.0 {
            kept.gap = None;
        }
    }
}

/// The edges when the text from `start` in the first of `paras` to `end` in the
/// last one goes, and what is left of the two is one paragraph.
pub(crate) fn joined(paras: &[Paragraph], start: usize, end: usize) -> Edges {
    let mut edges = Vec::new();
    let (mut first, mut last) = (0, 0);
    for (i, para) in paras.iter().enumerate() {
        let is_last = i + 1 == paras.len();
        for edge in para.bookmarks.all() {
            let at = match (i, is_last) {
                (0, false) => edge.at.min(start),
                (_, true) => start + edge.at.saturating_sub(end),
                _ => start,
            };
            first += usize::from(i == 0 && edge.at <= start);
            last += usize::from(!is_last || edge.at < end);
            edges.push(Edge { at, ..*edge });
        }
    }
    let mut out = Edges::of(edges);
    if let Some(kept) = &mut out.0 {
        let at = start;
        kept.gap = Some(Gap { at, first, last });
    }
    out
}

/// Whether each bookmark of `paras`, a whole story, begins once and then ends
/// once, with all edges in order and between letters.
pub fn are_sound(paras: &[Paragraph]) -> bool {
    let (mut open, mut done) = (HashSet::new(), HashSet::new());
    let is_right = |edge: &Edge| match edge.side {
        Side::Start => !done.contains(&edge.id) && open.insert(edge.id),
        Side::End => open.remove(&edge.id) && done.insert(edge.id),
    };
    let fit = paras.iter().all(|para| para.bookmarks.fits(&para.text));
    let mut all = paras.iter().flat_map(|para| para.bookmarks.all());
    fit && all.all(is_right) && open.is_empty()
}

impl Document {
    /// Keep what `bookmark` is, for edges with the number returned. None if
    /// there can be no more, or none like it.
    pub fn add_bookmark(&mut self, bookmark: Bookmark) -> Option<BookmarkId> {
        if self.bookmarks.len() >= MAX_BOOKMARKS || !bookmark.is_sound() {
            return None;
        }
        let id = BookmarkId::next()?;
        std::sync::Arc::make_mut(&mut self.bookmarks).insert(id, bookmark);
        Some(id)
    }

    pub fn bookmark(&self, id: BookmarkId) -> Option<&Bookmark> {
        self.bookmarks.get(&id)
    }

    pub fn has_bookmarks(&self) -> bool {
        !self.bookmarks.is_empty()
    }
}

/// Which kind of text a story is, as `Owner` tells them apart.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Body,
    Header,
    Notes,
    /// Comments, where no bookmark is followed.
    Other,
}

/// What a document's stories have been found to hold.
struct Settling<'a> {
    known: &'a HashMap<BookmarkId, Bookmark>,
    /// Those that a story has whole.
    kept: HashSet<BookmarkId>,
    has_dropped: bool,
}

impl Settling<'_> {
    /// Leave only edges of the bookmarks that are all in `story`, and in no story
    /// before it.
    fn settle(&mut self, kind: Kind, story: &mut Story) {
        if story.paras.iter().all(|para| para.bookmarks.is_empty()) {
            return;
        }
        // The edges of each: its sides in order, and the notes that they are in.
        let mut found: HashMap<BookmarkId, Vec<(Side, usize)>> = HashMap::new();
        let mut unfit = HashSet::new();
        let mut note = 0;
        for para in &story.paras {
            note += usize::from(kind == Kind::Notes && note_start(para).is_some());
            let fits = para.bookmarks.fits(&para.text);
            for edge in para.bookmarks.all() {
                found.entry(edge.id).or_default().push((edge.side, note));
                if !fits {
                    unfit.insert(edge.id);
                }
            }
        }
        let is_kept = |id: &BookmarkId| {
            let is_whole = matches!(found[id][..], [(Side::Start, a), (Side::End, b)] if a == b);
            let is_here = self.known.get(id).is_some_and(|bookmark| {
                kind == match bookmark.owner {
                    Owner::Body => Kind::Body,
                    Owner::Header => Kind::Header,
                    Owner::Footnote(_) | Owner::Endnote(_) => Kind::Notes,
                }
            });
            is_whole && is_here && !unfit.contains(id) && !self.kept.contains(id)
        };
        let kept: HashSet<BookmarkId> = found.keys().filter(|id| is_kept(id)).copied().collect();
        if kept.len() < found.len() {
            self.has_dropped = true;
            for para in &mut story.paras {
                let edges = para.bookmarks.all().iter();
                let edges = edges.filter(|edge| kept.contains(&edge.id));
                para.bookmarks = Edges::of(edges.copied().collect());
            }
        }
        self.kept.extend(kept);
    }

    /// The same for the headers and footers that a section has for its own.
    fn settle_headers(&mut self, headers: &mut Option<std::sync::Arc<Vec<Story>>>) {
        let has_edges = |story: &Story| story.paras.iter().any(|p| !p.bookmarks.is_empty());
        if let Some(headers) = headers.as_mut().filter(|all| all.iter().any(has_edges)) {
            let headers = std::sync::Arc::make_mut(headers).iter_mut();
            headers.for_each(|story| self.settle(Kind::Header, story));
        }
    }
}

impl Document {
    /// Keep the bookmarks that a file can have: each begins and then ends in one
    /// text, and in one note, of the kind that its owner says. Of a header that was
    /// copied for another section the first has them. Returns whether there was
    /// anything else.
    pub fn settle_bookmarks(&mut self) -> bool {
        if !self.has_bookmarks() {
            return false;
        }
        let known = std::mem::take(&mut self.bookmarks);
        let mut all = Settling {
            known: &known,
            kept: HashSet::new(),
            has_dropped: false,
        };
        all.settle(Kind::Body, &mut self.main);
        for story in &mut self.headers {
            all.settle(Kind::Header, story);
        }
        for section in self
            .main
            .paras
            .iter_mut()
            .filter_map(|p| p.section.as_mut())
        {
            all.settle_headers(&mut section.headers);
        }
        all.settle_headers(&mut self.section.headers);
        all.settle(Kind::Notes, &mut self.notes);
        all.settle(Kind::Other, &mut self.annotations);
        let (kept, has_dropped) = (all.kept, all.has_dropped);
        let is_all = kept.len() == known.len();
        self.bookmarks = known;
        if !is_all {
            std::sync::Arc::make_mut(&mut self.bookmarks).retain(|id, _| kept.contains(id));
        }
        has_dropped || !is_all
    }

    /// Whether the same bookmarks begin and end in the same places as in `other`,
    /// whatever each document calls them. That is no part of what makes two
    /// paragraphs equal.
    pub fn has_same_bookmarks(&self, other: &Document) -> bool {
        let of = |doc: &Document| {
            let (mut all, mut numbers) = (Vec::new(), HashMap::new());
            if doc.has_bookmarks() {
                let mut para = 0;
                doc.each_paragraph(&mut |p| {
                    for edge in p.bookmarks.all() {
                        let next = numbers.len();
                        let number = *numbers.entry(edge.id).or_insert(next);
                        let known = doc.bookmark(edge.id).cloned();
                        all.push((para, edge.at, edge.side, number, known));
                    }
                    para += 1;
                });
            }
            all
        };
        of(self) == of(other)
    }

    /// Take out all bookmarks, and leave the text.
    pub fn forget_bookmarks(&mut self) {
        self.each_paragraph_mut(&mut |p| p.bookmarks = Edges::default());
        self.bookmarks = Default::default();
    }

    /// Run `f` on every edge in every story.
    pub fn each_edge(&self, f: &mut impl FnMut(&Edge)) {
        if self.has_bookmarks() {
            self.each_paragraph(&mut |p| p.bookmarks.all().iter().for_each(&mut *f));
        }
    }

    /// The bookmarks whose start the text has, in the order of the file.
    pub fn bookmarks_in_text(&self) -> Vec<BookmarkId> {
        let mut out = Vec::new();
        self.each_edge(&mut |edge| out.extend((edge.side == Side::Start).then_some(edge.id)));
        out
    }
}

/// What is typed in `paras` from now on is not in place of what went before.
pub(crate) fn close_gaps(paras: &mut [Paragraph]) {
    paras.iter_mut().for_each(|p| p.bookmarks.close_gap());
}

/// What the bookmarks of a document are, also those that only Undo has.
pub(crate) type Bookmarks = std::sync::Arc<HashMap<BookmarkId, Bookmark>>;

#[cfg(test)]
mod tests;
