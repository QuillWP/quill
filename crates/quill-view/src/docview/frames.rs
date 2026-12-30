//! Frames (Format > Frame): paragraphs placed on the page, with the text
//! flowing round them. As in the original they are placed only in Page Layout
//! view, Print Preview and printing; Normal view shows them where they are
//! in the text.

use super::drawing::{Painter, draw_border_box};
use super::{DocView, MAIN};
use quill_base::canvas::Rect;
use quill_core::para::Paragraph;
use quill_core::props::{Frame, FrameH, FrameRel, FrameV};
use quill_layout::Clear;
use quill_layout::layout::{Kind, ParaLayout};
use quill_layout::{Fonts, Joins, LayoutOptions, layout_paragraph_joined, paginate};

/// A frame placed in the column: paragraphs `first..=last`, at `x`, `y`
/// (points from the left margin and down the column), `w` by `h`.
#[derive(Clone, Copy, Debug)]
pub struct FrameBox {
    pub first: usize,
    pub last: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub from_text: f32,
    /// A drop cap: the text below it starts straight after its lines.
    pub drop: bool,
    /// A floating table rather than framed paragraphs: which of
    /// `floats` has its rows.
    pub table: Option<usize>,
}

impl FrameBox {
    /// The area the text keeps out of.
    pub fn clear(&self) -> Clear {
        let d = self.from_text;
        let dv = if self.drop { 0.0 } else { d };
        Clear {
            top: self.y - dv,
            bottom: self.y + self.h + dv,
            left: self.x - d,
            right: self.x + self.w + d,
        }
    }
}

/// Top of the first visible glyph, measured from its paragraph's top.
fn first_ink_top(layout: &ParaLayout, para: &Paragraph, fonts: &Fonts) -> Option<f32> {
    let line = layout.lines.first()?;
    let glyph = layout
        .line_glyphs(line)
        .iter()
        .find(|glyph| glyph.kind == Kind::Text)?;
    let style = layout.styles.get(glyph.style as usize)?;
    let size =
        super::drawing::glyph_size(&style.chp, &para.text, glyph.offset as usize, style.size);
    let bounds = fonts.ink_bounds(glyph.face, glyph.id, size)?;
    Some(line.top + line.baseline - style.raise - bounds.top)
}

/// Visible vertical extent of a paragraph, measured from its top.
fn ink_vertical(layout: &ParaLayout, para: &Paragraph, fonts: &Fonts) -> Option<(f32, f32)> {
    layout
        .lines
        .iter()
        .flat_map(|line| {
            layout.line_glyphs(line).iter().filter_map(move |glyph| {
                (glyph.kind == Kind::Text).then_some(())?;
                let style = layout.styles.get(glyph.style as usize)?;
                let size = super::drawing::glyph_size(
                    &style.chp,
                    &para.text,
                    glyph.offset as usize,
                    style.size,
                );
                let bounds = fonts.ink_bounds(glyph.face, glyph.id, size)?;
                let baseline = line.top + line.baseline - style.raise;
                Some((baseline - bounds.top, baseline - bounds.bottom))
            })
        })
        .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
}

/// Visible right edge of every glyph in a paragraph, from its frame origin.
fn ink_right(layout: &ParaLayout, para: &Paragraph, fonts: &Fonts) -> Option<f32> {
    layout
        .lines
        .iter()
        .flat_map(|line| layout.line_glyphs(line))
        .filter(|glyph| glyph.kind == Kind::Text)
        .filter_map(|glyph| {
            let style = layout.styles.get(glyph.style as usize)?;
            let size = super::drawing::glyph_size(
                &style.chp,
                &para.text,
                glyph.offset as usize,
                style.size,
            );
            let bounds = fonts.ink_bounds(glyph.face, glyph.id, size)?;
            Some(glyph.x + bounds.right)
        })
        .reduce(f32::max)
}

/// A frame's left edge within its horizontal reference area.
pub(super) fn frame_left(f: &Frame, lo: f32, width: f32, w: f32, page: usize) -> f32 {
    match f.h {
        FrameH::Left => lo,
        FrameH::Right => lo + width - w,
        FrameH::Center => lo + (width - w) / 2.0,
        FrameH::Inside if page.is_multiple_of(2) => lo,
        FrameH::Inside => lo + width - w,
        FrameH::Outside if page.is_multiple_of(2) => lo + width - w,
        FrameH::Outside => lo,
        FrameH::At(t) => lo + t as f32 / 20.0,
    }
}

