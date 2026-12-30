//! Formatting of text put into the file: its font, size, color and highlight,
//! and bold, italic, strikethrough and underline. Each has an element or two
//! in the properties of a run. Bold and italic have one more for text in
//! Hebrew, Arabic and the like: `w:b` and `w:bCs`, `w:i` and `w:iCs`; the size
//! too. A line through text is `w:strike`, or `w:dstrike` if it is double. The
//! color behind text is Word's highlighter or else shading. Capitals, hidden
//! text, superscript, spacing and position have one each. `w:rFonts` names
//! a font for each kind of letters, and those Quill has nothing for stay. So
//! does the rest of the properties, and all else in the file. Where it is part
//! of a run that changed, that is divided: each part has the start tag and
//! properties of the run. New text that has one of these beside text that does
//! not gets a part too, with nothing in it yet. The mark of a paragraph has
//! properties like a run's. Attributes that another program put on any of
//! these stay.
//!
//! Word can fill letters with a color or a gradient in place of their color
//! (`w14:textFill`), and shows that. It goes when the color changes, as it does
//! in Word: Quill shows the color alone, and has not kept every fill.

use super::elements::{Elements, attributes, mark_place, rank};
use super::patch::{Splice, spliced_in};
use super::source::{Holds, ParagraphSpan, RunSpan, SourceMap, TextSpan};
use super::weave::{Block, name, preserve_space};
use super::word_settings::Place;
use super::write::{Highlighter, esc, highlight_words, rpr, script_name, underline_name};
use crate::export::escape_attr;
use quill_core::character_styles::CharacterFormat;
use quill_core::props::{CharProps, FontId, HIGHLIGHTS, Rgb, StyleId, Twips, Underline};
use quill_core::{Document, Paragraph, Script, word_settings};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// What the properties of text depend on in the rest of the document.
#[derive(Clone, Copy)]
pub(super) struct Around<'a> {
    /// The document as it is now.
    pub doc: &'a Document,
    /// What the file calls its character styles.
    pub styles: &'a HashMap<u16, String>,
    /// Whether a style fills letters with more than their color.
    pub has_fills: bool,
}

/// What can change.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Toggle {
    Font,
    Bold,
    Italic,
    Strike,
    Color,
    Size,
    Highlight,
    Underline,
    AllCaps,
    SmallCaps,
    Hidden,
    Spacing,
    Position,
    Script,
    CharacterStyle,
}

const COUNT: usize = 15;

/// Where the color is in those.
const COLOR: usize = 4;

/// What Word fills letters with, over their color.
const FILL: &str = word_settings::TEXT_FILL;

const TOGGLES: [Toggle; COUNT] = [
    Toggle::Font,
    Toggle::Bold,
    Toggle::Italic,
    Toggle::Strike,
    Toggle::Color,
    Toggle::Size,
    Toggle::Highlight,
    Toggle::Underline,
    Toggle::AllCaps,
    Toggle::SmallCaps,
    Toggle::Hidden,
    Toggle::Spacing,
    Toggle::Position,
    Toggle::Script,
    Toggle::CharacterStyle,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Value {
    Font(FontId),
    On(bool),
    Color(Rgb),
    Size(u16),
    Highlight(Option<Rgb>),
    Underline(Underline),
    /// In twips.
    Spacing(Twips),
    Position(Twips),
    Script(Script),
    /// By its number, or zero for none.
    CharacterStyle(u16),
}

/// One of those as text has it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct State {
    value: Value,
    /// It was done by hand over a character style.
    by_hand: bool,
    /// What Quill keeps for Word beside it: how text in other scripts has it,
    /// that a line through text is double, or an underline or shading that
    /// Quill shows as another, as an element.
    kept: [Option<String>; 2],
}

/// The attributes of `w:rFonts` for letters that Quill has the font of, and
/// those that name a font of the theme for them.
const LATIN: [&str; 4] = ["ascii", "hAnsi", "asciiTheme", "hAnsiTheme"];
/// The same for text in other scripts, which goes with it.
const SCRIPTS: [&str; 2] = ["cs", "cstheme"];

