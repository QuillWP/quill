//! Content controls (`w:sdt`) in a paragraph, such as the fields of a form.
//! Word can lock one: it is not to go then, or what is in it is not to
//! change. A control is one piece of its paragraph, and says here whether that
//! can go. One with plain text alone also says where that is, so that the text
//! can change in it.

use super::namespaces::{WORD_2012, XML, is_word};
use super::source::{Blank, Holds, Inside, ParagraphSpan, RunSpan, TextSpan, Within};
use super::spans::{Name, is_tracked, word_attr};
use quick_xml::NsReader;
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::{Namespace, ResolveResult};
use quill_core::control::Lock;
use std::collections::HashMap;
use std::ops::Range;

/// What an open element of a control is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Control,
    Properties,
    Property,
    /// `w:sdtEndPr`, which has only the look of its end.
    EndProperties,
    Content,
    Run,
    RunProperties,
    Text,
    /// `w:proofErr`: Word has looked at the spelling up to there.
    Proof,
    Other,
}

/// A control being read.
#[derive(Default)]
struct Control {
    /// How many `w:sdtPr` it has.
    properties: usize,
    /// How many `w:lock`, and whether one of them keeps the control.
    locks: usize,
    stays: bool,
    /// What is in it is not to change.
    is_fixed: bool,
    is_citation: bool,
    /// The names of its properties.
    names: Vec<String>,
    ends: usize,
    contents: usize,
    runs: usize,
    texts: usize,
    /// It has something that plain text does not, or that is not known.
    is_more: bool,
    run: RunSpan,
    text_tag: Range<usize>,
    text: Range<usize>,
    preserves_space: bool,
    /// The runs before that one, in order, with the text of each.
    earlier: Vec<TextSpan>,
    has_proof: bool,
    /// Its `w:sdtContent`, and the start tag of that.
    content: Range<usize>,
    content_tag: Range<usize>,
    /// The last of its properties.
    property: Range<usize>,
    /// Its `w:showingPlcHdr`: what is in it is there until something is typed.
    placeholder: Option<Range<usize>>,
    /// Its `w:rPr`, for what is typed in it.
    look: Option<Range<usize>>,
}

/// What there is to say of a control once it has been read.
#[derive(Default)]
pub(super) struct Read {
    /// It cannot go, or nobody can tell.
    pub stays: bool,
    /// The same for what is in it.
    pub is_fixed: bool,
    /// It is for a person to fill in, as far as Quill knows. One for a
    /// citation is written by a program.
    pub is_form: bool,
    /// Its text, if that is plain and in one place, or the place for it. The lock
    /// says whether it can change.
    pub inside: Option<Box<Inside>>,
}

/// The controls that are open, and all that is open in the outermost.
#[derive(Default)]
pub(super) struct Controls {
    controls: Vec<Control>,
    open: Vec<Part>,
}

