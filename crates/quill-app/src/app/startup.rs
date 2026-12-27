//! The standalone document center, shown before a document window exists.

use super::doc_windows::{WindowSurface, appearance_is_dark, window_surface};
use super::{App, Window};
#[cfg(not(any(target_os = "macos", target_os = "wasi")))]
use crate::build_info::app_text;
use quill_base::action::Action;
use quill_base::background;
use quill_base::canvas::{Canvas, Label, LabelFont, Rect, round_rect};
use quill_base::commands::{self, Cmd, Mods};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::OnceLock;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, ModifiersState, NamedKey, PhysicalKey};
use winit::window::WindowId;

const WIDTH: f32 = 768.0;
const MARGIN: f32 = 24.0;
const TILE_SIZE: f32 = 112.0;
/// The Open... tile comes first, then New Document beside it.
const OPEN_TILE: Rect = Rect::new(MARGIN, MARGIN, TILE_SIZE, TILE_SIZE);
const NEW_TILE: Rect = Rect::new(MARGIN + TILE_SIZE + 16.0, MARGIN, TILE_SIZE, TILE_SIZE);
const TABLE_TOP: f32 = 206.0;
/// The table has no header row: with only names to show, the "Recent
/// Documents" heading above it says what the rows are.
const ROW_TOP: f32 = TABLE_TOP + 1.0;
const ROW_HEIGHT: f32 = 29.0;
/// The side of the file icon at the start of each recent row.
const ROW_ICON: f32 = 18.0;
const CORNER: f32 = 9.0;

/// The most recent rows shown at once. A longer list scrolls, a whole row
/// at a time, so the top and bottom rows always meet the table's rounded
/// corners.
const VISIBLE_ROWS: usize = 10;

fn window_height(count: usize) -> f32 {
    ROW_TOP + ROW_HEIGHT * count.clamp(1, VISIBLE_ROWS) as f32 + MARGIN
}

/// The first row that can be scrolled to the top with `count` rows.
fn last_top(count: usize) -> usize {
    count.saturating_sub(VISIBLE_ROWS)
}

/// The top row that keeps row `index` in view, starting from `top`.
fn top_showing(index: usize, top: usize) -> usize {
    if index < top {
        index
    } else if index >= top + VISIBLE_ROWS {
        index + 1 - VISIBLE_ROWS
    } else {
        top
    }
}

/// What the window shows: the picked and hovered choices, and the recent
/// row scrolled to the top of the list.
#[derive(Clone, Copy)]
struct View {
    selected: Choice,
    hovered: Option<Choice>,
    top: usize,
}

fn document_icon() -> Option<&'static quill_base::image::Decoded> {
    static ICON: OnceLock<Option<quill_base::image::Decoded>> = OnceLock::new();
    ICON.get_or_init(|| {
        quill_base::image::Decoded::from_png(include_bytes!(
            "../../../../assets/quill-document.png"
        ))
    })
    .as_ref()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Open,
    New,
    Recent(usize),
}

pub(super) struct StartupWindow {
    window: Rc<Window>,
    surface: WindowSurface,
    cursor: Option<(f32, f32)>,
    pressed: Option<Choice>,
    selected: Choice,
    /// The recent row at the top of the list.
    top: usize,
    /// Wheel movement not yet a whole row, in points.
    wheel: f32,
    mods: ModifiersState,
    /// The recent documents that could not be found when the window
    /// opened or the list last changed.
    missing: Vec<PathBuf>,
    /// What VoiceOver reads in place of the drawing.
    #[cfg(target_os = "macos")]
    access: Option<crate::mac_start_access::StartAccess>,
    #[cfg(windows)]
    _menu: Option<quill_widgets::win_menu::NativeMenu>,
}

#[cfg(target_os = "linux")]
impl StartupWindow {
    /// Whether GTK hosts this window, as it does under X11.
    pub(super) fn has_native_menu(&self) -> bool {
        self.window.has_native_menu()
    }
}

/// How long the start window waits to learn which recent documents are
/// missing. A document on a network disk that does not answer in time is
/// taken to be there, so a slow server never holds up the window.
const MISSING_WAIT: std::time::Duration = std::time::Duration::from_millis(250);

