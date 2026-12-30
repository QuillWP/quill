//! Tables with text flowing around them. Such a table leaves the column as
//! a frame does, in the views where frames are placed: its rows are laid
//! out as any table's are, then moved to where it floats. In Normal and
//! Outline view it stays in the text.

use super::frames::FrameBox;
use super::layout_engine::PlaceBuild;
use super::{Block, DocView};
use quill_core::para::chars;
use quill_core::props::Frame;
use quill_core::table;
use quill_layout::Clear;
use quill_layout::paginate::Gap;

/// How far, in points, two edges can cross and still only be touching.
const NEAR: f32 = 0.5;

/// A floating table, placed.
pub(super) struct Floated {
    pub frame: FrameBox,
    pub rows: Vec<Block>,
    /// The area the text keeps out of.
    pub clear: Clear,
}

/// What a floating table keeps clear, and the page it does so on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TableClear {
    pub clear: Clear,
    /// The table's first paragraph, and where it comes in the text.
    pub first: usize,
    pub anchor: f32,
    page: usize,
    /// The document y of the page's first line, and of the page's top: a
    /// repeated table header goes between them.
    from: f32,
    page_top: f32,
}

impl Block {
    /// Move a table row, with the tables in it, by `dx` and `dy`.
    fn shift(&mut self, dx: f32, dy: f32) {
        self.top += dy;
        let Some(row) = &mut self.row else {
            return;
        };
        let across = |cells: &mut Vec<(usize, usize, f32, f32)>| {
            for c in cells {
                c.2 += dx;
                c.3 += dx;
            }
        };
        across(&mut row.cells);
        for n in &mut row.nested {
            n.top += dy;
            across(&mut n.geom.cells);
        }
    }
}

impl DocView {
    /// Whether the table paragraph `i` is in floats, in the views that
    /// place it.
    pub(super) fn in_floating_table(&self, i: usize) -> bool {
        let paras = &self.doc.main.paras;
        if !paras.get(i).is_some_and(|p| p.pap.in_table) {
            return false;
        }
        // The first row end of the outermost table at or after `i` has the
        // row's settings.
        paras[i..]
            .iter()
            .find(|p| p.mark == quill_core::para::Mark::RowEnd && p.pap.level() == 1)
            .and_then(|p| p.row.as_ref())
            .is_some_and(|r| r.float.is_some())
    }

    /// Place the table that starts at paragraph `i`, which comes at `y` in
    /// the text, as floating table number `index`. None for a table that
    /// does not float, or that stays in the text because no page could
    /// hold it whole or it has footnotes, which a floated table cannot
    /// give a page.
    pub(super) fn place_floating_table(
        &self,
        i: usize,
        y: f32,
        index: usize,
        height: &dyn Fn(usize) -> f32,
        (tops, xs): (&mut [f32], &mut [f32]),
    ) -> Option<Floated> {
        let paras = &self.doc.main.paras;
        if !self.frames_on() || self.outline || (i > 0 && paras[i - 1].pap.in_table) {
            return None;
        }
        let first_row = table::row_at_level(paras, i, 1)?;
        let float = table::row_props(paras, &first_row, self.column_twips(i)).float?;
        let (_, last) = self.table_around(i)?;
        if last + 1 >= paras.len()
            || paras[i..=last]
                .iter()
                .any(|p| p.text.contains(chars::FOOTNOTE))
        {
            return None;
        }
        let rows = self.table_rows_at_origin(i, last, height, (tops, xs));
        let cells = || {
            rows.iter()
                .filter_map(|b| b.row.as_ref())
                .flat_map(|r| &r.cells)
        };
        let left = cells().map(|c| c.2).reduce(f32::min)?;
        let right = cells().map(|c| c.3).reduce(f32::max)?;
        let top = rows.first()?.top;
        let (w, h) = (right - left, rows.last().map(|b| b.top + b.height)? - top);
        let at = Frame {
            h: float.h,
            h_rel: float.h_rel,
            v: float.v,
            v_rel: float.v_rel,
            ..Default::default()
        };
        let column = self.column_twips(i) as f32 / 20.0;
        let (x, mut fy) = self.position_box(&at, (w, h), y, column, false);
        if !self.pagination.pages.is_empty() {
            let (page, _, local) = self.on_page(fy);
            let room = self.page_body_height(page);
            if h > room {
                return None;
            }
            // It stays within the page's text area: down from above the
            // top, and with no page after to move to, up from past the
            // foot.
            fy = self.doc_y_on_page(page, local.clamp(0.0, room - h));
        }
        let (dx, dy) = (x - left, fy - top);
        let mut rows = rows;
        rows.iter_mut().for_each(|b| b.shift(dx, dy));
        tops[i..=last].iter_mut().for_each(|t| *t += dy);
        xs[i..=last].iter_mut().for_each(|v| *v += dx);
        super::layout_engine::place_merged_diagonals(&mut rows);
        let from = float.from_text;
        let pt = |t: i32| t as f32 / 20.0;
        let mut clear = Clear {
            top: fy - pt(from.top),
            bottom: fy + h + pt(from.bottom),
            left: x - pt(from.left),
            right: x + w + pt(from.right),
        };
        // It keeps no text out above its page: that is the page before.
        if let Some(band) = self.page_bands(self.on_page(fy).0).next() {
            clear.top = clear.top.max(band.y.min(fy));
        }
        Some(Floated {
            frame: FrameBox {
                first: i,
                last,
                x,
                y: fy,
                w,
                h,
                from_text: 0.0,
                drop: false,
                table: Some(index),
            },
            rows,
            clear,
        })
    }

