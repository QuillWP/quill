//! Character and paragraph formatting.
//!
//! Lengths are twips (1/20 point) and font sizes are half-points, the same
//! units Word and .docx use, so nothing is lost on a round trip.

/// A length in twips, 1/20 of a point. 1440 twips make an inch.
pub type Twips = i32;

pub const TWIPS_PER_INCH: Twips = 1440;

/// Index into the document's font table.
pub type FontId = u16;

/// Index into the document's style sheet.
pub type StyleId = u16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Underline {
    #[default]
    None,
    Single,
    /// Underlines words but not the spaces between them.
    Word,
    Double,
    Dotted,
}

/// An RGB color packed as 0xRRGGBB.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgb(pub u32);

impl Rgb {
    pub const BLACK: Rgb = Rgb(0x000000);
    pub const WHITE: Rgb = Rgb(0xFFFFFF);

    /// A color from exactly six hex digits, with no "#". Anything else,
    /// including a sign or spaces, is not a color.
    pub fn from_hex(digits: &str) -> Option<Rgb> {
        (digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| u32::from_str_radix(digits, 16).ok().map(Rgb))
            .flatten()
    }

    pub fn r(self) -> u8 {
        (self.0 >> 16) as u8
    }
    pub fn g(self) -> u8 {
        (self.0 >> 8) as u8
    }
    pub fn b(self) -> u8 {
        self.0 as u8
    }
}

/// The eight colors of the original's Character dialog, in menu order.
pub const WORD_COLORS: [(&str, Rgb); 8] = [
    ("Black", Rgb(0x000000)),
    ("Blue", Rgb(0x0000FF)),
    ("Cyan", Rgb(0x00FFFF)),
    ("Green", Rgb(0x00FF00)),
    ("Magenta", Rgb(0xFF00FF)),
    ("Red", Rgb(0xFF0000)),
    ("Yellow", Rgb(0xFFFF00)),
    ("White", Rgb(0xFFFFFF)),
];

/// Formatting of a run of characters. Small and `Copy` so runs can hold it
/// directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CharProps {
    /// Named character style, numbered from one; zero means none.
    pub character_style: u16,
    /// Direct formatting fields that override the named layer.
    pub direct_format: u16,
    pub font: FontId,
    /// Size in half-points: 24 is 12 pt.
    pub size: u16,
    pub bold: bool,
    pub italic: bool,
    pub underline: Underline,
    pub strike: bool,
    pub small_caps: bool,
    pub all_caps: bool,
    pub hidden: bool,
    /// A boundary imported from a DOCX field, never ordinary hidden text.
    pub field_marker: bool,
    pub color: Rgb,
    /// The color behind the text, as a highlighter leaves it.
    pub highlight: Option<Rgb>,
    /// Raise (positive) or lower (negative) the baseline, in twips.
    pub position: Twips,
    /// Superscript or subscript, as Word keeps them: `size` stays the
    /// text's own, and the document's `ScriptSizes` say how far it moves
    /// and how small it is drawn. Apart from `position`, which is an exact
    /// shift set by hand.
    pub script: Script,
    /// Expand (positive) or condense (negative) letter spacing, in twips.
    pub spacing: Twips,
    /// Non-zero when the run is an embedded object (picture, field,
    /// footnote reference). The text holds one U+FFFC per object.
    pub object: u32,
    /// Non-zero when the run is part of a hyperlink: its number in
    /// `crate::link`.
    pub link: u32,
    /// Non-zero when the run is a tracked change: its number in
    /// `crate::revision`.
    pub rev: u32,
    /// Non-zero when the run is part of the text an annotation (a
    /// comment) is about: the annotation's id. Where comments overlap,
    /// the innermost one.
    pub comment: u32,
    /// Non-zero when the run is part of a citation or bibliography Zotero
    /// made: its number in `crate::zotero`.
    pub zotero: u32,
    /// Word's settings for the text that Quill has nothing for: their number
    /// in `crate::word_settings`, or zero.
    pub word: u32,
}

impl Default for CharProps {
    fn default() -> Self {
        CharProps {
            character_style: 0,
            direct_format: 0,
            font: 0,
            size: 24,
            bold: false,
            italic: false,
            underline: Underline::None,
            strike: false,
            small_caps: false,
            all_caps: false,
            hidden: false,
            field_marker: false,
            color: Rgb::BLACK,
            highlight: None,
            position: 0,
            script: Script::None,
            spacing: 0,
            object: 0,
            link: 0,
            rev: 0,
            comment: 0,
            zotero: 0,
            word: 0,
        }
    }
}

/// The colors Word can highlight text in: its name for each in a file, the
/// name people see, and the color. White is last, since Word reads it but does
/// not offer it.
pub const HIGHLIGHTS: [(&str, &str, Rgb); 16] = [
    ("yellow", "Yellow", Rgb(0xFFFF00)),
    ("green", "Bright Green", Rgb(0x00FF00)),
    ("cyan", "Turquoise", Rgb(0x00FFFF)),
    ("magenta", "Pink", Rgb(0xFF00FF)),
    ("blue", "Blue", Rgb(0x0000FF)),
    ("red", "Red", Rgb(0xFF0000)),
    ("darkBlue", "Dark Blue", Rgb(0x000080)),
    ("darkCyan", "Teal", Rgb(0x008080)),
    ("darkGreen", "Green", Rgb(0x008000)),
    ("darkMagenta", "Violet", Rgb(0x800080)),
    ("darkRed", "Dark Red", Rgb(0x800000)),
    ("darkYellow", "Dark Yellow", Rgb(0x808000)),
    ("darkGray", "Gray 50%", Rgb(0x808080)),
    ("lightGray", "Gray 25%", Rgb(0xC0C0C0)),
    ("black", "Black", Rgb(0x000000)),
    ("white", "White", Rgb(0xFFFFFF)),
];

