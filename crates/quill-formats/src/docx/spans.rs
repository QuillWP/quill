//! Finds the paragraphs of a main document part whose text could be changed
//! where it stands: the exact bytes of each piece of text in its runs.

use super::commented::{Comments, Edge, Stage, number};
use super::controls::Controls;
use super::namespaces::{XML, is_word};
pub(super) use super::solids::Solid;
use super::solids::{Solids, in_paragraph, in_run};
use super::source::{Holds, ParagraphSpan, RunSpan, TextSpan, Unmapped, Within};
use quick_xml::NsReader;
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::{Namespace, ResolveResult};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

/// A paragraph directly in the body or in a cell, and its text's places or why it has
/// none.
pub(super) struct Found {
    pub element: Range<usize>,
    pub span: Result<ParagraphSpan, Unmapped>,
    /// Those of its pieces that are not text.
    pub solids: Vec<Solid>,
    /// The comments on words of it.
    pub comments: Vec<u64>,
}

/// The name of an element, and the namespace that is in.
#[derive(Clone, Copy)]
pub(super) struct Name<'a> {
    pub local: &'a str,
    pub space: Option<&'a str>,
    pub is_word: bool,
}

/// What an open element is, by its name, namespace and parent.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tag {
    Document,
    Body,
    Table,
    Row,
    Cell,
    Paragraph,
    /// A `w:hyperlink`, which holds what a paragraph can.
    Link,
    /// A `w:ins` or `w:del` around runs, which are as any others.
    Change,
    Run,
    Text,
    /// Something else in a run that stands for text, or for none.
    Thing,
    /// Where a field begins, goes over to its result or ends.
    FieldMark,
    /// An element in the paragraph with text of its own, which is not to
    /// change, one that is in that, and a run there with its properties.
    Control,
    Inner,
    InnerRun,
    InnerProperties,
    /// All that is in these.
    Inside,
    /// Where a bookmark starts or ends.
    Bookmark,
    /// Where the words of a comment start or end.
    Comment,
    /// Word's notes to itself, which it works out again: where its spelling
    /// checker stopped, and where a page last began.
    Note,
    /// Paragraph or run properties, and everything in them.
    Properties,
    Other,
}

impl Tag {
    fn of(parent: Option<Tag>, word: bool, name: &str) -> Tag {
        let in_text = matches!(parent, Some(Tag::Body | Tag::Cell));
        let in_table = matches!(parent, Some(Tag::Table | Tag::Row));
        // What can hold runs.
        let in_runs = matches!(parent, Some(Tag::Paragraph | Tag::Link | Tag::Change));
        match (parent, name) {
            (Some(Tag::Properties), _) => Tag::Properties,
            (Some(Tag::Control | Tag::Inner), "r") if word => Tag::InnerRun,
            (Some(Tag::Control | Tag::Inner), _) => Tag::Inner,
            (Some(Tag::InnerRun), "rPr") => Tag::InnerProperties,
            (Some(Tag::Thing | Tag::FieldMark | Tag::Inside), _)
            | (Some(Tag::InnerRun | Tag::InnerProperties), _) => Tag::Inside,
            (Some(Tag::Run), "AlternateContent") => Tag::Thing,
            (_, "oMath" | "oMathPara") if in_runs => Tag::Control,
            _ if !word => Tag::Other,
            (None, "document" | "footnotes" | "endnotes") => Tag::Document,
            (None, "hdr" | "ftr") => Tag::Body,
            (Some(Tag::Document), "body" | "footnote" | "endnote") => Tag::Body,
            (_, "p") if in_text => Tag::Paragraph,
            (_, "tbl") if in_text => Tag::Table,
            (Some(Tag::Table), "tr") => Tag::Row,
            (Some(Tag::Row), "tc") => Tag::Cell,
            (_, "bookmarkStart" | "bookmarkEnd") if in_text || in_table => Tag::Bookmark,
            (_, "proofErr") if in_text => Tag::Note,
            (Some(Tag::Paragraph), "pPr") | (Some(Tag::Run), "rPr") => Tag::Properties,
            (Some(Tag::Paragraph | Tag::Change), "hyperlink") => Tag::Link,
            (_, "ins" | "del") if in_runs => Tag::Change,
            (_, "r") if in_runs => Tag::Run,
            (_, "bookmarkStart" | "bookmarkEnd") if in_runs => Tag::Bookmark,
            (Some(Tag::Run), "t" | "delText") => Tag::Text,
            (Some(Tag::Run), "fldChar") => Tag::FieldMark,
            (Some(Tag::Run), name) if in_run(name).is_some() => Tag::Thing,
            (_, name) if in_runs && in_paragraph(name) => Tag::Control,
            (_, "proofErr") if in_runs => Tag::Note,
            (Some(Tag::Run), "lastRenderedPageBreak") => Tag::Note,
            _ => Tag::Other,
        }
    }
}

