//! Shares edited text out among the pieces the text stands in in the file.
//! Word often divides a paragraph into several runs, some that look alike
//! to Quill, so what stays keeps its own piece and what is new goes to the
//! piece it replaces or follows. A paragraph's mark is a letter and a piece
//! too, so paragraphs that are split or joined are shared out like the rest.

use super::bookmarks::Zones;
use super::source::Within;
use quill_core::identity::Origin;
use quill_core::props::CharProps;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// A character of the text, or the mark that ends a paragraph.
#[derive(Clone, Copy, Debug)]
pub(super) struct Letter {
    pub c: char,
    pub look: Look,
    /// The file has a run to copy that gives text this look, so the letter
    /// can have a run of its own.
    pub own_run: bool,
    /// Which letter it is (`quill_core::identity`), or 0 if not known.
    pub id: u64,
    /// Where it was typed, if it is known and not in the file.
    pub origin: Option<Origin>,
    /// The zones it can be in, if the document says that itself (`bookmarks`).
    pub zones: Option<Zones>,
}

/// How a letter looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Look {
    Text(CharProps),
    /// The mark of a paragraph, with a number for the paragraph's format.
    Mark(usize),
}

impl PartialEq for Letter {
    fn eq(&self, other: &Letter) -> bool {
        self.c == other.c && self.look == other.look && self.id == other.id
    }
}

impl Letter {
    pub fn is_mark(&self) -> bool {
        matches!(self.look, Look::Mark(_))
    }
}

/// Above this many steps, a changed stretch is taken as replaced whole.
pub(super) const MOST_STEPS: usize = 4_000_000;

/// Some old text and the new text in its place, as places in the letters
/// of each. Either can be empty.
#[derive(Clone, Debug, PartialEq)]
struct Change {
    old: Range<usize>,
    new: Range<usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Kind {
    #[default]
    Text,
    /// A tab, a break or a special hyphen, with a place for text beside it.
    Character,
    /// The same for a picture or the mark of a note, which stays or goes as a
    /// whole.
    Thing,
    /// A field or the like. It stays or goes as a whole, and text beside it
    /// has a run of its own.
    Apart,
    /// What no text can be put beside.
    Closed,
    /// The mark of a paragraph. There can be runs before it.
    Mark,
}

impl Kind {
    /// Whether what is in it stays in it, all or none.
    fn is_whole(self) -> bool {
        matches!(self, Kind::Thing | Kind::Apart | Kind::Closed)
    }
}

/// What is known of a piece before it is edited.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Piece {
    /// The number of its letters.
    pub letters: usize,
    pub kind: Kind,
    pub within: Within,
    /// The look text would have in it, if it has none.
    pub empty_look: Option<CharProps>,
    /// It has none because it was made for new text.
    pub is_made: bool,
    /// It is a comment and its words.
    pub is_comment: bool,
    /// It has a field of a form.
    pub is_form: bool,
}

/// Why letters cannot be shared out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unshared {
    /// Some of the new text has the look of no piece there, or text that
    /// stays changed its look or would leave its bookmark or link.
    NoPlace,
    /// The new text could have come about in several ways, and they give
    /// different pieces the letters.
    Unclear,
    /// There is new text where a field of a form was, which would go.
    TypedOver,
}

/// Where the new letters go.
#[derive(Debug)]
pub(super) struct Shares {
    /// The piece of each, going forward.
    pub homes: Vec<usize>,
    /// The old letter each is, if it was there.
    pub kept: Vec<Option<usize>>,
}

/// The piece for each letter of `is`, which `was` became. `pieces` make up
/// `was`. The piece of a tab or the like can have text beside that, and a
/// mark's can have text before it and whole paragraphs after it. The letters
/// are all known by number, or none is.
pub(super) fn shared_out(
    was: &[Letter],
    is: &[Letter],
    pieces: &[Piece],
) -> Result<Shares, Unshared> {
    let pieces = Pieces::new(was, pieces).ok_or(Unshared::NoPlace)?;
    let changes = changes(was, is);
    if pieces.is_unclear(was, is, &changes) || pieces.is_by_comment(&changes) {
        return Err(Unshared::Unclear);
    }
    if pieces.is_form_typed_over(was, is, &changes) {
        return Err(Unshared::TypedOver);
    }
    let homes = pieces.homes(was, is, &changes).ok_or(Unshared::NoPlace)?;
    let kept = kept_by(&changes, was.len(), is.len());
    if was.iter().chain(is).any(|letter| letter.id == 0) {
        // The other way to take the same edit: letters that could be one or
        // another are the later ones.
        let later = mirrored(&changes_by_word(&reversed(was), &reversed(is)), was, is);
        let clear = later == changes
            || pieces.homes(was, is, &later).as_ref() == Some(&homes)
                && pieces.are_alike(was, is, &kept, &kept_by(&later, was.len(), is.len()));
        if !clear {
            return Err(Unshared::Unclear);
        }
    }
    Ok(Shares { homes, kept })
}

fn reversed(letters: &[Letter]) -> Vec<Letter> {
    letters.iter().rev().copied().collect()
}

/// `changes` between the two texts read backwards, for these read forward.
fn mirrored(changes: &[Change], was: &[Letter], is: &[Letter]) -> Vec<Change> {
    let turned = |at: &Range<usize>, len: usize| len - at.end..len - at.start;
    let turned = changes.iter().rev().map(|change| Change {
        old: turned(&change.old, was.len()),
        new: turned(&change.new, is.len()),
    });
    turned.collect()
}

