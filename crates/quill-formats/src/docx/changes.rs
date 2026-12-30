//! Tracked changes in a save. The words and looks of a document are written
//! first, as if nothing was tracked. This then says in the file which of its
//! text was added, taken out or given another format, by whom and when: such
//! runs are divided where they have to be and stand in elements for that.

use super::elements::{Elements, tag_end, values};
use super::numbers::Numbers;
use super::patch::{Splice, Uncovered, spliced_in};
use super::source::{Holds, ParagraphSpan, SourceMap, TextSpan, Unmapped};
use super::toggle::styled_rpr;
use super::weave::{name, with_mark, with_properties};
use super::word_settings::Place;
use crate::export::escape_attr;
use quick_xml::Reader;
use quick_xml::events::Event;
use quill_core::props::{CharProps, StyleId};
use quill_core::revision::{self, Revision, Stamp};
use quill_core::{Document, Paragraph};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// The elements in the properties of a mark that say it was added or taken
/// out, and the one in those of any text that says how it looked.
const MARKS: [&str; 4] = ["ins", "del", "moveFrom", "moveTo"];
const FORMAT: &str = "rPrChange";

/// Take the marks of tracked changes off the text of `doc`, which stays as it
/// is with those that were deleted in it.
pub(super) fn leave_out(doc: &mut Document) {
    doc.each_paragraph_mut(&mut |para| {
        if para.runs.iter().any(|run| run.chp.rev != 0) {
            para.format_range(0, para.text.len(), &mut |look| look.rev = 0);
        }
        para.mark_chp.rev = 0;
    });
}

/// Whether `doc` has any in its text, its notes, its headers or its footers.
pub(super) fn has_any(doc: &Document) -> bool {
    let text = [&doc.main, &doc.notes].into_iter();
    let mut stories = text.chain(doc.stored_header_stories());
    stories.any(|story| quill_core::tracking::any_changes(&story.paras))
}

/// `props`, a `w:rPr` of a mark or nothing, for text: without what only a
/// mark has.
pub(super) fn without_marks(props: &str) -> Cow<'_, str> {
    let prefix = prefix_of(props);
    let has = |name: &&str| props.contains(&format!("<{prefix}{name}"));
    if !MARKS.iter().any(has) {
        return Cow::Borrowed(props);
    }
    let without = with_changes((prefix, props), &MARKS, ("", ""));
    without.map_or(Cow::Borrowed(props), Cow::Owned)
}

/// What names have before them in `xml`, an element.
fn prefix_of(xml: &str) -> &str {
    let name = name(xml);
    &name[..name.find(':').map_or(0, |at| at + 1)]
}

/// `given`, a `w:rPr` or nothing, without the elements `gone` and with what
/// goes at its start and its end.
fn with_changes(
    (p, given): (&str, &str),
    gone: &[&str],
    (first, last): (&str, &str),
) -> Option<String> {
    let elements = Elements::read((p, given), Place::Run, None)?;
    let gone: Vec<Range<usize>> = gone.iter().flat_map(|name| elements.found(name)).collect();
    let edits = gone.into_iter().map(|at| (0, (at, String::new())));
    let props = elements.with(edits.collect())?;
    if first.is_empty() && last.is_empty() {
        return Some(props);
    }
    let whole = match props.strip_suffix("/>").filter(|_| !props.contains("</")) {
        _ if props.is_empty() => format!("<{p}rPr></{p}rPr>"),
        Some(open) => format!("{}></{p}rPr>", open.trim_end()),
        None => props,
    };
    let (start, end) = (tag_end(&whole)?, whole.rfind("</")?);
    let middle = &whole[start..end];
    Some(format!(
        "{}{first}{middle}{last}{}",
        &whole[..start],
        &whole[end..]
    ))
}

/// How each letter and mark looked in the file before a save, by its number:
/// the style of its paragraph, its look and its `w:rPr`.
#[derive(Default)]
pub(super) struct Before<'a> {
    /// Where that is in `looks`, which has it once for letters in a row.
    letters: HashMap<u64, u32>,
    looks: Vec<(StyleId, CharProps, &'a str)>,
}

