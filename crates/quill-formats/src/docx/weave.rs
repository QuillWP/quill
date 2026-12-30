//! Writes changed paragraphs into the main part of a .docx: what to replace
//! where, so that all else in it stays as it is. New paragraphs and runs
//! copy the properties of ones in the file that look the same.

use super::bookmarks::Followed;
use super::cells::{Cell, cells};
use super::changes;
use super::elements::mark_place;
use super::paragraph_format::{Change, Rest, is_like};
use super::patch::{Splice, Uncovered, is_plain};
use super::pieces::{Kind, Letter, Look, Piece, Unshared, shared_out};
use super::source::{Blank, Holds, Inside, ParagraphSpan, SourceMap, TextSpan, Unmapped};
use super::toggle::styled_rpr;
use super::write::field_of;
use crate::export::escape;
use quill_core::para::{Mark, chars};
use quill_core::props::{CharProps, ParaProps, StyleId};
use quill_core::{Document, Paragraph};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// Some old paragraphs and the new ones in their place. Either can be none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Block {
    pub old: Range<usize>,
    pub new: Range<usize>,
}

/// Stands for the end of a paragraph in a piece's new text, which has no
/// control characters of its own.
const BREAK: char = '\0';

pub(super) struct Weaver<'a> {
    map: &'a SourceMap,
    old: &'a [Paragraph],
    /// The edited document, and its main text.
    doc: &'a Document,
    new: &'a [Paragraph],
    /// By the paragraph's place, the look text would have in each piece
    /// that is empty.
    empty_looks: HashMap<usize, Vec<Option<CharProps>>>,
    /// The cell of each old and new paragraph, and what is under the styles
    /// in those that have something.
    cells: [Vec<Cell>; 2],
    unders: HashMap<Cell, u32>,
    /// The `w:rPr` that gives text a look in a paragraph of a style, over
    /// what is under that, or nothing where it takes none.
    runs: HashMap<(StyleId, CharProps, Option<u32>), Cow<'a, str>>,
    /// A paragraph with each format there is, over what is under it.
    formats: HashMap<(&'a ParaProps, Option<u32>), usize>,
    /// Text joined to a paragraph of another style gets new properties.
    pub restyles: bool,
    /// Where the text begins of the pieces made for new text, in order.
    pub places: &'a [usize],
    /// The bookmarks that the document says the edges of.
    pub followed: Option<&'a Followed<'a>>,
    /// What the format of a paragraph depends on besides its style.
    pub rest: Rest<'a>,
}

