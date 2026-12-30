//! Styles: the automatic and named styles, the fonts they name, and
//! how a paragraph or span takes them.

use super::formatting::percent;
use super::{Reader, length};
use crate::report as notes;
use crate::xml::Element;
use quill_core::character_styles::{CharacterFormat, CharacterNames};
use quill_core::props::{CharProps, ParaProps, StyleId};
use std::collections::HashMap;

/// The styles a document defines, by family and name, and its fonts.
#[derive(Default)]
pub(super) struct Styles<'a> {
    pub(super) fonts: HashMap<&'a str, String>,
    /// Fonts and the one to show each in where it is missing.
    pub(super) font_alternates: Vec<(String, String)>,
    named: HashMap<(&'a str, &'a str), &'a Element>,
    defaults: HashMap<&'a str, &'a Element>,
    /// Automatic styles of the body (content.xml) and of the master pages
    /// (styles.xml); the same name can mean different styles in each.
    pub(super) body_auto: HashMap<(&'a str, &'a str), &'a Element>,
    pub(super) master_auto: HashMap<(&'a str, &'a str), &'a Element>,
    pub(super) body_lists: HashMap<&'a str, &'a Element>,
    pub(super) master_lists: HashMap<&'a str, &'a Element>,
    named_lists: HashMap<&'a str, &'a Element>,
    pub(super) page_layouts: HashMap<&'a str, &'a Element>,
    pub(super) master_pages: Vec<&'a Element>,
    pub(super) outline: Option<&'a Element>,
    pub(super) notes_config: Vec<&'a Element>,
}

impl<'a> Styles<'a> {
    pub(super) fn add_fonts(&mut self, root: &'a Element) {
        for decls in root.children_named("font-face-decls") {
            for f in decls.children_named("font-face") {
                if let (Some(name), Some(family)) = (f.attr("name"), f.attr("font-family")) {
                    let mut families = families(family);
                    let first = families.next().unwrap_or_default();
                    if let Some(next) = families.next().filter(|f| !is_generic_family(f)) {
                        self.font_alternates.push((first.clone(), next));
                    }
                    self.fonts.insert(name, first);
                }
            }
        }
    }

    pub(super) fn add_automatic(&mut self, root: &'a Element, master: bool) {
        for auto in root.children_named("automatic-styles") {
            for s in auto.elements() {
                let Some(name) = s.attr("name") else {
                    continue;
                };
                match s.name.as_str() {
                    "style" => {
                        let family = s.attr("family").unwrap_or("paragraph");
                        if master {
                            self.master_auto.insert((family, name), s);
                        } else {
                            self.body_auto.insert((family, name), s);
                        }
                    }
                    "list-style" => {
                        if master {
                            self.master_lists.insert(name, s);
                        } else {
                            self.body_lists.insert(name, s);
                        }
                    }
                    "page-layout" => {
                        self.page_layouts.insert(name, s);
                    }
                    _ => {}
                }
            }
        }
    }

    pub(super) fn add_named(&mut self, root: &'a Element) {
        for styles in root.children_named("styles") {
            for s in styles.elements() {
                match s.name.as_str() {
                    "style" => {
                        if let Some(name) = s.attr("name") {
                            let family = s.attr("family").unwrap_or("paragraph");
                            self.named.insert((family, name), s);
                        }
                    }
                    "default-style" => {
                        self.defaults
                            .insert(s.attr("family").unwrap_or("paragraph"), s);
                    }
                    "list-style" => {
                        if let Some(name) = s.attr("name") {
                            self.named_lists.insert(name, s);
                        }
                    }
                    "outline-style" => self.outline = Some(s),
                    "notes-configuration" => self.notes_config.push(s),
                    _ => {}
                }
            }
        }
        for masters in root.children_named("master-styles") {
            self.master_pages
                .extend(masters.children_named("master-page"));
        }
    }
}