/// The body paragraph being read.
struct Candidate {
    /// The first reason found not to map it.
    refused: Option<Unmapped>,
    span: ParagraphSpan,
    /// The run being read, with the link it is in.
    run: RunSpan,
    /// The start tags of the links and tracked changes that are open.
    around: Vec<Range<usize>>,
    /// The properties of the paragraph mark are being read.
    in_mark_props: bool,
    /// How many elements are open in the paragraph itself.
    depth: usize,
    solids: Solids,
    /// The comment that began and has not ended with its reference.
    comment: Option<Stage>,
    comments: Vec<u64>,
}

impl Candidate {
    fn refuse(&mut self, why: Unmapped) {
        self.refused.get_or_insert(why);
    }

    /// The end tag at `close` ends the paragraph. That is empty for one
    /// without content.
    fn finish(mut self, xml: &str, close: Range<usize>, within: Within) -> Found {
        self.span.paragraph.end = close.end;
        self.span.close = close;
        self.span.within = within;
        Found {
            element: self.span.paragraph.clone(),
            solids: self.solids.all,
            comments: self.comments,
            span: match self.refused {
                Some(why) => Err(why),
                None => self.span.checked(xml),
            },
        }
    }
}

#[derive(Default)]
struct Scan {
    open: Vec<Tag>,
    paragraph: Option<Candidate>,
    /// Comments, moves and permissions begun and not ended.
    ranges: HashSet<(String, String)>,
    /// The bookmarks begun and not ended, with the zone each begins with. Text
    /// can change in those.
    bookmarks: HashMap<String, usize>,
    /// The zone that the last link begins with.
    linked: usize,
    /// Edges of bookmarks and links passed so far.
    edges: usize,
    /// The bookmark tags since the last paragraph, or since the cell began.
    before: Vec<Range<usize>>,
    /// The last thing in the body or the cell, bookmarks aside, was a paragraph.
    after_paragraph: bool,
    /// Fields begun and not ended.
    fields: usize,
    /// All comments of the part.
    comments: Comments,
    /// The content controls open in the paragraph.
    controls: Controls,
    found: Vec<Found>,
}

/// Every paragraph directly in the body, the header or footer, or a cell of `xml`, a part the reader has
/// already read within its limits on size and nesting. It begins `mark`
/// bytes in.
pub(super) fn find(xml: &str, mark: usize) -> Result<Vec<Found>, Unmapped> {
    let mut reader = NsReader::from_str(xml.get(mark..).ok_or(Unmapped::Damaged)?);
    let place = |at: u64| {
        usize::try_from(at)
            .map_err(|_| Unmapped::Damaged)
            .map(|at| at + mark)
    };
    let mut scan = Scan::default();
    loop {
        let from = place(reader.buffer_position())?;
        let event = reader.read_event().map_err(|_| Unmapped::Damaged)?;
        let at = from..place(reader.buffer_position())?;
        match event {
            Event::Start(e) => scan.begin(&reader, &e, at)?,
            Event::Empty(e) => {
                let end = at.end;
                scan.begin(&reader, &e, at)?;
                scan.end(xml, end..end);
            }
            Event::End(_) => scan.end(xml, at),
            Event::Text(text) => scan.text(&text),
            // References are text; the reader refused any it does not know.
            Event::GeneralRef(_) => scan.text("&"),
            Event::CData(_) | Event::Comment(_) | Event::PI(_) => {
                scan.controls.pass(false);
                if scan.open.last() != Some(&Tag::Inside) {
                    scan.refuse(Unmapped::OtherMarkup);
                }
            }
            Event::Decl(decl) => match decl.encoding() {
                None => {}
                Some(Ok(name)) if name.eq_ignore_ascii_case("utf-8") => {}
                Some(_) => return Err(Unmapped::Encoding),
            },
            // It could give references other meanings.
            Event::DocType(_) => return Err(Unmapped::Encoding),
            Event::Eof => return Ok(scan.finish()),
        }
    }
}

