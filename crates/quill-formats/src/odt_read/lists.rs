//! Lists and outline numbering, and the labels they give paragraphs.

use super::styles::stated;
use super::{Reader, length};
use crate::xml::Element;
use quill_core::character_styles::CharacterFormat;
use quill_core::para::Paragraph;
use quill_core::props::{CharProps, Twips};

/// A list paragraph's label and indents, and the list Quill keeps it in.
/// The label is text only when there is no such list.
#[derive(Default)]
pub(super) struct ListLabel {
    pub(super) text: Option<String>,
    pub(super) left: Option<Twips>,
    pub(super) first: Option<Twips>,
    pub(super) list: Option<quill_core::numbering::ListRef>,
}

/// The text:list being read, at the top: whether it continues an earlier
/// list (text:continue-list, or text:continue-numbering with the same
/// style), its own xml:id, and once a paragraph needs it, the list Quill
/// reads it into and the style that list is on.
#[derive(Default)]
pub(super) struct OpenList {
    continue_id: Option<String>,
    continue_numbering: bool,
    id: Option<String>,
    list: Option<(String, u32)>,
}

fn format_number(n: i32, fmt: &str, letter_sync: bool) -> String {
    match fmt {
        "" => String::new(),
        "a" | "A" if letter_sync => crate::numfmt::letters(n, fmt == "A"),
        "a" | "A" if n > 0 => {
            let letters = quill_core::tools::alphabetic_number(n as u32);
            if fmt == "A" {
                letters.to_ascii_uppercase()
            } else {
                letters
            }
        }
        "i" => crate::numfmt::roman(n).to_lowercase(),
        "I" => crate::numfmt::roman(n),
        _ => n.to_string(),
    }
}

impl<'a> Reader<'a> {
    /// The number or bullet a list paragraph starts with, and the list
    /// level's indents.
    pub(super) fn list_label(
        &mut self,
        name: &str,
        depth: usize,
        start: Option<i32>,
    ) -> Option<ListLabel> {
        let style = self.list_style(name)?;
        let level = (depth + 1).min(10);
        let levels: Vec<&Element> = style
            .elements()
            .filter(|e| e.name.starts_with("list-level-style-"))
            .collect();
        let lvl = levels
            .iter()
            .find(|e| e.int("level") == Some(level as i32))
            .copied()?;
        Some(self.label_for(name, &levels, lvl, level, start))
    }

    fn label_for(
        &mut self,
        key: &str,
        levels: &[&Element],
        lvl: &Element,
        level: usize,
        start: Option<i32>,
    ) -> ListLabel {
        let mut out = ListLabel::default();
        let mut followed = "listtab";
        if let Some(props) = lvl.child("list-level-properties") {
            if let Some(align) = props.child("list-level-label-alignment") {
                out.left = align.attr("margin-left").and_then(length);
                out.first = align.attr("text-indent").and_then(length);
                followed = align.attr("label-followed-by").unwrap_or("listtab");
            } else {
                let before = props.attr("space-before").and_then(length).unwrap_or(0);
                let width = props.attr("min-label-width").and_then(length).unwrap_or(0);
                if before != 0 || width != 0 {
                    out.left = Some(before + width);
                    out.first = Some(-width);
                }
            }
        }
        let level_start = |e: &Element| e.int("start-value").unwrap_or(1);
        let n = {
            let c = self
                .counters
                .entry((key.to_string(), level))
                .or_insert(level_start(lvl) - 1);
            *c = match start {
                Some(s) => s,
                None => *c + 1,
            };
            *c
        };
        for deeper in level + 1..=10 {
            self.counters.remove(&(key.to_string(), deeper));
        }
        let text = if lvl.name == "list-level-style-number" {
            let fmt = lvl.attr("num-format").unwrap_or("");
            let shown = lvl
                .int("display-levels")
                .unwrap_or(1)
                .clamp(1, level as i32) as usize;
            let mut parts = Vec::new();
            for k in level + 1 - shown..=level {
                let e = levels
                    .iter()
                    .find(|e| e.int("level") == Some(k as i32))
                    .copied();
                let value = if k == level {
                    n
                } else {
                    self.counters
                        .get(&(key.to_string(), k))
                        .copied()
                        .unwrap_or_else(|| e.map_or(1, level_start))
                };
                let f = if k == level {
                    fmt
                } else {
                    e.and_then(|e| e.attr("num-format")).unwrap_or("1")
                };
                let letter_sync = matches!(
                    e.and_then(|e| e.attr("num-letter-sync")),
                    Some("true" | "1")
                );
                let s = format_number(value, f, letter_sync);
                if !s.is_empty() {
                    parts.push(s);
                }
            }
            let prefix = lvl.attr("num-prefix").unwrap_or("");
            let suffix = lvl.attr("num-suffix").unwrap_or("");
            format!("{prefix}{}{suffix}", parts.join("."))
        } else {
            match lvl.attr("bullet-char").and_then(|b| b.chars().next()) {
                // Symbol and Wingdings bullets live in the private use area.
                Some(c) if ('\u{E000}'..='\u{F8FF}').contains(&c) || c == '·' => "•".into(),
                Some(c) => c.to_string(),
                None => "•".into(),
            }
        };
        if !text.is_empty() {
            let gap = match followed {
                "space" => " ",
                "nothing" => "",
                _ => "\t",
            };
            out.text = Some(format!("{text}{gap}"));
        }
        out
    }