/// The character properties a text-properties element states, as a
/// character style's mask (see `CharacterFormat`).
pub(super) fn stated(e: &Element) -> u16 {
    let has = |names: &[&str]| names.iter().any(|n| e.attr(n).is_some());
    let mut mask = 0;
    for (bit, names) in [
        (CharacterFormat::FONT, &["font-name", "font-family"][..]),
        (CharacterFormat::SIZE, &["font-size"][..]),
        (CharacterFormat::BOLD, &["font-weight"][..]),
        (CharacterFormat::ITALIC, &["font-style"][..]),
        (CharacterFormat::UNDERLINE, &["text-underline-style"][..]),
        (CharacterFormat::STRIKE, &["text-line-through-style"][..]),
        (CharacterFormat::SMALL_CAPS, &["font-variant"][..]),
        (CharacterFormat::ALL_CAPS, &["text-transform"][..]),
        (CharacterFormat::HIDDEN, &["display"][..]),
        (
            CharacterFormat::COLOR,
            &["color", "use-window-font-color"][..],
        ),
        (CharacterFormat::SPACING, &["letter-spacing"][..]),
        (CharacterFormat::HIGHLIGHT, &["background-color"][..]),
    ] {
        if has(names) {
            mask |= bit;
        }
    }
    if let Some(v) = e.attr("text-position") {
        mask |= match script_of(v) {
            (_, quill_core::Script::None) => CharacterFormat::POSITION,
            _ => CharacterFormat::SCRIPT,
        };
    }
    mask
}

/// What an ODT text-position says: a superscript or subscript ("super",
/// "sub", or a shift with a smaller size, as LibreOffice writes one with
/// its own amounts), or else a shift by hand, in percent of the size,
/// which comes back with the script as the part not explained by it.
pub(super) fn script_of(v: &str) -> (f64, quill_core::Script) {
    let mut words = v.split_whitespace();
    let first = words.next().unwrap_or("0%");
    let scale = words.next().and_then(percent).unwrap_or(100.0);
    match first {
        "super" => (0.0, quill_core::Script::Super),
        "sub" => (0.0, quill_core::Script::Sub),
        w => {
            let raise = percent(w).unwrap_or(0.0);
            if raise != 0.0 && scale < 100.0 {
                let script = if raise > 0.0 {
                    quill_core::Script::Super
                } else {
                    quill_core::Script::Sub
                };
                (0.0, script)
            } else {
                (raise, quill_core::Script::None)
            }
        }
    }
}

/// The families in a CSS font-family list, without their quotes. A comma
/// inside quotes is part of the name, and a backslash there keeps the
/// character after it.
fn families(v: &str) -> impl Iterator<Item = String> + '_ {
    let mut rest = Some(v);
    std::iter::from_fn(move || {
        let list = rest.take()?;
        let mut name = String::new();
        let mut quote = None;
        let mut chars = list.char_indices();
        while let Some((i, c)) = chars.next() {
            match (c, quote) {
                ('\\', Some(_)) => name.extend(chars.next().map(|(_, c)| c)),
                (_, Some(q)) if c == q => quote = None,
                ('\'' | '"', None) => quote = Some(c),
                (',', None) => {
                    rest = Some(&list[i + 1..]);
                    break;
                }
                _ => name.push(c),
            }
        }
        Some(name.trim().to_string())
    })
}

/// The first family in a font-family list, without its quotes.
pub(super) fn first_family(v: &str) -> String {
    families(v).next().unwrap_or_default()
}

/// Whether a family is a kind of font, not the name of one.
fn is_generic_family(name: &str) -> bool {
    [
        "serif",
        "sans-serif",
        "monospace",
        "cursive",
        "fantasy",
        "system-ui",
    ]
    .iter()
    .any(|kind| name.eq_ignore_ascii_case(kind))
}

/// A paragraph style, resolved through its parents.
#[derive(Clone)]
pub(super) struct ParaStyle {
    pub(super) pap: ParaProps,
    pub(super) chp: CharProps,
    pub(super) id: StyleId,
    /// The paragraph's own style sets its left indent and its first-line
    /// indent; each it sets wins over the list's.
    pub(super) own_indent: (bool, bool),
    pub(super) master: Option<String>,
    pub(super) list_style: Option<String>,
    pub(super) break_after: bool,
    /// The style starts its paragraph in a new column.
    pub(super) break_column: bool,
}

