//! Measurements and colors as the person reads and types them: lengths are
//! shown in their unit and typed in any unit Quill knows.

use quill_core::Twips;
use quill_core::props::Rgb;

/// How far one press of a stepper moves a length.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StepSize {
    /// Sizes and places: a tenth of an inch.
    Coarse,
    /// Margins: a hundredth of an inch.
    Fine,
}

/// Parse "1.25 in", "1.25\"", "12 pt", "3 cm", "1p6", "6 li" (lines of
/// 12 points). A bare number means `default_unit` ("in" or "pt").
pub fn parse(s: &str, default_unit: &str) -> Option<Twips> {
    let s = s.trim().to_ascii_lowercase();
    if s.is_empty() {
        return Some(0);
    }
    let split = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+'))
        .unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    let n: f64 = num.parse().ok()?;
    let unit = unit.trim();
    let unit = if unit.is_empty() { default_unit } else { unit };
    let per = match unit {
        "in" | "\"" | "inch" | "inches" => 1440.0,
        "pt" | "pts" | "point" | "points" => 20.0,
        "cm" => 1440.0 / 2.54,
        "mm" => 1440.0 / 25.4,
        "pi" | "p" | "pica" | "picas" => 240.0,
        "li" | "line" | "lines" => 240.0,
        _ => return None,
    };
    // Refuse anything past a million twips (about 700 inches) instead
    // of letting the cast saturate; i32::MIN has no absolute value.
    let t = (n * per).round();
    if !t.is_finite() || t.abs() > 1_000_000.0 {
        return None;
    }
    Some(t as Twips)
}

/// The number and unit in text typed as a length: "500 pt" is 500 and
/// "pt"; "12" and a unit not known are 12 and the one chosen in
/// Preferences. None for text that does not start with a number.
fn number_and_unit(typed: &str) -> Option<(f64, &'static str)> {
    let typed = typed.trim().to_ascii_lowercase();
    let split = typed
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+'))
        .unwrap_or(typed.len());
    let n: f64 = typed[..split].parse().ok()?;
    let unit = match typed[split..].trim() {
        "in" | "\"" | "inch" | "inches" => "in",
        "pt" | "pts" | "point" | "points" => "pt",
        "cm" => "cm",
        "mm" => "mm",
        "pi" | "p" | "pica" | "picas" => "pi",
        "li" | "line" | "lines" => "li",
        "" => crate::settings::with(|s| s.unit).abbrev(),
        _ => return None,
    };
    Some((n, unit))
}

fn twips_per(unit: &str) -> f64 {
    if unit == "li" { 240.0 } else { per_unit(unit) }
}

/// `t` written in the unit `typed` was typed in ("500 pt" gives pt, "3 cm"
/// cm, "12" or an unknown unit the one chosen in Preferences). Rounded
/// toward zero, so a limit stated this way is never over the limit.
pub fn length_like(typed: &str, t: Twips) -> String {
    let unit = number_and_unit(typed)
        .map_or_else(|| crate::settings::with(|s| s.unit).abbrev(), |(_, u)| u);
    let v = f64::from(t) / twips_per(unit);
    let v = ((v.abs() * 100.0) + 1e-6).floor() / 100.0 * v.signum();
    format!("{} {unit}", trim(v))
}

/// The warning for a length typed that is a number but outside
/// `lowest..=highest`, with the range in the unit typed. None when the
/// text is in range or is not a number at all.
pub fn range_warning(what: &str, typed: &str, lowest: Twips, highest: Twips) -> Option<String> {
    let (n, unit) = number_and_unit(typed)?;
    let twips = n * twips_per(unit);
    (!(f64::from(lowest)..=f64::from(highest)).contains(&twips)).then(|| {
        format!(
            "{what} must be a distance from {} to {}.",
            length_like(typed, lowest),
            length_like(typed, highest)
        )
    })
}

/// A length in the unit chosen in Preferences: "1.25 in", "3.17 cm".
pub fn length(t: Twips) -> String {
    length_in(crate::settings::with(|s| s.unit), t)
}

/// `length` for a unit given, for code that already holds the settings.
pub fn length_in(unit: crate::settings::Unit, t: Twips) -> String {
    let per = per_unit(unit.abbrev());
    format!("{} {}", trim(t as f64 / per), unit.abbrev())
}

