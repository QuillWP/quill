//! Paragraph, table, border, and glyph painting primitives.

use super::{BLINK, Block, DocView, RowGeom, SECTION_PAD, TEXT_TOP};
use crate::canvas::{Canvas, PlacedGlyph, Rect, Surface, color};
use quill_core::Position;
use quill_core::para::{Mark, Paragraph, chars};
use quill_core::props::{BorderLine, BorderStyle, CharProps};
use quill_layout::layout::{Kind, Line, RuleKind};
use quill_layout::{BorderBox, Fonts, GlyphCache, Joins, ParaLayout, border_width};
use std::time::{Duration, Instant};

/// Where text is drawn and what it is drawn with: the surface (a window,
/// a printed page or a PDF page), the fonts, and the cache of rendered
/// glyphs. Every drawing function that shows text takes one.
pub struct Painter<'a> {
    pub c: &'a mut dyn Surface,
    pub fonts: &'a Fonts,
    pub cache: &'a mut GlyphCache,
}

/// The annotation mark: a flat speech balloon 21 x 20 points, its tail
/// at the bottom left on the baseline `base`. The writer's initials are
/// drawn over it.
pub(super) fn draw_balloon(c: &mut dyn Surface, x: f32, base: f32, advance: f32) {
    const NOTE: u32 = 0xF6D26B;
    let top = base - 20.0;
    // Wider than the usual 19 points when the initials and number need it.
    let width = (advance - 4.0).max(19.0);
    crate::canvas::round_rect(c, Rect::new(x + 2.0, top, width, 16.0), 4.0, NOTE);
    // The tail narrows from the balloon's bottom edge to a point.
    let (from, to) = (top + 15.0, base);
    let step = 0.25;
    let mut y = from;
    while y < to {
        let t = (y + step / 2.0 - from) / (to - from);
        let (l, r) = (3.0 - 2.5 * t, 9.0 - 8.5 * t);
        c.fill(Rect::new(x + l, y, (r - l).max(0.0), step), NOTE);
        y += step;
    }
}

/// The shading behind text an annotation is about: the balloon's yellow,
/// paler.
const COMMENT_SHADE: u32 = 0xFCF0C4;
/// The shade of the text the selected annotation in Review is about.
const COMMENT_SHADE_STRONG: u32 = 0xF8DD8C;

thread_local! {
    /// The revision and the annotation selected in the Review list, marked
    /// more strongly while the window's views are drawn; zero for none.
    static EMPHASIS: std::cell::Cell<(u32, u32)> = const { std::cell::Cell::new((0, 0)) };
}

/// Mark change `rev` and annotation `comment` (zero for none) more strongly
/// in what is drawn next. The window clears it after drawing its views, so
/// printing never shows it.
pub fn set_review_emphasis(rev: u32, comment: u32) {
    EMPHASIS.with(|e| e.set((rev, comment)));
}
/// Behind text in a font that is not installed.
const MISSING_FONT: u32 = 0xFFD6C8;

/// How far left of the text a change bar is drawn, in points.
const CHANGE_BAR: f32 = 9.0;

/// Find a drawable ligature without changing the line's character positions.
fn standard_ligature(
    fonts: &Fonts,
    text: &str,
    glyphs: &[quill_layout::layout::Glyph],
    size: f32,
) -> Option<(usize, quill_layout::GlyphId)> {
    let first = glyphs.first()?;
    let start = first.offset as usize;
    let text = text.get(start..)?;
    if !text.starts_with('f') {
        return None;
    }
    fonts
        .face(first.face.face)
        .standard_ligatures(text)
        .find(|&(count, id)| {
            let Some(cluster) = glyphs.get(..count) else {
                return false;
            };
            cluster.iter().enumerate().all(|(i, g)| {
                g.offset as usize == start + i
                    && g.face == first.face
                    && g.style == first.style
                    && g.kind == Kind::Text
                    && g.advance > 0.0
            }) && fonts.advance(first.face, id, size)
                <= cluster.iter().map(|g| g.advance).sum::<f32>() + 0.25
        })
}

/// How a picture's caption is drawn: the Caption style's face, size and
/// color. The face is found when the layout is brought up to date, which can
/// load fonts; drawing cannot.
#[derive(Clone, Debug, Default)]
pub struct CaptionLook {
    pub face: Option<quill_layout::FaceKey>,
    pub size: f32,
    pub color: u32,
}

impl CaptionLook {
    /// The height of one line of a caption, in points.
    pub fn line(&self) -> f32 {
        self.size * 1.25
    }

    /// The room a caption of `lines` lines takes under its picture.
    pub fn below(&self, lines: usize) -> f32 {
        self.line() * lines as f32 + 4.0
    }

    /// A caption broken into lines at spaces to fit under a picture
    /// `width` points wide (but no narrower than 150), a word too long for
    /// a line broken where it must. Layout and drawing both use this, so
    /// they agree on how many lines there are.
    pub fn lines(&self, fonts: &Fonts, text: &str, width: f32) -> Vec<String> {
        let Some(face) = self.face else {
            return vec![text.to_string()];
        };
        let room = width.max(CAPTION_MIN_WIDTH);
        let advance = |ch: char| fonts.advance(face, fonts.glyph_in(face, ch), self.size);
        let mut lines = Vec::new();
        let mut line = String::new();
        let mut used = 0.0;
        for word in text.split_whitespace() {
            let w: f32 = word.chars().map(advance).sum();
            let gap = if line.is_empty() { 0.0 } else { advance(' ') };
            if !line.is_empty() && used + gap + w > room {
                lines.push(std::mem::take(&mut line));
                used = 0.0;
            }
            let gap = if line.is_empty() { 0.0 } else { advance(' ') };
            if line.is_empty() && w > room {
                // Too long for a line of its own: cut it where it must be.
                for ch in word.chars() {
                    let a = advance(ch);
                    if used + a > room && !line.is_empty() {
                        lines.push(std::mem::take(&mut line));
                        used = 0.0;
                    }
                    line.push(ch);
                    used += a;
                }
                continue;
            }
            if gap > 0.0 {
                line.push(' ');
            }
            line.push_str(word);
            used += gap + w;
        }
        if !line.is_empty() || lines.is_empty() {
            lines.push(line);
        }
        lines
    }
}

/// The widest a caption runs: its picture's width, but no narrower than this.
const CAPTION_MIN_WIDTH: f32 = 150.0;

/// A picture's caption, centered line by line under the picture at `x` and
/// `width` wide, the first line's baseline at `base`.
fn draw_caption(
    paint: &mut Painter,
    look: &CaptionLook,
    text: &str,
    x: f32,
    width: f32,
    base: f32,
) {
    let Some(face) = look.face else {
        return;
    };
    for (k, line) in look.lines(paint.fonts, text, width).iter().enumerate() {
        let glyphs: Vec<_> = line
            .chars()
            .map(|ch| {
                let id = paint.fonts.glyph_in(face, ch);
                (id, paint.fonts.advance(face, id, look.size))
            })
            .collect();
        let run: f32 = glyphs.iter().map(|g| g.1).sum();
        let mut pen = x + (width - run) / 2.0;
        let y = base + k as f32 * look.line();
        for (id, advance) in glyphs {
            paint.c.glyph(
                paint.fonts,
                paint.cache,
                PlacedGlyph {
                    face,
                    id,
                    size: look.size,
                    x: pen,
                    baseline: y,
                },
                look.color,
            );
            pen += advance;
        }
    }
}

/// How a view draws its paragraphs: with or without the formatting marks
/// and ligatures, with the document's pictures and the look of their
/// captions.
pub struct ParaLook<'a> {
    pub marks: bool,
    pub ligatures: bool,
    pub objects: &'a [quill_core::Object],
    pub caption: &'a CaptionLook,
}

pub fn paint_paragraph(
    paint: &mut Painter,
    p: &Paragraph,
    l: &ParaLayout,
    ox: f32,
    py: f32,
    look: &ParaLook,
) {
    let marks = look.marks;
    for (li, line) in l.lines.iter().enumerate() {
        let base = py + line.top + line.baseline;
        // Text an annotation is about is shaded on screen, as the original does.
        let (strong_rev, strong_comment) = EMPHASIS.with(|e| e.get());
        if paint.c.screen() {
            if p.bibliography_entry {
                paint.c.fill(
                    Rect::new(
                        ox + line.left,
                        py + line.top,
                        (line.end_x - line.left).max(1.0),
                        line.height,
                    ),
                    0xE9E9E9,
                );
            }
            shade_comments(paint, l, line, ox, py, strong_comment);
        }
        shade_changes(paint, l, line, ox, base, strong_rev);
        if li == 0 {
            paint_label(paint, l, ox, base);
        }
        paint_glyphs(paint, p, l, line, (ox, base), look);
        paint_rules(paint, l, li, ox, base);
        for &bx in &l.bars {
            paint.c.vline(
                ox + bx,
                py + line.top,
                py + line.top + line.height,
                color::BLACK,
            );
        }
        // A tracked change: a bar in the left margin, as the original draws it.
        if line.changed {
            paint.c.vline(
                ox - CHANGE_BAR,
                py + line.top,
                py + line.top + line.height,
                color::BLACK,
            );
        }
    }
    if marks && matches!(p.mark, Mark::CellEnd | Mark::RowEnd) {
        // The original's end-of-cell and end-of-row mark: a small gray dot.
        let last = l.lines.last().unwrap();
        let size = p.mark_chp.size as f32 / 2.0;
        let r = (size / 6.0).max(1.5);
        let cx = ox + last.end_x + r + 1.0;
        let cy = py + last.top + last.baseline - size * 0.35;
        paint.c.fill(
            Rect::new(cx - r, cy - r, 2.0 * r, 2.0 * r),
            color::GRAY_DARK,
        );
    } else if marks {
        let last = l.lines.last().unwrap();
        let size = p.mark_chp.size as f32 / 2.0;
        let face = l.glyphs.last().map(|g| g.face).unwrap_or_default();
        let base = py + last.top + last.baseline;
        // A mark that is itself a tracked change, shown, takes its
        // author's color.
        let col = if last.changed && p.mark_chp.rev != 0 {
            quill_layout::layout::shown(p.mark_chp, true).color.0
        } else {
            color::BLACK
        };
        draw_char(paint, face, '¶', size, ox + last.end_x + 1.0, base, col);
    }
}

