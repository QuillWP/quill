//! The original's editing tools that work on the text itself: Change Case,
//! Sort, Calculate, Renumber and Bullet.

use crate::document::{Document, StoryId};
use crate::para::{Mark, Paragraph, chars};
use crate::props::{StyleId, TWIPS_PER_INCH, Twips};
use crate::story::Position;
use crate::table;
use std::cmp::Ordering;

/// Format > Change Case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    Upper,
    Lower,
    Title,
    Sentence,
    Toggle,
}

/// Rebuild `p` with the text in `start..end` passed through `f` run by
/// run, so each piece keeps its format. `f` sees each character and the
/// one before it. Returns the new end offset.
fn map_text(
    p: &Paragraph,
    start: usize,
    end: usize,
    f: &mut impl FnMut(char, Option<char>) -> String,
) -> (Paragraph, usize) {
    let mut out = Paragraph::new(p.pap.clone(), p.mark_chp);
    out.mark = p.mark;
    out.row = p.row.clone();
    let mut prev = p.text[..start].chars().next_back();
    let mut new_end = end;
    // Where letters are longer or shorter than they were.
    let mut grown: Vec<(usize, isize)> = Vec::new();
    let mut at = 0;
    for (s, e, chp) in p.run_bounds() {
        let mut piece = String::new();
        for (i, c) in p.text[s..e].char_indices() {
            let pos = s + i;
            if pos >= start && pos < end {
                let mapped = f(c, prev);
                new_end = new_end + mapped.len() - c.len_utf8();
                if mapped.len() != c.len_utf8() {
                    grown.push((pos, mapped.len() as isize - c.len_utf8() as isize));
                }
                piece.push_str(&mapped);
            } else {
                piece.push(c);
            }
            prev = Some(c);
        }
        out.insert(at, &piece, *chp);
        at += piece.len();
    }
    if out.len() == p.len() {
        // The same letters, small or capital.
        out.identity = p.identity.clone();
        out.bookmarks = p.bookmarks.clone();
    }
    out.controls = p.controls.clone();
    out.controls.map(|at| {
        let before = grown.iter().take_while(|(pos, _)| *pos < at);
        at.saturating_add_signed(before.map(|(_, by)| by).sum())
    });
    (out, new_end)
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '\'' || c == '’'
}

/// Change the case of `start..end`. Returns the new end, which moves when
/// a letter changes length (ß becomes SS).
pub fn change_case(
    doc: &mut Document,
    story: StoryId,
    start: Position,
    end: Position,
    case: Case,
) -> Position {
    let (start, end) = (start.min(end), start.max(end));
    let paras = &doc.story(story).paras;
    let mut new = Vec::new();
    let mut new_end = end;
    // Sentence case starts a sentence at the selection and after . ! ?
    let mut sentence_start = true;
    for (i, p) in paras.iter().enumerate().take(end.para + 1).skip(start.para) {
        let s = if i == start.para { start.offset } else { 0 };
        let e = if i == end.para { end.offset } else { p.len() };
        if i != start.para {
            sentence_start = true;
        }
        let mut f = |c: char, prev: Option<char>| -> String {
            match case {
                Case::Upper => c.to_uppercase().collect(),
                Case::Lower => c.to_lowercase().collect(),
                Case::Toggle => {
                    if c.is_uppercase() {
                        c.to_lowercase().collect()
                    } else {
                        c.to_uppercase().collect()
                    }
                }
                Case::Title => {
                    if prev.is_none_or(|p| !is_word_char(p)) {
                        c.to_uppercase().collect()
                    } else {
                        c.to_lowercase().collect()
                    }
                }
                Case::Sentence => {
                    let out = if sentence_start && c.is_alphabetic() {
                        sentence_start = false;
                        c.to_uppercase().collect()
                    } else {
                        c.to_lowercase().collect()
                    };
                    if matches!(c, '.' | '!' | '?') {
                        sentence_start = true;
                    }
                    out
                }
            }
        };
        let (q, e2) = map_text(p, s, e, &mut f);
        if i == end.para {
            new_end = Position::new(i, e2);
        }
        new.push(q);
    }
    if new[..] != doc.story(story).paras[start.para..=end.para] {
        let n = new.len();
        doc.splice(story, start.para, n, new);
    }
    new_end
}

/// Compare two texts the way Sort does: ignoring case and leading spaces,
/// with runs of digits compared as numbers.
pub fn sort_compare(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.trim_start(), b.trim_start());
    let mut x = a.chars().peekable();
    let mut y = b.chars().peekable();
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(c), Some(d)) if c.is_ascii_digit() && d.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = x.peek().copied().filter(char::is_ascii_digit) {
                    na.push(c);
                    x.next();
                }
                let mut nb = String::new();
                while let Some(d) = y.peek().copied().filter(char::is_ascii_digit) {
                    nb.push(d);
                    y.next();
                }
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(c), Some(d)) => {
                let (lc, ld) = (c.to_lowercase().next(), d.to_lowercase().next());
                if lc != ld {
                    return lc.cmp(&ld);
                }
                x.next();
                y.next();
            }
        }
    }
}

/// Tools > Sort: put paragraphs `first..=last` in order. Inside a table
/// whole rows move, ordered by the cell in column `column`. Returns false
/// if there was nothing to sort.
pub fn sort(
    doc: &mut Document,
    story: StoryId,
    first: usize,
    last: usize,
    column: usize,
    descending: bool,
) -> bool {
    let paras = &doc.story(story).paras;
    // Each item is a group of paragraphs that moves together and its key.
    let mut items: Vec<(String, Vec<Paragraph>)> = Vec::new();
    let span_first;
    let span_last;
    if paras[first].pap.in_table {
        let all = table::table_rows(paras, first);
        let rows: Vec<_> = all
            .iter()
            .filter(|r| r.end >= first && r.first <= last)
            .cloned()
            .collect();
        // Inside one row, the whole table is sorted.
        let rows = if rows.len() < 2 { all } else { rows };
        let (Some(a), Some(b)) = (rows.first(), rows.last()) else {
            return false;
        };
        span_first = a.first;
        span_last = b.end;
        for r in &rows {
            let key = match r.cells.get(column).or(r.cells.first()) {
                Some(&(a, b)) => paras[a..=b]
                    .iter()
                    .map(|p| p.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
                None => String::new(),
            };
            items.push((key, paras[r.first..=r.end].to_vec()));
        }
    } else {
        span_first = first;
        span_last = last;
        for p in &paras[first..=last] {
            if p.pap.in_table || p.mark != Mark::Paragraph {
                return false;
            }
            items.push((p.text.clone(), vec![p.clone()]));
        }
    }
    if items.len() < 2 {
        return false;
    }
    items.sort_by(|a, b| {
        let o = sort_compare(&a.0, &b.0);
        if descending { o.reverse() } else { o }
    });
    let new: Vec<Paragraph> = items.into_iter().flat_map(|(_, ps)| ps).collect();
    if new[..] != doc.story(story).paras[span_first..=span_last] {
        doc.splice(story, span_first, span_last - span_first + 1, new);
    }
    true
}

// ----- Calculate -----

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Op(char),
    Open,
    Close,
}

/// How the numbers were written, so the answer can be written alike.
#[derive(Clone, Copy, Debug, Default)]
struct Style {
    decimals: usize,
    dollars: bool,
    commas: bool,
    divided: bool,
}

fn tokenize(text: &str, style: &mut Style) -> Vec<Tok> {
    let cs: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c.is_ascii_digit() || (c == '.' && cs.get(i + 1).is_some_and(char::is_ascii_digit)) {
            let mut s = String::new();
            let mut decimals = None;
            while i < cs.len() {
                let d = cs[i];
                if d.is_ascii_digit() {
                    s.push(d);
                    if let Some(n) = decimals.as_mut() {
                        *n += 1;
                    }
                } else if d == ','
                    && decimals.is_none()
                    && cs.get(i + 1).is_some_and(char::is_ascii_digit)
                {
                    style.commas = true;
                } else if d == '.' && decimals.is_none() {
                    s.push('.');
                    decimals = Some(0);
                } else {
                    break;
                }
                i += 1;
            }
            style.decimals = style.decimals.max(decimals.unwrap_or(0));
            let mut v: f64 = s.parse().unwrap_or(0.0);
            if cs.get(i) == Some(&'%') {
                v /= 100.0;
                i += 1;
            }
            out.push(Tok::Num(v));
            continue;
        }
        match c {
            '$' => style.dollars = true,
            '+' | '-' | '*' | '/' | '^' => {
                if c == '/' {
                    style.divided = true;
                }
                out.push(Tok::Op(c));
            }
            '(' => out.push(Tok::Open),
            ')' => out.push(Tok::Close),
            _ => {}
        }
        i += 1;
    }
    out
}

