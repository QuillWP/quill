//! Character and paragraph properties, with their colors, borders and
//! tab stops.

use super::styles::{first_family, script_of};
use super::{Reader, length};
use crate::xml::Element;
use quill_core::props::{
    Align, BorderLine, BorderStyle, Borders, CharProps, LineSpacing, ParaProps, Rgb, TabAlign,
    TabLeader, TabStop, Twips, Underline,
};

pub(super) fn percent(v: &str) -> Option<f64> {
    v.trim().strip_suffix('%')?.trim().parse().ok()
}

pub(super) fn parse_color(v: &str) -> Option<Rgb> {
    let hex = v.trim().strip_prefix('#')?;
    Rgb::from_hex(hex)
}

/// A border like "0.5pt solid #000000", or "none".
pub(super) fn border(v: Option<&str>, padding: Option<&str>) -> BorderLine {
    let Some(v) = v else {
        return BorderLine::default();
    };
    let mut width = None;
    let mut kind = "solid";
    let mut color = Rgb::BLACK;
    for word in v.split_whitespace() {
        if let Some(w) = length(word) {
            width = Some(w);
        } else if word.starts_with('#') {
            color = parse_color(word).unwrap_or(color);
        } else {
            kind = word;
        }
    }
    let width = width.unwrap_or(10);
    // A solid line is named as the .docx reader names one: a hairline up
    // to a quarter point, Thick only at its own width, since the width
    // carries the thickness.
    let style = match kind {
        "none" | "hidden" => BorderStyle::None,
        _ if width == 0 => BorderStyle::None,
        "double" => BorderStyle::Double,
        "dotted" => BorderStyle::Dotted,
        "dashed" | "dash" => BorderStyle::Dashed,
        _ if width <= 5 => BorderStyle::Hairline,
        _ if width == 40 => BorderStyle::Thick,
        _ => BorderStyle::Single,
    };
    let mut line = BorderLine {
        style,
        space: if style == BorderStyle::None {
            0
        } else {
            padding.and_then(length).unwrap_or(0).max(0)
        },
        color,
        width: 0,
    };
    if style != BorderStyle::None {
        // Twips to eighths of a point. A double line's width is the whole
        // of it, two strokes and the gap between.
        let eighths = f64::from(width) * 0.4;
        line.set_width(
            (if style == BorderStyle::Double {
                eighths / 3.0
            } else {
                eighths
            })
            .round() as i32,
        );
    }
    line
}

/// A double line with its `style:border-line-width` (inner stroke, gap,
/// outer stroke): the double or thin-thick line with those strokes, or the
/// line as it was when none has them.
fn two_strokes(edge: &str, line: BorderLine, widths: &str) -> BorderLine {
    let sizes: Vec<f32> = widths
        .split_whitespace()
        .filter_map(length)
        .map(|twips| twips as f32 / 20.0)
        .collect();
    let &[inner, gap, outer] = sizes.as_slice() else {
        return line;
    };
    // From the top or left edge, as `BorderStyle::strokes` counts.
    let (first, second) = if matches!(edge, "top" | "left") {
        (outer, inner)
    } else {
        (inner, outer)
    };
    let want = [(0.0, first), (first + gap, second)];
    let styles = std::iter::once(BorderStyle::Double).chain(BorderStyle::THIN_THICK);
    styles
        .flat_map(|style| (1..=BorderLine::MAX_WIDTH).map(move |w| (style, w)))
        .map(|(style, w)| {
            let mut found = BorderLine { style, ..line };
            found.set_width(i32::from(w));
            found
        })
        .find(|found| {
            let strokes = found.style.strokes(found.points());
            strokes.as_slice().len() == 2
                && strokes
                    .as_slice()
                    .iter()
                    .zip(want)
                    .all(|(a, b)| (a.0 - b.0).abs() < 0.06 && (a.1 - b.1).abs() < 0.06)
        })
        .unwrap_or(line)
}

/// The four borders of a set of properties, with `fo:border` filling in
/// any side not given its own.
pub(super) fn borders(e: &Element) -> Borders {
    let all = e.attr("border");
    let pad = e.attr("padding");
    let widths = e.attr("border-line-width");
    let side = |s: &str| {
        let line = border(
            e.attr(&format!("border-{s}")).or(all),
            e.attr(&format!("padding-{s}")).or(pad),
        );
        match e.attr(&format!("border-line-width-{s}")).or(widths) {
            Some(w) if line.style == BorderStyle::Double => two_strokes(s, line, w),
            _ => line,
        }
    };
    Borders {
        top: side("top"),
        bottom: side("bottom"),
        left: side("left"),
        right: side("right"),
        between: BorderLine::default(),
        shadow: e.attr("shadow").is_some_and(|s| s != "none"),
    }
}

