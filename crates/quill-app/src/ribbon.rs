//! The ribbon: a strip of tabs over a panel of grouped buttons.
//!
//! Square and flat, in the look of Quill's other bars. A tab's groups come
//! from `ribbon_tabs`; this file lays them out, draws them and finds what is
//! under a point. Layout needs the width of text, so it is built while
//! drawing and kept for the clicks and tooltips that follow.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::bars::{self, FormattingToolbarState, Hit, ParagraphToolbarState};
use crate::ribbon_icons;
use crate::ribbon_tabs;
use quill_base::canvas::{Canvas, Label, LabelFont, Rect};
use quill_base::commands::Cmd;
use quill_base::icon::{self, Image};

const FONT: &str = quill_layout::fonts::UI_FONT;
const INK: u32 = icon::INK;
// Captions of buttons that cannot be used now. Lighter than before, near
// how faint their icons are drawn (`Canvas::faded`), so the two read as one
// disabled look.
const DIM: u32 = 0xB3B7BE;
const ACCENT: u32 = 0x2F6FD0;
pub const STRIP: u32 = 0xE4E7EB;

/// The tab strip's height.
pub const TAB_H: f32 = 28.0;
/// The room above the tabs when a menu bar in the window is right over them.
pub const MENU_GAP: f32 = 6.0;
const ROWS_TOP: f32 = TAB_H + 4.0;
/// Where a stack's first row starts, so two rows centre against a large
/// button (`Sizes::large_h`).
const STACK_TOP: f32 = ROWS_TOP + 4.0;
const GROUP_PAD: f32 = 8.0;
const COL_GAP: f32 = 2.0;
const ICON_BTN: f32 = 26.0;
const SMALL_ICON: f32 = 16.0;
const LARGE_MIN: f32 = 52.0;
/// The width of the arrow beside a split button.
const SPLIT_W: f32 = 16.0;
/// The width of the arrow that scrolls a ribbon wider than its window.
const ARROW_W: f32 = 16.0;

/// The sizes Settings > View > Ribbon Size chooses between.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sizes {
    /// Text against the classic toolbars' 12 points.
    text_scale: f32,
    /// The panel under the tab strip: a gap, two rows of buttons and the
    /// group names.
    panel: f32,
    /// One row of small buttons.
    row: f32,
    large_icon: f32,
}

const NORMAL: Sizes = Sizes {
    text_scale: 10.0 / 12.0,
    panel: 78.0,
    row: 24.0,
    large_icon: 23.0,
};

/// Near Word's ribbon: 12-point captions and 30-point large icons.
const LARGE: Sizes = Sizes {
    text_scale: 1.0,
    panel: 88.0,
    row: 26.0,
    large_icon: 30.0,
};

impl Sizes {
    fn now() -> Sizes {
        match quill_base::settings::with(|s| s.ribbon_size) {
            quill_base::settings::RibbonSize::Normal => NORMAL,
            quill_base::settings::RibbonSize::Large => LARGE,
        }
    }

    fn tab_text(self) -> f32 {
        12.0 * self.text_scale
    }

    fn group_text(self) -> f32 {
        11.0 * self.text_scale
    }

    /// A large button stands a little taller than the two rows beside it,
    /// for its icon and a caption of two lines.
    fn large_h(self) -> f32 {
        2.0 * self.row + 8.0
    }

    /// A small button's caption baseline, from the button's top.
    fn small_base(self) -> f32 {
        self.row - 8.0
    }

    /// A large button's first caption baseline, from its top, and the
    /// step to the second line.
    fn caption(self) -> (f32, f32) {
        (self.large_icon + 16.0, 13.2 * self.text_scale)
    }
}

/// The panel's height under the tab strip, at the chosen Ribbon Size.
pub fn panel_height() -> f32 {
    Sizes::now().panel
}

/// The ribbon's text size against the classic toolbars', for controls
/// drawn on it.
pub(crate) fn text_scale() -> f32 {
    Sizes::now().text_scale
}

/// The least room round a tab's name, both sides together.
const MIN_TAB_PAD: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    Home,
    Insert,
    Layout,
    References,
    /// Shown only to those who use Zotero (`DocView::uses_zotero`).
    Zotero,
    Review,
    View,
    /// Shown only while the insertion point is in a table.
    Table,
}

impl Tab {
    /// The tabs always shown, left to right.
    const MAIN: [Tab; 6] = [
        Tab::Home,
        Tab::Insert,
        Tab::Layout,
        Tab::View,
        Tab::Review,
        Tab::References,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Tab::Home => "Home",
            Tab::Insert => "Insert",
            Tab::Layout => "Layout",
            Tab::References => "References",
            Tab::Zotero => "Zotero",
            Tab::Review => "Review",
            Tab::View => "View",
            Tab::Table => "Table",
        }
    }

    /// Whether the tab shows only for what is selected.
    pub fn is_contextual(self) -> bool {
        self == Tab::Table
    }
}

/// Which tabs show, and which is current.
#[derive(Clone, Copy, Debug)]
pub struct Tabs {
    pub current: Tab,
    /// The tab for what is selected, if any.
    pub context: Option<Tab>,
    pub zotero: bool,
    /// Only the strip of tabs shows.
    pub folded: bool,
}

impl Tabs {
    /// The tabs in the strip, left to right.
    fn shown(&self) -> Vec<Tab> {
        let mut out = Vec::with_capacity(Tab::MAIN.len() + 2);
        for tab in Tab::MAIN {
            out.push(tab);
            if tab == Tab::References && self.zotero {
                out.push(Tab::Zotero);
            }
        }
        out.extend(self.context);
        out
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
    pub what: What,
}

impl Btn {
    /// The caption, from the command's name table or the control's.
    pub fn label(&self) -> &'static str {
        match self.what {
            What::Cmd(cmd) => cmd.caption(),
            What::Bar(hit) => crate::bars::control(hit).0,
        }
    }
}

