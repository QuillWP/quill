//! The ribbon's formatting fields and buttons (font, size, color, style,
//! character formats, alignment and columns) and the ruler (the measuring
//! scale with its indents and tabs).
//!
//! The buttons are flat, with Quill's own icons on a 16 x 16 grid (see
//! `icon`): a button that is on has a darker rounded backing, the one under
//! the pointer a lighter one.

use quill_base::canvas::{self, Canvas, Label, LabelFont, Rect, color};
use quill_base::commands::Cmd;
use quill_base::icon;
use quill_core::CharProps;
use quill_core::props::{Align, ParaProps, TabAlign, TabStop, Twips};

/// The fields and buttons use the same 16-point controls as the rest of the
/// interface. Interface Size scales them together. The ruler is not zoomed,
/// so its inches stay in step with the text.
fn zoom() -> f32 {
    1.0
}

/// The look the ribbon and the ruler share.
pub fn background() -> u32 {
    #[cfg(windows)]
    {
        use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColor};
        let bgr = unsafe { GetSysColor(COLOR_BTNFACE) };
        (bgr & 0xFF) << 16 | (bgr & 0xFF00) | (bgr >> 16) & 0xFF
    }
    #[cfg(not(windows))]
    {
        0xF8F9FB
    }
}

/// A quiet hover surface. Blue is reserved for a selected or pressed tool.
pub fn hover_color() -> u32 {
    0xE8EDF3
}

/// Active controls use the system-like blue accent.
pub fn pressed_color() -> u32 {
    0xD9E9FC
}

fn button_radius() -> f32 {
    4.0
}

/// `c` a fifth of the way to black.
fn darker(c: u32) -> u32 {
    let ch = |sh: u32| (((c >> sh) & 255) * 4 / 5) << sh;
    ch(16) | ch(8) | ch(0)
}

/// The flat dividers, and the outlines of the white boxes.
pub fn line_color() -> u32 {
    0xD9DEE5
}

/// The indent markers: a point on a square shoulder, about the size of
/// other word processors' markers.
const ARROW_WIDTH: f32 = 10.0;
const ARROW_HEIGHT: f32 = 8.0;
const ARROW_POINT: f32 = 5.0;
/// The ruler is one band, as in other word processors: the numbers and
/// ticks run along its middle, the first-line marker hangs from its top
/// and the left and right indent markers stand on its bottom, the points
/// meeting in the middle.
const UPPER_ARROW_TOP: f32 = 1.0;
const LOWER_ARROW_TOP: f32 = UPPER_ARROW_TOP + ARROW_HEIGHT;
const RULER_MIDDLE: f32 = LOWER_ARROW_TOP;
pub const SCALE_HEIGHT: f32 = LOWER_ARROW_TOP + ARROW_HEIGHT + 1.0;
const UI: &str = quill_layout::fonts::UI_FONT;

/// A formatting field or button on the ribbon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    FontPopup,
    SizePopup,
    ColorPopup,
    HighlightPopup,
    Bold,
    Italic,
    Underline,
    Superscript,
    Subscript,
    Columns(u8),
    StylePopup,
    Align(Align),
    /// The arrow beside Paste: the other ways to paste.
    PasteMenu,
}

/// A ribbon control's tooltip, with its shortcut if it has one.
pub fn tip(hit: Hit) -> Option<String> {
    let (name, cmd) = control(hit);
    Some(quill_base::commands::tip(name, cmd))
}

/// What a ribbon control is called and the command it runs, if one does.
/// The one table for its caption, its tooltip and its click
/// (`apply_bar_hit`). A control that runs a command is named by the
/// command's name table; the rest (the pop-ups and columns) are named here
/// and handled by the click itself.
pub fn control(hit: Hit) -> (&'static str, Option<Cmd>) {
    let cmd = match hit {
        Hit::FontPopup => return ("Font", None),
        Hit::SizePopup => return ("Font Size", None),
        Hit::ColorPopup => return ("Font Color", None),
        Hit::HighlightPopup => return ("Highlight", None),
        Hit::StylePopup => return ("Style", None),
        Hit::PasteMenu => return ("Paste Options", None),
        Hit::Columns(1) => return ("One Column", None),
        Hit::Columns(2) => return ("Two Columns", None),
        Hit::Columns(_) => return ("Three Columns", None),
        Hit::Bold => Cmd::Bold,
        Hit::Italic => Cmd::Italic,
        Hit::Underline => Cmd::Underline,
        Hit::Superscript => Cmd::Superscript,
        Hit::Subscript => Cmd::Subscript,
        Hit::Align(Align::Left) => Cmd::AlignLeft,
        Hit::Align(Align::Center) => Cmd::AlignCenter,
        Hit::Align(Align::Right) => Cmd::AlignRight,
        Hit::Align(Align::Justify) => Cmd::Justify,
    };
    (cmd.full_name(), Some(cmd))
}