/// How deep parentheses and powers may nest in a calculation. The parser
/// calls itself for each, so text full of "(" would run out of stack.
const MAX_NESTING: usize = 200;

struct Parser {
    toks: Vec<Tok>,
    at: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<Tok> {
        self.toks.get(self.at).copied()
    }

    /// Sums, with numbers side by side (a column of figures) added up.
    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product()?;
        loop {
            match self.peek() {
                Some(Tok::Op('+')) => {
                    self.at += 1;
                    v += self.product()?;
                }
                Some(Tok::Op('-')) => {
                    self.at += 1;
                    v -= self.product()?;
                }
                Some(Tok::Num(_)) | Some(Tok::Open) => v += self.product()?,
                _ => return Some(v),
            }
        }
    }

    fn product(&mut self) -> Option<f64> {
        let mut v = self.power()?;
        loop {
            match self.peek() {
                Some(Tok::Op('*')) => {
                    self.at += 1;
                    v *= self.power()?;
                }
                Some(Tok::Op('/')) => {
                    self.at += 1;
                    let d = self.power()?;
                    if d == 0.0 {
                        return None;
                    }
                    v /= d;
                }
                _ => return Some(v),
            }
        }
    }

    /// A number, sign or parenthesis with its powers. Every way the parser
    /// calls itself comes through here, so this is where depth is counted.
    fn power(&mut self) -> Option<f64> {
        if self.depth >= MAX_NESTING {
            return None;
        }
        self.depth += 1;
        let v = self.raised();
        self.depth -= 1;
        v
    }

    fn raised(&mut self) -> Option<f64> {
        let base = self.unary()?;
        if self.peek() == Some(Tok::Op('^')) {
            self.at += 1;
            let e = self.power()?;
            return Some(base.powf(e));
        }
        Some(base)
    }

    fn unary(&mut self) -> Option<f64> {
        let mut negative = false;
        while let Some(Tok::Op(sign @ ('-' | '+'))) = self.peek() {
            negative ^= sign == '-';
            self.at += 1;
        }
        let v = self.operand()?;
        Some(if negative { -v } else { v })
    }

    fn operand(&mut self) -> Option<f64> {
        match self.peek()? {
            Tok::Num(v) => {
                self.at += 1;
                Some(v)
            }
            Tok::Open => {
                self.at += 1;
                let lone = matches!(
                    self.toks.get(self.at..self.at + 2),
                    Some([Tok::Num(_), Tok::Close])
                );
                let v = self.sum()?;
                if self.peek() == Some(Tok::Close) {
                    self.at += 1;
                }
                // A number alone in parentheses is negative, as in accounts.
                Some(if lone { -v } else { v })
            }
            _ => None,
        }
    }
}

fn group_thousands(digits: &str) -> String {
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Tools > Calculate: work out the numbers and operators in `text`. The
/// answer is written with as many decimals as the numbers had, and with a
/// dollar sign or thousands commas if they used them. None if there is
/// nothing to work out.
pub fn calculate(text: &str) -> Option<String> {
    let mut style = Style::default();
    let toks = tokenize(text, &mut style);
    if !toks.iter().any(|t| matches!(t, Tok::Num(_))) {
        return None;
    }
    let mut p = Parser {
        toks,
        at: 0,
        depth: 0,
    };
    let v = p.sum()?;
    if !v.is_finite() {
        return None;
    }
    let mut decimals = style.decimals;
    if decimals == 0 && style.divided && v.fract().abs() > 1e-9 {
        decimals = 2;
    }
    let s = format!("{:.*}", decimals, v.abs());
    let (int, frac) = match s.split_once('.') {
        Some((i, f)) => (i.to_string(), Some(f.to_string())),
        None => (s.clone(), None),
    };
    let int = if style.commas {
        group_thousands(&int)
    } else {
        int
    };
    let mut out = String::new();
    let rounded_zero = s.chars().all(|c| c == '0' || c == '.');
    if v < 0.0 && !rounded_zero {
        out.push('-');
    }
    if style.dollars {
        out.push('$');
    }
    out.push_str(&int);
    if let Some(f) = frac {
        out.push('.');
        out.push_str(&f);
    }
    Some(out)
}

// ----- Renumber -----

/// Tools > Renumber's Numbers setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Numbers {
    /// 1, 2, 3.
    Plain,
    /// 1, 1.1, 1.2, 2 by outline level.
    Outline,
    /// Like the first numbered paragraph.
    ByExample,
    Remove,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Renumber {
    /// Only paragraphs that already start with a number.
    pub only_numbered: bool,
    pub start: u32,
    /// An example of the number, like "1." or "(a)" or "IV)". Empty for
    /// the default "1.".
    pub format: String,
    pub numbers: Numbers,
}

/// The largest first number the Renumber dialog accepts.
pub const MAX_RENUMBER_START: u32 = 32_767;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Numeral {
    Arabic,
    UpperLetter,
    LowerLetter,
    UpperRoman,
    LowerRoman,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct NumFormat {
    before: String,
    numeral: Numeral,
    after: String,
}

impl NumFormat {
    fn parse(s: &str) -> Option<NumFormat> {
        let s = s.trim();
        let start = s.find(|c: char| c.is_alphanumeric())?;
        let body_len = s[start..]
            .find(|c: char| !c.is_alphanumeric())
            .unwrap_or(s.len() - start);
        let body = &s[start..start + body_len];
        let numeral = if body.chars().all(|c| c.is_ascii_digit()) {
            Numeral::Arabic
        } else if body.chars().all(|c| "IVXLCDM".contains(c)) && body != "D" && body != "C" {
            Numeral::UpperRoman
        } else if body.chars().all(|c| "ivxlcdm".contains(c)) && body != "d" && body != "c" {
            Numeral::LowerRoman
        } else if body.chars().all(|c| c.is_ascii_uppercase()) {
            Numeral::UpperLetter
        } else if body.chars().all(|c| c.is_ascii_lowercase()) {
            Numeral::LowerLetter
        } else {
            return None;
        };
        let after = &s[start + body_len..];
        // Only the punctuation straight after the number counts.
        let after: String = after.chars().take_while(|c| ".)]:".contains(*c)).collect();
        Some(NumFormat {
            before: s[..start].to_string(),
            numeral,
            after,
        })
    }

    fn write(&self, n: u32) -> String {
        format!("{}{}{}", self.before, numeral(self.numeral, n), self.after)
    }
}

/// Lower-case roman numerals; empty for 0, as a list that starts there shows.
fn roman(n: u32) -> String {
    if n == 0 {
        return String::new();
    }
    crate::numfmt::roman(n as i32).to_lowercase()
}

/// Alphabetic numbering: 1 is a, 26 is z, 27 is aa.
pub fn alphabetic_number(mut n: u32) -> String {
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push((b'a' + (n % 26) as u8) as char);
        n /= 26;
    }
    out.iter().rev().collect()
}

fn numeral(kind: Numeral, n: u32) -> String {
    match kind {
        Numeral::Arabic => n.to_string(),
        Numeral::LowerLetter => alphabetic_number(n),
        Numeral::UpperLetter => alphabetic_number(n).to_uppercase(),
        Numeral::LowerRoman if n <= 3_999 => roman(n),
        Numeral::UpperRoman if n <= 3_999 => roman(n).to_uppercase(),
        Numeral::LowerRoman | Numeral::UpperRoman => n.to_string(),
    }
}

/// The number at the start of a paragraph and the space or tab after it:
/// "1. ", "(a)\t", "2.3\t", "IV) ". Returns its length in bytes and the
/// number as written, without the separator.
pub fn leading_number(text: &str) -> Option<(usize, &str)> {
    let mut i = 0;
    let b = text.as_bytes();
    if b.first() == Some(&b'(') {
        i += 1;
    }
    let body_start = i;
    while i < b.len()
        && (b[i].is_ascii_alphanumeric()
            || (b[i] == b'.' && i + 1 < b.len() && b[i + 1].is_ascii_alphanumeric()))
    {
        i += 1;
    }
    let body = &text[body_start..i];
    if body.is_empty() {
        return None;
    }
    let numeric = body.chars().all(|c| c.is_ascii_digit() || c == '.');
    let single_letter = body.len() == 1 && body.chars().all(|c| c.is_ascii_alphabetic());
    let roman = body.chars().all(|c| "ivxlcdmIVXLCDM".contains(c));
    let mut punct = false;
    while i < b.len() && matches!(b[i], b'.' | b')' | b']' | b':') {
        i += 1;
        punct = true;
    }
    let number_end = i;
    // Multi-letter labels use a tab, so "See. Next paragraph" is prose.
    let alphabetic = body.len() > 1
        && b.get(i) == Some(&b'\t')
        // Even at the largest start and document size, each level needs
        // at most four letters. Leave longer words alone.
        && body.split('.').all(|part| part.len() <= 4)
        && (body.bytes().all(|c| c.is_ascii_lowercase() || c == b'.')
            || body.bytes().all(|c| c.is_ascii_uppercase() || c == b'.'));
    if !(numeric || single_letter || roman || alphabetic) {
        return None;
    }
    match b.get(i) {
        Some(b'\t') => {}
        Some(b' ') if punct => {}
        // Letters and Roman numerals need punctuation, or "I think" would
        // count as numbered.
        None if punct || numeric => {}
        _ => return None,
    }
    if !punct && !numeric && b.get(i) != Some(&b'\t') {
        return None;
    }
    if i < b.len() {
        i += 1;
    }
    Some((i, &text[..number_end]))
}

/// A paragraph's outline level for 1.1 numbering: the heading style's
/// level, or one level per half inch of left indent.
fn level(doc: &Document, p: &Paragraph) -> usize {
    let name = &doc.styles.get(p.pap.style).name;
    if let Some(n) = name
        .to_ascii_lowercase()
        .strip_prefix("heading ")
        .and_then(|n| n.trim().parse::<usize>().ok())
    {
        return n.clamp(1, 9) - 1;
    }
    (p.pap.left.max(0) / (TWIPS_PER_INCH / 2)) as usize
}

/// Tools > Renumber over paragraphs `first..=last`. Empty paragraphs and
/// table end marks are skipped.
pub fn renumber(doc: &mut Document, story: StoryId, first: usize, last: usize, opts: &Renumber) {
    let paras = &doc.story(story).paras;
    let example = match opts.numbers {
        Numbers::ByExample => paras[first..=last]
            .iter()
            .find_map(|p| leading_number(&p.text))
            .and_then(|(_, n)| {
                NumFormat::parse(n.rsplit('.').find(|s| !s.is_empty()).unwrap_or(n)).map(|mut f| {
                    // "1." parses its body as "1" and loses the dot; keep it.
                    if n.ends_with('.') && f.after.is_empty() {
                        f.after = ".".into();
                    }
                    f
                })
            }),
        _ => None,
    };
    let fmt = example
        .or_else(|| NumFormat::parse(&opts.format))
        .unwrap_or(NumFormat {
            before: String::new(),
            numeral: Numeral::Arabic,
            after: ".".into(),
        });
    let mut counters = [0u32; 9];
    let mut started = false;
    let mut new = Vec::new();
    for p in &paras[first..=last] {
        let mut q = p.clone();
        let existing = leading_number(&p.text);
        let skip = p.text.is_empty()
            || p.mark == Mark::RowEnd
            || (opts.only_numbered && existing.is_none())
            || (opts.numbers == Numbers::Remove && existing.is_none());
        if skip {
            new.push(q);
            continue;
        }
        // Keep the separator the paragraph had, a tab by default.
        let sep = match existing {
            Some((len, n)) if len > n.len() => p.text[n.len()..len].to_string(),
            _ => chars::TAB.to_string(),
        };
        let chp = q.chp_of_char(0);
        if let Some((len, _)) = existing {
            q.remove(0, len);
        }
        if opts.numbers != Numbers::Remove {
            let lv = if opts.numbers == Numbers::Outline {
                level(doc, p)
            } else {
                0
            };
            if !started {
                counters[lv] = opts.start.clamp(1, MAX_RENUMBER_START) - 1;
                started = true;
            }
            counters[lv] = counters[lv].saturating_add(1);
            for c in counters.iter_mut().skip(lv + 1) {
                *c = 0;
            }
            let number = if opts.numbers == Numbers::Outline {
                let parts: Vec<String> = counters[..=lv]
                    .iter()
                    .map(|&n| numeral(fmt.numeral, n.max(1)))
                    .collect();
                format!("{}{}{}", fmt.before, parts.join("."), fmt.after)
            } else {
                fmt.write(counters[0])
            };
            let mut label = format!("{number}{sep}");
            if matches!(fmt.numeral, Numeral::LowerLetter | Numeral::UpperLetter)
                && sep == " "
                && leading_number(&label).is_none()
            {
                label.pop();
                label.push(chars::TAB);
            }
            q.insert(0, &label, chp);
        }
        new.push(q);
    }
    if new[..] != doc.story(story).paras[first..=last] {
        let n = new.len();
        doc.splice(story, first, n, new);
    }
}

/// How far each level of a nested list is indented: as far as the List
/// Item style hangs its mark, so a sublist's marks sit under the text of
/// the item above them.
pub const LIST_STEP: Twips = TWIPS_PER_INCH / 4;

/// Bullets by level, so a sublist's stand apart from the list round it.
const BULLETS: [&str; 3] = ["•", "\u{25E6}", "\u{25AA}"];

/// A list paragraph's level, from its left indent: 1 at one step (the
/// indent a typed list's first level takes), 2 for a list nested under that, and so on. Indents
/// within half a step of each other are one level, so a list from another
/// program a few twips off still lines up.
pub fn list_level(p: &Paragraph) -> i32 {
    (p.pap.left + LIST_STEP / 2).div_euclid(LIST_STEP)
}

/// The bullet for a list at `level`.
fn bullet_at(level: i32) -> &'static str {
    BULLETS[(level - 1).rem_euclid(BULLETS.len() as i32) as usize]
}