/// How far down a frame sits, in points from the top margin.
pub(super) fn frame_top(f: &Frame, h: f32, text_h: f32, page_h: f32, top_margin: f32) -> f32 {
    let page = f.v_rel == FrameRel::Page;
    let local = match f.v {
        FrameV::InLine => 0.0,
        FrameV::Top if page => -top_margin,
        FrameV::Top => 0.0,
        FrameV::Center if page => (page_h - h) / 2.0 - top_margin,
        FrameV::Center => (text_h - h) / 2.0,
        FrameV::Bottom if page => page_h - h - top_margin,
        FrameV::Bottom => text_h - h,
        FrameV::At(t) if page => t as f32 / 20.0 - top_margin,
        FrameV::At(t) => t as f32 / 20.0,
    };
    // Frames stay inside the text area, so they belong to one page.
    local.clamp(0.0, (text_h - h).max(0.0))
}

impl DocView {
    /// Lay out a drop capital large enough for its visible outline to run
    /// from the first body line's ink top to the last baseline it spans.
    fn fit_drop_cap_layouts(
        &mut self,
        fonts: &mut Fonts,
        opts: &LayoutOptions,
        name: &impl Fn(u16) -> String,
    ) {
        let paras = &self.doc.main.paras;
        for i in 0..paras.len().saturating_sub(1) {
            let Some(frame) = paras[i].pap.frame.filter(|f| f.drop_lines > 0) else {
                continue;
            };
            let Some(body) = self
                .layout_cache
                .layouts
                .get(i + 1)
                .and_then(Option::as_ref)
            else {
                continue;
            };
            let Some(body_top) = first_ink_top(body, &paras[i + 1], fonts) else {
                continue;
            };
            let count = usize::from(frame.drop_lines);
            let used = count.min(body.lines.len());
            let Some(last) = body.lines.get(used.saturating_sub(1)) else {
                continue;
            };
            let target_bottom =
                last.top + last.baseline + last.height * count.saturating_sub(used) as f32;
            let target_height = target_bottom - body_top;
            if target_height <= 0.0 {
                continue;
            }

            let base_opts = LayoutOptions {
                width: self.layout_cache.widths[i],
                wrap: Vec::new(),
                label: self.list_label(i),
                ..opts.clone()
            };
            let joined = Joins::around(paras, i);
            let base = layout_paragraph_joined(&paras[i], name, fonts, &base_opts, joined);
            let Some((top, bottom)) = ink_vertical(&base, &paras[i], fonts) else {
                continue;
            };
            let ink_height = bottom - top;
            if ink_height <= 0.0 {
                continue;
            }
            let scale = (target_height / ink_height).clamp(0.25, 8.0);
            let mut cap = paras[i].clone();
            cap.format_range(0, cap.len(), &mut |chp| {
                chp.size = ((chp.size as f32 * scale).round() as u16).clamp(2, 3276);
            });
            cap.mark_chp.size = ((cap.mark_chp.size as f32 * scale).round() as u16).clamp(2, 3276);
            self.layout_cache.layouts[i] = Some(std::sync::Arc::new(layout_paragraph_joined(
                &cap, name, fonts, &base_opts, joined,
            )));
        }
    }

    /// Move a drop cap's text within its exclusion frame so the actual ink,
    /// not the font's em box, starts with the first body line.
    pub(super) fn drop_cap_ink_offset(&self, f: &FrameBox, fonts: &Fonts) -> f32 {
        if !f.drop || f.last + 1 >= self.layout_cache.layouts.len() {
            return 0.0;
        }
        let Some(cap) = self.layout_cache.layouts[f.first].as_ref() else {
            return 0.0;
        };
        let Some(body) = self.layout_cache.layouts[f.last + 1].as_ref() else {
            return 0.0;
        };
        match (
            first_ink_top(cap, &self.doc.main.paras[f.first], fonts),
            first_ink_top(body, &self.doc.main.paras[f.last + 1], fonts),
        ) {
            (Some(cap), Some(body)) => (body - cap).clamp(-f.h, f.h),
            _ => 0.0,
        }
    }