/// Shades the text an annotation is about, on screen, as the original does.
fn shade_comments(
    paint: &mut Painter,
    l: &ParaLayout,
    line: &Line,
    ox: f32,
    py: f32,
    strong_comment: u32,
) {
    for g in l.line_glyphs(line) {
        let comment = l.styles[g.style as usize].chp.comment;
        if comment != 0 && g.advance > 0.0 {
            paint.c.fill(
                Rect::new(ox + g.x, py + line.top, g.advance, line.height),
                if comment == strong_comment {
                    COMMENT_SHADE_STRONG
                } else {
                    COMMENT_SHADE
                },
            );
        }
    }
}

/// Shades tracked changes in their author's color.
fn shade_changes(
    paint: &mut Painter,
    l: &ParaLayout,
    line: &Line,
    ox: f32,
    base: f32,
    strong_rev: u32,
) {
    // Tracked changes are shaded in their author's color, leaving the
    // text's own color and underline alone. The shade covers the
    // letters, from a little above the capitals to under the
    // descenders, not the line's leading.
    // The last change looked up: neighbouring glyphs usually share it.
    let mut last: (u32, Option<u32>) = (0, None);
    for g in l.line_glyphs(line) {
        let st = &l.styles[g.style as usize];
        let rev = st.chp.rev;
        if rev == 0 || g.advance <= 0.0 {
            continue;
        }
        if last.0 != rev {
            last = (
                rev,
                quill_layout::layout::change_shade(rev, rev == strong_rev),
            );
        }
        if let Some(shade) = last.1 {
            let vm = paint.fonts.vmetrics(g.face, st.size);
            let y = base - st.raise;
            let top = y - vm.ascent.min(st.size * 0.8);
            let bottom = y + vm.descent.max(st.size * 0.22) + st.size * 0.04;
            paint
                .c
                .fill(Rect::new(ox + g.x, top, g.advance, bottom - top), shade);
        }
    }
}

/// Draws a list's number or bullet, before the first line's text.
fn paint_label(paint: &mut Painter, l: &ParaLayout, ox: f32, base: f32) {
    let Some(label) = &l.label else {
        return;
    };
    let st = &l.styles[label.style as usize];
    for fg in &label.glyphs {
        draw_placed(
            paint,
            PlacedGlyph {
                face: fg.face,
                id: fg.id,
                size: st.size,
                x: ox + label.x + fg.x,
                baseline: base - st.raise,
            },
            st.chp.color.0,
        );
    }
}

/// Draws the glyphs, objects and formatting marks of one line.
fn paint_glyphs(
    paint: &mut Painter,
    p: &Paragraph,
    l: &ParaLayout,
    line: &Line,
    (ox, base): (f32, f32),
    look: &ParaLook,
) {
    let &ParaLook {
        marks,
        ligatures,
        objects,
        caption,
    } = look;
    let glyphs = l.line_glyphs(line);
    let mut ligature_end = 0;
    for (i, g) in glyphs.iter().enumerate() {
        let st = &l.styles[g.style as usize];
        let chp = &st.chp;
        let col = chp.color.0;
        let y = base - st.raise;
        match g.kind {
            Kind::Text | Kind::SoftHyphen if g.advance > 0.0 => {
                let size = glyph_size(chp, &p.text, g.offset as usize, st.size);
                if i < ligature_end {
                    continue;
                }
                if ligatures
                    && g.kind == Kind::Text
                    && chp.spacing == 0
                    && !chp.all_caps
                    && !chp.small_caps
                    && let Some((count, ligature)) =
                        standard_ligature(paint.fonts, &p.text, &glyphs[i..], size)
                {
                    ligature_end = i + count;
                    let start = g.offset as usize;
                    paint.c.begin_actual_text(&p.text[start..start + count]);
                    draw_placed(
                        paint,
                        PlacedGlyph {
                            face: g.face,
                            id: ligature,
                            size,
                            x: ox + g.x,
                            baseline: y,
                        },
                        col,
                    );
                    paint.c.end_actual_text();
                } else {
                    draw_placed(
                        paint,
                        PlacedGlyph {
                            face: g.face,
                            id: g.id,
                            size,
                            x: ox + g.x,
                            baseline: y,
                        },
                        col,
                    );
                }
            }
            Kind::Field => {
                // An annotation mark: the balloon, the initials in it.
                let balloon = p.text[g.offset as usize..].starts_with(chars::ANNOTATION);
                // In the comments pane the mark is only the line saying
                // who wrote the comment: its icon is drawn with the
                // comment's box, not as text.
                let card = balloon && l.card_text > 0.0;
                let (size, fy) = if card {
                    (l.card_text, y)
                } else if balloon {
                    draw_balloon(paint.c, ox + g.x, y, g.advance);
                    (quill_layout::layout::ANNOTATION_TEXT, y - 10.0)
                } else {
                    (st.size, y)
                };
                for fg in l.field_glyphs(g.offset) {
                    // The pane's line saying who wrote a comment is gray;
                    // the initials and number in a balloon are not.
                    let caption = card;
                    draw_placed(
                        paint,
                        PlacedGlyph {
                            face: fg.face,
                            id: fg.id,
                            size,
                            x: ox + g.x + fg.x,
                            baseline: fy,
                        },
                        if caption { color::GRAY_DARK } else { col },
                    );
                }
            }
            Kind::Object => match (chp.object as usize)
                .checked_sub(1)
                .and_then(|i| objects.get(i))
            {
                Some(quill_core::Object::Picture(pic)) => {
                    let (w, h) = (pic.size.0 as f32 / 20.0, pic.size.1 as f32 / 20.0);
                    paint.c.picture(pic, Rect::new(ox + g.x, base - h, w, h));
                    if !pic.caption.is_empty() {
                        draw_caption(
                            paint,
                            caption,
                            &pic.caption,
                            ox + g.x,
                            w,
                            base + 2.0 + caption.size,
                        );
                    }
                }
                Some(quill_core::Object::Vacant) | None => paint.c.frame(
                    Rect::new(
                        ox + g.x + 1.0,
                        y - st.size * 0.7,
                        g.advance - 2.0,
                        st.size * 0.7,
                    ),
                    col,
                ),
            },
            Kind::Space if marks => {
                paint.c.fill(
                    Rect::new(
                        ox + g.x + g.advance / 2.0 - 0.5,
                        y - st.size * 0.3,
                        1.0,
                        1.0,
                    ),
                    col,
                );
            }
            Kind::Tab(_) if marks => {
                let mid = ox + g.x + g.advance.min(10.0) / 2.0;
                let my = y - st.size * 0.3;
                paint.c.hline(mid - 3.0, mid + 3.0, my, col);
                paint.c.fill(Rect::new(mid + 1.0, my - 1.0, 1.0, 3.0), col);
            }
            Kind::LineBreak if marks => {
                // A small return arrow: down from the top, then left.
                let (x, h) = (ox + g.x + 1.0, st.size * 0.5);
                paint.c.vline(x + 5.0, y - h, y - 1.0, col);
                paint.c.hline(x, x + 6.0, y - 1.0, col);
                paint.c.fill(Rect::new(x + 1.0, y - 3.0, 1.0, 5.0), col);
            }
            _ => {}
        }
    }
}

/// Draws the underlines, double rules, dotted rules and leaders that belong to line `li`.
fn paint_rules(paint: &mut Painter, l: &ParaLayout, li: usize, ox: f32, base: f32) {
    for r in l.rules.iter().filter(|r| r.line as usize == li) {
        let y = base + r.dy;
        match r.kind {
            RuleKind::Solid => paint.c.hline(ox + r.x0, ox + r.x1, y, r.color),
            RuleKind::Double => {
                paint.c.hline(ox + r.x0, ox + r.x1, y, r.color);
                paint.c.hline(ox + r.x0, ox + r.x1, y + 2.0, r.color);
            }
            RuleKind::Dotted => paint.c.dotted_hline(ox + r.x0, ox + r.x1, y, r.color),
            RuleKind::Leader(ch) => {
                // Characters on a fixed step from the margin, so
                // leaders on different lines line up, with a little
                // space kept at each end.
                let id = paint.fonts.glyph_in(r.face, ch);
                let step = paint.fonts.advance(r.face, id, r.size).max(1.0);
                let mut x = ((r.x0 + step * 0.5) / step).ceil() * step;
                while x + step <= r.x1 - step * 0.25 {
                    paint.c.glyph(
                        paint.fonts,
                        paint.cache,
                        PlacedGlyph {
                            face: r.face,
                            id,
                            size: r.size,
                            x: ox + x,
                            baseline: y,
                        },
                        r.color,
                    );
                    x += step;
                }
            }
        }
    }
}

/// Editing furniture only: a labeled rule never becomes printed content.
pub(super) fn draw_break_rule(
    paint: &mut Painter,
    x0: f32,
    x1: f32,
    y: f32,
    label: &str,
    double: bool,
) {
    if !paint.c.screen() {
        return;
    }
    // The system UI font, whatever the document's text is set in. The face
    // is resolved in update_layout, which can load it.
    let face = paint
        .fonts
        .find_resolved(quill_layout::fonts::UI_FONT, false, false);
    let size = 8.0;
    let width: f32 = label
        .chars()
        .map(|ch| {
            paint
                .fonts
                .advance(face, paint.fonts.glyph_in(face, ch), size)
        })
        .sum();
    let left = (x0 + (x1 - x0 - width) / 2.0).max(x0);
    let right = (left + width).min(x1);
    for dy in if double { &[-1.0, 1.0][..] } else { &[0.0][..] } {
        paint
            .c
            .dotted_hline(x0, (left - 5.0).max(x0), y + dy, color::GRAY_DARK);
        paint
            .c
            .dotted_hline((right + 5.0).min(x1), x1, y + dy, color::GRAY_DARK);
    }
    paint
        .c
        .push_clip(Rect::new(left, y - 6.0, (right - left).max(0.0), 12.0));
    paint.c.fill(
        Rect::new(left, y - 6.0, (right - left).max(0.0), 12.0),
        color::WHITE,
    );
    let mut x = left;
    for ch in label.chars() {
        let id = paint.fonts.glyph_in(face, ch);
        paint.c.glyph(
            paint.fonts,
            paint.cache,
            PlacedGlyph {
                face,
                id,
                size,
                x,
                baseline: y + 3.0,
            },
            color::GRAY_DARK,
        );
        x += paint.fonts.advance(face, id, size);
    }
    paint.c.pop_clip();
}

