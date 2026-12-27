//! Windows. Each is a canvas the page puts in front of, or over, the
//! others; what the page last said of it is kept here.

use crate::dpi::{LogicalSize, PhysicalPosition, PhysicalSize, Position, Size};
use crate::error::{ExternalError, NotSupportedError};
use quill_web_host::{self as host, WindowKind};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

pub use cursor_icon::CursorIcon;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowId(pub(crate) u32);

impl From<WindowId> for u32 {
    fn from(id: WindowId) -> u32 {
        id.0
    }
}

/// What is known of one window.
#[derive(Clone, Default)]
pub(crate) struct State {
    /// In CSS pixels, as the page measures.
    pub(crate) size: (f64, f64),
    pub(crate) at: (f64, f64),
    pub(crate) redraw: bool,
    cursor: String,
    text_area: [f64; 4],
}

thread_local! {
    static WINDOWS: RefCell<BTreeMap<u32, State>> = const { RefCell::new(BTreeMap::new()) };
    static LAST: Cell<u32> = const { Cell::new(0) };
    static FULL_SCREEN: Cell<bool> = const { Cell::new(false) };
    static LOOK: Cell<Option<Theme>> = const { Cell::new(None) };
}

/// Change what is known of window `id`, if it is still open.
pub(crate) fn update<R>(id: WindowId, change: impl FnOnce(&mut State) -> R) -> Option<R> {
    WINDOWS.with(|w| w.borrow_mut().get_mut(&id.0).map(change))
}

pub(crate) fn ids() -> Vec<WindowId> {
    WINDOWS.with(|w| w.borrow().keys().map(|&id| WindowId(id)).collect())
}

pub(crate) fn set_full_screen(on: bool) {
    FULL_SCREEN.set(on);
}