/// A story's paragraphs read as lists, which may nest. The List Paragraph style
/// is looked up once, since renumbering runs after every edit in a list.
struct Lists<'a> {
    paras: &'a [Paragraph],
    item: Option<StyleId>,
}

impl<'a> Lists<'a> {
    fn new(doc: &'a Document, story: StoryId) -> Self {
        Lists {
            paras: &doc.story(story).paras,
            item: doc.styles.find("List Paragraph"),
        }
    }

    /// See `is_list_item`.
    fn is_item(&self, i: usize) -> bool {
        self.paras
            .get(i)
            .is_some_and(|p| list_mark_len(&p.text).is_some() || self.is_numbered(i))
    }

    /// Whether paragraph `i` is a numbered item rather than a bulleted one.
    fn is_numbered(&self, i: usize) -> bool {
        let p = &self.paras[i];
        numbered_mark_len(&p.text).is_some() && self.item == Some(p.pap.style)
    }

    fn level(&self, i: usize) -> i32 {
        list_level(&self.paras[i])
    }

    /// Whether item `i` and the paragraph after it are in one run of list
    /// items: `i` does not end a table cell, row or section, both are as
    /// many tables deep, and the next is an item.
    fn joins_next(&self, i: usize) -> bool {
        let p = self.paras;
        i + 1 < p.len()
            && p[i].mark == Mark::Paragraph
            && p[i].pap.level() == p[i + 1].pap.level()
            && self.is_item(i + 1)
    }

    /// The first and last paragraphs of the run of list items, of every
    /// level, round item `i`.
    fn block(&self, i: usize) -> (usize, usize) {
        let mut from = i;
        while from > 0 && self.is_item(from - 1) && self.joins_next(from - 1) {
            from -= 1;
        }
        let mut to = i;
        while self.joins_next(to) {
            to += 1;
        }
        (from, to)
    }

    /// The items of the list item `i` is in: the items of its level round
    /// it, past the lists nested in it, up to a shallower item or the end of
    /// the run of items.
    fn run(&self, i: usize) -> Vec<usize> {
        let (from, to) = self.block(i);
        let level = self.level(i);
        let mut j = i;
        while j > from && self.level(j - 1) >= level {
            j -= 1;
        }
        let mut run = Vec::new();
        for k in j..=to {
            match self.level(k).cmp(&level) {
                Ordering::Less => break,
                Ordering::Equal => run.push(k),
                Ordering::Greater => {}
            }
        }
        run
    }

    /// The nearest item above item `i`, in its run of items, that is no
    /// deeper than `level`: the item a list at `level` would follow, or be
    /// nested under.
    fn above(&self, i: usize, level: i32) -> Option<usize> {
        let (from, _) = self.block(i);
        (from..i).rev().find(|&j| self.level(j) <= level)
    }

    /// The length of item `i`'s mark and its tab.
    fn mark_len(&self, i: usize) -> usize {
        item_mark_len(&self.paras[i].text)
    }
}

/// The length of the mark and tab starting a list item's `text`.
fn item_mark_len(text: &str) -> usize {
    list_mark_len(text)
        .or_else(|| numbered_mark_len(text))
        .unwrap_or(0)
}

