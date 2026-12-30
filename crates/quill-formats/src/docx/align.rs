//! Which paragraphs of an edited document are which of its file. Those that
//! look the same can hold different things that do not show, such as a
//! bookmark, so the letters say it (`quill_core::identity`). Where they are
//! not known, an edit that could be taken in two ways is refused unless
//! both write the same.

use super::bookmarks::Followed;
use super::cells::{cells, divided};
use super::patch::Uncovered;
use super::pieces::{MOST_STEPS, common};
use super::source::{DocxSource, SourceMap};
use super::weave::Block;
use quill_core::Paragraph;
use quill_core::identity::{Identity, Origin};
use std::collections::{HashMap, HashSet};

/// The letters of a document that is saved into its file, all known.
pub(super) struct Known {
    /// See `Identities`.
    pub newest: u64,
}

/// Give the paragraphs of `source`, read again as `old`, the letters that
/// they were opened or last saved with. If any there or in `new` are not
/// known, or are in two places, none are.
pub(super) fn settle(
    source: &DocxSource,
    old: &mut [Paragraph],
    new: &mut [Paragraph],
) -> Option<Known> {
    let fits = |p: &Paragraph| p.identity.fits(p.text.len());
    let known = source.letters(old).filter(|_| new.iter().all(fits));
    let known = known.filter(|_| are_apart(new));
    let Some(known) = known else {
        for para in old.iter_mut().chain(new) {
            para.identity = Identity::default();
        }
        return None;
    };
    known.give(old);
    Some(Known {
        newest: known.newest,
    })
}

/// Whether all letters and marks of `paras` are known, each in one place.
pub(super) fn are_known(paras: &[Paragraph]) -> bool {
    let fits = |p: &Paragraph| p.identity.fits(p.text.len());
    paras.iter().all(fits) && are_apart(paras)
}

/// Whether no letter or mark is in two places.
fn are_apart(paras: &[Paragraph]) -> bool {
    let of_one = |para: &Paragraph| {
        let mark = para.identity.mark();
        let letters = para.identity.letters().iter().map(|l| (l.first, l.end()));
        letters.chain([(mark, mark + 1)]).collect::<Vec<_>>()
    };
    let mut all: Vec<(u64, u64)> = paras.iter().flat_map(of_one).collect();
    all.sort_unstable();
    all.windows(2).all(|pair| pair[0].1 <= pair[1].0)
}

/// Whether `new` is `old` as it was: it reads and looks the same, and as
/// far as is known has the same letters or new ones in their place, which are
/// from `newest` on, and the bookmarks around the same ones.
pub(super) fn is_as_it_was(old: &Paragraph, new: &Paragraph, newest: u64) -> bool {
    let stands = || new.identity.stands_for(&old.identity, newest);
    // Edges that are lost say nothing.
    let (was, is) = (&old.bookmarks, &new.bookmarks);
    let has_same_edges = was.is_empty() || is.is_empty() || was.is_same(is);
    old == new && has_same_edges && (!old.identity.is_known() || stands())
}

/// Whether all of `new` is `old` as it was. If any of it is not known, that it
/// reads and looks the same has to do.
pub(super) fn are_as_they_were(old: &[Paragraph], new: &[Paragraph], newest: u64) -> bool {
    let fits = |p: &Paragraph| p.identity.fits(p.text.len());
    let is_known = old.iter().chain(new).all(fits) && are_apart(new);
    let same = |(a, b): (&Paragraph, &Paragraph)| {
        if is_known {
            is_as_it_was(a, b, newest)
        } else {
            a == b
        }
    };
    old.len() == new.len() && old.iter().zip(new).all(same)
}