/// The vertical center of the line ending at each manual page break.
/// The visible rule starts after that line's text, never through it.
pub(super) fn manual_page_break_rule_ys(l: &ParaLayout, py: f32) -> impl Iterator<Item = f32> + '_ {
    l.lines
        .iter()
        .filter(|line| line.hard_break)
        .map(move |line| py + line.top + line.height / 2.0)
}

/// Table gridlines as Preferences sets them: shown or not, their color,
/// dotted or solid.
#[derive(Clone, Copy, Debug)]
pub(super) struct Gridlines {
    pub color: u32,
    pub dotted: bool,
}

impl Gridlines {
    /// The gridlines to draw on screen, if they are shown.
    pub(super) fn current() -> Option<Gridlines> {
        crate::settings::with(|s| {
            s.table_gridlines.then_some(Gridlines {
                color: s.table_gridline_color,
                dotted: s.table_gridline_dotted,
            })
        })
    }
}

struct RowPaintBounds {
    origin: (f32, f32),
    visible: (f32, f32),
    full: (f32, f32),
    /// Whether the row starts or ends a page's share, where cells merged
    /// down are closed off with a line like any other.
    page_edges: (bool, bool),
}

/// A table row's furniture: cell shading, the on-screen gridlines (when
/// Preferences shows them) and cell borders. The row's top left is at
/// (`ox`, `top`), `ox` being the left margin. The `selected` cells, if
/// any, are filled with `highlight` in place of their shading, under the
/// lines. The unclipped row bounds keep the diagonals aligned if a row
/// extends across pages.
fn draw_row(
    c: &mut dyn Surface,
    row: &RowGeom,
    bounds: RowPaintBounds,
    grid: Option<Gridlines>,
    selected: Option<std::ops::RangeInclusive<usize>>,
    highlight: u32,
) {
    let (ox, oy) = bounds.origin;
    let (top, bottom) = (oy + bounds.visible.0, oy + bounds.visible.1);
    let height = bottom - top;
    let open = |joined: &[bool], k: usize, at_edge: bool| !at_edge && joined.get(k) == Some(&true);
    let open_above = |k: usize| open(&row.joined_above, k, bounds.page_edges.0);
    let open_below = |k: usize| open(&row.joined_below, k, bounds.page_edges.1);
    for (k, &(_, _, x0, x1)) in row.cells.iter().enumerate() {
        let cell = &row.props.cells[k];
        let area = Rect::new(ox + x0, top, x1 - x0, height);
        if selected.as_ref().is_some_and(|s| s.contains(&k)) {
            c.fill(area, highlight);
        } else if let Some(color) = cell.shading_color {
            c.fill(area, color.0);
        }
    }
    if let Some(g) = grid {
        let t = c.pixel();
        let hline = |c: &mut dyn Surface, x0: f32, x1: f32, y: f32| {
            if g.dotted {
                c.dotted_hline(x0, x1, y, g.color);
            } else {
                c.fill(Rect::new(x0, y, x1 - x0 + t, t), g.color);
            }
        };
        let vline = |c: &mut dyn Surface, x: f32| {
            if !g.dotted {
                c.fill(Rect::new(x, top, t, bottom - top), g.color);
                return;
            }
            let mut y = top.floor();
            while y < bottom {
                if (y as i32) % 2 == 0 {
                    c.fill(Rect::new(x, y, 1.0, 1.0), g.color);
                }
                y += 1.0;
            }
        };
        let left = row.cells.first().map_or(0.0, |c| c.2);
        // Each row draws its own top and bottom, so rows of different
        // widths are closed off; none between cells merged down.
        for (k, &(_, _, x0, x1)) in row.cells.iter().enumerate() {
            if !open_above(k) {
                hline(c, ox + x0, ox + x1, top);
            }
            if !open_below(k) {
                hline(c, ox + x0, ox + x1, bottom);
            }
        }
        vline(c, ox + left);
        for &(_, _, _, x1) in &row.cells {
            vline(c, ox + x1);
        }
    }
    for (k, &(_, _, x0, x1)) in row.cells.iter().enumerate() {
        let cell = &row.props.cells[k];
        let (full_top, full_bottom, down, up) =
            match row.merged_diagonals.iter().find(|line| line.cell == k) {
                Some(line) => (line.top, line.bottom, line.down, line.up),
                None => (
                    bounds.full.0,
                    bounds.full.1,
                    cell.diagonal_down,
                    cell.diagonal_up,
                ),
            };
        if !down.is_none() || !up.is_none() {
            let (left, right) = (ox + x0, ox + x1);
            c.push_clip(Rect::new(left, top, right - left, height));
            border_segment(c, (left, oy + full_top), (right, oy + full_bottom), down);
            border_segment(c, (right, oy + full_top), (left, oy + full_bottom), up);
            c.pop_clip();
        }
        let b = &cell.borders;
        // Lines are centered on the cell's edges. The top and bottom lines
        // run on half a side line's width past each end to meet it at the
        // corner.
        let start = ox + x0 - b.left.points() / 2.0;
        let end = ox + x1 + b.right.points() / 2.0;
        for (line, open, y) in [
            (&b.top, open_above(k), top),
            (&b.bottom, open_below(k), bottom),
        ] {
            if !open {
                let w = line.points();
                hline_styled(c, line.style, w, start, end, y - w / 2.0, line.color.0);
            }
        }
        for (line, x) in [(&b.left, ox + x0), (&b.right, ox + x1)] {
            let w = line.points();
            vline_styled(c, line.style, w, x - w / 2.0, top, bottom, line.color.0);
        }
    }
}

fn border_segment(c: &mut dyn Surface, from: (f32, f32), to: (f32, f32), line: BorderLine) {
    match line.style {
        BorderStyle::None => {}
        BorderStyle::Double => {
            let (dx, dy) = (to.0 - from.0, to.1 - from.1);
            let length = dx.hypot(dy);
            if length > 0.0 {
                let (nx, ny) = (-dy / length, dx / length);
                let stroke = (line.points() / 3.0).max(c.hair());
                for side in [-1.0, 1.0] {
                    let offset = |(x, y)| (x + side * stroke * nx, y + side * stroke * ny);
                    c.stroke(offset(from), offset(to), stroke, line.color.0, None);
                }
            }
        }
        style => c.stroke(
            from,
            to,
            line.points().max(c.hair()),
            line.color.0,
            match style {
                BorderStyle::Dotted => Some((1.0, 1.0)),
                BorderStyle::Dashed => Some(dash_pattern(line.points())),
                _ => None,
            },
        ),
    }
}

/// A paragraph's part of a border box: shading, then the lines around it.
pub fn draw_border_box(c: &mut dyn Surface, b: &BorderBox, ox: f32, py: f32) {
    let (l, r) = (ox + b.left, ox + b.right);
    let (t, bt) = (py + b.top, py + b.bottom);
    if let Some(color) = b.shading_color {
        c.fill(Rect::new(l, t, r - l, bt - t), color.0);
    }
    let lw = border_width(b.left_line);
    let rw = border_width(b.right_line);
    let [top, bottom, left, right] = b.colors.map(|k| k.0);
    // Horizontal lines run across the side lines' width too.
    let (hx0, hx1) = (l - lw, r + rw);
    let tw = border_width(b.top_line);
    let bw = border_width(b.bottom_line);
    hline_styled(c, b.top_line, tw, hx0, hx1, t - tw, top);
    hline_styled(c, b.bottom_line, bw, hx0, hx1, bt, bottom);
    vline_styled(c, b.left_line, lw, l - lw, t, bt, left);
    vline_styled(c, b.right_line, rw, r, t, bt, right);
    if b.shadow {
        // The Shadow preset: a second line outside the right and bottom.
        if b.right_line != BorderStyle::None {
            c.fill(Rect::new(r + rw, t + 2.0, 1.0, bt - t), right);
        }
        if b.bottom_line != BorderStyle::None {
            c.fill(Rect::new(hx0 + 2.0, bt + bw, hx1 - hx0, 1.0), bottom);
        }
    }
}

/// The length of a dash and of the gap after it for a line `w` points thick:
/// dashes stay visible on hairlines and grow with the line.
fn dash_pattern(w: f32) -> (f32, f32) {
    ((w * 4.0).max(4.0), (w * 2.0).max(2.0))
}

/// A horizontal border line `w` points thick whose top edge is at `y`. A
/// double line is two strokes a third of `w` thick with one stroke's gap.
pub(super) fn hline_styled(
    c: &mut dyn Surface,
    style: BorderStyle,
    w: f32,
    x0: f32,
    x1: f32,
    y: f32,
    k: u32,
) {
    match style {
        BorderStyle::None => {}
        BorderStyle::Dotted => c.dotted_hline(x0, x1, y, k),
        BorderStyle::Dashed => {
            let (on, off) = dash_pattern(w);
            let mut x = x0;
            while x < x1 {
                c.fill(Rect::new(x, y, on.min(x1 - x), w.max(c.hair())), k);
                x += on + off;
            }
        }
        BorderStyle::Double => {
            let stroke = (w / 3.0).max(c.hair());
            c.fill(Rect::new(x0, y, x1 - x0, stroke), k);
            c.fill(Rect::new(x0, y + 2.0 * stroke, x1 - x0, stroke), k);
        }
        _ => c.fill(Rect::new(x0, y, x1 - x0, w.max(c.hair())), k),
    }
}