    /// The caret is in an empty framed paragraph: pressing Return there
    /// takes the paragraph out of its frame, as it leaves an empty list
    /// item, so there is a way to type past a frame at the end of the text.
    pub(super) fn on_empty_frame(&self) -> bool {
        let p = &self.doc.main.paras[self.sel.focus.para];
        self.sel.is_empty() && p.is_empty() && p.pap.frame.is_some() && !p.pap.in_table
    }

    /// Take the caret's paragraph out of its frame.
    pub(super) fn leave_frame_here(&mut self) {
        let para = self.sel.focus.para;
        self.doc.begin("Unframe", self.sel);
        self.doc
            .format_paras(MAIN, para, para, |pap| pap.frame = None);
        self.finish_edit(self.sel);
    }

    /// Whether frames are placed on the page (not shown in the text).
    pub(super) fn frames_on(&self) -> bool {
        self.page_view || self.headers_wanted || self.printing
    }

    /// Whether any floating table or frame other than a drop cap is
    /// placed, so placing it needs the pages: one placed by the page, or
    /// one in the text that must not hang over a page break.
    pub(super) fn has_page_frames(&self) -> bool {
        self.frames_on()
            && self.doc.main.paras.iter().any(|p| {
                p.pap.frame.is_some_and(|f| f.drop_lines == 0)
                    || p.row.as_ref().is_some_and(|r| r.float.is_some())
            })
    }

    /// Place the frame that starts at paragraph `i`, with the text column
    /// at `y`. None if `i` is not framed. The document's last paragraph is
    /// never taken out of the text, so there is always somewhere to type.
    pub(super) fn place_frame(&self, i: usize, y: f32, fonts: &Fonts) -> Option<FrameBox> {
        let paras = &self.doc.main.paras;
        let f = paras[i].pap.frame?;
        if i + 1 >= paras.len() || paras[i].pap.in_table {
            return None;
        }
        let mut last = i;
        while last + 2 < paras.len()
            && paras[last + 1].pap.frame == Some(f)
            && !paras[last + 1].pap.in_table
        {
            last += 1;
        }
        let layout = |p: usize| self.layout_cache.layouts[p].as_ref();
        let h: f32 = (i..=last)
            .map(|p| layout(p).map_or(0.0, |l| l.height))
            .sum();
        // A drop cap spans body lines, not the oversized letter's line
        // box (which also includes font leading and descent).
        let h = if f.drop_lines > 0 {
            layout(last + 1)
                .and_then(|body| {
                    let count = usize::from(f.drop_lines);
                    let used = count.min(body.lines.len());
                    let line = body.lines.get(used.checked_sub(1)?)?;
                    Some(line.top + line.height * (1 + count - used) as f32)
                })
                .unwrap_or(h)
        } else {
            h
        };
        let pt = |t: i32| t as f32 / 20.0;
        let column = pt(self.column_twips(i));
        // Auto width: as wide as the widest line, so a picture or a drop
        // cap gets a frame its own size.
        let w = if f.drop_lines > 0 {
            layout(i)
                .and_then(|layout| ink_right(layout, &paras[i], fonts))
                .unwrap_or_else(|| f.width.map_or(1.0, pt))
                .clamp(1.0, column)
        } else {
            match f.width {
                Some(t) => pt(t),
                None => (i..=last)
                    .filter_map(layout)
                    .flat_map(|l| l.lines.iter().map(|ln| ln.end_x))
                    .fold(0.0f32, f32::max)
                    .clamp(1.0, column),
            }
        };
        let (x, fy) = self.position_box(&f, (w, h), y, column, paras[i].pap.page_break_before);
        Some(FrameBox {
            first: i,
            last,
            x,
            y: fy,
            w,
            h,
            from_text: pt(f.from_text),
            drop: f.drop_lines > 0,
            table: None,
        })
    }

