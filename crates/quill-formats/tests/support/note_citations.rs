//! Files with citations in the text and in footnotes and endnotes, shared by
//! integration tests and libFuzzer. What each part cites is known from how
//! the file was made, not from reading it.
#[allow(dead_code)]
#[path = "docx_audit.rs"]
mod fixture;
use quill_core::para::chars;
use quill_core::props::CharProps;
use quill_core::sources::Citation;
use quill_core::{Document, Paragraph, Position, Selection, StoryId};
use quill_formats::docx::{self, patch::patched, source::DocxSource};
use quill_formats::zip;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const B: &str = "http://schemas.openxmlformats.org/officeDocument/2006/bibliography";
pub const MAIN: &str = "word/document.xml";
pub const FOOTNOTES: &str = "word/footnotes.xml";
pub const ENDNOTES: &str = "word/endnotes.xml";
const PARTS: [&str; 3] = [MAIN, FOOTNOTES, ENDNOTES];
/// The footnotes and the endnote of a file. A footnote and the endnote have
/// the same number, which is right: each kind has its own.
pub const NOTES: [(&str, u32); 3] = [("footnote", 5), ("footnote", 2), ("endnote", 2)];

/// The works in the file: the tag and the title. Two differ by case alone,
/// two have one title, and one has the characters XML escapes.
pub const WORKS: [(&str, &str); 4] = [
    ("Smi20", "Ants"),
    ("smi20", "Bees"),
    ("Jon21", "Ants"),
    ("A&B", "Cats"),
];

pub fn escaped(text: &str) -> String {
    let text = text.replace('&', "&amp;").replace('<', "&lt;");
    text.replace('>', "&gt;").replace('"', "&quot;")
}