/// Whether `y` is on the ruler that starts at `top`.
pub fn on_ruler(top: f32, y: f32) -> bool {
    y >= top && y < top + SCALE_HEIGHT
}

/// A field showing a value, with the popup arrow at its right end.
fn popup_field(
    c: &mut Canvas,
    label: &mut Label,
    r: Rect,
    text: &str,
    hot: bool,
    text_scale: f32,
    edit: Option<&FieldEdit<'_>>,
) {
    let font = LabelFont::new(UI, 13.0 * text_scale / zoom(), false);
    popup_field_font(c, label, r, text, hot, font, edit);
}

fn popup_field_font(
    c: &mut Canvas,
    label: &mut Label,
    r: Rect,
    text: &str,
    hot: bool,
    font: LabelFont<'_>,
    edit: Option<&FieldEdit<'_>>,
) {
    // The box is outlined in `line_color`, a shade darker under the pointer.
    let line = line_color();
    let edge = if edit.is_some() {
        0x0A84FF
    } else if hot {
        darker(line)
    } else {
        line
    };
    canvas::round_rect(c, r, 3.0, edge);
    canvas::round_rect(c, r.inset(1.0), 2.0, color::WHITE);
    let clip = c.set_clip(Rect::new(r.x + 1.0, r.y + 1.0, r.w - 17.0, r.h - 2.0));
    // The baseline centers capitals in the box.
    let base = r.y + r.h / 2.0 + font.size * 0.36;
    let text = edit.map_or(text, |edit| edit.text);
    if let Some(edit) = edit {
        let (a, b) = (edit.anchor.min(edit.caret), edit.anchor.max(edit.caret));
        let start = label.width(font.family, font.size, false, &text[..a]);
        let end = label.width(font.family, font.size, false, &text[..b]);
        c.fill(
            Rect::new(r.x + 5.0 + start, r.y + 3.0, end - start, r.h - 6.0),
            0xC5DFFF,
        );
        let caret = label.width(font.family, font.size, false, &text[..edit.caret]);
        c.vline(r.x + 5.0 + caret, r.y + 3.0, r.bottom() - 3.0, icon::INK);
    }
    label.draw(c, font, r.x + 5.0, base, text, icon::INK);
    c.restore_clip(clip);
    let at = (r.right() - 13.0, r.y + (r.h - 6.0) / 2.0);
    chevron(c, label, at, color::WHITE);
}

/// The arrow of a control that opens a menu, 9 by 6 points with its corner
/// at (`x`, `y`), on a background of `behind`.
pub fn chevron(c: &mut Canvas, label: &mut Label, (x, y): (f32, f32), behind: u32) {
    let im = icon::cached(CHEVRON, 9, 6, c.scale);
    icon::paint(c, label, &im, x, y, 255, behind);
}

/// A flat button showing `spec`: `on` gets a darker backing, `hot` (under
/// the pointer) a lighter one.
fn button(c: &mut Canvas, label: &mut Label, r: Rect, spec: &'static str, on: bool, hot: bool) {
    if on {
        canvas::round_rect(c, r, button_radius(), pressed_color());
    } else if hot {
        canvas::round_rect(c, r, button_radius(), hover_color());
    }
    let n = c.scale;
    let im = icon::cached(spec, 16, 16, n);
    let x = r.x + ((r.w - 16.0) / 2.0).floor();
    icon::paint(
        c,
        label,
        &im,
        x,
        r.y + (r.h - 16.0) / 2.0,
        255,
        background(),
    );
}

