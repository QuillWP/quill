//! Tables of contents and lists of captions made in Word. Quill keeps one
//! as Word's TOC field: hidden marks (see `contents::field_pairs`) hold its
//! instruction around the lines Word last made. Updating it makes the lines
//! again and leaves the marks, so a .docx save still has Word's own field.

use crate::contents::{
    EntrySpan, FieldPair, entry_level_spans, field_pairs, visible_text, words_start,
};
use crate::document::{Document, StoryId};
use crate::numbering::{LevelSuffix, labels};
use crate::para::{Mark, Paragraph, chars};
use crate::props::CharProps;
use crate::story::Position;
use std::ops::Range;

type Levels = (u8, u8);
const ALL: Levels = (1, 9);

/// What a TOC field instruction asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WordToc {
    /// `\o`: the built-in heading styles of these levels.
    headings: Option<Levels>,
    /// `\t`: other styles, each with its level.
    styles: Vec<(String, u8)>,
    /// `\f` and `\l`: entries marked in the text, of these levels.
    entries: Option<Levels>,
    /// `\c`: the captions numbered with this SEQ name.
    caption: Option<String>,
    /// `\n`: the levels with no page number.
    unnumbered: Option<Levels>,
    /// `\p`: what comes before the page number.
    separator: String,
    /// `\u`: also paragraphs with an outline level, which Quill does not
    /// keep. See `Document::word_toc_lost_lines`.
    outline_levels: bool,
}

/// A line of the contents: its level, its text and what it points to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WordTocLine {
    pub level: u8,
    pub text: String,
    pub at: Position,
}

/// A piece of a field instruction: a switch's letter, or an argument.
enum Piece {
    Switch(char),
    Argument(String),
}

fn pieces(instruction: &str) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut rest = instruction.chars().peekable();
    while let Some(c) = rest.next() {
        match c {
            c if c.is_whitespace() => {}
            '\\' => {
                if let Some(letter) = rest.next() {
                    out.push(Piece::Switch(letter.to_ascii_lowercase()));
                }
            }
            '"' => {
                let mut word = String::new();
                while let Some(c) = rest.next() {
                    match c {
                        '"' => break,
                        // Word doubles a backslash and escapes a quote.
                        '\\' if matches!(rest.peek(), Some('\\' | '"')) => {
                            word.extend(rest.next());
                        }
                        c => word.push(c),
                    }
                }
                out.push(Piece::Argument(word));
            }
            c => {
                let mut word = String::from(c);
                while let Some(c) = rest.next_if(|c| !c.is_whitespace() && *c != '\\') {
                    word.push(c);
                }
                out.push(Piece::Argument(word));
            }
        }
    }
    out
}

/// "1-3" as levels.
fn levels(text: &str) -> Option<Levels> {
    let (from, to) = text.split_once('-')?;
    let (from, to) = (from.trim().parse().ok()?, to.trim().parse().ok()?);
    (1 <= from && from <= to && to <= 9).then_some((from, to))
}

/// `\t`'s "Style,level,Style,level".
fn style_levels(text: &str) -> Option<Vec<(String, u8)>> {
    let text = text.trim().trim_end_matches(',');
    let parts: Vec<&str> = text.split(',').map(str::trim).collect();
    if !parts.len().is_multiple_of(2) {
        return None;
    }
    parts
        .chunks(2)
        .map(|pair| {
            let level = pair[1].parse().ok().filter(|n| (1..=9).contains(n))?;
            Some((pair[0].to_string(), level))
        })
        .collect()
}