impl Toggle {
    /// The names of its elements.
    fn names(self) -> &'static [&'static str] {
        match self {
            Toggle::Font => &["rFonts"],
            Toggle::Bold => &["b", "bCs"],
            Toggle::Italic => &["i", "iCs"],
            Toggle::Strike => &["strike", "dstrike"],
            Toggle::Color => &["color"],
            Toggle::Size => &["sz", "szCs"],
            Toggle::Highlight => &["highlight", "shd"],
            Toggle::Underline => &["u"],
            Toggle::AllCaps => &["caps"],
            Toggle::SmallCaps => &["smallCaps"],
            Toggle::Hidden => &["vanish"],
            Toggle::Spacing => &["spacing"],
            Toggle::Position => &["position"],
            Toggle::Script => &["vertAlign"],
            Toggle::CharacterStyle => &["rStyle"],
        }
    }

    /// The names of what is kept beside it.
    fn kept(self) -> &'static [&'static str] {
        match self {
            Toggle::Font => &["rFonts@hAnsi", "rFonts@cs"],
            Toggle::Bold => &["bCs"],
            Toggle::Italic => &["iCs"],
            Toggle::Strike => &["dstrike"],
            Toggle::Size => &["szCs"],
            Toggle::Highlight => &["shd"],
            Toggle::Underline => &["u"],
            _ => &[],
        }
    }

    fn of(self, look: &CharProps) -> State {
        let (value, bit) = match self {
            Toggle::Font => (Value::Font(look.font), CharacterFormat::FONT),
            Toggle::Bold => (Value::On(look.bold), CharacterFormat::BOLD),
            Toggle::Italic => (Value::On(look.italic), CharacterFormat::ITALIC),
            Toggle::Strike => (Value::On(look.strike), CharacterFormat::STRIKE),
            Toggle::Color => (Value::Color(look.color), CharacterFormat::COLOR),
            Toggle::Size => (Value::Size(look.size), CharacterFormat::SIZE),
            Toggle::Highlight => (Value::Highlight(look.highlight), CharacterFormat::HIGHLIGHT),
            Toggle::Underline => (Value::Underline(look.underline), CharacterFormat::UNDERLINE),
            Toggle::AllCaps => (Value::On(look.all_caps), CharacterFormat::ALL_CAPS),
            Toggle::SmallCaps => (Value::On(look.small_caps), CharacterFormat::SMALL_CAPS),
            Toggle::Hidden => (Value::On(look.hidden), CharacterFormat::HIDDEN),
            Toggle::Spacing => (Value::Spacing(look.spacing), CharacterFormat::SPACING),
            Toggle::Position => (Value::Position(look.position), CharacterFormat::POSITION),
            Toggle::Script => (Value::Script(look.script), CharacterFormat::SCRIPT),
            // No field has this bit.
            Toggle::CharacterStyle => (Value::CharacterStyle(look.character_style), 1 << 6),
        };
        let mut kept = [None, None];
        if look.word != 0 {
            let all = word_settings::get(look.word);
            for (kept, name) in kept.iter_mut().zip(self.kept()) {
                *kept = all.get(*name).cloned();
            }
        }
        State {
            value,
            by_hand: look.direct_format & bit != 0,
            kept,
        }
    }

    /// The ways to give text what it has `now`, the best first.
    fn ways(self, now: &State) -> &'static [Way] {
        use Write::{Drop, Keep, Say};
        match (self, now.value) {
            (Toggle::Bold | Toggle::Italic, _) => &[
                [Drop, Drop],
                [Drop, Say],
                [Drop, Keep],
                [Say, Say],
                [Say, Keep],
                [Say, Drop],
            ],
            (Toggle::Strike, _) if now.kept[0].is_some() => &[[Drop, Say], [Say, Say]],
            (Toggle::Strike, _) => &[[Drop, Drop], [Say, Drop], [Say, Say]],
            (Toggle::Font | Toggle::Size, _) => &[
                [Say, Say],
                [Say, Keep],
                [Drop, Drop],
                [Drop, Say],
                [Drop, Keep],
                [Say, Drop],
            ],
            (Toggle::Highlight, Value::Highlight(None)) => &[[Drop, Drop], [Say, Say]],
            (Toggle::Highlight, Value::Highlight(Some(color)))
                if now.kept[0].is_none() && HIGHLIGHTS.iter().any(|h| h.2 == color) =>
            {
                &[[Say, Keep], [Say, Drop], [Drop, Say]]
            }
            // Only shading has it, and the highlighter would cover that.
            (Toggle::Highlight, _) => &[[Drop, Say], [Say, Say]],
            (Toggle::Color, Value::Color(color)) if color != Rgb::BLACK => {
                &[[Say, Keep], [Drop, Keep]]
            }
            (Toggle::CharacterStyle, Value::CharacterStyle(1..)) => &[[Say, Keep]],
            // One element, which most text does without.
            _ => &[[Drop, Keep], [Say, Keep]],
        }
    }

    /// The element `which` of its names that says `now`, in a file whose
    /// names begin with `prefix`.
    fn element(self, which: usize, now: &State, prefix: &str) -> Option<String> {
        let name = self.names().get(which)?;
        let kept = now.kept[0].as_deref();
        // What Quill writes has the usual prefix.
        let ours = |xml: String| xml.replace("w:", prefix);
        let valued = |value: &str| format!(r#"<{prefix}{name} {prefix}val="{value}"/>"#);
        Some(match (now.value, which) {
            (Value::Font(_) | Value::CharacterStyle(_), _) => return None,
            (Value::On(on), _) => {
                let on = match (self, which) {
                    (Toggle::Strike, 1) => kept.is_some(),
                    // It can be the other way in other scripts.
                    (_, 1) => kept
                        .and_then(|kept| kept.split_once('|'))
                        .map_or(on, |(own, _)| own == "1"),
                    _ => on,
                };
                match on {
                    true => format!("<{prefix}{name}/>"),
                    false => valued("0"),
                }
            }
            (Value::Color(color), _) => valued(&format!("{:06X}", color.0)),
            (Value::Size(size), _) => {
                let other = kept
                    .and_then(|kept| kept.split_once('|'))
                    .map(|(own, _)| own);
                valued(other.filter(|_| which == 1).unwrap_or(&size.to_string()))
            }
            (Value::Highlight(color), 0) => {
                let (marker, _) = highlight_words(color, Highlighter::Word);
                let shaded = marker.is_empty() || kept.is_some();
                ours(match shaded {
                    true => highlight_words(None, Highlighter::Word).0,
                    false => marker,
                })
            }
            (Value::Highlight(color), _) => {
                let shading = || highlight_words(color, Highlighter::Shading).1;
                ours(kept.map_or_else(shading, str::to_string))
            }
            (Value::Spacing(by), _) => valued(&by.to_string()),
            (Value::Position(by), _) => valued(&crate::half_points(by).to_string()),
            (Value::Script(script), _) => valued(script_name(script)),
            (Value::Underline(line), _) => match kept {
                Some(kept) => ours(kept.to_string()),
                None => valued(underline_name(line)),
            },
        })
    }
}

