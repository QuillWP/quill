//! Lists: numbering.xml's definitions and lists, and putting
//! paragraphs in them.

use super::Reader;
use super::formatting::character_mask;
use crate::xml::Element;
use quill_core::props::{CharProps, ParaProps, StyleId};
use std::collections::HashMap;

/// A list level's number format. Word puts newer formats, such as
/// "001, 002, 003", in a compatibility block with a plain fallback.
fn level_format(l: &Element) -> Option<&Element> {
    l.child("numFmt").or_else(|| {
        l.child("AlternateContent")?
            .elements()
            .find(|x| x.name == "Choice" || x.name == "Fallback")?
            .child("numFmt")
    })
}

/// A level the file does not define: no number, no indent.
pub(crate) fn empty_level() -> quill_core::numbering::ListLevel {
    quill_core::numbering::ListLevel {
        start: 0,
        format: "none".into(),
        text: String::new(),
        left: 0,
        hanging: 0,
        ..quill_core::numbering::ListLevel::numbered(0)
    }
}

impl Reader<'_, '_> {
    /// The file's lists (numbering.xml, ECMA-376 Part 1, 17.9) as Quill's:
    /// each list definition (w:abstractNum) with its levels, and each list
    /// (w:num) with its overrides. A definition that takes its levels from
    /// a numbering style (w:numStyleLink) numbers with the definition that
    /// style's list uses, and counts with it, as in Word.
    pub(super) fn read_numbering(&mut self, e: &Element) {
        use quill_core::limits::{MAX_LIST_DEFINITIONS, MAX_LISTS};
        use quill_core::numbering::{LEVELS, ListDefinition, ListKind};
        let mut definitions: HashMap<String, u32> = HashMap::new();
        let mut links: HashMap<u32, String> = HashMap::new();
        for a in e.children_named("abstractNum") {
            if self.doc.styles.numbering.definitions.len() >= MAX_LIST_DEFINITIONS {
                break;
            }
            let val = |name: &str| a.child(name).and_then(|c| c.attr("val"));
            let hex = |name: &str| {
                val(name)
                    .and_then(|v| u32::from_str_radix(v, 16).ok())
                    .unwrap_or(0)
            };
            let mut d = ListDefinition {
                name: val("name").unwrap_or("").chars().take(253).collect(),
                kind: match val("multiLevelType") {
                    Some("singleLevel") => ListKind::SingleLevel,
                    Some("multilevel") => ListKind::Multilevel,
                    _ => ListKind::HybridMultilevel,
                },
                levels: (0..LEVELS).map(|_| empty_level()).collect(),
                nsid: hex("nsid"),
                template: hex("tmpl"),
                style_link: val("styleLink").map(str::to_string),
                num_style_link: val("numStyleLink").map(str::to_string),
            };
            for l in a.children_named("lvl") {
                let i = l.int("ilvl").unwrap_or(0).clamp(0, 8) as usize;
                d.levels[i] = self.read_list_level(l);
            }
            let index = self.doc.styles.numbering.definitions.len() as u32;
            if let Some(link) = &d.num_style_link {
                links.insert(index, link.clone());
            }
            let id = a.attr("abstractNumId").unwrap_or_default().to_string();
            self.definition_ids.push(id.clone());
            definitions.insert(id, index);
            self.doc.styles.numbering.definitions.push(d);
        }
        let abstract_of: HashMap<String, String> = e
            .children_named("num")
            .filter_map(|n| {
                let abs = n.child("abstractNumId")?.attr("val")?;
                Some((n.attr("numId")?.to_string(), abs.to_string()))
            })
            .collect();
        for n in e.children_named("num") {
            if self.doc.styles.numbering.lists.len() >= MAX_LISTS {
                break;
            }
            let Some(&found) = n
                .child("abstractNumId")
                .and_then(|a| a.attr("val"))
                .and_then(|a| definitions.get(a))
            else {
                continue;
            };
            // A definition that only points at a numbering style uses the
            // definition of the list that style numbers with.
            let definition = links
                .get(&found)
                .and_then(|style| self.list_styles.get(style))
                .and_then(|num| abstract_of.get(num))
                .and_then(|a| definitions.get(a))
                .copied()
                .filter(|&d| d != found)
                .unwrap_or(found);
            let overrides = n
                .children_named("lvlOverride")
                .take(LEVELS)
                .map(|o| quill_core::numbering::LevelOverride {
                    level: o.int("ilvl").unwrap_or(0).clamp(0, 8) as u8,
                    start: o
                        .child("startOverride")
                        .and_then(|s| s.int("val"))
                        .map(|v| v.max(0)),
                    definition: o.child("lvl").map(|l| self.read_list_level(l)),
                })
                .collect();
            self.doc
                .styles
                .numbering
                .lists
                .push(quill_core::numbering::ListInstance {
                    definition,
                    overrides,
                });
            let id = self.doc.styles.numbering.lists.len() as u32;
            self.list_ids
                .insert(n.attr("numId").unwrap_or_default().to_string(), id);
        }
        // Paragraph styles that number their paragraphs, in the order of
        // styles.xml. Styles whose names differ only in case are one style
        // in Quill; when more than one of them numbers its paragraphs, the
        // last one's list is kept, so the file reads the same every time.
        for style in self.numbered_styles.clone() {
            let numbering = &self.style_nums[&style];
            let (Some(&sid), Some(&list)) = (
                self.styles.get(&style),
                self.list_ids.get(&numbering.num_id),
            ) else {
                continue;
            };
            let level = numbering
                .level
                .unwrap_or_else(|| self.style_level(list, sid));
            if let Some(st) = self.doc.styles.styles.get_mut(sid as usize) {
                st.pap.list = Some(quill_core::numbering::ListRef {
                    list,
                    level: level as u8,
                });
            }
        }
    }