impl<'a> Before<'a> {
    /// Those of `paras`, which `map` is of, that `now` has in a format that
    /// is tracked.
    pub fn of(map: &'a SourceMap, paras: &[Paragraph], now: &[Paragraph]) -> Before<'a> {
        let mut wanted = HashSet::new();
        for para in now {
            let is_tracked =
                |look: &CharProps| revision::get(look.rev).is_some_and(|r| r.formatted.is_some());
            if is_tracked(&para.mark_chp) {
                wanted.insert(para.identity.mark());
            }
            if para.runs.iter().any(|run| is_tracked(&run.chp)) {
                let looks = para.run_bounds();
                let looks = looks.flat_map(|(start, end, look)| (start..end).map(move |_| look));
                let letters = para.identity.numbers().zip(looks);
                let tracked = letters.filter(|(_, look)| is_tracked(look));
                wanted.extend(tracked.map(|(id, _)| id));
            }
        }
        wanted.remove(&0);
        let mut all = Before::default();
        if wanted.is_empty() {
            return all;
        }
        let xml = |at: Option<&Range<usize>>| at.map_or("", |at| &map.xml()[at.clone()]);
        for (para, span) in paras.iter().zip(map.paragraphs()) {
            let Ok(span) = span else {
                continue;
            };
            let style = para.pap.style;
            if wanted.contains(&para.identity.mark()) {
                let props = xml(span.mark_props.as_ref());
                all.add(para.identity.mark(), (style, para.mark_chp, props));
            }
            let looks = para.run_bounds();
            let looks = looks.flat_map(|(start, end, look)| (start..end).map(move |_| *look));
            let mut letters = para.identity.numbers().zip(looks);
            for piece in &span.pieces {
                let props = xml(piece.runs.first().unwrap_or(&piece.run).props.as_ref());
                // Which run of a field a letter is in is not known.
                let mut runs = piece.runs.iter();
                let is_known = runs.all(|run| xml(run.props.as_ref()) == props);
                let len = piece.decoded(map.xml()).map_or(0, |text| text.len());
                for (id, look) in letters.by_ref().take(len) {
                    if is_known && wanted.contains(&id) {
                        all.add(id, (style, look, props));
                    }
                }
            }
        }
        all
    }

    fn add(&mut self, id: u64, look: (StyleId, CharProps, &'a str)) {
        if self.looks.last() != Some(&look) {
            self.looks.push(look);
        }
        self.letters.insert(id, self.looks.len() as u32 - 1);
    }

    fn get(&self, id: u64) -> Option<&(StyleId, CharProps, &'a str)> {
        self.looks.get(*self.letters.get(&id)? as usize)
    }
}

/// A text of a file that has the words and looks of `doc`, but not all of its
/// tracked changes.
pub(super) struct Marker<'a> {
    pub map: &'a SourceMap,
    /// What it has, and what it is to have.
    pub now: &'a [Paragraph],
    pub doc: &'a Document,
    pub before: &'a Before<'a>,
    /// The paragraphs that the save did not change.
    pub same: &'a HashSet<&'a str>,
}

/// An element around runs in what is written.
#[derive(Clone, PartialEq)]
enum Around {
    /// The one of the file with its start tag here.
    Own(usize),
    /// A new one, `true` for deleted text.
    New(bool, Stamp),
}

/// Something in a paragraph, or in a link or a tracked change there.
enum Node {
    Open(Range<usize>, bool),
    Close(Range<usize>, bool),
    Run(Run),
    Other(Range<usize>),
}

#[derive(Default)]
struct Run {
    at: Range<usize>,
    open: Range<usize>,
    props: Option<Range<usize>>,
    children: Vec<Range<usize>>,
}

/// Some text of a run with one tracked change.
struct Part {
    rev: u32,
    /// The number of its first letter.
    id: u64,
    xml: String,
}

impl<'a> Marker<'a> {
    /// The part with the tracked changes of the document. New ones are
    /// numbered from `ids`.
    pub fn marked(&self, ids: &mut Numbers) -> Result<String, Uncovered> {
        let mut splices = Vec::new();
        for (i, (now, is)) in self.now.iter().zip(&self.doc.main.paras).enumerate() {
            let same = same_changes(now, is);
            if same && !self.has_empty(i) {
                continue;
            }
            let span = match self.map.paragraphs().get(i) {
                Some(Ok(span)) => span,
                Some(Err(why)) => return Err(Uncovered::Text(i, *why)),
                None => return Err(Uncovered::Paragraphs),
            };
            let p = self.map.prefix(i);
            // Attributes need one.
            let p = p.filter(|p| !p.is_empty());
            let p = p.ok_or(Uncovered::Text(i, Unmapped::OtherMarkup))?;
            let mut writer = Writer {
                marker: self,
                i,
                p,
                span,
                now,
                is,
                pieces: self.pieces(span),
                revs: revs(now).zip(revs(is)).collect(),
                out: String::new(),
                open: Vec::new(),
                used: HashSet::new(),
                ids: &mut *ids,
            };
            splices.extend(writer.mark()?);
            if !span.pieces.is_empty() {
                splices.push(writer.text()?);
            }
        }
        spliced_in(self.map, splices).ok_or(Uncovered::NotReproduced)
    }

