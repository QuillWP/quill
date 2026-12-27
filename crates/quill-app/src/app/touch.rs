//! Touch screens, in the browser version. Fingers become what a mouse or a
//! wheel would send wherever that does the job, so everything a mouse can
//! reach a finger can too.

use super::App;
use super::gestures::{Act, Gestures, Role};
use super::input::TextTarget;
use quill_base::canvas::{Canvas, Rect};
use quill_web_host as host;
use quill_widgets::chrome::BAR;
use quill_widgets::menu::MENU_BAR_HEIGHT;
use std::time::Instant;
use winit::dpi::{LogicalPosition, PhysicalPosition};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, Touch, TouchPhase, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::window::{CursorIcon, WindowId};

/// How near a finger must land to take hold of an end of the selection, and
/// how large the end is drawn, in window points.
const GRAB: f32 = 24.0;
const KNOB: f32 = 7.0;
/// How far under a long press its menu opens, so the word stays in sight.
const BELOW_FINGER: f32 = 26.0;

/// The touches on whichever window has them.
#[derive(Default)]
pub(super) struct Touches {
    window: Option<WindowId>,
    gestures: Gestures,
    /// The end of the selection being dragged (true is the first), and how
    /// far its line is from the finger, which would hide it.
    grabbed: Option<(bool, (f32, f32))>,
    /// Where a long press on text started.
    held: Option<(f32, f32)>,
}

impl Touches {
    pub fn deadline(&self) -> Option<Instant> {
        self.gestures.deadline()
    }
}

impl App {
    pub(super) fn touch(&mut self, el: &ActiveEventLoop, id: WindowId, touch: Touch) {
        let scale = winit::window::scale();
        let at = touch.location.to_logical::<f32>(scale);
        let at = (at.x, at.y);
        let now = Instant::now();
        quill_widgets::menu::set_touch(true);
        if touch.phase == TouchPhase::Started && self.touches.window != Some(id) {
            self.touches = Touches {
                window: Some(id),
                ..Touches::default()
            };
        }
        if self.touches.window != Some(id) {
            return;
        }
        let acts = match touch.phase {
            TouchPhase::Started => {
                let role = self.touch_role(id, at);
                self.touches.gestures.down(touch.id, at, role, now)
            }
            TouchPhase::Moved => self.touches.gestures.moved(touch.id, at, now),
            TouchPhase::Ended => self.touches.gestures.up(touch.id, at, now),
            TouchPhase::Cancelled => self.touches.gestures.cancelled(touch.id),
        };
        self.touch_acts(el, id, acts);
    }

    /// Long presses and coasting, when their time has come.
    pub(super) fn touch_tick(&mut self, el: &ActiveEventLoop) {
        if let Some(id) = self.touches.window {
            let acts = self.touches.gestures.tick(Instant::now());
            self.touch_acts(el, id, acts);
        }
    }

    fn touch_role(&mut self, id: WindowId, at: (f32, f32)) -> Role {
        let Some(i) = self.index(id) else {
            // The start window and the Stylesheets window are lists.
            return Role::Scroll;
        };
        let st = &mut self.windows[i].1.st;
        self.touches.grabbed = st.selection_end_near(at);
        st.touched = true;
        if self.touches.grabbed.is_some() {
            return Role::Drag;
        }
        st.touch_role(at)
    }

    fn touch_acts(&mut self, el: &ActiveEventLoop, id: WindowId, acts: Vec<Act>) {
        for act in acts {
            if self.index(id).is_none() {
                self.touch_small_window(el, id, act);
            } else {
                self.touch_document_window(el, id, act);
            }
        }
    }

    /// The start window and the Stylesheets window know only the mouse.
    fn touch_small_window(&mut self, el: &ActiveEventLoop, id: WindowId, act: Act) {
        let scale = winit::window::scale();
        let place = |(x, y): (f32, f32)| WindowEvent::CursorMoved {
            position: LogicalPosition::new(x, y).to_physical(scale),
        };
        let click = |button, state| WindowEvent::MouseInput { state, button };
        let (down, up) = (ElementState::Pressed, ElementState::Released);
        let events = match act {
            Act::Tap(at) => vec![
                place(at),
                click(MouseButton::Left, down),
                click(MouseButton::Left, up),
                WindowEvent::CursorLeft {},
            ],
            Act::Hold(at) => vec![place(at), click(MouseButton::Right, down)],
            Act::Scroll(from, (dx, dy)) => {
                let by: PhysicalPosition<f64> = LogicalPosition::new(dx, dy).to_physical(scale);
                let wheel = WindowEvent::MouseWheel {
                    delta: MouseScrollDelta::PixelDelta(by),
                    phase: TouchPhase::Moved,
                };
                vec![place(from), wheel]
            }
            _ => Vec::new(),
        };
        for event in events {
            if self.is_startup_window(id) {
                self.startup_event(el, event);
            } else if self.is_palette_window(id) {
                self.palette_window_event(el, event);
            }
        }
    }

