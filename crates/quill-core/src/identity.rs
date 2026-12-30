//! Which letter is which. Two letters, or two paragraphs, can look just the
//! same and still not be the same: one can be in a bookmark that Quill does
//! not show. When a document came from a file that must be changed in place,
//! each letter and paragraph mark has a number that no other has, now or
//! later. It moves with the letter through every edit, and Undo, which puts
//! paragraphs back whole, puts it back too. Text typed again has new ones.
//!
//! A new letter also knows where it was typed (`Origin`): in place of others
//! in the same step, or between two. Typed over the text of a bookmark it is
//! in the bookmark, and typed where that text was deleted before it is not.

use crate::Document;
use crate::para::Paragraph;
use crate::story::Story;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};

/// The next number to give out. Zero is no number.
static NEXT: AtomicU64 = AtomicU64::new(1);

fn fresh(count: usize) -> u64 {
    NEXT.fetch_add(count as u64, Ordering::Relaxed)
}

/// Every number given out so far is below this. A letter with a lower one
/// than this was at some time, which its document has since gone back to.
pub fn newest() -> u64 {
    NEXT.load(Ordering::Relaxed)
}

/// The number of the next letter at some time. It is not part of what a
/// document is, so like `Identity` it does not show when that is printed.
#[derive(Clone, Copy, Default)]
pub(crate) struct Since(u64);

impl Since {
    pub fn now() -> Since {
        Since(newest())
    }

    /// Whether any of `p` was typed since.
    pub fn has_typed(self, p: &Paragraph) -> bool {
        p.identity.letters.iter().any(|l| l.end() > self.0)
    }
}

impl std::fmt::Debug for Since {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Since")
    }
}

/// Two letters or marks by number. Zero for the first is the start of a
/// paragraph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ends {
    pub from: u64,
    pub to: u64,
    /// Text is in place of these and all between them. If not, it was typed
    /// between the two.
    pub replaced: bool,
}

/// Where letters were typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Origin {
    /// By the letters that were there then.
    pub near: Ends,
    /// The same by letters that are older than those, as far back as this can
    /// be followed. They are for when the near ones came and went between two
    /// saves.
    pub far: Ends,
    /// Like the last of `far`, for the first letter of what text there took the
    /// place of. That text is only in the bookmarks that both of these are in.
    pub over: u64,
}

/// Letters next to each other, in bytes, with numbers in order from `first`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Letters {
    pub len: usize,
    pub first: u64,
    /// None for the letters of the file and in a step that is not complete.
    pub origin: Option<Origin>,
}

impl Letters {
    /// The number after the last one.
    pub fn end(&self) -> u64 {
        self.first + self.len as u64
    }

    /// These without the first `len`.
    fn after(self, len: usize) -> Letters {
        Letters {
            len: self.len - len,
            first: self.first + len as u64,
            ..self
        }
    }

    /// The oldest letters that say where these are.
    fn far(&self, number: u64) -> Ends {
        self.origin.map_or(
            Ends {
                from: number,
                to: number,
                replaced: true,
            },
            |origin| origin.far,
        )
    }

    /// The oldest letter that text which `number` took the place of begins with,
    /// or which it was typed before.
    fn over(&self, number: u64) -> u64 {
        self.origin.map_or(number, |origin| origin.over)
    }
}

/// The numbers of a paragraph's letters and its mark, or nothing where they
/// are not known. Not part of what the paragraph is: all are equal, and
/// look it when documents are compared by how they print.
#[derive(Clone, Default)]
pub struct Identity {
    letters: Vec<Letters>,
    /// Zero when nothing is known.
    mark: u64,
}

impl PartialEq for Identity {
    fn eq(&self, _: &Identity) -> bool {
        true
    }
}

impl Eq for Identity {}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Identity")
    }
}

impl Hash for Identity {
    fn hash<H: Hasher>(&self, _: &mut H) {}
}

