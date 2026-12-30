//! Lists as WordprocessingML defines them (ECMA-376 Part 1, 17.9
//! Numbering), so that Word's lists are Quill's lists.
//!
//! A list definition (Word's `w:abstractNum`) says how each of its nine
//! levels looks: the number's format, its text (`%1.` or `%1.%2)`), where
//! it starts and restarts, its indents and what follows it. A list
//! (`w:num`) uses one definition and can restart levels of it. A paragraph
//! is in a list when its `ParaProps::list` names the list and the level
//! (`w:numPr`).
//!
//! The numbers are not text. `labels` works them out in document order,
//! as Word counts, and layout draws them before the paragraph's text.

use crate::character_styles::CharacterFormat;
use crate::para::{Mark, Paragraph};
use crate::props::{CharProps, StyleId, Twips};
use std::collections::{HashMap, HashSet};

/// Word's lists have nine levels, 0 to 8 ([MS-OI29500], the note on
/// 17.9.6: Word will not open a file with any other).
pub const LEVELS: usize = 9;

/// The longest level text Quill keeps. Word allows 31 characters once the
/// numbers are filled in ([MS-OI29500], the note on 17.9.11); a file's
/// text is kept as it came, up to this.
pub const MAX_LEVEL_TEXT: usize = 255;

/// Where a paragraph is in a list: which list, numbered from one, and
/// which level (`w:numPr`'s `w:numId` and `w:ilvl`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ListRef {
    pub list: u32,
    pub level: u8,
}

/// How a level's number sits against its position (`w:lvlJc`). Word has
/// only these three ([MS-OI29500], the note on 17.9.7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LevelAlign {
    #[default]
    Start,
    Center,
    End,
}

/// What comes between the number and the text (`w:suff`, 17.18.46).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LevelSuffix {
    #[default]
    Tab,
    Space,
    Nothing,
}

/// How a list is meant to be used (`w:multiLevelType`, 17.9.12). Only
/// what Word's menus offer depends on it, never the numbering.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ListKind {
    SingleLevel,
    #[default]
    HybridMultilevel,
    Multilevel,
}

/// One level of a list definition (`w:lvl`, 17.9.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListLevel {
    /// The first number (`w:start`); 0 when the file gives none, as the
    /// standard says (17.9.25).
    pub start: i32,
    /// The number format, as Word names it (`w:numFmt`, 17.18.59):
    /// "decimal", "lowerLetter", "bullet", "none" and so on.
    pub format: String,
    /// A custom format's pattern (`w:numFmt w:format`).
    pub custom: Option<String>,
    /// The number's text (`w:lvlText`): `%1` to `%9` stand for the numbers
    /// of levels one to nine; for a bullet, the bullet itself.
    pub text: String,
    /// When the level starts again (`w:lvlRestart`): after any level above
    /// it is used when None, never with 0, and with n after level n or
    /// any above it is used.
    pub restart: Option<u8>,
    /// Every level's number shown in Arabic numerals (`w:isLgl`).
    pub legal: bool,
    pub align: LevelAlign,
    pub suffix: LevelSuffix,
    /// The paragraph's left indent and how far its first line hangs out
    /// to the left of it, where the number goes (`w:pPr/w:ind`).
    pub left: Twips,
    pub hanging: Twips,
    /// The level's own tab after the number (`w:tab w:val="num"`).
    pub tab: Option<Twips>,
    /// The paragraph style that puts paragraphs at this level
    /// (`w:pStyle`), as heading styles do in an outline list.
    pub style: Option<StyleId>,
    /// The number's own format, over the paragraph mark's (`w:rPr`).
    pub chp: CharacterFormat,
}

impl ListLevel {
    /// Level `level` of Word's standard numbered list: 1. a. i. and again,
    /// each half an inch further in.
    pub fn numbered(level: usize) -> ListLevel {
        let (format, align, hanging) = match level % 3 {
            0 => ("decimal", LevelAlign::Start, 360),
            1 => ("lowerLetter", LevelAlign::Start, 360),
            _ => ("lowerRoman", LevelAlign::End, 180),
        };
        ListLevel {
            start: 1,
            format: format.into(),
            custom: None,
            text: format!("%{}.", level + 1),
            restart: None,
            legal: false,
            align,
            suffix: LevelSuffix::Tab,
            left: 720 * (level as Twips + 1),
            hanging,
            tab: None,
            style: None,
            chp: CharacterFormat::default(),
        }
    }

    /// Level `level` of a bulleted list: a bullet, a white bullet and a
    /// square, and again, half an inch further in each level.
    pub fn bulleted(level: usize) -> ListLevel {
        ListLevel {
            format: "bullet".into(),
            text: ["\u{2022}", "\u{25E6}", "\u{25AA}"][level % 3].into(),
            align: LevelAlign::Start,
            hanging: 360,
            ..ListLevel::numbered(level)
        }
    }

    /// Whether the level shows a bullet rather than a number.
    pub fn is_bullet(&self) -> bool {
        self.format == "bullet"
    }
}

/// A list definition (`w:abstractNum`, 17.9.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListDefinition {
    /// Its name (`w:name`), if any.
    pub name: String,
    pub kind: ListKind,
    /// The nine levels.
    pub levels: Vec<ListLevel>,
    /// Word's identifier for the definition (`w:nsid`), kept so a file's
    /// lists save back as they came.
    pub nsid: u32,
    /// Word's template code (`w:tmpl`), likewise.
    pub template: u32,
    /// The numbering style this definition defines (`w:styleLink`), or
    /// takes its levels from (`w:numStyleLink`), by name.
    pub style_link: Option<String>,
    pub num_style_link: Option<String>,
}

impl ListDefinition {
    /// Word's standard numbered (or bulleted) list.
    pub fn standard(bullets: bool) -> ListDefinition {
        ListDefinition {
            name: String::new(),
            kind: ListKind::HybridMultilevel,
            levels: (0..LEVELS)
                .map(|l| {
                    if bullets {
                        ListLevel::bulleted(l)
                    } else {
                        ListLevel::numbered(l)
                    }
                })
                .collect(),
            nsid: 0,
            template: 0,
            style_link: None,
            num_style_link: None,
        }
    }
}

