//! The HTML Zotero formats citations and bibliographies in, as text in
//! looks. It is what its citation engine writes: a few tags for looks, and
//! a `div` for each entry of a bibliography.

use quill_core::para::chars;
use quill_core::props::Script;
use quill_core::zotero::{FieldText, Look, Piece};

/// Read `html`. Text in entries is a paragraph for each; other text is one
/// paragraph, with its spaces exactly as they are, since Zotero compares it
/// with its own copy later to see whether the person changed it.
pub fn read(html: &str) -> FieldText {
    let mut r = Reader::default();
    let mut rest = html;
    while !rest.is_empty() {
        if let Some((tag, after)) = tag(rest) {
            r.tag(tag);
            rest = after;
            continue;
        }
        // Up to the next '<' that is not the first character.
        let end = rest
            .char_indices()
            .skip(1)
            .find(|&(_, c)| c == '<')
            .map_or(rest.len(), |(at, _)| at);
        r.text(&unescape(&rest[..end]));
        rest = &rest[end..];
    }
    r.finish()
}

/// The tag `rest` starts with, without its brackets, and what follows it.
/// A '<' that starts no tag is text.
fn tag(rest: &str) -> Option<(&str, &str)> {
    let inner = rest.strip_prefix('<')?;
    let first = inner.chars().next()?;
    if !(first.is_ascii_alphabetic() || matches!(first, '/' | '!')) {
        return None;
    }
    let mut quote = None;
    for (i, c) in inner.char_indices() {
        match (quote, c) {
            (None, '>') => return Some((&inner[..i], &inner[i + 1..])),
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if q == c => quote = None,
            _ => {}
        }
    }
    None
}

#[derive(Default)]
struct Reader {
    /// The open tags: the name, and the look outside the tag.
    open: Vec<(String, Look)>,
    look: Look,
    out: FieldText,
    /// Text is in blocks (a bibliography), so space between tags is layout.
    blocks: bool,
    /// The left margin of an entry (its number) just ended.
    margin_ended: bool,
}

impl Reader {
    fn tag(&mut self, tag: &str) {
        if let Some(name) = tag.strip_prefix('/') {
            return self.close(name.trim());
        }
        let name_end = tag
            .find(|c: char| c.is_whitespace() || c == '/')
            .unwrap_or(tag.len());
        let name = tag[..name_end].to_ascii_lowercase();
        let rest = tag[name_end..].to_ascii_lowercase();
        if name == "br" {
            self.push(" ");
            return;
        }
        if name.starts_with('!') || rest.ends_with('/') {
            return;
        }
        self.open.push((name.clone(), self.look));
        match name.as_str() {
            "i" | "em" => self.look.italic = true,
            "b" | "strong" => self.look.bold = true,
            "u" => self.look.underline = true,
            "sc" => self.look.small_caps = true,
            "sup" => self.look.script = Script::Super,
            "sub" => self.look.script = Script::Sub,
            "span" => self.style(&rest),
            "p" | "li" => self.paragraph(),
            "div" => self.div(&rest),
            _ => {}
        }
    }

    fn div(&mut self, attributes: &str) {
        self.blocks = true;
        if attributes.contains("csl-entry") || attributes.contains("csl-indent") {
            self.paragraph();
        } else if attributes.contains("csl-right-inline") && self.margin_ended {
            self.push(&chars::TAB.to_string());
        }
        self.margin_ended = false;
        if attributes.contains("csl-left-margin") {
            self.open.last_mut().expect("the div just opened").0 = "div margin".into();
        }
    }

    /// Looks given by a `style` attribute, on or off.
    fn style(&mut self, attributes: &str) {
        let compact: String = attributes.chars().filter(|c| !c.is_whitespace()).collect();
        let has = |s: &str| compact.contains(s);
        let l = &mut self.look;
        l.small_caps =
            (l.small_caps || has("font-variant:small-caps")) && !has("font-variant:normal");
        l.italic = (l.italic || has("font-style:italic") || has("font-style:oblique"))
            && !has("font-style:normal");
        l.bold = (l.bold || has("font-weight:bold")) && !has("font-weight:normal");
        l.underline =
            (l.underline || has("text-decoration:underline")) && !has("text-decoration:none");
        if has("vertical-align:super") {
            l.script = Script::Super;
        } else if has("vertical-align:sub") {
            l.script = Script::Sub;
        } else if has("vertical-align:baseline") {
            l.script = Script::None;
        }
    }

    fn close(&mut self, name: &str) {
        let same = |open: &str| open.split(' ').next() == Some(&name.to_ascii_lowercase());
        let Some(at) = self.open.iter().rposition(|(n, _)| same(n)) else {
            return;
        };
        self.margin_ended = self.open[at].0 == "div margin";
        self.look = self.open[at].1;
        self.open.truncate(at);
    }

    /// Start a paragraph, unless the last has nothing in it yet.
    fn paragraph(&mut self) {
        self.blocks = true;
        if self.out.last().is_none_or(|p| !p.is_empty()) {
            self.out.push(Vec::new());
        }
    }

    fn text(&mut self, text: &str) {
        if self.blocks && text.trim_matches([' ', '\t', '\r', '\n']).is_empty() {
            // Between two entries it is the HTML's own layout, and between
            // two words in different looks it is a space.
            let inline =
                !text.contains(['\r', '\n']) && self.out.last().is_some_and(|p| !p.is_empty());
            if inline {
                self.push(" ");
            }
            return;
        }
        self.push(text);
    }