/// The highlight colors to choose from.
pub fn highlight_choices() -> &'static [(&'static str, &'static str, Rgb)] {
    &HIGHLIGHTS[..HIGHLIGHTS.len() - 1]
}

impl CharProps {
    /// Size in points, rounded down for odd half-points.
    pub fn points(&self) -> u16 {
        self.size / 2
    }

    /// Remove bold, italic, underline and the other style flags, as Plain
    /// Text (⌘⇧Z) does. Font, size and color stay.
    pub fn clear_styles(&mut self) {
        self.bold = false;
        self.italic = false;
        self.underline = Underline::None;
        self.strike = false;
        self.small_caps = false;
        self.all_caps = false;
        self.hidden = false;
        self.position = 0;
        self.script = Script::None;
        self.spacing = 0;
    }

    /// Take off what Word filled the letters with (`word_settings::TEXT_FILL`)
    /// if they had it `before` and have another color now.
    pub(crate) fn settle_fill(&mut self, before: &CharProps) {
        if self.color != before.color {
            self.word = crate::word_settings::recolored(before.word, self.word);
        }
    }
}

/// Superscript or subscript (Format > Superscript, Subscript).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Script {
    #[default]
    None,
    Super,
    Sub,
}

/// How a superscript or subscript is drawn, as fractions of the text's
/// size: how far each moves and how big it is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScriptSizes {
    pub raise: f32,
    pub super_size: f32,
    pub drop: f32,
    pub sub_size: f32,
}

impl ScriptSizes {
    /// What Word for Mac draws for most fonts, measured from a PDF it made
    /// of 100 pt text in Arial, Times New Roman, Verdana, Georgia and
    /// Aptos: 65% of the size, a superscript raised 35% and a subscript
    /// lowered 7.5%. Word has no setting for them; a shift set by hand is
    /// the Position field. Word reads the rest from each font (see
    /// `quill_layout`'s script metrics), and files that say only
    /// "superscript" or "subscript" leave the amounts to the program.
    pub const WORD: ScriptSizes = ScriptSizes {
        raise: 0.35,
        super_size: 0.65,
        drop: 0.075,
        sub_size: 0.65,
    };

    /// `c` as it is drawn with Word's usual amounts.
    pub fn shown(c: CharProps) -> CharProps {
        Self::WORD.shown_by(c)
    }

    /// `c` as it is drawn: a superscript or subscript moved and made
    /// smaller by these amounts, on top of any shift set by hand. In whole
    /// half-points, as Word and RTF measure them.
    pub fn shown_by(self, mut c: CharProps) -> CharProps {
        let (offset, fraction, sign) = match c.script {
            Script::None => return c,
            Script::Super => (self.raise, self.super_size, 1),
            Script::Sub => (self.drop, self.sub_size, -1),
        };
        let size = c.size as f32;
        c.position += sign * (size * offset).round() as i32 * 10;
        c.size = ((size * fraction).round() as u16).max(2);
        c
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

/// The original's "Line" setting in the Paragraph dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LineSpacing {
    /// As tall as the tallest thing on the line.
    #[default]
    Auto,
    /// At least this tall, taller if something on the line needs it.
    AtLeast(Twips),
    /// Exactly this tall, clipping anything taller.
    Exactly(Twips),
    /// A multiple of the auto height in 240ths (240 = single). The original has
    /// no such setting but .docx does, so documents from elsewhere keep it.
    Multiple(u16),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TabAlign {
    #[default]
    Left,
    Center,
    Right,
    Decimal,
    /// Draws a vertical bar at the position instead of aligning text.
    Bar,
}

/// What fills the space before a tab stop. Dots, Dashes and Underline are
/// Word's leaders, which every format keeps; `Char` is any other single
/// character, repeated, as LibreOffice's Fill Character allows. Word has
/// none such, so .docx and RTF save it as dots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TabLeader {
    #[default]
    None,
    Dots,
    Dashes,
    Underline,
    Char(char),
}

impl TabLeader {
    /// The character that fills the tab, None for no leader.
    pub fn fill_char(self) -> Option<char> {
        match self {
            TabLeader::None => None,
            TabLeader::Dots => Some('.'),
            TabLeader::Dashes => Some('-'),
            TabLeader::Underline => Some('_'),
            TabLeader::Char(c) => Some(c),
        }
    }