    fn pieces(&self, span: &'a ParagraphSpan) -> Vec<(Range<usize>, &'a TextSpan, Range<usize>)> {
        let mut end = 0;
        let pieces = span.pieces.iter().map(|piece| {
            let start = end;
            end += piece.decoded(self.map.xml()).map_or(0, |text| text.len());
            let first = match piece.is_text() {
                true => piece.text_tag.start,
                false => piece.text.start,
            };
            (first..piece.text.end.max(first + 1), piece, start..end)
        });
        pieces.collect()
    }

    /// Whether the save may have left nothing in a tracked change of
    /// paragraph `i`.
    fn has_empty(&self, i: usize) -> bool {
        let Some(Ok(span)) = self.map.paragraphs().get(i) else {
            return false;
        };
        let mut pieces = span.pieces.iter();
        pieces.any(|piece| piece.is_text() && piece.text.is_empty() && self.is_tracked(piece))
            && !self.same.contains(&self.map.xml()[span.paragraph.clone()])
    }

    fn is_tracked(&self, piece: &TextSpan) -> bool {
        let tag = |at: &Range<usize>| name(&self.map.xml()[at.clone()]);
        let mut around = piece.run.around.iter();
        around.any(|at| matches!(tag(at).rsplit(':').next(), Some("ins" | "del")))
    }
}

/// Whether the tracked changes of two paragraphs with the same text are the
/// same.
fn same_changes(a: &Paragraph, b: &Paragraph) -> bool {
    let changes = |para: &Paragraph| {
        let mut out: Vec<(usize, u32)> = Vec::new();
        for (start, _, look) in para.run_bounds() {
            if out.last().is_none_or(|(_, rev)| *rev != look.rev) {
                out.push((start, look.rev));
            }
        }
        out
    };
    a.mark_chp.rev == b.mark_chp.rev && changes(a) == changes(b)
}

/// The tracked change of each byte of the text of `para`.
fn revs(para: &Paragraph) -> impl Iterator<Item = u32> + '_ {
    let looks = para.run_bounds();
    looks.flat_map(|(start, end, look)| (start..end).map(move |_| look.rev))
}

/// Writes one paragraph.
struct Writer<'w, 'a> {
    marker: &'w Marker<'a>,
    i: usize,
    p: &'w str,
    span: &'w ParagraphSpan,
    now: &'w Paragraph,
    is: &'w Paragraph,
    /// Each piece from its first byte on, with its text in the paragraph.
    pieces: Vec<(Range<usize>, &'w TextSpan, Range<usize>)>,
    /// The tracked change that each byte of the text has, and is to have.
    revs: Vec<(u32, u32)>,
    out: String,
    /// What is open around what comes next, but for links.
    open: Vec<Around>,
    /// The elements of the file that were written before.
    used: HashSet<usize>,
    ids: &'w mut Numbers,
}

impl Writer<'_, '_> {
    fn xml(&self, at: &Range<usize>) -> &str {
        &self.marker.map.xml()[at.clone()]
    }

    fn refused(&self) -> Uncovered {
        Uncovered::Text(self.i, Unmapped::Tracked)
    }