impl<'a> Weaver<'a> {
    pub fn new(
        map: &'a SourceMap,
        old: &'a [Paragraph],
        doc: &'a Document,
        empty_looks: HashMap<usize, Vec<Option<CharProps>>>,
    ) -> Weaver<'a> {
        let mut weaver = Weaver {
            map,
            old,
            doc,
            new: &doc.main.paras,
            empty_looks,
            cells: [old, &doc.main.paras].map(|paras| cells(paras, map.has_notes())),
            unders: HashMap::new(),
            runs: HashMap::new(),
            formats: HashMap::new(),
            restyles: false,
            places: &[],
            followed: None,
            rest: Rest {
                has_units: false,
                is_strict: false,
                names: map.names(),
            },
        };
        for (i, cell) in weaver.cells[0].iter().enumerate() {
            weaver
                .unders
                .extend(map.under(i).map(|under| (*cell, under)));
        }
        for (i, span) in map.paragraphs().iter().enumerate() {
            if let Ok(span) = span
                && weaver.can_copy(i)
            {
                weaver.learn(i, span);
                let format = (&old[i].pap, map.under(i));
                weaver.formats.entry(format).or_insert(i);
            }
        }
        weaver
    }

    /// Note the looks of old paragraph `i`, which stands at `span`.
    fn learn(&mut self, i: usize, span: &ParagraphSpan) {
        let (para, under) = (&self.old[i], self.map.under(i));
        let mut at = 0;
        for piece in &span.pieces {
            let bytes = piece.decoded(self.map.xml()).map_or(0, |text| text.len());
            let gives_look = bytes > 0 && piece.takes_text() && piece.run.link.is_none();
            if gives_look && !self.declares(&piece.run.tag) {
                let look = (para.pap.style, para.chp_of_char(at), under);
                let props = self.xml(piece.run.props.as_ref());
                self.runs.entry(look).or_insert(Cow::Borrowed(props));
            }
            at += bytes;
        }
        let look = (para.pap.style, para.mark_chp, under);
        let props = changes::without_marks(self.xml(span.mark_props.as_ref()));
        self.runs.entry(look).or_insert(props);
    }

    fn xml(&self, at: Option<&Range<usize>>) -> &'a str {
        at.and_then(|at| self.map.xml().get(at.clone()))
            .unwrap_or("")
    }

    /// Whether the tag at `tag` gives names a meaning that what is in the
    /// element may need.
    fn declares(&self, tag: &Range<usize>) -> bool {
        self.xml(Some(tag)).contains("xmlns")
    }

    fn span(&self, i: usize) -> Result<&'a ParagraphSpan, Uncovered> {
        match self.map.paragraphs().get(i) {
            Some(Ok(span)) => Ok(span),
            Some(Err(why)) => Err(Uncovered::Text(i, *why)),
            None => Err(Uncovered::Paragraphs),
        }
    }

    /// Whether another paragraph can have the properties of old one `i`.
    fn can_copy(&self, i: usize) -> bool {
        self.span(i)
            .is_ok_and(|span| !span.ends_section && !self.declares(&span.open))
    }

    /// What is under the style of new paragraph `n` in its cell.
    fn under(&self, n: usize) -> Option<u32> {
        self.unders.get(&self.cells[1][n]).copied()
    }

    /// The letters of `para`, with `under` under its style, and its mark.
    fn letters(&self, para: &Paragraph, under: Option<u32>, mark: usize) -> Vec<Letter> {
        let style = para.pap.style;
        let text = para.run_bounds().flat_map(|(start, end, chp)| {
            let own_run = self.props_for(style, *chp, under).is_some();
            para.text[start..end]
                .char_indices()
                .map(move |(at, c)| (start + at, c, *chp, own_run))
        });
        let mut numbers = para.identity.numbers().zip(para.identity.origins());
        let mut passed = 0;
        let text = text.map(move |(at, c, look, own_run)| {
            let (id, origin) = numbers.nth(at - passed).unwrap_or_default();
            passed = at + 1;
            Letter {
                c,
                look: Look::Text(look),
                own_run,
                id,
                origin,
                zones: None,
            }
        });
        let mark = Letter {
            c: '\n',
            look: Look::Mark(mark),
            own_run: false,
            id: para.identity.mark(),
            origin: None,
            zones: None,
        };
        text.chain([mark]).collect()
    }

    /// What to replace to make the new paragraphs of `block` of the old.
    pub fn splices(&self, block: &Block) -> Result<Vec<Splice>, Uncovered> {
        if block.old.is_empty() {
            return self.added(block);
        }
        self.rewritten(block).or_else(|why| match why {
            Uncovered::Field(_) => Err(why),
            _ => self.with_first_added(block).ok_or(why),
        })
    }

    /// The same with the first of the new paragraphs, which have nothing of
    /// the old ones, put before those. The last of a section can be there: no
    /// other can take its place.
    fn with_first_added(&self, block: &Block) -> Option<Vec<Splice>> {
        let ids = |para: &'a Paragraph| para.identity.numbers().chain([para.identity.mark()]);
        let old: HashSet<u64> = self.old[block.old.clone()].iter().flat_map(ids).collect();
        let is_new = |para: &&'a Paragraph| ids(para).all(|id| id != 0 && !old.contains(&id));
        let first = self.new[block.new.clone()].iter().take_while(is_new);
        let at = block.new.start + first.count();
        if at == block.new.start || at == block.new.end {
            return None;
        }
        let mut splices = self.added(&Block {
            old: block.old.start..block.old.start,
            new: block.new.start..at,
        });
        let rest = self.rewritten(&Block {
            old: block.old.clone(),
            new: at..block.new.end,
        });
        splices.as_mut().ok()?.extend(rest.ok()?);
        splices.ok()
    }

    /// The same for some that are there now, all as one text.
    fn rewritten(&self, block: &Block) -> Result<Vec<Splice>, Uncovered> {
        let mut formats: Vec<&Paragraph> = Vec::new();
        let mut number = |para: &'a Paragraph| {
            let known = formats.iter().position(|known| same_format(known, para));
            known.unwrap_or_else(|| {
                formats.push(para);
                formats.len() - 1
            })
        };
        let (mut was, mut is) = (Vec::new(), Vec::new());
        let (mut slots, mut pieces) = (Vec::new(), Vec::new());
        for i in block.old.clone() {
            let format = number(&self.old[i]);
            was.extend(self.letters(&self.old[i], self.map.under(i), format));
            for (slot, piece) in self.pieces(i)? {
                slots.push(slot);
                pieces.push(piece);
            }
        }
        let one = block.old.len() == 1 && block.new.len() == 1;
        let marks = block.old.clone().map(|i| (self.old[i].identity.mark(), i));
        let marks: HashMap<u64, usize> = marks.collect();
        for n in block.new.clone() {
            // A mark is still the one it was in a new format that can be
            // written over the old one.
            let para = &self.new[n];
            let own = match para.identity.mark() {
                0 => one.then_some(block.old.start),
                mark => marks.get(&mark).copied(),
            };
            let own = own.map(|i| &self.old[i]);
            let own = own.filter(|old| is_reformatted(old, para));
            let format = number(own.unwrap_or(para));
            is.extend(self.letters(para, self.under(n), format));
        }
        if let Some(zones) = self.followed.and_then(|all| all.zones(block)) {
            let both = is.iter_mut().zip(zones);
            both.for_each(|(letter, zones)| letter.zones = Some(zones));
        }
        let shares = shared_out(&was, &is, &pieces).map_err(|why| match why {
            Unshared::Unclear => Uncovered::Unclear(block.new.start),
            Unshared::TypedOver => Uncovered::Field(block.new.start),
            Unshared::NoPlace if one => Uncovered::Formatting(block.new.start),
            Unshared::NoPlace => Uncovered::Paragraphs,
        })?;
        let was_in = numbers(&was);
        let marks = is.iter().zip(&shares.kept);
        let marks = marks.filter(|(letter, _)| letter.is_mark());
        let kept_marks = marks.map(|(_, kept)| kept.map(|old| block.old.start + was_in[old]));
        let mut done = 0;
        let held = (0..slots.len()).map(|slot| {
            let start = done;
            done += shares.homes[done..]
                .iter()
                .take_while(|&&home| home == slot)
                .count();
            start..done
        });
        let mut weave = Weave {
            weaver: self,
            first: block.new.start,
            kept_marks: kept_marks.collect(),
            held: slots.iter().copied().zip(held).collect(),
            letters: &is,
            numbers: numbers(&is),
        };
        weave.keep_own_marks()?;
        weave.splices(block)
    }

    /// The pieces of old paragraph `i`, the last one its mark.
    fn pieces(&self, i: usize) -> Result<Vec<(Slot, Piece)>, Uncovered> {
        let span = self.span(i)?;
        let looks = self.empty_looks.get(&i);
        let mut out = Vec::with_capacity(span.pieces.len() + 1);
        for (k, piece) in span.pieces.iter().enumerate() {
            let text = piece.decoded(self.map.xml());
            let text = text.ok_or(Uncovered::NotReproduced)?;
            out.push((
                Slot {
                    para: i,
                    piece: Some(k),
                },
                Piece {
                    letters: text.chars().count(),
                    kind: kind_of(piece),
                    within: piece.within,
                    empty_look: looks.and_then(|looks| looks.get(k).copied().flatten()),
                    is_made: self.places.binary_search(&piece.text.start).is_ok(),
                    is_comment: piece.is_comment,
                    is_form: piece.is_form,
                },
            ));
        }
        out.push((
            Slot {
                para: i,
                piece: None,
            },
            Piece {
                letters: 1,
                kind: Kind::Mark,
                within: span.within,
                empty_look: None,
                is_made: false,
                is_comment: false,
                is_form: false,
            },
        ));
        Ok(out)
    }

    /// New paragraphs between two old ones that stay.
    fn added(&self, block: &Block) -> Result<Vec<Splice>, Uncovered> {
        let next = block.old.start;
        let cell = self.cells[1].get(block.new.start);
        let is_here = |i: &usize| self.cells[0].get(*i) == cell;
        let before = next.checked_sub(1).filter(is_here);
        let end = before.and_then(|i| Some((i, self.map.element(i)?.end)));
        let next = Some(next).filter(is_here);
        let start = || next.and_then(|i| Some((i, self.map.element(i)?.start)));
        let (beside, at) = end.or_else(start).ok_or(Uncovered::Paragraphs)?;
        let mut out = String::new();
        for n in block.new.clone() {
            let letters = self.letters(&self.new[n], self.under(n), 0);
            let text = &letters[..letters.len() - 1];
            out.push_str(&self.whole(n, (beside, None), text)?);
        }
        Ok(vec![(at..at, out)])
    }

    /// New paragraph `n` with the text `letters`. See `opening`.
    fn whole(
        &self,
        n: usize,
        from: (usize, Option<usize>),
        letters: &[Letter],
    ) -> Result<String, Uncovered> {
        let p = self.prefix(from.0)?;
        let (open, text) = (self.opening(n, from)?, self.runs(n, p, letters)?);
        Ok(format!("{open}{text}</{p}p>"))
    }

    /// How names are spelled at old paragraph `i`: with this before them.
    fn prefix(&self, i: usize) -> Result<&'a str, Uncovered> {
        self.map.prefix(i).ok_or(Uncovered::Paragraphs)
    }

    /// Runs with the text of `letters`, for new paragraph `n`.
    fn runs(&self, n: usize, p: &str, letters: &[Letter]) -> Result<String, Uncovered> {
        let mut out = String::new();
        // A field is easier to change in a run of its own.
        let joins = |a: &Letter, b: &Letter| {
            a.look == b.look && field_of(a.c).is_none() && field_of(b.c).is_none()
        };
        for run in letters.chunk_by(joins) {
            let props = self.run_props(n, &run[0])?;
            let text: String = run.iter().map(|letter| letter.c).collect();
            check_plain(&text, n)?;
            out.push_str(&match field_runs(p, &props, run[0].c) {
                Some(field) => field,
                None => format!("<{p}r>{props}{}</{p}r>", elements((p, &props), &text)),
            });
        }
        Ok(out)
    }

    /// The `w:rPr` for text like `letter` in new paragraph `n`.
    fn run_props(&self, n: usize, letter: &Letter) -> Result<Cow<'a, str>, Uncovered> {
        let Look::Text(look) = letter.look else {
            return Err(Uncovered::Paragraphs);
        };
        let props = self.props_for(self.new[n].pap.style, look, self.under(n));
        props.ok_or(Uncovered::Formatting(n))
    }

    /// The `w:rPr` that gives text `look` in a paragraph of `style` over
    /// `under`: one from the file, or else one written for it.
    fn props_for(
        &self,
        style: StyleId,
        look: CharProps,
        under: Option<u32>,
    ) -> Option<Cow<'a, str>> {
        if let Some(known) = self.runs.get(&(style, look, under)) {
            return Some(known.clone());
        }
        let plain = (look.object, look.link, look.rev) == (0, 0, 0)
            && (look.comment, look.zotero) == (0, 0);
        let names = &self.map.names().characters;
        let base = || self.map.unders().base(self.doc, style, under).1;
        let props = plain.then(|| styled_rpr(self.doc, &look, &base(), names))??;
        Some(Cow::Owned(match props.as_str() {
            "" => props,
            _ => format!("<w:rPr>{props}</w:rPr>"),
        }))
    }

    /// The start tag and properties of new paragraph `n`, which stands by
    /// an old one and may have kept the mark of another.
    fn opening(
        &self,
        n: usize,
        (beside, kept): (usize, Option<usize>),
    ) -> Result<String, Uncovered> {
        let p = self.prefix(beside)?;
        let is = &self.new[n];
        let in_text = matches!(is.mark, Mark::Paragraph | Mark::CellEnd);
        let ordinary = in_text && is.section.is_none() && is.row.is_none();
        if !ordinary || is.bibliography_entry {
            return Err(Uncovered::Paragraphs);
        }
        let in_style = |pap: &ParaProps| pap.style == is.pap.style && is_like(pap, &is.pap);
        let near = [kept, Some(beside)].into_iter().flatten();
        let under = self.under(n);
        let mut near = near.filter(|&i| self.can_copy(i) && self.map.under(i) == under);
        let from = near
            .clone()
            .find(|&i| same_format(&self.old[i], is))
            .or_else(|| near.clone().find(|&i| self.old[i].pap == is.pap))
            .or_else(|| self.formats.get(&(&is.pap, under)).copied())
            .or_else(|| near.find(|&i| in_style(&self.old[i].pap)))
            .or_else(|| {
                let formats = self.formats.iter();
                let like = formats.filter(|((pap, over), _)| *over == under && in_style(pap));
                like.map(|(_, &i)| i).min()
            });
        let mark = self.props_for(is.pap.style, is.mark_chp, under);
        let mark = mark.ok_or(Uncovered::Formatting(n));
        let Some(from) = from else {
            // Written anew, over nothing.
            let plain = ParaProps {
                in_table: is.pap.in_table,
                nest: is.pap.nest,
                style: StyleId::MAX,
                ..self.map.unders().base(self.doc, is.pap.style, under).0
            };
            let props = self.reformatted((&plain, ""), n, p)?;
            return Ok(format!("<{p}p>{}", with_mark(&props, &mark?, p)));
        };
        let span = self.span(from)?;
        let props = self.xml(span.props.as_ref());
        let props = self.reformatted((&self.old[from].pap, props), n, p)?;
        if self.old[from].mark_chp == is.mark_chp {
            return Ok(format!("<{p}p>{props}"));
        }
        // The same but for the look of the mark, which comes last here.
        let mark = mark?;
        let rest = props.replacen(self.xml(span.mark_props.as_ref()), "", 1);
        Ok(format!("<{p}p>{}", with_mark(&rest, &mark, p)))
    }

    /// The properties `given` of a paragraph with the format `was`, for new
    /// paragraph `n`.
    fn reformatted<'x>(
        &self,
        (was, given): (&ParaProps, &'x str),
        n: usize,
        p: &str,
    ) -> Result<Cow<'x, str>, Uncovered> {
        let is = &self.new[n].pap;
        if was == is {
            return Ok(Cow::Borrowed(given));
        }
        let unders = self.map.unders();
        let change = Change {
            was,
            is,
            base: &unders.base(self.doc, is.style, self.under(n)).0,
            doc: self.doc,
            rest: self.rest,
        };
        let written = change.written(p, given);
        written.map(Cow::Owned).ok_or(Uncovered::Formatting(n))
    }
}

