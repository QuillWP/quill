//! Laying out one paragraph into lines.
//!
//! Like the original this works on Latin text with per-glyph advances and
//! kerning. All positions are in points, measured from the left edge of
//! the text column (the left margin) and the top of the paragraph.

use crate::fonts::{EmojiSequence, FaceKey, Fonts, VMetrics};
use ab_glyph::GlyphId;
use quill_core::numbering::{LevelAlign, LevelSuffix};
use quill_core::para::{Mark, Paragraph, chars};
use quill_core::props::{
    Align, BorderLine, BorderStyle, CharProps, LineSpacing, ParaProps, TabAlign, TabLeader,
    TabStop, Underline,
};

/// Settings that affect layout but are not stored in the paragraph.
#[derive(Clone, Debug)]
pub struct LayoutOptions {
    /// Width of the text column in points (page width minus margins).
    pub width: f32,
    /// Distance between default tab stops, in points.
    pub default_tab: f32,
    /// Lay out hidden text instead of collapsing it.
    pub show_hidden: bool,
    /// Draw spaces, tabs and marks (Show ¶). Does not move anything.
    pub show_marks: bool,
    /// Show tracked changes marked up (View > Show Changes). Off shows the
    /// text as it would be with every change accepted: deleted text
    /// collapses like hidden text.
    pub show_changes: bool,
    /// Show comments' marks and shade the text they are about (View > Show
    /// Comments). Off collapses the marks like hidden text.
    pub show_comments: bool,
    /// What the page number, date and time fields show.
    pub page_number: u32,
    /// What the page count field shows: the pages in the document.
    pub page_count: u32,
    pub page_format: quill_core::PageNumberFormat,
    /// The page number of each Page Number field in the paragraph that is
    /// not on page `page_number`, by its text offset, in order: in the main
    /// text, a paragraph can run onto later pages.
    pub field_pages: Vec<(u32, u32)>,
    /// What each footnote reference shows, by note id.
    pub note_labels: std::sync::Arc<std::collections::HashMap<u32, String>>,
    /// The initials in each annotation mark, by id.
    pub annotation_labels: std::sync::Arc<std::collections::HashMap<u32, String>>,
    /// What each citation shows, by id.
    pub citation_labels: std::sync::Arc<std::collections::HashMap<u32, String>>,
    pub date: String,
    pub time: String,
    /// Width and height in points of each object (picture), by id less
    /// one, and the room it needs below the baseline (a picture's
    /// caption).
    pub objects: std::sync::Arc<Vec<(f32, f32, f32)>>,
    /// Areas lines must keep clear of, for text flowing round frames: top
    /// and bottom from the top of the paragraph, left and right from the
    /// left margin, all in points.
    pub wrap: Vec<Clear>,
    /// How large the comments pane's own text is drawn compared with its
    /// nominal size, to hold it steady as the document's zoom changes.
    pub comment_scale: f32,
    /// The paragraph's list number or bullet, when it is in a list.
    pub label: Option<quill_core::numbering::ListLabel>,
}

/// An annotation mark's width and the size of the initials in it, in
/// points, as the original draws them.
pub const ANNOTATION_WIDTH: f32 = 23.0;
pub const ANNOTATION_TEXT: f32 = 9.0;
/// Size of the writer-and-date line above a comment in the comments pane.
pub const COMMENT_CAPTION_TEXT: f32 = 9.0;

/// A rectangle text keeps out of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clear {
    pub top: f32,
    pub bottom: f32,
    pub left: f32,
    pub right: f32,
}

impl Default for LayoutOptions {
    fn default() -> Self {
        LayoutOptions {
            width: 432.0,
            default_tab: 36.0,
            show_hidden: false,
            show_marks: false,
            show_changes: true,
            show_comments: true,
            page_number: 1,
            page_count: 1,
            page_format: quill_core::PageNumberFormat::Arabic,
            field_pages: Vec::new(),
            note_labels: Default::default(),
            annotation_labels: Default::default(),
            citation_labels: Default::default(),
            date: String::new(),
            time: String::new(),
            objects: Default::default(),
            wrap: Vec::new(),
            comment_scale: 1.0,
            label: None,
        }
    }
}

/// A tab's leader, small enough to keep a glyph small: Word's three, or
/// the paragraph's tab stop (by its place in the list) whose character
/// fills it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leader {
    None,
    Dots,
    Dashes,
    Underline,
    Stop(u8),
}

impl Leader {
    /// The leader of tab stop `index` of a paragraph's stops.
    fn of(stop: &TabStop, index: usize) -> Leader {
        match stop.leader {
            TabLeader::None => Leader::None,
            TabLeader::Dots => Leader::Dots,
            TabLeader::Dashes => Leader::Dashes,
            TabLeader::Underline => Leader::Underline,
            // A paragraph past 256 stops is not one anyone typed; dots
            // stand in.
            TabLeader::Char(_) => u8::try_from(index).map_or(Leader::Dots, Leader::Stop),
        }
    }
}

/// What a laid-out character is, for drawing and line breaking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Space,
    /// A tab, with the leader that fills it.
    Tab(Leader),
    LineBreak,
    PageBreak,
    ColumnBreak,
    /// Optional hyphen: invisible unless the line breaks after it.
    SoftHyphen,
    /// Collapsed hidden text.
    Hidden,
    Object,
    /// A page number, date, time, note or annotation mark: its value's
    /// glyphs are in `ParaLayout::fields`, under the glyph's offset.
    Field,
}

/// One character placed on a line.
#[derive(Clone, Copy, Debug)]
pub struct Glyph {
    /// Byte offset of the character in the paragraph text.
    pub offset: u32,
    pub x: f32,
    pub advance: f32,
    pub id: GlyphId,
    pub face: FaceKey,
    pub kind: Kind,
    /// Index into `ParaLayout::styles`.
    pub style: u32,
}

/// Drawing attributes shared by a run of glyphs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphStyle {
    pub size: f32,
    /// Baseline shift in points, positive is up.
    pub raise: f32,
    pub chp: CharProps,
}

#[derive(Clone, Debug, Default)]
pub struct Line {
    /// Glyphs `first..last` belong to this line.
    pub first: usize,
    pub last: usize,
    /// Byte range of the line's text.
    pub start: usize,
    pub end: usize,
    /// Top of the line from the top of the paragraph.
    pub top: f32,
    pub height: f32,
    /// The part of `height` a line multiple added.
    pub spare: f32,
    /// Top and bottom, from the top of the line, of what single spacing
    /// would give it: the part a highlight fills.
    pub text: (f32, f32),
    /// Baseline, from the top of the line.
    pub baseline: f32,
    /// Where the caret goes at the end of the line.
    pub end_x: f32,
    /// Left edge of the line's text, after indent and alignment.
    pub left: f32,
    /// The line ends with a page break, so pagination can tell without
    /// the glyphs.
    pub hard_break: bool,
    /// The hard break is a column break: the next text starts in the next
    /// column rather than on the next page.
    pub column_break: bool,
    /// The line holds a tracked change, shown, so it gets a bar in the
    /// margin.
    pub changed: bool,
}

/// A horizontal rule drawn with the text: underline, strike-through or
/// tab leader. Coordinates are relative to the line's baseline.
#[derive(Clone, Copy, Debug)]
pub struct Rule {
    pub line: u32,
    pub x0: f32,
    pub x1: f32,
    /// Distance below the baseline (negative is above).
    pub dy: f32,
    pub kind: RuleKind,
    pub color: u32,
    /// Font and size for leaders drawn with characters.
    pub face: FaceKey,
    pub size: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleKind {
    Solid,
    Double,
    Dotted,
    /// A tab leader of a repeated character (periods, hyphens or the
    /// person's own), as the original draws its periods and hyphens.
    Leader(char),
}

/// A paragraph's share of a border box. Consecutive paragraphs with the
/// same borders and indents form one box: the first draws its top line,
/// the last its bottom line, and the ones after the first draw the
/// "between" line above themselves.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BorderBox {
    /// The inside of the box (the shaded part), from the paragraph's top
    /// and the left margin.
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    /// Lines drawn just outside each edge of the inside.
    pub top_line: BorderStyle,
    pub bottom_line: BorderStyle,
    pub left_line: BorderStyle,
    pub right_line: BorderStyle,
    /// Those lines' colors: top, bottom, left, right.
    pub colors: [quill_core::props::Rgb; 4],
    /// Those lines' thicknesses in points, in the same order: each side's
    /// own width, or its style's when the side names none.
    pub widths: [f32; 4],
    pub shading_color: Option<quill_core::props::Rgb>,
    /// Shadow preset: the right and bottom lines are drawn heavier.
    pub shadow: bool,
}

/// Whether two neighboring paragraphs share a border box.
pub fn joins(a: &ParaProps, b: &ParaProps) -> bool {
    a.borders == b.borders
        && a.left == b.left
        && a.right == b.right
        && a.shading_color == b.shading_color
}

