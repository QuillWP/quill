//! One Review sidebar for tracked changes and annotations: a list of both
//! in document order, as the Mac's own sidebars list things. Selecting a
//! row shows its place in the text and opens the row: a change's whole
//! text with Accept and Reject, or an annotation's text to edit. The other
//! rows stay one-line summaries.
use super::WinState;
use crate::pane;
use quill_base::canvas::{Canvas, Label, Rect, color};
use quill_base::canvas::{LabelFont, round_rect};
use quill_core::Selection;
use quill_core::{Position, StoryId};
use quill_view::docview::{DocView, Effect};
use quill_widgets::chrome::BAR;

pub(super) const BADGE_LANE: f32 = 44.0;
/// Keep the grab strip outside native scroll views, including when their
/// overlay scrollers are invisible but still receive mouse events.
pub(super) const DIVIDER_WIDTH: f32 = 8.0;
/// The title row and the All / Annotations / Changes switch.
const HEADER: f32 = 68.0;
/// A row's padding above and below, its title line and a line of its text.
const ROW_PAD: f32 = 9.0;
const TITLE_LINE: f32 = 18.0;
const TEXT_LINE: f32 = 17.0;
/// Where a row's text starts, right of its icon, and the margin at the
/// sidebar's edges.
const ROW_TEXT: f32 = 40.0;
const MARGIN: f32 = 12.0;
/// Accept and Reject in an open change's row.
const BUTTON_W: f32 = 64.0;
const BUTTON_H: f32 = 22.0;
/// The most lines of a change's text an open row shows.
const MOST_LINES: usize = 6;
// The Mac's light system colors, made opaque over the sidebar: window
// background, separator, label, secondary label, accent and the
// selected row.
const PANEL: u32 = quill_view::docview::PANE_BACKGROUND;
const EDGE: u32 = 0xD9D9D9;
const TEXT: u32 = 0x1D1D1F;
const MUTED: u32 = 0x7A7A7A;
const ACCENT: u32 = 0x007AFF;
const SELECTED: u32 = 0xDCE7F8;
/// The icons for an insertion, a deletion and a change of format.
const INSERTED: u32 = 0x2FB36B;
const DELETED: u32 = 0xE0484E;
/// A control's hairline border, and the shadow line under it.
const CONTROL_EDGE: u32 = 0xC9C9C9;
const CONTROL_SHADOW: u32 = 0xB8B8B8;
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Filter {
    All,
    Comments,
    Changes,
}
type Change = (Position, Position, u32);
pub(super) struct Badge {
    pub rect: Rect,
    pub tip: String,
    text: String,
    color: u32,
    changes: Vec<Change>,
}

/// Something the Review list shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Item {
    /// A tracked change: where it runs and its revision.
    Change(Position, Position, u32),
    /// An annotation, by number, and where its mark is.
    Comment(u32, Position),
}

impl Item {
    fn at(self) -> Position {
        match self {
            Item::Change(a, _, _) => a,
            Item::Comment(_, at) => at,
        }
    }

    /// Whether `other` could be this item after edits moved it: the same
    /// revision or the same annotation.
    fn same(self, other: Item) -> bool {
        match (self, other) {
            (Item::Change(_, _, a), Item::Change(_, _, b)) => a == b,
            (Item::Comment(a, _), Item::Comment(b, _)) => a == b,
            _ => false,
        }
    }
}

/// A row of the Review list as last drawn, in window points.
pub(super) struct Row {
    pub item: Item,
    pub rect: Rect,
    /// Accept and Reject, in an open change's row.
    buttons: Option<[Rect; 2]>,
    /// The annotation's text, in an open annotation's row: the comments
    /// view is placed here to edit it.
    pub editor: Option<Rect>,
}
impl WinState {
    fn has_comments(&self) -> bool {
        !quill_core::notes::annotation_ids(&self.main_view().doc.annotations.paras).is_empty()
            || !self.main_view().doc.annotation_info.is_empty()
    }

    pub(super) fn ensure_review(&mut self) {
        if self.pane.is_none()
            && !self.review.closed
            && (self.main_view().doc.has_changes() || self.has_comments())
        {
            self.open_pane(StoryId::Annotations);
            self.focus_main();
        }
    }

    pub(super) fn revisions_bounds(&self) -> Option<Rect> {
        if self
            .pane
            .as_ref()
            .is_some_and(|p| p.story != StoryId::Annotations)
            || (self.pane.is_none()
                && (self.review.closed
                    || (!self.main_view().doc.has_changes() && !self.has_comments())))
        {
            return None;
        }
        let (x, narrower) = self.side_toolbar();
        let area = Rect::new(
            x,
            self.text_top(),
            self.width - narrower - BAR,
            (self.height - BAR - self.text_top()).max(0.0),
        );
        Some(self.review_bounds(area))
    }

    /// The strip beside the text kept for change badges, given the width
    /// `space` (interface units) the text and the strip share. When the
    /// page or text is wider than the room without the strip, the strip
    /// would only cut the page short and show blank, so the badges are
    /// drawn over the page's right edge instead.
    pub(super) fn badge_lane(&self, space: f32) -> f32 {
        let view = self.main_view();
        if !(view.show_changes && view.doc.has_changes()) {
            return 0.0;
        }
        let room = (space - BADGE_LANE) * self.ui / self.view_zoom();
        if room >= view.content_width() {
            BADGE_LANE
        } else {
            0.0
        }
    }

    pub(super) fn review_bounds(&self, area: Rect) -> Rect {
        let default = pane::bounds(StoryId::Annotations, area);
        let min_width = 200.0_f32.min(area.w * 0.5).max(0.0);
        let max_width = (area.w - 240.0).max(min_width);
        let width = self
            .review
            .width
            .unwrap_or(default.w)
            .clamp(min_width, max_width);
        Rect::new(area.right() - width, area.y, width, area.h)
    }

