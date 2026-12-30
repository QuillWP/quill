//! Word's formatting settings that Quill has nothing for, read from a .docx
//! and written back to one. The model holds them by number
//! (`quill_core::word_settings`); this is what they are.
//!
//! Only the settings named here are kept: ones that mean the same wherever
//! they are written. Those that name another part of the file (its theme,
//! its numbering, a picture) would mean nothing without it.
//!
//! A setting is one of these:
//! - an element, by its name, with the element as its value: `kern` is
//!   `<w:kern w:val="28"/>`. Names from Word 2010's namespace begin `w14:`.
//! - one attribute of an element whose attributes are inherited apart, such
//!   as `lang@eastAsia`, with the attribute's value.
//! - a companion: what other scripts have beside the setting Quill shows,
//!   kept while the two differ (see `COMPANIONS`).
//!
//! Some elements say more than Quill shows, such as a wavy underline, which
//! it shows as a plain one. Such an element is written in place of Quill's
//! own while the text still has what Quill showed for it (`Shown`), so a
//! change made in Quill counts.

use super::read::{alignment, columns, read_shading, underline};
use crate::export::escape_attr;
use crate::report::ImportReport;
use crate::xml::{Element, Node};
use quill_core::props::{CellProps, CharProps, ParaProps, Rgb};
use quill_core::word_settings::{self as table, Settings};
use quill_core::{Document, PageNumberFormat, SectionProps};
use std::fmt::Write as _;
use std::sync::Arc;

/// What a setting belongs to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    Run,
    Paragraph,
    Cell,
    Row,
    Table,
    Section,
    Document,
    Style,
}

