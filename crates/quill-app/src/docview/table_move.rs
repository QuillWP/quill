//! The table move handle: a small box at a table's top left corner while
//! the insertion point is in it. Click it to select the whole table; drag
//! it to another paragraph to move the table there. A floating table is
//! dragged to another place on its page instead.

use super::frames::FrameBox;
use super::{DocView, MAIN};
use crate::canvas::{Canvas, Rect, color};
use quill_core::table;
use quill_core::{FrameH, FrameRel, FrameV, Position, Selection};

/// The handle is this many points square, just outside the table.
const SIZE: f32 = 11.0;

/// The handle being dragged.
#[derive(Clone, Copy, Debug)]
pub struct TableDrag {
    /// The table's first and last paragraphs.
    pub first: usize,
    pub last: usize,
    /// Where the pointer is now, and whether it has moved off the handle.
    pub to: (f32, f32),
    pub moved: bool,
    /// Where the handle was pressed.
    from: (f32, f32),
    /// The table was already selected when the handle was pressed.
    pub was_selected: bool,
}

impl DocView {
    /// The table the insertion point is in, and its handle in window
    /// points.
    pub(crate) fn table_handle(&self) -> Option<(usize, usize, Rect)> {
        if self.outline {
            return None;
        }
        let (first, last) = self.table_around(self.sel.start().para)?;
        self.layout_cache.tops.get(first)?;
        let (blocks, k) = self.rows_holding(first);
        let b = blocks.get(k).filter(|b| b.first == first)?;
        let left = b.row.as_ref()?.cells.first()?.2;
        let (x, y) = self.to_window(left, b.top);
        // In Normal view the table can start at the window's edge.
        let x = (x - SIZE - 2.0).max(self.area.x + 1.0);
        let top = y - SIZE - 2.0;
        // Keep the handle visible while the table's top is visible. Once
        // the table scrolls above the view, its handle goes with it.
        let top = if y >= self.area.y {
            top.max(self.area.y + 1.0)
        } else {
            top
        };
        Some((first, last, Rect::new(x, top, SIZE, SIZE)))
    }

    /// Where a dragged table would go: before paragraph `p`, which is not
    /// in a table nor inside the table being moved. None to stay put.
    fn table_drop(&self, d: &TableDrag) -> Option<usize> {
        let (pos, _) = self.hit(d.to.0, d.to.1);
        let mut p = pos.para;
        // Below a paragraph's middle line, the drop goes after it.
        if let Some(l) = self.layout_cache.layouts.get(p).and_then(|l| l.as_ref())
            && let (_, wy) = self.to_window(0.0, self.layout_cache.tops[p] + l.height / 2.0)
            && d.to.1 > wy
        {
            p += 1;
        }
        let paras = &self.doc.main.paras;
        let ok = p < paras.len()
            && !paras[p].pap.in_table
            && (p == 0 || !paras[p - 1].pap.in_table || p == d.last + 1)
            && !(d.first..=d.last + 1).contains(&p);
        ok.then_some(p)
    }

    /// The table whose handle is under a window point, allowing a little
    /// slack around the box.
    fn table_handle_at(&self, wx: f32, wy: f32) -> Option<(usize, usize)> {
        let (first, last, r) = self.table_handle()?;
        let grow = Rect::new(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0);
        grow.contains(wx, wy).then_some((first, last))
    }

    /// Whether a window point is on the handle. A table at the top of a
    /// page has its handle in the header area, and the handle comes first.
    pub(super) fn on_table_handle(&self, wx: f32, wy: f32) -> bool {
        self.table_handle_at(wx, wy).is_some()
    }

    /// A right-click on the handle: select the whole table, without starting
    /// a move. Returns true if the point was on the handle. The handle sits
    /// over the line above the table, so without this the click would be
    /// taken for one on that line's text.
    pub fn select_table_at_handle(&mut self, wx: f32, wy: f32) -> bool {
        if self.table_handle_at(wx, wy).is_none() {
            return false;
        }
        self.select_table();
        true
    }

    /// A click on the handle: select the table and start a move. Returns
    /// true if the click was the handle's.
    pub(super) fn table_mouse_down(&mut self, wx: f32, wy: f32) -> bool {
        let Some((first, last)) = self.table_handle_at(wx, wy) else {
            return false;
        };
        let before = self.sel;
        self.select_table();
        self.drag = None;
        self.table_drag = Some(TableDrag {
            first,
            last,
            to: (wx, wy),
            from: (wx, wy),
            moved: false,
            was_selected: before == self.sel,
        });
        true
    }

    pub(super) fn table_mouse_drag(&mut self, wx: f32, wy: f32) -> bool {
        let Some(d) = &mut self.table_drag else {
            return false;
        };
        d.moved |= (wx - d.to.0).abs() > 3.0 || (wy - d.to.1).abs() > 3.0;
        d.to = (wx, wy);
        true
    }