/// The documents of `paths` that are not where the list says. A document
/// that was moved or deleted, or is on a disk that is not connected, is
/// missing: Quill keeps only the path, so it cannot follow a move.
fn find_missing(paths: &[PathBuf]) -> Vec<PathBuf> {
    let (send, receive) = std::sync::mpsc::channel();
    let paths = paths.to_vec();
    let count = paths.len();
    let looking = background::spawn("quill-missing", move || {
        for path in paths {
            let gone = !path.exists();
            if send.send((path, gone)).is_err() {
                return;
            }
        }
    });
    if looking.is_err() {
        return Vec::new();
    }
    let deadline = std::time::Instant::now() + MISSING_WAIT;
    let mut missing = Vec::new();
    for _ in 0..count {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        match receive.recv_timeout(left) {
            Ok((path, true)) => missing.push(path),
            Ok((_, false)) => {}
            Err(_) => break,
        }
    }
    missing
}

/// A choice's place in keyboard order: Open... is 0, New Document 1 and
/// the recent rows from 2.
fn choice_index(choice: Choice, count: usize) -> usize {
    match choice {
        Choice::Open => 0,
        Choice::New => 1,
        Choice::Recent(i) => (i + 2).min(count + 1),
    }
}

fn choice_from_index(index: usize) -> Choice {
    match index {
        0 => Choice::Open,
        1 => Choice::New,
        i => Choice::Recent(i - 2),
    }
}

/// Where recent row `index` is drawn with row `top` scrolled to the top.
fn row_rect(index: usize, top: usize) -> Rect {
    Rect::new(
        MARGIN,
        ROW_TOP + ROW_HEIGHT * (index as f32 - top as f32),
        WIDTH - 2.0 * MARGIN,
        ROW_HEIGHT,
    )
}

fn choice_at(cursor: Option<(f32, f32)>, count: usize, top: usize) -> Option<Choice> {
    let (x, y) = cursor?;
    if OPEN_TILE.contains(x, y) {
        return Some(Choice::Open);
    }
    if NEW_TILE.contains(x, y) {
        return Some(Choice::New);
    }
    (top..count.min(top + VISIBLE_ROWS))
        .find(|&i| row_rect(i, top).contains(x, y))
        .map(Choice::Recent)
}

#[cfg(not(any(target_os = "macos", target_os = "wasi")))]
fn startup_menus() -> (Vec<quill_widgets::menu::Menu>, Vec<Action>) {
    use quill_widgets::menu::{Item, Menu};
    let entries = [Cmd::New, Cmd::Open, Cmd::OpenAsTemplate, Cmd::Quit];
    let items = entries
        .iter()
        .enumerate()
        .map(|(i, cmd)| Item::new(cmd.name(), i as u32).key(commands::shortcut_label(*cmd)))
        .collect();
    let mut actions: Vec<_> = entries.into_iter().map(Action::Cmd).collect();
    let menus = vec![
        Menu {
            title: "File".into(),
            items,
        },
        Menu {
            title: "Help".into(),
            items: vec![
                Item::new(app_text!("About ", "…"), actions.len() as u32),
                Item::new("Check for Updates…", actions.len() as u32 + 1),
            ],
        },
    ];
    actions.extend([Action::About, Action::CheckForUpdates]);
    (menus, actions)
}

impl App {
    pub(super) fn show_startup(&mut self, el: &ActiveEventLoop) -> bool {
        let attrs = Window::default_attributes()
            .with_title(crate::build_info::APP_NAME)
            .with_inner_size(LogicalSize::new(
                WIDTH,
                window_height(crate::recent::shown(&self.recent).len()),
            ))
            .with_resizable(false);
        #[cfg(not(target_os = "macos"))]
        let attrs = attrs.with_window_icon(super::window_icon());
        #[cfg(target_os = "linux")]
        let created = Window::create(el, attrs, self.proxy.clone());
        #[cfg(not(target_os = "linux"))]
        let created = el.create_window(attrs);
        let Ok(window) = created.map(Rc::new) else {
            return false;
        };
        let Ok(surface) = window_surface(&window) else {
            return false;
        };
        #[cfg(target_os = "linux")]
        {
            let (menus, actions) = startup_menus();
            window.sync_menus(&menus, &actions, false);
            window.focus_editor();
        }
        #[cfg(windows)]
        let menu = {
            let (menus, actions) = startup_menus();
            let size = window.inner_size();
            let menu = quill_widgets::win_menu::NativeMenu::install(
                &window,
                super::widget_events(&self.proxy),
                menus,
                actions,
            );
            if menu.is_some() {
                let _ = window.request_inner_size(size);
            }
            menu
        };
        window.request_redraw();
        #[cfg(target_os = "macos")]
        let access = crate::mac_start_access::StartAccess::new(&window);
        self.startup = Some(StartupWindow {
            window,
            surface,
            cursor: None,
            pressed: None,
            selected: Choice::New,
            top: 0,
            wheel: 0.0,
            mods: ModifiersState::empty(),
            missing: find_missing(crate::recent::shown(&self.recent)),
            #[cfg(target_os = "macos")]
            access,
            #[cfg(windows)]
            _menu: menu,
        });
        true
    }