impl Controls {
    /// An element begins in a paragraph. `is_alone` says that it is directly in
    /// that.
    pub fn begin(
        &mut self,
        reader: &NsReader<&[u8]>,
        e: &BytesStart,
        name: Name,
        at: Range<usize>,
        is_alone: bool,
    ) {
        let parent = self.open.last().copied();
        let part = match (parent, name.local) {
            (_, "sdt") if name.is_word => Part::Control,
            (None, _) => return,
            (Some(Part::Control), "sdtPr") if name.is_word => Part::Properties,
            (Some(Part::Control), "sdtEndPr") if name.is_word => Part::EndProperties,
            (Some(Part::Control), "sdtContent") if name.is_word => Part::Content,
            (Some(Part::Properties), _) => Part::Property,
            // The look of its text, or one that Quill leaves as it is.
            (Some(Part::Property | Part::RunProperties), _) => Part::RunProperties,
            (Some(Part::Content), "r") if name.is_word => Part::Run,
            (Some(Part::Content), "proofErr") if name.is_word => Part::Proof,
            (Some(Part::Run | Part::EndProperties), "rPr") if name.is_word => Part::RunProperties,
            (Some(Part::Run), "t") if name.is_word => Part::Text,
            _ => Part::Other,
        };
        if part == Part::Control {
            for around in &mut self.controls {
                around.is_more = true;
            }
            self.controls.push(Control {
                is_more: !is_alone,
                ..Control::default()
            });
        }
        self.open.push(part);
        let Some(control) = self.controls.last_mut() else {
            return;
        };
        if name.is_word && name.local == "lock" {
            control.locks += 1;
            let value = word_attr(reader, e, "val");
            // More than one, or one elsewhere, can mean either, so all is kept.
            let is_clear = part == Part::Property && control.locks == 1;
            let lock = Lock::of(value.as_deref().filter(|_| is_clear));
            control.stays |= lock.stays;
            control.is_fixed |= lock.is_fixed;
        }
        match part {
            Part::Control => {}
            Part::Properties => control.properties += 1,
            Part::Property => {
                control.property = at;
                control.is_more |= name.local == "showingPlcHdr" && e.attributes().next().is_some();
                control.property(name);
            }
            Part::EndProperties => control.ends += 1,
            Part::Content => {
                control.contents += 1;
                control.content = at.clone();
                control.content_tag = at;
            }
            Part::Run => {
                control.next_run();
                control.run.tag = at;
                let mut keys = e.attributes().flatten().map(|attr| attr.key);
                control.is_more |= keys.any(|key| !key.local_name().as_ref().starts_with("rsid"));
            }
            Part::RunProperties => {
                control.is_more |= is_tracked(name.local);
                if parent == Some(Part::Run) {
                    control.is_more |= control.run.props.is_some() || control.texts >= control.runs;
                    control.run.props = Some(at);
                }
            }
            Part::Text => {
                control.texts += 1;
                control.text = at.end..at.end;
                control.text_tag = at;
                control.text_attributes(reader, e);
            }
            Part::Proof => control.has_proof = true,
            Part::Other => control.is_more = true,
        }
    }

    /// There is something in an element that is not an element. Text has a
    /// place only in a `w:t`.
    pub fn pass(&mut self, is_text: bool) {
        let is_known = is_text && self.open.last() == Some(&Part::Text);
        if let Some(control) = self.controls.last_mut() {
            control.is_more |= !is_known;
        }
    }

    /// The innermost element of `xml` closes, `at` its end tag. Says what there is to
    /// a control if it was one.
    pub fn end(&mut self, xml: &str, at: &Range<usize>) -> Option<Read> {
        let part = self.open.pop()?;
        let parent = self.open.last();
        let control = self.controls.last_mut()?;
        match part {
            Part::Text => control.text.end = at.start,
            Part::Content => control.content.end = at.end,
            Part::Property => control.end_property(at.end),
            Part::RunProperties if parent == Some(&Part::Run) => {
                if let Some(props) = &mut control.run.props {
                    props.end = at.end;
                }
            }
            Part::Control => return self.controls.pop().map(|control| control.read(xml)),
            _ => {}
        }
        None
    }
}

impl Control {
    /// It has the property `name`. Those that say what becomes of its text are
    /// not known, such as a place elsewhere that has it too.
    fn property(&mut self, name: Name) {
        if name.local == "lock" {
            // `begin` has said what it does. That of another program does nothing.
            return self.names.push(name.local.to_string());
        }
        let is_known = match name.local {
            "id" | "alias" | "tag" | "placeholder" | "showingPlcHdr" | "rPr" | "text" => {
                name.is_word
            }
            "appearance" | "color" => name.space == Some(WORD_2012),
            _ => false,
        };
        self.is_citation |= name.is_word && name.local == "citation";
        let name = name.local.to_string();
        self.is_more |= !is_known || self.names.contains(&name);
        self.names.push(name);
    }

    /// The last of its properties closes.
    fn end_property(&mut self, end: usize) {
        let all = Some(self.property.start..end);
        match self.names.last().map(String::as_str) {
            Some("showingPlcHdr") => self.placeholder = all,
            Some("rPr") => self.look = all,
            _ => {}
        }
    }