/// A piece by its paragraph and place there, or the paragraph's mark.
#[derive(Clone, Copy, Debug)]
struct Slot {
    para: usize,
    piece: Option<usize>,
}

/// One block's letters, shared out.
struct Weave<'w, 'a> {
    weaver: &'w Weaver<'a>,
    /// The first new paragraph.
    first: usize,
    /// For each new paragraph, the old one whose mark it kept.
    kept_marks: Vec<Option<usize>>,
    /// The new letters each piece now holds.
    held: Vec<(Slot, Range<usize>)>,
    letters: &'w [Letter],
    /// The number of marks before each.
    numbers: Vec<usize>,
}

impl Weave<'_, '_> {
    /// The new paragraph that letter `at` is in.
    fn paragraph_of(&self, at: usize) -> usize {
        self.first + self.numbers.get(at).copied().unwrap_or(0)
    }

    /// Where only the mark is left of a paragraph, joined to the text of
    /// the one before, that one keeps its own mark if it is no different.
    /// Then the other goes as a whole.
    fn keep_own_marks(&mut self) -> Result<(), Uncovered> {
        let marks = (0..self.held.len()).filter(|&k| self.held[k].0.piece.is_none());
        let marks: Vec<usize> = marks.collect();
        for pair in marks.windows(2).rev() {
            let (before, mark) = (pair[0], pair[1]);
            let (a, b) = (self.held[before].0.para, self.held[mark].0.para);
            let only_mark = self.held[before..mark].iter().all(|(_, at)| at.is_empty());
            let (one, other) = (self.weaver.span(a)?, self.weaver.span(b)?);
            if !only_mark
                || self.held[mark].1.is_empty()
                || one.within.zone != other.within.zone
                || !same_format(&self.weaver.old[a], &self.weaver.old[b])
            {
                continue;
            }
            let at = self.held[mark].1.clone();
            self.held[mark].1 = at.end..at.end;
            for (_, between) in &mut self.held[before + 1..mark] {
                *between = at.end..at.end;
            }
            self.held[before].1 = at;
            for kept in &mut self.kept_marks {
                if *kept == Some(b) {
                    *kept = Some(a);
                }
            }
        }
        Ok(())
    }

