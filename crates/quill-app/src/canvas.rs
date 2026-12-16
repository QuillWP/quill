//! A tiny QuickDraw: rectangles, lines, 8x8 patterns and anti-aliased
//! glyphs drawn straight into the window's pixel buffer.
//!
//! Callers work in points (the original's 72 dpi pixels); the canvas
//! multiplies by the display's scale factor. Colors are 0x00RRGGBB.

use quill_layout::fonts::FaceKey;
use quill_layout::{Fonts, GlyphCache, Mask};

/// A rectangle in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    pub fn inset(&self, d: f32) -> Rect {
        Rect::new(
            self.x + d,
            self.y + d,
            (self.w - 2.0 * d).max(0.0),
            (self.h - 2.0 * d).max(0.0),
        )
    }
}

/// Device-pixel rectangle, half-open.
#[derive(Clone, Copy, Debug)]
struct Px {
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
}

pub mod color {
    pub const WHITE: u32 = 0xFFFFFF;
    pub const BLACK: u32 = 0x000000;
    /// Neutral shared control surfaces.
    pub const GRAY: u32 = 0xDDDDDD;
    pub const GRAY_DARK: u32 = 0x888888;
    /// The selection highlight seen in the reference setup.
    pub const HIGHLIGHT: u32 = 0xCCCCFF;
    /// The outline around each selected table cell.
    pub const CELL_OUTLINE: u32 = 0x6A9EEB;
}

/// Color `c` as dark mode shows the interface: grays turn over, so white
/// panels go dark and black labels go light; pale tints darken; strong
/// colors (icons, the accent blue) stay as they are.
pub fn dark_ink(c: u32) -> u32 {
    let (r, g, b) = ((c >> 16) & 255, (c >> 8) & 255, c & 255);
    let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
    if hi - lo < 32 {
        let v = (r + g + b) / 3;
        let d = 0x1E + (255 - v) * (0xE6 - 0x1E) / 255;
        return d << 16 | d << 8 | d;
    }
    if lo > 0xB0 {
        let k = |x: u32| x * 2 / 5;
        return k(r) << 16 | k(g) << 8 | k(b);
    }
    c
}

/// Darkest and lightest grays a dark page uses: white paper turns this
/// near-black, black (and automatic) text this near-white.
pub const PAGE_DARK: u32 = 0x16;
pub const PAGE_LIGHT: u32 = 0xEE;

/// Color `c` as a dark page shows it. Brightness turns over, judged by how
/// bright the eye sees each color, so white paper goes near-black, black
/// text near-white and white text dark, and any text keeps the contrast it
/// had with its highlight or shading. Grays turn over fully; colors move
/// only part of the way, so red still reads as red and blue as blue.
pub fn page_ink(c: u32) -> u32 {
    let (r, g, b) = ((c >> 16) & 255, (c >> 8) & 255, c & 255);
    let chroma = (r.max(g).max(b) - r.min(g).min(b)) as f32;
    let (r, g, b) = (r as f32, g as f32, b as f32);
    let y = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0;
    let (lo, hi) = (PAGE_DARK as f32 / 255.0, PAGE_LIGHT as f32 / 255.0);
    let turned = lo + (1.0 - y) * (hi - lo);
    let k = 1.0 - 0.3 * (chroma / 96.0).min(1.0);
    let t = y + (turned - y) * k;
    // Darken by scaling toward black, lighten by mixing toward white: both
    // keep the hue.
    let map = |v: f32| {
        let v = if t <= y {
            v * t / y.max(1e-6)
        } else {
            255.0 - (255.0 - v) * (1.0 - t) / (1.0 - y).max(1e-6)
        };
        v.round().clamp(0.0, 255.0) as u32
    };
    map(r) << 16 | map(g) << 8 | map(b)
}

/// Color `c` of a toolbar icon in dark mode. Mid grays, which turning over
/// leaves where they were, lift so they stand out on the dark bar.
fn dark_icon_ink(c: u32) -> u32 {
    let d = dark_ink(c);
    let (r, g, b) = ((d >> 16) & 255, (d >> 8) & 255, d & 255);
    if r.max(g).max(b) - r.min(g).min(b) < 32 && (0x50..0xB8).contains(&g) {
        return 0xB8B8B8;
    }
    d
}

/// Coverage-to-alpha curve that darkens light anti-aliasing a little, so
/// black text on white does not look washed out without gamma-correct
/// blending.
fn coverage_lut() -> &'static [u8; 256] {
    use std::sync::OnceLock;
    static LUT: OnceLock<[u8; 256]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut t = [0u8; 256];
        for (i, v) in t.iter_mut().enumerate() {
            *v = ((i as f32 / 255.0).powf(0.8) * 255.0).round() as u8;
        }
        t
    })
}

pub struct Canvas<'a> {
    buf: &'a mut [u32],
    width: i32,
    height: i32,
    pub scale: f32,
    /// Suppress selections, break guides, and page furniture for printer output.
    pub printing: bool,
    clip: Px,
    /// Clips saved by `push_clip`.
    clips: Vec<Px>,
    /// Draw in dark mode's colors (see `dark_ink`).
    pub dark: bool,
    /// Draw the page and its text in a dark page's colors (see
    /// `page_ink`). Set only while the document is drawn in dark mode, never
    /// for printing or export, which do not draw on a `Canvas`.
    pub dark_page: bool,
}

impl<'a> Canvas<'a> {
    pub fn new(buf: &'a mut [u32], width: u32, height: u32, scale: f32) -> Self {
        let (w, h) = (width as i32, height as i32);
        Canvas {
            buf,
            width: w,
            height: h,
            scale,
            printing: false,
            clip: Px {
                x0: 0,
                y0: 0,
                x1: w,
                y1: h,
            },
            clips: Vec::new(),
            dark: false,
            dark_page: false,
        }
    }

