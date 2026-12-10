//! The color palette: a row of standard colors and a row of custom ones
//! (the colors saved in Preferences, then the document's own), as in a
//! drawing program. Double-clicking a color opens an editor with a slider and a
//! number for each of red, green and blue, and an HTML color code, so the
//! exact color can be set (and written down).

use crate::canvas::Rect;
use crate::dialog::{Dialog, PopItem, Popout};
use quill_core::Document;
use quill_core::props::Rgb;
use std::cell::RefCell;

/// The standard colors, in the order they are shown: grays, then the
/// bright colors (the original's eight are all here), then three dark ones.
pub const STANDARD: [Rgb; 16] = [
    Rgb(0x000000),
    Rgb(0x404040),
    Rgb(0x808080),
    Rgb(0xC0C0C0),
    Rgb(0xFFFFFF),
    Rgb(0xFF0000),
    Rgb(0xFF8000),
    Rgb(0xFFFF00),
    Rgb(0x00FF00),
    Rgb(0x00FFFF),
    Rgb(0x0000FF),
    Rgb(0x8000FF),
    Rgb(0xFF00FF),
    Rgb(0x800000),
    Rgb(0x008000),
    Rgb(0x000080),
];

/// How many boxes each row of colors shows at least. The custom row has
/// this many even when it has fewer colors, as empty boxes.
pub const SLOTS: usize = 16;

/// How many of the document's own colors the custom row shows after the
/// saved ones, so they still show when Preferences saves many colors.
pub const DOC_COLORS: usize = 64;

/// The most colors the custom row holds: every saved color and the
/// document's own.
pub const MAX_CUSTOM: usize = crate::settings::MAX_NAMED_COLORS + DOC_COLORS;

/// The palette uses two airy rows of eight colors instead of one long strip.
const BOX: f32 = 24.0;
const GAP: f32 = 6.0;
const PITCH: f32 = BOX + GAP;
const COLS: usize = 8;
const GRID_W: f32 = COLS as f32 * BOX + (COLS - 1) as f32 * GAP;
const GRID_H: f32 = BOX + PITCH;

/// Past four rows of eight, the custom colors get smaller boxes, sixteen to
/// a row in the same width, so a long list of saved colors stays in reach.
const WIDE_COLS: usize = 16;
const SMALL_BOX: f32 = 12.0;
const SMALL_PITCH: f32 =
    SMALL_BOX + (GRID_W - WIDE_COLS as f32 * SMALL_BOX) / (WIDE_COLS - 1) as f32;

/// How a row of boxes is laid out.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Grid {
    cols: usize,
    rows: usize,
    size: f32,
    pitch: f32,
}

impl Grid {
    const STANDARD: Grid = Grid {
        cols: COLS,
        rows: 2,
        size: BOX,
        pitch: PITCH,
    };

    /// Room for `n` custom colors: two rows at least, whole rows always.
    /// The small boxes start with as many rows as fill the height of four
    /// big ones, so the palette never gets shorter as colors are added.
    fn custom(n: usize) -> Grid {
        let n = n.max(SLOTS);
        if n <= 4 * COLS {
            Grid {
                rows: n.div_ceil(COLS),
                ..Grid::STANDARD
            }
        } else {
            Grid {
                cols: WIDE_COLS,
                rows: n.div_ceil(WIDE_COLS).max(2 * 4),
                size: SMALL_BOX,
                pitch: SMALL_PITCH,
            }
        }
    }

    fn len(&self) -> usize {
        self.cols * self.rows
    }

    fn height(&self) -> f32 {
        self.rows as f32 * self.pitch - (self.pitch - self.size)
    }

    /// Box `i`, with the grid's top left at (`x`, `y`).
    fn rect(&self, i: usize, x: f32, y: f32) -> Rect {
        Rect::new(
            x + (i % self.cols) as f32 * self.pitch,
            y + (i / self.cols) as f32 * self.pitch,
            self.size,
            self.size,
        )
    }
}