/// The old letter each new one is, if `changes` leave it alone.
fn kept_by(changes: &[Change], was: usize, is: usize) -> Vec<Option<usize>> {
    let mut kept = vec![None; is];
    for (old, new) in kept_letters(changes, was) {
        if let Some(kept) = kept.get_mut(new) {
            *kept = Some(old);
        }
    }
    kept
}

/// The letters that `changes` leave alone, as places in the old and new.
fn kept_letters(changes: &[Change], end: usize) -> impl Iterator<Item = (usize, usize)> {
    let starts = changes
        .iter()
        .map(|change| (change.old.end, change.new.end));
    let ends = changes.iter().map(|change| change.old.start).chain([end]);
    let kept = [(0, 0)].into_iter().chain(starts).zip(ends);
    kept.flat_map(|((old, new), end)| (old..end).zip(new..))
}

/// Whether `change` gives text that was there another look: a word, or all
/// of the letters it takes out or puts in. Known letters say it themselves.
fn looks_changed(was: &[Letter], is: &[Letter], change: &Change) -> bool {
    let (old, new) = (&was[change.old.clone()], &is[change.new.clone()]);
    if old.iter().chain(new).all(|letter| letter.id != 0) {
        let looks: HashMap<u64, Look> = old.iter().map(|l| (l.id, l.look)).collect();
        let mut text = new.iter().filter(|letter| !letter.is_mark());
        return text.any(|l| looks.get(&l.id).is_some_and(|look| *look != l.look));
    }
    let shorter = old.len().min(new.len());
    let same = |(a, b): &(&Letter, &Letter)| a.c == b.c;
    let start = old.iter().zip(new).take_while(same).count();
    let ends = old.iter().rev().zip(new.iter().rev());
    let end = ends.take_while(same).count().min(shorter - start);
    let stayed = old.iter().zip(new).take(start);
    let mut stayed = stayed.chain(old.iter().rev().zip(new.iter().rev()).take(end));
    if start + end == shorter && stayed.any(|(a, b)| a.look != b.look) {
        return true;
    }
    let mut had: HashMap<String, Vec<Vec<Look>>> = HashMap::new();
    for (word, look) in whole_words(was, &change.old) {
        let looks = had.entry(word).or_default();
        if !looks.contains(&look) {
            looks.push(look);
        }
    }
    whole_words(is, &change.new).iter().any(|(word, look)| {
        let looks = had.get(word);
        looks.is_some_and(|looks| looks.iter().any(|had| had != look))
    })
}

/// Whether some of `text`, which stood together, is in `letters`, however it
/// looks. If its letters are not known, all of it has to be.
fn has_any(letters: &[Letter], text: &[Letter]) -> bool {
    if text.iter().all(|letter| letter.id != 0) {
        let numbers: HashSet<u64> = text.iter().map(|letter| letter.id).collect();
        return letters.iter().any(|letter| numbers.contains(&letter.id));
    }
    let same = |some: &[Letter]| some.iter().zip(text).all(|(a, b)| a.c == b.c);
    letters.windows(text.len()).any(same)
}

/// Whether `letter` is text that is not one of `old`.
fn is_typed(letter: &Letter, old: &[Letter]) -> bool {
    !letter.is_mark() && (letter.id == 0 || old.iter().all(|other| other.id != letter.id))
}

/// The words that `range` has any of, whole, with the look of each letter.
fn whole_words(letters: &[Letter], range: &Range<usize>) -> Vec<(String, Vec<Look>)> {
    let in_word = |i: &usize| letters[*i].c.is_alphanumeric();
    let start = range.start - (0..range.start).rev().take_while(in_word).count();
    let end = range.end + (range.end..letters.len()).take_while(in_word).count();
    letters[start..end]
        .split(|letter| !letter.c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| word.iter().map(|letter| (letter.c, letter.look)).unzip())
        .collect()
}

/// Some new letters that look the same, and the only zone they can go in, if
/// it is known where they were typed.
struct Stretch<'a> {
    letters: &'a [Letter],
    zone: Option<usize>,
}

/// What is known of the zone that a letter was typed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Typed {
    In(usize),
    /// The letters it was typed beside are gone.
    Unclear,
    /// It is an old one, or nothing is said of it.
    Unsaid,
}

/// The pieces of some paragraphs, in order.
struct Pieces<'a> {
    pieces: &'a [Piece],
    /// The piece that each old letter is in, by number.
    by_number: HashMap<u64, usize>,
    /// The letters each holds. Some hold none.
    held: Vec<Range<usize>>,
}