/// Parse a length typed in a dialog; a bare number is in the unit
/// chosen in Preferences.
pub fn parse_length(s: &str) -> Option<Twips> {
    parse(s, crate::settings::with(|s| s.unit).abbrev())
}

/// Read a length field that was filled in from `old`. While it still
/// says what `length(old)` showed, `old` itself comes back: the shown
/// text is rounded, and re-reading it would change a measurement
/// nobody edited (12 pt shows as 0.17 in, which reads back as 12.25 pt).
pub fn parse_length_from(s: &str, old: Twips) -> Option<Twips> {
    if s.trim() == length(old) {
        Some(old)
    } else {
        parse_length(s)
    }
}

fn per_unit(unit: &str) -> f64 {
    match unit {
        "cm" => 1440.0 / 2.54,
        "mm" => 1440.0 / 25.4,
        "pt" => 20.0,
        "pi" => 240.0,
        _ => 1440.0,
    }
}

/// A length field's text after one press of its stepper: the next
/// multiple of the step above or below it, in the unit it is written in.
/// A percentage moves a whole percent. None for text that is not a
/// number.
pub fn stepped(s: &str, size: StepSize, up: bool, signed: bool) -> Option<String> {
    stepped_in(
        crate::settings::with(|s| s.unit).abbrev(),
        s,
        size,
        up,
        signed,
    )
}

fn stepped_in(
    default_unit: &str,
    s: &str,
    size: StepSize,
    up: bool,
    signed: bool,
) -> Option<String> {
    let s = s.trim().to_ascii_lowercase();
    let percent = s.ends_with('%');
    let unit = ["in", "\"", "cm", "mm", "pt", "pi"]
        .into_iter()
        .find(|u| s.ends_with(u))
        .map(|u| if u == "\"" { "in" } else { u });
    let (value, unit) = if s.is_empty() {
        (0.0, default_unit)
    } else if percent {
        (s.trim_end_matches('%').trim().parse().ok()?, "%")
    } else {
        let unit = unit.unwrap_or(default_unit);
        (parse(&s, unit)? as f64 / per_unit(unit), unit)
    };
    let fine = size == StepSize::Fine;
    let step = match unit {
        "%" => 1.0,
        "cm" => {
            if fine {
                0.01
            } else {
                0.1
            }
        }
        "mm" => {
            if fine {
                0.1
            } else {
                1.0
            }
        }
        "pt" => {
            if fine {
                1.0
            } else {
                6.0
            }
        }
        "pi" => {
            if fine {
                0.1
            } else {
                0.5
            }
        }
        _ => {
            if fine {
                0.01
            } else {
                0.1
            }
        }
    };
    // Lengths are held in twips, so a value shown as 0.1 can come back
    // a hair off it; count that as being on the multiple.
    let at = value / step;
    let near = 0.05;
    let next = if up {
        (at + near).floor() + 1.0
    } else {
        (at - near).ceil() - 1.0
    };
    let mut next = next * step;
    if !signed {
        next = next.max(0.0);
    }
    let number = trim(next);
    Some(if percent {
        format!("{number}%")
    } else {
        format!("{number} {unit}")
    })
}

/// Points the way the original shows them: "12 pt".
pub fn points(t: Twips) -> String {
    format!("{} pt", trim(t as f64 / 20.0))
}

fn trim(v: f64) -> String {
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.to_string() }
}