/// "#RRGGBB".
pub fn hex(c: Rgb) -> String {
    format!("#{:06X}", c.0 & 0xFF_FFFF)
}

/// A color as an HTML color code: "#RRGGBB" or "RRGGBB", or the short
/// "#RGB".
pub fn parse_hex(text: &str) -> Option<Rgb> {
    let t = text.trim().trim_start_matches('#');
    if !t.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match t.len() {
        6 => Rgb::from_hex(t),
        3 => {
            let v = u32::from_str_radix(t, 16).ok()?;
            let (r, g, b) = ((v >> 8) & 0xF, (v >> 4) & 0xF, v & 0xF);
            Some(Rgb(((r * 17) << 16) | ((g * 17) << 8) | (b * 17)))
        }
        _ => None,
    }
}

/// One box of the palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Standard(usize),
    Custom(usize),
}

#[derive(Clone, Debug)]
pub struct PaletteState {
    /// The color chosen now.
    pub current: Rgb,
    pub selected: Option<Slot>,
    /// The custom colors: the saved ones in Preferences order, then the
    /// document's own. One made while the palette is open goes first.
    pub custom: Vec<Rgb>,
    /// How the custom boxes are laid out, fixed while the palette is open.
    grid: Grid,
}

thread_local! {
    /// Colors edited from the Character dialog's pop-out. They wait for
    /// the dialog's OK, so its Cancel leaves the custom colors as they were.
    static PENDING: RefCell<Vec<(Target, Rgb)>> = const { RefCell::new(Vec::new()) };
}

impl PaletteState {
    /// The palette on `start`, with the saved colors, the colors `doc` uses,
    /// and any edits waiting for their dialog's OK. With no color set, no
    /// box is marked, and Edit starts from black.
    pub fn new(start: Option<Rgb>, doc: &Document) -> PaletteState {
        let mut custom = custom_colors(doc);
        PENDING.with_borrow(|pending| {
            for &(target, new) in pending {
                place_edit(&mut custom, target, new);
            }
        });
        let current = start.unwrap_or(Rgb::BLACK);
        let grid = Grid::custom(custom.len());
        let mut st = PaletteState {
            current,
            selected: None,
            custom,
            grid,
        };
        st.selected = start.and_then(|c| st.slot_of(c));
        st
    }

    fn slot_of(&self, c: Rgb) -> Option<Slot> {
        STANDARD
            .iter()
            .position(|s| *s == c)
            .map(Slot::Standard)
            .or_else(|| self.custom.iter().position(|s| *s == c).map(Slot::Custom))
    }

    fn color_at(&self, slot: Slot) -> Option<Rgb> {
        match slot {
            Slot::Standard(i) => STANDARD.get(i).copied(),
            Slot::Custom(i) => self.custom.get(i).copied(),
        }
    }
}

/// Where an edited color goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// Over this custom color, which was `Rgb` and changes wherever it is used.
    Replace(usize, Rgb),
    /// Added to the custom colors.
    Add,
    /// The replacement palette's working color.
    Replacement,
    /// Applied to the selected text, from the toolbar's palette.
    Text,
}

/// What the Edit button, or a double-click on `slot`, starts from, and
/// where the result goes.
pub fn edit_of(st: &PaletteState, slot: Option<Slot>) -> (Rgb, Target) {
    match slot.or(st.selected) {
        Some(Slot::Custom(i)) if i < st.custom.len() => {
            (st.custom[i], Target::Replace(i, st.custom[i]))
        }
        Some(Slot::Standard(i)) => (STANDARD[i], Target::Add),
        _ => (st.current, Target::Add),
    }
}

// ----- The pop-out -----

const STD_IDS: [&str; SLOTS] = [
    "std0", "std1", "std2", "std3", "std4", "std5", "std6", "std7", "std8", "std9", "std10",
    "std11", "std12", "std13", "std14", "std15",
];
/// The pop-out's custom boxes: "cus0" to the last one the row can hold.
/// Pop-out ids live as long as the program, so they are made once.
fn cus_ids() -> &'static [&'static str] {
    static IDS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    IDS.get_or_init(|| {
        let most = Grid::custom(MAX_CUSTOM).len();
        (0..most)
            .map(|i| &*Box::leak(format!("cus{i}").into_boxed_str()))
            .collect()
    })
}

