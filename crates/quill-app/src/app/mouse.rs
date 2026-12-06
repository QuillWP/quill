//! The mouse in a window: clicks and drags on the bars, ruler, panes,
//! frames and text, and the pointer's shape.

use super::menu_track::MenuSource;
use super::{Env, SPLIT_BOX, WinState, format_edit};
use crate::app_menus::Action;
use crate::bars::{Hit, SCALE_HEIGHT, ScaleGrab};
use crate::canvas::{Label, Rect};
use crate::chrome::{BAR, ScrollPart};
use crate::commands::Cmd;
use crate::docview::{BorderKind, Clipboard, DialogId, Effect, Handle};
use crate::{bars, menu, toolbar};
use quill_core::props::{LineSpacing, ParaProps};
use std::time::Duration;
use winit::window::CursorIcon;

mod down;

/// A drag on the ruler's scale.
pub(super) struct ScaleDrag {
    pub(super) grab: ScaleGrab,
    start: Vec<ParaProps>,
    /// For a table column: each row's end mark and settings at the start,
    /// and where the pointer started (interface units, so the drag does
    /// not follow the ruler's zero as the cell moves).
    rows: Vec<(usize, quill_core::RowProps)>,
    from: f32,
}

pub(super) struct FrameDrag {
    index: usize,
    pub(super) page: usize,
    grab: (f32, f32),
    pub(super) target: Rect,
}

impl WinState {
    pub(super) fn bar_click(
        &mut self,
        hit: Hit,
        x: f32,
        label: &mut Label,
        env: &Env,
        clip: &mut Clipboard,
    ) -> Effect {
        // The bars only format, and Markdown source takes no formatting.
        if self.main_view().in_markdown_source() {
            return Effect::None;
        }
        match hit {
            Hit::FontPopup | Hit::SizePopup => {
                let rect = self.toolbar_popup_rect(hit);
                if x < rect.right() - 17.0 {
                    let kind = if hit == Hit::FontPopup {
                        format_edit::Kind::Font
                    } else {
                        format_edit::Kind::Size
                    };
                    self.begin_format_edit(kind, env.font_families);
                } else {
                    self.open_popup(hit, label, env);
                }
                Effect::None
            }
            Hit::ColorPopup | Hit::StylePopup => {
                self.open_popup(hit, label, env);
                Effect::None
            }
            Hit::FormattingOverflow | Hit::ParagraphOverflow => Effect::None,
            _ => self.apply_bar_hit(hit, clip),
        }
    }

    pub(super) fn apply_bar_hit(&mut self, hit: Hit, clip: &mut Clipboard) -> Effect {
        if hit == Hit::ColorPopup {
            let anchor = if self.toolbar.rows.is_some() {
                self.editable_overflow_for(crate::editable_toolbar::Item::Control(hit))
            } else {
                bars::overflow_rect(
                    false,
                    self.formatting_toolbar_top(),
                    self.formatting_controls_width(),
                )
            }
            .unwrap_or_default();
            self.open_tool_palette(anchor);
            return Effect::None;
        }
        let cmd = match hit {
            Hit::Bold => Cmd::Bold,
            Hit::Italic => Cmd::Italic,
            Hit::Underline => Cmd::Underline,
            Hit::Superscript => Cmd::Superscript,
            Hit::Subscript => Cmd::Subscript,
            Hit::Tool(name) => match bars::tool_command(name) {
                Some(cmd) => cmd,
                // A reserved or customized slot can have no command.
                None => return Effect::None,
            },
            Hit::Align(quill_core::Align::Left) => Cmd::AlignLeft,
            Hit::Align(quill_core::Align::Center) => Cmd::AlignCenter,
            Hit::Align(quill_core::Align::Right) => Cmd::AlignRight,
            Hit::Align(quill_core::Align::Justify) => Cmd::Justify,
            Hit::Spacing(i) => {
                let line = match i {
                    0 => LineSpacing::Auto,
                    1 => LineSpacing::AtLeast(360),
                    _ => LineSpacing::AtLeast(480),
                };
                self.view
                    .format_paras("Paragraph Formatting", move |p| p.line = line);
                return Effect::None;
            }
            Hit::SpaceBefore(open) => {
                self.view.format_paras("Paragraph Formatting", move |p| {
                    p.before = if open { 240 } else { 0 }
                });
                return Effect::None;
            }
            Hit::TabType(t) => {
                self.toolbar.tab_type = t;
                return Effect::None;
            }
            Hit::Columns(n) => {
                self.view.format_sections(move |s| s.columns = n as u16);
                return Effect::None;
            }
            Hit::FontPopup
            | Hit::SizePopup
            | Hit::ColorPopup
            | Hit::StylePopup
            | Hit::FormattingOverflow
            | Hit::ParagraphOverflow => return Effect::None,
            // Normal Scale marks the only ruler mode and needs no action.
            Hit::Scale => return Effect::None,
        };
        self.view.exec(cmd, false, clip)
    }