    fn touch_document_window(&mut self, el: &ActiveEventLoop, id: WindowId, act: Act) {
        match act {
            Act::Tap(at) => self.touch_tap(el, id, at),
            Act::Press(at) => self.touch_press(el, id, at),
            Act::Move(at) => self.touch_move(id, at),
            Act::Release(at) => {
                self.touch_move(id, at);
                self.touches.grabbed = None;
                self.touch_button(el, id, ElementState::Released, false);
            }
            Act::Hold(at) => self.touch_hold(el, id, at),
            Act::HoldMove(at) => self.touch_move(id, at),
            Act::HoldEnd(_) => self.touch_hold_end(el, id),
            Act::Scroll(from, by) => {
                if let Some(i) = self.index(id) {
                    let w = &mut self.windows[i].1;
                    w.st.touch_scroll(from, by);
                    w.window.request_redraw();
                }
            }
            Act::Pinch(factor, by) => self.touch_pinch(id, factor, by, false),
            Act::PinchEnd => self.touch_pinch(id, 1.0, (0.0, 0.0), true),
        }
    }

    fn touch_move(&mut self, id: WindowId, (x, y): (f32, f32)) {
        let (dx, dy) = self.touches.grabbed.map_or((0.0, 0.0), |(_, off)| off);
        let scale = winit::window::scale();
        self.cursor_moved(id, f64::from(x + dx) * scale, f64::from(y + dy) * scale);
    }

    fn touch_button(
        &mut self,
        el: &ActiveEventLoop,
        id: WindowId,
        state: ElementState,
        context: bool,
    ) {
        self.mouse_button(el, id, state, context);
        self.sync_menus();
    }

    fn touch_press(&mut self, el: &ActiveEventLoop, id: WindowId, at: (f32, f32)) {
        self.touch_move(id, at);
        if let (Some((first, _)), Some(i)) = (self.touches.grabbed, self.index(id)) {
            // The other end stays where it is.
            self.windows[i].1.st.view.grab_selection_end(first);
            return;
        }
        self.touch_button(el, id, ElementState::Pressed, false);
    }

    fn touch_tap(&mut self, el: &ActiveEventLoop, id: WindowId, at: (f32, f32)) {
        self.touches.grabbed = None;
        let Some(i) = self.index(id) else { return };
        let typing = self.windows[i].1.st.types_at(at);
        self.touch_move(id, at);
        self.touch_button(el, id, ElementState::Pressed, false);
        self.touch_button(el, id, ElementState::Released, false);
        let Some(i) = self.index(id) else { return };
        let w = &mut self.windows[i].1;
        // No finger is left for a button to stay lit under, or a tip to
        // wait for.
        w.st.toolbar.ribbon_hover = None;
        w.st.toolbar.tip = None;
        w.window.request_redraw();
        match w.st.text_target() {
            TextTarget::Zoom | TextTarget::Formatting => host::keyboard(true),
            TextTarget::Document | TextTarget::Dialog if typing => host::keyboard(true),
            // The keyboard would cover a dialog that has just opened.
            TextTarget::Dialog => host::keyboard(false),
            _ => {}
        }
    }

    /// A long press on text selects the word there, and moving on selects
    /// more. Anywhere else, or on what is selected, it only opens the menu.
    fn touch_hold(&mut self, el: &ActiveEventLoop, id: WindowId, at: (f32, f32)) {
        host::vibrate();
        let Some(i) = self.index(id) else { return };
        self.touches.held = Some(at);
        if !self.windows[i].1.st.text_to_select_at(at) {
            return;
        }
        self.touch_move(id, at);
        self.touch_button(el, id, ElementState::Pressed, false);
        let Some(i) = self.index(id) else { return };
        let w = &mut self.windows[i].1;
        let (dx, dy) = w.st.document_point(at.0, at.1);
        w.st.view.drag_word_at(dx, dy);
        w.window.request_redraw();
    }

    fn touch_hold_end(&mut self, el: &ActiveEventLoop, id: WindowId) {
        let Some(at) = self.touches.held.take() else {
            return;
        };
        let dragging = self
            .index(id)
            .is_some_and(|i| self.windows[i].1.st.view.dragging());
        if dragging {
            self.touch_button(el, id, ElementState::Released, false);
        }
        self.touch_move(id, at);
        self.touch_button(el, id, ElementState::Pressed, true);
        if let Some(i) = self.index(id) {
            self.windows[i].1.st.lower_menu(BELOW_FINGER);
        }
    }

    fn touch_pinch(&mut self, id: WindowId, factor: f32, by: (f32, f32), save: bool) {
        let Some(i) = self.index(id) else { return };
        let w = &mut self.windows[i].1;
        if !w.st.dialogs.is_empty() || w.st.menu.is_some() {
            return;
        }
        w.st.touch_scroll(w.cursor, by);
        w.st.zoom_by(f64::from(factor), save);
        w.window.request_redraw();
    }

