//! The standalone document center, shown before a document window exists.

use super::doc_windows::{WindowSurface, appearance_is_dark, file_name, window_surface};
use super::{App, Window};
use crate::app_menus::Action;
#[cfg(windows)]
use crate::build_info::app_text;
use crate::canvas::{Canvas, Label, LabelFont, Rect, round_rect};
use crate::commands::{self, Cmd, Mods};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::OnceLock;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, KeyEvent, MouseButton, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, ModifiersState, NamedKey, PhysicalKey};
use winit::window::WindowId;

const WIDTH: f32 = 768.0;
const MARGIN: f32 = 24.0;
const TILE: Rect = Rect::new(MARGIN, MARGIN, 112.0, 112.0);
const TABLE_TOP: f32 = 206.0;
const ROW_TOP: f32 = 234.0;
const ROW_HEIGHT: f32 = 29.0;
const LOCATION_X: f32 = 324.0;
const RECENT_LIMIT: usize = 10;
const CORNER: f32 = 9.0;

fn window_height(count: usize) -> f32 {
    ROW_TOP + ROW_HEIGHT * count.max(1) as f32 + MARGIN
}

fn document_icon() -> Option<&'static crate::image::Decoded> {
    static ICON: OnceLock<Option<crate::image::Decoded>> = OnceLock::new();
    ICON.get_or_init(|| {
        crate::image::Decoded::from_png(include_bytes!("../../../../assets/quill-document.png"))
    })
    .as_ref()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    New,
    Recent(usize),
}

pub(super) struct StartupWindow {
    window: Rc<Window>,
    surface: WindowSurface,
    cursor: Option<(f32, f32)>,
    pressed: Option<Choice>,
    selected: Choice,
    mods: ModifiersState,
    #[cfg(windows)]
    _menu: Option<crate::win_menu::NativeMenu>,
}

fn recent_documents(recent: &[PathBuf]) -> &[PathBuf] {
    if crate::settings::with(|s| s.recent_files) {
        &recent[..recent.len().min(RECENT_LIMIT)]
    } else {
        &[]
    }
}

fn row_rect(index: usize) -> Rect {
    Rect::new(
        MARGIN,
        ROW_TOP + ROW_HEIGHT * index as f32,
        WIDTH - 2.0 * MARGIN,
        ROW_HEIGHT,
    )
}

fn choice_at(cursor: Option<(f32, f32)>, count: usize) -> Option<Choice> {
    let (x, y) = cursor?;
    if TILE.contains(x, y) {
        return Some(Choice::New);
    }
    (0..count)
        .find(|&i| row_rect(i).contains(x, y))
        .map(Choice::Recent)
}

#[cfg(not(target_os = "macos"))]
fn startup_menus() -> (Vec<crate::menu::Menu>, Vec<Action>) {
    use crate::menu::{Item, Menu};
    let entries = [("New", Cmd::New), ("Open…", Cmd::Open), ("Quit", Cmd::Quit)];
    let items = entries
        .iter()
        .enumerate()
        .map(|(i, (label, cmd))| Item::new(*label, i as u32).key(commands::shortcut_label(*cmd)))
        .collect();
    let actions: Vec<_> = entries
        .into_iter()
        .map(|(_, cmd)| Action::Cmd(cmd))
        .collect();
    let menus = vec![Menu {
        title: "File".into(),
        items,
    }];
    #[cfg(windows)]
    let (menus, actions) = {
        let mut menus = menus;
        let mut actions = actions;
        menus.push(Menu {
            title: "Help".into(),
            items: vec![
                Item::new(app_text!("About ", "…"), actions.len() as u32),
                Item::new("Check for Updates…", actions.len() as u32 + 1),
            ],
        });
        actions.extend([Action::About, Action::CheckForUpdates]);
        (menus, actions)
    };
    (menus, actions)
}

