//! Character and paragraph properties: w:rPr and w:pPr, their colors,
//! borders and shading, and the tracked changes made to them.

use super::Reader;
use super::drawings::read_frame;
use crate::docx::word_settings::{self, Place};
use crate::report as notes;
use crate::report::ImportReport;
use crate::xml::Element;
use quill_core::character_styles::CharacterFormat;
use quill_core::props::{
    Align, BorderLine, BorderStyle, Borders, CharProps, HIGHLIGHTS, LineSpacing, ParaProps, Rgb,
    TabAlign, TabLeader, TabStop, Underline,
};

pub(super) fn parse_color(v: &str) -> Option<Rgb> {
    if v == "auto" {
        return Some(Rgb::BLACK);
    }
    // Exactly six digits, as the format defines; a longer number would set
    // bits no color has.
    Rgb::from_hex(v)
}

pub(super) fn read_border(e: &Element) -> (BorderLine, bool) {
    let val = e.attr("val").unwrap_or("single");
    let sz = e.int("sz").unwrap_or(4);
    let thin_thick = BorderStyle::THIN_THICK
        .into_iter()
        .find(|style| style.docx_name() == val);
    let style = match val {
        "nil" | "none" => BorderStyle::None,
        "double" | "triple" => BorderStyle::Double,
        _ if thin_thick.is_some() => thin_thick.unwrap_or(BorderStyle::Double),
        "dotted" => BorderStyle::Dotted,
        "dashed" | "dotDash" | "dotDotDash" | "dashSmallGap" => BorderStyle::Dashed,
        "thick" => BorderStyle::Thick,
        _ if sz <= 2 => BorderStyle::Hairline,
        // The width carries the thickness now: only the style's own is Thick.
        _ if sz == i32::from(BorderStyle::Thick.default_width()) => BorderStyle::Thick,
        _ => BorderStyle::Single,
    };
    let shadow = e
        .attr("shadow")
        .is_some_and(|v| v == "1" || v == "true" || v == "on");
    let mut line = BorderLine {
        style,
        space: e.int("space").unwrap_or(0) * 20,
        color: e.attr("color").and_then(parse_color).unwrap_or(Rgb::BLACK),
        width: 0,
    };
    if e.int("sz").is_some() && style != BorderStyle::None {
        line.set_width(sz);
    }
    (line, shadow)
}

pub(super) fn read_borders(e: &Element, was: &Borders) -> Borders {
    let side = |names: &[&str], was: &BorderLine| {
        names
            .iter()
            .find_map(|n| e.child(n))
            .map(read_border)
            .unwrap_or((*was, false))
    };
    let (top, _) = side(&["top"], &was.top);
    let (left, _) = side(&["left", "start"], &was.left);
    let (bottom, s1) = side(&["bottom"], &was.bottom);
    let (right, s2) = side(&["right", "end"], &was.right);
    let (between, _) = side(&["between"], &was.between);
    // The shadow is on the bottom and right sides.
    let named = ["bottom", "right", "end"]
        .iter()
        .any(|n| e.child(n).is_some());
    Borders {
        top,
        bottom,
        left,
        right,
        between,
        shadow: if named { s1 || s2 } else { was.shadow },
    }
}

pub(super) fn character_mask(e: &Element) -> u16 {
    e.elements().fold(0, |mask, p| {
        mask | match p.name.as_str() {
            "rFonts"
                if ["ascii", "hAnsi", "asciiTheme", "hAnsiTheme"]
                    .iter()
                    .any(|a| p.attr(a).is_some()) =>
            {
                CharacterFormat::FONT
            }
            "sz" => CharacterFormat::SIZE,
            "b" => CharacterFormat::BOLD,
            "i" => CharacterFormat::ITALIC,
            "u" => CharacterFormat::UNDERLINE,
            "strike" | "dstrike" => CharacterFormat::STRIKE,
            "smallCaps" => CharacterFormat::SMALL_CAPS,
            "caps" => CharacterFormat::ALL_CAPS,
            "vanish" => CharacterFormat::HIDDEN,
            "color" => CharacterFormat::COLOR,
            "position" => CharacterFormat::POSITION,
            "spacing" => CharacterFormat::SPACING,
            "vertAlign" => CharacterFormat::SCRIPT,
            "highlight" | "shd" => CharacterFormat::HIGHLIGHT,
            _ => 0,
        }
    })
}