    /// The leader that fills a tab with `c`: a period, hyphen or
    /// underscore is Word's own leader, so other formats keep it; a space
    /// or control character is no leader.
    pub fn from_char(c: char) -> TabLeader {
        match c {
            '.' => TabLeader::Dots,
            '-' => TabLeader::Dashes,
            '_' => TabLeader::Underline,
            c if c.is_whitespace() || c.is_control() => TabLeader::None,
            c => TabLeader::Char(c),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TabStop {
    /// Distance from the left margin, like Word.
    pub pos: Twips,
    pub align: TabAlign,
    pub leader: TabLeader,
    /// The character a Decimal tab lines text up on: a period unless the
    /// person chose another (a comma, a colon).
    pub on: char,
}

impl Default for TabStop {
    fn default() -> TabStop {
        TabStop {
            pos: 0,
            align: TabAlign::Left,
            leader: TabLeader::None,
            on: TabStop::POINT,
        }
    }
}

impl TabStop {
    /// What a Decimal tab lines up on unless told otherwise.
    pub const POINT: char = '.';
}

/// Line styles from the Border dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BorderStyle {
    #[default]
    None,
    Dotted,
    Hairline,
    Single,
    Thick,
    Double,
    Dashed,
    /// Word's thin-thick lines: two or three strokes of different weights.
    /// `BorderStyle::parts` gives each one's shape.
    ThinThickSmallGap,
    ThickThinSmallGap,
    ThinThickThinSmallGap,
    ThinThickMediumGap,
    ThickThinMediumGap,
    ThinThickThinMediumGap,
    ThinThickLargeGap,
    ThickThinLargeGap,
    ThinThickThinLargeGap,
}

/// The strokes of a border line across its thickness, from its top or left
/// edge: each an offset and a thickness, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Strokes {
    list: [(f32, f32); 3],
    len: usize,
}

impl Strokes {
    pub fn as_slice(&self) -> &[(f32, f32)] {
        &self.list[..self.len]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct BorderLine {
    pub style: BorderStyle,
    /// Gap between the line and the text, in twips.
    pub space: Twips,
    /// Black also stands for "automatic" in the file formats that have it.
    pub color: Rgb,
    /// Thickness in eighths of a point, as .docx counts it. Zero takes the
    /// style's own thickness (`BorderStyle::points`).
    pub width: u8,
}

impl BorderStyle {
    /// The name .docx gives the line style (`w:val`). Page borders keep
    /// these names, so tables, paragraphs and pages share one vocabulary.
    pub fn docx_name(self) -> &'static str {
        match self {
            BorderStyle::None => "nil",
            BorderStyle::Dotted => "dotted",
            BorderStyle::Dashed => "dashed",
            BorderStyle::Hairline | BorderStyle::Single | BorderStyle::Thick => "single",
            BorderStyle::Double => "double",
            BorderStyle::ThinThickSmallGap => "thinThickSmallGap",
            BorderStyle::ThickThinSmallGap => "thickThinSmallGap",
            BorderStyle::ThinThickThinSmallGap => "thinThickThinSmallGap",
            BorderStyle::ThinThickMediumGap => "thinThickMediumGap",
            BorderStyle::ThickThinMediumGap => "thickThinMediumGap",
            BorderStyle::ThinThickThinMediumGap => "thinThickThinMediumGap",
            BorderStyle::ThinThickLargeGap => "thinThickLargeGap",
            BorderStyle::ThickThinLargeGap => "thickThinLargeGap",
            BorderStyle::ThinThickThinLargeGap => "thinThickThinLargeGap",
        }
    }

    /// The thin-thick styles, in the order the Borders dialog lists them.
    pub const THIN_THICK: [BorderStyle; 9] = [
        BorderStyle::ThinThickSmallGap,
        BorderStyle::ThickThinSmallGap,
        BorderStyle::ThinThickThinSmallGap,
        BorderStyle::ThinThickMediumGap,
        BorderStyle::ThickThinMediumGap,
        BorderStyle::ThinThickThinMediumGap,
        BorderStyle::ThinThickLargeGap,
        BorderStyle::ThickThinLargeGap,
        BorderStyle::ThinThickThinLargeGap,
    ];

    /// The line style a .docx name stands for, or None for a name with no
    /// style of ours (the decorative art borders).
    pub fn from_docx_name(name: &str) -> Option<BorderStyle> {
        Some(match name {
            "nil" | "none" => BorderStyle::None,
            "single" | "thick" => BorderStyle::Single,
            "dotted" => BorderStyle::Dotted,
            "dashed" => BorderStyle::Dashed,
            "double" => BorderStyle::Double,
            name => {
                return BorderStyle::THIN_THICK
                    .into_iter()
                    .find(|style| style.docx_name() == name);
            }
        })
    }

    /// The thickness a line of this style has when it names no width, in
    /// eighths of a point. For a double line it is the thickness of each
    /// of its two strokes.
    pub fn default_width(self) -> u8 {
        match self {
            BorderStyle::None => 0,
            BorderStyle::Hairline => 2,
            BorderStyle::Dotted
            | BorderStyle::Dashed
            | BorderStyle::Single
            | BorderStyle::Double => 8,
            BorderStyle::Thick => 16,
            // Word's own width for these lines.
            _ => 24,
        }
    }

    /// The strokes and gaps of a line of this style, outside in from its
    /// top or left edge, alternating: each is `fixed + times * w` points,
    /// where `w` is the width the line names. These are Word's sizes,
    /// measured from its PDFs (Word 16.115): a small gap is 0.75 pt, a
    /// medium gap half the width, a large gap the width itself.
    fn parts(self) -> &'static [(f32, f32)] {
        const W: (f32, f32) = (0.0, 1.0);
        const HALF: (f32, f32) = (0.0, 0.5);
        const THIN: (f32, f32) = (0.75, 0.0);
        const THICK: (f32, f32) = (1.5, 0.0);
        match self {
            BorderStyle::None => &[],
            BorderStyle::Double => &[W, W, W],
            BorderStyle::ThinThickSmallGap => &[W, THIN, THIN],
            BorderStyle::ThickThinSmallGap => &[THIN, THIN, W],
            BorderStyle::ThinThickThinSmallGap => &[THIN, THIN, W, THIN, THIN],
            BorderStyle::ThinThickMediumGap => &[W, HALF, HALF],
            BorderStyle::ThickThinMediumGap => &[HALF, HALF, W],
            BorderStyle::ThinThickThinMediumGap => &[HALF, HALF, W, HALF, HALF],
            BorderStyle::ThinThickLargeGap => &[THICK, W, THIN],
            BorderStyle::ThickThinLargeGap => &[THIN, W, THICK],
            BorderStyle::ThinThickThinLargeGap => &[THIN, W, THICK, W, THIN],
            _ => &[W],
        }
    }