    fn kept_mark(&self, n: usize) -> Option<usize> {
        self.kept_marks.get(n - self.first).copied().flatten()
    }

    fn splices(&self, block: &Block) -> Result<Vec<Splice>, Uncovered> {
        let mut out = Vec::new();
        let by_para: Vec<_> = self.held.chunk_by(|a, b| a.0.para == b.0.para).collect();
        let gone: Vec<bool> = by_para
            .iter()
            .map(|held| held.iter().all(|(_, letters)| letters.is_empty()))
            .collect();
        // The mark before is gone, so the text goes on in its paragraph.
        let mut joined = false;
        for (i, held) in block.old.clone().zip(&by_para) {
            let span = self.weaver.span(i)?;
            let (mark, pieces) = held.split_last().ok_or(Uncovered::Paragraphs)?;
            let loses_mark = mark.1.is_empty();
            let splits = pieces.iter().any(|(_, at)| self.breaks(at));
            if (span.ends_section && (loses_mark || splits || joined))
                || (joined && (!span.after_paragraph || self.weaver.declares(&span.open)))
            {
                return Err(Uncovered::Paragraphs);
            }
            if gone[i - block.old.start] {
                if span
                    .pieces
                    .iter()
                    .any(|piece| piece.stays || shows_nothing(piece))
                {
                    return Err(Uncovered::Text(i, Unmapped::OtherMarkup));
                }
                if !joined && !stays_apart(&gone, block, i, |i| self.weaver.span(i)) {
                    return Err(Uncovered::Paragraphs);
                }
                let edges = span.edges.iter().map(|edge| self.weaver.xml(Some(edge)));
                out.push((span.paragraph.clone(), edges.collect()));
                continue;
            }
            let mut props = String::new();
            if joined {
                let props = span.props.as_ref().map_or(span.open.end, |props| props.end);
                out.push((span.open.start..span.open.end, String::new()));
                out.push((span.open.end..props, String::new()));
            } else {
                props = self.reopen(i, span, held, &mut out)?;
            }
            if self.weaver.restyles {
                self.restyle(i, span, pieces, &mut out)?;
            }
            for (slot, at) in pieces {
                if let Some(piece) = slot.piece.and_then(|k| span.pieces.get(k)) {
                    self.piece(i, piece, at.clone(), &mut out)?;
                }
            }
            self.mark((i, span), &props, mark.1.clone(), &mut out)?;
            joined = loses_mark;
        }
        if joined {
            return Err(Uncovered::Paragraphs);
        }
        Ok(out)
    }

    /// Text of old paragraph `i` that is now in one of another style gets
    /// properties that keep its look there.
    fn restyle(
        &self,
        i: usize,
        span: &ParagraphSpan,
        pieces: &[(Slot, Range<usize>)],
        out: &mut Vec<Splice>,
    ) -> Result<(), Uncovered> {
        let mut last_run = None;
        for (piece, (_, at)) in span.pieces.iter().zip(pieces) {
            if !piece.takes_text() {
                self.restyle_whole(i, piece, at.clone(), &mut last_run, out)?;
                continue;
            }
            let run = &piece.run;
            let text = at.clone().find(|&at| !self.letters[at].is_mark());
            let Some(at) = text.filter(|_| last_run != Some(&run.tag)) else {
                continue;
            };
            last_run = Some(&run.tag);
            let n = self.paragraph_of(at);
            if self.weaver.new[n].pap.style == self.weaver.old[i].pap.style {
                continue;
            }
            let mut letter = self.letters[at];
            if let Look::Text(look) = &mut letter.look {
                // The link is around the run.
                look.link = 0;
            }
            let props = self.weaver.run_props(n, &letter)?;
            let place = run.props.clone().unwrap_or(run.tag.end..run.tag.end);
            if self.weaver.xml(Some(&place)) != props {
                out.push((place, props.into_owned()));
            }
        }
        Ok(())
    }

