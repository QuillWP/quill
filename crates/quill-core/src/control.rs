//! Content controls in the text, such as the fields of a form in a Word
//! document. A paragraph says where each begins and ends (`Anchors`), and the
//! document what it is (`Control`), so that a field is still that field when
//! all the text in it is replaced.
//!
//! For now a control is in one paragraph of the main text, holds plain text
//! and has no other in it. Its two anchors are next to each other in the
//! paragraph's list. Both at one offset are a field with nothing in it.

use crate::Position;
use crate::para::{Paragraph, chars};
use crate::props::CharProps;
use std::hash::{Hash, Hasher};
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicU64, Ordering};

/// The most controls that a document has anchors for.
pub const MAX_CONTROLS: usize = 100_000;

/// Stands for one control for as long as Quill runs. It is not the number that
/// a file gives it, and two readings of one file have different ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ControlId(NonZeroU32);

impl ControlId {
    /// One that was never given before. None when there are no more.
    pub fn next() -> Option<ControlId> {
        static LAST: AtomicU64 = AtomicU64::new(0);
        ControlId::after(&LAST)
    }

    fn after(last: &AtomicU64) -> Option<ControlId> {
        // More than there are numbers, so this does not begin again.
        let id = last.fetch_add(1, Ordering::Relaxed).saturating_add(1);
        NonZeroU32::new(u32::try_from(id).ok()?).map(ControlId)
    }
}

/// What the lock of a control keeps as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Lock {
    /// The control does not go.
    pub stays: bool,
    /// What is in it does not change.
    pub is_fixed: bool,
}

impl Lock {
    /// What the `w:lock` of a file with this value says. One that is missing or
    /// not known can mean either, so it keeps both.
    pub fn of(value: Option<&str>) -> Lock {
        let (stays, is_fixed) = match value {
            Some("unlocked") => (false, false),
            Some("sdtLocked") => (true, false),
            Some("contentLocked") => (false, true),
            _ => (true, true),
        };
        Lock { stays, is_fixed }
    }

    /// What a file says for it. None if it keeps nothing, which needs no word.
    pub fn name(self) -> Option<&'static str> {
        match (self.stays, self.is_fixed) {
            (false, false) => None,
            (true, false) => Some("sdtLocked"),
            (false, true) => Some("contentLocked"),
            (true, true) => Some("sdtContentLocked"),
        }
    }

    /// It keeps nothing.
    pub fn is_open(self) -> bool {
        self == Lock::default()
    }
}

/// What a control is, besides its place and the text in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Control {
    /// The number the file gives it.
    pub number: Option<i32>,
    /// The name people see, and the one for programs.
    pub name: String,
    pub tag: String,
    pub lock: Lock,
    /// How text looks that is typed in it while there is none. It has no say in
    /// whether two controls are the same.
    pub look: Look,
}

/// A look that is not compared.
#[derive(Clone, Copy, Debug, Default)]
pub struct Look(pub CharProps);

impl PartialEq for Look {
    fn eq(&self, _: &Look) -> bool {
        true
    }
}

impl Eq for Look {}

/// Why an edit was not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// It would change what is in a locked field.
    Locked,
    /// It would change text on both sides of the edge of a field, or take the
    /// field out.
    Boundary,
    /// It would put more than a line of text in a field, or something else.
    PlainText,
}

impl Refusal {
    /// What to tell the person.
    pub fn text(self) -> &'static str {
        match self {
            Refusal::Locked => "This form field is locked, so it can't be changed.",
            Refusal::Boundary => {
                "Nothing was changed: the edit would go over the edge of a form field. \
                 Change the text in the field and the text around it separately."
            }
            Refusal::PlainText => {
                "This form field holds a single line of plain text, so nothing was changed."
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Edge {
    Start,
    End,
}

#[derive(Clone, Copy, Debug)]
struct Anchor {
    at: usize,
    edge: Edge,
    id: ControlId,
}

/// A control in a paragraph and the bytes of the text in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    pub id: ControlId,
    pub start: usize,
    pub end: usize,
}

impl Field {
    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }

    /// Whether `at` is in it or at one of its ends.
    pub fn touches(&self, at: usize) -> bool {
        self.start <= at && at <= self.end
    }

    /// Whether `start..end`, which is not empty, is all in it.
    pub fn holds(&self, start: usize, end: usize) -> bool {
        self.start <= start && end <= self.end
    }

    /// Whether `start..end`, which is not empty, has none of it. A field with
    /// nothing in it at one end is beside it.
    pub fn is_beside(&self, start: usize, end: usize) -> bool {
        self.end <= start || end <= self.start
    }
}

/// Where the controls of a paragraph begin and end. Their order counts where
/// some are at one offset. Two are equal if they have controls in the same
/// places: which ones those are is for the document to compare.
#[derive(Clone, Debug, Default)]
pub struct Anchors(Box<[Anchor]>);

impl PartialEq for Anchors {
    fn eq(&self, other: &Anchors) -> bool {
        self.places().eq(other.places())
    }
}

impl Eq for Anchors {}

impl Hash for Anchors {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.places().for_each(|place| place.hash(state));
    }
}