/// The paragraphs that differ, with an unchanged one or the end of a cell
/// between any two blocks. `source` is the file, turned to that text.
pub(super) fn blocks(source: &DocxSource, old: &[Paragraph], new: &[Paragraph]) -> Vec<Block> {
    let are_notes = source.map().is_ok_and(SourceMap::has_notes);
    let (was, is): (Vec<_>, Vec<_>) = (old.iter().collect(), new.iter().collect());
    divided(
        blocks_of(&was, &is, source.newest()),
        &cells(old, are_notes),
        &cells(new, are_notes),
    )
}

/// The same with each of several equal paragraphs taken for the last one it
/// could be, not the first.
pub(super) fn later_blocks(
    source: &DocxSource,
    old: &[Paragraph],
    new: &[Paragraph],
) -> Vec<Block> {
    let are_notes = source.map().is_ok_and(SourceMap::has_notes);
    let turned = |at: std::ops::Range<usize>, len: usize| len - at.end..len - at.start;
    let back = |paras| <[Paragraph]>::iter(paras).rev().collect::<Vec<_>>();
    let blocks = blocks_of(&back(old), &back(new), source.newest())
        .into_iter()
        .rev();
    let blocks = blocks.map(|block| Block {
        old: turned(block.old, old.len()),
        new: turned(block.new, new.len()),
    });
    divided(
        blocks.collect(),
        &cells(old, are_notes),
        &cells(new, are_notes),
    )
}

fn blocks_of(old: &[&Paragraph], new: &[&Paragraph], newest: u64) -> Vec<Block> {
    let same = |a: &&Paragraph, b: &&Paragraph| is_as_it_was(a, b, newest);
    let before = old.iter().zip(new).take_while(|(a, b)| same(a, b)).count();
    let ends = old[before..].iter().rev().zip(new[before..].iter().rev());
    let after = ends.take_while(|(a, b)| same(a, b)).count();
    let (old_end, new_end) = (old.len() - after, new.len() - after);
    let (was, is) = (&old[before..old_end], &new[before..new_end]);
    // Those that stayed where they were, if as many paragraphs did.
    let both = was
        .iter()
        .zip(is)
        .enumerate()
        .filter(|_| was.len() == is.len());
    let in_place = both.filter(|(_, (a, b))| same(a, b)).map(|(i, _)| (i, i));
    let mut kept: Vec<(usize, usize)> = in_place.collect();
    if was.len().saturating_mul(is.len()) <= MOST_STEPS {
        let moved = common(was, is, same);
        if moved.len() > kept.len() {
            kept = moved;
        }
    } else {
        // Too many to compare each with each: their marks say which is which.
        let marks = |paras: &[&Paragraph]| -> Vec<u64> {
            paras.iter().map(|para| para.identity.mark()).collect()
        };
        let moved = by_marks(&marks(was), &marks(is), |i, n| same(&was[i], &is[n]));
        if moved.len() > kept.len() {
            kept = moved;
        }
    }
    let kept = kept.into_iter().map(|(i, n)| (before + i, before + n));
    let (mut i, mut n, mut blocks) = (before, before, Vec::new());
    for (kept_i, kept_n) in kept.chain([(old_end, new_end)]) {
        if i < kept_i || n < kept_n {
            blocks.push(Block {
                old: i..kept_i,
                new: n..kept_n,
            });
        }
        (i, n) = (kept_i + 1, kept_n + 1);
    }
    blocks
}

/// The places in `old` and `new` of the most paragraphs that have the same
/// marks in the same order, of those that `are_kept` allows. A mark that is
/// not known is zero.
pub(super) fn by_marks(
    old: &[u64],
    new: &[u64],
    are_kept: impl Fn(usize, usize) -> bool,
) -> Vec<(usize, usize)> {
    let known = old.iter().enumerate().filter(|(_, mark)| **mark != 0);
    let places: HashMap<u64, usize> = known.map(|(i, mark)| (*mark, i)).collect();
    // Each pair with the one before it in the longest list that it ends.
    let mut pairs: Vec<(usize, usize, Option<usize>)> = Vec::new();
    // The pair that ends a list of each length, the earliest in `old`.
    let mut ends: Vec<usize> = Vec::new();
    for (n, mark) in new.iter().enumerate() {
        let Some(&i) = places.get(mark).filter(|&&i| are_kept(i, n)) else {
            continue;
        };
        let length = ends.partition_point(|&end| pairs[end].0 < i);
        let before = length.checked_sub(1).map(|last| ends[last]);
        match ends.get_mut(length) {
            Some(end) => *end = pairs.len(),
            None => ends.push(pairs.len()),
        }
        pairs.push((i, n, before));
    }
    let mut out = Vec::with_capacity(ends.len());
    let mut next = ends.last().copied();
    while let Some((i, n, before)) = next.map(|at| pairs[at]) {
        out.push((i, n));
        next = before;
    }
    out.reverse();
    out
}