impl WordToc {
    /// The settings of a TOC field instruction, or None for one with a
    /// setting Quill cannot follow, such as a bookmark (`\b`) or chapter
    /// numbers (`\s`). Only Word can update that one.
    pub fn parse(instruction: &str) -> Option<WordToc> {
        let mut pieces = pieces(instruction).into_iter().peekable();
        match pieces.next()? {
            Piece::Argument(name) if name.eq_ignore_ascii_case("TOC") => {}
            _ => return None,
        }
        let mut toc = WordToc {
            headings: None,
            styles: Vec::new(),
            entries: None,
            caption: None,
            unnumbered: None,
            separator: chars::TAB.to_string(),
            outline_levels: false,
        };
        while let Some(piece) = pieces.next() {
            let Piece::Switch(letter) = piece else {
                return None;
            };
            let argument = match pieces.next_if(|p| matches!(p, Piece::Argument(_))) {
                Some(Piece::Argument(text)) => Some(text),
                _ => None,
            };
            let range = || argument.as_deref().map_or(Some(ALL), levels);
            match letter {
                'o' => toc.headings = Some(range()?),
                'l' => toc.entries = Some(range()?),
                'n' => toc.unnumbered = Some(range()?),
                // With a type, only some entries. Quill does not keep types.
                'f' if argument.is_none() => {
                    toc.entries.get_or_insert(ALL);
                }
                't' => toc.styles = style_levels(&argument?)?,
                'c' => toc.caption = Some(argument?),
                'p' => toc.separator = argument?,
                'u' => toc.outline_levels = true,
                // Links, web view, tabs and line breaks in entries, and
                // general formatting: nothing about which lines there are.
                'h' | 'z' | 'w' | 'x' | '*' => {}
                _ => return None,
            }
        }
        // With nothing to collect named, Word collects every heading. The
        // heading styles have outline levels too.
        let named = !toc.styles.is_empty() || toc.entries.is_some() || toc.caption.is_some();
        if toc.headings.is_none() && (toc.outline_levels || !named) {
            toc.headings = Some(ALL);
        }
        Some(toc)
    }

    fn has_page_number(&self, level: u8) -> bool {
        self.unnumbered.is_none_or(|r| !within(level, r))
    }
}

fn within(level: u8, (from, to): Levels) -> bool {
    (from..=to).contains(&level)
}

fn field_name(field: &EntrySpan) -> &str {
    field.text.split_whitespace().next().unwrap_or_default()
}

/// The text shown, tabs and all.
fn shown_text(p: &Paragraph) -> String {
    p.run_bounds()
        .filter(|(_, _, c)| !c.hidden)
        .map(|(s, e, _)| &p.text[s..e])
        .collect()
}

impl Document {
    /// The tables of contents and lists of captions made in Word, in text
    /// order.
    pub fn word_tocs(&self) -> Vec<FieldPair> {
        let mut pairs = field_pairs(&self.main.paras);
        pairs.retain(|pair| field_name(&pair.start) == "TOC");
        pairs.sort_by_key(|pair| (pair.first, pair.start.start));
        pairs
    }

    /// Which paragraphs are in an index or a table of contents, whichever
    /// program made it.
    fn generated_paras(&self) -> Vec<bool> {
        let mut out = vec![false; self.main.paras.len()];
        let mut mark = |range: Range<usize>| out[range].fill(true);
        mark(self.existing_toc().unwrap_or_default());
        mark(self.existing_index().unwrap_or_default());
        for pair in field_pairs(&self.main.paras) {
            if matches!(field_name(&pair.start), "TOC" | "INDEX") {
                // The last paragraph can be the text after the field.
                let last = pair.last + usize::from(pair.last == pair.first || pair.end.start > 0);
                mark(pair.first..last);
            }
        }
        out
    }

    /// The lines `toc` has now, in text order.
    pub fn word_toc_lines(&self, toc: &WordToc) -> Vec<WordTocLine> {
        let paras = &self.main.paras;
        let mut captions = vec![false; paras.len()];
        if let Some(name) = &toc.caption {
            for pair in field_pairs(paras) {
                let mut words = pair.start.text.split_whitespace();
                captions[pair.first] |= words.next() == Some("SEQ")
                    && words.next().is_some_and(|w| w.eq_ignore_ascii_case(name));
            }
        }
        let generated = self.generated_paras();
        let numbers = labels(&self.styles.numbering, paras);
        let mut out = Vec::new();
        for (i, p) in paras.iter().enumerate().filter(|(i, _)| !generated[*i]) {
            let style = self.styles.get(p.pap.style);
            let heading = self.styles.heading_level(p.pap.style);
            let level = heading
                .filter(|&l| toc.headings.is_some_and(|r| within(l, r)))
                .or_else(|| {
                    let named = |(name, _): &&(String, u8)| style.name.eq_ignore_ascii_case(name);
                    toc.styles.iter().find(named).map(|(_, level)| *level)
                })
                .or(captions[i].then_some(1));
            let text = visible_text(p);
            if let Some(level) = level.filter(|_| !text.is_empty()) {
                // Word puts a heading's number before it, but no bullet.
                let number = numbers[i].as_ref().filter(|n| n.number != 0);
                let text = match number.map(|n| (&n.text, n.suffix)) {
                    Some((n, LevelSuffix::Tab)) => format!("{n}\t{text}"),
                    Some((n, LevelSuffix::Space)) => format!("{n} {text}"),
                    Some((n, LevelSuffix::Nothing)) => format!("{n}{text}"),
                    None => text,
                };
                let at = Position::new(i, words_start(p));
                out.push(WordTocLine { level, text, at });
            }
            let Some(range) = toc.entries else {
                continue;
            };
            for (level, text, offset) in entry_level_spans(p) {
                if within(level, range) {
                    let at = Position::new(i, offset);
                    out.push(WordTocLine { level, text, at });
                }
            }
        }
        out
    }

