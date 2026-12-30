//! The format of a paragraph put into its properties. Only what changed is
//! written and the rest of the properties stays: indents (`w:ind`) and spacing
//! (`w:spacing`) attribute by attribute, tab stops (`w:tabs`) and borders
//! (`w:pBdr`) one by one, and the others by the element. What a paragraph has as
//! its style does is left to that. In another style nothing stays of the format
//! that Quill knows, as it is all the new style's but for what the paragraph
//! has now.
//!
//! Word can also measure an indent in characters (`w:leftChars`) and spacing
//! in lines (`w:beforeLines`), and those win over the lengths, even one that
//! only the style has. Quill shows the lengths, so a new one ends them.

use super::elements::{Edit, Elements, attributes, rank};
use super::read::Names;
use super::weave::name;
use super::word_settings::{Place, order};
use super::write::{line_words, on_off, ppr};
use crate::export::escape_attr;
use quill_core::Document;
use quill_core::props::{Align, ParaProps};
use quill_core::word_settings;

/// What the properties of a paragraph depend on in the rest of the file.
#[derive(Clone, Copy)]
pub(super) struct Rest<'a> {
    /// A style or a list measures in characters or lines.
    pub has_units: bool,
    /// The file is in the ISO strict form, which says start and end where
    /// others say left and right.
    pub is_strict: bool,
    pub names: &'a Names,
}

/// Whether `a` and `b` differ in no more than can be written here.
pub(super) fn is_like(a: &ParaProps, b: &ParaProps) -> bool {
    let place = |p: &ParaProps| (p.in_table, p.nest, p.list_back);
    place(a) == place(b)
}

/// An alignment kept for Word that Quill shows as another.
fn word_align(p: &ParaProps) -> Option<String> {
    word_settings::get(p.word).get("jc").cloned()
}

/// A change of the format of a paragraph.
pub(super) struct Change<'a> {
    pub was: &'a ParaProps,
    pub is: &'a ParaProps,
    /// What it would have with nothing but its style.
    pub base: &'a ParaProps,
    /// The document as it is now, which has its style and list.
    pub doc: &'a Document,
    pub rest: Rest<'a>,
}