    pub(super) fn review_divider_hit(&self, x: f32, y: f32) -> bool {
        self.menu.is_none()
            && !self.dialog_has_keys()
            && self.revisions_bounds().is_some_and(|r| {
                y >= r.y && y < r.bottom() && x >= r.x - DIVIDER_WIDTH && x <= r.x + 4.0
            })
    }

    pub(super) fn resize_review(&mut self, x: f32) {
        if let (Some(grab), Some(r)) = (self.review.resize, self.revisions_bounds()) {
            let (left, narrower) = self.side_toolbar();
            let area = Rect::new(left, r.y, self.width - narrower - BAR, r.h);
            self.review.width = Some(r.right() - (x - grab));
            // Save a feasible preference; subsequent window resizing only clamps
            // its displayed width, so enlarging the window restores the preference.
            self.review.width = Some(self.review_bounds(area).w);
        }
    }

    /// The items the list shows with `filter`, in document order; at the
    /// same place a change comes before an annotation.
    fn review_items(&self, filter: Filter) -> Vec<Item> {
        let main = self.main_view();
        let mut items = Vec::new();
        if filter != Filter::Comments {
            items.extend(
                main.doc
                    .changes_in(StoryId::Main)
                    .into_iter()
                    .map(|(a, b, id)| Item::Change(a, b, id)),
            );
        }
        if filter != Filter::Changes {
            items.extend(
                main.comment_marks()
                    .into_iter()
                    .map(|(id, at)| Item::Comment(id, at)),
            );
        }
        items.sort_by_key(|item| item.at());
        items
    }

    /// The item the insertion point is in: the annotation being edited, a
    /// change, an annotation's mark or the text an annotation is about.
    fn caret_item(&self) -> Option<Item> {
        let main = self.main_view();
        let comment = |id: u32| {
            main.comment_marks()
                .into_iter()
                .find(|(c, _)| *c == id)
                .map(|(id, at)| Item::Comment(id, at))
        };
        if self.view.captions {
            return comment(self.view.annotation_here()?);
        }
        if let Some((a, b, id)) = main.change_here() {
            return Some(Item::Change(a, b, id));
        }
        let here = main.sel.focus;
        let id = main.annotation_here().or_else(|| {
            let para = main.doc.main.paras.get(here.para)?;
            Some(para.chp_at(here.offset).comment).filter(|&id| id != 0)
        })?;
        comment(id)
    }

    /// Select the item the insertion point has moved into, and follow the
    /// selected item to where edits have moved it, or drop it once it is
    /// gone. Called before each paint.
    pub(super) fn refresh_review(&mut self) {
        let caret = self.caret_item();
        if caret != self.review.caret {
            self.review.caret = caret;
            if caret.is_some() {
                self.review.selected = caret;
                self.review.reveal = true;
            }
        }
        let items = self.review_items(Filter::All);
        let distance =
            |a: Position, b: Position| (a.para.abs_diff(b.para), a.offset.abs_diff(b.offset));
        self.review.selected = self.review.selected.and_then(|selected| {
            items
                .iter()
                .filter(|item| item.same(selected))
                .min_by_key(|item| distance(item.at(), selected.at()))
                .copied()
        });
    }

    /// The selected change's revision and annotation's number, for the
    /// document to mark them more strongly.
    pub(super) fn review_emphasis(&self) -> (u32, u32) {
        match self.review.selected {
            Some(Item::Change(_, _, id)) => (id, 0),
            Some(Item::Comment(id, _)) => (0, id),
            None => (0, 0),
        }
    }

    /// Select `item`: put the insertion point on it in the text, scrolled
    /// into view, and show its row.
    fn select_item(&mut self, item: Item) {
        self.focus_main();
        match item {
            Item::Change(a, b, _) => self.main_view_mut().select_found(a, b),
            Item::Comment(_, at) => {
                let main = self.main_view_mut();
                main.set_selection(Selection::caret(at));
                main.scroll_to_caret();
            }
        }
        self.review.selected = Some(item);
        self.review.caret = self.caret_item();
        self.review.reveal = true;
    }

    /// Previous (`forward` false) or Next: the item before or after the
    /// selected one, or the first.
    pub(super) fn step_review(&mut self, forward: bool) {
        let items = self.review_items(self.review.filter);
        if items.is_empty() {
            return;
        }
        let here = self.review.selected.and_then(|s| {
            items
                .iter()
                .position(|item| item.same(s) && item.at() == s.at())
        });
        let next = match here {
            None => 0,
            Some(i) if forward => (i + 1).min(items.len() - 1),
            Some(i) => i.saturating_sub(1),
        };
        self.select_item(items[next]);
    }

    pub(super) fn review_wheel(&mut self, x: f32, y: f32, dy: f32) -> bool {
        let Some(r) = self.revisions_bounds() else {
            return false;
        };
        if !r.contains(x, y) || y < r.y + HEADER {
            return false;
        }
        self.review.scroll = (self.review.scroll + dy / self.ui).clamp(0.0, self.review.max_scroll);
        true
    }