/// `old`, a w:rFonts or nothing, that names the font `now` for the letters
/// that `way` says, or none for them. Nothing if it then says nothing.
fn font_element(
    old: &str,
    prefix: &str,
    way: Way,
    (now, fonts): (&State, &[String]),
) -> Option<String> {
    let Value::Font(font) = now.value else {
        return None;
    };
    let font = fonts.get(usize::from(font))?;
    let other = |k: usize| {
        let kept = now.kept[k].as_deref().and_then(|kept| kept.split_once('|'));
        esc(kept.map_or(font, |(own, _)| own))
    };
    let named = [("ascii", esc(font)), ("hAnsi", other(0)), ("cs", other(1))];
    if named.iter().any(|(_, name)| name.is_empty()) {
        return None;
    }
    let mut said: Vec<(String, String)> = Vec::new();
    let mut left: Vec<_> = named
        .into_iter()
        .filter(|(name, _)| way[usize::from(*name == "cs")] == Write::Say)
        .collect();
    for (key, value) in attributes(old)? {
        let local = key.strip_prefix(prefix).unwrap_or(&key);
        if let Some(at) = left.iter().position(|(name, _)| *name == local) {
            said.push((key, left.remove(at).1));
            continue;
        }
        let goes = |names: &[&str], way: Write| way != Write::Keep && names.contains(&local);
        if !goes(&LATIN, way[0]) && !goes(&SCRIPTS, way[1]) {
            said.push((key, value));
        }
    }
    let left = left.into_iter();
    said.extend(left.map(|(name, font)| (format!("{prefix}{name}"), font)));
    if said.is_empty() {
        return Some(String::new());
    }
    let said = said
        .iter()
        .map(|(key, value)| format!(r#" {key}="{value}""#));
    Some(format!("<{prefix}rFonts{}/>", said.collect::<String>()))
}

/// What the text of a run, or part of it, now has where that changed.
type Change = [Option<State>; COUNT];

/// What to do with the elements of one of them.
type Way = [Write; 2];

/// What to do with an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Write {
    Keep,
    Drop,
    /// Say what the text has now.
    Say,
}

/// Text of one run that changed in the same way, or did not. Or a place for
/// new text, which has none.
#[derive(Clone)]
struct Part {
    /// Where it begins in the text of the paragraph.
    start: usize,
    is_empty: bool,
    change: Change,
    /// What to write for each change, the best first.
    ways: [Vec<Way>; COUNT],
    /// Or all of its properties, for new text in another character style.
    whole: Option<String>,
}

/// A run some of whose text changed, or that new text is in.
struct Run<'a> {
    run: &'a RunSpan,
    /// What is in it, each with where it begins in the paragraph. None for a
    /// run in a field or the like, which is not divided.
    pieces: Vec<(usize, &'a TextSpan)>,
    props: Props<'a>,
    parts: Vec<Part>,
}

/// The mark of a paragraph, if that changed.
struct Mark<'a> {
    props: Props<'a>,
    part: Part,
}

/// What changed in old paragraph `i`.
struct Changed<'a> {
    i: usize,
    span: &'a ParagraphSpan,
    runs: Vec<Run<'a>>,
    mark: Option<Mark<'a>>,
}

/// A letter of an old paragraph: where it is, and its look there.
#[derive(Clone, Copy)]
struct Home {
    para: usize,
    at: usize,
    was: CharProps,
}

/// New text of one look that cannot go in a run beside it.
struct Typed {
    /// A letter that stayed, in the run to divide for it.
    beside: usize,
    /// It comes after that.
    after: bool,
    /// How it differs from the look that letter had.
    change: Change,
    /// Or all of its properties, if it is in another character style.
    whole: Option<String>,
}

/// A main part with places for new text.
pub(super) struct Toggled {
    pub xml: String,
    /// Where the text of each will be in that, in order.
    pub places: Vec<usize>,
}

/// Stands for such a place. XML cannot have it.
const HERE: &str = "\0";

impl Toggled {
    /// `xml`, with `HERE` in each place.
    fn of(xml: &str) -> Toggled {
        let places = xml.match_indices(HERE).enumerate();
        Toggled {
            places: places.map(|(k, (at, _))| at - k * HERE.len()).collect(),
            xml: xml.replace(HERE, ""),
        }
    }
}

/// The main part with text of the old paragraphs of `blocks` made bold, put
/// in another font or the like, or no longer so, as its letters are in the new
/// ones, and with empty runs for new text that is. `read` opens the document
/// with another main part, and fonts numbered as `around` has them. None if there is no such text, or some other text there
/// changed its look.
pub(super) fn toggled(
    map: &SourceMap,
    (old, new): (&[Paragraph], &[Paragraph]),
    blocks: &[Block],
    around: Around,
    read: impl Fn(&str) -> Option<Document>,
) -> Option<Toggled> {
    let mut all = Vec::new();
    for block in blocks {
        let now = Now::of(&new[block.new.clone()], &old[block.old.clone()], around);
        let typed = typed(map, (old, new), block, around);
        for i in block.old.clone() {
            let typed = typed.get(&i).map_or(&[][..], |typed| typed);
            let mut changed = in_paragraph(map, (i, &old[i]), &now, typed)?;
            changed.mark = Mark::changed(map, changed.span, &old[i], &now);
            if changed.mark.is_some() || !changed.runs.is_empty() {
                all.push(changed);
            }
        }
    }
    // Which way gives the look depends on the styles: the reader says. New
    // text has a letter to stand for it then.
    while !all.is_empty() {
        let xml = written(map, &all, "x")?;
        let back = read(&xml)?;
        let mut wrong = false;
        for changed in &mut all {
            wrong |= changed.goes_on(back.main.paras.get(changed.i)?);
        }
        if !wrong {
            return Some(Toggled::of(&written(map, &all, HERE)?));
        }
    }
    None
}

/// The main part with the text of the old paragraphs of `blocks` in the
/// character styles that its letters have now. None if that is so already.
pub(super) fn restyled(
    map: &SourceMap,
    (old, new): (&[Paragraph], &[Paragraph]),
    blocks: &[Block],
    around: Around,
) -> Option<String> {
    let mut all = Vec::new();
    for block in blocks {
        let mut now = Now::of(&new[block.new.clone()], &old[block.old.clone()], around);
        now.change = style_change;
        for i in block.old.clone() {
            let Some(mut changed) = in_paragraph(map, (i, &old[i]), &now, &[]) else {
                continue;
            };
            changed.mark = Mark::changed(map, changed.span, &old[i], &now);
            let changes = |run: &Run| run.parts.iter().any(|part| !part.is_as_it_was());
            changed.runs.retain(changes);
            if changed.mark.is_some() || !changed.runs.is_empty() {
                all.push(changed);
            }
        }
    }
    (!all.is_empty()).then(|| written(map, &all, "")).flatten()
}

/// The main part with `all` that changed, and `text` in the places for new
/// text.
fn written(map: &SourceMap, all: &[Changed], text: &str) -> Option<String> {
    let mut splices = Vec::new();
    for changed in all {
        if let Some(mark) = &changed.mark {
            splices.push(mark.splice(map, changed.span)?);
        }
        for run in &changed.runs {
            run.write(map, text, &mut splices)?;
        }
    }
    spliced_in(map, splices)
}