    /// What the floating table `float`, which comes at `anchor` in the text,
    /// keeps clear.
    pub(super) fn table_clear(&self, float: &Floated, anchor: f32) -> TableClear {
        let page = self.on_page(float.frame.y).0;
        let band = self.page_bands(page).next();
        TableClear {
            clear: float.clear,
            first: float.frame.first,
            anchor,
            page,
            from: band.map_or(0.0, |b| b.y),
            page_top: band.map_or(0.0, |b| b.y + b.column_top() - b.top),
        }
    }

    /// A floating table's own place in the text can go over to the next page
    /// when rows make way for it. The table goes with it, the rows move back
    /// and so does the table, for ever. Of the tables that have changed page
    /// since `before`, hold the earlier place, so the rows stay down.
    pub(super) fn hold_moving_tables(&mut self, before: &[TableClear]) {
        for new in &self.pagination.table_clears {
            let old = before.iter().find(|c| c.first == new.first);
            if let Some(old) = old.filter(|c| c.page != new.page) {
                let earlier = if old.page < new.page { old } else { new };
                self.pagination.held_clears.push(*earlier);
            }
        }
    }

    /// Move the rows placed last down past every floating table in their
    /// way, as Word does: the rows above it stay, and the table goes on
    /// below it. A floating table that comes later in the text counts from
    /// where it was placed the time before.
    pub(super) fn settle_rows(&self, pb: &mut PlaceBuild) {
        let at = std::mem::replace(&mut pb.unsettled, pb.blocks.len());
        let rows = &pb.blocks[at..];
        let cells = || {
            rows.iter()
                .filter_map(|b| b.row.as_ref())
                .flat_map(|r| &r.cells)
        };
        let (Some(head), Some(tail)) = (rows.first(), rows.last()) else {
            return;
        };
        let (first, last, top) = (head.first, tail.last, head.top);
        let height = tail.top + tail.height - top;
        let later = self
            .pagination
            .table_clears
            .iter()
            .filter(|c| c.first > first);
        let left = cells().map(|c| c.2).fold(f32::MAX, f32::min);
        let right = cells().map(|c| c.3).fold(f32::MIN, f32::max);
        let clears: Vec<&TableClear> = pb
            .table_clears
            .iter()
            .chain(later)
            .chain(&self.pagination.held_clears)
            .filter(|c| c.clear.left < right - NEAR && c.clear.right > left + NEAR)
            .collect();
        let (mut down, mut gap) = (0.0, Gap::default());
        // Each step goes past one of them for good.
        for _ in 0..clears.len() {
            let Some((past, page)) = clears
                .iter()
                .find_map(|c| Some((self.past_clear(c, first, top + down, height)?, c.page)))
            else {
                break;
            };
            if gap.page != page {
                gap = Gap { height: 0.0, page };
            }
            gap.height += past;
            down += past;
        }
        if down > 0.0 {
            pb.blocks[at].gap = gap;
            pb.blocks[at..].iter_mut().for_each(|b| b.shift(0.0, down));
            pb.tops[first..=last].iter_mut().for_each(|t| *t += down);
            pb.y += down;
        }
    }

