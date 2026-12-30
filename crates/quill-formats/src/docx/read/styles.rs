//! The style sheet (styles.xml) and the theme's fonts.

use super::Reader;
use super::formatting::character_mask;
use crate::docx::names;
use crate::docx::word_settings::{self, Place};
use crate::report as notes;
use crate::xml::Element;
use quill_core::props::{CharProps, ParaProps};
use quill_core::styles::heading_level_of;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Theme {
    pub(super) major: Option<String>,
    pub(super) minor: Option<String>,
}

impl Theme {
    pub(super) fn read(theme: &Element) -> Theme {
        let mut t = Theme::default();
        fn find<'a>(e: &'a Element, name: &str) -> Option<&'a Element> {
            if e.name == name {
                return Some(e);
            }
            e.elements().find_map(|c| find(c, name))
        }
        let face = |kind: &str| {
            find(theme, kind)
                .and_then(|f| f.child("latin"))
                .and_then(|l| l.attr("typeface"))
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        t.major = face("majorFont");
        t.minor = face("minorFont");
        t
    }
}

/// A style as .docx defines it, before inheritance is resolved.
struct RawStyle {
    name: String,
    based_on: Option<String>,
    next: Option<String>,
    ppr: Option<Element>,
    rpr: Option<Element>,
    /// Word's settings for the style itself.
    word: u32,
}

/// Word reserves several automatic names for character styles. When Quill's
/// paragraph style has the same name, Word renames that paragraph style with
/// a trailing 1. Map those exact generated ids back on import instead of
/// accumulating a duplicate after every Word round trip.
pub(super) fn canonical_paragraph_style_name(id: &str, name: &str) -> String {
    match (id, name) {
        ("FootnoteReference1", "Footnote Reference1") => "Footnote Reference".into(),
        ("PageNumber1", "Page Number1") => "Page Number".into(),
        ("LineNumber1", "Line Number1") => "Line Number".into(),
        _ => name.to_string(),
    }
}

/// Whether `style` is based on a heading, at any remove.
fn based_on_heading(style: &RawStyle, raw: &HashMap<String, RawStyle>) -> bool {
    let mut at = style;
    for _ in 0..20 {
        let Some(base) = at.based_on.as_ref().and_then(|id| raw.get(id)) else {
            return false;
        };
        if heading_level_of(&base.name).is_some() {
            return true;
        }
        at = base;
    }
    false
}

impl Reader<'_, '_> {
    pub(super) fn read_styles(&mut self, e: &Element) {
        let latent = word_settings::read(Place::Document, e, 0);
        self.doc.props.word = quill_core::word_settings::merge(self.doc.props.word, latent);
        let base = self.document_defaults(e);
        let raw = self.sort_styles(e);
        self.table_style_chains(&raw.table);
        self.character_styles(&raw.character);
        self.defaults = base.clone();
        self.paragraph_styles(&raw, &base);
        self.style_numbering(&raw);
        // Without a Normal style, the defaults are Normal.
        if !self.styles.values().any(|&s| s == 0) {
            let st = &mut self.doc.styles.styles[0];
            st.pap = base.0.clone();
            st.chp = base.1;
        }
        self.settle_own_styles();
        self.link_styles(&raw);
        self.doc.styles.break_based_on_loops();
    }

    /// The styles the file does not have are Quill's. In what Quill knows
    /// nothing of, such as the language, they are like Normal.
    fn settle_own_styles(&mut self) {
        let normal = &self.doc.styles.styles[0];
        let (pap, chp) = (normal.pap.word, normal.chp.word);
        for id in 1..self.doc.styles.styles.len() {
            if self.styles.values().any(|&s| usize::from(s) == id) {
                continue;
            }
            let st = &mut self.doc.styles.styles[id];
            (st.pap.word, st.chp.word) = (pap, chp);
            st.pap.word = word_settings::settled_paragraph(&st.pap);
            if heading_level_of(&st.name).is_some() {
                st.pap.word = word_settings::without_level(st.pap.word);
            }
            let chp = st.chp;
            let word = word_settings::settled(&self.doc, &chp);
            self.doc.styles.styles[id].chp.word = word;
        }
    }