/// What a paragraph's layout takes from its neighbors: whether the
/// paragraph above and below share its box, whether they are in the same
/// list, and whether the one above ends in automatic spacing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Joins {
    pub above: bool,
    pub below: bool,
    /// The paragraph above is in the same list. Automatic spacing leaves
    /// no room between paragraphs of one list.
    pub list_above: bool,
    pub list_below: bool,
    /// The paragraph above has automatic spacing after it. Automatic
    /// spacing after one paragraph and before the next is one space, not
    /// two, as on a web page.
    pub auto_above: bool,
    /// The space after the paragraph above, in twips. Word puts the larger
    /// of that and this paragraph's space before between them.
    pub after_above: i32,
    pub same_style_above: bool,
    pub same_style_below: bool,
}

impl Joins {
    /// Which neighbors share paragraph `i`'s box (only a paragraph with
    /// borders or shading has one), which are in its list, and whether the
    /// one above ends in automatic spacing.
    pub fn around(paras: &[Paragraph], i: usize) -> Joins {
        let pap = &paras[i].pap;
        let boxed = !pap.borders.is_none() || pap.shading_color.is_some();
        let list = pap.list.map(|l| l.list);
        let same_list = |j: usize| list.is_some() && paras[j].pap.list.map(|l| l.list) == list;
        let same_style = |p: &Paragraph| {
            p.pap.style == pap.style
                && p.pap.frame == pap.frame
                && p.pap.in_table == pap.in_table
                && p.pap.nest == pap.nest
        };
        Joins {
            same_style_above: i > 0
                && paras[i - 1].mark == Mark::Paragraph
                && same_style(&paras[i - 1]),
            same_style_below: paras[i].mark == Mark::Paragraph
                && paras.get(i + 1).is_some_and(same_style),
            above: boxed && i > 0 && joins(&paras[i - 1].pap, pap),
            below: boxed && i + 1 < paras.len() && joins(pap, &paras[i + 1].pap),
            list_above: i > 0 && same_list(i - 1),
            list_below: i + 1 < paras.len() && same_list(i + 1),
            auto_above: i > 0 && paras[i - 1].pap.auto_after(),
            after_above: if i > 0 && !pap.in_table && !paras[i - 1].pap.in_table {
                paras[i - 1].pap.after
            } else {
                0
            },
        }
    }
}

/// One glyph of a field's value, drawn from the field's x.
#[derive(Clone, Copy, Debug)]
pub struct FieldGlyph {
    pub face: FaceKey,
    pub id: GlyphId,
    pub x: f32,
}

#[derive(Clone, Debug, Default)]
pub struct ParaLayout {
    /// Room left after a manual page break, so the floating objects of the
    /// page it ends stay on that page. See `set_break_pad`.
    pub break_pad: f32,
    /// The glyphs of each field's value, by the field's offset in the
    /// text, in order. Kept by offset rather than numbered in the glyph, so
    /// a paragraph can have any number and a glyph stays small.
    pub fields: Vec<(u32, Vec<FieldGlyph>)>,
    /// The border box, if the paragraph has borders or shading.
    pub border: Option<BorderBox>,
    /// Every character, placed. Empty while `stripped`.
    pub glyphs: Vec<Glyph>,
    pub styles: Vec<GlyphStyle>,
    pub lines: Vec<Line>,
    pub rules: Vec<Rule>,
    /// Space before the first line.
    pub before: f32,
    /// Of that, the paragraph's own space before: what is left out at the
    /// top of a page, as opposed to the room its border takes.
    pub space_before: f32,
    /// Total height including space before and after.
    pub height: f32,
    /// Bar tab positions, drawn as vertical lines through each line.
    pub bars: Vec<f32>,
    /// The glyphs were dropped to save memory; the lines, heights and
    /// everything pagination needs are still here. Lay the paragraph out
    /// again before drawing it.
    pub stripped: bool,
    /// The paragraph starts a comment in the comments pane: its mark is the
    /// writer-and-date line, drawn at this size, and the pane draws the
    /// comment's icon. Zero for any other paragraph.
    pub card_text: f32,
    /// The list number or bullet on the first line, before its text.
    pub label: Option<LabelLayout>,
    /// The line the label is drawn on: the first, unless that line holds
    /// only a page or column break, when it is the line after, as in Word.
    pub label_line: usize,
}

/// A list paragraph's number or bullet as placed: not part of the text,
/// drawn on the first line in its own format.
#[derive(Clone, Debug)]
pub struct LabelLayout {
    /// Where it starts, from the left margin.
    pub x: f32,
    pub glyphs: Vec<FieldGlyph>,
    /// Index into `ParaLayout::styles`.
    pub style: u32,
}

/// Measured character before line breaking.
struct Item {
    offset: u32,
    id: GlyphId,
    face: FaceKey,
    advance: f32,
    kind: Kind,
    style: u32,
    ascent: f32,
    descent: f32,
    gap: f32,
    ch: char,
    /// An annotation caption occupies its own display line in the pane.
    break_after: bool,
}

/// Lay out `para` using `font_name` to map font ids to names.
pub fn layout_paragraph(
    para: &Paragraph,
    font_name: &dyn Fn(u16) -> String,
    fonts: &mut Fonts,
    opts: &LayoutOptions,
) -> ParaLayout {
    layout_paragraph_joined(para, font_name, fonts, opts, Joins::default())
}

/// The paragraph's space before and after, with automatic spacing joined
/// or dropped between paragraphs of a list.
fn paragraph_spacing(pap: &ParaProps, joins: Joins) -> (i32, i32) {
    // Automatic spacing leaves none between paragraphs of one list, and
    // joins the automatic spacing after the paragraph above into one.
    let before = if (pap.contextual_spacing && joins.same_style_above)
        || (pap.auto_before() && (joins.list_above || joins.auto_above))
    {
        0
    } else {
        (pap.before - joins.after_above).max(0)
    };
    let after = if (pap.contextual_spacing && joins.same_style_below)
        || (pap.auto_after() && joins.list_below)
    {
        0
    } else {
        pap.after
    };
    (before, after)
}

/// One paragraph's line breaking and placing, with what every line needs.
struct LineLayout<'a, 'o> {
    para: &'a Paragraph,
    pap: &'a ParaProps,
    items: &'a [Item],
    opts: &'a LayoutOptions,
    stops: TabStops<'a>,
    mark_vm: VMetrics,
    out: &'o mut ParaLayout,
}

impl LineLayout<'_, '_> {
    fn item_offset(&self, k: usize) -> usize {
        self.items
            .get(k)
            .map_or(self.para.len(), |it| it.offset as usize)
    }

    /// The room a line multiple adds, which may hang past the foot of a
    /// page, and where the line is with single spacing.
    fn spare(
        &self,
        items: std::ops::Range<usize>,
        (height, baseline): (f32, f32),
    ) -> (f32, (f32, f32)) {
        if self.pap.line == LineSpacing::Auto {
            return (0.0, (0.0, height));
        }
        let items = &self.items[items];
        let (single, above) = line_height(items, &self.out.styles, self.mark_vm, LineSpacing::Auto);
        let top = baseline - above;
        let text = (top.max(0.0), (top + single).min(height));
        match self.pap.line {
            LineSpacing::Multiple(m) if m > 240 => (height - single, text),
            _ => (0.0, text),
        }
    }

    /// Place the lines from the paragraph's top; returns the top below the
    /// last line.
    fn place_lines(
        &mut self,
        glyphs: &mut Vec<Glyph>,
        left: f32,
        right_edge: f32,
        first_start: Option<f32>,
    ) -> f32 {
        let mut i = 0;
        let mut y = self.out.before;
        let mut first_line = true;
        let mut last_height = self.mark_vm.ascent + self.mark_vm.descent + self.mark_vm.line_gap;
        loop {
            let indent = if first_line {
                first_start.unwrap_or(left + self.pap.first as f32 / 20.0)
            } else {
                left
            };
            let (indent, right_edge) =
                beside_frames(&self.opts.wrap, indent, right_edge, &mut y, last_height);
            let line_start = i;
            let (end, hyphenated) = break_line(
                self.items,
                i,
                indent,
                (right_edge, self.opts.width),
                self.stops,
                self.pap.align == Align::Justify,
            );
            let first_glyph = glyphs.len();
            let x = place_glyphs(
                self.items,
                line_start..end,
                hyphenated,
                indent,
                (right_edge, self.opts.width),
                self.stops,
                glyphs,
            );
            let line_glyphs = &mut glyphs[first_glyph..];
            let last_line = end >= self.items.len();
            let goes_on = line_glyphs.last().is_some_and(|g| {
                matches!(
                    g.kind,
                    Kind::LineBreak | Kind::PageBreak | Kind::ColumnBreak
                )
            });
            let shift = align_line(line_glyphs, x, right_edge, self.pap.align, last_line);
            let (height, baseline) = line_height(
                &self.items[line_start..end],
                &self.out.styles,
                self.mark_vm,
                self.pap.line,
            );
            let (spare, text) = self.spare(line_start..end, (height, baseline));
            // Where the line's text starts and ends in the paragraph.
            let start_off = self.item_offset(line_start);
            let end_off = self.item_offset(end);
            let (line_left, end_x, hard_break, column_break) =
                line_extent(&glyphs[first_glyph..], indent + shift);
            self.out.lines.push(Line {
                first: first_glyph,
                last: glyphs.len(),
                start: start_off,
                end: end_off,
                top: y,
                height,
                spare,
                text,
                baseline,
                end_x,
                left: line_left,
                hard_break,
                column_break,
                changed: false,
            });
            y += height;
            last_height = height;
            // A first line of only a break leaves the list label (and the
            // indent that goes with it) for the line after the break.
            let break_only = self.out.lines.len() == 1 && hard_break && end_off - start_off == 1;
            if break_only && self.out.label.is_some() {
                self.out.label_line = 1;
            } else {
                first_line = false;
            }
            i = end;
            // A paragraph that ends with a line or page break has one more,
            // empty line after it, where the text goes on and the caret sits.
            // After a page break that line starts the next page, so a break at
            // the very end of a document still shows a page after it.
            if i >= self.items.len() && !goes_on {
                break;
            }
        }
        y
    }
}

