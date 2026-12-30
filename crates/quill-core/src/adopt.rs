//! Text from another document, made this one's: a run names its font,
//! styles, list, picture and note by number, and each document numbers its
//! own. Pasting and Mail Merge's INCLUDE both come through here.

use crate::numbering::ListRef;
use crate::para::Paragraph;
use crate::props::CharProps;
use crate::styles::StyleSheet;
use crate::{Document, Fragment, StoryId};
use std::collections::{BTreeMap, BTreeSet};

/// Every paragraph a fragment carries: its own, its notes', and the headers
/// and footers that come with the section breaks in it.
pub fn each_para(fragment: &mut Fragment, f: &mut impl FnMut(&mut Paragraph)) {
    for p in fragment
        .paras
        .iter_mut()
        .chain(fragment.notes.iter_mut().flat_map(|note| &mut note.paras))
    {
        if let Some(headers) = p.section.as_mut().and_then(|s| s.headers.as_mut()) {
            for story in std::sync::Arc::make_mut(headers) {
                story.paras.iter_mut().for_each(&mut *f);
            }
        }
        f(p);
    }
}

impl Document {
    /// Renumber the fonts, styles and lists in `fragment`, which came from
    /// a document with these `font_names` and styles, adding what this one
    /// lacks. Existing styles are never overwritten; conflicting names
    /// receive a reusable Pasted variant.
    pub fn adopt_formats(
        &mut self,
        mut fragment: Fragment,
        font_names: &[String],
        sheet: &StyleSheet,
    ) -> Fragment {
        let fonts: Vec<_> = font_names.iter().map(|name| self.font_id(name)).collect();
        let font = |chp: &mut CharProps| {
            chp.font = fonts.get(chp.font as usize).copied().unwrap_or(0);
        };
        let mut used = BTreeSet::new();
        let mut character_ids = BTreeSet::new();
        each_para(&mut fragment, &mut |p| {
            used.insert(p.pap.style);
            // The style a list item goes back to when its list ends comes
            // along too, so it means the same style here.
            if p.pap.list_back != 0 {
                used.insert(p.pap.list_back);
            }
            for c in p.runs.iter().map(|r| &r.chp).chain([&p.mark_chp]) {
                character_ids.insert(c.character_style);
            }
        });
        let mut characters = BTreeMap::new();
        for id in character_ids {
            let Some(source) = sheet.character(id) else {
                continue;
            };
            let mapped = self.import_character_style(source, font_names, true);
            characters.insert(id, mapped);
        }
        // Lists: the same document's mean the same here; another's are
        // copied in, each used one once.
        let same_lists = sheet.numbering == self.styles.numbering;
        let mut lists: BTreeMap<u32, Option<u32>> = BTreeMap::new();
        if !same_lists {
            let mut used_lists = BTreeSet::new();
            each_para(&mut fragment, &mut |p| {
                used_lists.extend(p.pap.list.map(|r| r.list));
            });
            // And those of the styles they bring.
            used_lists.extend(
                used.iter()
                    .filter_map(|&s| sheet.get(s).pap.list.map(|r| r.list)),
            );
            for id in used_lists {
                lists.insert(id, self.import_list(&sheet.numbering, id));
            }
        }
        let map_list = |r: Option<ListRef>| {
            if same_lists {
                return r;
            }
            let r = r?;
            Some(ListRef {
                list: lists.get(&r.list).copied().flatten()?,
                ..r
            })
        };
        let mut styles = BTreeMap::new();
        for id in used {
            let source = sheet.get(id);
            let mut pap = source.pap.clone();
            pap.style = 0;
            pap.list = map_list(pap.list);
            let mut chp = source.chp;
            font(&mut chp);
            let mut name = source.name.clone();
            let mut suffix = 0;
            let mapped = loop {
                if let Some(existing) = self.styles.find(&name) {
                    let other = self.styles.get(existing);
                    let mut other_pap = other.pap.clone();
                    other_pap.style = 0;
                    // Settings only Word uses do not make it another style.
                    other_pap.word = pap.word;
                    let other_chp = CharProps {
                        word: chp.word,
                        ..other.chp
                    };
                    if other_pap == pap && other_chp == chp {
                        break existing;
                    }
                    suffix += 1;
                    name = if suffix == 1 {
                        format!("{} (Pasted)", source.name)
                    } else {
                        format!("{} (Pasted {suffix})", source.name)
                    };
                } else if self.styles.styles.len() < u16::MAX as usize {
                    break self.add_style(&name, 0, None, pap, chp);
                } else {
                    break 0;
                }
            };
            styles.insert(id, mapped);
        }
        each_para(&mut fragment, &mut |p| {
            p.pap.style = styles.get(&p.pap.style).copied().unwrap_or(0);
            p.pap.list_back = styles.get(&p.pap.list_back).copied().unwrap_or(0);
            p.pap.list = map_list(p.pap.list);
            let mut remap = |c: &mut CharProps| {
                font(c);
                c.character_style = characters.get(&c.character_style).copied().unwrap_or(0);
                if c.character_style == 0 {
                    c.direct_format = 0;
                }
            };
            remap(&mut p.mark_chp);
            // Two fonts can arrive as one, so runs may need to merge.
            let len = p.len();
            p.format_range(0, len, &mut remap);
        });
        fragment
    }

    /// All of `source`'s text as paragraphs of this document, with the
    /// pictures, notes, comments and citations it names added here. The
    /// notes join the notes' story at the next `reconcile`.
    pub(crate) fn adopt_document(&mut self, source: &Document) -> Vec<Paragraph> {
        let mut fragment = source.with_objects(Fragment {
            paras: source.main.paras.clone(),
            ends_with_mark: true,
            to_end: true,
            ..Fragment::default()
        });
        // A bibliography is made from its own document's sources, so here
        // it is ordinary text, as it is when pasted.
        for p in &mut fragment.paras {
            p.bibliography_entry = false;
        }
        let fragment = self.adopt_formats(fragment, &source.fonts, &source.styles);
        let (mut fragment, notes) = self
            .remap_fragment(StoryId::Main, &fragment)
            .unwrap_or_else(|| (fragment, Default::default()));
        // The text a comment is about names the comment too.
        for p in &mut fragment.paras {
            let len = p.len();
            p.format_range(0, len, &mut |c| {
                c.comment = notes.get(&c.comment).copied().unwrap_or(0);
            });
            let mark = &mut p.mark_chp.comment;
            *mark = notes.get(mark).copied().unwrap_or(0);
        }
        fragment.paras
    }
}
