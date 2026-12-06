//! Section page borders belong to the sheet, independently of its text layout.

use super::DocView;
use crate::canvas::{Rect, Surface};
use quill_core::document::{PageBorderDisplay, PageBorderLine, PageBorders};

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
    let widths = border.sides.each_ref().map(|side| {
        side.as_ref()
            .map_or(0.0, |s| (s.size as f32 / 8.0).clamp(0.25, 12.0))
    });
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
    match side.style.as_str() {
        "double" => {
            let horizontal = from.1 == to.1;
            for delta in [-width / 3.0, width / 3.0] {
                let shift = |(x, y)| {
                    if horizontal {
                        (x, y + delta)
                    } else {
                        (x + delta, y)
                    }
                };
                c.stroke(shift(from), shift(to), width / 3.0, color, None);
            }
        }
        style => {
            let dash = match style {
                "dotted" => Some((width, width)),
                "dashed" => Some((3.0 * width, 2.0 * width)),
                _ => None,
            };
            c.stroke(from, to, width, color, dash);
        }
    }
}