impl Identity {
    /// New numbers for a paragraph with `len` bytes of text.
    pub fn new(len: usize) -> Identity {
        let first = fresh(len + 1);
        let letters = (len > 0).then_some(Letters {
            len,
            first,
            origin: None,
        });
        Identity {
            letters: letters.into_iter().collect(),
            mark: first + len as u64,
        }
    }

    pub fn is_known(&self) -> bool {
        self.mark != 0
    }

    pub fn letters(&self) -> &[Letters] {
        &self.letters
    }

    pub fn mark(&self) -> u64 {
        self.mark
    }

    /// The number of each byte of the text, in order.
    pub fn numbers(&self) -> impl Iterator<Item = u64> {
        self.letters.iter().flat_map(|l| l.first..l.end())
    }

    /// Where each byte of the text was typed, in order.
    pub fn origins(&self) -> impl Iterator<Item = Option<Origin>> {
        let origins = self.letters.iter();
        origins.flat_map(|l| std::iter::repeat_n(l.origin, l.len))
    }

    /// The first number and the length of each stretch with numbers in order.
    pub fn stretches(&self) -> impl Iterator<Item = (u64, usize)> {
        let mut letters = self.letters.iter().peekable();
        std::iter::from_fn(move || {
            let first = letters.next()?;
            let mut end = first.end();
            while let Some(next) = letters.next_if(|next| next.first == end) {
                end = next.end();
            }
            Some((first.first, (end - first.first) as usize))
        })
    }

    /// Whether these are the very same letters and mark, all known.
    pub fn is_same(&self, other: &Identity) -> bool {
        self.is_known() && self.mark == other.mark && self.stretches().eq(other.stretches())
    }

    /// Whether the same text stands for `other`: the mark is the same, and
    /// so is the place of each letter that is in both. Those in place of
    /// others were typed over them. One with a number below `newest` that is not in
    /// `other` was not: it has come back, and its place there is not known.
    pub fn stands_for(&self, other: &Identity, newest: u64) -> bool {
        if self.is_same(other) {
            return true;
        }
        let places = |identity: &Identity| {
            let mut at = 0;
            let place = |l: &Letters| {
                at += l.len;
                (at - l.len, *l)
            };
            identity.letters.iter().map(place).collect::<Vec<_>>()
        };
        let (own, others) = (places(self), places(other));
        let moved = |(at, l): &(usize, Letters)| {
            let both = |(_, o): &&(usize, Letters)| l.first < o.end() && o.first < l.end();
            let place = |at: usize, l: &Letters| at as i128 - i128::from(l.first);
            let mut shared = others.iter().filter(both);
            shared.any(|(o_at, o)| place(*at, l) != place(*o_at, o))
        };
        let returned = |(_, l): &(usize, Letters)| {
            let both = |(_, o): &(usize, Letters)| {
                let shared = o.end().min(l.end()).saturating_sub(o.first.max(l.first));
                usize::try_from(shared).unwrap_or(0)
            };
            l.first < newest && others.iter().map(both).sum::<usize>() < l.len
        };
        // Typed where the other had been deleted, it is not in its place.
        let number_at = |at: usize| {
            let i = others.partition_point(|(o_at, _)| *o_at <= at);
            let (o_at, o) = others.get(i.checked_sub(1)?)?;
            (at < o_at + o.len).then(|| o.first + (at - o_at) as u64)
        };
        let place = |number: u64| {
            let mut all = others.iter();
            let (at, o) = all.find(|(_, o)| (o.first..o.end()).contains(&number))?;
            Some(at + (number - o.first) as usize)
        };
        let beside = |(at, l): &(usize, Letters)| {
            let Some(origin) = l.origin else {
                return false;
            };
            // One that is in both has its place, wherever it was typed.
            if (0..l.len).all(|k| number_at(at + k) == Some(l.first + k as u64)) {
                return false;
            }
            let ends = [origin.near, origin.far];
            let within = |ends: &Ends| {
                let (from, to) = (place(ends.from)?, place(ends.to)?);
                Some(ends.replaced && from <= *at && at + l.len <= to + 1)
            };
            !ends.iter().find_map(within).unwrap_or(false)
        };
        let is_other = |at: &(usize, Letters)| moved(at) || returned(at) || beside(at);
        self.is_known() && self.mark == other.mark && !own.iter().any(is_other)
    }