impl<'a> Reader<'a> {
    pub(super) fn apply_text(&mut self, e: &Element, c: &mut CharProps) {
        let font = e
            .attr("font-name")
            .and_then(|n| self.st.fonts.get(n).cloned())
            .or_else(|| e.attr("font-family").map(first_family));
        if let Some(f) = font.filter(|f| !f.is_empty()) {
            c.font = self.doc.font_id(&f);
        }
        if let Some(v) = e.attr("font-size") {
            if let Some(pct) = percent(v) {
                c.size = ((c.size as f64 * pct / 100.0).round() as u16).clamp(2, 3200);
            } else if let Some(t) = length(v) {
                c.size = (t / 10).clamp(2, 3200) as u16;
            }
        }
        if let Some(v) = e.attr("font-weight") {
            c.bold = match v {
                "bold" | "bolder" => true,
                "normal" | "lighter" => false,
                n => n.parse::<u16>().is_ok_and(|n| n >= 600),
            };
        }
        if let Some(v) = e.attr("font-style") {
            c.italic = matches!(v, "italic" | "oblique");
        }
        if let Some(v) = e.attr("text-underline-style") {
            c.underline = if v == "none" {
                Underline::None
            } else if e.attr("text-underline-type") == Some("double") {
                Underline::Double
            } else if matches!(
                v,
                "dotted" | "dash" | "long-dash" | "dot-dash" | "dot-dot-dash"
            ) {
                Underline::Dotted
            } else if e.attr("text-underline-mode") == Some("skip-white-space") {
                Underline::Word
            } else {
                Underline::Single
            };
        }
        if let Some(v) = e.attr("text-line-through-style") {
            c.strike = v != "none";
        }
        if e.attr("use-window-font-color") == Some("true") {
            c.color = Rgb::BLACK;
        } else if let Some(color) = e.attr("color").and_then(parse_color) {
            c.color = color;
        }
        if let Some(v) = e.attr("background-color") {
            c.highlight = parse_color(v);
        }
        if let Some(v) = e.attr("font-variant") {
            c.small_caps = v == "small-caps";
        }
        if let Some(v) = e.attr("text-transform") {
            c.all_caps = v == "uppercase";
        }
        if let Some(v) = e.attr("letter-spacing") {
            c.spacing = length(v).unwrap_or(0);
        }
        if let Some(v) = e.attr("display") {
            c.hidden = v == "none";
        }
        if let Some(v) = e.attr("text-position") {
            let (raise, script) = script_of(v);
            c.script = script;
            c.position = (c.size as f64 * 10.0 * raise / 100.0).round() as Twips;
        }
    }

    pub(super) fn apply_para(&self, e: &Element, p: &mut ParaProps) {
        if let Some(v) = e.attr("text-align") {
            p.align = match v {
                "center" => Align::Center,
                "end" | "right" => Align::Right,
                "justify" => Align::Justify,
                _ => Align::Left,
            };
        }
        let len = |name: &str| e.attr(name).and_then(length);
        if let Some(v) = len("margin-left").or_else(|| len("margin")) {
            p.left = v;
        }
        if let Some(v) = len("margin-right").or_else(|| len("margin")) {
            p.right = v;
        }
        if let Some(v) = len("margin-top").or_else(|| len("margin")) {
            p.before = v.max(0);
        }
        if let Some(v) = len("margin-bottom").or_else(|| len("margin")) {
            p.after = v.max(0);
        }
        if let Some(v) = len("text-indent") {
            p.first = v;
        }
        if let Some(v) = e.attr("line-height") {
            p.line = if v == "normal" {
                LineSpacing::Auto
            } else if let Some(pct) = percent(v) {
                let n = (pct * 240.0 / 100.0).round() as i32;
                if n == 240 {
                    LineSpacing::Auto
                } else {
                    LineSpacing::Multiple(n.clamp(1, 2400) as u16)
                }
            } else {
                length(v).map_or(LineSpacing::Auto, |t| LineSpacing::Exactly(t.abs()))
            };
        }
        if let Some(v) = len("line-height-at-least") {
            p.line = LineSpacing::AtLeast(v.max(0));
        }
        if let Some(v) = e.attr("break-before") {
            p.page_break_before = v == "page";
        }
        if let Some(v) = e.attr("keep-with-next") {
            p.keep_with_next = v == "always";
        }
        if let Some(v) = e.attr("keep-together") {
            p.keep_together = v == "always";
        }
        if let Some(v) = e.attr("background-color") {
            p.shading_color = parse_color(v);
        }
        if e.attrs.iter().any(|(k, _)| k.starts_with("border")) {
            p.borders = borders(e);
        }
        if let Some(tabs) = e.child("tab-stops") {
            p.tabs.clear();
            for t in tabs.children_named("tab-stop") {
                let Some(pos) = t.attr("position").and_then(length) else {
                    continue;
                };
                let align = match t.attr("type").unwrap_or("left") {
                    "center" => TabAlign::Center,
                    "right" => TabAlign::Right,
                    "char" => TabAlign::Decimal,
                    _ => TabAlign::Left,
                };
                let leader = match t.attr("leader-text") {
                    Some(".") | Some("·") => TabLeader::Dots,
                    Some("-") => TabLeader::Dashes,
                    Some("_") => TabLeader::Underline,
                    // ODF's leader text is one character.
                    Some(text) if !text.trim().is_empty() => text
                        .chars()
                        .next()
                        .map_or(TabLeader::None, TabLeader::from_char),
                    _ => match t.attr("leader-style").unwrap_or("none") {
                        "dotted" => TabLeader::Dots,
                        "dash" | "long-dash" => TabLeader::Dashes,
                        "solid" => TabLeader::Underline,
                        _ => TabLeader::None,
                    },
                };
                // A char tab lines up on its own character, a period if
                // none is named.
                let on = t
                    .attr("char")
                    .and_then(|c| c.chars().next())
                    .unwrap_or(TabStop::POINT);
                p.set_tab(TabStop {
                    pos,
                    align,
                    leader,
                    on,
                });
            }
        }
    }

    /// Tab stops count from the paragraph's indent in LibreOffice's files;
    /// Quill's count from the margin.
    pub(super) fn finish_tabs(&self, mut pap: ParaProps) -> ParaProps {
        if self.tabs_relative && pap.left != 0 {
            for t in &mut pap.tabs {
                t.pos += pap.left;
            }
        }
        pap
    }
}