    /// Where a box `w` by `h` placed as `f` says goes, when it comes at
    /// `y` in a text column `column` wide: its left from the left margin
    /// and its top down the column, in points.
    pub(super) fn position_box(
        &self,
        f: &Frame,
        (w, h): (f32, f32),
        y: f32,
        column: f32,
        page_break: bool,
    ) -> (f32, f32) {
        let pt = |t: i32| t as f32 / 20.0;
        let props = &self.doc.props;
        let page = if self.pagination.pages.is_empty() {
            0
        } else {
            paginate::page_at(&self.pagination.pages, y)
        };
        let fy = if f.drop_lines > 0 {
            y
        } else if f.v == FrameV::InLine || f.v_rel == FrameRel::Column {
            // In line, or measured from the paragraph after it (RTF's
            // \pvpara, .docx's "text"): where the frame comes in the text.
            let down = match f.v {
                FrameV::At(t) if f.v_rel == FrameRel::Column => pt(t),
                _ => 0.0,
            };
            if f.overlay {
                y + down
            } else {
                self.frame_on_one_page(y + down, h, page_break)
            }
        } else if self.pagination.pages.is_empty() {
            y
        } else {
            let text_h = self.page_body_height(page);
            let local = frame_top(
                f,
                h,
                text_h,
                pt(props.page_height),
                self.page_body_top(page),
            );
            self.doc_y_on_page(page, local)
        };
        let (page, column_x, _) = self.on_page(fy);
        // Inside and Outside depend on which side of a spread the page is:
        // page 1 is a right-hand page.
        let (lo, hi) = match f.h_rel {
            FrameRel::Page => {
                let left = pt(self.page_horizontal_margins(page).0) + column_x;
                (-left, pt(props.page_width) - left)
            }
            _ => (0.0, column),
        };
        let x = if f.drop_lines > 0 && f.in_margin {
            -w - pt(f.from_text)
        } else {
            frame_left(f, lo, hi - lo, w, page)
        };
        (x, fy)
    }

    /// Where a frame `h` points tall that would start at document `y`
    /// goes: on the next page when it would hang past the foot of this
    /// one, or when it starts with a page break and is not already at the
    /// top. Frames take no room in the text, so pagination never moves
    /// them.
    fn frame_on_one_page(&self, y: f32, h: f32, page_break: bool) -> f32 {
        if self.pagination.pages.is_empty() {
            return y;
        }
        let (page, _, local) = self.on_page(y);
        let past_foot = local + h > self.page_body_height(page) && local > 0.0;
        if page + 1 < self.pagination.pages.len() && ((page_break && local > 0.5) || past_foot) {
            self.doc_y_on_page(page + 1, 0.0)
        } else {
            y
        }
    }

    /// The foot of the floating object `f`, anchored at document `y`, or
    /// nothing when it does not fit on the page it is anchored to.
    pub(super) fn foot_on_page(&self, f: &FrameBox, y: f32) -> f32 {
        let (page, start) = if self.pagination.pages.is_empty() {
            (0, 0.0)
        } else {
            let page = self.on_page(y).0;
            (page, self.doc_y_on_page(page, 0.0))
        };
        let foot = f.y + f.h;
        if f.drop || foot - start > self.page_body_height(page) + 0.5 {
            0.0
        } else {
            foot
        }
    }

    /// Place the paragraphs, then lay out again the ones a frame now
    /// pushes aside, until nothing changes.
    pub(super) fn place_and_wrap(&mut self, fonts: &mut Fonts, opts: &LayoutOptions) {
        let fonts_table = crate::font_names::display_table(&self.doc, fonts);
        let name = |id: u16| fonts_table.get(id as usize).cloned().unwrap_or_default();
        self.fit_drop_cap_layouts(fonts, opts, &name);
        for round in 0..4 {
            let clears = std::mem::take(&mut self.pagination.table_clears);
            self.pagination.table_clears.clone_from(&clears);
            self.place(fonts);
            let n = self.layout_cache.layouts.len();
            // Table rows before a floating table are placed by where it was.
            let mut again = clears != self.pagination.table_clears;
            if round > 1 {
                self.hold_moving_tables(&clears);
            }
            for i in 0..n {
                let want = self
                    .pagination
                    .want_wrap
                    .get(i)
                    .cloned()
                    .unwrap_or_default();
                if self.pagination.wraps.get(i) == Some(&want) {
                    continue;
                }
                let paras = &self.doc.main.paras;
                let j = Joins::around(paras, i);
                let o = LayoutOptions {
                    width: self.layout_cache.widths[i],
                    wrap: want.clone(),
                    label: self.list_label(i),
                    ..opts.clone()
                };
                self.layout_cache.layouts[i] =
                    Some(layout_paragraph_joined(&paras[i], &name, fonts, &o, j).into());
                self.pagination.wraps[i] = want;
                again = true;
            }
            for &(i, pad) in &self.pagination.want_break_pad {
                let Some(layout) = &mut self.layout_cache.layouts[i] else {
                    continue;
                };
                if (layout.break_pad - pad).abs() > 0.5 {
                    std::sync::Arc::make_mut(layout).set_break_pad(pad);
                    again = true;
                }
            }
            if !again {
                break;
            }
        }
    }