/// Lay out `para`, knowing which neighbors share its border box.
pub fn layout_paragraph_joined(
    para: &Paragraph,
    font_name: &dyn Fn(u16) -> String,
    fonts: &mut Fonts,
    opts: &LayoutOptions,
    joins: Joins,
) -> ParaLayout {
    let pap = &para.pap;
    let pt = |t: i32| t as f32 / 20.0;
    let b = &pap.borders;
    let boxed = !b.is_none() || pap.shading_color.is_some();
    let (above, below) = border_room(pap, joins, boxed);
    let (before, after) = paragraph_spacing(pap, joins);
    let mut out = ParaLayout {
        before: pt(before) + above,
        space_before: pt(before),
        card_text: if para.text.starts_with(chars::ANNOTATION)
            && opts
                .annotation_labels
                .get(&para.chp_of_char(0).object)
                .is_some_and(|label| label.contains('\t'))
        {
            COMMENT_CAPTION_TEXT * opts.comment_scale
        } else {
            0.0
        },
        ..Default::default()
    };
    let items = measure(
        para,
        font_name,
        fonts,
        opts,
        &mut out.styles,
        &mut out.fields,
    );

    // Metrics of the mark, so empty lines get a height.
    let mark_style = style_for(&mut out.styles, para.mark_chp);
    let mark_face = fonts.resolve(
        &font_name(para.mark_chp.font),
        para.mark_chp.bold,
        para.mark_chp.italic,
    );
    let mark_size = out.styles[mark_style as usize].size;
    let mark_vm = fonts.vmetrics(mark_face, mark_size);

    let left = pt(pap.left);
    let right_edge = opts.width - pt(pap.right);
    let tabs: Vec<TabStop> = pap.tabs.clone();
    let stops = TabStops {
        stops: &tabs,
        default: opts.default_tab,
        left,
    };
    let first_start = opts.label.as_ref().map(|label| {
        let (placed, start) = place_label(label, pap, stops, font_name, fonts, &mut out);
        out.label = Some(placed);
        start
    });

    let mut glyphs: Vec<Glyph> = Vec::with_capacity(items.len());
    let y = LineLayout {
        para,
        pap,
        items: &items,
        opts,
        stops,
        mark_vm,
        out: &mut out,
    }
    .place_lines(&mut glyphs, left, right_edge, first_start);
    out.glyphs = glyphs;
    out.height = y + pt(after) + below;
    if boxed {
        out.border = Some(border_box(pap, joins, left, right_edge, out.height));
    }
    out.bars = tabs
        .iter()
        .filter(|t| t.align == TabAlign::Bar)
        .map(|t| pt(t.pos))
        .collect();
    if opts.show_changes {
        mark_changed_lines(&mut out, para);
    }
    add_rules(&mut out, &tabs);
    out
}

/// Room above and below the text for the border lines and their distance
/// from it. A side shared with the paragraph above or below has the line
/// between them on top and nothing at the bottom.
fn border_room(pap: &ParaProps, joins: Joins, boxed: bool) -> (f32, f32) {
    if !boxed {
        return (0.0, 0.0);
    }
    let b = &pap.borders;
    let edge = |l: &BorderLine| l.points() + l.space as f32 / 20.0;
    let above = if joins.above {
        edge(&b.between)
    } else {
        edge(&b.top)
    };
    let below = if joins.below { 0.0 } else { edge(&b.bottom) };
    (above, below)
}

/// Places a list's number or bullet. It sits where the first line would
/// start (at, centered on or ending there, as its level says), and the
/// first line's text starts after it: at the next tab stop, which a
/// hanging indent's left edge counts as, after a space, or straight after
/// it (17.9.7, 17.9.28). Gives the label and where that text starts.
fn place_label(
    label: &quill_core::numbering::ListLabel,
    pap: &ParaProps,
    stops: TabStops,
    font_name: &dyn Fn(u16) -> String,
    fonts: &mut Fonts,
    out: &mut ParaLayout,
) -> (LabelLayout, f32) {
    let pt = |t: i32| t as f32 / 20.0;
    let chp = label.chp;
    let style = style_for(&mut out.styles, chp);
    let size = out.styles[style as usize].size;
    let face = fonts.resolve(&font_name(chp.font), chp.bold, chp.italic);
    let mut glyphs = Vec::new();
    let mut width = 0.0;
    for c in label.text.chars() {
        let (f, g) = fonts.glyph(face, c);
        glyphs.push(FieldGlyph {
            face: f,
            id: g,
            x: width,
        });
        width += fonts.advance(f, g, size);
    }
    let at = stops.left + pt(pap.first);
    let x = match label.align {
        LevelAlign::Start => at,
        LevelAlign::Center => at - width / 2.0,
        LevelAlign::End => at - width,
    };
    let end = x + width;
    let start = match label.suffix {
        LevelSuffix::Tab => label
            .tab
            .map(pt)
            .filter(|&t| t > end + 0.01)
            .unwrap_or_else(|| next_tab(end, stops).0),
        LevelSuffix::Space => {
            let (f, g) = fonts.glyph(face, ' ');
            end + fonts.advance(f, g, size)
        }
        LevelSuffix::Nothing => end,
    };
    (LabelLayout { x, glyphs, style }, start)
}

/// Text flowing round a frame: the line takes the wider side of any frame
/// beside it, and drops below the frame (moving `y` down) when that side
/// is under an inch. Gives the line's indent and right edge.
fn beside_frames(
    wrap: &[Clear],
    indent: f32,
    right_edge: f32,
    y: &mut f32,
    last_height: f32,
) -> (f32, f32) {
    loop {
        let (mut ind, mut edge, mut beside) = (indent, right_edge, None::<f32>);
        for c in wrap {
            if c.top < *y + last_height && c.bottom > *y && c.right > ind && c.left < edge {
                if right_edge - c.right >= c.left - indent {
                    ind = ind.max(c.right);
                } else {
                    edge = edge.min(c.left);
                }
                beside = Some(beside.map_or(c.bottom, |b: f32| b.min(c.bottom)));
            }
        }
        match beside {
            Some(bottom) if edge - ind < 72.0 && bottom > *y => *y = bottom,
            _ => return (ind, edge),
        }
    }
}

/// Places the glyphs of one line's `items` from `indent`, settling its
/// tabs. Gives where the line's text ends.
fn place_glyphs(
    items: &[Item],
    line: std::ops::Range<usize>,
    hyphenated: bool,
    indent: f32,
    (right_edge, width): (f32, f32),
    stops: TabStops,
    glyphs: &mut Vec<Glyph>,
) -> f32 {
    let (line_start, end) = (line.start, line.end);
    let mut x = indent;
    let mut pending: Option<(usize, f32, TabAlign, char)> = None;
    let mut seg_start_x = x;
    let first_glyph = glyphs.len();
    // Decimal tabs line up on the first of their character (a period
    // unless chosen) after them.
    let is_point = |gk: usize, on: char| items[line_start + gk - first_glyph].ch == on;
    for (k, item) in items[line_start..end].iter().enumerate() {
        let mut adv = item.advance;
        if item.kind == Kind::SoftHyphen {
            adv = if hyphenated && line_start + k + 1 == end {
                item.advance
            } else {
                0.0
            };
        }
        let mut kind = item.kind;
        if let Kind::Tab(_) = item.kind {
            if let Some(p) = pending.take() {
                finish_tab(glyphs, p, x, seg_start_x, &is_point);
                x = glyphs.last().map(|g| g.x + g.advance).unwrap_or(x);
            }
            let (stop, align, leader, on) = next_tab(x, stops);
            kind = Kind::Tab(leader);
            let stop = stop.min(right_edge.max(width.min(stop)).max(x));
            adv = (stop - x).max(0.0);
            if align != TabAlign::Left && align != TabAlign::Bar {
                pending = Some((glyphs.len(), stop, align, on));
                adv = 0.0;
            }
            seg_start_x = x + adv;
        }
        glyphs.push(Glyph {
            offset: item.offset,
            x,
            advance: adv,
            id: item.id,
            face: item.face,
            kind,
            style: item.style,
        });
        x += adv;
    }
    if let Some(p) = pending.take() {
        finish_tab(glyphs, p, x, seg_start_x, &is_point);
        x = glyphs.last().map(|g| g.x + g.advance).unwrap_or(x);
    }
    x
}