    /// How many lines an update would lose though what they name is still
    /// in the text: paragraphs Word lists for their outline level (`\u`),
    /// which Quill does not keep.
    pub fn word_toc_lost_lines(&self, pair: &FieldPair, toc: &WordToc) -> usize {
        if !toc.outline_levels {
            return 0;
        }
        let title = |line: &str| {
            let line = line
                .rsplit_once(chars::TAB)
                .map_or(line, |(title, _)| title);
            let line = line
                .rsplit_once(chars::TAB)
                .map_or(line, |(_, title)| title);
            line.trim().to_string()
        };
        let new: Vec<String> = self
            .word_toc_lines(toc)
            .iter()
            .map(|l| title(&format!("{}\t", l.text)))
            .collect();
        let generated = self.generated_paras();
        let body: std::collections::HashSet<String> = self
            .main
            .paras
            .iter()
            .zip(&generated)
            .filter(|(_, generated)| !**generated)
            .map(|(p, _)| visible_text(p))
            .collect();
        self.main.paras[pair.first..=pair.last]
            .iter()
            .map(|p| title(&shown_text(p)))
            .filter(|t| !t.is_empty() && !new.contains(t) && body.contains(t))
            .count()
    }

    /// Whether the lines of `pair` can be replaced: they are whole
    /// paragraphs outside any table, with no section ending among them.
    pub fn can_replace_word_toc(&self, pair: &FieldPair) -> bool {
        let paras = &self.main.paras[pair.first..=pair.last];
        paras.iter().all(|p| !p.pap.in_table)
            && paras[..paras.len() - 1]
                .iter()
                .all(|p| p.mark == Mark::Paragraph)
    }

    /// The paragraphs that take the place of `pair.first..=pair.last`:
    /// `lines`, each with its page, between the field's own marks. A line
    /// looks as the lines of its level did, and a title LibreOffice put in
    /// the field stays. There must be a line, or the field would be empty.
    pub fn word_toc_paragraphs(
        &self,
        pair: &FieldPair,
        toc: &WordToc,
        lines: &[(WordTocLine, String)],
    ) -> Vec<Paragraph> {
        let mut old = self.main.paras[pair.first..=pair.last].to_vec();
        // What follows the lines: the field's end, and any text after it.
        let tail = old.last_mut().unwrap().split_off(pair.end.start);
        let after_marker = old[0].split_off(pair.start.end);
        let head = std::mem::replace(&mut old[0], after_marker);
        // The end can be in a paragraph of its own, which then stays.
        let own_end = old.len() > 1 && old.last().is_some_and(Paragraph::is_empty);
        if own_end {
            old.pop();
        }
        old.retain(|p| !shown_text(p).trim().is_empty());
        let is_title = |p: &&Paragraph| {
            let name = self.styles.get(p.pap.style).name.to_lowercase();
            name.ends_with("heading")
        };
        let titles = old.iter().take_while(is_title).count();
        let mut out: Vec<Paragraph> = old.drain(..titles).collect();
        out.extend(lines.iter().map(|(line, page)| {
            let text = if toc.has_page_number(line.level) {
                format!("{}{}{page}", line.text, toc.separator)
            } else {
                line.text.clone()
            };
            self.word_toc_paragraph(toc, &old, line.level, &text)
        }));
        let mut first = head;
        first.append(&out[0]);
        first.pap = out[0].pap.clone();
        first.mark_chp = out[0].mark_chp;
        out[0] = first;
        if own_end {
            out.push(tail);
        } else {
            let last = out.last_mut().unwrap();
            last.append(&tail);
            last.mark = tail.mark;
            last.identity.take_mark(&tail.identity);
            last.section = tail.section;
        }
        out
    }