    pub(super) fn is_startup_window(&self, id: WindowId) -> bool {
        self.startup.as_ref().is_some_and(|w| w.window.id() == id)
    }

    pub(super) fn startup_event(&mut self, el: &ActiveEventLoop, event: WindowEvent) {
        let Some(w) = &mut self.startup else { return };
        let count = crate::recent::shown(&self.recent).len();
        match event {
            WindowEvent::RedrawRequested => self.redraw_startup(),
            WindowEvent::CloseRequested => self.close_startup(el),
            WindowEvent::DroppedFile(path) => {
                self.open_files(el, &[path]);
                self.sync_menus();
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                self.startup_key(el, event, count);
            }
            WindowEvent::ModifiersChanged(mods) => w.mods = mods.state(),
            WindowEvent::CursorMoved { position, .. } => {
                w.cursor = Some(position.to_logical::<f32>(w.window.scale_factor()).into());
                w.window.request_redraw();
            }
            WindowEvent::CursorLeft { .. } => {
                w.cursor = None;
                w.pressed = None;
                w.window.request_redraw();
            }
            #[cfg(target_os = "macos")]
            WindowEvent::MouseInput {
                button: MouseButton::Right,
                state: ElementState::Pressed,
                ..
            } => {
                if let Some(Choice::Recent(i)) = choice_at(w.cursor, count, w.top) {
                    self.startup_menu(i + 2, None);
                }
            }
            #[cfg(target_os = "macos")]
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state: ElementState::Pressed,
                ..
            } if w.mods.control_key() => {
                if let Some(Choice::Recent(i)) = choice_at(w.cursor, count, w.top) {
                    self.startup_menu(i + 2, None);
                }
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state,
                ..
            } => {
                let hit = choice_at(w.cursor, count, w.top);
                if state == ElementState::Pressed {
                    w.pressed = hit;
                    if let Some(choice) = hit {
                        w.selected = choice;
                        w.window.request_redraw();
                    }
                } else if w.pressed.take() == hit
                    && let Some(choice) = hit
                {
                    self.activate_startup(el, choice);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y * ROW_HEIGHT,
                    MouseScrollDelta::PixelDelta(p) => -(p.y / w.window.scale_factor()) as f32,
                };
                w.wheel += dy;
                let rows = (w.wheel / ROW_HEIGHT).trunc();
                w.wheel -= rows * ROW_HEIGHT;
                let top = (w.top as f32 + rows).clamp(0.0, last_top(count) as f32) as usize;
                if top != w.top {
                    w.top = top;
                    w.window.request_redraw();
                }
            }
            WindowEvent::Resized(_)
            | WindowEvent::ThemeChanged(_)
            | WindowEvent::ScaleFactorChanged { .. } => w.window.request_redraw(),
            _ => {}
        }
    }

    fn startup_key(&mut self, el: &ActiveEventLoop, event: KeyEvent, count: usize) {
        let Some(w) = &mut self.startup else { return };
        let mods = Mods::from_winit(w.mods);
        let physical = match event.physical_key {
            PhysicalKey::Code(code) => super::event_loop::keycode_char(code),
            _ => None,
        };
        match commands::lookup(&event.logical_key, physical, mods) {
            Some(cmd @ (Cmd::New | Cmd::Open | Cmd::Quit)) => {
                if !event.repeat {
                    self.menu_action(el, Action::Cmd(cmd));
                    self.sync_menus();
                }
                return;
            }
            Some(Cmd::Close) => {
                self.close_startup(el);
                return;
            }
            _ => {}
        }
        if mods.cmd || mods.ctrl || mods.opt {
            return;
        }
        // Tab steps through Open..., New Document and the recent rows in
        // order. Left and Right move between the two tiles; Down leaves them
        // for the first row, and Up from the first row returns to New.
        let index = choice_index(w.selected, count);
        let last = count + 1;
        let next = match event.logical_key {
            Key::Named(NamedKey::ArrowLeft) if index == 1 => 0,
            Key::Named(NamedKey::ArrowRight) if index == 0 => 1,
            Key::Named(NamedKey::ArrowDown) if index < 2 => 2.min(last),
            Key::Named(NamedKey::ArrowDown) => (index + 1).min(last),
            Key::Named(NamedKey::ArrowUp) if index >= 2 => index - 1,
            Key::Named(NamedKey::Tab) if mods.shift => (index + last) % (last + 1),
            Key::Named(NamedKey::Tab) => (index + 1) % (last + 1),
            Key::Named(NamedKey::Enter | NamedKey::Space) if !event.repeat => {
                let choice = w.selected;
                self.activate_startup(el, choice);
                return;
            }
            Key::Named(NamedKey::Escape) => {
                self.close_startup(el);
                return;
            }
            // Delete takes the picked document off the list.
            Key::Named(NamedKey::Backspace | NamedKey::Delete) => {
                if let Choice::Recent(i) = w.selected {
                    self.menu_action(el, Action::RemoveRecent(i));
                }
                return;
            }
            _ => return,
        };
        w.selected = choice_from_index(next);
        if let Choice::Recent(i) = w.selected {
            w.top = top_showing(i, w.top);
        }
        w.window.request_redraw();
    }

    fn activate_startup(&mut self, el: &ActiveEventLoop, choice: Choice) {
        let action = match choice {
            Choice::Open => Action::Cmd(Cmd::Open),
            Choice::New => Action::Cmd(Cmd::New),
            Choice::Recent(i) => Action::Recent(i),
        };
        self.menu_action(el, action);
        self.sync_menus();
    }

    /// A choice by its keyboard order, as VoiceOver presses it.
    #[cfg(target_os = "macos")]
    pub(super) fn startup_choice(&mut self, el: &ActiveEventLoop, index: usize) {
        let count = crate::recent::shown(&self.recent).len();
        if index < count + 2 {
            self.activate_startup(el, choice_from_index(index));
        }
    }

    /// The menu of a recent row, by its keyboard order: open it, take it
    /// off the list or clear the list. It opens at the pointer for a
    /// right-click, and over the row when VoiceOver asks (`at` None and no
    /// pointer in the window).
    #[cfg(target_os = "macos")]
    pub(super) fn startup_menu(&mut self, index: usize, at: Option<(f64, f64)>) {
        use quill_widgets::menu::{Item, Menu};
        let count = crate::recent::shown(&self.recent).len();
        let Some(w) = &mut self.startup else { return };
        let Choice::Recent(i) = choice_from_index(index) else {
            return;
        };
        if i >= count {
            return;
        }
        w.selected = Choice::Recent(i);
        w.top = top_showing(i, w.top);
        let at = at.or_else(|| {
            let row = row_rect(i, w.top);
            w.cursor
                .is_none()
                .then_some((f64::from(row.x + 10.0), f64::from(row.bottom())))
        });
        let menu = Menu {
            title: String::new(),
            items: vec![
                Item::new("Open", 0),
                Item::separator(),
                Item::new("Remove from Recent", 1),
                Item::new("Clear Recent", 2),
            ],
        };
        self.context_actions = vec![
            Action::Recent(i),
            Action::RemoveRecent(i),
            Action::ClearRecent,
        ];
        let window = w.window.clone();
        // The menu runs modally, so a queued redraw would wait until it
        // closes and the old row would stay highlighted beside the new one.
        self.redraw_startup();
        quill_widgets::native_menu::show_context(&menu, &window, at);
    }

    /// After a document is taken off the recent list or the list is
    /// cleared: fit the window to the rows left, keep the pick on a row
    /// that is still there and look again for missing documents.
    pub(super) fn startup_list_changed(&mut self) {
        let shown = crate::recent::shown(&self.recent);
        let count = shown.len();
        let missing = find_missing(shown);
        let Some(w) = &mut self.startup else { return };
        w.missing = missing;
        if let Choice::Recent(i) = w.selected {
            w.selected = if count == 0 {
                Choice::New
            } else {
                Choice::Recent(i.min(count - 1))
            };
        }
        w.top = w.top.min(last_top(count));
        let _ = w
            .window
            .request_inner_size(LogicalSize::new(WIDTH, window_height(count)));
        w.window.request_redraw();
    }

    pub(super) fn close_startup(&mut self, el: &ActiveEventLoop) {
        self.startup = None;
        if cfg!(target_os = "macos") {
            self.sync_menus();
        } else {
            self.menu_action(el, Action::Cmd(Cmd::Quit));
        }
    }

    fn redraw_startup(&mut self) {
        self.ensure_fonts();
        self.sync_appearance();
        let (Some(w), Some(fonts)) = (&mut self.startup, &mut self.fonts) else {
            return;
        };
        let size = w.window.inner_size();
        let (Some(width), Some(height)) =
            (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
        else {
            return;
        };
        if w.surface.resize(width, height).is_err() {
            return;
        }
        let Ok(mut buffer) = w.surface.buffer_mut() else {
            return;
        };
        let scale = w.window.scale_factor() as f32;
        let mut canvas = Canvas::new(&mut buffer, size.width, size.height, scale);
        let mut labels = Label {
            fonts,
            cache: &mut self.cache,
        };
        let recent = crate::recent::shown(&self.recent);
        // The list can shrink while the window is open.
        w.top = w.top.min(last_top(recent.len()));
        let view = View {
            selected: w.selected,
            hovered: choice_at(w.cursor, recent.len(), w.top),
            top: w.top,
        };
        paint(
            &mut canvas,
            &mut labels,
            (recent, &w.missing),
            view,
            appearance_is_dark(&w.window),
        );
        let _ = buffer.present();
        #[cfg(target_os = "macos")]
        if let Some(access) = &mut w.access {
            let items = access_items(recent, &w.missing, w.top);
            access.update(&items, choice_index(w.selected, recent.len()));
        }
    }
}