    pub(super) fn revision_click(&mut self, x: f32, y: f32) -> Option<Effect> {
        if let Some(badge) = self.review.badges.iter().find(|b| b.rect.contains(x, y)) {
            let changes = badge.changes.clone();
            let here = self.main_view().change_here();
            let index = here
                .and_then(|h| changes.iter().position(|c| *c == h))
                .map_or(0, |i| (i + 1) % changes.len());
            let (a, b, id) = changes[index];
            self.focus_main();
            if self
                .pane
                .as_ref()
                .is_some_and(|p| p.story != StoryId::Annotations)
            {
                self.close_pane();
            }
            self.review.closed = false;
            self.ensure_review();
            self.focus_main();
            if self.review.filter == Filter::Comments {
                self.review.filter = Filter::All;
            }
            self.select_item(Item::Change(a, b, id));
            return Some(Effect::None);
        }
        let r = self.revisions_bounds()?;
        if !r.contains(x, y) {
            return None;
        }
        if y < r.y + 34.0 {
            if close_box(r).inset(-4.0).contains(x, y) {
                self.close_pane();
                self.review.closed = true;
            } else if let Some(i) = nav_boxes(r)
                .iter()
                .position(|b| b.inset(-2.0).contains(x, y))
            {
                self.step_review(i == 1);
            }
            return Some(Effect::None);
        }
        if y < r.y + HEADER {
            self.focus_main();
            let tabs = tab_bounds(r);
            self.review.filter = match ((x - tabs.x) / (tabs.w / 3.0)).max(0.0) as usize {
                0 => Filter::All,
                1 => Filter::Comments,
                _ => Filter::Changes,
            };
            self.review.reveal = true;
            return Some(Effect::None);
        }
        let Some(row) = self.review.rows.iter().find(|row| row.rect.contains(x, y)) else {
            return Some(Effect::None);
        };
        // The annotation's own text: the comments view edits it, with its
        // undo and selection.
        if row.editor.is_some_and(|e| e.inset(-3.0).contains(x, y)) {
            return None;
        }
        let item = row.item;
        let button = row
            .buttons
            .and_then(|b| b.iter().position(|b| b.inset(-3.0).contains(x, y)));
        match (item, button) {
            (Item::Change(..), Some(button)) => {
                self.review.selected = Some(item);
                self.resolve_selected(button == 0);
            }
            _ => self.select_item(item),
        }
        Some(Effect::None)
    }

    /// Accept or Reject in the open change's row: the selected change.
    pub(super) fn resolve_selected(&mut self, accept: bool) {
        if let Some(Item::Change(a, b, _)) = self.review.selected {
            self.focus_main();
            self.main_view_mut().select_found(a, b);
            self.main_view_mut().resolve_change(accept);
            self.sync_pane();
        }
    }

    /// Where an open annotation's text goes across the sidebar `r`: its
    /// left edge and width.
    pub(super) fn review_editor_span(r: Rect) -> (f32, f32) {
        (r.x + ROW_TEXT, (r.w - ROW_TEXT - MARGIN - 4.0).max(0.0))
    }

    /// The height a row takes: one line of text when closed, and when open
    /// a change's text with its other editors and the buttons, or the
    /// annotation's text, `editor` high.
    fn row_height(&self, label: &mut Label, item: Item, open: bool, w: f32, editor: f32) -> f32 {
        if !open {
            return ROW_PAD + TITLE_LINE + TEXT_LINE + ROW_PAD - 2.0;
        }
        match item {
            Item::Change(a, b, id) => {
                let lines = self.change_lines(label, a, b, w).len().max(1);
                let others = attribution(id).len().saturating_sub(1);
                ROW_PAD
                    + TITLE_LINE
                    + TEXT_LINE * lines as f32
                    + 16.0 * others as f32
                    + 8.0
                    + BUTTON_H
                    + ROW_PAD
            }
            Item::Comment(..) => ROW_PAD + TITLE_LINE + 6.0 + editor + ROW_PAD + 2.0,
        }
    }

    /// A change's text in lines `w` wide, no more than `MOST_LINES`.
    fn change_lines(&self, label: &mut Label, a: Position, b: Position, w: f32) -> Vec<String> {
        let excerpt = self.change_excerpt(a, b);
        if excerpt.is_empty() {
            return Vec::new();
        }
        let mut lines = wrap(label, &excerpt, w);
        if lines.len() > MOST_LINES {
            lines.truncate(MOST_LINES);
            if let Some(last) = lines.last_mut() {
                *last = fit(label, &format!("{last}…"), w, false);
            }
        }
        lines
    }

    /// Lay the list out and draw it. `f` turns the comments view's points
    /// into the window's; the comments view is placed over an open
    /// annotation's row here and drawn on it afterwards.
    pub(super) fn draw_revisions(&mut self, c: &mut Canvas, label: &mut Label, f: f32) {
        let Some(r) = self.revisions_bounds() else {
            self.review.rows.clear();
            return;
        };
        let list = self.draw_review_header(c, label, r);

        // The open annotation's text is as tall as the comments view lays it.
        let (editor_x, editor_w) = Self::review_editor_span(r);
        let editor_h = match (self.review.selected, self.comments_view()) {
            (Some(Item::Comment(id, _)), Some(v)) => v
                .comment_extent(id)
                .map_or(0.0, |(top, bottom)| (bottom - top) * f),
            _ => 0.0,
        };
        let text_w = r.right() - MARGIN - (r.x + ROW_TEXT);
        let items = self.review_items(self.review.filter);
        let selected = self.review.selected;
        let open = |item: Item| selected.is_some_and(|s| s.same(item) && s.at() == item.at());
        let heights: Vec<f32> = items
            .iter()
            .map(|&item| self.row_height(label, item, open(item), text_w, editor_h))
            .collect();
        let total: f32 = heights.iter().sum::<f32>() + 8.0;
        self.review.max_scroll = (total - list.h).max(0.0);
        if std::mem::take(&mut self.review.reveal)
            && let Some(i) = items.iter().position(|&item| open(item))
        {
            let top: f32 = heights[..i].iter().sum();
            let bottom = top + heights[i];
            if top < self.review.scroll {
                self.review.scroll = top;
            } else if bottom > self.review.scroll + list.h {
                self.review.scroll = (bottom - list.h).min(top);
            }
        }
        self.review.scroll = self.review.scroll.clamp(0.0, self.review.max_scroll);

        let clip = c.set_clip(list);
        self.review.rows.clear();
        let mut y = list.y - self.review.scroll;
        let mut editor = None;
        for (i, &item) in items.iter().enumerate() {
            let h = heights[i];
            let rect = Rect::new(r.x, y, r.w, h);
            let is_open = open(item);
            let next_open = items.get(i + 1).is_some_and(|&next| open(next));
            let mut row = Row {
                item,
                rect,
                buttons: None,
                editor: None,
            };
            if rect.bottom() >= list.y && rect.y <= list.bottom() {
                if is_open {
                    round_rect(
                        c,
                        Rect::new(r.x + 6.0, y + 1.0, r.w - 12.0, h - 2.0),
                        7.0,
                        SELECTED,
                    );
                } else if !next_open && i + 1 < items.len() {
                    c.hline(r.x + MARGIN, r.right() - MARGIN, y + h - c.hair(), EDGE);
                }
                self.draw_row(c, label, &mut row, is_open, text_w, editor_h);
            } else if is_open && let Item::Comment(..) = item {
                // Off screen: the comments view goes with it.
                row.editor = Some(Rect::new(
                    editor_x,
                    y + ROW_PAD + TITLE_LINE + 6.0,
                    editor_w,
                    editor_h,
                ));
            }
            if row.editor.is_some() {
                editor = row.editor;
            }
            self.review.rows.push(row);
            y += h;
        }
        self.draw_review_scrollbar(c, label, r, list, total, items.is_empty());
        c.restore_clip(clip);
        self.place_comment_editor(editor, list, f);

        self.draw_review_divider(c, r);
    }