    /// A line reading `text`, like the first of the `old` ones at `level`.
    /// With none, it is in that level's style, with the tab stops the other
    /// lines have for their page numbers.
    fn word_toc_paragraph(
        &self,
        toc: &WordToc,
        old: &[Paragraph],
        level: u8,
        text: &str,
    ) -> Paragraph {
        let style = if toc.caption.is_some() {
            self.styles.find("table of figures")
        } else {
            self.styles.find(&format!("toc {level}"))
        };
        let like = old.iter().find(|p| Some(p.pap.style) == style);
        if let Some(like) = like.or(old.first().filter(|_| toc.caption.is_some())) {
            let chp = like
                .run_bounds()
                .find(|(_, _, c)| !c.hidden)
                .map_or(like.mark_chp, |(_, _, c)| *c);
            let plain = CharProps {
                object: 0,
                link: 0,
                rev: 0,
                comment: 0,
                ..chp
            };
            let mut p = Paragraph::with_text(text, plain, like.pap.clone());
            p.mark_chp = CharProps {
                rev: 0,
                ..like.mark_chp
            };
            return p;
        }
        let style = style.unwrap_or(0);
        let look = self.styles.get(style);
        let mut p = Paragraph::with_text(text, look.chp, look.pap.clone());
        p.pap.style = style;
        if let Some(other) = old.first() {
            p.pap.tabs = other.pap.tabs.clone();
        }
        p
    }