/// How Quill underlines text for the value of a w:u.
pub(crate) fn underline(val: Option<&str>) -> Underline {
    match val.unwrap_or("single") {
        "none" => Underline::None,
        "words" => Underline::Word,
        "double" | "wavyDouble" => Underline::Double,
        "dotted" | "dottedHeavy" | "dash" | "dashedHeavy" | "dashLong" | "dashLongHeavy"
        | "dotDash" | "dashDotHeavy" | "dotDotDash" | "dashDotDotHeavy" => Underline::Dotted,
        _ => Underline::Single,
    }
}

/// How Quill aligns a paragraph for the value of a w:jc.
pub(crate) fn alignment(val: Option<&str>) -> Align {
    match val.unwrap_or("left") {
        "center" => Align::Center,
        "right" | "end" => Align::Right,
        "both" | "distribute" | "thaiDistribute" | "lowKashida" | "mediumKashida"
        | "highKashida" => Align::Justify,
        _ => Align::Left,
    }
}

/// Solid backgrounds stay RGB. A pattern becomes the flat color it looks
/// like: black dots over the fill, or a gray of the fill's brightness.
pub(crate) fn read_shading(e: &Element, report: &mut ImportReport) -> Option<Rgb> {
    use quill_core::props::shading_fill;
    let val = e.attr("val").unwrap_or("clear");
    if val == "nil" {
        return None;
    }
    let fill = e
        .attr("fill")
        .filter(|v| *v != "auto")
        .and_then(parse_color);
    let foreground = e
        .attr("color")
        .filter(|v| *v != "auto")
        .and_then(parse_color);
    if val == "clear" {
        if fill.is_none() && e.attr("themeFill").is_some() {
            report.note(notes::SHADING_COLORS);
        }
        return fill;
    }
    if val == "solid" {
        if foreground.is_none() && e.attr("themeColor").is_some() {
            report.note(notes::SHADING_COLORS);
        }
        // A solid pattern in a color is that color as the background.
        return Some(foreground.unwrap_or(Rgb::BLACK));
    }
    // A pattern in a color of its own still needs a pattern renderer. Keep
    // the black approximation and report that conversion rather than invent
    // a fill. A percentage over a fill color is kept as it is.
    let tinted: &[Option<Rgb>] = if val.starts_with("pct") {
        &[foreground]
    } else {
        &[fill, foreground]
    };
    if tinted
        .iter()
        .flatten()
        .any(|c| c.r() != c.g() || c.g() != c.b())
    {
        report.note(notes::SHADING_COLORS);
    }
    if let Some(pct) = val.strip_prefix("pct") {
        let n: u16 = pct.parse().unwrap_or(0);
        // Black dots over the fill color.
        let tenths = match n {
            12 => 125,
            37 => 375,
            62 => 625,
            87 => 875,
            n => n.min(100) * 10,
        };
        return shading_fill(tenths, fill);
    }
    if let Some(c) = fill {
        let lum = (c.r() as u32 * 30 + c.g() as u32 * 59 + c.b() as u32 * 11) / 100;
        let pct = ((255 - lum) * 1000 / 255) as u16;
        return shading_fill(pct, None);
    }
    None
}

impl Reader<'_, '_> {
    pub(super) fn font(&mut self, rfonts: &Element) -> Option<u16> {
        let theme = |v: &str| -> Option<String> {
            if v.starts_with("major") {
                self.theme.major.clone()
            } else {
                self.theme.minor.clone()
            }
        };
        // Only the Latin fonts count. An rFonts naming just the East Asian
        // or complex-script font leaves Latin text in the font it inherits,
        // as in Word.
        // An empty name names no font: the run keeps the one it inherits.
        // Written back as a font, Word cannot open the file.
        let named = |key| rfonts.attr(key).filter(|n| !n.is_empty());
        let name = named("ascii")
            .or_else(|| named("hAnsi"))
            .map(str::to_string)
            .or_else(|| named("asciiTheme").and_then(theme))
            .or_else(|| named("hAnsiTheme").and_then(theme))?;
        Some(self.doc.font_id(&name))
    }

    /// Who made the tracked change `e` (a w:ins, w:del or w:rPrChange)
    /// and when. After a few thousand different ones the rest share one
    /// unnamed stamp, so a hostile file can't fill the revision table.
    fn stamp(&mut self, e: &Element) -> quill_core::revision::Stamp {
        const MAX_STAMPS: usize = 10_000;
        let by = quill_core::revision::Stamp::new(
            e.attr("author").unwrap_or("Unknown"),
            e.attr("date").unwrap_or_default(),
        );
        if self.stamps.contains(&by) {
            return by;
        }
        if self.stamps.len() >= MAX_STAMPS {
            return quill_core::revision::Stamp::new("Unknown", "");
        }
        self.stamps.insert(by.clone());
        by
    }