    /// The same for a piece that is not text, whose letters `at` are.
    fn restyle_whole<'s>(
        &self,
        i: usize,
        piece: &'s TextSpan,
        at: Range<usize>,
        last_run: &mut Option<&'s Range<usize>>,
        out: &mut Vec<Splice>,
    ) -> Result<(), Uncovered> {
        let n = self.paragraph_of(at.start);
        if at.is_empty() || self.weaver.new[n].pap.style == self.weaver.old[i].pap.style {
            return Ok(());
        }
        let no_way = Uncovered::Text(i, Unmapped::OtherMarkup);
        let runs = match piece.holds {
            Holds::Cut => return Err(no_way),
            Holds::Stretch => &piece.runs[..],
            _ if *last_run == Some(&piece.run.tag) => return Ok(()),
            _ => std::slice::from_ref(&piece.run),
        };
        let mut letters = self.letters[at].iter().map(|letter| {
            let mut letter = *letter;
            if let Look::Text(look) = &mut letter.look {
                (look.link, look.object) = (0, 0);
            }
            letter
        });
        // Which of its runs has which letters is not known.
        let first = letters.next().ok_or(no_way)?;
        if letters.any(|letter| letter.look != first.look) {
            return Err(no_way);
        }
        let props = self.weaver.run_props(n, &first)?;
        for run in runs {
            let place = run.props.clone().unwrap_or(run.tag.end..run.tag.end);
            if self.weaver.xml(Some(&place)) != props {
                out.push((place, props.clone().into_owned()));
            }
        }
        if piece.holds != Holds::Stretch {
            *last_run = Some(&piece.run.tag);
        }
        Ok(())
    }

    fn breaks(&self, at: &Range<usize>) -> bool {
        self.letters[at.clone()].iter().any(Letter::is_mark)
    }

    /// Old paragraph `i` still starts one. If that kept the mark of another,
    /// which the text between was joined to, it has that one's properties. A
    /// paragraph that is one tag has no place for them yet: they are given
    /// back.
    fn reopen(
        &self,
        i: usize,
        span: &ParagraphSpan,
        held: &[(Slot, Range<usize>)],
        out: &mut Vec<Splice>,
    ) -> Result<String, Uncovered> {
        let first = held.iter().find(|(_, at)| !at.is_empty());
        let first = first.map_or(0, |(_, at)| at.start);
        if first > 0 && !self.letters[first - 1].is_mark() {
            return Err(Uncovered::Paragraphs);
        }
        let n = self.paragraph_of(first);
        if same_format(&self.weaver.old[i], &self.weaver.new[n]) {
            return Ok(String::new());
        }
        let weaver = self.weaver;
        let from = self.kept_mark(n).unwrap_or(i);
        if from != i && (span.ends_section || !weaver.can_copy(from)) {
            return Err(Uncovered::Paragraphs);
        }
        let was = &weaver.old[from];
        if from == i && !is_reformatted(was, &weaver.new[n]) {
            return Err(Uncovered::Formatting(n));
        }
        let p = weaver.prefix(i)?;
        let props = weaver.xml(weaver.span(from)?.props.as_ref());
        let props = weaver.reformatted((&was.pap, props), n, p)?;
        if span.is_one_tag(weaver.map.xml()) {
            return Ok(props.into_owned());
        }
        out.push(with_properties(weaver.map.xml(), span, &props, p));
        Ok(String::new())
    }

    /// The change of a piece of old paragraph `i`.
    fn piece(
        &self,
        i: usize,
        piece: &TextSpan,
        at: Range<usize>,
        out: &mut Vec<Splice>,
    ) -> Result<(), Uncovered> {
        let map = self.weaver.map;
        let old = piece.decoded(map.xml()).ok_or(Uncovered::NotReproduced)?;
        let letters = &self.letters[at.clone()];
        let text = |letter: &Letter| if letter.is_mark() { BREAK } else { letter.c };
        let new: String = letters.iter().map(text).collect();
        if new == old {
            return Ok(());
        }
        if self.is_inside(i, piece, letters) {
            // Only new letters in plain text have a place there.
            let is_plain = !new.contains(|c| c == BREAK || has_element(c));
            // What is in one with a lock changes only when the document says that
            // it is a field (`fields::filled`).
            let is_open = !piece.stays && !piece.is_fixed;
            let text = match piece.inside.as_deref() {
                Some(Inside::Text(text, more)) if is_plain && is_open && more.is_empty() => {
                    Some(text)
                }
                _ => None,
            };
            let edit = TextEdit {
                map,
                piece: text.ok_or(Uncovered::Text(i, Unmapped::OtherMarkup))?,
                breaks: &[],
            };
            return edit.splices((&old, &new), self.paragraph_of(at.start), out);
        }
        let mut sides = None;
        if !piece.takes_text() {
            let kept = new.find(&old).filter(|_| piece.holds != Holds::Cut);
            let Some(kept) = kept else {
                // It goes, if there is no more to it.
                if !new.is_empty() || piece.stays || piece.holds == Holds::Cut {
                    return Err(Uncovered::Text(i, Unmapped::OtherMarkup));
                }
                out.push((piece.text.clone(), String::new()));
                return Ok(());
            };
            if piece.holds == Holds::Stretch {
                let kept = new[..kept].chars().count();
                let kept = kept..kept + old.chars().count();
                return self.beside(i, piece, (at, kept), out);
            }
            sides = Some(kept);
        }
        let breaks = letters.iter().enumerate().filter(|(_, l)| l.is_mark());
        let breaks: Result<Vec<String>, _> = breaks
            .map(|(k, _)| self.paragraph_break(i, piece, at.start + k, at.end))
            .collect();
        let breaks = breaks?;
        let n = self.paragraph_of(at.start);
        let edit = |breaks| TextEdit { map, piece, breaks };
        let Some(kept) = sides else {
            return edit(&breaks).splices((&old, &new), n, out);
        };
        // The element itself is not written anew.
        let (before, after) = (&new[..kept + old.len()], &new[kept..]);
        let (first, rest) = breaks.split_at(before.matches(BREAK).count());
        edit(first).splices((&old, before), n, out)?;
        edit(rest).splices((&old, after), n, out)
    }

    /// Whether `letters`, which `piece` of old paragraph `i` holds now, have
    /// its first and last still at their ends, so that what changed is within
    /// it. The words alone cannot tell: "aa" with another "a" can be either.
    fn is_inside(&self, i: usize, piece: &TextSpan, letters: &[Letter]) -> bool {
        if piece.holds != Holds::Stretch {
            return false;
        }
        let Ok(span) = self.weaver.span(i) else {
            return false;
        };
        let before = span.pieces.iter().take_while(|other| *other != piece);
        let start: usize = before
            .map(|other| other.decoded(self.weaver.map.xml()).map_or(0, |t| t.len()))
            .sum();
        let numbers = self.weaver.old[i].identity.numbers().skip(start);
        let numbers: Vec<u64> = numbers.take(piece.shows.len()).collect();
        let ends = piece.shows.char_indices().map(|(at, _)| numbers.get(at));
        let old: Vec<u64> = ends.flatten().copied().collect();
        let ([first, .., last], [a, .., z]) = (&old[..], letters) else {
            return false;
        };
        if old.contains(&0) || (a.id, z.id) != (*first, *last) {
            return false;
        }
        // Those that stayed are in the order that they were in.
        let mut there = old.iter();
        let known = letters.iter().filter(|letter| old.contains(&letter.id));
        known.clone().count() < letters.len().max(old.len())
            && known.clone().all(|letter| there.any(|id| *id == letter.id))
    }

    /// Text on the sides of `piece`, which is not in a run and keeps `kept`
    /// of the letters `at`: in runs of its own.
    fn beside(
        &self,
        i: usize,
        piece: &TextSpan,
        (at, kept): (Range<usize>, Range<usize>),
        out: &mut Vec<Splice>,
    ) -> Result<(), Uncovered> {
        let p = self.weaver.prefix(i)?;
        let n = self.paragraph_of(at.start);
        let letters = &self.letters[at];
        let (before, after) = (&letters[..kept.start], &letters[kept.end..]);
        for (place, letters) in [(piece.text.start, before), (piece.text.end, after)] {
            if !letters.is_empty() {
                out.push((place..place, self.weaver.runs(n, p, letters)?));
            }
        }
        Ok(())
    }

    /// The end of a paragraph at the mark `at` in a run that goes on in the
    /// next, up to `end`.
    fn paragraph_break(
        &self,
        i: usize,
        piece: &TextSpan,
        at: usize,
        end: usize,
    ) -> Result<String, Uncovered> {
        let weaver = self.weaver;
        let run = &piece.run;
        let declares = |tag: Option<&Range<usize>>| tag.is_some_and(|tag| weaver.declares(tag));
        if declares(Some(&run.tag)) || run.around.iter().any(|tag| declares(Some(tag))) {
            return Err(Uncovered::Paragraphs);
        }
        let n = self.paragraph_of(at) + 1;
        let next = self.letters[at + 1..end].iter().find(|l| !l.is_mark());
        let is = weaver.new.get(n).ok_or(Uncovered::Paragraphs)?;
        let props = if weaver.old[i].pap.style == is.pap.style {
            Cow::Borrowed(weaver.xml(run.props.as_ref()))
        } else {
            // The same properties can look another way in another style.
            next.map_or(Ok(Cow::default()), |letter| weaver.run_props(n, letter))?
        };
        let (p, r) = (weaver.prefix(i)?, name(weaver.xml(Some(&run.tag))));
        // The links and tracked changes around it go on too.
        let around: Vec<&str> = run.around.iter().map(|tag| weaver.xml(Some(tag))).collect();
        let ends = around.iter().rev().map(|tag| format!("</{}>", name(tag)));
        let (ends, begin): (String, String) = (ends.collect(), around.concat());
        let open = weaver.opening(n, (i, self.kept_mark(n)))?;
        Ok(format!("</{r}>{ends}</{p}p>{open}{begin}<{r}>{props}"))
    }

    /// The letters at the mark of old paragraph `i`: text before it, and
    /// whole paragraphs after it. `props` go before them in a paragraph that
    /// is one tag.
    fn mark(
        &self,
        (i, span): (usize, &ParagraphSpan),
        props: &str,
        at: Range<usize>,
        out: &mut Vec<Splice>,
    ) -> Result<(), Uncovered> {
        let weaver = self.weaver;
        let letters = &self.letters[at.clone()];
        let Some(mark) = letters.iter().position(Letter::is_mark) else {
            // Nothing is put where a mark was: there is a piece before it.
            if !letters.is_empty() {
                return Err(Uncovered::Paragraphs);
            }
            out.push((span.close.clone(), String::new()));
            return Ok(());
        };
        if mark > 0 || !props.is_empty() {
            let p = weaver.prefix(i)?;
            let runs = weaver.runs(self.paragraph_of(at.start), p, &letters[..mark])?;
            if !span.close.is_empty() {
                out.push((span.close.start..span.close.start, runs));
            } else if span.is_one_tag(weaver.map.xml()) {
                let end = span.open.end - "/>".len()..span.open.end;
                out.push((end, format!(">{props}{runs}</{p}p>")));
            } else {
                return Err(Uncovered::Paragraphs);
            }
        }
        let mut after = at.start + mark + 1;
        let mut added = String::new();
        while after < at.end {
            let text = self.letters[after..at.end].iter();
            let length = text.take_while(|letter| !letter.is_mark()).count();
            if after + length == at.end {
                return Err(Uncovered::Paragraphs);
            }
            let n = self.paragraph_of(after);
            let text = &self.letters[after..after + length];
            added.push_str(&weaver.whole(n, (i, self.kept_mark(n)), text)?);
            after += length + 1;
        }
        if !added.is_empty() {
            out.push((span.close.end..span.close.end, added));
        }
        Ok(())
    }
}

