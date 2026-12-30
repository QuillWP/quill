//! Writing Rich Text Format, in the dialect the original wrote and every word
//! processor since reads.

use quill_core::character_styles::CharacterFormat;
use quill_core::document::SavedView;
use quill_core::numbering::{LevelAlign, LevelSuffix, ListKind, ListLabel, ListLevel};
use quill_core::para::{Mark, Paragraph, chars};
use quill_core::props::{
    Align, BorderLine, BorderStyle, CharProps, HIGHLIGHTS, LineSpacing, ParaProps, Rgb, RowHeight,
    RowProps, TabAlign, TabLeader, Underline, VMerge,
};
use quill_core::{Document, StoryId};
use std::fmt::Write as _;

/// Text with RTF's special characters escaped; anything outside ASCII as
/// `\uN?` so any reader gets the right character.
fn text(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '{' => out.push_str("\\{"),
            '}' => out.push_str("\\}"),
            chars::TAB => out.push_str("\\tab "),
            chars::LINE_BREAK => out.push_str("\\line "),
            chars::PAGE_BREAK => out.push_str("\\page "),
            chars::COLUMN_BREAK => out.push_str("\\column "),
            chars::NONBREAKING_SPACE => out.push_str("\\~"),
            chars::OPTIONAL_HYPHEN => out.push_str("\\-"),
            chars::NONBREAKING_HYPHEN => out.push_str("\\_"),
            chars::FIELD_PAGE => out.push_str("\\chpgn "),
            chars::FIELD_DATE => out.push_str("\\chdate "),
            chars::FIELD_PAGES => out.push_str("{\\field{\\*\\fldinst NUMPAGES}{\\fldrslt 1}}"),
            chars::FIELD_TIME => out.push_str("\\chtime "),
            chars::OBJECT => {}
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            c if c.is_ascii_control() => {}
            c => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    let _ = write!(out, "\\u{}?", *unit as i16);
                }
            }
        }
    }
}

/// A font name is table data, not document text. Keep control characters as
/// Unicode escapes so they cannot disappear and join the text on either side
/// into the name of a different font.
fn font_name(out: &mut String, s: &str) {
    for c in s.chars() {
        if c.is_ascii_control() {
            let _ = write!(out, "\\u{}?", c as i16);
        } else {
            let mut buf = [0; 4];
            text(out, c.encode_utf8(&mut buf));
        }
    }
}

/// The tables runs refer to by number: colors, and the authors of
/// tracked changes (`\\revtbl`, where 0 is "Unknown").
struct Tables {
    colors: Vec<Rgb>,
    authors: Vec<String>,
    /// Where each comment's text starts and ends in the main text.
    comments: crate::docx::write::CommentEdges,
    /// Each annotation's place among the annotation marks, for Word's
    /// `\\atnparent`.
    atn_order: std::collections::HashMap<u32, usize>,
}

impl Tables {
    /// `{\\*\\atrfstart N}` or `{\\*\\atrfend N}` for the comments whose
    /// text starts or ends at `at` (paragraph, offset) of the main text.
    fn comment_marks(&self, out: &mut String, at: Option<(usize, usize)>, start: bool) {
        let Some(at) = at else {
            return;
        };
        let map = if start {
            &self.comments.starts
        } else {
            &self.comments.ends
        };
        let word = if start { "atrfstart" } else { "atrfend" };
        for id in map.get(&at).into_iter().flatten() {
            let _ = write!(out, "{{\\*\\{word} {id}}}");
        }
    }
}

impl Tables {
    /// Index in the color table; 0 is "auto".
    fn index(&self, c: Rgb) -> usize {
        self.colors
            .iter()
            .position(|&x| x == c)
            .map_or(0, |i| i + 1)
    }

    /// Index in the color table of the color behind text; 0 is none.
    fn highlight(&self, c: Option<Rgb>) -> usize {
        c.map_or(0, |c| self.index(c))
    }

    /// Index in the revision table.
    fn author(&self, name: &str) -> usize {
        self.authors.iter().position(|a| a == name).unwrap_or(0)
    }
}

fn chp(out: &mut String, c: &CharProps, tables: &Tables) {
    // Most text has no highlight, and saying nothing says so.
    let highlight = if c.highlight.is_some() {
        0
    } else {
        CharacterFormat::HIGHLIGHT
    };
    character_values(out, c, CharacterFormat::ALL & !highlight, tables);
    revision_words(out, c, tables);
}

fn character_values(out: &mut String, c: &CharProps, mask: u16, tables: &Tables) {
    if mask & CharacterFormat::FONT != 0 {
        let _ = write!(out, "\\f{}", c.font);
    }
    if mask & CharacterFormat::SIZE != 0 {
        let _ = write!(out, "\\fs{}", c.size);
    }
    for (on, word, bit) in [
        (c.bold, "\\b", CharacterFormat::BOLD),
        (c.italic, "\\i", CharacterFormat::ITALIC),
        (c.strike, "\\strike", CharacterFormat::STRIKE),
        (c.small_caps, "\\scaps", CharacterFormat::SMALL_CAPS),
        (c.all_caps, "\\caps", CharacterFormat::ALL_CAPS),
        (c.hidden, "\\v", CharacterFormat::HIDDEN),
    ] {
        if mask & bit != 0 {
            out.push_str(word);
            if !on {
                out.push('0');
            }
        }
    }
    if mask & CharacterFormat::UNDERLINE != 0 {
        out.push_str(match c.underline {
            Underline::None => "\\ulnone",
            Underline::Single => "\\ul",
            Underline::Word => "\\ulw",
            Underline::Double => "\\uldb",
            Underline::Dotted => "\\uld",
        });
    }
    if mask & CharacterFormat::COLOR != 0 {
        let _ = write!(out, "\\cf{}", tables.index(c.color));
    }
    if mask & CharacterFormat::POSITION != 0 {
        let _ = write!(out, "\\up{}", crate::half_points(c.position));
    }
    if mask & CharacterFormat::SPACING != 0 {
        let _ = write!(out, "\\expndtw{}", c.spacing);
    }
    if mask & CharacterFormat::SCRIPT != 0 {
        out.push_str(script_word(c.script));
    }
    if mask & CharacterFormat::HIGHLIGHT != 0 {
        highlight_words(out, c, tables);
    }
}

/// The color behind text: shading, which can be any color, and Word's
/// highlighter for the colors it has.
fn highlight_words(out: &mut String, c: &CharProps, tables: &Tables) {
    let at = tables.highlight(c.highlight);
    let marker = HIGHLIGHTS.iter().any(|(_, _, h)| c.highlight == Some(*h));
    let _ = write!(
        out,
        "\\chcbpat{at}\\highlight{}",
        if marker { at } else { 0 }
    );
}

/// RTF's word for a superscript, subscript or neither.
fn script_word(script: quill_core::Script) -> &'static str {
    match script {
        quill_core::Script::None => "\\nosupersub",
        quill_core::Script::Super => "\\super",
        quill_core::Script::Sub => "\\sub",
    }
}