    /// The color to draw `c` in: itself, or its dark mode color.
    fn ink(&self, c: u32) -> u32 {
        if self.dark_page {
            page_ink(c)
        } else if self.dark {
            dark_ink(c)
        } else {
            c
        }
    }

    /// Size of the canvas in points.
    pub fn size(&self) -> (f32, f32) {
        (
            self.width as f32 / self.scale,
            self.height as f32 / self.scale,
        )
    }

    fn px(&self, r: Rect) -> Px {
        let s = self.scale;
        Px {
            x0: (r.x * s).round() as i32,
            y0: (r.y * s).round() as i32,
            x1: (r.right() * s).round() as i32,
            y1: (r.bottom() * s).round() as i32,
        }
    }

    fn clipped(&self, p: Px) -> Px {
        Px {
            x0: p.x0.max(self.clip.x0),
            y0: p.y0.max(self.clip.y0),
            x1: p.x1.min(self.clip.x1),
            y1: p.y1.min(self.clip.y1),
        }
    }

    /// Restrict drawing to `r` (within the current clip). Returns the
    /// previous clip so it can be restored.
    pub fn set_clip(&mut self, r: Rect) -> ClipToken {
        let old = self.clip;
        let p = self.px(r);
        // Clips nest: drawing stays inside the one already set too.
        self.clip = Px {
            x0: p.x0.max(old.x0),
            y0: p.y0.max(old.y0),
            x1: p.x1.min(old.x1),
            y1: p.y1.min(old.y1),
        };
        ClipToken(old)
    }

    pub fn restore_clip(&mut self, t: ClipToken) {
        self.clip = t.0;
    }

    /// Draw at `k` times the size from now on (for the window furniture,
    /// which is scaled up from the original's 72 dpi sizes). Returns the old
    /// scale for `set_scale`.
    pub fn zoom(&mut self, k: f32) -> f32 {
        let old = self.scale;
        self.scale *= k;
        old
    }

    pub fn set_scale(&mut self, scale: f32) {
        self.scale = scale;
    }

    /// Width of a one-point line in device pixels, at least 1.
    pub fn hair(&self) -> f32 {
        (self.scale.round().max(1.0)) / self.scale
    }

    pub fn fill(&mut self, r: Rect, color: u32) {
        let color = self.ink(color);
        let p = self.clipped(self.px(r));
        if p.x0 >= p.x1 {
            return;
        }
        for y in p.y0..p.y1 {
            let row = (y * self.width) as usize;
            self.buf[row + p.x0 as usize..row + p.x1 as usize].fill(color);
        }
    }

    /// Lays `color` over a rectangle, `alpha` (0-255) strong, so what is
    /// under it shows through dimmed.
    pub fn shade(&mut self, r: Rect, color: u32, alpha: u32) {
        let color = self.ink(color);
        let p = self.clipped(self.px(r));
        if p.x0 >= p.x1 {
            return;
        }
        let mix = |under: u32, over: u32| (over * alpha + under * (255 - alpha) + 127) / 255;
        for y in p.y0..p.y1 {
            let row = (y * self.width) as usize;
            for d in &mut self.buf[row + p.x0 as usize..row + p.x1 as usize] {
                let channel =
                    |shift: u32| mix((*d >> shift) & 255, (color >> shift) & 255) << shift;
                *d = (*d & 0xFF00_0000) | channel(16) | channel(8) | channel(0);
            }
        }
    }

    /// A diffuse current-macOS panel shadow. The shadow is evaluated as a
    /// rounded-rectangle distance field, giving a soft halo without storing
    /// or shipping a bitmap asset. It is slightly lower than the panel, as
    /// in AppKit's menus and sheets.
    pub fn panel_shadow(&mut self, r: Rect, radius: f32) {
        let sigma = 5.0_f32;
        let reach = 15.0_f32;
        let shadow = Rect::new(r.x, r.y + 3.0, r.w, r.h);
        let bounds = Rect::new(
            shadow.x - reach,
            shadow.y - reach,
            shadow.w + 2.0 * reach,
            shadow.h + 2.0 * reach,
        );
        let p = self.clipped(self.px(bounds));
        let s = self.scale;
        let cx = (shadow.x + shadow.w / 2.0) * s;
        let cy = (shadow.y + shadow.h / 2.0) * s;
        let panel_cy = (r.y + r.h / 2.0) * s;
        let hx = shadow.w * s / 2.0;
        let hy = shadow.h * s / 2.0;
        let rad = radius.min(shadow.w / 2.0).min(shadow.h / 2.0) * s;
        let sigma = sigma * s;
        let reach = reach * s;
        for y in p.y0..p.y1 {
            for x in p.x0..p.x1 {
                let qx = (x as f32 + 0.5 - cx).abs() - (hx - rad);
                let qy = (y as f32 + 0.5 - cy).abs() - (hy - rad);
                let outside = qx.max(0.0).hypot(qy.max(0.0));
                let distance = outside + qx.max(qy).min(0.0) - rad;
                // Skip only the original panel, not the interior of the
                // downward-offset shadow. Skipping the latter leaves a
                // conspicuous clear shelf below the panel on Retina screens.
                let panel_qy = (y as f32 + 0.5 - panel_cy).abs() - (hy - rad);
                let panel_outside = qx.max(0.0).hypot(panel_qy.max(0.0));
                let panel_distance = panel_outside + qx.max(panel_qy).min(0.0) - rad;
                if panel_distance <= 0.0 || distance > reach {
                    continue;
                }
                let alpha =
                    (48.0 * (-distance * distance / (2.0 * sigma * sigma)).exp()).round() as u32;
                if alpha == 0 {
                    continue;
                }
                let pixel = &mut self.buf[(y * self.width + x) as usize];
                let (pr, pg, pb) = ((*pixel >> 16) & 255, (*pixel >> 8) & 255, *pixel & 255);
                let dim = |v: u32| (v * (255 - alpha) + 127) / 255;
                *pixel = (dim(pr) << 16) | (dim(pg) << 8) | dim(pb);
            }
        }
    }