pub(crate) const SELECTED_SWATCH: u32 = 0x5E82B5;

/// The palette for the color to put in place of `old`, which it leaves out.
pub fn replacement_dialog(doc: &Document, old: Rgb) -> crate::dialog::Dialog {
    let mut st = PaletteState::new(Some(Rgb::BLACK), doc);
    st.custom.retain(|&c| c != old);
    let pop = popout(&st, "");
    let y = pop.size.1 - 36.0;
    let mut dialog = crate::dialog::Dialog::new("Replace Color", pop.size.0, pop.size.1 + 34.0);
    for item in pop.items {
        let r = item.rect;
        if let Some(rgb) = item.rgb {
            dialog.swatch_button(item.id, r.x, r.y, r.w, r.h, rgb);
        } else if !item.framed && !item.label.is_empty() {
            dialog.text(item.label, r.x, r.y);
        }
    }
    dialog.swatch_button("replacement", 12.0, y, 26.0, 20.0, 0);
    dialog.text_as("replacement_hex", "#000000", 46.0, y + 3.0);
    dialog.button(
        "new_color",
        "More Colors…",
        pop.size.0 - 128.0,
        y,
        116.0,
        false,
    );
    dialog.action_buttons(&[("cancel", "Cancel", 68.0, false), ("ok", "OK", 68.0, true)]);
    dialog
}

/// The pop-out beside a color control: the standard colors, the custom
/// ones under them, and a More Colors… button, the color now chosen marked.
/// A Delete button takes the custom color chosen out of the palette. Every
/// color palette in Quill is this one pop-out, so they all behave alike.
pub fn popout(st: &PaletteState, anchor: &'static str) -> Popout {
    const PAD: f32 = 12.0;
    // The buttons move down as the custom grid grows.
    let dy = st.grid.height() - GRID_H;
    let mut items = Vec::new();
    for (id, label, y) in [
        ("standard_label", "Standard colors", PAD),
        ("custom_label", "Recent and document colors", PAD + 84.0),
    ] {
        items.push(PopItem {
            id,
            rect: crate::canvas::Rect::new(PAD, y, GRID_W, 18.0),
            rgb: None,
            selected: false,
            label,
            framed: false,
            tip: None,
            enabled: false,
        });
    }
    for (standard, y, grid) in [
        (true, PAD + 22.0, Grid::STANDARD),
        (false, PAD + 106.0, st.grid),
    ] {
        for i in 0..grid.len() {
            let (id, slot) = if standard {
                (STD_IDS.get(i).copied().unwrap_or(""), Slot::Standard(i))
            } else {
                (cus_ids().get(i).copied().unwrap_or(""), Slot::Custom(i))
            };
            items.push(PopItem {
                id,
                rect: grid.rect(i, PAD, y),
                rgb: st.color_at(slot).map(|c| c.0),
                selected: st.selected == Some(slot),
                label: "",
                framed: false,
                tip: st.color_at(slot).map(tip),
                enabled: true,
            });
        }
    }
    let y = PAD + 174.0 + dy;
    items.push(PopItem {
        id: "edit",
        rect: crate::canvas::Rect::new(PAD, y, 116.0, 24.0),
        rgb: None,
        selected: false,
        label: "More Colors…",
        framed: true,
        tip: None,
        enabled: true,
    });
    items.push(PopItem {
        id: "delete_color",
        rect: crate::canvas::Rect::new(PAD + 124.0, y, 72.0, 24.0),
        rgb: None,
        selected: false,
        label: "Delete",
        framed: true,
        tip: Some("Delete the custom color chosen".to_string()),
        enabled: deletable(st).is_some(),
    });
    Popout {
        anchor,
        size: (GRID_W + 2.0 * PAD, y + 24.0 + PAD),
        items,
    }
}