    /// Put `paras` in place of `pair.first..=pair.last`. Returns how many
    /// paragraphs longer the text is, less than 0 when it is shorter.
    pub fn place_word_toc(&mut self, pair: &FieldPair, paras: Vec<Paragraph>) -> isize {
        let old = pair.last + 1 - pair.first;
        let grown = paras.len() as isize - old as isize;
        self.splice(StoryId::Main, pair.first, old, paras);
        grown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contents::{FIELD_END_MARKER, field_start_marker};

    #[test]
    fn reads_the_settings_word_and_libreoffice_write() {
        for (instruction, headings) in [
            (r#"TOC \o "1-3" \h \z \u"#, Some((1, 3))),
            (r"toc \o 2-4 \* MERGEFORMAT", Some((2, 4))),
            (r"TOC \o \h \z \u", Some(ALL)),
            ("TOC", Some(ALL)),
            (r"TOC \h \z \u", Some(ALL)),
            (r"TOC \f \h", None),
            (r#"TOC \h \z \c "Figure""#, None),
        ] {
            let toc = WordToc::parse(instruction).expect(instruction);
            assert_eq!(toc.headings, headings, "{instruction}");
        }
        let toc = WordToc::parse(r#"TOC \n 1-1 \p " - " \l 1-2 \t "My \"Style\",2,Other,1,""#);
        let toc = toc.unwrap();
        assert_eq!(
            toc.styles,
            [("My \"Style\"".to_string(), 2), ("Other".to_string(), 1)]
        );
        assert_eq!(toc.entries, Some((1, 2)));
        assert_eq!(toc.separator, " - ");
        assert!(!toc.has_page_number(1) && toc.has_page_number(2));
        for instruction in [
            r#"TOC \b Part \o "1-3""#,
            r#"TOC \o "1-3" \s chapter \d "-""#,
            r"TOC \f a",
            r#"TOC \o "3-1""#,
            r#"TOC \o "0-3""#,
            r#"TOC \t "Style,x""#,
            r#"TOC \t "Style""#,
            r"TOC \c",
            r"TOC \a Table",
            "TOC stray",
            "INDEX",
            "",
        ] {
            assert_eq!(WordToc::parse(instruction), None, "{instruction}");
        }
    }

    /// Lines of (style, text). A line reading `[` or `]` before its text
    /// starts or ends a field made with `instruction`.
    fn doc(instruction: &str, lines: &[(&str, &str)]) -> Document {
        let mut d = Document::new();
        let marker = CharProps {
            hidden: true,
            field_marker: true,
            ..CharProps::default()
        };
        d.main.paras = lines
            .iter()
            .map(|(style, line)| {
                let id = d.styles.find(style).expect(style);
                let look = d.styles.get(id);
                let text = line.trim_matches(['[', ']']);
                let mut p = Paragraph::with_text(text, look.chp, look.pap.clone());
                p.pap.style = id;
                if line.starts_with('[') {
                    p.insert(0, &field_start_marker(instruction, false), marker);
                }
                if line.ends_with(']') {
                    p.insert(p.len(), FIELD_END_MARKER, marker);
                }
                p
            })
            .collect();
        d
    }

    /// Update the field, every line on page 7, and give the text shown.
    fn update(d: &mut Document) -> Vec<String> {
        let pair = d.word_tocs().remove(0);
        let toc = WordToc::parse(&pair.start.text).unwrap();
        assert!(d.can_replace_word_toc(&pair));
        let lines: Vec<_> = d
            .word_toc_lines(&toc)
            .into_iter()
            .map(|l| (l, "7".to_string()))
            .collect();
        let new = d.word_toc_paragraphs(&pair, &toc, &lines);
        d.place_word_toc(&pair, new);
        d.main.paras.iter().map(shown_text).collect()
    }

    #[test]
    fn an_update_replaces_the_lines_and_keeps_the_field() {
        // The field ends in a paragraph of its own, as Word writes it.
        let mut d = doc(
            r#"TOC \o "1-2" \h"#,
            &[
                ("Normal", "Contents"),
                ("toc 1", "[Old\t1"),
                ("toc 1", "Gone\t2"),
                ("Normal", "]"),
                ("heading 1", "One"),
                ("heading 2", "Part"),
                ("heading 3", "Too deep"),
                ("heading 1", "Two"),
            ],
        );
        // Direct formatting on a line stays with its level.
        d.main.paras[1].pap.left = 333;
        let want = [
            "Contents", "One\t7", "Part\t7", "Two\t7", "", "One", "Part", "Too deep", "Two",
        ];
        assert_eq!(update(&mut d), want);
        assert_eq!(d.main.paras[3].pap.left, 333);
        assert_eq!(d.styles.toc_level(d.main.paras[2].pap.style), Some(2));
        let pair = d.word_tocs().remove(0);
        assert_eq!((pair.first, pair.last), (1, 4));
        assert_eq!(pair.start.text, r#"TOC \o "1-2" \h"#);
        // Nothing left to change.
        let before = d.main.clone();
        assert_eq!(update(&mut d), want);
        assert_eq!(d.main, before);
    }

    #[test]
    fn a_field_that_ends_with_its_last_line_keeps_what_follows() {
        let mut d = doc(
            "TOC",
            &[
                ("toc 1", "[Old\t1]"),
                ("heading 1", "One"),
                ("heading 1", "Two"),
            ],
        );
        d.main.paras[0].mark = Mark::SectionBreak;
        d.main.paras[0].section = Some(Box::new(d.section.clone()));
        assert_eq!(update(&mut d), ["One\t7", "Two\t7", "One", "Two"]);
        assert_eq!(d.main.paras[0].mark, Mark::Paragraph);
        assert!(d.main.paras[0].section.is_none());
        assert_eq!(d.main.paras[1].mark, Mark::SectionBreak);
        assert!(d.main.paras[1].section.is_some());
    }

    #[test]
    fn a_title_in_the_field_stays() {
        let mut d = doc(
            r#"TOC \o "1-9" \u \l 1-9"#,
            &[
                ("Normal", "[Contents"),
                ("toc 1", "Old\t1]"),
                ("heading 1", "One"),
            ],
        );
        let look = d.styles.get(0).clone();
        let title = d.styles.add("Contents Heading", 0, look.pap, look.chp);
        d.main.paras[0].pap.style = title;
        for _ in 0..2 {
            assert_eq!(update(&mut d), ["Contents", "One\t7", "One"]);
            assert_eq!(d.main.paras[0].pap.style, title);
        }
    }

    #[test]
    fn a_list_of_captions_has_only_those_of_its_name() {
        let mut d = doc(
            r#"TOC \h \c "Table""#,
            &[
                ("toc 1", "[Old\t1]"),
                ("Normal", "Table 1. Lamps"),
                ("Normal", "Figure 1"),
            ],
        );
        let marker = CharProps {
            hidden: true,
            field_marker: true,
            ..CharProps::default()
        };
        for (i, name, at) in [(1, "Table", 6), (2, "Figure", 7)] {
            let p = &mut d.main.paras[i];
            p.insert(at + 1, FIELD_END_MARKER, marker);
            p.insert(
                at,
                &field_start_marker(&format!("SEQ {name}"), false),
                marker,
            );
        }
        assert_eq!(
            update(&mut d),
            ["Table 1. Lamps\t7", "Table 1. Lamps", "Figure 1"]
        );
    }

    #[test]
    fn lines_for_outline_levels_are_counted_before_they_are_lost() {
        let lines = [
            ("toc 1", "[1\tOne\t1"),
            ("toc 1", "Set by hand\t2"),
            ("toc 1", "Deleted since\t3]"),
            ("heading 1", "One"),
            ("Normal", "Set by hand"),
        ];
        for (instruction, lost) in [(r#"TOC \o "1-3" \u"#, 1), (r#"TOC \o "1-3""#, 0)] {
            let d = doc(instruction, &lines);
            let pair = d.word_tocs().remove(0);
            let toc = WordToc::parse(instruction).unwrap();
            assert_eq!(d.word_toc_lost_lines(&pair, &toc), lost, "{instruction}");
        }
    }
}