/// Black or white, whichever reads better on `behind`.
fn ink_on(behind: u32) -> u32 {
    let c = quill_core::props::Rgb(behind);
    let light = 3 * u32::from(c.r()) + 6 * u32::from(c.g()) + u32::from(c.b());
    if light < 1000 {
        color::WHITE
    } else {
        icon::INK
    }
}

/// What the ribbon's character controls show: the selection's formatting.
pub struct FormattingToolbarState<'a> {
    pub font: &'a str,
    pub chp: CharProps,
    pub edit: Option<FieldEdit<'a>>,
}

/// Text selection and caret shown while a font or size field is active.
pub struct FieldEdit<'a> {
    pub hit: Hit,
    pub text: &'a str,
    pub anchor: usize,
    pub caret: usize,
}

pub fn draw_formatting_control(
    c: &mut Canvas,
    label: &mut Label,
    r: Rect,
    hit: Hit,
    s: &FormattingToolbarState,
    hot: bool,
    text_scale: f32,
) -> bool {
    match hit {
        Hit::FontPopup => {
            let edit = s.edit.as_ref().filter(|edit| edit.hit == hit);
            let font = LabelFont::new(s.font, 13.0 * text_scale / zoom(), false);
            popup_field_font(c, label, r, s.font, hot, font, edit);
            return true;
        }
        Hit::SizePopup => {
            let edit = s.edit.as_ref().filter(|edit| edit.hit == hit);
            popup_field(c, label, r, &format_size(s.chp.size), hot, text_scale, edit);
            return true;
        }
        Hit::ColorPopup => {
            // A swatch of the selection's color in place of a name.
            popup_field(c, label, r, "", hot, text_scale, None);
            let swatch = Rect::new(r.x + 5.0, r.y + 4.0, r.w - 22.0, r.h - 8.0);
            c.fill(swatch, darker(line_color()));
            c.fill(swatch.inset(1.0), s.chp.color.0);
            return true;
        }
        Hit::HighlightPopup => {
            // Letters on the selection's highlight, as it looks in the text.
            popup_field(c, label, r, "", hot, text_scale, None);
            let swatch = Rect::new(r.x + 4.0, r.y + 4.0, r.w - 21.0, r.h - 8.0);
            let behind = s.chp.highlight.map_or(color::WHITE, |c| c.0);
            c.fill(swatch, behind);
            let size = 12.0 * text_scale / zoom();
            let x = swatch.x + (swatch.w - label.width(UI, size, false, "ab")) / 2.0;
            let base = r.y + r.h / 2.0 + size * 0.36;
            let font = LabelFont::new(UI, size, false);
            label.draw(c, font, x, base, "ab", ink_on(behind));
            return true;
        }
        _ => {}
    }
    let Some((spec, on)) = character_button(hit, s.chp) else {
        return false;
    };
    button(c, label, r, spec, on, hot);
    true
}

pub(crate) fn character_button(hit: Hit, chp: CharProps) -> Option<(&'static str, bool)> {
    Some(match hit {
        Hit::Bold => (BOLD, chp.bold),
        Hit::Italic => (ITALIC, chp.italic),
        Hit::Underline => (UNDERLINE, chp.underline != quill_core::Underline::None),
        Hit::Superscript => (SUPERSCRIPT, chp.script == quill_core::Script::Super),
        Hit::Subscript => (SUBSCRIPT, chp.script == quill_core::Script::Sub),
        _ => return None,
    })
}

/// What the ribbon's paragraph controls show: the paragraph's formatting.
pub struct ParagraphToolbarState<'a> {
    pub style: std::borrow::Cow<'a, str>,
    pub pap: &'a ParaProps,
    /// Columns in the section the insertion point is in.
    pub columns: u16,
}