fn run_chp(out: &mut String, doc: &Document, _p: &Paragraph, c: &CharProps, tables: &Tables) {
    if doc.styles.character(c.character_style).is_none() {
        chp(out, c, tables);
        return;
    }
    let _ = write!(
        out,
        "\\cs{}",
        doc.styles.styles.len() + c.character_style as usize
    );
    // RTF readers may treat the preceding plain reset as direct formatting.
    // Write the resolved appearance as well as the named style, then retain
    // Quill's direct-field mask separately for editable round trips.
    character_values(
        out,
        c,
        quill_core::character_styles::CharacterFormat::ALL,
        tables,
    );
    let _ = write!(out, "\\quillchardirect{}", c.direct_format);
    revision_words(out, c, tables);
}

fn revision_words(out: &mut String, c: &CharProps, tables: &Tables) {
    if let Some(r) = quill_core::revision::get(c.rev) {
        if let Some(by) = &r.inserted {
            let _ = write!(
                out,
                "\\revised\\revauth{}\\revdttm{}",
                tables.author(&by.author),
                dttm(&by.date)
            );
        }
        if let Some(by) = &r.deleted {
            let _ = write!(
                out,
                "\\deleted\\revauthdel{}\\revdttmdel{}",
                tables.author(&by.author),
                dttm(&by.date)
            );
        }
        if let Some((by, old)) = &r.formatted {
            // Word's form: the earlier format's values over the current
            // ones, each given outright, then who changed it.
            let (auth, date) = (tables.author(&by.author), dttm(&by.date));
            let _ = write!(out, "\\crauth{auth}\\crdate{date} {{\\*\\oldcprops ");
            explicit_chp(out, old, tables);
            let _ = write!(out, "\\crauth{auth}\\crdate{date} }}");
            // After a group, a space would be text.
            return;
        }
    }
    out.push(' ');
}

/// Every character format value written outright, off ones included,
/// so it reads the same over any format.
fn explicit_chp(out: &mut String, c: &CharProps, tables: &Tables) {
    let _ = write!(out, "\\f{}\\fs{}", c.font, c.size);
    for (on, word) in [
        (c.bold, "\\b"),
        (c.italic, "\\i"),
        (c.strike, "\\strike"),
        (c.small_caps, "\\scaps"),
        (c.all_caps, "\\caps"),
        (c.hidden, "\\v"),
    ] {
        out.push_str(word);
        if !on {
            out.push('0');
        }
    }
    out.push_str(match c.underline {
        Underline::None => "\\ulnone",
        Underline::Single => "\\ul",
        Underline::Word => "\\ulw",
        Underline::Double => "\\uldb",
        Underline::Dotted => "\\uld",
    });
    let _ = write!(out, "\\cf{}", tables.index(c.color));
    highlight_words(out, c, tables);
    let shift = crate::half_points(c.position);
    if shift < 0 {
        let _ = write!(out, "\\dn{}", -shift);
    } else {
        let _ = write!(out, "\\up{shift}");
    }
    if c.script != quill_core::Script::None {
        out.push_str(script_word(c.script));
    }
    let _ = write!(out, "\\expndtw{}", c.spacing);
}

/// A tracked change's date in RTF's packed form: minutes, hours, day,
/// month, years since 1900 and weekday in one number. 0 when there is no
/// date.
pub(crate) fn dttm(date: &str) -> i32 {
    let num = |r: std::ops::Range<usize>| date.get(r).and_then(|s| s.parse::<i64>().ok());
    let (Some(y), Some(mo), Some(d)) = (num(0..4), num(5..7), num(8..10)) else {
        return 0;
    };
    let (h, mi) = (num(11..13).unwrap_or(0), num(14..16).unwrap_or(0));
    if !(1900..=2411).contains(&y) || !(1..=12).contains(&mo) || !(1..=31).contains(&d) {
        return 0;
    }
    let weekday = (quill_core::revision::days_from_civil(y, mo as u32, d as u32) + 4).rem_euclid(7);
    let packed = mi.clamp(0, 59)
        | h.clamp(0, 23) << 6
        | d << 11
        | mo << 16
        | (y - 1900) << 20
        | weekday << 29;
    packed as u32 as i32
}

fn border(out: &mut String, side: &str, b: &BorderLine, tables: &Tables) {
    if b.style != BorderStyle::None {
        let _ = write!(out, "\\brdr{side}");
        border_words(out, b, tables);
    }
}

/// A line's style, width, space and color.
fn border_words(out: &mut String, b: &BorderLine, tables: &Tables) {
    let kind = match b.style {
        BorderStyle::None => return,
        BorderStyle::Dotted => "brdrdot",
        BorderStyle::Dashed => "brdrdash",
        BorderStyle::Hairline => "brdrhair",
        BorderStyle::Single => "brdrs",
        BorderStyle::Thick => "brdrth",
        BorderStyle::Double => "brdrdb",
        style => super::thin_thick_word(style).unwrap_or("brdrdb"),
    };
    // Eighths of a point to twips.
    let width = i32::from(b.eighths()) * 5 / 2;
    let _ = write!(out, "\\{kind}\\brdrw{width}\\brsp{}", b.space);
    let color = tables.index(b.color);
    if color > 0 {
        let _ = write!(out, "\\brdrcf{color}");
    }
}

/// A cell's own padding. Word has the left and top the other way round from
/// their names: `\clpadt` is the left and `\clpadl` the top.
fn cell_padding_words(out: &mut String, pad: &quill_core::CellPad) {
    for (side, value) in [
        ("t", pad.left),
        ("l", pad.top),
        ("b", pad.bottom),
        ("r", pad.right),
    ] {
        if let Some(value) = value {
            let _ = write!(out, "\\clpad{side}{value}\\clpadf{side}3");
        }
    }
}

/// A floating table's place, in RTF's table position words.
fn table_float(out: &mut String, f: &quill_core::props::TableFloat) {
    use quill_core::{FrameH, FrameRel, FrameV};
    out.push_str(match f.h_rel {
        FrameRel::Column => "\\tphcol",
        FrameRel::Margin => "\\tphmrg",
        FrameRel::Page => "\\tphpg",
    });
    let _ = match f.h {
        FrameH::Left => write!(out, "\\tposxl"),
        FrameH::Center => write!(out, "\\tposxc"),
        FrameH::Right => write!(out, "\\tposxr"),
        FrameH::Inside => write!(out, "\\tposxi"),
        FrameH::Outside => write!(out, "\\tposxo"),
        FrameH::At(t) => write!(out, "\\tposx{t}"),
    };
    out.push_str(match f.v_rel {
        FrameRel::Column => "\\tpvpara",
        FrameRel::Margin => "\\tpvmrg",
        FrameRel::Page => "\\tpvpg",
    });
    let _ = match f.v {
        FrameV::InLine => write!(out, "\\tposyil"),
        FrameV::Top => write!(out, "\\tposyt"),
        FrameV::Center => write!(out, "\\tposyc"),
        FrameV::Bottom => write!(out, "\\tposyb"),
        FrameV::At(t) => write!(out, "\\tposy{t}"),
    };
    let from = f.from_text;
    let _ = write!(
        out,
        "\\tdfrmtxtLeft{}\\tdfrmtxtTop{}\\tdfrmtxtRight{}\\tdfrmtxtBottom{}",
        from.left, from.top, from.right, from.bottom
    );
}