    /// The frames on page `k`: their index and where they are on the page,
    /// in points from its top left corner.
    pub fn page_frames(&self, k: usize) -> Vec<(usize, Rect)> {
        if k >= self.pagination.pages.len() {
            return Vec::new();
        }
        let left = self.page_horizontal_margins(k).0 as f32 / 20.0;
        self.pagination
            .frames
            .iter()
            .enumerate()
            .filter(|(_, f)| f.table.is_none())
            .filter_map(|(i, f)| {
                let (page, x, local) = self.on_page(f.y);
                (page == k).then(|| {
                    (
                        i,
                        Rect::new(left + x + f.x, self.page_body_top(k) + local, f.w, f.h),
                    )
                })
            })
            .collect()
    }

    /// Put frame `i` at (`x`, `y`) points from its page's top left corner,
    /// as dragging it in editable Page Layout does.
    pub fn move_frame(&mut self, i: usize, x: f32, y: f32) {
        let Some(f) = self.pagination.frames.get(i).copied() else {
            return;
        };
        let t = |v: f32| (v * 20.0).round() as i32;
        let sel = self.sel;
        self.doc.begin("Move Frame", sel);
        self.doc.format_paras(MAIN, f.first, f.last, |p| {
            if let Some(fr) = &mut p.frame {
                fr.h = quill_core::FrameH::At(t(x));
                fr.h_rel = FrameRel::Page;
                fr.v = FrameV::At(t(y));
                fr.v_rel = FrameRel::Page;
                fr.drop_lines = 0;
                if fr.from_text == 0 {
                    fr.from_text = 180;
                }
            }
        });
        self.doc.commit(sel);
    }

    pub fn frame_position_point(&self, page: usize, x: f32, y: f32) -> (f32, f32) {
        (
            x - self.area.x - self.page_left(page),
            y - self.area.y + self.scroll_y - self.page_top(page),
        )
    }

    pub fn frame_position_hit(&self, x: f32, y: f32) -> Option<(usize, usize, Rect, f32, f32)> {
        if !self.page_view || !self.area.contains(x, y) {
            return None;
        }
        let page = self.page_at_window(x, y)?;
        let (px, py) = self.frame_position_point(page, x, y);
        for (index, rect) in self.page_frames(page) {
            if rect.contains(px, py) {
                return Some((index, page, rect, px, py));
            }
        }
        None
    }

    pub fn frame_target_rect(&self, page: usize, target: Rect) -> Rect {
        Rect::new(
            self.area.x + self.page_left(page) + target.x,
            self.area.y + self.page_top(page) - self.scroll_y + target.y,
            target.w,
            target.h,
        )
    }

    /// A click on a placed frame: the frame's paragraph under document
    /// point (x, y).
    pub(super) fn frame_at(&self, x: f32, y: f32) -> Option<usize> {
        let f = self
            .pagination
            .frames
            .iter()
            .find(|f| x >= f.x && x < f.x + f.w && y >= f.y && y < f.y + f.h)?;
        if let Some(rows) = f.table.and_then(|k| self.layout_cache.floats.get(k)) {
            let row = rows.iter().rposition(|b| b.top <= y).unwrap_or(0);
            return Some(self.para_in_block(rows, row, x, y));
        }
        (f.first..=f.last)
            .rev()
            .find(|&p| self.layout_cache.tops[p] <= y)
            .or(Some(f.first))
    }

    /// Draw the frames that fall between document y `top` and `bottom`,
    /// with document (0, 0) at (`ox`, `oy`).
    pub(super) fn draw_frames(
        &self,
        paint: &mut Painter,
        focused: bool,
        ox: f32,
        oy: f32,
        top: f32,
        bottom: f32,
    ) {
        for f in &self.pagination.frames {
            if f.y + f.h < top || f.y > bottom {
                continue;
            }
            self.draw_frame(paint, focused, f, ox, oy);
        }
    }