impl Anchors {
    fn places(&self) -> impl Iterator<Item = (usize, Edge)> + '_ {
        self.0.iter().map(|anchor| (anchor.at, anchor.edge))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The controls, in order.
    pub fn fields(&self) -> impl Iterator<Item = Field> + '_ {
        self.0.as_chunks::<2>().0.iter().map(|pair| Field {
            id: pair[0].id,
            start: pair[0].at,
            end: pair[1].at,
        })
    }

    pub fn field(&self, id: ControlId) -> Option<Field> {
        self.fields().find(|field| field.id == id)
    }

    /// The heap memory it has.
    pub fn owned_bytes(&self) -> usize {
        size_of_val(&self.0[..])
    }

    /// Whether each control begins and ends once in `text`, in order.
    pub fn fits(&self, text: &str) -> bool {
        let is_pair = |pair: &[Anchor]| matches!(pair, [a, b] if a.id == b.id && (a.edge, b.edge) == (Edge::Start, Edge::End));
        self.0.chunks(2).all(is_pair)
            && self.0.is_sorted_by_key(|anchor| anchor.at)
            && self.0.iter().all(|a| text.is_char_boundary(a.at))
    }

    /// Put the control `id` around `start..end`, after all that are there.
    /// Returns false, changing nothing, if one of those ends after `start`.
    pub fn push(&mut self, id: ControlId, start: usize, end: usize) -> bool {
        let last = self.0.last().map_or(0, |anchor| anchor.at);
        if start < last || end < start || self.field(id).is_some() {
            return false;
        }
        let pair = [(start, Edge::Start), (end, Edge::End)];
        let pair = pair.map(|(at, edge)| Anchor { at, edge, id });
        self.0 = self.0.iter().copied().chain(pair).collect();
        true
    }

    /// `len` bytes of text go in at `at`: in the control `inside` if that
    /// touches it, or else in one only if `at` is between its ends.
    pub(crate) fn insert(&mut self, at: usize, len: usize, inside: Option<ControlId>) {
        let first = self.0.partition_point(|anchor| anchor.at < at);
        let after = self.0.partition_point(|anchor| anchor.at <= at);
        let end_of =
            |id| (first..after).find(|&k| self.0[k].id == id && self.0[k].edge == Edge::End);
        let own = inside
            .and_then(|id| self.field(id))
            .filter(|f| f.touches(at));
        // Where the text goes among the anchors that are here.
        let place = match own {
            Some(field) => end_of(field.id).unwrap_or(after),
            // The last place that is in no control.
            None if self.0[..after].len().is_multiple_of(2) => after,
            None => after.saturating_sub(1).max(first),
        };
        self.0[place..]
            .iter_mut()
            .for_each(|anchor| anchor.at += len);
    }

    /// The bytes `start..end` of the text go. What was around them is around
    /// nothing there.
    pub(crate) fn remove(&mut self, start: usize, end: usize) {
        self.map(|at| {
            if at >= end {
                at - (end - start)
            } else {
                at.min(start)
            }
        });
    }

    /// Give each anchor the place `to` says, which keeps their order.
    pub(crate) fn map(&mut self, to: impl Fn(usize) -> usize) {
        self.0
            .iter_mut()
            .for_each(|anchor| anchor.at = to(anchor.at));
    }

    /// The controls that are whole in `start..end`, for that part of the text.
    pub(crate) fn slice(&self, start: usize, end: usize) -> Anchors {
        let whole = self.0.as_chunks::<2>().0.iter();
        let whole = whole.filter(|pair| start <= pair[0].at && pair[1].at <= end);
        let moved = whole.flatten().map(|anchor| Anchor {
            at: anchor.at - start,
            ..*anchor
        });
        Anchors(moved.collect())
    }

    /// Take out those of the text from `at` on, for that part. One with nothing
    /// in it at `at` stays. One around `at` would be in two paragraphs, so it is
    /// in neither, and the edit is refused for that.
    pub(crate) fn split_off(&mut self, at: usize) -> Anchors {
        let ends = self.0.partition_point(|anchor| anchor.at <= at);
        let stay = self.slice(0, at);
        let after = self.0[..]
            .get(ends.next_multiple_of(2)..)
            .unwrap_or_default();
        let begins = self.0[..ends].last();
        let begins = begins.filter(|a| a.at == at && a.edge == Edge::Start);
        let own = begins.and_then(|_| self.0.get(ends - 1..=ends));
        let go = own.unwrap_or_default().iter().chain(after);
        let go = go.map(|anchor| Anchor {
            at: anchor.at - at,
            ..*anchor
        });
        let go = Anchors(go.collect());
        *self = stay;
        go
    }

    /// Those of a text that comes after one of `len` bytes.
    pub(crate) fn append(&mut self, other: &Anchors, len: usize) {
        if other.is_empty() {
            return;
        }
        let more = other.0.iter().map(|anchor| Anchor {
            at: anchor.at + len,
            ..*anchor
        });
        self.0 = self.0.iter().copied().chain(more).collect();
    }
}

