//! Where a click goes. Each handler takes the click when it lands on its
//! part of the window, or in the state it owns, and returns what to do;
//! None passes it on to the next.

use super::{FrameDrag, ScaleDrag};
use crate::app::menu_track::MenuSource;
use crate::app::scrolling::scroll_step;
use crate::app::{Env, SPLIT_BOX, WinState, revisions};
use crate::bars::ScaleGrab;
use crate::pane::PaneHit;
use crate::{bars, format_dialogs, pane};
use quill_base::canvas::{Label, Rect};
use quill_base::commands::Mods;
use quill_view::docview::{Clipboard, DialogId, Effect};
use quill_widgets::chrome;
use quill_widgets::chrome::BAR;
use quill_widgets::menu::MENU_BAR_HEIGHT;
use std::time::{Duration, Instant};

/// A click: in interface units for the window's own parts, and in
/// document points for the text.
struct Down {
    cx: f32,
    cy: f32,
    dx: f32,
    dy: f32,
    shift: bool,
    cmd: bool,
}

type Handler = fn(&mut WinState, &Down, &mut Label, &Env, &mut Clipboard) -> Option<Effect>;

/// The handlers before the text, in order: what is open or being edited
/// first, then the bars from the top of the window down, then a pane.
const ABOVE_TEXT: [Handler; 13] = [
    WinState::click_ruler_tab,
    WinState::click_dialog,
    WinState::click_tool_palette,
    WinState::click_open_menu,
    WinState::click_zoom_or_edit,
    WinState::click_status,
    WinState::click_horizontal_bar,
    WinState::click_side_panels,
    WinState::click_menu_bar,
    WinState::click_toolbar,
    WinState::click_outline_bar,
    WinState::click_ruler,
    WinState::click_pane,
];

/// The handlers for the main text's part of the window, once it has the
/// keyboard, before the click reaches the text itself.
const IN_TEXT: [Handler; 3] = [
    WinState::click_frame,
    WinState::click_split,
    WinState::click_header_or_note,
];

impl WinState {
    /// The pointer went down.
    pub fn mouse_down(
        &mut self,
        x: f32,
        y: f32,
        mods: Mods,
        label: &mut Label,
        env: &Env,
        clip: &mut Clipboard,
    ) -> Effect {
        // (x, y) are window points for the text; (cx, cy) are interface
        // units for everything else.
        let (cx, cy) = (x / self.ui, y / self.ui);
        let (dx, dy) = self.document_point(x, y);
        let down = Down {
            cx,
            cy,
            dx,
            dy,
            shift: mods.shift,
            cmd: mods.cmd,
        };
        // A click puts the tooltip away until the pointer moves on.
        self.toolbar.tip = None;
        for handler in ABOVE_TEXT {
            if let Some(effect) = handler(self, &down, label, env, clip) {
                return effect;
            }
        }
        self.focus_main();
        for handler in IN_TEXT {
            if let Some(effect) = handler(self, &down, label, env, clip) {
                return effect;
            }
        }
        self.click_text(&down)
    }

    /// With the Tabs dialog open, clicking a tab on the ruler chooses it.
    fn click_ruler_tab(
        &mut self,
        p: &Down,
        _: &mut Label,
        _: &Env,
        _: &mut Clipboard,
    ) -> Option<Effect> {
        if self.toolbar.show_ruler
            && !self.main_view().outline
            && bars::on_ruler(self.ruler_top(), p.cy)
            && let Some((tabs, _)) = self.dialog_tabs()
        {
            let rs = self.ruler_state();
            let near = tabs
                .iter()
                .find(|t| (rs.text_left + t.pos as f32 / 1440.0 * rs.inch - p.cx).abs() <= 4.0)
                .copied();
            if let Some(t) = near
                && let Some((which, d)) = self.dialogs.last_mut()
            {
                format_dialogs::choose_tab(which, d, t.pos);
            }
            return Some(Effect::None);
        }
        None
    }

    /// The open dialog. A click outside a modeless window goes on to the
    /// document, which takes the keyboard; the window stays open, inactive.
    fn click_dialog(
        &mut self,
        p: &Down,
        label: &mut Label,
        _: &Env,
        clip: &mut Clipboard,
    ) -> Option<Effect> {
        let (_, d) = self.dialogs.last_mut()?;
        if d.modeless && (self.native.dialogs || (!d.contains(p.cx, p.cy) && !d.popup_open())) {
            d.inactive = true;
            return None;
        }
        d.inactive = false;
        self.dialog_mouse = true;
        let o = d.mouse_down(p.cx, p.cy, p.shift, label);
        self.dialog_outcome(o, clip);
        Some(Effect::None)
    }