    /// Draw the frames on page `k`, whose text area starts at (`ox`, `oy`).
    /// A frame is drawn whole on the page it starts on, not clipped to the
    /// text the page holds, which may be shorter than the frame.
    pub(super) fn draw_page_frames(
        &self,
        paint: &mut Painter,
        focused: bool,
        k: usize,
        ox: f32,
        oy: f32,
    ) {
        for f in &self.pagination.frames {
            let (page, x, local) = self.on_page(f.y);
            if page == k {
                self.draw_frame(paint, focused, f, ox + x, oy + local - f.y);
            }
        }
    }

    /// Draw frame `f` with document (0, 0) at (`ox`, `oy`).
    fn draw_frame(&self, paint: &mut Painter, focused: bool, f: &FrameBox, ox: f32, oy: f32) {
        if let Some(rows) = f.table.and_then(|k| self.layout_cache.floats.get(k)) {
            let whole = (f32::MIN, f32::MAX);
            self.draw_blocks(paint, focused, (ox, oy), rows, whole, false);
            return;
        }
        let (s, e) = self.sel.range();
        for para in f.first..=f.last {
            let l = self.layout(para);
            let (px, py) = (
                ox + self.layout_cache.xs[para],
                oy + self.layout_cache.tops[para],
            );
            if let Some(bx) = &l.border {
                draw_border_box(paint.c, bx, px, py);
            }
            #[cfg(target_os = "macos")]
            self.draw_grammar_mark(paint.c, para, l, px, py);
            let mut selected = super::drawing::Selected::default();
            if paint.c.screen()
                && !self.sel.is_empty()
                && self.selected_picture().is_none()
                && para >= s.para
                && para <= e.para
            {
                selected = self.draw_selection(paint.c, para, l, (px, py), (s, e), focused);
            }
            self.draw_paragraph(paint, para, l, (px, py), selected);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positioned_frames_move_in_page_layout_without_print_preview() {
        let Some(mut fonts) = crate::test_support::test_fonts() else {
            return;
        };
        let mut view = DocView::new(
            quill_core::text::from_plain_text("Frame content\nBody text"),
            "Frame".into(),
        );
        let frame = Frame {
            h: FrameH::At(1440),
            v: FrameV::At(1440),
            h_rel: FrameRel::Page,
            v_rel: FrameRel::Page,
            width: Some(2880),
            ..Default::default()
        };
        view.doc.main.paras[0].pap.frame = Some(frame);
        view.page_view = true;
        view.area = Rect::new(0.0, 0.0, 900.0, 700.0);
        view.update_layout(&mut fonts);
        let &(index, rect) = view.page_frames(0).first().expect("placed frame");
        let target = view.frame_target_rect(0, rect);
        let hit = view
            .frame_position_hit(target.x + 1.0, target.y + 1.0)
            .unwrap();
        assert_eq!(hit.0, index);
        view.move_frame(index, 90.0, 110.0);
        let moved = view.doc.main.paras[0].pap.frame.unwrap();
        assert_eq!(moved.h, FrameH::At(1800));
        assert_eq!(moved.v, FrameV::At(2200));
        assert_eq!(moved.h_rel, FrameRel::Page);
        assert_eq!(moved.v_rel, FrameRel::Page);
    }

    #[test]
    fn a_frame_low_on_a_page_ended_by_a_break_stays_on_that_page() {
        let Some(mut fonts) = crate::test_support::test_fonts() else {
            return;
        };
        let text = "Frame content\nTitle\u{000C}\nNext page";
        let mut view = DocView::new(quill_core::text::from_plain_text(text), "Break".into());
        view.doc.main.paras[0].pap.frame = Some(Frame {
            h: FrameH::At(1440),
            // Far below the one line of text before the break.
            v: FrameV::At(8000),
            h_rel: FrameRel::Page,
            v_rel: FrameRel::Page,
            width: Some(2880),
            ..Default::default()
        });
        view.page_view = true;
        view.area = Rect::new(0.0, 0.0, 900.0, 700.0);
        view.update_layout(&mut fonts);
        assert_eq!(view.page_frames(0).len(), 1);
        assert!(view.page_frames(1).is_empty());
    }

    #[test]
    fn drop_caps_wrap_the_requested_number_of_body_lines() {
        let Some(mut fonts) = crate::test_support::test_fonts() else {
            return;
        };
        for lines in [2, 3, 4] {
            let mut doc = quill_core::text::from_plain_text(&format!(
                "W\n{}",
                "rapped text flows around the cap and returns to the margin. ".repeat(20)
            ));
            doc.main.paras[0].format_range(0, 1, &mut |c| c.size = 96);
            doc.main.paras[0].pap.frame = Some(Frame {
                drop_lines: lines,
                from_text: 40,
                ..Default::default()
            });
            let mut view = DocView::new(doc, "Drop cap".into());
            view.page_view = true;
            view.area = Rect::new(0.0, 0.0, 900.0, 700.0);
            view.update_layout(&mut fonts);
            let body = view.layout(1);
            for line in &body.lines[..usize::from(lines)] {
                assert!(line.left > 0.0, "line beside {lines}-line cap");
            }
            assert_eq!(body.lines[usize::from(lines)].left, 0.0);
            assert_eq!(view.doc.main.paras[0].chp_of_char(0).size, 96);
        }
    }

    #[test]
    fn a_drop_caps_ink_spans_the_requested_body_lines() {
        let Some(mut fonts) = crate::test_support::test_fonts() else {
            return;
        };
        let mut doc = quill_core::text::from_plain_text(
            "The lighthouse at Harrow Bay has never been the tallest on the coast.",
        );
        assert!(quill_core::tools::drop_cap(
            &mut doc,
            quill_core::StoryId::Main,
            0,
            1,
            quill_core::tools::DropCapLook {
                lines: 3,
                line_height: 320,
                font: 0,
                in_margin: false,
                small_caps: false,
            },
        ));
        let mut view = DocView::new(doc, "Drop cap".into());
        view.page_view = true;
        view.area = Rect::new(0.0, 0.0, 900.0, 700.0);
        view.update_layout(&mut fonts);
        let cap = view.layout_cache.tops[0]
            + first_ink_top(view.layout(0), &view.doc.main.paras[0], &fonts).unwrap();
        let body = view.layout_cache.tops[1]
            + first_ink_top(view.layout(1), &view.doc.main.paras[1], &fonts).unwrap();
        assert!((cap - body).abs() < 0.01, "cap {cap}, body {body}");
        let cap_bottom = view.layout_cache.tops[0]
            + ink_vertical(view.layout(0), &view.doc.main.paras[0], &fonts)
                .unwrap()
                .1;
        let last = &view.layout(1).lines[0];
        let body_baseline =
            view.layout_cache.tops[1] + last.top + last.baseline + last.height * 2.0;
        assert!(
            (cap_bottom - body_baseline).abs() < 0.5,
            "cap {cap_bottom}, body {body_baseline}"
        );
    }

    #[test]
    fn a_drop_caps_indent_ends_at_its_visible_ink() {
        let Some(mut fonts) = crate::test_support::test_fonts() else {
            return;
        };
        // Imported files can carry a much wider frame width than the visible
        // glyph. A drop cap's wrap belongs at the outline instead.
        let doc = quill_formats::rtf::read(
            br#"{\rtf1\ansi\pard\fs15\sa380\brdrt\brdrs Credits\par
                \pard\fs52\dropcapli3\dropcapt1\absw2000 T\par
                \pard\fs23\qj\sa150\sl288\slmult1 he lighthouse at Harrow Bay has never been
                the tallest on the coast, nor the brightest, nor the most photographed.\par}"#,
        )
        .unwrap();
        let mut view = DocView::new(doc, "Drop cap".into());
        view.page_view = true;
        view.area = Rect::new(0.0, 0.0, 900.0, 700.0);
        view.update_layout(&mut fonts);
        let expected = ink_right(view.layout(1), &view.doc.main.paras[1], &fonts).unwrap();
        let frame = view.pagination.frames[0];
        assert!(
            (frame.w - expected).abs() < 0.01,
            "{} != {expected}",
            frame.w
        );
        assert!(frame.w < 100.0, "stored frame width leaked into wrap");
        assert!(view.layout(2).lines[0].left > 0.0);
    }

    #[test]
    fn a_drop_cap_wraps_the_text_beside_it_in_normal_view() {
        let Some(mut fonts) = crate::test_support::test_fonts() else {
            return;
        };
        let doc = quill_formats::rtf::read(
            br#"{\rtf1\ansi\pard\fs52\dropcapli3\dropcapt1\absw2000 T\par
                \pard\fs23\qj\sa150\sl288\slmult1 he lighthouse at Harrow Bay has never been
                the tallest on the coast, nor the brightest, nor the most photographed, but it
                has stood through every storm since the harbor was cut.\par}"#,
        )
        .unwrap();
        let mut view = DocView::new(doc, "Drop cap".into());
        assert!(!view.page_view);
        view.area = Rect::new(0.0, 0.0, 900.0, 700.0);
        view.update_layout(&mut fonts);
        // The body starts beside the cap, not below it, and its first line
        // is pushed in past the cap.
        assert!(view.layout(1).lines[0].left > 0.0);
        let cap_bottom = view.layout_cache.tops[0] + view.layout(0).height;
        assert!(
            view.layout_cache.tops[1] < cap_bottom,
            "text starts below the cap"
        );
    }