/// A frame as RTF's absolute position words.
fn frame(out: &mut String, f: &quill_core::Frame) {
    use quill_core::{FrameH, FrameRel, FrameV};
    if let Some(w) = f.width {
        let _ = write!(out, "\\absw{w}");
    }
    out.push_str(match f.h_rel {
        FrameRel::Column => "\\phcol",
        FrameRel::Margin => "\\phmrg",
        FrameRel::Page => "\\phpg",
    });
    let _ = match f.h {
        FrameH::Left => write!(out, "\\posxl"),
        FrameH::Center => write!(out, "\\posxc"),
        FrameH::Right => write!(out, "\\posxr"),
        FrameH::Inside => write!(out, "\\posxi"),
        FrameH::Outside => write!(out, "\\posxo"),
        FrameH::At(t) => write!(out, "\\posx{t}"),
    };
    out.push_str(match f.v_rel {
        FrameRel::Column => "\\pvpara",
        FrameRel::Margin => "\\pvmrg",
        FrameRel::Page => "\\pvpg",
    });
    let _ = match f.v {
        FrameV::InLine => write!(out, "\\posyil"),
        FrameV::Top => write!(out, "\\posyt"),
        FrameV::Center => write!(out, "\\posyc"),
        FrameV::Bottom => write!(out, "\\posyb"),
        FrameV::At(t) => write!(out, "\\posy{t}"),
    };
    let _ = write!(out, "\\dxfrtext{}", f.from_text);
    if f.drop_lines > 0 {
        let t = if f.in_margin { 2 } else { 1 };
        let _ = write!(out, "\\dropcapli{}\\dropcapt{t}", f.drop_lines);
    }
    // RTF has no word for a frame drawn over the text, so Quill says it
    // with its own, which other programs skip, as .docx does.
    if f.overlay {
        out.push_str("\\quilloverlay");
        if f.avoid_body {
            out.push_str("\\quillavoidbody");
        }
    }
}

/// `p` as paragraph format words. `style` is the format of the paragraph's
/// style, which a reader applies at `\\s` before these words, or None in the
/// style sheet itself.
fn pap(out: &mut String, p: &ParaProps, style: Option<&ParaProps>, tables: &Tables) {
    let _ = write!(out, "\\s{}", p.style);
    // The list and level, by the list's number in \\listoverridetable.
    if let Some(r) = p.list {
        let _ = write!(out, "\\ls{}\\ilvl{}", r.list, r.level);
    }
    if p.in_table {
        out.push_str("\\intbl");
        if p.nest > 0 {
            let _ = write!(out, "\\itap{}", p.nest + 1);
        }
    }
    if let Some(f) = &p.frame {
        frame(out, f);
    }
    out.push_str(match p.align {
        Align::Left => "\\ql",
        Align::Center => "\\qc",
        Align::Right => "\\qr",
        Align::Justify => "\\qj",
    });
    let _ = write!(
        out,
        "\\li{}\\ri{}\\fi{}\\sb{}\\sa{}",
        p.left, p.right, p.first, p.before, p.after
    );
    if p.auto_before() {
        out.push_str("\\sbauto1");
    }
    if p.auto_after() {
        out.push_str("\\saauto1");
    }
    match p.line {
        // Single spacing need not be said, unless the style says otherwise.
        LineSpacing::Auto if style.is_some_and(|s| s.line != LineSpacing::Auto) => {
            out.push_str("\\sl0\\slmult0");
        }
        LineSpacing::Auto => {}
        LineSpacing::AtLeast(t) => {
            let _ = write!(out, "\\sl{t}\\slmult0");
        }
        LineSpacing::Exactly(t) => {
            let _ = write!(out, "\\sl-{t}\\slmult0");
        }
        LineSpacing::Multiple(m) => {
            let _ = write!(out, "\\sl{m}\\slmult1");
        }
    }
    for t in &p.tabs {
        out.push_str(match t.leader {
            TabLeader::None => "",
            // RTF has no leader of another character: dots are nearest.
            TabLeader::Dots | TabLeader::Char(_) => "\\tldot",
            TabLeader::Dashes => "\\tlhyph",
            TabLeader::Underline => "\\tlul",
        });
        match t.align {
            TabAlign::Bar => {
                let _ = write!(out, "\\tb{}", t.pos);
                continue;
            }
            TabAlign::Center => out.push_str("\\tqc"),
            TabAlign::Right => out.push_str("\\tqr"),
            TabAlign::Decimal => out.push_str("\\tqdec"),
            TabAlign::Left => {}
        }
        let _ = write!(out, "\\tx{}", t.pos);
    }
    let flags = [
        (p.keep_with_next, "keepn"),
        (p.keep_together, "keep"),
        (p.page_break_before, "pagebb"),
        (p.suppress_line_numbers, "noline"),
        (p.contextual_spacing, "contextualspace"),
    ];
    let style_flags = style.map(|s| {
        [
            s.keep_with_next,
            s.keep_together,
            s.page_break_before,
            s.suppress_line_numbers,
            s.contextual_spacing,
        ]
    });
    // Every paragraph says which it is, as Word does.
    out.push_str(if p.widow_control {
        "\\widctlpar"
    } else {
        "\\nowidctlpar"
    });
    // RTF has no word to turn these off, so one the style turns on and the
    // paragraph turns off is said with a word of Quill's own, which other
    // programs skip.
    for (k, (on, word)) in flags.into_iter().enumerate() {
        if on {
            let _ = write!(out, "\\{word}");
        } else if style_flags.is_some_and(|f| f[k]) {
            let _ = write!(out, "\\quillno{word}");
        }
    }
    let b = &p.borders;
    border(out, "t", &b.top, tables);
    border(out, "b", &b.bottom, tables);
    border(out, "l", &b.left, tables);
    border(out, "r", &b.right, tables);
    border(out, "btw", &b.between, tables);
    if b.shadow && !b.is_none() {
        out.push_str("\\brdrsh");
    }
    if let Some(color) = p.shading_color {
        let _ = write!(out, "\\cbpat{}", tables.index(color));
    } else if style.is_some_and(|s| s.shading_color.is_some()) {
        out.push_str("\\cbpat0");
    }
    out.push(' ');
}

/// A picture as a `\pict` group: the file's bytes in hex, with its goal
/// size, scale and cropping.
fn pict(out: &mut String, pic: &quill_core::Picture) {
    let kind = match pic.format {
        quill_core::ImageFormat::Png => "\\pngblip",
        quill_core::ImageFormat::Jpeg => "\\jpegblip",
    };
    let (sx, sy) = pic.scale();
    let (gw, gh) = pic.natural;
    let crop = |v: i32, whole: i32| {
        (v as i64 * whole as i64 / quill_core::picture::CROP_WHOLE as i64) as i32
    };
    let c = &pic.crop;
    let _ = writeln!(
        out,
        "{{\\pict{kind}\\picw{}\\pich{}\\picwgoal{gw}\\pichgoal{gh}\\picscalex{}\\picscaley{}\\piccropl{}\\piccropt{}\\piccropr{}\\piccropb{}\\quillsizew{}\\quillsizeh{}\\quillcropl{}\\quillcropt{}\\quillcropr{}\\quillcropb{}",
        pic.pixels.0,
        pic.pixels.1,
        sx.round() as i32,
        sy.round() as i32,
        crop(c.left, gw),
        crop(c.top, gh),
        crop(c.right, gw),
        crop(c.bottom, gh),
        pic.size.0,
        pic.size.1,
        c.left,
        c.top,
        c.right,
        c.bottom,
    );
    // The description and caption as text, in groups Quill reads back. A
    // line break in them is written as \line (a bare newline is not text in
    // RTF) and read back as a newline.
    for (word, value) in [
        ("quillpicdesc", &pic.description),
        ("quillpiccap", &pic.caption),
    ] {
        if !value.is_empty() {
            let _ = write!(out, "{{\\*\\{word} ");
            text(out, &value.replace('\n', &chars::LINE_BREAK.to_string()));
            out.push_str("}\n");
        }
    }
    for (i, b) in pic.data.iter().enumerate() {
        let _ = write!(out, "{b:02x}");
        if i % 64 == 63 {
            out.push('\n');
        }
    }
    out.push('}');
}