/// Centers, right-aligns or justifies a line whose text ends at `x`.
/// Gives how far the whole line moved right.
fn align_line(line: &mut [Glyph], x: f32, right_edge: f32, align: Align, last_line: bool) -> f32 {
    // Width without trailing spaces, for alignment.
    let mut content_end = x;
    for g in line.iter().rev() {
        if matches!(
            g.kind,
            Kind::Space | Kind::LineBreak | Kind::PageBreak | Kind::ColumnBreak
        ) {
            content_end = g.x;
        } else {
            break;
        }
    }
    let ends_with_break = line.last().is_some_and(|g| g.kind == Kind::LineBreak);
    // Negative on a justified line whose spaces are squeezed.
    let room = right_edge - content_end;
    let slack = room.max(0.0);
    let has_tab = line.iter().any(|g| matches!(g.kind, Kind::Tab(_)));
    let shift = match align {
        Align::Center if !has_tab => slack / 2.0,
        Align::Right if !has_tab => slack,
        _ => 0.0,
    };
    // The last line is not stretched, but it is squeezed like any other.
    let stretched = !last_line && !ends_with_break;
    if align == Align::Justify && !has_tab && (stretched || room < 0.0) {
        let inner: Vec<usize> = line
            .iter()
            .enumerate()
            .filter(|(_, g)| g.kind == Kind::Space && g.x < content_end)
            .map(|(k, _)| k)
            .collect();
        if !inner.is_empty() {
            let extra = room / inner.len() as f32;
            let mut add = 0.0;
            for (k, g) in line.iter_mut().enumerate() {
                g.x += add;
                if inner.contains(&k) {
                    g.advance += extra;
                    add += extra;
                }
            }
        }
    }
    for g in line.iter_mut() {
        g.x += shift;
    }
    shift
}

/// A line's height, from the tallest thing on it (or the paragraph
/// mark's, when it has nothing that shows) and the line spacing, and
/// where its baseline is from its top.
fn line_height(
    items: &[Item],
    styles: &[GlyphStyle],
    mark: VMetrics,
    spacing: LineSpacing,
) -> (f32, f32) {
    let (mut asc, mut desc, mut gap) = (0.0f32, 0.0f32, 0.0f32);
    // The same, for the text alone: a line multiple scales this and leaves
    // a picture on the line at its own height, as Word does.
    let (mut text_asc, mut text_desc, mut text_gap) = (0.0f32, 0.0f32, 0.0f32);
    let mut has_object = false;
    // A tab counts only on a line with nothing else to measure.
    let only_tabs = items
        .iter()
        .all(|i| matches!(i.kind, Kind::Tab(_) | Kind::Hidden));
    for item in items {
        if item.kind == Kind::Hidden || (matches!(item.kind, Kind::Tab(_)) && !only_tabs) {
            continue;
        }
        let raise = styles[item.style as usize].raise;
        let (a, d) = (item.ascent + raise.max(0.0), item.descent - raise.min(0.0));
        asc = asc.max(a);
        desc = desc.max(d);
        gap = gap.max(item.gap);
        has_object |= item.kind == Kind::Object;
        if item.kind != Kind::Object {
            text_asc = text_asc.max(a);
            text_desc = text_desc.max(d);
            text_gap = text_gap.max(item.gap);
        }
    }
    let has_text = text_asc + text_desc + text_gap > 0.0;
    let mark_line = mark.ascent + mark.descent + mark.line_gap;
    if has_object && has_text {
        // Text beside a picture, as Word measures it: the picture or the
        // text with its line gap above it, whichever is taller, and the
        // text's descent below.
        asc = asc.max(text_asc + text_gap);
        gap = 0.0;
    } else if has_object {
        // Only pictures: nothing goes below them but a caption, as in
        // Word, and the line is never shorter than the font's.
        if asc + desc < mark_line {
            asc = mark_line - desc;
        }
        gap = 0.0;
    } else if asc == 0.0 && desc == 0.0 {
        asc = mark.ascent;
        desc = mark.descent;
        gap = mark.line_gap;
    }
    let natural = asc + desc + gap;
    let height = match spacing {
        LineSpacing::Auto => natural,
        LineSpacing::AtLeast(t) => natural.max(t as f32 / 20.0),
        LineSpacing::Exactly(t) => t as f32 / 20.0,
        LineSpacing::Multiple(m) => {
            let k = m as f32 / 240.0;
            if has_text {
                natural + (text_asc + text_desc + text_gap) * (k - 1.0)
            } else if has_object {
                // Only pictures: they keep their height and the font's
                // line is what grows, as in Word.
                natural + mark_line * (k - 1.0)
            } else {
                // Nothing shows: the paragraph mark's line.
                natural * k
            }
        }
    };
    // Extra height from spacing rules goes above the text, as on the Mac.
    let baseline = (height - desc - gap).max(asc.min(height));
    (height, baseline)
}

/// Where a placed line's glyphs start and its text ends (`empty` for a
/// line with no glyphs, or only a break), whether it ends in a page or
/// column break, and whether that break is a column break.
fn line_extent(line: &[Glyph], empty: f32) -> (f32, f32, bool, bool) {
    let left = line.first().map_or(empty, |g| g.x);
    let end_x = line
        .iter()
        .rev()
        .find(|g| {
            !matches!(
                g.kind,
                Kind::LineBreak | Kind::PageBreak | Kind::ColumnBreak
            )
        })
        .map_or(empty, |g| g.x + g.advance);
    let column = line.last().is_some_and(|g| g.kind == Kind::ColumnBreak);
    let hard_break = column || line.last().is_some_and(|g| g.kind == Kind::PageBreak);
    (left, end_x, hard_break, column)
}

/// The box a bordered or shaded paragraph `height` tall draws.
fn border_box(pap: &ParaProps, joins: Joins, left: f32, right_edge: f32, height: f32) -> BorderBox {
    let pt = |t: i32| t as f32 / 20.0;
    let b = &pap.borders;
    let top_line = if joins.above { b.between } else { b.top };
    let bottom_line = if joins.below {
        BorderLine::default()
    } else {
        b.bottom
    };
    BorderBox {
        left: left.min(left + pt(pap.first)) - pt(b.left.space),
        right: right_edge + pt(b.right.space),
        top: top_line.points(),
        bottom: height - bottom_line.points(),
        top_line: top_line.style,
        bottom_line: bottom_line.style,
        left_line: b.left.style,
        right_line: b.right.style,
        colors: [top_line.color, b.bottom.color, b.left.color, b.right.color],
        widths: [
            top_line.points(),
            bottom_line.points(),
            b.left.points(),
            b.right.points(),
        ],
        shading_color: pap.shading_color,
        shadow: b.shadow,
    }
}

/// How a run looks with its tracked change shown. Inserted text and text
/// whose format changed keep their own look; the drawing shades them in
/// their author's color (`change_shade`), so they are not mistaken for
/// links. Deleted text is struck through in its author's color. With
/// changes hidden the run loses its change, so nothing is shaded.
pub fn shown(chp: CharProps, show_changes: bool) -> CharProps {
    let mut c = chp;
    if !show_changes {
        c.rev = 0;
        return c;
    }
    let Some(r) = quill_core::revision::get(chp.rev) else {
        return chp;
    };
    if let Some(by) = &r.deleted {
        c.color = quill_core::revision::author_color(&by.author);
        c.strike = true;
    }
    c
}

/// The background behind text with tracked change `rev`: its author's
/// color mixed into white, lighter for a change of format only, and
/// stronger for the change selected in Review (`strong`).
pub fn change_shade(rev: u32, strong: bool) -> Option<u32> {
    let r = quill_core::revision::get(rev)?;
    let boost = if strong { 0.14 } else { 0.0 };
    let (by, strength) = match (&r.inserted, &r.deleted, &r.formatted) {
        (_, Some(by), _) | (Some(by), None, _) => (by, 0.18 + boost),
        (None, None, Some((by, _))) => (by, 0.10 + boost),
        (None, None, None) => return None,
    };
    let color = quill_core::revision::author_color(&by.author).0;
    let mix = |shift: u32| {
        let channel = ((color >> shift) & 0xFF) as f32;
        ((255.0 - (255.0 - channel) * strength).round() as u32) << shift
    };
    Some(mix(16) | mix(8) | mix(0))
}

