//! Style sheets. In the original, a style is a paragraph style that carries both
//! paragraph and character formatting.

use crate::props::{
    Align, CharProps, ParaProps, StyleId, TabAlign, TabLeader, TabStop, Twips, Underline,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Style {
    pub name: String,
    pub based_on: Option<StyleId>,
    /// Style for the paragraph Return makes at the end of this one.
    pub next: StyleId,
    /// Complete formatting, with `pap.style` set to this style's id.
    pub pap: ParaProps,
    pub chp: CharProps,
    /// One of the original's automatic styles (Normal, heading 1, ...).
    pub builtin: bool,
    /// A named character style this style's text takes, numbered from one;
    /// zero for none. While one is linked, `chp` is it laid over `own_chp`.
    pub character: u16,
    /// The style's own character formatting, kept while a character style
    /// is linked so that unlinking brings it back.
    pub own_chp: CharProps,
    /// Word's settings for the style that Quill has nothing for, such as
    /// whether its gallery shows it: their number in `crate::word_settings`,
    /// or zero.
    pub word: u32,
}

impl Style {
    /// The name as shown to the person. Word's automatic styles are stored
    /// in lower case ("heading 1", "toc 2") so files keep matching them, but
    /// they read as titles on screen, like Normal does.
    pub fn display_name(&self) -> String {
        if !self.builtin {
            return self.name.clone();
        }
        self.name
            .split(' ')
            .map(|word| {
                if word == "toc" {
                    return "TOC".to_string();
                }
                let mut chars = word.chars();
                match chars.next() {
                    Some(first) => first.to_uppercase().chain(chars).collect(),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The style's own character formatting: `chp` itself unless a
    /// character style is linked.
    pub fn own(&self) -> CharProps {
        if self.character == 0 {
            self.chp
        } else {
            self.own_chp
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyleSheet {
    pub characters: Vec<crate::character_styles::CharacterStyle>,
    pub styles: Vec<Style>,
    /// The document's lists. They live with the styles, as Word's numbering
    /// styles and the styles that number paragraphs tie them together, and
    /// change and undo with them.
    pub numbering: crate::numbering::Numbering,
}

/// Normal is always style 0.
pub const NORMAL: StyleId = 0;

const INCH: Twips = 1440;

impl StyleSheet {
    /// The original's automatic styles, built on a Normal that uses `font` at
    /// `size` half-points. `font_id` interns font names in the document.
    pub fn standard(font: u16, size: u16, font_id: &mut impl FnMut(&str) -> u16) -> StyleSheet {
        let normal_chp = CharProps {
            font,
            size,
            ..Default::default()
        };
        let mut sheet = StyleSheet {
            styles: Vec::new(),
            characters: Vec::new(),
            numbering: Default::default(),
        };
        add_builtin(&mut sheet, normal_chp, "Normal", None, &mut |_, _| {});
        // Heading defaults follow the original's: big headings in the system's
        // sans-serif (Helvetica on the Mac, Arial on Windows, so the face is
        // one every copy has), the rest Normal with bold, underline or italic
        // and a growing indent.
        let heading_font = font_id(crate::default_font());
        add_headings(&mut sheet, normal_chp, heading_font);
        add_header_and_footer_styles(&mut sheet, normal_chp);
        add_note_styles(&mut sheet, normal_chp);
        add_index_styles(&mut sheet, normal_chp);
        add_toc_styles(&mut sheet, normal_chp);
        let monaco = font_id("Monaco");
        add_builtin(
            &mut sheet,
            normal_chp,
            "PostScript",
            Some(NORMAL),
            &mut |_, c| {
                c.font = monaco;
                c.bold = true;
                c.hidden = true;
            },
        );
        // Headings are followed by Normal text.
        for s in &mut sheet.styles {
            if s.name.starts_with("heading ") {
                s.next = NORMAL;
            }
        }
        sheet.ensure_normal_character();
        sheet.ensure_title_styles();
        sheet
    }

    /// Add missing title styles at the end so saved style IDs stay valid.
    /// Title and Subtitle, then Caption (the line under a picture) and List
    /// Paragraph (a paragraph of a list, as Word names it); the palette
    /// shows the last two only once a document uses them.
    pub fn ensure_title_styles(&mut self) {
        for (name, size, bold, italic) in [
            ("Title", 56, true, false),
            ("Subtitle", 32, false, true),
            ("Caption", 20, false, true),
            ("List Paragraph", 0, false, false),
        ] {
            if self.find(name).is_some() || self.styles.len() >= StyleId::MAX as usize {
                continue;
            }
            let normal = self.get(NORMAL);
            let mut pap = normal.pap.clone();
            let mut props = CharProps {
                bold,
                italic,
                ..normal.chp
            };
            match name {
                "Caption" => {
                    pap.align = Align::Center;
                    pap.before = 60;
                    pap.after = 120;
                }
                // Word's List Paragraph: Normal half an inch in. A list's
                // own indents replace these on its items.
                "List Paragraph" => {
                    pap.left = 720;
                }
                _ => {
                    pap.keep_with_next = true;
                    pap.after = 120;
                }
            }
            if size > 0 {
                props.size = size;
            }
            let id = self.add(name, NORMAL, pap, props);
            self.styles[id as usize].builtin = true;
            // Return in a list starts another item; the list ends with
            // Return on an empty one.
            self.styles[id as usize].next = if name == "List Paragraph" { id } else { NORMAL };
        }
    }

    pub fn get(&self, id: StyleId) -> &Style {
        self.styles.get(id as usize).unwrap_or(&self.styles[0])
    }

    /// Base on Normal any style whose chain of based-on styles comes back
    /// to it, as a damaged file can say (a style based on itself). A
    /// writer saves only what a style changes from the one it is based
    /// on, so a style in a loop would lose its formatting. Normal itself
    /// is based on nothing.
    pub fn break_based_on_loops(&mut self) {
        if let Some(normal) = self.styles.first_mut() {
            normal.based_on = None;
        }
        for id in 1..self.styles.len() {
            let mut seen = vec![false; self.styles.len()];
            let mut at = id;
            while let Some(next) = self.styles[at].based_on.map(usize::from) {
                if next == id || next >= self.styles.len() || seen[next] {
                    if next == id || next >= self.styles.len() {
                        self.styles[at].based_on = Some(NORMAL);
                    }
                    break;
                }
                seen[next] = true;
                at = next;
            }
        }
    }

    /// A paragraph style's own formatting includes its Normal baseline.
    /// A custom character style is an additional layer over that formatting.
    pub fn linked_chp(&self, own: CharProps, character: u16) -> CharProps {
        match self.character(character) {
            Some(c) if !c.is_normal() => c.format.resolved(own),
            _ => own,
        }
    }

    pub fn find(&self, name: &str) -> Option<StyleId> {
        self.styles
            .iter()
            .position(|s| s.name.eq_ignore_ascii_case(name))
            .map(|i| i as StyleId)
    }

    /// Outline level of a heading style (1-9), if it is one.
    pub fn heading_level(&self, id: StyleId) -> Option<u8> {
        heading_level_of(&self.get(id).name)
    }

    /// Whether style `id` is a heading or is based on one.
    pub fn in_outline(&self, id: StyleId) -> bool {
        let mut at = Some(id);
        // Styles are never based on each other in a ring for long: a reader
        // breaks one, but may ask this before it has.
        for _ in 0..self.styles.len() {
            let Some(id) = at else {
                return false;
            };
            if self.heading_level(id).is_some() {
                return true;
            }
            at = self.get(id).based_on;
        }
        false
    }

    /// Level of a table-of-contents style (1-9), if it is one.
    pub fn toc_level(&self, id: StyleId) -> Option<u8> {
        numbered_level(&self.get(id).name, "toc")
    }

    /// Add a new user style and return its id.
    pub fn add(
        &mut self,
        name: &str,
        based_on: StyleId,
        pap: ParaProps,
        chp: CharProps,
    ) -> StyleId {
        let id = self.styles.len() as StyleId;
        let mut pap = pap;
        pap.style = id;
        let character = self.normal_character();
        self.styles.push(Style {
            name: name.to_string(),
            based_on: Some(based_on),
            next: id,
            pap,
            chp,
            builtin: false,
            character,
            own_chp: chp,
            word: 0,
        });
        id
    }
}

/// Add a built-in style to `sheet`, based on `based_on`, or on bare
/// paragraph props and `normal_chp` when it is None (for Normal itself).
fn add_builtin(
    sheet: &mut StyleSheet,
    normal_chp: CharProps,
    name: &str,
    based_on: Option<StyleId>,
    f: &mut dyn FnMut(&mut ParaProps, &mut CharProps),
) -> StyleId {
    let id = sheet.styles.len() as StyleId;
    let (mut pap, mut chp) = match based_on {
        Some(b) => (
            sheet.styles[b as usize].pap.clone(),
            sheet.styles[b as usize].chp,
        ),
        None => (ParaProps::default(), normal_chp),
    };
    pap.style = id;
    f(&mut pap, &mut chp);
    sheet.styles.push(Style {
        name: name.to_string(),
        based_on,
        next: id,
        pap,
        chp,
        builtin: true,
        character: 0,
        own_chp: chp,
        word: 0,
    });
    id
}

fn add_headings(sheet: &mut StyleSheet, normal_chp: CharProps, heading_font: u16) {
    for level in 1..=9u16 {
        add_builtin(
            sheet,
            normal_chp,
            &format!("heading {level}"),
            Some(NORMAL),
            &mut |p, c| {
                match level {
                    1 => {
                        c.font = heading_font;
                        c.bold = true;
                        c.underline = Underline::Single;
                        p.before = 240;
                    }
                    2 => {
                        c.font = heading_font;
                        c.bold = true;
                        p.before = 120;
                    }
                    3 => {
                        c.bold = true;
                        p.left = INCH / 4;
                    }
                    4 => {
                        c.underline = Underline::Single;
                        p.left = INCH / 4;
                    }
                    5 => {
                        c.bold = true;
                        p.left = INCH / 2;
                    }
                    6 => {
                        c.underline = Underline::Single;
                        p.left = INCH / 2;
                    }
                    _ => {
                        c.italic = true;
                        p.left = INCH / 2;
                    }
                }
                p.keep_with_next = true;
            },
        );
    }
}

fn add_header_and_footer_styles(sheet: &mut StyleSheet, normal_chp: CharProps) {
    let center_right = |p: &mut ParaProps| {
        p.set_tab(TabStop {
            pos: 3 * INCH,
            align: TabAlign::Center,
            leader: TabLeader::None,
            ..Default::default()
        });
        p.set_tab(TabStop {
            pos: 6 * INCH,
            align: TabAlign::Right,
            leader: TabLeader::None,
            ..Default::default()
        });
    };
    add_builtin(sheet, normal_chp, "header", Some(NORMAL), &mut |p, _| {
        center_right(p)
    });
    add_builtin(sheet, normal_chp, "footer", Some(NORMAL), &mut |p, _| {
        center_right(p)
    });
}

fn add_note_styles(sheet: &mut StyleSheet, normal_chp: CharProps) {
    add_builtin(
        sheet,
        normal_chp,
        "footnote text",
        Some(NORMAL),
        &mut |_, c| c.size = 20,
    );
    add_builtin(
        sheet,
        normal_chp,
        "footnote reference",
        Some(NORMAL),
        &mut |_, c| {
            c.size = 18;
            c.position = 60;
        },
    );
    add_builtin(
        sheet,
        normal_chp,
        "page number",
        Some(NORMAL),
        &mut |_, _| {},
    );
    add_builtin(
        sheet,
        normal_chp,
        "line number",
        Some(NORMAL),
        &mut |_, _| {},
    );
}

fn add_index_styles(sheet: &mut StyleSheet, normal_chp: CharProps) {
    for level in 1..=7 {
        add_builtin(
            sheet,
            normal_chp,
            &format!("index {level}"),
            Some(NORMAL),
            &mut |p, _| {
                p.left = (level - 1) * INCH / 4;
            },
        );
    }
}

fn add_toc_styles(sheet: &mut StyleSheet, normal_chp: CharProps) {
    for level in 1..=9 {
        add_builtin(
            sheet,
            normal_chp,
            &format!("toc {level}"),
            Some(NORMAL),
            &mut |p, _| {
                p.left = (level - 1) * INCH / 4;
                p.right = INCH / 2;
                p.set_tab(TabStop {
                    pos: 6 * INCH,
                    align: TabAlign::Right,
                    leader: TabLeader::Dots,
                    ..Default::default()
                });
            },
        );
    }
}

/// The outline level (1-9) a style named `name` stands for, if it is a
/// heading style.
pub fn heading_level_of(name: &str) -> Option<u8> {
    numbered_level(name, "heading")
}

fn numbered_level(name: &str, kind: &str) -> Option<u8> {
    let (prefix, number) = name.rsplit_once(' ')?;
    if !prefix.eq_ignore_ascii_case(kind) {
        return None;
    }
    number.parse().ok().filter(|n| (1..=9).contains(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet() -> StyleSheet {
        let mut names = vec!["New York".to_string()];
        StyleSheet::standard(0, 24, &mut |n| {
            if let Some(i) = names.iter().position(|x| x == n) {
                return i as u16;
            }
            names.push(n.to_string());
            (names.len() - 1) as u16
        })
    }

    #[test]
    fn based_on_loops_are_broken_at_normal() {
        let mut s = sheet();
        let n = s.styles.len() as StyleId;
        for _ in 0..5 {
            let copy = s.styles[1].clone();
            s.styles.push(copy);
        }
        let (alone, a, b, feeder, fine) = (n, n + 1, n + 2, n + 3, n + 4);
        s.styles[alone as usize].based_on = Some(alone);
        s.styles[a as usize].based_on = Some(b);
        s.styles[b as usize].based_on = Some(a);
        s.styles[feeder as usize].based_on = Some(a);
        s.styles[fine as usize].based_on = Some(1);
        s.styles[0].based_on = Some(1);
        s.break_based_on_loops();
        assert_eq!(s.get(alone).based_on, Some(NORMAL));
        // One link of the loop is cut; the rest keeps its base.
        assert_eq!(s.get(a).based_on, Some(b));
        assert_eq!(s.get(b).based_on, Some(NORMAL));
        assert_eq!(s.get(feeder).based_on, Some(a));
        assert_eq!(s.get(fine).based_on, Some(1));
        assert_eq!(s.get(NORMAL).based_on, None);
    }

    #[test]
    fn has_standard_automatic_styles() {
        let s = sheet();
        for name in [
            "Normal",
            "heading 1",
            "heading 9",
            "header",
            "footer",
            "footnote text",
            "footnote reference",
            "index 7",
            "toc 9",
            "line number",
            "page number",
            "PostScript",
            "Title",
            "Subtitle",
            "Caption",
            "List Paragraph",
        ] {
            assert!(s.find(name).is_some(), "missing {name}");
        }
        assert_eq!(s.find("Normal"), Some(NORMAL));
        assert_eq!(s.styles.len(), 1 + 9 + 2 + 2 + 2 + 7 + 9 + 1 + 2 + 2);
    }

    #[test]
    fn styles_know_their_own_id() {
        let s = sheet();
        for (i, style) in s.styles.iter().enumerate() {
            assert_eq!(style.pap.style as usize, i);
        }
    }

    #[test]
    fn header_has_center_and_right_tabs() {
        let s = sheet();
        let h = s.get(s.find("header").unwrap());
        let tabs: Vec<_> = h.pap.tabs.iter().map(|t| (t.pos, t.align)).collect();
        assert_eq!(tabs, [(4320, TabAlign::Center), (8640, TabAlign::Right)]);
    }

    #[test]
    fn numbered_styles_accept_case_variations_and_only_supported_levels() {
        let mut s = sheet();
        for level in 1..=9 {
            let heading = s.find(&format!("heading {level}")).unwrap();
            let toc = s.find(&format!("toc {level}")).unwrap();
            s.styles[heading as usize].name = format!("Heading {level}");
            s.styles[toc as usize].name = format!("TOC {level}");
            assert_eq!(s.heading_level(heading), Some(level));
            assert_eq!(s.toc_level(toc), Some(level));
        }
        let toc = s.find("toc 6").unwrap();
        for name in ["TOC 0", "TOC 10", "TOC notes"] {
            s.styles[toc as usize].name = name.into();
            assert_eq!(s.toc_level(toc), None);
        }
    }

    #[test]
    fn heading_levels() {
        let s = sheet();
        assert_eq!(s.heading_level(s.find("heading 3").unwrap()), Some(3));
        assert_eq!(s.heading_level(NORMAL), None);
        assert_eq!(s.get(s.find("heading 1").unwrap()).next, NORMAL);
    }

    #[test]
    fn automatic_styles_show_in_title_case_but_keep_their_stored_names() {
        let s = sheet();
        let name = |stored: &str| s.get(s.find(stored).unwrap()).display_name();
        assert_eq!(name("heading 1"), "Heading 1");
        assert_eq!(name("toc 2"), "TOC 2");
        assert_eq!(name("footnote text"), "Footnote Text");
        assert_eq!(name("Normal"), "Normal");
        assert_eq!(s.get(s.find("heading 1").unwrap()).name, "heading 1");
    }
}