/// A list's change to one level of its definition (`w:lvlOverride`,
/// 17.9.8): a new start (`w:startOverride`), or a whole new level.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LevelOverride {
    pub level: u8,
    pub start: Option<i32>,
    pub definition: Option<ListLevel>,
}

/// A list (`w:num`, 17.9.15): a definition, and the levels it restarts or
/// replaces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListInstance {
    /// Index into `Numbering::definitions`.
    pub definition: u32,
    pub overrides: Vec<LevelOverride>,
}

/// The document's lists (Word's numbering part).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Numbering {
    pub definitions: Vec<ListDefinition>,
    pub lists: Vec<ListInstance>,
}

impl Numbering {
    /// The list `id` names, and its definition.
    pub fn list(&self, id: u32) -> Option<(&ListInstance, &ListDefinition)> {
        let list = self.lists.get((id as usize).checked_sub(1)?)?;
        Some((list, self.definitions.get(list.definition as usize)?))
    }

    /// The levels list `id` numbers with: its definition's, with the
    /// list's own overrides applied.
    pub fn levels(&self, id: u32) -> Option<Vec<ListLevel>> {
        let (list, def) = self.list(id)?;
        let mut levels = def.levels.clone();
        while levels.len() < LEVELS {
            levels.push(ListLevel::numbered(levels.len()));
        }
        for o in &list.overrides {
            let Some(level) = levels.get_mut(o.level as usize) else {
                continue;
            };
            if let Some(new) = &o.definition {
                // Word takes neither the start nor the restart from a
                // replacing level ([MS-OI29500], 17.9.10 and 17.9.25).
                *level = ListLevel {
                    start: level.start,
                    restart: level.restart,
                    ..new.clone()
                };
            }
            if let Some(start) = o.start {
                level.start = start;
            }
        }
        Some(levels)
    }

    /// The override or definition that owns this level's paragraph-style link.
    pub(crate) fn level_for_style(&mut self, reference: ListRef) -> Option<&mut ListLevel> {
        let list = self
            .lists
            .get_mut(reference.list.checked_sub(1)? as usize)?;
        if let Some(level) = list
            .overrides
            .iter_mut()
            .find(|override_| override_.level == reference.level && override_.definition.is_some())
        {
            return level.definition.as_mut();
        }
        self.definitions
            .get_mut(list.definition as usize)?
            .levels
            .get_mut(reference.level as usize)
    }

    /// Whether one more definition and one more list fit in the limits
    /// every reader keeps to (`limits::MAX_LIST_DEFINITIONS` and
    /// `limits::MAX_LISTS`). Every way of adding them asks first, so a
    /// document that is saved can always be opened again.
    pub fn has_room(&self) -> bool {
        self.definitions.len() < crate::limits::MAX_LIST_DEFINITIONS
            && self.lists.len() < crate::limits::MAX_LISTS
    }

    /// A new list on a new copy of Word's standard numbered (or bulleted)
    /// definition. Returns its id, or None when the document has no room.
    pub fn add_standard(&mut self, bullets: bool) -> Option<u32> {
        self.add_with_definition(ListDefinition::standard(bullets))
    }

    /// A new list on a new definition `definition`. Returns its id, or
    /// None when the document has no room for either.
    pub fn add_with_definition(&mut self, definition: ListDefinition) -> Option<u32> {
        if !self.has_room() {
            return None;
        }
        self.definitions.push(definition);
        self.add_list(self.definitions.len() as u32 - 1)
    }

    /// A new list on definition `definition`, numbering on from any other
    /// list on it. Returns its id, or None when the document has no room.
    pub fn add_list(&mut self, definition: u32) -> Option<u32> {
        if self.lists.len() >= crate::limits::MAX_LISTS {
            return None;
        }
        self.lists.push(ListInstance {
            definition,
            overrides: Vec::new(),
        });
        Some(self.lists.len() as u32)
    }

    /// A new list on the definition list `id` uses, starting level
    /// `level` again at `start` (Restart Numbering, Set Numbering Value).
    /// Returns its id, or None when `id` is no list or there is no room.
    pub fn restart(&mut self, id: u32, level: u8, start: i32) -> Option<u32> {
        let definition = self.list(id)?.0.definition;
        let new = self.add_list(definition)?;
        self.lists[new as usize - 1].overrides.push(LevelOverride {
            level: level.min(LEVELS as u8 - 1),
            start: Some(start.max(0)),
            definition: None,
        });
        Some(new)
    }
}

/// A list paragraph's number or bullet, as layout draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct ListLabel {
    pub text: String,
    /// Its format: the paragraph mark's, with the level's own over it.
    pub chp: CharProps,
    pub align: LevelAlign,
    pub suffix: LevelSuffix,
    /// The level's own tab stop after the number, if it has one.
    pub tab: Option<Twips>,
    /// The item's number at its level (0 for a bullet).
    pub number: i32,
}