    /// How thick a line of this style is in all when it names `w` points.
    fn total(self, w: f32) -> f32 {
        self.parts()
            .iter()
            .map(|(fixed, times)| fixed + times * w)
            .sum()
    }

    /// Whether the line is drawn as more than one stroke.
    pub fn is_multiple(self) -> bool {
        self.parts().len() > 1
    }

    /// The strokes of a line of this style `total` points thick in all,
    /// as `BorderLine::points` gives it: the drawing code knows only that.
    pub fn strokes(self, total: f32) -> Strokes {
        let (fixed, times) = self
            .parts()
            .iter()
            .fold((0.0, 0.0), |(f, t), &(pf, pt)| (f + pf, t + pt));
        let w = if times > 0.0 {
            ((total - fixed) / times).max(0.0)
        } else {
            0.0
        };
        let mut out = Strokes::default();
        let mut at = 0.0;
        for (i, &(fixed, times)) in self.parts().iter().enumerate() {
            let size = fixed + times * w;
            if i % 2 == 0 {
                out.list[out.len] = (at, size);
                out.len += 1;
            }
            at += size;
        }
        out
    }

    /// The thickness a line of this style has when it names no width, in
    /// points.
    pub fn points(self) -> f32 {
        BorderLine {
            style: self,
            ..Default::default()
        }
        .points()
    }
}

impl BorderLine {
    /// The widest line a file can hold: 12 points, the .docx limit.
    pub const MAX_WIDTH: u8 = 96;

    pub fn is_none(&self) -> bool {
        self.style == BorderStyle::None
    }

    /// The thickness in eighths of a point, the style's own when none is named.
    pub fn eighths(&self) -> u8 {
        match self.width {
            0 => self.style.default_width(),
            w => w.min(Self::MAX_WIDTH),
        }
    }

    /// Name a thickness, in eighths of a point. The style's own thickness
    /// is kept as no width, so a line that never named one stays equal to it.
    pub fn set_width(&mut self, eighths: i32) {
        let w = eighths.clamp(0, i32::from(Self::MAX_WIDTH)) as u8;
        self.width = if w == self.style.default_width() {
            0
        } else {
            w
        };
    }

    /// How thick the line is drawn in all, in points: a double line is two
    /// strokes with a stroke's width between them, and a thin-thick line
    /// adds its fixed strokes and gaps to the width (`BorderStyle::parts`).
    pub fn points(&self) -> f32 {
        self.style.total(f32::from(self.eighths()) / 8.0)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Borders {
    pub top: BorderLine,
    pub bottom: BorderLine,
    pub left: BorderLine,
    pub right: BorderLine,
    /// Line between consecutive bordered paragraphs.
    pub between: BorderLine,
    /// Word's "Shadow" preset: a box with a heavier bottom and right edge.
    pub shadow: bool,
}

impl Borders {
    pub fn is_none(&self) -> bool {
        self.top.is_none()
            && self.bottom.is_none()
            && self.left.is_none()
            && self.right.is_none()
            && self.between.is_none()
    }
}

/// One cell of a table row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct CellProps {
    /// Lines across the cell from top left and top right, respectively.
    pub diagonal_down: BorderLine,
    pub diagonal_up: BorderLine,
    /// From the cell's left boundary to the next one's, the gap between
    /// columns included.
    pub width: Twips,
    pub borders: Borders,
    /// The background color.
    pub shading_color: Option<Rgb>,
    /// Where the cell's text sits when the row is taller than it.
    pub valign: VAlign,
    /// Whether the cell is merged with the ones above or below it.
    pub vmerge: VMerge,
    /// Padding of this cell's own, over the table's.
    pub pad: CellPad,
    /// The row's height leaves out the cell's last line when that line
    /// holds nothing but the end of the cell (Word's `hideMark`): an empty
    /// last paragraph, or the line after a line break that ends it.
    pub hide_mark: bool,
    /// Word's settings for the cell that Quill has nothing for: their number
    /// in `crate::word_settings`, or zero.
    pub word: u32,
}

/// A cell's own padding on each side. A side left as None takes the table's:
/// half the space between columns on the left and right, and the table's
/// top and bottom padding above and below.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CellPad {
    pub left: Option<Twips>,
    pub top: Option<Twips>,
    pub right: Option<Twips>,
    pub bottom: Option<Twips>,
}

/// Table-wide spacing a row carries: padding above and below the text of
/// every cell, and room above the table (kept on its first row) and below
/// it (on its last).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct TableSpacing {
    pub pad_top: Twips,
    pub pad_bottom: Twips,
    pub before: Twips,
    pub after: Twips,
}

/// A cell's padding as it is laid out, in twips.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Padding {
    pub left: Twips,
    pub top: Twips,
    pub right: Twips,
    pub bottom: Twips,
}