fn paint(
    canvas: &mut Canvas,
    labels: &mut Label,
    (recent, missing): (&[PathBuf], &[PathBuf]),
    View {
        selected,
        hovered,
        top,
    }: View,
    dark: bool,
) {
    let (background, tile, stripe, border, text, muted, highlight) = if dark {
        (
            0x202124, 0x292B30, 0x24272C, 0x454852, 0xF0F1F3, 0xADB2BD, 0x343F54,
        )
    } else {
        (
            0xF9FAFC, 0xFFFFFF, 0xF0F3F8, 0xD9DFE8, 0x202939, 0x555F70, 0xE8EFFB,
        )
    };
    let font = LabelFont::new(quill_layout::fonts::UI_FONT, 13.0, false);
    let height = window_height(recent.len());
    canvas.fill(Rect::new(0.0, 0.0, WIDTH, height), background);
    let colors = TileColors {
        border,
        focus: if dark { 0x667990 } else { 0xA6B8CF },
        fill: tile,
        hover: highlight,
        text,
    };
    for (choice, rect, title) in [
        (Choice::Open, OPEN_TILE, Cmd::Open.name()),
        (Choice::New, NEW_TILE, "New Document"),
    ] {
        let state = (selected == choice, hovered == Some(choice));
        paint_tile(canvas, labels, rect, title, state, &colors);
        let middle = rect.y + rect.h / 2.0;
        let centre = (rect.x + rect.w / 2.0, middle - 14.0);
        if choice == Choice::Open {
            paint_folder(canvas, centre, dark);
        } else if let Some(icon) = document_icon() {
            let scale = 60.0 / icon.w.max(icon.h) as f32;
            let w = icon.w as f32 * scale;
            let h = icon.h as f32 * scale;
            let rect = Rect::new(centre.0 - w / 2.0, centre.1 - h / 2.0, w, h);
            canvas.picture(icon, [0.0, 0.0, 1.0, 1.0], rect);
        }
    }
    let heading = LabelFont::new(font.family, 15.0, true);
    // The heading is centred in a 24 pt band that ends 6 pt above the table.
    let heading_y = labels.baseline(heading, TABLE_TOP - 30.0, 24.0);
    labels.draw(canvas, heading, MARGIN, heading_y, "Recent Documents", text);

    let table = Rect::new(
        MARGIN,
        TABLE_TOP,
        WIDTH - 2.0 * MARGIN,
        height - TABLE_TOP - MARGIN,
    );
    round_rect(canvas, table, CORNER, border);
    let inner = table.inset(1.0);
    round_rect(canvas, inner, CORNER - 1.0, tile);
    if recent.is_empty() {
        let row = row_rect(0, 0);
        let y = labels.baseline(font, row.y, row.h);
        labels.draw(canvas, font, row.x + 10.0, y, "No recent documents", muted);
    }
    let names = crate::recent::names(recent);
    let end = recent.len().min(top + VISIBLE_ROWS);
    let scrolls = recent.len() > VISIBLE_ROWS;
    // Room for the scroll bar at the right of the rows.
    let bar_room = if scrolls { 12.0 } else { 0.0 };
    for (i, (path, name)) in recent.iter().zip(&names).enumerate().take(end).skip(top) {
        let row = row_rect(i, top);
        let choice = Choice::Recent(i);
        let fill = if selected == choice || hovered == Some(choice) {
            highlight
        } else if i % 2 == 1 {
            stripe
        } else {
            tile
        };
        fill_row(canvas, inner, row, (i == top, i + 1 == end), fill);
        let icon = Rect::new(
            row.x + 10.0,
            row.y + (row.h - ROW_ICON) / 2.0,
            ROW_ICON,
            ROW_ICON,
        );
        paint_file_icon(canvas, path, icon);
        let name_x = icon.x + ROW_ICON + 8.0;
        let mut right = row.x + row.w - 10.0 - bar_room;
        let gone = missing.contains(path);
        if gone {
            right -= WARNING;
            let middle = (right + WARNING / 2.0, row.y + row.h / 2.0);
            paint_warning(canvas, labels, middle, dark);
            right -= 8.0;
        }
        let shown = labels.fit(font, name, right - name_x);
        let y = labels.baseline(font, row.y, row.h);
        labels.draw(
            canvas,
            font,
            name_x,
            y,
            &shown,
            if gone { muted } else { text },
        );
    }
    if scrolls {
        let bar = if dark { 0x6A6F7A } else { 0xB4BCC8 };
        paint_scroll_bar(canvas, inner, (top, recent.len()), bar);
    }
}