/// Each paragraph's number or bullet, counted as Word counts them
/// (17.9.10, 17.9.11 and Word's notes on them in [MS-OI29500]):
///
/// - each level counts its paragraphs in order, from its start;
/// - lists on the same definition count on from each other;
/// - a list that restarts a level does so where it is first used;
/// - a level starts again after a level above it is used (any above, or
///   above the one `restart` names, or never);
/// - a level above that has numbered nothing yet shows its start;
/// - legal numbering shows every level's number in Arabic numerals;
/// - text that names a level below its own shows nothing, as in Word;
/// - a paragraph whose mark is a tracked deletion (deleted, or moved away)
///   takes no number, as it goes when the change is accepted.
pub fn labels(numbering: &Numbering, paras: &[Paragraph]) -> Vec<Option<ListLabel>> {
    let mut counters: HashMap<(u32, usize), i32> = HashMap::new();
    let mut used: HashSet<u32> = HashSet::new();
    let mut levels_of: HashMap<u32, Option<Vec<ListLevel>>> = HashMap::new();
    paras
        .iter()
        .map(|p| {
            let r = p.pap.list?;
            if p.mark == Mark::RowEnd || crate::revision::is_deleted(p.mark_chp.rev) {
                return None;
            }
            let (list, _) = numbering.list(r.list)?;
            let key = list.definition;
            let levels = levels_of
                .entry(r.list)
                .or_insert_with(|| numbering.levels(r.list))
                .as_ref()?;
            let at = (r.level as usize).min(LEVELS - 1);
            if used.insert(r.list) {
                for o in list.overrides.iter().filter(|o| o.start.is_some()) {
                    for l in o.level as usize..LEVELS {
                        counters.remove(&(key, l));
                    }
                }
            }
            let lvl = &levels[at];
            let n = {
                let c = counters.entry((key, at)).or_insert(lvl.start - 1);
                *c = c.saturating_add(1);
                *c
            };
            for (deeper, l) in levels.iter().enumerate().skip(at + 1) {
                let restarts = match l.restart {
                    None => true,
                    Some(0) => false,
                    Some(after) => at < after as usize,
                };
                if restarts {
                    counters.remove(&(key, deeper));
                }
            }
            let text = if lvl.is_bullet() {
                bullet_text(&lvl.text)
            } else {
                level_text(lvl, levels, at, n, |k| {
                    *counters.entry((key, k)).or_insert(levels[k].start)
                })
            };
            if text.is_empty() {
                return None;
            }
            let mut chp = CharProps {
                object: 0,
                link: 0,
                rev: 0,
                comment: 0,
                zotero: 0,
                ..p.mark_chp
            };
            CharacterFormat::copy_fields(&mut chp, lvl.chp.props, lvl.chp.mask);
            Some(ListLabel {
                text,
                chp,
                align: lvl.align,
                suffix: lvl.suffix,
                tab: lvl.tab,
                number: if lvl.is_bullet() { 0 } else { n },
            })
        })
        .collect()
}

/// A level's text with each `%N` replaced by level N's number: `n` for
/// this level, `value(k)` for a level above it.
fn level_text(
    lvl: &ListLevel,
    levels: &[ListLevel],
    at: usize,
    n: i32,
    mut value: impl FnMut(usize) -> i32,
) -> String {
    let mut out = String::new();
    let mut chars = lvl.text.chars().peekable();
    while let Some(c) = chars.next() {
        let digit = chars
            .peek()
            .and_then(|d| d.to_digit(10))
            .filter(|&d| d >= 1);
        let Some(d) = digit.filter(|_| c == '%') else {
            out.push(c);
            continue;
        };
        chars.next();
        let k = d as usize - 1;
        // Word ignores the whole text when it names a deeper level.
        if k > at {
            return String::new();
        }
        let number = if k == at { n } else { value(k) };
        let level = &levels[k];
        // Legal numbering shows every level, this one too, in Arabic
        // numerals; a level already in them keeps its own ("01"), and a
        // level without numbers stays without ([MS-OI29500], 17.9.4).
        // Word's own legal list shows "Section 1.01" this way.
        let format = match level.format.as_str() {
            "none" => continue,
            f @ ("decimal" | "decimalZero") => f,
            _ if lvl.legal => "decimal",
            f => f,
        };
        out.push_str(&crate::numfmt::format_number(
            number,
            format,
            level.custom.as_deref(),
        ));
    }
    out
}

/// A bullet as it shows. Word's standard bullets are characters of the
/// Symbol and Wingdings fonts, in the private use area; they show as the
/// Unicode bullets they look like.
pub fn bullet_text(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\u{F0B7}' | '\u{F0A8}' | '\u{00B7}' => '\u{2022}',
            '\u{F0A7}' | '\u{F06E}' => '\u{25AA}',
            '\u{F0FC}' => '\u{2713}',
            '\u{F0D8}' => '\u{27A2}',
            '\u{F076}' => '\u{2756}',
            '\u{F0A1}' => '\u{25CB}',
            c if ('\u{F000}'..='\u{F0FF}').contains(&c) => '\u{2022}',
            c => c,
        })
        .collect()
}

/// What typing at the start of a paragraph asks for when it starts a list
/// as Word's AutoFormat does: a bullet, or a number in a format and text
/// ("1." or "a)") from a start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TypedList {
    Bullet,
    Numbered {
        format: &'static str,
        text: String,
        start: i32,
    },
}

impl TypedList {
    /// What `typed`, at the start of a paragraph and before the space just
    /// typed, starts: "*", "-" or ">" a bulleted list; "1.", "1)", "a.",
    /// "A)", "i." and the like a numbered one.
    pub fn parse(typed: &str) -> Option<TypedList> {
        if matches!(typed, "*" | "-" | ">") {
            return Some(TypedList::Bullet);
        }
        let close = typed.chars().last().filter(|c| matches!(c, '.' | ')'))?;
        let body = &typed[..typed.len() - 1];
        let (format, start) = if let Ok(n) = body.parse::<i32>() {
            ("decimal", n)
        } else if body == "i" || body == "I" {
            (
                if body == "i" {
                    "lowerRoman"
                } else {
                    "upperRoman"
                },
                1,
            )
        } else if body.len() == 1 && body.chars().all(|c| c.is_ascii_alphabetic()) {
            let c = body.chars().next()?;
            let format = if c.is_ascii_lowercase() {
                "lowerLetter"
            } else {
                "upperLetter"
            };
            (format, c.to_ascii_lowercase() as i32 - 'a' as i32 + 1)
        } else {
            return None;
        };
        if !(0..=999).contains(&start) {
            return None;
        }
        Some(TypedList::Numbered {
            format,
            text: format!("%1{close}"),
            start,
        })
    }
}

impl crate::document::Document {
    /// The definition of level `r` of its list.
    pub fn list_level(&self, r: ListRef) -> Option<ListLevel> {
        self.styles
            .numbering
            .levels(r.list)?
            .get(r.level as usize)
            .cloned()
    }