/// A vertical border line `w` points thick whose left edge is at `x`.
pub(super) fn vline_styled(
    c: &mut dyn Surface,
    style: BorderStyle,
    w: f32,
    x: f32,
    y0: f32,
    y1: f32,
    k: u32,
) {
    match style {
        BorderStyle::None => {}
        BorderStyle::Dotted => {
            let mut y = y0.floor();
            while y < y1 {
                if (y as i32) % 2 == 0 {
                    c.fill(Rect::new(x, y, 1.0, 1.0), k);
                }
                y += 1.0;
            }
        }
        BorderStyle::Dashed => {
            let (on, off) = dash_pattern(w);
            let mut y = y0;
            while y < y1 {
                c.fill(Rect::new(x, y, w.max(c.hair()), on.min(y1 - y)), k);
                y += on + off;
            }
        }
        BorderStyle::Double => {
            let stroke = (w / 3.0).max(c.hair());
            c.fill(Rect::new(x, y0, stroke, y1 - y0), k);
            c.fill(Rect::new(x + 2.0 * stroke, y0, stroke, y1 - y0), k);
        }
        _ => c.fill(Rect::new(x, y0, w.max(c.hair()), y1 - y0), k),
    }
}

/// Small caps draw lower-case letters smaller.
pub(super) fn glyph_size(chp: &CharProps, text: &str, offset: usize, size: f32) -> f32 {
    if chp.small_caps
        && !chp.all_caps
        && text[offset..]
            .chars()
            .next()
            .is_some_and(char::is_lowercase)
    {
        size * 0.8
    } else {
        size
    }
}

pub(super) fn draw_char(
    paint: &mut Painter,
    face: quill_layout::FaceKey,
    ch: char,
    size: f32,
    x: f32,
    y: f32,
    col: u32,
) {
    let id = paint.fonts.glyph_in(face, ch);
    paint.c.glyph(
        paint.fonts,
        paint.cache,
        PlacedGlyph {
            face,
            id,
            size,
            x,
            baseline: y,
        },
        col,
    );
}

/// Draw one placed glyph in `col`.
fn draw_placed(paint: &mut Painter, glyph: PlacedGlyph, col: u32) {
    paint.c.glyph(paint.fonts, paint.cache, glyph, col);
}

impl DocView {
    pub fn draw(&mut self, c: &mut Canvas, fonts: &Fonts, cache: &mut GlyphCache, focused: bool) {
        let area = self.area;
        let clip = c.set_clip(area);
        let ox = self.area.x + self.text_x(0);
        // In dark mode the desk round the pages takes the interface's dark
        // colors and the pages and their text a dark page's (`page_ink`).
        // Only the drawing changes: the document keeps its own colors.
        let dark_page = std::mem::replace(&mut c.dark_page, c.dark);
        if self.page_view {
            c.dark_page = false;
            c.fill(
                area,
                crate::settings::with(|s| s.page_layout_color_background),
            );
            c.dark_page = c.dark;
            let (_, ph) = self.page_size();
            for k in 0..self.pagination.pages.len() {
                let top = area.y - self.scroll_y + self.page_top(k);
                if top > area.bottom() {
                    break;
                }
                if top + ph < area.y {
                    continue;
                }
                self.draw_page(
                    &mut Painter { c, fonts, cache },
                    focused,
                    k,
                    area.x + self.page_left(k),
                    top,
                );
            }
        } else {
            // The comments view is the Review list's text field for the
            // open annotation: plain text on white, the list draws the rest.
            c.fill(area, color::WHITE);
            let oy = area.y + TEXT_TOP - self.scroll_y;
            let top = self.scroll_y - TEXT_TOP;
            self.draw_text(
                &mut Painter { c, fonts, cache },
                focused,
                (ox, oy),
                (top, top + area.h),
                false,
            );
            let (sel_from, sel_to) = self.sel.range();
            let hl = if focused {
                color::HIGHLIGHT
            } else {
                color::GRAY
            };
            for (first, _) in self.pagination.secs.iter().skip(1) {
                // In the middle of the room left for it.
                let y = oy + self.layout_cache.tops[*first] - SECTION_PAD / 2.0;
                if y >= area.y && y <= area.bottom() + 4.0 {
                    // The mark ends the paragraph before it, so a selection
                    // reaching from there into the next one includes it.
                    if !self.sel.is_empty() && sel_from.para < *first && sel_to.para >= *first {
                        c.fill(
                            Rect::new(
                                area.x + 2.0,
                                y - SECTION_PAD / 2.0,
                                area.right() - area.x - 2.0,
                                SECTION_PAD,
                            ),
                            hl,
                        );
                    }
                    self.draw_section_mark(
                        &mut Painter { c, fonts, cache },
                        first - 1,
                        area.x + 2.0,
                        area.right(),
                        y,
                    );
                }
            }
            // Automatic page breaks: a row of dots every 4 points across the
            // window. Manual breaks draw their own line.
            let pages = if self.outline {
                &[][..]
            } else {
                &self.pagination.pages[..]
            };
            for page in pages.iter().skip(1).filter(|p| !p.manual) {
                // A section break that starts a page has its own rule.
                let starts_section = self.pagination.secs.iter().skip(1).any(|(first, _)| {
                    (self.pad(page.y) - self.layout_cache.tops[*first]).abs() <= SECTION_PAD
                });
                if starts_section {
                    continue;
                }
                let y = (oy + self.pad(page.y)).floor();
                if y < area.y || y > area.bottom() {
                    continue;
                }
                let mut x = area.x + 2.0;
                while x < area.right() {
                    c.fill(Rect::new(x, y, c.hair(), c.hair()), color::BLACK);
                    x += 4.0;
                }
            }
        }

        if focused && self.is_composing() {
            self.draw_composing(&mut Painter { c, fonts, cache });
        } else if focused && self.sel.is_empty() && self.caret_visible() {
            let (x, ty, h) = self.caret_geometry(self.sel.focus, self.upstream);
            let (wx, wy) = self.to_window(x, ty);
            c.fill(Rect::new(wx, wy, c.hair(), h), color::BLACK);
        }
        self.draw_picture_selection(c);
        if focused {
            self.draw_table_handle(c);
        }
        c.dark_page = dark_page;
        c.restore_clip(clip);
    }

    /// Draw page `k` as a framed sheet with its top left corner at
    /// (`left`, `top`): headers, footers, margin page numbers and its share
    /// of the text. Works at any canvas zoom, for Print Preview.
    pub fn draw_page(&self, paint: &mut Painter, focused: bool, k: usize, left: f32, top: f32) {
        let (pw, ph) = self.page_size();
        let (margin_left, margin_right) = self.page_horizontal_margins(k);
        let mt = self.page_body_top(k);
        let ox = left + margin_left as f32 / 20.0;
        let n = self.layout_cache.layouts.len();
        let end = self.layout_cache.tops[n];
        let page = Rect::new(left, top, pw, ph);
        if paint.c.screen() {
            paint.c.fill(page, color::WHITE);
            paint.c.frame(
                page.inset(-1.0),
                crate::settings::with(|s| s.page_layout_color_page_border),
            );
        }
        self.draw_page_border(paint.c, k, page, true);
        if paint.c.screen() && crate::settings::with(|s| s.text_boundaries) {
            // Preferences > Text Boundaries: the margins, dotted.
            let tr = left + pw - margin_right as f32 / 20.0;
            let tb = top + ph - self.page_body_bottom_margin(k);
            paint.c.dotted_hline(ox, tr, top + mt, color::GRAY_DARK);
            paint.c.dotted_hline(ox, tr, tb, color::GRAY_DARK);
            let mut y = (top + mt).floor();
            while y < tb {
                paint.c.fill(
                    Rect::new(ox, y, paint.c.hair(), paint.c.hair()),
                    color::GRAY_DARK,
                );
                paint.c.fill(
                    Rect::new(tr, y, paint.c.hair(), paint.c.hair()),
                    color::GRAY_DARK,
                );
                y += 2.0;
            }
        }
        self.draw_headers(paint, k, ox, top);
        let sec = self.page_section(k);
        if sec.margin_page_numbers {
            // Section > Margin Page Numbers: the number alone, measured
            // from the page's top right corner.
            let (number, format) = self.page_number(k);
            let n = format.text(number);
            let chp = self.doc.styles.get(0).chp;
            let name = self
                .layout_cache
                .display_fonts
                .get(chp.font as usize)
                .map_or_else(|| self.doc.font_name(chp.font), String::as_str);
            let face = paint.fonts.find_resolved(name, false, false);
            let size = chp.size as f32 / 2.0;
            let mut x = left + pw - sec.page_number_from_right as f32 / 20.0;
            let y = top + sec.page_number_from_top as f32 / 20.0 + size;
            for ch in n.chars() {
                let id = paint.fonts.glyph_in(face, ch);
                paint.c.glyph(
                    paint.fonts,
                    paint.cache,
                    PlacedGlyph {
                        face,
                        id,
                        size,
                        x,
                        baseline: y,
                    },
                    color::BLACK,
                );
                x += paint.fonts.advance(face, id, size);
            }
        }
        // This page's lines: each column's share of the text, shifted onto
        // the page and clipped to its band.
        for b in self.page_bands(k) {
            if let Some(header) = b.header {
                let y = top + mt + b.column_top();
                paint.c.push_clip(Rect::new(left, y, pw, header.height()));
                self.draw_text(
                    paint,
                    focused,
                    (ox + b.x, y - header.from),
                    (header.from, header.to),
                    true,
                );
                paint.c.pop_clip();
            }
            let (from, to) = (b.y, b.end);
            let band = Rect::new(left, top + mt + b.top, pw, (to - from).max(0.0) + 0.5);
            paint.c.push_clip(band);
            let oy = top + mt + b.top - from;
            self.draw_text(paint, focused, (ox + b.x, oy), (from, to), true);
            if (to - end).abs() < 0.01 && paint.c.screen() {
                paint.c.fill(
                    Rect::new(ox + b.x + 1.0, oy + end + 2.0, 12.0, 1.5),
                    color::BLACK,
                );
            }
            paint.c.pop_clip();
        }
        self.draw_page_frames(paint, focused, k, ox, top + mt);
        self.draw_page_notes(paint, k, ox, top + mt);
        self.draw_line_numbers(paint, k, ox, top + mt);
        self.draw_page_border(paint.c, k, page, false);
    }