/// How a setting is taken off where what is under it has it on.
#[derive(Clone, Copy, PartialEq)]
enum Without {
    /// An on/off setting that is off unless said.
    Off,
    /// An on/off setting that is on unless said.
    On,
    /// This value.
    Value(&'static str),
    /// There is no way to say so.
    Nothing,
}

use Without::{Nothing, Off, On, Value};

impl Without {
    /// The setting `name` taken off, as it is written.
    fn xml(self, name: &str) -> Option<String> {
        Some(match self {
            Off => switch(name, false),
            On => switch(name, true),
            Value(value) => {
                let name = with_prefix(name);
                let prefix = name.split(':').next().unwrap_or("w");
                format!(r#"<{name} {prefix}:val="{value}"/>"#)
            }
            Nothing => return None,
        })
    }
}

type Known = [(&'static str, Without)];

const RUN: &Known = &[
    ("u", Nothing),
    ("shd", Nothing),
    ("dstrike", Off),
    ("outline", Off),
    ("shadow", Off),
    ("emboss", Off),
    ("imprint", Off),
    ("noProof", Off),
    ("snapToGrid", On),
    ("webHidden", Off),
    ("w", Value("100")),
    ("kern", Value("0")),
    ("effect", Value("none")),
    ("bdr", Value("none")),
    ("fitText", Nothing),
    ("rtl", Off),
    ("cs", Off),
    ("em", Value("none")),
    ("eastAsianLayout", Nothing),
    ("specVanish", Off),
    ("w14:glow", Nothing),
    ("w14:shadow", Nothing),
    ("w14:reflection", Nothing),
    ("w14:textOutline", Nothing),
    ("w14:textFill", Nothing),
    ("w14:scene3d", Nothing),
    ("w14:props3d", Nothing),
    ("w14:ligatures", Value("none")),
    ("w14:numForm", Value("default")),
    ("w14:numSpacing", Value("default")),
    ("w14:stylisticSets", Nothing),
    ("w14:cntxtAlts", Off),
];

const PARAGRAPH: &Known = &[
    ("jc", Nothing),
    ("shd", Nothing),
    ("suppressAutoHyphens", Off),
    ("kinsoku", On),
    ("wordWrap", On),
    ("overflowPunct", On),
    ("topLinePunct", Off),
    ("autoSpaceDE", On),
    ("autoSpaceDN", On),
    ("bidi", Off),
    ("adjustRightInd", On),
    ("snapToGrid", On),
    ("mirrorIndents", Off),
    ("suppressOverlap", Off),
    ("textDirection", Value("lrTb")),
    ("textAlignment", Value("auto")),
    ("textboxTightWrap", Value("none")),
    ("outlineLvl", Value("9")),
];

const CELL: &Known = &[
    ("shd", Nothing),
    ("noWrap", Off),
    ("textDirection", Nothing),
    ("tcFitText", Off),
];

const ROW: &Known = &[("hidden", Off)];

const TABLE: &Known = &[("tblOverlap", Nothing), ("bidiVisual", Off)];

const SECTION: &Known = &[
    ("paperSrc", Nothing),
    ("cols", Nothing),
    ("formProt", On),
    ("vAlign", Nothing),
    ("noEndnote", Off),
    ("textDirection", Nothing),
    ("bidi", Off),
    ("rtlGutter", Off),
    ("docGrid", Nothing),
];

const STYLE: &Known = &[
    ("aliases", Nothing),
    ("autoRedefine", Off),
    ("hidden", Off),
    ("uiPriority", Nothing),
    ("semiHidden", Off),
    ("unhideWhenUsed", Off),
    ("qFormat", Off),
    ("locked", Off),
];

/// Settings of the whole document. All are in settings.xml but the list of
/// styles Word knows of and the file does not have, which is in styles.xml.
const DOCUMENT: &Known = &[
    (LATENT_STYLES, Nothing),
    ("compat", Nothing),
    ("writeProtection", Nothing),
    ("removePersonalInformation", Off),
    ("removeDateAndTime", Off),
    ("doNotDisplayPageBoundaries", Off),
    ("displayBackgroundShape", Off),
    ("bordersDoNotSurroundHeader", Off),
    ("bordersDoNotSurroundFooter", Off),
    ("gutterAtTop", Off),
    ("hideSpellingErrors", Off),
    ("hideGrammaticalErrors", Off),
    ("activeWritingStyle", Nothing),
    ("formsDesign", Off),
    ("linkStyles", Off),
    ("stylePaneFormatFilter", Nothing),
    ("stylePaneSortMethod", Nothing),
    ("documentType", Nothing),
    ("revisionView", Nothing),
    ("doNotTrackMoves", Off),
    ("doNotTrackFormatting", Off),
    ("documentProtection", Nothing),
    ("autoFormatOverride", Off),
    ("styleLockTheme", Off),
    ("styleLockQFSet", Off),
    ("autoHyphenation", Off),
    ("consecutiveHyphenLimit", Nothing),
    ("hyphenationZone", Nothing),
    ("doNotHyphenateCaps", Off),
    ("showEnvelope", Off),
    ("summaryLength", Nothing),
    ("bookFoldRevPrinting", Off),
    ("bookFoldPrinting", Off),
    ("bookFoldPrintingSheets", Nothing),
    ("drawingGridHorizontalSpacing", Nothing),
    ("drawingGridVerticalSpacing", Nothing),
    ("displayHorizontalDrawingGridEvery", Nothing),
    ("displayVerticalDrawingGridEvery", Nothing),
    ("doNotUseMarginsForDrawingGridOrigin", Off),
    ("drawingGridHorizontalOrigin", Nothing),
    ("drawingGridVerticalOrigin", Nothing),
    ("doNotShadeFormData", Off),
    ("noPunctuationKerning", Off),
    ("characterSpacingControl", Nothing),
    ("printTwoOnOne", Off),
    ("strictFirstAndLastChars", Off),
    ("noLineBreaksAfter", Nothing),
    ("noLineBreaksBefore", Nothing),
    ("savePreviewPicture", Off),
    ("updateFields", Off),
    ("m:mathPr", Nothing),
    ("themeFontLang", Nothing),
    ("doNotIncludeSubdocsInStats", Off),
    ("doNotAutoCompressPictures", Off),
    ("decimalSymbol", Nothing),
    ("listSeparator", Nothing),
];

pub(super) const LATENT_STYLES: &str = "latentStyles";

/// Which kind of font characters that several scripts share are in.
const HINT: &str = "rFonts@hint";

/// Attributes that are settings of their own, by element. Each is inherited
/// apart from the element's others.
const RUN_ATTRIBUTES: &[(&str, &str)] = &[
    ("lang", "val"),
    ("lang", "eastAsia"),
    ("lang", "bidi"),
    ("rFonts", "hint"),
    ("rFonts", "eastAsia"),
];
const SECTION_ATTRIBUTES: &[(&str, &str)] = &[
    ("pgNumType", "fmt"),
    ("pgNumType", "chapStyle"),
    ("pgNumType", "chapSep"),
    ("cols", "sep"),
];

/// The page number formats Quill has. Any other shows as plain numbers.
const SHOWN_FORMATS: [&str; 5] = [
    "decimal",
    "upperRoman",
    "lowerRoman",
    "upperLetter",
    "lowerLetter",
];

/// Settings text in other scripts has beside one Quill shows: bold in Hebrew
/// or Arabic beside bold, and the fonts for them and for accented letters
/// beside the font. Quill has one of each and writes it for all of them, so
/// one is kept only where it differs, with the value it stood beside:
/// `28|24` is size 28 beside size 24. Once Quill's own changes, the
/// companion follows it. A character style that has one and not Quill's own
/// has it beside whatever the text has: `28|*`.
const COMPANIONS: [Companion; 5] = [
    Companion::Bold,
    Companion::Italic,
    Companion::Size,
    Companion::Font("cs", "cstheme"),
    Companion::Font("hAnsi", "hAnsiTheme"),
];

/// Stands beside any value.
const ANY: &str = "*";

#[derive(Clone, Copy)]
enum Companion {
    Bold,
    Italic,
    Size,
    /// The attribute of `rFonts`, and the one that overrides it with a font
    /// of the theme.
    Font(&'static str, &'static str),
}

impl Companion {
    fn name(self) -> &'static str {
        match self {
            Companion::Bold => "bCs",
            Companion::Italic => "iCs",
            Companion::Size => "szCs",
            Companion::Font("cs", _) => "rFonts@cs",
            Companion::Font(..) => "rFonts@hAnsi",
        }
    }

    /// What Quill has for `c`, which the companion stands beside.
    fn beside(self, doc: &Document, c: &CharProps) -> String {
        match self {
            Companion::Bold => u8::from(c.bold).to_string(),
            Companion::Italic => u8::from(c.italic).to_string(),
            Companion::Size => c.size.to_string(),
            Companion::Font(..) => doc.font_name(c.font).to_string(),
        }
    }

    /// The value `rpr` gives it, or whether it is one of the theme's.
    fn given(self, rpr: &Element) -> Result<Option<String>, Themed> {
        let on = |name| rpr.child(name).map(|e| u8::from(e.on()).to_string());
        Ok(match self {
            Companion::Bold => on("bCs"),
            Companion::Italic => on("iCs"),
            Companion::Size => rpr
                .child("szCs")
                .and_then(|e| e.int("val"))
                .map(|n| n.clamp(2, 3200).to_string()),
            Companion::Font(attr, theme) => {
                let fonts = rpr.child("rFonts");
                if fonts.is_some_and(|f| f.attr(theme).is_some()) {
                    return Err(Themed);
                }
                // With no font for plain letters, Quill shows this one.
                let shown = attr == "hAnsi" && fonts.is_some_and(|f| f.attr("ascii").is_none());
                fonts
                    .filter(|_| !shown)
                    .and_then(|f| f.attr(attr))
                    .filter(|v| is_plain(v) && !v.contains('|'))
                    .map(str::to_string)
            }
        })
    }

    /// Its value for `c`: the one kept, while Quill's is the one it stood
    /// beside, or else Quill's.
    fn of(self, doc: &Document, c: &CharProps, kept: &Settings) -> String {
        let beside = self.beside(doc, c);
        kept.get(self.name())
            .and_then(|v| v.split_once('|'))
            .filter(|(_, was)| *was == beside || *was == ANY)
            .map_or(beside, |(own, _)| own.to_string())
    }
}

/// A font named by its place in the theme.
struct Themed;

fn known(place: Place) -> &'static Known {
    match place {
        Place::Run => RUN,
        Place::Paragraph => PARAGRAPH,
        Place::Cell => CELL,
        Place::Row => ROW,
        Place::Table => TABLE,
        Place::Section => SECTION,
        Place::Document => DOCUMENT,
        Place::Style => STYLE,
    }
}

fn attributes(place: Place) -> &'static [(&'static str, &'static str)] {
    match place {
        Place::Run => RUN_ATTRIBUTES,
        Place::Section => SECTION_ATTRIBUTES,
        _ => &[],
    }
}

/// The elements of each place in the order the format wants them. Those not
/// here go last.
pub(super) fn order(place: Place) -> &'static str {
    match place {
        Place::Run => {
            "ins del rStyle rFonts b bCs i iCs caps smallCaps strike dstrike outline shadow \
             emboss imprint noProof snapToGrid vanish webHidden color spacing w kern position sz \
             szCs highlight u effect bdr shd fitText vertAlign rtl cs em lang eastAsianLayout \
             specVanish w14:glow w14:shadow w14:reflection w14:textOutline w14:textFill \
             w14:scene3d w14:props3d w14:ligatures w14:numForm w14:numSpacing \
             w14:stylisticSets w14:cntxtAlts"
        }
        Place::Paragraph => {
            "pStyle keepNext keepLines pageBreakBefore framePr widowControl numPr \
             suppressLineNumbers pBdr shd tabs suppressAutoHyphens kinsoku wordWrap \
             overflowPunct topLinePunct autoSpaceDE autoSpaceDN bidi adjustRightInd snapToGrid \
             spacing ind contextualSpacing mirrorIndents suppressOverlap jc textDirection \
             textAlignment textboxTightWrap outlineLvl"
        }
        Place::Cell => {
            "tcW gridSpan vMerge tcBorders shd noWrap tcMar textDirection tcFitText vAlign \
             hideMark"
        }
        Place::Row => "cantSplit gridBefore wBefore jc trHeight tblHeader hidden",
        Place::Table => {
            "tblpPr tblOverlap bidiVisual tblW jc tblCellSpacing tblInd tblBorders tblLayout \
             tblCellMar tblLook tblCaption tblDescription"
        }
        Place::Section => {
            "headerReference footerReference footnotePr endnotePr type pgSz pgMar paperSrc \
             pgBorders lnNumType pgNumType cols formProt vAlign noEndnote titlePg \
             textDirection bidi rtlGutter docGrid"
        }
        Place::Style => {
            "name aliases basedOn next autoRedefine hidden uiPriority semiHidden unhideWhenUsed \
             qFormat locked"
        }
        Place::Document => {
            "writeProtection view removePersonalInformation removeDateAndTime \
             doNotDisplayPageBoundaries displayBackgroundShape mirrorMargins \
             bordersDoNotSurroundHeader bordersDoNotSurroundFooter gutterAtTop \
             hideSpellingErrors hideGrammaticalErrors activeWritingStyle formsDesign linkStyles \
             stylePaneFormatFilter stylePaneSortMethod documentType revisionView trackRevisions \
             doNotTrackMoves doNotTrackFormatting documentProtection autoFormatOverride \
             styleLockTheme styleLockQFSet defaultTabStop autoHyphenation \
             consecutiveHyphenLimit hyphenationZone doNotHyphenateCaps showEnvelope \
             summaryLength evenAndOddHeaders bookFoldRevPrinting bookFoldPrinting \
             bookFoldPrintingSheets drawingGridHorizontalSpacing drawingGridVerticalSpacing \
             displayHorizontalDrawingGridEvery displayVerticalDrawingGridEvery \
             doNotUseMarginsForDrawingGridOrigin drawingGridHorizontalOrigin \
             drawingGridVerticalOrigin doNotShadeFormData noPunctuationKerning \
             characterSpacingControl printTwoOnOne strictFirstAndLastChars noLineBreaksAfter \
             noLineBreaksBefore savePreviewPicture updateFields compat m:mathPr themeFontLang \
             doNotIncludeSubdocsInStats doNotAutoCompressPictures decimalSymbol listSeparator"
        }
    }
}

