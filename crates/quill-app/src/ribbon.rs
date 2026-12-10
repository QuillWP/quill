//! The ribbon: a strip of tabs over a panel of grouped buttons.
//!
//! Square and flat, in the look of Quill's other bars. A tab's groups come
//! from `ribbon_tabs`; this file lays them out, draws them and finds what is
//! under a point. Layout needs the width of text, so it is built while
//! drawing and kept for the clicks and tooltips that follow.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::bars::{self, FormattingToolbarState, Hit, ParagraphToolbarState};
use crate::canvas::{Canvas, Label, LabelFont, Rect};
use crate::commands::Cmd;
use crate::icon::{self, Image};
use crate::ribbon_icons;
use crate::ribbon_tabs;

const FONT: &str = quill_layout::fonts::UI_FONT;
const INK: u32 = icon::INK;
// Captions of buttons that cannot be used now. Lighter than before, near
// how faint their icons are drawn (`Canvas::faded`), so the two read as one
// disabled look.
const DIM: u32 = 0xB3B7BE;
const ACCENT: u32 = 0x2F6FD0;
const STRIP: u32 = 0xE4E7EB;
pub(crate) const TEXT_SCALE: f32 = 0.9;
const TAB_TEXT: f32 = 12.0 * TEXT_SCALE;
const GROUP_TEXT: f32 = 11.0 * TEXT_SCALE;

/// The tab strip's height.
pub const TAB_H: f32 = 28.0;
/// The panel under it: a gap, three rows of buttons and the group names.
pub const PANEL_H: f32 = 94.0;
const ROW: f32 = 24.0;
const ROWS_TOP: f32 = TAB_H + 4.0;
const GROUP_PAD: f32 = 8.0;
const COL_GAP: f32 = 2.0;
const ICON_BTN: f32 = 26.0;
const LARGE_MIN: f32 = 48.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    Home,
    Insert,
    Layout,
    Review,
    Cite,
    View,
    /// Shown only while a picture is selected.
    Picture,
}

impl Tab {
    const MAIN: [Tab; 6] = [
        Tab::Home,
        Tab::Insert,
        Tab::View,
        Tab::Layout,
        Tab::Review,
        Tab::Cite,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Tab::Home => "Home",
            Tab::Insert => "Insert",
            Tab::Layout => "Layout",
            Tab::Review => "Review",
            Tab::Cite => "Citations",
            Tab::View => "View",
            Tab::Picture => "Picture",
        }
    }
}

/// What a button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Cmd(Cmd),
    /// One of the formatting or paragraph toolbar's controls, with its
    /// pop-up or on/off look.
    Bar(Hit),
}

#[derive(Clone, Copy, Debug)]
pub struct Btn {
    pub icon: &'static str,
    pub label: &'static str,
    pub what: What,
}