impl Pieces<'_> {
    fn new<'a>(was: &[Letter], pieces: &'a [Piece]) -> Option<Pieces<'a>> {
        let mut at = 0;
        let held = pieces.iter().map(|piece| {
            at += piece.letters;
            at - piece.letters..at
        });
        let held = held.collect();
        let mut pieces = Pieces {
            pieces,
            by_number: HashMap::new(),
            held,
        };
        // Without a bookmark or link there is one zone.
        let zone = |piece: &Piece| piece.within.zone;
        let is_one = pieces.pieces.windows(2).all(|p| zone(&p[0]) == zone(&p[1]));
        if !is_one {
            let known = was.iter().enumerate().filter(|(_, letter)| letter.id != 0);
            let by_number = known.filter_map(|(i, l)| Some((l.id, pieces.holding(i)?)));
            pieces.by_number = by_number.collect();
        }
        (at == was.len()).then_some(pieces)
    }

    /// The zone `letter` was typed in. Between two it is the one that both are
    /// in. At the start of a bookmark it is in that, and else in the one with
    /// fewer around it: text at the end of a bookmark is not part of it.
    fn typed_in(&self, letter: &Letter) -> Typed {
        match letter.zones {
            Some((first, last)) if first == last => Typed::In(first),
            // Which side of the edges between is for the letters to say.
            Some((first, last)) => match self.typed_beside(letter) {
                Typed::In(zone) => Typed::In(zone.clamp(first, last)),
                unsaid => unsaid,
            },
            None => self.typed_beside(letter),
        }
    }

    /// The same by the letters it was typed between alone.
    fn typed_beside(&self, letter: &Letter) -> Typed {
        let Some(origin) = letter.origin else {
            return Typed::Unsaid;
        };
        if self.by_number.is_empty() || self.by_number.contains_key(&letter.id) {
            return Typed::Unsaid;
        }
        let piece = |number: u64| Some(&self.pieces[*self.by_number.get(&number)?]);
        let side = |near: u64, far: u64| piece(near).or_else(|| piece(far));
        let (near, far) = (origin.near, origin.far);
        let Some(next) = side(near.to, far.to) else {
            return Typed::Unclear;
        };
        let to = next.within;
        // Text in place of some other is in no bookmark that only the end of that
        // was in.
        let first = side(if near.replaced { near.from } else { near.to }, origin.over);
        if near.from == 0 {
            let outer = first.filter(|first| first.within.depth < to.depth);
            return Typed::In(outer.unwrap_or(next).within.zone);
        }
        let enters = |from: Within| {
            next.kind != Kind::Closed
                && from.enters(to)
                && first.is_some_and(|first| from.enters(first.within))
        };
        match side(near.from, far.from).map(|piece| piece.within) {
            Some(from) if enters(from) => Typed::In(to.zone),
            Some(from) if from.depth <= to.depth => Typed::In(from.zone),
            Some(_) => Typed::In(to.zone),
            None if far.from == 0 => Typed::In(to.zone),
            None => Typed::Unclear,
        }
    }

    /// Whether some new letter could be in a bookmark or not.
    fn is_unclear(&self, was: &[Letter], is: &[Letter], changes: &[Change]) -> bool {
        changes.iter().any(|change| {
            let beside = change.old.start.saturating_sub(1)..(change.old.end + 1).min(was.len());
            let mut zones = beside.filter_map(|i| Some(self.pieces[self.holding(i)?].within.zone));
            let first = zones.next();
            let mut new = is[change.new.clone()].iter();
            zones.any(|zone| Some(zone) != first)
                && new.any(|letter| self.typed_in(letter) == Typed::Unclear)
        })
    }

    /// Whether there is new text right beside a comment, which can be meant for
    /// its words or not.
    fn is_by_comment(&self, changes: &[Change]) -> bool {
        let all = self.pieces.iter().zip(&self.held);
        let mut comments = all.filter(|(piece, _)| piece.is_comment);
        comments.any(|(_, held)| {
            let is_beside = |change: &Change| {
                !change.new.is_empty()
                    && change.old.start <= held.end
                    && change.old.end >= held.start
            };
            changes.iter().any(is_beside)
        })
    }

    /// Whether there is new text in the place of all the text of a field of a
    /// form. The field would go with the text it had, though a person who fills
    /// it in means the new text to be in it.
    fn is_form_typed_over(&self, was: &[Letter], is: &[Letter], changes: &[Change]) -> bool {
        let all = self.pieces.iter().zip(&self.held);
        let mut forms = all.filter(|(piece, held)| piece.is_form && !held.is_empty());
        forms.any(|(_, held)| {
            let covers =
                |change: &&Change| change.old.start <= held.start && held.end <= change.old.end;
            let change = changes.iter().find(covers);
            change.is_some_and(|change| {
                let (old, new) = (&was[change.old.clone()], &is[change.new.clone()]);
                !has_any(is, &was[held.clone()]) && new.iter().any(|l| is_typed(l, old))
            })
        })
    }

    /// The stretches of `letters` that look the same and go in one zone.
    fn stretches<'l>(&self, letters: &'l [Letter]) -> Vec<Stretch<'l>> {
        let zone = |letter: &Letter| match self.typed_in(letter) {
            Typed::In(zone) => Some(zone),
            Typed::Unclear | Typed::Unsaid => None,
        };
        let alike = |a: &Letter, b: &Letter| a.look == b.look && zone(a) == zone(b);
        let stretches = letters.chunk_by(alike).map(|letters| Stretch {
            letters,
            zone: zone(&letters[0]),
        });
        stretches.collect()
    }

    fn holding(&self, letter: usize) -> Option<usize> {
        let i = self.held.partition_point(|held| held.end <= letter);
        (i < self.held.len()).then_some(i)
    }

    /// The piece each letter of `is` goes in once `changes` are made.
    fn homes(&self, was: &[Letter], is: &[Letter], changes: &[Change]) -> Option<Vec<usize>> {
        let homes = self.with_changes(was, is, changes);
        let homes = homes.filter(|homes| self.stay_within(changes, homes));
        let homes = homes.or_else(|| {
            // Words that stayed by chance can stand between the new text and
            // the pieces it came from. Take all of it as one change, unless
            // some word only changed its look.
            let (first, last) = (changes.first()?, changes.last()?);
            let whole = Change {
                old: first.old.start..last.old.end,
                new: first.new.start..last.new.end,
            };
            let only_text = !changes.iter().any(|change| looks_changed(was, is, change));
            only_text
                .then(|| self.with_changes(was, is, &[whole]))
                .flatten()
                .filter(|homes| self.stay_within(changes, homes))
        })?;
        (homes.len() == is.len()).then_some(homes)
    }

    /// Whether it makes no difference if a new letter is the old one that
    /// `one` says or that `other` says, or any like them in between.
    fn are_alike(
        &self,
        was: &[Letter],
        is: &[Letter],
        one: &[Option<usize>],
        other: &[Option<usize>],
    ) -> bool {
        let mut both = is.iter().zip(one.iter().zip(other));
        both.all(|(letter, ends)| match ends {
            (&Some(a), &Some(b)) if a != b => {
                let home = self.holding(a);
                let mut like = (a.min(b)..=a.max(b)).filter(|&old| was[old] == *letter);
                like.all(|old| self.holding(old) == home)
            }
            _ => true,
        })
    }

    /// Whether the letters that `changes` leave alone are still between the
    /// same edges of bookmarks and links, given each new letter's piece.
    fn stay_within(&self, changes: &[Change], homes: &[usize]) -> bool {
        let zone = |piece: usize| self.pieces[piece].within.zone;
        // Text by a mark is in a new run, without all that its own can have.
        let is_mark = |piece: usize| self.pieces[piece].kind == Kind::Mark;
        let end = self.held.last().map_or(0, |held| held.end);
        let is_whole = |piece: usize| self.pieces[piece].kind.is_whole();
        kept_letters(changes, end).all(|(old, new)| match (self.holding(old), homes.get(new)) {
            (Some(was), Some(&is)) if is_whole(was) || is_whole(is) => was == is,
            (Some(was), Some(&is)) => zone(was) == zone(is) && (is_mark(was) || !is_mark(is)),
            _ => false,
        })
    }

    /// Whether old letter `letter` is in a piece that stays or goes as one.
    fn is_in_whole(&self, letter: usize) -> bool {
        let piece = self.holding(letter);
        piece.is_some_and(|i| self.pieces[i].kind.is_whole())
    }

    /// The piece each letter of `is` goes in once `changes`, which are in
    /// order and apart, are made.
    fn with_changes(
        &self,
        was: &[Letter],
        is: &[Letter],
        changes: &[Change],
    ) -> Option<Vec<usize>> {
        let mut homes = Vec::with_capacity(is.len());
        let mut done = 0;
        for (n, change) in changes.iter().enumerate() {
            let next = changes.get(n + 1).map_or(was.len(), |next| next.old.start);
            let mut wide = change.clone();
            let mut step = 1;
            let (places, found) = loop {
                let places = self.places(was, &wide.old);
                if let Some(found) = best(&self.stretches(&is[wide.new.clone()]), &places) {
                    break (places, found);
                }
                // Text put in before a letter like its own first one could as
                // well go after it, which may be in another piece. Take in
                // more of what stays on both sides, until the pieces fit.
                let can_move = |letter: &usize| !self.is_in_whole(*letter);
                let before = (done..wide.old.start).rev().take(step);
                let before = before.take_while(can_move).count();
                let after = (wide.old.end..next).take(step);
                let after = after.take_while(can_move).count();
                if before + after == 0 {
                    return None;
                }
                wide.old = wide.old.start - before..wide.old.end + after;
                wide.new = wide.new.start - before..wide.new.end + after;
                step *= 2;
            };
            // A word in the look of a piece beside it is a change of look,
            // to be refused like any other.
            let moved = |&i: &usize| places[i].cost > 0 || places[i].fits != Fits::Look;
            if found.iter().any(moved) && looks_changed(was, is, change) {
                return None;
            }
            homes.extend((done..wide.old.start).filter_map(|letter| self.holding(letter)));
            done = wide.old.end;
            for (stretch, i) in self.stretches(&is[wide.new]).into_iter().zip(found) {
                homes.extend(stretch.letters.iter().map(|_| places[i].piece));
            }
        }
        homes.extend((done..was.len()).filter_map(|letter| self.holding(letter)));
        Some(homes)
    }

    /// Where text in place of the letters `old` can go, in order.
    fn places(&self, was: &[Letter], old: &Range<usize>) -> Vec<Place> {
        let depth = |piece: Option<usize>| piece.map(|i| self.pieces[i].within.depth);
        let before = old.start.checked_sub(1).and_then(|i| self.holding(i));
        let after = self.holding(old.end);
        // Text at the end of a bookmark or link is not part of it, if there
        // is a piece outside to put it in.
        let leaves = depth(after).is_some_and(|after| Some(after) < depth(before));
        let beside = |piece: Option<usize>, cost: usize| match piece {
            Some(i) if matches!(self.pieces[i].kind, Kind::Character | Kind::Thing) => cost + 3,
            _ => cost,
        };
        let mut places = Vec::new();
        let mut add = |letter: usize, cost| {
            if let (Some(piece), Some(held)) = (self.holding(letter), was.get(letter)) {
                let kind = self.pieces[piece].kind;
                if kind == Kind::Closed || kind.is_whole() && cost == 0 {
                    return;
                }
                let mut look = held.look;
                if let (Kind::Thing, Look::Text(look)) = (kind, &mut look) {
                    // Only the letter that stands for it is the object.
                    look.object = 0;
                }
                let place = Place {
                    piece,
                    zone: self.pieces[piece].within.zone,
                    look,
                    fits: match kind {
                        Kind::Mark => Fits::Mark,
                        Kind::Apart => Fits::OwnRun,
                        _ => Fits::Look,
                    },
                    cost,
                };
                if places.last() != Some(&place) {
                    places.push(place);
                }
            }
        };
        if let Some(before) = old.start.checked_sub(1) {
            add(
                before,
                beside(self.holding(before), if leaves { 3 } else { 2 }),
            );
        }
        old.clone().for_each(|letter| add(letter, 0));
        add(old.end, beside(after, if leaves { 2 } else { 3 }));
        // New text is not put in a bookmark that was left without any.
        let outside = [before, after].into_iter().filter_map(depth);
        let outside = outside.min();
        let empty = self.held.iter().zip(self.pieces).enumerate();
        places.extend(empty.filter_map(|(piece, (held, known))| {
            let here = held.is_empty() && (old.start..=old.end).contains(&held.start);
            here.then_some(Place {
                piece,
                zone: known.within.zone,
                look: Look::Text(known.empty_look?),
                fits: Fits::Look,
                cost: match known.is_made {
                    true => 1,
                    false if outside < Some(known.within.depth) => 12,
                    false => 4,
                },
            })
        }));
        places.sort_by_key(|place| place.piece);
        places
    }
}