// ----- what a setting may be -----

/// The longest value of a setting of text, a table or a section. A glow or a
/// text effect with a gradient is well under it.
const MAX_VALUE: usize = 4 * 1024;

/// Text an attribute can hold as it is: some, and no control characters.
fn is_plain(value: &str) -> bool {
    !value.is_empty() && value.len() <= 1024 && !value.chars().any(char::is_control)
}

/// Whether `name` is a setting kept here and `value` one it can have, so that
/// a .qwp from anywhere puts nothing else in a .docx.
pub(crate) fn is_sound(name: &str, value: &str) -> bool {
    if let Some(companion) = COMPANIONS.iter().find(|c| c.name() == name) {
        let number = |v: &str, max| v.parse::<u16>().is_ok_and(|n| n <= max);
        let beside = |v: &str, max| v == ANY || number(v, max);
        return value
            .split_once('|')
            .is_some_and(|(own, was)| match companion {
                Companion::Bold | Companion::Italic => number(own, 1) && beside(was, 1),
                Companion::Size => number(own, 3200) && beside(was, 3200),
                Companion::Font(..) => is_plain(own) && is_plain(was),
            });
    }
    if let Some((element, attr)) = name.split_once('@') {
        let named = |list: &[(&str, &str)]| list.contains(&(element, attr));
        return (named(RUN_ATTRIBUTES) || named(SECTION_ATTRIBUTES)) && is_plain(value);
    }
    let of = |place| known(place).iter().any(|(known, _)| *known == name);
    let text = [
        Place::Run,
        Place::Paragraph,
        Place::Cell,
        Place::Row,
        Place::Table,
        Place::Section,
        Place::Style,
    ];
    let longest = if text.into_iter().any(of) {
        MAX_VALUE
    } else if of(Place::Document) {
        table::MAX_SET_BYTES
    } else {
        return false;
    };
    let (prefix, local) = name.split_once(':').unwrap_or(("w", name));
    value.len() <= longest
        && crate::xml::parse(value.as_bytes())
            .is_ok_and(|e| e.name == local && as_written(&e, prefix).as_deref() == Some(value))
}