/// The number of marks before each of `letters`.
fn numbers(letters: &[Letter]) -> Vec<usize> {
    let mut marks = 0;
    let before = letters.iter().map(|letter| {
        let before = marks;
        marks += usize::from(letter.is_mark());
        before
    });
    before.collect()
}

/// Whether a paragraph stays on one side of old paragraph `i`, which is
/// taken out. Two tables without one between them would be one table.
fn stays_apart<'a>(
    gone: &[bool],
    block: &Block,
    i: usize,
    span: impl Fn(usize) -> Result<&'a ParagraphSpan, Uncovered>,
) -> bool {
    let is_gone = |i: usize| block.old.contains(&i) && gone[i - block.old.start];
    let before = (block.old.start..=i).rev();
    let before = before.take_while(|&k| is_gone(k)).last();
    let after = (i..block.old.end).take_while(|&k| is_gone(k)).last();
    let beside = |k: Option<usize>, next: fn(&ParagraphSpan) -> bool| {
        k.is_some_and(|k| span(k).is_ok_and(next))
    };
    beside(before, |span| span.after_paragraph) || beside(after, |span| span.before_paragraph)
}

/// Whether two paragraphs differ only in their text and its looks.
fn same_format(a: &Paragraph, b: &Paragraph) -> bool {
    a.pap == b.pap && same_besides(a, b)
}