/// A paragraph of the text, or (`in_note`) of a footnote, where a
/// reference is the note's own mark.
/// `nested` is the row of a row mark in a table inside a cell, for its
/// definition: a nested row is defined where it ends.
fn paragraph(
    out: &mut String,
    doc: &Document,
    p: &Paragraph,
    label: Option<&ListLabel>,
    tables: &Tables,
    in_note: bool,
    nested: Option<&RowProps>,
) {
    if p.mark == Mark::RowEnd {
        // The end of a row is a paragraph mark with its own format, or
        // it would take the last cell's.
        out.push_str("\\pard\\plain");
        pap(out, &p.pap, Some(&doc.styles.get(p.pap.style).pap), tables);
        out.push_str("\\plain");
        run_chp(out, doc, p, &p.mark_chp, tables);
        match nested {
            // Programs that cannot nest tables read the group after it.
            Some(row) => {
                out.push_str("{\\*\\nesttableprops");
                row_definition(out, row, tables);
                out.push_str("\\nestrow}{\\nonesttables\\par}\n");
            }
            None => out.push_str("\\row\n"),
        }
        return;
    }
    if let Some(label) = label {
        list_text(out, label, tables);
    }
    out.push_str("\\pard\\plain");
    pap(out, &p.pap, Some(&doc.styles.get(p.pap.style).pap), tables);
    // A hyperlink is a HYPERLINK field whose result holds its runs.
    let mut link = 0;
    let main = crate::docx::write::main_index(doc, p);
    for (s, e, c) in p.run_bounds() {
        tables.comment_marks(out, main.map(|i| (i, s)), true);
        if c.link != link {
            if link != 0 {
                out.push_str("}}");
            }
            link = c.link;
            if let Some(l) = quill_core::link::get(link) {
                let mut instr = format!(
                    " HYPERLINK \"{}\" ",
                    crate::docx::write::field_quote(&l.url)
                );
                if l.new_window {
                    instr.push_str("\\t \"_blank\" ");
                }
                out.push_str("{\\field{\\*\\fldinst {");
                text(out, &instr);
                out.push_str("}}{\\fldrslt ");
            } else {
                link = 0;
            }
        }
        out.push('{');
        run_chp(out, doc, p, c, tables);
        let run = &p.text[s..e];
        match doc
            .picture(c.object)
            .filter(|_| run.contains(chars::OBJECT))
        {
            // Only .docx can hold what floats over the text.
            Some(pic) if pic.is_floating_mark() => {}
            Some(pic) => {
                // The picture's own link is a field around it, unless its
                // run is already inside one.
                let own = link == 0 && !pic.link.is_empty();
                for _ in run.chars() {
                    if own {
                        out.push_str("{\\field{\\*\\fldinst {");
                        text(
                            out,
                            &format!(
                                " HYPERLINK \"{}\" ",
                                crate::docx::write::field_quote(&pic.link)
                            ),
                        );
                        out.push_str("}}{\\fldrslt ");
                    }
                    pict(out, pic);
                    if own {
                        out.push_str("}}");
                    }
                }
            }
            None if run.contains([chars::FOOTNOTE, chars::ANNOTATION]) => {
                let mut from = 0;
                for (k, ch) in run.char_indices() {
                    if ch != chars::FOOTNOTE && ch != chars::ANNOTATION {
                        continue;
                    }
                    text(out, &run[from..k]);
                    if ch == chars::FOOTNOTE {
                        note_ref(out, doc, c.object, tables, in_note);
                    } else {
                        annotation_ref(out, doc, c.object, tables, in_note);
                    }
                    from = k + ch.len_utf8();
                }
                text(out, &run[from..]);
            }
            None => text(out, run),
        }
        out.push('}');
        tables.comment_marks(out, main.map(|i| (i, e)), false);
    }
    if link != 0 {
        out.push_str("}}");
    }
    // The mark's own format goes just before it.
    out.push_str("\\plain");
    run_chp(out, doc, p, &p.mark_chp, tables);
    out.push_str(match p.mark {
        Mark::CellEnd if p.pap.nest > 0 => "\\nestcell\n",
        Mark::CellEnd => "\\cell\n",
        Mark::SectionBreak => "\\sect\n",
        _ => "\\par\n",
    });
}

/// A footnote reference: `\\chftn` (or the note's own mark), and in the
/// text the note itself as a `\\footnote` group.
fn note_ref(out: &mut String, doc: &Document, id: u32, tables: &Tables, in_note: bool) {
    match doc.note_marks.get(&id) {
        Some(m) => text(out, m),
        None => out.push_str("\\chftn "),
    }
    if in_note {
        return;
    }
    out.push_str("{\\footnote");
    if let Some(r) = doc.note_ranges().get(&id) {
        story(out, doc, &doc.notes.paras[r.clone()], tables, true);
    }
    out.push('}');
}

/// An annotation mark: who wrote it, `\chatn`, and in the text the
/// annotation itself as an `\annotation` group.
fn annotation_ref(out: &mut String, doc: &Document, id: u32, tables: &Tables, in_note: bool) {
    if in_note {
        out.push_str("\\chatn ");
        return;
    }
    let info = doc.annotation_info.get(&id).cloned().unwrap_or_default();
    out.push_str("{\\*\\atnid ");
    text(out, &info.initials);
    out.push_str("}{\\*\\atnauthor ");
    text(out, &info.author);
    out.push_str("}{\\*\\quillatndate ");
    text(out, &info.date);
    out.push('}');
    // Quill's own reply link names the parent; Word's (below) counts back.
    // Resolved state is Quill's alone: Word's RTF has none.
    if let Some(parent) = info.parent {
        let _ = write!(out, "{{\\*\\quillatnparent {parent}}}");
    }
    if info.done {
        out.push_str("{\\*\\quillatndone}");
    }
    let _ = write!(out, "\\chatn {{\\*\\annotation{{\\*\\atnref {id}}}");
    // Word's date, packed to the minute, and its reply link: how many
    // annotations back the parent is, as Word writes them.
    let packed = dttm(&info.date);
    if packed != 0 {
        let _ = write!(out, "{{\\*\\atndate {packed}}}");
    }
    if let Some(parent) = info.parent
        && let (Some(me), Some(them)) = (tables.atn_order.get(&id), tables.atn_order.get(&parent))
        && them < me
    {
        let _ = write!(out, "{{\\*\\atnparent -{}}}", me - them);
    }
    if let Some(r) = doc.annotation_ranges().get(&id) {
        let paras = crate::export::annotation_paras(&doc.annotations.paras[r.clone()]);
        story(out, doc, &paras, tables, true);
        // Word ends an annotation's text without a \\par, and reads one
        // there as another, empty, paragraph.
        if out.ends_with("\\par\n") {
            out.truncate(out.len() - "\\par\n".len());
        }
    }
    out.push('}');
}

