//! Style ids for .docx. The original's automatic style names ("heading 1",
//! "header", "toc 1") are the same names Word still uses for its built-in
//! styles, so they map one to one.

use quill_core::Document;
use std::collections::{HashMap, HashSet};

/// The .docx style id Word uses for a built-in style name.
pub fn builtin_id(name: &str) -> Option<String> {
    let n = name.to_ascii_lowercase();
    let simple = match n.as_str() {
        "normal" => Some("Normal"),
        "header" => Some("Header"),
        "footer" => Some("Footer"),
        "footnote text" => Some("FootnoteText"),
        "footnote reference" => Some("FootnoteReference"),
        "page number" => Some("PageNumber"),
        "line number" => Some("LineNumber"),
        "postscript" => Some("PostScript"),
        "bibliography" => Some("Bibliography"),
        _ => None,
    };
    if let Some(s) = simple {
        return Some(s.to_string());
    }
    for (prefix, id) in [
        ("heading ", "Heading"),
        ("index ", "Index"),
        ("toc ", "TOC"),
    ] {
        if let Some(num) = n.strip_prefix(prefix)
            && num.parse::<u8>().is_ok()
        {
            return Some(format!("{id}{num}"));
        }
    }
    None
}

/// The .docx style id that Quill gives character style `id`.
pub fn character_id(id: u16) -> String {
    format!("Quill_Character_{id}")
}

/// A .docx style id for every style in the document, indexed by style id.
pub fn style_ids(doc: &Document) -> Vec<String> {
    let mut ids: Vec<String> = Vec::with_capacity(doc.styles.styles.len());
    for s in &doc.styles.styles {
        let base = builtin_id(&s.name).unwrap_or_else(|| {
            let cleaned: String = s
                .name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .collect();
            if cleaned.is_empty() {
                "Style".to_string()
            } else {
                cleaned
            }
        });
        let mut id = base.clone();
        let mut n = 2;
        while ids.contains(&id) {
            id = format!("{base}{n}");
            n += 1;
        }
        ids.push(id);
    }
    ids
}

/// The name to write for every style, indexed by style id. Styles are known
/// by their names, but XML drops control characters, so "\0Normal" would be a
/// second style called Normal. A name already written gets a number.
pub fn style_names(doc: &Document) -> Vec<String> {
    // What `export::escape` leaves out.
    let dropped = |c: char| {
        (c < ' ' && !matches!(c, '\n' | '\t' | '\r')) || matches!(c, '\u{fffe}' | '\u{ffff}')
    };
    let written = |name: &str| name.replace(dropped, "");
    let mut taken: HashSet<String> = doc
        .styles
        .styles
        .iter()
        .map(|s| s.name.to_ascii_lowercase())
        .collect();
    let mut numbers = HashMap::new();
    doc.styles
        .styles
        .iter()
        .map(|s| {
            let name = written(&s.name);
            if name == s.name {
                return name;
            }
            if !name.is_empty() && taken.insert(name.to_ascii_lowercase()) {
                return name;
            }
            let name = if name.is_empty() { "Style" } else { &name };
            free_name(name, &mut taken, &mut numbers)
        })
        .collect()
}

/// `name` with the first number after it that makes a name not in `taken`
/// (lower case), which it joins. `numbers` holds the next number to try for
/// each name, so that many copies of one do not each start from 2.
pub fn free_name(
    name: &str,
    taken: &mut HashSet<String>,
    numbers: &mut HashMap<String, u32>,
) -> String {
    let number = numbers.entry(name.to_ascii_lowercase()).or_insert(2);
    loop {
        let numbered = format!("{name} {number}");
        *number += 1;
        if taken.insert(numbered.to_ascii_lowercase()) {
            return numbered;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_names() {
        assert_eq!(builtin_id("heading 1").as_deref(), Some("Heading1"));
        assert_eq!(builtin_id("Normal").as_deref(), Some("Normal"));
        assert_eq!(builtin_id("toc 9").as_deref(), Some("TOC9"));
        assert_eq!(builtin_id("My Style"), None);
    }

    #[test]
    fn names_stay_apart_without_their_control_characters() {
        let mut doc = Document::new();
        let pap = doc.styles.get(0).pap.clone();
        let chp = doc.styles.get(0).chp;
        for name in ["\0Normal", "\u{1}normal", "Normal 2", "\0", "\0Own"] {
            doc.styles.add(name, 0, pap.clone(), chp);
        }
        let names = style_names(&doc);
        assert_eq!(names[0], "Normal");
        assert_eq!(
            names[names.len() - 5..],
            ["Normal 3", "normal 4", "Normal 2", "Style 2", "Own"]
        );
    }

    #[test]
    fn ids_are_unique() {
        let mut doc = Document::new();
        let pap = doc.styles.get(0).pap.clone();
        let chp = doc.styles.get(0).chp;
        doc.styles.add("Body Text", 0, pap.clone(), chp);
        doc.styles.add("Body-Text", 0, pap, chp);
        let ids = style_ids(&doc);
        assert_eq!(ids[0], "Normal");
        let n = ids.len();
        assert_eq!(ids[n - 2], "BodyText");
        assert_eq!(ids[n - 1], "BodyText2");
    }
}
