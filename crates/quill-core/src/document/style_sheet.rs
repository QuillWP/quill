//! Changing the style sheet: adding, renaming, redefining and deleting
//! paragraph styles, and carrying the change to the text that uses them.

use super::{Document, StoryId};
use crate::para::Paragraph;
use crate::props::{CharProps, ParaProps, StyleId};
use crate::styles::StyleSheet;
use crate::word_settings;

/// Move a paragraph format from one style to another, keeping anything
/// that differs from the old style.
fn restyle_pap(p: &ParaProps, old: &ParaProps, new: &ParaProps) -> ParaProps {
    macro_rules! carry {
        ($out:ident, $($field:ident),*) => {
            // Names every field, so that a new one has to be put in one of
            // the two lists. These are not carried one by one: some are
            // below, and the rest are where the paragraph is and which style
            // it has, which do not come from that style.
            let ParaProps {
                $($field: _,)*
                before: _,
                before_is_auto: _,
                after: _,
                after_is_auto: _,
                word: _,
                style: _,
                in_table: _,
                nest: _,
                list_back: _,
            } = p;
            $( if p.$field == old.$field { $out.$field = new.$field.clone(); } )*
        };
    }
    let mut out = p.clone();
    carry!(
        out,
        align,
        left,
        right,
        first,
        contextual_spacing,
        line,
        tabs,
        page_break_before,
        keep_with_next,
        keep_together,
        widow_control,
        suppress_line_numbers,
        borders,
        shading_color,
        frame,
        list
    );
    // A length and whether it is Word's automatic one are one setting: the
    // same length set by hand is another.
    if (p.before, p.auto_before()) == (old.before, old.auto_before()) {
        (out.before, out.before_is_auto) = (new.before, new.before_is_auto);
    }
    if (p.after, p.auto_after()) == (old.after, old.auto_after()) {
        (out.after, out.after_is_auto) = (new.after, new.after_is_auto);
    }
    // Indents on an explicit list (or a paragraph removed from the
    // style's list) belong to that override when the style changes lists.
    if p.list != old.list && old.list != new.list {
        out.left = p.left;
        out.first = p.first;
    }
    out.word = word_settings::carry(p.word, old.word, new.word);
    out
}

/// Move a character format from one style to another, keeping anything
/// that differs from the old style (hand formatting).
pub(super) fn restyle_chp(c: CharProps, old: &CharProps, new: &CharProps) -> CharProps {
    macro_rules! carry {
        ($out:ident, $($field:ident),*) => {
            $( if c.$field == old.$field { $out.$field = new.$field; } )*
        };
    }
    let mut out = c;
    carry!(
        out, font, size, bold, italic, underline, strike, small_caps, all_caps, hidden, color,
        position, spacing, script, highlight
    );
    out.word = word_settings::carry(c.word, old.word, new.word);
    out
}

impl Document {
    /// Define a new style, as the Style dialog's Define does. `next` is the
    /// style for the paragraph after; None means the style itself.
    pub fn add_style(
        &mut self,
        name: &str,
        based_on: StyleId,
        next: Option<StyleId>,
        pap: ParaProps,
        chp: CharProps,
    ) -> StyleId {
        self.record_sheet();
        let id = self.styles.add(name, based_on, pap, chp);
        self.styles.styles[id as usize].next = next.unwrap_or(id);
        id
    }

    /// Change a style's name, Based On and Next Style.
    pub fn rename_style(
        &mut self,
        id: StyleId,
        name: &str,
        based_on: Option<StyleId>,
        next: StyleId,
    ) {
        let st = self.styles.get(id);
        if st.name == name && st.based_on == based_on && st.next == next {
            return;
        }
        self.record_sheet();
        let st = &mut self.styles.styles[id as usize];
        // Automatic styles keep their names.
        if !st.builtin {
            st.name = name.to_string();
        }
        // Normal is based on nothing, and nothing is based on itself.
        st.based_on = if id == 0 {
            None
        } else {
            based_on.filter(|&b| b != id)
        };
        st.next = next;
    }

    /// Give a style new formatting. Paragraphs in the style, and styles
    /// based on it, follow, keeping whatever they set differently.
    /// Give style `id` new formatting. `chp` is the style's own character
    /// formatting; a linked character style stays linked and is laid over it.
    pub fn redefine_style(&mut self, id: StyleId, pap: ParaProps, chp: CharProps) {
        self.record_sheet();
        self.redefine(id, pap, chp, Some(0));
    }