/// The toolbar's Font Color pop-out. Choosing a box previews the color.
/// New…, Edit… and Delete are on the first row, Cancel and OK on the
/// second. OK keeps the marked color.
pub fn tool_popout(st: &PaletteState, anchor: &'static str) -> Popout {
    const PAD: f32 = 12.0;
    let mut pop = popout(st, anchor);
    pop.items
        .retain(|it| it.id != "edit" && it.id != "delete_color");
    let y = PAD + 174.0 + (st.grid.height() - GRID_H);
    let at = |x, y, w| crate::canvas::Rect::new(x, y, w, 22.0);
    let button = |id, label, rect, tip: Option<&str>, enabled| PopItem {
        id,
        rect,
        rgb: None,
        selected: false,
        label,
        framed: true,
        tip: tip.map(str::to_string),
        enabled,
    };
    let editable = matches!(edit_of(st, None).1, Target::Replace(..));
    let row2 = y + 30.0;
    // The buttons that work on a color sit under the boxes; Cancel and
    // OK, which end the palette, are at the bottom right.
    pop.items.extend([
        button(
            "new_color",
            "New\u{2026}",
            at(PAD, y, 58.0),
            Some("Make a color and add it to the palette"),
            true,
        ),
        button(
            "edit_color",
            "Edit\u{2026}",
            at(PAD + 64.0, y, 58.0),
            Some("Change the custom color chosen, wherever it is used"),
            editable,
        ),
        button(
            "delete_color",
            "Delete",
            at(PAD + 128.0, y, 64.0),
            Some("Delete the custom color chosen"),
            deletable(st).is_some(),
        ),
        button(
            "cancel",
            "Cancel",
            at(PAD + GRID_W - 140.0, row2, 66.0),
            None,
            true,
        ),
        button("ok", "OK", at(PAD + GRID_W - 66.0, row2, 66.0), None, true),
    ]);
    pop.size = (GRID_W + 2.0 * PAD, row2 + 22.0 + PAD);
    pop
}

/// Marks the box holding `c`, as if it were pressed.
pub fn select(st: &mut PaletteState, c: Rgb) {
    if st.slot_of(c).is_none() {
        place_edit(&mut st.custom, Target::Add, c);
        st.grid = Grid::custom(st.custom.len());
    }
    st.current = c;
    st.selected = st.slot_of(c);
}

/// What a press on item `id` of a pop-out means to the dialog it is in: a
/// box, or the Edit or Delete button, in the native Mac and Windows dialogs.
#[cfg(any(test, target_os = "macos", windows))]
pub fn pop_outcome(id: &'static str, double: bool) -> Option<crate::dialog::Outcome> {
    use crate::dialog::Outcome;
    match id {
        "edit" => Some(Outcome::Button("edit")),
        "delete_color" => Some(Outcome::Button("delete_color")),
        _ if slot_of_id(id).is_some() => Some(Outcome::Swatch { id, double }),
        _ => None,
    }
}

/// The box a pop-out id names.
pub fn slot_of_id(id: &str) -> Option<Slot> {
    STD_IDS
        .iter()
        .position(|s| *s == id)
        .map(Slot::Standard)
        .or_else(|| cus_ids().iter().position(|s| *s == id).map(Slot::Custom))
}

/// What pressing a box of the pop-out asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// The color of that box was chosen.
    Chose(Rgb),
    /// The box was double-clicked: edit it.
    Edit(Slot),
}

/// A box of the pop-out was pressed. None for an empty custom box.
pub fn pop_swatch(st: &mut PaletteState, id: &str, double: bool) -> Option<Pick> {
    let slot = slot_of_id(id)?;
    let color = st.color_at(slot)?;
    st.selected = Some(slot);
    st.current = color;
    Some(if double {
        Pick::Edit(slot)
    } else {
        Pick::Chose(color)
    })
}

