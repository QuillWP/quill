//! The toolbar layout, its saved form and the editor that works on the
//! toolbar in the document window (Edit > Customize Toolbar).

use crate::bars::{self, Hit};
use crate::canvas::{Canvas, Label, LabelFont, Rect, round_rect};
use quill_core::{Align, TabAlign};

pub type Rows = Vec<Vec<Item>>;
const FONT: &str = quill_layout::fonts::UI_FONT;
const EDGE: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Control(Hit),
    Zoom,
    Stylesheets,
    Spacer,
}

const CONTROLS: &[(&str, Hit)] = &[
    ("font", Hit::FontPopup),
    ("size", Hit::SizePopup),
    ("color", Hit::ColorPopup),
    ("style", Hit::StylePopup),
    ("bold", Hit::Bold),
    ("italic", Hit::Italic),
    ("underline", Hit::Underline),
    ("superscript", Hit::Superscript),
    ("subscript", Hit::Subscript),
    ("left", Hit::Align(Align::Left)),
    ("center", Hit::Align(Align::Center)),
    ("right", Hit::Align(Align::Right)),
    ("justify", Hit::Align(Align::Justify)),
    ("single", Hit::Spacing(0)),
    ("one-and-a-half", Hit::Spacing(1)),
    ("double", Hit::Spacing(2)),
    ("space-before-off", Hit::SpaceBefore(false)),
    ("space-before-on", Hit::SpaceBefore(true)),
    ("one-column", Hit::Columns(1)),
    ("two-columns", Hit::Columns(2)),
    ("three-columns", Hit::Columns(3)),
    ("left-tab", Hit::TabType(TabAlign::Left)),
    ("center-tab", Hit::TabType(TabAlign::Center)),
    ("right-tab", Hit::TabType(TabAlign::Right)),
    ("decimal-tab", Hit::TabType(TabAlign::Decimal)),
    ("bar-tab", Hit::TabType(TabAlign::Bar)),
    ("normal-scale", Hit::Scale),
];

impl Item {
    fn parse(key: &str) -> Option<Self> {
        match key {
            "zoom" => Some(Self::Zoom),
            "stylesheets" => Some(Self::Stylesheets),
            "spacer" => Some(Self::Spacer),
            _ => {
                if let Some(name) = key.strip_prefix("tool:") {
                    return (0..crate::toolbar::pictures())
                        .map(crate::toolbar::picture_name)
                        .find(|&known| known == name)
                        .map(|name| Self::Control(Hit::Tool(name)));
                }
                CONTROLS
                    .iter()
                    .find_map(|&(id, hit)| (id == key).then_some(Self::Control(hit)))
            }
        }
    }

    fn key(self) -> String {
        match self {
            Self::Zoom => "zoom".into(),
            Self::Stylesheets => "stylesheets".into(),
            Self::Spacer => "spacer".into(),
            Self::Control(Hit::Tool(name)) => format!("tool:{name}"),
            Self::Control(hit) => CONTROLS
                .iter()
                .find(|&&(_, candidate)| candidate == hit)
                .map_or(String::new(), |&(key, _)| key.into()),
        }
    }

    /// Its name, for a tooltip.
    pub fn label(self) -> String {
        match self {
            Self::Zoom => "Zoom".into(),
            Self::Stylesheets => "Stylesheets".into(),
            Self::Spacer => "Spacer".into(),
            Self::Control(hit) => bars::tip(hit).unwrap_or_default(),
        }
    }
}

fn catalog() -> Vec<Item> {
    (0..crate::toolbar::pictures())
        .map(|i| Item::Control(Hit::Tool(crate::toolbar::picture_name(i))))
        .chain(CONTROLS.iter().map(|&(_, hit)| Item::Control(hit)))
        .chain([Item::Zoom, Item::Stylesheets, Item::Spacer])
        .collect()
}

/// Quill's three rows, as the standard toolbar has them.
pub fn defaults() -> Rows {
    let mut main = Vec::new();
    let mut group = false;
    for (name, starts_group) in crate::toolbar::default_pictures() {
        group |= starts_group;
        if group && !main.is_empty() {
            main.push(Item::Spacer);
        }
        group = false;
        main.push(Item::Control(Hit::Tool(name)));
    }
    main.push(Item::Spacer);
    main.push(Item::Zoom);
    let [mut formatting, paragraph]: [Vec<Item>; 2] =
        bars::default_controls().map(|controls| controls.into_iter().map(Item::Control).collect());
    // The standard toolbar keeps the sidebar button at the right edge.
    formatting.extend([Item::Spacer, Item::Stylesheets]);
    vec![main, formatting, paragraph]
}

/// A missing setting keeps the existing toolbar, including slot customizations.
pub fn current() -> Option<Rows> {
    crate::settings::with(|s| {
        if s.use_standard_toolbar {
            None
        } else {
            s.editable_toolbar.as_deref().map(decode)
        }
    })
}