    /// A heading's number from the outline style, if it numbers that level.
    pub(super) fn outline_label(&mut self, level: i32) -> Option<ListLabel> {
        let outline = self.st.outline?;
        let level = level.clamp(1, 10) as usize;
        let levels: Vec<&Element> = outline
            .elements()
            .filter(|e| e.name.starts_with("outline-level-style"))
            .collect();
        let lvl = levels
            .iter()
            .find(|e| e.int("level") == Some(level as i32))
            .copied()?;
        let numbered = !lvl.attr("num-format").unwrap_or("").is_empty()
            || !lvl.attr("num-prefix").unwrap_or("").is_empty()
            || !lvl.attr("num-suffix").unwrap_or("").is_empty();
        if !numbered {
            return None;
        }
        // Read the outline levels as numbered list levels.
        let mut label = self.label_for("\u{0}outline", &levels, lvl, level, None);
        // Headings keep their own style's indents.
        label.left = None;
        label.first = None;
        // Numbered headings are one list, on the outline style's levels
        // without their indents.
        if level <= quill_core::numbering::LEVELS {
            let list = match self.outline_list {
                Some(list) => Some(list),
                None => {
                    let mut def = self.list_definition(outline);
                    for l in &mut def.levels {
                        (l.left, l.hanging, l.tab) = (0, 0, None);
                    }
                    let list = self.add_list_on(def);
                    self.outline_list = list;
                    list
                }
            };
            if let Some(list) = list {
                label.text = None;
                label.list = Some(quill_core::numbering::ListRef {
                    list,
                    level: level as u8 - 1,
                });
            }
        }
        Some(label)
    }

    pub(super) fn read_list(
        &mut self,
        l: &'a Element,
        out: &mut Vec<Paragraph>,
        in_table: bool,
        depth: usize,
        inherited: Option<&'a str>,
    ) {
        let style = l.attr("style-name").or(inherited);
        if depth == 0
            && l.attr("continue-numbering") != Some("true")
            && l.attr("continue-list").is_none()
            && let Some(s) = style
        {
            self.counters.retain(|(k, _), _| k != s);
        }
        if depth == 0 {
            self.open_list = OpenList {
                continue_id: l.attr("continue-list").map(str::to_string),
                continue_numbering: l.attr("continue-numbering") == Some("true"),
                id: l.attr("id").map(str::to_string),
                list: None,
            };
        }
        for item in l.elements() {
            let header = match item.name.as_str() {
                "list-item" => false,
                "list-header" => true,
                _ => continue,
            };
            let mut start = item.int("start-value");
            let mut first = true;
            for c in item.elements() {
                match c.name.as_str() {
                    "p" | "h" => {
                        let own = || {
                            self.resolve(c.attr("style-name"))
                                .list_style
                                .map(|s| s.to_string())
                        };
                        let name = style.map(str::to_string).or_else(own);
                        let mut label = name
                            .as_deref()
                            .and_then(|n| self.list_label_peek(n, depth, first && !header, start));
                        // The item's number: its first paragraph, in the
                        // list Quill keeps, when there is one.
                        if first
                            && !header
                            && let (Some(l), Some(n)) = (&mut label, name.as_deref())
                            && let Some(list) = self.list_for(n, depth, start)
                        {
                            l.text = None;
                            l.list = Some(quill_core::numbering::ListRef {
                                list,
                                level: depth.min(quill_core::numbering::LEVELS - 1) as u8,
                            });
                        }
                        if first && !header {
                            start = None;
                        }
                        if !(first && !header)
                            && let Some(l) = &mut label
                        {
                            l.text = None;
                            // A later paragraph of an item, or a header,
                            // is indented as the item's text, unnumbered.
                            l.first = l.left.map(|_| 0);
                        }
                        first = false;
                        let p = self.read_paragraph(c, in_table, label);
                        out.append(&mut self.floating);
                        self.budget.add_paragraph(&p);
                        out.push(p);
                        out.append(&mut self.pending);
                    }
                    "list" => {
                        first = false;
                        self.read_list(c, out, in_table, depth + 1, style);
                    }
                    _ => {
                        first = false;
                        self.read_block_child(c, out, in_table);
                    }
                }
            }
        }
    }