/// Each letter of `para` with its place, number and look.
pub(super) fn letters(para: &Paragraph) -> impl Iterator<Item = (usize, u64, CharProps)> {
    let bytes = para.identity.numbers().enumerate();
    let mut starts = bytes.filter(|(at, _)| para.text.is_char_boundary(*at));
    para.run_bounds().flat_map(move |(start, end, look)| {
        let count = para.text[start..end].chars().count();
        let here: Vec<_> = starts.by_ref().take(count).collect();
        here.into_iter().map(|(at, id)| (at, id, *look))
    })
}

/// The looks of letters in order, each once for all letters in a row that have
/// it. A letter is known by its place here: a block can be a whole book, and a
/// look for each of its letters would be gigabytes.
#[derive(Default)]
struct Looks(Vec<CharProps>);

impl Looks {
    fn add(&mut self, look: CharProps) -> u32 {
        if self.0.last() != Some(&look) {
            self.0.push(look);
        }
        self.0.len() as u32 - 1
    }

    fn get(&self, at: u32) -> CharProps {
        self.0[at as usize]
    }
}

/// The new paragraphs of a block.
struct Now<'a> {
    paras: &'a [Paragraph],
    around: Around<'a>,
    /// What to change.
    change: fn(&CharProps, &CharProps) -> Option<Change>,
    /// Each letter's look in `looks`, and its paragraph.
    letters: HashMap<u64, (u32, u32)>,
    looks: Looks,
    /// The paragraph of each mark.
    marks: HashMap<u64, usize>,
    /// The marks that were there before.
    old_marks: HashSet<u64>,
}

impl<'a> Now<'a> {
    fn of(paras: &'a [Paragraph], old: &[Paragraph], around: Around<'a>) -> Now<'a> {
        let (mut all, mut marks) = (HashMap::new(), HashMap::new());
        let mut looks = Looks::default();
        for (n, para) in paras.iter().enumerate() {
            all.extend(letters(para).map(|(_, id, look)| (id, (looks.add(look), n as u32))));
            marks.insert(para.identity.mark(), n);
        }
        Now {
            paras,
            around,
            change,
            letters: all,
            looks,
            marks,
            old_marks: old.iter().map(|para| para.identity.mark()).collect(),
        }
    }

    /// The look that the mark of old paragraph `para` has now. If that is
    /// gone, it is the look of the one its text goes on to, if that is new.
    fn mark_of(&self, para: &Paragraph) -> Option<&'a CharProps> {
        let own = self.marks.get(&para.identity.mark()).copied();
        let n = own.or_else(|| {
            let mut ids = para.identity.numbers();
            let (_, n) = ids.find_map(|id| self.letters.get(&id))?;
            let n = *n as usize;
            let is_new = !self.old_marks.contains(&self.paras[n].identity.mark());
            is_new.then_some(n)
        });
        Some(&self.paras[n?].mark_chp)
    }
}

/// How `is` differs from `was` in its character style, which is the first to
/// change: what else there is to do then depends on that.
fn style_change(was: &CharProps, is: &CharProps) -> Option<Change> {
    let now = |t: Toggle| {
        let is_it = t == Toggle::CharacterStyle && was.character_style != is.character_style;
        is_it.then(|| t.of(is))
    };
    Some(TOGGLES.map(now))
}

/// How `is` differs from `was`. None if in more than what can be toggled.
fn change(was: &CharProps, is: &CharProps) -> Option<Change> {
    let toggled = CharProps {
        font: is.font,
        size: is.size,
        color: is.color,
        highlight: is.highlight,
        bold: is.bold,
        italic: is.italic,
        strike: is.strike,
        underline: is.underline,
        all_caps: is.all_caps,
        small_caps: is.small_caps,
        hidden: is.hidden,
        spacing: is.spacing,
        position: is.position,
        script: is.script,
        direct_format: is.direct_format,
        word: is.word,
        ..*was
    };
    let now = |t: Toggle| Some(t.of(is)).filter(|now| *now != t.of(was));
    (toggled == *is).then(|| TOGGLES.map(now))
}

/// The new text of `block` that needs a run of its own, by the old paragraph
/// it goes in.
fn typed(
    map: &SourceMap,
    (old, new): (&[Paragraph], &[Paragraph]),
    block: &Block,
    around: Around,
) -> HashMap<usize, Vec<Typed>> {
    // Text beside a picture or the like is to look as that, but is not one.
    let as_text = |look: CharProps| CharProps { object: 0, ..look };
    let (mut homes, mut looks) = (HashMap::new(), Looks::default());
    for para in block.old.clone() {
        let here = letters(&old[para]);
        homes.extend(here.map(|(at, id, was)| (id, (para as u32, at as u32, looks.add(was)))));
    }
    let mut out: HashMap<usize, Vec<Typed>> = HashMap::new();
    for para in &new[block.new.clone()] {
        let letters: Vec<_> = letters(para).collect();
        let home = |k: usize| {
            let (para, at, was) = *homes.get(&letters.get(k)?.1)?;
            let was = as_text(looks.get(was));
            let (para, at) = (para as usize, at as usize);
            Some(Home { para, at, was })
        };
        let look = |k: usize| letters.get(k).map(|(.., look)| as_text(*look));
        let mut k = 0;
        while k < letters.len() {
            if home(k).is_some() {
                k += 1;
                continue;
            }
            let start = k;
            k += (k..letters.len())
                .take_while(|&k| home(k).is_none())
                .count();
            let mut looks: Vec<_> = letters[start..k].iter().map(|(.., look)| *look).collect();
            looks.dedup();
            let before = start.checked_sub(1);
            // The first and the last can go on in the runs beside them.
            let same = |k: Option<usize>, is: Option<&CharProps>| k.and_then(look) == is.copied();
            let mut looks = &looks[..];
            if same(Some(k), looks.last()) {
                looks = &looks[..looks.len() - 1];
            }
            if !looks.is_empty() && same(before, looks.first()) {
                looks = &looks[1..];
            }
            let near = [before.and_then(home), home(k)];
            // Not in place of what was there.
            let mut origins = para.identity.numbers().zip(para.identity.origins());
            let own = origins.find(|(id, _)| *id == letters[start].1);
            let is_put_in = own
                .and_then(|(_, origin)| origin)
                .is_some_and(|o| !o.near.replaced);
            let near = (near, is_put_in);
            if let Some((i, typed)) = beside(map, near, looks, (para.pap.style, around)) {
                out.entry(i).or_default().extend(typed);
            }
        }
    }
    out
}

