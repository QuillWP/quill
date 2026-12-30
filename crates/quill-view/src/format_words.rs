//! Formatting in words: what a paragraph style or the selection looks like,
//! what a character style sets, and what a tracked format change changed.

use quill_base::units;
use quill_core::Document;
use quill_core::character_styles::CharacterFormat;
use quill_core::props::{
    Align, BorderStyle, CharProps, HIGHLIGHTS, LineSpacing, ParaProps, Rgb, StyleId, TabAlign,
    Underline, WORD_COLORS,
};

/// What a style or the selection looks like: the base style's name, "+", then
/// what differs ("Normal + Font: Helvetica, Bold, Indent: Left 0.5 in").
pub fn describe(doc: &Document, base: Option<StyleId>, pap: &ParaProps, chp: &CharProps) -> String {
    describe_component(doc, base, pap, chp, true, true)
}

/// `describe` for only the character parts, or only the paragraph parts.
pub fn describe_component(
    doc: &Document,
    base: Option<StyleId>,
    pap: &ParaProps,
    chp: &CharProps,
    characters: bool,
    paragraph: bool,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    let (bp, bc) = match base {
        Some(b) => {
            let s = doc.styles.get(b);
            (s.pap.clone(), s.chp)
        }
        None => (ParaProps::default(), CharProps::default()),
    };
    character_parts(doc, &bc, chp, base.is_none(), &mut parts);
    let character_count = parts.len();
    if paragraph {
        paragraph_parts(pap, &bp, base.is_none(), &mut parts);
    }
    if !paragraph {
        parts.truncate(character_count);
    }
    if !characters {
        parts.drain(..character_count);
    }
    let body = parts.join(", ");
    match base {
        Some(b) => {
            let name = doc.styles.get(b).display_name();
            if body.is_empty() {
                name
            } else {
                format!("{name} + {body}")
            }
        }
        None => body,
    }
}

/// Add `name` (or "Not name") to `parts` when a flag differs from its base.
fn flag(parts: &mut Vec<String>, on: bool, was: bool, name: &str) {
    if on != was {
        parts.push(if on {
            name.to_string()
        } else {
            format!("Not {name}")
        });
    }
}

/// The character parts of a description: font, size, weight, decoration,
/// color, script, position and spacing.
fn character_parts(
    doc: &Document,
    bc: &CharProps,
    chp: &CharProps,
    fresh: bool,
    parts: &mut Vec<String>,
) {
    let size = |hp: u16| {
        let s = format!("{:.1}", hp as f32 / 2.0);
        s.trim_end_matches(".0").to_string()
    };
    if fresh || (chp.font != bc.font && chp.size != bc.size) {
        parts.push(format!(
            "Font: {} {} Point",
            doc.font_name(chp.font),
            size(chp.size)
        ));
    } else if chp.font != bc.font {
        parts.push(format!("Font: {}", doc.font_name(chp.font)));
    } else if chp.size != bc.size {
        parts.push(format!("{} Point", size(chp.size)));
    }
    flag(parts, chp.bold, bc.bold, "Bold");
    flag(parts, chp.italic, bc.italic, "Italic");
    if chp.underline != bc.underline {
        parts.push(
            match chp.underline {
                Underline::None => "No Underline",
                Underline::Single => "Underline",
                Underline::Word => "Word Underline",
                Underline::Double => "Double Underline",
                Underline::Dotted => "Dotted Underline",
            }
            .to_string(),
        );
    }
    flag(parts, chp.strike, bc.strike, "Strikethrough");
    flag(parts, chp.small_caps, bc.small_caps, "Small Caps");
    flag(parts, chp.all_caps, bc.all_caps, "All Caps");
    flag(parts, chp.hidden, bc.hidden, "Hidden");
    if chp.color != bc.color
        && let Some((name, _)) = WORD_COLORS.iter().find(|(_, c)| *c == chp.color)
    {
        parts.push(format!("Color: {name}"));
    }
    if chp.highlight != bc.highlight {
        parts.push(highlight_words(chp.highlight));
    }
    if chp.script != bc.script {
        parts.push(
            match chp.script {
                quill_core::Script::None => "Not Superscript/Subscript",
                quill_core::Script::Super => "Superscript",
                quill_core::Script::Sub => "Subscript",
            }
            .into(),
        );
    }
    if chp.position != bc.position {
        parts.push(match chp.position {
            0 => "Normal Position".into(),
            p if p > 0 => format!("Raised {}", units::points(p)),
            p => format!("Lowered {}", units::points(-p)),
        });
    }
    if chp.spacing != bc.spacing {
        parts.push(match chp.spacing {
            0 => "Normal Spacing".into(),
            s if s > 0 => format!("Expanded {}", units::points(s)),
            s => format!("Condensed {}", units::points(-s)),
        });
    }
}