    /// Whether the paragraph's list shows bullets at its level.
    pub fn is_bulleted(&self, r: ListRef) -> bool {
        self.list_level(r).is_some_and(|l| l.is_bullet())
    }

    /// Put paragraphs `first..=last` at the level of the list each `pick`
    /// gives (None takes it out of its list), with that level's indents,
    /// or its style's when it leaves the list.
    fn place_in_lists(
        &mut self,
        story: crate::document::StoryId,
        first: usize,
        last: usize,
        mut pick: impl FnMut(Option<ListRef>) -> Option<ListRef>,
    ) {
        let numbering = self.styles.numbering.clone();
        let styles: Vec<crate::props::ParaProps> =
            self.styles.styles.iter().map(|s| s.pap.clone()).collect();
        let list_style = self.styles.find("List Paragraph");
        self.format_paras(story, first, last, |pap| {
            let r = pick(pap.list);
            if r == pap.list {
                return;
            }
            // The list's indents replace those it had from its old list
            // (or its style); any it has beyond those, as a quote's, stay.
            let indents = |r: Option<ListRef>| {
                r.and_then(|r| numbering.levels(r.list)?.get(r.level as usize).cloned())
                    .filter(|l| l.left != 0 || l.hanging != 0)
            };
            let base = match indents(pap.list) {
                Some(level) => level.left,
                None => styles.get(pap.style as usize).map_or(0, |s| s.left),
            };
            let own = (pap.left - base).max(0);
            // As in Word, a Normal paragraph that joins a list takes the
            // List Paragraph style, and gives it back for Normal when it
            // leaves. Paragraphs in other styles, headings among them,
            // keep theirs. Only the style changes: the paragraph keeps
            // its own format, a quote's border among it.
            match (r, list_style) {
                (Some(_), Some(id)) if pap.style == crate::styles::NORMAL => pap.style = id,
                (None, Some(id)) if pap.style == id => pap.style = crate::styles::NORMAL,
                _ => {}
            }
            pap.list = r;
            match indents(r) {
                Some(level) => {
                    pap.left = level.left + own;
                    pap.first = -level.hanging;
                }
                None if r.is_some() => {}
                None => {
                    if let Some(style) = styles.get(pap.style as usize) {
                        pap.left = style.left + own;
                        pap.first = style.first;
                    }
                }
            }
        });
    }

    /// Start a list for a paragraph style, as part of the style's Undo step.
    pub fn add_style_list(
        &mut self,
        mut definition: ListDefinition,
        style: StyleId,
        level: u8,
    ) -> Option<ListRef> {
        if !self.styles.numbering.has_room() {
            return None;
        }
        let level = level.min(LEVELS as u8 - 1);
        definition.levels.get_mut(level as usize)?.style = Some(style);
        self.record_sheet();
        Some(ListRef {
            list: self.styles.numbering.add_with_definition(definition)?,
            level,
        })
    }

    /// Insert > Numbered List and Bullet, as Word's buttons do: paragraphs
    /// already all in lists of that kind leave them; otherwise they join
    /// the list of that kind just above, or start a new one. Items keep
    /// their levels.
    pub fn toggle_list(
        &mut self,
        story: crate::document::StoryId,
        first: usize,
        last: usize,
        bullets: bool,
    ) {
        let paras = &self.story(story).paras;
        let kind = |r: Option<ListRef>| r.is_some_and(|r| self.is_bulleted(r) == bullets);
        if paras[first..=last].iter().all(|p| kind(p.pap.list)) {
            self.place_in_lists(story, first, last, |_| None);
            return;
        }
        let above = first
            .checked_sub(1)
            .and_then(|i| paras[i].pap.list)
            .filter(|&r| kind(Some(r)));
        let (list, level) = match above {
            Some(r) => (r.list, r.level),
            None => {
                if !self.styles.numbering.has_room() {
                    return;
                }
                self.record_sheet();
                let Some(list) = self.styles.numbering.add_standard(bullets) else {
                    return;
                };
                (list, 0)
            }
        };
        self.place_in_lists(story, first, last, |r| {
            Some(ListRef {
                list,
                level: r.map_or(level, |r| r.level),
            })
        });
    }

    /// Change to Numbered (or Bulleted) List: every item of list `list`
    /// goes into a new list of the other kind, at the same levels.
    pub fn convert_list(&mut self, story: crate::document::StoryId, list: u32, bullets: bool) {
        let n = self.story(story).paras.len();
        if n == 0 || !self.styles.numbering.has_room() {
            return;
        }
        self.record_sheet();
        let Some(new) = self.styles.numbering.add_standard(bullets) else {
            return;
        };
        self.place_in_lists(story, 0, n - 1, |r| match r {
            Some(r) if r.list == list => Some(ListRef { list: new, ..r }),
            r => r,
        });
    }

    /// Tab (`deeper`) or Shift-Tab on list items: each moves a level in or
    /// out, within the nine. Returns whether any moved.
    pub fn change_list_level(
        &mut self,
        story: crate::document::StoryId,
        first: usize,
        last: usize,
        deeper: bool,
    ) -> bool {
        let before = self.story(story).paras[first..=last]
            .iter()
            .map(|p| p.pap.list)
            .collect::<Vec<_>>();
        self.place_in_lists(story, first, last, |r| {
            let r = r?;
            let level = if deeper {
                (r.level + 1).min(LEVELS as u8 - 1)
            } else {
                r.level.saturating_sub(1)
            };
            Some(ListRef { level, ..r })
        });
        self.story(story).paras[first..=last]
            .iter()
            .map(|p| p.pap.list)
            .ne(before)
    }

    /// Return on an empty item: a nested item moves out a level, an item at
    /// the top level leaves the list.
    pub fn leave_list(&mut self, story: crate::document::StoryId, para: usize) {
        self.place_in_lists(story, para, para, |r| {
            let r = r?;
            (r.level > 0).then(|| ListRef {
                level: r.level - 1,
                ..r
            })
        });
    }