/// The value of an attribute of the word processing namespace.
pub(super) fn word_attr(reader: &NsReader<&[u8]>, e: &BytesStart, name: &str) -> Option<String> {
    e.attributes().flatten().find_map(|attr| {
        let (space, local) = reader.resolver().resolve_attribute(attr.key);
        (is_word(&space) && local.as_ref() == name).then(|| attr.value.to_string())
    })
}

/// The name of the range `name` starts (true) or ends (false).
fn range_edge(name: &str) -> Option<(&str, bool)> {
    let (range, starts) = match name.strip_suffix("Start") {
        Some(range) => (range, true),
        None => (name.strip_suffix("End")?, false),
    };
    (range == "bookmark" || range == "perm" || range.ends_with("Range")).then_some((range, starts))
}

impl Scan {
    fn finish(mut self) -> Vec<Found> {
        for found in &mut self.found {
            // It could be the comment of other words too.
            if !found.comments.iter().all(|id| self.comments.has_once(*id)) {
                found.span = Err(Unmapped::OtherMarkup);
            }
        }
        self.found
    }

    fn refuse(&mut self, why: Unmapped) {
        if let Some(paragraph) = &mut self.paragraph {
            paragraph.refuse(why);
        }
    }

    fn begin(
        &mut self,
        reader: &NsReader<&[u8]>,
        e: &BytesStart,
        at: Range<usize>,
    ) -> Result<(), Unmapped> {
        let (space, name) = reader.resolver().resolve_element(e.name());
        let (word, name) = (is_word(&space), name.as_ref());
        let parent = self.open.last().copied();
        let mut tag = Tag::of(parent, word, name);
        if self.in_field() {
            // It stands for its text as a whole.
            tag = match tag {
                Tag::Text | Tag::Thing => Tag::Inside,
                Tag::Other if parent == Some(Tag::Run) && is_field_code(name) => Tag::Inside,
                Tag::Control => Tag::Inner,
                tag => tag,
            };
        }
        if let Some(edge) = Edge::of(name).filter(|_| word) {
            let id = word_attr(reader, e, "id").and_then(|id| number(&id));
            self.comments.add(edge, id);
            tag = self.comment_edge((edge, id), parent, &at).unwrap_or(tag);
        } else {
            tag = self.in_comment(tag, parent, name);
        }
        if self.paragraph.is_some() {
            let name = Name {
                local: name,
                space: match &space {
                    ResolveResult::Bound(Namespace(uri)) => Some(uri),
                    _ => None,
                },
                is_word: word,
            };
            let is_alone = tag == Tag::Control && parent == Some(Tag::Paragraph);
            self.controls.begin(reader, e, name, at.clone(), is_alone);
        }
        self.open.push(tag);
        let in_text = matches!(parent, Some(Tag::Body | Tag::Cell));
        if in_text && !matches!(tag, Tag::Bookmark | Tag::Note) {
            self.pass_body_child(tag == Tag::Paragraph);
        }
        match tag {
            Tag::Paragraph => self.begin_paragraph(at),
            Tag::Run => self.begin_run(at),
            Tag::Text => self.begin_text(reader, e, at),
            Tag::Thing => self.begin_solid(in_run(name).unwrap_or(Holds::Thing), at),
            Tag::Control => self.begin_solid(Holds::Stretch, at),
            Tag::FieldMark => self.field_mark(word_attr(reader, e, "fldCharType"), at),
            // Part of what a field shows is not a piece of its own.
            Tag::Change if self.in_field() => self.refuse(Unmapped::Tracked),
            Tag::Change => self.begin_around(at),
            Tag::Inner if is_tracked(name) => self.refuse(Unmapped::Tracked),
            Tag::InnerRun => self.begin_inner_run(at),
            Tag::InnerProperties => self.inner_properties(at),
            Tag::Inner | Tag::Inside | Tag::Comment => {}
            Tag::Link => {
                self.edges += 1;
                self.linked = self.edges;
                if let Some(paragraph) = &mut self.paragraph {
                    paragraph.run.link = Some(at.clone());
                }
                self.begin_around(at);
            }
            Tag::Bookmark => {
                self.edges += 1;
                if let Some(paragraph) = &mut self.paragraph {
                    paragraph.span.edges.push(at);
                } else if matches!(parent, Some(Tag::Body | Tag::Cell)) {
                    self.before.push(at);
                }
            }
            Tag::Properties if is_other_change(name) => self.refuse(Unmapped::Tracked),
            Tag::Properties => self.begin_properties(parent, name, at),
            Tag::Other if is_tracked(name) => self.refuse(Unmapped::Tracked),
            Tag::Other => self.refuse(Unmapped::OtherMarkup),
            // Each note is a body.
            Tag::Cell | Tag::Body => self.after_paragraph = false,
            Tag::Document | Tag::Table | Tag::Row | Tag::Note => {}
        }
        if let Some((range, starts)) = range_edge(name) {
            if tag == Tag::Inner || self.in_field() {
                self.keep_solid();
            }
            let id = word_attr(reader, e, "id").ok_or(Unmapped::Damaged)?;
            let key = (range.to_string(), id);
            match (range, starts) {
                ("bookmark", true) => drop(self.bookmarks.insert(key.1, self.edges)),
                ("bookmark", false) => drop(self.bookmarks.remove(&key.1)),
                (_, true) => drop(self.ranges.insert(key)),
                (_, false) => drop(self.ranges.remove(&key)),
            }
        } else if word && name == "fldChar" && tag != Tag::FieldMark {
            self.count_field(word_attr(reader, e, "fldCharType").as_deref());
        }
        Ok(())
    }

