//! Section page borders belong to the sheet, independently of its text layout.

use super::DocView;
use quill_base::canvas::{Rect, Surface};
use quill_core::document::{PageBorderDisplay, PageBorderLine, PageBorders};
use quill_core::props::{BorderLine, BorderStyle};
use quill_layout::BorderBox;

impl DocView {
    pub(super) fn draw_page_border(
        &self,
        c: &mut dyn Surface,
        page: usize,
        rect: Rect,
        behind: bool,
    ) {
        let Some(border) = &self.page_section(page).page_borders else {
            return;
        };
        if border.behind_text != behind
            || !match border.display {
                PageBorderDisplay::All => true,
                PageBorderDisplay::First => self.starts_section(page),
                PageBorderDisplay::ExceptFirst => !self.starts_section(page),
            }
        {
            return;
        }

        let (left, right) = self.page_horizontal_margins(page);
        let margins = [
            self.page_body_top(page),
            left as f32 / 20.0,
            self.page_body_bottom_margin(page),
            right as f32 / 20.0,
        ];
        draw_border(c, rect, margins, border);
    }
}

fn draw_border(c: &mut dyn Surface, page: Rect, margins: [f32; 4], border: &PageBorders) {
    let widths = border
        .sides
        .each_ref()
        .map(|side| side.as_ref().map_or(0.0, side_width));
    let [t, l, b, r] = std::array::from_fn(|i| {
        let width = widths[i];
        let distance = border.sides[i].as_ref().map_or(0.0, |s| s.space as f32);
        if border.from_page_edge {
            distance
        } else {
            (margins[i] - distance - width).max(0.0)
        }
    });
    let (left, right) = (page.x + l, page.right() - r);
    let (top, bottom) = (page.y + t, page.bottom() - b);
    if left >= right || top >= bottom {
        return;
    }
    let [tw, lw, bw, rw] = widths;
    // Lines of the paragraph styles are drawn as a paragraph's box is, so
    // a double or thin-thick line's strokes meet at the corners as in Word.
    // Art and shadows keep the simple lines below.
    let plain = border
        .sides
        .iter()
        .flatten()
        .all(|s| s.line_style().is_some() && !s.shadow);
    if plain {
        let style = |i: usize| {
            border.sides[i]
                .as_ref()
                .and_then(PageBorderLine::line_style)
                .unwrap_or(BorderStyle::None)
        };
        let color = |i: usize| {
            border.sides[i]
                .as_ref()
                .and_then(|s| s.color)
                .unwrap_or_default()
        };
        let b = BorderBox {
            left: left + lw,
            right: right - rw,
            top: top + tw,
            bottom: bottom - bw,
            top_line: style(0),
            bottom_line: style(2),
            left_line: style(1),
            right_line: style(3),
            colors: [color(0), color(2), color(1), color(3)],
            widths: [tw, bw, lw, rw],
            shading_color: None,
            shadow: false,
        };
        c.push_clip(page);
        super::drawing::draw_border_box(c, &b, 0.0, 0.0);
        c.pop_clip();
        return;
    }
    let sides = [
        ((left, top + tw / 2.0), (right, top + tw / 2.0)),
        ((left + lw / 2.0, top), (left + lw / 2.0, bottom)),
        ((left, bottom - bw / 2.0), (right, bottom - bw / 2.0)),
        ((right - rw / 2.0, top), (right - rw / 2.0, bottom)),
    ];
    c.push_clip(page);
    for ((ends, width), side) in sides.into_iter().zip(widths).zip(&border.sides) {
        if let Some(side) = side {
            draw_side(c, ends, width, side);
        }
    }
    c.pop_clip();
}

/// How thick a side is drawn in all, in points: a line style as thick as
/// the same line around a paragraph, art its size.
fn side_width(side: &PageBorderLine) -> f32 {
    match side.line_style() {
        Some(style) => BorderLine {
            style,
            width: side.size.min(u16::from(BorderLine::MAX_WIDTH)) as u8,
            ..Default::default()
        }
        .points(),
        None => (side.size as f32 / 8.0).clamp(0.25, 12.0),
    }
}

fn draw_side(
    c: &mut dyn Surface,
    (from, to): ((f32, f32), (f32, f32)),
    width: f32,
    side: &PageBorderLine,
) {
    let color = side.color.unwrap_or_default().0;
    if side.shadow {
        let shift = |(x, y)| (x + width, y + width);
        c.stroke(shift(from), shift(to), width, color, None);
    }
    match side.line_style() {
        Some(style) if style.is_multiple() => {
            let horizontal = from.1 == to.1;
            for &(at, size) in style.strokes(width).as_slice() {
                // Each stroke's middle, from the middle of the line.
                let delta = at + size / 2.0 - width / 2.0;
                let shift = |(x, y)| {
                    if horizontal {
                        (x, y + delta)
                    } else {
                        (x + delta, y)
                    }
                };
                c.stroke(shift(from), shift(to), size, color, None);
            }
        }
        _ => {
            let dash = match side.style.as_str() {
                "dotted" => Some((width, width)),
                "dashed" => Some((3.0 * width, 2.0 * width)),
                _ => None,
            };
            c.stroke(from, to, width, color, dash);
        }
    }
}