/// What can go in a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fits {
    /// Text of its look.
    Look,
    /// Text that can have a run of its own.
    OwnRun,
    /// The same, and the marks of paragraphs.
    Mark,
}

/// A piece that text can go into.
#[derive(Debug, PartialEq)]
struct Place {
    piece: usize,
    zone: usize,
    look: Look,
    fits: Fits,
    /// Less is better: 0 holds text that is replaced, 1 was made for new
    /// text, 2 and 3 are the pieces beside the text, more if they are not
    /// text,
    /// 4 is a piece without text, and 12 is one in a bookmark that the text
    /// is beside.
    cost: usize,
}

impl Place {
    /// What it costs to put letters like `letter` here, if they fit.
    fn cost_of(&self, letter: &Letter) -> Option<usize> {
        const NEW_RUN: usize = 4;
        match (letter.look, self.look) {
            (Look::Mark(_), _) if self.fits == Fits::OwnRun => None,
            (Look::Text(_), _) if self.fits == Fits::OwnRun => {
                letter.own_run.then_some(self.cost + NEW_RUN)
            }
            (Look::Mark(_), Look::Mark(_)) => Some(self.cost),
            // A new mark divides a run only if text after it stays in that.
            (Look::Mark(_), Look::Text(_)) => Some(self.cost + 1),
            (Look::Text(_), Look::Mark(_)) => letter.own_run.then_some(self.cost + NEW_RUN),
            (Look::Text(is), Look::Text(place)) => (is == place).then_some(self.cost),
        }
    }
}