    /// How far down rows `height` tall at `y`, the first in paragraph
    /// `first`, go to be past `c`. None when it is not in their way.
    fn past_clear(&self, c: &TableClear, first: usize, y: f32, height: f32) -> Option<f32> {
        if y < c.from - NEAR {
            return None;
        }
        // A header repeated above the rows, at the top of the page, has to
        // be clear of it too.
        let header = self
            .page_bands(c.page)
            .find(|b| b.para == first && b.line == 0)
            .and_then(|b| b.header)
            .filter(|_| y < c.from + NEAR)
            .map(|h| h.height());
        let top = if header.is_some() { c.page_top } else { y };
        let header = header.unwrap_or(0.0);
        (c.clear.top < top + header + height - NEAR && c.clear.bottom > top + NEAR)
            .then_some(c.clear.bottom - top + header)
    }

    /// The rows that hold paragraph `p`, a floating table's or the
    /// column's, and the index of the one it is in.
    pub(super) fn rows_holding(&self, p: usize) -> (&[Block], usize) {
        for rows in &self.layout_cache.floats {
            if let Some(k) = rows.iter().position(|b| (b.first..=b.last).contains(&p)) {
                return (rows, k);
            }
        }
        let k = self.block_at(self.layout_cache.tops[p]);
        (&self.layout_cache.blocks, k)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_base::canvas::Rect;
    use quill_core::Position;
    use quill_layout::Fonts;

    const BODY: &str = "Text that is long enough to run on past a table and down the page. ";

    /// A two row table 144 points wide, placed by `words`, between a first
    /// paragraph and a long one.
    fn view(words: &str, page_view: bool, fonts: &mut Fonts) -> DocView {
        let row = format!(r"\trowd{words}\cellx1440\cellx2880 \pard\intbl one\cell two\cell\row ");
        let rtf = format!(
            r"{{\rtf1\pard Before\par {row}{row}\pard {}\par}}",
            BODY.repeat(12)
        );
        let doc = quill_formats::rtf::read(rtf.as_bytes()).unwrap();
        let mut view = DocView::new(doc, "Float".into());
        view.page_view = page_view;
        view.area = Rect::new(0.0, 0.0, 900.0, 900.0);
        view.update_layout(fonts);
        view
    }

    /// The paragraph after the table.
    fn body(view: &DocView) -> usize {
        view.doc.main.paras.len() - 1
    }

    #[test]
    fn text_flows_beside_a_floating_table() {
        let Some(mut fonts) = crate::test_support::test_fonts() else {
            return;
        };
        let words = r"\tphcol\tposxl\tpvpara\tposy0\tdfrmtxtRight180";
        let v = view(words, true, &mut fonts);
        let f = v.pagination.frames[0];
        assert_eq!((f.table, f.first), (Some(0), 1));
        assert!((f.w - 144.0).abs() < 0.5, "{}", f.w);
        // The body starts level with the table, to its right, and returns
        // to the margin below it.
        let p = body(&v);
        assert!((v.layout_cache.tops[p] - f.y).abs() < 0.5);
        let lines = &v.layout(p).lines;
        assert!(lines[0].left >= f.x + f.w + 8.9, "{}", lines[0].left);
        assert_eq!(lines.last().unwrap().left, 0.0);
        // The table's rows are not in the column, and a click in the
        // second cell goes to its paragraph.
        assert!(v.layout_cache.blocks.iter().all(|b| b.row.is_none()));
        assert_eq!(v.layout_cache.floats[0].len(), 2);
        let cell = v.layout_cache.floats[0][0].row.as_ref().unwrap().cells[1];
        let (hit, _) = v.hit_doc(cell.2 + 5.0, f.y + 5.0);
        assert_eq!(hit.para, cell.0);
        // Normal view keeps the table in the text.
        let v = view(words, false, &mut fonts);
        assert!(v.pagination.frames.is_empty());
        assert!(v.layout_cache.blocks.iter().any(|b| b.row.is_some()));
        assert!(v.layout(body(&v)).lines.iter().all(|l| l.left == 0.0));
    }

    #[test]
    fn a_floating_table_goes_where_its_position_says() {
        let Some(mut fonts) = crate::test_support::test_fonts() else {
            return;
        };
        let column = |v: &DocView| v.column_twips(1) as f32 / 20.0;
        let v = view(r"\tphmrg\tposxr\tpvpara\tposy0", true, &mut fonts);
        let f = v.pagination.frames[0];
        assert!((f.x + f.w - column(&v)).abs() < 0.5);
        assert!(v.layout(body(&v)).lines[0].left < 1.0, "text on the left");
        // At the foot of the margins, below where it comes in the text:
        // the text beside it there wraps.
        let v = view(r"\tphmrg\tposxc\tpvmrg\tposyb", true, &mut fonts);
        let f = v.pagination.frames[0];
        assert!((f.y + f.h - v.page_body_height(0)).abs() < 0.5, "{}", f.y);
        // Above where it comes in the text: the earlier paragraph moves
        // out of its way.
        let v = view(r"\tphcol\tposxl\tpvmrg\tposyt", true, &mut fonts);
        let f = v.pagination.frames[0];
        assert_eq!(f.y, 0.0);
        assert!(v.layout(0).lines[0].left >= f.w, "text above wraps");
    }

    /// A page of rows with a heading row repeated on each page, then a
    /// floating table `down` twips from the top margin, `tall` rows of it.
    fn rows_then_float(rows: usize, down: i32, tall: usize, fonts: &mut Fonts) -> DocView {
        let row = |words: &str, text: &str| {
            format!(r"\trowd\trrh-400{words}\cellx9000 \pard\intbl {text}\cell\row ")
        };
        let float = format!(r"\tphmrg\tposxr\tpvmrg\tposy{down}");
        let small = format!(r"\trowd\trrh-400{float}\cellx1440 \pard\intbl F\cell\row ");
        let rtf = format!(
            r"{{\rtf1 {}{}\pard Between\par {}\pard End\par}}",
            row(r"\trhdr", "Head"),
            row("", "Row").repeat(rows),
            small.repeat(tall)
        );
        let doc = quill_formats::rtf::read(rtf.as_bytes()).unwrap();
        let mut view = DocView::new(doc, "Rows".into());
        view.page_view = true;
        view.area = Rect::new(0.0, 0.0, 900.0, 900.0);
        view.update_layout(fonts);
        view
    }

    /// Each row's page and its top and foot there, the repeated headings
    /// included.
    fn places(v: &DocView) -> Vec<(usize, f32, f32)> {
        let row = |b: &Block| {
            let (page, _, y) = v.on_page(b.top);
            (page, y, y + b.height)
        };
        let headings = v.pagination.bands.iter().filter_map(|b| {
            let h = b.header?.height();
            Some((b.page, b.header_top(), b.header_top() + h))
        });
        let rows = v.layout_cache.blocks.iter().filter(|b| b.row.is_some());
        rows.map(row).chain(headings).collect()
    }

    /// The floating table's page and its top and foot, checked to have no
    /// row or repeated heading across it.
    fn clear_of_rows(v: &DocView) -> (usize, f32, f32) {
        let f = v.pagination.frames[0];
        let (page, _, top) = v.on_page(f.y);
        let foot = top + f.h;
        for (p, a, b) in places(v) {
            let over = p == page && a < foot - NEAR && b > top + NEAR;
            assert!(
                !over,
                "a row at {a}..{b} is under the table at {top}..{foot}"
            );
        }
        (page, top, foot)
    }

    #[test]
    fn rows_before_a_floating_table_make_way_for_it() {
        let Some(mut fonts) = crate::test_support::test_fonts() else {
            return;
        };
        let v = rows_then_float(12, 2000, 2, &mut fonts);
        let (page, top, foot) = clear_of_rows(&v);
        assert_eq!((page, top.round()), (0, 100.0));
        // The rows above it stay, and the next starts at its foot.
        let rows = places(&v);
        assert_eq!(rows[0].1, 0.0);
        assert!(rows.iter().any(|r| r.2 <= top + NEAR && r.2 > top - 20.5));
        assert!(rows.iter().any(|r| (r.1 - foot).abs() < 1.0));
        // Out of the way, across the page, nothing moves.
        let gaps = |v: &DocView| {
            v.layout_cache
                .blocks
                .iter()
                .filter(|b| b.gap.height > 0.0)
                .count()
        };
        assert_eq!(gaps(&v), 1);
        let v = rows_then_float(3, 2000, 2, &mut fonts);
        assert_eq!(gaps(&v), 0);
    }

    #[test]
    fn a_repeated_heading_goes_below_a_table_at_the_top_of_its_page() {
        let Some(mut fonts) = crate::test_support::test_fonts() else {
            return;
        };
        for down in [1, 200, 410, 700, 900, 3000] {
            let v = rows_then_float(45, down, 2, &mut fonts);
            let (page, top, foot) = clear_of_rows(&v);
            assert_eq!(page, 1, "{down}");
            assert!((top - down as f32 / 20.0).abs() < 1.0, "{down}: {top}");
            let band = v.page_bands(1).next().unwrap();
            let heading = band.header.expect("a repeated heading");
            // The heading and the first row under it, 40 points, go together.
            if down < 800 {
                assert!((band.header_top() - foot).abs() < 1.0, "{down}");
                // A click on it finds the heading, not the room above.
                let (_, y) = v.doc_at_page(1, 10.0, band.header_top() + 5.0);
                assert!((heading.from..heading.to).contains(&y), "{down}");
            } else {
                assert_eq!(band.header_top(), 0.0);
            }
        }
    }

    /// Making way moved the floating table to the next page, which let the
    /// rows back up and it with them, over them again.
    #[test]
    fn rows_that_send_a_floating_table_to_the_next_page_stay_clear_of_it() {
        let Some(mut fonts) = crate::test_support::test_fonts() else {
            return;
        };
        for rows in 20..36 {
            let mut v = rows_then_float(rows, 2000, 4, &mut fonts);
            clear_of_rows(&v);
            let end = v.doc.main.paras.len() - 1;
            v.set_caret(Position::new(end, 0), false);
            v.type_text("More ");
            v.update_layout(&mut fonts);
            clear_of_rows(&v);
        }
    }

    #[test]
    fn typing_in_a_floating_table_keeps_it_floating() {
        let Some(mut fonts) = crate::test_support::test_fonts() else {
            return;
        };
        let mut v = view(r"\tphcol\tposxl\tpvpara\tposy0", true, &mut fonts);
        let before = v.pagination.frames[0].h;
        v.set_caret(Position::new(1, 3), false);
        v.type_text(" and then rather a lot more in this one cell");
        v.update_layout(&mut fonts);
        let f = v.pagination.frames[0];
        assert!(f.h > before);
        assert_eq!(v.rows_holding(1).0.len(), 2);
        // Down from the top row goes to the row under it.
        v.set_caret(Position::new(2, 0), false);
        v.line_move(true, false);
        assert_eq!(v.sel.focus.para, 5);
    }

    #[test]
    fn dragging_the_handle_moves_a_floating_table_on_the_page() {
        let Some(mut fonts) = crate::test_support::test_fonts() else {
            return;
        };
        let mut v = view(r"\tphcol\tposxl\tpvpara\tposy0", true, &mut fonts);
        v.set_caret(Position::new(1, 0), false);
        let before = v.pagination.frames[0];
        let handle = v.table_handle().expect("handle").2;
        let (x, y) = (handle.x + 5.0, handle.y + 5.0);
        let scale = v.to_window(100.0, 0.0).0 - v.to_window(0.0, 0.0).0;
        assert!(v.table_mouse_down(x, y));
        v.table_mouse_drag(x + scale, y + scale);
        assert!(v.table_mouse_up());
        v.update_layout(&mut fonts);
        let after = v.pagination.frames[0];
        assert!((after.x - before.x - 100.0).abs() < 1.0, "{}", after.x);
        assert!((after.y - before.y - 100.0).abs() < 1.0, "{}", after.y);
        assert_eq!(
            after.first, before.first,
            "it stays where it was in the text"
        );
    }

    #[test]
    fn a_table_that_cannot_float_stays_in_the_text() {
        let Some(mut fonts) = crate::test_support::test_fonts() else {
            return;
        };
        // Taller than a page.
        let v = view(r"\trrh10000\tphcol\tposxl\tpvpara\tposy0", true, &mut fonts);
        assert!(v.pagination.frames.is_empty());
        assert!(v.layout_cache.floats.is_empty());
    }
}
