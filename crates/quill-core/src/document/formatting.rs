//! Character and paragraph formatting, links, fonts and colors, here or
//! everywhere in the document.

use super::style_sheet::restyle_chp;
use super::text::keep_content;
use super::{Document, StoryId};
use crate::character_styles::CharacterFormat;
use crate::control::Refusal;
use crate::para::Paragraph;
use crate::props::{CharProps, FontId, ParaProps};
use crate::story::Position;
use crate::word_settings::{self, TEXT_FILL, UNDERLINE};

pub(super) fn intern(fonts: &mut Vec<String>, name: &str) -> FontId {
    if let Some(i) = fonts.iter().position(|f| f.eq_ignore_ascii_case(name)) {
        return i as FontId;
    }
    fonts.push(name.to_string());
    (fonts.len() - 1) as FontId
}

/// The most fonts a document names alternates for, as many as a .qwp file
/// keeps.
const MAX_FONT_ALTERNATES: usize = 4096;

impl Document {
    /// Font id for `name`, adding it to the font table if new.
    pub fn font_id(&mut self, name: &str) -> FontId {
        intern(&mut self.fonts, name)
    }

    /// Make the font list the `declared` ones, as a file lists them, and
    /// then the others in use. A document being read starts with this
    /// system's default font, which would otherwise join the list of each
    /// file opened here and change the file when it is saved. For a reader
    /// that has the styles and lists but no text yet. Gives the new id of
    /// each old one, for what the reader keeps itself.
    pub fn settle_imported_fonts(&mut self, declared: &[String]) -> Vec<FontId> {
        let mut used = vec![false; self.fonts.len()];
        self.each_imported_font(&mut |font| {
            if let Some(used) = used.get_mut(usize::from(*font)) {
                *used = true;
            }
        });
        let old = std::mem::take(&mut self.fonts);
        for name in declared {
            intern(&mut self.fonts, name);
        }
        let ids = old.iter().zip(used).map(|(name, used)| {
            let known = self.fonts.iter().any(|f| f.eq_ignore_ascii_case(name));
            if used || known {
                intern(&mut self.fonts, name)
            } else {
                0
            }
        });
        let ids: Vec<FontId> = ids.collect();
        self.each_imported_font(&mut |font| {
            *font = ids.get(usize::from(*font)).copied().unwrap_or(0);
        });
        ids
    }

    /// Number the fonts as in `names`, with any others after those. Two
    /// readings of a file can list the fonts its text uses in another order.
    pub fn number_fonts_as(&mut self, names: &[String]) {
        if names.starts_with(&self.fonts) || self.fonts.starts_with(names) {
            return;
        }
        let old = std::mem::replace(&mut self.fonts, names.to_vec());
        let ids: Vec<FontId> = old.iter().map(|name| self.font_id(name)).collect();
        self.each_imported_font(&mut |font| {
            *font = ids.get(usize::from(*font)).copied().unwrap_or(0);
        });
        // What text looked like before a tracked change has a font too.
        self.each_paragraph_mut(&mut |p| {
            let looks = p.runs.iter_mut().map(|run| &mut run.chp);
            for look in looks.chain([&mut p.mark_chp]) {
                let rev = crate::revision::get(look.rev);
                if rev.is_some_and(|rev| rev.formatted.is_some()) {
                    look.rev = crate::revision::update(look.rev, |rev| {
                        if let Some((_, old)) = &mut rev.formatted {
                            old.font = ids.get(usize::from(old.font)).copied().unwrap_or(0);
                        }
                    });
                }
            }
        });
    }

    /// The font of each style, list level and blank paragraph. A format that
    /// sets no font keeps 0 there, which stands for none.
    fn each_imported_font(&mut self, f: &mut impl FnMut(&mut FontId)) {
        for style in &mut self.styles.styles {
            f(&mut style.chp.font);
            // Without a linked character style, `own_chp` is not in use.
            if style.character == 0 {
                style.own_chp = style.chp;
            } else {
                f(&mut style.own_chp.font);
            }
        }
        let characters = self.styles.characters.iter_mut().map(|s| &mut s.format);
        let numbering = &mut self.styles.numbering;
        let defined = numbering.definitions.iter_mut();
        let defined = defined.flat_map(|definition| &mut definition.levels);
        let overrides = numbering.lists.iter_mut();
        let overrides = overrides.flat_map(|list| &mut list.overrides);
        let levels = defined.chain(overrides.filter_map(|o| o.definition.as_mut()));
        for format in characters.chain(levels.map(|level| &mut level.chp)) {
            if format.mask & CharacterFormat::FONT != 0 {
                f(&mut format.props.font);
            }
        }
        self.each_paragraph_mut(&mut |p| {
            p.runs.iter_mut().for_each(|run| f(&mut run.chp.font));
            f(&mut p.mark_chp.font);
        });
    }