/// `p`, an item whose mark and tab are `len` bytes, marked `mark` instead.
fn remark(p: &mut Paragraph, len: usize, mark: &str) {
    let chp = p.chp_at(0);
    p.remove(0, len);
    p.insert(0, &format!("{mark}\t"), chp);
}

/// The mark a bulleted item at `level` takes: the bullet for its level if
/// it has one of Quill's bullets or none, else its own (a typed "-" stays).
fn bullet_mark(text: &str, level: i32) -> String {
    let own = &text[..list_mark_len(text).map_or(0, |len| len - 1)];
    if own.is_empty() || BULLETS.contains(&own) {
        bullet_at(level).to_string()
    } else {
        own.to_string()
    }
}

/// Put the `changed` paragraphs in place of those at their indexes, as one
/// change. Returns whether any differed.
fn put_paras(doc: &mut Document, story: StoryId, changed: Vec<(usize, Paragraph)>) -> bool {
    let paras = &doc.story(story).paras;
    let changed: Vec<_> = changed
        .into_iter()
        .filter(|(i, p)| paras[*i] != *p)
        .collect();
    let (Some(first), Some(last)) = (
        changed.iter().map(|c| c.0).min(),
        changed.iter().map(|c| c.0).max(),
    ) else {
        return false;
    };
    let mut new: Vec<Paragraph> = paras[first..=last].to_vec();
    for (i, p) in changed {
        new[i - first] = p;
    }
    let n = new.len();
    doc.splice(story, first, n, new);
    true
}

/// Insert > Bullet: a bullet and a tab at the start of each paragraph,
/// with a quarter-inch hanging indent, in the List Paragraph style. On items of
/// a list it nests them under the item above, or changes the list they
/// are at the top of (see `set_list_marks`).
pub fn bullet(doc: &mut Document, story: StoryId, first: usize, last: usize) {
    set_list_marks(doc, story, first, last, false);
}

/// A numbered list: "1." and a tab at the start of each paragraph, counting
/// up, in the List Paragraph style. On items of a list it nests them under the
/// item above, or numbers the list they are at the top of (see
/// `set_list_marks`).
pub fn numbered(doc: &mut Document, story: StoryId, first: usize, last: usize) {
    set_list_marks(doc, story, first, last, true);
}

/// Make paragraphs `first..=last` a numbered list (or, with `numbered`
/// false, a bulleted one), for Insert > Bullet and Insert > Numbered List:
///
/// - On items of a list, and only items, with an item above them to nest
///   under, they become a list of that kind nested one level under it,
///   numbered from 1. Lists already nested in them move with them.
/// - On items at the top of a list, with nothing above to nest under, each
///   list of their level that the selection reaches changes kind, as
///   Change to Numbered List does.
/// - On a selection with other paragraphs in it, every one of them is made
///   a list of that kind: at the first item's level when the selection
///   starts on an item, else a new list. Items nested deeper than that
///   stay as they are, so a sublist inside the selection is kept.
fn set_list_marks(doc: &mut Document, story: StoryId, first: usize, last: usize, numbered: bool) {
    let lists = Lists::new(doc, story);
    let chosen: Vec<usize> = (first..=last)
        .filter(|&i| lists.paras[i].mark != Mark::RowEnd)
        .collect();
    let Some(&top) = chosen.first() else {
        return;
    };
    if chosen.iter().all(|&i| lists.is_item(i)) {
        let level = lists.level(top);
        if lists.above(top, level).is_some() {
            nest_items(doc, story, first, last, numbered);
            return;
        }
        // Each list of the first item's level the selection reaches.
        let mut done: Vec<usize> = Vec::new();
        let mut starts = Vec::new();
        for &i in &chosen {
            if lists.level(i) == level && !done.contains(&i) {
                done.extend(lists.run(i));
                starts.push(i);
            }
        }
        for i in starts {
            convert_list(doc, story, i, numbered);
        }
        return;
    }
    // The level the list is made at: the first item's, if it starts on one.
    let at = lists
        .is_item(top)
        .then(|| (lists.level(top), lists.paras[top].pap.left));
    let mut n = 0;
    let changed: Vec<(usize, Paragraph)> = chosen
        .iter()
        .filter(|&&i| !(lists.is_item(i) && at.is_some_and(|(level, _)| lists.level(i) > level)))
        .map(|&i| {
            let mut q = lists.paras[i].clone();
            n += 1;
            let level = at.map_or(1, |(level, _)| level);
            let mark = if numbered {
                format!("{n}.")
            } else {
                bullet_mark(&q.text, level)
            };
            if lists.is_item(i) {
                if numbered && !lists.is_numbered(i) {
                    take_list_style(doc, &mut q);
                }
                remark(&mut q, lists.mark_len(i), &mark);
            } else {
                take_list_style(doc, &mut q);
                add_list_mark(&mut q, &mark);
            }
            if let Some((_, left)) = at {
                q.pap.left = left;
                q.pap.first = -LIST_STEP;
            }
            (i, q)
        })
        .collect();
    put_paras(doc, story, changed);
    renumber_list(doc, story, top);
}

/// Nest paragraphs `first..=last`, the first an item of a list with an item
/// above it, one level under that item as a new list, numbered from 1 (or
/// bulleted). Items deeper than the first move with it and keep their kind;
/// other paragraphs among them become items of the new list.
fn nest_items(doc: &mut Document, story: StoryId, first: usize, last: usize, numbered: bool) {
    let lists = Lists::new(doc, story);
    let level = lists.level(first);
    let left = lists.paras[first].pap.left + LIST_STEP;
    let mut n = 0;
    let changed: Vec<(usize, Paragraph)> = (first..=last)
        .filter(|&i| lists.paras[i].mark != Mark::RowEnd)
        .map(|i| {
            let mut q = lists.paras[i].clone();
            if lists.is_item(i) && lists.level(i) > level {
                q.pap.left += LIST_STEP;
                if !lists.is_numbered(i) {
                    let mark = bullet_mark(&q.text, lists.level(i) + 1);
                    remark(&mut q, lists.mark_len(i), &mark);
                }
                return (i, q);
            }
            n += 1;
            let mark = if numbered {
                format!("{n}.")
            } else {
                bullet_at(level + 1).to_string()
            };
            if lists.is_item(i) {
                if numbered && !lists.is_numbered(i) {
                    take_list_style(doc, &mut q);
                }
                remark(&mut q, lists.mark_len(i), &mark);
            } else {
                take_list_style(doc, &mut q);
                add_list_mark(&mut q, &mark);
            }
            q.pap.left = left;
            q.pap.first = -LIST_STEP;
            (i, q)
        })
        .collect();
    put_paras(doc, story, changed);
    renumber_list(doc, story, first);
}

/// Whether `p` is an item of a list: a bullet and a tab, or a number and a
/// tab in a paragraph that has the List Paragraph style (a number and a tab
/// alone could be typed text).
pub fn is_list_item(doc: &Document, p: &Paragraph) -> bool {
    list_mark_len(&p.text).is_some()
        || (numbered_mark_len(&p.text).is_some()
            && doc.styles.find("List Paragraph") == Some(p.pap.style))
}

/// Change the list that paragraph `para` is in to a numbered list (or,
/// with `numbered` false, a bulleted one): the items of its level round
/// it. Lists nested in it, and the list it is nested in, stay as they are.
/// Returns whether `para` is in a list.
pub fn convert_list(doc: &mut Document, story: StoryId, para: usize, numbered: bool) -> bool {
    let lists = Lists::new(doc, story);
    if !lists.is_item(para) {
        return false;
    }
    let changed: Vec<(usize, Paragraph)> = lists
        .run(para)
        .into_iter()
        .enumerate()
        .map(|(k, i)| {
            let mut q = lists.paras[i].clone();
            let mark = if numbered {
                format!("{}.", k + 1)
            } else {
                bullet_mark(&q.text, lists.level(i))
            };
            if numbered && !lists.is_numbered(i) {
                take_list_style(doc, &mut q);
            }
            remark(&mut q, lists.mark_len(i), &mark);
            (i, q)
        })
        .collect();
    put_paras(doc, story, changed);
    renumber_list(doc, story, para);
    true
}

/// Whether Tab (`deeper`) or Shift-Tab can move any of the list items
/// among paragraphs `first..=last` a level (see `movable`).
pub fn can_change_list_level(
    doc: &Document,
    story: StoryId,
    first: usize,
    last: usize,
    deeper: bool,
) -> bool {
    let lists = Lists::new(doc, story);
    !movable(&lists, first, last, deeper).is_empty()
}