    #[test]
    fn framed_paragraphs_wrap_at_the_frame_width() {
        let Some(mut fonts) = crate::test_support::test_fonts() else {
            return;
        };
        let caption = "A caption long enough to need several lines in a narrow frame. ".repeat(3);
        let mut view = DocView::new(
            quill_core::text::from_plain_text(&format!("Picture\n{caption}\nBody text")),
            "Frame".into(),
        );
        let frame = Frame {
            h: FrameH::Right,
            width: Some(2880),
            ..Default::default()
        };
        view.doc.main.paras[0].pap.frame = Some(frame);
        view.doc.main.paras[1].pap.frame = Some(frame);
        view.page_view = true;
        view.area = Rect::new(0.0, 0.0, 900.0, 700.0);
        view.update_layout(&mut fonts);
        let f = view.pagination.frames[0];
        assert_eq!((f.first, f.last, f.w), (0, 1, 144.0));
        let l = view.layout(1);
        assert!(l.lines.len() > 3);
        // end_x counts the space a line ends in.
        assert!(l.lines.iter().all(|ln| ln.end_x < 150.0));
        // Normal view shows the paragraph in the text, at the column's width.
        view.page_view = false;
        view.update_layout(&mut fonts);
        assert!(view.layout(1).lines.iter().any(|ln| ln.end_x > 200.0));
    }