    /// Backspace at the start of an item: the number goes and the text
    /// stays where it was, its first line no longer hanging.
    pub fn remove_list_number(&mut self, story: crate::document::StoryId, para: usize) {
        self.format_paras(story, para, para, |pap| {
            if pap.list.take().is_some() {
                pap.first = 0;
            }
        });
    }

    /// Typing `kind`'s text and a space at the start of paragraph `para`
    /// (`typed` bytes, the space included) starts a list there, as Word's
    /// AutoFormat As You Type does: the typed text goes and the paragraph
    /// joins the list of the same look just above, or starts one.
    pub fn start_typed_list(
        &mut self,
        story: crate::document::StoryId,
        para: usize,
        typed: usize,
        kind: &TypedList,
    ) {
        use crate::story::Position;
        let looks = |level: &ListLevel| match kind {
            TypedList::Bullet => level.is_bullet(),
            TypedList::Numbered { format, text, .. } => {
                level.format == *format && level.text == *text
            }
        };
        let above = para
            .checked_sub(1)
            .and_then(|i| self.story(story).paras[i].pap.list)
            .filter(|&r| self.list_level(r).is_some_and(|l| looks(&l)));
        // With no room for a new list, the typed text stays as it is.
        if above.is_none() && !self.styles.numbering.has_room() {
            return;
        }
        self.delete(story, Position::new(para, 0), Position::new(para, typed));
        let r = match (above, kind) {
            (Some(r), _) => r,
            (None, TypedList::Bullet) => {
                self.record_sheet();
                let Some(list) = self.styles.numbering.add_standard(true) else {
                    return;
                };
                ListRef { list, level: 0 }
            }
            (
                None,
                TypedList::Numbered {
                    format,
                    text,
                    start,
                },
            ) => {
                self.record_sheet();
                let mut d = ListDefinition::standard(false);
                d.levels[0].format = (*format).into();
                d.levels[0].text = text.clone();
                d.levels[0].start = *start;
                let Some(list) = self.styles.numbering.add_with_definition(d) else {
                    return;
                };
                ListRef { list, level: 0 }
            }
        };
        self.place_in_lists(story, para, para, |_| Some(r));
    }
}

impl crate::document::Document {
    /// Bullets and Numbering's OK: give paragraphs `first..=last` the
    /// look `def`, or take them out of their list with None. In a list,
    /// the look changes that list's definition, as Word's gallery does:
    /// its first level (`whole` false) or all its levels. Elsewhere the
    /// paragraphs start a list of their own on it. Every paragraph of the
    /// lists on a changed definition takes its level's new indents.
    pub fn apply_list_look(
        &mut self,
        story: crate::document::StoryId,
        first: usize,
        last: usize,
        def: Option<ListDefinition>,
        whole: bool,
    ) {
        let Some(def) = def else {
            self.place_in_lists(story, first, last, |_| None);
            return;
        };
        let here = self.story(story).paras[first..=last]
            .iter()
            .find_map(|p| p.pap.list);
        let in_list = here.is_some_and(|r| self.styles.numbering.list(r.list).is_some());
        if !in_list && !self.styles.numbering.has_room() {
            return;
        }
        self.record_sheet();
        let numbering = &mut self.styles.numbering;
        let (list, definition) =
            match here.and_then(|r| Some((r.list, numbering.list(r.list)?.0.definition))) {
                Some((list, d)) => {
                    let target = &mut numbering.definitions[d as usize];
                    if whole {
                        target.levels = def.levels;
                        target.kind = def.kind;
                    } else {
                        target.levels[0] = def.levels[0].clone();
                    }
                    (list, d)
                }
                None => {
                    let Some(list) = numbering.add_with_definition(def) else {
                        return;
                    };
                    (list, numbering.definitions.len() as u32 - 1)
                }
            };
        self.place_in_lists(story, first, last, |r| {
            Some(
                r.filter(|r| r.list == list)
                    .unwrap_or(ListRef { list, level: 0 }),
            )
        });
        self.reindent_definition(story, definition);
    }

    /// Customize's OK: list `list` numbers with `def`, for the whole list,
    /// or (`from` Some) for paragraph `from` and the items after it, which
    /// become a list of their own on it, as Word's Apply To does.
    pub fn set_list_definition(
        &mut self,
        story: crate::document::StoryId,
        list: u32,
        def: ListDefinition,
        from: Option<usize>,
    ) {
        let Some(definition) = self.styles.numbering.list(list).map(|(l, _)| l.definition) else {
            return;
        };
        if from.is_some() && !self.styles.numbering.has_room() {
            return;
        }
        self.record_sheet();
        let definition = match from {
            None => {
                self.styles.numbering.definitions[definition as usize] = def;
                definition
            }
            Some(para) => {
                let numbering = &mut self.styles.numbering;
                let Some(new) = numbering.add_with_definition(def) else {
                    return;
                };
                let d = numbering.definitions.len() as u32 - 1;
                self.move_rest_of_list(story, para, new);
                d
            }
        };
        self.reindent_definition(story, definition);
    }

    /// Every item of a list on definition `definition` takes its level's
    /// indents.
    fn reindent_definition(&mut self, story: crate::document::StoryId, definition: u32) {
        let numbering = self.styles.numbering.clone();
        let n = self.story(story).paras.len();
        if n == 0 {
            return;
        }
        self.format_paras(story, 0, n - 1, |pap| {
            let Some(r) = pap.list else {
                return;
            };
            if numbering.list(r.list).map(|(l, _)| l.definition) != Some(definition) {
                return;
            }
            if let Some(level) = numbering
                .levels(r.list)
                .and_then(|l| l.get(r.level as usize).cloned())
                && (level.left != 0 || level.hanging != 0)
            {
                pap.left = level.left;
                pap.first = -level.hanging;
            }
        });
    }
}

impl crate::document::Document {
    /// Move paragraph `para` and the items of its list after it to list
    /// `to`, keeping their levels.
    fn move_rest_of_list(&mut self, story: crate::document::StoryId, para: usize, to: u32) {
        let paras = &self.story(story).paras;
        let Some(from) = paras.get(para).and_then(|p| p.pap.list).map(|r| r.list) else {
            return;
        };
        let last = paras.len() - 1;
        self.format_paras(story, para, last, |pap| {
            if let Some(r) = pap.list.as_mut().filter(|r| r.list == from) {
                r.list = to;
            }
        });
    }