/// Where the next text of an undo step goes in a control, once the person was in
/// one or text of one was deleted. The offset alone cannot say: the end of a
/// field is also where the text after it begins.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Destination {
    pub id: ControlId,
    pub at: Position,
    /// How the text there looks, or did.
    pub look: CharProps,
}

/// What an open undo step did to controls.
#[derive(Clone, Debug, Default)]
pub(crate) struct Handled {
    pub destination: Option<Destination>,
    /// Those taken out of one place and not yet put in another, with what was in
    /// them.
    pub missing: Vec<(ControlId, Paragraph)>,
    /// Why the step is not to be.
    pub refused: Option<Refusal>,
    /// It makes the document what a file without controls has.
    pub may_go: bool,
}

impl Handled {
    /// Why the step is not to be, if that is so now that it is done.
    pub fn why_not(&self) -> Option<Refusal> {
        let lost = (!self.missing.is_empty()).then_some(Refusal::Boundary);
        self.refused.or(lost).filter(|_| !self.may_go)
    }
}

/// Whether `c` can be typed in a control with a line of text. A tab and the
/// special hyphens can: a save says so if a file cannot take them.
pub fn is_for_field(c: char) -> bool {
    !matches!(
        c,
        '\n' | '\r'
            | chars::LINE_BREAK
            | chars::PAGE_BREAK
            | chars::COLUMN_BREAK
            | chars::OBJECT
            | chars::FIELD_PAGE..=chars::FIELD_PAGES
    )
}