/// The width of the warning beside a missing document.
const WARNING: f32 = 16.0;

/// The warning beside a recent document that cannot be found: an
/// exclamation mark in an amber square turned on its corner.
fn paint_warning(canvas: &mut Canvas, labels: &mut Label, (cx, cy): (f32, f32), dark: bool) {
    let r = WARNING / 2.0;
    let fill = if dark { 0xE0A030 } else { 0xD98A0B };
    canvas.polygon(
        &[(cx, cy - r), (cx + r, cy), (cx, cy + r), (cx - r, cy)],
        fill,
    );
    let bold = LabelFont::new(quill_layout::fonts::UI_FONT, 11.0, true);
    let x = cx - labels.width(bold.family, bold.size, true, "!") / 2.0;
    let y = labels.baseline(bold, cy - r, WARNING);
    labels.draw(canvas, bold, x, y, "!", 0xFFFFFF);
}

/// What VoiceOver reads: the two tiles, then the recent rows in view, each
/// where it is drawn. A missing document says so after its name, and a
/// row's help is the document's whole path.
#[cfg(target_os = "macos")]
fn access_items(
    recent: &[PathBuf],
    missing: &[PathBuf],
    top: usize,
) -> Vec<crate::mac_start_access::Item> {
    use crate::mac_start_access::Item;
    let tile = |rect, label: &str, index| Item {
        rect,
        label: label.to_string(),
        help: String::new(),
        index,
        row: false,
    };
    let mut items = vec![
        tile(OPEN_TILE, Cmd::Open.name(), 0),
        tile(NEW_TILE, "New Document", 1),
    ];
    let names = crate::recent::names(recent);
    let end = recent.len().min(top + VISIBLE_ROWS);
    for (i, (path, name)) in recent.iter().zip(names).enumerate().take(end).skip(top) {
        let label = if missing.contains(path) {
            format!("{name}, cannot be found")
        } else {
            name
        };
        items.push(Item {
            rect: row_rect(i, top),
            label,
            help: path.display().to_string(),
            index: i + 2,
            row: true,
        });
    }
    items
}