/// A section's settings, after `\sectd` resets them. `landscape` marks a
/// page wider than it is tall, which Word reads its orientation from.
fn section(out: &mut String, s: &quill_core::SectionProps, landscape: bool) {
    use quill_core::{PageNumberFormat as F, SectionStart as S};
    out.push_str(match s.start {
        S::NoBreak => "\\sectd\\sbknone",
        S::NewColumn => "\\sectd\\sbkcol",
        S::NewPage => "\\sectd\\sbkpage",
        S::EvenPage => "\\sectd\\sbkeven",
        S::OddPage => "\\sectd\\sbkodd",
    });
    let _ = write!(
        out,
        "\\cols{}\\colsx{}\\headery{}\\footery{}",
        s.columns.max(1),
        s.column_spacing,
        s.header_from_top,
        s.footer_from_bottom
    );
    // A section's own margins. Negative top and bottom are exact, as in
    // \\margt and \\margb.
    if let Some(m) = s.margins {
        let _ = write!(
            out,
            "\\marglsxn{}\\margrsxn{}\\margtsxn{}\\margbsxn{}\\guttersxn{}",
            m.left, m.right, m.top, m.bottom, m.gutter
        );
    }
    out.push_str(match s.page_number_format {
        F::Arabic => "\\pgndec",
        F::UpperRoman => "\\pgnucrm",
        F::LowerRoman => "\\pgnlcrm",
        F::UpperLetter => "\\pgnucltr",
        F::LowerLetter => "\\pgnlcltr",
    });
    if s.restart_page_numbers {
        out.push_str("\\pgnrestart");
        if s.page_number_start != 1 {
            let _ = write!(out, "\\pgnstarts{}", s.page_number_start);
        }
    }
    if s.margin_page_numbers {
        let _ = write!(
            out,
            "\\pgnx{}\\pgny{}",
            s.page_number_from_right, s.page_number_from_top
        );
    }
    if landscape {
        out.push_str("\\lndscpsxn");
    }
    if s.different_first_page {
        out.push_str("\\titlepg");
    }
    if s.line_numbers != quill_core::LineNumbering::Off {
        let _ = write!(out, "\\linemod{}", s.line_count_by.max(1));
        if let Some(t) = s.line_from_text {
            let _ = write!(out, "\\linex{t}");
        }
        out.push_str(match s.line_numbers {
            quill_core::LineNumbering::ByPage => "\\lineppage",
            quill_core::LineNumbering::BySection => "\\linerestart",
            _ => "\\linecont",
        });
    }
    out.push('\n');
}

fn border_style(style: BorderStyle) -> u8 {
    match style {
        BorderStyle::None => 0,
        BorderStyle::Dotted => 1,
        BorderStyle::Hairline => 2,
        BorderStyle::Single => 3,
        BorderStyle::Thick => 4,
        BorderStyle::Double => 5,
        BorderStyle::Dashed => 6,
        style => crate::native::thin_thick_code(style),
    }
}

/// The row's standard RTF start: `\trowd`, cell spacing, header and keep
/// words, float position, cell spacing and the outline around spaced cells.
fn write_row_setup(out: &mut String, row: &RowProps, tables: &Tables, trrh: i32) {
    let _ = write!(
        out,
        "\\trowd\\trgaph{}\\trleft{}\\trrh{}{}",
        row.gap / 2,
        row.indent - row.gap / 2,
        trrh,
        match row.align {
            Align::Center => "\\trqc",
            Align::Right => "\\trqr",
            _ => "\\trql",
        }
    );
    if row.repeat_header {
        out.push_str("\\trhdr");
    }
    if row.keep_whole {
        out.push_str("\\trkeep");
    }
    if let Some(float) = &row.float {
        table_float(out, float);
    }
    // Cell spacing, the same on every side, and the outline round the
    // cells it sets apart.
    if row.cell_spacing > 0 {
        for side in ["l", "t", "b", "r"] {
            let _ = write!(out, "\\trspd{side}{}\\trspdf{side}3", row.cell_spacing);
        }
        let o = &row.outline;
        for (word, line) in [
            ("t", &o.top),
            ("l", &o.left),
            ("b", &o.bottom),
            ("r", &o.right),
        ] {
            if !line.is_none() {
                let _ = write!(out, "\\trbrdr{word}");
                border_words(out, line, tables);
            }
        }
    }
    // Padding above and below the text, in the standard words other
    // programs read; `\quillpad` below carries the rest.
    if row.spacing.pad_top > 0 {
        let _ = write!(out, "\\trpaddt{}\\trpaddft3", row.spacing.pad_top);
    }
    if row.spacing.pad_bottom > 0 {
        let _ = write!(out, "\\trpaddb{}\\trpaddfb3", row.spacing.pad_bottom);
    }
}

/// The standard `\clcbpat`, merge, alignment, border and padding words for
/// every cell, each ending in its `\cellx` edge.
fn write_row_cells(out: &mut String, row: &RowProps, tables: &Tables) {
    let mut edge = row.indent.saturating_sub(row.gap / 2);
    for cell in &row.cells {
        edge = edge.saturating_add(cell.width);
        if let Some(color) = cell.shading_color {
            let _ = write!(out, "\\clcbpat{}", tables.index(color));
        }
        match cell.vmerge {
            VMerge::None => {}
            VMerge::Restart => out.push_str("\\clvmgf"),
            VMerge::Continue => out.push_str("\\clvmrg"),
        }
        match cell.valign {
            quill_core::props::VAlign::Top => {}
            quill_core::props::VAlign::Center => out.push_str("\\clvertalc"),
            quill_core::props::VAlign::Bottom => out.push_str("\\clvertalb"),
        }
        if cell.hide_mark {
            out.push_str("\\clhidemark");
        }
        for (word, line) in [
            ("t", &cell.borders.top),
            ("b", &cell.borders.bottom),
            ("l", &cell.borders.left),
            ("r", &cell.borders.right),
        ] {
            if !line.is_none() {
                let _ = write!(out, "\\clbrdr{word}");
                border_words(out, line, tables);
            }
        }
        cell_padding_words(out, &cell.pad);
        let _ = write!(out, "\\cellx{edge}");
    }
}

/// The ignorable `\quillrow` record: exact row geometry and every cell's
/// border, shading, vertical alignment, merge and width details.
fn write_quill_row(
    out: &mut String,
    row: &RowProps,
    height_kind: i32,
    height: i32,
    alignment: i32,
) {
    let _ = write!(
        out,
        "{{\\*\\quillrow {},{},{height_kind},{height},{alignment}",
        row.gap, row.indent
    );
    for cell in &row.cells {
        let _ = write!(out, "|{},{}", cell.width, u8::from(cell.borders.shadow));
        for line in [
            &cell.borders.top,
            &cell.borders.bottom,
            &cell.borders.left,
            &cell.borders.right,
            &cell.borders.between,
        ] {
            let _ = write!(out, ",{},{}", border_style(line.style), line.space);
        }
        // The 13th number, vertical alignment, is left out when Top
        // unless a 14th, the vertical merge, follows it.
        let valign = match cell.valign {
            quill_core::props::VAlign::Top => 0,
            quill_core::props::VAlign::Center => 1,
            quill_core::props::VAlign::Bottom => 2,
        };
        let vmerge = match cell.vmerge {
            VMerge::None => 0,
            VMerge::Restart => 1,
            VMerge::Continue => 2,
        };
        if valign != 0 || vmerge != 0 {
            let _ = write!(out, ",{valign}");
        }
        if vmerge != 0 {
            let _ = write!(out, ",{vmerge}");
        }
        // Then the lines' colors, when any is not black.
        let b = &cell.borders;
        let lines = [&b.top, &b.bottom, &b.left, &b.right, &b.between];
        if lines.iter().any(|l| l.color != Rgb::BLACK) {
            let colors: Vec<String> = lines.iter().map(|l| l.color.0.to_string()).collect();
            let _ = write!(out, ";{}", colors.join(","));
        }
        if let Some(color) = cell.shading_color {
            let _ = write!(out, ":{}", color.0);
        }
        // Last, the lines' own widths, when any names one.
        if lines.iter().any(|l| l.width != 0) {
            let widths: Vec<String> = lines.iter().map(|l| l.width.to_string()).collect();
            let _ = write!(out, "!{}", widths.join(","));
        }
    }
    out.push_str("}\n");
}