    /// Restart Numbering, or Set Numbering Value with `start`: item `para`
    /// and the items of its list after it start again, at `start` or at
    /// their level's start, as a new list on the same definition (Word's
    /// w:num with a w:startOverride).
    pub fn restart_numbering(
        &mut self,
        story: crate::document::StoryId,
        para: usize,
        start: Option<i32>,
    ) {
        let Some(r) = self.story(story).paras.get(para).and_then(|p| p.pap.list) else {
            return;
        };
        let start = start
            .or_else(|| self.list_level(r).map(|l| l.start))
            .unwrap_or(1);
        if self.styles.numbering.lists.len() >= crate::limits::MAX_LISTS {
            return;
        }
        self.record_sheet();
        let Some(new) = self.styles.numbering.restart(r.list, r.level, start) else {
            return;
        };
        self.move_rest_of_list(story, para, new);
    }

    /// Continue Numbering: item `para` and the items of its list after it
    /// join the nearest list above on the same definition, counting on
    /// from it. Returns whether there was one.
    pub fn continue_numbering(&mut self, story: crate::document::StoryId, para: usize) -> bool {
        let paras = &self.story(story).paras;
        let Some(r) = paras.get(para).and_then(|p| p.pap.list) else {
            return false;
        };
        let numbering = &self.styles.numbering;
        let Some(definition) = numbering.list(r.list).map(|(l, _)| l.definition) else {
            return false;
        };
        let above = paras[..para].iter().rev().find_map(|p| {
            let a = p.pap.list?;
            (a.list != r.list
                && numbering.list(a.list).map(|(l, _)| l.definition) == Some(definition))
            .then_some(a.list)
        });
        let Some(to) = above else {
            return false;
        };
        self.move_rest_of_list(story, para, to);
        true
    }
}

impl crate::document::Document {
    /// Drop the lists no paragraph or style uses and the definitions no
    /// remaining list uses, renumbering the rest. Saving runs this on its
    /// copy, so lists left behind by editing (every new list, restart and
    /// pasted list makes one) do not pile up in the file. Labels do not
    /// change: a list no paragraph uses numbers nothing.
    pub(crate) fn prune_lists(&mut self) {
        let numbering = &self.styles.numbering;
        if numbering.lists.is_empty() && numbering.definitions.is_empty() {
            return;
        }
        let mut used = vec![false; numbering.lists.len()];
        let mut mark = |r: Option<ListRef>| {
            if let Some(slot) = r
                .and_then(|r| (r.list as usize).checked_sub(1))
                .and_then(|i| used.get_mut(i))
            {
                *slot = true;
            }
        };
        self.each_paragraph(&mut |p| mark(p.pap.list));
        self.styles.styles.iter().for_each(|s| mark(s.pap.list));
        // A list on a definition that is not there numbers nothing.
        for (u, l) in used.iter_mut().zip(&numbering.lists) {
            *u &= (l.definition as usize) < numbering.definitions.len();
        }
        let mut def_used = vec![false; numbering.definitions.len()];
        for (list, _) in numbering.lists.iter().zip(&used).filter(|(_, u)| **u) {
            if let Some(slot) = def_used.get_mut(list.definition as usize) {
                *slot = true;
            }
        }
        if used.iter().chain(&def_used).all(|u| *u) {
            return;
        }
        // New ids: definitions from 0, lists from 1, in their old order.
        let renumber = |kept: &[bool], first: u32| -> Vec<Option<u32>> {
            let mut next = first;
            kept.iter()
                .map(|&k| {
                    k.then(|| {
                        next += 1;
                        next - 1
                    })
                })
                .collect()
        };
        let def_map = renumber(&def_used, 0);
        let list_map = renumber(&used, 1);
        let numbering = &mut self.styles.numbering;
        let definitions = std::mem::take(&mut numbering.definitions);
        numbering.definitions = definitions
            .into_iter()
            .zip(&def_used)
            .filter_map(|(d, u)| u.then_some(d))
            .collect();
        let lists = std::mem::take(&mut numbering.lists);
        numbering.lists = lists
            .into_iter()
            .zip(&used)
            .filter(|(_, u)| **u)
            .filter_map(|(mut l, _)| {
                l.definition = def_map.get(l.definition as usize).copied().flatten()?;
                Some(l)
            })
            .collect();
        let map = |r: &mut Option<ListRef>| {
            *r = r.and_then(|r| {
                let list = list_map.get((r.list as usize).checked_sub(1)?).copied()??;
                Some(ListRef { list, ..r })
            });
        };
        self.each_paragraph_mut(&mut |p| map(&mut p.pap.list));
        self.styles
            .styles
            .iter_mut()
            .for_each(|s| map(&mut s.pap.list));
    }