    /// Another run begins. Those before it are to have one text each.
    fn next_run(&mut self) {
        self.is_more |= self.texts != self.runs;
        if self.runs > 0 {
            let text = self.take_text();
            self.earlier.push(text);
        }
        self.runs += 1;
    }

    /// The text of the last run.
    fn take_text(&mut self) -> TextSpan {
        TextSpan {
            text_tag: std::mem::take(&mut self.text_tag),
            text: std::mem::take(&mut self.text),
            preserves_space: std::mem::take(&mut self.preserves_space),
            holds: Holds::Text,
            shows: String::new(),
            runs: Vec::new(),
            stays: false,
            is_comment: false,
            inside: None,
            is_fixed: false,
            is_form: false,
            within: Within::default(),
            run: std::mem::take(&mut self.run),
        }
    }

    fn text_attributes(&mut self, reader: &NsReader<&[u8]>, e: &BytesStart) {
        for attr in e.attributes() {
            let Ok(attr) = attr else {
                self.is_more = true;
                return;
            };
            let (space, local) = reader.resolver().resolve_attribute(attr.key);
            let is_xml = matches!(space, ResolveResult::Bound(Namespace(XML)));
            match (is_xml && local.as_ref() == "space", attr.value.as_ref()) {
                (true, "preserve") => self.preserves_space = true,
                (true, "default") => {}
                _ => self.is_more = true,
            }
        }
    }

    fn read(mut self, xml: &str) -> Read {
        // Which of two properties holds is not said.
        let is_one = self.properties == 1 && self.ends < 2 && self.contents == 1;
        let is_text = self.names.iter().any(|n| n == "text");
        let is_known = is_one && is_text && !self.is_more;
        // One written `<w:t/>` ends before it begins.
        let has_text = self.runs == 1 && self.texts == 1 && self.text.start <= self.text.end;
        let is_blank =
            !self.has_proof && (self.runs == 0 || has_text && self.placeholder.is_some());
        let inside = if !is_known {
            None
        } else if is_blank {
            Some(Inside::Blank(Blank {
                tag: self.content_tag.clone(),
                content: self.content.clone(),
                shows: self.text.clone(),
                placeholder: self.placeholder.clone(),
                look: self.look.clone(),
            }))
        } else {
            self.texts(xml)
        };
        Read {
            stays: self.stays || self.properties > 1,
            is_fixed: self.is_fixed || self.properties > 1,
            is_form: !self.is_citation,
            inside: inside.map(Box::new),
        }
    }

    /// The text of its runs, if it is of one look and a value.
    fn texts(&mut self, xml: &str) -> Option<Inside> {
        if self.runs == 0 || self.runs != self.texts || self.placeholder.is_some() {
            return None;
        }
        let last = self.take_text();
        if self.earlier.is_empty() {
            return (last.text.start <= last.text.end).then(|| Inside::Text(last, Vec::new()));
        }
        let mut all = std::mem::take(&mut self.earlier);
        all.push(last);
        let props = |text: &TextSpan| text.run.props.clone().map(|at| xml.get(at));
        let look = props(&all[0]);
        // Other properties can look the same, but nothing here can tell.
        let is_one = |text: &TextSpan| props(text) == look && is_clear(text, xml);
        if !all.iter().all(is_one) {
            return None;
        }
        let more = all.split_off(1);
        Some(Inside::Text(all.pop()?, more))
    }
}

/// Whether every program reads the text of one of some runs the same, and has a
/// place for more in it.
fn is_clear(text: &TextSpan, xml: &str) -> bool {
    let has_end = xml
        .get(text.text_tag.clone())
        .is_some_and(|tag| !tag.ends_with("/>"));
    has_end
        && text.decoded(xml).is_some_and(|shows| {
            let has_edge = shows.starts_with(' ') || shows.ends_with(' ');
            !shows.contains(char::is_control) && (text.preserves_space || !has_edge)
        })
}