    /// One level of a list (w:lvl, 17.9.6), as far as Word lets a level
    /// set its paragraph's format: indents and the number's tab.
    fn read_list_level(&mut self, l: &Element) -> quill_core::numbering::ListLevel {
        use quill_core::numbering::{LevelAlign, LevelSuffix, MAX_LEVEL_TEXT};
        let val = |name: &str| l.child(name).and_then(|c| c.attr("val"));
        let ppr = l.child("pPr");
        let ind = ppr.and_then(|p| p.child("ind"));
        let mut props = CharProps::default();
        let mut mask = 0;
        if let Some(rpr) = l.child("rPr") {
            self.apply_rpr(rpr, &mut props);
            mask = character_mask(rpr);
        }
        quill_core::numbering::ListLevel {
            // Word starts a level at 0 when it doesn't say (17.9.25).
            start: l
                .child("start")
                .and_then(|s| s.int("val"))
                .unwrap_or(0)
                .max(0),
            format: level_format(l)
                .and_then(|f| f.attr("val"))
                .unwrap_or("decimal")
                .to_string(),
            custom: level_format(l)
                .and_then(|f| f.attr("format"))
                .map(str::to_string),
            text: val("lvlText")
                .unwrap_or("")
                .chars()
                .take(MAX_LEVEL_TEXT)
                .collect(),
            restart: l
                .child("lvlRestart")
                .and_then(|r| r.int("val"))
                .map(|v| v.clamp(0, 8) as u8),
            legal: l
                .child("isLgl")
                .is_some_and(|x| !matches!(x.attr("val"), Some("0" | "false" | "off"))),
            align: match val("lvlJc") {
                Some("center") => LevelAlign::Center,
                Some("right" | "end") => LevelAlign::End,
                _ => LevelAlign::Start,
            },
            suffix: match val("suff") {
                Some("space") => LevelSuffix::Space,
                Some("nothing") => LevelSuffix::Nothing,
                _ => LevelSuffix::Tab,
            },
            left: ind
                .and_then(|i| i.int("left").or_else(|| i.int("start")))
                .unwrap_or(0),
            hanging: ind
                .and_then(|i| i.int("hanging").or_else(|| i.int("firstLine").map(|f| -f)))
                .unwrap_or(0),
            tab: ppr
                .and_then(|p| p.child("tabs"))
                .and_then(|t| {
                    t.children_named("tab")
                        .find(|t| t.attr("val") == Some("num"))
                })
                .and_then(|t| t.int("pos")),
            style: val("pStyle").and_then(|s| self.styles.get(s).copied()),
            chp: quill_core::character_styles::CharacterFormat::new(props, mask)
                .with_word(props.word),
        }
    }

    /// The level of list `list` that numbers style `style`'s paragraphs
    /// (w:pStyle), or the first.
    fn style_level(&self, list: u32, style: StyleId) -> usize {
        self.doc
            .styles
            .numbering
            .levels(list)
            .and_then(|levels| levels.iter().position(|l| l.style == Some(style)))
            .unwrap_or(0)
    }

    /// Put the paragraph in list `num` (the file's numId) at `level`, or
    /// at its style's level: with the level's left and hanging indents,
    /// except those the paragraph sets itself (`own_indent`). numId 0, or
    /// a list the file lacks, means no list, as in Word.
    pub(super) fn put_in_list(
        &mut self,
        num: &str,
        level: Option<usize>,
        style: StyleId,
        pap: &mut ParaProps,
        own_indent: (bool, bool),
    ) {
        let Some(&list) = self.list_ids.get(num) else {
            pap.list = None;
            return;
        };
        let level = level
            .unwrap_or_else(|| self.style_level(list, style))
            .min(8);
        pap.list = Some(quill_core::numbering::ListRef {
            list,
            level: level as u8,
        });
        if let Some(lvl) = self
            .doc
            .styles
            .numbering
            .levels(list)
            .and_then(|l| l.get(level).cloned())
            && (lvl.left != 0 || lvl.hanging != 0)
        {
            if !own_indent.0 {
                pap.left = lvl.left;
            }
            if !own_indent.1 {
                pap.first = -lvl.hanging;
            }
        }
    }
}