impl Padding {
    /// What is taken from a cell's width and height.
    pub fn across(&self) -> Twips {
        self.left + self.right
    }

    pub fn down(&self) -> Twips {
        self.top + self.bottom
    }
}

/// A cell's part in a vertical merge, as Word keeps it (`w:vMerge`): the
/// top cell holds the text, and each cell under it in the same column
/// continues it, staying in its own row but empty. A continuing cell with
/// no merge above it is an ordinary cell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum VMerge {
    #[default]
    None,
    /// The top cell of a merge.
    Restart,
    /// Part of the merge started above.
    Continue,
}

/// A cell's vertical alignment (Format > Table Properties > Cell).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum VAlign {
    #[default]
    Top,
    Center,
    Bottom,
}

/// How tall a table row is (Format > Table Properties > Row).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RowHeight {
    #[default]
    Auto,
    AtLeast(Twips),
    Exactly(Twips),
}

/// A table row's layout. Like Word, Quill keeps it on the row's end mark.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RowProps {
    /// Whether this row is designated to repeat at the top of each page.
    pub repeat_header: bool,
    pub cells: Vec<CellProps>,
    /// Space between columns: half of it pads each side of a cell's text.
    pub gap: Twips,
    /// Where the first cell's text starts, from the left margin.
    pub indent: Twips,
    pub height: RowHeight,
    /// Left, centered or right between the margins.
    pub align: Align,
    pub spacing: TableSpacing,
    /// Keep the row on one page instead of carrying it over to the next.
    pub keep_whole: bool,
    /// The table's alternative text, kept on its first row: see
    /// `table::alt_text`.
    pub alt: Option<std::sync::Arc<TableAlt>>,
    /// Set when text flows around the table: where the table sits. Every
    /// row of a table carries the same.
    pub float: Option<TableFloat>,
    /// Word's cell spacing: the cells stand apart, each in a box of its
    /// own, twice this far from each other and from the table's outline.
    /// Zero, the usual, has the cells share their edges.
    pub cell_spacing: Twips,
    /// The table's own outside lines, drawn round its cells when they have
    /// spacing (top, bottom, left and right; the rest is unused). Without
    /// spacing the cells along the edge carry them, and this is empty.
    pub outline: Borders,
    /// Word's settings for the row that Quill has nothing for: their number
    /// in `crate::word_settings`, or zero.
    pub word: u32,
    /// The same for the whole table. Every row of it carries the same.
    pub table_word: u32,
}

/// A table taken out of the text and placed on the page, as a frame is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TableFloat {
    pub h: FrameH,
    pub h_rel: FrameRel,
    pub v: FrameV,
    /// `Column` measures down from where the table comes in the text.
    pub v_rel: FrameRel,
    /// Space kept between the table and the text, on each side.
    pub from_text: Padding,
}

impl Default for TableFloat {
    /// At the left of the column, where it was in the text, 0.13 in from
    /// the text beside it.
    fn default() -> Self {
        TableFloat {
            h: FrameH::Left,
            h_rel: FrameRel::Column,
            v: FrameV::At(0),
            v_rel: FrameRel::Column,
            from_text: Padding {
                left: 180,
                top: 0,
                right: 180,
                bottom: 0,
            },
        }
    }
}

/// What a table is about, for someone who cannot see it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct TableAlt {
    pub title: String,
    pub description: String,
}

impl TableAlt {
    /// The alternative text of a title and a description, or None when
    /// both are empty.
    pub fn new(title: String, description: String) -> Option<std::sync::Arc<TableAlt>> {
        (!title.is_empty() || !description.is_empty())
            .then(|| std::sync::Arc::new(TableAlt { title, description }))
    }
}

/// The most cell spacing a table keeps: 2 in, past anything Word offers.
pub const MAX_CELL_SPACING: Twips = 2880;

/// The original's Space Between Columns: 0.11 in.
pub const TABLE_GAP: Twips = 158;

/// The least room a cell's padding leaves for its text: 1 pt, which with
/// the padding is as narrow as Word lets a column go.
pub const MIN_CELL_TEXT: Twips = 20;

impl RowProps {
    /// `cols` cells of `width` each, Word's defaults otherwise.
    pub fn even(cols: usize, width: Twips) -> RowProps {
        RowProps {
            repeat_header: false,
            cells: vec![
                CellProps {
                    width,
                    ..Default::default()
                };
                cols.max(1)
            ],
            gap: TABLE_GAP,
            indent: 0,
            height: RowHeight::Auto,
            align: Align::Left,
            spacing: TableSpacing::default(),
            keep_whole: false,
            alt: None,
            float: None,
            cell_spacing: 0,
            outline: Default::default(),
            word: 0,
            table_word: 0,
        }
    }

    /// The padding cell `k` asks for: its own where it has any, else the
    /// table's. See `padding` for what it gets.
    pub fn padding_wanted(&self, k: usize) -> Padding {
        let pad = self.cells.get(k).map(|c| c.pad).unwrap_or_default();
        Padding {
            left: pad.left.unwrap_or(self.gap / 2),
            top: pad.top.unwrap_or(self.spacing.pad_top),
            right: pad.right.unwrap_or(self.gap - self.gap / 2),
            bottom: pad.bottom.unwrap_or(self.spacing.pad_bottom),
        }
    }