/// The old paragraph each new one is, by `blocks`.
fn kept(blocks: &[Block], new: usize) -> Vec<Option<usize>> {
    let mut kept = vec![None; new];
    let (mut i, mut n) = (0, 0);
    let end = Block {
        old: usize::MAX..usize::MAX,
        new: new..new,
    };
    for block in blocks.iter().chain([&end]) {
        let stayed = kept[n..block.new.start].iter_mut();
        stayed.zip(i..).for_each(|(kept, old)| *kept = Some(old));
        (i, n) = (block.old.end, block.new.end);
    }
    kept
}

/// Whether it makes no difference to the file which of `one` and `other`
/// is what happened, as far as whole paragraphs go: those that a new one
/// could be are all spelled the same.
pub(super) fn are_alike(
    map: &SourceMap,
    (old, new): (&[Paragraph], &[Paragraph]),
    one: &[Block],
    other: &[Block],
) -> Result<(), Uncovered> {
    let spelled: Vec<Option<&str>> = map.spellings().collect();
    let both = kept(one, new.len()).into_iter();
    for (n, ends) in both.zip(kept(other, new.len())).enumerate() {
        let (Some(a), Some(b)) = ends else {
            continue;
        };
        let mut like = (a.min(b)..=a.max(b)).filter(|&i| i == a || old[i] == new[n]);
        if a != b && !like.all(|i| spelled[i].is_some() && spelled[i] == spelled[a]) {
            return Err(Uncovered::Unclear(n));
        }
    }
    Ok(())
}

/// Whether `was`, the letters of a paragraph in a file, says where all of `now` goes:
/// each letter is there, or was typed since, which is from `newest` on, by letters that
/// are there.
pub(super) fn says_where(was: &Identity, newest: u64, now: &Identity) -> bool {
    let mark = was.mark();
    let there: HashSet<u64> = was.numbers().chain([0, mark]).collect();
    let is_placed = |origin: Option<Origin>| {
        // As `pieces` has it: by the near letters, or else the far ones.
        let has = |near: u64, far: u64| there.contains(&near) || there.contains(&far);
        origin.is_some_and(|o| has(o.near.from, o.far.from) && has(o.near.to, o.far.to))
    };
    let is_known = was.is_known() && mark == now.mark();
    let mut letters = now.numbers().zip(now.origins());
    is_known
        && letters.all(|(number, origin)| {
            there.contains(&number) || number >= newest && is_placed(origin)
        })
}

/// Whether some letter of `new` was there before the last save and is not in `old`.
pub(super) fn has_returned(old: &[Paragraph], new: &[Paragraph], known: &Known) -> bool {
    let numbers = |paras: &[Paragraph]| -> HashSet<u64> {
        paras.iter().flat_map(|p| p.identity.numbers()).collect()
    };
    let there = numbers(old);
    let mut all = numbers(new).into_iter();
    all.any(|number| number < known.newest && !there.contains(&number))
}