    /// The document defaults, which Normal builds on.
    fn document_defaults(&mut self, e: &Element) -> (ParaProps, CharProps) {
        let plain = CharProps {
            font: 0,
            size: 20,
            ..Default::default()
        };
        let mut base_chp = plain;
        let mut base_pap = ParaProps::default();
        if let Some(d) = e.child("docDefaults") {
            if let Some(rpr) = d.child("rPrDefault").and_then(|r| r.child("rPr")) {
                // Word's default font, taken in only if the defaults name
                // none, so the document lists no font it does not use.
                const UNSET: quill_core::props::FontId = quill_core::props::FontId::MAX;
                base_chp.font = UNSET;
                let rpr = rpr.clone();
                self.apply_rpr(&rpr, &mut base_chp);
                if base_chp.font == UNSET {
                    // Again, now that its other fonts have one to be beside.
                    base_chp = plain;
                    base_chp.font = self.doc.font_id("Times New Roman");
                    self.apply_rpr(&rpr, &mut base_chp);
                }
            }
            if let Some(ppr) = d.child("pPrDefault").and_then(|r| r.child("pPr")) {
                let ppr = ppr.clone();
                self.apply_ppr(&ppr, &mut base_pap);
            }
        }
        (base_pap, base_chp)
    }

    /// Sorts the style elements by kind. A default table style and the
    /// lists that numbering styles name are noted on the reader.
    fn sort_styles(&mut self, e: &Element) -> RawStyles {
        let mut raw = RawStyles::default();
        for s in e.children_named("style") {
            let id = s.attr("styleId").unwrap_or_default().to_string();
            let style = RawStyle {
                name: s
                    .child("name")
                    .and_then(|n| n.attr("val"))
                    .unwrap_or(&id)
                    .to_string(),
                based_on: s
                    .child("basedOn")
                    .and_then(|b| b.attr("val"))
                    .map(str::to_string),
                next: s
                    .child("next")
                    .and_then(|b| b.attr("val"))
                    .map(str::to_string),
                ppr: s.child("pPr").cloned(),
                rpr: s.child("rPr").cloned(),
                word: word_settings::read(Place::Style, s, 0),
            };
            match s.attr("type").unwrap_or("paragraph") {
                // CommentText formats Word's comment balloons, not body
                // paragraphs. Quill keeps annotations separately and would
                // otherwise expose this generated utility style in its menu.
                "paragraph" if id != "CommentText" => {
                    raw.order.push(id.clone());
                    raw.paragraph.insert(id, style);
                }
                "paragraph" => {}
                "character" => {
                    raw.character.insert(id, style);
                }
                "table" => {
                    if s.attr("default").is_some_and(|v| v == "1" || v == "true") {
                        self.default_table_style = Some(id.clone());
                    }
                    raw.table
                        .insert(id, (style.based_on.clone(), Arc::new(s.clone())));
                }
                "numbering" => {
                    let num = style.ppr.as_ref().and_then(|p| p.child("numPr"));
                    if let Some(n) = num
                        .and_then(|n| n.child("numId"))
                        .and_then(|n| n.attr("val"))
                    {
                        self.list_styles.insert(id, n.to_string());
                    }
                }
                _ => {}
            }
        }
        raw
    }

    /// Table styles become their chain of styles, base first.
    fn table_style_chains(&mut self, table_raw: &HashMap<String, (Option<String>, Arc<Element>)>) {
        for id in table_raw.keys() {
            let mut chain = Vec::new();
            let mut cur = table_raw.get(id);
            while let Some((based_on, e)) = cur
                && chain.len() < 20
            {
                chain.insert(0, e.clone());
                cur = based_on.as_ref().and_then(|b| table_raw.get(b));
            }
            self.table_styles.insert(id.clone(), chain.into());
        }
    }

