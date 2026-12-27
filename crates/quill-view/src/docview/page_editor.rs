//! A header or footer edited in its place on the page. The main text's
//! view says where the page puts it; the header's own view lays its text
//! out as the page does and takes that place.

use super::{DocView, PAGE_GAP, TEXT_TOP};
use quill_base::canvas::{Canvas, Rect, color};
use quill_core::{PageNumberFormat, Paragraph, StoryId};
use quill_layout::Fonts;

/// How far from the window's edge a caret is brought into view.
const REVEAL: f32 = 12.0;

/// A point in a page's header or footer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeaderHit {
    pub story: StoryId,
    pub section: usize,
    pub page: usize,
    /// The point from the page's top left corner.
    pub at: (f32, f32),
}

/// What a header's own view needs to lay its text out as its page does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PagePlace {
    /// The left margin, from the paper's edge.
    pub left: f32,
    /// The text's width in twips.
    pub width: i32,
    pub number: u32,
    pub format: PageNumberFormat,
    pub pages: u32,
}

/// Where page `page` shows a header or footer, in the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeaderSpot {
    pub page: usize,
    pub paper: Rect,
    /// The part of the page above the text, or below it for a footer.
    pub zone: Rect,
    footer: bool,
    /// How far the text is from the paper's top, or bottom for a footer.
    edge: f32,
    place: PagePlace,
}

/// Whether a page shows `paras` one under the other, as an editor does.
/// Tables and positioned frames are placed differently there.
pub fn flows_on_page(paras: &[Paragraph]) -> bool {
    !paras
        .iter()
        .any(|p| p.pap.in_table || p.pap.frame.is_some_and(|f| f.overlay))
}

impl DocView {
    /// The page that shows header or footer `story` of `section`: `near`
    /// if it does, or else the section's first that does.
    pub fn header_page(&self, story: StoryId, section: usize, near: usize) -> Option<usize> {
        let shows = |k: usize| {
            let (header, footer) = self.headers_for_page(k);
            self.page_section_index(k) == section && (header == story || footer == story)
        };
        let count = self.page_count();
        if near < count && shows(near) {
            return Some(near);
        }
        (0..count).find(|&k| shows(k))
    }

    /// The header or footer under a window point in Page Layout view:
    /// everything above or below a page's text belongs to it.
    pub fn header_at(&self, wx: f32, wy: f32) -> Option<HeaderHit> {
        if !self.page_view || self.pagination.pages.is_empty() || self.on_table_handle(wx, wy) {
            return None;
        }
        let page = self.page_at_window(wx, wy)?;
        let x = wx - self.area.x - self.page_left(page);
        let y = wy - self.area.y + self.scroll_y - self.page_top(page);
        let (header, footer) = self.headers_for_page(page);
        let story = if (0.0..self.page_body_top(page)).contains(&y) {
            header
        } else if y > self.page_size().1 - self.page_body_bottom_margin(page) {
            footer
        } else {
            return None;
        };
        Some(HeaderHit {
            story,
            section: self.page_section_index(page),
            page,
            at: (x, y),
        })
    }

    /// Whether a click at a window point would be the second of a
    /// double-click.
    pub fn is_second_click(&self, wx: f32, wy: f32) -> bool {
        self.editing.last_click.is_some_and(|(t, x, y, count)| {
            count == 1
                && t.elapsed() < super::MULTI_CLICK
                && (x - wx).abs() < 4.0
                && (y - wy).abs() < 4.0
        })
    }

    /// Where page `page` shows `story`. Needs the layout.
    pub fn header_spot(&self, story: StoryId, page: usize) -> HeaderSpot {
        let (w, h) = self.page_size();
        let paper = Rect::new(
            self.area.x + self.page_left(page),
            self.area.y - self.scroll_y + self.page_top(page),
            w,
            h,
        );
        let section = self.page_section(page);
        let footer = story.is_footer();
        let (zone, edge) = if footer {
            let height = self.page_body_bottom_margin(page);
            (
                Rect::new(paper.x, paper.bottom() - height, w, height),
                section.footer_from_bottom,
            )
        } else {
            (
                Rect::new(paper.x, paper.y, w, self.page_body_top(page)),
                section.header_from_top,
            )
        };
        let (number, format) = self.page_number(page);
        HeaderSpot {
            page,
            paper,
            zone,
            footer,
            edge: edge as f32 / 20.0,
            place: PagePlace {
                left: self.page_horizontal_margins(page).0 as f32 / 20.0,
                width: self.section_text_width(section),
                number,
                format,
                pages: self.page_count() as u32,
            },
        }
    }

    /// Scroll just enough to show `r`, a rectangle in the window.
    pub fn reveal_rect(&mut self, r: Rect) {
        let past = |from: f32, to: f32, low: f32, high: f32| {
            if from < low {
                from - low
            } else {
                (to - high).max(0.0)
            }
        };
        let area = self.area.inset(REVEAL);
        self.scroll_by(past(r.y, r.bottom(), area.y, area.bottom()));
        self.scroll_sideways(past(r.x, r.right(), area.x, area.right()));
    }

    /// Fade the pages' text, so the header or footer being edited stands
    /// out.
    pub fn dim_text(&self, c: &mut Canvas) {
        let clip = c.set_clip(self.area);
        let dark_page = std::mem::replace(&mut c.dark_page, c.dark);
        let (w, h) = self.page_size();
        for k in 0..self.page_count() {
            let top = self.area.y - self.scroll_y + self.page_top(k);
            if top > self.area.bottom() {
                break;
            }
            if top + h + PAGE_GAP < self.area.y {
                continue;
            }
            let from = self.page_body_top(k);
            let height = h - from - self.page_body_bottom_margin(k);
            let left = self.area.x + self.page_left(k);
            c.fade(Rect::new(left, top + from, w, height), color::WHITE);
        }
        c.dark_page = dark_page;
        c.restore_clip(clip);
    }

    /// Lay this header's text out as its page does and take its place.
    pub fn put_on_page(&mut self, spot: &HeaderSpot, fonts: &mut Fonts) {
        if self.on_page != Some(spot.place) {
            self.on_page = Some(spot.place);
            self.invalidate_layout();
        }
        let paper = spot.paper;
        self.area = Rect::new(paper.x, paper.y, paper.w, paper.h);
        self.update_layout(fonts);
        let height = self.layout_cache.tops.last().copied().unwrap_or(0.0);
        let top = if spot.footer {
            paper.bottom() - spot.edge - height
        } else {
            paper.y + spot.edge
        };
        // Tall enough for all the text, so it never scrolls by itself.
        self.area = Rect::new(paper.x, top - TEXT_TOP, paper.w, self.total_height());
        self.scroll_x = 0.0;
        self.scroll_y = 0.0;
    }

    /// Go back to a pane's own layout.
    pub fn leave_page(&mut self) {
        if self.on_page.take().is_some() {
            self.invalidate_layout();
        }
    }

    /// The insertion point in the window. Needs the layout.
    pub fn caret_rect(&self) -> Rect {
        let (x, y, h) = self.caret_geometry(self.sel.focus, self.upstream);
        let (wx, wy) = self.to_window(x, y);
        Rect::new(wx, wy, 1.0, h)
    }
}
