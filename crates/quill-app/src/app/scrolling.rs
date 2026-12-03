//! Scrolling and the split window: the scroll bars, the wheel, and the
//! two panes of Window > Split.

use super::{DIVIDER, MIN_PANE, WinState, revisions};
use crate::canvas::Rect;
use crate::chrome::{BAR, ScrollPart};
use crate::docview::DocView;
use crate::menu;

/// Whole rows from wheel movement, keeping the remainder in `rest` for the
/// next turn of the wheel.
fn wheel_rows(rest: &mut f32, dy: f32) -> i32 {
    *rest += dy;
    let rows = (*rest / 16.0).trunc();
    *rest -= rows * 16.0;
    rows as i32
}

/// Window > Split (⌘⌥S): two panes on the same text, each scrolled on its
/// own. The active pane's scroll position is the view's; the other's
/// waits here.
#[derive(Clone, Copy, Debug)]
pub(super) struct Split {
    /// Height of the upper pane, in interface units.
    upper: f32,
    pub(super) other_scroll: f32,
    pub(super) upper_active: bool,
}

/// One click's worth of scrolling for an arrow or the gray track.
pub(super) fn scroll_step(view: &mut DocView, part: ScrollPart) {
    let page = (view.area.h - 24.0).max(16.0);
    match part {
        ScrollPart::LineUp => view.scroll_by(-16.0),
        ScrollPart::LineDown => view.scroll_by(16.0),
        ScrollPart::PageUp => view.scroll_by(-page),
        ScrollPart::PageDown => view.scroll_by(page),
        ScrollPart::Thumb => {}
    }
}

/// Apply one AppKit `NSScrollerPart` action. Keeping the arithmetic here also
/// makes native scrolling testable without creating an Objective-C view.
#[cfg(target_os = "macos")]
pub(super) fn native_scroll_value(
    current: f32,
    max: f32,
    page: f32,
    part: usize,
    value: f32,
) -> f32 {
    let next = match part {
        1 => current - page,  // NSScrollerDecrementPage
        2 | 6 => value * max, // knob or knob slot
        3 => current + page,  // NSScrollerIncrementPage
        4 => current - 16.0,  // NSScrollerDecrementLine
        5 => current + 16.0,  // NSScrollerIncrementLine
        _ => current,
    };
    next.clamp(0.0, max.max(0.0))
}

impl WinState {
    fn split_rects(&self, sp: &Split) -> (Rect, Rect) {
        let top = self.text_top();
        let bottom = self.height - BAR;
        let (x0, narrower) = self.side_toolbar();
        let lane = if self.view.show_changes && self.view.doc.has_changes() {
            revisions::BADGE_LANE
        } else {
            0.0
        };
        let w = self.width - self.right_gutter() - narrower - lane;
        let upper = sp.upper.clamp(0.0, (bottom - top - DIVIDER).max(0.0));
        let low_top = top + upper + DIVIDER;
        (
            Rect::new(x0, top, w, upper),
            Rect::new(x0, low_top, w, (bottom - low_top).max(0.0)),
        )
    }

    /// The active and other pane's rectangles, in interface units.
    pub(super) fn active_rects(&self) -> Option<(Rect, Rect)> {
        if self.pane.is_some() {
            return None;
        }
        let sp = self.split.panes.as_ref()?;
        let (u, l) = self.split_rects(sp);
        Some(if sp.upper_active { (u, l) } else { (l, u) })
    }

    /// Give the keyboard and the insertion point's scrolling to the other
    /// pane.
    pub(super) fn switch_pane(&mut self) {
        let Some(sp) = &mut self.split.panes else {
            return;
        };
        sp.upper_active = !sp.upper_active;
        std::mem::swap(&mut sp.other_scroll, &mut self.view.scroll_y);
        if let Some((a, _)) = self.active_rects() {
            let k = self.ui;
            let z = self.view_zoom();
            self.view.area = Rect::new(a.x * k / z, a.y * k / z, a.w * k / z, a.h * k / z);
        }
    }

    /// Split Window (⌘⌥S): split in half, or join the panes again.
    pub fn toggle_split(&mut self) {
        if self.split.panes.take().is_some() || self.pane.is_some() {
            return;
        }
        let top = self.text_top();
        let bottom = self.height - BAR;
        self.split.panes = Some(Split {
            upper: ((bottom - top - DIVIDER) / 2.0).round(),
            other_scroll: self.view.scroll_y,
            upper_active: false,
        });
    }

    /// Let go of the split box or divider at `y`.
    pub(super) fn finish_split_drag(&mut self, y: f32) {
        let top = self.text_top();
        let bottom = self.height - BAR;
        let upper = y - top;
        if upper < MIN_PANE {
            // Dragged to the top: the lower pane fills the window.
            if self.split.panes.as_ref().is_some_and(|sp| sp.upper_active) {
                self.switch_pane();
            }
            self.split.panes = None;
        } else if y > bottom - MIN_PANE {
            if self.split.panes.as_ref().is_some_and(|sp| !sp.upper_active) {
                self.switch_pane();
            }
            self.split.panes = None;
        } else {
            match &mut self.split.panes {
                Some(sp) => sp.upper = upper.round(),
                None => {
                    self.split.panes = Some(Split {
                        upper: upper.round(),
                        other_scroll: self.view.scroll_y,
                        upper_active: false,
                    })
                }
            }
        }
    }