/// Mark the lines that hold a tracked change, the paragraph mark's
/// included (it belongs to the last line).
fn mark_changed_lines(out: &mut ParaLayout, para: &Paragraph) {
    let n = out.lines.len();
    for (li, line) in out.lines.iter_mut().enumerate() {
        line.changed = (li + 1 == n && para.mark_chp.rev != 0)
            || out.glyphs[line.first..line.last]
                .iter()
                .any(|g| out.styles[g.style as usize].chp.rev != 0);
    }
}

/// Find where the line starting at item `i` ends. Returns the index after
/// the last item on the line and whether it ends at an optional hyphen.
/// `right` is the right indent's edge and the column's; text may run past
/// the indent as far as a right, center or decimal tab set beyond it, as
/// a table of contents' page numbers do. A `justify` line may take one
/// more word by squeezing its spaces (see [`squeezed_end`]).
fn break_line(
    items: &[Item],
    i: usize,
    indent: f32,
    (right, column): (f32, f32),
    stops: TabStops,
    justify: bool,
) -> (usize, bool) {
    let mut x = indent;
    // Items before this one are on the line however far they run, and a
    // line with a tab is never squeezed.
    let mut squeezed = 0;
    let mut tabbed = false;
    let mut last_break: Option<(usize, bool)> = None;
    // A right, center or decimal tab waiting for its text: the stop, its
    // alignment, where the text started and how wide it is so far.
    let mut pending: Option<(f32, TabAlign, f32, f32)> = None;
    // Where the line ends with a pending tab's text placed.
    let end_of = |p: (f32, TabAlign, f32, f32)| {
        let (stop, align, sx, w) = p;
        match align {
            TabAlign::Center => (sx + w).max(stop + w / 2.0),
            _ => (sx + w).max(stop),
        }
    };
    let mut k = i;
    while k < items.len() {
        let item = &items[k];
        if item.break_after {
            return (k + 1, false);
        }
        match item.kind {
            // A page break stands on a line of its own: the text before it
            // ends its line, and the text after starts the next one.
            Kind::PageBreak | Kind::ColumnBreak if k > i => return (k, false),
            Kind::LineBreak | Kind::PageBreak | Kind::ColumnBreak => return (k + 1, false),
            Kind::Space => {
                // Spaces never push a line over; they hang in the margin.
                match &mut pending {
                    Some(p) => p.3 += item.advance,
                    None => x += item.advance,
                }
                last_break = Some((k + 1, false));
                k += 1;
                continue;
            }
            Kind::Tab(_) => {
                tabbed = true;
                if let Some(p) = pending.take() {
                    x = end_of(p);
                }
                let (stop, align, ..) = next_tab(x, stops);
                match align {
                    TabAlign::Right | TabAlign::Center | TabAlign::Decimal => {
                        pending = Some((stop, align, x, 0.0));
                    }
                    _ => x = stop.max(x),
                }
                last_break = Some((k + 1, false));
                k += 1;
                continue;
            }
            _ => {}
        }
        let adv = if item.kind == Kind::SoftHyphen {
            0.0
        } else {
            item.advance
        };
        let extent = match pending {
            Some((stop, align, sx, w)) => end_of((stop, align, sx, w + adv)),
            None => x + adv,
        };
        let limit = match pending {
            Some((stop, _, _, _)) if stop > right => stop.min(column),
            _ => right,
        };
        if extent > limit + 0.01 && k > i && k >= squeezed {
            if let Some(b) = last_break {
                let fits = (justify && !tabbed)
                    .then(|| squeezed_end(items, i..k, b, right - indent))
                    .flatten();
                if let Some(end) = fits {
                    squeezed = end;
                    continue;
                }
                return b;
            }
            return (k, false); // one long word: break inside it
        }
        match &mut pending {
            Some(p) => p.3 += adv,
            None => x += adv,
        }
        if item.kind == Kind::SoftHyphen && extent + item.advance <= right {
            last_break = Some((k + 1, true));
        } else if matches!(
            item.ch,
            '-' | '\u{2014}' | '\u{2013}' | chars::OPTIONAL_HYPHEN
        ) {
            last_break = Some((k + 1, false));
        }
        k += 1;
    }
    (items.len(), false)
}

/// The most a justified line's spaces are squeezed, as a share of their
/// own width.
const SQUEEZE_LIMIT: f32 = 0.25;

/// Whether a justified line of `width` takes the whole word that runs past
/// its end, by squeezing its spaces: gives where the word ends. `line` runs
/// from the line's first item to the first that does not fit, and `wrap` is
/// where the line would end without the word, as [`break_line`] gives it.
/// The spaces give up at most [`SQUEEZE_LIMIT`], and only when each loses
/// less than half of what each would gain by wrapping the word instead.
fn squeezed_end(
    items: &[Item],
    line: std::ops::Range<usize>,
    wrap: (usize, bool),
    width: f32,
) -> Option<usize> {
    // The word ends at the next place the line could break.
    let mut end = line.end;
    while let Some(item) = items.get(end) {
        match item.kind {
            Kind::Space | Kind::Tab(_) | Kind::LineBreak | Kind::PageBreak | Kind::ColumnBreak => {
                break;
            }
            _ => end += 1,
        }
        if item.break_after
            || item.kind == Kind::SoftHyphen
            || matches!(item.ch, '-' | '\u{2014}' | '\u{2013}')
        {
            break;
        }
    }
    let with_word = SpacedWidth::of(&items[line.start..end], true);
    let without = SpacedWidth::of(&items[line.start..wrap.0], wrap.1);
    let over = with_word.width - width;
    if over > with_word.space_width * SQUEEZE_LIMIT {
        return None;
    }
    // With no space to stretch, wrapping the word is worse than any squeeze.
    let squeeze = over / with_word.spaces as f32;
    let stretch = (width - without.width) / without.spaces as f32;
    (without.spaces == 0 || squeeze * 2.0 < stretch).then_some(end)
}

/// How wide a line of text is up to its last character that is not a space,
/// and the spaces before that, which justifying can change.
struct SpacedWidth {
    width: f32,
    spaces: usize,
    space_width: f32,
}

impl SpacedWidth {
    /// Measures `items`, which hold no tabs. An optional hyphen has width
    /// only at the end of the line, and there only if `hyphenated`.
    fn of(items: &[Item], hyphenated: bool) -> SpacedWidth {
        let mut out = SpacedWidth {
            width: 0.0,
            spaces: 0,
            space_width: 0.0,
        };
        let (mut x, mut spaces, mut space_width) = (0.0, 0, 0.0);
        for (k, item) in items.iter().enumerate() {
            let hidden_hyphen =
                item.kind == Kind::SoftHyphen && !(hyphenated && k + 1 == items.len());
            if !hidden_hyphen {
                x += item.advance;
            }
            if item.kind == Kind::Space {
                spaces += 1;
                space_width += item.advance;
            } else {
                out = SpacedWidth {
                    width: x,
                    spaces,
                    space_width,
                };
            }
        }
        out
    }
}

/// A paragraph's tab stops: its own `stops`, then default stops every
/// `default` points, with its left indent `left` also acting as a stop.
#[derive(Clone, Copy)]
struct TabStops<'a> {
    stops: &'a [TabStop],
    default: f32,
    left: f32,
}

/// Next tab stop after `x`: a custom stop if one is further right, else the
/// next default stop. A hanging indent's left indent also acts as a stop.
fn next_tab(
    x: f32,
    TabStops {
        stops: tabs,
        default: default_tab,
        left,
    }: TabStops,
) -> (f32, TabAlign, Leader, char) {
    let eps = 0.01;
    let custom = tabs
        .iter()
        .enumerate()
        .find(|(_, t)| t.pos as f32 / 20.0 > x + eps);
    let mut best = custom.map(|(i, t)| (t.pos as f32 / 20.0, t.align, Leader::of(t, i), t.on));
    if left > x + eps && best.is_none_or(|b| left < b.0) {
        best = Some((left, TabAlign::Left, Leader::None, TabStop::POINT));
    }
    if let Some(b) = best {
        return b;
    }
    // Default stops continue past the last custom stop.
    let after = tabs
        .last()
        .map(|t| t.pos as f32 / 20.0)
        .unwrap_or(0.0)
        .max(x);
    let step = default_tab.max(1.0);
    let n = (after / step).floor() + 1.0;
    let mut stop = n * step;
    if stop <= x + eps {
        stop += step;
    }
    (stop, TabAlign::Left, Leader::None, TabStop::POINT)
}