    /// The Review sidebar's header: title, close and navigation buttons
    /// and the filter switch. Returns the list's rectangle below it.
    fn draw_review_header(&self, c: &mut Canvas, label: &mut Label, r: Rect) -> Rect {
        let font = quill_layout::fonts::UI_FONT;
        let pointer = self.pointer;
        let hover = |b: Rect| b.contains(pointer.0, pointer.1);
        let clip = c.set_clip(r);
        c.fill(r, PANEL);
        label.draw(
            c,
            LabelFont::new(font, 13.0, true),
            r.x + 14.0,
            r.y + 24.0,
            "Review",
            TEXT,
        );
        let close = close_box(r);
        if hover(close) {
            round_rect(c, close, 5.0, 0xE2E2E2);
        }
        centered(c, label, close, 15.0, false, "×", MUTED);
        for (b, text) in nav_boxes(r).into_iter().zip(["‹", "›"]) {
            if hover(b) {
                round_rect(c, b, 5.0, 0xE2E2E2);
            }
            centered(c, label, b, 17.0, false, text, MUTED);
        }

        // A segmented switch, as in a Mac sidebar: one white segment for the
        // current filter on a gray track.
        let tabs = tab_bounds(r);
        round_rect(c, tabs, 6.0, 0xE3E3E3);
        let third = tabs.w / 3.0;
        let size = if label.width(font, 12.0, false, "Comments") > third - 10.0 {
            11.0
        } else {
            12.0
        };
        for (i, (text, filter)) in FILTERS.iter().enumerate() {
            let segment = Rect::new(tabs.x + i as f32 * third, tabs.y, third, tabs.h);
            let on = self.review.filter == *filter;
            if on {
                raised(c, segment.inset(2.0), 5.0, color::WHITE);
            } else if i > 0 && self.review.filter != FILTERS[i - 1].1 {
                c.vline(
                    segment.x,
                    segment.y + 6.0,
                    segment.bottom() - 6.0,
                    CONTROL_EDGE,
                );
            }
            centered(c, label, segment, size, false, text, TEXT);
        }
        let list = Rect::new(r.x, r.y + HEADER, r.w, (r.h - HEADER).max(0.0));
        c.hline(r.x, r.right(), list.y - c.hair(), EDGE);
        c.restore_clip(clip);
        list
    }

    /// The filter's empty message and the overlay scroller when the list is
    /// longer than the sidebar.
    fn draw_review_scrollbar(
        &self,
        c: &mut Canvas,
        label: &mut Label,
        r: Rect,
        list: Rect,
        total: f32,
        empty: bool,
    ) {
        let font = quill_layout::fonts::UI_FONT;
        if empty {
            let text = match self.review.filter {
                Filter::All => "No comments or changes",
                Filter::Comments => "No comments",
                Filter::Changes => "No tracked changes",
            };
            label.draw(
                c,
                LabelFont::new(font, 12.0, false),
                r.x + 14.0,
                list.y + 24.0,
                text,
                MUTED,
            );
        }
        // An overlay scroller while the list is longer than the sidebar.
        if self.review.max_scroll > 0.0 {
            let thumb = (list.h * list.h / total).max(24.0);
            let top = list.y + (list.h - thumb) * self.review.scroll / self.review.max_scroll;
            round_rect(
                c,
                Rect::new(r.right() - 7.0, top + 2.0, 4.0, thumb - 4.0),
                2.0,
                0xBDBDBD,
            );
        }
    }

    /// The divider left of the sidebar, with its grip.
    fn draw_review_divider(&self, c: &mut Canvas, r: Rect) {
        // The divider: part of the sidebar, with a grip in the middle that
        // darkens while it can be dragged.
        let pointer = self.pointer;
        let strip = Rect::new(r.x - DIVIDER_WIDTH, r.y, DIVIDER_WIDTH, r.h);
        let active = self.review.resize.is_some() || self.review_divider_hit(pointer.0, pointer.1);
        c.fill(strip, if active { 0xE6E6E6 } else { PANEL });
        c.vline(strip.x, r.y, r.bottom(), EDGE);
        round_rect(
            c,
            Rect::new(
                strip.x + (DIVIDER_WIDTH - 3.0) / 2.0,
                r.y + (r.h - 36.0) / 2.0,
                3.0,
                36.0,
            ),
            1.5,
            if active { 0x8E8E8E } else { 0xC4C4C4 },
        );
    }