/// The ignorable `\quillpad` record, when a cell has its own padding or
/// the table keeps room above and below.
fn write_row_padding(out: &mut String, row: &RowProps) {
    let spacing = row.spacing;
    let any_pad = row
        .cells
        .iter()
        .any(|c| c.pad != quill_core::CellPad::default());
    if any_pad || spacing != quill_core::props::TableSpacing::default() {
        let _ = write!(
            out,
            "{{\\*\\quillpad {},{},{},{}",
            spacing.pad_top, spacing.pad_bottom, spacing.before, spacing.after
        );
        for cell in &row.cells {
            let side = |t: Option<i32>| t.map_or("-".to_string(), |t| t.to_string());
            let p = &cell.pad;
            let _ = write!(
                out,
                "|{},{},{},{}",
                side(p.left),
                side(p.top),
                side(p.right),
                side(p.bottom)
            );
        }
        out.push_str("}\n");
    }
}

/// The table's alternative text, which RTF has no words of its own for.
fn write_row_alt(out: &mut String, row: &RowProps) {
    if let Some(alt) = &row.alt {
        for (word, value) in [
            ("quilltbltitle", &alt.title),
            ("quilltbldesc", &alt.description),
        ] {
            if !value.is_empty() {
                let _ = write!(out, "{{\\*\\{word} ");
                text(out, &value.replace('\n', &chars::LINE_BREAK.to_string()));
                out.push_str("}\n");
            }
        }
    }
}

/// Standard RTF row geometry, plus an ignorable exact Quill record for the
/// cell border/shading details that older RTF readers vary in interpreting.
fn row_definition(out: &mut String, row: &RowProps, tables: &Tables) {
    let (height_kind, height, trrh) = match row.height {
        RowHeight::Auto => (0, 0, 0),
        RowHeight::AtLeast(h) => (1, h, h),
        RowHeight::Exactly(h) => (2, h, -h),
    };
    let alignment = match row.align {
        Align::Left | Align::Justify => 0,
        Align::Center => 1,
        Align::Right => 2,
    };
    write_row_setup(out, row, tables, trrh);
    write_row_cells(out, row, tables);
    write_quill_row(out, row, height_kind, height, alignment);
    write_row_padding(out, row);
    write_row_alt(out, row);
}

/// Before the first paragraph of a table row, the row's definition. A
/// table inside a cell has its rows defined where they end instead.
fn row_start(out: &mut String, doc: &Document, paras: &[Paragraph], i: usize, tables: &Tables) {
    let starts_row = i == 0
        || paras[i - 1].pap.level() == 0
        || (paras[i - 1].mark == Mark::RowEnd && paras[i - 1].pap.level() == 1);
    if paras[i].pap.level() >= 1
        && starts_row
        && let Some(row) = quill_core::table::row_at_level(paras, i, 1)
    {
        let props = quill_core::table::row_props_merged(paras, &row, doc.props.text_width());
        row_definition(out, &props, tables);
    }
}

/// The row a nested row's end mark closes, for its definition.
fn nested_row(doc: &Document, paras: &[Paragraph], i: usize) -> Option<RowProps> {
    let p = &paras[i];
    if p.mark != Mark::RowEnd || p.pap.nest == 0 {
        return None;
    }
    let row = quill_core::table::row_at_level(paras, i, p.pap.level())?;
    Some(quill_core::table::row_props_merged(
        paras,
        &row,
        doc.props.text_width(),
    ))
}

/// The paragraphs of a header, footer, note or annotation, with their
/// tables' rows defined as in the main text.
/// A list paragraph's number as text (`\\listtext`), for programs that
/// do not keep lists. Those that do, Quill included, drop it.
fn list_text(out: &mut String, label: &ListLabel, tables: &Tables) {
    out.push_str("{\\listtext\\pard\\plain");
    chp(out, &label.chp, tables);
    out.push(' ');
    text(out, &label.text);
    text(
        out,
        match label.suffix {
            LevelSuffix::Tab => "\t",
            LevelSuffix::Space => " ",
            LevelSuffix::Nothing => "",
        },
    );
    out.push('}');
}

/// `\\levelnfc`: a level's number format, from the name .docx gives it.
fn number_format_code(format: &str) -> u8 {
    match format {
        "upperRoman" => 1,
        "lowerRoman" => 2,
        "upperLetter" | "upperAlphabetic" => 3,
        "lowerLetter" | "lowerAlphabetic" => 4,
        "ordinal" => 5,
        "cardinalText" => 6,
        "ordinalText" => 7,
        "decimalZero" => 22,
        "bullet" => 23,
        "none" => 255,
        _ => 0,
    }
}

/// One level of a list definition (`\\listlevel`). Its text is a count
/// and then the text, each `%1` to `%9` as the character 0 to 8, and
/// `\\levelnumbers` says where those are.
fn list_level(out: &mut String, l: &ListLevel, tables: &Tables) {
    let nfc = number_format_code(&l.format);
    let jc = match l.align {
        LevelAlign::Start => 0,
        LevelAlign::Center => 1,
        LevelAlign::End => 2,
    };
    let follow = match l.suffix {
        LevelSuffix::Tab => 0,
        LevelSuffix::Space => 1,
        LevelSuffix::Nothing => 2,
    };
    let _ = write!(
        out,
        "{{\\listlevel\\levelnfc{nfc}\\levelnfcn{nfc}\\leveljc{jc}\\leveljcn{jc}\\levelfollow{follow}\\levelstartat{}",
        l.start
    );
    if l.restart == Some(0) {
        out.push_str("\\levelnorestart1");
    }
    if l.legal {
        out.push_str("\\levellegal1");
    }
    let mut body = String::new();
    let mut numbers = String::new();
    let mut count = 0usize;
    let mut chars = l.text.chars().peekable();
    while let Some(c) = chars.next() {
        if count >= 255 {
            break;
        }
        if c == '%'
            && let Some(n) = chars
                .peek()
                .and_then(|d| d.to_digit(10))
                .filter(|n| (1..=9).contains(n))
        {
            chars.next();
            count += 1;
            let _ = write!(body, "\\'{:02x}", n - 1);
            let _ = write!(numbers, "\\'{count:02x}");
            continue;
        }
        let units = c.len_utf16();
        if count + units > 255 {
            break;
        }
        count += units;
        match c {
            ';' => body.push_str("\\'3b"),
            c => text(&mut body, &c.to_string()),
        }
    }
    let _ = write!(
        out,
        "\\levelspace0\\levelindent0{{\\leveltext\\'{count:02x}{body};}}{{\\levelnumbers{numbers};}}"
    );
    character_values(out, &l.chp.props, l.chp.mask, tables);
    let _ = write!(out, " \\fi{}\\li{}\\lin{}", -l.hanging, l.left, l.left);
    if let Some(tab) = l.tab {
        let _ = write!(out, "\\jclisttab\\tx{tab}");
    }
    out.push('}');
}