/// Whether they differ only in that and in the format of the paragraph.
fn same_besides(a: &Paragraph, b: &Paragraph) -> bool {
    // The last mark of a cell is as any other in the file.
    let kind = |mark| match mark {
        Mark::CellEnd => Mark::Paragraph,
        mark => mark,
    };
    kind(a.mark) == kind(b.mark)
        && a.bibliography_entry == b.bibliography_entry
        && a.mark_chp == b.mark_chp
        && a.row == b.row
        && a.section == b.section
}

/// What gives the paragraph at `span` the `w:pPr` `props`.
pub(super) fn with_properties(xml: &str, span: &ParagraphSpan, props: &str, p: &str) -> Splice {
    let open = span.open.end;
    match &span.props {
        Some(at) => (at.clone(), props.to_string()),
        None if span.is_one_tag(xml) => (open - "/>".len()..open, format!(">{props}</{p}p>")),
        None => (open..open, props.to_string()),
    }
}

/// Whether `is` differs from `was` in its text and in what can be written of
/// its format.
fn is_reformatted(was: &Paragraph, is: &Paragraph) -> bool {
    is_like(&was.pap, &is.pap) && same_besides(was, is)
}

/// `props`, a `w:pPr` or nothing without the look of the mark, with that.
pub(super) fn with_mark(props: &str, mark: &str, p: &str) -> String {
    if mark.is_empty() {
        return props.to_string();
    }
    match mark_place(props, p) {
        Some(at) => format!("{}{mark}{}", &props[..at], &props[at..]),
        None => format!("<{p}pPr>{mark}</{p}pPr>"),
    }
}

/// The name in the start tag `tag`, with its prefix.
pub(super) fn name(tag: &str) -> &str {
    let tag = tag.strip_prefix('<').unwrap_or(tag);
    let end = tag.find(|c: char| c.is_ascii_whitespace() || matches!(c, '>' | '/'));
    &tag[..end.unwrap_or(tag.len())]
}

/// How the piece of a paragraph is to be edited.
fn kind_of(piece: &TextSpan) -> Kind {
    match piece.holds {
        Holds::Text => Kind::Text,
        Holds::Character => Kind::Character,
        Holds::Cut => Kind::Closed,
        _ if piece.shows.is_empty() => Kind::Closed,
        Holds::Thing => Kind::Thing,
        Holds::Stretch => Kind::Apart,
    }
}

/// Whether there is something in the file here that the document has no
/// letter for, so that it cannot be seen to go.
fn shows_nothing(piece: &TextSpan) -> bool {
    !piece.is_text() && piece.shows.is_empty()
}