/// A thin bar at the right of the list showing which rows are in view, as
/// `(top, count)`.
fn paint_scroll_bar(canvas: &mut Canvas, inner: Rect, (top, count): (usize, usize), color: u32) {
    let track = Rect::new(inner.x + inner.w - 9.0, inner.y + 4.0, 5.0, inner.h - 8.0);
    let length = (track.h * VISIBLE_ROWS as f32 / count as f32).max(16.0);
    let travel = track.h - length;
    let y = track.y + travel * top as f32 / last_top(count).max(1) as f32;
    round_rect(canvas, Rect::new(track.x, y, track.w, length), 2.5, color);
}

/// A recent row's background, rounded where it meets the table's rounded
/// top or bottom edge.
fn fill_row(canvas: &mut Canvas, inner: Rect, row: Rect, (first, last): (bool, bool), fill: u32) {
    let band = Rect::new(
        inner.x,
        row.y,
        inner.w,
        row.h - if last { 1.0 } else { 0.0 },
    );
    if !first && !last {
        canvas.fill(band, fill);
        return;
    }
    round_rect(canvas, band, CORNER - 1.0, fill);
    if !first {
        canvas.fill(Rect::new(band.x, band.y, band.w, CORNER), fill);
    }
    if !last {
        canvas.fill(
            Rect::new(band.x, band.y + band.h - CORNER, band.w, CORNER),
            fill,
        );
    }
}