    /// The scroll wheel: lists in a window under the pointer scroll by
    /// rows, otherwise the text scrolls.
    pub(super) fn horizontal_bar(&self) -> Rect {
        let end = self.width - self.right_gutter();
        let start = if self.view.status.is_some() {
            end
        } else {
            210.0
        };
        Rect::new(start, self.height - BAR, (end - start).max(0.0), BAR)
    }

    pub(super) fn horizontal_step(&mut self, part: ScrollPart) {
        let v = self.main_view_mut();
        let page = (v.area.w - 24.0).max(16.0);
        let dx = match part {
            ScrollPart::LineUp => -16.0,
            ScrollPart::LineDown => 16.0,
            ScrollPart::PageUp => -page,
            ScrollPart::PageDown => page,
            ScrollPart::Thumb => 0.0,
        };
        v.scroll_sideways(dx);
    }

    pub(super) fn wheel_horizontal(&mut self, dx: f32) {
        if !self.dialogs.is_empty() || self.menu.is_some() || dx == 0.0 {
            return;
        }
        let (x, y) = self.pointer;
        let amount = dx / self.view_zoom();
        if self.pane.as_ref().is_some_and(|p| p.bounds.contains(x, y)) {
            if let Some(v) = self.pane_view_mut() {
                v.scroll_sideways(amount);
            }
        } else {
            self.main_view_mut().scroll_sideways(amount);
        }
    }

    pub fn wheel(&mut self, dy: f32) {
        let (cx, cy) = self.pointer;
        if let Some(t) = &mut self.menu {
            let rows = wheel_rows(&mut self.wheel_rest, dy);
            let m = &t.menus[t.index()];
            if let Some((parent, child_open)) = &mut t.submenu
                && let Some(child) = m.items[*parent].submenu.as_ref()
                && child_open.rect.contains(cx, cy)
            {
                if menu::scroll_by(child, child_open, rows) {
                    child_open.hot = menu::item_at(child, child_open, cx, cy);
                }
                return;
            }
            if menu::scroll_by(m, &mut t.open, rows) {
                t.open.hot = menu::item_at(m, &t.open, cx, cy);
            }
            return;
        }
        if let Some((_, d)) = self.dialogs.last_mut()
            && (d.contains(cx, cy) || d.popup_open())
        {
            let rows = wheel_rows(&mut self.wheel_rest, dy);
            if d.wheel(cx, cy, rows) {
                return;
            }
            return;
        }
        if self.toolbar.edit.is_some() && self.toolbar_edit_wheel(cx, cy, dy) {
            return;
        }
        if self.palette_wheel(cx, cy, dy) {
            return;
        }
        if self.review_wheel(cx, cy, dy) {
            return;
        }
        // In a split window the pane under the pointer scrolls.
        if let Some((_, other)) = self.active_rects()
            && other.contains(cx, cy)
            && let Some(sp) = &mut self.split.panes
        {
            sp.other_scroll = (sp.other_scroll + dy / self.zoom.scale).max(0.0);
            return;
        }
        let amount = dy / self.view_zoom();
        if let Some(p) = &self.pane {
            if p.bounds.contains(cx, cy) {
                if let Some(v) = self.pane_view_mut() {
                    v.scroll_by(amount);
                }
            } else {
                self.main_view_mut().scroll_by(amount);
            }
        } else {
            self.view.scroll_by(amount);
        }
    }

    /// Called on a timer while a scroll arrow or track is held. Returns true when
    /// something moved.
    pub(super) fn selection_scroll(&mut self, advance: bool) -> bool {
        if !self.view.dragging() || !self.dialogs.is_empty() || self.menu.is_some() {
            return false;
        }
        let (x, y) = self.document_point(self.pointer.0 * self.ui, self.pointer.1 * self.ui);
        let area = self.view.area;
        if area.w <= 1.0 || area.h <= 1.0 {
            return false;
        }
        let outside = |p: f32, a: f32, b: f32| {
            if p < a {
                p - a
            } else if p > b {
                p - b
            } else {
                0.0
            }
        };
        let dx = outside(x, area.x, area.right());
        let dy = outside(y, area.y, area.bottom());
        if dx == 0.0 && dy == 0.0 {
            return false;
        }
        if advance {
            // Faster the further past the edge, but never a crawl: a window
            // that reaches the bottom of the screen leaves the pointer only
            // a point or two below it.
            let step = |d: f32| {
                if d == 0.0 {
                    0.0
                } else {
                    d.signum() * (d.abs() + 10.0).min(80.0)
                }
            };
            self.view.scroll_sideways(step(dx));
            self.view.scroll_by(step(dy));
            self.view.mouse_drag(
                x.clamp(area.x, area.right() - 1.0),
                y.clamp(area.y, area.bottom() - 1.0),
            );
        }
        true
    }
}