/// Refuse what the letters themselves say could go wrong at a bookmark: text
/// of a paragraph with one that was moved elsewhere, and text back from an
/// earlier save in such a paragraph, whose place there is no longer known.
pub(super) fn check_letters(
    map: &SourceMap,
    known: &Known,
    (old, new): (&[Paragraph], &[Paragraph]),
    (blocks, followed): (&[Block], Option<&Followed>),
) -> Result<(), Uncovered> {
    // Where the document says itself what is in a bookmark, that will do.
    let is_said = |block: &&Block| followed.is_some_and(|all| all.has_all(block));
    let is_known: HashSet<usize> = blocks
        .iter()
        .filter(is_said)
        .flat_map(|block| block.old.clone())
        .collect();
    let marked = |i: usize| {
        let span = map.paragraphs().get(i).and_then(|span| span.as_ref().ok());
        span.is_some_and(|span| !span.edges.is_empty()) && !is_known.contains(&i)
    };
    // Each stretch of old letters, by number, with its paragraph and place.
    let of_one = |(i, para): (usize, &Paragraph)| {
        let letters = para.identity.letters().iter().map(move |l| (*l, i));
        letters.collect::<Vec<_>>()
    };
    let all = old.iter().enumerate().flat_map(of_one).enumerate();
    let mut places: Vec<_> = all.map(|(place, (l, i))| (l, i, place)).collect();
    places.sort_unstable_by_key(|(l, ..)| l.first);
    for block in blocks {
        let by_mark = block.old.clone().any(marked);
        let mut last = (0, 0);
        for n in block.new.clone() {
            for l in new[n].identity.letters() {
                let from = places.partition_point(|(old, ..)| old.end() <= l.first);
                let from = places[from..].iter().take_while(|at| at.0.first < l.end());
                let (mut found, mut moved) = (0, false);
                for &(was, i, place) in from {
                    let first = was.first.max(l.first);
                    found += was.end().min(l.end()) - first;
                    let elsewhere = !block.old.contains(&i);
                    moved |= elsewhere && marked(i);
                    moved |= by_mark && (elsewhere || (place, first) < last);
                    last = (place, first);
                }
                let returns = l.first < known.newest && found < l.len as u64;
                if moved || (returns && by_mark) {
                    return Err(Uncovered::Unclear(n));
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraphs_are_matched_by_their_marks() {
        let all = |_: usize, _: usize| true;
        let old = [1, 2, 3, 4, 5, 6];
        // One came, one went and one has no number.
        assert_eq!(
            by_marks(&old, &[1, 9, 2, 4, 0, 6], all),
            [(0, 0), (1, 2), (3, 3), (5, 5)]
        );
        // The last moved to the front: the others stayed.
        let stayed = [(0, 1), (1, 2), (2, 3), (3, 4), (4, 5)];
        assert_eq!(by_marks(&old, &[6, 1, 2, 3, 4, 5], all), stayed);
        assert_eq!(by_marks(&old, &old, |i, _| i == 2), [(2, 2)]);
        assert!(by_marks(&[0, 0], &[0, 0], all).is_empty());
        assert!(by_marks(&old, &[], all).is_empty());
    }

    /// Too many paragraphs to compare each with each.
    #[test]
    fn edits_far_apart_in_a_long_text_are_apart() {
        const COUNT: usize = 2_500;
        let mut doc = quill_core::text::from_plain_text(&"Same\n".repeat(COUNT));
        doc.identify_text();
        let old = doc.main.paras.clone();
        let at = quill_core::Position::new;
        let main = quill_core::StoryId::Main;
        doc.split_paragraph(main, at(1, 2));
        let look = doc.main.paras[COUNT - 1].chp_at(4);
        doc.insert_text(main, at(COUNT - 1, 4), "!", look);
        let (was, is): (Vec<_>, Vec<_>) = (old.iter().collect(), doc.main.paras.iter().collect());
        let blocks = blocks_of(&was, &is, 0);
        let places: Vec<_> = blocks.into_iter().map(|b| (b.old, b.new)).collect();
        assert_eq!(
            places,
            [(1..2, 1..3), (COUNT - 2..COUNT - 1, COUNT - 1..COUNT)]
        );
    }
}