    fn click_tool_palette(
        &mut self,
        p: &Down,
        _: &mut Label,
        _: &Env,
        _: &mut Clipboard,
    ) -> Option<Effect> {
        self.tool_palette_down(p.cx, p.cy)
    }

    /// A click while a menu is open either works the menu or closes it.
    fn click_open_menu(
        &mut self,
        p: &Down,
        label: &mut Label,
        env: &Env,
        _: &mut Clipboard,
    ) -> Option<Effect> {
        let t = self.menu.as_mut()?;
        if t.open.rect.contains(p.cx, p.cy) {
            t.held = true;
            return Some(Effect::None);
        }
        let was = t.source;
        self.menu = None;
        if let Some(i) = self.title_at(label, env, p.cx, p.cy)
            && was != MenuSource::Bar(i)
        {
            self.open_bar_menu(i, label, env);
        }
        Some(Effect::None)
    }

    /// The zoom box, and the zoom or format field being typed in, which a
    /// click elsewhere commits (or, when what was typed is not valid,
    /// keeps).
    fn click_zoom_or_edit(
        &mut self,
        p: &Down,
        label: &mut Label,
        _: &Env,
        _: &mut Clipboard,
    ) -> Option<Effect> {
        if self.zoom_click(p.cx, p.cy, label) {
            return Some(Effect::None);
        }
        if self.zoom.edit.is_some() && !self.commit_zoom() {
            return Some(Effect::None);
        }
        if self.toolbar.field_edit.is_some() && !self.commit_format_edit() {
            return Some(Effect::None);
        }
        None
    }

    fn click_status(
        &mut self,
        p: &Down,
        label: &mut Label,
        _: &Env,
        _: &mut Clipboard,
    ) -> Option<Effect> {
        if self.status_controls.page.contains(p.cx, p.cy) {
            self.focus_main();
            return Some(Effect::Dialog(DialogId::GoTo));
        }
        if self.status_controls.zoom.contains(p.cx, p.cy) {
            self.open_zoom_menu(self.status_controls.zoom, label, true);
            return Some(Effect::None);
        }
        (p.cy >= self.height - BAR && !self.status_controls.horizontal.contains(p.cx, p.cy))
            .then_some(Effect::None)
    }

    /// Quill's own horizontal scroll bar.
    fn click_horizontal_bar(
        &mut self,
        p: &Down,
        _: &mut Label,
        _: &Env,
        _: &mut Clipboard,
    ) -> Option<Effect> {
        if self.native.scrollbars || !self.horizontal_bar().contains(p.cx, p.cy) {
            return None;
        }
        let v = self.main_view();
        let max = v.max_scroll_x();
        let frac = if max > 0.0 { v.scroll_x / max } else { 0.0 };
        if max > 0.0
            && let Some(part) = chrome::scroll_hit(self.horizontal_bar(), frac, false, p.cx, p.cy)
        {
            self.horizontal_press = Some((part, p.cx, v.scroll_x));
            self.horizontal_step(part);
        }
        Some(Effect::None)
    }

    /// The styles palette and the review pane beside the text: their
    /// edges, which resize them, and their contents.
    fn click_side_panels(
        &mut self,
        p: &Down,
        _: &mut Label,
        env: &Env,
        clip: &mut Clipboard,
    ) -> Option<Effect> {
        if self.start_palette_resize(p.cx, p.cy) {
            return Some(Effect::None);
        }
        if let Some(effect) = self.palette_click(p.cx, p.cy, env, clip) {
            return Some(effect);
        }
        if self.review_divider_hit(p.cx, p.cy) {
            self.review.resize = self.revisions_bounds().map(|r| p.cx - r.x);
            self.review.resize_text_width = self.pane_view().map(|v| v.area.w).filter(|w| *w > 0.0);
            return Some(Effect::None);
        }
        self.revision_click(p.cx, p.cy)
    }