/// The icon for a recent document: on the Mac the one the Finder shows for
/// its kind of file, so a .docx shows the icon of the app that opens it.
/// Elsewhere, and if the system has none, Quill's own document icon for
/// Quill's files and a plain page for the rest.
fn paint_file_icon(canvas: &mut Canvas, path: &Path, rect: Rect) {
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let pixels = (ROW_ICON * canvas.scale).ceil() as u32;
    if let Some(icon) = system_icon(&extension, pixels) {
        canvas.picture(&icon, [0.0, 0.0, 1.0, 1.0], rect);
        return;
    }
    if matches!(extension.as_str(), "qwp" | "qwt")
        && let Some(icon) = document_icon()
    {
        let w = rect.h * icon.w as f32 / icon.h as f32;
        let fit = Rect::new(rect.x + (rect.w - w) / 2.0, rect.y, w, rect.h);
        canvas.picture(icon, [0.0, 0.0, 1.0, 1.0], fit);
        return;
    }
    let page = Rect::new(rect.x + 2.5, rect.y + 0.5, rect.w - 5.0, rect.h - 1.0);
    canvas.fill(page, 0x9AA3B0);
    canvas.fill(page.inset(1.0), 0xFFFFFF);
}

/// The system's icon for a file extension at a pixel size, asked for once
/// per extension and size while Quill runs.
#[cfg(target_os = "macos")]
fn system_icon(extension: &str, pixels: u32) -> Option<Rc<quill_base::image::Decoded>> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    type Icons = HashMap<(String, u32), Option<Rc<quill_base::image::Decoded>>>;
    thread_local! {
        static ICONS: RefCell<Icons> = RefCell::new(HashMap::new());
    }
    ICONS.with(|icons| {
        icons
            .borrow_mut()
            .entry((extension.to_string(), pixels))
            .or_insert_with(|| {
                crate::mac_file_icon::icon_for_extension(extension, pixels).map(Rc::new)
            })
            .clone()
    })
}

#[cfg(not(target_os = "macos"))]
fn system_icon(_extension: &str, _pixels: u32) -> Option<Rc<quill_base::image::Decoded>> {
    None
}

struct TileColors {
    border: u32,
    focus: u32,
    fill: u32,
    hover: u32,
    text: u32,
}

/// A tile's frame and label. The icon is drawn by the caller, centred
/// 14 pt above the tile's middle, so icon and label sit in the tile as one
/// group with equal space above the icon and below the label's baseline.
fn paint_tile(
    canvas: &mut Canvas,
    labels: &mut Label,
    rect: Rect,
    title: &str,
    (selected, hovered): (bool, bool),
    colors: &TileColors,
) {
    let edge = if selected {
        colors.focus
    } else {
        colors.border
    };
    round_rect(canvas, rect, CORNER, edge);
    let fill = if hovered { colors.hover } else { colors.fill };
    round_rect(canvas, rect.inset(1.0), CORNER - 1.0, fill);
    let font = LabelFont::new(quill_layout::fonts::UI_FONT, 13.0, false);
    let width = labels.width(font.family, font.size, font.bold, title);
    let x = rect.x + (rect.w - width) * 0.5;
    labels.draw(
        canvas,
        font,
        x,
        rect.y + rect.h / 2.0 + 40.0,
        title,
        colors.text,
    );
}

/// A plain folder, drawn rather than read from a picture so it follows
/// light and dark and adds nothing to the app's size.
fn paint_folder(canvas: &mut Canvas, (cx, cy): (f32, f32), dark: bool) {
    let (back, front) = if dark {
        (0x4F7FB8, 0x6E9CD3)
    } else {
        (0x74A6DE, 0x9CC3EE)
    };
    let (w, h) = (62.0, 50.0);
    let (x, y) = (cx - w / 2.0, cy - h / 2.0);
    round_rect(canvas, Rect::new(x, y, 24.0, 10.0), 3.0, back);
    round_rect(canvas, Rect::new(x, y + 5.0, w, h - 5.0), 4.0, back);
    round_rect(canvas, Rect::new(x, y + 12.0, w, h - 12.0), 4.0, front);
}