    /// `base` marked inserted (w:ins, w:moveTo) or deleted (w:del,
    /// w:moveFrom) by the change `e`. Text inserted by one person and
    /// deleted by another is both.
    pub(super) fn revised(&mut self, e: &Element, base: CharProps) -> CharProps {
        let by = self.stamp(e);
        let deleted = matches!(e.name.as_str(), "del" | "moveFrom");
        CharProps {
            rev: quill_core::revision::update(base.rev, |r| {
                if deleted {
                    r.deleted = Some(by);
                } else {
                    r.inserted = Some(by);
                }
            }),
            ..base
        }
    }

    /// A tracked format change in `rpr` (w:rPrChange): the format the
    /// text had before, built on `base` as the current one is.
    pub(super) fn read_format_change(
        &mut self,
        rpr: &Element,
        base: CharProps,
        chp: &mut CharProps,
    ) {
        let Some(change) = rpr.child("rPrChange") else {
            return;
        };
        let mut old = CharProps { rev: 0, ..base };
        if let Some(old_rpr) = change.child("rPr") {
            let old_rpr = old_rpr.clone();
            self.apply_rpr(&old_rpr, &mut old);
        }
        old.rev = 0;
        // A user can format text and then restore its original appearance.
        // The revision still records who edited it, even when old == current.
        let by = self.stamp(change);
        chp.rev = quill_core::revision::update(chp.rev, |r| r.formatted = Some((by, old)));
    }

    pub(super) fn apply_rpr(&mut self, e: &Element, c: &mut CharProps) {
        // A character style's own properties do not name another style: Word
        // builds styles with basedOn. A file that does it anyway could have
        // each layer apply all the others again, without end.
        let in_style = self.rpr_depth > 0;
        if in_style && e.child("rStyle").is_some() {
            self.report.note(notes::CHARACTER_STYLES);
        }
        self.rpr_depth += 1;
        if !in_style
            && let Some(st) = e.child("rStyle").and_then(|s| s.attr("val"))
            && !(self.in_contents && self.link_styles.contains(st))
            && let Some(layers) = self.char_styles.get(st).cloned()
        {
            // Bold, italic, caps and the like toggle in Word: a character
            // style that turns one on over a paragraph style that has it on
            // turns it off.
            let under = *c;
            let mut styled = CharProps {
                bold: false,
                italic: false,
                all_caps: false,
                small_caps: false,
                strike: false,
                hidden: false,
                ..under
            };
            for layer in &layers {
                self.apply_rpr(layer, &mut styled);
            }
            styled.bold ^= under.bold;
            styled.italic ^= under.italic;
            styled.all_caps ^= under.all_caps;
            styled.small_caps ^= under.small_caps;
            styled.strike ^= under.strike;
            styled.hidden ^= under.hidden;
            *c = styled;
            c.character_style = self.character_ids.get(st).copied().unwrap_or(0);
            c.direct_format = 0;
        }
        if c.character_style != 0 {
            c.direct_format |= character_mask(e);
        }
        let before = *c;
        let mut superscript = None;
        let highlighted = self.read_highlight(e, c);
        for p in e.elements() {
            match p.name.as_str() {
                "rFonts" => {
                    if let Some(f) = self.font(p) {
                        c.font = f;
                    }
                }
                "b" => c.bold = p.on(),
                "i" => c.italic = p.on(),
                "caps" => c.all_caps = p.on(),
                "smallCaps" => c.small_caps = p.on(),
                // Either line through the text shows as one.
                "strike" | "dstrike" => {
                    c.strike = ["strike", "dstrike"]
                        .iter()
                        .any(|name| e.child(name).is_some_and(Element::on));
                }
                "vanish" => c.hidden = p.on(),
                "color" => {
                    if let Some(v) = p.attr("val") {
                        c.color = parse_color(v).unwrap_or(Rgb::BLACK);
                    }
                }
                "spacing" => c.spacing = p.int("val").unwrap_or(0),
                "position" => c.position = p.int("val").unwrap_or(0) * 10,
                "sz" => {
                    if let Some(v) = p.int("val") {
                        c.size = v.clamp(2, 3200) as u16;
                    }
                }
                "u" => c.underline = underline(p.attr("val")),
                "vertAlign" => superscript = p.attr("val").map(str::to_string),
                _ => {}
            }
        }
        match superscript.as_deref() {
            Some("superscript") => c.script = quill_core::Script::Super,
            Some("subscript") => c.script = quill_core::Script::Sub,
            Some("baseline") => c.script = quill_core::Script::None,
            _ => {}
        }
        c.word = word_settings::read_run(&self.doc, e, &before, c, highlighted);
        self.rpr_depth -= 1;
        // Not in a layer of a character style, which is yet to be joined with
        // the look under it.
        if self.rpr_depth == 0 {
            c.word = word_settings::settled(&self.doc, c);
        }
    }