fn decode(text: &str) -> Rows {
    if text == "-" {
        return Vec::new();
    }
    text.split(';')
        .take(MAX_ROWS)
        .map(|row| {
            row.split('|')
                .filter_map(Item::parse)
                .take(MAX_ITEMS)
                .collect()
        })
        .collect()
}

fn encode(rows: &[Vec<Item>]) -> String {
    if rows.is_empty() {
        return "-".into();
    }
    rows.iter()
        .map(|row| {
            row.iter()
                .map(|item| item.key())
                .collect::<Vec<_>>()
                .join("|")
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// The standard bar a row of the live toolbar takes its look from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bar {
    /// The standard toolbar: its buttons, their spacing and dividers.
    Main,
    Formatting,
    Paragraph,
}

fn on_main(item: Item) -> bool {
    match item {
        Item::Zoom => true,
        Item::Control(Hit::Tool(name)) => {
            crate::toolbar::default_pictures().any(|(tool, _)| tool == name)
        }
        _ => false,
    }
}

/// The bar most of a row's controls come from, so a row left as it was
/// looks just as it does on the standard toolbar.
pub fn row_bar(row: &[Item]) -> Bar {
    let [formatting, paragraph] = bars::default_controls();
    let count = |on: &dyn Fn(Item) -> bool| row.iter().filter(|&&item| on(item)).count();
    let main = count(&on_main);
    let format = count(&|item| match item {
        Item::Stylesheets => true,
        Item::Control(hit) => formatting.contains(&hit),
        _ => false,
    });
    let para = count(&|item| matches!(item, Item::Control(hit) if paragraph.contains(&hit)));
    if main > 0 && main >= format && main >= para {
        Bar::Main
    } else if para > format {
        Bar::Paragraph
    } else {
        Bar::Formatting
    }
}

/// A live row's height: the standard toolbar's, or the formatting bar's.
pub fn row_height(row: &[Item]) -> f32 {
    match row_bar(row) {
        Bar::Main => crate::toolbar::thickness(false),
        _ => bars::formatting_toolbar_height(),
    }
}

pub fn rows_height(rows: &[Vec<Item>]) -> f32 {
    rows.iter().map(|row| row_height(row)).sum()
}

/// The gap the standard bars leave between controls that are not side by
/// side on them, and what a spacer adds outside the standard toolbar.
const GAP: f32 = 6.0;
const SPACER_W: f32 = 22.0;

/// Lays out a row of the live toolbar with the sizes and gaps of the
/// standard bars. Controls side by side on a standard bar keep the gap they
/// have there; a spacer in a standard toolbar row is its group gap. The last
/// spacer in the row stretches to take up the room left over, so the
/// controls after it sit at the right edge, the way Zoom and the sidebar
/// button do on the standard toolbar. Each control's rectangle is where it
/// is drawn and clicked.
pub fn live_items(row: &[Item], top: f32, width: f32) -> Vec<(Item, Rect)> {
    let bar = row_bar(row);
    let height = row_height(row);
    let layout = bars::default_layout();
    let (left, pad) = bars::padding();
    let main_tool = |item: Item| bar == Bar::Main && matches!(item, Item::Control(Hit::Tool(_)));
    // Each control's width and its place down the row. A toolbar button is
    // its picture here; its rectangle becomes its backing at the end.
    let shape = |item: Item| -> (f32, f32, f32) {
        match item {
            Item::Zoom => (112.0, 3.0, height - 6.0),
            Item::Stylesheets => (24.0, 3.0, height - 6.0),
            Item::Spacer => (0.0, 0.0, height),
            _ if main_tool(item) => (
                crate::toolbar::ICON_W as f32,
                pad,
                crate::toolbar::ICON_H as f32,
            ),
            Item::Control(hit) => layout
                .iter()
                .flatten()
                .find(|(h, _)| *h == hit)
                .map_or((18.0, pad, 22.0), |(_, r)| (r.w, r.y, r.h)),
        }
    };
    let gap = |a: Item, b: Item| -> f32 {
        if main_tool(a) && main_tool(b) {
            return crate::toolbar::pitch() - crate::toolbar::ICON_W as f32;
        }
        let (Item::Control(a), Item::Control(b)) = (a, b) else {
            return GAP;
        };
        layout
            .iter()
            .find_map(|bar| {
                let i = bar.iter().position(|(h, _)| *h == a)?;
                let (h, r) = bar.get(i + 1)?;
                (*h == b).then(|| r.x - bar[i].1.right())
            })
            .unwrap_or(GAP)
    };
    let spacer = if bar == Bar::Main {
        crate::toolbar::group_gap()
    } else {
        SPACER_W
    };
    // Packed from the left first, with every spacer at its own width.
    let mut placed: Vec<(Item, f32, f32)> = Vec::with_capacity(row.len());
    let mut x = left;
    let mut previous: Option<Item> = None;
    let mut spacers = 0;
    for &item in row {
        if item == Item::Spacer {
            spacers += 1;
            placed.push((item, 0.0, 0.0));
            continue;
        }
        let before = previous.map_or(0.0, |p| gap(p, item));
        // Spacers since the last control sit after its gap.
        let mut at = x + before;
        let first = placed.len() - spacers;
        for (_, sx, sw) in placed[first..].iter_mut() {
            *sx = at;
            *sw = spacer;
            at += spacer;
        }
        let w = shape(item).0;
        placed.push((item, at, w));
        x = at + w;
        previous = Some(item);
        spacers = 0;
    }
    // Spacers at the very end follow the last control.
    let first = placed.len() - spacers;
    let mut at = x + if previous.is_some() { GAP } else { 0.0 };
    for (_, sx, sw) in placed[first..].iter_mut() {
        *sw = spacer;
        *sx = at;
        at += spacer;
    }
    // The last spacer takes the slack: what follows it moves to the right
    // edge, and stays there when the row is too crowded, as Zoom and the
    // sidebar button do while the rest goes into the overflow menu.
    let end = placed.iter().map(|(_, x, w)| x + w).fold(left, f32::max);
    let right = width
        - if row.last() == Some(&Item::Stylesheets) {
            5.0
        } else {
            EDGE
        };
    if let Some(stretch) = row.iter().rposition(|&item| item == Item::Spacer) {
        let shift = right - end;
        for p in &mut placed[stretch + 1..] {
            p.1 += shift;
        }
        let next = placed.get(stretch + 1).map_or(right, |p| p.1);
        placed[stretch].2 = (next - placed[stretch].1).max(0.0);
    }
    placed
        .into_iter()
        .map(|(item, x, w)| {
            let (_, y, h) = shape(item);
            let r = if main_tool(item) {
                crate::toolbar::cell_at(x, top + y)
            } else {
                Rect::new(x, top + y, w, h)
            };
            (item, r)
        })
        .collect()
}

/// A live row as the window shows it.
pub struct LiveRow {
    /// The controls and spacers on show, where they are drawn and clicked.
    pub items: Vec<(Item, Rect)>,
    /// The button for the controls that do not fit, and those controls.
    pub overflow: Option<Rect>,
    pub hidden: Vec<Item>,
    /// Each shown control's place in the row, and each hidden one's.
    pub places: Vec<usize>,
    pub hidden_places: Vec<usize>,
    /// Where the standard toolbar's group dividers go across the row.
    pub dividers: Vec<f32>,
    /// Where the hairline under the row ends.
    pub rule_end: f32,
    pub height: f32,
}

/// Lays out a live row the way the standard bars do on a window `width`
/// wide. Zoom or the sidebar button after the last spacer stays at the
/// right edge. Like the standard bars, the rest have the width up to it,
/// less a little room (128 points from the edge for Zoom, 32 for the
/// sidebar button), and what does not fit goes into an overflow menu at the
/// end of that width.
pub fn live_row(row: &[Item], top: f32, width: f32) -> LiveRow {
    let bar = row_bar(row);
    let height = row_height(row);
    let all = live_items(row, top, width);
    let stretch = row.iter().rposition(|&item| item == Item::Spacer);
    let pinned = match (stretch, row.last()) {
        (Some(i), Some(Item::Zoom | Item::Stylesheets)) => i + 1,
        _ => row.len(),
    };
    let length = match row.last() {
        Some(Item::Zoom) if pinned < row.len() => all[pinned].1.x - 8.0,
        Some(Item::Stylesheets) if pinned < row.len() => all[pinned].1.x - 3.0,
        _ => width,
    };
    let pad = bars::padding().0;
    // A standard toolbar button measures by its picture, not its backing.
    let body = |item: Item, r: Rect| -> f32 {
        if bar == Bar::Main && matches!(item, Item::Control(Hit::Tool(_))) {
            r.right() - (r.w - crate::toolbar::ICON_W as f32) / 2.0
        } else {
            r.right()
        }
    };
    let crowded = all[..pinned]
        .iter()
        .filter(|(item, _)| *item != Item::Spacer)
        .any(|&(item, r)| body(item, r) > length - pad);
    let overflow = crowded.then(|| {
        Rect::new(
            (length - pad - OVERFLOW_W).max(0.0),
            top,
            OVERFLOW_W,
            height - 1.0,
        )
    });
    let cutoff = overflow.map_or(f32::INFINITY, |r| r.x - 4.0);
    let mut items = Vec::new();
    let mut hidden = Vec::new();
    let mut places = Vec::new();
    let mut hidden_places = Vec::new();
    for (i, &(item, r)) in all.iter().enumerate() {
        if i < pinned && item != Item::Spacer && body(item, r) > cutoff {
            hidden.push(item);
            hidden_places.push(i);
        } else {
            items.push((item, r));
            places.push(i);
        }
    }
    let dividers = if bar == Bar::Main {
        all.iter()
            .enumerate()
            .filter(|&(i, &(item, r))| {
                // Like the standard toolbar's, clipped only at the end of
                // the width the controls have.
                item == Item::Spacer && Some(i) != stretch && r.x + r.w / 2.0 < length
            })
            .map(|(_, (_, r))| r.x + r.w / 2.0)
            .collect()
    } else {
        Vec::new()
    };
    LiveRow {
        items,
        overflow,
        hidden,
        places,
        hidden_places,
        dividers,
        rule_end: length - pad,
        height,
    }
}

/// The overflow button's width, as on the standard bars.
const OVERFLOW_W: f32 = 24.0;

/// A control being dragged.
#[derive(Clone, Copy, Debug)]
pub struct Drag {
    pub item: Item,
    /// Row, then place in the row, when it came out of the toolbar.
    pub source: Option<(usize, usize)>,
}

/// The most rows a layout can have, and controls in a row.
pub const MAX_ROWS: usize = 8;
const MAX_ITEMS: usize = 64;

/// A control dragged out of a row comes off the toolbar.
pub fn discard_from(rows: &mut Rows, drag: Drag) {
    if let Some((row, i)) = drag.source
        && rows.get(row).is_some_and(|r| i < r.len())
    {
        rows[row].remove(i);
    }
}

/// Puts a dragged control into `row` before place `index`. A control from a
/// row moves; one from the palette is added, unless the row is full or it is
/// one the toolbar has only one of. Says whether it was placed.
pub fn place_in(rows: &mut Rows, drag: Drag, row: usize, mut index: usize) -> bool {
    if row >= rows.len() {
        return false;
    }
    if let Some((from, at)) = drag.source {
        if rows.get(from).is_none_or(|r| at >= r.len()) {
            return false;
        }
        rows[from].remove(at);
        if from == row && at < index {
            index -= 1;
        }
    } else if rows[row].len() >= MAX_ITEMS
        || (unique(drag.item) && rows.iter().flatten().any(|&item| item == drag.item))
    {
        return false;
    }
    let index = index.min(rows[row].len());
    rows[row].insert(index, drag.item);
    true
}

/// Saves a layout as the toolbar every window uses.
pub fn save_rows(rows: &Rows) {
    let text = encode(rows);
    crate::settings::update(|s| {
        s.editable_toolbar = Some(text);
        s.use_standard_toolbar = false;
    });
}

// ----- Editing the toolbar where it is -----

/// The card of controls floats this far from the toolbar and the window's
/// edges.
pub const CARD_MARGIN: f32 = 6.0;
const PANEL_HINT: f32 = 20.0;
/// How far apart the lines of the card's buttons are.
const BUTTON_LINE: f32 = 28.0;
const PANEL_CELL_W: f32 = 30.0;
const PANEL_CELL_H: f32 = 26.0;

/// The toolbar being edited in the document window: the rows are the
/// window's own, and this holds the palette of controls under them and what
/// is being dragged.
#[derive(Clone, Debug)]
pub struct Live {
    pub catalog: Vec<Item>,
    /// The layout to go back to on Cancel: none for the standard toolbar.
    pub saved: Option<Rows>,
    pub drag: Option<Drag>,
    pub pointer: (f32, f32),
    /// The control under the pointer, for its tooltip.
    pub hover: Option<Item>,
    /// The row Delete Row takes away: the last one pressed in.
    pub selected: usize,
    /// How far the controls are scrolled up, when they do not all fit.
    pub scroll: f32,
}

thread_local! {
    /// Whether a window is editing the toolbar. Only one may at a time,
    /// and Settings > Toolbar > Reset Toolbar waits until it is done.
    static EDITING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether a window is editing the toolbar now.
pub fn editing() -> bool {
    EDITING.with(|e| e.get())
}

/// Note that a window has started (or stopped) editing the toolbar.
pub fn set_editing(on: bool) {
    EDITING.with(|e| e.set(on));
}

impl Live {
    pub fn new(saved: Option<Rows>) -> Self {
        Live {
            catalog: catalog(),
            saved,
            drag: None,
            pointer: (-1.0, -1.0),
            hover: None,
            selected: 0,
            scroll: 0.0,
        }
    }

    fn columns(width: f32) -> usize {
        (((width - 2.0 * EDGE) / PANEL_CELL_W) as usize).max(1)
    }

    /// The height of the controls, all of them, in a card `width` wide.
    fn tiles_height(&self, width: f32) -> f32 {
        self.catalog.len().div_ceil(Self::columns(width)) as f32 * PANEL_CELL_H
    }

    /// The palette's height in a window `width` wide, with every control in
    /// view.
    pub fn panel_height(&self, width: f32) -> f32 {
        Self::buttons_height(width) + PANEL_HINT + self.tiles_height(width) + 8.0
    }

    /// The least height the palette is given in a card `width` wide: its
    /// buttons, the hint and one row of controls, so Done and Cancel are
    /// always in reach.
    pub fn least_height(width: f32) -> f32 {
        Self::buttons_height(width) + PANEL_HINT + PANEL_CELL_H + 8.0
    }

    /// The height the card's buttons take in a card `width` wide: one line,
    /// or more where they do not fit side by side.
    fn buttons_height(width: f32) -> f32 {
        let lines = Self::button_places(Rect::new(0.0, 0.0, width, 0.0))
            .last()
            .map_or(1.0, |(_, _, r)| (r.y - 6.0) / BUTTON_LINE + 1.0);
        2.0 + lines * BUTTON_LINE
    }

    /// Where the controls show in `card`: under the buttons and the hint.
    /// They scroll within it when the card is too short for them all.
    fn tiles_area(card: Rect) -> Rect {
        let top = card.y + Self::buttons_height(card.w) + PANEL_HINT;
        Rect::new(card.x, top, card.w, (card.bottom() - 4.0 - top).max(0.0))
    }

    /// How far the controls can scroll in `card`: none when they all fit.
    fn max_scroll(&self, card: Rect) -> f32 {
        (self.tiles_height(card.w) - Self::tiles_area(card).h).max(0.0)
    }

    /// The scroll in use: as far as asked, but no further than `card` needs,
    /// since the window can have grown since.
    fn offset(&self, card: Rect) -> f32 {
        self.scroll.clamp(0.0, self.max_scroll(card))
    }

    /// Scroll the controls in `card` by a wheel or trackpad's `dy`.
    pub fn scroll_by(&mut self, card: Rect, dy: f32) {
        self.scroll = (self.offset(card) - dy).clamp(0.0, self.max_scroll(card));
    }

    /// Each control in the palette in view, by place in the catalog, where
    /// it is drawn and picked up in the `card` they sit on. A control
    /// scrolled out of view is left out, so it cannot be picked up.
    pub fn palette_tiles(&self, card: Rect) -> Vec<(usize, Rect)> {
        let columns = Self::columns(card.w);
        let area = Self::tiles_area(card);
        let top = area.y - self.offset(card);
        (0..self.catalog.len())
            .map(|i| {
                let x = card.x + EDGE + (i % columns) as f32 * PANEL_CELL_W;
                let y = top + (i / columns) as f32 * PANEL_CELL_H;
                (
                    i,
                    Rect::new(x + 1.0, y + 1.0, PANEL_CELL_W - 2.0, PANEL_CELL_H - 2.0),
                )
            })
            .filter(|(_, r)| r.bottom() > area.y && r.y < area.bottom())
            .collect()
    }

    /// The scroll bar's thumb, shown only while the controls do not all fit.
    fn scroll_thumb(&self, card: Rect) -> Option<Rect> {
        let max = self.max_scroll(card);
        if max <= 0.0 {
            return None;
        }
        let area = Self::tiles_area(card);
        let track = (area.h - 4.0).max(0.0);
        let h = (track * area.h / self.tiles_height(card.w)).clamp(16.0_f32.min(track), track);
        let y = area.y + 2.0 + (track - h) * self.offset(card) / max;
        Some(Rect::new(card.right() - 9.0, y, 5.0, h))
    }

    /// The card's buttons: id, label and place, from its right edge. Those
    /// that do not fit beside the others go on a line below, so in a narrow
    /// window none is cut off; Done and Cancel stay on the first.
    pub fn buttons(&self, card: Rect) -> Vec<(&'static str, &'static str, Rect)> {
        Self::button_places(card)
    }

    fn button_places(card: Rect) -> Vec<(&'static str, &'static str, Rect)> {
        let all = [
            ("done", "Done", 56.0),
            ("cancel", "Cancel", 62.0),
            ("clear", "Clear", 52.0),
            ("default", "Load Default", 94.0),
            ("delete_row", "Delete Row", 78.0),
            ("add_row", "Add Row", 68.0),
        ];
        let right = card.right() - EDGE;
        let (mut x, mut y) = (right, card.y + 6.0);
        all.into_iter()
            .map(|(id, text, w)| {
                if x - w < card.x + EDGE && x < right {
                    (x, y) = (right, y + BUTTON_LINE);
                }
                x -= w;
                let r = Rect::new(x, y, w, 22.0);
                x -= 6.0;
                (id, text, r)
            })
            .collect()
    }

    /// Draws the card with its buttons and controls and, while one is being
    /// dragged, the control under the pointer.
    pub fn draw_panel(&self, c: &mut Canvas, label: &mut Label, card: Rect) {
        c.panel_shadow(card, 9.0);
        round_rect(c, card, 9.0, bars::line_color());
        round_rect(c, card.inset(1.0), 8.0, bars::background());
        for (id, text, r) in self.buttons(card) {
            crate::dialog::draw_push_button(c, label, r, text, id == "done", false, true);
        }
        label.draw(
            c,
            LabelFont::new(FONT, 11.0, false),
            card.x + EDGE,
            card.y + Self::buttons_height(card.w) + 12.0,
            "Drag controls into the toolbar above. Drag one out of it to remove it.",
            0x6E6E73,
        );
        let clip = c.set_clip(Self::tiles_area(card));
        for (i, r) in self.palette_tiles(card) {
            round_rect(c, r, 3.0, bars::hover_color());
            preview_item(c, label, self.catalog[i], r);
        }
        c.restore_clip(clip);
        if let Some(thumb) = self.scroll_thumb(card) {
            round_rect(c, thumb, 2.5, 0xA1A1A6);
        }
        if let Some(drag) = self.drag {
            let w = 48.0;
            let h = 25.0;
            let x = (self.pointer.0 + 8.0).clamp(0.0, (card.right() + CARD_MARGIN - w).max(0.0));
            let tile = Rect::new(x, self.pointer.1 - h - 4.0, w, h);
            round_rect(c, tile, 5.0, 0x1674D5);
            round_rect(c, tile.inset(1.0), 4.0, bars::background());
            preview_item(c, label, drag.item, tile.inset(2.0));
        }
    }
}

/// Controls the toolbar has only one of: the fields and pop-ups.
fn unique(item: Item) -> bool {
    matches!(
        item,
        Item::Zoom
            | Item::Control(Hit::FontPopup | Hit::SizePopup | Hit::ColorPopup | Hit::StylePopup)
    )
}

fn preview_item(c: &mut Canvas, label: &mut Label, item: Item, rect: Rect) {
    let text = match item {
        Item::Zoom => "Zoom",
        Item::Stylesheets => {
            draw_styles_icon(c, rect, false);
            return;
        }
        Item::Spacer => "↔",
        Item::Control(Hit::FontPopup) => "Font",
        Item::Control(Hit::SizePopup) => "Size",
        Item::Control(Hit::ColorPopup) => "Color",
        Item::Control(Hit::StylePopup) => "Style",
        Item::Control(hit) => {
            let clip = c.set_clip(rect);
            bars::draw_preview_control(c, label, rect, hit);
            c.restore_clip(clip);
            return;
        }
    };
    let clip = c.set_clip(rect);
    let width = label.width(FONT, 11.0, false, text);
    label.draw(
        c,
        LabelFont::new(FONT, 11.0, false),
        rect.x + (rect.w - width) / 2.0,
        rect.y + 15.0,
        text,
        0x3A3A3A,
    );
    c.restore_clip(clip);
}

pub fn draw_styles_icon(c: &mut Canvas, r: Rect, active: bool) {
    if active {
        round_rect(c, r, 4.0, bars::pressed_color());
    }
    let icon = Rect::new(
        r.x + (r.w - 14.0) / 2.0,
        r.y + (r.h - 11.0) / 2.0,
        14.0,
        11.0,
    );
    c.frame(icon, 0x505058);
    c.vline(icon.right() - 5.0, icon.y, icon.bottom(), 0x505058);
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOLD: Item = Item::Control(Hit::Bold);
    const ITALIC: Item = Item::Control(Hit::Italic);
    const NEW: Item = Item::Control(Hit::Tool("New"));

    #[test]
    fn saved_layouts_read_back_and_ignore_what_they_do_not_know() {
        let rows = vec![
            vec![Item::Control(Hit::Bold), Item::Zoom],
            vec![],
            vec![Item::Spacer, Item::Control(Hit::Tool("Save"))],
        ];
        let text = encode(&rows);
        let settings = crate::settings::Settings {
            editable_toolbar: Some(text),
            use_standard_toolbar: true,
            ..Default::default()
        };
        let loaded = crate::settings::Settings::from_text(&settings.to_text());
        assert!(loaded.use_standard_toolbar);
        assert_eq!(decode(loaded.editable_toolbar.as_deref().unwrap()), rows);
        assert!(decode(&encode(&[])).is_empty());
        // Unknown names are skipped, and a long list is cut to the limits.
        assert_eq!(decode("bold|nonsense|tool:Nothing"), [vec![BOLD]]);
        let long = vec!["bold"; 100].join("|");
        let many = vec![long.as_str(); 20].join(";");
        let rows = decode(&many);
        assert_eq!(rows.len(), MAX_ROWS);
        assert!(rows.iter().all(|r| r.len() == MAX_ITEMS));
    }

    #[test]
    fn the_last_spacer_pushes_what_follows_it_to_the_right_edge() {
        let row = [BOLD, Item::Spacer, BOLD, Item::Spacer, Item::Zoom];
        let items = live_items(&row, 0.0, 800.0);
        // The first spacer keeps its width; the last takes up the slack.
        assert_eq!(items[1].1.w, SPACER_W);
        assert!(items[3].1.w > SPACER_W);
        assert!((items[4].1.right() - (800.0 - EDGE)).abs() < 0.01);
        // With no room to spare, the stretching spacer closes up and the
        // overflow takes over.
        let narrow = live_items(&row, 0.0, 100.0);
        assert_eq!(narrow[1].1.w, SPACER_W);
        assert_eq!(narrow[3].1.w, 0.0);
        assert!(live_row(&row, 0.0, 100.0).overflow.is_some());
        assert!(live_row(&row, 0.0, 800.0).overflow.is_none());
        // Zoom after the last spacer stays at the right edge however
        // crowded the row, and the rest goes into the overflow menu.
        let crowded = live_row(&row, 0.0, 200.0);
        assert_eq!(crowded.hidden, [BOLD]);
        let zoom = crowded.items.last().unwrap();
        assert_eq!(zoom.0, Item::Zoom);
        assert!((zoom.1.right() - (200.0 - EDGE)).abs() < 0.01);
    }

    #[test]
    fn the_starting_layout_looks_like_the_standard_toolbar() {
        let before = crate::settings::get();
        crate::settings::update(|s| {
            s.editable_toolbar = None;
            s.use_standard_toolbar = false;
            s.paragraph_toolbar_tabs = false;
        });
        let rows = defaults();
        let width = 1400.0;
        assert_eq!(
            rows.iter().map(|r| row_bar(r)).collect::<Vec<_>>(),
            [Bar::Main, Bar::Formatting, Bar::Paragraph]
        );
        assert_eq!(row_height(&rows[0]), crate::toolbar::thickness(false));
        assert_eq!(row_height(&rows[1]), bars::formatting_toolbar_height());

        // The standard toolbar's pictures, 34 points apart with a 15 point
        // gap and a divider between groups.
        let (left, pad) = bars::padding();
        let pictures: Vec<f32> = live_items(&rows[0], 0.0, width)
            .into_iter()
            .filter(|(item, _)| matches!(item, Item::Control(_)))
            .map(|(_, cell)| cell.x + (cell.w - crate::toolbar::ICON_W as f32) / 2.0)
            .collect();
        let mut x = left;
        let mut expected = Vec::new();
        let mut dividers = Vec::new();
        for (i, (_, group)) in crate::toolbar::default_pictures().enumerate() {
            if group && i > 0 {
                x += crate::toolbar::group_gap();
                dividers.push(x - crate::toolbar::group_gap() / 2.0);
            }
            expected.push(x);
            x += crate::toolbar::pitch();
        }
        assert_eq!(pictures, expected);
        assert_eq!(live_row(&rows[0], 0.0, width).dividers, dividers);
        let cell = live_items(&rows[0], 0.0, width)[0].1;
        assert_eq!(cell.y, pad - 4.0);

        // Zoom and the sidebar button where the standard bars put them.
        let zoom = live_items(&rows[0], 0.0, width).last().unwrap().1;
        assert_eq!(zoom, Rect::new(width - 112.0 - 8.0, 3.0, 112.0, 27.0));
        let styles = live_items(&rows[1], 0.0, width).last().unwrap().1;
        assert_eq!(styles.x, width - 29.0);
        assert_eq!(styles.w, 24.0);

        // The formatting and paragraph controls just where those bars have them.
        let [formatting, paragraph] = bars::default_layout();
        for (row, standard) in [(&rows[1], formatting), (&rows[2], paragraph)] {
            let live: Vec<(Hit, Rect)> = live_items(row, 0.0, width)
                .into_iter()
                .filter_map(|(item, r)| match item {
                    Item::Control(hit) => Some((hit, r)),
                    _ => None,
                })
                .collect();
            assert_eq!(live, standard);
        }
        crate::settings::update(|s| *s = before);
    }

    #[test]
    fn every_control_has_a_picture() {
        let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
            return;
        };
        let mut cache = quill_layout::GlyphCache::new();
        let mut label = Label {
            fonts: &mut fonts,
            cache: &mut cache,
        };
        let under = 0xECECEC;
        for item in catalog() {
            let (w, h) = (60u32, 50u32);
            let mut pixels = vec![under; (w * h) as usize];
            let mut c = Canvas::new(&mut pixels, w, h, 2.0);
            round_rect(
                &mut c,
                Rect::new(0.0, 0.0, 30.0, 25.0),
                3.0,
                bars::hover_color(),
            );
            preview_item(&mut c, &mut label, item, Rect::new(0.0, 0.0, 30.0, 25.0));
            let inked = pixels
                .iter()
                .filter(|&&p| p != under && p != bars::hover_color())
                .count();
            assert!(inked > 4, "{item:?} draws nothing");
        }
    }

    #[test]
    fn a_control_from_the_palette_goes_where_it_is_dropped() {
        let mut rows: Rows = vec![vec![BOLD], vec![]];
        let drag = Drag {
            item: ITALIC,
            source: None,
        };
        assert!(place_in(&mut rows, drag, 0, 0));
        assert_eq!(rows[0], [ITALIC, BOLD]);
        assert!(place_in(&mut rows, drag, 1, 99));
        assert_eq!(rows[1], [ITALIC]);
        assert!(!place_in(&mut rows, drag, 5, 0));
    }

    #[test]
    fn fields_and_pop_ups_are_never_doubled() {
        let font = Item::Control(Hit::FontPopup);
        let mut rows: Rows = vec![vec![font], vec![]];
        assert!(!place_in(
            &mut rows,
            Drag {
                item: font,
                source: None
            },
            1,
            0
        ));
        assert!(rows[1].is_empty());
    }

    #[test]
    fn a_control_moves_within_its_row_and_between_rows() {
        let mut rows: Rows = vec![vec![BOLD, ITALIC, NEW], vec![]];
        // First to the end of its row: the place counts the one it leaves.
        let first = Drag {
            item: BOLD,
            source: Some((0, 0)),
        };
        assert!(place_in(&mut rows, first, 0, 3));
        assert_eq!(rows[0], [ITALIC, NEW, BOLD]);
        let last = Drag {
            item: BOLD,
            source: Some((0, 2)),
        };
        assert!(place_in(&mut rows, last, 1, 0));
        assert_eq!(rows[0], [ITALIC, NEW]);
        assert_eq!(rows[1], [BOLD]);
    }

    #[test]
    fn a_control_dragged_out_of_its_row_comes_off_the_toolbar() {
        let mut rows: Rows = vec![vec![BOLD, ITALIC]];
        discard_from(
            &mut rows,
            Drag {
                item: BOLD,
                source: Some((0, 0)),
            },
        );
        assert_eq!(rows[0], [ITALIC]);
        // One from the palette, or from a place that is gone, changes nothing.
        discard_from(
            &mut rows,
            Drag {
                item: BOLD,
                source: None,
            },
        );
        discard_from(
            &mut rows,
            Drag {
                item: BOLD,
                source: Some((0, 7)),
            },
        );
        assert_eq!(rows[0], [ITALIC]);
        let mut rows: Rows = vec![vec![BOLD]];
        let gone = Drag {
            item: ITALIC,
            source: Some((0, 4)),
        };
        assert!(!place_in(&mut rows, gone, 0, 0));
        assert_eq!(rows[0], [BOLD]);
    }

    #[test]
    fn a_row_holds_no_more_than_the_limit() {
        let mut rows: Rows = vec![vec![BOLD; MAX_ITEMS]];
        assert!(!place_in(
            &mut rows,
            Drag {
                item: ITALIC,
                source: None
            },
            0,
            0
        ));
        assert_eq!(rows[0].len(), MAX_ITEMS);
    }

    #[test]
    fn the_palette_and_buttons_fit_the_window_at_any_width() {
        let live = Live::new(None);
        for width in [320.0, 600.0, 1400.0] {
            let height = live.panel_height(width);
            let card = Rect::new(6.0, 100.0, width, height);
            let tiles = live.palette_tiles(card);
            assert_eq!(tiles.len(), live.catalog.len());
            for (_, r) in &tiles {
                assert!(r.x >= card.x && r.right() <= card.right());
                assert!(r.y >= 100.0 && r.bottom() <= 100.0 + height);
            }
            // No two tiles share a place.
            for (i, (_, a)) in tiles.iter().enumerate() {
                assert!(tiles[i + 1..].iter().all(|(_, b)| a.x != b.x || a.y != b.y));
            }
        }
        assert!(live.panel_height(320.0) > live.panel_height(1400.0));
        let card = Rect::new(6.0, 0.0, 700.0, 80.0);
        for (_, _, r) in live.buttons(card) {
            assert!(r.x >= card.x && r.right() <= card.right());
        }
    }

    #[test]
    fn a_shown_control_knows_its_place_in_the_row() {
        let row = [BOLD, Item::Spacer, BOLD, Item::Spacer, Item::Zoom];
        let live = live_row(&row, 0.0, 200.0);
        assert_eq!(live.hidden, [BOLD]);
        assert_eq!(live.hidden_places, [2]);
        assert_eq!(live.places.len(), live.items.len());
        assert!(live.places.windows(2).all(|p| p[0] < p[1]));
        assert_eq!(live.places.last(), Some(&4));
        let wide = live_row(&row, 0.0, 800.0);
        assert_eq!(wide.places, [0, 1, 2, 3, 4]);
        assert!(wide.hidden_places.is_empty());
    }

    #[test]
    fn saving_a_layout_makes_it_the_toolbar_for_every_window() {
        let before = crate::settings::get();
        crate::settings::update(|s| s.use_standard_toolbar = true);
        save_rows(&vec![vec![BOLD]]);
        assert_eq!(current(), Some(vec![vec![BOLD]]));
        crate::settings::update(|s| s.use_standard_toolbar = true);
        assert_eq!(current(), None);
        crate::settings::update(|s| *s = before);
    }
}