    /// What an edge of a comment is, if it is where one belongs.
    fn comment_edge(
        &mut self,
        (edge, id): (Edge, Option<u64>),
        parent: Option<Tag>,
        at: &Range<usize>,
    ) -> Option<Tag> {
        let is_free = self.ranges.is_empty() && self.fields == 0;
        let paragraph = self.paragraph.as_mut()?;
        let is_own = id.is_some() && paragraph.comments.last() == id.as_ref();
        match (edge, paragraph.comment) {
            (Edge::Start, None) if is_free && parent == Some(Tag::Paragraph) => {
                paragraph.comment = Some(Stage::Words);
                paragraph.comments.push(id?);
                // No text goes over its edges, or takes its place.
                self.edges += 1;
                self.begin_solid(Holds::Stretch, at.clone());
                let paragraph = self.paragraph.as_mut()?;
                let piece = paragraph.span.pieces.last_mut()?;
                (piece.stays, piece.is_comment) = (true, true);
                Some(Tag::Comment)
            }
            (Edge::End, Some(Stage::Words)) if is_own && parent == Some(Tag::Paragraph) => {
                paragraph.comment = Some(Stage::Ended);
                Some(Tag::Comment)
            }
            (Edge::Reference, Some(Stage::Reference { seen: false }))
                if is_own && parent == Some(Tag::Run) =>
            {
                paragraph.comment = Some(Stage::Reference { seen: true });
                paragraph.solids.all.last_mut()?.last = at.start;
                Some(Tag::Inside)
            }
            _ => None,
        }
    }