/// For each stretch of `looks`, a place that fits it. The places go forward with
/// the text and cost the least, the first of equals. None when there are
/// no such places.
fn best(looks: &[Stretch], places: &[Place]) -> Option<Vec<usize>> {
    if looks.len().saturating_mul(places.len()) > MOST_STEPS {
        return None;
    }
    // `least[k][i]`: the cost from the look `k` on with places from `i` on,
    // and the place the look `k` takes.
    let mut least = vec![vec![None; places.len() + 1]; looks.len()];
    for k in (0..looks.len()).rev() {
        for i in (0..places.len()).rev() {
            let place = &places[i];
            let rest = match least.get(k + 1) {
                Some(next) => next[i].map(|(cost, _)| cost),
                None => Some(0),
            };
            let is_there = looks[k].zone.is_none_or(|zone| zone == place.zone);
            let own = is_there
                .then(|| place.cost_of(&looks[k].letters[0]))
                .flatten();
            let taken = rest.zip(own).map(|(rest, own)| (rest + own, i));
            let later = least[k][i + 1];
            least[k][i] = match (taken, later) {
                (Some(a), Some(b)) if b.0 < a.0 => Some(b),
                (Some(a), _) => Some(a),
                (None, later) => later,
            };
        }
    }
    let mut at = 0;
    least
        .iter()
        .map(|costs| {
            at = costs[at]?.1;
            Some(at)
        })
        .collect()
}