    /// The comments view, open or not.
    fn comments_view(&self) -> Option<&DocView> {
        let p = self.pane.as_ref()?;
        if p.story != StoryId::Annotations {
            return None;
        }
        Some(if p.focused { &self.view } else { &p.other })
    }

    fn comments_view_mut(&mut self) -> Option<&mut DocView> {
        let p = self.pane.as_mut()?;
        if p.story != StoryId::Annotations {
            return None;
        }
        Some(if p.focused {
            &mut self.view
        } else {
            &mut p.other
        })
    }

    /// Put the comments view over the open annotation's text field, in
    /// window points `editor`, scrolled to that annotation, or out of
    /// sight when no annotation is open. Only what shows of the field
    /// within `list` takes clicks.
    fn place_comment_editor(&mut self, editor: Option<Rect>, list: Rect, f: f32) {
        let id = match self.review.selected {
            Some(Item::Comment(id, _)) => Some(id),
            _ => None,
        };
        let Some(v) = self.comments_view_mut() else {
            return;
        };
        let (Some(e), Some(id)) = (editor, id) else {
            v.area.h = 0.0;
            return;
        };
        // Clipped to the list, so a field half scrolled away does not draw
        // over the switch above.
        let top = e.y.max(list.y);
        let bottom = e.bottom().min(list.bottom());
        v.area = Rect::new(e.x / f, top / f, e.w / f, ((bottom - top) / f).max(0.0));
        if let Some((card, _)) = v.comment_extent(id) {
            let doc_top = card + (top - e.y) / f;
            v.scroll_to_align(doc_top, v.area.y);
        }
    }

    /// Draw `row`'s icon, title, editor and date, and its text: one line
    /// when closed, all of it when `open`.
    fn draw_row(
        &self,
        c: &mut Canvas,
        label: &mut Label,
        row: &mut Row,
        open: bool,
        text_w: f32,
        editor_h: f32,
    ) {
        let font = quill_layout::fonts::UI_FONT;
        let r = row.rect;
        let x = r.x + ROW_TEXT;
        let right = r.right() - MARGIN;
        let title_y = r.y + ROW_PAD + 13.0;
        let icon = Rect::new(r.x + MARGIN + 2.0, r.y + ROW_PAD + 1.0, 16.0, 16.0);
        let (title, author, date) = self.row_title(c, label, row, icon);
        let title_w = label.draw(c, LabelFont::new(font, 11.0, true), x, title_y, title, TEXT);
        // Who and when, at the right, shortened to what fits beside the title.
        let room = right - (x + title_w + 10.0);
        let mut meta = if date.is_empty() {
            author.clone()
        } else {
            format!("{author} \u{00B7} {date}")
        };
        if label.width(font, 11.0, false, &meta) > room {
            meta = fit(label, &author, room, true);
        }
        if !meta.is_empty() {
            let w = label.width(font, 11.0, false, &meta);
            label.draw(
                c,
                LabelFont::new(font, 11.0, false),
                right - w,
                title_y,
                &meta,
                MUTED,
            );
        }
        let mut y = r.y + ROW_PAD + TITLE_LINE + 12.0;
        let main = self.main_view();
        match row.item {
            Item::Change(a, b, id) => {
                let deleted = quill_core::revision::is_deleted(id);
                let lines = if open {
                    self.change_lines(label, a, b, text_w)
                } else {
                    let excerpt = self.change_excerpt(a, b);
                    vec![fit(label, &excerpt, text_w, false)]
                };
                for line in &lines {
                    let w = label.draw(c, LabelFont::new(font, 12.0, false), x, y, line, TEXT);
                    if deleted {
                        c.hline(x, x + w, y - 4.0, TEXT);
                    }
                    y += TEXT_LINE;
                }
                if lines.is_empty() {
                    y += TEXT_LINE;
                }
                if open {
                    for (kind, author, date) in attribution(id).iter().skip(1) {
                        let line = format!("{kind} {author} {}", short_date(date));
                        label.draw(
                            c,
                            LabelFont::new(font, 11.0, false),
                            x,
                            y - 1.0,
                            line.trim(),
                            MUTED,
                        );
                        y += 16.0;
                    }
                    let top = y - 8.0;
                    let accept = Rect::new(x, top, BUTTON_W, BUTTON_H);
                    let reject = Rect::new(x + BUTTON_W + 8.0, top, BUTTON_W, BUTTON_H);
                    let pointer = self.pointer;
                    for (b, text) in [(accept, "Accept"), (reject, "Reject")] {
                        push_button(c, label, b, text, b.contains(pointer.0, pointer.1));
                    }
                    row.buttons = Some([accept, reject]);
                }
            }
            Item::Comment(id, _) => {
                if open {
                    let e = Rect::new(x, r.y + ROW_PAD + TITLE_LINE + 6.0, text_w - 4.0, editor_h);
                    // A text field: the comments view draws the text on it.
                    boxed(c, e.inset(-4.0), 6.0, CONTROL_EDGE, color::WHITE);
                    row.editor = Some(e);
                } else {
                    let text = main.doc.annotation_text(id).replace('\n', " ");
                    let line = fit(label, text.trim(), text_w, false);
                    label.draw(c, LabelFont::new(font, 12.0, false), x, y, &line, TEXT);
                }
            }
        }
    }