    /// What something else is that begins in a comment: its text is part of that
    /// as a whole, and only plain text will do.
    fn in_comment(&mut self, tag: Tag, parent: Option<Tag>, name: &str) -> Tag {
        let Some(paragraph) = self.paragraph.as_mut() else {
            return tag;
        };
        let Some(stage) = paragraph.comment else {
            return tag;
        };
        let is_character = tag == Tag::Text || in_run(name) == Some(Holds::Character);
        let (stage, tag) = match (stage, tag) {
            (_, Tag::Properties) if !is_tracked(name) => (stage, tag),
            (_, Tag::Note | Tag::Inside) => (stage, tag),
            (Stage::Words, Tag::Run) => (stage, tag),
            (Stage::Words, Tag::Text | Tag::Thing) if is_character && parent == Some(Tag::Run) => {
                (stage, Tag::Inside)
            }
            (Stage::Ended, Tag::Run) => (Stage::Reference { seen: false }, tag),
            _ => (stage, Tag::Other),
        };
        paragraph.comment = Some(stage);
        tag
    }

    /// Something begins in the body or a cell that is not a mark of a place.
    fn pass_body_child(&mut self, is_paragraph: bool) {
        if is_paragraph
            && self.after_paragraph
            && let Some(Found { span: Ok(last), .. }) = self.found.last_mut()
        {
            last.before_paragraph = true;
        }
        if !is_paragraph {
            self.before.clear();
        }
    }

    fn begin_paragraph(&mut self, at: Range<usize>) {
        let mut paragraph = Candidate {
            refused: None,
            span: ParagraphSpan {
                paragraph: at.clone(),
                close: at.end..at.end,
                open: at,
                props: None,
                mark_props: None,
                pieces: Vec::new(),
                edges: Vec::new(),
                before: std::mem::take(&mut self.before),
                enters: self.edges,
                within: Within::default(),
                ends_section: false,
                after_paragraph: self.after_paragraph,
                before_paragraph: false,
            },
            run: RunSpan::default(),
            around: Vec::new(),
            in_mark_props: false,
            depth: self.open.len(),
            solids: Solids::default(),
            comment: None,
            comments: Vec::new(),
        };
        if self.fields > 0 {
            paragraph.refuse(Unmapped::InField);
        }
        if !self.ranges.is_empty() {
            paragraph.refuse(Unmapped::InRange);
        }
        self.paragraph = Some(paragraph);
    }

    fn begin_run(&mut self, tag: Range<usize>) {
        if let Some(paragraph) = &mut self.paragraph {
            paragraph.solids.begin_run();
            let link = paragraph.run.link.take();
            paragraph.run = RunSpan {
                tag,
                props: None,
                link,
                around: paragraph.around.clone(),
            };
        }
    }

    /// A link or a tracked change begins.
    fn begin_around(&mut self, at: Range<usize>) {
        if let Some(paragraph) = &mut self.paragraph {
            paragraph.around.push(at);
        }
    }

    /// Properties begin, or something in them. The ends are set when the
    /// elements close.
    fn begin_properties(&mut self, parent: Option<Tag>, name: &str, at: Range<usize>) {
        let Some(paragraph) = &mut self.paragraph else {
            return;
        };
        let depth = paragraph.depth;
        let in_paragraph_props = self.open.len() == depth + 2;
        match (parent, name) {
            (Some(Tag::Paragraph), _) => paragraph.span.props = Some(at),
            (Some(Tag::Run), _) => paragraph.run.props = Some(at),
            (_, "rPr") if in_paragraph_props && self.open[depth] == Tag::Properties => {
                paragraph.span.mark_props = Some(at);
                paragraph.in_mark_props = true;
            }
            (_, "sectPr") => paragraph.span.ends_section = true,
            _ => {}
        }
    }

    fn end_properties(&mut self, at: usize) {
        let Some(paragraph) = &mut self.paragraph else {
            return;
        };
        let ended = match self.open.last() {
            Some(Tag::Paragraph) => &mut paragraph.span.props,
            Some(Tag::Run) => &mut paragraph.run.props,
            _ if paragraph.in_mark_props && self.open.len() == paragraph.depth + 1 => {
                paragraph.in_mark_props = false;
                &mut paragraph.span.mark_props
            }
            _ => return,
        };
        if let Some(props) = ended {
            props.end = at;
        }
    }