    /// Whether this is about a paragraph with `len` bytes of text. An edit
    /// that did not go through `Paragraph` can leave it behind.
    pub fn fits(&self, len: usize) -> bool {
        self.is_known() && self.len() == len
    }

    fn len(&self) -> usize {
        self.letters.iter().map(|letters| letters.len).sum()
    }

    pub(crate) fn owned_bytes(&self) -> usize {
        self.letters.capacity() * std::mem::size_of::<Letters>()
    }

    /// The place in `letters` where the byte at `offset` begins one.
    fn cut(&mut self, offset: usize) -> usize {
        let mut at = 0;
        for i in 0..self.letters.len() {
            if at == offset {
                return i;
            }
            let whole = self.letters[i];
            if offset < at + whole.len {
                let len = offset - at;
                self.letters[i].len = len;
                self.letters.insert(i + 1, whole.after(len));
                return i + 1;
            }
            at += whole.len;
        }
        self.letters.len()
    }

    /// Text of `len` bytes was put in at `offset` of text of `old` bytes.
    pub(crate) fn insert(&mut self, offset: usize, len: usize, old: usize) {
        if !self.is_known() {
            return;
        }
        if self.len() != old {
            *self = Identity::default();
            return;
        }
        let first = fresh(len);
        let i = self.cut(offset);
        match i.checked_sub(1).map(|before| &mut self.letters[before]) {
            // Typing goes on where it was.
            Some(before) if before.end() == first && before.origin.is_none() => before.len += len,
            _ => {
                let origin = None;
                self.letters.insert(i, Letters { len, first, origin });
            }
        }
    }

    pub(crate) fn remove(&mut self, start: usize, end: usize) {
        if self.is_known() {
            let (a, b) = (self.cut(start), self.cut(end));
            self.letters.drain(a..b);
            self.tidy();
        }
    }

    /// Letters that follow each other are together, so equal texts of the
    /// same letters have equal lists.
    fn tidy(&mut self) {
        self.letters.retain(|l| l.len > 0);
        self.letters.dedup_by(|next, before| {
            let follows = before.end() == next.first && before.origin == next.origin;
            if follows {
                before.len += next.len;
            }
            follows
        });
    }

    /// The text of `other` was added at the end; the mark stays.
    pub(crate) fn append(&mut self, other: &Identity) {
        if other.is_known() {
            self.letters.extend_from_slice(&other.letters);
            self.tidy();
        } else {
            *self = Identity::default();
        }
    }

    /// The mark is that of `other` now.
    pub fn take_mark(&mut self, other: &Identity) {
        if self.is_known() && other.is_known() {
            self.mark = other.mark;
        } else {
            *self = Identity::default();
        }
    }

    pub(crate) fn swap_mark(&mut self, other: &mut Identity) {
        std::mem::swap(&mut self.mark, &mut other.mark);
    }

    /// The mark is a new one.
    pub(crate) fn renew_mark(&mut self) {
        if self.is_known() {
            self.mark = fresh(1);
        }
    }
}

/// The letters and marks of `old`, in order. A mark is one letter.
fn all_letters(old: &[Paragraph]) -> Vec<Letters> {
    let of_one = |p: &Paragraph| {
        let mark = Letters {
            len: 1,
            first: p.identity.mark,
            origin: None,
        };
        p.identity
            .letters
            .iter()
            .copied()
            .chain([mark])
            .collect::<Vec<_>>()
    };
    old.iter().flat_map(of_one).collect()
}