/// `e` written out with every name under `prefix`. None for one that needs
/// another part of the file: a color of the theme, say. A theme color beside
/// a plain one is left out.
fn as_written(e: &Element, prefix: &str) -> Option<String> {
    let mut out = String::new();
    put_element(&mut out, e, prefix).then_some(out)
}

fn put_element(out: &mut String, e: &Element, prefix: &str) -> bool {
    if matches!(e.name.as_str(), "schemeClr" | "AlternateContent") {
        return false;
    }
    let _ = write!(out, "<{prefix}:{}", e.name);
    for (i, (name, value)) in e.attrs.iter().enumerate() {
        let again = e.attrs[..i].iter().any(|(n, _)| n == name);
        if !again && !name.starts_with("theme") {
            let _ = write!(out, r#" {prefix}:{name}="{}""#, escape_attr(value));
        }
    }
    if e.elements().next().is_none() {
        out.push_str("/>");
        return true;
    }
    out.push('>');
    for child in &e.children {
        match child {
            Node::Element(child) => {
                if !put_element(out, child, prefix) {
                    return false;
                }
            }
            Node::Text(text) if text.trim().is_empty() => {}
            Node::Text(_) => return false,
        }
    }
    let _ = write!(out, "</{prefix}:{}>", e.name);
    true
}

/// An on/off setting as it is written, however the file said it.
fn switch(name: &str, on: bool) -> String {
    let name = with_prefix(name);
    if on {
        format!("<{name}/>")
    } else {
        let prefix = name.split(':').next().unwrap_or("w");
        format!(r#"<{name} {prefix}:val="0"/>"#)
    }
}

fn with_prefix(name: &str) -> String {
    if name.contains(':') {
        name.to_string()
    } else {
        format!("w:{name}")
    }
}

// ----- reading -----

/// The setting `e` is in `place`, if it is one kept.
fn setting_of(place: Place, e: &Element) -> Option<(&'static str, Without)> {
    // Word 2010's shadow is another setting than the old one, and says how
    // far it falls; names here have lost the prefix that tells them apart.
    let new_shadow =
        place == Place::Run && e.name == "shadow" && e.attrs.iter().any(|(n, _)| n != "val");
    known(place).iter().copied().find(|(name, _)| {
        let (prefix, local) = name.split_once(':').unwrap_or(("w", name));
        local == e.name && (local != "shadow" || new_shadow == (prefix == "w14"))
    })
}

/// Whether Quill's own settings say all that `e` does.
fn is_shown(place: Place, e: &Element) -> bool {
    let val = e.attr("val").unwrap_or_default();
    match (place, e.name.as_str()) {
        (Place::Run, "u") => {
            matches!(val, "" | "none" | "single" | "words" | "double" | "dotted")
                && e.attr("color").is_none_or(|c| c == "auto")
        }
        (Place::Run, "dstrike") => !e.on(),
        (_, "shd") => matches!(val, "" | "clear" | "nil" | "solid"),
        (Place::Paragraph, "jc") => matches!(
            val,
            "" | "left" | "start" | "center" | "right" | "end" | "both"
        ),
        (Place::Section, "cols") => e.child("col").is_none(),
        _ => false,
    }
}

/// The settings kept from `e`, the properties of something in `place`, over
/// the set `under` of what it inherits.
pub(super) fn read(place: Place, e: &Element, under: u32) -> u32 {
    let (mut own, mut gone) = (Settings::new(), Vec::new());
    for x in e.elements() {
        for (element, attr) in attributes(place) {
            let value = x
                .attr(attr)
                .filter(|v| *element == x.name && is_plain(v))
                .filter(|v| *attr != "fmt" || !SHOWN_FORMATS.contains(v));
            let name = format!("{element}@{attr}");
            if let Some(value) = value {
                own.insert(name, value.to_string());
            } else if x.name == "cols" && *element == "cols" {
                own.remove(&name);
            }
        }
        let Some((name, without)) = setting_of(place, x) else {
            continue;
        };
        let prefix = name.split_once(':').map_or("w", |(prefix, _)| prefix);
        let longest = if place == Place::Document {
            table::MAX_SET_BYTES
        } else {
            MAX_VALUE
        };
        let value = match without {
            _ if is_shown(place, x) => None,
            Off | On if x.attrs.iter().all(|(n, _)| n == "val") => Some(switch(name, x.on())),
            _ => as_written(x, prefix).filter(|v| v.len() <= longest),
        };
        // One that is as if it were not there is left out, so that a set
        // is the same however the file said it.
        let value = value.filter(|v| without.xml(name).as_ref() != Some(v));
        match value {
            Some(value) => {
                own.insert(name.to_string(), value);
            }
            None => {
                own.remove(name);
                gone.push(name.to_string());
            }
        }
    }
    if own.get(HINT).is_some_and(|hint| hint == "default") {
        own.remove(HINT);
        gone.push(HINT.into());
    }
    table::change(under, &gone, own)
}

/// The settings `word` of a heading style, or none when they are those Quill
/// gives a heading itself.
pub(super) fn of_heading(word: u32) -> u32 {
    let usual = Settings::from([
        ("qFormat".into(), switch("qFormat", true)),
        ("uiPriority".into(), r#"<w:uiPriority w:val="9"/>"#.into()),
    ]);
    if *table::get(word) == usual { 0 } else { word }
}

/// The set `word` of a paragraph without the outline level, which Quill gives
/// a heading itself.
pub(super) fn without_level(word: u32) -> u32 {
    table::change(word, &["outlineLvl".into()], Settings::new())
}

/// The set `word` of a paragraph like a heading, whose own properties are
/// `ppr`. If they take it out of the outline, that is kept: the level it has
/// otherwise is not in the set.
pub(super) fn with_body_level(word: u32, ppr: &Element) -> u32 {
    let level = ppr.child("outlineLvl");
    if level.and_then(|l| l.int("val")) != Some(9) {
        return word;
    }
    let body = r#"<w:outlineLvl w:val="9"/>"#;
    table::change(word, &[], [("outlineLvl".into(), body.into())].into())
}

/// The set `word` of a style based on none, which Quill bases on Normal, with
/// those of Normal's settings (`normal`) a style cannot take off.
pub(super) fn over_normal(place: Place, word: u32, normal: u32) -> u32 {
    let own = table::get(word);
    let stays = |name: &str| {
        let on_off = known(place).iter().find(|(known, _)| *known == name);
        match on_off {
            // Quill's own say what these are (`forced_in_run`).
            Some(("u" | "shd" | "jc", _)) => false,
            Some((_, without)) => *without == Nothing,
            None => attributes(place)
                .iter()
                .any(|(e, a)| name != HINT && name.split_once('@') == Some((*e, *a))),
        }
    };
    let more = table::get(normal)
        .iter()
        .filter(|(name, _)| !own.contains_key(*name) && stays(name))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    table::change(word, &[], more)
}

/// The settings kept from a w:rPr that turned `before` into `after`.
pub(super) fn read_run(
    doc: &Document,
    rpr: &Element,
    before: &CharProps,
    after: &CharProps,
    highlighted: bool,
) -> u32 {
    let (mut own, mut gone) = (Settings::new(), Vec::new());
    let under = table::get(before.word);
    for companion in COMPANIONS {
        let name = companion.name();
        let given = companion.given(rpr);
        let beside = companion.beside(doc, after);
        let value = match given {
            Ok(Some(value)) => value,
            // Quill's changes alone, as in Word.
            Ok(None) if companion.beside(doc, before) != beside => {
                companion.of(doc, before, &under)
            }
            Ok(None) => continue,
            Err(Themed) => beside.clone(),
        };
        if value == beside || value.is_empty() {
            gone.push(name.to_string());
        } else {
            own.insert(name.to_string(), format!("{value}|{beside}"));
        }
    }
    let word = read(Place::Run, rpr, before.word);
    // A color of its own takes the place of a fill from under it.
    if rpr.child("color").is_some() && rpr.child("textFill").is_none() {
        gone.push(table::TEXT_FILL.into());
    }
    // Word's highlighter covers the shading under it.
    if highlighted {
        gone.push("shd".into());
    }
    table::change(word, &gone, own)
}

/// The settings of a character style that sets the parts of `c` in `mask`, by
/// the w:rPr of it and those it is based on. What other scripts have beside a
/// part it does not set goes with any.
pub(super) fn of_character_style(
    doc: &Document,
    c: &CharProps,
    mask: u16,
    layers: &[Element],
) -> u32 {
    let (mut own, mut gone) = (Settings::new(), Vec::new());
    for companion in COMPANIONS {
        let name = companion.name();
        let part = table::COMPANIONS.iter().find(|(n, _)| *n == name);
        if part.is_none_or(|(_, bit)| mask & bit != 0) {
            continue;
        }
        let given = layers.iter().rev().find_map(|l| companion.given(l).ok()?);
        match given.filter(|v| !v.is_empty()) {
            Some(value) => {
                own.insert(name.to_string(), format!("{value}|{ANY}"));
            }
            None => gone.push(name.to_string()),
        }
    }
    table::change(settled(doc, c), &gone, own)
}

/// The compatibility settings but for the version of Word, which Quill reads
/// itself (`DocumentProps::word_mode`).
pub(super) fn read_document(settings: &Element) -> u32 {
    let mut settings = settings.clone();
    settings.children.retain_mut(|node| match node {
        Node::Element(e) if e.name == "compat" => {
            e.children.retain(
                |c| matches!(c, Node::Element(c) if c.attr("name") != Some("compatibilityMode")),
            );
            !e.children.is_empty()
        }
        _ => true,
    });
    read(Place::Document, &settings, 0)
}

// ----- writing -----

/// What Quill shows for a setting that says more, read back from it.
struct Shown(Option<Element>);

impl Shown {
    fn new(kept: &Settings, name: &str) -> Shown {
        Shown(
            kept.get(name)
                .and_then(|v| crate::xml::parse(v.as_bytes()).ok()),
        )
    }

    /// Whether there is one, and it does not show as `is` asks.
    fn is_stale(&self, is: impl Fn(&Element) -> bool) -> bool {
        self.0.as_ref().is_some_and(|e| !is(e))
    }
}

fn shows_fill(e: &Element, fill: Option<Rgb>) -> bool {
    read_shading(e, &mut ImportReport::default()) == fill
}

/// The set `word` without the settings `stale` names.
fn without(word: u32, stale: &[(&str, bool)]) -> Arc<Settings> {
    let gone: Vec<&str> = stale
        .iter()
        .filter(|(_, stale)| *stale)
        .map(|(name, _)| *name)
        .collect();
    let kept = table::get(word);
    if gone.is_empty() {
        return kept;
    }
    let mut kept = Settings::clone(&kept);
    kept.retain(|name, _| !gone.contains(&name.as_str()));
    Arc::new(kept)
}

/// The settings of text formatted `c` that still hold.
fn of_run(c: &CharProps) -> Arc<Settings> {
    let kept = table::get(c.word);
    let line = |e: &Element| underline(e.attr("val")) == c.underline;
    without(
        c.word,
        &[
            ("u", Shown::new(&kept, "u").is_stale(line)),
            ("dstrike", !c.strike),
            (
                "shd",
                Shown::new(&kept, "shd").is_stale(|e| shows_fill(e, c.highlight)),
            ),
        ],
    )
}

/// The settings of text formatted `c` without those Quill's own have since
/// left behind.
pub(super) fn settled(doc: &Document, c: &CharProps) -> u32 {
    let kept = of_run(c);
    let left = |companion: &Companion| {
        let beside = companion.beside(doc, c);
        let was = kept.get(companion.name()).and_then(|v| v.split_once('|'));
        was.is_some_and(|(_, was)| was != beside && was != ANY)
    };
    let gone = COMPANIONS.iter().filter(|c| left(c));
    let gone: Vec<String> = gone.map(|c| c.name().to_string()).collect();
    if gone.is_empty() && kept == table::get(c.word) {
        return c.word;
    }
    table::change(
        table::intern(Settings::clone(&kept)),
        &gone,
        Settings::new(),
    )
}

fn of_paragraph(p: &ParaProps) -> Arc<Settings> {
    let kept = table::get(p.word);
    without(
        p.word,
        &[
            (
                "jc",
                Shown::new(&kept, "jc").is_stale(|e| alignment(e.attr("val")) == p.align),
            ),
            (
                "shd",
                Shown::new(&kept, "shd").is_stale(|e| shows_fill(e, p.shading_color)),
            ),
        ],
    )
}

fn of_cell(cell: &CellProps) -> Arc<Settings> {
    let kept = table::get(cell.word);
    let shaded = Shown::new(&kept, "shd");
    let stale = shaded.is_stale(|e| shows_fill(e, cell.shading_color));
    without(cell.word, &[("shd", stale)])
}

fn of_section(s: &SectionProps) -> Arc<Settings> {
    let kept = table::get(s.word);
    let same = |e: &Element| columns(e) == (s.columns, s.column_spacing);
    let columns = Shown::new(&kept, "cols").is_stale(same);
    let numbered = s.page_number_format != PageNumberFormat::Arabic;
    without(s.word, &[("cols", columns), ("pgNumType@fmt", numbered)])
}

/// The settings of paragraph format `p` that still hold (see `settled`).
pub(super) fn settled_paragraph(p: &ParaProps) -> u32 {
    table::intern(Settings::clone(&of_paragraph(p)))
}

/// The settings of `cell` that still hold (see `settled`).
pub(super) fn settled_cell(cell: &CellProps) -> u32 {
    table::intern(Settings::clone(&of_cell(cell)))
}

/// The settings of section `s` that still hold (see `settled`).
pub(super) fn settled_section(s: &SectionProps) -> u32 {
    table::intern(Settings::clone(&of_section(s)))
}

/// The parts of Quill's own that must be written though they are the same as
/// the style's, since a kept setting over them is not. As a mask of
/// `CharacterFormat`.
pub(super) fn forced_in_run(c: &CharProps, base: &CharProps) -> u16 {
    if c.word == base.word {
        return 0;
    }
    let (own, below) = (of_run(c), of_run(base));
    table::DETAILS
        .into_iter()
        .filter(|(name, _)| own.get(*name) != below.get(*name))
        .fold(0, |mask, (_, bit)| mask | bit)
}

/// Whether text formatted `c` has shading that says more than its color, so
/// that Word's highlighter must not cover it.
pub(super) fn is_shaded(c: &CharProps) -> bool {
    c.word != 0 && of_run(c).contains_key("shd")
}

/// Whether the alignment and the shading of `p` must be written though they
/// are the same as the style's.
pub(super) fn forced_in_paragraph(p: &ParaProps, base: &ParaProps) -> (bool, bool) {
    if p.word == base.word {
        return (false, false);
    }
    let (own, below) = (of_paragraph(p), of_paragraph(base));
    let differ = |name| own.get(name) != below.get(name);
    (differ("jc"), differ("shd"))
}

/// The inside of a w:rPr, `quill` being Quill's own part of it.
pub(super) fn run(doc: &Document, quill: String, c: &CharProps, base: &CharProps) -> String {
    if c.word == 0 && base.word == 0 {
        return quill;
    }
    let (own, below) = (of_run(c), of_run(base));
    let mut parts = Parts::new(Place::Run, &quill);
    for companion in COMPANIONS {
        let value = companion.of(doc, c, &own);
        let name = companion.name();
        let (element, attr) = name.split_once('@').unwrap_or((name, ""));
        // Quill's own part of a font names it for every script.
        let written = parts.get(element);
        let written = written.is_some_and(|x| attr.is_empty() || x.contains(" w:ascii="));
        // Beside any, it is a style's: the same as the text here is no reason
        // to leave it out.
        let any = |s: &Settings| s.get(name).filter(|v| v.ends_with("|*")).cloned();
        let same = value == companion.of(doc, base, &below) && any(&own) == any(&below);
        if value.is_empty() || !written && same {
            continue;
        }
        match companion {
            Companion::Bold | Companion::Italic => {
                parts.put(element, switch(element, value == "1"))
            }
            Companion::Size => parts.put(element, format!(r#"<w:szCs w:val="{value}"/>"#)),
            Companion::Font(..) => {
                // Alone, a font for accented letters would read as the font.
                if attr == "hAnsi" && !parts.get(element).is_some_and(|f| f.contains(" w:ascii=")) {
                    parts.set(element, "ascii", doc.font_name(c.font));
                }
                parts.set(element, attr, &value);
            }
        }
    }
    if own.contains_key("dstrike") {
        parts.remove("strike");
        if own.get("dstrike") != below.get("dstrike") || quill.contains("<w:strike") {
            parts.put("dstrike", switch("dstrike", true));
        }
    }
    parts.lay(&own, &below);
    parts.join()
}

/// The inside of a w:pPr, `quill` being Quill's own part of it. A heading
/// style's outline level is Quill's to write (`heading`).
pub(super) fn paragraph(quill: String, p: &ParaProps, base: &ParaProps, heading: bool) -> String {
    if p.word == 0 && base.word == 0 {
        return quill;
    }
    let (mut own, mut below) = (of_paragraph(p), of_paragraph(base));
    if heading {
        Arc::make_mut(&mut own).remove("outlineLvl");
        Arc::make_mut(&mut below).remove("outlineLvl");
    }
    let mut parts = Parts::new(Place::Paragraph, &quill);
    parts.lay(&own, &below);
    parts.join()
}

pub(super) fn cell(quill: String, cell: &CellProps) -> String {
    over_nothing(Place::Cell, quill, &of_cell(cell))
}

pub(super) fn section(quill: String, s: &SectionProps) -> String {
    over_nothing(Place::Section, quill, &of_section(s))
}

/// The properties of a row, a table or a style, which inherit nothing.
pub(super) fn plain(place: Place, quill: String, word: u32) -> String {
    over_nothing(place, quill, &table::get(word))
}

/// The inside of settings.xml. The compatibility settings join Quill's own.
pub(super) fn document(quill: String, word: u32) -> String {
    let mut kept = table::get(word);
    if let Some(compat) = kept.get("compat").cloned()
        && let Some(more) = compat
            .strip_prefix("<w:compat>")
            .and_then(|c| c.strip_suffix("</w:compat>"))
    {
        let own = Parts::new(Place::Document, &quill);
        let mode = own
            .get("compat")
            .and_then(|c| c.strip_prefix("<w:compat>")?.strip_suffix("</w:compat>"));
        let all = format!("<w:compat>{more}{}</w:compat>", mode.unwrap_or_default());
        Arc::make_mut(&mut kept).insert("compat".into(), all);
    }
    Arc::make_mut(&mut kept).remove(LATENT_STYLES);
    over_nothing(Place::Document, quill, &kept)
}

/// The list in styles.xml of the styles Word has besides the file's.
pub(super) fn latent_styles(word: u32) -> String {
    table::get(word)
        .get(LATENT_STYLES)
        .cloned()
        .unwrap_or_default()
}

fn over_nothing(place: Place, quill: String, own: &Settings) -> String {
    if own.is_empty() {
        return quill;
    }
    let mut parts = Parts::new(place, &quill);
    parts.lay(own, &Settings::new());
    parts.join()
}

/// Properties taken apart into their elements, to add to them and put them
/// back in the order the format wants.
struct Parts {
    place: Place,
    /// Each element's name, without `w:`, and the element.
    parts: Vec<(String, String)>,
}

impl Parts {
    /// `xml` is Quill's own: elements one after the other and nothing else.
    fn new(place: Place, xml: &str) -> Parts {
        let mut parts = Vec::new();
        let (mut depth, mut start, mut at) = (0usize, 0, 0);
        while let Some(end) = xml[at..].find('>').map(|n| at + n + 1) {
            let tag = &xml[at + xml[at..].find('<').unwrap_or(0)..end];
            if tag.starts_with("</") {
                depth = depth.saturating_sub(1);
            } else if !tag.ends_with("/>") {
                depth += 1;
            }
            at = end;
            if depth == 0 {
                let part = &xml[start..end];
                let name = part[1..].split([' ', '/', '>']).next().unwrap_or_default();
                let name = name.strip_prefix("w:").unwrap_or(name);
                parts.push((name.to_string(), part.to_string()));
                start = end;
            }
        }
        Parts { place, parts }
    }

    fn get(&self, name: &str) -> Option<&str> {
        let part = self.parts.iter().find(|(n, _)| n == name)?;
        Some(&part.1)
    }

    fn has(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    fn remove(&mut self, name: &str) {
        self.parts.retain(|(n, _)| n != name);
    }

    /// Put the element `xml` in place of the one of its name, or add it.
    fn put(&mut self, name: &str, xml: String) {
        match self.parts.iter_mut().find(|(n, _)| n == name) {
            Some(part) => part.1 = xml,
            None => self.parts.push((name.to_string(), xml)),
        }
    }

    /// Give the element `name` the attribute `attr`, making it if need be.
    fn set(&mut self, name: &str, attr: &str, value: &str) {
        let attribute = format!(r#" w:{attr}="{}""#, escape_attr(value));
        let Some((_, xml)) = self.parts.iter_mut().find(|(n, _)| n == name) else {
            return self.put(name, format!("<w:{name}{attribute}/>"));
        };
        let tag = xml.find('>').map_or(xml.len(), |end| {
            end - usize::from(xml[..end].ends_with('/'))
        });
        let start = format!(r#" w:{attr}=""#);
        let old = xml[..tag].find(&start).and_then(|from| {
            let value = from + start.len();
            Some(from..value + xml[value..tag].find('"')? + 1)
        });
        xml.replace_range(old.unwrap_or(tag..tag), &attribute);
    }

    /// Add the settings `own` where they differ from `below`, what the style
    /// gives, or where Quill's own part has the element.
    fn lay(&mut self, own: &Settings, below: &Settings) {
        for (name, value) in own {
            if COMPANIONS.iter().any(|c| c.name() == name) {
                continue;
            }
            let differs = below.get(name) != Some(value);
            if let Some((element, attr)) = name.split_once('@') {
                let here = attributes(self.place).contains(&(element, attr));
                if here && (differs || self.has(element)) {
                    self.set(element, attr, value);
                }
            } else if self.knows(name) && (differs || self.has(name)) {
                self.put(name, value.clone());
            }
        }
        for name in below.keys().filter(|name| !own.contains_key(*name)) {
            if name == HINT {
                self.set("rFonts", "hint", "default");
                continue;
            }
            let known = known(self.place).iter().find(|(known, _)| known == name);
            if let Some(xml) = known.and_then(|(_, without)| without.xml(name)) {
                self.put(name, xml);
            }
        }
    }

    fn knows(&self, name: &str) -> bool {
        known(self.place).iter().any(|(known, _)| *known == name)
    }

    fn join(mut self) -> String {
        let order: Vec<&str> = order(self.place).split_whitespace().collect();
        self.parts
            .sort_by_key(|(name, _)| order.iter().position(|n| n == name).unwrap_or(order.len()));
        self.parts.into_iter().map(|(_, xml)| xml).collect()
    }
}