/// The properties of new text that `is` in another character style than the
/// text beside it `was`, in a paragraph that gives it `base`. None if it is in the same,
/// or in more that is not for properties to say.
fn anew(was: &CharProps, is: &CharProps, base: &CharProps, around: Around) -> Option<String> {
    let besides = |look: &CharProps| (look.object, look.link, look.rev, look.comment, look.zotero);
    if was.character_style == is.character_style || besides(was) != besides(is) {
        return None;
    }
    let props = styled_rpr(around.doc, is, base, around.styles)?;
    Some(format!("<w:rPr>{props}</w:rPr>"))
}

/// What Quill writes in the `w:rPr` of text with `look` in a paragraph of
/// a style that gives it `base`, with the character style as the file calls
/// it.
pub(super) fn styled_rpr(
    doc: &Document,
    look: &CharProps,
    base: &CharProps,
    names: &HashMap<u16, String>,
) -> Option<String> {
    let props = rpr(doc, look, base);
    if look.character_style == 0 {
        return Some(props);
    }
    let own = format!(r#""Quill_Character_{}""#, look.character_style);
    let name = escape_attr(names.get(&look.character_style)?);
    Some(props.replacen(&own, &format!(r#""{name}""#), 1))
}

/// Where new text of `looks` goes: by the letter before it or the one after
/// it, `near`, and whether it was typed between the two.
fn beside(
    map: &SourceMap,
    (near, is_put_in): ([Option<Home>; 2], bool),
    looks: &[CharProps],
    (style, around): (StyleId, Around),
) -> Option<(usize, Vec<Typed>)> {
    let piece_of = |home: Home| {
        let span = map.paragraphs().get(home.para)?.as_ref().ok()?;
        let mut end = 0;
        span.pieces.iter().find(|piece| {
            end += piece.decoded(map.xml()).map_or(0, |text| text.len());
            home.at < end
        })
    };
    let is_in_run = |home| {
        Some(!matches!(
            piece_of(home)?.holds,
            Holds::Stretch | Holds::Cut
        ))
    };
    let by = |home: Option<Home>, after: bool| {
        let home = home?;
        let under = map.under(home.para);
        let base = map.unders().base(around.doc, style, under).1;
        let typed = looks.iter().map(|look| {
            let whole = anew(&home.was, look, &base, around);
            let change = match whole {
                Some(_) => TOGGLES.map(|_| None),
                None => change(&home.was, look)?,
            };
            Some(Typed {
                beside: home.at,
                after,
                change,
                whole,
            })
        });
        // Text beside a field has a run of its own (`weave`).
        is_in_run(home)?.then_some(())?;
        Some((home.para, typed.collect::<Option<Vec<_>>>()?))
    };
    let [from, to] = near.map(|home| Some(piece_of(home?)?.within));
    if looks.is_empty() {
        return None;
    }
    // Text at the end of a bookmark or link is not part of it, if there is
    // text outside to go by.
    // Typed at the start of a bookmark it is.
    let leaves = from
        .zip(to)
        .is_some_and(|(from, to)| to.depth < from.depth || is_put_in && from.enters(to));
    let (before, after) = (|| by(near[0], true), || by(near[1], false));
    if leaves {
        return after().or_else(before);
    }
    before().or_else(after)
}

/// What changed in the text of old paragraph `i`, which `typed` goes in.
/// None if some of it did in another way.
fn in_paragraph<'a>(
    map: &'a SourceMap,
    (i, para): (usize, &Paragraph),
    now: &Now<'a>,
    typed: &[Typed],
) -> Option<Changed<'a>> {
    let span = map.paragraphs().get(i)?.as_ref().ok()?;
    let mut runs = Vec::new();
    let mut letters = letters(para).peekable();
    let mut end = 0;
    // Each stretch is on its own.
    let same_run = |a: &TextSpan, b: &TextSpan| a.run.tag == b.run.tag;
    for run in span.pieces.chunk_by(same_run) {
        let mut pieces = Vec::new();
        let start = end;
        for piece in run {
            pieces.push((end, piece));
            end += piece.decoded(map.xml())?.len();
        }
        let mut stayed = Vec::new();
        while let Some((at, id, was)) = letters.next_if(|(at, ..)| *at < end) {
            let is = now.letters.get(&id).map(|(is, _)| now.looks.get(*is));
            stayed.extend(is.map(|is| (at, was, is)));
        }
        let typed = typed.iter().filter(|t| (start..end).contains(&t.beside));
        let typed: Vec<&Typed> = typed.collect();
        let is_same = stayed.iter().all(|(_, was, is)| was == is);
        if is_same && typed.is_empty() {
            continue;
        }
        let piece = run.first()?;
        if piece.holds == Holds::Stretch {
            // All of its runs change alike, or none.
            for run in &piece.runs {
                let props = props_of(map, run, now.around)?;
                let parts = parts(start, &stayed, &props, now.change)?;
                if parts.len() != 1 || !typed.is_empty() {
                    return None;
                }
                runs.push(Run {
                    run,
                    pieces: Vec::new(),
                    props,
                    parts,
                });
            }
            continue;
        }
        if let Some((at, _)) = pieces.iter().find(|(_, piece)| piece.holds == Holds::Cut) {
            // It goes on in other runs.
            let is_last = pieces.last().is_some_and(|(last, _)| last == at);
            let until = pieces
                .iter()
                .map(|(start, _)| *start)
                .find(|start| start > at);
            let its = *at..until.unwrap_or(end);
            let mut its = stayed.iter().filter(|(at, ..)| its.contains(at));
            if its.any(|(_, was, is)| was != is) || is_last && !typed.is_empty() {
                return None;
            }
        }
        let props = props_of(map, &piece.run, now.around)?;
        let mut parts = parts(start, &stayed, &props, now.change)?;
        for typed in typed {
            make_place(&mut parts, end, &stayed, typed, &props);
        }
        runs.push(Run {
            run: &piece.run,
            pieces,
            props,
            parts,
        });
    }
    Some(Changed {
        i,
        span,
        runs,
        mark: None,
    })
}

/// The properties of `run`.
fn props_of<'a>(map: &'a SourceMap, run: &RunSpan, around: Around<'a>) -> Option<Props<'a>> {
    let tag = name(map.xml().get(run.tag.clone())?);
    let given = run.props.clone().map(|props| map.xml().get(props));
    let given = given.flatten().unwrap_or("");
    Props::read(tag.strip_suffix('r')?, given, around)
}

/// The parts of a run that begins at `start` in its paragraph and has the
/// letters `stayed`, each with its look before and now. Letters that are
/// gone go with those before them.
fn parts(
    start: usize,
    stayed: &[(usize, CharProps, CharProps)],
    props: &Props,
    change: fn(&CharProps, &CharProps) -> Option<Change>,
) -> Option<Vec<Part>> {
    let mut parts: Vec<Part> = Vec::new();
    // Most letters are as the one before them.
    let mut last = None;
    for (at, was, is) in stayed {
        if last.replace((was, is)) == Some((was, is)) {
            continue;
        }
        let change = change(was, is)?;
        if parts.last().is_none_or(|part| part.change != change) {
            let start = if parts.is_empty() { start } else { *at };
            parts.push(Part::new(start, false, change, props));
        }
    }
    Some(parts)
}

/// Add a part for `typed` to the `parts` of a run that ends at `end`. It is
/// after the letters that are gone, so that no empty run is left there.
fn make_place(
    parts: &mut Vec<Part>,
    end: usize,
    stayed: &[(usize, CharProps, CharProps)],
    typed: &Typed,
    props: &Props,
) {
    let mut places = stayed.iter().map(|(at, ..)| *at);
    let first = places.clone().next() == Some(typed.beside);
    let run = parts.first().map_or(0, |part| part.start);
    let at = match typed.after {
        true => places.find(|at| *at > typed.beside).unwrap_or(end),
        false if first => run,
        false => typed.beside,
    };
    let next = parts.iter().position(|p| !p.is_empty && p.start >= at);
    let k = next.unwrap_or(parts.len());
    let until = parts.get(k).map_or(end, |part| part.start);
    if let Some(divided) = parts[..k].iter().rfind(|part| !part.is_empty)
        && at < until
    {
        let rest = Part {
            start: at,
            ..divided.clone()
        };
        parts.insert(k, rest);
    }
    let mut part = Part::new(at, true, typed.change.clone(), props);
    part.whole.clone_from(&typed.whole);
    parts.insert(k, part);
}

impl Changed<'_> {
    /// Whether some text of it, as `is` has it, is not as it should be.
    fn goes_on(&mut self, is: &Paragraph) -> bool {
        let mut wrong = false;
        // The letters that stand for new text so far.
        let mut added = 0;
        for part in self.runs.iter_mut().flat_map(|run| &mut run.parts) {
            wrong |= part.goes_on(is.chp_of_char(part.start + added));
            added += usize::from(part.is_empty);
        }
        let mark = self.mark.as_mut();
        mark.is_some_and(|mark| mark.part.goes_on(is.mark_chp)) || wrong
    }
}

impl<'a> Mark<'a> {
    /// The mark of `old`, if it is another now and that is a change to write.
    fn changed(
        map: &'a SourceMap,
        span: &ParagraphSpan,
        old: &Paragraph,
        now: &Now<'a>,
    ) -> Option<Mark<'a>> {
        let change = (now.change)(&old.mark_chp, now.mark_of(old)?)?;
        if change.iter().all(Option::is_none) {
            return None;
        }
        let tag = name(map.xml().get(span.open.clone())?);
        let given = span.mark_props.clone().map(|props| map.xml().get(props));
        let props = Props::read(
            tag.strip_suffix('p')?,
            given.flatten().unwrap_or(""),
            now.around,
        )?;
        let part = Part::new(0, false, change, &props);
        Some(Mark { props, part })
    }

    /// What gives the mark its properties, in the paragraph `span`.
    fn splice(&self, map: &SourceMap, span: &ParagraphSpan) -> Option<Splice> {
        let p = self.props.elements.prefix;
        let mark = self.part.props(&self.props)?;
        if let Some(place) = &span.mark_props {
            return Some((place.clone(), mark));
        }
        let whole = format!("<{p}pPr>{mark}</{p}pPr>");
        if let Some(place) = &span.props {
            let props = map.xml().get(place.clone())?;
            return Some(match mark_place(props, p) {
                Some(at) => (place.start + at..place.start + at, mark),
                None if props.ends_with("/>") => {
                    let end = place.end - "/>".len()..place.end;
                    (end, format!(">{mark}</{}>", name(props)))
                }
                None => return None,
            });
        }
        let open = &span.open;
        Some(match span.is_one_tag(map.xml()) {
            true => (open.end - "/>".len()..open.end, format!(">{whole}</{p}p>")),
            false => (open.end..open.end, whole),
        })
    }
}