pub(super) fn snapshot(
    out: &Path,
    width: u32,
    height: u32,
    scale: f32,
    fonts: &mut quill_layout::Fonts,
    cache: &mut quill_layout::GlyphCache,
) {
    let Ok((w, h)) = super::snapshot_pixels(width, height, scale) else {
        return;
    };
    let mut pixels = vec![0; w as usize * h as usize];
    let mut canvas = Canvas::new(&mut pixels, w, h, scale);
    let mut labels = Label { fonts, cache };
    let recent = quill_base::settings::with(|s| s.recent_documents.clone());
    let dark = quill_base::settings::with(|s| s.appearance).is_dark(false);
    let shown = crate::recent::shown(&recent);
    paint(
        &mut canvas,
        &mut labels,
        (shown, &find_missing(shown)),
        View {
            selected: Choice::New,
            hovered: None,
            top: 0,
        },
        dark,
    );
    if let Err(err) = crate::png::write(out, w, h, &pixels) {
        eprintln!("quill: cannot write {}: {err}", out.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_order_is_open_new_then_recent_rows() {
        for choice in [
            Choice::Open,
            Choice::New,
            Choice::Recent(0),
            Choice::Recent(2),
        ] {
            assert!(choice == choice_from_index(choice_index(choice, 3)));
        }
        assert!(choice_index(Choice::Open, 0) == 0);
        assert!(choice_index(Choice::New, 0) == 1);
    }

    #[test]
    fn clicks_find_each_tile() {
        let at = |r: Rect| choice_at(Some((r.x + r.w / 2.0, r.y + r.h / 2.0)), 2, 0);
        assert!(at(OPEN_TILE) == Some(Choice::Open));
        assert!(at(NEW_TILE) == Some(Choice::New));
        assert!(at(row_rect(1, 0)) == Some(Choice::Recent(1)));
    }

    #[test]
    fn scrolled_rows_are_found_where_they_are_drawn() {
        let count = VISIBLE_ROWS + 5;
        let at = |r: Rect| choice_at(Some((r.x + r.w / 2.0, r.y + r.h / 2.0)), count, 3);
        assert!(at(row_rect(3, 3)) == Some(Choice::Recent(3)));
        assert!(at(row_rect(3 + VISIBLE_ROWS - 1, 3)) == Some(Choice::Recent(12)));
        // A row scrolled past the bottom is not under the cursor below it.
        assert!(at(row_rect(3 + VISIBLE_ROWS, 3)).is_none());
    }

    #[test]
    fn the_list_scrolls_to_keep_the_picked_row_in_view() {
        assert_eq!(top_showing(4, 0), 0);
        assert_eq!(top_showing(VISIBLE_ROWS, 0), 1);
        assert_eq!(top_showing(2, 5), 2);
        assert_eq!(last_top(VISIBLE_ROWS + 5), 5);
        assert_eq!(last_top(3), 0);
        assert_eq!(window_height(50), window_height(VISIBLE_ROWS));
    }

    #[test]
    fn only_documents_that_are_not_there_are_missing() {
        let dir = std::env::temp_dir().join(format!("quill-start-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let here = dir.join("Here.qwp");
        std::fs::write(&here, b"").unwrap();
        let gone = dir.join("Gone.qwp");
        let unplugged = PathBuf::from("/Volumes/Quill No Such Disk/Letter.qwp");
        let missing = find_missing(&[here.clone(), gone.clone(), unplugged.clone()]);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(missing, [gone, unplugged]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn voiceover_reads_the_tiles_then_the_rows_in_view() {
        let recent: Vec<PathBuf> = (0..12)
            .map(|i| PathBuf::from(format!("/Docs/Doc {i}.qwp")))
            .collect();
        let missing = [recent[3].clone()];
        let items = access_items(&recent, &missing, 2);
        let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(&labels[..3], ["Open…", "New Document", "Doc 2.qwp"]);
        assert_eq!(labels[3], "Doc 3.qwp, cannot be found");
        assert_eq!(items.len(), 2 + VISIBLE_ROWS);
        assert_eq!(
            items[2].index,
            choice_index(Choice::Recent(2), recent.len())
        );
        assert_eq!(items[2].rect, row_rect(2, 2));
        assert_eq!(items[2].help, "/Docs/Doc 2.qwp");
    }
}