/// How `is` differs from `was`, in order.
fn changes(was: &[Letter], is: &[Letter]) -> Vec<Change> {
    if was.iter().chain(is).any(|letter| letter.id == 0) {
        return changes_by_word(was, is);
    }
    let places: HashMap<u64, usize> = was.iter().enumerate().map(|(i, l)| (l.id, i)).collect();
    let mut out = Vec::new();
    let (mut a, mut b) = (0, 0);
    let mut add = |old: Range<usize>, new: Range<usize>| {
        if !old.is_empty() || !new.is_empty() {
            out.push(Change { old, new });
        }
    };
    for (j, letter) in is.iter().enumerate() {
        let stayed = places.get(&letter.id).filter(|&&i| was[i] == *letter);
        // A letter moved to before one that stayed is as good as new.
        if let Some(&i) = stayed.filter(|&&i| i >= a) {
            add(a..i, b..j);
            (a, b) = (i + 1, j + 1);
        }
    }
    add(a..was.len(), b..is.len());
    out
}

/// `changes` for letters not known by number. Compared by the word, so ones
/// that two words happen to share do not tie the new one to the old one's
/// place.
fn changes_by_word(was: &[Letter], is: &[Letter]) -> Vec<Change> {
    let all = Change {
        old: 0..was.len(),
        new: 0..is.len(),
    };
    let Some(middle) = trimmed(was, is, all) else {
        return Vec::new();
    };
    let words = |letters: &[Letter], range: &Range<usize>| -> Vec<Range<usize>> {
        let mut at = range.start;
        letters[range.clone()]
            .chunk_by(|a, b| a.c.is_alphanumeric() && b.c.is_alphanumeric())
            .map(|word| {
                at += word.len();
                at - word.len()..at
            })
            .collect()
    };
    let (old, new) = (words(was, &middle.old), words(is, &middle.new));
    if old.len().saturating_mul(new.len()) > MOST_STEPS {
        return vec![middle];
    }
    let mut out = Vec::new();
    let (mut a, mut b) = (middle.old.start, middle.new.start);
    let mut add = |change| out.extend(trimmed(was, is, change));
    for (i, j) in common(&old, &new, |x, y| was[x.clone()] == is[y.clone()]) {
        add(Change {
            old: a..old[i].start,
            new: b..new[j].start,
        });
        (a, b) = (old[i].end, new[j].end);
    }
    add(Change {
        old: a..middle.old.end,
        new: b..middle.new.end,
    });
    out
}

/// `change` without the letters at its ends that are the same in both.
/// None when nothing is left.
fn trimmed(was: &[Letter], is: &[Letter], change: Change) -> Option<Change> {
    let Change { mut old, mut new } = change;
    while !old.is_empty() && !new.is_empty() && was[old.start] == is[new.start] {
        old.start += 1;
        new.start += 1;
    }
    while !old.is_empty() && !new.is_empty() && was[old.end - 1] == is[new.end - 1] {
        old.end -= 1;
        new.end -= 1;
    }
    (!old.is_empty() || !new.is_empty()).then_some(Change { old, new })
}