/// The list items among paragraphs `first..=last` that can move a level
/// in (`deeper`) or out, grouped by the run of items each is in. An item
/// moves in when there is an item above it to nest under, so the first
/// item of a list stays; it moves out when it is nested in another item.
fn movable(lists: &Lists, first: usize, last: usize, deeper: bool) -> Vec<Vec<usize>> {
    let can = |i: usize| {
        let level = lists.level(i);
        if deeper {
            lists.above(i, level).is_some()
        } else {
            lists.above(i, level - 1).is_some()
        }
    };
    let mut blocks: Vec<Vec<usize>> = Vec::new();
    let mut i = first;
    while i <= last {
        if !lists.is_item(i) {
            i += 1;
            continue;
        }
        let (_, to) = lists.block(i);
        let end = to.min(last);
        let items: Vec<usize> = (i..=end).filter(|&k| lists.is_item(k) && can(k)).collect();
        if !items.is_empty() {
            blocks.push(items);
        }
        i = end + 1;
    }
    blocks
}

/// Tab (`deeper`) or Shift-Tab on the list items among paragraphs
/// `first..=last`, in every run of items the selection reaches: move each
/// one that can (see `movable`) a level in or out. An item joins the list
/// of its new level just above it, taking its kind (bullets or numbers);
/// with none there it starts a new one, numbered from 1. Returns false,
/// changing nothing, where no item can move.
pub fn change_list_level(
    doc: &mut Document,
    story: StoryId,
    first: usize,
    last: usize,
    deeper: bool,
) -> bool {
    if !can_change_list_level(doc, story, first, last, deeper) {
        return false;
    }
    let lists = Lists::new(doc, story);
    let step = if deeper { LIST_STEP } else { -LIST_STEP };
    let mut changed: Vec<(usize, Paragraph)> = Vec::new();
    let blocks = movable(&lists, first, last, deeper);
    for moved in &blocks {
        let (from, to) = lists.block(moved[0]);
        // The run of items as it will be, to see which list each moved
        // item lands in.
        let mut new: Vec<Paragraph> = lists.paras[from..=to].to_vec();
        for &i in moved {
            new[i - from].pap.left += step;
        }
        for &i in moved {
            let level = list_level(&new[i - from]);
            let joins = (from..i)
                .rev()
                .find(|&j| list_level(&new[j - from]) <= level)
                .filter(|&j| list_level(&new[j - from]) == level);
            let numbered = match joins {
                Some(j) => {
                    numbered_mark_len(&new[j - from].text).is_some()
                        && lists.item == Some(new[j - from].pap.style)
                }
                None => lists.is_numbered(i),
            };
            let q = &mut new[i - from];
            // A number is put right by the renumbering below.
            let mark = if numbered {
                "1.".to_string()
            } else {
                bullet_mark(&q.text, level)
            };
            if numbered && !lists.is_numbered(i) {
                take_list_style(doc, q);
            }
            let len = item_mark_len(&q.text);
            remark(q, len, &mark);
        }
        changed.extend(moved.iter().map(|&i| (i, new[i - from].clone())));
    }
    put_paras(doc, story, changed);
    for moved in &blocks {
        renumber_list(doc, story, moved[0]);
    }
    true
}

/// Count the numbered lists in the run of list items round paragraph
/// `para` again, each from the number its first item has, so that adding,
/// taking out or moving an item leaves no gap or repeat. Each list counts
/// on its own: a list nested in a numbered list takes none of its numbers,
/// and the list round it counts on after it. Returns whether anything
/// changed.
pub fn renumber_list(doc: &mut Document, story: StoryId, para: usize) -> bool {
    // This runs after every edit with the caret in a list, so it only reads
    // the marks, and copies paragraphs only when one is wrong.
    let lists = Lists::new(doc, story);
    if !lists.is_item(para) {
        return false;
    }
    let (from, to) = lists.block(para);
    // The lists open at the item being looked at, outermost first: each
    // one's level, whether it is numbered, its next number and the
    // character after its numbers.
    let mut open: Vec<(i32, bool, u64, u8)> = Vec::new();
    let mut wrong = Vec::new();
    for i in from..=to {
        let level = lists.level(i);
        while open.last().is_some_and(|o| o.0 > level) {
            open.pop();
        }
        let numbered = lists.is_numbered(i);
        let (n, delimiter) = if numbered {
            let text = &lists.paras[i].text;
            let len = item_mark_len(text);
            (
                text[..len - 2].parse::<u64>().unwrap_or(1),
                text.as_bytes()[len - 2],
            )
        } else {
            (0, 0)
        };
        match open.last_mut() {
            Some(o) if o.0 == level && o.1 == numbered => {
                if numbered {
                    if (n, delimiter) != (o.2, o.3) {
                        wrong.push((i, format!("{}{}", o.2, o.3 as char)));
                    }
                    o.2 = o.2.saturating_add(1);
                }
            }
            Some(o) if o.0 == level => *o = (level, numbered, n.saturating_add(1), delimiter),
            _ => open.push((level, numbered, n.saturating_add(1), delimiter)),
        }
    }
    let changed: Vec<(usize, Paragraph)> = wrong
        .into_iter()
        .map(|(i, mark)| {
            let mut q = lists.paras[i].clone();
            remark(&mut q, lists.mark_len(i), &mark);
            (i, q)
        })
        .collect();
    put_paras(doc, story, changed)
}

/// Give `p` the List Paragraph style, remembering the style it had so the list
/// can give it back. Its place in a table or frame stays. A document with no
/// List Paragraph style leaves `p` as it is.
fn take_list_style(doc: &Document, p: &mut Paragraph) {
    let Some(item) = doc.styles.find("List Paragraph") else {
        return;
    };
    if p.pap.style == item {
        return;
    }
    let (back, in_table, nest, frame) = (p.pap.style, p.pap.in_table, p.pap.nest, p.pap.frame);
    p.pap = doc.styles.get(item).pap.clone();
    p.pap.in_table = in_table;
    p.pap.nest = nest;
    p.pap.frame = frame;
    p.pap.list_back = back;
    // A list typed as text hangs its mark a step out from its own indent,
    // whatever indent the style has; its level is read from that indent.
    p.pap.left = LIST_STEP;
    p.pap.first = -LIST_STEP;
}

/// Put `mark` and a tab at the start of `p`, with a hanging indent (which
/// the List Paragraph style has already given it).
fn add_list_mark(p: &mut Paragraph, mark: &str) {
    let quarter = TWIPS_PER_INCH / 4;
    let chp = p.chp_at(0);
    p.insert(0, &format!("{mark}\t"), chp);
    if p.pap.first >= 0 {
        p.pap.left += quarter;
        p.pap.first = -quarter;
    }
}

/// How many bytes of `text` are a list paragraph's bullet and its tab, the
/// two of which act as one thing when editing.
pub fn list_mark_len(text: &str) -> Option<usize> {
    let mark = text.chars().next()?;
    let is_mark = matches!(
        mark,
        '•' | '\u{25E6}' | '\u{25AA}' | '\u{25CB}' | '\u{25A0}' | '\u{00B7}' | '-' | '*'
    );
    let len = mark.len_utf8();
    (is_mark && text[len..].starts_with('\t')).then_some(len + 1)
}

/// The length of a numbered list mark ("1." or "1)" and a tab, as a
/// Markdown numbered list has) at the start of `text`, if there is one.
pub fn numbered_mark_len(text: &str) -> Option<usize> {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let rest = &text.as_bytes()[digits..];
    ((1..=9).contains(&digits) && matches!(rest, [b'.' | b')', b'\t', ..])).then_some(digits + 2)
}

/// The mark for the item after one marked `mark`: the next number for a
/// numbered mark, the same mark otherwise.
pub fn next_list_mark(mark: &str) -> String {
    match numbered_mark_len(mark) {
        Some(len) => {
            let n: u64 = mark[..len - 2].parse().unwrap_or(0);
            format!("{}{}", n.saturating_add(1), &mark[len - 2..len])
        }
        None => mark.to_string(),
    }
}

/// Turn the `typed` bytes at the start of paragraph `para` into a list mark
/// (a bullet, or a number such as "1."), and the paragraph into a List Paragraph.
pub fn start_list(doc: &mut Document, story: StoryId, para: usize, typed: usize, mark: &str) {
    let mut p = doc.story(story).paras[para].clone();
    p.remove(0, typed);
    take_list_style(doc, &mut p);
    add_list_mark(&mut p, mark);
    doc.splice(story, para, 1, vec![p]);
}