/// Settle a right, center or decimal tab once the text after it is known.
fn finish_tab(
    glyphs: &mut [Glyph],
    (tab, stop, align, on): (usize, f32, TabAlign, char),
    x: f32,
    seg_start: f32,
    is_point: &dyn Fn(usize, char) -> bool,
) {
    let seg: Vec<usize> = (tab + 1..glyphs.len()).collect();
    let width = x - seg_start;
    let anchor = match align {
        TabAlign::Right => width,
        TabAlign::Center => width / 2.0,
        TabAlign::Decimal => seg
            .iter()
            .find(|&&k| glyphs[k].kind == Kind::Text && is_point(k, on))
            .map(|&k| glyphs[k].x - seg_start)
            .unwrap_or(width),
        _ => 0.0,
    };
    let tab_x = glyphs[tab].x;
    let adv = (stop - anchor - tab_x).max(0.0);
    glyphs[tab].advance = adv;
    let shift = tab_x + adv - seg_start;
    for k in seg {
        glyphs[k].x += shift;
    }
}

/// The look for `chp`: its index in `styles`, adding it if it is new. A
/// paragraph has fewer looks than runs, and far fewer runs than a `u32`
/// counts (`quill_core::limits::MAX_RUNS`).
fn style_for(styles: &mut Vec<GlyphStyle>, chp: CharProps) -> u32 {
    // Settings only Word uses change nothing here.
    let chp = CharProps { word: 0, ..chp };
    if let Some(i) = styles.iter().position(|s| s.chp == chp) {
        return i as u32;
    }
    styles.push(GlyphStyle {
        size: chp.size as f32 / 2.0,
        raise: chp.position as f32 / 20.0,
        chp,
    });
    (styles.len() - 1) as u32
}

fn measure(
    para: &Paragraph,
    font_name: &dyn Fn(u16) -> String,
    fonts: &mut Fonts,
    opts: &LayoutOptions,
    styles: &mut Vec<GlyphStyle>,
    fields: &mut Vec<(u32, Vec<FieldGlyph>)>,
) -> Vec<Item> {
    let mut items = Vec::with_capacity(para.text.len());
    for (start, end, chp) in para.run_bounds() {
        let deleted = quill_core::revision::is_deleted(chp.rev);
        let shown_chp = shown(*chp, opts.show_changes);
        let face = fonts.resolve(&font_name(shown_chp.font), shown_chp.bold, shown_chp.italic);
        let mut shown = fonts.script_sizes(face).shown_by(shown_chp);
        // Text about an annotation that is gone, or not shown, isn't shaded.
        let shaded = opts.show_comments && opts.annotation_labels.contains_key(&shown.comment);
        if !shaded {
            shown.comment = 0;
        }
        let chp = &shown;
        let style = style_for(styles, *chp);
        let size = chp.size as f32 / 2.0;
        let vm = fonts.vmetrics(face, size);
        let spacing = chp.spacing as f32 / 20.0;
        let hidden = (chp.hidden && !opts.show_hidden) || (!opts.show_changes && deleted);
        let mut prev: Option<(FaceKey, GlyphId)> = None;
        // Emoji the color font draws as one picture. The first character
        // of each takes the picture and its width, the rest take no room.
        let sequences = if hidden {
            Vec::new()
        } else {
            fonts.emoji_sequences(&para.text[start..end])
        };
        let mut next_sequence = sequences.iter().peekable();
        let mut current: Option<EmojiSequence> = None;
        for (i, c) in para.text[start..end].char_indices() {
            let offset = (start + i) as u32;
            if current.is_some_and(|s| i >= s.end) {
                current = None;
            }
            let starts = next_sequence.next_if(|s| s.start == i).copied();
            if starts.is_some() {
                current = starts;
            }
            let inside = current.filter(|_| starts.is_none());
            let no_mark = c == chars::ANNOTATION && !opts.show_comments;
            let mut kind = kind_of(c, hidden || no_mark);
            let (mut shown, glyph_size) = drawn_char(c, kind, chp, size);
            // With marks shown, an optional hyphen is Word's "¬" with
            // room of its own, as Word shows it; a line can still end
            // after it.
            if kind == Kind::SoftHyphen && opts.show_marks {
                (kind, shown) = (Kind::Text, '\u{00AC}');
            }
            let (gface, id) = match current {
                Some(s) => (s.face, s.glyph),
                None => fonts.glyph(face, shown),
            };
            let mut advance = match kind {
                Kind::Hidden | Kind::LineBreak | Kind::PageBreak | Kind::ColumnBreak => 0.0,
                Kind::Tab(_) => 0.0,
                _ if inside.is_some() => 0.0,
                _ => fonts.advance(gface, id, glyph_size) + spacing,
            };
            if let Some((pf, pid)) = prev
                && pf == gface
                && kind == Kind::Text
                && current.is_none()
                && let Some(last) = items.last_mut()
            {
                let last: &mut Item = last;
                last.advance += fonts.kern(gface, pid, id, glyph_size);
            }
            prev = (kind == Kind::Text && current.is_none()).then_some((gface, id));
            let mut ascent = vm.ascent;
            let mut descent = vm.descent;
            if kind == Kind::Object {
                // A picture sits on the baseline and the line grows to hold
                // it, and its caption under it: the picture's own height
                // and caption, as `line_height` weighs them against the
                // text. Unknown objects get a small box.
                let (w, h, below) = (chp.object as usize)
                    .checked_sub(1)
                    .and_then(|i| opts.objects.get(i).copied())
                    .unwrap_or((size, size, 0.0));
                advance = w;
                ascent = h;
                descent = below;
            }
            let mut break_after = false;
            if kind == Kind::Field {
                let look = FieldLook {
                    face,
                    glyph_size,
                    spacing,
                };
                let field = field_item(c, chp.object, look, opts, fonts, offset, fields);
                break_after = field.break_after;
                advance = field.advance;
                if let Some(floor) = field.ascent_floor {
                    ascent = ascent.max(floor);
                }
            }
            items.push(Item {
                offset,
                id,
                face: gface,
                advance,
                kind,
                style,
                ascent,
                descent,
                gap: vm.line_gap,
                ch: c,
                break_after,
            });
        }
    }
    // The space after a comment's heading (or after nothing, when it has no
    // heading) starts the comment's text: it takes no room there.
    for k in 1..items.len() {
        if (items[k - 1].break_after || items[k - 1].advance == 0.0)
            && items[k - 1].ch == chars::ANNOTATION
            && items[k - 1].kind == Kind::Field
            && items[k].kind == Kind::Space
        {
            items[k].advance = 0.0;
        }
    }
    items
}

/// What kind of item `c` is, in text that is `hidden` or not.
fn kind_of(c: char, hidden: bool) -> Kind {
    if hidden {
        return Kind::Hidden;
    }
    match c {
        ' ' => Kind::Space,
        chars::TAB => Kind::Tab(Leader::None),
        chars::LINE_BREAK => Kind::LineBreak,
        chars::PAGE_BREAK => Kind::PageBreak,
        chars::COLUMN_BREAK => Kind::ColumnBreak,
        chars::OPTIONAL_HYPHEN => Kind::SoftHyphen,
        chars::OBJECT => Kind::Object,
        chars::FIELD_PAGE
        | chars::FIELD_PAGES
        | chars::FIELD_DATE
        | chars::FIELD_TIME
        | chars::FOOTNOTE
        | chars::CITATION
        | chars::ANNOTATION => Kind::Field,
        _ => Kind::Text,
    }
}

/// The character that is drawn for `c` of `kind`, and its size: caps
/// styles change the letter, small caps also shrink it, and breaks and tabs
/// are drawn as a space.
fn drawn_char(c: char, kind: Kind, chp: &CharProps, size: f32) -> (char, f32) {
    let (shown, glyph_size) = if chp.all_caps || (chp.small_caps && c.is_lowercase()) {
        let up = c.to_uppercase().next().unwrap_or(c);
        let sz = if chp.small_caps && !chp.all_caps && c.is_lowercase() {
            size * 0.8
        } else {
            size
        };
        (up, sz)
    } else {
        (c, size)
    };
    let shown = match kind {
        Kind::SoftHyphen => '-',
        Kind::Tab(_) | Kind::LineBreak | Kind::PageBreak | Kind::ColumnBreak => ' ',
        _ if c == chars::NONBREAKING_SPACE => ' ',
        _ if c == chars::NONBREAKING_HYPHEN => '-',
        _ => shown,
    };
    (shown, glyph_size)
}

/// How a field's glyphs are drawn: the face, size and letter spacing of the
/// text it is in.
#[derive(Clone, Copy)]
struct FieldLook {
    face: FaceKey,
    glyph_size: f32,
    spacing: f32,
}

/// A field laid out as one item.
struct FieldItem {
    advance: f32,
    /// A line breaks after it: the heading line of a comment.
    break_after: bool,
    /// The item needs at least this much height above the baseline.
    ascent_floor: Option<f32>,
}