/// Say of the letters of `now` that a step typed, all those `since` it began,
/// where that was. `old` is what the step made `now` of.
pub(crate) fn set_origins(old: &[Paragraph], now: &mut [Paragraph], since: Since) {
    let newest = since.0;
    let is_known = |p: &Paragraph| p.identity.is_known();
    if !now.iter().any(|p| since.has_typed(p)) || !old.iter().chain(now.iter()).all(is_known) {
        return;
    }
    let was = all_letters(old);
    // Where `number` is, from place `from` on, or before it if it was moved.
    let find = |number: u64, from: usize| {
        let has = |l: &Letters| (l.first..l.end()).contains(&number);
        let after = was[from..].iter().position(has).map(|i| from + i);
        after.or_else(|| was[..from].iter().position(has))
    };
    // The letter next to `number`, which is in `was[i]`.
    let after = |i: usize, number: u64| match number + 1 < was[i].end() {
        true => Some((number + 1, i)),
        false => was.get(i + 1).map(|l| (l.first, i + 1)),
    };
    let before = |i: usize, number: u64| match number > was[i].first {
        true => Some((number - 1, i)),
        false => i.checked_sub(1).map(|i| (was[i].end() - 1, i)),
    };
    let marks: Vec<u64> = old.iter().map(|p| p.identity.mark).collect();
    let is = all_letters(now);
    // The next letter that stayed, for each stretch and the end.
    let mut next = vec![None; is.len() + 1];
    for (i, l) in is.iter().enumerate().rev() {
        let stayed = l.first < newest;
        next[i] = if stayed { Some(l.first) } else { next[i + 1] };
    }
    let (mut i, mut from, mut last) = (0, 0, None);
    for para in now {
        let letters = std::mem::take(&mut para.identity.letters);
        for l in letters {
            // What was typed right after the last letter there was can be in
            // one stretch with it.
            let kept = usize::try_from(newest.saturating_sub(l.first)).unwrap_or(l.len);
            let kept = kept.min(l.len);
            if kept > 0 {
                para.identity.letters.push(Letters { len: kept, ..l });
                last = Some(l.first + kept as u64 - 1);
            }
            if kept < l.len {
                let left = last.and_then(|n| Some((n, find(n, from)?)));
                from = left.map_or(from, |(_, i)| i);
                let right = next[i + 1].and_then(|n| Some((n, find(n, from)?)));
                let first_gone = match left {
                    Some((n, i)) => after(i, n),
                    None => was.first().map(|l| (l.first, 0)),
                };
                let last_gone = match right {
                    Some((n, i)) => before(i, n),
                    None => was.last().map(|l| (l.end() - 1, was.len() - 1)),
                };
                let is_gone = right.map(|(n, _)| n) != first_gone.map(|(n, _)| n);
                let origin = match (first_gone, last_gone) {
                    (Some(a), Some(b)) if is_gone && a.1 <= b.1 => Some(origin(&was, a, b, true)),
                    _ => right.map(|right| {
                        let start = left.filter(|(n, _)| !marks.contains(n));
                        origin(&was, start.unwrap_or((0, 0)), right, false)
                    }),
                };
                para.identity.letters.push(Letters {
                    origin,
                    ..l.after(kept)
                });
            }
            i += 1;
        }
        para.identity.tidy();
        if para.identity.mark < newest {
            last = Some(para.identity.mark);
        }
        i += 1;
    }
}

/// Where a letter is that has these two of `was` beside it or was typed over
/// them, each with its number and its place there.
fn origin(was: &[Letters], from: (u64, usize), to: (u64, usize), replaced: bool) -> Origin {
    let near = Ends {
        from: from.0,
        to: to.0,
        replaced,
    };
    let start = Ends {
        from: 0,
        to: 0,
        replaced,
    };
    let first = match from.0 {
        0 => start,
        number => was[from.1].far(number),
    };
    let last = was[to.1].far(to.0);
    let far = Ends {
        from: first.from,
        to: last.to,
        replaced: replaced && first.replaced && last.replaced,
    };
    let over = match from.0 {
        0 if replaced => 0,
        number if replaced => was[from.1].over(number),
        _ => was[to.1].over(to.0),
    };
    Origin { near, far, over }
}

