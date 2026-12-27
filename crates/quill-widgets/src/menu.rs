//! Flat pull-down, popup and context menus for the shared renderer.
//!
//! The menu contents are plain data rebuilt from the application's state
//! whenever they are shown, so enabling, checkmarks and labels like
//! "Undo Typing" are always current.

use quill_base::canvas::{Canvas, Label, LabelFont, Rect, color, round_rect};

pub const MENU_BAR_HEIGHT: f32 = 20.0;
const ITEM_HEIGHT: f32 = 16.0;
/// Rows a finger can hit, once a touch screen is being used.
const TOUCH_ITEM_HEIGHT: f32 = 27.0;
static TOUCH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

const SEPARATOR_HEIGHT: f32 = 8.0;

/// Give menus taller rows, for fingers. Only the browser version asks.
pub fn set_touch(on: bool) {
    TOUCH.store(on, std::sync::atomic::Ordering::Relaxed);
}

fn item_h() -> f32 {
    if TOUCH.load(std::sync::atomic::Ordering::Relaxed) {
        TOUCH_ITEM_HEIGHT
    } else {
        ITEM_HEIGHT
    }
}

fn interface_font() -> &'static str {
    #[cfg(any(target_os = "macos", target_os = "wasi"))]
    {
        quill_layout::fonts::UI_FONT
    }
    #[cfg(windows)]
    {
        crate::win_dialog::menu_font()
    }
    #[cfg(not(any(target_os = "macos", target_os = "wasi", windows)))]
    {
        static FONT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        FONT.get_or_init(|| {
            let configured = std::process::Command::new("gsettings")
                .args(["get", "org.gnome.desktop.interface", "font-name"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .map(|s| s.trim().trim_matches('\'').to_string());
            if let Some(font) = configured
                && let Some((family, _)) = font.rsplit_once(' ')
                && !family.is_empty()
            {
                return family.to_string();
            }
            std::process::Command::new("fc-match")
                .args(["--format", "%{family}", "sans-serif"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .and_then(|s| s.split(',').next().map(str::to_string))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| quill_layout::fonts::UI_FONT.into())
        })
    }
}
const BOLD: bool = false;
const ACCENT: u32 = 0x0A84FF;
const SIZE: f32 = 12.0;
/// The Appearance accent color for highlighted titles and items.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemStyle {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub outline: bool,
}

#[derive(Clone, Debug, Default)]
#[cfg_attr(windows, derive(PartialEq))]
pub struct Item {
    pub label: String,
    /// Shortcut text drawn at the right, like "⌘B".
    pub key: String,
    pub enabled: bool,
    pub checked: bool,
    /// Whether this item represents a persistent selectable state.
    pub checkable: bool,
    pub separator: bool,
    pub style: ItemStyle,
    /// Font to draw the label in (the Font menu shows each font in itself
    /// on later systems; the original did not, so this stays None by default).
    pub font: Option<String>,
    /// A single nested menu, opened to the side of this item.
    pub submenu: Option<Menu>,
    /// Identifies the item to whoever built the menu.
    pub id: u32,
}

impl Item {
    pub fn new(label: impl Into<String>, id: u32) -> Item {
        Item {
            label: label.into(),
            enabled: true,
            id,
            ..Default::default()
        }
    }

    pub fn separator() -> Item {
        Item {
            separator: true,
            ..Default::default()
        }
    }

    pub fn key(mut self, k: &str) -> Item {
        self.key = k.to_string();
        self
    }

    pub fn enabled(mut self, on: bool) -> Item {
        self.enabled = on;
        self
    }

    pub fn checked(mut self, on: bool) -> Item {
        self.checked = on;
        self.checkable = true;
        self
    }

    pub fn style(mut self, s: ItemStyle) -> Item {
        self.style = s;
        self
    }

    /// Draw this item's label in an installed font family.  Font-menu
    /// previews opt in; ordinary menu labels keep the interface face.
    pub fn font(mut self, name: impl Into<String>) -> Item {
        self.font = Some(name.into());
        self
    }

    pub fn submenu(mut self, menu: Menu) -> Item {
        self.submenu = Some(menu);
        self
    }
}

#[derive(Clone, Debug, Default)]
#[cfg_attr(windows, derive(PartialEq))]
pub struct Menu {
    pub title: String,
    pub items: Vec<Item>,
}

/// An open menu: where it is and which item is under the pointer.
#[derive(Clone, Debug, Default)]
pub struct OpenMenu {
    /// Index into the menu list (for the bar) or 0 for a pop-up.
    pub menu: usize,
    pub rect: Rect,
    pub hot: Option<usize>,
    /// Items scrolled off the top when the menu is taller than the window.
    pub scroll: usize,
    /// Rows that fit; less than the item count when scrolling.
    pub visible_rows: usize,
}

fn item_height(it: &Item) -> f32 {
    if it.separator {
        SEPARATOR_HEIGHT
    } else {
        item_h()
    }
}

/// Lay out the menu bar titles. Returns each title's rectangle.
pub fn title_rects(label: &mut Label, menus: &[Menu], width: f32) -> Vec<Rect> {
    let mut x = 10.0;
    menus
        .iter()
        .map(|m| {
            let w = label.width(interface_font(), SIZE, BOLD, &m.title) + 14.0;
            let r = Rect::new(x, 0.0, w, MENU_BAR_HEIGHT);
            x = (x + w).min(width);
            r
        })
        .collect()
}

pub fn draw_bar(
    c: &mut Canvas,
    label: &mut Label,
    menus: &[Menu],
    width: f32,
    open: Option<usize>,
) {
    let bar = Rect::new(0.0, 0.0, width, MENU_BAR_HEIGHT);
    c.fill(bar, color::GRAY);
    c.hline(0.0, width, MENU_BAR_HEIGHT - 1.0, color::BLACK);
    c.hline(0.0, width, 0.0, color::WHITE);
    let rects = title_rects(label, menus, width);
    for (i, (m, r)) in menus.iter().zip(&rects).enumerate() {
        let on = open == Some(i);
        if on {
            c.fill(Rect::new(r.x, 0.0, r.w, MENU_BAR_HEIGHT - 1.0), ACCENT);
        }
        let fg = if on { color::WHITE } else { color::BLACK };
        label.draw(
            c,
            LabelFont::new(interface_font(), SIZE, BOLD),
            r.x + 7.0,
            15.0,
            &m.title,
            fg,
        );
    }
}

/// How wide a row is with its label in its own `font`.
fn preview_width(label: &mut Label, it: &Item, font: &str) -> f32 {
    let key = quill_base::commands::display_key(&it.key);
    let key = if key.is_empty() {
        0.0
    } else {
        label.width(interface_font(), SIZE, BOLD, &key) + 24.0
    };
    let face = label.fonts.resolve(font, it.style.bold, it.style.italic);
    let text: f32 = it
        .label
        .chars()
        .map(|ch| {
            let (f, g) = label.fonts.glyph(face, ch);
            label.fonts.advance(f, g, SIZE)
        })
        .sum();
    text + key + 40.0
}

/// Size a menu's box and place it below `anchor` (a title, or a pop-up's
/// field), keeping it inside `bounds`.
pub fn place(label: &mut Label, menu: &Menu, anchor: Rect, bounds: Rect, below: bool) -> OpenMenu {
    let mut w: f32 = anchor.w.max(60.0);
    for it in &menu.items {
        let text = label.width(interface_font(), SIZE, BOLD, &it.label);
        let key = if it.key.is_empty() {
            0.0
        } else {
            let key = quill_base::commands::display_key(&it.key);
            label.width(interface_font(), SIZE, BOLD, &key) + 24.0
        };
        w = w.max(text + key + 36.0);
    }
    let full: f32 = menu.items.iter().map(item_height).sum::<f32>() + 4.0;
    let top = if below { anchor.bottom() } else { anchor.y };
    let room = (bounds.bottom() - top - 4.0).max(item_h() * 3.0);
    let (h, rows) = if full <= room {
        (full, menu.items.len())
    } else {
        let rows = ((room - 4.0) / item_h()).floor() as usize;
        (rows as f32 * item_h() + 4.0, rows)
    };
    // Size visible face previews in their own fonts. Measuring only these
    // rows keeps a long list of fonts lazy.
    for it in menu.items.iter().take(rows) {
        if let Some(font) = it.font.as_deref() {
            w = w.max(preview_width(label, it, font));
        }
    }
    let x = anchor.x.min(bounds.right() - w - 2.0).max(bounds.x);
    OpenMenu {
        menu: 0,
        rect: Rect::new(x, top, w, h),
        hot: None,
        scroll: 0,
        visible_rows: rows,
    }
}

/// Place a submenu beside its parent row, moving up or left at the window edge.
pub fn place_side(label: &mut Label, menu: &Menu, parent: Rect, bounds: Rect) -> OpenMenu {
    // Use the full window height before scrolling, so a short submenu near
    // the bottom moves up instead of showing only one item between arrows.
    // Size from the child labels, not the much wider parent menu.
    let sizing_anchor = Rect::new(parent.x, bounds.y, 60.0, parent.h);
    let mut open = place(label, menu, sizing_anchor, bounds, false);
    open.rect.y = parent
        .y
        .min(bounds.bottom() - open.rect.h - 4.0)
        .max(bounds.y);
    open.rect.x = if parent.right() + open.rect.w <= bounds.right() {
        parent.right() - 1.0
    } else {
        (parent.x - open.rect.w + 1.0).max(bounds.x)
    };
    open
}

/// True when this open menu shows scroll arrows.
fn scrolls(menu: &Menu, open: &OpenMenu) -> bool {
    open.visible_rows < menu.items.len()
}

/// Item rectangles currently visible, with their indices.
fn visible_items(menu: &Menu, open: &OpenMenu) -> Vec<(usize, Rect)> {
    let r = open.rect;
    let mut y = r.y + 2.0;
    let mut out = Vec::new();
    let scrolling = scrolls(menu, open);
    let (first, mut rows) = (open.scroll, open.visible_rows);
    if scrolling {
        // One row each for the up and down arrows when they are needed.
        if open.scroll > 0 {
            y += item_h();
            rows -= 1;
        }
        if first + rows < menu.items.len() {
            rows -= 1;
        }
    }
    for (i, it) in menu.items.iter().enumerate().skip(first).take(rows) {
        let h = item_height(it);
        out.push((i, Rect::new(r.x, y, r.w, h)));
        y += h;
    }
    out
}

/// The on-screen row for a visible item.
pub fn item_rect(menu: &Menu, open: &OpenMenu, index: usize) -> Option<Rect> {
    visible_items(menu, open)
        .into_iter()
        .find_map(|(i, rect)| (i == index).then_some(rect))
}

/// The item under a point, if it is a selectable one.
pub fn item_at(menu: &Menu, open: &OpenMenu, x: f32, y: f32) -> Option<usize> {
    if !open.rect.contains(x, y) {
        return None;
    }
    visible_items(menu, open)
        .into_iter()
        .find(|(_, r)| r.contains(x, y))
        .map(|(i, _)| i)
        .filter(|&i| !menu.items[i].separator && menu.items[i].enabled)
}

/// Scroll a tall menu when the pointer rests on one of its arrow rows.
/// Returns true when it scrolled.
pub fn autoscroll(menu: &Menu, open: &mut OpenMenu, y: f32) -> bool {
    if !scrolls(menu, open) || !open.rect.contains(open.rect.x + 1.0, y) {
        return false;
    }
    if open.scroll > 0 && y < open.rect.y + 2.0 + item_h() {
        open.scroll -= 1;
        return true;
    }
    let max = menu.items.len() - open.visible_rows + 1;
    if open.scroll < max && y > open.rect.bottom() - 2.0 - item_h() {
        open.scroll += 1;
        return true;
    }
    false
}

/// How far one notch of a mouse wheel scrolls, in points: three rows of a
/// menu, or as much of the document.
pub const WHEEL_NOTCH: f32 = 3.0 * ITEM_HEIGHT;

/// Whole menu rows from wheel movement of `dy` points, keeping the remainder
/// in `rest` for the next turn of the wheel. Quill's own menus and GTK's
/// both scroll by it.
pub fn wheel_rows(rest: &mut f32, dy: f32) -> i32 {
    *rest += dy;
    let rows = (*rest / item_h()).trunc();
    *rest -= rows * item_h();
    rows as i32
}

/// Scroll a tall menu by item rows, as from a wheel or trackpad.
/// Returns true when the visible portion changed.
pub fn scroll_by(menu: &Menu, open: &mut OpenMenu, rows: i32) -> bool {
    if !scrolls(menu, open) || rows == 0 {
        return false;
    }
    // A scroll arrow occupies a row once the first item has moved, hence
    // the extra position compared with a plain list viewport.
    let max = menu.items.len().saturating_sub(open.visible_rows) + 1;
    let next = (open.scroll as i64 + rows as i64).clamp(0, max as i64) as usize;
    let changed = next != open.scroll;
    open.scroll = next;
    changed
}

/// Scroll a tall menu until item `i` can be seen.
fn reveal(menu: &Menu, open: &mut OpenMenu, i: usize) {
    if !scrolls(menu, open) {
        return;
    }
    let max = menu.items.len().saturating_sub(open.visible_rows) + 1;
    open.scroll = open.scroll.min(i);
    while open.scroll < max && item_rect(menu, open, i).is_none() {
        open.scroll += 1;
    }
}

/// Light the next item that can be chosen, or the last one going up. With
/// none lit yet, the item with the check mark, so a font menu starts at the
/// current font.
pub fn step(menu: &Menu, open: &mut OpenMenu, down: bool) {
    let usable = |i: &usize| {
        let it = &menu.items[*i];
        !it.separator && it.enabled
    };
    let n = menu.items.len();
    let found = match open.hot {
        Some(hot) if down => (hot + 1..n).find(|i| usable(i)),
        Some(hot) => (0..hot).rev().find(|i| usable(i)),
        None => (0..n)
            .find(|&i| menu.items[i].checked && usable(&i))
            .or_else(|| {
                if down {
                    (0..n).find(|i| usable(i))
                } else {
                    (0..n).rev().find(|i| usable(i))
                }
            }),
    };
    if let Some(i) = found {
        open.hot = Some(i);
        reveal(menu, open, i);
    }
}

/// Light the first item that starts with `typed`. Returns whether there is
/// one.
pub fn jump(menu: &Menu, open: &mut OpenMenu, typed: &str) -> bool {
    let typed = typed.to_lowercase();
    let found = menu
        .items
        .iter()
        .position(|it| !it.separator && it.enabled && it.label.to_lowercase().starts_with(&typed));
    if let Some(i) = found {
        open.hot = Some(i);
        reveal(menu, open, i);
    }
    found.is_some()
}

pub fn draw_menu(c: &mut Canvas, label: &mut Label, menu: &Menu, open: &OpenMenu) {
    draw_menu_face(c, label, menu, open, interface_font(), BOLD);
}

pub fn draw_context_menu(c: &mut Canvas, label: &mut Label, menu: &Menu, open: &OpenMenu) {
    let font = interface_font();
    draw_menu_face(c, label, menu, open, font, false);
}

fn draw_menu_face(
    c: &mut Canvas,
    label: &mut Label,
    menu: &Menu,
    open: &OpenMenu,
    font: &str,
    bold: bool,
) {
    let r = open.rect;
    c.panel_shadow(r, 6.0);
    round_rect(c, r, 6.0, 0xB8B8B8);
    let hair = c.hair();
    round_rect(c, r.inset(hair), 5.0, 0xF3F3F3);
    let items = visible_items(menu, open);
    let scrolling = scrolls(menu, open);
    if scrolling && open.scroll > 0 {
        arrow_row(c, Rect::new(r.x, r.y + 2.0, r.w, item_h()), true);
    }
    if scrolling && items.last().is_some_and(|(i, _)| i + 1 < menu.items.len()) {
        arrow_row(
            c,
            Rect::new(r.x, r.bottom() - 2.0 - item_h(), r.w, item_h()),
            false,
        );
    }
    for (i, ir) in items {
        let it = &menu.items[i];
        if it.separator {
            c.hline(ir.x + 8.0, ir.right() - 8.0, ir.y + 3.0, 0xD0D0D0);
            continue;
        }
        let hot = open.hot == Some(i);
        if hot {
            round_rect(
                c,
                Rect::new(ir.x + 3.0, ir.y, ir.w - 6.0, ir.h),
                3.0,
                0x0A84FF,
            );
        }
        let fg = if !it.enabled {
            color::GRAY_DARK
        } else if hot {
            color::WHITE
        } else {
            color::BLACK
        };
        let base = ir.y + (ir.h - ITEM_HEIGHT) / 2.0 + 12.5;
        if it.checked {
            label.draw(
                c,
                LabelFont::new(font, SIZE, bold),
                ir.x + 4.0,
                base,
                "\u{2713}",
                fg,
            );
        }
        let x = ir.x + 16.0;
        let key = quill_base::commands::display_key(&it.key);
        let kw = if key.is_empty() {
            0.0
        } else {
            label.width(font, SIZE, bold, &key)
        };
        // Preview fonts can be much wider or taller than the menu font.
        // Keep their ink inside the row, clear of shortcuts and arrows.
        let clip = c.set_clip(Rect::new(
            x,
            ir.y,
            (ir.right() - kw - 20.0 - x).max(0.0),
            ir.h,
        ));
        // Only visible rows reach this point, so a long installed-font list
        // remains lazy: opening it does not load every font on the machine.
        if let Some(font) = it.font.as_deref() {
            let face = LabelFont::new(font, SIZE, it.style.bold);
            let face = if it.style.italic { face.italic() } else { face };
            label.draw(c, face, x, base, &it.label, fg)
        } else {
            let face = LabelFont::new(font, SIZE, bold);
            draw_styled(c, label, face, &it.label, it.style, (x, base), fg)
        };
        c.restore_clip(clip);
        if !key.is_empty() {
            label.draw(
                c,
                LabelFont::new(font, SIZE, bold),
                ir.right() - kw - 10.0,
                base,
                &key,
                fg,
            );
        }
        if it.submenu.is_some() {
            let cx = ir.right() - 8.0;
            let cy = ir.y + ir.h / 2.0;
            for i in 0..4 {
                let i = i as f32;
                c.fill(Rect::new(cx + 1.5 - i, cy - i, 1.0, i * 2.0 + 1.0), fg);
            }
        }
    }
}

fn arrow_row(c: &mut Canvas, r: Rect, up: bool) {
    let cx = r.x + r.w / 2.0;
    let cy = r.y + r.h / 2.0;
    for i in 0..5 {
        let i = i as f32;
        let y = if up { cy - 2.0 + i } else { cy + 2.0 - i };
        c.fill(Rect::new(cx - i, y, 2.0 * i + 1.0, 1.0), color::BLACK);
    }
}

/// Draw a label in a style, the way the Format menu shows Bold, Italic and
/// Underline in their own style. Returns the width.
pub fn draw_styled(
    c: &mut Canvas,
    label: &mut Label,
    font: LabelFont,
    text: &str,
    style: ItemStyle,
    (x, base): (f32, f32),
    fg: u32,
) -> f32 {
    let font = LabelFont {
        bold: font.bold || style.bold,
        ..font
    };
    let w = if style.italic {
        label.draw(c, font.italic(), x, base, text, fg)
    } else if style.outline {
        for (dx, dy) in [(-0.7, 0.0), (0.7, 0.0), (0.0, -0.7), (0.0, 0.7)] {
            label.draw(c, font, x + dx, base + dy, text, fg);
        }
        label.draw(c, font, x, base, text, color::GRAY)
    } else {
        let w = label.draw(c, font, x, base, text, fg);
        if style.bold {
            label.draw(c, font, x + 0.7, base, text, fg);
        }
        w
    };
    if style.underline {
        c.hline(x, x + w, base + 2.0, fg);
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notch_of_the_wheel_is_three_rows_and_parts_of_one_add_up() {
        let mut rest = 0.0;
        assert_eq!(wheel_rows(&mut rest, WHEEL_NOTCH), 3);
        assert_eq!(wheel_rows(&mut rest, -2.0 * WHEEL_NOTCH), -6);
        // A trackpad's small movements.
        let rows: Vec<i32> = (0..4).map(|_| wheel_rows(&mut rest, 6.0)).collect();
        assert_eq!(rows, [0, 0, 1, 0]);
    }

    #[test]
    fn ordinary_actions_do_not_have_toggle_state() {
        assert!(!Item::new("Paste", 1).checkable);
        let bold = Item::new("Bold", 2).checked(false);
        assert!(bold.checkable);
        assert!(!bold.checked);
    }

    #[test]
    fn submenus_near_the_bottom_move_up_before_scrolling() {
        let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
        if fonts.family_names().is_empty() {
            return;
        }
        let mut cache = quill_layout::GlyphCache::new();
        let mut label = Label {
            fonts: &mut fonts,
            cache: &mut cache,
        };
        let bounds = Rect::new(0.0, 0.0, 800.0, 480.0);
        let parent = Rect::new(20.0, 444.0, 200.0, ITEM_HEIGHT);
        let menu = Menu {
            title: "Georgia".into(),
            items: ["Normal", "Bold", "Italic", "Bold Italic"]
                .into_iter()
                .enumerate()
                .map(|(i, name)| Item::new(name, i as u32).font("Georgia"))
                .collect(),
        };
        let open = place_side(&mut label, &menu, parent, bounds);
        assert_eq!(open.visible_rows, menu.items.len());
        assert!(open.rect.y < parent.y);
        assert!(open.rect.bottom() <= bounds.bottom());
        let text_width = label.width("Georgia", SIZE, false, "Bold Italic");
        assert!(open.rect.w >= text_width + 40.0);
        for i in 0..menu.items.len() {
            assert!(item_rect(&menu, &open, i).is_some());
        }

        let (tall, _) = tall_menu(100);
        let open = place_side(&mut label, &tall, parent, bounds);
        assert!(open.visible_rows < tall.items.len());
        assert!(open.visible_rows > menu.items.len());
        assert!(open.rect.y >= bounds.y);
        assert!(open.rect.bottom() <= bounds.bottom());
    }

    #[test]
    fn the_arrows_and_typing_keep_the_lit_item_in_view() {
        let (mut menu, mut open) = tall_menu(40);
        menu.items[3] = Item::separator();
        menu.items[5] = menu.items[5].clone().enabled(false);
        step(&menu, &mut open, true);
        assert_eq!(open.hot, Some(0));
        for _ in 0..4 {
            step(&menu, &mut open, true);
        }
        // Over the separator and the dimmed item.
        assert_eq!(open.hot, Some(6));
        for i in 7..40 {
            step(&menu, &mut open, true);
            assert_eq!(open.hot, Some(i));
            assert!(item_rect(&menu, &open, i).is_some(), "item {i}");
        }
        step(&menu, &mut open, true);
        assert_eq!(open.hot, Some(39));
        for i in (7..39).rev() {
            step(&menu, &mut open, false);
            assert_eq!(open.hot, Some(i));
            assert!(item_rect(&menu, &open, i).is_some(), "item {i}");
        }
        assert!(jump(&menu, &mut open, "FONT 2"));
        assert_eq!(open.hot, Some(2));
        assert!(item_rect(&menu, &open, 2).is_some());
        assert!(jump(&menu, &mut open, "font 39"));
        assert!(item_rect(&menu, &open, 39).is_some());
        assert!(!jump(&menu, &mut open, "palatino"));
        assert_eq!(open.hot, Some(39));
    }

    #[test]
    fn the_first_arrow_starts_at_the_checked_item() {
        let (mut menu, mut open) = tall_menu(30);
        menu.items[20] = menu.items[20].clone().checked(true);
        step(&menu, &mut open, true);
        assert_eq!(open.hot, Some(20));
        assert!(item_rect(&menu, &open, 20).is_some());
    }

    fn tall_menu(count: usize) -> (Menu, OpenMenu) {
        let menu = Menu {
            title: "Font".into(),
            items: (0..count)
                .map(|i| Item::new(format!("Font {i}"), i as u32))
                .collect(),
        };
        let open = OpenMenu {
            rect: Rect::new(0.0, 0.0, 180.0, 164.0),
            visible_rows: 10,
            ..Default::default()
        };
        (menu, open)
    }

    #[test]
    fn wheel_scrolls_a_tall_menu_and_clamps_at_both_ends() {
        let (menu, mut open) = tall_menu(100);
        assert!(scroll_by(&menu, &mut open, 3));
        assert_eq!(open.scroll, 3);
        assert!(scroll_by(&menu, &mut open, i32::MAX));
        assert_eq!(open.scroll, 91);
        assert!(!scroll_by(&menu, &mut open, 1));
        assert!(scroll_by(&menu, &mut open, i32::MIN));
        assert_eq!(open.scroll, 0);
    }

    #[test]
    fn short_menus_do_not_scroll() {
        let (menu, mut open) = tall_menu(6);
        assert!(!scroll_by(&menu, &mut open, 3));
        assert_eq!(open.scroll, 0);
    }

    #[test]
    fn font_preview_is_opt_in_per_item() {
        let plain = Item::new("Plain", 1);
        let preview = Item::new("Georgia", 2).font("Georgia");
        assert_eq!(plain.font, None);
        assert_eq!(preview.font.as_deref(), Some("Georgia"));
    }

    #[test]
    fn a_menu_is_as_wide_as_its_names_in_their_own_fonts() {
        let folder =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/fonts/dejavu");
        let catalog = quill_layout::Catalog::default().with_folders(&[folder], 1);
        let mut fonts = quill_layout::Fonts::new(catalog);
        let mut cache = quill_layout::GlyphCache::new();
        let mut label = Label {
            fonts: &mut fonts,
            cache: &mut cache,
        };
        let item = Item::new("DejaVu Sans, a wide one", 1).font("DejaVu Sans");
        let menu = Menu {
            title: "Font".into(),
            items: vec![item],
        };
        let text = label.width("DejaVu Sans", SIZE, false, &menu.items[0].label);
        let anchor = Rect::new(10.0, 0.0, 40.0, 20.0);
        let bounds = Rect::new(0.0, 0.0, 800.0, 600.0);
        let open = place(&mut label, &menu, anchor, bounds, true);
        // Drawing leaves 16 points before the name and 20 after it.
        assert!(open.rect.w >= text + 36.0);
    }

    #[test]
    fn font_preview_ink_stays_in_its_row_and_clear_of_the_arrow() {
        let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
        if fonts.family_names().is_empty() {
            return;
        }
        let mut cache = quill_layout::GlyphCache::new();
        let mut label = Label {
            fonts: &mut fonts,
            cache: &mut cache,
        };
        let open = OpenMenu {
            rect: Rect::new(20.0, 20.0, 100.0, 20.0),
            visible_rows: 1,
            ..Default::default()
        };
        for font in ["Georgia", "Bodoni Ornaments"] {
            let mut menu = Menu {
                title: "Font".into(),
                items: vec![
                    Item::new("Wide preview text repeated", 1)
                        .font(font)
                        .submenu(Menu::default()),
                ],
            };
            let mut preview = vec![color::WHITE; 240 * 80];
            draw_menu(
                &mut Canvas::new(&mut preview, 240, 80, 1.0),
                &mut label,
                &menu,
                &open,
            );
            menu.items[0].label.clear();
            let mut blank = vec![color::WHITE; 240 * 80];
            draw_menu(
                &mut Canvas::new(&mut blank, 240, 80, 1.0),
                &mut label,
                &menu,
                &open,
            );
            assert_ne!(preview, blank, "the preview must be drawn");
            for y in 0..80 {
                for x in 0..240 {
                    if !(36..100).contains(&x) || !(22..38).contains(&y) {
                        assert_eq!(preview[y * 240 + x], blank[y * 240 + x], "{font}: {x},{y}");
                    }
                }
            }
        }
    }
}