/// A field with the instruction in the runs `instr` and the result `shown`,
/// if it has one, which looks like Word made it. `begin` is for attributes.
pub fn field(instr: &[&str], shown: Option<&str>, begin: &str) -> String {
    let mut out =
        format!(r#"<w:r><w:rPr><w:i/></w:rPr><w:fldChar w:fldCharType="begin"{begin}/></w:r>"#);
    for text in instr {
        out += &format!(
            r#"<w:r><w:rPr><w:i/></w:rPr><w:instrText xml:space="preserve">{}</w:instrText></w:r>"#,
            escaped(text)
        );
    }
    if let Some(shown) = shown {
        out += &format!(
            r#"<w:r><w:rPr><w:i/></w:rPr><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:rPr><w:i/><w:noProof/></w:rPr><w:t>{}</w:t></w:r>"#,
            escaped(shown)
        );
    }
    out + r#"<w:r><w:rPr><w:i/></w:rPr><w:fldChar w:fldCharType="end"/></w:r>"#
}

/// `field` in the content control that Word puts a citation in.
pub fn control(id: usize, field: &str) -> String {
    format!(
        r#"<w:sdt><w:sdtPr><w:id w:val="{}"/><w:citation/></w:sdtPr><w:sdtContent>{field}</w:sdtContent></w:sdt>"#,
        5000 + id
    )
}

/// The part with the works.
fn sources() -> String {
    let work = |&(tag, title): &(&str, &str)| {
        format!(
            "<b:Source><b:Tag>{}</b:Tag><b:SourceType>Book</b:SourceType><b:Title>{title}</b:Title><b:Year>2020</b:Year><b:Author><b:Author><b:NameList><b:Person><b:Last>Smith</b:Last></b:Person></b:NameList></b:Author></b:Author></b:Source>",
            escaped(tag)
        )
    };
    let works: String = WORKS.iter().map(work).collect();
    format!(
        r#"<b:Sources SelectedStyle="\APASixthEditionOfficeOnline.xsl" StyleName="APA" Version="6" xmlns:b="{B}">{works}</b:Sources>"#
    )
}

/// A file whose first paragraph is "First" and then `main`, and whose notes
/// say "Same" and then what `notes` has for each.
pub fn package(main: &str, notes: [&str; 3]) -> Vec<u8> {
    package_in([0, 1, 2], main, notes)
}

/// The same with the notes in the text in this `order` of [`NOTES`].
pub fn package_in(order: [usize; 3], main: &str, notes: [&str; 3]) -> Vec<u8> {
    let mut body = format!("<w:p><w:r><w:t>First</w:t></w:r>{main}</w:p>");
    let mut inside = [String::new(), String::new()];
    for ((kind, id), more) in order.map(|k| NOTES[k]).into_iter().zip(notes) {
        body += &format!(
            r#"<w:p><w:r><w:t>ref</w:t></w:r><w:r><w:{kind}Reference w:id="{id}"/></w:r></w:p>"#
        );
        // The part has them in another order than the text.
        inside[usize::from(kind == "endnote")].insert_str(
            0,
            &format!(
                r#"<w:{kind} w:id="{id}"><w:p><w:r><w:{kind}Ref/></w:r><w:r><w:t>Same</w:t></w:r>{more}<w:r><w:t>.</w:t></w:r></w:p></w:{kind}>"#
            ),
        );
    }
    let raw = fixture::package(&body);
    let old = zip::Archive::open(&raw).unwrap();
    let mut out = zip::Writer::new(0);
    for name in old.names() {
        let mut data = old.read(name).unwrap().unwrap();
        let (end, add) = match name {
            "[Content_Types].xml" => (
                "</Types>",
                ["footnotes", "endnotes"].map(|k| format!(r#"<Override PartName="/word/{k}.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{k}+xml"/>"#)),
            ),
            "word/_rels/document.xml.rels" => (
                "</Relationships>",
                ["footnotes", "endnotes"].map(|k| format!(r#"<Relationship Id="r{k}" Type="{R}/{k}" Target="{k}.xml"/>"#)),
            ),
            _ => {
                out.add(name, &data);
                continue;
            }
        };
        let mut xml = String::from_utf8(data).unwrap();
        xml.insert_str(xml.rfind(end).unwrap(), &add.concat());
        data = xml.into_bytes();
        out.add(name, &data);
    }
    for (k, inside) in ["footnote", "endnote"].into_iter().zip(inside) {
        let part = format!(
            r#"<w:{k}s xmlns:w="{W}"><w:{k} w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:{k}><w:{k} w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:{k}>{inside}</w:{k}s>"#
        );
        out.add(&format!("word/{k}s.xml"), part.as_bytes());
    }
    out.add("customXml/item1.xml", sources().as_bytes());
    out.finish()
}

pub fn part(bytes: &[u8], name: &str) -> String {
    let zip = zip::Archive::open(bytes).unwrap();
    String::from_utf8(zip.read(name).unwrap().unwrap()).unwrap()
}

/// Every part with its name.
pub fn parts(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let zip = zip::Archive::open(bytes).unwrap();
    let read = |name: &str| (name.to_string(), zip.read(name).unwrap().unwrap());
    zip.names().map(read).collect()
}

/// Every part of `file`, with the main one as `xml`.
pub fn with_main(file: &[u8], xml: &str) -> Vec<(String, Vec<u8>)> {
    let mut all = parts(file);
    let main = all.iter_mut().find(|(name, _)| name == MAIN).unwrap();
    main.1 = xml.as_bytes().to_vec();
    all
}

pub fn open(bytes: &[u8]) -> (DocxSource, Document) {
    let mut doc = docx::read(bytes).unwrap();
    doc.keep_in_bounds();
    let source = DocxSource::new(bytes.to_vec());
    source.identify(&mut doc);
    (source, doc)
}

/// The tags each citation in `paras` names, in order. Every mark must have a
/// citation of a work that the document has.
pub fn cited(doc: &Document, paras: &[Paragraph]) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    for para in paras {
        for (at, _) in para.text.match_indices(chars::CITATION) {
            let citation = doc.citation(para.chp_of_char(at).object);
            let entries = &citation.expect("a mark without a citation").entries;
            assert!(doc.source(&entries[0].tag).is_some(), "no such work");
            out.push(entries.iter().map(|e| e.tag.clone()).collect());
        }
    }
    out
}

/// What the text and the notes of `doc` say and cite, to compare with another
/// document: citations are numbered in the order they are in.
pub fn said(doc: &Document) -> (Vec<Paragraph>, Vec<Option<Citation>>) {
    let (mut paras, mut citations) = (doc.main.paras.clone(), Vec::new());
    paras.extend(doc.notes.paras.iter().cloned());
    for para in &mut paras {
        let marks = para.text.match_indices(chars::CITATION);
        let marks: Vec<usize> = marks.map(|(at, _)| at).collect();
        for at in marks {
            citations.push(doc.citation(para.chp_of_char(at).object).cloned());
            let number = citations.len() as u32;
            let end = at + chars::CITATION.len_utf8();
            para.format_range(at, end, &mut |look| look.object = number);
        }
    }
    (paras, citations)
}

/// What the text and each note cites, in the order of the text.
pub fn cited_by_place(doc: &Document) -> [Vec<Vec<String>>; 4] {
    let ids = quill_core::notes::note_ids(&doc.main.paras);
    let ranges = doc.note_ranges();
    let note = |k: usize| cited(doc, &doc.notes.paras[ranges[&ids[k]].clone()]);
    [cited(doc, &doc.main.paras), note(0), note(1), note(2)]
}

/// Every mark has a citation of its own, and there are no others.
pub fn assert_one_each(doc: &Document) {
    let ids = doc.citation_ids();
    let mut once = ids.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(once.len(), ids.len(), "two marks with one citation");
    assert_eq!(doc.citations.len(), ids.len(), "a citation without a mark");
}

pub const HEADER: &str = "word/header9.xml";

/// `file` with the part `name` replaced, or added.
pub fn with_part(file: &[u8], name: &str, text: &str) -> Vec<u8> {
    let mut out = zip::Writer::new(0);
    for (is, data) in parts(file) {
        if is != name {
            out.add(&is, &data);
        }
    }
    out.add(name, text.as_bytes());
    out.finish()
}

/// `file` with a header that says "Head" and refers to the footnote `id`.
pub fn with_header(file: &[u8], id: u32) -> Vec<u8> {
    let header = format!(
        r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:t>Head</w:t></w:r><w:r><w:footnoteReference w:id="{id}"/></w:r></w:p></w:hdr>"#
    );
    let types = part(file, "[Content_Types].xml").replace(
        "</Types>",
        r#"<Override PartName="/word/header9.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/></Types>"#,
    );
    let rels = part(file, "word/_rels/document.xml.rels").replace(
        "</Relationships>",
        &format!(
            r#"<Relationship Id="rHead" Type="{R}/header" Target="header9.xml"/></Relationships>"#
        ),
    );
    let main = part(file, MAIN);
    let at = main.rfind("<w:sectPr").unwrap();
    let at = at + main[at..].find('>').unwrap() + 1;
    let main = format!(
        r#"{}<w:headerReference xmlns:r="{R}" w:type="default" r:id="rHead"/>{}"#,
        &main[..at],
        &main[at..]
    );
    let mut file = with_part(file, HEADER, &header);
    for (name, text) in [
        ("[Content_Types].xml", types),
        ("word/_rels/document.xml.rels", rels),
        (MAIN, main),
    ] {
        file = with_part(&file, name, &text);
    }
    file
}

/// The text and the three notes: what each cites.
type Cited = [Vec<Vec<String>>; 4];

/// A field from two bytes, and the tags of the citation it is, if any. None
/// for the tags if it is not known what a reader should make of it.
fn made(id: usize, kind: u8, form: u8) -> (String, Option<Vec<Vec<String>>>) {
    let (tag, _) = WORKS[usize::from(kind) % WORKS.len()];
    let (other, _) = WORKS[usize::from(kind / 4) % WORKS.len()];
    let (instr, tags) = match kind / 16 {
        0..=5 => (format!(" CITATION {tag} \\l 1033 "), vec![tag]),
        6 | 7 => (format!(" CITATION {tag} \\p \"3 4\" \\n "), vec![tag]),
        8 | 9 => (
            format!(" citation \"{tag}\" \\m {other} "),
            vec![tag, other],
        ),
        10 => (format!(" CITATION {tag} \\m Nobody "), vec![tag, "Nobody"]),
        11 => (format!(" CITATION {tag} \\v 2 \\q odd "), vec![tag]),
        12 => (" CITATION Nobody ".into(), vec![]),
        13 => (" CITATION ".into(), vec![]),
        14 => (" CITATION \\l 1033 ".into(), vec![]),
        _ => (
            r#" ADDIN ZOTERO_ITEM CSL_CITATION {"citationID":"x"} "#.into(),
            vec![],
        ),
    };
    // The instruction can be in more than one run.
    let (a, b) = instr.split_at(usize::from(form / 16) % instr.len());
    let runs = if a.is_empty() { vec![b] } else { vec![a, b] };
    let begin = ["", r#" w:fldLock="1""#, r#" w:dirty="true""#][usize::from(form) % 3];
    let shown = (form & 4 == 0).then_some("(stored)");
    let mut xml = field(&runs, shown, begin);
    if form & 8 != 0 {
        xml = control(id, &xml);
    }
    let tags: Vec<String> = tags.into_iter().map(String::from).collect();
    let mut known = Some(if tags.is_empty() { vec![] } else { vec![tags] });
    // Cut short, or with another field where none can be.
    let broken = match form {
        0xf0..=0xf3 => Some(("end", "separate")),
        0xf4..=0xf7 => Some(("end", "begin")),
        0xf8..=0xfb => Some(("begin", "end")),
        0xfc..=0xff => Some(("separate", "begin")),
        _ => None,
    };
    if let Some((was, is)) = broken {
        let mark = |kind: &str| format!(r#"w:fldCharType="{kind}""#);
        xml = xml.replace(&mark(was), &mark(is));
        known = None;
    }
    (xml, known)
}

/// A field that a file was made with.
struct Made {
    xml: String,
    /// It is a citation, and locked, so it cannot be taken out of the file.
    is_locked: bool,
}

/// The fields that are left in the text and the notes, by their places among
/// those that the file was made with. Quill's own numbers are not in it.
type Left = [Vec<usize>; 4];

/// What `file` has for the text and each of its notes, which are in `order`.
fn written(file: &[u8], order: [usize; 3]) -> [String; 4] {
    let note = |k: usize| {
        let (kind, id) = NOTES[order[k]];
        let xml = part(file, &format!("word/{kind}s.xml"));
        let start = xml.find(&format!(r#"<w:{kind} w:id="{id}">"#)).unwrap();
        let end = start + xml[start..].find(&format!("</w:{kind}>")).unwrap();
        xml[start..end].to_string()
    };
    [part(file, MAIN), note(0), note(1), note(2)]
}

/// What the text and the notes have at some time.
#[derive(Clone)]
struct State {
    cited: Cited,
    /// For each citation, the field that it is.
    marks: Left,
    left: Left,
}

struct Run {
    source: DocxSource,
    doc: Document,
    is: State,
    /// What there was before each step, and after those that were undone.
    undo: Vec<State>,
    redo: Vec<State>,
    /// What the file has now.
    in_file: State,
    /// The fields it was made with, and the order of its notes. None if it is
    /// not known what the reader makes of them, or once Quill wrote them.
    made: Option<(Vec<Made>, [usize; 3])>,
    /// How many citations came back past a save with typing since.
    restored: usize,
}

impl Run {
    fn check(&self) {
        assert_eq!(cited_by_place(&self.doc), self.is.cited);
        let ids = self.doc.citation_ids();
        assert!(ids.iter().all(|id| self.doc.citation(*id).is_some()));
        assert_eq!(self.doc.sources.len(), WORKS.len());
    }

    fn step(&mut self, is: State, f: impl FnOnce(&mut Document)) {
        let caret = Selection::caret(Position::new(0, 0));
        self.doc.begin("Step", caret);
        f(&mut self.doc);
        self.doc.commit(caret);
        self.undo.push(std::mem::replace(&mut self.is, is));
        self.redo.clear();
    }

    /// Type a letter in the text or a note, away from any field's inside.
    fn type_in(&mut self, which: usize, at: usize) {
        let (story, para, word) = match which % 4 {
            0 => (StoryId::Main, 0, "First"),
            k => (StoryId::Notes, k - 1, "Same"),
        };
        let text = &self.doc.story(story).paras[para].text;
        // In or beside the word, which stays the first there, or at the end.
        let start = text.find(&word[..1]).unwrap();
        let offset = match at % 8 {
            7 if story == StoryId::Notes => text.len(),
            k => start + 1 + k.min(word.len() - 1),
        };
        let offset = (offset..).find(|&at| text.is_char_boundary(at)).unwrap();
        let typed = ["a", "&", "\u{e9}", "<"][at / 8 % 4];
        self.step(self.is.clone(), |doc| {
            let look = doc.story(story).paras[para].chp_at(offset);
            let look = CharProps { object: 0, ..look };
            doc.insert_text(story, Position::new(para, offset), typed, look);
        });
    }

    /// Take out a citation of the text or a note, if it has any.
    fn delete(&mut self, which: usize, at: usize) {
        let place = which % 4;
        let count = self.is.cited[place].len();
        if count == 0 {
            return;
        }
        let (story, para) = match place {
            0 => (StoryId::Main, 0),
            k => (StoryId::Notes, k - 1),
        };
        let text = &self.doc.story(story).paras[para].text;
        let gone = at % count;
        let (start, mark) = text.match_indices(chars::CITATION).nth(gone).unwrap();
        let end = Position::new(para, start + mark.len());
        let mut is = self.is.clone();
        is.cited[place].remove(gone);
        if self.made.is_some() {
            let field = is.marks[place].remove(gone);
            is.left[place].retain(|left| *left != field);
        }
        self.step(is, |doc| {
            doc.delete(story, Position::new(para, start), end);
        });
    }

    fn go(&mut self, back: bool) {
        let (from, to) = match back {
            true => (&mut self.undo, &mut self.redo),
            false => (&mut self.redo, &mut self.undo),
        };
        let done = if back {
            self.doc.undo()
        } else {
            self.doc.redo()
        };
        assert_eq!(done.is_some(), !from.is_empty());
        if let Some(is) = from.pop() {
            to.push(std::mem::replace(&mut self.is, is));
        }
    }

    /// Save in the file. That takes out just the fields of the citations that
    /// went, or is refused.
    fn save(&mut self, reopen: bool) {
        let before = self.source.bytes().to_vec();
        let saved = match patched(&self.source, &self.doc, 0) {
            Ok(bytes) => bytes.into_owned(),
            Err(why) => {
                assert_eq!(self.source.bytes(), before);
                assert_ne!(self.must_save(), Some(true), "refused: {why:?}");
                return;
            }
        };
        assert_ne!(self.must_save(), Some(false), "saved");
        self.check_fields(&saved);
        let others = |file: &[u8]| {
            let mut all = parts(file);
            all.retain(|(name, _)| !PARTS.contains(&&**name));
            all
        };
        assert_eq!(others(&saved), others(self.source.bytes()));
        let (source, doc) = open(&saved);
        assert!(said(&doc) == said(&self.doc), "it reads as something else");
        assert_eq!(cited_by_place(&doc), self.is.cited);
        assert_one_each(&doc);
        if reopen {
            self.start(source, doc);
        } else {
            self.source = self.source.edited(saved, &self.doc);
        }
        self.in_file = self.is.clone();
    }

    /// Take a citation out of a footnote, save, go back and type in the text:
    /// the next save must have the field there was and what was typed.
    fn restore(&mut self, which: usize, at: usize) {
        let Some((made, order)) = &self.made else {
            return;
        };
        let place = 1 + which % 3;
        let marks = &self.is.marks[place];
        if NOTES[order[place - 1]].0 != "footnote" || marks.is_empty() {
            return;
        }
        if made[marks[at % marks.len()]].is_locked || self.must_save() != Some(true) {
            return;
        }
        self.save(false);
        let whole = self.in_file.clone();
        self.delete(place, at);
        self.save(false);
        assert_ne!(self.in_file.left, whole.left);
        self.go(true);
        self.type_in(0, at);
        self.save(false);
        assert_eq!(self.in_file.left, whole.left, "it is not back");
        self.restored += 1;
    }

    /// Whether a save must be possible, or must not. None where either is
    /// right: a citation that is not in the file can come back only by Undo
    /// to just what a save had, and little is known of some files.
    fn must_save(&self) -> Option<bool> {
        let (made, _) = self.made.as_ref()?;
        let (is, was) = (self.is.left.concat(), self.in_file.left.concat());
        if is.iter().any(|field| !was.contains(field)) {
            return None;
        }
        let mut gone = was.iter().filter(|field| !is.contains(field));
        Some(gone.all(|field| !made[*field].is_locked))
    }

    /// Each field that is left is in `saved` as it was made, in its place, and
    /// there are no others.
    fn check_fields(&self, saved: &[u8]) {
        let Some((made, order)) = &self.made else {
            return;
        };
        for (xml, left) in written(saved, *order).iter().zip(&self.is.left) {
            let mut rest = xml.as_str();
            for field in left {
                let field = &made[*field].xml;
                let at = rest.find(field).expect("a field that is gone or changed");
                rest = &rest[at + field.len()..];
            }
            for what in ["<w:fldChar ", "<w:sdt>", "<w:instrText "] {
                let count = |xml: &str| xml.matches(what).count();
                let all: usize = left.iter().map(|field| count(&made[*field].xml)).sum();
                assert_eq!(count(xml), all, "more fields than there should be");
            }
        }
    }

    /// Write the whole file anew, and go on with that if `reopen`.
    fn rewrite(&mut self, reopen: bool) {
        let bytes = docx::write(&self.doc, 0);
        let (source, doc) = open(&bytes);
        assert_eq!(cited_by_place(&doc), self.is.cited);
        assert_one_each(&doc);
        let labels = |doc: &Document| -> Vec<String> {
            let labels = doc.citation_labels();
            let ids = doc.citation_ids();
            ids.iter().map(|id| labels[id].clone()).collect()
        };
        assert_eq!(labels(&doc), labels(&self.doc));
        if reopen {
            self.made = None;
            self.start(source, doc);
        }
    }

    fn start(&mut self, source: DocxSource, doc: Document) {
        (self.source, self.doc) = (source, doc);
        self.undo.clear();
        self.redo.clear();
    }
}

/// A file with up to eight fields, two bytes for each after one for how many,
/// whether they are all alike and the order of the notes, and then edits,
/// Undo, saves and opening again, two bytes for each. Returns how many times
/// `restore` did its work.
pub fn program(data: &[u8]) -> usize {
    let [first, rest @ ..] = data else {
        return 0;
    };
    let count = usize::from(first % 9).min(rest.len() / 2);
    let are_alike = first / 9 % 2 == 1;
    let order = [[0, 1, 2], [0, 2, 1], [2, 0, 1]][usize::from(first / 18) % 3];
    let (made_of, steps) = rest.split_at(count * 2);
    let mut texts = [const { String::new() }; 4];
    let mut expected: Cited = Default::default();
    let (mut marks, mut left) = (Left::default(), Left::default());
    let (mut fields, mut is_known) = (Vec::new(), true);
    for (k, &[own, form]) in made_of.as_chunks::<2>().0.iter().enumerate() {
        let kind = if are_alike { made_of[0] } else { own };
        let (xml, tags) = made(k, kind, form);
        let place = usize::from(own ^ (form / 2)) % 4;
        texts[place] += &format!("{xml}<w:r><w:t>x</w:t></w:r>");
        left[place].push(k);
        match tags {
            Some(tags) => {
                marks[place].extend(tags.iter().map(|_| k));
                expected[place].extend(tags);
            }
            None => is_known = false,
        }
        let is_locked = xml.contains("w:fldLock");
        fields.push(Made { xml, is_locked });
    }
    let [main, notes @ ..] = &texts;
    let file = package_in(order, main, notes.each_ref().map(|text| text.as_str()));
    let (source, doc) = open(&file);
    assert_one_each(&doc);
    let cited = cited_by_place(&doc);
    if is_known {
        assert_eq!(cited, expected);
    }
    assert_eq!(patched(&source, &doc, 0).unwrap(), file);
    let is = State { cited, marks, left };
    let mut run = Run {
        source,
        doc,
        in_file: is.clone(),
        is,
        undo: Vec::new(),
        redo: Vec::new(),
        made: is_known.then_some((fields, order)),
        restored: 0,
    };
    for &[op, more] in steps.as_chunks::<2>().0.iter().take(16) {
        let (which, at) = (usize::from(op / 16), usize::from(more));
        match op % 16 {
            0..=4 => run.type_in(which, at),
            5 | 6 => run.delete(which, at),
            7 | 8 => run.go(true),
            9 => run.go(false),
            10 | 11 => run.save(false),
            12 | 13 => run.save(true),
            14 => run.rewrite(at % 2 == 0),
            _ => run.restore(which, at),
        }
        run.check();
    }
    run.save(false);
    run.rewrite(false);
    while !run.undo.is_empty() {
        run.go(true);
        run.check();
    }
    run.save(true);
    run.restored
}