    /// The list Quill keeps the top-level text:list being read in, for a
    /// paragraph on list style `name` at `depth`: the one it continues,
    /// or a new one, which starts again from the style's start when the
    /// style already has a list (lists on one definition count on from
    /// each other in Quill, as in Word). An item's text:start-value
    /// starts its level again there. None past Quill's limits, and the
    /// number stays text.
    fn list_for(&mut self, name: &str, depth: usize, start: Option<i32>) -> Option<u32> {
        let mut list = match &self.open_list.list {
            Some((n, list)) if n == name => *list,
            _ => {
                let continued = self
                    .open_list
                    .continue_id
                    .as_ref()
                    .and_then(|id| self.lists_by_id.get(id))
                    .or_else(|| {
                        self.open_list
                            .continue_numbering
                            .then(|| self.last_list.get(name))
                            .flatten()
                    })
                    .copied();
                match continued {
                    Some(list) => list,
                    None => {
                        let def = self.definition_for(name)?;
                        let numbering = &mut self.doc.styles.numbering;
                        let used = numbering.lists.iter().any(|l| l.definition == def);
                        if numbering.lists.len() >= quill_core::limits::MAX_LISTS {
                            return None;
                        }
                        let list = numbering.add_list(def);
                        if used {
                            let first = numbering.definitions[def as usize].levels[0].start;
                            numbering.lists[list as usize - 1].overrides.push(
                                quill_core::numbering::LevelOverride {
                                    level: 0,
                                    start: Some(first),
                                    definition: None,
                                },
                            );
                        }
                        list
                    }
                }
            }
        };
        if let Some(start) = start
            && self.doc.styles.numbering.lists.len() < quill_core::limits::MAX_LISTS
        {
            let level = depth.min(quill_core::numbering::LEVELS - 1) as u8;
            list = self
                .doc
                .styles
                .numbering
                .restart(list, level, start)
                .unwrap_or(list);
        }
        self.open_list.list = Some((name.to_string(), list));
        self.last_list.insert(name.to_string(), list);
        if let Some(id) = &self.open_list.id {
            self.lists_by_id.insert(id.clone(), list);
        }
        Some(list)
    }

    /// The definition read from list style `name`, made the first time.
    fn definition_for(&mut self, name: &str) -> Option<u32> {
        if let Some(&def) = self.list_definitions.get(name) {
            return Some(def);
        }
        let style = self.list_style(name)?;
        if self.doc.styles.numbering.definitions.len() >= quill_core::limits::MAX_LIST_DEFINITIONS {
            return None;
        }
        let mut def = self.list_definition(style);
        def.name = name.chars().take(253).collect();
        let numbering = &mut self.doc.styles.numbering;
        numbering.definitions.push(def);
        let def = numbering.definitions.len() as u32 - 1;
        self.list_definitions.insert(name.to_string(), def);
        Some(def)
    }

    /// A new list on a definition of its own, or None past the limits.
    fn add_list_on(&mut self, def: quill_core::numbering::ListDefinition) -> Option<u32> {
        use quill_core::limits::{MAX_LIST_DEFINITIONS, MAX_LISTS};
        let numbering = &mut self.doc.styles.numbering;
        if numbering.definitions.len() >= MAX_LIST_DEFINITIONS || numbering.lists.len() >= MAX_LISTS
        {
            return None;
        }
        numbering.definitions.push(def);
        Some(numbering.add_list(numbering.definitions.len() as u32 - 1))
    }