    /// Font id for code whose file says only that it is code, as Markdown
    /// and HTML do.
    pub fn code_font_id(&mut self) -> FontId {
        if cfg!(target_os = "wasi") {
            self.web_code_font_id()
        } else {
            self.font_id("Courier New")
        }
    }

    /// Code's font in the browser version: the one of Courier New's widths
    /// that comes with the page. The desktop versions, which seldom have it,
    /// show the document's code in Courier New.
    pub fn web_code_font_id(&mut self) -> FontId {
        self.set_font_alternate("Cousine", "Courier New");
        self.font_id("Cousine")
    }

    /// Show text in `name` in `alternate` where that font is not installed,
    /// as a file says to. Empty and overlong names are left out.
    pub fn set_font_alternate(&mut self, name: &str, alternate: &str) {
        let fits = |name: &str| !name.is_empty() && name.len() <= 255;
        let key = name.to_lowercase();
        if fits(name)
            && fits(alternate)
            && (self.font_alternates.len() < MAX_FONT_ALTERNATES
                || self.font_alternates.contains_key(&key))
        {
            self.font_alternates.insert(key, alternate.to_owned());
        }
    }

    pub fn font_name(&self, id: FontId) -> &str {
        self.fonts
            .get(id as usize)
            .map(String::as_str)
            .unwrap_or("")
    }

    /// Apply `f` to the character format of `start..end`, including the
    /// marks of paragraphs the range runs past.
    pub fn format_chars(
        &mut self,
        story: StoryId,
        start: Position,
        end: Position,
        mut f: impl FnMut(&mut CharProps),
    ) {
        self.format_chars_with(story, start, end, &mut f);
    }

    // The body takes the closure as a trait object so it is built once, not
    // again for every closure a caller passes (a size saving).
    fn format_chars_with(
        &mut self,
        story: StoryId,
        start: Position,
        end: Position,
        f: &mut dyn FnMut(&mut CharProps),
    ) {
        self.change_chars(story, start, end, true, f);
    }

    /// `format_chars`, where `direct` says the change is formatting by hand
    /// that a named character style must not overwrite.
    fn change_chars(
        &mut self,
        story: StoryId,
        start: Position,
        end: Position,
        direct: bool,
        mut f: impl FnMut(&mut CharProps),
    ) {
        let (start, end) = (start.min(end), start.max(end));
        if start == end {
            return;
        }
        if let Some(why) = self.why_not_formatted(story, start, end) {
            self.refuse(why);
            return;
        }
        let by = self.tracking(story);
        let mut f = |c: &mut CharProps| {
            let before = *c;
            f(c);
            c.settle_fill(&before);
            if direct && c.character_style != 0 && before.character_style == c.character_style {
                c.direct_format |= crate::character_styles::CharacterFormat::difference(before, *c);
            }
            if let Some(by) = &by {
                Document::track_format(before, c, by);
            }
        };
        let paras = &self.story(story).paras;
        let mut new = Vec::with_capacity(end.para - start.para + 1);
        for (i, p) in paras.iter().enumerate().take(end.para + 1).skip(start.para) {
            let mut p = p.clone();
            let s = if i == start.para { start.offset } else { 0 };
            let e = if i == end.para { end.offset } else { p.len() };
            p.format_range(s, e, &mut f);
            if i < end.para {
                f(&mut p.mark_chp);
            }
            new.push(p);
        }
        // Formatting that changes nothing is not an edit (and not an undo
        // step).
        if new[..] != self.story(story).paras[start.para..=end.para] {
            self.splice(story, start.para, new.len(), new);
        }
    }