    /// The menu bar Quill draws itself, where the system has none.
    fn click_menu_bar(
        &mut self,
        p: &Down,
        label: &mut Label,
        env: &Env,
        _: &mut Clipboard,
    ) -> Option<Effect> {
        if !(self.native.own_menu_bar && p.cy < MENU_BAR_HEIGHT) {
            return None;
        }
        if let Some(i) = self.title_at(label, env, p.cx, p.cy) {
            self.open_bar_menu(i, label, env);
        }
        Some(Effect::None)
    }

    /// The ribbon: its tabs, buttons and fields.
    fn click_toolbar(
        &mut self,
        p: &Down,
        label: &mut Label,
        env: &Env,
        clip: &mut Clipboard,
    ) -> Option<Effect> {
        if self.ribbon_height() == 0.0 {
            return None;
        }
        self.ribbon_click((p.cx, p.cy), label, env, clip)
    }

    /// The outline bar, which takes the ruler's place in Outline view.
    fn click_outline_bar(
        &mut self,
        p: &Down,
        _: &mut Label,
        _: &Env,
        clip: &mut Clipboard,
    ) -> Option<Effect> {
        if !(self.main_view().outline && p.cy < self.text_top()) {
            return None;
        }
        if let Some(cmd) = crate::outline_bar::hit(self.ruler_top(), p.cx, p.cy) {
            self.focus_main();
            return Some(self.view.exec(cmd, false, clip));
        }
        Some(Effect::None)
    }

    /// The ruler, which sets indents, tabs and columns.
    fn click_ruler(
        &mut self,
        p: &Down,
        _: &mut Label,
        _: &Env,
        _: &mut Clipboard,
    ) -> Option<Effect> {
        if !(self.toolbar.show_ruler && p.cy < self.text_top()) {
            return None;
        }
        if !bars::on_ruler(self.ruler_top(), p.cy) {
            return Some(Effect::None);
        }
        let (cx, cy) = (p.cx, p.cy);
        let ruler = self.ruler_state();
        if ruler
            .paper_edges
            .is_some_and(|(left, right)| cx < left || cx > right)
        {
            return Some(Effect::None);
        }
        let grab = bars::scale_grab(&ruler, self.ruler_top(), cx, cy);
        // A double-click opens Tabs on a tab stop and Paragraph on an
        // indent marker.
        let now = Instant::now();
        let double = self.toolbar.last_ruler_click.is_some_and(|(t, px, py)| {
            now - t < Duration::from_millis(450) && (px - cx).abs() < 4.0 && (py - cy).abs() < 4.0
        });
        self.toolbar.last_ruler_click = Some((now, cx, cy));
        if double {
            self.toolbar.last_ruler_click = None;
            let (d, which) = match grab {
                ScaleGrab::Tab(pos) => format_dialogs::tabs(&self.view, Some(pos)),
                ScaleGrab::NewTab => return Some(Effect::None),
                _ => format_dialogs::paragraph(&self.view),
            };
            self.dialogs.push((which, d));
            return Some(Effect::None);
        }
        let from = cx;
        let (start, rows) = if let ScaleGrab::Column(_) = grab {
            (Vec::new(), self.view.begin_column_drag())
        } else {
            (self.view.begin_ruler_drag(), Vec::new())
        };
        self.toolbar.scale_drag = Some(ScaleDrag {
            grab,
            start,
            rows,
            from,
        });
        self.scale_drag_to(cx, cy);
        Some(Effect::None)
    }

    /// The header, footer or footnote pane, with its own bar and text.
    fn click_pane(
        &mut self,
        p: &Down,
        _: &mut Label,
        _: &Env,
        _: &mut Clipboard,
    ) -> Option<Effect> {
        let (bounds, story, section) =
            self.pane.as_ref().map(|p| (p.bounds, p.story, p.section))?;
        if self.editing_on_page() {
            let used = self.click_page_editor((p.cx, p.cy), (p.dx, p.dy), (p.shift, p.cmd));
            return used.then_some(Effect::None);
        }
        if !bounds.contains(p.cx, p.cy) {
            return None;
        }
        let same = self.same_as_previous_allowed();
        match pane::hit(bounds, story, same, p.cx, p.cy) {
            PaneHit::Close => self.close_pane(),
            PaneHit::Chrome => {}
            PaneHit::SameAsPrevious => {
                let page = self.pane.as_ref().map_or(0, |p| p.page);
                self.share_previous_headers(story, section, page);
            }
            PaneHit::Field(ch) => {
                self.focus_pane();
                self.view.type_text(&ch.to_string());
            }
            PaneHit::Text => {
                self.focus_pane();
                let max = self.view.max_scroll();
                let frac = if max > 0.0 {
                    self.view.scroll_y / max
                } else {
                    0.0
                };
                if !self.native.scrollbars
                    && let Some(part) =
                        chrome::scroll_hit(self.split.other_scrollbar, frac, true, p.cx, p.cy)
                {
                    if max > 0.0 {
                        self.scroll_press = Some((part, p.cy, self.view.scroll_y));
                        scroll_step(&mut self.view, part);
                    }
                } else if self.view.area.contains(p.dx, p.dy) {
                    self.view.mouse_down(p.dx, p.dy, p.shift, p.cmd);
                }
            }
        }
        Some(Effect::None)
    }

