//! Selecting text with fingers: a long press takes a word, and the ends of
//! a selection can be dragged.

use super::{DocView, DragUnit};
use quill_base::canvas::Rect;
use quill_core::Selection;

impl DocView {
    /// Whether this window point is on what is selected.
    pub fn selected_at(&self, wx: f32, wy: f32) -> bool {
        let (pos, _) = self.hit(wx, wy);
        let (start, end) = self.sel.range();
        match self.selected_cells() {
            Some(_) => self.in_selected_cells(pos),
            None => !self.sel.is_empty() && start <= pos && pos < end,
        }
    }

    /// Select the word at a window point, or the picture there. Moving on
    /// selects more words.
    pub fn drag_word_at(&mut self, wx: f32, wy: f32) {
        self.editing.last_click = None;
        if self.select_picture_at(wx, wy) {
            return;
        }
        let (pos, _) = self.hit(wx, wy);
        let (start, end) = self.doc.main.word_at(pos);
        self.sel = Selection::new(start, end);
        self.upstream = false;
        self.drag = Some((DragUnit::Word, self.sel));
        self.reset_blink();
        self.confine_to_comment();
    }

    /// The first and last lines' heights at the ends of the selected text,
    /// in window points. None for a selection that has no such ends: table
    /// cells, a picture or only an insertion point.
    pub fn selection_ends(&self) -> Option<[Rect; 2]> {
        if self.sel.is_empty()
            || self.selected_cells().is_some()
            || self.selected_picture().is_some()
            || self.layout_cache.layouts.len() != self.doc.main.paras.len()
        {
            return None;
        }
        let (start, end) = self.sel.range();
        if [start, end]
            .iter()
            .any(|p| self.layout_cache.layouts[p.para].is_none())
        {
            return None;
        }
        // The last end stays on its own line when that line is full.
        Some([(start, false), (end, true)].map(|(pos, upstream)| {
            let (x, y, h) = self.caret_geometry(pos, upstream);
            let (wx, wy) = self.to_window(x, y);
            Rect::new(wx, wy, 1.0, h)
        }))
    }

    /// Start dragging the first or the last end of the selection. The other
    /// end stays.
    pub fn grab_selection_end(&mut self, first: bool) {
        let (start, end) = self.sel.range();
        let stays = if first { end } else { start };
        self.sel = Selection::new(stays, if first { start } else { end });
        self.drag = Some((DragUnit::Char, Selection::caret(stays)));
        self.editing.last_click = None;
        self.reset_blink();
    }
}