    /// One-point frame inside `r`.
    pub fn frame(&mut self, r: Rect, color: u32) {
        let t = self.hair();
        self.fill(Rect::new(r.x, r.y, r.w, t), color);
        self.fill(Rect::new(r.x, r.bottom() - t, r.w, t), color);
        self.fill(Rect::new(r.x, r.y, t, r.h), color);
        self.fill(Rect::new(r.right() - t, r.y, t, r.h), color);
    }

    pub fn hline(&mut self, x0: f32, x1: f32, y: f32, color: u32) {
        let t = self.hair();
        self.fill(Rect::new(x0, y, x1 - x0, t), color);
    }

    pub fn vline(&mut self, x: f32, y0: f32, y1: f32, color: u32) {
        let t = self.hair();
        self.fill(Rect::new(x, y0, t, y1 - y0), color);
    }

    /// A dotted horizontal line, one point on and one off, like QuickDraw's
    /// gray pen pattern.
    pub fn dotted_hline(&mut self, x0: f32, x1: f32, y: f32, color: u32) {
        let mut x = x0.floor();
        while x < x1 {
            if (x as i32) % 2 == 0 {
                self.fill(Rect::new(x, y, 1.0, self.hair()), color);
            }
            x += 1.0;
        }
    }

    /// A filled, anti-aliased circle centered on (`cx`, `cy`), radius `r`, in
    /// points.
    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, color: u32) {
        let color = self.ink(color);
        let s = self.scale;
        let (pcx, pcy, pr) = (cx * s, cy * s, r * s);
        let x0 = ((pcx - pr).floor() as i32).max(self.clip.x0);
        let x1 = ((pcx + pr).ceil() as i32).min(self.clip.x1);
        let y0 = ((pcy - pr).floor() as i32).max(self.clip.y0);
        let y1 = ((pcy + pr).ceil() as i32).min(self.clip.y1);
        let (fr, fg, fb) = ((color >> 16) & 255, (color >> 8) & 255, color & 255);
        for y in y0..y1 {
            for x in x0..x1 {
                let dx = x as f32 + 0.5 - pcx;
                let dy = y as f32 + 0.5 - pcy;
                let a = (pr - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
                if a <= 0.0 {
                    continue;
                }
                let a = (a * 255.0) as u32;
                let d = &mut self.buf[(y * self.width + x) as usize];
                let (br, bg, bb) = ((*d >> 16) & 255, (*d >> 8) & 255, *d & 255);
                let mix = |f: u32, b: u32| (b * (255 - a) + f * a + 127) / 255;
                *d = (mix(fr, br) << 16) | (mix(fg, bg) << 8) | mix(fb, bb);
            }
        }
    }

    /// Fill a polygon given by its corners in points, anti-aliased.
    pub fn polygon(&mut self, corners: &[(f32, f32)], color: u32) {
        if corners.len() < 3 {
            return;
        }
        let color = self.ink(color);
        let s = self.scale;
        let fold = |f: fn(f32, f32) -> f32, pick: fn(&(f32, f32)) -> f32| {
            corners.iter().map(pick).fold(pick(&corners[0]), f) * s
        };
        let (left, top) = (
            fold(f32::min, |p| p.0).floor(),
            fold(f32::min, |p| p.1).floor(),
        );
        let width = (fold(f32::max, |p| p.0) - left).ceil() as usize + 1;
        let height = (fold(f32::max, |p| p.1) - top).ceil() as usize + 1;
        let mut r = ab_glyph_rasterizer::Rasterizer::new(width, height);
        let at = |p: (f32, f32)| ab_glyph_rasterizer::point(p.0 * s - left, p.1 * s - top);
        for (i, &p) in corners.iter().enumerate() {
            r.draw_line(at(p), at(corners[(i + 1) % corners.len()]));
        }
        let (fr, fg, fb) = ((color >> 16) & 255, (color >> 8) & 255, color & 255);
        let (ox, oy) = (left as i32, top as i32);
        r.for_each_pixel_2d(|x, y, a| {
            let (x, y) = (ox + x as i32, oy + y as i32);
            let a = (a.min(1.0) * 255.0) as u32;
            if a == 0
                || x < self.clip.x0
                || x >= self.clip.x1
                || y < self.clip.y0
                || y >= self.clip.y1
            {
                return;
            }
            let d = &mut self.buf[(y * self.width + x) as usize];
            let (br, bg, bb) = ((*d >> 16) & 255, (*d >> 8) & 255, *d & 255);
            let mix = |f: u32, b: u32| (b * (255 - a) + f * a + 127) / 255;
            *d = (mix(fr, br) << 16) | (mix(fg, bg) << 8) | mix(fb, bb);
        });
    }

    /// Blend a glyph mask with its origin at device pixel (`ox`, `oy`).
    pub fn mask(&mut self, m: &Mask, ox: i32, oy: i32, color: u32) {
        let color = self.ink(color);
        let lut = coverage_lut();
        let x0 = ox + m.left;
        let y0 = oy + m.top;
        let (fr, fg, fb) = ((color >> 16) & 255, (color >> 8) & 255, color & 255);
        for my in 0..m.height as i32 {
            let y = y0 + my;
            if y < self.clip.y0 || y >= self.clip.y1 {
                continue;
            }
            let row = (y * self.width) as usize;
            let src = (my as u32 * m.width) as usize;
            for mx in 0..m.width as i32 {
                let x = x0 + mx;
                if x < self.clip.x0 || x >= self.clip.x1 {
                    continue;
                }
                let a = lut[m.data[src + mx as usize] as usize] as u32;
                if a == 0 {
                    continue;
                }
                let d = &mut self.buf[row + x as usize];
                if a == 255 {
                    *d = color;
                    continue;
                }
                let (br, bg, bb) = ((*d >> 16) & 255, (*d >> 8) & 255, *d & 255);
                let mix = |f: u32, b: u32| (b * (255 - a) + f * a + 127) / 255;
                *d = (mix(fr, br) << 16) | (mix(fg, bg) << 8) | mix(fb, bb);
            }
        }
    }

    /// Blend premultiplied 0xAARRGGBB pixels, `w` wide, with their top left
    /// at device pixel (`ox`, `oy`), faded to `alpha` (0-255).
    /// How opaque a button that can't be used now is drawn. Dark mode needs
    /// more, or a faded icon sinks into the bar.
    pub fn faded(&self) -> u8 {
        if self.dark { 140 } else { 80 }
    }

    pub fn image(&mut self, px: &[u32], w: u32, ox: i32, oy: i32, alpha: u32) {
        let h = px.len() as i32 / w.max(1) as i32;
        for iy in 0..h {
            let y = oy + iy;
            if y < self.clip.y0 || y >= self.clip.y1 {
                continue;
            }
            for ix in 0..w as i32 {
                let x = ox + ix;
                if x < self.clip.x0 || x >= self.clip.x1 {
                    continue;
                }
                let mut s = px[(iy * w as i32 + ix) as usize];
                let sa = (s >> 24) * alpha / 255;
                if sa == 0 {
                    continue;
                }
                if self.dark {
                    // Unpremultiply, take the dark color, premultiply again.
                    let a = (s >> 24).max(1);
                    let un = |sh: u32| (((s >> sh) & 255) * 255 / a).min(255);
                    let c = dark_icon_ink(un(16) << 16 | un(8) << 8 | un(0));
                    let pre = |sh: u32| ((c >> sh) & 255) * a / 255;
                    s = a << 24 | pre(16) << 16 | pre(8) << 8 | pre(0);
                }
                let d = &mut self.buf[(y * self.width + x) as usize];
                let ch = |sh: u32| {
                    let sc = ((s >> sh) & 255) * alpha / 255;
                    let dc = (*d >> sh) & 255;
                    (sc + (dc * (255 - sa) + 127) / 255).min(255)
                };
                *d = (ch(16) << 16) | (ch(8) << 8) | ch(0);
            }
        }
    }

    /// Draw decoded picture pixels into `dst` (points). `src` is the part
    /// of the image shown, as fractions of its width and height (left, top,
    /// right, bottom); beyond 0..1 is white space. Smoothed by bilinear
    /// sampling.
    /// Draw a screen picture shrunk from `d`, as `picture` does, but keep the
    /// resampled pixels for next time. Scaling every pixel of a large
    /// picture on every frame made scrolling and typing crawl; with the
    /// result kept, a frame only copies rows.
    pub fn picture_cached(
        &mut self,
        d: &std::rc::Rc<crate::image::Decoded>,
        src: [f32; 4],
        dst: Rect,
    ) {
        let p = self.px(dst);
        let (pw, ph) = ((p.x1 - p.x0).max(1), (p.y1 - p.y0).max(1));
        // Small pictures and ones too big to keep (zoomed far in) are
        // drawn directly.
        let area = i64::from(pw) * i64::from(ph);
        if !(SCALED_MIN_AREA..=SCALED_MAX_AREA).contains(&area) {
            self.picture(d, src, dst);
            return;
        }
        let key = [
            src[0].to_bits(),
            src[1].to_bits(),
            src[2].to_bits(),
            src[3].to_bits(),
        ];
        let c = self.clipped(p);
        SCALED.with(|cache| {
            let mut cache = cache.borrow_mut();
            // Pictures whose document has gone give their pixels back.
            cache.retain(|e| e.d.strong_count() > 0);
            let at = cache.iter().position(|e| {
                std::ptr::eq(e.d.as_ptr(), std::rc::Rc::as_ptr(d))
                    && e.src == key
                    && e.size == (pw, ph)
            });
            let e = match at {
                // The newest are kept at the end.
                Some(i) => {
                    let e = cache.remove(i);
                    cache.push(e);
                    cache.last()
                }
                None => {
                    let mut px = Vec::with_capacity(area as usize);
                    let mut opaque = true;
                    for y in 0..ph {
                        for x in 0..pw {
                            let v = sample_picture(d, src, pw as f32, ph as f32, x, y);
                            opaque &= v >> 24 == 255;
                            px.push(v);
                        }
                    }
                    cache.push(ScaledPicture {
                        d: std::rc::Rc::downgrade(d),
                        src: key,
                        size: (pw, ph),
                        px,
                        opaque,
                    });
                    let bytes = |cache: &[ScaledPicture]| -> usize {
                        cache.iter().map(|e| e.px.len() * 4).sum()
                    };
                    while cache.len() > SCALED_KEPT
                        || (cache.len() > 1 && bytes(&cache) > SCALED_BYTES)
                    {
                        cache.remove(0);
                    }
                    cache.last()
                }
            };
            let Some(e) = e else { return };
            for y in c.y0..c.y1 {
                let n = (c.x1 - c.x0).max(0) as usize;
                let from = ((y - p.y0) * pw + (c.x0 - p.x0)) as usize;
                let to = (y * self.width + c.x0) as usize;
                let row = &e.px[from..from + n];
                if e.opaque {
                    // Fully opaque rows are a copy.
                    for (o, s) in self.buf[to..to + n].iter_mut().zip(row) {
                        *o = *s & 0x00FF_FFFF;
                    }
                } else {
                    for (o, s) in self.buf[to..to + n].iter_mut().zip(row) {
                        blend_picture_pixel(o, *s);
                    }
                }
            }
        });
    }

    pub fn picture(&mut self, d: &crate::image::Decoded, src: [f32; 4], dst: Rect) {
        let p = self.px(dst);
        let c = self.clipped(p);
        let (pw, ph) = ((p.x1 - p.x0).max(1) as f32, (p.y1 - p.y0).max(1) as f32);
        for y in c.y0..c.y1 {
            for x in c.x0..c.x1 {
                let v = sample_picture(d, src, pw, ph, x - p.x0, y - p.y0);
                if v >> 24 == 0 {
                    continue;
                }
                blend_picture_pixel(&mut self.buf[(y * self.width + x) as usize], v);
            }
        }
    }

    /// Draw one glyph with its pen at (`x`, `baseline`) in points.
    pub fn glyph(
        &mut self,
        fonts: &Fonts,
        cache: &mut GlyphCache,
        PlacedGlyph {
            face,
            id,
            size,
            x,
            baseline,
        }: PlacedGlyph,
        color: u32,
    ) {
        if let Some(g) = crate::color_glyph::get(fonts, face, id, size * self.scale) {
            self.picture(&g.pixels, [0.0, 0.0, 1.0, 1.0], g.rect(x, baseline, size));
            return;
        }
        let s = self.scale;
        let px = x * s;
        let ox = px.floor();
        let oy = (baseline * s).round() as i32;
        let m = cache.get(fonts, face, id, size * s, px - ox);
        self.mask(m, ox as i32, oy, color);
    }
}