    /// The kind, author and date a review row shows, drawing its icon.
    fn row_title(
        &self,
        c: &mut Canvas,
        label: &mut Label,
        row: &Row,
        icon: Rect,
    ) -> (&'static str, String, String) {
        let main = self.main_view();
        match row.item {
            Item::Change(_, _, id) => {
                let rev = quill_core::revision::get(id);
                let (kind, sign, color, stamp) = match rev.as_deref() {
                    Some(quill_core::revision::Revision {
                        deleted: Some(s), ..
                    }) => ("Deletion", "\u{2212}", DELETED, Some(s)),
                    Some(quill_core::revision::Revision {
                        inserted: Some(s), ..
                    }) => ("Insertion", "+", INSERTED, Some(s)),
                    Some(quill_core::revision::Revision {
                        formatted: Some((s, _)),
                        ..
                    }) => ("Formatting", "A", ACCENT, Some(s)),
                    _ => ("Change", "?", MUTED, None),
                };
                round_rect(c, icon, 8.0, color);
                centered(
                    c,
                    label,
                    icon,
                    if sign == "A" { 9.5 } else { 13.0 },
                    true,
                    sign,
                    color::WHITE,
                );
                let author = stamp
                    .map(|s| s.author.trim().to_string())
                    .filter(|a| !a.is_empty())
                    .unwrap_or_else(|| "Unknown author".into());
                (
                    kind,
                    author,
                    stamp.map(|s| short_date(&s.date)).unwrap_or_default(),
                )
            }
            Item::Comment(id, _) => {
                quill_view::docview::draw_comment_icon(c, icon.x, icon.y + 2.0, 1.5);
                let info = main.doc.annotation_info.get(&id);
                let kind = if info.is_some_and(|i| i.parent.is_some()) {
                    "Reply"
                } else {
                    "Comment"
                };
                let author = info
                    .map(|i| i.author.trim().to_string())
                    .filter(|a| !a.is_empty())
                    .unwrap_or_else(|| "Unknown author".into());
                (
                    kind,
                    author,
                    info.map(|i| short_date(&i.date)).unwrap_or_default(),
                )
            }
        }
    }

    /// The focus ring round the open annotation's field while it is being
    /// edited, drawn over the comments view.
    pub(super) fn draw_editor_ring(&self, c: &mut Canvas) {
        let focused = self
            .pane
            .as_ref()
            .is_some_and(|p| p.focused && p.story == StoryId::Annotations);
        let Some(r) = self.revisions_bounds() else {
            return;
        };
        let Some(e) = self.review.rows.iter().find_map(|row| row.editor) else {
            return;
        };
        if !focused {
            return;
        }
        let list = Rect::new(r.x, r.y + HEADER, r.w, (r.h - HEADER).max(0.0));
        let clip = c.set_clip(list);
        let ring = e.inset(-4.0);
        let outer = ring.inset(-2.5);
        // A ring two and a half points wide in a wash of the accent color.
        let wash = tint(ACCENT, 0.45);
        c.fill(Rect::new(outer.x, outer.y, outer.w, 2.5), wash);
        c.fill(Rect::new(outer.x, ring.bottom(), outer.w, 2.5), wash);
        c.fill(Rect::new(outer.x, ring.y, 2.5, ring.h), wash);
        c.fill(Rect::new(ring.right(), ring.y, 2.5, ring.h), wash);
        c.restore_clip(clip);
    }

    /// A dotted line from the selected row to its place in the text: in
    /// the editor's color for a change, as the annotation marks for an
    /// annotation. `f` turns the document's points into the window's.
    pub(super) fn draw_review_link(&self, c: &mut Canvas, f: f32) {
        let Some(r) = self.revisions_bounds() else {
            return;
        };
        let Some(row) = self
            .review
            .rows
            .iter()
            .find(|row| self.review.selected == Some(row.item))
        else {
            return;
        };
        let (x, y) = (row.rect.x + 6.0, row.rect.y + ROW_PAD + 8.0);
        if y < r.y + HEADER || y > r.bottom() {
            return;
        }
        let main = self.main_view();
        let Some((_, (ax, ay))) = main.mark_point(row.item.at()) else {
            return;
        };
        if !main.shows((ax, ay)) {
            return;
        }
        let color = match row.item {
            Item::Change(_, _, id) => attribution(id)
                .last()
                .map_or(MUTED, |(_, author, _)| tint(author_color(author), 0.35)),
            Item::Comment(..) => quill_view::docview::LINK,
        };
        let top = (main.area.y * f).min(r.y + HEADER);
        let clip = c.set_clip(Rect::new(
            main.area.x * f,
            top,
            x + 1.0 - main.area.x * f,
            (main.area.bottom() * f).max(r.bottom()) - top,
        ));
        quill_view::docview::dotted_line(c, ax * f, ay * f, x, y, color);
        c.restore_clip(clip);
    }

    /// The text a change covers, on one line and cut short, for the card.
    fn change_excerpt(&self, a: Position, b: Position) -> String {
        const MOST: usize = 80;
        let paras = &self.main_view().doc.main.paras;
        let mut out = String::new();
        let last = b.para.min(paras.len().saturating_sub(1));
        for (i, para) in paras.iter().enumerate().take(last + 1).skip(a.para) {
            let text = &para.text;
            let start = if i == a.para {
                a.offset.min(text.len())
            } else {
                0
            };
            let end = if i == b.para {
                b.offset.min(text.len())
            } else {
                text.len()
            };
            if i > a.para {
                out.push(' ');
            }
            // Leave out the marks that stand for pictures, fields and notes.
            out.extend(text.get(start..end).unwrap_or("").chars().filter(|&ch| {
                !ch.is_control() && !('\u{E000}'..='\u{F8FF}').contains(&ch) && ch != '\u{FFFC}'
            }));
            if out.chars().count() > MOST {
                break;
            }
        }
        let out = out.trim();
        if out.chars().count() > MOST {
            let cut: String = out.chars().take(MOST - 1).collect();
            format!("{}…", cut.trim_end())
        } else {
            out.to_string()
        }
    }