    /// A frame's handle, while frames are being positioned.
    fn click_frame(
        &mut self,
        p: &Down,
        _: &mut Label,
        _: &Env,
        _: &mut Clipboard,
    ) -> Option<Effect> {
        if !self.position_frames {
            return None;
        }
        let (index, page, rect, px, py) = self.view.frame_position_hit(p.dx, p.dy)?;
        self.frame_drag = Some(FrameDrag {
            index,
            page,
            grab: (px - rect.x, py - rect.y),
            target: rect,
        });
        Some(Effect::None)
    }

    /// The split box above the scroll bar, and the bar between panes. A
    /// click in the other pane makes it the active one and goes on to it.
    fn click_split(
        &mut self,
        p: &Down,
        _: &mut Label,
        _: &Env,
        _: &mut Clipboard,
    ) -> Option<Effect> {
        if self.pane.is_some() {
            return None;
        }
        let (cx, cy) = (p.cx, p.cy);
        let top = self.text_top();
        let on_box = !self.native.scrollbars
            && self.split.panes.is_none()
            && Rect::new(self.width - BAR, top, BAR, SPLIT_BOX).contains(cx, cy);
        let on_divider = self.split_divider().is_some_and(|r| r.contains(cx, cy));
        if on_box || on_divider {
            let double = self
                .split
                .last_click
                .is_some_and(|t| t.elapsed() < Duration::from_millis(450));
            self.split.last_click = Some(Instant::now());
            if double {
                // Double-clicking splits in half, or joins the panes.
                self.toggle_split();
                self.split.last_click = None;
            } else {
                self.split.drag = Some(cy);
            }
            return Some(Effect::None);
        }
        if let Some((_, o)) = self.active_rects()
            && (o.contains(cx, cy) || self.split.other_scrollbar.contains(cx, cy))
        {
            self.switch_pane();
        }
        None
    }

    /// In Page Layout view a double-click in a page's header or footer edits
    /// it in place, making one where there is none, and a click on a footnote opens the footnote pane at it.
    fn click_header_or_note(
        &mut self,
        p: &Down,
        _: &mut Label,
        _: &Env,
        _: &mut Clipboard,
    ) -> Option<Effect> {
        if p.cx >= self.width - self.right_gutter() {
            return None;
        }
        if self.view.is_second_click(p.dx, p.dy)
            && let Some(hit) = self.view.header_at(p.dx, p.dy)
        {
            self.open_header_hit(hit);
            return Some(Effect::None);
        }
        if let Some(note) = self.view.note_at(p.dx, p.dy) {
            self.open_note(note);
            return Some(Effect::None);
        }
        None
    }

    /// The main text and its scroll bar.
    fn click_text(&mut self, p: &Down) -> Effect {
        let max = self.view.max_scroll();
        let frac = if max > 0.0 {
            self.view.scroll_y / max
        } else {
            0.0
        };
        if !self.native.scrollbars
            && let Some(part) = chrome::scroll_hit(self.vscroll, frac, true, p.cx, p.cy)
        {
            if max > 0.0 {
                self.scroll_press = Some((part, p.cy, self.view.scroll_y));
                scroll_step(&mut self.view, part);
            }
        } else if self.view.area.contains(p.dx, p.dy) {
            self.view.mouse_down(p.dx, p.dy, p.shift, p.cmd);
            if self.view.take_citation_edit() {
                return Effect::Dialog(DialogId::Citation);
            }
            if self.view.change_here().is_some() {
                self.review.closed = false;
                if self.review.filter == revisions::Filter::Comments {
                    self.review.filter = revisions::Filter::All;
                }
            }
        }
        Effect::None
    }
}