    /// The window has a new size. When the on-screen keyboard took some of
    /// it, keep the insertion point in sight, unless the person had scrolled
    /// away from it to read. The view still has its old place here.
    pub(super) fn touch_resized(&mut self, i: usize) {
        let st = &mut self.windows[i].1.st;
        if st.touched && st.text_target() == TextTarget::Document && st.view.caret_in_sight() {
            st.caret_after_resize = true;
        }
    }
}

impl super::WinState {
    /// What dragging a finger from this window point does.
    fn touch_role(&self, (x, y): (f32, f32)) -> Role {
        let (cx, cy) = (x / self.ui, y / self.ui);
        if self.menu.is_some() {
            return Role::Scroll;
        }
        if let Some((_, d)) = self.dialogs.last()
            && (!d.modeless || d.contains(cx, cy))
        {
            return if d.scrolls_at(cx, cy) {
                Role::Scroll
            } else {
                Role::Drag
            };
        }
        if self.position_frames || self.toolbar.color_palette.is_some() {
            return Role::Drag;
        }
        if (self.menu_bar_bottom()..self.ruler_top()).contains(&cy) {
            return Role::Scroll;
        }
        let bars = [
            self.vscroll,
            self.split.other_scrollbar,
            self.horizontal_bar(),
        ];
        if cy < self.text_top() || cy > self.height - BAR || bars.iter().any(|b| b.contains(cx, cy))
        {
            return Role::Drag;
        }
        match self.cursor_icon(x, y) {
            CursorIcon::Text | CursorIcon::Default | CursorIcon::Pointer => Role::Scroll,
            _ => Role::Drag,
        }
    }

    fn touch_scroll(&mut self, from: (f32, f32), (dx, dy): (f32, f32)) {
        let (cx, cy) = (from.0 / self.ui, from.1 / self.ui);
        let over_ribbon = (self.menu_bar_bottom()..self.ruler_top()).contains(&cy);
        if over_ribbon && self.menu.is_none() && self.dialogs.is_empty() {
            self.toolbar.ribbon.scroll_by(-dx / self.ui);
            return;
        }
        self.pointer = (cx, cy);
        self.wheel_horizontal(-dx);
        self.wheel(-dy);
    }

    fn lower_menu(&mut self, by: f32) {
        if let Some(t) = &mut self.menu {
            let most = (self.height - t.open.rect.h - 2.0).max(0.0);
            t.open.rect.y = (t.open.rect.y + by / self.ui).min(most);
        }
    }

    /// Whether a tap here is a tap on something to type in.
    fn types_at(&self, (x, y): (f32, f32)) -> bool {
        let (cx, cy) = (x / self.ui, y / self.ui);
        if let Some((_, d)) = self.dialogs.last()
            && (!d.modeless || d.contains(cx, cy))
        {
            return d.field_at(cx, cy);
        }
        self.menu.is_none() && cy > MENU_BAR_HEIGHT && self.cursor_icon(x, y) == CursorIcon::Text
    }

    /// Whether a long press here selects a word: in the text, but not on
    /// what is already selected.
    fn text_to_select_at(&self, at: (f32, f32)) -> bool {
        let (dx, dy) = self.document_point(at.0, at.1);
        self.types_at(at)
            && self.dialogs.is_empty()
            && self.view.area.contains(dx, dy)
            && !self.view.selected_at(dx, dy)
    }

    /// The ends of the selection, as places in the window, while fingers
    /// can take hold of them.
    fn selection_ends(&self) -> Option<[Rect; 2]> {
        if !self.touched
            || !self.dialogs.is_empty()
            || self.menu.is_some()
            || self.text_target() != TextTarget::Document
        {
            return None;
        }
        self.view.selection_ends()
    }

    fn selection_end_near(&self, at: (f32, f32)) -> Option<(bool, (f32, f32))> {
        let z = self.view_zoom();
        let area = self.view.area;
        let ends = self.selection_ends()?;
        [true, false]
            .into_iter()
            .zip(ends)
            .filter(|(_, r)| area.contains(r.x, r.bottom()))
            .map(|(first, r)| {
                let knob = (r.x * z, r.bottom() * z + KNOB);
                let line = (r.x * z, (r.y + r.h / 2.0) * z);
                let far = (at.0 - knob.0).hypot(at.1 - knob.1);
                (far, first, (line.0 - at.0, line.1 - at.1))
            })
            .filter(|(far, ..)| *far < GRAB)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, first, offset)| (first, offset))
    }

    /// Draw the ends of the selection for a finger to drag. The canvas is
    /// at the document's zoom.
    pub(super) fn draw_selection_ends(&self, c: &mut Canvas) {
        let Some(ends) = self.selection_ends() else {
            return;
        };
        let clip = c.set_clip(self.view.area);
        let z = self.view_zoom();
        for r in ends {
            c.fill(Rect::new(r.x - 1.0 / z, r.y, 2.0 / z, r.h), 0x0A84FF);
            c.circle(r.x, r.bottom() + KNOB / z, KNOB / z, 0x0A84FF);
        }
        c.restore_clip(clip);
    }
}