    /// The attributes of a new change by `by`.
    fn attributes(&mut self, by: &Stamp) -> Option<String> {
        let (p, id) = (self.p, self.ids.take()?);
        let author = escape_attr(&by.author);
        let mut out = format!(r#" {p}id="{id}" {p}author="{author}""#);
        if !by.date.is_empty() {
            out.push_str(&format!(r#" {p}date="{}""#, escape_attr(&by.date)));
        }
        Some(out)
    }

    /// The properties `given` with what `rev` says of the format, where they
    /// say what `was` does. `id` is that of the letter or mark they are for.
    fn with_format(&mut self, given: &str, (was, rev): (u32, u32), id: u64) -> Option<String> {
        let format = |rev| revision::get(rev).and_then(|rev| rev.formatted.clone());
        let is = format(rev);
        if format(was) == is {
            return Some(given.to_string());
        }
        let p = self.p;
        let change = match is {
            None => String::new(),
            Some((by, old)) => {
                let props = self.props_before(id, &old)?;
                let by = self.attributes(&by)?;
                format!("<{p}{FORMAT}{by}>{props}</{p}{FORMAT}>")
            }
        };
        with_changes((p, given), &[FORMAT], ("", &change))
    }

    /// The `w:rPr` that gave the letter `id` the look `old`: the one it had
    /// in the file, or else one written for it.
    fn props_before(&self, id: u64, old: &CharProps) -> Option<String> {
        let (p, style) = (self.p, self.is.pap.style);
        let nothing = format!("<{p}rPr/>");
        let some = |props: String| {
            if props.is_empty() {
                nothing.clone()
            } else {
                props
            }
        };
        let known = self.marker.before.get(id);
        if let Some((_, look, given)) = known.filter(|(there, ..)| *there == style) {
            let plain = CharProps {
                rev: 0,
                object: 0,
                link: 0,
                comment: 0,
                zotero: 0,
                ..*look
            };
            let earlier = revision::get(look.rev).and_then(|rev| rev.formatted.clone());
            if earlier.as_ref().is_some_and(|(_, look)| look == old) {
                let elements = Elements::read((p, given), Place::Run, None)?;
                let change = elements.first(FORMAT);
                let inside = tag_end(change)?..change.rfind("</")?;
                return Some(change.get(inside)?.to_string());
            }
            if earlier.is_none() && plain == *old {
                return with_changes((p, given), &MARKS, ("", "")).map(some);
            }
        }
        let Marker { map, doc, .. } = self.marker;
        let base = map.unders().base(doc, style, map.under(self.i)).1;
        let props = styled_rpr(doc, old, &base, &map.names().characters)?;
        Some(match props.as_str() {
            "" => nothing,
            _ => format!("<w:rPr>{props}</w:rPr>"),
        })
    }

    /// What gives the mark its tracked changes.
    fn mark(&mut self) -> Result<Option<Splice>, Uncovered> {
        let (was, rev) = (self.now.mark_chp.rev, self.is.mark_chp.rev);
        if was == rev {
            return Ok(None);
        }
        let p = self.p;
        let is = revision::get(rev);
        let mut first = String::new();
        for (name, by) in [
            ("ins", is.as_ref().and_then(|is| is.inserted.as_ref())),
            ("del", is.as_ref().and_then(|is| is.deleted.as_ref())),
        ] {
            if let Some(by) = by {
                let by = self.attributes(by).ok_or_else(|| self.refused())?;
                first.push_str(&format!("<{p}{name}{by}/>"));
            }
        }
        let refused = Uncovered::Formatting(self.i);
        let given = self.span.mark_props.as_ref();
        let given = given.map_or("", |at| self.xml(at)).to_string();
        let mark = self
            .with_format(&given, (was, rev), self.is.identity.mark())
            .and_then(|props| with_changes((p, &props), &MARKS, (&first, "")))
            .ok_or(refused)?;
        if let Some(at) = &self.span.mark_props {
            return Ok(Some((at.clone(), mark)));
        }
        let props = self.span.props.as_ref().map_or("", |at| self.xml(at));
        let props = with_mark(props, &mark, p);
        let xml = self.marker.map.xml();
        Ok(Some(with_properties(xml, self.span, &props, p)))
    }

    /// The runs and all between them.
    fn text(&mut self) -> Result<Splice, Uncovered> {
        let start = self.span.props.as_ref();
        let start = start.map_or(self.span.open.end, |props| props.end);
        let at = start..self.span.close.start;
        let nodes = nodes(self.xml(&at), at.start, self.p).ok_or_else(|| self.refused())?;
        // The changes of the file around what comes next.
        let mut around: Vec<Range<usize>> = Vec::new();
        for node in nodes {
            match node {
                Node::Open(tag, true) => around.push(tag),
                Node::Close(_, true) => {
                    let ended = around.pop().ok_or_else(|| self.refused())?;
                    let own = |open: &Around| *open == Around::Own(ended.start);
                    if let Some(at) = self.open.iter().position(own) {
                        self.close_to(at);
                    }
                }
                Node::Open(tag, false) | Node::Close(tag, false) => {
                    if !around.is_empty() {
                        return Err(self.refused());
                    }
                    self.close_to(0);
                    let tag = self.xml(&tag).to_string();
                    self.out.push_str(&tag);
                }
                Node::Other(at) => {
                    if self.piece_at(&at).is_some() {
                        if !self.is_as_it_was(&at) {
                            return Err(self.refused());
                        }
                        self.stand_in(&owns(&around))?;
                    }
                    let other = self.xml(&at).to_string();
                    self.out.push_str(&other);
                }
                Node::Run(run) => self.run(&run, &around)?,
            }
        }
        self.close_to(0);
        Ok((at, std::mem::take(&mut self.out)))
    }

    /// End all that is open but the first `keep`.
    fn close_to(&mut self, keep: usize) {
        while self.open.len() > keep {
            let end = match self.open.pop() {
                Some(Around::Own(at)) => name(&self.marker.map.xml()[at..]).to_string(),
                Some(Around::New(deleted, _)) => format!("{}{}", self.p, kind(deleted)),
                None => return,
            };
            self.out.push_str(&format!("</{end}>"));
        }
    }

    /// Have just the elements `wanted` open.
    fn stand_in(&mut self, wanted: &[Around]) -> Result<(), Uncovered> {
        let both = self.open.iter().zip(wanted);
        let shared = both.take_while(|(open, wanted)| open == wanted).count();
        self.close_to(shared);
        for around in &wanted[shared..] {
            let tag = match around {
                Around::New(deleted, by) => {
                    let by = self.attributes(by).ok_or_else(|| self.refused())?;
                    format!("<{}{}{by}>", self.p, kind(*deleted))
                }
                Around::Own(at) => {
                    let xml = &self.marker.map.xml()[*at..];
                    let tag = xml[..tag_end(xml).ok_or_else(|| self.refused())?].to_string();
                    if self.used.insert(*at) {
                        tag
                    } else {
                        // Each change has a number of its own.
                        let id = self.ids.take().ok_or_else(|| self.refused())?;
                        with_id(&tag, self.p, id)
                    }
                }
            };
            self.out.push_str(&tag);
            self.open.push(around.clone());
        }
        Ok(())
    }

    /// The piece that has the element `at` in it, with where its text is in
    /// the paragraph.
    fn piece_at(&self, at: &Range<usize>) -> Option<(&TextSpan, Range<usize>)> {
        let next = self
            .pieces
            .partition_point(|(there, ..)| there.start <= at.start);
        let (there, piece, text) = self.pieces.get(next.checked_sub(1)?)?;
        (at.start < there.end).then(|| (*piece, text.clone()))
    }

    fn letters(&self, text: Range<usize>) -> impl Iterator<Item = usize> + '_ {
        text.filter(|at| self.is.text.is_char_boundary(*at))
    }

    /// Whether the text in the element `at` has the changes it is to have.
    fn is_as_it_was(&self, at: &Range<usize>) -> bool {
        let text = self.piece_at(at).map_or(0..0, |(_, text)| text);
        self.revs[text].iter().all(|(was, is)| was == is)
    }

    fn run(&mut self, run: &Run, around: &[Range<usize>]) -> Result<(), Uncovered> {
        let is_empty = |at: &Range<usize>| {
            let piece = self.piece_at(at);
            piece.is_some_and(|(piece, text)| piece.is_text() && text.is_empty())
        };
        let children = &run.children;
        if !around.is_empty() && !children.is_empty() && children.iter().all(is_empty) {
            return Ok(());
        }
        if children.iter().all(|at| self.is_as_it_was(at)) {
            self.stand_in(&owns(around))?;
            let run = self.xml(&run.at).to_string();
            self.out.push_str(&run);
            return Ok(());
        }
        let first = children.iter().filter_map(|at| self.piece_at(at));
        let first = first.map(|(_, text)| text).find(|text| !text.is_empty());
        let was = first.map_or(0, |text| self.revs[text.start].0);
        let given = run.props.as_ref().map_or("", |at| self.xml(at));
        let (open, given) = (self.xml(&run.open).to_string(), given.to_string());
        let end = name(&open).to_string();
        for part in self.parts(run)? {
            let is = revision::get(part.rev);
            let was_in = revision::get(was);
            let wanted = self.wanted(was_in.as_deref(), is.as_deref(), around);
            self.stand_in(&wanted)?;
            let props = self.with_format(&given, (was, part.rev), part.id);
            let props = props.ok_or(Uncovered::Formatting(self.i))?;
            let xml = part.xml;
            self.out.push_str(&format!("{open}{props}{xml}</{end}>"));
        }
        Ok(())
    }

    /// What text with the change `is` stands in, where it is in `around` and
    /// has the change `was`.
    fn wanted(
        &self,
        was: Option<&Revision>,
        is: Option<&Revision>,
        around: &[Range<usize>],
    ) -> Vec<Around> {
        let by = |rev: Option<&Revision>, deleted: bool| {
            let rev = rev?;
            let by = if deleted { &rev.deleted } else { &rev.inserted };
            by.clone()
        };
        let mut wanted = Vec::new();
        for deleted in [false, true] {
            let Some(stamp) = by(is, deleted) else {
                continue;
            };
            let named = format!("{}{}", self.p, kind(deleted));
            let own = around.iter().rfind(|tag| name(self.xml(tag)) == named);
            let own = own.filter(|_| by(was, deleted).as_ref() == Some(&stamp));
            wanted.push(own.map_or(Around::New(deleted, stamp), |tag| Around::Own(tag.start)));
        }
        wanted
    }

    /// The contents of `run`, divided where the changes are others.
    fn parts(&self, run: &Run) -> Result<Vec<Part>, Uncovered> {
        let ids: Vec<u64> = self.is.identity.numbers().collect();
        let id = |at: usize| ids.get(at).copied().unwrap_or(0);
        let mut parts: Vec<Part> = Vec::new();
        // What comes before the first letter goes with that.
        let mut before = String::new();
        let mut add = |before: &mut String, rev: u32, id: u64, xml: String| match parts.last_mut() {
            Some(part) if part.rev == rev => part.xml.push_str(&xml),
            _ => parts.push(Part {
                rev,
                id,
                xml: std::mem::take(before) + &xml,
            }),
        };
        let mut last = None;
        for child in &run.children {
            let piece = self.piece_at(child);
            let text = piece.as_ref().map_or(0..0, |(_, text)| text.clone());
            let mut stretches: Vec<(usize, u32)> = Vec::new();
            for at in self.letters(text.clone()) {
                let rev = self.revs[at].1;
                if stretches.last().is_none_or(|(_, last)| *last != rev) {
                    stretches.push((at, rev));
                }
            }
            let xml = self.xml(child);
            match (piece, &stretches[..]) {
                (Some((piece, _)), []) if piece.is_text() => {}
                (_, []) => match last {
                    Some((rev, id)) => add(&mut before, rev, id, self.named(xml, rev)),
                    None => before.push_str(xml),
                },
                (_, [(at, rev)]) => {
                    last = Some((*rev, id(*at)));
                    add(&mut before, *rev, id(*at), self.named(xml, *rev));
                }
                (Some((piece, _)), _) if piece.holds == Holds::Text => {
                    let ends = stretches.iter().skip(1).map(|(at, _)| *at);
                    let ends: Vec<usize> = ends.chain([text.end]).collect();
                    for ((at, rev), end) in stretches.iter().zip(ends) {
                        let place = |at| self.marker.map.place_of(piece, at - text.start);
                        let there = place(*at).zip(place(end)).ok_or_else(|| self.refused())?;
                        let text = self.xml(&(there.0..there.1));
                        let tag = format!("{}{}", self.p, text_name(*rev));
                        let xml = format!(r#"<{tag} xml:space="preserve">{text}</{tag}>"#);
                        add(&mut before, *rev, id(*at), xml);
                        last = Some((*rev, id(*at)));
                    }
                }
                _ => return Err(self.refused()),
            }
        }
        Ok(parts)
    }

    /// `xml`, an element of a run, with the name it has in text with the
    /// change `rev`.
    fn named(&self, xml: &str, rev: u32) -> String {
        let (p, was) = (self.p, name(xml));
        let is = match was.strip_prefix(p) {
            Some("t" | "delText") => format!("{p}{}", text_name(rev)),
            Some("instrText" | "delInstrText") if revision::is_deleted(rev) => {
                format!("{p}delInstrText")
            }
            Some("instrText" | "delInstrText") => format!("{p}instrText"),
            _ => return xml.to_string(),
        };
        let renamed = xml.replacen(&format!("<{was}"), &format!("<{is}"), 1);
        match renamed.strip_suffix(&format!("</{was}>")) {
            Some(open) => format!("{open}</{is}>"),
            None => renamed,
        }
    }
}

fn kind(deleted: bool) -> &'static str {
    if deleted { "del" } else { "ins" }
}

fn text_name(rev: u32) -> &'static str {
    match revision::is_deleted(rev) {
        true => "delText",
        false => "t",
    }
}

fn owns(around: &[Range<usize>]) -> Vec<Around> {
    around.iter().map(|tag| Around::Own(tag.start)).collect()
}

/// `tag` with another number.
fn with_id(tag: &str, p: &str, id: u32) -> String {
    let mut out = tag.to_string();
    let own = format!("{p}id");
    let id_of = values(tag).into_iter().find(|(key, _)| *key == own);
    if let Some((_, at)) = id_of {
        out.replace_range(at, &id.to_string());
    }
    out
}

/// What is in `xml`, the contents of a paragraph that begin at `start` in the
/// part. None if it does not parse.
fn nodes(xml: &str, start: usize, p: &str) -> Option<Vec<Node>> {
    let mut reader = Reader::from_str(xml);
    let mut out = Vec::new();
    let mut run: Option<Run> = None;
    // How deep in something that is taken as a whole, and where that began.
    let (mut depth, mut first) = (0_usize, 0);
    // The links and changes that are open.
    let mut open = Vec::new();
    loop {
        let from = start + usize::try_from(reader.buffer_position()).ok()?;
        let event = reader.read_event().ok()?;
        let at = from..start + usize::try_from(reader.buffer_position()).ok()?;
        let ends = matches!(event, Event::End(_) | Event::Empty(_));
        match &event {
            Event::Start(e) | Event::Empty(e) if depth == 0 => {
                let e = e.name();
                match (e.as_ref().strip_prefix(p), &run) {
                    (Some("r"), None) => {
                        run = Some(Run {
                            open: at.clone(),
                            at,
                            ..Run::default()
                        });
                        if ends {
                            out.extend(run.take().map(|run| Node::Other(run.at)));
                        }
                    }
                    (Some(name @ ("ins" | "del" | "hyperlink")), None) => {
                        let is_change = name != "hyperlink";
                        if ends {
                            out.push(Node::Other(at));
                        } else {
                            open.push(is_change);
                            out.push(Node::Open(at, is_change));
                        }
                    }
                    _ => {
                        first = at.start;
                        depth = usize::from(!ends);
                        if ends {
                            whole(&mut out, &mut run, (p, xml, start), at);
                        }
                    }
                }
            }
            Event::Start(_) => depth += 1,
            Event::Empty(_) => {}
            Event::End(_) if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    whole(&mut out, &mut run, (p, xml, start), first..at.end);
                }
            }
            Event::End(_) => match run.take() {
                Some(run) => out.push(Node::Run(Run {
                    at: run.at.start..at.end,
                    ..run
                })),
                None => out.push(Node::Close(at, open.pop()?)),
            },
            Event::Eof => return (depth == 0 && open.is_empty()).then_some(out),
            _ => {}
        }
    }
}

/// The element `at` is taken as a whole: it is in `run`, or on its own.
fn whole(
    out: &mut Vec<Node>,
    run: &mut Option<Run>,
    (p, xml, start): (&str, &str, usize),
    at: Range<usize>,
) {
    let Some(run) = run else {
        out.push(Node::Other(at));
        return;
    };
    if name(&xml[at.start - start..]) == format!("{p}rPr") {
        run.props = Some(at);
    } else {
        run.children.push(at);
    }
}