    /// Redefine style `id` and link it to character style `character`, or
    /// return it to Normal with zero. `own` is the style's own character formatting.
    pub fn redefine_style_linked(
        &mut self,
        id: StyleId,
        pap: ParaProps,
        own: CharProps,
        character: u16,
    ) {
        if id as usize >= self.styles.styles.len() {
            return;
        }
        self.record_sheet();
        let character = if self.styles.character(character).is_some() {
            character
        } else {
            self.styles.normal_character()
        };
        self.styles.styles[id as usize].character = character;
        self.redefine(id, pap, own, Some(0));
    }

    /// Bring the paragraph styles linked to character style `character` up to
    /// date after it changed.
    pub(crate) fn relink_paragraph_styles(
        &mut self,
        character: u16,
        old: crate::character_styles::CharacterStyle,
    ) {
        let normal = old.is_normal();
        let defaults = CharProps::default();
        let before = old.format.resolved(defaults);
        let after = self
            .styles
            .character(character)
            .unwrap()
            .format
            .resolved(defaults);
        for k in 0..self.styles.styles.len() as StyleId {
            let s = self.styles.get(k);
            if s.character == character {
                let (pap, own) = (s.pap.clone(), s.own());
                if normal {
                    // Each linked paragraph style inherits Normal directly.
                    self.redefine(k, pap, restyle_chp(own, &before, &after), None);
                } else {
                    self.redefine(k, pap, own, Some(0));
                }
            }
        }
    }

    fn redefine(&mut self, id: StyleId, pap: ParaProps, mut own: CharProps, depth: Option<u8>) {
        let old = self.styles.get(id).clone();
        own.settle_fill(&old.own());
        let mut pap = pap;
        pap.style = id;
        let chp = self.styles.linked_chp(own, old.character);
        let st = &mut self.styles.styles[id as usize];
        st.pap = pap.clone();
        st.own_chp = own;
        st.chp = chp;
        if old.pap.list != pap.list {
            let numbering = &mut self.styles.numbering;
            if let Some(level) = old
                .pap
                .list
                .and_then(|list| numbering.level_for_style(list))
                && level.style == Some(id)
            {
                level.style = None;
            }
            if let Some(level) = pap.list.and_then(|list| numbering.level_for_style(list))
                && level.style.is_none()
            {
                level.style = Some(id);
            }
        }
        // Restyle the paragraphs, in every story.
        let restyle = |styles: &StyleSheet, p: &mut Paragraph| {
            p.pap = restyle_pap(&p.pap, &old.pap, &pap);
            let len = p.len();
            p.format_range(0, len, &mut |c| {
                let before = *c;
                *c = restyle_chp(*c, &old.chp, &chp);
                styles.keep_character_format(before, c, chp);
            });
            let before = p.mark_chp;
            p.mark_chp = restyle_chp(p.mark_chp, &old.chp, &chp);
            styles.keep_character_format(before, &mut p.mark_chp, chp);
        };
        for (k, story) in self.every_story() {
            self.in_header_section(k, |d| {
                for i in 0..d.story(story).paras.len() {
                    if d.story(story).paras[i].pap.style != id {
                        continue;
                    }
                    let mut p = d.story(story).paras[i].clone();
                    restyle(&d.styles, &mut p);
                    if p != d.story(story).paras[i] {
                        d.splice(story, i, 1, vec![p]);
                    }
                }
            });
        }
        for p in self.note_bank.values_mut().flatten() {
            if p.pap.style == id {
                restyle(&self.styles, p);
            }
        }
        // Styles based on this one inherit the change.
        let Some(depth) = depth.filter(|&depth| depth <= 8) else {
            return;
        };
        let derived: Vec<StyleId> = (0..self.styles.styles.len() as StyleId)
            .filter(|&k| k != id && self.styles.get(k).based_on == Some(id))
            .collect();
        for k in derived {
            let s = self.styles.get(k).clone();
            let dp = restyle_pap(&s.pap, &old.pap, &pap);
            // A based-on style follows what this one now looks like.
            let dc = restyle_chp(s.own(), &old.chp, &chp);
            self.redefine(k, dp, dc, Some(depth + 1));
        }
    }