    #[test]
    fn vertical_positions() {
        let f = |v, rel| Frame {
            v,
            v_rel: rel,
            ..Default::default()
        };
        // A 100 point frame, 648 points of text on an 792 point page with
        // a 72 point top margin.
        let top = |fr: Frame| frame_top(&fr, 100.0, 648.0, 792.0, 72.0);
        assert_eq!(top(f(FrameV::Top, FrameRel::Margin)), 0.0);
        assert_eq!(top(f(FrameV::Bottom, FrameRel::Margin)), 548.0);
        assert_eq!(top(f(FrameV::Center, FrameRel::Page)), 274.0);
        assert_eq!(top(f(FrameV::At(2880), FrameRel::Page)), 72.0);
        // Above the text area is kept to its top.
        assert_eq!(top(f(FrameV::Top, FrameRel::Page)), 0.0);
    }

    #[test]
    fn a_frame_in_a_column_narrower_than_the_least_width_is_laid_out() {
        let Some(mut fonts) = crate::test_support::test_fonts() else {
            return;
        };
        let mut view = DocView::new(
            quill_core::text::from_plain_text("Framed\nBody text"),
            "Narrow".into(),
        );
        // An inch and a bit of text in 20 columns: about 7 points each.
        let section = &mut view.doc.section;
        section.columns = 20;
        section.column_spacing = 70;
        view.doc.props.page_width = 5760;
        view.doc.main.paras[0].pap.frame = Some(Frame {
            width: Some(2000),
            ..Default::default()
        });
        view.page_view = true;
        view.area = Rect::new(0.0, 0.0, 900.0, 700.0);
        view.update_layout(&mut fonts);
        assert!(!view.layout(0).lines.is_empty());
    }
}