    /// The color behind the text: Word's highlighter, or else its shading,
    /// which can be any color and which the highlighter covers. Whether it is
    /// the highlighter's.
    fn read_highlight(&mut self, rpr: &Element, c: &mut CharProps) -> bool {
        let marker = rpr.child("highlight").and_then(|h| h.attr("val"));
        let marked = HIGHLIGHTS.iter().find(|(name, ..)| marker == Some(name));
        if let Some((_, _, color)) = marked {
            c.highlight = Some(*color);
        } else if let Some(shd) = rpr.child("shd") {
            c.highlight = read_shading(shd, &mut self.report);
        } else if marker.is_some() {
            c.highlight = None;
        }
        marked.is_some()
    }

    /// Apply a pPr element on top of `p` (pStyle is handled by the caller).
    pub(super) fn apply_ppr(&mut self, e: &Element, p: &mut ParaProps) {
        for x in e.elements() {
            match x.name.as_str() {
                "framePr" => p.frame = Some(read_frame(x)),
                "jc" => p.align = alignment(x.attr("val")),
                "ind" => {
                    if let Some(v) = x.int("left").or_else(|| x.int("start")) {
                        p.left = v;
                    }
                    if let Some(v) = x.int("right").or_else(|| x.int("end")) {
                        p.right = v;
                    }
                    if let Some(v) = x.int("firstLine") {
                        p.first = v;
                    }
                    if let Some(v) = x.int("hanging") {
                        p.first = -v;
                    }
                }
                "contextualSpacing" => p.contextual_spacing = x.on(),
                "spacing" => {
                    if let Some(v) = x.int("before") {
                        p.before = v;
                    }
                    if let Some(v) = x.int("after") {
                        p.after = v;
                    }
                    // Automatic spacing, set here or by the style, wins over
                    // the stored value, which Word ignores while it is on.
                    let on = |name| x.attr(name).map(|v| !matches!(v, "0" | "false" | "off"));
                    if let Some(on) = on("beforeAutospacing") {
                        p.before_is_auto = on;
                    }
                    if let Some(on) = on("afterAutospacing") {
                        p.after_is_auto = on;
                    }
                    if p.before_is_auto {
                        p.set_auto_before(true);
                    }
                    if p.after_is_auto {
                        p.set_auto_after(true);
                    }
                    if let Some(v) = x.int("line") {
                        p.line = match x.attr("lineRule").unwrap_or("auto") {
                            "atLeast" => LineSpacing::AtLeast(v),
                            "exact" | "exactly" => LineSpacing::Exactly(v.abs()),
                            _ if v == 240 => LineSpacing::Auto,
                            _ => LineSpacing::Multiple(v.clamp(1, 2400) as u16),
                        };
                    }
                }
                "tabs" => {
                    for t in x.children_named("tab") {
                        let pos = t.int("pos").unwrap_or(0);
                        let val = t.attr("val").unwrap_or("left");
                        if val == "clear" {
                            p.clear_tab(pos);
                            continue;
                        }
                        let align = match val {
                            "center" => TabAlign::Center,
                            "right" | "end" => TabAlign::Right,
                            "decimal" => TabAlign::Decimal,
                            "bar" => TabAlign::Bar,
                            _ => TabAlign::Left,
                        };
                        let leader = match t.attr("leader").unwrap_or("none") {
                            "dot" | "middleDot" => TabLeader::Dots,
                            "hyphen" => TabLeader::Dashes,
                            "underscore" | "heavy" => TabLeader::Underline,
                            _ => TabLeader::None,
                        };
                        if pos >= 0 {
                            p.set_tab(TabStop {
                                pos,
                                align,
                                leader,
                                ..Default::default()
                            });
                        }
                    }
                }
                "keepNext" => p.keep_with_next = x.on(),
                "keepLines" => p.keep_together = x.on(),
                "widowControl" => p.widow_control = x.on(),
                "pageBreakBefore" => p.page_break_before = x.on(),
                "suppressLineNumbers" => p.suppress_line_numbers = x.on(),
                "pBdr" => p.borders = read_borders(x, &p.borders),
                "shd" => p.shading_color = read_shading(x, &mut self.report),
                _ => {}
            }
        }
        p.word = word_settings::read(Place::Paragraph, e, p.word);
    }
}