/// The custom row: every color saved in Preferences for every document,
/// in its order, then up to `DOC_COLORS` colors this document uses, less any
/// deleted from the palette. A color made for one document stays with it, in
/// its text.
fn custom_colors(doc: &Document) -> Vec<Rgb> {
    let mut out: Vec<Rgb> = Vec::new();
    crate::settings::with(|s| {
        for &(c, _) in &s.named_colors {
            if !out.contains(&Rgb(c)) {
                out.push(Rgb(c));
            }
        }
    });
    out.truncate(crate::settings::MAX_NAMED_COLORS);
    let most = out.len() + DOC_COLORS;
    let stories = std::iter::once(&doc.main)
        .chain(doc.stored_header_stories())
        .chain([&doc.notes, &doc.annotations]);
    for p in stories.flat_map(|s| &s.paras) {
        for run in p.runs.iter().filter(|r| r.len > 0) {
            let c = run.chp.color;
            if !STANDARD.contains(&c) && !out.contains(&c) && !doc.palette_hidden.contains(&c) {
                out.push(c);
            }
        }
        if out.len() >= most {
            break;
        }
    }
    out.truncate(most);
    out
}

/// What pointing at a box shows: the color's name, or its HTML code.
pub fn tip(c: Rgb) -> String {
    name_of(c)
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| hex(c))
}

/// The color Delete would remove: the custom one chosen. The standard
/// colors stay.
pub fn deletable(st: &PaletteState) -> Option<Rgb> {
    let Some(Slot::Custom(i)) = st.selected else {
        return None;
    };
    st.custom.get(i).copied()
}

/// Whether Preferences saves `c` as one of its colors for every document.
pub fn is_saved(c: Rgb) -> bool {
    crate::settings::with(|s| s.named_colors.iter().any(|(rgb, _)| *rgb == c.0))
}

/// Whether any text in `doc` is in color `c`.
pub fn uses(doc: &Document, c: Rgb) -> bool {
    std::iter::once(&doc.main)
        .chain(doc.stored_header_stories())
        .chain([&doc.notes, &doc.annotations])
        .flat_map(|s| &s.paras)
        .any(|p| p.runs.iter().any(|r| r.len > 0 && r.chp.color == c))
}

/// Take color `c` out of the custom row, and out of the edits waiting
/// for their dialog's OK.
///
/// The row is built again from what Preferences saves and what `doc` uses,
/// so a color that was both stays in the row as the document's own after
/// Preferences lets go of it.
pub fn forget(st: &mut PaletteState, c: Rgb, doc: &Document) {
    drop_edits_of(c);
    let mut custom = custom_colors(doc);
    PENDING.with_borrow(|pending| {
        for &(target, new) in pending {
            place_edit(&mut custom, target, new);
        }
    });
    custom.truncate(st.grid.len());
    st.custom = custom;
    if st.slot_of(st.current).is_none() {
        st.current = Rgb::BLACK;
    }
    st.selected = st.slot_of(st.current);
}

/// The name saved for a color in Preferences, if it has one.
pub fn name_of(c: Rgb) -> Option<String> {
    crate::settings::with(|s| {
        s.named_colors
            .iter()
            .find(|(rgb, _)| *rgb == c.0)
            .map(|(_, name)| name.clone())
    })
}

/// A color edited from the pop-out, held until its dialog's OK.
pub fn hold_edit(target: Target, new: Rgb) {
    PENDING.with_borrow_mut(|pending| pending.push((target, new)));
}

/// The dialog is done: forget the colors edited from it. One that was
/// applied is in the document's text now, and shows from there.
pub fn drop_edits() {
    PENDING.with_borrow_mut(Vec::clear);
}

/// Forget the waiting edits that made color `c`.
pub fn drop_edits_of(c: Rgb) {
    PENDING.with_borrow_mut(|pending| pending.retain(|(_, x)| *x != c));
}

/// Put an edited color where the edit said.
fn place_edit(custom: &mut Vec<Rgb>, target: Target, new: Rgb) {
    match target {
        Target::Replace(i, _) if i < custom.len() => custom[i] = new,
        _ => {
            custom.retain(|c| *c != new);
            custom.insert(0, new);
            custom.truncate(MAX_CUSTOM);
        }
    }
}