/// The glyphs of the value of field `c` (a page number, date, time, note
/// mark, citation or annotation mark) in text of object `object`, added to
/// `fields` under the text offset.
fn field_item(
    c: char,
    object: u32,
    look: FieldLook,
    opts: &LayoutOptions,
    fonts: &mut Fonts,
    offset: u32,
    fields: &mut Vec<(u32, Vec<FieldGlyph>)>,
) -> FieldItem {
    let FieldLook {
        face,
        glyph_size,
        spacing,
    } = look;
    let mut break_after = false;
    let value = match c {
        chars::FIELD_PAGE => {
            let number = opts
                .field_pages
                .binary_search_by_key(&offset, |f| f.0)
                .map_or(opts.page_number, |k| opts.field_pages[k].1);
            opts.page_format.text(number)
        }
        chars::FIELD_PAGES => opts.page_count.to_string(),
        chars::FIELD_DATE => opts.date.clone(),
        chars::FOOTNOTE => opts
            .note_labels
            .get(&object)
            .cloned()
            .unwrap_or_else(|| "?".into()),
        chars::ANNOTATION => opts
            .annotation_labels
            .get(&object)
            .cloned()
            .unwrap_or_default(),
        chars::CITATION => opts
            .citation_labels
            .get(&object)
            .cloned()
            .unwrap_or_else(|| "(?)".into()),
        _ => opts.time.clone(),
    };
    // An annotation mark is the original's balloon with the initials
    // inside, in a small size. In the comments pane (a tab in
    // its label) the mark is only the line saying who wrote the
    // comment and when: the pane draws the icon itself, outside
    // the text, so it can never be selected or copied.
    let balloon = c == chars::ANNOTATION;
    let card = balloon && value.contains('\t');
    let size = if card {
        COMMENT_CAPTION_TEXT * opts.comment_scale
    } else if balloon {
        ANNOTATION_TEXT
    } else {
        glyph_size
    };
    let mut x = if balloon && !card { 7.0 } else { 0.0 };
    let mut glyphs = Vec::new();
    // In the annotations pane the initials are followed, after
    // a tab, by who wrote it and when, beside the balloon.
    let (inside, caption) = match value.split_once('\t') {
        Some((i, c)) if balloon => (i, c),
        _ => (value.as_str(), ""),
    };
    for vc in inside.chars() {
        let (f, g) = fonts.glyph(face, vc);
        glyphs.push(FieldGlyph { face: f, id: g, x });
        x += fonts.advance(f, g, size) + if balloon { 0.0 } else { spacing };
    }
    // The balloon widens to hold the initials and the number.
    let mut end = if balloon && !card {
        ANNOTATION_WIDTH.max(x + 5.0)
    } else {
        ANNOTATION_WIDTH
    };
    if card {
        end = 0.0;
    }
    if card || !caption.is_empty() {
        // A comment with nobody's name or date has no heading
        // line: its text starts at the top.
        break_after = !caption.is_empty() || !card;
        x = if card { 0.0 } else { end + 3.0 };
        let (ef, eg) = fonts.glyph(face, '…');
        let ellipsis_width = fonts.advance(ef, eg, size);
        for vc in caption.chars() {
            let (f, g) = fonts.glyph(face, vc);
            let advance = fonts.advance(f, g, size);
            if x + advance + ellipsis_width > opts.width {
                glyphs.push(FieldGlyph {
                    face: ef,
                    id: eg,
                    x,
                });
                x += ellipsis_width;
                break;
            }
            glyphs.push(FieldGlyph { face: f, id: g, x });
            x += advance;
        }
        end = if card && caption.is_empty() {
            0.0
        } else {
            x + 6.0
        };
    }
    fields.push((offset, glyphs));
    FieldItem {
        advance: if balloon { end } else { x },
        break_after,
        ascent_floor: (balloon && !card).then_some(20.0),
    }
}

/// Underlines, strike-throughs and tab leaders for every line.
fn add_rules(out: &mut ParaLayout, tabs: &[TabStop]) {
    let mut rules = Vec::new();
    for (li, line) in out.lines.iter().enumerate() {
        let glyphs = &out.glyphs[line.first..line.last];
        // Trailing spaces are not underlined.
        let mut visible_end = glyphs.len();
        while visible_end > 0
            && matches!(
                glyphs[visible_end - 1].kind,
                Kind::Space | Kind::LineBreak | Kind::PageBreak | Kind::ColumnBreak
            )
        {
            visible_end -= 1;
        }
        let mut k = 0;
        while k < visible_end {
            let g = glyphs[k];
            let st = out.styles[g.style as usize];
            let chp = st.chp;
            let color = chp.color.0;
            let underline_here = match chp.underline {
                Underline::None => None,
                Underline::Word if g.kind == Kind::Space || matches!(g.kind, Kind::Tab(_)) => None,
                u => Some(u),
            };
            if g.kind == Kind::Hidden {
                k += 1;
                continue;
            }
            let below = (st.size / 9.0).max(1.0) - st.raise;
            if let Some(u) = underline_here {
                let kind = match u {
                    Underline::Double => RuleKind::Double,
                    Underline::Dotted => RuleKind::Dotted,
                    _ => RuleKind::Solid,
                };
                push_rule(
                    &mut rules,
                    li as u32,
                    g.x,
                    g.x + g.advance,
                    below,
                    kind,
                    color,
                );
            }
            if chp.strike && !matches!(g.kind, Kind::Tab(_)) {
                let dy = -(st.size * 0.3) - st.raise;
                push_rule(
                    &mut rules,
                    li as u32,
                    g.x,
                    g.x + g.advance,
                    dy,
                    RuleKind::Solid,
                    color,
                );
            }
            if let Kind::Tab(leader) = g.kind
                && g.advance > 0.0
            {
                let stop = g.x + g.advance;
                let kind = match leader {
                    Leader::None => None,
                    Leader::Dots => Some((RuleKind::Leader('.'), 0.0)),
                    Leader::Dashes => Some((RuleKind::Leader('-'), 0.0)),
                    Leader::Underline => Some((RuleKind::Solid, below)),
                    Leader::Stop(i) => match tabs.get(i as usize).map(|t| t.leader) {
                        Some(TabLeader::Char(c)) => Some((RuleKind::Leader(c), 0.0)),
                        _ => None,
                    },
                };
                if let Some((kind, dy)) = kind {
                    rules.push(Rule {
                        line: li as u32,
                        x0: g.x,
                        x1: stop,
                        dy,
                        kind,
                        color,
                        face: g.face,
                        size: st.size,
                    });
                }
            }
            k += 1;
        }
    }
    out.rules = rules;
}

/// Add a rule, extending the previous one when it continues it.
fn push_rule(
    rules: &mut Vec<Rule>,
    line: u32,
    x0: f32,
    x1: f32,
    dy: f32,
    kind: RuleKind,
    color: u32,
) {
    if let Some(r) = rules.last_mut()
        && r.line == line
        && r.kind == kind
        && r.color == color
        && (r.dy - dy).abs() < 0.01
        && (r.x1 - x0).abs() < 0.5
    {
        r.x1 = x1;
        return;
    }
    rules.push(Rule {
        line,
        x0,
        x1,
        dy,
        kind,
        color,
        face: FaceKey::default(),
        size: 0.0,
    });
}

impl ParaLayout {
    /// The first line that ends in a manual page break, when text follows.
    fn break_line(&self) -> Option<usize> {
        let k = self
            .lines
            .iter()
            .position(|l| l.hard_break && !l.column_break)?;
        (k + 1 < self.lines.len()).then_some(k)
    }

    /// Where the page that this paragraph breaks ends, from its top, before
    /// any room added after the break.
    pub fn break_bottom(&self) -> Option<f32> {
        let line = &self.lines[self.break_line()?];
        Some(line.top + line.height)
    }

    /// Leave `pad` points between the page break and the text after it.
    pub fn set_break_pad(&mut self, pad: f32) {
        let Some(k) = self.break_line() else {
            return;
        };
        let delta = pad - self.break_pad;
        self.lines[k + 1..].iter_mut().for_each(|l| l.top += delta);
        self.height += delta;
        self.break_pad = pad;
    }

    /// Drop the glyphs, keeping what pagination needs.
    pub fn strip(&mut self) {
        self.glyphs = Vec::new();
        self.stripped = true;
    }

    /// The glyphs of `line`: none if they were stripped, never a panic.
    /// The glyphs of the value of the field at byte `offset`.
    pub fn field_glyphs(&self, offset: u32) -> &[FieldGlyph] {
        self.fields
            .binary_search_by_key(&offset, |f| f.0)
            .map_or(&[], |k| &self.fields[k].1)
    }

    pub fn line_glyphs(&self, line: &Line) -> &[Glyph] {
        self.glyphs.get(line.first..line.last).unwrap_or(&[])
    }

    /// Line containing byte `offset`. At a wrap point the offset belongs to
    /// the next line unless `upstream` asks for the end of the previous one.
    pub fn line_of(&self, offset: usize, upstream: bool) -> usize {
        for (i, line) in self.lines.iter().enumerate() {
            let last = i + 1 == self.lines.len();
            if offset < line.end || last {
                return i;
            }
            if offset == line.end && upstream {
                return i;
            }
        }
        0
    }