    /// The padding cell `k` is laid out with: what it asks for, with the
    /// left and right shrunk alike where they would leave its text less
    /// than `MIN_CELL_TEXT` (or none, in a cell narrower than that). So the
    /// text of a cell is never narrower than nothing, whatever a file says.
    pub fn padding(&self, k: usize) -> Padding {
        let mut pad = self.padding_wanted(k);
        let width = self.cells.get(k).map_or(0, |c| c.width);
        let room = (width - MIN_CELL_TEXT).max(0);
        let across = i64::from(pad.left.max(0)) + i64::from(pad.right.max(0));
        if across > i64::from(room) {
            pad.left = (i64::from(pad.left.max(0)) * i64::from(room) / across) as Twips;
            pad.right = room - pad.left;
        }
        pad
    }

    /// The room round the text of cell `k` when the row has cell spacing:
    /// each cell's lines are drawn inside its box, so the text keeps its
    /// padding inside them, as in Word.
    pub fn boxed_room(&self, k: usize) -> Padding {
        let mut pad = self.padding(k);
        if let Some(cell) = self.cells.get(k) {
            let full = |line: &BorderLine| (line.points() * 20.0).ceil() as Twips;
            let b = &cell.borders;
            pad.left += full(&b.left);
            pad.top += full(&b.top);
            pad.right += full(&b.right);
            pad.bottom += full(&b.bottom);
        }
        pad
    }

    /// The room between cells and round them, in points, when the row has
    /// cell spacing: twice the spacing, as Word draws it.
    pub fn cell_gap(&self) -> f32 {
        f32::from(self.cell_spacing.clamp(0, MAX_CELL_SPACING) as u16) * 2.0 / 20.0
    }

    /// The room round the text of cell `k`: its padding, but never less than
    /// half the thickness of the line on its left and right, since lines are
    /// centered on the cell's edges and must not run over the text. Above
    /// and below, the layout adds the room for the lines to the padding, as
    /// Word does, since the line there may be the neighboring row's.
    pub fn room(&self, k: usize) -> Padding {
        let mut pad = self.padding(k);
        if let Some(cell) = self.cells.get(k) {
            let half = |line: &BorderLine| (line.points() * 10.0).ceil() as Twips;
            let b = &cell.borders;
            pad.left = pad.left.max(half(&b.left));
            pad.right = pad.right.max(half(&b.right));
        }
        pad
    }

    /// Whether the left and right padding cell `k` asks for leave its text
    /// at least `MIN_CELL_TEXT`.
    pub fn padding_fits(&self, k: usize) -> bool {
        let width = self.cells.get(k).map_or(0, |c| c.width);
        self.padding_wanted(k).across() <= width - MIN_CELL_TEXT
    }

    /// The narrowest cell `k` can be made: its left and right padding and
    /// `MIN_CELL_TEXT`.
    pub fn narrowest(&self, k: usize) -> Twips {
        self.padding_wanted(k)
            .across()
            .max(0)
            .saturating_add(MIN_CELL_TEXT)
    }

    /// The cells' widths added up, held at `Twips::MAX` rather than
    /// wrapping when a row has very many wide cells.
    pub fn width(&self) -> Twips {
        self.cells
            .iter()
            .fold(0, |sum: Twips, c| sum.saturating_add(c.width))
    }

    /// Each cell's left boundary, from the left margin, for a text column
    /// `text_width` wide. A row too wide for `Twips` stops at its largest
    /// value instead of wrapping round to negative positions.
    pub fn lefts(&self, text_width: Twips) -> Vec<Twips> {
        let start = match self.align {
            Align::Center => text_width.saturating_sub(self.width()) / 2,
            Align::Right => text_width
                .saturating_sub(self.width())
                .saturating_add(self.gap / 2),
            _ => self.indent.saturating_sub(self.gap / 2),
        };
        let mut x = start;
        self.cells
            .iter()
            .map(|c| {
                let l = x;
                x = x.saturating_add(c.width);
                l
            })
            .collect()
    }
}