/// The document's lists: their definitions in `\\listtable`, by
/// `\\listid`, and the lists themselves in `\\listoverridetable`, which
/// paragraphs name with `\\ls`. A list that replaces whole levels of its
/// definition gets a definition of its own with those levels, since RTF
/// readers do not take level formats from an override.
fn list_tables(out: &mut String, doc: &Document, tables: &Tables) {
    let numbering = &doc.styles.numbering;
    if numbering.lists.is_empty() {
        return;
    }
    let mut definitions: Vec<(u32, &str, ListKind, Vec<ListLevel>)> = numbering
        .definitions
        .iter()
        .map(|d| (d.template, d.name.as_str(), d.kind, d.levels.clone()))
        .collect();
    let mut uses = Vec::new();
    for (i, list) in numbering.lists.iter().enumerate() {
        let own = list.overrides.iter().any(|o| o.definition.is_some());
        match numbering.levels(i as u32 + 1) {
            Some(levels) if own => {
                let kind = numbering
                    .definitions
                    .get(list.definition as usize)
                    .map_or(ListKind::HybridMultilevel, |d| d.kind);
                definitions.push((0, "", kind, levels));
                uses.push(definitions.len());
            }
            _ => uses.push(list.definition as usize + 1),
        }
    }
    out.push_str("\n{\\*\\listtable");
    for (i, (template, name, kind, levels)) in definitions.iter().enumerate() {
        let _ = write!(out, "\n{{\\list\\listtemplateid{}", *template as i32);
        let count = match kind {
            ListKind::SingleLevel => {
                out.push_str("\\listsimple1");
                1
            }
            ListKind::HybridMultilevel => {
                out.push_str("\\listhybrid");
                levels.len()
            }
            ListKind::Multilevel => levels.len(),
        };
        for l in levels.iter().take(count) {
            list_level(out, l, tables);
        }
        out.push_str("{\\listname ");
        for (k, part) in name.split(';').enumerate() {
            if k > 0 {
                out.push_str("\\u59?");
            }
            text(out, part);
        }
        let _ = write!(out, ";}}\\listid{}}}", i + 1);
    }
    out.push_str("}\n{\\*\\listoverridetable");
    for (i, list) in numbering.lists.iter().enumerate() {
        // Levels started again at a number. One entry covers the first
        // level; any other needs an entry for each level, in order.
        let starts: Vec<(usize, i32)> = list
            .overrides
            .iter()
            .filter_map(|o| Some((o.level as usize, o.start?)))
            .collect();
        let count = match starts.iter().map(|s| s.0).max() {
            None => 0,
            Some(0) => 1,
            Some(_) => quill_core::numbering::LEVELS,
        };
        let _ = write!(
            out,
            "\n{{\\listoverride\\listid{}\\listoverridecount{count}",
            uses[i]
        );
        for level in 0..count {
            match starts.iter().find(|s| s.0 == level) {
                Some((_, start)) => {
                    let _ = write!(
                        out,
                        "{{\\lfolevel\\listoverridestartat\\levelstartat{start}}}"
                    );
                }
                None => out.push_str("{\\lfolevel}"),
            }
        }
        let _ = write!(out, "\\ls{}}}", i + 1);
    }
    out.push('}');
}

fn story(out: &mut String, doc: &Document, paras: &[Paragraph], tables: &Tables, in_note: bool) {
    let labels = quill_core::numbering::labels(&doc.styles.numbering, paras);
    for (i, p) in paras.iter().enumerate() {
        row_start(out, doc, paras, i, tables);
        paragraph(
            out,
            doc,
            p,
            labels[i].as_ref(),
            tables,
            in_note,
            nested_row(doc, paras, i).as_ref(),
        );
    }
}

/// A section's six header/footer stories. RTF uses the left-page
/// destinations for Quill's even-page variants.
fn headers(out: &mut String, doc: &Document, section: usize, tables: &Tables) {
    if section > 0 && !doc.has_own_headers(section) {
        return;
    }
    for (id, destination) in [
        (StoryId::Header, "header"),
        (StoryId::Footer, "footer"),
        (StoryId::FirstHeader, "headerf"),
        (StoryId::FirstFooter, "footerf"),
        (StoryId::EvenHeader, "headerl"),
        (StoryId::EvenFooter, "footerl"),
    ] {
        out.push_str("{\\");
        out.push_str(destination);
        out.push(' ');
        story(
            out,
            doc,
            &doc.header_story(section, id).paras,
            tables,
            false,
        );
        out.push_str("}\n");
    }
}

pub fn write(doc: &Document) -> Vec<u8> {
    let tables = collect_tables(doc);
    let mut out = String::from("{\\rtf1\\ansi\\ansicpg1252\\uc1\\deff0\n");
    font_table(&mut out, doc);
    out.push('\n');
    color_table(&mut out, &tables);
    out.push('\n');
    stylesheet(&mut out, doc, &tables);
    list_tables(&mut out, doc, &tables);
    revision_table(&mut out, &tables);
    info_group(&mut out, doc);
    let landscape = page_settings(&mut out, doc);
    // Each section's settings come before its text.
    let mut section_index = 0;
    section(&mut out, doc.section_props_at(0), landscape);
    headers(&mut out, doc, section_index, &tables);
    let labels = quill_core::numbering::labels(&doc.styles.numbering, &doc.main.paras);
    for (i, para) in doc.main.paras.iter().enumerate() {
        row_start(&mut out, doc, &doc.main.paras, i, &tables);
        paragraph(
            &mut out,
            doc,
            para,
            labels[i].as_ref(),
            &tables,
            false,
            nested_row(doc, &doc.main.paras, i).as_ref(),
        );
        if para.mark == Mark::SectionBreak && i + 1 < doc.main.paras.len() {
            section_index += 1;
            section(&mut out, doc.section_props_at(i + 1), landscape);
            headers(&mut out, doc, section_index, &tables);
        }
    }
    out.push('}');
    out.into_bytes()
}