// ----- The editor -----

#[derive(Clone, Debug)]
pub struct EditState {
    pub target: Target,
}

const CHANNELS: [(&str, &str, &str, u32); 3] = [
    ("Red:", "r", "r_slider", 16),
    ("Green:", "g", "g_slider", 8),
    ("Blue:", "b", "b_slider", 0),
];

fn parts(c: Rgb) -> [i32; 3] {
    [c.r() as i32, c.g() as i32, c.b() as i32]
}

fn join(v: [i32; 3]) -> Rgb {
    Rgb((v[0].clamp(0, 255) as u32) << 16
        | (v[1].clamp(0, 255) as u32) << 8
        | v[2].clamp(0, 255) as u32)
}

/// The color editor, started on `start`.
pub fn editor(start: Rgb, target: Target) -> (Dialog, EditState) {
    let mut d = Dialog::new("Edit Color", 340.0, 214.0);
    let v = parts(start);
    for (k, (label, field, slider, _)) in CHANNELS.into_iter().enumerate() {
        let y = 16.0 + 30.0 * k as f32;
        d.text(label, 14.0, y + 2.0);
        d.slider(slider, (62.0, y), 200.0, 255, v[k], (0, 0));
        d.field(field, &v[k].to_string(), 274.0, y - 3.0, 52.0);
    }
    d.text("HTML:", 14.0, 112.0);
    d.field("hex", &hex(start), 62.0, 108.0, 90.0);
    d.swatch("before", 176.0, 104.0, 70.0, 36.0, start.0);
    d.swatch("after", 246.0, 104.0, 70.0, 36.0, start.0);
    d.text("Before", 176.0, 146.0);
    d.text("After", 246.0, 146.0);
    d.action_buttons(&[("cancel", "Cancel", 70.0, false), ("ok", "OK", 70.0, true)]);
    d.focus("hex");
    let st = EditState { target };
    refresh(&mut d, start, None);
    (d, st)
}

/// The color the editor shows now.
pub fn edit_color(d: &Dialog) -> Rgb {
    join([
        d.slider_value("r_slider"),
        d.slider_value("g_slider"),
        d.slider_value("b_slider"),
    ])
}

/// Bring the sliders' tracks, the numbers, the HTML code and the "After"
/// box in line with `c`. The field named by `skip` is the one being typed
/// in, and is left alone.
fn refresh(d: &mut Dialog, c: Rgb, skip: Option<&str>) {
    let v = parts(c);
    for (k, (_, field, slider, shift)) in CHANNELS.into_iter().enumerate() {
        let (mut lo, mut hi) = (v, v);
        lo[k] = 0;
        hi[k] = 255;
        let _ = shift;
        d.set_slider(slider, v[k], (join(lo).0, join(hi).0));
        if skip != Some(field) {
            d.set_field(field, &v[k].to_string());
        }
    }
    if skip != Some("hex") {
        d.set_field("hex", &hex(c));
    }
    d.set_swatch("after", c.0);
}

