//! The paragraphs of table cells in an edited document and in its file. A
//! save does not add or remove cells, so those of one are those of the other.
//! In a cell the table's style is under that of a paragraph, which gives only
//! what it does not leave at the defaults of the document.

use super::weave::Block;
use super::word_settings;
use quill_core::notes::note_start;
use quill_core::para::Mark;
use quill_core::props::{CharProps, FontId, ParaProps, StyleId};
use quill_core::{Document, Paragraph};
use std::ops::Range;

/// What the styles of paragraphs build on in some cells.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Under {
    /// The defaults of the document, and the same with what the style of the
    /// table gives there.
    pub defaults: (ParaProps, CharProps),
    pub table: (ParaProps, CharProps),
}

impl Under {
    /// Put it under a paragraph style's `pap` and `chp`: it shows wherever
    /// those have a setting at its default.
    pub fn apply(&self, doc: &Document, pap: &mut ParaProps, chp: &mut CharProps) {
        let ((dp, dc), (tp, tc)) = (&self.defaults, &self.table);
        macro_rules! under {
            ($to:ident, $from:ident, $default:ident, $($f:ident),*) => {
                $( if $to.$f == $default.$f { $to.$f = $from.$f.clone(); } )*
            };
        }
        under!(
            pap,
            tp,
            dp,
            align,
            left,
            right,
            first,
            before,
            after,
            line,
            keep_with_next,
            keep_together,
            widow_control
        );
        under!(
            chp, tc, dc, font, size, bold, italic, underline, strike, small_caps, all_caps, color,
            highlight
        );
        pap.word = quill_core::word_settings::carry(pap.word, dp.word, tp.word);
        chp.word = quill_core::word_settings::carry(chp.word, dc.word, tc.word);
        pap.word = word_settings::settled_paragraph(pap);
        chp.word = word_settings::settled(doc, chp);
    }
}

/// All there is under styles in the cells of a file.
#[derive(Debug, Default)]
pub(super) struct Unders {
    pub all: Vec<Under>,
    /// The names of the fonts in those, by their numbers.
    pub fonts: Vec<String>,
}

impl Unders {
    /// What text and a paragraph have in `style` of `doc` with nothing of
    /// their own, over the one numbered `under`.
    pub fn base(
        &self,
        doc: &Document,
        style: StyleId,
        under: Option<u32>,
    ) -> (ParaProps, CharProps) {
        let style = doc.styles.get(style);
        let (mut pap, mut chp) = (style.pap.clone(), style.chp);
        if let Some(under) = under.and_then(|k| self.all.get(k as usize)) {
            let mut under = under.clone();
            for chp in [&mut under.defaults.1, &mut under.table.1] {
                chp.font = self.font_in(doc, chp.font);
            }
            under.apply(doc, &mut pap, &mut chp);
        }
        (pap, chp)
    }

    /// The number that `doc` has for `font`; one that no text has if it does
    /// not know it.
    fn font_in(&self, doc: &Document, font: FontId) -> FontId {
        let name = self.fonts.get(usize::from(font));
        let known = name.and_then(|name| doc.fonts.iter().position(|known| known == name));
        known.map_or(FontId::MAX, |k| k as FontId)
    }
}

/// The cell a paragraph is in, or the text between tables: how many ends of
/// cells and rows are before it, and how many tables it is in. In the text of
/// all notes each note is as a cell is, for its text stays in it.
pub(super) type Cell = (usize, u8);

/// The cell of each of `paras`, the whole of a text, which is that of the notes
/// if `are_notes`.
pub(super) fn cells(paras: &[Paragraph], are_notes: bool) -> Vec<Cell> {
    let mut ends = 0;
    let of = |para: &Paragraph| {
        ends += usize::from(are_notes && note_start(para).is_some());
        let cell = (ends, para.pap.level());
        ends += usize::from(is_end(para));
        cell
    };
    paras.iter().map(of).collect()
}

fn is_end(para: &Paragraph) -> bool {
    matches!(para.mark, Mark::CellEnd | Mark::RowEnd)
}

/// Whether the cells of `old` are those of `new`, as far as their number
/// goes.
pub(super) fn are_as_many(old: &[Paragraph], new: &[Paragraph]) -> bool {
    let ends = |paras: &[Paragraph], mark| paras.iter().filter(|p| p.mark == mark).count();
    [Mark::CellEnd, Mark::RowEnd]
        .into_iter()
        .all(|mark| ends(old, mark) == ends(new, mark))
}

/// `blocks` with each one that has paragraphs of more than one cell divided
/// between them.
pub(super) fn divided(blocks: Vec<Block>, old: &[Cell], new: &[Cell]) -> Vec<Block> {
    let mut out = Vec::with_capacity(blocks.len());
    for block in blocks {
        let (mut i, mut n) = (block.old.start, block.new.start);
        while i < block.old.end || n < block.new.end {
            let was = old[i..block.old.end].first();
            let is = new[n..block.new.end].first();
            // Where the two differ, one of them has nothing in the cell that
            // comes first in the text.
            let cell = match (was, is) {
                (Some(was), Some(is)) if was != is => {
                    let later = old[i..block.old.end].contains(is);
                    if later { was } else { is }
                }
                (was, is) => match was.or(is) {
                    Some(cell) => cell,
                    None => break,
                },
            };
            let past = |cells: &[Cell], at: Range<usize>| {
                at.start + cells[at].iter().take_while(|c| *c == cell).count()
            };
            let ends = (past(old, i..block.old.end), past(new, n..block.new.end));
            out.push(Block {
                old: i..ends.0,
                new: n..ends.1,
            });
            (i, n) = ends;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_is_divided_where_a_cell_ends() {
        let (a, b, c) = ((0, 1), (1, 1), (2, 0));
        let of = |old: &[Cell], new: &[Cell]| {
            let block = Block {
                old: 0..old.len(),
                new: 0..new.len(),
            };
            let blocks = divided(vec![block], old, new);
            let ends = blocks.into_iter().map(|b| (b.old, b.new));
            ends.collect::<Vec<_>>()
        };
        assert_eq!(of(&[a, a], &[a]), [(0..2, 0..1)]);
        assert_eq!(of(&[a, b], &[a, a, b]), [(0..1, 0..2), (1..2, 2..3)]);
        assert_eq!(of(&[b], &[a, b]), [(0..0, 0..1), (0..1, 1..2)]);
        assert_eq!(
            of(&[a, b, c], &[b]),
            [(0..1, 0..0), (1..2, 0..1), (2..3, 1..1)]
        );
        assert_eq!(of(&[], &[c]), [(0..0, 0..1)]);
    }
}