    /// Character styles become lists of rPr layers to apply, base first,
    /// and Quill's own character styles.
    fn character_styles(&mut self, char_raw: &HashMap<String, RawStyle>) {
        for (id, style) in char_raw {
            if ["hyperlink", "followedhyperlink"]
                .contains(&style.name.replace(' ', "").to_ascii_lowercase().as_str())
            {
                self.link_styles.insert(id.clone());
            }
            let mut layers = Vec::new();
            let mut cur = Some(style);
            let mut depth = 0;
            while let Some(st) = cur
                && depth < 20
            {
                if let Some(r) = &st.rpr {
                    layers.insert(0, r.clone());
                }
                cur = st.based_on.as_ref().and_then(|b| char_raw.get(b));
                depth += 1;
            }
            self.char_styles.insert(id.clone(), layers);
        }
        // In the order of their ids, a number at the end by its value, so
        // Quill's own Quill_Character_2 comes before Quill_Character_10.
        let mut character_names: Vec<_> = char_raw.keys().cloned().collect();
        character_names.sort_by_cached_key(|id| {
            let stem = id.trim_end_matches(|c: char| c.is_ascii_digit());
            let number = id[stem.len()..].parse::<u64>().ok();
            (stem.to_string(), number, id.clone())
        });
        let mut taken = quill_core::character_styles::CharacterNames::of(&self.doc.styles);
        // Keep a real definition as well as the XML layers used to resolve runs.
        for xml_id in character_names {
            let layers = self.char_styles[&xml_id].clone();
            let mut props = CharProps::default();
            let mut mask = 0;
            for layer in &layers {
                self.apply_rpr(layer, &mut props);
                let mut own = character_mask(layer);
                if layer
                    .child("rFonts")
                    .is_some_and(|f| self.font(f).is_none())
                {
                    // A theme font the file has no theme for sets no font.
                    own &= !1;
                }
                mask |= own;
            }
            let mut format = quill_core::character_styles::CharacterFormat::new(props, mask)
                .with_word(props.word);
            format.props.word =
                word_settings::of_character_style(&self.doc, &format.props, format.mask, &layers);
            let name = &char_raw[&xml_id].name;
            if let Some(id) = taken.add(&mut self.doc.styles, name, format) {
                self.doc.styles.characters[usize::from(id) - 1].word = char_raw[&xml_id].word;
                self.character_ids.insert(xml_id, id);
            } else {
                self.report.note(notes::CHARACTER_STYLES);
            }
        }
    }

    /// Resolves each paragraph style through its basedOn chain, and adds
    /// it to the document's styles (or sets the one of that name). When the
    /// file has two styles of one name, the second gets a number: it must
    /// not take the first one's place, which may be Normal.
    fn paragraph_styles(&mut self, raw: &RawStyles, base: &(ParaProps, CharProps)) {
        let mut resolved: HashMap<String, (ParaProps, CharProps)> = HashMap::new();
        let mut taken: HashSet<String> = raw
            .order
            .iter()
            .map(|id| canonical_paragraph_style_name(id, &raw.paragraph[id].name))
            .chain(self.doc.styles.styles.iter().map(|s| s.name.clone()))
            .map(|name| name.to_ascii_lowercase())
            .collect();
        let mut numbers = HashMap::new();
        let mut read = HashSet::new();
        for id in &raw.order {
            // An id given twice is one style, read already.
            if self.styles.contains_key(id) {
                continue;
            }
            let (pap, chp) = self.resolve_style(id, &raw.paragraph, &mut resolved, base, 0);
            let mut name = canonical_paragraph_style_name(id, &raw.paragraph[id].name);
            if !read.insert(name.to_ascii_lowercase()) {
                name = names::free_name(&name, &mut taken, &mut numbers);
            }
            let our = match self.doc.styles.find(&name) {
                Some(existing) => existing,
                None => self.doc.styles.add(&name, 0, pap.clone(), chp),
            };
            let heading = self.doc.styles.heading_level(our).is_some();
            let st = &mut self.doc.styles.styles[our as usize];
            st.pap = pap;
            st.pap.style = our;
            st.chp = chp;
            st.word = raw.paragraph[id].word;
            if heading {
                st.word = word_settings::of_heading(st.word);
            }
            // The styles Quill makes for a bibliography are its own, though
            // a new document does not start with them. Other programs' have
            // capitals.
            st.builtin |= ["bibliography", "bibliography heading"].contains(&st.name.as_str());
            self.styles.insert(id.clone(), our);
        }
    }