/// What the ruler shows: the paragraph's indents and tabs.
pub struct RulerState<'a> {
    pub pap: &'a ParaProps,
    /// Where the left margin of the text is on screen.
    pub text_left: f32,
    /// Width of the text column in points.
    pub text_width: f32,
    /// The paper edges in Page Layout, in ruler coordinates.
    pub paper_edges: Option<(f32, f32)>,
    /// Length of an inch on the ruler, in the units the ruler is drawn in.
    pub inch: f32,
    /// Tabs to show instead of the paragraph's (the Tabs dialog's working
    /// copy), and the one it has chosen, drawn inverted.
    pub tabs: Option<&'a [TabStop]>,
    pub chosen: Option<Twips>,
    /// The handle held by the pointer, until mouse-up.
    pub dragging: Option<ScaleGrab>,
    /// In a table: the row's cell boundaries, drawn as T markers.
    pub columns: Vec<f32>,
}

pub fn draw_paragraph_control(
    c: &mut Canvas,
    label: &mut Label,
    r: Rect,
    hit: Hit,
    s: &ParagraphToolbarState,
    hot: bool,
    text_scale: f32,
) -> bool {
    if hit == Hit::StylePopup {
        popup_field(c, label, r, &s.style, hot, text_scale, None);
        return true;
    }
    let Some((spec, on)) = paragraph_button(hit, s) else {
        return false;
    };
    button(c, label, r, spec, on, hot);
    true
}

pub(crate) fn paragraph_button(
    hit: Hit,
    s: &ParagraphToolbarState<'_>,
) -> Option<(&'static str, bool)> {
    Some(match hit {
        Hit::Align(a) => {
            let spec = match a {
                Align::Left => ALIGN_LEFT,
                Align::Center => ALIGN_CENTER,
                Align::Right => ALIGN_RIGHT,
                Align::Justify => JUSTIFY,
            };
            (spec, s.pap.align == a)
        }
        Hit::Columns(k) => (
            [ONE_COLUMN, TWO_COLUMNS, THREE_COLUMNS][(k as usize).clamp(1, 3) - 1],
            s.columns == k as u16,
        ),
        _ => return None,
    })
}

/// Draw the ruler: inches from the left margin, the indent markers and the
/// tab stops.
pub fn draw_ruler(c: &mut Canvas, label: &mut Label, top: f32, width: f32, s: &RulerState) {
    let r = Rect::new(0.0, top, width, SCALE_HEIGHT);
    let (paper, ink) = quill_base::settings::with(|s| (s.ruler_background, s.ruler_foreground));
    let (left, right) = s.paper_edges.unwrap_or((0.0, width));
    let left = left.clamp(0.0, width);
    let right = right.clamp(left, width);
    if s.paper_edges.is_some() {
        c.fill(r, background());
    }
    c.hline(0.0, width, r.bottom() - c.hair(), line_color());
    if left == right {
        return;
    }
    let clip = c.set_clip(Rect::new(left, top, right - left, SCALE_HEIGHT));
    let x0 = s.text_left;
    let text_right = x0 + s.text_width / 72.0 * s.inch;
    let margin = toward(paper, ink, 0.1);
    c.fill(Rect::new(left, top, right - left, SCALE_HEIGHT), margin);
    let text_left = x0.clamp(left, right);
    let text_end = text_right.clamp(text_left, right);
    c.fill(
        Rect::new(text_left, top, text_end - text_left, SCALE_HEIGHT),
        paper,
    );
    c.hline(left, right, r.bottom() - c.hair(), line_color());
    let middle = top + RULER_MIDDLE;
    // Across the middle: a number at each inch, a long tick at each half
    // and a short one at each quarter.
    let mut i = 0;
    loop {
        let x = x0 + i as f32 * s.inch / 4.0;
        if x > right {
            break;
        }
        if i % 4 != 0 {
            let len = if i % 2 == 0 { 5.0 } else { 2.0 };
            c.vline(x, middle - len / 2.0, middle + len / 2.0, ink);
        } else if i > 0 {
            // No 0: the indent markers sit there, as in other word
            // processors.
            let n = (i / 4).to_string();
            let w = label.width(UI, 9.0, false, &n);
            let font = LabelFont::new(UI, 9.0, false);
            label.draw(c, font, x - w / 2.0, middle + 3.25, &n, ink);
        }
        i += 1;
    }
    // Table column boundaries: the original's T markers along the top.
    for &x in &s.columns {
        c.fill(Rect::new(x - 3.0, top + 1.0, 7.0, 1.0), ink);
        c.vline(x, top + 1.0, top + 7.0, ink);
    }
    let pt = |t: Twips| x0 + t as f32 / 1440.0 * s.inch;
    let p = s.pap;
    let markers = [
        (
            p.left + p.first,
            UPPER_ARROW_TOP,
            false,
            ScaleGrab::FirstIndent,
        ),
        (p.left, LOWER_ARROW_TOP, true, ScaleGrab::LeftIndent),
        (
            (s.text_width * 20.0) as Twips - p.right,
            LOWER_ARROW_TOP,
            true,
            ScaleGrab::RightIndent,
        ),
    ];
    for (at, y, up, grab) in markers {
        let look = (ink, paper, s.dragging == Some(grab));
        triangle(c, (pt(at), top + y), up, look);
    }
    for t in s.tabs.unwrap_or(&p.tabs) {
        let x = pt(t.pos);
        // Tab stops stand in the ruler's lower half, beside the indent
        // markers.
        let foot = top + SCALE_HEIGHT - 2.0;
        if s.chosen == Some(t.pos) {
            c.fill(Rect::new(x - 5.0, foot - 8.0, 11.0, 9.0), ink);
            tab_glyph(c, x, foot, t.align, paper);
        } else {
            tab_glyph(c, x, foot, t.align, ink);
        }
    }
    c.restore_clip(clip);
}