    fn scale_drag_to(&mut self, x: f32, y: f32) {
        let Some(drag) = &self.toolbar.scale_drag else {
            return;
        };
        let rs = self.ruler_state();
        let at = bars::snap(rs.text_left, rs.inch, x);
        let scale_top = self.ruler_top();
        let off = y > scale_top + SCALE_HEIGHT + 12.0 || y < scale_top - 12.0;
        let grab = drag.grab;
        if let ScaleGrab::Column(edge) = grab {
            let (rows, from) = (drag.rows.clone(), drag.from);
            let dx = bars::snap(from, rs.inch, x);
            self.view.column_drag(&rows, edge, dx);
            return;
        }
        let kind = self.toolbar.tab_type;
        let width = self.view.caret_column_twips();
        let start = drag.start.clone();
        self.view.ruler_drag(&start, |p, st| {
            bars::apply_grab(p, st, grab, at, kind, off, width)
        });
    }

    /// The pointer moved. Returns true when the window needs redrawing.
    pub fn mouse_move(&mut self, x: f32, y: f32, label: &mut Label, env: &Env) -> bool {
        let (cx, cy) = (x / self.ui, y / self.ui);
        let (dx, dy) = self.document_point(x, y);
        self.pointer = (cx, cy);
        if let Some(edit) = &mut self.toolbar.edit {
            edit.pointer = (cx, cy);
            if edit.drag.is_some() {
                return true;
            }
        }
        if self.resize_palette(cx) {
            return true;
        }
        if self.palette_move(cx, cy) {
            return true;
        }
        if self.review.resize.is_some() {
            self.resize_review(cx);
            return true;
        }
        if let Some(d) = &self.frame_drag {
            let (px, py) = self.main_view().frame_position_point(d.page, dx, dy);
            let (pw, ph) = self.main_view().page_size();
            if let Some(d) = &mut self.frame_drag {
                d.target.x = (px - d.grab.0).clamp(0.0, (pw - d.target.w).max(0.0));
                d.target.y = (py - d.grab.1).clamp(0.0, (ph - d.target.h).max(0.0));
            }
            return true;
        }

        if let Some((_, d)) = self.dialogs.last_mut()
            && (self.dialog_mouse || !d.modeless)
        {
            let o = d.mouse_move(cx, cy, label);
            self.slider_moved(o);
            return true;
        }
        if let Some(t) = &self.menu {
            // Sliding along the bar switches menus.
            if let MenuSource::Bar(cur) = t.source
                && let Some(i) = self.title_at(label, env, cx, cy)
                && i != cur
            {
                let held = t.held;
                self.open_bar_menu(i, label, env);
                if let Some(t) = &mut self.menu {
                    t.held = held;
                }
            }
            if let Some(t) = &mut self.menu {
                let m = &t.menus[t.index()];
                if let Some((parent, child_open)) = &mut t.submenu
                    && let Some(child) = m.items[*parent].submenu.as_ref()
                    && child_open.rect.contains(cx, cy)
                {
                    menu::autoscroll(child, child_open, cy);
                    child_open.hot = menu::item_at(child, child_open, cx, cy);
                    t.open.hot = Some(*parent);
                    return true;
                }
                menu::autoscroll(m, &mut t.open, cy);
                let hot = menu::item_at(m, &t.open, cx, cy);
                t.open.hot = hot;
                if let Some(i) = hot
                    && let Some(child) = m.items[i].submenu.as_ref()
                    && let Some(parent) = menu::item_rect(m, &t.open, i)
                {
                    if t.submenu.as_ref().map(|s| s.0) != Some(i) {
                        let bounds = Rect::new(0.0, 0.0, self.width, self.height);
                        t.submenu = Some((i, menu::place_side(label, child, parent, bounds)));
                    }
                } else {
                    t.submenu = None;
                }
            }
            return true;
        }
        if let Some((ScrollPart::Thumb, start, scroll)) = self.horizontal_press {
            let span = (self.horizontal_bar().w - 3.0 * BAR).max(1.0);
            let max = self.main_view().max_scroll_x();
            self.main_view_mut().scroll_x = (scroll + (cx - start) / span * max).clamp(0.0, max);
            return true;
        }
        // The toolbars and ruler light the control under the pointer.
        let hover = self.toolbar_button_at(cx, cy);
        let bar = self.bar_hit(cx, cy);
        let ribbon = self.ribbon_index_at(cx, cy);
        let badge = self
            .review
            .badges
            .iter()
            .position(|b| b.rect.contains(cx, cy));
        let badge_tip_changed = badge
            .and_then(|i| self.review.badges.get(i))
            .is_some_and(|b| self.toolbar.tip.as_ref().is_none_or(|t| t.text != b.tip));
        let edit_item = self.edit_item_under(cx, cy);
        let edit_changed = self
            .toolbar
            .edit
            .as_ref()
            .is_some_and(|e| e.hover != edit_item);
        if let Some(edit) = &mut self.toolbar.edit {
            edit.hover = edit_item;
        }
        let pal = self.tool_palette_item_at(cx, cy);
        let pal_changed = self
            .toolbar
            .color_palette
            .as_ref()
            .is_some_and(|t| t.hover != pal);
        if let Some(t) = &mut self.toolbar.color_palette {
            t.hover = pal;
        }
        let lit = edit_changed
            || pal_changed
            || hover != self.toolbar.hover
            || bar != self.toolbar.bar_hover
            || ribbon != self.toolbar.ribbon_hover
            || badge != self.review.badge_hover
            || badge_tip_changed;
        self.review.badge_hover = badge;
        self.toolbar.hover = hover;
        self.toolbar.bar_hover = bar;
        self.toolbar.ribbon_hover = ribbon;
        if lit {
            self.retip(cx, cy);
        }
        if self.toolbar.scale_drag.is_some() {
            self.scale_drag_to(cx, cy);
            return true;
        }
        if self.split.drag.is_some() {
            let top = self.text_top();
            self.split.drag = Some(cy.clamp(top, self.height - BAR));
            return true;
        }
        if let Some((ScrollPart::Thumb, start_y, start_scroll)) = self.scroll_press {
            let bar = if self.pane.as_ref().is_some_and(|p| p.focused) {
                self.split.other_scrollbar
            } else {
                self.vscroll
            };
            let span = (bar.h - 3.0 * BAR).max(1.0);
            let max = self.view.max_scroll();
            self.view.scroll_y = (start_scroll + (cy - start_y) / span * max).clamp(0.0, max);
            return true;
        }
        if self.view.dragging() {
            let area = self.view.area;
            self.view.mouse_drag(
                dx.clamp(area.x, area.right() - 1.0),
                dy.clamp(area.y, area.bottom() - 1.0),
            );
            return true;
        }
        lit
    }