/// Take the list mark and hanging indent off paragraph `para`, keeping its
/// text, and give a List Paragraph back the style it had before the list. Returns
/// the length of what went.
pub fn end_list(doc: &mut Document, story: StoryId, para: usize) -> usize {
    let mut p = doc.story(story).paras[para].clone();
    let Some(len) = list_mark_len(&p.text).or_else(|| numbered_mark_len(&p.text)) else {
        return 0;
    };
    p.remove(0, len);
    if doc.styles.find("List Paragraph") == Some(p.pap.style) {
        let (in_table, nest, frame) = (p.pap.in_table, p.pap.nest, p.pap.frame);
        p.pap = doc.styles.get(p.pap.list_back).pap.clone();
        p.pap.in_table = in_table;
        p.pap.nest = nest;
        p.pap.frame = frame;
    } else if p.pap.first < 0 {
        p.pap.left = (p.pap.left + p.pap.first).max(0);
        p.pap.first = 0;
    }
    doc.splice(story, para, 1, vec![p]);
    len
}

/// How a drop cap looks: `lines` lines of `line_height` (twips) tall, in
/// font `font`, hanging in the margin or not, in small capitals or not.
#[derive(Clone, Copy, Debug)]
pub struct DropCapLook {
    pub lines: u8,
    pub line_height: crate::props::Twips,
    pub font: crate::props::FontId,
    pub in_margin: bool,
    pub small_caps: bool,
}