/// The colors and tracked-change authors the document uses, which the
/// color and revision tables list, and the comment and annotation order.
fn collect_tables(doc: &Document) -> Tables {
    let mut colors: Vec<Rgb> = Vec::new();
    let mut behind: Vec<Rgb> = Vec::new();
    let mut authors = vec!["Unknown".to_string()];
    let mut note = |c: &CharProps| {
        let mut add = |c: Rgb| {
            if c != Rgb::BLACK && !colors.contains(&c) {
                colors.push(c);
            }
        };
        add(c.color);
        let mut add_behind = |c: Option<Rgb>| {
            if let Some(c) = c.filter(|c| !behind.contains(c)) {
                behind.push(c);
            }
        };
        add_behind(c.highlight);
        // A tracked change's authors, and the color a format change
        // came from.
        if let Some(r) = quill_core::revision::get(c.rev) {
            let by = [&r.inserted, &r.deleted]
                .into_iter()
                .flatten()
                .chain(r.formatted.as_ref().map(|f| &f.0));
            for by in by {
                if !authors.contains(&by.author) {
                    authors.push(by.author.clone());
                }
            }
            if let Some((_, old)) = &r.formatted {
                add(old.color);
                add_behind(old.highlight);
            }
        }
    };
    // Every story's colors: the main text, notes, annotations, and each
    // section's headers and footers.
    let section_headers = doc
        .main
        .paras
        .iter()
        .filter_map(|p| p.section.as_ref()?.headers.as_ref())
        .flat_map(|h| h.iter());
    let stories = [&doc.main, &doc.notes, &doc.annotations]
        .into_iter()
        .chain(&doc.headers)
        .chain(section_headers);
    let mut line_colors: Vec<Rgb> = Vec::new();
    for p in stories.flat_map(|s| &s.paras) {
        line_colors.extend(p.pap.shading_color);
        line_colors.extend(
            p.row
                .iter()
                .flat_map(|r| &r.cells)
                .filter_map(|c| c.shading_color),
        );
        note(&p.mark_chp);
        p.runs.iter().for_each(|r| note(&r.chp));
        let cells = p.row.iter().flat_map(|row| &row.cells);
        let outline = p.row.iter().map(|row| &row.outline);
        let all = std::iter::once(&p.pap.borders)
            .chain(cells.map(|c| &c.borders))
            .chain(outline);
        for b in all {
            line_colors.extend([b.top, b.bottom, b.left, b.right, b.between].map(|l| l.color));
        }
    }
    doc.styles.styles.iter().for_each(|s| note(&s.chp));
    doc.styles
        .characters
        .iter()
        .for_each(|s| note(&s.format.props));
    line_colors.extend(doc.styles.styles.iter().filter_map(|s| s.pap.shading_color));
    for c in line_colors {
        if !colors.contains(&c) {
            colors.push(c);
        }
    }
    // Black too, since 0 behind text is no color.
    for c in behind {
        if !colors.contains(&c) {
            colors.push(c);
        }
    }
    Tables {
        colors,
        authors,
        comments: crate::docx::write::comment_edges(doc),
        atn_order: quill_core::notes::annotation_ids(&doc.main.paras)
            .into_iter()
            .enumerate()
            .map(|(i, id)| (id, i))
            .collect(),
    }
}

/// `name` for a table entry that a semicolon ends: one in it is written
/// escaped. `put` writes each part.
fn semicolon_safe(out: &mut String, name: &str, put: fn(&mut String, &str)) {
    for (k, part) in name.split(';').enumerate() {
        if k > 0 {
            out.push_str("\\u59?");
        }
        put(out, part);
    }
}

fn font_table(out: &mut String, doc: &Document) {
    out.push_str("{\\fonttbl");
    for (i, f) in doc.fonts.iter().enumerate() {
        let _ = write!(out, "{{\\f{i}\\fnil ");
        semicolon_safe(out, f, font_name);
        if let Some(alternate) = doc.font_alternates.get(&f.to_lowercase()) {
            out.push_str("{\\*\\falt ");
            semicolon_safe(out, alternate, font_name);
            out.push('}');
        }
        out.push_str(";}");
    }
    out.push('}');
}

fn color_table(out: &mut String, tables: &Tables) {
    out.push_str("{\\colortbl;");
    for c in &tables.colors {
        let _ = write!(out, "\\red{}\\green{}\\blue{};", c.r(), c.g(), c.b());
    }
    out.push('}');
}

/// The paragraph and character styles.
fn stylesheet(out: &mut String, doc: &Document, tables: &Tables) {
    out.push_str("{\\stylesheet");
    for s in &doc.styles.styles {
        out.push('{');
        pap(out, &s.pap, None, tables);
        if let Some(b) = s.based_on {
            let _ = write!(out, "\\sbasedon{b}");
        }
        let _ = write!(out, "\\snext{}", s.next);
        chp(out, &s.chp, tables);
        semicolon_safe(out, &s.name, text);
        out.push_str(";}\n");
    }
    for (i, style) in doc.styles.characters.iter().enumerate() {
        let _ = write!(
            out,
            "{{\\*\\cs{}\\additive",
            doc.styles.styles.len() + i + 1
        );
        character_values(out, &style.format.props, style.format.mask, tables);
        out.push(' ');
        semicolon_safe(out, &style.name, text);
        out.push_str(";}\n");
    }
    out.push('}');
}

/// The tracked-change authors, when there are any besides "Unknown".
fn revision_table(out: &mut String, tables: &Tables) {
    if tables.authors.len() > 1 {
        out.push_str("\n{\\*\\revtbl ");
        for a in &tables.authors {
            out.push('{');
            semicolon_safe(out, a, text);
            out.push_str(";}");
        }
        out.push('}');
    }
}

fn info_group(out: &mut String, doc: &Document) {
    out.push_str("\n{\\info");
    let s = &doc.summary;
    for (tag, value) in [
        ("title", &s.title),
        ("subject", &s.subject),
        ("author", &s.author),
        ("keywords", &s.keywords),
    ] {
        if !value.is_empty() {
            let _ = write!(out, "{{\\{tag} ");
            text(out, value);
            out.push('}');
        }
    }
    if !s.version.is_empty() {
        out.push_str("{\\*\\quillversion ");
        text(out, &s.version);
        out.push('}');
    }
    out.push('}');
}

/// The page size, margins, view and footnote settings. Returns whether the
/// page is landscape, which each section's settings need.
fn page_settings(out: &mut String, doc: &Document) -> bool {
    let p = &doc.props;
    // Word takes the orientation from these flags, not from the sizes, so
    // without them it calls a wide page portrait.
    let landscape = p.page_width > p.page_height;
    let top = if p.top_exact {
        -p.margin_top
    } else {
        p.margin_top
    };
    let bottom = if p.bottom_exact {
        -p.margin_bottom
    } else {
        p.margin_bottom
    };
    let _ = write!(
        out,
        "\n\\paperw{}\\paperh{}{}\\margl{}\\margr{}\\margt{top}\\margb{bottom}\\gutter{}\\deftab{}\\widowctrl{}\n",
        p.page_width,
        p.page_height,
        if landscape { "\\landscape" } else { "" },
        p.margin_left,
        p.margin_right,
        p.gutter,
        p.default_tab,
        if p.mirror_margins { "\\margmirror" } else { "" },
    );
    if let Some(view) = p.view {
        let kind = match view {
            SavedView::Normal => 4,
            SavedView::Outline => 2,
            SavedView::PageLayout => 1,
        };
        let _ = writeln!(out, "\\viewkind{kind}");
    }
    if p.track_changes {
        out.push_str("\\revisions");
    }
    if p.even_odd_headers {
        out.push_str("\\facingp");
    }
    // Footnote settings.
    out.push_str(match p.footnote_position {
        quill_core::document::FootnotePosition::BottomOfPage => "\\ftnbj",
        quill_core::document::FootnotePosition::BeneathText => "\\ftntj",
        quill_core::document::FootnotePosition::EndOfSection => "\\endnotes",
        quill_core::document::FootnotePosition::EndOfDocument => "\\enddoc",
    });
    let _ = write!(out, "\\ftnstart{}", p.footnote_start.max(1));
    if p.footnote_restart_each_page {
        out.push_str("\\ftnrstpg");
    }
    out.push('\n');
    landscape
}