/// The canvas has this many pixels to a CSS pixel.
pub fn scale() -> f64 {
    host::viewport()[2]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fullscreen {
    Borderless(Option<MonitorHandle>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeDirection {
    SouthEast,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowLevel {
    #[default]
    Normal,
    AlwaysOnTop,
}

/// A window's icon, which a page has no place for.
#[derive(Clone, Debug)]
pub struct Icon;

impl Icon {
    pub fn from_rgba(_rgba: Vec<u8>, _width: u32, _height: u32) -> Result<Icon, NotSupportedError> {
        Ok(Icon)
    }
}

/// The one screen: the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorHandle;

impl MonitorHandle {
    pub fn size(&self) -> PhysicalSize<u32> {
        let [w, h, scale, _] = host::viewport();
        LogicalSize::new(w, h).to_physical(scale)
    }

    pub fn position(&self) -> PhysicalPosition<i32> {
        PhysicalPosition::new(0, 0)
    }

    pub fn scale_factor(&self) -> f64 {
        scale()
    }
}

/// Quill's one pointer of its own, for cropping, is the browser's crop
/// pointer here.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CustomCursor;

pub struct CustomCursorSource;

impl CustomCursor {
    pub fn from_rgba(
        _rgba: Vec<u8>,
        _width: u16,
        _height: u16,
        _hot_x: u16,
        _hot_y: u16,
    ) -> Result<CustomCursorSource, NotSupportedError> {
        Ok(CustomCursorSource)
    }
}

pub enum Cursor {
    Icon(CursorIcon),
    Custom,
}

impl From<CursorIcon> for Cursor {
    fn from(icon: CursorIcon) -> Cursor {
        Cursor::Icon(icon)
    }
}

impl From<CustomCursor> for Cursor {
    fn from(_: CustomCursor) -> Cursor {
        Cursor::Custom
    }
}

#[derive(Clone, Debug)]
pub struct WindowAttributes {
    title: String,
    size: Option<Size>,
    at: Option<Position>,
    resizable: bool,
    level: WindowLevel,
}

impl WindowAttributes {
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    pub fn with_inner_size(mut self, size: impl Into<Size>) -> Self {
        self.size = Some(size.into());
        self
    }

    /// The page decides how small a window gets.
    pub fn with_min_inner_size(self, _size: impl Into<Size>) -> Self {
        self
    }

    pub fn with_position(mut self, at: impl Into<Position>) -> Self {
        self.at = Some(at.into());
        self
    }

    pub fn with_resizable(mut self, resizable: bool) -> Self {
        self.resizable = resizable;
        self
    }

    pub fn with_window_icon(self, _icon: Option<Icon>) -> Self {
        self
    }

    pub fn with_window_level(mut self, level: WindowLevel) -> Self {
        self.level = level;
        self
    }
}

pub struct Window(WindowId);

impl Drop for Window {
    fn drop(&mut self) {
        WINDOWS.with(|w| w.borrow_mut().remove(&self.0 .0));
        host::window_close(self.0 .0);
    }
}

impl Window {
    pub fn default_attributes() -> WindowAttributes {
        WindowAttributes {
            title: String::new(),
            size: None,
            at: None,
            resizable: true,
            level: WindowLevel::Normal,
        }
    }

    /// A document's window fills the page whatever size it asked for; one
    /// of a fixed size sits in the middle, and one that stays on top floats.
    pub(crate) fn create(attributes: WindowAttributes) -> Window {
        let [page_w, page_h, scale, _] = host::viewport();
        let asked = attributes
            .size
            .map_or(LogicalSize::new(page_w, page_h), |s| s.to_logical(scale));
        let (kind, size) = if attributes.level == WindowLevel::AlwaysOnTop {
            (WindowKind::Floating, (asked.width, asked.height))
        } else if attributes.resizable {
            (WindowKind::Full, (page_w, page_h))
        } else {
            (WindowKind::Centered, (asked.width, asked.height))
        };
        let at = attributes
            .at
            .filter(|_| kind == WindowKind::Floating)
            .map_or((0.0, 0.0), |p| {
                let p = p.to_logical::<f64>(scale);
                (p.x, p.y)
            });
        let id = LAST.get() + 1;
        LAST.set(id);
        let state = State {
            size,
            at,
            redraw: true,
            ..State::default()
        };
        WINDOWS.with(|w| w.borrow_mut().insert(id, state));
        host::window_create(id, kind, at, size);
        host::window_title(id, &attributes.title);
        host::request_frame();
        Window(WindowId(id))
    }

    fn state(&self) -> State {
        update(self.0, |s| s.clone()).unwrap_or_default()
    }

    pub fn id(&self) -> WindowId {
        self.0
    }

    pub fn request_redraw(&self) {
        update(self.0, |s| s.redraw = true);
        host::request_frame();
    }

    pub fn scale_factor(&self) -> f64 {
        scale()
    }

    pub fn inner_size(&self) -> PhysicalSize<u32> {
        let (w, h) = self.state().size;
        LogicalSize::new(w, h).to_physical(scale())
    }

    pub fn outer_size(&self) -> PhysicalSize<u32> {
        self.inner_size()
    }

    /// The page sizes the windows.
    pub fn request_inner_size(&self, _size: impl Into<Size>) -> Option<PhysicalSize<u32>> {
        Some(self.inner_size())
    }

    pub fn outer_position(&self) -> Result<PhysicalPosition<i32>, NotSupportedError> {
        let (x, y) = self.state().at;
        let k = scale();
        Ok(PhysicalPosition::new((x * k) as i32, (y * k) as i32))
    }

    pub fn inner_position(&self) -> Result<PhysicalPosition<i32>, NotSupportedError> {
        self.outer_position()
    }

    pub fn set_outer_position(&self, at: impl Into<Position>) {
        let at = at.into().to_logical::<f64>(scale());
        host::window_move(self.0 .0, (at.x, at.y));
    }

    pub fn set_title(&self, title: &str) {
        host::window_title(self.0 .0, title);
    }

    pub fn focus_window(&self) {
        host::window_focus(self.0 .0);
    }

    pub fn set_cursor(&self, cursor: impl Into<Cursor>) {
        let name = match cursor.into() {
            Cursor::Icon(icon) => icon.name(),
            Cursor::Custom => "crosshair",
        };
        if update(self.0, |s| {
            std::mem::replace(&mut s.cursor, name.into()) != name
        }) == Some(true)
        {
            host::window_cursor(self.0 .0, name);
        }
    }

    pub fn set_theme(&self, theme: Option<Theme>) {
        LOOK.set(theme);
    }

    pub fn theme(&self) -> Option<Theme> {
        Some(LOOK.get().unwrap_or(if host::viewport()[3] != 0.0 {
            Theme::Dark
        } else {
            Theme::Light
        }))
    }

    pub fn fullscreen(&self) -> Option<Fullscreen> {
        FULL_SCREEN.get().then_some(Fullscreen::Borderless(None))
    }

    pub fn set_fullscreen(&self, full: Option<Fullscreen>) {
        host::full_screen(full.is_some());
    }

    /// The page always takes composed text.
    pub fn set_ime_allowed(&self, _allowed: bool) {}

    pub fn set_ime_cursor_area(&self, at: impl Into<Position>, size: impl Into<Size>) {
        let k = scale();
        let at = at.into().to_logical::<f64>(k);
        let size = size.into().to_logical::<f64>(k);
        let area = [at.x, at.y, size.width, size.height];
        if update(self.0, |s| {
            std::mem::replace(&mut s.text_area, area) != area
        }) == Some(true)
        {
            host::window_text_area(self.0 .0, (at.x, at.y), (size.width, size.height));
        }
    }

    pub fn drag_resize_window(&self, _direction: ResizeDirection) -> Result<(), ExternalError> {
        Err(ExternalError::NotSupported(NotSupportedError))
    }
}