/// One row of a stacked column.
#[derive(Clone, Copy, Debug)]
pub enum Cell {
    /// A button with its icon and caption.
    Btn(Btn),
    /// Icon-only buttons side by side; the caption is the tooltip.
    Icons(&'static [Btn]),
    /// Buttons side by side with their captions, for commands whose icon
    /// alone is hard to read. A narrow window drops the captions first.
    Labeled(&'static [Btn]),
    /// Fields and pop-ups of the formatting toolbar, with their widths.
    Fields(&'static [(Hit, f32)]),
}

#[derive(Clone, Copy, Debug)]
pub enum Col {
    /// One button as tall as the panel, icon over caption.
    Large(Btn),
    /// Up to three rows of cells.
    Stack(&'static [Cell]),
}

#[derive(Clone, Copy, Debug)]
pub struct Group {
    pub name: &'static str,
    pub cols: &'static [Col],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Cmd(Cmd),
    Bar(Hit),
    /// The arrow that folds the panel away.
    Fold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Large,
    Small,
    Icon,
    Field,
}

#[derive(Clone, Copy, Debug)]
pub struct Placed {
    pub rect: Rect,
    pub shape: Shape,
    pub icon: &'static str,
    pub text: &'static str,
    pub target: Target,
}

#[derive(Clone, Debug, Default)]
pub struct Layout {
    /// Where the ribbon starts down the window.
    pub top: f32,
    /// Small buttons show their icon only, to fit a narrow window.
    pub compact: bool,
    /// Rows of captioned buttons (`Cell::Labeled`) show their icons only.
    /// The first thing a narrow window gives up.
    pub plain: bool,
    pub tabs: Vec<(Tab, Rect)>,
    pub items: Vec<Placed>,
    pub dividers: Vec<f32>,
    pub names: Vec<(&'static str, Rect)>,
}

/// The ribbon's own state in a window.
pub struct State {
    pub tab: Tab,
    pub folded: bool,
    layout: RefCell<Layout>,
}

impl Default for State {
    fn default() -> Self {
        State {
            tab: Tab::Home,
            folded: false,
            layout: RefCell::new(Layout::default()),
        }
    }
}

impl State {
    /// The ribbon's height, tabs included.
    pub fn height(&self) -> f32 {
        if self.folded { TAB_H } else { TAB_H + PANEL_H }
    }

    /// The tab to show: the picture tab goes when there is no picture.
    pub fn shown_tab(&self, picture: bool) -> Tab {
        if self.tab == Tab::Picture && !picture {
            Tab::Home
        } else {
            self.tab
        }
    }

    pub fn set_layout(&self, layout: Layout) {
        *self.layout.borrow_mut() = layout;
    }

    pub fn tab_at(&self, x: f32, y: f32) -> Option<Tab> {
        let layout = self.layout.borrow();
        layout
            .tabs
            .iter()
            .find(|(_, r)| r.contains(x, y))
            .map(|t| t.0)
    }

    pub fn item_at(&self, x: f32, y: f32) -> Option<Placed> {
        let layout = self.layout.borrow();
        layout.item_at(x, y).map(|i| layout.items[i])
    }

    /// The index of the item under a point, to tell when it changes.
    pub fn index_at(&self, x: f32, y: f32) -> Option<usize> {
        self.layout.borrow().item_at(x, y)
    }

    pub fn item_rect(&self, hit: Hit) -> Option<Rect> {
        let layout = self.layout.borrow();
        layout
            .items
            .iter()
            .find(|i| i.target == Target::Bar(hit))
            .map(|i| i.rect)
    }

    /// A button's tooltip: the command's name with its shortcut, the same
    /// words the classic toolbars show.
    pub fn tip(&self, index: usize) -> Option<String> {
        let layout = self.layout.borrow();
        let item = layout.items.get(index)?;
        Some(match item.target {
            Target::Fold => "Show or hide the ribbon".to_owned(),
            // Captions are short; the tip names the command in full.
            Target::Cmd(cmd) => crate::commands::tip(crate::commands::tip_name(cmd), Some(cmd)),
            Target::Bar(hit) => bars::tip(hit).unwrap_or_else(|| item.text.to_owned()),
        })
    }
}

impl Layout {
    fn shift(&mut self, top: f32) {
        self.top = top;
        for (_, r) in &mut self.tabs {
            r.y += top;
        }
        for item in &mut self.items {
            item.rect.y += top;
        }
        for (_, r) in &mut self.names {
            r.y += top;
        }
    }

    fn item_at(&self, x: f32, y: f32) -> Option<usize> {
        self.items.iter().position(|i| i.rect.contains(x, y))
    }
}

/// Where the fold arrow goes, left of `edge` (the zoom box).
pub fn fold_rect(edge: f32) -> Rect {
    Rect::new(edge - 30.0, 3.0, 24.0, TAB_H - 6.0)
}

/// Lay out `tab`'s groups and the tab strip, the ribbon starting `top`
/// points down the window. `measure` gives the width of text at a size;
/// `edge` is where the strip's right-hand controls start. When the groups
/// would run past `width`, small buttons give up their captions.
pub fn build(
    top: f32,
    state: (Tab, bool, bool),
    (width, edge): (f32, f32),
    measure: &mut dyn FnMut(f32, &str) -> f32,
) -> Layout {
    let fits = |l: &Layout| l.dividers.last().is_none_or(|&end| end <= width);
    let full = build_once(top, state, edge, 0, measure);
    if fits(&full) {
        return full;
    }
    let plain = build_once(top, state, edge, 1, measure);
    if fits(&plain) {
        return plain;
    }
    build_once(top, state, edge, 2, measure)
}

fn build_once(
    top: f32,
    (tab, picture, folded): (Tab, bool, bool),
    edge: f32,
    level: u8,
    measure: &mut dyn FnMut(f32, &str) -> f32,
) -> Layout {
    let mut out = Layout {
        plain: level >= 1,
        compact: level >= 2,
        ..Layout::default()
    };
    let mut x = 8.0;
    let shown = Tab::MAIN
        .iter()
        .copied()
        .chain(picture.then_some(Tab::Picture));
    for t in shown {
        let w = measure(TAB_TEXT, t.name()) + 26.0;
        out.tabs.push((t, Rect::new(x, 0.0, w, TAB_H)));
        x += w;
    }
    out.items.push(Placed {
        rect: fold_rect(edge),
        shape: Shape::Icon,
        icon: if folded { "expand" } else { "collapse" },
        text: "",
        target: Target::Fold,
    });
    if !folded {
        let mut x = 4.0;
        for group in ribbon_tabs::groups(tab) {
            x = place_group(&mut out, group, x, measure);
        }
    }
    out.shift(top);
    out
}

fn place_group(
    out: &mut Layout,
    group: &Group,
    start: f32,
    measure: &mut dyn FnMut(f32, &str) -> f32,
) -> f32 {
    let mut x = start + GROUP_PAD;
    for col in group.cols {
        x += place_col(out, col, x, measure) + COL_GAP;
    }
    x += GROUP_PAD - COL_GAP;
    let name_w = measure(GROUP_TEXT, group.name);
    let (left, right) = (start + GROUP_PAD, x - GROUP_PAD);
    let name_x = left + ((right - left) - name_w).max(0.0) / 2.0;
    out.names.push((
        group.name,
        Rect::new(name_x, TAB_H + PANEL_H - 16.0, name_w, 14.0),
    ));
    out.dividers.push(x);
    x
}

/// Lay out one column at `x`; returns its width.
fn place_col(
    out: &mut Layout,
    col: &Col,
    x: f32,
    measure: &mut dyn FnMut(f32, &str) -> f32,
) -> f32 {
    match col {
        Col::Large(btn) => {
            let (first, second) = caption_lines(btn.label);
            let text = measure(TAB_TEXT, first).max(second.map_or(0.0, |s| measure(TAB_TEXT, s)));
            let w = (text + 14.0).max(LARGE_MIN);
            out.items.push(placed(
                Rect::new(x, ROWS_TOP, w, 3.0 * ROW),
                Shape::Large,
                btn,
            ));
            w
        }
        Col::Stack(cells) => {
            let (compact, plain) = (out.compact, out.plain);
            let width = cells
                .iter()
                .map(|c| cell_width(c, (compact, plain), measure))
                .fold(0.0, f32::max);
            for (row, cell) in cells.iter().take(3).enumerate() {
                place_cell(out, cell, (x, ROWS_TOP + row as f32 * ROW), width, measure);
            }
            width
        }
    }
}

fn placed(rect: Rect, shape: Shape, btn: &Btn) -> Placed {
    Placed {
        rect,
        shape,
        icon: btn.icon,
        text: btn.label,
        target: match btn.what {
            What::Cmd(c) => Target::Cmd(c),
            What::Bar(h) => Target::Bar(h),
        },
    }
}

fn cell_width(
    cell: &Cell,
    (compact, plain): (bool, bool),
    measure: &mut dyn FnMut(f32, &str) -> f32,
) -> f32 {
    match cell {
        Cell::Labeled(list) if plain => list.len() as f32 * ICON_BTN,
        Cell::Labeled(list) => list.iter().map(|b| labeled_width(b, measure)).sum(),
        Cell::Btn(_) if compact => ICON_BTN,
        Cell::Btn(b) => 6.0 + 16.0 + 6.0 + measure(TAB_TEXT, b.label) + 10.0,
        Cell::Icons(list) => list.len() as f32 * ICON_BTN,
        Cell::Fields(list) => list.iter().map(|f| f.1 + 4.0).sum::<f32>() - 4.0,
    }
}

/// A captioned button in a `Cell::Labeled` row: icon, caption, a little air.
fn labeled_width(b: &Btn, measure: &mut dyn FnMut(f32, &str) -> f32) -> f32 {
    28.0 + measure(TAB_TEXT, b.label) + 8.0
}

fn place_cell(
    out: &mut Layout,
    cell: &Cell,
    (x, y): (f32, f32),
    width: f32,
    measure: &mut dyn FnMut(f32, &str) -> f32,
) {
    match cell {
        Cell::Labeled(list) => {
            let mut bx = x;
            for b in *list {
                let (w, shape) = if out.plain {
                    (ICON_BTN, Shape::Icon)
                } else {
                    (labeled_width(b, measure), Shape::Small)
                };
                out.items.push(placed(Rect::new(bx, y, w, ROW), shape, b));
                bx += w;
            }
        }
        Cell::Btn(b) => {
            let shape = if out.compact {
                Shape::Icon
            } else {
                Shape::Small
            };
            out.items
                .push(placed(Rect::new(x, y, width, ROW), shape, b));
        }
        Cell::Icons(list) => {
            for (i, b) in list.iter().enumerate() {
                let r = Rect::new(x + i as f32 * ICON_BTN, y, ICON_BTN, ROW);
                out.items.push(placed(r, Shape::Icon, b));
            }
        }
        Cell::Fields(list) => {
            let mut fx = x;
            for &(hit, w) in *list {
                out.items.push(Placed {
                    rect: Rect::new(fx, y + 1.0, w, ROW - 2.0),
                    shape: Shape::Field,
                    icon: "",
                    text: "",
                    target: Target::Bar(hit),
                });
                fx += w + 4.0;
            }
        }
    }
}

/// A caption as one or two lines: a long one breaks at its first space.
fn caption_lines(label: &str) -> (&str, Option<&str>) {
    match label.split_once(' ') {
        Some((a, b)) if label.chars().count() > 7 => (a, Some(b)),
        _ => (label, None),
    }
}

// ----- Drawing -----

/// What the buttons need to know to look right.
pub struct Look<'a> {
    pub formatting: &'a FormattingToolbarState<'a>,
    pub paragraph: &'a ParagraphToolbarState<'a>,
    pub enabled: &'a dyn Fn(Cmd) -> bool,
    pub pointer: (f32, f32),
    /// Whether a command's setting is on, for the ones that toggle.
    pub on: &'a dyn Fn(Cmd) -> bool,
}

type IconKey = (&'static str, u32, u32, u32);

thread_local! {
    static ICONS: RefCell<HashMap<IconKey, Image<'static>>> = RefCell::new(HashMap::new());
}

/// Draws the icon `name` `size` points square with its corner at (`x`, `y`).
fn draw_icon(
    c: &mut Canvas,
    label: &mut Label,
    name: &'static str,
    size: f32,
    at: (f32, f32),
    on: bool,
) {
    if draw_letters(c, label, name, size, at, on) {
        return;
    }
    let Some(spec) = ribbon_icons::spec(name) else {
        return;
    };
    let face = bars::background();
    let key = (name, size as u32, c.scale.to_bits(), face);
    let alpha = if on { 255 } else { c.faded() };
    ICONS.with(|cache| {
        let mut cache = cache.borrow_mut();
        let im = cache
            .entry(key)
            .or_insert_with(|| icon::render(spec, 24, 24, c.scale * size / 24.0, face));
        icon::paint(c, label, im, at.0, at.1, alpha, face);
    });
}

/// The character-format buttons drawn as the letters they apply, the way
/// Mac word processors show them (a bold B, an italic I, an underlined U),
/// in place of Tabler's thin outlines. False for any other icon.
fn draw_letters(
    c: &mut Canvas,
    label: &mut Label,
    name: &str,
    size: f32,
    (x, y): (f32, f32),
    on: bool,
) -> bool {
    let color = if on { INK } else { DIM };
    let base = y + size * 0.82;
    let font = |size: f32, bold: bool| LabelFont::new(FONT, size, bold);
    // Centers `s` in the icon square and returns where it starts and ends.
    let mut put = |c: &mut Canvas, f: LabelFont, s: &str, dx: f32, dy: f32| {
        let w = label.width(FONT, f.size, f.bold, s);
        let left = x + (size - w) / 2.0 + dx;
        label.draw(c, f, left, base + dy, s, color);
        (left, left + w)
    };
    let big = size * 0.95;
    match name {
        "bold" => {
            put(c, font(big, true), "B", 0.0, 0.0);
        }
        "italic" => {
            put(c, font(big, false).italic(), "I", 0.0, 0.0);
        }
        "underline" => {
            let (l, r) = put(c, font(big, false), "U", 0.0, 0.0);
            c.fill(Rect::new(l, base + 2.0, r - l, 1.0), color);
        }
        "strikethrough" => {
            let (l, r) = put(c, font(big, false), "ab", 0.0, 0.0);
            c.fill(
                Rect::new(l - 1.0, base - size * 0.28, r - l + 2.0, 1.0),
                color,
            );
        }
        "subscript" => {
            let (_, r) = put(c, font(big, false), "x", -size * 0.12, 0.0);
            label.draw(
                c,
                font(size * 0.58, false),
                r + 0.5,
                base + size * 0.2,
                "2",
                color,
            );
        }
        "superscript" => {
            let (_, r) = put(c, font(big, false), "x", -size * 0.12, 0.0);
            label.draw(
                c,
                font(size * 0.58, false),
                r + 0.5,
                base - size * 0.34,
                "2",
                color,
            );
        }
        _ => return false,
    }
    true
}

fn text(
    c: &mut Canvas,
    label: &mut Label,
    size: f32,
    x: f32,
    base: f32,
    s: &str,
    color: u32,
) -> f32 {
    label.draw(c, LabelFont::new(FONT, size, false), x, base, s, color)
}

pub fn draw(
    c: &mut Canvas,
    label: &mut Label,
    layout: &Layout,
    view: (Tab, bool, f32),
    look: &Look,
) {
    let (tab, folded, width) = view;
    let top = layout.top;
    draw_strip(c, label, layout, tab, width);
    if folded {
        return;
    }
    let panel = top + TAB_H;
    c.fill(Rect::new(0.0, panel, width, PANEL_H), bars::background());
    for &x in &layout.dividers {
        c.vline(x, panel + 8.0, panel + PANEL_H - 6.0, bars::line_color());
    }
    for &(name, r) in &layout.names {
        text(c, label, GROUP_TEXT, r.x, r.y + 11.0, name, 0x7B8492);
    }
    for item in &layout.items {
        draw_item(c, label, item, look);
    }
    c.hline(0.0, width, panel + PANEL_H - c.hair(), bars::line_color());
}

fn draw_strip(c: &mut Canvas, label: &mut Label, layout: &Layout, tab: Tab, width: f32) {
    let top = layout.top;
    c.fill(Rect::new(0.0, top, width, TAB_H), STRIP);
    c.hline(0.0, width, top + TAB_H - c.hair(), bars::line_color());
    for &(t, r) in &layout.tabs {
        let current = t == tab;
        if current {
            c.fill(r, bars::background());
            c.fill(Rect::new(r.x, top, r.w, 2.0), ACCENT);
            c.vline(r.x, top + 2.0, top + TAB_H, bars::line_color());
            c.vline(
                r.right() - c.hair(),
                top + 2.0,
                top + TAB_H,
                bars::line_color(),
            );
            c.fill(
                Rect::new(r.x + c.hair(), top + TAB_H - 2.0, r.w - 2.0 * c.hair(), 2.0),
                bars::background(),
            );
        }
        let color = match (current, t) {
            (_, Tab::Picture) => ACCENT,
            (true, _) => 0x1B1F24,
            _ => 0x4A5260,
        };
        text(
            c,
            label,
            TAB_TEXT,
            r.x + 13.0,
            top + TAB_H / 2.0 + 4.0,
            t.name(),
            color,
        );
    }
}

fn draw_item(c: &mut Canvas, label: &mut Label, item: &Placed, look: &Look) {
    let hot = item.rect.contains(look.pointer.0, look.pointer.1);
    if item.shape == Shape::Field {
        draw_field(c, label, item, look, hot);
        return;
    }
    let live = match item.target {
        Target::Cmd(cmd) => (look.enabled)(cmd),
        _ => true,
    };
    let on = match item.target {
        Target::Cmd(cmd) => (look.on)(cmd),
        Target::Bar(hit) => bar_on(hit, look),
        Target::Fold => false,
    };
    if on {
        c.fill(item.rect, bars::pressed_color());
        c.frame(item.rect, 0xA9C6EA);
    } else if hot && live {
        c.fill(item.rect, bars::hover_color());
    }
    let color = if live { INK } else { DIM };
    let r = item.rect;
    match item.shape {
        Shape::Large => draw_large(c, label, item, color, live),
        Shape::Small => {
            draw_icon(c, label, item.icon, 16.0, (r.x + 6.0, r.y + 4.0), live);
            text(c, label, TAB_TEXT, r.x + 28.0, r.y + 16.0, item.text, color);
        }
        _ => draw_icon(
            c,
            label,
            item.icon,
            16.0,
            (r.x + (r.w - 16.0) / 2.0, r.y + 4.0),
            live,
        ),
    }
}

fn draw_large(c: &mut Canvas, label: &mut Label, item: &Placed, color: u32, live: bool) {
    let r = item.rect;
    draw_icon(
        c,
        label,
        item.icon,
        24.0,
        (r.x + (r.w - 24.0) / 2.0, r.y + 6.0),
        live,
    );
    let (first, second) = caption_lines(item.text);
    for (i, line) in [Some(first), second].into_iter().flatten().enumerate() {
        let w = label.width(FONT, TAB_TEXT, false, line);
        text(
            c,
            label,
            TAB_TEXT,
            r.x + (r.w - w) / 2.0,
            r.y + 44.0 + 13.0 * i as f32,
            line,
            color,
        );
    }
}

fn draw_field(c: &mut Canvas, label: &mut Label, item: &Placed, look: &Look, hot: bool) {
    let Target::Bar(hit) = item.target else {
        return;
    };
    let clip = c.set_clip(item.rect);
    if !bars::draw_formatting_control(c, label, item.rect, hit, look.formatting, hot, TEXT_SCALE) {
        bars::draw_paragraph_control(c, label, item.rect, hit, look.paragraph, hot, TEXT_SCALE);
    }
    c.restore_clip(clip);
}

fn bar_on(hit: Hit, look: &Look) -> bool {
    if let Some((_, on)) = bars::character_button(hit, look.formatting.chp) {
        return on;
    }
    bars::paragraph_button(hit, look.paragraph).is_some_and(|(_, on)| on)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Six points a letter, whatever the size.
    fn six(_: f32, s: &str) -> f32 {
        6.0 * s.chars().count() as f32
    }

    fn all_tabs() -> [Tab; 7] {
        [
            Tab::Home,
            Tab::Insert,
            Tab::Layout,
            Tab::Review,
            Tab::Cite,
            Tab::View,
            Tab::Picture,
        ]
    }

    fn built(tab: Tab) -> Layout {
        build(0.0, (tab, true, false), (1400.0, 900.0), &mut six)
    }

    #[test]
    fn a_command_button_tip_has_its_name_and_shortcut() {
        let state = State::default();
        state.set_layout(built(Tab::Home));
        let index = |cmd| {
            let layout = state.layout.borrow();
            layout
                .items
                .iter()
                .position(|i| i.target == Target::Cmd(cmd))
                .unwrap()
        };
        let tip = state.tip(index(Cmd::Copy)).unwrap();
        assert!(tip.starts_with("Copy (") && tip.ends_with(')'), "{tip}");
    }

    #[test]
    fn every_icon_a_tab_names_exists() {
        for tab in all_tabs() {
            for item in &built(tab).items {
                if item.shape != Shape::Field {
                    assert!(
                        ribbon_icons::spec(item.icon).is_some(),
                        "{tab:?}: no icon {:?} for {:?}",
                        item.icon,
                        item.text
                    );
                }
            }
        }
    }

    #[test]
    fn items_stay_inside_the_panel_and_do_not_overlap() {
        for tab in all_tabs() {
            let layout = built(tab);
            let panel: Vec<_> = layout
                .items
                .iter()
                .filter(|i| i.target != Target::Fold)
                .collect();
            for (n, a) in panel.iter().enumerate() {
                let r = a.rect;
                assert!(
                    r.y >= TAB_H && r.bottom() <= TAB_H + PANEL_H - 16.0,
                    "{tab:?} {:?}",
                    a.text
                );
                for b in &panel[n + 1..] {
                    let o = b.rect;
                    let apart = r.right() <= o.x
                        || o.right() <= r.x
                        || r.bottom() <= o.y
                        || o.bottom() <= r.y;
                    assert!(apart, "{tab:?}: {:?} overlaps {:?}", a.text, b.text);
                }
            }
        }
    }

    #[test]
    fn home_fits_a_normal_window() {
        let end = |l: &Layout| l.dividers.last().copied().unwrap_or(0.0);
        // With the captions on the Font and Paragraph rows it needs a wide
        // window; without them it still fits a modest one.
        let wide = build(0.0, (Tab::Home, true, false), (1700.0, 900.0), &mut six);
        assert!(!wide.plain && end(&wide) <= 1700.0, "{}", end(&wide));
        let narrow = built(Tab::Home);
        assert!(
            end(&narrow) < 1400.0,
            "Home is {} points wide",
            end(&narrow)
        );
    }

    #[test]
    fn a_folded_ribbon_keeps_the_tabs_and_the_fold_arrow_only() {
        let layout = build(0.0, (Tab::Home, false, true), (1400.0, 900.0), &mut six);
        assert_eq!(layout.tabs.len(), 6);
        assert_eq!(layout.items.len(), 1);
        assert_eq!(layout.items[0].target, Target::Fold);
        assert!(layout.dividers.is_empty());
    }

    #[test]
    fn the_picture_tab_appears_only_with_a_picture() {
        assert_eq!(
            build(0.0, (Tab::Home, false, false), (1400.0, 900.0), &mut six)
                .tabs
                .len(),
            6
        );
        assert_eq!(
            build(0.0, (Tab::Home, true, false), (1400.0, 900.0), &mut six)
                .tabs
                .len(),
            7
        );
        let state = State {
            tab: Tab::Picture,
            ..State::default()
        };
        assert_eq!(state.shown_tab(false), Tab::Home);
        assert_eq!(state.shown_tab(true), Tab::Picture);
    }

    #[test]
    fn a_point_finds_its_button_and_its_tab() {
        let state = State::default();
        state.set_layout(built(Tab::Home));
        let paste = state.item_at(20.0, TAB_H + 20.0).expect("Paste");
        assert_eq!(paste.target, Target::Cmd(Cmd::Paste));
        assert_eq!(state.tab_at(20.0, 10.0), Some(Tab::Home));
        assert!(state.item_at(5.0, 5.0).is_none());
    }

    #[test]
    fn a_narrow_window_drops_the_small_captions_and_still_fits() {
        let state = (Tab::Home, false, false);
        let end = |l: &Layout| l.dividers.last().copied().unwrap_or(0.0);
        let wide = build(0.0, state, (3000.0, 900.0), &mut six);
        assert!(!wide.compact);
        // One point too narrow for the captions.
        let narrow = build(0.0, state, (end(&wide) - 1.0, 800.0), &mut six);
        assert!(narrow.plain);
        assert!(end(&narrow) < end(&wide));
        // The same buttons, in the same order.
        assert_eq!(wide.items.len(), narrow.items.len());
    }

    #[test]
    fn long_captions_break_once() {
        assert_eq!(caption_lines("Paste"), ("Paste", None));
        assert_eq!(caption_lines("Page setup"), ("Page", Some("setup")));
    }
}