/// Undo the `_20_` escapes in a style's internal name.
pub(super) fn decode_name(name: &str) -> String {
    let mut out = String::new();
    let mut rest = name;
    while let Some(i) = rest.find('_') {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 1..];
        match tail.find('_') {
            Some(j) if j > 0 && j <= 4 && tail[..j].chars().all(|c| c.is_ascii_hexdigit()) => {
                let code = u32::from_str_radix(&tail[..j], 16).ok();
                match code.and_then(char::from_u32) {
                    Some(c) => out.push(c),
                    None => out.push_str(&rest[i..i + j + 2]),
                }
                rest = &tail[j + 1..];
            }
            _ => {
                out.push('_');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Quill's name for an OpenDocument paragraph style, so LibreOffice's
/// standard styles land on the original's.
pub(super) fn quill_style_name(display: &str) -> String {
    let lower = display.to_ascii_lowercase();
    match lower.as_str() {
        "standard" | "default" | "default paragraph style" | "default style" => {
            return "Normal".into();
        }
        "footnote" | "footnote text" => return "footnote text".into(),
        _ => {}
    }
    for (from, to) in [("contents ", "toc "), ("index ", "index ")] {
        if let Some(n) = lower.strip_prefix(from)
            && n.parse::<u8>().is_ok_and(|n| (1..=9).contains(&n))
        {
            return format!("{to}{n}");
        }
    }
    display.to_string()
}

impl<'a> Reader<'a> {
    /// A style by family and name: this part's automatic ones first.
    pub(super) fn style(&self, family: &str, name: &str) -> Option<&'a Element> {
        let auto = if self.in_master {
            &self.st.master_auto
        } else {
            &self.st.body_auto
        };
        auto.get(&(family, name))
            .or_else(|| self.st.named.get(&(family, name)))
            .copied()
    }

    pub(super) fn list_style(&self, name: &str) -> Option<&'a Element> {
        let auto = if self.in_master {
            &self.st.master_lists
        } else {
            &self.st.body_lists
        };
        auto.get(name)
            .or_else(|| self.st.named_lists.get(name))
            .copied()
    }

    /// A style and its parents, the furthest parent first.
    pub(super) fn chain(&self, family: &str, name: Option<&str>) -> Vec<&'a Element> {
        let mut out = Vec::new();
        let mut cur = name.and_then(|n| self.style(family, n));
        while let Some(s) = cur
            && out.len() < 20
        {
            out.insert(0, s);
            cur = s
                .attr("parent-style-name")
                .filter(|p| Some(*p) != s.attr("name"))
                .and_then(|p| self.st.named.get(&(family, p)).copied());
        }
        out
    }

    /// The document defaults, then each named paragraph style as one of
    /// ours.
    pub(super) fn read_styles(&mut self) {
        let mut chp = CharProps {
            font: 0,
            size: 24,
            ..Default::default()
        };
        let mut pap = ParaProps::default();
        if let Some(d) = self.st.defaults.get("paragraph").copied() {
            if let Some(t) = d.child("text-properties") {
                self.apply_text(t, &mut chp);
            }
            if let Some(p) = d.child("paragraph-properties") {
                self.apply_para(p, &mut pap);
                if let Some(t) = p.attr("tab-stop-distance").and_then(length)
                    && t > 0
                {
                    self.doc.props.default_tab = t;
                }
            }
        }
        self.base = (pap, chp);
        let mut names: Vec<&'a str> = self
            .st
            .named
            .keys()
            .filter(|(f, _)| *f == "paragraph")
            .map(|(_, n)| *n)
            .collect();
        names.sort();
        for name in &names {
            let style = self.st.named[&("paragraph", *name)];
            let display = style
                .attr("display-name")
                .map(str::to_string)
                .unwrap_or_else(|| decode_name(name));
            let ours = quill_style_name(&display);
            let ps = self.resolve(Some(name));
            let id = match self
                .doc
                .styles
                .styles
                .iter()
                .position(|s| s.name.eq_ignore_ascii_case(&ours))
            {
                Some(existing) => existing as StyleId,
                None => self.doc.styles.add(&ours, 0, ps.pap.clone(), ps.chp),
            };
            let pap = self.finish_tabs(ps.pap);
            let s = &mut self.doc.styles.styles[id as usize];
            s.pap = pap;
            s.pap.style = id;
            s.chp = ps.chp;
            self.styles.insert(name, id);
        }
        if !self.styles.values().any(|&s| s == 0) {
            let s = &mut self.doc.styles.styles[0];
            s.pap = self.base.0.clone();
            s.chp = self.base.1;
        }
        for name in &names {
            let style = self.st.named[&("paragraph", *name)];
            let ours = self.styles[name];
            let parent = style
                .attr("parent-style-name")
                .and_then(|p| self.styles.get(p))
                .copied();
            let next = style
                .attr("next-style-name")
                .and_then(|n| self.styles.get(n))
                .copied();
            let s = &mut self.doc.styles.styles[ours as usize];
            if ours != 0 {
                s.based_on = parent.or(Some(0));
            }
            if let Some(n) = next {
                s.next = n;
            }
        }
        self.doc.styles.break_based_on_loops();
        self.read_character_styles();
        self.resolved.clear();
    }

    /// The named character styles: Quill's own encoded format when the
    /// style is ours, else the properties it and its parents state.
    fn read_character_styles(&mut self) {
        let mut names: Vec<_> = self
            .st
            .named
            .keys()
            .filter(|(family, _)| *family == "text")
            .map(|(_, n)| *n)
            .collect();
        names.sort();
        let mut taken = CharacterNames::of(&self.doc.styles);
        for name in names {
            let style = self.st.named[&("text", name)];
            if let (Some(encoded), Some(font)) =
                (style.attr("character-format"), style.attr("character-font"))
            {
                if font.len() > 1024 {
                    self.report.note(notes::CHARACTER_STYLES);
                    continue;
                }
                let display = style.attr("display-name").unwrap_or(name);
                if let Some(mut format) = crate::character_styles::decode(encoded, 0) {
                    if display.trim().is_empty()
                        || display.chars().count() > 255
                        || self.doc.styles.characters.len() >= u16::MAX as usize
                        || taken.contains(display)
                    {
                        self.report.note(notes::CHARACTER_STYLES);
                        continue;
                    }
                    if format.mask & CharacterFormat::FONT != 0 {
                        if self.doc.fonts.len() >= u16::MAX as usize {
                            self.report.note(notes::CHARACTER_STYLES);
                            continue;
                        }
                        format.props.font = self.doc.font_id(font);
                    }
                    if let Some(id) = taken.add(&mut self.doc.styles, display, format) {
                        self.characters.insert(name, id);
                    } else {
                        self.report.note(notes::CHARACTER_STYLES);
                    }
                } else {
                    self.report.note(notes::CHARACTER_STYLES);
                }
            } else {
                // A character style from another program (LibreOffice,
                // OpenOffice): what its text properties say becomes the
                // definition.
                let display = style.attr("display-name").unwrap_or(name).to_string();
                if display.trim().is_empty()
                    || display.chars().count() > 255
                    || self.doc.styles.characters.len() >= u16::MAX as usize
                    || taken.contains(&display)
                {
                    self.report.note(notes::CHARACTER_STYLES);
                    continue;
                }
                let format = self.foreign_character_format(name);
                match taken.add(&mut self.doc.styles, &display, format) {
                    Some(id) => {
                        self.characters.insert(name, id);
                    }
                    None => self.report.note(notes::CHARACTER_STYLES),
                }
            }
        }
    }

    /// The definition of named text style `name` from another program: the
    /// properties it and its parents state, read against Normal. On/off
    /// properties are kept only when on, since a character style switches
    /// the paragraph's value.
    fn foreign_character_format(&mut self, name: &'a str) -> CharacterFormat {
        let base = self.doc.styles.get(0).chp;
        let mut c = base;
        let mut mask = 0;
        for s in self.chain("text", Some(name)) {
            if let Some(t) = s.child("text-properties") {
                mask |= stated(t);
                self.apply_text(t, &mut c);
            }
        }
        for (bit, on) in [
            (CharacterFormat::BOLD, c.bold),
            (CharacterFormat::ITALIC, c.italic),
            (CharacterFormat::STRIKE, c.strike),
            (CharacterFormat::SMALL_CAPS, c.small_caps),
            (CharacterFormat::ALL_CAPS, c.all_caps),
            (CharacterFormat::HIDDEN, c.hidden),
        ] {
            if !on {
                mask &= !bit;
            }
        }
        CharacterFormat::new(c, mask)
    }

    pub(super) fn resolve(&mut self, name: Option<&str>) -> ParaStyle {
        let key = (self.in_master, name.unwrap_or_default().to_string());
        if let Some(done) = self.resolved.get(&key) {
            return done.clone();
        }
        let chain = self.chain("paragraph", name);
        let (mut pap, mut chp) = self.base.clone();
        let mut out = ParaStyle {
            pap: ParaProps::default(),
            chp: CharProps::default(),
            id: 0,
            own_indent: (false, false),
            master: None,
            list_style: None,
            break_after: false,
            break_column: false,
        };
        for s in &chain {
            if let Some(p) = s.child("paragraph-properties") {
                self.apply_para(p, &mut pap);
                if let Some(v) = p.attr("break-before") {
                    out.break_column = v == "column";
                }
                if let Some(v) = p.attr("break-after") {
                    out.break_after = v == "page";
                }
            }
            if let Some(t) = s.child("text-properties") {
                self.apply_text(t, &mut chp);
            }
            if let Some(l) = s.attr("list-style-name").filter(|l| !l.is_empty()) {
                out.list_style = Some(l.to_string());
            }
        }
        if let Some(leaf) = chain.last() {
            out.master = leaf
                .attr("master-page-name")
                .filter(|m| !m.is_empty())
                .map(str::to_string);
            let automatic = leaf
                .attr("name")
                .is_some_and(|n| !self.styles.contains_key(n));
            let props = leaf.child("paragraph-properties").filter(|_| automatic);
            out.own_indent = (
                props.is_some_and(|p| p.attr("margin-left").is_some()),
                props.is_some_and(|p| p.attr("text-indent").is_some()),
            );
        }
        out.id = chain
            .iter()
            .rev()
            .find_map(|s| s.attr("name").and_then(|n| self.styles.get(n)))
            .copied()
            .unwrap_or(0);
        out.pap = pap;
        out.chp = chp;
        self.resolved.insert(key, out.clone());
        out
    }

    pub(super) fn apply_text_style(&mut self, name: Option<&str>, c: &mut CharProps) {
        let chain = self.chain("text", name);
        for s in chain {
            let before = *c;
            if let Some(t) = s.child("text-properties") {
                self.apply_text(t, c);
            }
            if let Some(id) = s.attr("name").and_then(|n| self.characters.get(n)).copied() {
                c.character_style = id;
                c.direct_format = 0;
            } else if s
                .attr("name")
                .is_some_and(|name| self.st.named.contains_key(&("text", name)))
            {
                self.report.note(notes::CHARACTER_STYLES);
            } else if c.character_style != 0 {
                c.direct_format |=
                    quill_core::character_styles::CharacterFormat::difference(before, *c);
            }
            if let Some(name) = s.attr("character") {
                if let Some(id) = self.doc.styles.find_character(name) {
                    c.character_style = id;
                    c.direct_format = s
                        .attr("direct")
                        .and_then(|n| n.parse::<u16>().ok())
                        .unwrap_or(0)
                        & quill_core::character_styles::CharacterFormat::ALL;
                } else {
                    self.report.note(notes::CHARACTER_STYLES);
                }
            }
        }
    }
}