impl Paragraph {
    /// Whether this is `other` and has the very same letters, as far as they
    /// are known.
    pub(crate) fn is_the_very(&self, other: &Paragraph) -> bool {
        let (a, b) = (&self.identity, &other.identity);
        self == other
            && self.bookmarks.is_same(&other.bookmarks)
            && (a.is_same(b) || !(a.is_known() || b.is_known()))
    }
}

impl Story {
    /// Whether this is `other` and has the very same letters, as far as they
    /// are known. Two stories that are equal can differ in that: a letter was
    /// deleted, and the same one typed beside it.
    pub fn is_the_very(&self, other: &Story) -> bool {
        let mut both = self.paras.iter().zip(&other.paras);
        self.paras.len() == other.paras.len() && both.all(|(a, b)| a.is_the_very(b))
    }

    /// Take the numbers of the letters of `other`, which this is a copy of,
    /// from before they had any. Nothing if the text is not the same.
    pub fn take_numbers_of(&mut self, other: &Story) {
        let has = |p: &Paragraph| p.identity.fits(p.text.len());
        let lacks = |(a, b): (&Paragraph, &Paragraph)| !has(a) && has(b);
        if !self.paras.iter().zip(&other.paras).any(lacks) || self != other {
            return;
        }
        for (own, other) in self.paras.iter_mut().zip(&other.paras) {
            if !has(own) {
                own.identity = other.identity.clone();
            }
        }
    }
}

impl Document {
    /// Give the letters and marks of the main text and of the headers and
    /// footers that have no numbers new ones, so that edits can be told from
    /// one another when they are saved into the file.
    pub fn identify_text(&mut self) {
        let identify = |story: &mut Story| {
            for para in &mut story.paras {
                if !para.identity.fits(para.text.len()) {
                    para.identity = Identity::new(para.text.len());
                }
            }
        };
        identify(&mut self.main);
        identify(&mut self.notes);
        self.for_each_stored_header_story_mut(identify);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CharProps, Position, Selection, StoryId};

    const MAIN: StoryId = StoryId::Main;

    fn doc(text: &str) -> Document {
        let mut doc = crate::text::from_plain_text(text);
        doc.identify_text();
        doc
    }

    /// The number of each byte, and of each mark, in order.
    fn numbers(doc: &Document) -> Vec<Vec<u64>> {
        let paras = doc.main.paras.iter();
        paras
            .map(|p| {
                assert!(p.identity.fits(p.text.len()), "{:?}", p.text);
                let letters = p.identity.numbers();
                letters.chain([p.identity.mark()]).collect()
            })
            .collect()
    }

    #[test]
    fn letters_keep_their_numbers_through_edits() {
        let mut d = doc("Same\nSame\nEnd");
        let was = numbers(&d);
        let at = Position::new;
        d.delete(MAIN, at(0, 0), at(1, 0));
        assert_eq!(numbers(&d), was[1..]);
        let mut d = doc("Same\nSame\nEnd");
        let was = numbers(&d);
        d.delete(MAIN, at(1, 0), at(2, 0));
        assert_eq!(numbers(&d), [was[0].clone(), was[2].clone()]);

        // A split gives the first half a new mark, one at the end the second.
        let mut d = doc("Same");
        let was = numbers(&d)[0].clone();
        d.split_paragraph(MAIN, at(0, 2));
        let is = numbers(&d);
        assert_eq!((&is[0][..2], &is[1][..]), (&was[..2], &was[2..]));
        assert!(!was.contains(&is[0][2]));
        d.delete(MAIN, at(0, 2), at(1, 0));
        assert_eq!(numbers(&d)[..], std::slice::from_ref(&was)[..]);
        d.split_paragraph(MAIN, at(0, 4));
        assert_eq!(numbers(&d)[0], was);
        assert!(!was.contains(&numbers(&d)[1][0]));
    }