    /// Draw `blocks`, paragraphs and table rows, that fall between
    /// document y `top` and `bottom`, as `draw_text` is given them.
    pub(super) fn draw_blocks(
        &self,
        paint: &mut Painter,
        focused: bool,
        (ox, oy): (f32, f32),
        blocks: &[Block],
        (top, bottom): (f32, f32),
        on_page: bool,
    ) {
        let (s, e) = self.sel.range();
        let gridlines = Gridlines::current().filter(|_| paint.c.screen());
        let cells = self.selected_cells().filter(|_| paint.c.screen());
        let missing = if paint.c.screen() {
            self.missing_font_ids(paint.fonts)
        } else {
            Vec::new()
        };
        let hl = if focused {
            color::HIGHLIGHT
        } else {
            color::GRAY
        };
        // Where a row is drawn: a row carried over pages is closed off
        // where each page cuts it.
        let row_span = |b: &Block| {
            if self.page_view {
                // The closing line goes just inside the page's share,
                // where its clip still shows it.
                let cut = b.top + b.height > bottom + 0.01;
                let end = if cut { bottom - 1.0 } else { b.top + b.height };
                (b.top.max(top), end)
            } else {
                (b.top, b.top + b.height)
            }
        };
        // Every row's shading and lines go down before any text: the text
        // of a cell merged downwards runs over the rows below its own,
        // whose shading would paint it out.
        for b in blocks {
            if let Some(row) = &b.row {
                let (y0, y1) = row_span(b);
                // Selected cells are filled whole, in place of any shading.
                let selected = cells.as_ref().and_then(|block| {
                    let r = block.rows.iter().find(|r| r.first == b.first)?;
                    Some(block.columns(r))
                });
                draw_row(
                    paint.c,
                    row,
                    RowPaintBounds {
                        origin: (ox, oy),
                        visible: (y0, y1.max(y0)),
                        full: (b.top, b.top + b.height),
                        page_edges: (
                            on_page && b.top <= top + 0.01,
                            on_page && b.top + b.height >= bottom - 0.01,
                        ),
                    },
                    gridlines,
                    selected,
                    hl,
                );
                // Tables in its cells, outer ones first so inner shading
                // and lines go over them.
                for n in &row.nested {
                    let span = (n.top, n.top + n.height);
                    draw_row(
                        paint.c,
                        &n.geom,
                        RowPaintBounds {
                            origin: (ox, oy),
                            visible: span,
                            full: span,
                            page_edges: (false, false),
                        },
                        gridlines,
                        None,
                        hl,
                    );
                }
            }
        }
        for b in blocks {
            // Outline view may show only a block's first line.
            let clipped =
                self.outline && b.row.is_none() && b.height + 0.01 < self.layout(b.first).height;
            if clipped {
                paint
                    .c
                    .push_clip(Rect::new(-1.0e5, oy + b.top, 2.0e5, b.height));
            }
            for para in b.first..=b.last {
                let l = self.layout(para);
                let (px, py) = (
                    ox + self.layout_cache.xs[para],
                    oy + self.layout_cache.tops[para],
                );
                if let Some(bx) = &l.border {
                    let bx = if on_page {
                        self.cut_box(para, bx, top, bottom)
                    } else {
                        *bx
                    };
                    draw_border_box(paint.c, &bx, px, py);
                }
                let picture = self.selected_picture().is_some();
                if !missing.is_empty() {
                    self.mark_missing_fonts(paint.c, para, l, px, py, &missing);
                }
                #[cfg(target_os = "macos")]
                self.draw_grammar_mark(paint.c, para, l, px, py);
                if paint.c.screen()
                    && !self.sel.is_empty()
                    && cells.is_none()
                    && !picture
                    && para >= s.para
                    && para <= e.para
                {
                    self.draw_selection(paint.c, para, l, (px, py), (s, e), focused);
                }
                self.draw_paragraph(paint, para, l, px, py);
                if self.outline
                    && b.row.is_none()
                    && let Some(line) = l.lines.first()
                {
                    let base = py + line.top + line.baseline;
                    self.draw_symbol(
                        paint.c,
                        para,
                        ox,
                        base,
                        self.layout_cache.xs[para] + line.end_x,
                    );
                }
            }
            if clipped {
                paint.c.pop_clip();
            }
        }
        // Each selected cell is outlined just outside its borders, after
        // every row so neighboring rows don't paint over the outlines.
        if let Some(block) = &cells {
            let edge = if focused {
                color::CELL_OUTLINE
            } else {
                color::GRAY_DARK
            };
            let t = paint.c.hair();
            let whole = block.whole_table(&self.doc.main.paras);
            for b in blocks {
                let Some(row) = &b.row else {
                    continue;
                };
                let Some(r) = block.rows.iter().find(|r| r.first == b.first) else {
                    continue;
                };
                let (y0, y1) = row_span(b);
                // A whole table has one outline, round the outside.
                if whole {
                    let (left, right) = (
                        row.cells.first().map_or(0.0, |c| c.2),
                        row.cells.last().map_or(0.0, |c| c.3),
                    );
                    let (x, w) = (ox + left - t, right - left + 3.0 * t);
                    let (y, h) = (oy + y0 - t, (y1 - y0).max(0.0) + 3.0 * t);
                    paint.c.fill(Rect::new(x, y, t, h), edge);
                    paint.c.fill(Rect::new(x + w - t, y, t, h), edge);
                    if r.first == block.rows[0].first {
                        paint.c.fill(Rect::new(x, y, w, t), edge);
                    }
                    if block.rows.last().is_some_and(|l| l.first == r.first) {
                        paint.c.fill(Rect::new(x, y + h - t, w, t), edge);
                    }
                    continue;
                }
                for k in block.columns(r) {
                    let (_, _, x0, x1) = row.cells[k];
                    // Border lines start on the cell's edges and run right
                    // and down by a hairline.
                    let outside = Rect::new(
                        ox + x0 - t,
                        oy + y0 - t,
                        x1 - x0 + 3.0 * t,
                        (y1 - y0).max(0.0) + 3.0 * t,
                    );
                    paint.c.frame(outside, edge);
                }
            }
        }
    }

    /// Draw the paragraphs between document y `top` and `bottom`, with
    /// document (0, 0) at window (`ox`, `oy`). `on_page` is set when this
    /// is one page's share of the text: boxes are closed off where the page
    /// cuts them, and frames are left to draw_page.
    fn draw_text(
        &self,
        paint: &mut Painter,
        focused: bool,
        (ox, oy): (f32, f32),
        (top, bottom): (f32, f32),
        on_page: bool,
    ) {
        // From the top row of any vertical merge reaching into view: its
        // text, in its top cell, may run down past that row.
        let mut first = self.block_at(top);
        while first > 0
            && self.layout_cache.blocks[first - 1]
                .row
                .as_ref()
                .is_some_and(|r| r.joined_below.iter().any(|&j| j))
        {
            first -= 1;
        }
        // On a page, a block that starts where this share ends belongs to
        // the next page, though its top border would show in the clip.
        let count = self.layout_cache.blocks[first..]
            .iter()
            .take_while(|b| b.top <= bottom && !(on_page && b.top >= bottom && b.top > top))
            .count();
        let blocks = &self.layout_cache.blocks[first..first + count];
        self.draw_blocks(paint, focused, (ox, oy), blocks, (top, bottom), on_page);
        if !on_page {
            self.draw_frames(paint, focused, ox, oy, top, bottom);
            self.draw_frame_outlines(paint, (ox, oy), (top, bottom));
        }
        self.draw_end_notes(paint, ox, oy, top, bottom);
    }

    /// In Normal view a framed paragraph is laid out in the text, so it is
    /// outlined with a dotted box to show it is a frame, as table
    /// gridlines show a table with no borders. Paragraphs framed together
    /// share one box. Only on screen: it is not part of the page.
    fn draw_frame_outlines(
        &self,
        paint: &mut Painter,
        (ox, oy): (f32, f32),
        (top, bottom): (f32, f32),
    ) {
        if !paint.c.screen() || self.page_view {
            return;
        }
        let paras = &self.doc.main.paras;
        let tops = &self.layout_cache.tops[..self.layout_cache.tops.len().min(paras.len())];
        let framed = |p: usize| paras[p].pap.frame.is_some();
        let mut p = self
            .layout_cache
            .blocks
            .get(self.block_at(top))
            .map_or(0, |b| b.first);
        while p < tops.len() && tops[p] <= bottom {
            if !framed(p) {
                p += 1;
                continue;
            }
            let first = p;
            while p + 1 < tops.len() && framed(p + 1) {
                p += 1;
            }
            let last = p;
            p += 1;
            let (x0, x1) = (
                ox + self.layout_cache.xs[first] - 2.0,
                ox + self.layout_cache.xs[first] + self.layout_cache.widths[first] + 2.0,
            );
            let y0 = oy + tops[first] - 1.0;
            let y1 = oy + tops[last] + self.layout(last).height + 1.0;
            let edge = color::GRAY_DARK;
            paint.c.dotted_hline(x0, x1, y0, edge);
            paint.c.dotted_hline(x0, x1, y1, edge);
            let mut y = y0;
            while y < y1 {
                paint.c.fill(Rect::new(x0, y, 1.0, 1.0), edge);
                paint.c.fill(Rect::new(x1, y, 1.0, 1.0), edge);
                y += 2.0;
            }
        }
    }