impl App {
    pub(super) fn show_startup(&mut self, el: &ActiveEventLoop) -> bool {
        let attrs = Window::default_attributes()
            .with_title(crate::build_info::APP_NAME)
            .with_inner_size(LogicalSize::new(
                WIDTH,
                window_height(recent_documents(&self.recent).len()),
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
            let menu =
                crate::win_menu::NativeMenu::install(&window, self.proxy.clone(), menus, actions);
            if menu.is_some() {
                let _ = window.request_inner_size(size);
            }
            menu
        };
        window.request_redraw();
        self.startup = Some(StartupWindow {
            window,
            surface,
            cursor: None,
            pressed: None,
            selected: Choice::New,
            mods: ModifiersState::empty(),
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
        let count = recent_documents(&self.recent).len();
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
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state,
                ..
            } => {
                let hit = choice_at(w.cursor, count);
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
        let index = match w.selected {
            Choice::New => 0,
            Choice::Recent(i) => (i + 1).min(count),
        };
        let next = match event.logical_key {
            Key::Named(NamedKey::ArrowDown) => (index + 1).min(count),
            Key::Named(NamedKey::ArrowUp) => index.saturating_sub(1),
            Key::Named(NamedKey::Tab) if mods.shift => (index + count) % (count + 1),
            Key::Named(NamedKey::Tab) => (index + 1) % (count + 1),
            Key::Named(NamedKey::Enter | NamedKey::Space) if !event.repeat => {
                let choice = w.selected;
                self.activate_startup(el, choice);
                return;
            }
            Key::Named(NamedKey::Escape) => {
                self.close_startup(el);
                return;
            }
            _ => return,
        };
        w.selected = if next == 0 {
            Choice::New
        } else {
            Choice::Recent(next - 1)
        };
        w.window.request_redraw();
    }

    fn activate_startup(&mut self, el: &ActiveEventLoop, choice: Choice) {
        let action = match choice {
            Choice::New => Action::Cmd(Cmd::New),
            Choice::Recent(i) => Action::Recent(i),
        };
        self.menu_action(el, action);
        self.sync_menus();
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
        let recent = recent_documents(&self.recent);
        paint(
            &mut canvas,
            &mut labels,
            recent,
            w.selected,
            choice_at(w.cursor, recent.len()),
            appearance_is_dark(&w.window),
        );
        let _ = buffer.present();
    }
}

fn paint(
    canvas: &mut Canvas,
    labels: &mut Label,
    recent: &[PathBuf],
    selected: Choice,
    hovered: Option<Choice>,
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
    let font = LabelFont::new("Helvetica", 13.0, false);
    let height = window_height(recent.len());
    canvas.fill(Rect::new(0.0, 0.0, WIDTH, height), background);
    let focus_border = if dark { 0x667990 } else { 0xA6B8CF };
    round_rect(
        canvas,
        TILE,
        CORNER,
        if selected == Choice::New {
            focus_border
        } else {
            border
        },
    );
    round_rect(
        canvas,
        TILE.inset(1.0),
        CORNER - 1.0,
        if hovered == Some(Choice::New) {
            highlight
        } else {
            tile
        },
    );
    if let Some(icon) = document_icon() {
        let scale = 52.0 / icon.w.max(icon.h) as f32;
        let w = icon.w as f32 * scale;
        let h = icon.h as f32 * scale;
        let rect = Rect::new(TILE.x + (TILE.w - w) / 2.0, 65.0 - h / 2.0, w, h);
        canvas.picture(icon, [0.0, 0.0, 1.0, 1.0], rect);
    }
    let title = "New Document";
    let x = TILE.x + (TILE.w - labels.width(font.family, font.size, font.bold, title)) * 0.5;
    labels.draw(canvas, font, x, 111.0, title, text);
    labels.draw(
        canvas,
        LabelFont::new(font.family, 15.0, true),
        MARGIN,
        TABLE_TOP - 16.0,
        "Recent Documents",
        text,
    );

    let table = Rect::new(
        MARGIN,
        TABLE_TOP,
        WIDTH - 2.0 * MARGIN,
        height - TABLE_TOP - MARGIN,
    );
    round_rect(canvas, table, CORNER, border);
    let inner = table.inset(1.0);
    round_rect(canvas, inner, CORNER - 1.0, tile);
    let header = Rect::new(inner.x, inner.y, inner.w, ROW_TOP - inner.y);
    round_rect(canvas, header, CORNER - 1.0, stripe);
    canvas.fill(
        Rect::new(header.x, header.y + CORNER, header.w, header.h - CORNER),
        stripe,
    );
    let heading = LabelFont::new(font.family, 12.0, true);
    labels.draw(
        canvas,
        heading,
        table.x + 10.0,
        ROW_TOP - 10.0,
        "Name",
        muted,
    );
    labels.draw(
        canvas,
        heading,
        LOCATION_X,
        ROW_TOP - 10.0,
        "Location",
        muted,
    );
    canvas.fill(Rect::new(inner.x, ROW_TOP - 1.0, inner.w, 1.0), border);
    if recent.is_empty() {
        labels.draw(
            canvas,
            font,
            table.x + 10.0,
            ROW_TOP + 19.0,
            "No recent documents",
            muted,
        );
    }
    for (i, path) in recent.iter().enumerate() {
        let row = row_rect(i);
        let choice = Choice::Recent(i);
        let fill = if selected == choice || hovered == Some(choice) {
            highlight
        } else if i % 2 == 1 {
            stripe
        } else {
            tile
        };
        if i + 1 == recent.len() {
            let last = Rect::new(inner.x, row.y, inner.w, row.h - 1.0);
            round_rect(canvas, last, CORNER - 1.0, fill);
            canvas.fill(Rect::new(last.x, last.y, last.w, CORNER), fill);
        } else {
            canvas.fill(Rect::new(inner.x, row.y, inner.w, row.h), fill);
        }
        let name_x = row.x + 10.0;
        let clip = canvas.set_clip(Rect::new(name_x, row.y, LOCATION_X - name_x - 12.0, row.h));
        labels.draw(canvas, font, name_x, row.y + 19.0, &file_name(path), text);
        canvas.restore_clip(clip);
        if let Some(parent) = path.parent() {
            let clip = canvas.set_clip(Rect::new(
                LOCATION_X,
                row.y,
                WIDTH - MARGIN - LOCATION_X - 10.0,
                row.h,
            ));
            labels.draw(
                canvas,
                font,
                LOCATION_X,
                row.y + 19.0,
                &parent.to_string_lossy(),
                muted,
            );
            canvas.restore_clip(clip);
        }
    }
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
    let recent = crate::settings::with(|s| s.recent_documents.clone());
    let dark = crate::settings::with(|s| s.appearance).is_dark(false);
    paint(
        &mut canvas,
        &mut labels,
        recent_documents(&recent),
        Choice::New,
        None,
        dark,
    );
    if let Err(err) = crate::png::write(out, w, h, &pixels) {
        eprintln!("quill: cannot write {}: {err}", out.display());
    }
}