impl Part {
    fn new(start: usize, is_empty: bool, change: Change, props: &Props) -> Part {
        let ways = std::array::from_fn(|k| match &change[k] {
            Some(now) => props.ways(TOGGLES[k], now),
            None => vec![[Write::Keep; 2]],
        });
        Part {
            start,
            is_empty,
            change,
            ways,
            whole: None,
        }
    }

    /// Whether `is`, the look its text has as written, is not the one it
    /// should have. Then the next way is up.
    fn goes_on(&mut self, is: CharProps) -> bool {
        let mut wrong = false;
        for ((toggle, now), ways) in TOGGLES.iter().zip(&self.change).zip(&mut self.ways) {
            if now.as_ref().is_some_and(|now| *now != toggle.of(&is)) {
                ways.remove(0);
                wrong = true;
            }
        }
        wrong
    }

    fn is_as_it_was(&self) -> bool {
        self.whole.is_none() && self.change.iter().all(Option::is_none)
    }

    /// The properties it gets, by the first of the ways left.
    fn props(&self, props: &Props) -> Option<String> {
        if let Some(whole) = &self.whole {
            let prefix = props.elements.prefix;
            // Attributes are in no namespace without one.
            let has_values = prefix.is_empty() && whole.contains('=');
            return (!has_values).then(|| whole.replace("w:", prefix));
        }
        if self.is_as_it_was() {
            return Some(props.elements.given.to_string());
        }
        let mut ways = [[Write::Keep; 2]; COUNT];
        for (way, left) in ways.iter_mut().zip(&self.ways) {
            *way = *left.first()?;
        }
        props.with(ways, &self.change)
    }
}