/// A slider moved or a field was typed in.
pub fn edit_changed(_: &mut EditState, d: &mut Dialog, id: &str) {
    match id {
        "r_slider" | "g_slider" | "b_slider" => {
            let c = edit_color(d);
            refresh(d, c, None);
        }
        "r" | "g" | "b" => {
            let Ok(n) = d.field_text(id).trim().parse::<i32>() else {
                return;
            };
            let mut v = parts(edit_color(d));
            let k = CHANNELS.iter().position(|c| c.1 == id).unwrap_or(0);
            v[k] = n.clamp(0, 255);
            refresh(d, join(v), Some(id));
        }
        "hex" => {
            if let Some(c) = parse_hex(&d.field_text("hex")) {
                refresh(d, c, Some("hex"));
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_codes_read_with_or_without_the_hash_and_short() {
        assert_eq!(parse_hex("#FF8000"), Some(Rgb(0xFF8000)));
        assert_eq!(parse_hex("ff8000"), Some(Rgb(0xFF8000)));
        assert_eq!(parse_hex(" #f80 "), Some(Rgb(0xFF8800)));
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("#GG0000"), None);
        assert_eq!(hex(Rgb(0x0A0B0C)), "#0A0B0C");
    }

    #[test]
    fn the_editor_keeps_sliders_numbers_and_code_together() {
        let (mut d, mut st) = editor(Rgb(0x102030), Target::Add);
        assert_eq!(d.field_text("r"), "16");
        assert_eq!(d.field_text("hex"), "#102030");
        // A slider moved.
        d.set_slider("g_slider", 200, (0, 0));
        edit_changed(&mut st, &mut d, "g_slider");
        assert_eq!(d.field_text("g"), "200");
        assert_eq!(d.field_text("hex"), "#10C830");
        assert_eq!(edit_color(&d), Rgb(0x10C830));
        // A number typed.
        d.set_field("b", "255");
        edit_changed(&mut st, &mut d, "b");
        assert_eq!(d.slider_value("b_slider"), 255);
        assert_eq!(d.field_text("hex"), "#10C8FF");
        // An HTML code typed: the others follow, and it stays as typed.
        d.set_field("hex", "#abc");
        edit_changed(&mut st, &mut d, "hex");
        assert_eq!(edit_color(&d), Rgb(0xAABBCC));
        assert_eq!(d.field_text("hex"), "#abc");
        assert_eq!(d.field_text("r"), "170");
        // Nonsense changes nothing.
        d.set_field("r", "x");
        edit_changed(&mut st, &mut d, "r");
        assert_eq!(edit_color(&d), Rgb(0xAABBCC));
    }

    #[test]
    fn editing_starts_from_the_box_chosen() {
        let mut st = PaletteState::new(Some(Rgb(0xFF0000)), &Document::new());
        st.custom = vec![Rgb(0x123456)];
        // Red is a standard color, selected to begin with.
        assert_eq!(st.selected, Some(Slot::Standard(5)));
        // A standard color is edited into a new custom one.
        assert_eq!(
            edit_of(&st, Some(Slot::Standard(2))),
            (Rgb(0x808080), Target::Add)
        );
        // A custom color is changed in place.
        assert_eq!(
            edit_of(&st, Some(Slot::Custom(0))),
            (Rgb(0x123456), Target::Replace(0, Rgb(0x123456)))
        );
        // With no box given, the one selected.
        assert_eq!(edit_of(&st, None), (Rgb(0xFF0000), Target::Add));
    }

    #[test]
    fn an_edited_color_shows_until_its_dialog_is_done() {
        let doc = Document::new();
        let dropped = Rgb(0x0A0B0C);
        hold_edit(Target::Add, dropped);
        assert!(PaletteState::new(None, &doc).custom.contains(&dropped));
        drop_edits();
        assert!(!PaletteState::new(None, &doc).custom.contains(&dropped));
    }

    #[test]
    fn custom_colors_are_the_saved_ones_and_the_documents_own() {
        let mut doc = Document::new();
        let own = Rgb(0x123123);
        let chp = quill_core::CharProps {
            color: own,
            ..doc.styles.get(0).chp
        };
        doc.main.paras[0].insert(0, "Hello", chp);
        crate::settings::update(|s| s.named_colors = vec![(0xFF0000 + 7, "Company".into())]);
        let row = custom_colors(&doc);
        crate::settings::update(|s| s.named_colors.clear());
        assert_eq!(row, [Rgb(0xFF0007), own]);
        assert!(custom_colors(&Document::new()).is_empty());
    }

    /// A document with text in `n` colors of its own.
    fn doc_in_colors(n: u32) -> Document {
        let mut doc = Document::new();
        let base = doc.styles.get(0).chp;
        for i in 0..n {
            let chp = quill_core::CharProps {
                color: Rgb(0x200000 + i),
                ..base
            };
            doc.main.paras[0].insert(i as usize, "x", chp);
        }
        doc
    }

    #[test]
    fn the_custom_grid_grows_to_hold_every_color() {
        assert_eq!(Grid::custom(0), Grid::STANDARD);
        assert_eq!(Grid::custom(17).rows, 3);
        assert_eq!(Grid::custom(32).len(), 32);
        // Past four rows the boxes are smaller, sixteen to a row, in the
        // same width as the standard colors.
        let wide = Grid::custom(33);
        assert_eq!((wide.cols, wide.rows), (WIDE_COLS, 8));
        assert!(wide.height() >= Grid::custom(32).height());
        assert_eq!(Grid::custom(129).rows, 9);
        let last = wide.rect(WIDE_COLS - 1, 0.0, 0.0);
        assert!((last.x + last.w - GRID_W).abs() < 0.01);
        assert!(Grid::custom(MAX_CUSTOM).len() >= MAX_CUSTOM);
    }

    #[test]
    fn every_saved_color_and_the_documents_own_are_in_the_custom_row() {
        let most = crate::settings::MAX_NAMED_COLORS;
        // A color saved twice shows once.
        crate::settings::update(|s| {
            s.named_colors = (0..most as u32)
                .map(|i| (0x100000 + i, String::new()))
                .collect();
            s.named_colors[1].0 = s.named_colors[0].0;
        });
        let doc = doc_in_colors(DOC_COLORS as u32 + 10);
        let row = custom_colors(&doc);
        crate::settings::update(|s| s.named_colors.clear());
        assert_eq!(row.len(), most - 1 + DOC_COLORS);
        assert_eq!(row[..2], [Rgb(0x100000), Rgb(0x100002)]);
        // The document's own follow, up to DOC_COLORS of them.
        assert_eq!(row[most - 1], Rgb(0x200000));
        assert_eq!(row.last(), Some(&Rgb(0x200000 + DOC_COLORS as u32 - 1)));
    }

    #[test]
    fn a_long_custom_row_makes_the_pop_out_taller() {
        let short = PaletteState::new(None, &Document::new());
        let st = PaletteState::new(None, &doc_in_colors(40));
        assert_eq!(st.custom.len(), 40);
        // The last color is there, and the buttons sit below it.
        let pop = popout(&st, "color");
        let boxes: Vec<_> = pop
            .items
            .iter()
            .filter(|i| matches!(slot_of_id(i.id), Some(Slot::Custom(_))))
            .collect();
        assert_eq!(boxes.len(), st.grid.len());
        assert_eq!(boxes[39].rgb, Some(0x200000 + 39));
        assert_eq!(slot_of_id(boxes[39].id), Some(Slot::Custom(39)));
        let edit = pop.items.iter().find(|i| i.id == "edit").unwrap();
        assert!(edit.rect.y > boxes.last().unwrap().rect.bottom());
        assert!(pop.size.1 > popout(&short, "color").size.1);
    }

    /// A two-section document whose second section owns its headers, with
    /// `chp` on text in its first header.
    fn header_owned_by_the_second_section(chp: quill_core::CharProps) -> Document {
        let mut doc = Document::new();
        doc.insert_section_break(quill_core::Position::new(0, 0));
        let mut header = quill_core::text::from_plain_text("").main;
        header.paras[0].insert(0, "Chapter two", chp);
        let mut set = vec![quill_core::text::from_plain_text("").main; 6];
        set[0] = header;
        doc.section.headers = Some(std::sync::Arc::new(set));
        doc
    }

    #[test]
    fn a_color_only_in_a_section_owned_header_is_in_the_custom_row_and_in_use() {
        let own = Rgb(0x445566);
        let base = Document::new().styles.get(0).chp;
        let doc = header_owned_by_the_second_section(quill_core::CharProps { color: own, ..base });
        assert!(custom_colors(&doc).contains(&own));
        assert!(uses(&doc, own));
        assert!(!uses(&doc, Rgb(0x010203)));
    }
}