    fn within(&self) -> Within {
        let link = self.paragraph.as_ref().and_then(|p| p.run.link.as_ref());
        Within {
            zone: self.edges,
            depth: self.bookmarks.len() + usize::from(link.is_some()),
            bookmarked: self.bookmarks.values().copied().max().unwrap_or(0),
            linked: if link.is_some() { self.linked } else { 0 },
        }
    }

    fn in_field(&self) -> bool {
        self.paragraph.as_ref().is_some_and(|p| p.solids.in_field())
    }

    /// Something in a run or in the paragraph begins that is not text.
    fn begin_solid(&mut self, holds: Holds, at: Range<usize>) {
        let within = self.within();
        if let Some(Candidate {
            span, run, solids, ..
        }) = &mut self.paragraph
        {
            solids.pass();
            solids.begin(at, holds, within, run, &mut span.pieces);
        }
    }

    /// The last piece that is not text has more in it than shows.
    fn keep_solid(&mut self) {
        // Text there is on another side of the edges in it.
        self.edges += 1;
        let paragraph = self.paragraph.as_mut();
        if let Some(piece) = paragraph.and_then(|p| p.span.pieces.last_mut()) {
            piece.stays = true;
        }
    }

    fn count_field(&mut self, kind: Option<&str>) {
        match kind {
            Some("begin") => self.fields += 1,
            Some("end") => self.fields = self.fields.saturating_sub(1),
            _ => {}
        }
    }

    /// A mark of a field in a run of the paragraph.
    fn field_mark(&mut self, kind: Option<String>, at: Range<usize>) {
        let (is_first, within) = (self.fields == 0, self.within());
        self.count_field(kind.as_deref());
        let (is_last, depth) = (self.fields == 0, self.open.len());
        let Some(Candidate {
            span, run, solids, ..
        }) = &mut self.paragraph
        else {
            return;
        };
        let is_known = match kind.as_deref() {
            Some("begin") if is_first => {
                solids.begin_field(at, depth, within, run, &mut span.pieces);
                true
            }
            Some("end") if is_last => {
                // All of it is in the same links and changes.
                let first = span.pieces.last().map(|piece| &piece.run.around);
                first == Some(&run.around) && solids.end_field(at.start, depth).is_some()
            }
            _ => solids.in_field(),
        };
        if !is_known {
            self.refuse(Unmapped::OtherMarkup);
        }
    }

    /// A run in an element that stands for its text as a whole.
    fn begin_inner_run(&mut self, tag: Range<usize>) {
        let paragraph = self.paragraph.as_mut();
        if let Some(piece) = paragraph.and_then(|p| p.span.pieces.last_mut()) {
            piece.runs.push(RunSpan {
                tag,
                ..RunSpan::default()
            });
        }
    }

    /// The properties of the last of those runs, `at` or up to its end.
    fn inner_properties(&mut self, at: Range<usize>) {
        let paragraph = self.paragraph.as_mut();
        let piece = paragraph.and_then(|p| p.span.pieces.last_mut());
        if let Some(run) = piece.and_then(|piece| piece.runs.last_mut()) {
            let start = run.props.as_ref().map_or(at.start, |props| props.start);
            run.props = Some(start..at.end);
        }
    }