/// An indent marker centered on `x` with its top at `top`: a point on a
/// square shoulder, pointing up or down. It is outlined in `edge` and
/// filled with `fill`, or filled with `edge` while it is dragged.
fn triangle(
    c: &mut Canvas,
    (x, top): (f32, f32),
    up: bool,
    (edge, fill, selected): (u32, u32, bool),
) {
    // Whole device pixels keep the sides and the flat end sharp.
    let snap = |v: f32| (v * c.scale).round() / c.scale;
    let (x, top) = (snap(x), snap(top));
    let outer = marker_corners(x, top, up, 0.0);
    if selected {
        c.polygon(&outer, edge);
        return;
    }
    c.polygon(&outer, toward(fill, edge, 0.7));
    // A one-pixel outline at 1x, a pixel and a half on Retina.
    let line = (0.75f32).max(1.0 / c.scale);
    let inner = marker_corners(x, top, up, line);
    // Lit from above: nearly the ruler's color at the top, a little gray
    // at the bottom, so the marker looks slightly raised. Each row of
    // device pixels is filled in its own shade. Dark mode turns the
    // ruler's colors around, so the shades run the other way there.
    let rows = (ARROW_HEIGHT * c.scale).ceil() as usize;
    for row in 0..rows {
        let y = top + row as f32 / c.scale;
        let down = row as f32 / (rows - 1).max(1) as f32;
        let shade = 0.04 + 0.22 * if c.dark { 1.0 - down } else { down };
        let band = Rect::new(x - ARROW_WIDTH, y, 2.0 * ARROW_WIDTH, 1.0 / c.scale);
        let clip = c.set_clip(band);
        c.polygon(&inner, toward(fill, edge, shade));
        c.restore_clip(clip);
    }
}