    /// Paragraph `para`'s box as a page holding document y `top` to
    /// `bottom` shows it. A box with sides that runs over a page break is
    /// closed off on each page, with its own top and bottom lines, as
    /// table rows are.
    fn cut_box(&self, para: usize, bx: &BorderBox, top: f32, bottom: f32) -> BorderBox {
        let mut bx = *bx;
        if bx.left_line == BorderStyle::None && bx.right_line == BorderStyle::None {
            return bx;
        }
        let paras = &self.doc.main.paras;
        let borders = &paras[para].pap.borders;
        let joins = Joins::around(paras, para);
        let y = self.layout_cache.tops[para];
        let starts_above = y + bx.top < top - 0.01;
        let joined_above =
            joins.above && y >= top - 0.01 && self.layout_cache.tops[para - 1] < top - 0.01;
        if (starts_above || joined_above) && borders.top.style != BorderStyle::None {
            bx.top_line = borders.top.style;
            bx.colors[0] = borders.top.color;
            bx.top = bx.top.max(top - y) + border_width(bx.top_line);
        }
        let ends_below = y + bx.bottom > bottom + 0.01;
        let joined_below = joins.below && self.layout_cache.tops[para + 1] >= bottom - 0.01;
        if (ends_below || joined_below) && borders.bottom.style != BorderStyle::None {
            bx.bottom_line = borders.bottom.style;
            bx.colors[1] = borders.bottom.color;
            // Just inside the page's share, where its clip still shows it.
            bx.bottom = bx.bottom.min(bottom - y) - border_width(bx.bottom_line);
        }
        bx
    }

    /// How wide paragraph `para` was laid out: its column, or its table
    /// cell, which is narrower than the text area.
    fn para_width(&self, para: usize) -> f32 {
        self.layout_cache
            .widths
            .get(para)
            .copied()
            .filter(|&w| w > 0.0)
            .unwrap_or(self.layout_cache.laid_out_width)
    }

    pub(super) fn draw_selection(
        &self,
        c: &mut dyn Surface,
        para: usize,
        l: &ParaLayout,
        (ox, py): (f32, f32),
        (s, e): (Position, Position),
        focused: bool,
    ) {
        let text_len = self.doc.main.paras[para].len();
        let from = if para == s.para { s.offset } else { 0 };
        let to = if para == e.para {
            e.offset
        } else {
            text_len + 1
        };
        let hl = if focused {
            color::HIGHLIGHT
        } else {
            color::GRAY
        };
        Self::fill_chars(
            c,
            l,
            (ox, py),
            (from, to),
            text_len,
            self.para_width(para),
            hl,
        );
    }

    /// The font ids to mark on screen: those not installed, when Highlight
    /// Missing Fonts is on.
    fn missing_font_ids(&self, fonts: &Fonts) -> Vec<u16> {
        if !crate::settings::with(|s| s.highlight_missing_fonts) {
            return Vec::new();
        }
        (0..self.doc.fonts.len())
            .filter_map(|id| u16::try_from(id).ok())
            .filter(|&id| fonts.substitute(self.doc.font_name(id)).is_some())
            .collect()
    }

    /// Mark the text of paragraph `para` set in one of the fonts `missing`.
    fn mark_missing_fonts(
        &self,
        c: &mut dyn Surface,
        para: usize,
        l: &ParaLayout,
        ox: f32,
        py: f32,
        missing: &[u16],
    ) {
        let p = &self.doc.main.paras[para];
        for (from, to, chp) in p.run_bounds() {
            if missing.contains(&chp.font) {
                Self::fill_chars(
                    c,
                    l,
                    (ox, py),
                    (from, to),
                    p.len(),
                    self.para_width(para),
                    MISSING_FONT,
                );
            }
        }
    }

    /// Fill behind the characters `from..to`, line by line.
    fn fill_chars(
        c: &mut dyn Surface,
        l: &ParaLayout,
        (ox, py): (f32, f32),
        (from, to): (usize, usize),
        text_len: usize,
        width: f32,
        hl: u32,
    ) {
        for (li, line) in l.lines.iter().enumerate() {
            let last = li + 1 == l.lines.len();
            let (ls, le) = (line.start, if last { text_len + 1 } else { line.end });
            if to <= ls || from >= le {
                continue;
            }
            // A page break has a line to itself and no width of its own:
            // when it is selected, the whole line shows it.
            if line.hard_break && line.end - line.start == 1 {
                if from <= ls && to > ls {
                    // To the right edge of the paragraph's own column or
                    // cell, and no further.
                    let w = (width - line.left).max(0.0);
                    c.fill(Rect::new(ox + line.left, py + line.top, w, line.height), hl);
                }
                continue;
            }
            let x0 = if from > ls {
                l.caret(from, false).1
            } else {
                line.left
            };
            let x1 = if to < le {
                l.caret(to, true).1
            } else if last && to > text_len {
                line.end_x + 6.0 // the paragraph mark
            } else {
                line.end_x
            };
            if x1 > x0 {
                c.fill(Rect::new(ox + x0, py + line.top, x1 - x0, line.height), hl);
            }
        }
    }

    /// Paint behind the selection so selected text stays visible.
    #[cfg(target_os = "macos")]
    pub(super) fn draw_grammar_mark(
        &self,
        c: &mut dyn Surface,
        para: usize,
        l: &ParaLayout,
        ox: f32,
        py: f32,
    ) {
        if c.screen()
            && let Some((generation, selection)) = self.grammar_mark
            && generation == self.text_generation
            && selection.anchor.para == para
        {
            let (start, end) = selection.range();
            Self::fill_chars(
                c,
                l,
                (ox, py),
                (start.offset, end.offset),
                self.doc.main.paras[para].len(),
                self.para_width(para),
                0xffe562,
            );
        }
    }

    /// How this view draws paragraphs, with formatting marks when `marks`.
    pub(super) fn para_look(&self, marks: bool) -> ParaLook<'_> {
        ParaLook {
            marks,
            ligatures: self.ligatures(),
            objects: &self.doc.objects,
            caption: &self.caption_look,
        }
    }

    pub(super) fn draw_paragraph(
        &self,
        paint: &mut Painter,
        para: usize,
        l: &ParaLayout,
        ox: f32,
        py: f32,
    ) {
        paint_paragraph(
            paint,
            &self.doc.main.paras[para],
            l,
            ox,
            py,
            &self.para_look(self.show_marks),
        );
        self.draw_spelling(paint.c, para, l, ox, py);
        if !self.page_view && paint.c.screen() {
            for y in manual_page_break_rule_ys(l, py) {
                // The break has its own line, so the guide runs the width of
                // the window with a double rule, as a section break's does.
                draw_break_rule(
                    paint,
                    self.area.x + 2.0,
                    self.area.right(),
                    y,
                    "Page Break",
                    true,
                );
            }
        }
    }

    fn caret_visible(&self) -> bool {
        let t = self.editing.caret_since.elapsed().as_millis() / BLINK.as_millis();
        t.is_multiple_of(2)
    }

    /// When the caret next turns on or off.
    pub fn next_blink(&self) -> Instant {
        let since = self.editing.caret_since.elapsed().as_millis();
        let period = BLINK.as_millis();
        let next = (since / period + 1) * period;
        self.editing.caret_since + Duration::from_millis(next as u64)
    }

    pub(super) fn reset_blink(&mut self) {
        self.editing.caret_since = Instant::now();
    }
}

#[cfg(test)]
mod break_tests {
    use super::*;

    struct PrintSurface;
    impl Surface for PrintSurface {
        fn screen(&self) -> bool {
            false
        }
        fn stroke(&mut self, _: (f32, f32), _: (f32, f32), _: f32, _: u32, _: Option<(f32, f32)>) {
            panic!("unexpected diagonal stroke");
        }
        fn hair(&self) -> f32 {
            1.0
        }
        fn fill(&mut self, _: Rect, _: u32) {
            panic!("editing guide leaked into print output");
        }
        fn glyph(&mut self, _: &Fonts, _: &mut GlyphCache, _: PlacedGlyph, _: u32) {
            panic!("editing label leaked into print output");
        }
        fn push_clip(&mut self, _: Rect) {
            panic!("editing clip leaked into print output");
        }
        fn pop_clip(&mut self) {
            panic!("editing clip leaked into print output");
        }
        fn picture(&mut self, _: &quill_core::Picture, _: Rect) {
            panic!("unexpected picture");
        }
    }

    #[test]
    fn break_guides_never_draw_on_print_surfaces() {
        let fonts = Fonts::new(quill_layout::Catalog::from_files(&[]));
        for label in ["Page Break", "Section Break (Continuous)"] {
            draw_break_rule(
                &mut Painter {
                    c: &mut PrintSurface,
                    fonts: &fonts,
                    cache: &mut GlyphCache::new(),
                },
                0.0,
                400.0,
                20.0,
                label,
                false,
            );
        }
    }
}

#[cfg(test)]
mod page_cut_tests {
    use super::*;
    use quill_core::props::{BorderLine, Frame, FrameH, FrameRel, FrameV};

    /// Records the fills and glyphs a page shows: those inside its clips.
    #[derive(Default)]
    struct Shown {
        clips: Vec<Rect>,
        fills: Vec<Rect>,
        glyphs: Vec<(f32, f32)>,
        /// Glyphs and large fills, in the order drawn.
        order: Vec<Drawn>,
    }

    #[derive(PartialEq)]
    enum Drawn {
        Glyph,
        Shading,
    }

    impl Shown {
        fn visible(&self, x: f32, y: f32) -> bool {
            self.clips
                .iter()
                .all(|c| x >= c.x && x <= c.right() && y >= c.y && y <= c.bottom())
        }
        fn rules(&self) -> Vec<Rect> {
            self.fills.iter().copied().filter(|r| r.w > r.h).collect()
        }
    }

    impl Surface for Shown {
        fn screen(&self) -> bool {
            false
        }
        fn stroke(&mut self, _: (f32, f32), _: (f32, f32), _: f32, _: u32, _: Option<(f32, f32)>) {
            panic!("unexpected diagonal stroke");
        }
        fn hair(&self) -> f32 {
            0.5
        }
        fn fill(&mut self, r: Rect, _: u32) {
            if self.visible(r.x + r.w / 2.0, r.y + r.h / 2.0) {
                self.fills.push(r);
                if r.w > 10.0 && r.h > 5.0 {
                    self.order.push(Drawn::Shading);
                }
            }
        }
        fn glyph(
            &mut self,
            _: &Fonts,
            _: &mut GlyphCache,
            PlacedGlyph { x, baseline, .. }: PlacedGlyph,
            _: u32,
        ) {
            if self.visible(x, baseline) {
                self.glyphs.push((x, baseline));
                self.order.push(Drawn::Glyph);
            }
        }
        fn push_clip(&mut self, r: Rect) {
            self.clips.push(r);
        }
        fn pop_clip(&mut self) {
            self.clips.pop();
        }
        fn picture(&mut self, _: &quill_core::Picture, _: Rect) {}
    }