    fn begin_text(&mut self, reader: &NsReader<&[u8]>, e: &BytesStart, at: Range<usize>) {
        let within = self.within();
        let Some(paragraph) = &mut self.paragraph else {
            return;
        };
        paragraph.solids.pass();
        paragraph.span.pieces.push(TextSpan {
            // The end is set when the element closes.
            text: at.end..at.end,
            text_tag: at,
            preserves_space: false,
            holds: Holds::Text,
            shows: String::new(),
            runs: Vec::new(),
            stays: false,
            is_comment: false,
            inside: None,
            is_fixed: false,
            is_form: false,
            within,
            run: paragraph.run.clone(),
        });
        let mut preserves_space = false;
        for attr in e.attributes() {
            let Ok(attr) = attr else {
                paragraph.refuse(Unmapped::OtherMarkup);
                return;
            };
            let key = attr.key.as_ref();
            if key == "xmlns" || key.starts_with("xmlns:") {
                continue;
            }
            let (space, local) = reader.resolver().resolve_attribute(attr.key);
            let is_xml = matches!(space, ResolveResult::Bound(Namespace(XML)));
            match (is_xml && local.as_ref() == "space", attr.value.as_ref()) {
                (true, "preserve") => preserves_space = true,
                (true, "default") => {}
                _ => paragraph.refuse(Unmapped::OtherMarkup),
            }
        }
        if let Some(piece) = paragraph.span.pieces.last_mut() {
            piece.preserves_space = preserves_space;
        }
    }

    /// Text is expected only in a run's text and, unread, in properties.
    fn text(&mut self, text: &str) {
        if !text.trim().is_empty() {
            self.controls.pass(true);
        }
        let in_text = matches!(
            self.open.last(),
            Some(Tag::Text | Tag::Properties | Tag::Inside)
        );
        let in_solid = matches!(
            self.open.last(),
            Some(Tag::Thing | Tag::Control | Tag::Inner)
        );
        let expected = in_text || in_solid;
        if !expected && !text.trim().is_empty() {
            self.refuse(Unmapped::OtherMarkup);
        }
    }

    /// The innermost element closes; `at` is its end tag.
    fn end(&mut self, xml: &str, at: Range<usize>) {
        let tag = self.open.pop();
        let in_text = matches!(self.open.last(), Some(Tag::Body | Tag::Cell));
        if in_text && !matches!(tag, Some(Tag::Bookmark | Tag::Note)) {
            self.after_paragraph = tag == Some(Tag::Paragraph);
        }
        if matches!(tag, Some(Tag::Cell | Tag::Body)) {
            self.before.clear();
        }
        let within = self.within();
        let control = self.controls.end(xml, &at);
        let Some(paragraph) = &mut self.paragraph else {
            return;
        };
        if let Some((control, piece)) = control.zip(paragraph.span.pieces.last_mut()) {
            // One that is in something else goes with that.
            piece.stays |= control.stays;
            piece.is_fixed |= control.is_fixed;
            piece.is_form |= control.is_form;
            piece.inside = control.inside;
        }
        match tag {
            Some(Tag::Text) => {
                if let Some(piece) = paragraph.span.pieces.last_mut() {
                    piece.text.end = at.start;
                }
            }
            Some(Tag::Thing | Tag::Control) => {
                if let Some(piece) = paragraph.span.pieces.last_mut() {
                    piece.text.end = at.end;
                }
            }
            Some(Tag::FieldMark) => {
                let pieces = &mut paragraph.span.pieces;
                paragraph.solids.close_field_mark(at.end, pieces);
            }
            Some(Tag::Run) => {
                let pieces = &mut paragraph.span.pieces;
                paragraph.solids.end_run(at.end, &paragraph.run, pieces);
                if let Some(Stage::Reference { seen }) = paragraph.comment {
                    if let Some(piece) = pieces.last_mut().filter(|_| seen) {
                        piece.text.end = at.end;
                        paragraph.comment = None;
                        self.edges += 1;
                    } else {
                        paragraph.refuse(Unmapped::OtherMarkup);
                    }
                }
            }
            Some(Tag::InnerProperties) => self.inner_properties(at),
            Some(Tag::Bookmark) => {
                if let Some(edge) = paragraph.span.edges.last_mut() {
                    edge.end = at.end;
                }
            }
            Some(Tag::Link) => {
                self.edges += 1;
                paragraph.run.link = None;
                paragraph.around.pop();
            }
            Some(Tag::Change) => {
                paragraph.around.pop();
            }
            Some(Tag::Properties) => self.end_properties(at.end),
            Some(Tag::Paragraph) => {
                if let Some(mut paragraph) = self.paragraph.take() {
                    if self.fields > 0 {
                        paragraph.refuse(Unmapped::InField);
                    }
                    if !self.ranges.is_empty() {
                        paragraph.refuse(Unmapped::InRange);
                    }
                    if paragraph.comment.is_some() {
                        paragraph.refuse(Unmapped::OtherMarkup);
                    }
                    self.found.push(paragraph.finish(xml, at, within));
                }
            }
            _ => {}
        }
    }
}