/// `from` moved the fraction `k` of the way to `to`, channel by channel.
fn toward(from: u32, to: u32, k: f32) -> u32 {
    let channel = |shift: u32| {
        let (a, b) = (((from >> shift) & 255) as f32, ((to >> shift) & 255) as f32);
        ((a + (b - a) * k).round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// The corners of an indent marker, moved `inset` points inward on every
/// side.
fn marker_corners(x: f32, top: f32, up: bool, inset: f32) -> [(f32, f32); 5] {
    let w = ARROW_WIDTH / 2.0;
    let half = w - inset;
    // Each sloped side moves `inset` along its normal, which moves the
    // point down the axis by `tip`; the shoulder is where that side meets
    // the straight side, itself moved in.
    let tip = inset * w.hypot(ARROW_POINT) / w;
    let shoulder = ARROW_POINT - inset * ARROW_POINT / w + tip;
    let end = ARROW_HEIGHT - inset;
    // Distances from the pointed end; flipped for a marker pointing down.
    let y = |d: f32| if up { top + d } else { top + ARROW_HEIGHT - d };
    [
        (x, y(tip)),
        (x + half, y(shoulder)),
        (x + half, y(end)),
        (x - half, y(end)),
        (x - half, y(shoulder)),
    ]
}

/// The small glyph the original draws for each kind of tab stop, standing on `y`.
pub fn tab_glyph(c: &mut Canvas, x: f32, y: f32, kind: TabAlign, col: u32) {
    match kind {
        TabAlign::Left => {
            c.vline(x, y - 7.0, y, col);
            c.hline(x, x + 5.0, y - 1.0, col);
        }
        TabAlign::Right => {
            c.vline(x, y - 7.0, y, col);
            c.hline(x - 4.0, x + 1.0, y - 1.0, col);
        }
        TabAlign::Center => {
            c.vline(x, y - 7.0, y, col);
            c.hline(x - 3.0, x + 4.0, y - 1.0, col);
        }
        TabAlign::Decimal => {
            c.vline(x, y - 7.0, y, col);
            c.hline(x - 3.0, x + 4.0, y - 1.0, col);
            c.fill(Rect::new(x + 2.0, y - 5.0, 1.5, 1.5), col);
        }
        TabAlign::Bar => c.vline(x, y - 8.0, y, col),
    }
}

/// Font size as the formatting toolbar shows it: "12", or "10.5".
pub fn format_size(half_points: u16) -> String {
    if half_points.is_multiple_of(2) {
        (half_points / 2).to_string()
    } else {
        format!("{}.5", half_points / 2)
    }
}

/// What a press on the scale grabbed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScaleGrab {
    FirstIndent,
    /// Move the whole paragraph, keeping its first-line offset.
    LeftIndent,
    RightIndent,
    /// An existing tab stop, by position.
    Tab(Twips),
    /// A new tab of the current type.
    NewTab,
    /// A table column boundary (0 is the row's left edge).
    Column(usize),
}

/// Find what is under a click on the scale.
pub fn scale_grab(s: &RulerState, top: f32, x: f32, y: f32) -> ScaleGrab {
    let x0 = s.text_left;
    let p = s.pap;
    let middle = top + RULER_MIDDLE;
    let near = |pos: f32| (x - pos).abs() <= 4.0;
    // T markers sit in the ruler's top half.
    if y < middle - 1.0
        && let Some(k) = s.columns.iter().position(|&c| near(c))
    {
        return ScaleGrab::Column(k);
    }
    let at = |t: Twips| x0 + t as f32 / 1440.0 * s.inch;
    let first = at(p.left + p.first);
    let left = at(p.left);
    let right = at((s.text_width * 20.0) as Twips - p.right);
    let near_arrow = |pos: f32| (x - pos).abs() <= ARROW_WIDTH / 2.0;
    if near_arrow(first) && y < middle {
        return ScaleGrab::FirstIndent;
    }
    if y >= middle && y < middle + ARROW_HEIGHT {
        if near_arrow(left) {
            return ScaleGrab::LeftIndent;
        }
        if near_arrow(right) {
            return ScaleGrab::RightIndent;
        }
    }
    if let Some(t) = p.tabs.iter().find(|t| near(at(t.pos))) {
        return ScaleGrab::Tab(t.pos);
    }
    ScaleGrab::NewTab
}

/// Twips from the left margin for a pointer at `x`, snapped to the
/// ruler's sixteenth-inch steps as the original does.
pub fn snap(text_left: f32, inch: f32, x: f32) -> Twips {
    let t = ((x - text_left) / inch * 1440.0).round() as Twips;
    let step = 90; // 1/16 inch
    ((t as f32 / step as f32).round() as Twips) * step
}

/// Apply a scale drag to a paragraph format. `start` is the format when the
/// drag began, `at` where the pointer is now (twips from the left margin),
/// and `off` true when it has been pulled off the ruler, which removes a
/// tab.
pub fn apply_grab(
    pap: &mut ParaProps,
    start: &ParaProps,
    grab: ScaleGrab,
    at: Twips,
    kind: TabAlign,
    off: bool,
    text_width: Twips,
) {
    let at = at.max(0);
    match grab {
        ScaleGrab::FirstIndent => pap.first = at.saturating_sub(start.left),
        ScaleGrab::LeftIndent => {
            // Stop the leading handle at zero and keep the distance
            // between the two handles, including a hanging indent.
            pap.left = at.max(start.first.saturating_neg());
            pap.first = start.first;
        }
        ScaleGrab::RightIndent => pap.right = text_width.saturating_sub(at).max(0),
        ScaleGrab::Tab(old) => {
            *pap = start.clone();
            let t = start
                .tabs
                .iter()
                .find(|t| t.pos == old)
                .copied()
                .unwrap_or_default();
            pap.clear_tab(old);
            if !off {
                pap.set_tab(TabStop { pos: at, ..t });
            }
        }
        ScaleGrab::Column(_) => {}
        ScaleGrab::NewTab => {
            *pap = start.clone();
            if !off {
                pap.set_tab(TabStop {
                    pos: at,
                    align: kind,
                    ..Default::default()
                });
            }
        }
    }
}

// The formatting and paragraph toolbars' icons, on a 16 x 16 grid (the
// chevron on 9 x 6).

const CHEVRON: &str = "
    line k/1.25 1 1 4 4 7 1
";
const BOLD: &str = "
    text k Helvetica 12 1 4 12.5 B
";
const ITALIC: &str = "
    line k/1.25 7 3 11 3
    line k/1.25 5 13 9 13
    line k/1.25 9.5 3 6.5 13
";
const UNDERLINE: &str = "
    text k Helvetica 11 0 4 11 U
    line k/1.25 4 13 12 13
";
const SUPERSCRIPT: &str = "
    text k Helvetica 10 0 2 13 x
    text k Helvetica 7 1 9 7.5 2
";
const SUBSCRIPT: &str = "
    text k Helvetica 10 0 2 10.5 x
    text k Helvetica 7 1 9 14.5 2
";
/// The one, two and three column glyphs by the ribbon's names for them,
/// on a 16 x 16 grid, so its column buttons tell themselves apart.
pub fn column_icon(name: &str) -> Option<&'static str> {
    Some(match name {
        "columns-1" => ONE_COLUMN,
        "columns-2" => TWO_COLUMNS,
        "columns-3" => THREE_COLUMNS,
        _ => return None,
    })
}

const ONE_COLUMN: &str = "
    line k/1.25 3 4 13 4
    line k/1.25 3 7 13 7
    line k/1.25 3 10 13 10
    line k/1.25 3 13 13 13
";
const TWO_COLUMNS: &str = "
    line k/1.25 2 4 7 4
    line k/1.25 2 7 7 7
    line k/1.25 2 10 7 10
    line k/1.25 2 13 7 13
    line k/1.25 9 4 14 4
    line k/1.25 9 7 14 7
    line k/1.25 9 10 14 10
    line k/1.25 9 13 14 13
";
const THREE_COLUMNS: &str = "
    line k/1.25 1 4 4 4
    line k/1.25 1 7 4 7
    line k/1.25 1 10 4 10
    line k/1.25 1 13 4 13
    line k/1.25 6 4 9 4
    line k/1.25 6 7 9 7
    line k/1.25 6 10 9 10
    line k/1.25 6 13 9 13
    line k/1.25 11 4 14 4
    line k/1.25 11 7 14 7
    line k/1.25 11 10 14 10
    line k/1.25 11 13 14 13
";
const ALIGN_LEFT: &str = "
    line k/1.25 3 4 13 4
    line k/1.25 3 7 10 7
    line k/1.25 3 10 13 10
    line k/1.25 3 13 9 13
";
const ALIGN_CENTER: &str = "
    line k/1.25 3 4 13 4
    line k/1.25 5 7 11 7
    line k/1.25 3 10 13 10
    line k/1.25 6 13 10 13
";
const ALIGN_RIGHT: &str = "
    line k/1.25 3 4 13 4
    line k/1.25 6 7 13 7
    line k/1.25 3 10 13 10
    line k/1.25 7 13 13 13
";
const JUSTIFY: &str = "
    line k/1.25 3 4 13 4
    line k/1.25 3 7 13 7
    line k/1.25 3 10 13 10
    line k/1.25 3 13 13 13
";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_two_left_indent_arrows_have_separate_lanes() {
        let mut pap = ParaProps {
            left: 720,
            first: 0,
            ..Default::default()
        };
        let state = RulerState {
            pap: &pap,
            text_left: 20.0,
            text_width: 500.0,
            paper_edges: None,
            inch: 72.0,
            tabs: None,
            chosen: None,
            dragging: None,
            columns: Vec::new(),
        };
        let top = 40.0;
        let x = 56.0;
        assert_eq!(
            scale_grab(&state, top, x, top + 5.0),
            ScaleGrab::FirstIndent
        );
        assert_eq!(
            scale_grab(&state, top, x + 4.0, top + LOWER_ARROW_TOP + 4.0),
            ScaleGrab::LeftIndent
        );
        assert_eq!(
            scale_grab(&state, top, x, top + SCALE_HEIGHT - 0.5),
            ScaleGrab::NewTab
        );

        let start = pap.clone();
        apply_grab(
            &mut pap,
            &start,
            ScaleGrab::LeftIndent,
            1440,
            TabAlign::Left,
            false,
            10_000,
        );
        assert_eq!((pap.left, pap.first), (1440, 0));
    }

    #[test]
    fn ruler_drags_stop_at_zero_without_changing_the_hanging_offset() {
        let mut start = ParaProps {
            left: 720,
            first: -360,
            ..Default::default()
        };
        start.set_tab(TabStop {
            pos: 1440,
            ..Default::default()
        });
        let drag = |grab, at| {
            let mut pap = start.clone();
            apply_grab(&mut pap, &start, grab, at, TabAlign::Left, false, 10_000);
            pap
        };
        let first = drag(ScaleGrab::FirstIndent, -90);
        assert_eq!((first.left, first.left + first.first), (720, 0));
        assert_eq!(drag(ScaleGrab::FirstIndent, 360).first, -360);
        assert_eq!(drag(ScaleGrab::FirstIndent, 1080).first, 360);
        let left = drag(ScaleGrab::LeftIndent, -90);
        assert_eq!((left.left, left.left + left.first), (360, 0));
        assert_eq!(drag(ScaleGrab::RightIndent, 10_090).right, 0);
        assert_eq!(drag(ScaleGrab::RightIndent, -90).right, 10_000);
        assert_eq!(drag(ScaleGrab::Tab(1440), -90).tabs[0].pos, 0);
        assert_eq!(drag(ScaleGrab::NewTab, -90).tabs[0].pos, 0);
    }

    #[test]
    fn ruler_marker_is_outlined_and_shaded_until_dragged() {
        let gray = |px: u32| px & 255;
        for up in [false, true] {
            for selected in [false, true] {
                let mut pixels = [color::WHITE; 20 * 20];
                let mut canvas = Canvas::new(&mut pixels, 20, 20, 1.0);
                let look = (color::BLACK, color::WHITE, selected);
                triangle(&mut canvas, (10.0, 6.0), up, look);
                // The square end's row: dark edge at the side.
                let row = if up { 13 } else { 6 };
                assert!(gray(pixels[row * 20 + 5]) < 0x60);
                // Inside, light gray, darker lower down; solid when dragged.
                let (high, low) = (pixels[8 * 20 + 10], pixels[11 * 20 + 10]);
                if selected {
                    assert_eq!((high, low), (color::BLACK, color::BLACK));
                } else {
                    assert!(gray(low) < gray(high) && gray(high) < 0xFF);
                    assert!(gray(low) > 0xB0);
                }
                // Nothing outside its width.
                assert_eq!(pixels[10 * 20 + 3], color::WHITE);
            }
        }
    }

    #[test]
    fn every_icon_draws_something() {
        let all = [
            CHEVRON,
            BOLD,
            ITALIC,
            UNDERLINE,
            SUPERSCRIPT,
            SUBSCRIPT,
            ONE_COLUMN,
            TWO_COLUMNS,
            THREE_COLUMNS,
            ALIGN_LEFT,
            ALIGN_CENTER,
            ALIGN_RIGHT,
            JUSTIFY,
        ];
        for spec in all {
            let im = icon::render(spec, 16, 16, 1.0, 0);
            let inked = im.px.iter().filter(|&&p| p >> 24 > 0).count();
            assert!(inked > 3 || !im.texts.is_empty(), "blank icon: {spec}");
        }
    }
}