    /// The paragraph and character settings of style `id`: the style's own
    /// over those of the style it is based on, and `base` under the root.
    fn resolve_style(
        &mut self,
        id: &str,
        raw: &HashMap<String, RawStyle>,
        resolved: &mut HashMap<String, (ParaProps, CharProps)>,
        base: &(ParaProps, CharProps),
        depth: u32,
    ) -> (ParaProps, CharProps) {
        if let Some(done) = resolved.get(id) {
            return done.clone();
        }
        let Some(s) = raw.get(id) else {
            return base.clone();
        };
        let under = s.based_on.as_ref();
        let under = under.filter(|b| depth < 20 && *b != id && raw.contains_key(*b));
        let parent = match under {
            Some(b) => self.resolve_style(b, raw, resolved, base, depth + 1),
            None => base.clone(),
        };
        let (mut pap, mut chp) = parent;
        if let Some(p) = &s.ppr {
            self.apply_ppr(p, &mut pap);
        }
        if heading_level_of(&s.name).is_some() {
            pap.word = word_settings::without_level(pap.word);
        } else if let Some(p) = &s.ppr
            && based_on_heading(s, raw)
        {
            pap.word = word_settings::with_body_level(pap.word, p);
        }
        if let Some(c) = &s.rpr {
            self.apply_rpr(c, &mut chp);
        }
        if under.is_none() && !s.name.eq_ignore_ascii_case("normal") {
            let normal = raw
                .iter()
                .find(|(_, s)| s.name.eq_ignore_ascii_case("normal"))
                .filter(|_| depth <= 20)
                .map(|(id, _)| self.resolve_style(id, raw, resolved, base, depth + 1))
                .unwrap_or_else(|| base.clone());
            pap.word = word_settings::over_normal(Place::Paragraph, pap.word, normal.0.word);
            chp.word = word_settings::over_normal(Place::Run, chp.word, normal.1.word);
        }
        resolved.insert(id.to_string(), (pap.clone(), chp));
        (pap, chp)
    }

    /// A style's list numbering: the list and the level each come from
    /// the style itself or the nearest style it is based on that gives
    /// them, so a heading 2 can take heading 1's list at its own level.
    fn style_numbering(&mut self, raw: &RawStyles) {
        for id in &raw.order {
            let mut cur = raw.paragraph.get(id);
            let mut depth = 0;
            let mut num_id = None;
            let mut level = None;
            let mut indents = (false, false);
            while let Some(st) = cur
                && depth < 20
            {
                if let Some(ppr) = &st.ppr {
                    let (left, first) = super::indent_fields(ppr.child("ind"));
                    indents.0 |= left;
                    indents.1 |= first;
                    if num_id.is_none()
                        && let Some(num) = ppr.child("numPr")
                    {
                        num_id = num.child("numId").and_then(|n| n.attr("val"));
                        level = level.or_else(|| num.child("ilvl").and_then(|l| l.int("val")));
                    }
                }
                cur = st.based_on.as_ref().and_then(|b| raw.paragraph.get(b));
                depth += 1;
            }
            if let Some(num_id) = num_id {
                let numbering = super::StyleNumbering {
                    num_id: num_id.to_string(),
                    level: level.map(|l| l.clamp(0, 8) as usize),
                    indents,
                };
                if self.style_nums.insert(id.clone(), numbering).is_none() {
                    self.numbered_styles.push(id.clone());
                }
            }
        }
    }

    /// Sets each paragraph style's basedOn and next styles.
    fn link_styles(&mut self, raw: &RawStyles) {
        for id in &raw.order {
            let s = &raw.paragraph[id];
            let our = self.styles[id];
            let based = s
                .based_on
                .as_ref()
                .and_then(|b| self.styles.get(b))
                .copied();
            let next = s.next.as_ref().and_then(|n| self.styles.get(n)).copied();
            let st = &mut self.doc.styles.styles[our as usize];
            if our != 0 {
                st.based_on = based.or(Some(0));
            }
            // A style that names none is followed by itself, also one that
            // Quill's own style sheet follows with Normal.
            st.next = next.unwrap_or(our);
        }
    }
}

/// The style elements of a styles part, by kind.
#[derive(Default)]
struct RawStyles {
    /// Paragraph style ids in file order.
    order: Vec<String>,
    paragraph: HashMap<String, RawStyle>,
    character: HashMap<String, RawStyle>,
    /// Each table style's basedOn id and its element.
    table: HashMap<String, (Option<String>, Arc<Element>)>,
}