    /// Number the lists as a file that has those of `file` needs them: all of
    /// those first, and then each list that a paragraph or style is in and
    /// the file does not have. `known` says which list of the file each list
    /// here was, by their places. One that has changed since is a new list,
    /// as is one on a definition that has.
    pub(crate) fn place_lists(&mut self, file: &Numbering, known: &[Option<u32>]) {
        let own = std::mem::take(&mut self.styles.numbering);
        let mut placed = file.clone();
        let definition = |numbering: &Numbering, list: &ListInstance| {
            let at = list.definition as usize;
            numbering.definitions.get(at).cloned()
        };
        // Which definition of the file each one here is, by its lists.
        let mut definitions: HashMap<u32, u32> = HashMap::new();
        let mut was: HashMap<u32, u32> = HashMap::new();
        for (i, (list, at)) in own.lists.iter().zip(known).enumerate() {
            let Some((at, there)) = at.and_then(|at| Some((at, file.lists.get(at as usize)?)))
            else {
                continue;
            };
            let same = definition(&own, list);
            if same.is_some() && same == definition(file, there) {
                definitions.insert(list.definition, there.definition);
                if list.overrides == there.overrides {
                    was.insert(i as u32 + 1, at + 1);
                }
            }
        }
        let mut taken: HashSet<u32> = HashSet::new();
        let mut places: HashMap<u32, Option<u32>> = HashMap::new();
        let mut place = |r: &mut Option<ListRef>| {
            let Some(at) = r.as_mut() else {
                return;
            };
            let list = *places.entry(at.list).or_insert_with(|| {
                // Two lists here never become one there.
                if let Some(there) = was.get(&at.list).filter(|there| taken.insert(**there)) {
                    return Some(*there);
                }
                let list = own.lists.get((at.list as usize).checked_sub(1)?)?;
                let look = definition(&own, list)?;
                let next = placed.definitions.len() as u32;
                let on = *definitions.entry(list.definition).or_insert(next);
                if on == next {
                    placed.definitions.push(look);
                }
                placed.lists.push(ListInstance {
                    definition: on,
                    overrides: list.overrides.clone(),
                });
                Some(placed.lists.len() as u32)
            });
            // A list that is not there numbers nothing.
            *r = list.map(|list| ListRef { list, ..*at });
        };
        self.styles
            .styles
            .iter_mut()
            .for_each(|style| place(&mut style.pap.list));
        self.each_paragraph_mut(&mut |p| place(&mut p.pap.list));
        self.styles.numbering = placed;
    }

    /// Number the lists in the order the paragraphs and styles come to them,
    /// without those that nothing uses, so that two documents that differ in
    /// no more than that are the same.
    pub fn number_lists_as_used(&mut self) {
        self.place_lists(&Numbering::default(), &[]);
    }

    /// A copy here of list `id` of `source` (another document's lists):
    /// its definition and the list, as a new list numbering on its own.
    /// Returns its id here, or None when `source` has no such list.
    pub fn import_list(&mut self, source: &Numbering, id: u32) -> Option<u32> {
        let (list, definition) = source.list(id)?;
        if !self.styles.numbering.has_room() {
            return None;
        }
        self.record_sheet();
        let numbering = &mut self.styles.numbering;
        let new = numbering.add_with_definition(definition.clone())?;
        numbering.lists[new as usize - 1].overrides = list.overrides.clone();
        Some(new)
    }
}

/// `paras` with each list paragraph's number or bullet written at its
/// start, followed by its tab or space, and the paragraph out of its list:
/// the text another program sees where it cannot hold the list itself.
pub fn numbers_as_text(numbering: &Numbering, paras: &mut [Paragraph]) {
    let labels = labels(numbering, paras);
    for (p, label) in paras.iter_mut().zip(labels) {
        if let Some(label) = label {
            write_list_label(p, &label);
        }
        p.pap.list = None;
    }
}

/// Write a computed label at the start of a paragraph.
pub fn write_list_label(p: &mut Paragraph, label: &ListLabel) {
    let after = match label.suffix {
        LevelSuffix::Tab => "\t",
        LevelSuffix::Space => " ",
        LevelSuffix::Nothing => "",
    };
    let chp = CharProps {
        comment: p.chp_of_char(0).comment,
        ..label.chp
    };
    p.insert(0, &format!("{}{after}", label.text), chp);
}