/// Paragraph formatting. Lives on the paragraph mark, as in Word.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ParaProps {
    pub style: StyleId,
    pub align: Align,
    /// Left indent from the left margin.
    pub left: Twips,
    /// Right indent from the right margin.
    pub right: Twips,
    /// First line indent relative to `left`; negative for a hanging indent.
    pub first: Twips,
    pub before: Twips,
    pub after: Twips,
    /// Word's automatic spacing (w:beforeAutospacing and
    /// w:afterAutospacing): `before` or `after` is `AUTO_SPACING`, except
    /// that none is left between paragraphs of one list. It holds only
    /// while the value is still `AUTO_SPACING`, so setting the spacing to
    /// anything else ends it. See `auto_before` and `auto_after`.
    pub before_is_auto: bool,
    pub after_is_auto: bool,
    /// Suppress this paragraph's spacing against neighbors of the same style.
    pub contextual_spacing: bool,
    pub line: LineSpacing,
    /// Sorted by position.
    pub tabs: Vec<TabStop>,
    pub page_break_before: bool,
    pub keep_with_next: bool,
    pub keep_together: bool,
    /// Don't leave a lone first or last line of the paragraph on a page.
    pub widow_control: bool,
    pub suppress_line_numbers: bool,
    pub borders: Borders,
    /// The background color.
    pub shading_color: Option<Rgb>,
    /// The paragraph is inside a table cell. Word marks every paragraph of
    /// a cell this way; the cell's last paragraph ends in a cell mark.
    pub in_table: bool,
    /// How many tables deep the paragraph is inside its first one: 0 in an
    /// ordinary table cell, 1 in a table inside a cell, and so on. Only
    /// means something when `in_table` is set. This is Word's table depth
    /// (RTF `\itap`) less one, kept on each paragraph rather than as a tree.
    pub nest: u8,
    /// Format > Frame: the paragraph is placed on the page and the text
    /// flows round it. Neighboring paragraphs with the same frame share
    /// it.
    pub frame: Option<Frame>,
    /// For a paragraph of a list: the style the paragraph had before the
    /// list took it over, which it goes back to when the list ends.
    pub list_back: StyleId,
    /// The list the paragraph is in, and its level (Word's `w:numPr`).
    /// The list's number or bullet is drawn, not typed.
    pub list: Option<crate::numbering::ListRef>,
    /// Word's settings for the paragraph that Quill has nothing for: their
    /// number in `crate::word_settings`, or zero.
    pub word: u32,
}

/// Where a frame sits across the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FrameH {
    #[default]
    Left,
    Center,
    Right,
    /// Left on right-hand pages, right on left-hand ones; Outside the
    /// reverse.
    Inside,
    Outside,
    /// This far from the left of what it is relative to.
    At(Twips),
}

/// Where a frame sits down the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FrameV {
    /// Where the paragraph would be, with the text flowing beside it.
    #[default]
    InLine,
    Top,
    Center,
    Bottom,
    /// This far down from the top of what it is relative to.
    At(Twips),
}

/// What a frame's position is measured from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FrameRel {
    #[default]
    Column,
    Margin,
    Page,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Frame {
    pub h: FrameH,
    pub h_rel: FrameRel,
    pub v: FrameV,
    pub v_rel: FrameRel,
    /// None for Auto: as wide as what is in it.
    pub width: Option<Twips>,
    /// Space between the frame and the text round it.
    pub from_text: Twips,
    /// For a drop cap, how many lines it spans (0 otherwise); .docx keeps
    /// this.
    pub drop_lines: u8,
    /// A drop cap in the margin rather than dropped into the text.
    pub in_margin: bool,
    /// Draw over the page without displacing the text.
    pub overlay: bool,
    /// A wrapping header drawing reserves its visible depth above the body.
    pub avoid_body: bool,
}

impl Default for Frame {
    fn default() -> Self {
        Frame {
            h: FrameH::Left,
            h_rel: FrameRel::Column,
            v: FrameV::InLine,
            v_rel: FrameRel::Margin,
            width: None,
            from_text: 0,
            drop_lines: 0,
            in_margin: false,
            overlay: false,
            avoid_body: false,
        }
    }
}

impl Default for ParaProps {
    fn default() -> Self {
        ParaProps {
            style: 0,
            align: Align::Left,
            left: 0,
            right: 0,
            first: 0,
            before: 0,
            after: 0,
            before_is_auto: false,
            after_is_auto: false,
            contextual_spacing: false,
            line: LineSpacing::Auto,
            tabs: Vec::new(),
            page_break_before: false,
            keep_with_next: false,
            keep_together: false,
            widow_control: true,
            suppress_line_numbers: false,
            borders: Borders::default(),
            shading_color: None,
            in_table: false,
            nest: 0,
            frame: None,
            list_back: 0,
            list: None,
            word: 0,
        }
    }
}

/// The space Word's automatic spacing puts before or after a paragraph:
/// 14 pt.
pub const AUTO_SPACING: Twips = 280;

impl ParaProps {
    /// Whether the space before is Word's automatic spacing. Changing the
    /// space before to another value ends it.
    pub fn auto_before(&self) -> bool {
        self.before_is_auto && self.before == AUTO_SPACING
    }

    /// Whether the space after is Word's automatic spacing.
    pub fn auto_after(&self) -> bool {
        self.after_is_auto && self.after == AUTO_SPACING
    }

    /// Make the space before automatic, or a set value again.
    pub fn set_auto_before(&mut self, on: bool) {
        self.before_is_auto = on;
        if on {
            self.before = AUTO_SPACING;
        }
    }

    pub fn set_auto_after(&mut self, on: bool) {
        self.after_is_auto = on;
        if on {
            self.after = AUTO_SPACING;
        }
    }

    /// How many tables deep the paragraph is: 0 outside any table, 1 in an
    /// ordinary cell, 2 in a table inside a cell.
    pub fn level(&self) -> u8 {
        if self.in_table { self.nest + 1 } else { 0 }
    }

    /// Put the paragraph `level` tables deep (0 takes it out of tables).
    pub fn set_level(&mut self, level: u8) {
        self.in_table = level > 0;
        self.nest = level.saturating_sub(1);
    }

    /// Add or replace a tab stop, keeping the list sorted.
    pub fn set_tab(&mut self, tab: TabStop) {
        self.tabs.retain(|t| t.pos != tab.pos);
        let at = self.tabs.partition_point(|t| t.pos < tab.pos);
        self.tabs.insert(at, tab);
    }

    pub fn clear_tab(&mut self, pos: Twips) {
        self.tabs.retain(|t| t.pos != pos);
    }
}