/// Insert > Drop Cap: put the first `len` bytes of paragraph `para` in a
/// framed paragraph of their own, looking as `look` says. Returns false
/// for a framed or table paragraph.
pub fn drop_cap(
    doc: &mut Document,
    story: StoryId,
    para: usize,
    len: usize,
    DropCapLook {
        lines,
        line_height,
        font,
        in_margin,
        small_caps,
    }: DropCapLook,
) -> bool {
    let p = doc.story(story).paras[para].clone();
    if p.pap.frame.is_some() || p.pap.in_table || len == 0 || len > p.len() {
        return false;
    }
    let height = line_height * lines as i32;
    let mut cap = p.slice(0, len);
    let size = (height / 10).clamp(2, 3276) as u16;
    let mut style = |c: &mut crate::props::CharProps| {
        c.font = font;
        c.size = size;
        c.small_caps = small_caps;
    };
    cap.format_range(0, len, &mut style);
    style(&mut cap.mark_chp);
    cap.mark = Mark::Paragraph;
    cap.row = None;
    cap.pap.left = 0;
    cap.pap.first = 0;
    cap.pap.right = 0;
    cap.pap.after = 0;
    cap.pap.line = crate::props::LineSpacing::Exactly(height);
    cap.pap.frame = Some(crate::props::Frame {
        drop_lines: lines,
        in_margin,
        from_text: 40,
        ..Default::default()
    });
    let rest = p.slice(len, p.len());
    doc.splice(story, para, 1, vec![cap, rest]);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::props::ParaProps;

    fn doc(paras: &[&str]) -> Document {
        let mut d = Document::new();
        let chp = d.main.paras[0].mark_chp;
        d.main.paras = paras
            .iter()
            .map(|t| Paragraph::with_text(t, chp, ParaProps::default()))
            .collect();
        d
    }

    fn texts(d: &Document) -> Vec<&str> {
        d.main.paras.iter().map(|p| p.text.as_str()).collect()
    }

    fn p(para: usize, offset: usize) -> Position {
        Position::new(para, offset)
    }

    #[test]
    fn cases() {
        let cases = [
            (Case::Upper, "HELLO WORLD. GOOD DAY"),
            (Case::Lower, "hello world. good day"),
            (Case::Title, "Hello World. Good Day"),
            (Case::Sentence, "Hello world. Good day"),
            (Case::Toggle, "HELLO wORLD. GOOD DAY"),
        ];
        for (case, want) in cases {
            let mut d = doc(&["hello World. good day"]);
            change_case(&mut d, StoryId::Main, p(0, 0), p(0, 21), case);
            assert_eq!(d.main.paras[0].text, want, "{case:?}");
        }
    }

    #[test]
    fn case_keeps_formatting_and_tracks_length() {
        let mut d = doc(&["straße ok"]);
        d.format_chars(StoryId::Main, p(0, 8), p(0, 10), |c| c.bold = true);
        let end = change_case(&mut d, StoryId::Main, p(0, 0), p(0, 10), Case::Upper);
        assert_eq!(d.main.paras[0].text, "STRASSE OK");
        assert_eq!(end, p(0, 10));
        assert!(d.main.paras[0].chp_of_char(8).bold);
        assert!(!d.main.paras[0].chp_of_char(0).bold);
    }

    #[test]
    fn sorts_paragraphs() {
        let mut d = doc(&["pear", "10 apples", "Apple", "2 apples", ""]);
        assert!(sort(&mut d, StoryId::Main, 0, 3, 0, false));
        d.commit(Default::default());
        assert_eq!(texts(&d), ["2 apples", "10 apples", "Apple", "pear", ""]);
        assert!(sort(&mut d, StoryId::Main, 0, 3, 0, true));
        d.commit(Default::default());
        assert_eq!(texts(&d), ["pear", "Apple", "10 apples", "2 apples", ""]);
        d.undo();
        assert_eq!(texts(&d), ["2 apples", "10 apples", "Apple", "pear", ""]);
    }

    #[test]
    fn sorts_table_rows_by_column() {
        let mut d = doc(&[""]);
        d.insert_table(StoryId::Main, p(0, 0), 3, 2, 2880);
        let cells = ["b", "1", "a", "3", "c", "2"];
        let mut k = 0;
        for i in 0..d.main.paras.len() {
            if d.main.paras[i].mark == Mark::CellEnd {
                let chp = d.main.paras[i].mark_chp;
                d.main.paras[i].insert(0, cells[k], chp);
                k += 1;
            }
        }
        assert!(sort(&mut d, StoryId::Main, 0, 0, 1, false));
        let firsts: Vec<&str> = d
            .main
            .paras
            .iter()
            .filter(|p| p.mark == Mark::CellEnd)
            .map(|p| p.text.as_str())
            .collect();
        assert_eq!(firsts, ["b", "1", "c", "2", "a", "3"]);
    }

    #[test]
    fn calculates() {
        assert_eq!(calculate("2 + 3 * 4").as_deref(), Some("14"));
        assert_eq!(calculate("10\n20\n30").as_deref(), Some("60"));
        assert_eq!(calculate("$1,200.50 - $200").as_deref(), Some("$1,000.50"));
        assert_eq!(calculate("(5) + 10").as_deref(), Some("5"));
        assert_eq!(calculate("(2 + 3) * 2").as_deref(), Some("10"));
        assert_eq!(calculate("2^10").as_deref(), Some("1024"));
        assert_eq!(calculate("50% * 30").as_deref(), Some("15"));
        assert_eq!(calculate("10 / 4").as_deref(), Some("2.50"));
        assert_eq!(calculate("apples").as_deref(), None);
        assert_eq!(calculate("1 / 0").as_deref(), None);
    }

    #[test]
    fn alphabetic_renumber_can_reuse_and_remove_labels_past_z() {
        let mut doc = crate::text::from_plain_text("one\na. two\nthree\nSee. This is prose.");
        let mut options = Renumber {
            only_numbered: false,
            start: 26,
            format: "a.".into(),
            numbers: Numbers::Plain,
        };
        renumber(&mut doc, StoryId::Main, 0, 2, &options);
        assert_eq!(doc.main.paras[0].text, "z.\tone");
        assert_eq!(doc.main.paras[1].text, "aa.\ttwo");
        assert_eq!(doc.main.paras[2].text, "ab.\tthree");
        options.start = 28;
        options.format.clear();
        options.only_numbered = true;
        options.numbers = Numbers::ByExample;
        renumber(&mut doc, StoryId::Main, 1, 3, &options);
        assert_eq!(doc.main.paras[1].text, "ab.\ttwo");
        assert_eq!(doc.main.paras[2].text, "ac.\tthree");
        options.numbers = Numbers::Remove;
        renumber(&mut doc, StoryId::Main, 0, 3, &options);
        let labels: Vec<_> = doc.main.paras.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(labels, ["one", "two", "three", "See. This is prose."]);
    }

    #[test]
    fn finds_leading_numbers() {
        assert_eq!(leading_number("1.\tOne"), Some((3, "1.")));
        assert_eq!(leading_number("(a) Two"), Some((4, "(a)")));
        assert_eq!(leading_number("2.3\tThree"), Some((4, "2.3")));
        assert_eq!(leading_number("IV) Four"), Some((4, "IV)")));
        assert_eq!(leading_number("a.aa.\tFive"), Some((6, "a.aa.")));
        assert_eq!(leading_number("CHAPTER:\tFive"), None);
        assert_eq!(leading_number("I think"), None);
        assert_eq!(leading_number("Hello"), None);
        assert_eq!(leading_number("12 apples"), None);
    }

    #[test]
    fn renumbers() {
        let mut d = doc(&["One", "", "3.\tTwo", "Three"]);
        let mut opts = Renumber {
            only_numbered: false,
            start: 1,
            format: String::new(),
            numbers: Numbers::Plain,
        };
        renumber(&mut d, StoryId::Main, 0, 3, &opts);
        assert_eq!(texts(&d), ["1.\tOne", "", "2.\tTwo", "3.\tThree"]);
        opts.format = "(a)".into();
        opts.start = 2;
        renumber(&mut d, StoryId::Main, 0, 3, &opts);
        assert_eq!(texts(&d), ["(b)\tOne", "", "(c)\tTwo", "(d)\tThree"]);
        opts.numbers = Numbers::Remove;
        renumber(&mut d, StoryId::Main, 0, 3, &opts);
        assert_eq!(texts(&d), ["One", "", "Two", "Three"]);
    }

    #[test]
    fn renumber_bounds_large_starts_and_roman_output() {
        assert_eq!(numeral(Numeral::LowerRoman, 3_999), "mmmcmxcix");
        assert_eq!(numeral(Numeral::LowerRoman, 4_000), "4000");
        let mut d = doc(&["One", "Two"]);
        let opts = Renumber {
            only_numbered: false,
            start: u32::MAX,
            format: "i".into(),
            numbers: Numbers::Plain,
        };
        renumber(&mut d, StoryId::Main, 0, 1, &opts);
        assert_eq!(texts(&d), ["32767\tOne", "32768\tTwo"]);
    }

    #[test]
    fn renumbers_by_outline_level() {
        let mut d = doc(&["A", "B", "C", "D"]);
        d.main.paras[1].pap.left = 720;
        d.main.paras[2].pap.left = 720;
        let opts = Renumber {
            only_numbered: false,
            start: 1,
            format: String::new(),
            numbers: Numbers::Outline,
        };
        renumber(&mut d, StoryId::Main, 0, 3, &opts);
        assert_eq!(texts(&d), ["1.\tA", "1.1.\tB", "1.2.\tC", "2.\tD"]);
    }

    #[test]
    fn bullets() {
        let mut d = doc(&["one", "two"]);
        bullet(&mut d, StoryId::Main, 0, 1);
        bullet(&mut d, StoryId::Main, 0, 1);
        assert_eq!(texts(&d), ["•\tone", "•\ttwo"]);
        assert_eq!(d.main.paras[0].pap.left, 360);
        assert_eq!(d.main.paras[0].pap.first, -360);
    }

    #[test]
    fn list_marks_come_and_go_with_their_indent() {
        assert_eq!(list_mark_len("•\tone"), Some(4));
        assert_eq!(list_mark_len("-\tone"), Some(2));
        assert_eq!(list_mark_len("-one"), None);
        assert_eq!(list_mark_len("\tone"), None);
        assert_eq!(list_mark_len(""), None);
        assert_eq!(numbered_mark_len("1.\tone"), Some(3));
        assert_eq!(numbered_mark_len("12)\tone"), Some(4));
        assert_eq!(numbered_mark_len("1. one"), None);
        assert_eq!(numbered_mark_len(".\tone"), None);
        assert_eq!(next_list_mark("9.\t"), "10.\t");
        assert_eq!(next_list_mark("3)\t"), "4)\t");
        assert_eq!(next_list_mark("•\t"), "•\t");
        let mut d = doc(&["* one"]);
        start_list(&mut d, StoryId::Main, 0, 2, "•");
        assert_eq!(texts(&d), ["•\tone"]);
        assert_eq!(d.main.paras[0].pap.first, -360);
        assert_eq!(end_list(&mut d, StoryId::Main, 0), 4);
        assert_eq!(texts(&d), ["one"]);
        assert_eq!(
            (d.main.paras[0].pap.left, d.main.paras[0].pap.first),
            (0, 0)
        );
    }

    #[test]
    fn a_list_takes_the_list_item_style_and_gives_the_old_style_back() {
        let mut d = doc(&["* one", "two"]);
        let item = d.styles.find("List Paragraph").unwrap();
        let heading = d.styles.find("heading 2").unwrap();
        d.apply_style(StoryId::Main, 0, 0, heading);
        start_list(&mut d, StoryId::Main, 0, 2, "•");
        let p = &d.main.paras[0];
        assert_eq!((p.pap.style, p.pap.list_back), (item, heading));
        assert_eq!((p.pap.left, p.pap.first), (360, -360));
        end_list(&mut d, StoryId::Main, 0);
        let p = &d.main.paras[0];
        assert_eq!(
            (p.text.as_str(), p.pap.style, p.pap.list_back),
            ("one", heading, 0)
        );
        assert_eq!((p.pap.left, p.pap.first), (0, 0));
    }

    #[test]
    fn a_numbered_list_counts_and_changes_to_bullets_and_back() {
        let mut d = doc(&["one", "two", "three", "after"]);
        let item = d.styles.find("List Paragraph").unwrap();
        numbered(&mut d, StoryId::Main, 0, 2);
        assert_eq!(texts(&d), ["1.\tone", "2.\ttwo", "3.\tthree", "after"]);
        assert!(d.main.paras[..3].iter().all(|p| p.pap.style == item));
        assert_eq!(d.main.paras[3].pap.style, 0);
        // Items are recognised by the style, so typed "1.<tab>" text elsewhere
        // is not a list.
        assert!(is_list_item(&d, &d.main.paras[1]));
        let mut plain = doc(&["1.\tjust text"]);
        assert!(!is_list_item(&plain, &plain.main.paras[0]));
        assert!(!convert_list(&mut plain, StoryId::Main, 0, false));
        // Right-click from the middle item: the whole list changes.
        assert!(convert_list(&mut d, StoryId::Main, 1, false));
        assert_eq!(texts(&d), ["•\tone", "•\ttwo", "•\tthree", "after"]);
        assert!(convert_list(&mut d, StoryId::Main, 2, true));
        assert_eq!(texts(&d), ["1.\tone", "2.\ttwo", "3.\tthree", "after"]);
        // Return-twice behaviour ends one item and leaves the others.
        end_list(&mut d, StoryId::Main, 2);
        assert_eq!(d.main.paras[2].text, "three");
        assert_eq!(d.main.paras[2].pap.style, 0);
        assert_eq!(d.main.paras[1].text, "2.\ttwo");
    }

    #[test]
    fn lists_nest_under_the_item_above_and_each_list_changes_on_its_own() {
        let main = StoryId::Main;
        let mut d = doc(&["item 1", "item 2", "item 3", "item 3a", "item 3b", "after"]);
        bullet(&mut d, main, 0, 4);
        // Insert > Numbered List on items with an item above nests them
        // under it as a new numbered list.
        numbered(&mut d, main, 3, 4);
        assert_eq!(
            texts(&d),
            [
                "•\titem 1",
                "•\titem 2",
                "•\titem 3",
                "1.\titem 3a",
                "2.\titem 3b",
                "after"
            ]
        );
        let levels: Vec<i32> = d.main.paras[..5].iter().map(list_level).collect();
        assert_eq!(levels, [1, 1, 1, 2, 2]);
        assert_eq!(d.main.paras[3].pap.left, 2 * LIST_STEP);
        assert_eq!(d.main.paras[3].pap.first, -LIST_STEP);
        // Changing the outer list leaves the nested one.
        assert!(convert_list(&mut d, main, 1, true));
        assert_eq!(
            texts(&d)[..5],
            [
                "1.\titem 1",
                "2.\titem 2",
                "3.\titem 3",
                "1.\titem 3a",
                "2.\titem 3b"
            ]
        );
        // And changing the nested one leaves the outer one, with the
        // bullet for its level.
        assert!(convert_list(&mut d, main, 4, false));
        assert_eq!(
            texts(&d)[..5],
            [
                "1.\titem 1",
                "2.\titem 2",
                "3.\titem 3",
                "\u{25E6}\titem 3a",
                "\u{25E6}\titem 3b"
            ]
        );
        // Shift-Tab: 3b leaves the nested list and joins the outer one,
        // counting on from it.
        assert!(change_list_level(&mut d, main, 4, 4, false));
        assert_eq!(texts(&d)[3..5], ["\u{25E6}\titem 3a", "4.\titem 3b"]);
        assert_eq!(list_level(&d.main.paras[4]), 1);
        // Tab puts it back, among 3a's bullets.
        assert!(change_list_level(&mut d, main, 4, 4, true));
        assert_eq!(texts(&d)[3..5], ["\u{25E6}\titem 3a", "\u{25E6}\titem 3b"]);
        // The first item has nothing to nest under, and an outer item
        // nothing to come out of.
        assert!(!can_change_list_level(&d, main, 0, 0, true));
        assert!(!change_list_level(&mut d, main, 1, 1, false));
        // Insert > Bullet at the top of the list, with nothing above to
        // nest under, changes that list only.
        bullet(&mut d, main, 0, 0);
        assert_eq!(
            texts(&d)[..5],
            [
                "•\titem 1",
                "•\titem 2",
                "•\titem 3",
                "\u{25E6}\titem 3a",
                "\u{25E6}\titem 3b"
            ]
        );
    }

    #[test]
    fn a_selection_with_plain_paragraphs_becomes_one_list_whichever_comes_first() {
        let main = StoryId::Main;
        // A bullet first, then two plain paragraphs (the review's case).
        let mut d = doc(&["a", "b", "c"]);
        bullet(&mut d, main, 0, 0);
        numbered(&mut d, main, 0, 2);
        assert_eq!(texts(&d), ["1.\ta", "2.\tb", "3.\tc"]);
        // Plain first, then a bullet.
        let mut d = doc(&["a", "b", "c"]);
        bullet(&mut d, main, 1, 1);
        numbered(&mut d, main, 0, 2);
        assert_eq!(texts(&d), ["1.\ta", "2.\tb", "3.\tc"]);
        // A list nested in the selection stays nested and keeps its kind;
        // the plain paragraph joins at the first item's level.
        let mut d = doc(&["a", "a1", "b"]);
        bullet(&mut d, main, 0, 1);
        bullet(&mut d, main, 1, 1);
        assert_eq!(texts(&d), ["•\ta", "\u{25E6}\ta1", "b"]);
        numbered(&mut d, main, 0, 2);
        assert_eq!(texts(&d), ["1.\ta", "\u{25E6}\ta1", "2.\tb"]);
        let levels: Vec<i32> = d.main.paras.iter().map(list_level).collect();
        assert_eq!(levels, [1, 2, 1]);
        // Only items, at the top of a list: the list changes kind and the
        // sublist inside the selection stays as it is.
        bullet(&mut d, main, 0, 2);
        assert_eq!(texts(&d), ["•\ta", "\u{25E6}\ta1", "•\tb"]);
    }

    #[test]
    fn tab_and_shift_tab_move_what_can_move_in_every_list_selected() {
        let main = StoryId::Main;
        let mut d = doc(&["a", "b", "plain", "c", "d"]);
        bullet(&mut d, main, 0, 1);
        bullet(&mut d, main, 3, 4);
        // A selection from b to d: b nests under a and d under c; c, the
        // first item of its list, has nothing to nest under and stays.
        assert!(can_change_list_level(&d, main, 1, 4, true));
        assert!(change_list_level(&mut d, main, 1, 4, true));
        let levels: Vec<i32> = d.main.paras.iter().map(list_level).collect();
        assert_eq!(levels, [1, 2, 0, 1, 2]);
        assert_eq!(
            texts(&d),
            ["•\ta", "\u{25E6}\tb", "plain", "•\tc", "\u{25E6}\td"]
        );
        // Shift-Tab over the lot brings both nested items out, in both lists.
        assert!(change_list_level(&mut d, main, 0, 4, false));
        let levels: Vec<i32> = d.main.paras.iter().map(list_level).collect();
        assert_eq!(levels, [1, 1, 0, 1, 1]);
        // Nothing left to move out.
        assert!(!can_change_list_level(&d, main, 0, 4, false));
    }

    #[test]
    fn each_nested_numbered_list_counts_on_its_own() {
        let main = StoryId::Main;
        let mut d = doc(&["a", "a1", "a2", "b", "b1", "c"]);
        numbered(&mut d, main, 0, 5);
        numbered(&mut d, main, 1, 2);
        numbered(&mut d, main, 4, 4);
        assert_eq!(
            texts(&d),
            ["1.\ta", "1.\ta1", "2.\ta2", "2.\tb", "1.\tb1", "3.\tc"]
        );
        // A wrong number anywhere is put right, and the start is kept.
        let item = d.main.paras[3].clone();
        let mut wrong = item.clone();
        remark(&mut wrong, 3, "9.");
        d.splice(main, 3, 1, vec![wrong]);
        assert!(renumber_list(&mut d, main, 0));
        assert_eq!(d.main.paras[3].text, "2.\tb");
        let mut start = d.main.paras[0].clone();
        remark(&mut start, 3, "5)");
        d.splice(main, 0, 1, vec![start]);
        assert!(renumber_list(&mut d, main, 5));
        assert_eq!(
            texts(&d),
            ["5)\ta", "1.\ta1", "2.\ta2", "6)\tb", "1.\tb1", "7)\tc"]
        );
        assert!(!renumber_list(&mut d, main, 2));
    }

    #[test]
    fn insert_bullet_and_numbered_list_replace_marks_instead_of_stacking_them() {
        let mut d = doc(&["one", "two", "three"]);
        let item = d.styles.find("List Paragraph").unwrap();
        bullet(&mut d, StoryId::Main, 0, 2);
        let indent = (d.main.paras[0].pap.left, d.main.paras[0].pap.first);
        numbered(&mut d, StoryId::Main, 0, 2);
        assert_eq!(texts(&d), ["1.\tone", "2.\ttwo", "3.\tthree"]);
        bullet(&mut d, StoryId::Main, 0, 2);
        assert_eq!(texts(&d), ["•\tone", "•\ttwo", "•\tthree"]);
        // The indent and style are the list's, given once and kept.
        for p in &d.main.paras {
            assert_eq!(
                (p.pap.left, p.pap.first, p.pap.style),
                (indent.0, indent.1, item)
            );
        }
        // A selection of an item and plain paragraphs makes one list.
        let mut d = doc(&["one", "two", "three"]);
        bullet(&mut d, StoryId::Main, 1, 1);
        numbered(&mut d, StoryId::Main, 0, 2);
        assert_eq!(texts(&d), ["1.\tone", "2.\ttwo", "3.\tthree"]);
        // Ending the list gives each paragraph its old style back.
        for i in 0..3 {
            end_list(&mut d, StoryId::Main, i);
        }
        assert_eq!(texts(&d), ["one", "two", "three"]);
        assert!(d.main.paras.iter().all(|p| p.pap.style == 0));
    }

    #[test]
    fn renumbering_a_list_fixes_only_wrong_marks() {
        let mut d = doc(&["one", "two", "three", "four", "after"]);
        numbered(&mut d, StoryId::Main, 0, 3);
        assert!(!renumber_list(&mut d, StoryId::Main, 2));
        // An item added in the middle repeats a number; the list counts on
        // from its first item's number, with its delimiter.
        let mut p = d.main.paras[0].clone();
        p.remove(0, 3);
        p.insert(0, "5)\t", p.chp_at(0));
        d.splice(StoryId::Main, 0, 1, vec![p]);
        assert!(renumber_list(&mut d, StoryId::Main, 1));
        assert_eq!(
            texts(&d),
            ["5)\tone", "6)\ttwo", "7)\tthree", "8)\tfour", "after"]
        );
        assert!(!renumber_list(&mut d, StoryId::Main, 3));
        assert!(!renumber_list(&mut d, StoryId::Main, 4));
    }

    #[test]
    fn drop_caps() {
        let mut d = doc(&["Once upon a time"]);
        assert!(drop_cap(
            &mut d,
            StoryId::Main,
            0,
            1,
            DropCapLook {
                lines: 3,
                line_height: 320,
                font: 0,
                in_margin: false,
                small_caps: false,
            }
        ));
        assert_eq!(texts(&d), ["O", "nce upon a time"]);
        let cap = &d.main.paras[0];
        assert_eq!(cap.chp_of_char(0).size, 96);
        assert_eq!(cap.pap.frame.unwrap().drop_lines, 3);
        // Not twice: the capital is framed now.
        assert!(!drop_cap(
            &mut d,
            StoryId::Main,
            0,
            1,
            DropCapLook {
                lines: 3,
                line_height: 320,
                font: 0,
                in_margin: false,
                small_caps: false,
            }
        ));
    }

    #[test]
    fn a_calculation_nested_without_end_has_no_answer() {
        for text in ["(", "2^", "-(", "(1+"] {
            assert_eq!(calculate(&format!("{}1", text.repeat(100_000))), None);
        }
        let nested = format!("{}2+3{}", "(".repeat(50), ")".repeat(50));
        assert_eq!(calculate(&nested).as_deref(), Some("5"));
        // Signs do not nest, however many there are.
        assert_eq!(
            calculate(&format!("1{}2", "-".repeat(99_999))).as_deref(),
            Some("-1")
        );
        assert_eq!(calculate("2.00^-1").as_deref(), Some("0.50"));
        assert_eq!(calculate("--3").as_deref(), Some("3"));
    }
}