/// What the reader of a document needs to know of a control that it cannot tell from
/// names without their namespaces.
#[derive(Clone, Copy, Debug)]
pub(super) struct Known {
    pub lock: Lock,
    /// It has a line of text in one place, or a place for that, and no more.
    pub is_plain: bool,
}

impl Known {
    /// One in a part that cannot be told more of. Nothing is to change in that.
    pub const LOCKED: Known = Known {
        lock: Lock {
            stays: true,
            is_fixed: true,
        },
        is_plain: true,
    };
}

/// Every control in the part `xml`, by where it begins after the byte order mark. None
/// if it cannot be told. The part was read before, so it is within the limits on size
/// and nesting.
pub(super) fn known(xml: &[u8]) -> Option<HashMap<u32, Known>> {
    let xml = std::str::from_utf8(crate::xml::without_mark(xml)).ok()?;
    let mut all = HashMap::new();
    if !xml.contains("sdt") {
        return Some(all);
    }
    let mut reader = NsReader::from_str(xml);
    let mut controls = Controls::default();
    // Where each open element begins, and whether it is a paragraph.
    let mut open: Vec<(usize, bool)> = Vec::new();
    loop {
        let from = usize::try_from(reader.buffer_position()).ok()?;
        let event = reader.read_event().ok()?;
        let at = from..usize::try_from(reader.buffer_position()).ok()?;
        let is_empty = matches!(event, Event::Empty(_));
        match &event {
            Event::Start(e) | Event::Empty(e) => {
                let (space, local) = reader.resolver().resolve_element(e.name());
                let local = local.as_ref();
                let name = Name {
                    local,
                    space: match &space {
                        ResolveResult::Bound(Namespace(uri)) => Some(uri),
                        _ => None,
                    },
                    is_word: is_word(&space),
                };
                let is_paragraph = name.is_word && local == "p";
                let is_alone = open.last().is_some_and(|(_, is_paragraph)| *is_paragraph);
                controls.begin(&reader, e, name, at.clone(), is_alone);
                open.push((at.start, is_paragraph));
            }
            Event::Text(text) if text.trim().is_empty() => {}
            Event::Text(_) | Event::GeneralRef(_) => controls.pass(true),
            Event::CData(_) | Event::Comment(_) | Event::PI(_) => controls.pass(false),
            Event::DocType(_) => return None,
            Event::Eof => return Some(all),
            Event::End(_) | Event::Decl(_) => {}
        }
        if is_empty || matches!(event, Event::End(_)) {
            let end = if is_empty { at.end..at.end } else { at };
            let (start, _) = open.pop()?;
            if let Some(control) = controls.end(xml, &end) {
                let (stays, is_fixed) = (control.stays, control.is_fixed);
                let known = Known {
                    lock: Lock { stays, is_fixed },
                    is_plain: control.inside.is_some(),
                };
                all.insert(u32::try_from(start).ok()?, known);
            }
        }
    }
}

/// Leave only the text in the controls of `span` that means the same to every
/// program and is what the document shows for them, and no runs to change in
/// what is locked.
pub(super) fn settle(span: &mut ParagraphSpan, xml: &str) {
    for piece in &mut span.pieces {
        if piece.is_fixed {
            piece.runs.clear();
        }
        let shows = &piece.shows;
        let is_clear = |inside: &Inside| match inside {
            // The others were looked at when they were read.
            Inside::Text(text, more) if !more.is_empty() => {
                let texts = std::iter::once(text).chain(more);
                let all = texts
                    .map(|text| text.decoded(xml))
                    .collect::<Option<String>>();
                all.as_ref() == Some(shows)
            }
            Inside::Text(text, _) => {
                let has_edge = shows.starts_with(' ') || shows.ends_with(' ');
                text.decoded(xml).as_ref() == Some(shows)
                    && !shows.contains(char::is_control)
                    && (text.preserves_space || !has_edge)
            }
            Inside::Blank(blank) => {
                let there = xml.get(blank.shows.clone());
                shows.is_empty() && there.is_some_and(|text| text.trim_matches(' ').is_empty())
            }
        };
        piece.inside = piece.inside.take().filter(|inside| is_clear(inside));
    }
}