    fn push(&mut self, text: &str) {
        let text: String = text
            .chars()
            .filter(|c| !is_mark(*c))
            .map(|c| {
                if c.is_control() && c != chars::TAB {
                    ' '
                } else {
                    c
                }
            })
            .collect();
        if text.is_empty() {
            return;
        }
        if self.out.is_empty() {
            self.out.push(Vec::new());
        }
        let line = self.out.last_mut().expect("a paragraph");
        match line.last_mut() {
            Some(p) if p.look == self.look => p.text.push_str(&text),
            _ => line.push(Piece {
                text,
                look: self.look,
            }),
        }
    }

    fn finish(mut self) -> FieldText {
        if self.blocks {
            for line in &mut self.out {
                if let Some(first) = line.first_mut() {
                    first.text = first.text.trim_start_matches(' ').to_string();
                }
                if let Some(last) = line.last_mut() {
                    last.text = last.text.trim_end_matches(' ').to_string();
                }
                line.retain(|p| !p.text.is_empty());
            }
            self.out.retain(|line| !line.is_empty());
        }
        self.out
    }
}

/// Characters that stand for something in Quill's text, which text from
/// outside must not bring in.
fn is_mark(c: char) -> bool {
    matches!(
        c,
        chars::OBJECT | chars::FOOTNOTE | chars::ANNOTATION | chars::CITATION
    )
}

/// `text` with its character references put back. One that is not known
/// stays as written.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let known = rest
            .find(';')
            .filter(|&end| end <= 10)
            .and_then(|end| Some((entity(&rest[1..end])?, end)));
        match known {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<char> {
    if let Some(n) = name.strip_prefix('#') {
        let code = match n.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => n.parse().ok()?,
        };
        return char::from_u32(code);
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{A0}',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The text with its looks marked: *italic*, ^super^, and so on.
    fn marked(html: &str) -> Vec<String> {
        read(html)
            .iter()
            .map(|line| {
                line.iter()
                    .map(|p| {
                        let l = p.look;
                        let mut s = p.text.clone();
                        for (on, m) in [
                            (l.italic, "*"),
                            (l.bold, "+"),
                            (l.underline, "_"),
                            (l.small_caps, "%"),
                            (l.script == Script::Super, "^"),
                            (l.script == Script::Sub, "~"),
                        ] {
                            if on {
                                s = format!("{m}{s}{m}");
                            }
                        }
                        s
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn a_citation_keeps_every_space_and_its_looks() {
        assert_eq!(
            marked(" (Smith &#38; Jones, 2001) "),
            [" (Smith & Jones, 2001) "]
        );
        assert_eq!(
            marked(
                "See <i>The <span style=\"font-style:normal;\">Origin</span> of</i> <b>x</b><sup>2</sup>"
            ),
            ["See *The *Origin* of* +x+^2^"]
        );
        assert_eq!(
            marked(
                "<span style=\"font-variant:small-caps;\">Doe</span>, <span style=\"text-decoration:underline;\">T</span> 1 < 2 &unknown; &lt;b&gt;"
            ),
            ["%Doe%, _T_ 1 < 2 &unknown; <b>"]
        );
        assert!(read("").is_empty());
    }

    #[test]
    fn a_bibliography_is_a_paragraph_for_each_entry() {
        let html = "<div class=\"csl-bib-body\" style=\"line-height: 2; \">\n  <div class=\"csl-entry\">Ant, A. (2001). <i>A Book</i> <b>x</b>. <a href=\"https://doi.org/1\">https://doi.org/1</a></div>\n  <div class=\"csl-entry\">Bee.</div>\n</div>";
        assert_eq!(
            marked(html),
            ["Ant, A. (2001). *A Book* +x+. https://doi.org/1", "Bee."]
        );
        let numbered = "<div class=\"csl-bib-body\">\n  <div class=\"csl-entry\">\n    <div class=\"csl-left-margin\">[1]</div><div class=\"csl-right-inline\">A. Ant, <i>Book</i>.</div>\n  </div>\n  <div class=\"csl-entry\">\n    <div class=\"csl-left-margin\">[2]</div>\n    <div class=\"csl-right-inline\">B. Bee.</div>\n   </div>\n</div>";
        assert_eq!(marked(numbered), ["[1]\tA. Ant, *Book*.", "[2]\tB. Bee."]);
    }

    #[test]
    fn text_can_start_with_any_character() {
        assert_eq!(
            marked("<div class=\"csl-entry\">Bee. <i>\u{201C}Quoted\u{201D}</i> \u{C5}s</div>"),
            ["Bee. *\u{201C}Quoted\u{201D}* \u{C5}s"]
        );
        assert_eq!(marked("\u{5C71}<b>\u{1F41D}</b>"), ["\u{5C71}+\u{1F41D}+"]);
        // Every piece of a mixed line, wherever it is cut off.
        let html = "\u{201C}<i>\u{C5} &\u{E9}; &#233;</i>\u{5C71}<\u{1F41D}</\u{E9}><span style='\u{E9}'>\u{E9}";
        for (at, _) in html.char_indices() {
            read(&html[..at]);
            read(&html[at..]);
        }
    }

    #[test]
    fn nothing_from_outside_can_stand_for_a_picture_or_break_a_paragraph() {
        let got = marked("a\u{FFFC}b\nc<br/>d</i></div>e<");
        assert_eq!(got, ["ab c de<"]);
    }
}