/// The paragraph parts of a description: alignment, indents, spacing
/// before and after, keeping, tabs, borders and shading.
fn paragraph_parts(pap: &ParaProps, bp: &ParaProps, fresh: bool, parts: &mut Vec<String>) {
    if fresh || pap.align != bp.align {
        parts.push(
            match pap.align {
                Align::Left => "Flush Left",
                Align::Center => "Centered",
                Align::Right => "Flush Right",
                Align::Justify => "Justified",
            }
            .to_string(),
        );
    }
    let mut indent = Vec::new();
    if pap.left != bp.left {
        indent.push(format!("Left {}", units::length(pap.left)));
    }
    if pap.first != bp.first {
        indent.push(format!("First {}", units::length(pap.first)));
    }
    if pap.right != bp.right {
        indent.push(format!("Right {}", units::length(pap.right)));
    }
    if !indent.is_empty() {
        parts.push(format!("Indent: {}", indent.join(" ")));
    }
    if pap.line != bp.line {
        parts.push(match pap.line {
            LineSpacing::Auto => "Line Spacing: Auto".into(),
            LineSpacing::AtLeast(t) => format!("Line Spacing: At Least {}", units::points(t)),
            LineSpacing::Exactly(t) => format!("Line Spacing: Exactly {}", units::points(t)),
            LineSpacing::Multiple(m) => format!("Line Spacing: {} lines", m as f32 / 240.0),
        });
    }
    if pap.before != bp.before {
        parts.push(format!("Space Before {}", units::points(pap.before)));
    }
    if pap.after != bp.after {
        parts.push(format!("Space After {}", units::points(pap.after)));
    }
    flag(
        parts,
        pap.page_break_before,
        bp.page_break_before,
        "Page Break Before",
    );
    flag(
        parts,
        pap.keep_with_next,
        bp.keep_with_next,
        "Keep with Next",
    );
    flag(
        parts,
        pap.keep_together,
        bp.keep_together,
        "Keep Lines Together",
    );
    flag(parts, pap.widow_control, bp.widow_control, "Widow Control");
    if pap.tabs != bp.tabs && !pap.tabs.is_empty() {
        let tabs: Vec<String> = pap
            .tabs
            .iter()
            .map(|t| {
                let kind: String = match t.align {
                    TabAlign::Center => " Centered".into(),
                    TabAlign::Right => " Flush Right".into(),
                    TabAlign::Decimal if t.on == quill_core::TabStop::POINT => " Decimal".into(),
                    TabAlign::Decimal => format!(" Decimal {}", t.on),
                    TabAlign::Bar => " Vertical Bar".into(),
                    _ => String::new(),
                };
                format!("{}{kind}", units::length(t.pos))
            })
            .collect();
        parts.push(format!("Tabs: {}", tabs.join(", ")));
    }
    if pap.borders != bp.borders && !pap.borders.is_none() {
        let b = &pap.borders;
        let boxed = [b.top, b.bottom, b.left, b.right]
            .iter()
            .all(|l| l.style != BorderStyle::None);
        parts.push(if b.shadow {
            "Border: Shadow".into()
        } else if boxed {
            "Border: Box".into()
        } else {
            "Border".into()
        });
    }
    if pap.shading_color != bp.shading_color {
        parts.push(match pap.shading_color {
            Some(color) => format!("Shading: #{:06X}", color.0),
            None => "Shading: None".into(),
        });
    }
}