impl Change<'_> {
    /// `given`, a `w:pPr` or nothing whose names begin with `prefix`, with
    /// the change made. None if there is more to it.
    pub fn written(&self, prefix: &str, given: &str) -> Option<String> {
        if !is_like(self.was, self.is) {
            return None;
        }
        let elements = Elements::read((prefix, given), Place::Paragraph, None)?;
        let mut edits = self.of("spacing", &elements, self.spacing())?;
        edits.extend(self.of(
            "ind",
            &elements,
            self.indents(elements.first("ind"), prefix),
        )?);
        edits.extend(self.contextual_spacing(&elements)?);
        edits.extend(self.alignment(&elements)?);
        edits.extend(self.others(&elements)?);
        if self.is_restyled() {
            edits.extend(self.style(&elements)?);
        }
        if self.is_restyled() || self.is_relisted() {
            edits.extend(self.list(&elements)?);
        }
        elements.with(edits)
    }

    fn is_relisted(&self) -> bool {
        self.was.list != self.is.list
    }

    /// Whether it is in a list that its style does not put it in.
    fn has_own_list(&self) -> bool {
        self.is.list.is_some() && self.is.list != self.base.list
    }

    /// The left and first indents that a list of its own gives it.
    fn list_indents(&self) -> Option<(i32, i32)> {
        let at = self.is.list.filter(|_| self.has_own_list())?;
        let levels = self.doc.styles.numbering.levels(at.list)?;
        let level = levels.get(usize::from(at.level))?;
        let has = level.left != 0 || level.hanging != 0;
        has.then_some((level.left, -level.hanging))
    }

    fn is_restyled(&self) -> bool {
        self.was.style != self.is.style
    }

    /// Whether the paragraph can go without an indent that its style has too.
    /// A list can have its own over those, unless it is the style's.
    fn follows_style(&self, is_same: bool) -> bool {
        let list = self.is.list.is_none() && self.base.list.is_none();
        is_same && (list || self.is_restyled() && self.is.list == self.base.list)
    }

    /// The edits that name the style.
    fn style(&self, elements: &Elements) -> Option<Vec<Edit>> {
        let p = elements.prefix;
        let name = self.rest.names.styles.get(&self.is.style);
        let said = match name {
            // Normal needs no name, if it is called that.
            Some(name) if self.is.style != 0 || name != "Normal" => {
                format!(r#"<{p}pStyle {p}val="{}"/>"#, escape_attr(name))
            }
            None if self.is.style != 0 => return None,
            _ => String::new(),
        };
        let said = elements.keeping("pStyle", said)?;
        elements.put(rank(Place::Paragraph, "pStyle"), "pStyle", said)
    }

    /// The edits that put it in its list, or take it out of the one that it or
    /// its style was in.
    fn list(&self, elements: &Elements) -> Option<Vec<Edit>> {
        let p = elements.prefix;
        let said = match self.is.list {
            // One that is in a list of its own stays in that.
            Some(_) if !self.is_relisted() && !elements.first("numPr").is_empty() => {
                if self.has_own_list() {
                    return Some(Vec::new());
                }
                String::new()
            }
            Some(at) if self.has_own_list() => {
                let id = escape_attr(self.rest.names.lists.get(&at.list)?);
                let level = at.level;
                format!(
                    r#"<{p}numPr><{p}ilvl {p}val="{level}"/><{p}numId {p}val="{id}"/></{p}numPr>"#
                )
            }
            None if self.base.list.is_some() => {
                format!(r#"<{p}numPr><{p}numId {p}val="0"/></{p}numPr>"#)
            }
            _ => String::new(),
        };
        let said = elements.keeping("numPr", said)?;
        elements.put(rank(Place::Paragraph, "numPr"), "numPr", said)
    }

    /// The edits of all that is an element of its own: page breaks, borders,
    /// shading, tab stops, a frame, and what Quill only keeps for Word. They
    /// are written as Quill writes a whole file.
    fn others(&self, elements: &Elements) -> Option<Vec<Edit>> {
        // Neither its list nor what has its own rules here.
        let written = |p: &ParaProps| {
            let p = ParaProps {
                list: self.base.list,
                ..p.clone()
            };
            format!("<w:pPr>{}</w:pPr>", ppr(&p, self.base, false))
        };
        let (was, is) = (written(self.was), written(self.is));
        let read = |xml| Elements::read(("w:", xml), Place::Paragraph, None);
        let (was, is) = (read(&was)?, read(&is)?);
        let own = [
            "pStyle",
            "numPr",
            "spacing",
            "ind",
            "contextualSpacing",
            "jc",
        ];
        let names = order(Place::Paragraph).split_whitespace();
        let mut edits = Vec::new();
        for name in names.filter(|name| !own.contains(name)) {
            let (old, new) = (was.first(name), is.first(name));
            if old == new && !self.is_restyled() {
                continue;
            }
            let given = elements.first(name);
            let is_marked = || {
                let at = elements.found(name).next();
                at.is_some_and(|at| elements.added(at).as_deref() != Some(""))
            };
            let said = match name {
                // Said outright where something else is on it.
                _ if new.is_empty() && old == format!("<w:{name}/>") && is_marked() => {
                    let p = elements.prefix;
                    format!(r#"<{p}{name} {p}val="0"/>"#)
                }
                "tabs" | "pBdr" if !self.is_restyled() && !new.is_empty() => {
                    let p = elements.prefix;
                    let inside = parts_changed(given, (old, new), p)?;
                    format!("<{p}{name}>{inside}</{p}{name}>")
                }
                _ => new.replace("w:", elements.prefix),
            };
            if !(said.is_empty() && given.is_empty()) {
                let said = elements.keeping(name, said)?;
                edits.extend(elements.put(rank(Place::Paragraph, name), name, said)?);
            }
        }
        Some(edits)
    }

    /// The edit of the element `name` that makes `said` of its attributes.
    fn of(&self, name: &str, elements: &Elements, said: Vec<Said>) -> Option<Vec<Edit>> {
        if said.is_empty() {
            return Some(Vec::new());
        }
        let xml = with_attributes(elements.first(name), (elements.prefix, name), said)?;
        elements.put(rank(Place::Paragraph, name), name, xml)
    }

    fn spacing(&self) -> Vec<Said> {
        let (was, is, base) = (self.was, self.is, self.base);
        let (units, all) = (self.rest.has_units, self.is_restyled());
        let beside = |now: (i32, bool), base: (i32, bool), names: [&'static str; 3]| {
            let [length, auto, lines] = names;
            let mut to = Vec::new();
            if now != base {
                to.push((length, now.0.to_string()));
                if now.1 || base.1 {
                    to.push((auto, u8::from(now.1).to_string()));
                }
                if units {
                    to.push((lines, "0".to_string()));
                }
            }
            Said {
                gone: names.to_vec(),
                to,
            }
        };
        let mut said = Vec::new();
        let before = |p: &ParaProps| (p.before, p.auto_before());
        if all || before(was) != before(is) {
            let names = ["before", "beforeAutospacing", "beforeLines"];
            said.push(beside(before(is), before(base), names));
        }
        let after = |p: &ParaProps| (p.after, p.auto_after());
        if all || after(was) != after(is) {
            let names = ["after", "afterAutospacing", "afterLines"];
            said.push(beside(after(is), after(base), names));
        }
        if all || was.line != is.line {
            let (line, rule) = line_words(is.line);
            let to = vec![("line", line.to_string()), ("lineRule", rule.to_string())];
            let follows = is.line == base.line;
            said.push(Said {
                gone: vec!["line", "lineRule"],
                to: if follows { Vec::new() } else { to },
            });
        }
        said
    }

    /// `old` is the `w:ind` there is, or nothing.
    fn indents(&self, old: &str, prefix: &str) -> Vec<Said> {
        let (was, is, base) = (self.was, self.is, self.base);
        let units = self.rest.has_units;
        let there = attributes(old).unwrap_or_default();
        let has = |name: &str| {
            let mut keys = there.iter().map(|(key, _)| key.strip_prefix(prefix));
            keys.any(|key| key == Some(name))
        };
        // Word measures a left indent in characters from the first line, so
        // the two go together.
        let together = units
            || ["leftChars", "startChars", "firstLineChars", "hangingChars"]
                .into_iter()
                .any(has);
        // One that keeps a list of its own in another style keeps its indents.
        let own_list = self.has_own_list() && !self.is_relisted();
        let all = self.is_restyled();
        let (left, first) = (was.left != is.left, was.first != is.first);
        let either = self.is_relisted() || all && !(own_list && !left && !first);
        let (left, first) = (left || either, first || either);
        let (left, first) = match together {
            true => (left || first, left || first),
            false => (left, first),
        };
        // What it has without any of its own: those of its list, or its style.
        let given = self.list_indents();
        let (own_left, own_first) = given.unwrap_or((base.left, base.first));
        let both_same = (is.left, is.first) == (own_left, own_first);
        let is_same = |same: bool| {
            let same = if units { both_same } else { same };
            match given {
                // Word takes an indent in characters from the style before
                // the list's.
                Some(_) => same && self.is_relisted() && !units,
                None => self.follows_style(same),
            }
        };
        let side = |follows: bool, by: i32, names: [&'static str; 4]| {
            let [left, start, left_chars, start_chars] = names;
            let is_start = has(start) || self.rest.is_strict && !has(left);
            let (name, chars) = match is_start {
                true => (start, start_chars),
                false => (left, left_chars),
            };
            let mut to = Vec::new();
            if !follows {
                to.push((name, by.to_string()));
                if units {
                    to.push((chars, "0".to_string()));
                }
            }
            Said {
                gone: names.to_vec(),
                to,
            }
        };
        let mut said = Vec::new();
        if left {
            let names = ["left", "start", "leftChars", "startChars"];
            said.push(side(is_same(is.left == own_left), is.left, names));
        }
        if all || was.right != is.right {
            let names = ["right", "end", "rightChars", "endChars"];
            let follows = is.right == base.right;
            said.push(side(follows, is.right, names));
        }
        if first {
            let mut to = Vec::new();
            if !is_same(is.first == own_first) {
                let name = if is.first < 0 { "hanging" } else { "firstLine" };
                to.push((name, is.first.abs().to_string()));
                if units {
                    to.push(("firstLineChars", "0".to_string()));
                    to.push(("hangingChars", "0".to_string()));
                }
            }
            said.push(Said {
                gone: vec!["firstLine", "hanging", "firstLineChars", "hangingChars"],
                to,
            });
        }
        said
    }

    fn contextual_spacing(&self, elements: &Elements) -> Option<Vec<Edit>> {
        let on = self.is.contextual_spacing;
        if self.was.contextual_spacing == on && !self.is_restyled() {
            return Some(Vec::new());
        }
        let follows = on == self.base.contextual_spacing;
        let mut said = String::new();
        on_off(&mut said, "contextualSpacing", on, !on);
        self.element("contextualSpacing", elements, follows, said)
    }

    fn alignment(&self, elements: &Elements) -> Option<Vec<Edit>> {
        let of = |p: &ParaProps| (p.align, word_align(p));
        let is = of(self.is);
        if of(self.was) == is && !self.is_restyled() {
            return Some(Vec::new());
        }
        let follows = is == of(self.base);
        let said = is.1.unwrap_or_else(|| {
            let jc = match (self.is.align, self.rest.is_strict) {
                (Align::Left, false) => "left",
                (Align::Left, true) => "start",
                (Align::Center, _) => "center",
                (Align::Right, false) => "right",
                (Align::Right, true) => "end",
                (Align::Justify, _) => "both",
            };
            format!(r#"<w:jc w:val="{jc}"/>"#)
        });
        self.element("jc", elements, follows, said)
    }

    /// The edit that puts `said`, as Quill writes it, in place of the element
    /// `name`, or takes that out if the paragraph `follows` its style. What
    /// another program put on it stays.
    fn element(
        &self,
        name: &str,
        elements: &Elements,
        follows: bool,
        said: String,
    ) -> Option<Vec<Edit>> {
        let added = elements.found(name).next();
        let added = added.map_or(Some(String::new()), |at| elements.added(at))?;
        let said = if follows && added.is_empty() {
            String::new()
        } else {
            elements.keeping(name, said.replace("w:", elements.prefix))?
        };
        elements.put(rank(Place::Paragraph, name), name, said)
    }
}

/// Attributes of an element that say one thing.
struct Said {
    /// All that can say it, which go.
    gone: Vec<&'static str>,
    /// Those that say it now.
    to: Vec<(&'static str, String)>,
}

/// `old`, an element `name` or nothing, with the attributes that `said` has.
/// New ones stand where the ones that go did. Nothing if none are left.
fn with_attributes(old: &str, (prefix, name): (&str, &str), said: Vec<Said>) -> Option<String> {
    let mut out = String::new();
    let mut put = |key: &str, value: &str| out.push_str(&format!(r#" {key}="{value}""#));
    let mut left: Vec<Option<Said>> = said.into_iter().map(Some).collect();
    let mut gone = Vec::new();
    for (key, value) in attributes(old)? {
        let local = key.strip_prefix(prefix).unwrap_or(&key);
        if gone.contains(&local.to_string()) {
            continue;
        }
        let says = |said: &&mut Option<Said>| {
            let said = said.as_ref();
            said.is_some_and(|said| said.gone.contains(&local))
        };
        match left.iter_mut().find(says).and_then(Option::take) {
            Some(said) => {
                for (name, value) in &said.to {
                    put(&format!("{prefix}{name}"), value);
                }
                gone.extend(said.gone.iter().map(|name| name.to_string()));
            }
            None => put(&key, &value),
        }
    }
    for (name, value) in left.into_iter().flatten().flat_map(|said| said.to) {
        put(&format!("{prefix}{name}"), &value);
    }
    Some(match out.as_str() {
        "" => out,
        _ => format!("<{prefix}{name}{out}/>"),
    })
}

/// `given`, a `w:tabs` or `w:pBdr` or nothing, with the change from `old` to
/// `new`, which are what Quill writes for it. Each tab stop or border that is in
/// it as it was stays. Gives the inside.
fn parts_changed(given: &str, (old, new): (&str, &str), prefix: &str) -> Option<String> {
    let parts = |xml: &str, prefix: &str| -> Option<Vec<(String, String)>> {
        let elements = Elements::read((prefix, xml), Place::Paragraph, None)?;
        let parts = elements.all().map(|(name, xml)| {
            // Tab stops are known by their places.
            let pos = attributes(xml)?
                .into_iter()
                .find(|(key, _)| key.ends_with("pos"));
            Some((
                pos.map_or(name.to_string(), |(_, pos)| pos),
                xml.to_string(),
            ))
        });
        parts.collect()
    };
    let (given, old, new) = (parts(given, prefix)?, parts(old, "w:")?, parts(new, "w:")?);
    let find = |parts: &[(String, String)], key: &str| {
        let part = parts.iter().find(|(own, _)| own == key);
        part.map(|(_, xml)| xml.clone())
    };
    let stays = |(key, xml): &(String, String)| {
        let was = find(&old, key).filter(|was| was == xml);
        let given = find(&given, key);
        if was.is_some()
            && let Some(given) = given
        {
            return Some((key.clone(), given));
        }
        // What another program put on it stays on it.
        let mut ours = xml.replace("w:", prefix);
        let added: String = attributes(&given.unwrap_or_default())?
            .iter()
            .filter(|(key, _)| key.contains(':') && !key.starts_with(prefix))
            .map(|(key, value)| format!(r#" {key}="{value}""#))
            .collect();
        ours.insert_str(1 + name(&ours).len(), &added);
        Some((key.clone(), ours))
    };
    let mut all = new.iter().map(stays).collect::<Option<Vec<_>>>()?;
    // What Quill does not know stays too.
    let unknown = |(key, _): &&(String, String)| find(&old, key).or(find(&new, key)).is_none();
    all.extend(given.iter().filter(unknown).cloned());
    const SIDES: [&str; 6] = ["top", "left", "bottom", "right", "between", "bar"];
    all.sort_by_key(|(key, _)| match key.parse::<i64>() {
        Ok(pos) => pos,
        Err(_) => SIDES.iter().position(|side| side == key).unwrap_or(6) as i64,
    });
    let inside: String = all.into_iter().map(|(_, xml)| xml).collect();
    Some(inside)
}