    const FILLER: &str =
        "Filler text that takes up room on the page so the next thing lands near the bottom. ";

    /// Seven paragraphs of filler, then `rest`, laid out in Page Layout on
    /// a page that leaves `room` points after the filler.
    fn view_with(rest: &[String], room: f32, fonts: &mut Fonts) -> DocView {
        let mut text: Vec<String> = (0..7).map(|_| FILLER.repeat(6)).collect();
        text.extend(rest.iter().cloned());
        text.push("After.".into());
        let mut doc = quill_core::text::from_plain_text(&text.join("\n"));
        for p in &mut doc.main.paras[..7] {
            p.pap.after = 200;
        }
        let mut view = DocView::new(doc, "Cut".into());
        view.page_view = true;
        view.area = Rect::new(0.0, 0.0, 900.0, 700.0);
        view.update_layout(fonts);
        let p = &mut view.doc.props;
        p.page_height =
            p.margin_top + p.margin_bottom + ((view.layout_cache.tops[7] + room) * 20.0) as i32;
        view.update_layout(fonts);
        view
    }

    /// Lay out again after changing paragraph properties.
    fn relayout(view: &mut DocView, fonts: &mut Fonts) {
        view.layout_cache.layouts.clear();
        view.update_layout(fonts);
    }

    fn page(view: &DocView, fonts: &Fonts, k: usize) -> Shown {
        let mut s = Shown::default();
        view.draw_page(
            &mut Painter {
                c: &mut s,
                fonts,
                cache: &mut GlyphCache::new(),
            },
            false,
            k,
            0.0,
            0.0,
        );
        s
    }

    #[test]
    fn print_draws_text_after_a_page_break_in_a_section_with_its_own_margins() {
        let mut fonts = crate::pdf::tests::test_fonts().expect("print test needs a system font");
        let mut doc = quill_core::text::from_plain_text(&format!(
            "First{}\nSecond\nThird{}\nFourth",
            chars::PAGE_BREAK,
            chars::PAGE_BREAK,
        ));
        doc.main.paras[1].mark = Mark::SectionBreak;
        doc.main.paras[1].section = Some(Box::new(doc.section.clone()));
        doc.section.start = quill_core::SectionStart::NewPage;
        doc.section.margins = Some(quill_core::SectionMargins {
            left: 3240,
            right: 2400,
            top: 3500,
            ..doc.props.margins()
        });

        let mut view = DocView::new(doc, "Section margins".into()).into_print();
        view.update_layout(&mut fonts);
        assert_eq!(view.page_count(), 4);
        for k in 0..4 {
            view.prepare_pages(&mut fonts, &[k]);
            assert!(!page(&view, &fonts, k).glyphs.is_empty(), "page {}", k + 1);
        }
    }

    #[test]
    fn shaded_rows_do_not_cover_the_text_of_a_cell_merged_down_into_them() {
        use quill_core::{Position, StoryId, VMerge};

        let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
            return;
        };
        let mut doc = quill_core::Document::new();
        doc.insert_table(StoryId::Main, Position::new(0, 0), 3, 2, 4000);
        let rows = quill_core::table::table_rows(&doc.main.paras, 0);
        let chp = doc.styles.get(0).chp;
        let words = "enough words to run over several lines of the merged cell ".repeat(3);
        doc.main.paras[rows[0].first].insert(0, &words, chp);
        for (i, row) in rows.iter().enumerate() {
            let cell = &mut doc.main.paras[row.end].row.as_mut().unwrap().cells[0];
            cell.vmerge = if i == 0 {
                VMerge::Restart
            } else {
                VMerge::Continue
            };
            cell.shading_color = Some(quill_core::Rgb(0xFFEECC));
        }
        let mut view = DocView::new(doc, "Merged shading".into());
        view.page_view = true;
        view.area = Rect::new(0.0, 0.0, 900.0, 700.0);
        view.update_layout(&mut fonts);