impl Run<'_> {
    /// The splices that give each part its properties, with `new` in those
    /// for new text.
    fn write(&self, map: &SourceMap, new: &str, out: &mut Vec<Splice>) -> Option<()> {
        let run = self.run;
        let tag = map.xml().get(run.tag.clone())?;
        let (p, close) = (self.props.elements.prefix, format!("</{}>", name(tag)));
        // The run up to its text, and the element for text.
        let open = |part: &Part| Some(format!("{tag}{}", part.props(&self.props)?));
        let text = format!("<{p}t>{new}</{p}t>");
        // The runs for new text, up to the next part.
        let mut added = String::new();
        let mut cut = Cut::default();
        let mut is_first = true;
        for (k, part) in self.parts.iter().enumerate() {
            if part.is_empty {
                added.push_str(&format!("{}{text}{close}", open(part)?));
                continue;
            }
            let added = std::mem::take(&mut added);
            if is_first {
                is_first = false;
                if !added.is_empty() {
                    out.push((run.tag.start..run.tag.start, added));
                }
                if part.change.iter().any(Option::is_some) {
                    let place = run.tag.end..run.tag.end;
                    let place = run.props.clone().unwrap_or(place);
                    out.push((place, part.props(&self.props)?));
                }
                continue;
            }
            let next = format!("{close}{added}{}", open(part)?);
            let holds = |(start, _): &(usize, &TextSpan)| *start <= part.start;
            // Empty ones begin where the next does, and stay before it.
            let piece = *self.pieces.iter().rfind(|piece| holds(piece))?;
            let end = self.parts[k + 1..].iter().find(|part| !part.is_empty);
            let part = part.start..end.map_or(usize::MAX, |end| end.start);
            cut.make(map, piece, part, &next, out)?;
        }
        if !added.is_empty() {
            // The last of them ends as the run did.
            let (_, last) = self.pieces.last()?;
            let ended = added.strip_suffix(&close)?;
            if !last.is_text() {
                out.push((last.text.end..last.text.end, format!("{close}{ended}")));
            } else {
                let end = format!("</{}>", name(map.xml().get(last.text_tag.clone())?));
                let ended = ended.strip_suffix(&format!("</{p}t>"))?;
                let at = last.text.end..last.text.end;
                out.push((at, format!("{end}{close}{ended}")));
            }
        }
        Some(())
    }
}

/// The last place where a piece was divided: the piece by where it begins,
/// and how far in that.
#[derive(Default)]
struct Cut {
    piece: usize,
    at: usize,
}

impl Cut {
    /// Divide a run in or before a piece, which begins at `start` in the
    /// paragraph, where the text `part` begins. `next` ends the run and
    /// starts another.
    fn make(
        &mut self,
        map: &SourceMap,
        (start, piece): (usize, &TextSpan),
        part: Range<usize>,
        next: &str,
        out: &mut Vec<Splice>,
    ) -> Option<()> {
        if start == part.start {
            let at = piece.text_tag.start;
            out.push((at..at, next.to_string()));
            return Some(());
        }
        if !piece.is_text() {
            return None;
        }
        let text = piece.decoded(map.xml())?;
        let at = part.start - start;
        let is_whole = self.piece != start || self.at == 0;
        let after = text.get(at..(part.end - start).min(text.len()))?;
        let spaced = |text: &str| text.starts_with(' ') || text.ends_with(' ');
        let preserve = preserve_space(map.xml(), &piece.text_tag)?;
        if is_whole && !piece.preserves_space && spaced(text.get(..at)?) {
            out.push(preserve.clone());
        }
        let old = map.xml().get(piece.text_tag.clone())?;
        let open = if !piece.preserves_space && spaced(after) {
            let (place, value) = preserve;
            let at = |place: usize| place - piece.text_tag.start;
            format!(
                "{}{value}{}",
                &old[..at(place.start)],
                &old[at(place.end)..]
            )
        } else {
            old.to_string()
        };
        let place = map.place_of(piece, at)?;
        out.push((place..place, format!("</{}>{next}{open}", name(old))));
        *self = Cut { piece: start, at };
        Some(())
    }
}

/// The properties of a run, or of the mark of a paragraph.
struct Props<'a> {
    elements: Elements<'a>,
    around: Around<'a>,
}