    /// Quill's list definition for an ODF list (or outline) style: each
    /// of its first nine levels' format, text, start, indents and bullet.
    /// ODF shows the numbers of `text:display-levels` levels, joined by
    /// dots, between a prefix and a suffix; Quill's level text says the
    /// same with `%1` to `%9`.
    fn list_definition(&mut self, style: &'a Element) -> quill_core::numbering::ListDefinition {
        use quill_core::numbering::{LEVELS, LevelAlign, LevelSuffix, ListDefinition, ListKind};
        let mut def = ListDefinition {
            kind: ListKind::Multilevel,
            levels: (0..LEVELS)
                .map(|_| crate::docx::read::empty_level())
                .collect(),
            ..ListDefinition::standard(false)
        };
        for lvl in style.elements() {
            let Some(level) = lvl.int("level").filter(|l| (1..=LEVELS as i32).contains(l)) else {
                continue;
            };
            let level = level as usize;
            let mut l = crate::docx::read::empty_level();
            let mut followed = "listtab";
            if let Some(props) = lvl.child("list-level-properties") {
                l.align = match props.attr("text-align") {
                    Some("center") => LevelAlign::Center,
                    Some("end" | "right") => LevelAlign::End,
                    _ => LevelAlign::Start,
                };
                if let Some(align) = props.child("list-level-label-alignment") {
                    l.left = align.attr("margin-left").and_then(length).unwrap_or(0);
                    l.hanging = -align.attr("text-indent").and_then(length).unwrap_or(0);
                    followed = align.attr("label-followed-by").unwrap_or("listtab");
                    if followed == "listtab" {
                        l.tab = align.attr("list-tab-stop-position").and_then(length);
                    }
                } else {
                    let before = props.attr("space-before").and_then(length).unwrap_or(0);
                    let width = props.attr("min-label-width").and_then(length).unwrap_or(0);
                    l.left = before + width;
                    l.hanging = width;
                }
            }
            l.suffix = match followed {
                "space" => LevelSuffix::Space,
                "nothing" => LevelSuffix::Nothing,
                _ => LevelSuffix::Tab,
            };
            if let Some(t) = lvl.child("text-properties") {
                let mut chp = CharProps::default();
                self.apply_text(t, &mut chp);
                l.chp = CharacterFormat::new(chp, stated(t) & 1);
            }
            match lvl.name.as_str() {
                "list-level-style-number" | "outline-level-style" => {
                    let fmt = lvl.attr("num-format").unwrap_or("");
                    let letter_sync = matches!(lvl.attr("num-letter-sync"), Some("true" | "1"));
                    l.format = match fmt {
                        "1" => "decimal",
                        "a" if letter_sync => "lowerLetter",
                        "A" if letter_sync => "upperLetter",
                        "a" => "lowerAlphabetic",
                        "A" => "upperAlphabetic",
                        "i" => "lowerRoman",
                        "I" => "upperRoman",
                        "" => "none",
                        _ => "decimal",
                    }
                    .into();
                    l.start = lvl.int("start-value").unwrap_or(1).max(0);
                    let shown = lvl
                        .int("display-levels")
                        .unwrap_or(1)
                        .clamp(1, level as i32) as usize;
                    let numbers: Vec<String> = (level + 1 - shown..=level)
                        .filter(|&k| k < level || !fmt.is_empty())
                        .map(|k| format!("%{k}"))
                        .collect();
                    l.text = format!(
                        "{}{}{}",
                        lvl.attr("num-prefix").unwrap_or(""),
                        numbers.join("."),
                        lvl.attr("num-suffix").unwrap_or("")
                    )
                    .chars()
                    .take(quill_core::numbering::MAX_LEVEL_TEXT)
                    .collect();
                }
                "list-level-style-bullet" => {
                    l.format = "bullet".into();
                    l.start = 1;
                    l.text = lvl
                        .attr("bullet-char")
                        .and_then(|b| b.chars().next())
                        .unwrap_or('\u{2022}')
                        .to_string();
                }
                _ => {
                    // A picture bullet: a plain one.
                    l.format = "bullet".into();
                    l.start = 1;
                    l.text = "\u{2022}".into();
                }
            }
            def.levels[level - 1] = l;
        }
        def
    }

    /// A list label, counting the paragraph only when it carries the
    /// item's number; later paragraphs of an item get the indents alone.
    fn list_label_peek(
        &mut self,
        name: &str,
        depth: usize,
        counts: bool,
        start: Option<i32>,
    ) -> Option<ListLabel> {
        if counts {
            return self.list_label(name, depth, start);
        }
        let saved = self.counters.clone();
        let label = self.list_label(name, depth, start);
        self.counters = saved;
        label
    }
}