    #[test]
    fn undo_gives_numbers_back_and_typing_does_not() {
        let mut d = doc("aaa");
        let was = numbers(&d);
        let caret = Selection::caret(Position::new(0, 2));
        d.begin("Delete", caret);
        d.delete(MAIN, Position::new(0, 1), Position::new(0, 2));
        d.commit(caret);
        assert_eq!(numbers(&d)[0], [was[0][0], was[0][2], was[0][3]]);
        let gone = d.clone();
        d.undo();
        assert_eq!(numbers(&d), was);
        d.redo();
        assert_eq!(numbers(&d), numbers(&gone));
        d.insert_text(MAIN, Position::new(0, 1), "a", CharProps::default());
        assert_eq!(d.main.paras[0].text, "aaa");
        assert_ne!(numbers(&d), was);
    }

    /// The header or notes pane gives its text back by it.
    #[test]
    fn a_story_of_other_letters_is_not_the_very_same() {
        let was = doc("aa");
        let mut d = was.clone();
        assert!(d.main.is_the_very(&was.main));
        d.delete(MAIN, Position::new(0, 0), Position::new(0, 1));
        d.insert_text(MAIN, Position::new(0, 1), "a", CharProps::default());
        assert!(d.main == was.main && !d.main.is_the_very(&was.main));
        let mut to = was.clone();
        to.set_story(MAIN, d.main.clone());
        assert!(to.main.is_the_very(&d.main));
        // In a document of no file none are known.
        let plain = crate::text::from_plain_text("aa").main;
        assert!(plain.is_the_very(&plain.clone()) && !plain.is_the_very(&was.main));
        // A copy from before the file was saved is told them.
        let mut copy = plain.clone();
        copy.take_numbers_of(&was.main);
        assert!(copy.is_the_very(&was.main));
        // One that has them keeps its own.
        let mut moved = d.main.clone();
        moved.take_numbers_of(&was.main);
        assert!(moved.is_the_very(&d.main));
    }

    #[test]
    fn a_copy_is_not_what_it_was_copied_from() {
        let mut d = doc("One\nTwo");
        let at = Position::new;
        let copy = d.copy(MAIN, at(0, 0), at(1, 0));
        d.insert_fragment(MAIN, at(1, 0), &copy);
        assert_eq!(d.main.paras[1].text, "One");
        let mut all: Vec<u64> = numbers(&d).concat();
        let count = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), count);
    }

    #[test]
    fn the_same_text_stands_for_another_where_it_replaced_it() {
        let d = doc("aba");
        let was = &d.main.paras[0];
        let newest = newest();
        let mut is = was.clone();
        let plain = CharProps::default();
        is.remove(1, 2);
        is.insert(1, "b", plain);
        assert!(!is.identity.is_same(&was.identity));
        assert!(is.identity.stands_for(&was.identity, newest));
        // The last letter is now the first.
        is.remove(0, 2);
        is.insert(1, "ba", plain);
        assert_eq!(is, *was);
        assert!(!is.identity.stands_for(&was.identity, newest));
        // What was taken out again leaves no trace.
        let mut is = was.clone();
        is.insert(1, "x", plain);
        is.remove(1, 2);
        assert!(is.identity.is_same(&was.identity));
        // A letter that is back from before takes the place of no other.
        let before = doc("aa").main.paras.remove(0);
        let (mut first, mut second) = (before.clone(), before);
        first.remove(0, 1);
        second.remove(1, 2);
        assert_eq!(first, second);
        let later = super::newest();
        assert!(first.identity.stands_for(&second.identity, 0));
        assert!(!first.identity.stands_for(&second.identity, later));
    }

    #[test]
    fn text_changed_behind_its_back_is_not_known() {
        let mut d = doc("One");
        d.main.paras[0].text = "Other".into();
        assert!(!d.main.paras[0].identity.fits(5));
    }
}