impl<'a> Props<'a> {
    /// The properties `given`, with names that begin with `prefix`, in a
    /// document with `around`.
    fn read(prefix: &'a str, given: &'a str, around: Around<'a>) -> Option<Props<'a>> {
        // The fill of letters is in a namespace of its own.
        let elements = Elements::read((prefix, given), Place::Run, Some((":textFill", FILL)))?;
        Some(Props { elements, around })
    }

    /// The ways to give text what it has `now` of `toggle`, the best first.
    /// Each element can go, if it is there and the style may do, or say it.
    /// The one for other scripts follows the other, or stays as it was. One
    /// that another program put more on does not go.
    fn ways(&self, toggle: Toggle, now: &State) -> Vec<Way> {
        let is_there = |which: usize| {
            let name = toggle.names().get(which);
            name.is_some_and(|name| self.elements.found(name).next().is_some())
        };
        // A w:rFonts can name fonts for either.
        let there = match toggle {
            Toggle::Font => [is_there(0); 2],
            _ => [is_there(0), is_there(1)],
        };
        let has_more = |which: usize| {
            let name = toggle.names().get(which);
            let mut found = name.into_iter().flat_map(|name| self.elements.found(name));
            // A w:rFonts keeps what is on it.
            toggle != Toggle::Font && found.any(|at| self.elements.added(at).as_deref() != Some(""))
        };
        let has_more = [has_more(0), has_more(1)];
        // These two are shown by either of their elements.
        let by_either = matches!(toggle, Toggle::Strike | Toggle::Highlight);
        let mut ways: Vec<Way> = Vec::new();
        for way in toggle.ways(now) {
            let mut way = *way;
            for ((way, there), has_more) in way.iter_mut().zip(there).zip(has_more) {
                // Leaving out what is not there is keeping that.
                if *way == Write::Drop && !there {
                    *way = Write::Keep;
                } else if *way == Write::Drop && has_more {
                    *way = Write::Say;
                }
            }
            let changes = way[0] != Write::Keep || by_either && way[1] != Write::Keep;
            if changes && !ways.contains(&way) {
                ways.push(way);
            }
        }
        // Without a color, the fill of a style would show. Quill may not have
        // kept that, so the reader cannot say.
        if toggle == Toggle::Color && self.around.has_fills {
            ways.sort_by_key(|way| way[0] != Write::Say);
        }
        ways
    }

    /// The properties with each toggle that is in `change` as it says,
    /// written in its way.
    fn with(&self, ways: [Way; COUNT], change: &Change) -> Option<String> {
        let mut edits = Vec::new();
        for ((toggle, way), now) in TOGGLES.iter().zip(ways).zip(change) {
            let Some(now) = now else {
                continue;
            };
            for (which, own) in toggle.names().iter().enumerate() {
                let said = match way[which] {
                    _ if *toggle == Toggle::Font => {
                        let old = self.elements.first(own);
                        let prefix = self.elements.prefix;
                        font_element(old, prefix, way, (now, &self.around.doc.fonts))?
                    }
                    Write::Keep => continue,
                    Write::Drop => String::new(),
                    Write::Say => {
                        let said = match now.value {
                            Value::CharacterStyle(id) => {
                                let (p, name) =
                                    (self.elements.prefix, self.around.styles.get(&id)?);
                                format!(r#"<{p}rStyle {p}val="{}"/>"#, escape_attr(name))
                            }
                            _ => toggle.element(which, now, self.elements.prefix)?,
                        };
                        self.elements.keeping(own, said)?
                    }
                };
                edits.extend(self.elements.put(rank(Place::Run, own), own, said)?);
            }
        }
        let is_recolored = change[COLOR].is_some();
        if is_recolored {
            let fills = self.elements.found(FILL);
            edits.extend(fills.map(|at| (rank(Place::Run, FILL), (at, String::new()))));
        }
        let with = self.elements.with(edits)?;
        // One in a place where Word may still find it.
        if is_recolored && with.contains(":textFill") {
            return None;
        }
        Some(with)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each way to write the toggles of `run` that `on` has a word on.
    fn written(run: &str, on: [Option<bool>; 2]) -> Option<Vec<String>> {
        let given = run.find("<w:rPr").map_or("", |start| &run[start..]);
        let around = Around {
            doc: &Document::default(),
            styles: &HashMap::new(),
            has_fills: false,
        };
        let props = Props::read("w:", given, around)?;
        let state = |on: Option<bool>| {
            on.map(|on| State {
                value: Value::On(on),
                by_hand: false,
                kept: [None, None],
            })
        };
        let change = TOGGLES.map(|toggle| match toggle {
            Toggle::Bold => state(on[0]),
            Toggle::Italic => state(on[1]),
            _ => None,
        });
        let part = Part::new(0, false, change.clone(), &props);
        let (bold, italic) = (&part.ways[1], &part.ways[2]);
        let all = bold.iter().flat_map(|b| {
            let with = |i: &Way| {
                let mut ways = [[Write::Keep; 2]; COUNT];
                (ways[1], ways[2]) = (*b, *i);
                props.with(ways, &change)
            };
            italic.iter().map(with)
        });
        all.collect()
    }

    #[test]
    fn only_the_elements_for_the_toggle_change() {
        let styled = r#"<w:r w:rsidR="00A1"><w:rPr><w:rStyle w:val="b"/><w:rFonts w:ascii="b"></w:rFonts>|<w:color w:val="1"/><w14:x><w:b/></w14:x></w:rPr>"#;
        let with = |elements: &str| {
            let run = styled.replace('|', elements);
            run[run.find("<w:rPr>").unwrap()..].to_string()
        };
        let (yes, no) = (Some(true), Some(false));
        for (run, on, first, last) in [
            (
                "<w:r>",
                [yes, None],
                "<w:rPr><w:b/><w:bCs/></w:rPr>",
                "<w:rPr><w:b/></w:rPr>",
            ),
            (
                "<w:r><w:rPr/>",
                [None, yes],
                "<w:rPr><w:i/><w:iCs/></w:rPr>",
                "<w:rPr><w:i/></w:rPr>",
            ),
            (
                &styled.replace('|', ""),
                [yes, yes],
                &with("<w:b/><w:bCs/><w:i/><w:iCs/>"),
                &with("<w:b/><w:i/>"),
            ),
            (
                &styled.replace('|', "<w:i/>"),
                [yes, None],
                &with("<w:b/><w:bCs/><w:i/>"),
                &with("<w:b/><w:i/>"),
            ),
            (
                &styled.replace('|', "<w:b/>"),
                [None, yes],
                &with("<w:b/><w:i/><w:iCs/>"),
                &with("<w:b/><w:i/>"),
            ),
            (
                "<w:r><w:rPr><w:b></w:b><w:bCs/></w:rPr>",
                [no, None],
                "",
                r#"<w:rPr><w:b w:val="0"/></w:rPr>"#,
            ),
            (
                "<w:r><w:rPr><w:b/><w:i/><w:iCs/></w:rPr>",
                [None, no],
                "<w:rPr><w:b/></w:rPr>",
                r#"<w:rPr><w:b/><w:i w:val="0"/></w:rPr>"#,
            ),
        ] {
            let written = written(run, on).unwrap();
            let ends = (written.first().unwrap(), written.last().unwrap());
            assert_eq!(ends, (&first.to_string(), &last.to_string()), "{run}");
        }
        let twice = "<w:r><w:rPr><w:i/><w:i/></w:rPr>";
        let once = r#"<w:rPr><w:i w:val="0"/></w:rPr>"#;
        let ways = written(twice, [None, no]).unwrap();
        let last = ways.last().unwrap();
        assert_eq!((&*ways[0], &**last), ("", once));
        // And they stay as they are when something else changes.
        let ways = written(twice, [yes, None]).unwrap();
        assert_eq!(ways[0], "<w:rPr><w:b/><w:bCs/><w:i/><w:i/></w:rPr>");
    }
}