    /// The pointer went up. Returns the effect and, for the Window menu, the
    /// window to bring forward.
    pub fn mouse_up(&mut self, x: f32, y: f32, clip: &mut Clipboard) -> (Effect, Option<usize>) {
        self.palette.title_press = None;
        if self.palette.resize_grab.take().is_some() {
            return (Effect::None, None);
        }
        let (x, y) = (x / self.ui, y / self.ui);
        if self.toolbar.edit.as_ref().is_some_and(|e| e.drag.is_some()) {
            self.toolbar_edit_up(x, y);
            return (Effect::None, None);
        }
        if self.review.resize.is_some() {
            self.resize_review(x);
            self.review.resize = None;
            self.review.resize_text_width = None;
            return (Effect::None, None);
        }
        if let Some(d) = self.frame_drag.take() {
            self.main_view_mut()
                .move_frame(d.index, d.target.x, d.target.y);
            self.position_frames = false;
            self.main_view_mut().status = None;
            return (Effect::None, None);
        }

        if let Some(i) = self.toolbar.pressed.take() {
            let r = self.toolbar_hit(x, y).flatten();
            if r == Some(i)
                && let Some(cmd) = toolbar::command(i)
            {
                return (self.view.exec(cmd, false, clip), None);
            }
            return (Effect::None, None);
        }
        if let Some((_, d)) = self.dialogs.last_mut()
            && (self.dialog_mouse || !d.modeless)
        {
            self.dialog_mouse = false;
            let o = d.mouse_up(x, y);
            self.dialog_outcome(o, clip);
            return (Effect::None, None);
        }
        if let Some(y) = self.split.drag.take() {
            // A click on the split box without a drag leaves things as they
            // are.
            if self.split.panes.is_some() || y > self.text_top() + SPLIT_BOX {
                self.finish_split_drag(y);
            }
            return (Effect::None, None);
        }
        self.view.mouse_up();
        if std::mem::take(&mut self.view.border_for_table) {
            return (Effect::Dialog(DialogId::BorderTable), None);
        }
        self.scroll_press = None;
        self.horizontal_press = None;
        if self.toolbar.scale_drag.take().is_some() {
            self.view.end_ruler_drag();
        }
        let Some(t) = &mut self.menu else {
            return (Effect::None, None);
        };
        if let Some((parent, child_open)) = &t.submenu
            && let Some(child) = t.menu().items[*parent].submenu.as_ref()
            && let Some(i) = menu::item_at(child, child_open, x, y)
        {
            let id = child.items[i].id as usize;
            let action = t.actions.get(id).cloned().unwrap_or(Action::None);
            self.menu = None;
            return (self.act(action, clip), None);
        }
        if let Some(i) = menu::item_at(t.menu(), &t.open, x, y) {
            let id = t.menu().items[i].id as usize;
            let action = t.actions.get(id).cloned().unwrap_or(Action::None);
            self.menu = None;
            if let Action::Window(n) = action {
                return (Effect::None, Some(n));
            }
            return (self.act(action, clip), None);
        }
        // A quick click on the title leaves the menu open (sticky menus);
        // letting go anywhere else after holding the button closes it.
        let quick = t.opened.elapsed() < Duration::from_millis(400);
        let off_menu = !t.open.rect.contains(x, y);
        if t.held && quick && off_menu {
            t.held = false;
        } else if t.held && off_menu {
            self.menu = None;
        } else {
            t.held = false;
        }
        (Effect::None, None)
    }