    /// How many paragraphs have style `id`, in every story and in the notes
    /// set aside for deleted references. A note, comment, header or footer
    /// story that is only its one empty paragraph is not counted: it is
    /// there whether or not the document has any.
    pub fn style_uses(&self, id: StyleId) -> usize {
        let count = |paras: &[Paragraph]| paras.iter().filter(|p| p.pap.style == id).count();
        let stories: usize = self
            .every_story()
            .into_iter()
            .map(|(k, story)| {
                let paras = match story {
                    StoryId::Main | StoryId::Notes | StoryId::Annotations => {
                        &self.story(story).paras
                    }
                    _ => &self.header_story(k, story).paras,
                };
                let unused = story != StoryId::Main
                    && matches!(paras.as_slice(), [only] if only.text.is_empty());
                if unused { 0 } else { count(paras) }
            })
            .sum();
        stories + self.note_bank.values().map(|p| count(p)).sum::<usize>()
    }

    /// Delete a style the user defined. Its paragraphs go back to Normal,
    /// in every story: the numbers of the styles after it move down by one,
    /// so a paragraph left alone anywhere would take another style.
    pub fn delete_style(&mut self, id: StyleId) {
        self.delete_style_replacing(id, 0);
    }

    /// Delete a style the user defined, giving its paragraphs style `with`
    /// instead (Normal when `with` is the style itself or not a style).
    pub fn delete_style_replacing(&mut self, id: StyleId, with: StyleId) {
        if id == 0 || self.styles.get(id).builtin || id as usize >= self.styles.styles.len() {
            return;
        }
        let with = if with == id || with as usize >= self.styles.styles.len() {
            0
        } else {
            with
        };
        let stories = self.every_story();
        for &(k, story) in &stories {
            self.in_header_section(k, |d| {
                // apply_style one paragraph at a time keeps hand formatting.
                for i in 0..d.story(story).paras.len() {
                    if d.story(story).paras[i].pap.style == id {
                        d.apply_style(story, i, i, with);
                    }
                }
            });
        }
        self.record_sheet();
        let gone = self.styles.styles.remove(id as usize);
        let fix = |s: StyleId| if s > id { s - 1 } else { s };
        let fix_level = |level: &mut crate::numbering::ListLevel| {
            level.style = level.style.filter(|&style| style != id).map(fix);
        };
        for definition in &mut self.styles.numbering.definitions {
            definition.levels.iter_mut().for_each(fix_level);
        }
        for list in &mut self.styles.numbering.lists {
            for level in list
                .overrides
                .iter_mut()
                .filter_map(|o| o.definition.as_mut())
            {
                fix_level(level);
            }
        }
        // A list item remembers the style it goes back to when its list
        // ends: the replacement for the deleted one, else its new number.
        let fix_back = |s: StyleId| if s == id { fix(with) } else { fix(s) };
        for (k, st) in self.styles.styles.iter_mut().enumerate() {
            st.based_on = st
                .based_on
                .map(|b| {
                    if b == id {
                        gone.based_on.unwrap_or(0)
                    } else {
                        b
                    }
                })
                .map(fix);
            st.next = if st.next == id {
                k as StyleId
            } else {
                fix(st.next)
            };
            st.pap.style = k as StyleId;
        }
        for &(k, story) in &stories {
            self.in_header_section(k, |d| {
                for i in 0..d.story(story).paras.len() {
                    let pap = &d.story(story).paras[i].pap;
                    let (s, back) = (pap.style, pap.list_back);
                    if s > id || fix_back(back) != back {
                        let mut p = d.story(story).paras[i].clone();
                        p.pap.style = fix(s);
                        p.pap.list_back = fix_back(back);
                        d.splice(story, i, 1, vec![p]);
                    }
                }
            });
        }
        // The notes set aside for references that were deleted are not in
        // a story.
        let move_down = |p: &mut Paragraph| {
            if p.pap.style == id {
                p.pap.style = fix(with);
            } else {
                p.pap.style = fix(p.pap.style);
            }
            p.pap.list_back = fix_back(p.pap.list_back);
        };
        self.note_bank
            .values_mut()
            .flat_map(|paras| paras.iter_mut())
            .for_each(move_down);
    }
}