    pub(super) fn draw_revision_badges(&mut self, c: &mut Canvas, label: &mut Label) {
        self.review.badges.clear();
        let view = self.main_view();
        let ratio = self.zoom.scale / self.ui;
        // Beside the text, or over its right edge when there is no strip.
        let x = if self.review.lane > 0.0 {
            view.area.right() * ratio + 3.0
        } else {
            view.area.right() * ratio - 41.0
        };
        let top = view.area.y * ratio;
        let bottom = view.area.bottom() * ratio;
        let anchors = view.revision_anchors();
        for (a, b, id, wy) in anchors {
            let y = (wy * ratio).max(top);
            if y + 18.0 > bottom {
                continue;
            }
            if let Some(badge) = self
                .review
                .badges
                .iter_mut()
                .find(|badge| (badge.rect.y - y).abs() < 18.0)
            {
                badge.changes.push((a, b, id));
            } else {
                self.review.badges.push(Badge {
                    rect: Rect::new(x, y, 38.0, 18.0),
                    tip: String::new(),
                    text: String::new(),
                    color: 0,
                    changes: vec![(a, b, id)],
                });
            }
        }
        for badge in &mut self.review.badges {
            let mut names = Vec::new();
            let mut descriptions = Vec::new();
            for &(_, _, id) in &badge.changes {
                for (kind, author, _) in attribution(id) {
                    if !names.contains(&author) {
                        names.push(author.clone());
                    }
                    let description = format!("{kind} {author}");
                    if !descriptions.contains(&description) {
                        descriptions.push(description);
                    }
                }
            }
            let author = names
                .first()
                .map(String::as_str)
                .unwrap_or("Unknown author");
            badge.text = initials(author);
            if names.len() > 1 {
                badge.text.push('+');
            }
            badge.color = quill_core::revision::author_color(author).0;
            badge.tip = descriptions.join("\n");
            if badge.changes.len() > 1 {
                badge.tip.push_str("\nClick again to cycle changes");
            }
            // A pill in a pale wash of the editor's color.
            let font = quill_layout::fonts::UI_FONT;
            let w = label.width(font, 10.0, true, &badge.text);
            badge.rect.w = (w + 12.0).max(20.0);
            round_rect(c, badge.rect, badge.rect.h / 2.0, tint(badge.color, 0.85));
            label.draw(
                c,
                LabelFont::new(font, 10.0, true),
                badge.rect.x + (badge.rect.w - w) / 2.0,
                badge.rect.y + 13.0,
                &badge.text,
                badge.color,
            );
        }
    }
}

fn initials(author: &str) -> String {
    if author == "Unknown author" {
        return "?".into();
    }
    let words: Vec<_> = author.split_whitespace().collect();
    let mut result = String::new();
    if let Some(first) = words.first().and_then(|s| s.chars().next()) {
        result.extend(first.to_uppercase());
        if words.len() > 1
            && let Some(last) = words.last().and_then(|s| s.chars().next())
        {
            result.extend(last.to_uppercase());
        }
    }
    if result.is_empty() {
        result.push('?');
    }
    result
}

fn attribution(id: u32) -> Vec<(String, String, String)> {
    let Some(rev) = quill_core::revision::get(id) else {
        return Vec::new();
    };
    [
        ("Inserted by", rev.inserted.as_ref()),
        ("Deleted by", rev.deleted.as_ref()),
        (
            "Formatted by",
            rev.formatted.as_ref().map(|(stamp, _)| stamp),
        ),
    ]
    .into_iter()
    .filter_map(|(kind, stamp)| {
        stamp.map(|s| {
            (
                kind.into(),
                if s.author.trim().is_empty() {
                    "Unknown author".into()
                } else {
                    s.author.clone()
                },
                s.date.clone(),
            )
        })
    })
    .collect()
}

const FILTERS: [(&str, Filter); 3] = [
    ("All", Filter::All),
    ("Comments", Filter::Comments),
    ("Changes", Filter::Changes),
];

fn close_box(r: Rect) -> Rect {
    Rect::new(r.right() - 32.0, r.y + 7.0, 22.0, 22.0)
}

/// Previous and Next, left of the close box.
fn nav_boxes(r: Rect) -> [Rect; 2] {
    let close = close_box(r);
    [
        Rect::new(close.x - 52.0, close.y, 22.0, 22.0),
        Rect::new(close.x - 28.0, close.y, 22.0, 22.0),
    ]
}

fn tab_bounds(r: Rect) -> Rect {
    Rect::new(r.x + 12.0, r.y + 36.0, r.w - 24.0, 22.0)
}

fn author_color(author: &str) -> u32 {
    quill_core::revision::author_color(author).0
}

/// Mix `color` toward white; `k` of 1 is white, and a negative `k`
/// darkens it toward black.
fn tint(color: u32, k: f32) -> u32 {
    let mix = |shift: u32| {
        let v = ((color >> shift) & 0xFF) as f32;
        let to = if k < 0.0 { v } else { 255.0 - v };
        ((v + to * k).round().clamp(0.0, 255.0) as u32) << shift
    };
    mix(16) | mix(8) | mix(0)
}

/// "2026-10-23T09:00:00Z" as "2026-10-23 09:00", as the comments show it.
fn short_date(date: &str) -> String {
    let date = date.replace('T', " ");
    date.get(..16).unwrap_or(&date).to_string()
}

fn boxed(c: &mut Canvas, r: Rect, radius: f32, border: u32, fill: u32) {
    round_rect(c, r, radius, border);
    let hair = c.hair();
    round_rect(c, r.inset(hair), (radius - hair).max(1.0), fill);
}

fn centered(
    c: &mut Canvas,
    label: &mut Label,
    r: Rect,
    size: f32,
    bold: bool,
    text: &str,
    color: u32,
) {
    let font = quill_layout::fonts::UI_FONT;
    let w = label.width(font, size, bold, text);
    let baseline = r.y + (r.h + size * 0.7) / 2.0;
    label.draw(
        c,
        LabelFont::new(font, size, bold),
        r.x + (r.w - w) / 2.0,
        baseline,
        text,
        color,
    );
}