    /// Make `start..end` hyperlink `link` (a number from `crate::link`),
    /// underlined and in `color`. Link 0 removes links instead, giving
    /// the text its paragraph mark's color and underline back. Paragraph
    /// marks are never part of a link.
    pub fn set_link(
        &mut self,
        story: StoryId,
        start: Position,
        end: Position,
        link: u32,
        color: crate::props::Rgb,
    ) {
        let (start, end) = (start.min(end), start.max(end));
        if start == end {
            return;
        }
        if link != 0 && self.has_control_in(story, start, end) {
            self.refuse(Refusal::PlainText);
            return;
        }
        let hyperlink = if link != 0 {
            self.styles.find_character("Hyperlink").or_else(|| {
                let props = CharProps {
                    color,
                    underline: crate::props::Underline::Single,
                    ..Default::default()
                };
                self.add_character_style(
                    "Hyperlink",
                    CharacterFormat::new(
                        props,
                        CharacterFormat::UNDERLINE | CharacterFormat::COLOR,
                    ),
                )
            })
        } else {
            self.styles.find_character("Hyperlink")
        };
        let paras = &self.story(story).paras;
        let mut new = Vec::with_capacity(end.para - start.para + 1);
        for (i, p) in paras.iter().enumerate().take(end.para + 1).skip(start.para) {
            let mut p = p.clone();
            let s = if i == start.para { start.offset } else { 0 };
            let e = if i == end.para { end.offset } else { p.len() };
            let mark = p.mark_chp;
            p.format_range(s, e, &mut |c| {
                let before = *c;
                if link == 0 {
                    // Only linked text loses the link's look: a run that
                    // was never linked keeps its own color and underline.
                    if c.link == 0 {
                        return;
                    }
                    if hyperlink == Some(c.character_style) {
                        c.character_style = 0;
                        c.direct_format = 0;
                    }
                    c.color = mark.color;
                    c.underline = mark.underline;
                    c.word = word_settings::take(c.word, mark.word, UNDERLINE);
                    c.word = word_settings::take(c.word, mark.word, TEXT_FILL);
                } else if let Some(id) = hyperlink {
                    // Keep the previous layer's visible formatting as direct
                    // formatting when the link takes over its named slot.
                    if c.character_style != id {
                        c.character_style = 0;
                        c.direct_format = 0;
                    }
                    *c = self.styles.with_character_style(*c, mark, id);
                    if c.color != color {
                        c.color = color;
                        c.direct_format |= CharacterFormat::COLOR;
                    }
                } else {
                    c.color = color;
                    c.underline = crate::props::Underline::Single;
                }
                if link != 0 {
                    c.settle_fill(&before);
                }
                c.link = link;
            });
            new.push(p);
        }
        if new[..] != self.story(story).paras[start.para..=end.para] {
            self.splice(story, start.para, new.len(), new);
        }
    }

    /// Replace paragraphs `first..=last` with `new`, as Outline view's
    /// Move Up and Move Down do.
    pub fn replace_paragraphs(
        &mut self,
        story: StoryId,
        first: usize,
        last: usize,
        new: Vec<Paragraph>,
    ) {
        self.splice(story, first, last - first + 1, new);
    }

    /// Apply `f` to the paragraph format of paragraphs `first..=last`.
    pub fn format_paras(
        &mut self,
        story: StoryId,
        first: usize,
        last: usize,
        mut f: impl FnMut(&mut ParaProps),
    ) {
        self.format_paras_with(story, first, last, &mut f);
    }

    fn format_paras_with(
        &mut self,
        story: StoryId,
        first: usize,
        last: usize,
        f: &mut dyn FnMut(&mut ParaProps),
    ) {
        let paras = &self.story(story).paras;
        let new: Vec<Paragraph> = paras[first..=last]
            .iter()
            .map(|p| {
                let mut p = p.clone();
                f(&mut p.pap);
                p
            })
            .collect();
        if new[..] != self.story(story).paras[first..=last] {
            self.splice(story, first, new.len(), new);
        }
    }

    /// Give paragraphs `first..=last` a style the original's way: the paragraph
    /// format becomes the style's, and character formatting that matched
    /// the old style's follows the new style. Differences the user applied
    /// by hand (bold on one word, say) stay.
    pub fn apply_style(&mut self, story: StoryId, first: usize, last: usize, style: u16) {
        let new_style = self.styles.get(style).clone();
        let paras = &self.story(story).paras;
        let new: Vec<Paragraph> = paras[first..=last]
            .iter()
            .map(|p| {
                let old_style = self.styles.get(p.pap.style);
                let mut styled = p.clone();
                styled.pap = new_style.pap.clone();
                // Its place in a table stays.
                styled.pap.set_level(p.pap.level());
                // A paragraph's own list takes precedence over numbering
                // supplied by its new style.
                if styled.pap.list.is_some()
                    && p.pap.list.is_some()
                    && p.pap.list != old_style.pap.list
                {
                    styled.pap.list = p.pap.list;
                    styled.pap.left = p.pap.left;
                    styled.pap.first = p.pap.first;
                }
                let mut p = styled;
                let mut restyle = |c: &mut CharProps| {
                    let before = *c;
                    *c = restyle_chp(*c, &old_style.chp, &new_style.chp);
                    self.styles.keep_character_format(before, c, new_style.chp);
                };
                let len = p.len();
                p.format_range(0, len, &mut restyle);
                restyle(&mut p.mark_chp);
                p
            })
            .collect();
        if new[..] != self.story(story).paras[first..=last] {
            self.splice(story, first, new.len(), new);
        }
    }