/// Pictures smaller than this (in device pixels) are drawn directly: they
/// are glyphs and icons, which come and go.
const SCALED_MIN_AREA: i64 = 16_384;
/// Pictures larger than this (16 MB of pixels) are not kept.
const SCALED_MAX_AREA: i64 = 4_000_000;
/// How many resampled pictures are kept, and how many bytes of pixels
/// they may hold between them.
const SCALED_KEPT: usize = 6;
const SCALED_BYTES: usize = 48_000_000;

/// A picture resampled to the size it was last drawn at.
struct ScaledPicture {
    /// The picture it came from. Weak, so a closed document's pictures are
    /// not kept alive here; while it is held, no other picture can be given
    /// the same address.
    d: std::rc::Weak<crate::image::Decoded>,
    src: [u32; 4],
    size: (i32, i32),
    px: Vec<u32>,
    opaque: bool,
}

thread_local! {
    static SCALED: std::cell::RefCell<Vec<ScaledPicture>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The color (premultiplied ARGB) of pixel (`x`, `y`) of a picture drawn
/// `pw` x `ph` device pixels wide, showing the part `src` of `d`, by bilinear
/// sampling. Pixels outside the part are clear.
fn sample_picture(
    d: &crate::image::Decoded,
    src: [f32; 4],
    pw: f32,
    ph: f32,
    x: i32,
    y: i32,
) -> u32 {
    let (w, h) = (d.w as i32, d.h as i32);
    let at = |x: i32, y: i32| d.px[(y.clamp(0, h - 1) * w + x.clamp(0, w - 1)) as usize];
    let fy = src[1] + y as f32 / ph * (src[3] - src[1]);
    let fx = src[0] + x as f32 / pw * (src[2] - src[0]);
    if !(0.0..1.0).contains(&fy) || !(0.0..1.0).contains(&fx) {
        return 0;
    }
    let v = fy * h as f32 - 0.5;
    let (y0, ty) = (v.floor() as i32, v - v.floor());
    let u = fx * w as f32 - 0.5;
    let (x0, tx) = (u.floor() as i32, u - u.floor());
    let (a, b, cc, dd) = (
        at(x0, y0),
        at(x0 + 1, y0),
        at(x0, y0 + 1),
        at(x0 + 1, y0 + 1),
    );
    let ch = |sh: u32| {
        let f = |p: u32| ((p >> sh) & 255) as f32;
        let top = f(a) + (f(b) - f(a)) * tx;
        let bot = f(cc) + (f(dd) - f(cc)) * tx;
        (top + (bot - top) * ty).round() as u32
    };
    (ch(24) << 24) | (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

/// Lay a premultiplied ARGB pixel over `o`.
fn blend_picture_pixel(o: &mut u32, s: u32) {
    let sa = s >> 24;
    if sa == 0 {
        return;
    }
    let mix = |sh: u32| (((s >> sh) & 255) + ((*o >> sh) & 255) * (255 - sa) / 255).min(255);
    *o = (mix(16) << 16) | (mix(8) << 8) | mix(0);
}

pub struct ClipToken(Px);

/// Fill `r` with its corners rounded to radius `rad`, on any surface: the
/// straight middle as one block, the rounded ends in quarter-point strips.
pub fn round_rect(s: &mut dyn Surface, r: Rect, rad: f32, color: u32) {
    let rad = rad.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    s.fill(Rect::new(r.x, r.y + rad, r.w, r.h - 2.0 * rad), color);
    let step: f32 = 0.25;
    let mut d = 0.0;
    while d < rad {
        let h = step.min(rad - d);
        // How far in the curve is at the middle of this strip.
        let dy = rad - (d + h / 2.0);
        let inset = rad - (rad * rad - dy * dy).max(0.0).sqrt();
        let w = r.w - 2.0 * inset;
        s.fill(Rect::new(r.x + inset, r.y + d, w, h), color);
        s.fill(Rect::new(r.x + inset, r.bottom() - d - h, w, h), color);
        d += h;
    }
}

/// One glyph to draw: which glyph of which face, at what size, with its
/// pen at (`x`, `baseline`) in points.
#[derive(Clone, Copy, Debug)]
pub struct PlacedGlyph {
    pub face: FaceKey,
    pub id: quill_layout::GlyphId,
    pub size: f32,
    pub x: f32,
    pub baseline: f32,
}

/// Something the page-drawing code can draw on: the window's canvas, or a
/// page of a PDF. Coordinates are in points.
pub trait Surface {
    fn fill(&mut self, r: Rect, color: u32);
    /// A flat-ended stroke with optional dash and gap lengths in points.
    fn stroke(
        &mut self,
        from: (f32, f32),
        to: (f32, f32),
        width: f32,
        color: u32,
        dash: Option<(f32, f32)>,
    );
    /// The thinnest line worth drawing, in points.
    fn hair(&self) -> f32;
    /// A filled circle `diameter` points across, centered on `center`.
    /// Surfaces that cannot draw curves fill its square.
    fn dot(&mut self, center: (f32, f32), diameter: f32, color: u32) {
        let r = diameter / 2.0;
        self.fill(
            Rect::new(center.0 - r, center.1 - r, diameter, diameter),
            color,
        );
    }
    /// One device pixel, in points: the finest line the surface can show.
    fn pixel(&self) -> f32 {
        self.hair()
    }
    fn glyph(&mut self, fonts: &Fonts, cache: &mut GlyphCache, glyph: PlacedGlyph, color: u32);
    /// The original characters represented by the following drawn glyph.
    fn begin_actual_text(&mut self, _text: &str) {}
    fn end_actual_text(&mut self) {}

    /// Limit drawing to `r` (within any clip already set) until `pop_clip`.
    fn push_clip(&mut self, r: Rect);
    fn pop_clip(&mut self);
    /// Drawing for the screen: selections, page edges and marks show.
    fn screen(&self) -> bool {
        true
    }

    /// Draw a picture, scaled and cropped, into `r`.
    fn picture(&mut self, pic: &quill_core::Picture, r: Rect);

    fn frame(&mut self, r: Rect, color: u32) {
        let t = self.hair();
        self.fill(Rect::new(r.x, r.y, r.w, t), color);
        self.fill(Rect::new(r.x, r.bottom() - t, r.w, t), color);
        self.fill(Rect::new(r.x, r.y, t, r.h), color);
        self.fill(Rect::new(r.right() - t, r.y, t, r.h), color);
    }

    fn hline(&mut self, x0: f32, x1: f32, y: f32, color: u32) {
        let t = self.hair();
        self.fill(Rect::new(x0, y, x1 - x0, t), color);
    }

    fn vline(&mut self, x: f32, y0: f32, y1: f32, color: u32) {
        let t = self.hair();
        self.fill(Rect::new(x, y0, t, y1 - y0), color);
    }

    /// One point on, one off.
    fn dotted_hline(&mut self, x0: f32, x1: f32, y: f32, color: u32) {
        let t = self.hair();
        let mut x = x0.floor();
        while x < x1 {
            if (x as i32) % 2 == 0 {
                self.fill(Rect::new(x, y, 1.0, t), color);
            }
            x += 1.0;
        }
    }
}

impl Surface for Canvas<'_> {
    fn screen(&self) -> bool {
        !self.printing
    }

    fn fill(&mut self, r: Rect, color: u32) {
        Canvas::fill(self, r, color)
    }

    fn stroke(
        &mut self,
        from: (f32, f32),
        to: (f32, f32),
        width: f32,
        color: u32,
        dash: Option<(f32, f32)>,
    ) {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let length = dx.hypot(dy);
        if length <= 0.0 {
            return;
        }
        let (ux, uy) = (dx / length, dy / length);
        let half = width / 2.0;
        // Trim offscreen portions before rasterizing, keeping the dot phase.
        let mut start: f32 = 0.0;
        let mut end = length;
        for (origin, unit, lo, hi) in [
            (from.0, ux, self.clip.x0, self.clip.x1),
            (from.1, uy, self.clip.y0, self.clip.y1),
        ] {
            let low = lo as f32 / self.scale - half;
            let high = hi as f32 / self.scale + half;
            if unit == 0.0 {
                if origin < low || origin > high {
                    return;
                }
                continue;
            }
            let (a, b) = ((low - origin) / unit, (high - origin) / unit);
            start = start.max(a.min(b));
            end = end.min(a.max(b));
        }
        if end <= start {
            return;
        }
        let mut segment = |a: f32, b: f32| {
            let (x0, y0) = (from.0 + ux * a, from.1 + uy * a);
            let (x1, y1) = (from.0 + ux * b, from.1 + uy * b);
            let (nx, ny) = (-uy * half, ux * half);
            self.polygon(
                &[
                    (x0 + nx, y0 + ny),
                    (x1 + nx, y1 + ny),
                    (x1 - nx, y1 - ny),
                    (x0 - nx, y0 - ny),
                ],
                color,
            );
        };
        if let Some((mark, gap)) = dash {
            let period = mark + gap;
            for dot in ((start / period).floor() as i32)..((end / period).ceil() as i32) {
                let a = period * dot as f32;
                if a + mark > start {
                    segment(a.max(start), (a + mark).min(end));
                }
            }
        } else {
            segment(start, end);
        }
    }

    fn hair(&self) -> f32 {
        Canvas::hair(self)
    }

    fn dot(&mut self, center: (f32, f32), diameter: f32, color: u32) {
        let r = diameter / 2.0;
        let (x0, y0) = (center.0 - r, center.1 - r);
        let s = self.scale;
        let (cx0, cx1) = (self.clip.x0 as f32 / s, self.clip.x1 as f32 / s);
        let (cy0, cy1) = (self.clip.y0 as f32 / s, self.clip.y1 as f32 / s);
        if x0 > cx1 || x0 + diameter < cx0 || y0 > cy1 || y0 + diameter < cy0 {
            return;
        }
        // Enough corners that the edge looks round at this size in pixels.
        let corners = ((diameter * s * 1.5).ceil() as usize).clamp(8, 48);
        let circle: Vec<_> = (0..corners)
            .map(|i| {
                let a = i as f32 * std::f32::consts::TAU / corners as f32;
                (center.0 + r * a.cos(), center.1 + r * a.sin())
            })
            .collect();
        self.polygon(&circle, color);
    }

    fn pixel(&self) -> f32 {
        1.0 / self.scale
    }

    fn glyph(
        &mut self,
        fonts: &Fonts,
        cache: &mut GlyphCache,
        PlacedGlyph {
            face,
            id,
            size,
            x,
            baseline,
        }: PlacedGlyph,
        color: u32,
    ) {
        Canvas::glyph(
            self,
            fonts,
            cache,
            PlacedGlyph {
                face,
                id,
                size,
                x,
                baseline,
            },
            color,
        )
    }

    fn push_clip(&mut self, r: Rect) {
        let old = self.set_clip(r);
        self.clips.push(old.0);
    }

    fn pop_clip(&mut self) {
        if let Some(c) = self.clips.pop() {
            self.clip = c;
        }
    }

    fn frame(&mut self, r: Rect, color: u32) {
        Canvas::frame(self, r, color)
    }

    fn hline(&mut self, x0: f32, x1: f32, y: f32, color: u32) {
        Canvas::hline(self, x0, x1, y, color)
    }

    fn vline(&mut self, x: f32, y0: f32, y1: f32, color: u32) {
        Canvas::vline(self, x, y0, y1, color)
    }

    fn dotted_hline(&mut self, x0: f32, x1: f32, y: f32, color: u32) {
        Canvas::dotted_hline(self, x0, x1, y, color)
    }

    fn picture(&mut self, pic: &quill_core::Picture, r: Rect) {
        let src = crop_fractions(pic);
        // Pixels needed for the whole image at this size on screen.
        let need_w = r.w * self.scale / (src[2] - src[0]).max(0.01);
        let need_h = r.h * self.scale / (src[3] - src[1]).max(0.01);
        match crate::image::for_screen(pic, need_w, need_h) {
            Some(d) => Canvas::picture_cached(self, &d, src, r),
            None => {
                // Cannot decode: a gray box with a cross, so it shows.
                Canvas::frame(self, r, color::GRAY_DARK);
            }
        }
    }
}

/// The part of a picture that shows, as fractions of its width and height:
/// left, top, right, bottom.
pub fn crop_fractions(pic: &quill_core::Picture) -> [f32; 4] {
    let c = &pic.crop;
    let k = quill_core::picture::CROP_WHOLE as f32;
    [
        c.left as f32 / k,
        c.top as f32 / k,
        1.0 - c.right as f32 / k,
        1.0 - c.bottom as f32 / k,
    ]
}

/// The font of an interface label: family, size in points, weight and slant.
#[derive(Clone, Copy, Debug)]
pub struct LabelFont<'a> {
    pub family: &'a str,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
}

impl<'a> LabelFont<'a> {
    /// An upright label font, bold or not.
    pub fn new(family: &'a str, size: f32, bold: bool) -> Self {
        LabelFont {
            family,
            size,
            bold,
            italic: false,
        }
    }

    /// The same font in italic.
    pub fn italic(self) -> Self {
        LabelFont {
            italic: true,
            ..self
        }
    }
}

/// Simple single-line text for interface labels.
pub struct Label<'f> {
    pub fonts: &'f mut Fonts,
    pub cache: &'f mut GlyphCache,
}