/// A color as an HTML color code: "#RRGGBB".
pub fn hex(c: Rgb) -> String {
    format!("#{:06X}", c.0 & 0xFF_FFFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stepper_goes_to_the_next_multiple_of_its_step() {
        use super::StepSize::{Coarse, Fine};
        let step = |s, size, up| stepped_in("in", s, size, up, false).unwrap();
        assert_eq!(step("", Coarse, true), "0.1 in");
        assert_eq!(step("0.08 in", Coarse, true), "0.1 in");
        assert_eq!(step("0.1 in", Coarse, true), "0.2 in");
        assert_eq!(step("0.1 in", Coarse, false), "0 in");
        assert_eq!(step("0 in", Coarse, false), "0 in");
        assert_eq!(step("0.08 in", Fine, true), "0.09 in");
        assert_eq!(step("0.08 in", Fine, false), "0.07 in");
        assert_eq!(step("1.39\"", Coarse, false), "1.3 in");
        assert_eq!(step("2.5 cm", Coarse, true), "2.6 cm");
        assert_eq!(step("12 pt", Coarse, true), "18 pt");
        assert_eq!(step("33%", Coarse, true), "34%");
        assert_eq!(step("0.5", Coarse, true), "0.6 in");
        assert_eq!(
            stepped_in("in", "0 in", Coarse, false, true).unwrap(),
            "-0.1 in"
        );
        assert_eq!(stepped_in("in", "wide", Coarse, true, false), None);
    }

    #[test]
    fn parses_word_units() {
        assert_eq!(parse("1.25 in", "in"), Some(1800));
        assert_eq!(parse("1.25\"", "in"), Some(1800));
        assert_eq!(parse("12 pt", "in"), Some(240));
        assert_eq!(parse("25.4 mm", "in"), Some(1440));
        // Unedited text gives back the exact value it was shown from.
        assert_eq!(length(240), "0.17 in");
        assert_eq!(parse_length_from("0.17 in", 240), Some(240));
        assert_eq!(parse_length_from(" 0.17 in ", 240), Some(240));
        assert_eq!(parse_length_from("0.17", 240), Some(245));
        assert_eq!(parse_length_from("0.25 in", 240), Some(360));
        assert_eq!(parse("1.5 pica", "in"), Some(360));
        assert_eq!(parse("1.5 picas", "in"), Some(360));
        assert_eq!(parse("25.4", "mm"), Some(1440));
        assert_eq!(parse("12", "pt"), Some(240));
        assert_eq!(parse("2.54cm", "in"), Some(1440));
        assert_eq!(parse("-0.5 in", "in"), Some(-720));
        assert_eq!(parse("", "in"), Some(0));
        assert_eq!(parse("abc", "in"), None);
    }

    #[test]
    fn a_limit_is_stated_in_the_unit_the_person_typed() {
        assert_eq!(length_like("500 pt", 31680), "1584 pt");
        assert_eq!(length_like("50000 in", 31680), "22 in");
        assert_eq!(length_like("9999 CM", 31680), "55.88 cm");
        assert_eq!(length_like("9999mm", 31680), "558.8 mm");
        assert_eq!(length_like("200 picas", 31680), "132 pi");
        assert_eq!(length_like("1e9", 31680), "22 in");
        assert_eq!(length_like("-1", 31680), "22 in");
        assert_eq!(length_like("", 31680), "22 in");
        assert_eq!(length_like("5 pt", -31680), "-1584 pt");
        assert_eq!(
            range_warning("Space", "5000 pt", 0, 31680).unwrap(),
            "Space must be a distance from 0 pt to 1584 pt."
        );
        assert_eq!(
            range_warning("Indent", "-99 cm", -31680, 31680).unwrap(),
            "Indent must be a distance from -55.88 cm to 55.88 cm."
        );
        assert_eq!(range_warning("Space", "5 pt", 0, 31680), None);
        assert_eq!(range_warning("Space", "abc", 0, 31680), None);
        assert_eq!(range_warning("Space", "12 parsecs", 0, 31680), None);
    }

    #[test]
    fn rejects_out_of_range_lengths() {
        for text in [
            "-999999999999 pt",
            "999999999999 pt",
            "99999999999999999999999999999999999999 in",
            "-99999999999999999999999999999999999999",
            "1000000 in",
        ] {
            assert_eq!(parse(text, "in"), None, "{text}");
        }
        assert_eq!(parse("-1000000", "pt"), None);
        assert_eq!(parse("1e5 pt", "in"), None);
        assert_eq!(parse("\u{ff11}\u{ff12} pt", "in"), None);
        assert_eq!(parse("-1.0 in", "in"), Some(-1440));
        // The limit itself is still accepted.
        assert_eq!(parse("50000 pt", "in"), Some(1_000_000));
    }

    #[test]
    fn formats_like_word() {
        assert_eq!(length(1800), "1.25 in");
        assert_eq!(length(0), "0 in");
        assert_eq!(length(720), "0.5 in");
        assert_eq!(points(240), "12 pt");
        assert_eq!(points(30), "1.5 pt");
    }
}