/// The flat color of a percentage shading from another format: the
/// background (white if none) with black laid over it at `tenths` of a
/// percent. None when there is neither.
pub fn shading_fill(tenths: u16, color: Option<Rgb>) -> Option<Rgb> {
    if tenths == 0 {
        return color;
    }
    let keep = 1000 - u32::from(tenths.min(1000));
    let base = color.unwrap_or(Rgb(0xFF_FFFF));
    let part = |v: u8| (u32::from(v) * keep + 500) / 1000;
    Some(Rgb(part(base.r()) << 16
        | part(base.g()) << 8
        | part(base.b())))
}

#[cfg(test)]
mod tests {
    #[test]
    fn hex_colors_are_exactly_six_digits() {
        assert_eq!(Rgb::from_hex("c0ffee"), Some(Rgb(0xC0FFEE)));
        assert_eq!(Rgb::from_hex("+12345"), None);
        assert_eq!(Rgb::from_hex("12345"), None);
        assert_eq!(Rgb::from_hex("1234567"), None);
        assert_eq!(Rgb::from_hex("12 456"), None);
    }

    use super::*;

    #[test]
    fn a_percentage_shading_becomes_a_flat_color() {
        assert_eq!(shading_fill(0, None), None);
        assert_eq!(shading_fill(0, Some(Rgb(0x123456))), Some(Rgb(0x123456)));
        // 20% black on white is the old gray.
        assert_eq!(shading_fill(200, None), Some(Rgb(0xCCCCCC)));
        assert_eq!(shading_fill(1000, None), Some(Rgb::BLACK));
        // 50% black over pure red.
        assert_eq!(shading_fill(500, Some(Rgb(0xFF0000))), Some(Rgb(0x800000)));
    }

    #[test]
    fn tabs_stay_sorted_and_unique() {
        let mut p = ParaProps::default();
        for pos in [2880, 720, 1440, 720] {
            p.set_tab(TabStop {
                pos,
                ..Default::default()
            });
        }
        let at: Vec<_> = p.tabs.iter().map(|t| t.pos).collect();
        assert_eq!(at, [720, 1440, 2880]);
        p.clear_tab(1440);
        assert_eq!(p.tabs.len(), 2);
    }

    #[test]
    fn a_border_line_is_as_thick_as_it_says_or_as_its_style() {
        let line = |style, width| BorderLine {
            style,
            width,
            ..Default::default()
        };
        assert_eq!(line(BorderStyle::Single, 0).points(), 1.0);
        assert_eq!(line(BorderStyle::Thick, 0).points(), 2.0);
        assert_eq!(line(BorderStyle::Double, 0).points(), 3.0);
        assert_eq!(line(BorderStyle::Single, 12).points(), 1.5);
        assert_eq!(line(BorderStyle::Double, 16).points(), 6.0);
        assert_eq!(line(BorderStyle::None, 12).points(), 0.0);
        assert_eq!(line(BorderStyle::Single, 200).points(), 12.0, "capped");
        assert_eq!(line(BorderStyle::ThinThickSmallGap, 24).points(), 4.5);
        assert_eq!(line(BorderStyle::ThinThickThinLargeGap, 8).points(), 5.0);
    }

    #[test]
    fn thin_thick_lines_have_words_strokes_and_gaps() {
        // Word 16.115's PDFs, for lines that name 3 pt and 1/2 pt.
        let strokes = |style: BorderStyle, eighths| {
            let line = BorderLine {
                style,
                width: eighths,
                ..Default::default()
            };
            style.strokes(line.points()).as_slice().to_vec()
        };
        assert_eq!(
            strokes(BorderStyle::ThinThickSmallGap, 24),
            [(0.0, 3.0), (3.75, 0.75)]
        );
        assert_eq!(
            strokes(BorderStyle::ThickThinSmallGap, 4),
            [(0.0, 0.75), (1.5, 0.5)]
        );
        assert_eq!(
            strokes(BorderStyle::ThinThickThinMediumGap, 24),
            [(0.0, 1.5), (3.0, 3.0), (7.5, 1.5)]
        );
        assert_eq!(
            strokes(BorderStyle::ThinThickLargeGap, 24),
            [(0.0, 1.5), (4.5, 0.75)]
        );
        assert_eq!(
            strokes(BorderStyle::ThinThickThinLargeGap, 4),
            [(0.0, 0.75), (1.25, 1.5), (3.25, 0.75)]
        );
        assert_eq!(strokes(BorderStyle::Double, 8), [(0.0, 1.0), (2.0, 1.0)]);
        assert_eq!(strokes(BorderStyle::Single, 12), [(0.0, 1.5)]);
    }

    #[test]
    fn thin_thick_lines_keep_their_docx_names() {
        for style in BorderStyle::THIN_THICK {
            assert_eq!(BorderStyle::from_docx_name(style.docx_name()), Some(style));
        }
    }

    #[test]
    fn naming_the_styles_own_width_names_none() {
        let mut l = BorderLine {
            style: BorderStyle::Thick,
            ..Default::default()
        };
        l.set_width(16);
        assert_eq!(l.width, 0);
        l.set_width(40);
        assert_eq!(l.width, 40);
        l.set_width(-5);
        assert_eq!(l.width, 0);
    }

    #[test]
    fn default_text_is_12_point() {
        assert_eq!(CharProps::default().points(), 12);
    }
}