        let shown = page(&view, &fonts, 0);
        let painted_over = shown
            .order
            .iter()
            .skip_while(|drawn| **drawn != Drawn::Glyph)
            .any(|drawn| *drawn == Drawn::Shading);
        assert!(!painted_over, "shading drawn after the text");
        assert!(shown.order.contains(&Drawn::Shading));
    }

    /// A table of `rows` rows whose first column is one merged cell
    /// holding `lines` paragraphs, on pages of `body` twips.
    #[test]
    fn each_edge_of_a_cell_is_drawn_at_its_own_width() {
        use quill_core::{Position, StoryId};

        let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
            return;
        };
        let mut doc = quill_core::Document::new();
        doc.insert_table(StoryId::Main, Position::new(0, 0), 1, 1, 4000);
        let row = quill_core::table::row_at(&doc.main.paras, 0).unwrap();
        let b = &mut doc.main.paras[row.end].row.as_mut().unwrap().cells[0].borders;
        // 3 points on top, a quarter point at the left, none elsewhere.
        b.top.style = BorderStyle::Single;
        b.top.set_width(24);
        b.left.style = BorderStyle::Single;
        b.left.set_width(2);
        let mut view = DocView::new(doc, "Widths".into());
        view.page_view = true;
        view.area = Rect::new(0.0, 0.0, 900.0, 700.0);
        view.update_layout(&mut fonts);
        let shown = page(&view, &fonts, 0);
        let thick: Vec<_> = shown.fills.iter().filter(|r| r.w > r.h).collect();
        assert_eq!(thick.len(), 1, "{:?}", shown.fills);
        assert!((thick[0].h - 3.0).abs() < 0.01, "top line {:?}", thick[0]);
        let thin: Vec<_> = shown.fills.iter().filter(|r| r.h > r.w).collect();
        assert_eq!(thin.len(), 1, "{:?}", shown.fills);
        assert!(thin[0].w < thick[0].h, "left line {:?}", thin[0]);
    }

    #[test]
    fn thick_cell_borders_push_the_text_and_what_follows_clear_of_them() {
        use quill_core::{Position, StoryId};

        let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
            return;
        };
        // The lowest and highest glyph of "cell" and "after", with the
        // top and bottom lines of the one cell `width` eighths thick.
        let mut ends = |width: u8| {
            let mut doc = quill_core::Document::new();
            doc.insert_table(StoryId::Main, Position::new(0, 0), 1, 1, 4000);
            let row = quill_core::table::row_at(&doc.main.paras, 0).unwrap();
            let chp = doc.styles.get(0).chp;
            doc.main.paras[row.first].insert(0, "cell", chp);
            let b = &mut doc.main.paras[row.end].row.as_mut().unwrap().cells[0].borders;
            for line in [&mut b.top, &mut b.bottom] {
                line.style = BorderStyle::Single;
                line.set_width(i32::from(width));
            }
            let last = doc.main.paras.len() - 1;
            doc.main.paras[last].insert(0, "after", chp);
            let mut view = DocView::new(doc, "Room".into());
            view.page_view = true;
            view.area = Rect::new(0.0, 0.0, 900.0, 700.0);
            view.update_layout(&mut fonts);
            let glyphs = page(&view, &fonts, 0).glyphs;
            let ys = glyphs.iter().map(|g| g.1);
            (ys.clone().fold(f32::MAX, f32::min), ys.fold(0.0, f32::max))
        };
        let (thin_top, thin_bottom) = ends(2);
        let (thick_top, thick_bottom) = ends(96);
        // 12 points: 6 above the cell's top edge, and the text starts
        // at least that far inside.
        assert!(thick_top - thin_top >= 3.0, "{thin_top} {thick_top}");
        // The following paragraph starts below the line's lower half too.
        assert!(
            thick_bottom - thin_bottom >= 6.0,
            "{thin_bottom} {thick_bottom}"
        );
    }

    fn merged_column(rows: usize, lines: usize, body: i32, fonts: &mut Fonts) -> DocView {
        use quill_core::{Position, StoryId, VMerge};

        let mut doc = quill_core::Document::new();
        doc.insert_table(StoryId::Main, Position::new(0, 0), rows, 2, 4000);
        for (i, row) in quill_core::table::table_rows(&doc.main.paras, 0)
            .iter()
            .enumerate()
        {
            let cell = &mut doc.main.paras[row.end].row.as_mut().unwrap().cells[0];
            cell.vmerge = if i == 0 {
                VMerge::Restart
            } else {
                VMerge::Continue
            };
        }
        let chp = doc.styles.get(0).chp;
        doc.main.paras[0].insert(0, "line", chp);
        for k in 1..lines {
            let at = Position::new(k - 1, "line".len());
            let next = doc.split_paragraph(StoryId::Main, at);
            doc.main.paras[next.para].insert(0, "line", chp);
        }
        doc.props.page_height = doc.props.margin_top + doc.props.margin_bottom + body;
        let mut view = DocView::new(doc, "Merged".into());
        view.page_view = true;
        view.area = Rect::new(0.0, 0.0, 900.0, 700.0);
        view.update_layout(fonts);
        view
    }

    #[test]
    fn a_page_breaks_between_the_lines_of_a_merged_cell() {
        let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
            return;
        };
        // Four short rows, and far more text beside them than a page holds.
        let view = merged_column(4, 30, 3000, &mut fonts);
        assert!(view.page_count() > 1);
        let first = page(&view, &fonts, 0);
        let lowest = first.glyphs.iter().map(|g| g.1).fold(0.0, f32::max);
        let top = first.glyphs.iter().map(|g| g.1).fold(f32::MAX, f32::min);
        // Most of the 150 pt page is used, not only the four short rows.
        assert!(lowest - top > 100.0, "text from {top} to {lowest}");
    }

    #[test]
    fn a_merged_cell_centers_its_text_over_all_its_rows() {
        let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
            return;
        };
        let mut view = merged_column(5, 1, 8000, &mut fonts);
        let at_top = view.layout_cache.tops[0];
        let end = quill_core::table::table_rows(&view.doc.main.paras, 0)[0].end;
        view.doc.main.paras[end].row.as_mut().unwrap().cells[0].valign =
            quill_core::props::VAlign::Center;
        relayout(&mut view, &mut fonts);
        let rows: f32 = view.layout_cache.blocks[..5].iter().map(|b| b.height).sum();
        let line = view.layout(0).height;
        let moved = view.layout_cache.tops[0] - at_top;
        assert!((moved - (rows - line) / 2.0).abs() < 2.0, "moved {moved}");
    }

    #[test]
    fn leading_table_headers_draw_on_continuation_pages_and_reserve_space() {
        use quill_core::{Position, StoryId};

        let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
            return;
        };
        let mut doc = quill_core::Document::new();
        doc.insert_table(StoryId::Main, Position::new(0, 0), 12, 1, 4000);
        let rows = quill_core::table::table_rows(&doc.main.paras, 0);
        let chp = doc.styles.get(0).chp;
        for (i, row) in rows.iter().enumerate() {
            let text = if i < 2 { "Repeated header" } else { "Body row" };
            doc.main.paras[row.first].insert(0, text, chp);
            doc.main.paras[row.end].row.as_mut().unwrap().repeat_header = i < 2;
        }
        doc.props.page_height = doc.props.margin_top + doc.props.margin_bottom + 1500;
        let mut view = DocView::new(doc, "Repeated headers".into());
        view.page_view = true;
        view.update_layout(&mut fonts);
        assert!(view.page_count() > 2);
        assert!(view.page_bands(0).all(|b| b.header.is_none()));
        let band = *view.page_bands(1).next().unwrap();
        let header = band.header.unwrap();
        assert_eq!(header.first_para, rows[0].first);
        assert_eq!(header.end_para, rows[1].end + 1);
        assert_eq!(band.top, header.height());
        assert!(band.top + band.end - band.y <= view.page_body_height(1) + 0.5);
        let y0 = view.page_body_top(1);
        let shown = page(&view, &fonts, 1);
        assert!(
            shown
                .glyphs
                .iter()
                .any(|&(_, y)| y >= y0 && y < y0 + header.height())
        );
        assert!(shown.glyphs.iter().any(|&(_, y)| y > y0 + header.height()));
        assert_eq!(view.doc_at_page(1, 6.0, 2.0).1, header.from + 2.0);
    }

    #[test]
    fn facing_pages_use_distinct_paper_and_text_origins() {
        let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
            return;
        };
        let mut doc = quill_core::text::from_plain_text("X\nX\nX");
        doc.main.paras[1].pap.page_break_before = true;
        doc.main.paras[2].pap.page_break_before = true;
        doc.props.mirror_margins = true;
        doc.props.margin_left = 2160;
        doc.props.margin_right = 1440;
        doc.props.gutter = 360;
        let mut view = DocView::new(doc, "Facing pages".into());
        view.area = Rect::new(0.0, 0.0, 1500.0, 700.0);
        let mut clipboard = crate::docview::Clipboard::without_system();
        view.exec(crate::commands::Cmd::PageLayoutView, false, &mut clipboard);
        view.update_layout(&mut fonts);
        assert_eq!(view.pagination.pages.len(), 3);
        assert!(view.page_top(0) < view.page_top(1));
        assert_eq!(view.page_top(1), view.page_top(2));
        assert_eq!(view.page_left(2) - view.page_left(1), view.page_size().0);
        assert_eq!(view.page_left(0), view.page_left(2));

        // Click the body and header on both sides of the same spread.
        view.show_page(1);
        for para in 1..3 {
            let pos = Position::new(para, 0);
            let (x, y, h) = view.caret_geometry(pos, false);
            let (wx, wy) = view.to_window(x, y);
            assert_eq!(view.hit(wx, wy + h / 2.0).0, pos);
            assert_eq!(view.page_at_window(wx, wy + h / 2.0), Some(para));
            let header_y = view.area.y + view.page_top(para) - view.scroll_y + 1.0;
            assert!(view.header_at(wx, header_y).is_some());
        }

        // The same page renderer is used by PDF and printing. Even-page
        // text starts at the outside margin on the left of the paper.
        let first = page(&view, &fonts, 0).glyphs[0].0;
        let second = page(&view, &fonts, 1).glyphs[0].0;
        assert!((first - second - 54.0).abs() < 0.01);
        // Reopen the saved view in a narrow window. It should start on
        // page 1, then reveal page 2 when asked to show it.
        let mut doc = view.doc.clone();
        doc.props.view = Some(view.current_view());
        let mut narrow = DocView::new(doc, "Narrow".into());
        narrow.area = Rect::new(0.0, 0.0, 420.0, 700.0);
        narrow.open_in_its_view();
        narrow.update_layout(&mut fonts);
        assert!(narrow.facing_pages());
        assert!((0.0..narrow.area.w).contains(&narrow.page_left(0)));
        narrow.show_page(1);
        assert!((0.0..narrow.area.w).contains(&narrow.page_left(1)));

        view.doc.props.mirror_margins = false;
        view.update_layout(&mut fonts);
        assert!(!view.facing_pages());
        assert_eq!(view.page_left(1), view.page_left(2));
        assert!(view.page_top(1) < view.page_top(2));
    }

    fn line() -> BorderLine {
        BorderLine {
            style: BorderStyle::Single,
            space: 80,
            ..Default::default()
        }
    }

    #[test]
    fn a_box_over_a_page_break_is_closed_on_both_pages() {
        let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
            return;
        };
        let lines: Vec<String> = (1..=8).map(|k| format!("Line {k} in the box.")).collect();
        let mut view = view_with(&lines, 60.0, &mut fonts);
        for p in &mut view.doc.main.paras[7..15] {
            p.pap.borders.top = line();
            p.pap.borders.bottom = line();
            p.pap.borders.left = line();
            p.pap.borders.right = line();
        }
        relayout(&mut view, &mut fonts);
        assert_eq!(view.pagination.pages.len(), 2);
        let first = view.pagination.pages[1].para;
        assert!(first > 7 && first < 15, "the box runs over the break");
        // Each page shows a top and a bottom edge across the box.
        for k in 0..2 {
            assert_eq!(page(&view, &fonts, k).rules().len(), 2, "page {}", k + 1);
        }
    }

    #[test]
    fn a_ruled_paragraph_moved_to_the_next_page_leaves_no_rule_behind() {
        let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
            return;
        };
        let rest = vec!["A ruled paragraph. ".repeat(12)];
        let mut view = view_with(&rest, 30.0, &mut fonts);
        let ruled = &mut view.doc.main.paras[7].pap;
        ruled.keep_together = true;
        ruled.before = 200;
        ruled.borders.top = line();
        ruled.borders.bottom = line();
        relayout(&mut view, &mut fonts);
        assert_eq!(
            view.pagination.pages[1].para, 7,
            "the ruled paragraph starts page 2"
        );
        assert!(page(&view, &fonts, 0).rules().is_empty());
        assert_eq!(page(&view, &fonts, 1).rules().len(), 2);
    }

    #[test]
    fn a_frame_from_its_paragraph_moves_whole_to_the_next_page() {
        let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
            return;
        };
        let rest = vec!["A framed paragraph. ".repeat(20), FILLER.repeat(6)];
        let mut view = view_with(&rest, 30.0, &mut fonts);
        view.doc.main.paras[7].pap.frame = Some(Frame {
            h: FrameH::Right,
            v: FrameV::At(0),
            v_rel: FrameRel::Column,
            width: Some(2880),
            ..Default::default()
        });
        relayout(&mut view, &mut fonts);
        let f = view.pagination.frames[0];
        // Placed where its paragraph is, which is too near the foot of
        // page 1 for it, so at the top of page 2.
        assert_eq!(view.on_page(f.y).0, 1);
        assert_eq!(view.on_page(f.y).2, 0.0);
        // Every line of it shows on page 2, though page 2 holds little text.
        let lines = view.layout(7).lines.len();
        let shown = page(&view, &fonts, 1);
        let rows: std::collections::BTreeSet<i32> = shown
            .glyphs
            .iter()
            .filter(|g| g.0 > 300.0)
            .map(|g| g.1.round() as i32)
            .collect();
        assert_eq!(rows.len(), lines);
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn latin_ligature_keeps_character_carets_and_stays_on_its_line() {
    use quill_core::{Document, Paragraph};
    use quill_layout::{Catalog, LayoutOptions, layout_paragraph};

    let path = std::path::PathBuf::from(
        "/Applications/LibreOffice.app/Contents/Resources/fonts/truetype/DejaVuSerif.ttf",
    );
    if !path.is_file() {
        return;
    }
    let mut fonts = Fonts::new(Catalog::from_files(&[(
        "DejaVu Serif",
        path,
        0,
        400,
        false,
    )]));
    let doc = Document::with_default_font("DejaVu Serif", 48);
    let normal = doc.styles.get(0);
    let para = Paragraph::with_text("file", normal.chp, normal.pap.clone());
    let layout = layout_paragraph(
        &para,
        &|_| "DejaVu Serif".into(),
        &mut fonts,
        &LayoutOptions::default(),
    );
    let glyphs = layout.line_glyphs(&layout.lines[0]);
    let (count, glyph) = standard_ligature(&fonts, &para.text, glyphs, 24.0).unwrap();
    assert_eq!(count, 2);
    assert_ne!(glyph, glyphs[0].id);
    assert!(standard_ligature(&fonts, &para.text, &glyphs[..1], 24.0).is_none());
    let (_, start) = layout.caret(0, false);
    let (line, inside) = layout.caret(1, false);
    let (_, end) = layout.caret(2, false);
    assert!(start < inside && inside < end);
    assert_eq!(layout.hit(line, inside).0, 1);

    let mut split = glyphs[..2].to_vec();
    split[1].style += 1;
    assert!(standard_ligature(&fonts, &para.text, &split, 24.0).is_none());
}