impl crate::document::Document {
    /// This document with its list numbers written into the text (see
    /// `numbers_as_text`), for the formats Quill saves lists to only as
    /// text; the document itself when it has no lists.
    pub fn with_list_numbers_as_text(&self) -> std::borrow::Cow<'_, crate::document::Document> {
        if self.styles.numbering.lists.is_empty() {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut doc = self.clone();
        let numbering = doc.styles.numbering.clone();
        numbers_as_text(&numbering, &mut doc.main.paras);
        numbers_as_text(&numbering, &mut doc.notes.paras);
        numbers_as_text(&numbering, &mut doc.annotations.paras);
        for h in &mut doc.headers {
            numbers_as_text(&numbering, &mut h.paras);
        }
        for p in &mut doc.styles.styles {
            p.pap.list = None;
        }
        std::borrow::Cow::Owned(doc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::props::ParaProps;

    fn item(list: u32, level: u8) -> Paragraph {
        let mut p = Paragraph::new(ParaProps::default(), CharProps::default());
        p.pap.list = Some(ListRef { list, level });
        p
    }

    fn texts(numbering: &Numbering, paras: &[Paragraph]) -> Vec<String> {
        labels(numbering, paras)
            .into_iter()
            .map(|l| l.map(|l| l.text).unwrap_or_default())
            .collect()
    }

    #[test]
    fn lists_stop_at_the_limit_and_saving_drops_the_unused_ones() {
        let mut doc = crate::text::from_plain_text("one\ntwo\nthree");
        let n = &mut doc.styles.numbering;
        for _ in 0..crate::limits::MAX_LISTS {
            assert!(n.add_standard(false).is_some());
        }
        assert_eq!(n.add_standard(false), None);
        assert_eq!(n.restart(1, 0, 1), None);
        let before = doc.styles.numbering.lists.len();
        doc.toggle_list(crate::document::StoryId::Main, 0, 0, true);
        assert_eq!(doc.styles.numbering.lists.len(), before, "no room: no list");
        assert_eq!(doc.main.paras[0].pap.list, None);

        // Paragraphs on the last two lists; every other list is unused.
        let last = doc.styles.numbering.lists.len() as u32;
        doc.main.paras[1].pap.list = Some(ListRef {
            list: last - 1,
            level: 0,
        });
        doc.main.paras[2].pap.list = Some(ListRef {
            list: last,
            level: 1,
        });
        let shown = labels(&doc.styles.numbering, &doc.main.paras);
        let saved = doc.compact_for_save();
        assert_eq!(saved.styles.numbering.lists.len(), 2);
        assert_eq!(saved.styles.numbering.definitions.len(), 2);
        assert_eq!(
            saved.main.paras[2].pap.list,
            Some(ListRef { list: 2, level: 1 })
        );
        assert_eq!(labels(&saved.styles.numbering, &saved.main.paras), shown);
    }

    #[test]
    fn saving_keeps_lists_that_styles_number_with() {
        let mut doc = crate::text::from_plain_text("plain");
        let unused = doc.styles.numbering.add_standard(false).unwrap();
        let style_list = doc.styles.numbering.add_standard(true).unwrap();
        assert_eq!(unused, 1);
        doc.styles.styles[0].pap.list = Some(ListRef {
            list: style_list,
            level: 0,
        });
        let saved = doc.compact_for_save();
        assert_eq!(saved.styles.numbering.lists.len(), 1);
        assert_eq!(
            saved.styles.styles[0].pap.list,
            Some(ListRef { list: 1, level: 0 })
        );
        assert!(saved.is_bulleted(ListRef { list: 1, level: 0 }));
    }

    #[test]
    fn levels_count_and_restart_as_word_does() {
        let mut n = Numbering::default();
        let id = n.add_standard(false).unwrap();
        let paras = [
            item(id, 0),
            item(id, 1),
            item(id, 1),
            item(id, 2),
            item(id, 0),
            item(id, 1),
            Paragraph::default(),
            item(id, 0),
        ];
        assert_eq!(
            texts(&n, &paras),
            ["1.", "a.", "b.", "i.", "2.", "a.", "", "3."]
        );
    }

    #[test]
    fn lists_on_one_definition_count_on_and_a_restart_starts_again() {
        let mut n = Numbering::default();
        let first = n.add_standard(false).unwrap();
        let second = n.add_list(0).unwrap();
        let again = n.restart(first, 0, 1).unwrap();
        let paras = [
            item(first, 0),
            item(first, 0),
            item(second, 0),
            item(again, 0),
            item(again, 0),
        ];
        assert_eq!(texts(&n, &paras), ["1.", "2.", "3.", "1.", "2."]);
    }

    #[test]
    fn outline_legal_and_never_restarting_levels() {
        let mut n = Numbering::default();
        let id = n.add_standard(false).unwrap();
        let levels = &mut n.definitions[0].levels;
        levels[1].text = "%1.%2".into();
        levels[1].format = "decimal".into();
        levels[2].format = "lowerRoman".into();
        levels[2].text = "%3)".into();
        levels[2].restart = Some(0);
        let paras = [
            item(id, 0),
            item(id, 1),
            item(id, 2),
            item(id, 0),
            item(id, 1),
            item(id, 2),
        ];
        assert_eq!(texts(&n, &paras), ["1.", "1.1", "i)", "2.", "2.1", "ii)"]);
        n.definitions[0].levels[1].text = "%1.%2".into();
        n.definitions[0].levels[0].format = "upperRoman".into();
        n.definitions[0].levels[1].legal = true;
        assert_eq!(texts(&n, &paras[..2]), ["I.", "1.1"]);
    }

    #[test]
    fn a_level_above_that_numbered_nothing_shows_its_start() {
        let mut n = Numbering::default();
        let id = n.add_standard(false).unwrap();
        n.definitions[0].levels[1].text = "%1.%2".into();
        assert_eq!(texts(&n, &[item(id, 1), item(id, 0)]), ["1.a", "2."]);
    }

    #[test]
    fn restart_continue_and_set_value_move_the_rest_of_the_list() {
        use crate::document::StoryId;
        let mut doc = crate::text::from_plain_text("a\nb\nc\nd");
        let id = doc.styles.numbering.add_standard(false).unwrap();
        doc.format_paras(StoryId::Main, 0, 3, |pap| {
            pap.list = Some(ListRef { list: id, level: 0 })
        });
        let shown = |d: &crate::document::Document| texts(&d.styles.numbering, &d.main.paras);
        doc.restart_numbering(StoryId::Main, 2, None);
        assert_eq!(shown(&doc), ["1.", "2.", "1.", "2."]);
        assert!(doc.continue_numbering(StoryId::Main, 2));
        assert_eq!(shown(&doc), ["1.", "2.", "3.", "4."]);
        doc.restart_numbering(StoryId::Main, 1, Some(7));
        assert_eq!(shown(&doc), ["1.", "7.", "8.", "9."]);
        // Nothing above on the same definition: nothing to continue.
        assert!(!doc.continue_numbering(StoryId::Main, 0));
    }

    #[test]
    fn text_naming_a_deeper_level_shows_nothing_and_bullets_show_as_unicode() {
        let mut n = Numbering::default();
        let id = n.add_standard(false).unwrap();
        n.definitions[0].levels[0].text = "%2.".into();
        assert_eq!(texts(&n, &[item(id, 0)]), [""]);
        let dots = n.add_standard(true).unwrap();
        n.definitions[1].levels[0].text = "\u{F0B7}".into();
        assert_eq!(
            texts(&n, &[item(dots, 0), item(dots, 1)]),
            ["\u{2022}", "\u{25E6}"]
        );
    }

    #[test]
    fn a_list_changes_only_the_style_and_the_indent_it_gives() {
        use crate::document::{Document, StoryId};
        use crate::props::{BorderLine, BorderStyle};
        let mut doc = Document::new();
        let normal = doc.styles.get(0).clone();
        // A quote: set in half an inch, with a rule down its left.
        let mut pap = normal.pap.clone();
        pap.left = 720;
        pap.borders.left = BorderLine {
            style: BorderStyle::Single,
            ..Default::default()
        };
        doc.main.paras = vec![Paragraph::with_text("Quoted", normal.chp, pap)];
        let list_style = doc.styles.find("List Paragraph").unwrap();
        doc.toggle_list(StoryId::Main, 0, 0, false);
        let p = &doc.main.paras[0].pap;
        assert_eq!((p.left, p.first, p.style), (1440, -360, list_style));
        assert_eq!(p.borders.left.style, BorderStyle::Single);
        doc.toggle_list(StoryId::Main, 0, 0, false);
        let p = &doc.main.paras[0].pap;
        assert_eq!((p.left, p.first, p.style), (720, 0, 0));
        assert_eq!(p.borders.left.style, BorderStyle::Single);
    }
}