    /// Let go of the handle: move the table to where it was dropped, as
    /// one step to undo.
    pub(super) fn table_mouse_up(&mut self) -> bool {
        let Some(d) = self.table_drag.take() else {
            return false;
        };
        // A click on the handle of a selected table opens Border for it.
        if !d.moved && d.was_selected {
            self.border_for_table = true;
        }
        if let Some(float) = self.floating_table_at(d.first) {
            if d.moved {
                self.move_floating_table(&d, float);
            }
            return true;
        }
        let Some(to) = d.moved.then(|| self.table_drop(&d)).flatten() else {
            return true;
        };
        if self.doc.props.track_changes {
            self.status = Some("A table can't be moved while Track Changes is on.".into());
            return true;
        }
        let start = Position::new(d.first, 0);
        let end = Position::new(d.last + 1, 0);
        let table = self.doc.copy(MAIN, start, end);
        self.doc.begin("Move Table", self.sel);
        self.doc.delete_whole_tables(MAIN, start, end);
        let count = d.last + 1 - d.first;
        let to = if to > d.last { to - count } else { to };
        let after = self.doc.insert_fragment(MAIN, Position::new(to, 0), &table);
        self.finish_edit(Selection::new(Position::new(to, 0), after));
        true
    }

    /// The placed box of the floating table that starts at `first`.
    fn floating_table_at(&self, first: usize) -> Option<FrameBox> {
        self.pagination
            .frames
            .iter()
            .find(|f| f.table.is_some() && f.first == first)
            .copied()
    }

    /// Put a floating table as far from where it was as the handle was
    /// dragged, measured from the page, as a dragged frame is.
    fn move_floating_table(&mut self, d: &TableDrag, float: FrameBox) {
        let (from, to) = (self.doc_at(d.from.0, d.from.1), self.doc_at(d.to.0, d.to.1));
        let (page, column_x, local) = self.on_page(float.y);
        let left = self.page_horizontal_margins(page).0 as f32 / 20.0 + column_x;
        let x = left + float.x + to.0 - from.0;
        let y = self.page_body_top(page) + local + to.1 - from.1;
        let t = |v: f32| (v.max(0.0) * 20.0).round() as i32;
        let width = self.column_twips(d.first);
        let sel = self.sel;
        self.doc.begin("Move Table", sel);
        let mut i = d.first;
        while i <= d.last {
            let Some(row) = table::row_at_level(&self.doc.main.paras, i, 1) else {
                break;
            };
            let mut props = table::row_props(&self.doc.main.paras, &row, width);
            if let Some(f) = &mut props.float {
                (f.h, f.h_rel) = (FrameH::At(t(x)), FrameRel::Page);
                (f.v, f.v_rel) = (FrameV::At(t(y)), FrameRel::Page);
            }
            self.doc.set_row(MAIN, row.end, props);
            i = row.end + 1;
        }
        self.finish_edit(sel);
    }

    /// The handle, and while it is dragged, a line where the table would go.
    pub(super) fn draw_table_handle(&self, c: &mut Canvas) {
        let Some((_, _, r)) = self.table_handle() else {
            return;
        };
        c.fill(r, color::WHITE);
        c.frame(r, color::GRAY_DARK);
        // A four-way arrow, drawn as a cross with arrowheads.
        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        let arm = r.w / 2.0 - 2.0;
        let t = c.hair();
        c.fill(
            Rect::new(cx - arm, cy - t / 2.0, arm * 2.0, t),
            color::BLACK,
        );
        c.fill(
            Rect::new(cx - t / 2.0, cy - arm, t, arm * 2.0),
            color::BLACK,
        );
        for k in [1.0, 2.0] {
            let w = (3.0 - k) * 2.0;
            c.fill(
                Rect::new(cx - w / 2.0, cy - arm + k - 1.0, w, t),
                color::BLACK,
            );
            c.fill(Rect::new(cx - w / 2.0, cy + arm - k, w, t), color::BLACK);
            c.fill(
                Rect::new(cx - arm + k - 1.0, cy - w / 2.0, t, w),
                color::BLACK,
            );
            c.fill(Rect::new(cx + arm - k, cy - w / 2.0, t, w), color::BLACK);
        }
        if let Some(d) = &self.table_drag
            && d.moved
            && self.floating_table_at(d.first).is_none()
            && let Some(p) = self.table_drop(d)
        {
            let (x, y) = self.to_window(self.layout_cache.xs[p], self.layout_cache.tops[p]);
            let w = (self.column_twips(p) as f32 / 20.0).max(40.0);
            c.fill(Rect::new(x, y - 1.0, w, 2.0), color::BLACK);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_core::Document;

    #[test]
    fn normal_view_table_handle_stays_visible_and_selects_the_table() {
        let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
            return;
        };
        let mut view = DocView::new(Document::new(), "Table".into());
        view.doc.insert_table(MAIN, Position::new(0, 0), 2, 2, 1440);
        view.sel = Selection::caret(Position::new(0, 0));
        view.area = Rect::new(20.0, 100.0, 800.0, 600.0);
        view.update_layout(&mut fonts);
        let table_top = view.layout_cache.blocks[0].top;
        let (_, y) = view.to_window(0.0, table_top);
        // The table starts exactly at the top edge of the visible text.
        view.scroll_y = y - view.area.y;
        let (first, last, r) = view.table_handle().expect("a handle");
        assert!(r.x >= view.area.x && r.y >= view.area.y);
        assert!(r.y + r.h <= view.area.y + view.area.h);
        view.mouse_down(r.x + r.w / 2.0, r.y + r.h / 2.0, false, false);
        view.mouse_up();
        assert_eq!(
            view.sel.range(),
            (Position::new(first, 0), Position::new(last + 1, 0))
        );
        view.scroll_y += 20.0;
        let (_, _, r) = view.table_handle().expect("a scrolled handle");
        assert!(r.y + r.h < view.area.y);
    }
}