impl Label<'_> {
    /// Width of `text` in points.
    pub fn width(&mut self, font: &str, size: f32, bold: bool, text: &str) -> f32 {
        let face = self.fonts.resolve(font, bold, false);
        let mut w = 0.0;
        for c in text.chars() {
            let (f, g) = self.fonts.glyph(face, c);
            w += self.fonts.advance(f, g, size);
        }
        w
    }

    /// The baseline that centres a line of `font` in a band `height` tall
    /// starting at `top`, from the face's ascent and descent, so labels
    /// stay centred at any font or size.
    pub fn baseline(&mut self, font: LabelFont, top: f32, height: f32) -> f32 {
        let face = self.fonts.resolve(font.family, font.bold, font.italic);
        let m = self.fonts.vmetrics(face, font.size);
        top + (height + m.ascent - m.descent) / 2.0
    }

    /// `text` cut to fit `max` points, ending in an ellipsis when cut.
    pub fn fit(&mut self, font: LabelFont, text: &str, max: f32) -> String {
        let width = |l: &mut Self, t: &str| l.width(font.family, font.size, font.bold, t);
        if width(self, text) <= max {
            return text.to_string();
        }
        let mut chars: Vec<char> = text.chars().collect();
        while !chars.is_empty() {
            chars.pop();
            let cut: String = chars.iter().collect::<String>().trim_end().to_string() + "…";
            if width(self, &cut) <= max {
                return cut;
            }
        }
        "…".to_string()
    }

    /// Draw `text` in `font` with its baseline at `y`. Returns the width.
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        LabelFont {
            family: font,
            size,
            bold,
            italic,
        }: LabelFont,
        x: f32,
        y: f32,
        text: &str,
        color: u32,
    ) -> f32 {
        let face = self.fonts.resolve(font, bold, italic);
        let mut pen = x;
        for c in text.chars() {
            let (f, g) = self.fonts.glyph(face, c);
            canvas.glyph(
                self.fonts,
                self.cache,
                PlacedGlyph {
                    face: f,
                    id: g,
                    size,
                    x: pen,
                    baseline: y,
                },
                color,
            );
            pen += self.fonts.advance(f, g, size);
        }
        pen - x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampled_pictures_go_with_their_pictures_and_stay_in_budget() {
        let (w, h) = (2000, 2000);
        let mut buf = vec![0u32; (w * h) as usize];
        let mut c = Canvas::new(&mut buf, w, h, 1.0);
        let picture = || {
            std::rc::Rc::new(crate::image::Decoded {
                w: 4,
                h: 4,
                px: vec![0xFF00_0000; 16],
            })
        };
        let kept = || SCALED.with(|s| s.borrow().len());
        let bytes = || SCALED.with(|s| s.borrow().iter().map(|e| e.px.len() * 4).sum::<usize>());
        let whole = [0.0, 0.0, 1.0, 1.0];
        let a = picture();
        c.picture_cached(&a, whole, Rect::new(0.0, 0.0, 200.0, 200.0));
        assert_eq!(kept(), 1);
        // Closing the document drops the picture, and with it the pixels.
        drop(a);
        let b = picture();
        c.picture_cached(&b, whole, Rect::new(0.0, 0.0, 200.0, 200.0));
        assert_eq!(kept(), 1);
        // Large pictures are kept only up to the byte budget.
        let big: Vec<_> = (0..4).map(|_| picture()).collect();
        for p in &big {
            c.picture_cached(p, whole, Rect::new(0.0, 0.0, 1900.0, 1900.0));
            assert!(bytes() <= SCALED_BYTES);
        }
        assert!(kept() < 5);
    }

    #[test]
    fn dark_mode_turns_grays_over_and_keeps_strong_colors() {
        let gray = |c: u32| c & 0xFF;
        assert!(gray(dark_ink(color::WHITE)) < 0x30);
        assert!(gray(dark_ink(color::BLACK)) > 0xD0);
        // Lighter stays lighter than darker, the other way round.
        assert!(gray(dark_ink(color::GRAY)) < gray(dark_ink(color::GRAY_DARK)));
        assert_eq!(dark_ink(0x0A84FF), 0x0A84FF);
        assert!(dark_ink(color::HIGHLIGHT) & 0xFF < 0x80);
        // Only while drawing in dark mode.
        let mut buf = vec![0u32; 4];
        let mut c = Canvas::new(&mut buf, 2, 2, 1.0);
        c.fill(Rect::new(0.0, 0.0, 1.0, 1.0), color::WHITE);
        c.dark = true;
        c.fill(Rect::new(1.0, 0.0, 1.0, 1.0), color::WHITE);
        assert_eq!(buf[0], color::WHITE);
        assert_eq!(buf[1], dark_ink(color::WHITE));
    }

    #[test]
    fn a_dark_page_turns_brightness_over_and_keeps_hues() {
        let gray = |c: u32| c & 0xFF;
        assert_eq!(page_ink(color::WHITE), 0x161616);
        assert_eq!(page_ink(color::BLACK), 0xEEEEEE);
        // Grays keep their order, the other way round.
        assert!(gray(page_ink(0x404040)) > gray(page_ink(0xC0C0C0)));
        let parts = |c: u32| ((c >> 16) & 255, (c >> 8) & 255, c & 255);
        // Red stays red, lighter; navy turns light but stays blue.
        let (r, g, b) = parts(page_ink(0xFF0000));
        assert!(r == 255 && g > 0x40 && g == b);
        let (r, g, b) = parts(page_ink(0x000080));
        assert!(b > r && r == g && r > 0x80);
        // A yellow highlight goes dark, so the white text on it can be read.
        let (r, g, b) = parts(page_ink(0xFFFF00));
        assert!(r == g && r < 0x80 && b == 0);
        // Text keeps its contrast with what is behind it.
        let luma = |c: u32| {
            let (r, g, b) = parts(c);
            0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32
        };
        for (text, back) in [(0x000000, 0xFFFF00), (0xFFFFFF, 0x000080)] {
            let before = luma(back) - luma(text);
            let after = luma(page_ink(back)) - luma(page_ink(text));
            assert!(before * after < 0.0 && after.abs() > 80.0);
        }
        // The page's colors win over the interface's while it is drawn.
        let mut buf = vec![0u32; 1];
        let mut c = Canvas::new(&mut buf, 1, 1, 1.0);
        c.dark = true;
        c.dark_page = true;
        c.fill(Rect::new(0.0, 0.0, 1.0, 1.0), color::WHITE);
        assert_eq!(buf[0], page_ink(color::WHITE));
    }

    #[test]
    fn fills_outside_the_canvas_do_nothing() {
        let mut buf = vec![0u32; 20 * 10];
        let mut c = Canvas::new(&mut buf, 20, 10, 1.0);
        c.fill(Rect::new(25.0, 9.0, 10.0, 3.0), 0xFF);
        c.fill(Rect::new(-15.0, 0.0, 10.0, 3.0), 0xFF);
        c.fill(Rect::new(18.0, 9.0, 10.0, 3.0), 0xFF);
        assert_eq!(buf.iter().filter(|&&p| p == 0xFF).count(), 2);
    }

    #[test]
    fn panel_shadow_is_soft_and_extends_beyond_the_panel() {
        let mut buf = vec![0xFFFFFFu32; 40 * 40];
        let mut c = Canvas::new(&mut buf, 40, 40, 1.0);
        c.panel_shadow(Rect::new(10.0, 10.0, 20.0, 20.0), 5.0);
        assert_eq!(buf[20 * 40 + 20], 0xFFFFFF); // opaque panel area is skipped
        assert!(buf[30 * 40 + 20] < 0xFFFFFF); // no clear shelf below it
        assert!(buf[34 * 40 + 20] < 0xFFFFFF); // diffuse halo below it
        assert_eq!(buf[0], 0xFFFFFF); // but not across the whole canvas
    }
}