/// Tracked changes, of text, marks or formatting.
pub(super) fn is_tracked(name: &str) -> bool {
    matches!(name, "ins" | "del" | "moveFrom" | "moveTo") || name.ends_with("Change")
}

/// Those of them in properties that Quill does not know: the others are the
/// ones of a paragraph's mark, and what a format was before.
fn is_other_change(name: &str) -> bool {
    is_tracked(name) && !matches!(name, "ins" | "del" | "rPrChange" | "pPrChange")
}

fn is_field_code(name: &str) -> bool {
    matches!(name, "instrText" | "delInstrText")
}

/// Each character of XML text and the bytes it takes up in `raw`. None
/// where a reference is not one of XML's own.
pub(super) fn characters(raw: &str) -> impl Iterator<Item = Option<(char, usize)>> + '_ {
    let mut rest = raw;
    std::iter::from_fn(move || {
        let first = rest.chars().next()?;
        let read = if first == '&' {
            reference(rest)
        } else {
            Some((first, first.len_utf8()))
        };
        rest = read.map_or("", |(_, bytes)| &rest[bytes..]);
        Some(read)
    })
}

/// The character the reference `text` begins with stands for, and the
/// reference's length.
fn reference(text: &str) -> Option<(char, usize)> {
    let end = text.find(';')?;
    let c = match &text[1..end] {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        name => {
            let digits = name.strip_prefix('#')?;
            let code = match digits.strip_prefix('x') {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => digits.parse().ok()?,
            };
            char::from_u32(code)?
        }
    };
    Some((c, end + 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docx::namespaces::WORD;

    #[test]
    fn references_are_one_character_and_all_their_bytes() {
        let read: Option<Vec<_>> = characters("a&amp;&#x1F600;\u{e9}&#60;").collect();
        assert_eq!(
            read.unwrap(),
            [
                ('a', 1),
                ('&', 5),
                ('\u{1F600}', 9),
                ('\u{e9}', 2),
                ('<', 5)
            ]
        );
        for bad in ["&none;", "&", "&#xD800;", "&#;"] {
            assert!(characters(bad).any(|c| c.is_none()), "{bad}");
        }
    }

    /// Other checks refuse to take a comment out too. The piece says so itself,
    /// so that no edit has to know them.
    #[test]
    fn a_comment_is_a_piece_that_stays() {
        let xml = format!(
            r#"<w:document xmlns:w="{WORD}"><w:body><w:p><w:r><w:t>a</w:t></w:r><w:commentRangeStart w:id="1"/><w:r><w:t>b</w:t></w:r><w:commentRangeEnd w:id="1"/><w:r><w:commentReference w:id="1"/></w:r></w:p></w:body></w:document>"#
        );
        let found = find(&xml, 0).ok().unwrap();
        let pieces = &found[0].span.as_ref().ok().unwrap().pieces;
        let is: Vec<_> = pieces.iter().map(|p| (p.stays, p.is_comment)).collect();
        assert_eq!(is, [(false, false), (true, true)]);
    }

    #[test]
    fn only_ranges_are_taken_for_ranges() {
        assert_eq!(range_edge("bookmarkStart"), Some(("bookmark", true)));
        assert_eq!(range_edge("permEnd"), Some(("perm", false)));
        assert_eq!(
            range_edge("moveFromRangeStart"),
            Some(("moveFromRange", true))
        );
        assert_eq!(range_edge("proofErr"), None);
        assert_eq!(range_edge("rubyStart"), None);
    }
}