    /// Revert to Style: drop hand formatting from paragraphs `first..=last`
    /// so they look exactly like their style.
    pub fn revert_to_style(&mut self, story: StoryId, first: usize, last: usize) {
        let paras = &self.story(story).paras;
        let new: Vec<Paragraph> = paras[first..=last]
            .iter()
            .map(|p| {
                let style = self.styles.get(p.pap.style);
                let mut p = p.clone();
                // How the paragraph looks goes back to the style's. What it
                // is does not change: its place in a table stays.
                let mut pap = style.pap.clone();
                pap.style = p.pap.style;
                pap.in_table = p.pap.in_table;
                pap.nest = p.pap.nest;
                p.pap = pap;
                let base = style.chp;
                let len = p.len();
                p.format_range(0, len, &mut |c| {
                    *c = keep_content(base, c);
                });
                p.mark_chp = keep_content(base, &p.mark_chp);
                p
            })
            .collect();
        if new[..] != self.story(story).paras[first..=last] {
            self.splice(story, first, new.len(), new);
        }
    }

    /// Replace Fonts: text and styles in any font of `from` take font `to`.
    /// Call it with a step open. Undo restores the text and styles of the
    /// body, notes, annotations and every section's headers and footers.
    pub fn replace_font(&mut self, from: &[u16], to: u16) {
        self.change_everywhere(CharacterFormat::FONT, |c| {
            if from.contains(&c.font) {
                c.font = to;
            }
        });
    }

    /// Every style and all the text take font `to` and size `size`. Call it
    /// with a step open.
    pub fn set_font_everywhere(&mut self, to: u16, size: u16) {
        self.change_everywhere(CharacterFormat::FONT, |c| {
            c.font = to;
            c.size = size;
        });
    }

    /// Text and styles in a font that `keep` does not name take font `to`,
    /// and the size of what changes is multiplied by `num / den`. Call it
    /// with a step open.
    pub fn replace_font_scaled(
        &mut self,
        keep: impl Fn(&str) -> bool,
        to: u16,
        num: u32,
        den: u32,
    ) {
        let change: Vec<bool> = self.fonts.iter().map(|name| !keep(name)).collect();
        self.change_everywhere(CharacterFormat::FONT, |c| {
            if change.get(usize::from(c.font)).copied().unwrap_or(false) {
                c.font = to;
                c.size = (u32::from(c.size) * num / den.max(1)).clamp(2, 3276) as u16;
            }
        });
    }

    /// Text and styles in color `from` take color `to`, as Replace Fonts
    /// does for fonts: call it with a step open.
    pub fn replace_color(&mut self, from: crate::props::Rgb, to: crate::props::Rgb) {
        self.change_everywhere(CharacterFormat::COLOR, |c| {
            if c.color == from {
                c.color = to;
            }
        });
    }

    /// Run `fix` over every style, the character styles that set `field`
    /// (its bit in a mask), and all the text, for Replace Fonts and Delete Color.
    fn change_everywhere(&mut self, field: u16, fix: impl Fn(&mut CharProps)) {
        self.record_sheet();
        let fix = |c: &mut CharProps| {
            let before = *c;
            fix(c);
            c.settle_fill(&before);
        };
        for s in &mut self.styles.styles {
            fix(&mut s.chp);
            // A linked style's own formatting comes back when it is
            // unlinked, so it changes too.
            fix(&mut s.own_chp);
        }
        for s in &mut self.styles.characters {
            if s.format.mask & field != 0 {
                fix(&mut s.format.props);
            }
        }
        for (k, story) in self.every_story() {
            self.in_header_section(k, |d| {
                let last = d.story(story).paras.len() - 1;
                let end = Position::new(last, d.story(story).paras[last].len());
                // The definitions changed above, so a styled run still
                // follows its style: this is not formatting by hand.
                d.change_chars(story, Position::new(0, 0), end, false, &fix);
            });
        }
        // The text of notes set aside for a reference that may be pasted
        // back is not in a story, so it changes here.
        for p in self.note_bank.values_mut().flatten() {
            p.runs.iter_mut().for_each(|r| fix(&mut r.chp));
            fix(&mut p.mark_chp);
        }
    }
}