/// Whether what is in `was` of the paragraph `old` is as it is in `is` of
/// `new`, as far as a locked field goes. The format that a paragraph's style
/// gives it is not the field's own.
pub(crate) fn is_same_value(
    (old, was): (&Paragraph, Field),
    (new, is): (&Paragraph, Field),
) -> bool {
    let own = |c: &CharProps| (c.rev, c.link, c.zotero, c.object, c.character_style);
    let looks = |p: &Paragraph, field: Field| {
        let mut looks: Vec<_> = Vec::new();
        for (start, end, look) in p.run_bounds() {
            let (start, end) = (start.max(field.start), end.min(field.end));
            if start < end {
                looks.push((end - field.start, own(look)));
            }
        }
        // Runs that differ in something else only are one.
        looks.reverse();
        looks.dedup_by_key(|(_, look)| *look);
        looks
    };
    old.text[was.start..was.end] == new.text[is.start..is.end] && looks(old, was) == looks(new, is)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids<const N: usize>() -> [ControlId; N] {
        std::array::from_fn(|_| ControlId::next().unwrap())
    }

    fn places(anchors: &Anchors) -> Vec<(ControlId, usize, usize)> {
        anchors.fields().map(|f| (f.id, f.start, f.end)).collect()
    }

    #[test]
    fn the_numbers_run_out_without_one_twice() {
        let last = AtomicU64::new(u64::from(u32::MAX) - 1);
        assert_eq!(ControlId::after(&last).unwrap().0.get(), u32::MAX);
        for _ in 0..3 {
            assert_eq!(ControlId::after(&last), None);
        }
    }

    #[test]
    fn a_lock_that_is_not_known_keeps_everything() {
        let kept = |value| {
            let lock = Lock::of(value);
            assert_eq!(lock.is_open(), !lock.stays && !lock.is_fixed);
            (lock.stays, lock.is_fixed)
        };
        assert_eq!(kept(Some("unlocked")), (false, false));
        assert_eq!(kept(Some("sdtLocked")), (true, false));
        assert_eq!(kept(Some("contentLocked")), (false, true));
        assert_eq!(kept(Some("sdtContentLocked")), (true, true));
        for value in ["sdtLocked", "contentLocked", "sdtContentLocked"] {
            assert_eq!(Lock::of(Some(value)).name(), Some(value));
        }
        assert_eq!(Lock::default().name(), None);
        for value in [None, Some(""), Some("Unlocked"), Some("other")] {
            assert_eq!(kept(value), (true, true), "{value:?}");
        }
    }

    /// Two next to each other, and one between them with nothing in it.
    #[test]
    fn text_at_an_edge_goes_where_it_is_told() {
        let [a, empty, b] = ids();
        let mut all = Anchors::default();
        assert!(all.push(a, 2, 4) && all.push(empty, 4, 4) && all.push(b, 4, 6));
        assert!(!all.push(a, 8, 9) && !all.push(ids::<1>()[0], 5, 9));
        let typed = |at, inside| {
            let mut now = all.clone();
            now.insert(at, 1, inside);
            assert!(now.fits("0123456"));
            places(&now)
        };
        assert_eq!(typed(4, Some(a)), [(a, 2, 5), (empty, 5, 5), (b, 5, 7)]);
        assert_eq!(typed(4, Some(empty)), [(a, 2, 4), (empty, 4, 5), (b, 5, 7)]);
        assert_eq!(typed(4, Some(b)), [(a, 2, 4), (empty, 4, 4), (b, 4, 7)]);
        assert_eq!(typed(4, None), [(a, 2, 4), (empty, 4, 4), (b, 5, 7)]);
        assert_eq!(typed(2, Some(a)), [(a, 2, 5), (empty, 5, 5), (b, 5, 7)]);
        assert_eq!(typed(2, None), [(a, 3, 5), (empty, 5, 5), (b, 5, 7)]);
        assert_eq!(typed(3, None), [(a, 2, 5), (empty, 5, 5), (b, 5, 7)]);
        assert_eq!(typed(6, None), [(a, 2, 4), (empty, 4, 4), (b, 4, 6)]);
        assert_eq!(typed(6, Some(b)), [(a, 2, 4), (empty, 4, 4), (b, 4, 7)]);
        // One that is elsewhere has no say.
        assert_eq!(typed(6, Some(a)), typed(6, None));
    }

    #[test]
    fn a_split_and_a_join_keep_each_control_once() {
        let [a, empty, b] = ids();
        let mut all = Anchors::default();
        assert!(all.push(a, 1, 3) && all.push(empty, 3, 3) && all.push(b, 3, 5));
        for (at, first) in [(0, 0), (1, 0), (2, 0), (3, 2), (4, 2), (5, 3), (6, 3)] {
            let mut head = all.clone();
            let tail = head.split_off(at);
            assert_eq!(head.fields().count(), first, "{at}");
            // One that would be in two parts is in neither.
            let is_cut = matches!(at, 2 | 4);
            let all_there = head.fields().count() + tail.fields().count();
            assert_eq!(all_there, 3 - usize::from(is_cut), "{at}");
            if !is_cut {
                head.append(&tail, at);
                assert_eq!(places(&head), places(&all), "{at}");
            }
        }
    }

    #[test]
    fn deleted_text_leaves_the_control() {
        let [a, b] = ids();
        let mut all = Anchors::default();
        assert!(all.push(a, 2, 5) && all.push(b, 5, 8));
        all.remove(2, 5);
        assert_eq!(places(&all), [(a, 2, 2), (b, 2, 5)]);
        all.remove(1, 4);
        assert_eq!(places(&all), [(a, 1, 1), (b, 1, 2)]);
    }

    #[test]
    fn places_are_compared_and_not_numbers() {
        let hash = |anchors: &Anchors| {
            let mut state = std::hash::DefaultHasher::new();
            anchors.hash(&mut state);
            state.finish()
        };
        let [a, b] = ids().map(|id| {
            let mut one = Anchors::default();
            assert!(one.push(id, 1, 2));
            one
        });
        assert_eq!(a, b);
        assert_eq!(hash(&a), hash(&b));
        let mut c = b.clone();
        c.insert(0, 1, None);
        assert_ne!(a, c);
        assert_ne!(a, Anchors::default());
    }
}