/// What a style sets, in plain words: "Sets: Georgia, 12 pt, Bold, Red".
/// Bold and the other on/off properties switch the paragraph's own value,
/// so they are named only when the style turns them over.
pub fn character_style_summary(doc: &Document, f: CharacterFormat) -> String {
    let has = |bit: u16| f.mask & bit != 0;
    let p = f.props;
    let points = |twips: i32| {
        let s = format!("{:.1}", twips.unsigned_abs() as f32 / 20.0);
        s.trim_end_matches(".0").to_string()
    };
    let mut parts: Vec<String> = Vec::new();
    if has(CharacterFormat::FONT) {
        parts.push(doc.font_name(p.font).to_string());
    }
    if has(CharacterFormat::SIZE) {
        parts.push(format!("{} pt", points(p.size as i32 * 10)));
    }
    for (bit, on, name) in [
        (CharacterFormat::BOLD, p.bold, "Bold"),
        (CharacterFormat::ITALIC, p.italic, "Italic"),
        (CharacterFormat::STRIKE, p.strike, "Strikethrough"),
        (CharacterFormat::SMALL_CAPS, p.small_caps, "Small Caps"),
        (CharacterFormat::ALL_CAPS, p.all_caps, "All Caps"),
        (CharacterFormat::HIDDEN, p.hidden, "Hidden"),
    ] {
        if has(bit) && on {
            parts.push(name.into());
        }
    }
    if has(CharacterFormat::UNDERLINE) {
        parts.push(if p.underline == Underline::None {
            "No Underline".into()
        } else {
            "Underline".into()
        });
    }
    if has(CharacterFormat::COLOR) {
        parts.push(format!("Color {}", units::hex(p.color)));
    }
    if has(CharacterFormat::HIGHLIGHT) {
        parts.push(highlight_words(p.highlight));
    }
    if has(CharacterFormat::SCRIPT) && p.script != quill_core::Script::None {
        parts.push(
            if p.script == quill_core::Script::Super {
                "Superscript"
            } else {
                "Subscript"
            }
            .to_string(),
        );
    }
    if has(CharacterFormat::POSITION) && p.position != 0 {
        let way = if p.position > 0 { "Raised" } else { "Lowered" };
        parts.push(format!("{way} {} pt", points(p.position)));
    }
    if has(CharacterFormat::SPACING) && p.spacing != 0 {
        let way = if p.spacing > 0 {
            "Expanded"
        } else {
            "Condensed"
        };
        parts.push(format!("{way} {} pt", points(p.spacing)));
    }
    if parts.is_empty() {
        "Sets nothing yet: text keeps its paragraph's formatting.".into()
    } else {
        format!("Sets: {}", parts.join(", "))
    }
}

/// "Highlight: Yellow", or the color's code when it has no name.
fn highlight_words(color: Option<Rgb>) -> String {
    match color {
        None => "No Highlight".into(),
        Some(c) => format!("Highlight: {}", highlight_name(c)),
    }
}

/// What a highlight color is called, or its code.
pub fn highlight_name(color: Rgb) -> String {
    HIGHLIGHTS
        .iter()
        .find(|(_, _, c)| *c == color)
        .map_or_else(|| units::hex(color), |(_, name, _)| (*name).to_owned())
}

/// The parts of a character format that changed.
pub fn format_differences(old: &CharProps, new: &CharProps, doc: &Document) -> Vec<String> {
    let mut out = Vec::new();
    flag(&mut out, new.bold, old.bold, "Bold");
    flag(&mut out, new.italic, old.italic, "Italic");
    flag(
        &mut out,
        new.underline != Underline::None,
        old.underline != Underline::None,
        "Underline",
    );
    flag(&mut out, new.strike, old.strike, "Strikethrough");
    flag(&mut out, new.small_caps, old.small_caps, "Small Caps");
    flag(&mut out, new.all_caps, old.all_caps, "All Caps");
    flag(&mut out, new.hidden, old.hidden, "Hidden");
    if new.font != old.font {
        out.push(format!("Font: {}", doc.font_name(new.font)));
    }
    if new.size != old.size {
        let pt = new.size as f32 / 2.0;
        out.push(format!("{pt} pt"));
    }
    if new.color != old.color {
        out.push("Font Color".to_string());
    }
    if new.highlight != old.highlight {
        out.push(highlight_words(new.highlight));
    }
    if new.position != old.position {
        out.push(if new.position > 0 {
            "Superscript".to_string()
        } else if new.position < 0 {
            "Subscript".to_string()
        } else {
            "Normal Position".to_string()
        });
    }
    if new.spacing != old.spacing {
        out.push("Spacing".to_string());
    }
    if out.is_empty() {
        out.push("Format".to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_differences_from_the_base_style() {
        let d = Document::new();
        let h1 = d.styles.find("heading 1").unwrap();
        let s = d.styles.get(h1);
        let text = describe(&d, s.based_on, &s.pap, &s.chp);
        assert!(text.starts_with("Normal + "), "{text}");
        // Headings use the default document font, so it is no difference.
        assert!(!text.contains("Font:"), "{text}");
        assert!(text.contains("Bold"), "{text}");
        let n = d.styles.get(0);
        assert_eq!(
            describe(&d, None, &n.pap, &n.chp),
            format!("Font: {} 12 Point, Flush Left", quill_core::default_font())
        );
    }
}