/// The places in `a` and `b` of the longest list of items they share in
/// the same order.
pub(super) fn common<T>(a: &[T], b: &[T], same: impl Fn(&T, &T) -> bool) -> Vec<(usize, usize)> {
    // `longest[i * width + j]` is for the items from `i` and `j` on.
    let width = b.len() + 1;
    let mut longest = vec![0u32; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            longest[i * width + j] = if same(&a[i], &b[j]) {
                longest[(i + 1) * width + j + 1] + 1
            } else {
                longest[(i + 1) * width + j].max(longest[i * width + j + 1])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < a.len() && j < b.len() {
        if same(&a[i], &b[j]) {
            out.push((i, j));
            (i, j) = (i + 1, j + 1);
        } else if longest[(i + 1) * width + j] >= longest[i * width + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The letters of `texts`, one piece each. A star before one makes it
    /// bold, and "|" is the mark of a paragraph.
    fn text(texts: &[&str]) -> (Vec<Letter>, Vec<Piece>) {
        let (mut letters, mut pieces) = (Vec::new(), Vec::new());
        for piece in texts {
            let text = piece.trim_start_matches('*');
            let look = CharProps {
                bold: piece.starts_with('*'),
                ..CharProps::default()
            };
            letters.extend(text.chars().map(|c| Letter {
                c,
                look: match c {
                    '|' => Look::Mark(0),
                    _ => Look::Text(look),
                },
                own_run: false,
                origin: None,
                zones: None,
                id: 0,
            }));
            pieces.push(Piece {
                letters: text.chars().count(),
                kind: match text {
                    "\t" => Kind::Character,
                    "|" => Kind::Mark,
                    _ => Kind::Text,
                },
                ..Piece::default()
            });
        }
        (letters, pieces)
    }

    fn out(was: &[Letter], is: &[Letter], pieces: &[Piece]) -> Option<Vec<String>> {
        let mut out = vec![String::new(); pieces.len()];
        let shares = shared_out(was, is, pieces).ok()?;
        for (home, letter) in shares.homes.into_iter().zip(is) {
            out[home].push(letter.c);
        }
        Some(out)
    }

    /// Number the letters, taking as little as can be to have changed, and
    /// each that could be one of several for the first.
    fn number(old: &mut [Letter], new: &mut [Letter]) {
        let kept = kept_by(&changes_by_word(old, new), old.len(), new.len());
        for (letter, id) in old.iter_mut().zip(1..) {
            letter.id = id;
        }
        for (n, (letter, kept)) in new.iter_mut().zip(kept).enumerate() {
            letter.id = kept.map_or(1_000_000 + n as u64, |i| old[i].id);
        }
    }

    fn shared(old: &[&str], new: &[&str]) -> Option<Vec<String>> {
        let ((mut old, pieces), (mut new, _)) = (text(old), text(new));
        number(&mut old, &mut new);
        out(&old, &new, &pieces)
    }

    #[test]
    fn marks_split_and_join_where_they_stand() {
        for (old, new, expected) in [
            (
                &["one two", "|"][..],
                &["one| two|"][..],
                &["one| two", "|"][..],
            ),
            (&["one", "|"], &["one||"], &["one", "||"]),
            (&["one", "|"], &["one more|new|"], &["one more|new", "|"]),
            (
                &["one", "|", "*two", "|"],
                &["one", "*two", "|"],
                &["one", "", "two", "|"],
            ),
            (
                &["one", "|", "two", "|"],
                &["on", "o|"],
                &["on", "", "o", "|"],
            ),
        ] {
            let expected: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
            assert_eq!(shared(old, new), Some(expected), "{old:?} to {new:?}");
        }
        // Text in an empty paragraph needs a run of its own.
        assert_eq!(shared(&["|"], &["a|"]), None);
        let ((old, pieces), (mut new, _)) = (text(&["|"]), text(&["a|"]));
        new[0].own_run = true;
        assert_eq!(out(&old, &new, &pieces), Some(vec!["a|".into()]));
    }

    #[test]
    fn text_goes_to_the_piece_it_replaces_or_follows() {
        for (old, new, expected) in [
            // At a boundary between pieces that look alike: the one before.
            (
                &["one ", "two"][..],
                &["one new two"][..],
                &["one new ", "two"][..],
            ),
            (&["one", " two"], &["zone two"], &["zone", " two"]),
            // Two edits, each in its own piece, with one between them.
            (
                &["one ", "two ", "three"],
                &["ones two threes"],
                &["ones ", "two ", "threes"],
            ),
            // A word divided between pieces keeps its division.
            (&["beau", "tiful"], &["beautifully"], &["beau", "tifully"]),
            // A replacement stays in the piece of what it replaces.
            (&["one ", "two"], &["one six"], &["one ", "six"]),
            (
                &["one ", "two", " three"],
                &["one  three"],
                &["one ", "", " three"],
            ),
            // Only a piece that looks the same will do.
            (&["one ", "*two"], &["one ", "*xtwo"], &["one ", "xtwo"]),
            (&["one ", "*two"], &["one x", "*two"], &["one x", "two"]),
            (
                &["caf\u{e9} ", "*\u{1f600}"],
                &["caf\u{e9}s ", "*\u{1f600}!"],
                &["caf\u{e9}s ", "\u{1f600}!"],
            ),
        ] {
            let expected: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
            assert_eq!(shared(old, new), Some(expected), "{old:?} to {new:?}");
        }
    }

    #[test]
    fn a_change_of_look_has_no_piece() {
        // Letters that kept their numbers, or have none.
        let shared = |old: &[&str], new: &[&str]| {
            let ((mut old, pieces), (mut new, _)) = (text(old), text(new));
            assert_eq!(out(&old, &new, &pieces), None);
            for (letter, id) in old.iter_mut().zip(1..).chain(new.iter_mut().zip(1..)) {
                letter.id = id;
            }
            out(&old, &new, &pieces)
        };
        assert_eq!(shared(&["one two"], &["one ", "*two"]), None);
        // Even beside a piece with the new look.
        assert_eq!(
            shared(&["one ", "two", "* six"], &["one ", "*two six"]),
            None
        );
        assert_eq!(shared(&["*one ", "two"], &["one two"]), None);
    }

    /// Several edits in one word that is part bold keep their order.
    #[test]
    fn looks_that_take_turns_go_forward() {
        assert_eq!(
            shared(&["*a", "b", "*c"], &["*ax", "bx", "*cx"]),
            Some(vec!["ax".into(), "bx".into(), "cx".into()])
        );
    }

    /// Undo past a save that emptied some pieces fills them again.
    #[test]
    fn emptied_pieces_are_filled_again() {
        let (new, _) = text(&["a ", "*b", "e", "*c", " d"]);
        let plain = CharProps::default();
        let bold = CharProps {
            bold: true,
            ..plain
        };
        let pieces = |lengths: [usize; 6], looks: [CharProps; 4]| {
            let mut pieces = lengths.map(|letters| Piece {
                letters,
                ..Piece::default()
            });
            for (piece, look) in pieces[1..5].iter_mut().zip(looks) {
                piece.empty_look = Some(look);
            }
            pieces
        };
        let (old, _) = text(&["a  d"]);
        let lengths = [2, 0, 0, 0, 0, 2];
        let right = pieces(lengths, [plain, bold, plain, bold]);
        let expected = ["a ", "", "b", "e", "c", " d"].map(String::from);
        assert_eq!(out(&old, &new, &right), Some(expected.to_vec()));
        let wrong = pieces(lengths, [plain, plain, plain, bold]);
        assert_eq!(out(&old, &new, &wrong), None);
        assert_eq!(out(&old, &new, &right[..5]), None);
        // The letter after the gap is like the first one put back.
        let (old, _) = text(&["a d"]);
        let right = pieces([1, 0, 0, 0, 0, 2], [plain, bold, plain, bold]);
        assert!(out(&old, &new, &right).is_some());
    }

    /// The pieces of "in [a book] mark", the middle one in a bookmark.
    fn marked() -> (Vec<Letter>, Vec<Piece>) {
        let (old, mut pieces) = text(&["in ", "a book", " mark"]);
        for (zone, piece) in pieces.iter_mut().enumerate() {
            piece.within = Within {
                zone,
                depth: zone % 2,
                bookmarked: zone % 2,
                linked: 0,
            };
        }
        (old, pieces)
    }

    #[test]
    fn text_stays_in_its_bookmark() {
        let (old, pieces) = marked();
        for (new, expected) in [
            ("in a good book mark", ["in ", "a good book", " mark"]),
            // At its end, and before it.
            ("in a book: mark", ["in ", "a book", ": mark"]),
            ("in to a book mark", ["in to ", "a book", " mark"]),
            // In place of all of it.
            ("in some mark", ["in ", "some", " mark"]),
            ("in  mark", ["in ", "", " mark"]),
        ] {
            let out = out(&old, &text(&[new]).0, &pieces);
            assert_eq!(out, Some(expected.map(String::from).to_vec()), "{new}");
        }
    }

    /// Typing where a bookmark was left empty is not typing in it, even the
    /// words it had. Undo gives those back in another way (`history`).
    #[test]
    fn an_emptied_bookmark_gets_no_new_text() {
        let (whole, mut pieces) = marked();
        pieces[1].letters = 0;
        pieces[1].empty_look = Some(CharProps::default());
        let out = out(&text(&["in  mark"]).0, &whole, &pieces);
        assert_eq!(
            out,
            Some(["in a book", "", " mark"].map(String::from).to_vec())
        );
    }

    /// Where new text was typed says whether it is in the bookmark. If the
    /// letters it was typed beside are not in the file, nobody can tell.
    #[test]
    fn new_text_goes_where_it_was_typed() {
        use quill_core::identity::Ends;
        let (mut old, pieces) = marked();
        for (letter, id) in old.iter_mut().zip(1..) {
            letter.id = id;
        }
        // "in " has 1 to 3, "a book" 4 to 9 and " mark" 10 to 14.
        let shared = |(from, to, replaced), pieces: &[Piece]| {
            let ends = Ends { from, to, replaced };
            let mut new = old.clone();
            new.splice(3..9, [Letter { id: 50, ..old[3] }]);
            new[3].origin = Some(Origin {
                near: ends,
                far: ends,
                over: if replaced { from } else { to },
            });
            shared_out(&old, &new, pieces).map(|shares| shares.homes[3])
        };
        for (typed, home) in [
            ((4, 9, true), Ok(1)),
            ((5, 6, false), Ok(1)),
            // At its start, and in place of what it starts with and more.
            ((3, 4, false), Ok(1)),
            ((3, 4, true), Ok(0)),
            ((3, 10, false), Ok(0)),
            ((9, 10, false), Ok(2)),
            ((40, 10, false), Err(Unshared::Unclear)),
            ((3, 40, false), Err(Unshared::Unclear)),
        ] {
            assert_eq!(shared(typed, &pieces), home, "{typed:?}");
        }
        // It makes no difference without a bookmark.
        let (_, plain) = text(&["in ", "a book", " mark"]);
        assert_eq!(shared((40, 10, false), &plain), Ok(1));
    }

    /// "aa" with the first letter in a bookmark, and one of them deleted.
    #[test]
    fn one_of_two_equal_letters_goes_as_their_numbers_say() {
        let (mut old, mut pieces) = text(&["a", "a"]);
        pieces[0].within = Within {
            zone: 1,
            depth: 1,
            bookmarked: 1,
            linked: 0,
        };
        let one = [old[0]];
        assert_eq!(
            shared_out(&old, &one, &pieces).unwrap_err(),
            Unshared::Unclear
        );
        for (letter, id) in old.iter_mut().zip(1..) {
            letter.id = id;
        }
        for (left, piece) in [(0, 0), (1, 1)] {
            let shares = shared_out(&old, &[old[left]], &pieces).unwrap();
            assert_eq!((shares.homes, shares.kept), (vec![piece], vec![Some(left)]));
        }
        // It makes no difference within one piece.
        let (old, pieces) = text(&["aa"]);
        assert!(shared_out(&old, &old[..1], &pieces).is_ok());
    }

    #[test]
    fn text_beside_a_tab_goes_to_other_text_if_there_is_any() {
        for (old, new, expected) in [
            (&["a", "\t", "b"][..], "ax\tyb", &["ax", "\t", "yb"][..]),
            (&["a", "\t"], "a\ty", &["a", "\ty"]),
            (&["\t", "a"], "x\ta", &["x\t", "a"]),
            (&["\t", "\t"], "\tx\t", &["\tx", "\t"]),
            (&["a", "\t", "b"], "ab", &["a", "", "b"]),
            (&["ab"], "a\tb", &["a\tb"]),
        ] {
            let expected: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
            assert_eq!(shared(old, &[new]), Some(expected), "{old:?} to {new:?}");
        }
    }

    #[test]
    fn a_very_long_change_is_still_shared_out() {
        let (long, other) = ("a b ".repeat(3000), "c d ".repeat(3000));
        let new = format!("x {other}y");
        let out = shared(&["x ", &long, "y"], &[&new]).unwrap();
        assert_eq!(out, ["x ".to_string(), other, "y".to_string()]);
    }
}