/// One row of a stacked column.
#[derive(Clone, Copy, Debug)]
pub enum Cell {
    /// A button with its icon and caption.
    Btn(Btn),
    /// Icon-only buttons side by side; the caption is the tooltip.
    Icons(&'static [Btn]),
    /// Fields and pop-ups of the formatting toolbar, with their widths.
    Fields(&'static [(Hit, f32)]),
}

#[derive(Clone, Copy, Debug)]
pub enum Col {
    /// One button as tall as the panel, icon over caption.
    Large(Btn),
    /// A large button with an arrow beside it that opens a menu.
    Split(Btn, Hit),
    /// Up to two rows of cells.
    Stack(&'static [Cell]),
}

#[derive(Clone, Copy, Debug)]
pub struct Group {
    pub name: &'static str,
    pub cols: &'static [Col],
}

impl Group {
    /// Whether this system has any of the group's commands. A group with
    /// none is left out, as its commands are of the menus.
    fn works_here(&self) -> bool {
        let btn = |b: &Btn| match b.what {
            What::Cmd(c) => c.is_it_available_for_this_os(),
            What::Bar(_) => true,
        };
        self.cols.iter().any(|col| match col {
            Col::Large(b) | Col::Split(b, _) => btn(b),
            Col::Stack(cells) => cells.iter().any(|cell| match cell {
                Cell::Btn(b) => btn(b),
                Cell::Icons(list) => list.iter().any(btn),
                Cell::Fields(_) => true,
            }),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Cmd(Cmd),
    Bar(Hit),
    /// The arrow that folds the panel away.
    Fold,
    /// The arrow at one end of a ribbon wider than its window: true scrolls
    /// to the right.
    Scroll(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Large,
    Small,
    Icon,
    Field,
    /// The arrow of a split button.
    Arrow,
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
    /// How far the groups are scrolled to the left, when they are wider
    /// than the window, and the most they can be.
    pub scroll: f32,
    pub max_scroll: f32,
    /// The comment at the insertion point is resolved, so Resolve reopens it.
    pub reopen: bool,
    /// Where the groups show, when scrolled: the arrows keep to the sides.
    pub clip: Option<Rect>,
    pub tabs: Vec<(Tab, Rect)>,
    /// The size of the tabs' names.
    pub tab_text: f32,
    pub items: Vec<Placed>,
    pub dividers: Vec<f32>,
    pub names: Vec<(&'static str, Rect)>,
}

/// The ribbon's own state in a window.
pub struct State {
    pub tab: Tab,
    pub folded: bool,
    scroll: std::cell::Cell<f32>,
    /// Where an arrow's click is taking the groups, which glide there.
    scroll_to: std::cell::Cell<Option<f32>>,
    layout: RefCell<Layout>,
}

impl Default for State {
    fn default() -> Self {
        State {
            tab: Tab::Home,
            folded: false,
            scroll: std::cell::Cell::new(0.0),
            scroll_to: std::cell::Cell::new(None),
            layout: RefCell::new(Layout::default()),
        }
    }
}

impl State {
    /// The ribbon's height, tabs included.
    pub fn height(&self) -> f32 {
        if self.folded {
            TAB_H
        } else {
            TAB_H + panel_height()
        }
    }

    /// The tab to show: a contextual tab (Table) goes when what it
    /// is for is no longer selected. `context` is the one shown now, if any.
    /// The Zotero tab goes with `zotero`, back to where it was turned on.
    pub fn shown_tab(&self, context: Option<Tab>, zotero: bool) -> Tab {
        if self.tab.is_contextual() && Some(self.tab) != context {
            Tab::Home
        } else if self.tab == Tab::Zotero && !zotero {
            Tab::References
        } else {
            self.tab
        }
    }

    pub fn set_layout(&self, layout: Layout) {
        self.scroll.set(layout.scroll);
        // A glide ends where the groups can no longer go: a wider window or a
        // folded ribbon moves its end, or takes it away.
        if let Some(to) = self.scroll_to.get() {
            let to = to.min(layout.max_scroll);
            let there = (to - layout.scroll).abs() < 1.0;
            self.scroll_to.set((!there).then_some(to));
        }
        *self.layout.borrow_mut() = layout;
    }

    /// How far the groups are scrolled, to build the next layout from.
    pub fn scroll(&self) -> f32 {
        self.scroll.get()
    }

    /// Show a different tab, from its first group.
    pub fn show_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.scroll.set(0.0);
        self.scroll_to.set(None);
    }

    /// Send the groups to the end the arrow points at. They glide there
    /// (see `glide`).
    pub fn scroll_page(&self, right: bool) {
        let to = if right {
            self.layout.borrow().max_scroll
        } else {
            0.0
        };
        self.scroll_to.set(Some(to));
    }

    /// Move the groups with a finger dragging them. Drawing keeps them
    /// within range.
    #[cfg(target_os = "wasi")]
    pub fn scroll_by(&self, dx: f32) {
        self.scroll_to.set(None);
        self.scroll.set(self.scroll.get() + dx);
    }

    /// Whether the groups are still gliding to where an arrow sent them.
    pub fn gliding(&self) -> bool {
        self.scroll_to.get().is_some()
    }

    /// One frame of the glide: a third of the way there, snapping when
    /// close. True if the groups moved, so the ribbon needs drawing.
    pub fn glide(&self) -> bool {
        let Some(to) = self.scroll_to.get() else {
            return false;
        };
        let from = self.scroll.get();
        let step = (to - from) * 0.3;
        if step.abs() < 1.0 {
            self.scroll.set(to);
            self.scroll_to.set(None);
        } else {
            self.scroll.set(from + step);
        }
        true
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

    /// The top left of the item at `index`, for placing its tooltip.
    pub fn item_corner(&self, index: usize) -> Option<(f32, f32)> {
        let layout = self.layout.borrow();
        layout.items.get(index).map(|i| (i.rect.x, i.rect.y))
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
            Target::Scroll(true) => "Scroll ribbon right".to_owned(),
            Target::Scroll(false) => "Scroll ribbon left".to_owned(),
            Target::Cmd(Cmd::ResolveAnnotation) if layout.reopen => {
                quill_base::commands::tip("Reopen Comment", Some(Cmd::ResolveAnnotation))
            }
            // Captions are short; the tip names the command in full.
            Target::Cmd(cmd) => quill_base::commands::tip(cmd.full_name(), Some(cmd)),
            Target::Bar(hit) => bars::tip(hit).unwrap_or_else(|| item.text.to_owned()),
        })
    }
}

impl Layout {
    /// Say Reopen on the Resolve button, when the comment is resolved.
    pub fn show_reopen(&mut self, reopen: bool) {
        self.reopen = reopen;
        if !reopen {
            return;
        }
        for item in &mut self.items {
            if item.target == Target::Cmd(Cmd::ResolveAnnotation) {
                item.text = "Reopen";
            }
        }
    }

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
        if let Some(r) = &mut self.clip {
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

/// Lay out the current tab's groups and the tab strip, the ribbon starting `top`
/// points down the window. `measure` gives the width of text at a size;
/// `edge` is where the strip's right-hand controls start. Groups wider than
/// `width` scroll, with an arrow at each end that has more to show.
/// `scroll` is how far the groups are scrolled, kept within range.
pub fn build_scrolled(
    top: f32,
    tabs: Tabs,
    (width, edge): (f32, f32),
    scroll: f32,
    measure: &mut dyn FnMut(f32, &str) -> f32,
) -> Layout {
    let mut out = Layout::default();
    place_tabs(&mut out, &tabs.shown(), edge, measure);
    out.items.push(Placed {
        rect: fold_rect(edge),
        shape: Shape::Icon,
        icon: if tabs.folded { "expand" } else { "collapse" },
        text: "",
        target: Target::Fold,
    });
    let first = out.items.len();
    let mut end = 4.0;
    if !tabs.folded {
        // In a narrow window the groups give up their small buttons'
        // captions one at a time from the right, as Word's do, until they
        // fit; only then do they scroll.
        let groups: Vec<Group> = ribbon_tabs::groups(tabs.current)
            .iter()
            .filter(|g| g.works_here())
            .copied()
            .collect();
        let mut bare_from = groups.len();
        while bare_from > 0 && groups_end(&groups, bare_from, measure) > width {
            bare_from -= 1;
        }
        for (i, group) in groups.iter().enumerate() {
            end = place_group(&mut out, group, (end, i >= bare_from), measure);
        }
        if end > width {
            scroll_groups(&mut out, first, (end, width), scroll);
        }
    }
    out.shift(top);
    out
}

/// Lay out the strip's tabs. They squeeze together before they would run
/// under the fold arrow, and then their names shrink, so every tab can be
/// clicked in the narrowest window.
fn place_tabs(
    out: &mut Layout,
    shown: &[Tab],
    edge: f32,
    measure: &mut dyn FnMut(f32, &str) -> f32,
) {
    // Whatever still does not fit stops short of the fold arrow, so a click
    // is never a tab's and the arrow's both.
    let stop = fold_rect(edge).x - 2.0;
    let (start, count) = (8.0, shown.len() as f32);
    let mut names = |size| shown.iter().map(|t| measure(size, t.name())).sum::<f32>();
    let full = Sizes::now().tab_text();
    let room = stop - start - count * MIN_TAB_PAD;
    let size = full * (room / names(full)).clamp(0.5, 1.0);
    let pad = ((stop - start - names(size)) / count).clamp(MIN_TAB_PAD, 26.0);
    out.tab_text = size;
    let mut x = start;
    for &t in shown {
        let w = (measure(size, t.name()) + pad).min(stop - x);
        if w < 8.0 {
            break;
        }
        out.tabs.push((t, Rect::new(x, 0.0, w, TAB_H)));
        x += w;
    }
}

/// Move the groups from item `first` on left by `scroll` (kept within
/// range) and add the arrows at the ends that hide some. `end` is where
/// the groups end, `width` the window's.
fn scroll_groups(out: &mut Layout, first: usize, (end, width): (f32, f32), scroll: f32) {
    let z = Sizes::now();
    let max = end - (width - ARROW_W);
    let scroll = scroll.clamp(0.0, max);
    let left = if scroll > 0.5 { ARROW_W } else { 0.0 };
    let right = if scroll < max - 0.5 { ARROW_W } else { 0.0 };
    let dx = left - scroll;
    for item in &mut out.items[first..] {
        item.rect.x += dx;
    }
    for (_, r) in &mut out.names {
        r.x += dx;
    }
    for d in &mut out.dividers {
        *d += dx;
    }
    out.scroll = scroll;
    out.max_scroll = max;
    out.clip = Some(Rect::new(left, TAB_H, width - left - right, z.panel));
    let arrow = |x, right| Placed {
        rect: Rect::new(x, ROWS_TOP, ARROW_W, z.large_h()),
        shape: Shape::Icon,
        icon: "",
        text: "",
        target: Target::Scroll(right),
    };
    // First in the list, so they win where a button runs under them.
    if right > 0.0 {
        out.items.insert(0, arrow(width - ARROW_W, true));
    }
    if left > 0.0 {
        out.items.insert(0, arrow(0.0, false));
    }
}

/// Where `groups` end, the ones from `bare_from` on without captions on
/// their small buttons.
fn groups_end(
    groups: &[Group],
    bare_from: usize,
    measure: &mut dyn FnMut(f32, &str) -> f32,
) -> f32 {
    let mut scratch = Layout::default();
    groups.iter().enumerate().fold(4.0, |end, (i, group)| {
        place_group(&mut scratch, group, (end, i >= bare_from), measure)
    })
}

/// Lay out a group from `start`; `bare` shows its small buttons as icons
/// only, their captions left to the tooltips. Returns where it ends.
fn place_group(
    out: &mut Layout,
    group: &Group,
    (start, bare): (f32, bool),
    measure: &mut dyn FnMut(f32, &str) -> f32,
) -> f32 {
    let z = Sizes::now();
    let mut x = start + GROUP_PAD;
    for col in group.cols {
        x += place_col(out, col, (x, bare), measure) + COL_GAP;
    }
    x += GROUP_PAD - COL_GAP;
    let name_w = measure(z.group_text(), group.name);
    let (left, right) = (start + GROUP_PAD, x - GROUP_PAD);
    let name_x = left + ((right - left) - name_w).max(0.0) / 2.0;
    out.names.push((
        group.name,
        Rect::new(name_x, TAB_H + z.panel - 16.0, name_w, 14.0),
    ));
    out.dividers.push(x);
    x
}

/// Lay out one column at `x`, bare or not as `place_group` says; returns
/// its width.
fn place_col(
    out: &mut Layout,
    col: &Col,
    (x, bare): (f32, bool),
    measure: &mut dyn FnMut(f32, &str) -> f32,
) -> f32 {
    let z = Sizes::now();
    match col {
        Col::Large(btn) => place_large(out, btn, x, measure),
        Col::Split(btn, menu) => {
            let w = place_large(out, btn, x, measure);
            out.items.push(Placed {
                rect: Rect::new(x + w, ROWS_TOP, SPLIT_W, z.large_h()),
                shape: Shape::Arrow,
                icon: "",
                text: bars::control(*menu).0,
                target: Target::Bar(*menu),
            });
            w + SPLIT_W
        }
        Col::Stack(cells) => {
            let width = cells
                .iter()
                .map(|c| match c {
                    Cell::Btn(_) if bare => ICON_BTN,
                    _ => cell_width(c, measure),
                })
                .fold(0.0, f32::max);
            for (row, cell) in cells.iter().take(2).enumerate() {
                let y = STACK_TOP + row as f32 * z.row;
                match cell {
                    Cell::Btn(b) if bare => {
                        let r = Rect::new(x, y, ICON_BTN, z.row);
                        out.items.push(placed(r, Shape::Icon, b));
                    }
                    _ => place_cell(out, cell, (x, y), width),
                }
            }
            width
        }
    }
}

/// Lay out a large button at `x`; returns its width.
fn place_large(
    out: &mut Layout,
    btn: &Btn,
    x: f32,
    measure: &mut dyn FnMut(f32, &str) -> f32,
) -> f32 {
    let z = Sizes::now();
    let (first, second) = caption_lines(btn.label());
    let text = measure(z.tab_text(), first).max(second.map_or(0.0, |s| measure(z.tab_text(), s)));
    let w = (text + 14.0).max(LARGE_MIN);
    let r = Rect::new(x, ROWS_TOP, w, z.large_h());
    out.items.push(placed(r, Shape::Large, btn));
    w
}

fn placed(rect: Rect, shape: Shape, btn: &Btn) -> Placed {
    Placed {
        rect,
        shape,
        icon: btn.icon,
        text: btn.label(),
        target: match btn.what {
            What::Cmd(c) => Target::Cmd(c),
            What::Bar(h) => Target::Bar(h),
        },
    }
}

fn cell_width(cell: &Cell, measure: &mut dyn FnMut(f32, &str) -> f32) -> f32 {
    let z = Sizes::now();
    match cell {
        Cell::Btn(b) => 6.0 + SMALL_ICON + 6.0 + measure(z.tab_text(), b.label()) + 10.0,
        Cell::Icons(list) => list.len() as f32 * ICON_BTN,
        Cell::Fields(list) => list.iter().map(|f| f.1 + 4.0).sum::<f32>() - 4.0,
    }
}

fn place_cell(out: &mut Layout, cell: &Cell, (x, y): (f32, f32), width: f32) {
    let z = Sizes::now();
    match cell {
        Cell::Btn(b) => {
            out.items
                .push(placed(Rect::new(x, y, width, z.row), Shape::Small, b));
        }
        Cell::Icons(list) => {
            for (i, b) in list.iter().enumerate() {
                let r = Rect::new(x + i as f32 * ICON_BTN, y, ICON_BTN, z.row);
                out.items.push(placed(r, Shape::Icon, b));
            }
        }
        Cell::Fields(list) => {
            let mut fx = x;
            for &(hit, w) in *list {
                out.items.push(Placed {
                    rect: Rect::new(fx, y + 1.0, w, z.row - 2.0),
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
    let Some((spec, grid)) = ribbon_icons::spec(name)
        .map(|s| (s, 24))
        .or_else(|| bars::column_icon(name).map(|s| (s, 16)))
    else {
        return;
    };
    let face = bars::background();
    let key = (name, size as u32, c.scale.to_bits(), face);
    let alpha = if on { 255 } else { c.faded() };
    ICONS.with(|cache| {
        let mut cache = cache.borrow_mut();
        let im = cache
            .entry(key)
            .or_insert_with(|| icon::render(spec, grid, grid, c.scale * size / grid as f32, face));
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
    let z = Sizes::now();
    let (tab, folded, width) = view;
    let top = layout.top;
    draw_strip(c, label, layout, tab, width);
    // The fold arrow belongs to the strip, so it shows folded or not and
    // the panel's clip does not cut it.
    for item in layout.items.iter().filter(|i| i.target == Target::Fold) {
        draw_item(c, label, item, look);
    }
    if folded {
        return;
    }
    let panel = top + TAB_H;
    c.fill(Rect::new(0.0, panel, width, z.panel), bars::background());
    // Scrolled groups show only between the arrows.
    let clip = layout.clip.map(|r| c.set_clip(r));
    for &x in &layout.dividers {
        c.vline(x, panel + 8.0, panel + z.panel - 6.0, bars::line_color());
    }
    for &(name, r) in &layout.names {
        text(c, label, z.group_text(), r.x, r.y + 11.0, name, 0x7B8492);
    }
    let (arrows, buttons): (Vec<_>, Vec<_>) = layout
        .items
        .iter()
        .filter(|i| i.target != Target::Fold)
        .partition(|i| matches!(i.target, Target::Scroll(_)));
    for item in buttons {
        draw_item(c, label, item, look);
    }
    if let Some(clip) = clip {
        c.restore_clip(clip);
    }
    for item in arrows {
        draw_item(c, label, item, look);
    }
    c.hline(0.0, width, panel + z.panel - c.hair(), bars::line_color());
}

fn draw_strip(c: &mut Canvas, label: &mut Label, layout: &Layout, tab: Tab, width: f32) {
    let size = layout.tab_text;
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
            (_, t) if t.is_contextual() => ACCENT,
            (true, _) => 0x1B1F24,
            _ => 0x4A5260,
        };
        let name_w = label.width(FONT, size, false, t.name());
        let clip = c.set_clip(r);
        text(
            c,
            label,
            size,
            r.x + ((r.w - name_w) / 2.0).max(0.0),
            top + TAB_H / 2.0 + 4.0,
            t.name(),
            color,
        );
        c.restore_clip(clip);
    }
}

fn draw_item(c: &mut Canvas, label: &mut Label, item: &Placed, look: &Look) {
    let z = Sizes::now();
    let hot = item.rect.contains(look.pointer.0, look.pointer.1);
    if item.shape == Shape::Field {
        draw_field(c, label, item, look, hot);
        return;
    }
    if let Target::Scroll(right) = item.target {
        if hot {
            c.fill(item.rect, bars::hover_color());
        }
        let r = item.rect;
        quill_widgets::chrome::arrow(
            c,
            r.x + r.w / 2.0,
            r.y + r.h / 2.0,
            if right { 3 } else { 2 },
            INK,
        );
        return;
    }
    let live = match item.target {
        Target::Cmd(cmd) => (look.enabled)(cmd),
        _ => true,
    };
    let on = match item.target {
        Target::Cmd(cmd) => (look.on)(cmd),
        Target::Bar(hit) => bar_on(hit, look),
        Target::Fold | Target::Scroll(_) => false,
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
        Shape::Arrow => {
            let at = (r.x + (r.w - 9.0) / 2.0, r.y + (r.h - 6.0) / 2.0);
            bars::chevron(c, label, at, bars::background());
        }
        Shape::Small => {
            let top = r.y + (r.h - SMALL_ICON) / 2.0;
            draw_icon(c, label, item.icon, SMALL_ICON, (r.x + 6.0, top), live);
            text(
                c,
                label,
                z.tab_text(),
                r.x + 28.0,
                r.y + z.small_base(),
                item.text,
                color,
            );
        }
        _ => draw_icon(
            c,
            label,
            item.icon,
            SMALL_ICON,
            (
                r.x + (r.w - SMALL_ICON) / 2.0,
                r.y + (r.h - SMALL_ICON) / 2.0,
            ),
            live,
        ),
    }
}

fn draw_large(c: &mut Canvas, label: &mut Label, item: &Placed, color: u32, live: bool) {
    let z = Sizes::now();
    let r = item.rect;
    draw_icon(
        c,
        label,
        item.icon,
        z.large_icon,
        (r.x + (r.w - z.large_icon) / 2.0, r.y + 4.0),
        live,
    );
    let (first, second) = caption_lines(item.text);
    for (i, line) in [Some(first), second].into_iter().flatten().enumerate() {
        let w = label.width(FONT, z.tab_text(), false, line);
        text(
            c,
            label,
            z.tab_text(),
            r.x + (r.w - w) / 2.0,
            r.y + z.caption().0 + z.caption().1 * i as f32,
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
    if !bars::draw_formatting_control(c, label, item.rect, hit, look.formatting, hot, text_scale())
    {
        bars::draw_paragraph_control(c, label, item.rect, hit, look.paragraph, hot, text_scale());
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

    /// The strip without a Zotero tab, unless it is the one asked for.
    fn strip((current, context, folded): (Tab, Option<Tab>, bool)) -> Tabs {
        Tabs {
            current,
            context,
            zotero: current == Tab::Zotero,
            folded,
        }
    }

    fn all_tabs() -> [Tab; 8] {
        [
            Tab::Home,
            Tab::Insert,
            Tab::Layout,
            Tab::References,
            Tab::Zotero,
            Tab::Review,
            Tab::View,
            Tab::Table,
        ]
    }

    fn build(
        top: f32,
        state: (Tab, Option<Tab>, bool),
        size: (f32, f32),
        measure: &mut dyn FnMut(f32, &str) -> f32,
    ) -> Layout {
        build_scrolled(top, strip(state), size, 0.0, measure)
    }

    fn built(tab: Tab) -> Layout {
        build(
            0.0,
            (tab, tab.is_contextual().then_some(tab), false),
            (1400.0, 900.0),
            &mut six,
        )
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
                if !matches!(item.shape, Shape::Field | Shape::Arrow) {
                    assert!(
                        ribbon_icons::spec(item.icon)
                            .or_else(|| bars::column_icon(item.icon))
                            .is_some(),
                        "{tab:?}: no icon {:?} for {:?}",
                        item.icon,
                        item.text
                    );
                }
            }
        }
    }

    #[test]
    fn the_column_buttons_each_show_their_own_number_of_columns() {
        let icons: Vec<_> = built(Tab::Layout)
            .items
            .iter()
            .filter(|i| matches!(i.target, Target::Bar(Hit::Columns(_))))
            .map(|i| bars::column_icon(i.icon).unwrap())
            .collect();
        assert_eq!(icons.len(), 3);
        assert!(icons[0] != icons[1] && icons[1] != icons[2] && icons[0] != icons[2]);
    }

    #[test]
    fn items_stay_inside_the_panel_and_do_not_overlap() {
        for size in quill_base::settings::RibbonSize::ALL {
            quill_base::settings::update(|s| s.ribbon_size = size);
            items_stay_inside_the_panel_at_this_size();
        }
        quill_base::settings::update(|s| *s = quill_base::settings::Settings::default());
    }

    fn items_stay_inside_the_panel_at_this_size() {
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
                    r.y >= TAB_H && r.bottom() <= TAB_H + panel_height() - 16.0,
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
    fn ribbon_size_sets_the_panel_and_its_text() {
        quill_base::settings::update(|s| s.ribbon_size = quill_base::settings::RibbonSize::Large);
        assert_eq!((panel_height(), text_scale()), (88.0, 1.0));
        let standard = built(Tab::Insert);
        quill_base::settings::update(|s| *s = quill_base::settings::Settings::default());
        assert_eq!((panel_height(), text_scale()), (78.0, 10.0 / 12.0));
        let compact = built(Tab::Insert);
        // The same buttons, larger.
        assert_eq!(compact.items.len(), standard.items.len());
        let large = |l: &Layout| {
            l.items
                .iter()
                .find(|i| i.shape == Shape::Large)
                .unwrap()
                .rect
        };
        assert!(large(&standard).h > large(&compact).h);
        assert!(large(&standard).w >= large(&compact).w);
    }

    #[test]
    fn home_fits_a_normal_window() {
        let end = |l: &Layout| l.dividers.last().copied().unwrap_or(0.0);
        let wide = build(
            0.0,
            (Tab::Home, Some(Tab::Table), false),
            (1700.0, 900.0),
            &mut six,
        );
        assert!(
            wide.max_scroll == 0.0 && end(&wide) <= 1700.0,
            "{}",
            end(&wide)
        );
        let narrow = built(Tab::Home);
        assert!(
            end(&narrow) < 1400.0,
            "Home is {} points wide",
            end(&narrow)
        );
    }

    #[test]
    fn a_folded_ribbon_keeps_the_tabs_and_the_fold_arrow_only() {
        let layout = build(0.0, (Tab::Home, None, true), (1400.0, 900.0), &mut six);
        assert_eq!(layout.tabs.len(), 6);
        assert_eq!(layout.items.len(), 1);
        assert_eq!(layout.items[0].target, Target::Fold);
        assert!(layout.dividers.is_empty());
    }

    #[test]
    fn contextual_tabs_appear_only_for_their_selection() {
        let tabs = |context| {
            build(0.0, (Tab::Home, context, false), (1400.0, 900.0), &mut six)
                .tabs
                .iter()
                .map(|&(t, _)| t)
                .collect::<Vec<_>>()
        };
        assert_eq!(tabs(None).len(), 6);
        assert_eq!(tabs(Some(Tab::Table)).last(), Some(&Tab::Table));
        let state = State {
            tab: Tab::Table,
            ..State::default()
        };
        assert_eq!(state.shown_tab(None, false), Tab::Home);
        assert_eq!(state.shown_tab(Some(Tab::Table), false), Tab::Table);
    }

    #[test]
    fn the_zotero_tab_follows_references_and_goes_back_to_it() {
        let tabs = |zotero| {
            Tabs {
                current: Tab::Home,
                context: Some(Tab::Table),
                zotero,
                folded: false,
            }
            .shown()
        };
        assert!(!tabs(false).contains(&Tab::Zotero));
        let shown = tabs(true);
        let at = shown.iter().position(|t| *t == Tab::Zotero).unwrap();
        assert_eq!(shown[at - 1], Tab::References);
        assert_eq!(shown.last(), Some(&Tab::Table));
        let state = State {
            tab: Tab::Zotero,
            ..State::default()
        };
        assert_eq!(state.shown_tab(None, true), Tab::Zotero);
        assert_eq!(state.shown_tab(None, false), Tab::References);
    }

    #[test]
    fn a_point_finds_its_button_and_its_tab() {
        let state = State::default();
        state.set_layout(built(Tab::Home));
        let paste = state.item_at(20.0, TAB_H + 20.0).expect("Paste");
        assert_eq!(paste.target, Target::Cmd(Cmd::Paste));
        // The arrow beside it opens the other ways to paste.
        let arrow = state.item_rect(Hit::PasteMenu).expect("Paste's arrow");
        assert_eq!((arrow.x, arrow.y), (paste.rect.right(), paste.rect.y));
        assert_eq!(state.tab_at(20.0, 10.0), Some(Tab::Home));
        assert!(state.item_at(5.0, 5.0).is_none());
    }

    fn arrows(l: &Layout) -> Vec<bool> {
        l.items
            .iter()
            .filter_map(|i| match i.target {
                Target::Scroll(right) => Some(right),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_narrow_window_scrolls_the_groups_between_arrows() {
        let state = (Tab::Home, None, false);
        let end = |l: &Layout| l.dividers.last().copied().unwrap_or(0.0);
        let wide = build(0.0, state, (3000.0, 900.0), &mut six);
        assert!(arrows(&wide).is_empty() && wide.max_scroll == 0.0);
        let width = 500.0;
        // At the start only the right arrow shows, and it comes first, so
        // it wins where a button runs under it.
        let start = build_scrolled(0.0, strip(state), (width, width), 0.0, &mut six);
        assert_eq!(arrows(&start), [true]);
        assert!(matches!(start.items[0].target, Target::Scroll(true)));
        assert!(start.max_scroll > 0.0);
        // The same buttons, in the same order, whatever the scroll.
        let buttons = |l: &Layout| l.items.len() - arrows(l).len();
        assert_eq!(buttons(&start), buttons(&wide));
        // In the middle, both arrows. At the end, only the left one, and
        // the last group ends at the window's edge.
        let middle = build_scrolled(0.0, strip(state), (width, width), 30.0, &mut six);
        assert_eq!(arrows(&middle), [false, true]);
        assert!((middle.scroll - 30.0).abs() < 0.01);
        let last = build_scrolled(0.0, strip(state), (width, width), 1.0e6, &mut six);
        assert_eq!(arrows(&last), [false]);
        assert_eq!(last.scroll, last.max_scroll);
        assert!((end(&last) - width).abs() < 0.01, "{}", end(&last));
        // Moving the groups moved their names and dividers with them.
        // (Scrolled, the groups also make room for the left arrow.)
        assert!((end(&start) - end(&last) - (last.scroll - ARROW_W)).abs() < 0.01);
    }

    #[test]
    fn a_narrower_window_drops_captions_one_group_at_a_time_from_the_right() {
        let state = (Tab::Home, None, false);
        let end = |l: &Layout| l.dividers.last().copied().unwrap_or(0.0);
        let captioned = |l: &Layout| {
            l.items
                .iter()
                .filter(|i| i.shape == Shape::Small)
                .map(|i| i.text)
                .collect::<Vec<_>>()
        };
        let wide = build(0.0, state, (3000.0, 900.0), &mut six);
        let full = end(&wide);
        let all = captioned(&wide);
        assert!(all.len() >= 4, "{all:?}");
        // A little narrower: the last groups lose their captions and the
        // first keep theirs, and nothing scrolls.
        let some = build(0.0, state, (full - 20.0, 900.0), &mut six);
        let kept = captioned(&some);
        assert!(!kept.is_empty() && kept.len() < all.len(), "{kept:?}");
        assert_eq!(kept, all[..kept.len()]);
        assert!(arrows(&some).is_empty() && end(&some) <= full - 20.0);
        // The same buttons either way, the bare ones as icons.
        assert_eq!(some.items.len(), wide.items.len());
        // Narrower than every group bare: no captions, and it scrolls.
        let narrow = build(0.0, state, (300.0, 300.0), &mut six);
        assert!(captioned(&narrow).is_empty());
        assert!(!arrows(&narrow).is_empty());
    }

    #[test]
    fn the_scroll_arrows_move_the_groups_and_a_new_tab_starts_over() {
        let mut state = State::default();
        let build_now = |state: &State| {
            build_scrolled(
                0.0,
                strip((Tab::Home, None, false)),
                (500.0, 500.0),
                state.scroll(),
                &mut six,
            )
        };
        let frames = |state: &State| {
            let mut n = 0;
            while state.glide() {
                state.set_layout(build_now(state));
                n += 1;
                assert!(n < 200, "the glide never ends");
            }
            n
        };
        state.set_layout(build_now(&state));
        // An arrow sends the groups all the way to that end, over several
        // frames, not at once.
        state.scroll_page(true);
        assert!(state.gliding());
        assert!(frames(&state) > 3);
        assert!(!state.gliding());
        let end = state.layout.borrow().max_scroll;
        assert!(end > 0.0);
        assert_eq!(state.scroll(), end);
        state.scroll_page(false);
        assert!(frames(&state) > 3);
        assert_eq!(state.scroll(), 0.0);
        // A new tab cancels a glide and starts at the first group.
        state.scroll_page(true);
        state.glide();
        state.show_tab(Tab::Layout);
        assert_eq!(state.scroll(), 0.0);
        // The arrows have tips.
        state.set_layout(build_now(&state));
        let tip = |state: &State| {
            let index = state
                .layout
                .borrow()
                .items
                .iter()
                .position(|i| matches!(i.target, Target::Scroll(_)))
                .unwrap();
            state.tip(index).unwrap()
        };
        assert_eq!(tip(&state), "Scroll ribbon right");
    }

    #[test]
    fn no_tab_reaches_the_fold_arrow_at_any_supported_width() {
        for width in [480.0, 520.0, 560.0, 900.0] {
            // The zoom box and its margin take 88 points at the right, or 120
            // in a wider window.
            let edge = width - if width < 560.0 { 88.0 } else { 120.0 };
            for tab in all_tabs() {
                for folded in [false, true] {
                    // The widest strip: the Zotero and Table tabs show.
                    let tabs = Tabs {
                        current: tab,
                        context: Some(Tab::Table),
                        zotero: true,
                        folded,
                    };
                    let l = build_scrolled(0.0, tabs, (width, edge), 0.0, &mut six);
                    let fold = fold_rect(edge);
                    // Every tab shows, the contextual one too.
                    assert_eq!(l.tabs.len(), Tab::MAIN.len() + 2, "{tab:?} at {width}");
                    for (t, r) in &l.tabs {
                        assert!(
                            r.right() <= fold.x,
                            "{t:?} at {width}: ends at {}",
                            r.right()
                        );
                    }
                    // The fold arrow is there, whether folded or not, and a
                    // click on it is the arrow's, not a tab's.
                    let (cx, cy) = (fold.x + fold.w / 2.0, fold.y + fold.h / 2.0);
                    let item = l.item_at(cx, cy).map(|i| l.items[i].target);
                    assert_eq!(item, Some(Target::Fold), "{tab:?} {folded} {width}");
                    assert!(l.tabs.iter().all(|(_, r)| !r.contains(cx, cy)));
                }
            }
        }
    }

    #[test]
    fn tab_names_shrink_only_when_they_have_to_and_are_never_cut() {
        // About as wide as the interface font.
        let mut real = |size: f32, s: &str| 0.55 * size * s.chars().count() as f32;
        let tabs = Tabs {
            current: Tab::Home,
            context: Some(Tab::Table),
            zotero: true,
            folded: false,
        };
        for ribbon_size in quill_base::settings::RibbonSize::ALL {
            quill_base::settings::update(|s| s.ribbon_size = ribbon_size);
            let full = Sizes::now().tab_text();
            let wide = build_scrolled(0.0, tabs, (900.0, 780.0), 0.0, &mut real);
            assert_eq!(wide.tab_text, full);
            let narrow = build_scrolled(0.0, tabs, (480.0, 392.0), 0.0, &mut real);
            let shrunk = narrow.tab_text < full;
            assert!(shrunk || ribbon_size == quill_base::settings::RibbonSize::Normal);
            assert_eq!(narrow.tabs.len(), 8);
            for (t, r) in &narrow.tabs {
                assert!(r.w > real(narrow.tab_text, t.name()) + 5.0, "{t:?}");
            }
        }
        quill_base::settings::update(|s| *s = quill_base::settings::Settings::default());
    }

    #[test]
    fn a_glide_ends_when_a_layout_takes_its_destination_away() {
        let state = State::default();
        let at = |state: &State, width: f32, folded: bool| {
            build_scrolled(
                0.0,
                strip((Tab::Home, None, folded)),
                (width, width),
                state.scroll(),
                &mut six,
            )
        };
        state.set_layout(at(&state, 500.0, false));
        state.scroll_page(true);
        assert!(state.gliding());
        // The window is widened past what the groups need.
        state.glide();
        state.set_layout(at(&state, 3000.0, false));
        assert!(!state.gliding());
        // Folding the ribbon does the same.
        state.set_layout(at(&state, 500.0, false));
        state.scroll_page(true);
        state.set_layout(at(&state, 500.0, true));
        assert!(!state.gliding());
        // A narrower reduction of the end moves the destination to it.
        state.set_layout(at(&state, 500.0, false));
        state.scroll_page(true);
        let wide = at(&state, 600.0, false);
        let limit = wide.max_scroll;
        assert!(limit > 0.0);
        state.set_layout(wide);
        let mut frames = 0;
        while state.glide() {
            state.set_layout(at(&state, 600.0, false));
            frames += 1;
            assert!(frames < 200, "the glide never ends");
        }
        assert_eq!(state.scroll(), limit);
    }

    #[test]
    fn resolve_says_reopen_on_a_resolved_comment() {
        let mut l = built(Tab::Review);
        let caption = |l: &Layout| {
            l.items
                .iter()
                .find(|i| i.target == Target::Cmd(Cmd::ResolveAnnotation))
                .map(|i| i.text)
        };
        assert_eq!(caption(&l), Some("Resolve"));
        l.show_reopen(true);
        assert_eq!(caption(&l), Some("Reopen"));
    }

    #[test]
    fn long_captions_break_once() {
        assert_eq!(caption_lines("Paste"), ("Paste", None));
        assert_eq!(caption_lines("Page Setup"), ("Page", Some("Setup")));
    }

    #[test]
    fn a_stack_has_two_rows_at_most() {
        for tab in all_tabs() {
            for group in ribbon_tabs::groups(tab) {
                for col in group.cols {
                    if let Col::Stack(cells) = col {
                        assert!(cells.len() <= 2, "{tab:?} {}", group.name);
                    }
                }
            }
        }
    }

    #[test]
    fn captions_and_group_names_are_in_title_case() {
        let title = |s: &str| {
            s.split(' ').all(|w| {
                w == "of"
                    || w == "&"
                    || w.chars()
                        .next()
                        .is_some_and(|c| c.is_uppercase() || c.is_ascii_digit())
            })
        };
        for tab in all_tabs() {
            for group in ribbon_tabs::groups(tab) {
                assert!(title(group.name), "group {:?}", group.name);
            }
            for item in &built(tab).items {
                assert!(
                    item.text.is_empty() || title(item.text),
                    "{tab:?}: {:?}",
                    item.text
                );
            }
        }
    }
}