/// A control raised off the sidebar: a hairline border with a shadow line
/// under it, as the Mac draws push buttons and the selected segment.
fn raised(c: &mut Canvas, r: Rect, radius: f32, fill: u32) {
    let hair = c.hair();
    round_rect(
        c,
        Rect::new(r.x, r.y + hair, r.w, r.h),
        radius,
        CONTROL_SHADOW,
    );
    boxed(c, r, radius, CONTROL_EDGE, fill);
}

/// A Mac push button.
fn push_button(c: &mut Canvas, label: &mut Label, r: Rect, text: &str, hover: bool) {
    raised(c, r, 5.0, if hover { 0xF2F2F2 } else { color::WHITE });
    centered(c, label, r, 12.0, false, text, TEXT);
}

/// `text` cut short with "…" to fit `width` at 12 points (11 when
/// `small`), or as it is when it fits.
fn fit(label: &mut Label, text: &str, width: f32, small: bool) -> String {
    let font = quill_layout::fonts::UI_FONT;
    let size = if small { 11.0 } else { 12.0 };
    if label.width(font, size, false, text) <= width {
        return text.to_string();
    }
    let mut cut: String = text.to_string();
    while !cut.is_empty() {
        cut.pop();
        let candidate = format!("{}…", cut.trim_end());
        if label.width(font, size, false, &candidate) <= width {
            return candidate;
        }
    }
    String::new()
}

/// Break `text` into lines no wider than `width`, between words where it
/// can and inside a word that is wider than a line on its own.
fn wrap(label: &mut Label, text: &str, width: f32) -> Vec<String> {
    let font = quill_layout::fonts::UI_FONT;
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split(' ') {
        let candidate = if line.is_empty() {
            word.to_string()
        } else {
            format!("{line} {word}")
        };
        if label.width(font, 12.0, false, &candidate) <= width {
            line = candidate;
            continue;
        }
        if !line.is_empty() {
            lines.push(std::mem::take(&mut line));
        }
        for ch in word.chars() {
            line.push(ch);
            if line.chars().count() > 1 && label.width(font, 12.0, false, &line) > width {
                line.pop();
                lines.push(std::mem::replace(&mut line, ch.to_string()));
            }
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_core::Document;
    use quill_core::revision::{Revision, Stamp, intern};
    #[test]
    fn badges_use_unicode_initials_and_handle_missing_authors() {
        assert_eq!(initials("Ada Lovelace"), "AL");
        assert_eq!(initials("  Émilie du Châtelet  "), "ÉC");
        assert_eq!(initials("Lucas"), "L");
        assert_eq!(initials(""), "?");
        assert_eq!(initials("Unknown author"), "?");
    }
    #[test]
    fn every_contributing_author_is_visible() {
        let id = intern(Revision {
            inserted: Some(Stamp::new("Ada", "2026-10-21")),
            deleted: Some(Stamp::new("Grace", "2026-10-22")),
            formatted: Some((Stamp::new("Linus", "2026-10-23"), Default::default())),
        });
        let rows = attribution(id);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].1, "Ada");
        assert_eq!(rows[1].1, "Grace");
        assert_eq!(rows[2].1, "Linus");
        assert_eq!(rows[2].2, "2026-10-23");
    }

    #[test]
    fn the_list_is_in_text_order_and_follows_the_insertion_point() {
        let mut view = DocView::new(
            quill_core::text::from_plain_text("Anchor text"),
            "Review".into(),
        );
        view.set_selection(Selection::caret(Position::new(0, 11)));
        view.doc.props.track_changes = true;
        view.doc.author = "Ada".into();
        view.insert_text(" more");
        view.doc.props.track_changes = false;
        let id = view.doc.insert_annotation_on(
            Position::new(0, 0),
            Position::new(0, 6),
            Default::default(),
            quill_core::notes::AnnotationInfo {
                author: "Grace".into(),
                ..Default::default()
            },
        );
        let mut state = WinState::new(view);
        state.width = 900.0;
        state.height = 700.0;
        // The annotation on "Anchor" comes before the change at the end.
        let items = state.review_items(Filter::All);
        assert_eq!(items.len(), 2);
        assert!(matches!(items[0], Item::Comment(c, _) if c == id));
        assert!(matches!(items[1], Item::Change(..)));
        assert_eq!(state.review_items(Filter::Changes).len(), 1);
        assert_eq!(state.review_items(Filter::Comments).len(), 1);
        // Moving the insertion point into the annotated text selects it.
        let at = state.main_view().doc.main.paras[0]
            .text
            .find("cho")
            .unwrap();
        state
            .main_view_mut()
            .set_selection(Selection::caret(Position::new(0, at)));
        state.refresh_review();
        assert!(matches!(state.review.selected, Some(Item::Comment(c, _)) if c == id));
        assert_eq!(state.review_emphasis(), (0, id));
    }

    #[test]
    fn panel_navigation_selects_changes_and_resolving_all_removes_panel() {
        let mut view = DocView::new(Document::new(), "Review".into());
        view.doc.props.track_changes = true;
        view.doc.author = "Ada".into();
        view.insert_text("first ");
        view.doc.author = "Grace".into();
        view.insert_text("second");
        let mut state = WinState::new(view);
        state.width = 900.0;
        state.height = 700.0;
        let author = |state: &WinState| match state.review.selected {
            Some(Item::Change(_, _, id)) => attribution(id)[0].1.clone(),
            _ => String::new(),
        };
        // Next with nothing selected takes the first; Previous and Next
        // move the selection and the insertion point with it.
        state.step_review(true);
        assert_eq!(author(&state), "Ada");
        state.step_review(true);
        assert_eq!(author(&state), "Grace");
        assert_eq!(
            state.main_view().change_here().map(|c| c.2),
            match state.review.selected {
                Some(Item::Change(_, _, id)) => Some(id),
                _ => None,
            }
        );
        state.step_review(false);
        assert_eq!(author(&state), "Ada");
        state.main_view_mut().resolve_all(true);
        assert!(state.revisions_bounds().is_none());
    }
}