/// The element for `c`, if it has one of its own, in a run with `props`. A
/// field is runs of its own, as Word has it, so the run ends for that and
/// goes on after it.
fn element_of((p, props): (&str, &str), c: char) -> Option<String> {
    Some(match c {
        chars::TAB => format!("<{p}tab/>"),
        chars::LINE_BREAK => format!("<{p}br/>"),
        chars::PAGE_BREAK => format!(r#"<{p}br {p}type="page"/>"#),
        chars::COLUMN_BREAK => format!(r#"<{p}br {p}type="column"/>"#),
        chars::OPTIONAL_HYPHEN => format!("<{p}softHyphen/>"),
        chars::NONBREAKING_HYPHEN => format!("<{p}noBreakHyphen/>"),
        _ => {
            let field = field_runs(p, props, c)?;
            format!("</{p}r>{field}<{p}r>{props}")
        }
    })
}

fn has_element(c: char) -> bool {
    element_of(("", ""), c).is_some()
}

/// The field that `c` stands for, if it does, as runs with `props`.
fn field_runs(p: &str, props: &str, c: char) -> Option<String> {
    let (code, shown) = field_of(c)?;
    let code = escape(code);
    let code = format!(r#"<{p}instrText xml:space="preserve">{code}</{p}instrText>"#);
    let edge = |kind| format!(r#"<{p}fldChar {p}fldCharType="{kind}"/>"#);
    let [begin, separate, end] = ["begin", "separate", "end"].map(edge);
    let shown = format!("<{p}t>{shown}</{p}t>");
    let parts = [begin, code, separate, shown, end];
    Some(
        parts
            .map(|part| format!("<{p}r>{props}{part}</{p}r>"))
            .concat(),
    )
}

/// `text`, which can have tabs and breaks, as the contents of a run.
fn elements((p, props): (&str, &str), text: &str) -> String {
    let mut out = String::new();
    for part in text.split_inclusive(has_element) {
        let last = part.chars().next_back().filter(|&c| has_element(c));
        let text = &part[..part.len() - last.map_or(0, char::len_utf8)];
        if !text.is_empty() {
            let text = escape(text);
            out.push_str(&format!(r#"<{p}t xml:space="preserve">{text}</{p}t>"#));
        }
        out.extend(last.and_then(|c| element_of((p, props), c)));
    }
    out
}

/// Paragraph `n` can have `text` as it is.
fn check_plain(text: &str, n: usize) -> Result<(), Uncovered> {
    let plain = |c: char| c == BREAK || has_element(c) || is_plain(c);
    if text.chars().all(plain) {
        Ok(())
    } else {
        Err(Uncovered::Characters(n))
    }
}

/// The change of the text of `piece`, which is plain and in one element, from
/// `old` to `new`, in paragraph `n`.
pub(super) fn text_splices(
    (map, piece): (&SourceMap, &TextSpan),
    texts: (&str, &str),
    n: usize,
    out: &mut Vec<Splice>,
) -> Result<(), Uncovered> {
    if texts.0 == texts.1 {
        return Ok(());
    }
    if texts.1.contains(|c| c == BREAK || has_element(c)) {
        return Err(Uncovered::Characters(n));
    }
    let breaks = &[];
    TextEdit { map, piece, breaks }.splices(texts, n, out)
}

/// The same for text that is in `first` and then in each of `more`. What is new goes
/// where the change begins, and the others keep what is left of theirs, so that no
/// run goes.
pub(super) fn split_text_splices(
    map: &SourceMap,
    (first, more): (&TextSpan, &[TextSpan]),
    (old, new): (&str, &str),
    n: usize,
    out: &mut Vec<Splice>,
) -> Result<(), Uncovered> {
    let start = shared_bytes(old.chars().zip(new.chars()));
    let ends = old[start..].chars().rev().zip(new[start..].chars().rev());
    let end = shared_bytes(ends);
    let mut added = Some(&new[start..new.len() - end]);
    let gone = start..old.len() - end;
    let mut at = 0;
    for piece in std::iter::once(first).chain(more) {
        let was = piece.decoded(map.xml()).ok_or(Uncovered::NotReproduced)?;
        let own = at..at + was.len();
        at = own.end;
        let before = &was[..gone.start.clamp(own.start, own.end) - own.start];
        let after = &was[gone.end.clamp(own.start, own.end) - own.start..];
        let here = added.take_if(|_| start <= own.end).unwrap_or_default();
        let is = [before, here, after].concat();
        text_splices((map, piece), (&was, &is), n, out)?;
    }
    Ok(())
}

/// `text` in a control that has none, in a run of its own that looks as the control
/// says. It is in paragraph `n`.
pub(super) fn blank_splices(
    (xml, blank): (&str, &Blank),
    text: &str,
    n: usize,
    out: &mut Vec<Splice>,
) -> Result<(), Uncovered> {
    if text.contains(|c| c == BREAK || has_element(c)) {
        return Err(Uncovered::Characters(n));
    }
    check_plain(text, n)?;
    let tag = &xml[blank.tag.clone()];
    let whole = name(tag);
    let p = whole.strip_suffix("sdtContent");
    let p = p.ok_or(Uncovered::NotReproduced)?;
    let open = tag.trim_end_matches(['/', '>']);
    let look = blank.look.clone().map_or("", |at| &xml[at]);
    let has_edge = text.starts_with(' ') || text.ends_with(' ');
    let space = if has_edge {
        r#" xml:space="preserve""#
    } else {
        ""
    };
    let text = escape(text);
    let run = format!("<{p}r>{look}<{p}t{space}>{text}</{p}t></{p}r>");
    out.push((blank.content.clone(), format!("{open}>{run}</{whole}>")));
    out.extend(blank.placeholder.clone().map(|at| (at, String::new())));
    Ok(())
}

/// A piece whose text changes.
struct TextEdit<'a> {
    map: &'a SourceMap,
    piece: &'a TextSpan,
    /// What stands for each `BREAK` in its new text.
    breaks: &'a [String],
}

impl TextEdit<'_> {
    /// The smallest change that turns the text from `old` into `new`, and
    /// the attribute that keeps spaces at its ends if it now needs one. It
    /// is in new paragraph `n`.
    fn splices(
        &self,
        (old, new): (&str, &str),
        n: usize,
        out: &mut Vec<Splice>,
    ) -> Result<(), Uncovered> {
        let start = shared_bytes(old.chars().zip(new.chars()));
        let ends = old[start..].chars().rev().zip(new[start..].chars().rev());
        let end = shared_bytes(ends);
        let added = &new[start..new.len() - end];
        check_plain(added, n)?;
        let place = |at| {
            let place = self.map.place_of(self.piece, at);
            place.ok_or(Uncovered::NotReproduced)
        };
        let at = place(start)?..place(old.len() - end)?;
        let run = self.map.xml().get(self.piece.run.tag.clone());
        let p = run.and_then(|run| name(run).strip_suffix('r'));
        let p = p.ok_or(Uncovered::NotReproduced)?;
        let props = self.piece.run.props.clone();
        let props = props.map_or("", |at| &self.map.xml()[at]);
        if !self.piece.is_text() {
            // Text beside a tab or the like gets elements of its own in the
            // same run.
            out.push((
                at,
                self.with_breaks(added, |text| elements((p, props), text), "", ""),
            ));
            return Ok(());
        }
        // A tab or the like or a paragraph's end ends this element, and the
        // text after it is in another.
        let first = new.split(|c| c == BREAK || has_element(c)).next();
        let first = first.unwrap_or_default();
        if !self.piece.preserves_space && (first.starts_with(' ') || first.ends_with(' ')) {
            let preserve = preserve_space(self.map.xml(), &self.piece.text_tag);
            out.push(preserve.ok_or(Uncovered::NotReproduced)?);
        }
        // Deleted text is in an element of another name.
        let tag = name(&self.map.xml()[self.piece.text_tag.clone()]);
        let (close, open) = (
            format!("</{tag}>"),
            format!(r#"<{tag} xml:space="preserve">"#),
        );
        let texts = |text: &str| {
            let parts = text.split_inclusive(has_element).map(|part| {
                let last = part.chars().next_back();
                match last.and_then(|c| Some((c, element_of((p, props), c)?))) {
                    Some((c, element)) => {
                        let text = escape(&part[..part.len() - c.len_utf8()]);
                        format!("{text}{close}{element}{open}")
                    }
                    None => escape(part).to_string(),
                }
            });
            parts.collect()
        };
        out.push((at, self.with_breaks(added, texts, &close, &open)));
        Ok(())
    }

    /// `text` as `write` has it, with each break between `close` and `open`.
    fn with_breaks(
        &self,
        text: &str,
        write: impl Fn(&str) -> String,
        close: &str,
        open: &str,
    ) -> String {
        let mut parts = text.split(BREAK);
        let mut out = parts.next().map(&write).unwrap_or_default();
        for (part, end) in parts.zip(self.breaks) {
            out.extend([close, end, open, &write(part)]);
        }
        out
    }
}

/// Adds `xml:space="preserve"` to the start tag of a text element at `place`
/// in `xml`, or gives the attribute that value.
pub(super) fn preserve_space(xml: &str, place: &Range<usize>) -> Option<Splice> {
    const NAME: &str = "xml:space";
    let tag = xml.get(place.clone())?;
    let at = |k: usize| place.start + k;
    if let Some(name) = tag.find(NAME) {
        let open = name + tag[name..].find(['"', '\''])?;
        let quote = tag[open..].chars().next()?;
        let close = open + 1 + tag[open + 1..].find(quote)?;
        return Some((at(open + 1)..at(close), "preserve".into()));
    }
    let end = tag.find(|c: char| c.is_ascii_whitespace() || c == '>')?;
    Some((at(end)..at(end), format!(r#" {NAME}="preserve""#)))
}

/// The length of the characters at the start of `both` that are the same.
fn shared_bytes(both: impl Iterator<Item = (char, char)>) -> usize {
    both.take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum()
}