    /// Caret x position and line for byte `offset`.
    pub fn caret(&self, offset: usize, upstream: bool) -> (usize, f32) {
        let li = self.line_of(offset, upstream);
        let line = &self.lines[li];
        for g in self.line_glyphs(line) {
            if g.offset as usize == offset {
                return (li, g.x);
            }
        }
        (li, line.end_x)
    }

    /// Byte offset nearest to `x` on line `li`, and whether the caret should
    /// show at the end of that line rather than the start of the next.
    pub fn hit(&self, li: usize, x: f32) -> (usize, bool) {
        let line = &self.lines[li];
        for g in self.line_glyphs(line) {
            if matches!(
                g.kind,
                Kind::LineBreak | Kind::PageBreak | Kind::ColumnBreak
            ) {
                return (g.offset as usize, false);
            }
            // The characters after the first of an emoji sequence, or of an
            // accented letter, take no room: a click is never between them.
            if g.kind == Kind::Text && g.advance == 0.0 {
                continue;
            }
            if x < g.x + g.advance / 2.0 {
                return (g.offset as usize, false);
            }
        }
        let last_line = li + 1 == self.lines.len();
        (line.end, !last_line)
    }

    /// Line index at height `y` (from the paragraph top), clamped.
    pub fn line_at_y(&self, y: f32) -> usize {
        for (i, line) in self.lines.iter().enumerate() {
            if y < line.top + line.height {
                return i;
            }
        }
        self.lines.len().saturating_sub(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: Kind, ascent: f32, descent: f32) -> Item {
        Item {
            offset: 0,
            id: Default::default(),
            face: Default::default(),
            advance: 0.0,
            kind,
            style: 0,
            ascent,
            descent,
            gap: 0.0,
            ch: 'x',
            break_after: false,
        }
    }

    #[test]
    fn a_paragraph_border_takes_its_own_width() {
        use quill_core::props::BorderLine;
        let line = |width| {
            let mut l = BorderLine {
                style: BorderStyle::Dotted,
                ..Default::default()
            };
            l.set_width(width);
            l
        };
        let mut pap = ParaProps::default();
        pap.borders.top = line(48);
        pap.borders.bottom = line(4);
        pap.borders.left = line(24);
        pap.borders.right = line(8);
        let alone = Joins::default();
        // 6 pt above the text and half a point below, not 1 pt each.
        assert_eq!(border_room(&pap, alone, true), (6.0, 0.5));
        let b = border_box(&pap, alone, 0.0, 100.0, 30.0);
        assert_eq!(b.widths, [6.0, 0.5, 3.0, 1.0]);
        assert_eq!((b.top, b.bottom), (6.0, 29.5));
    }

    #[test]
    fn a_line_multiple_scales_the_text_and_not_a_picture() {
        let styles = [GlyphStyle {
            size: 12.0,
            raise: 0.0,
            chp: CharProps::default(),
        }];
        let mark = VMetrics {
            ascent: 10.0,
            descent: 2.0,
            line_gap: 0.0,
        };
        let double = LineSpacing::Multiple(480);
        // Text alone doubles.
        let text = [item(Kind::Text, 10.0, 2.0)];
        assert_eq!(line_height(&text, &styles, mark, double).0, 24.0);
        // A picture 100 high with text beside it: the picture is not doubled.
        let both = [item(Kind::Text, 10.0, 2.0), item(Kind::Object, 100.0, 0.0)];
        assert_eq!(line_height(&both, &styles, mark, double).0, 114.0);
        // A picture alone keeps its height, with nothing under it, and the
        // font's line is what doubles.
        let pic = [item(Kind::Object, 100.0, 0.0)];
        assert_eq!(line_height(&pic, &styles, mark, double).0, 112.0);
        assert_eq!(
            line_height(&pic, &styles, mark, LineSpacing::Auto),
            (100.0, 100.0)
        );
        // A caption goes under it.
        let captioned = [item(Kind::Object, 100.0, 20.0)];
        assert_eq!(
            line_height(&captioned, &styles, mark, LineSpacing::Auto),
            (120.0, 100.0)
        );
        // A small picture sits in the font's line.
        let small = [item(Kind::Object, 5.0, 0.0)];
        assert_eq!(
            line_height(&small, &styles, mark, LineSpacing::Auto),
            (12.0, 12.0)
        );
        // An empty line is the paragraph mark's, doubled.
        assert_eq!(line_height(&[], &styles, mark, double).0, 24.0);
    }

    #[test]
    fn tracked_text_keeps_its_look_and_is_shaded_in_its_authors_color() {
        use quill_core::revision::{Revision, Stamp, author_color, intern};
        let by = Stamp {
            author: "Ada".into(),
            date: String::new(),
        };
        let inserted = intern(Revision {
            inserted: Some(by.clone()),
            ..Default::default()
        });
        let deleted = intern(Revision {
            deleted: Some(by),
            ..Default::default()
        });
        let chp = CharProps {
            rev: inserted,
            ..Default::default()
        };
        // Inserted text is not drawn as a link: no new color, no underline.
        let look = shown(chp, true);
        assert_eq!((look.color, look.underline), (chp.color, chp.underline));
        let shade = change_shade(inserted, false).unwrap();
        assert_ne!(shade, author_color("Ada").0);
        assert!(
            (0..3).all(|k| (shade >> (8 * k)) & 0xFF >= 0xD0),
            "{shade:06X}"
        );
        // Deleted text is struck through in the author's color.
        let gone = shown(
            CharProps {
                rev: deleted,
                ..chp
            },
            true,
        );
        assert!(gone.strike && gone.color == author_color("Ada"));
        // With changes hidden nothing is shaded.
        assert_eq!(shown(chp, false).rev, 0);
    }

    #[test]
    fn a_paragraph_can_have_more_looks_than_a_u16_counts() {
        let mut styles = Vec::new();
        let look = |n: usize| CharProps {
            color: quill_core::Rgb(n as u32),
            ..Default::default()
        };
        let past = u16::MAX as usize + 50;
        let indexes: Vec<u32> = (0..past).map(|n| style_for(&mut styles, look(n))).collect();
        // Every look keeps its own index, and a repeat finds it.
        assert_eq!(styles.len(), past);
        assert!(indexes.iter().enumerate().all(|(n, &i)| i as usize == n));
        assert_eq!(style_for(&mut styles, look(past - 1)), past as u32 - 1);
        // A glyph is no bigger for it.
        assert_eq!(std::mem::size_of::<Glyph>(), 24);
    }

    /// The glyphs of the first line of `text`, in Helvetica.
    fn first_line(fonts: &mut Fonts, text: &str) -> Vec<Glyph> {
        let doc = quill_core::text::from_plain_text(text);
        let l = layout_paragraph(
            &doc.main.paras[0],
            &|_| "Helvetica".into(),
            fonts,
            &LayoutOptions::default(),
        );
        l.line_glyphs(&l.lines[0]).to_vec()
    }

    #[test]
    fn an_emoji_sequence_is_one_picture_wide_and_its_other_characters_take_no_room() {
        let mut fonts = Fonts::new(crate::fonts::Catalog::scan_system());
        if !fonts.has_family("Apple Color Emoji") {
            return;
        }
        let single = first_line(&mut fonts, "a\u{1F600}b");
        for text in [
            "a\u{1F1EB}\u{1F1F7}b",
            "a\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}b",
            "a\u{1F44D}\u{1F3FD}b",
            "a\u{2764}\u{FE0F}b",
        ] {
            let g = first_line(&mut fonts, text);
            assert_eq!(g.len(), text.chars().count(), "{text}");
            // The first character holds the picture, as wide as any emoji.
            assert!((g[1].advance - single[1].advance).abs() < 0.01, "{text}");
            assert_eq!(g[1].face, single[1].face, "{text}");
            // The rest of the sequence takes no room, and "b" follows the picture.
            assert!(g[2..g.len() - 1].iter().all(|x| x.advance == 0.0), "{text}");
            let b = g.last().unwrap();
            assert!((b.x - (g[1].x + g[1].advance)).abs() < 0.01, "{text}");
        }
        // Without the selector a heart is the text symbol, a single character.
        let text_heart = first_line(&mut fonts, "a\u{2764}b");
        assert_ne!(text_heart[1].face, single[1].face);
    }

    #[test]
    fn a_click_lands_before_or_after_an_emoji_sequence_never_inside_it() {
        let mut fonts = Fonts::new(crate::fonts::Catalog::scan_system());
        if !fonts.has_family("Apple Color Emoji") {
            return;
        }
        let text = "a\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}b";
        let doc = quill_core::text::from_plain_text(text);
        let l = layout_paragraph(
            &doc.main.paras[0],
            &|_| "Helvetica".into(),
            &mut fonts,
            &LayoutOptions::default(),
        );
        let g = l.line_glyphs(&l.lines[0]);
        let (before, after) = (g[1].offset as usize, g[g.len() - 1].offset as usize);
        let width = g[1].advance;
        assert_eq!(l.hit(0, g[1].x + width * 0.25).0, before);
        assert_eq!(l.hit(0, g[1].x + width * 0.75).0, after);
    }
}