    /// Whether a window point (in the pointer's own units) is inside the
    /// window.
    pub(super) fn point_in_window(&self, x: f32, y: f32) -> bool {
        let (cx, cy) = (x / self.ui, y / self.ui);
        cx >= 0.0 && cy >= 0.0 && cx < self.width && cy < self.height
    }

    /// Whether a window point is on the grow box in the bottom-right corner.
    pub(super) fn in_grow_box(&self, x: f32, y: f32) -> bool {
        let (cx, cy) = (x / self.ui, y / self.ui);
        cx >= self.width - BAR && cy >= self.height - BAR
    }

    pub(super) fn cursor_icon(&self, x: f32, y: f32) -> CursorIcon {
        let (cx, cy) = (x / self.ui, y / self.ui);
        if self.dialogs.is_empty()
            && let Some(icon) = self.edit_cursor(cx, cy)
        {
            return icon;
        }
        if self.toolbar.color_palette.is_some() {
            return if self.tool_palette_item_at(cx, cy).is_some() {
                CursorIcon::Pointer
            } else {
                CursorIcon::Default
            };
        }
        if self.split.drag.is_some() {
            return CursorIcon::NsResize;
        }
        if self.palette.resize_grab.is_some() || self.palette_resize_hit(cx, cy) {
            return CursorIcon::EwResize;
        }
        if self.review.resize.is_some() || self.review_divider_hit(cx, cy) {
            return CursorIcon::ColResize;
        }
        if self.review.badges.iter().any(|b| b.rect.contains(cx, cy)) {
            return CursorIcon::Pointer;
        }
        if let Some(r) = self.zoom_box()
            && r.contains(cx, cy)
            && cx < r.right() - 24.0
        {
            return CursorIcon::Text;
        }
        let unobstructed = self.menu.is_none()
            && self
                .dialogs
                .last()
                .is_none_or(|(_, d)| d.modeless && !d.contains(cx, cy));
        if unobstructed
            && (self.status_controls.page.contains(cx, cy)
                || self.status_controls.zoom.contains(cx, cy))
        {
            return CursorIcon::Pointer;
        }
        if unobstructed && self.split_divider().is_some_and(|r| r.contains(cx, cy)) {
            return CursorIcon::NsResize;
        }
        let (dx, dy) = self.document_point(x, y);
        let in_text = unobstructed && self.view.area.contains(dx, dy);
        if let Some(handle) = self.view.picture_cursor(dx, dy)
            && (in_text || self.view.dragging())
        {
            return match handle {
                Handle::Left | Handle::Right => CursorIcon::EwResize,
                Handle::Top | Handle::Bottom => CursorIcon::NsResize,
                Handle::TopLeft | Handle::BottomRight => CursorIcon::NwseResize,
                Handle::TopRight | Handle::BottomLeft => CursorIcon::NeswResize,
            };
        }
        if in_text && let Some(kind) = self.view.border_cursor(dx, dy) {
            return match kind {
                BorderKind::Column => CursorIcon::ColResize,
                BorderKind::Row => CursorIcon::RowResize,
            };
        }
        if in_text && dx >= self.view.text_left_window() - 2.0 {
            CursorIcon::Text
        } else {
            CursorIcon::Default
        }
    }
}
