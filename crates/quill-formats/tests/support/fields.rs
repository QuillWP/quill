//! Edits of a form with two fields next to each other, by a program of bytes, and
//! what they should come to, worked out in another way: from the pieces of text
//! in and out of the fields. For the tests and the fuzz target.

use super::{MAIN, control, fixture, parts};
use quill_core::control::{ControlId, Refusal};
use quill_core::{Document, Position, Selection, StoryId};
use quill_formats::docx;
use quill_formats::docx::patch::patched;
use quill_formats::docx::source::DocxSource;

/// What a program did.
#[derive(Default, Debug)]
#[allow(dead_code)]
pub struct Did {
    /// Values that changed, and those of them that were emptied.
    pub filled: usize,
    pub emptied: usize,
    /// Edits outside the fields.
    pub beside: usize,
    /// Edits that were not to be, for a lock or the edge of a field.
    pub refused: usize,
    /// Saves with something to change, and how often the file was opened again.
    pub saved: usize,
    pub reopened: usize,
    /// Files written whole, and those from a recovered document.
    pub converted: usize,
    pub recovered: usize,
    /// Values saved in more than one run, and how often Word divided some.
    pub split: usize,
    pub divided: usize,
    /// Fields with a lock that is not clear.
    pub unclear: usize,
    /// Values saved in a field that Word had left empty.
    pub blanks: usize,
    /// In a cell of a table: values that changed, edits that were not to be, and
    /// how often the file was opened again.
    pub cell_fills: usize,
    pub cell_refusals: usize,
    pub cell_reopens: usize,
}

/// Programs for what went wrong once: the same words typed again beside other new
/// text, text beside an empty field that is locked, and between two when one is
/// empty. Then a value that goes, is saved, comes back and is opened again, and one
/// in a file that Word divided, and that is written whole after a recovery, with locks that are not clear.
/// The last two are in a cell of a table, one of them with a lock.
#[allow(dead_code)]
pub const SEEDS: [&[u8]; 11] = [
    &[6, 61, 120, 98, 29, 88, 118, 176],
    &[14, 65, 77, 112, 166, 71],
    &[133, 212, 209, 193, 26, 107, 106, 58],
    &[162, 193, 209, 207, 119, 237],
    &[2, 1, 2, 0, 10, 0, 8, 0, 10, 0, 9, 0, 11, 0, 24, 0, 11, 0],
    &[0, 20, 50, 0, 62, 1, 17, 7, 10, 0, 8, 0, 8, 0, 11, 0],
    &[
        0, 12, 0, 0, 11, 200, 2, 0, 11, 200, 0, 8, 10, 0, 8, 0, 11, 200,
    ],
    &[
        0, 3, 0, 0, 11, 70, 12, 1, 10, 0, 11, 200, 2, 0, 11, 70, 24, 0, 11, 0,
    ],
    &[129, 134, 0, 0, 0, 1, 11, 140, 0, 0, 11, 220, 10, 0],
    &[
        0, 0, 0, 0, 10, 0, 0, 1, 10, 0, 8, 0, 10, 0, 2, 0, 11, 0, 12, 0, 11, 220, 10, 0,
    ],
    &[3, 5, 0, 0, 24, 1, 6, 40, 10, 0, 11, 70, 0, 1, 11, 0],
];

/// The text before the first field, in it, between the two, in the second and
/// after that.
type Texts = [String; 5];

const LOCKS: [&str; 5] = [
    "",
    "unlocked",
    "sdtLocked",
    "contentLocked",
    "sdtContentLocked",
];
/// Locks that do not say what they keep, so they keep all there is.
const UNCLEAR: [&str; 4] = [
    "<w:lock/>",
    r#"<w:lock w:val="Unlocked"/>"#,
    r#"<w:lock val="unlocked"/>"#,
    r#"<w:lock w:val="unlocked"/><w:lock w:val="unlocked"/>"#,
];
/// A table with two columns, and how a cell of it begins.
const TABLE: &str =
    r#"<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="2400"/><w:gridCol w:w="2400"/></w:tblGrid>"#;
const CELL: &str = r#"<w:tc><w:tcPr><w:tcW w:w="2400" w:type="dxa"/><w:shd w:val="clear" w:fill="FFEECC"/></w:tcPr>"#;
const VALUES: [&str; 6] = ["Ada", "Ada", "", "aa", "e\u{301}\u{1f642}", "S&\u{e9} e"];
const TYPED: [&str; 8] = [
    "x",
    "&",
    "Ada",
    "aa",
    "\u{e9}",
    "\u{301}",
    "<\u{1f642}>",
    "a b",
];

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn run(text: &str) -> String {
    format!(
        "<w:r><w:rPr><w:i/><w:iCs w:val=\"0\"/></w:rPr><w:t>{}</w:t></w:r>",
        escaped(text)
    )
}

/// The document in `bytes` with the fields of its forms.
pub fn open(bytes: Vec<u8>) -> (DocxSource, Document) {
    let mut doc = docx::read_fields(&bytes).unwrap();
    doc.keep_in_bounds();
    let source = DocxSource::new(bytes).reading_fields(true);
    source.identify(&mut doc);
    (source, doc)
}

struct Form {
    props: [String; 2],
    fixed: [bool; 2],
    /// What Word has where a field has nothing in it. It stays until a value is
    /// saved there, and can come back when that goes.
    blanks: [Option<String>; 2],
    was_filled: [bool; 2],
    /// What Word has around the text of a field in more than one run.
    split: [Option<String>; 2],
}

/// `text` in `count` runs of one look, as Word leaves it when some of it was typed at
/// another time. Some have nothing in them.
fn split(text: &str, count: usize, seed: usize) -> String {
    let mut out = String::new();
    let mut rest = text;
    for i in 0..count {
        let at = if i + 1 == count {
            rest.len()
        } else {
            place(rest, seed / (i + 1))
        };
        let (own, after) = rest.split_at(at);
        rest = after;
        let own = run(own).replace("<w:t>", r#"<w:t xml:space="preserve">"#);
        out += &own.replacen("<w:r>", &format!(r#"<w:r w:rsidR="00AB{i:04}">"#), 1);
        if (seed + i).is_multiple_of(3) {
            out += r#"<w:proofErr w:type="spellStart"/>"#;
        }
    }
    out
}

/// `xml` with nothing in its text elements, and what was there.
fn without_text(xml: &str) -> (String, String) {
    let (mut bare, mut text) = (String::new(), String::new());
    for (i, piece) in xml.split("<w:t ").enumerate() {
        if i == 0 {
            bare += piece;
            continue;
        }
        let (tag, after) = piece.split_once('>').unwrap();
        let (own, after) = after.split_once("</w:t>").unwrap();
        text += own;
        bare += &format!("<w:t {tag}></w:t>{after}");
    }
    (bare, text)
}

/// A field with nothing in it as Word writes one, for some of the bytes that say
/// what a field is.
fn blank(props: &str, byte: u8) -> Option<String> {
    let props = format!("<w:rPr><w:i/><w:iCs w:val=\"0\"/></w:rPr>{props}");
    match byte / 30 {
        1 | 3 => {
            Some(control(&props, "").replace("<w:sdtContent></w:sdtContent>", "<w:sdtContent/>"))
        }
        2 | 7 => Some(control(
            &format!("<w:showingPlcHdr/>{props}"),
            r#"<w:r><w:t xml:space="preserve">     </w:t></w:r>"#,
        )),
        _ => None,
    }
}

/// Where text `k` starts.
fn start(texts: &Texts, k: usize) -> usize {
    texts[..k].iter().map(String::len).sum()
}

/// The text outside the fields that is typed in at `at` when nothing says which:
/// the last one there.
fn outside(texts: &Texts, at: usize) -> Option<usize> {
    let holds = |k: &usize| (start(texts, *k)..=start(texts, k + 1)).contains(&at);
    [4, 2, 0].into_iter().find(holds)
}

/// A place in `text` between two characters.
fn place(text: &str, more: usize) -> usize {
    let places: Vec<usize> = text
        .char_indices()
        .map(|(at, _)| at)
        .chain([text.len()])
        .collect();
    places[more % places.len()]
}

/// Puts `typed` in place of `from..to`, as one step. `inside` is the field that
/// the caret is in.
fn put(
    doc: &mut Document,
    (from, to): (usize, usize),
    typed: &str,
    inside: Option<ControlId>,
) -> Option<Refusal> {
    let at = |offset| Position::new(0, offset);
    let mut caret = Selection::caret(at(from));
    caret.inside = inside;
    doc.begin("Typing", caret);
    if from < to {
        doc.delete(StoryId::Main, at(from), at(to));
    }
    if !typed.is_empty() {
        let look = doc.main.paras[0].chp_at(from);
        doc.insert_text(StoryId::Main, at(from), typed, look);
    }
    doc.commit(caret);
    doc.take_refusal().map(|(why, _)| why)
}

/// Panics unless `doc` is what `texts` say, with the same two fields.
fn check(doc: &Document, texts: &Texts) {
    let para = &doc.main.paras[0];
    assert_eq!(para.text, texts.concat());
    let fields: Vec<(usize, usize)> = para.controls.fields().map(|f| (f.start, f.end)).collect();
    let want = [1, 3].map(|k| (start(texts, k), start(texts, k + 1)));
    assert_eq!(fields, want, "{texts:?}");
    assert_eq!(doc.main.paras[1].text, "Ada");
}

/// A file that is `texts` in the form: each field is as it was but for its value,
/// and the text around them is in order.
fn check_file(bytes: &[u8], file: &[u8], form: &Form, texts: &Texts) {
    let (is, was) = (parts(bytes), parts(file));
    let names = |all: &super::Parts| all.keys().cloned().collect::<Vec<_>>();
    assert_eq!(names(&is), names(&was));
    let same = |(name, was): (&String, &String)| name == MAIN || is[name] == *was;
    assert!(was.iter().all(same));
    // All around the paragraph of the form is as it was.
    let outside = |main: &str| {
        let (before, own) = main.split_once("<w:p>").unwrap();
        let (_, after) = own.split_once("</w:p>").unwrap();
        (before.to_string(), after.to_string())
    };
    assert_eq!(outside(&is[MAIN]), outside(&was[MAIN]));
    let mut rest = is[MAIN].as_str();
    let mut around = Vec::new();
    for (n, (props, k)) in form.props.iter().zip([1, 3]).enumerate() {
        if let Some(blank) = form.blanks[n].as_ref().filter(|_| texts[k].is_empty()) {
            if let Some((before, after)) = rest.split_once(blank.as_str()) {
                around.push(before);
                rest = after;
                continue;
            }
            assert!(form.was_filled[n], "{blank} is not in {rest}");
        }
        if let Some(bare) = &form.split[n] {
            // Every run is as it was but for its text.
            let whole = control(props, "|");
            let (open, close) = whole.split_once('|').unwrap();
            let (before, own) = rest.split_once(open).expect("no field");
            let (own, after) = own.split_once(close).expect("no end");
            assert_eq!(without_text(own), (bare.clone(), escaped(&texts[k])));
            around.push(before);
            rest = after;
            continue;
        }
        // The space at an edge is kept only if that is said.
        let own = control(props, &run(&texts[k]));
        let spaced = own.replace("<w:t>", r#"<w:t xml:space="preserve">"#);
        let found = [own, spaced]
            .into_iter()
            .find_map(|own| rest.split_once(own.as_str()));
        let (before, after) = found.unwrap_or_else(|| panic!("{texts:?} is not in {rest}"));
        around.push(before);
        rest = after;
    }
    around.push(rest.split_once("</w:p>").unwrap().0);
    let words = |xml: &str| -> String {
        let runs = xml.split("<w:t").skip(1);
        runs.filter_map(|t| Some(t.split_once('>')?.1.split_once("</w:t>")?.0))
            .collect()
    };
    let around: Vec<String> = around.into_iter().map(words).collect();
    let want: Vec<String> = [0, 2, 4].map(|k| escaped(&texts[k])).to_vec();
    assert_eq!(around, want, "{}", is[MAIN]);
}

/// An edit: the text it is in, or None if it goes over the edge of a field, what
/// that is to be, and why it was not made.
struct Edit {
    k: Option<usize>,
    text: String,
    refusal: Option<Refusal>,
}

/// A form that is being edited, and what its texts should be.
struct Run {
    form: Form,
    file: Vec<u8>,
    source: DocxSource,
    doc: Document,
    texts: Texts,
    /// The values in the file.
    saved: [String; 2],
    undo: Vec<Texts>,
    redo: Vec<Texts>,
    /// The form is in a cell of a table.
    is_in_cell: bool,
    did: Did,
}

impl Run {
    fn new(kinds: [u8; 2]) -> Run {
        let mut did = Did::default();
        let mut texts: Texts = ["Same", "", "", "", "Same"].map(String::from);
        let mut form = Form {
            props: Default::default(),
            fixed: [false; 2],
            blanks: [None, None],
            was_filled: [false; 2],
            split: [None, None],
        };
        for (n, byte) in kinds.into_iter().enumerate() {
            let lock = match LOCKS[usize::from(byte % 5)] {
                "" => String::new(),
                "sdtContentLocked" if byte >= 128 => {
                    did.unclear += 1;
                    UNCLEAR[usize::from(byte / 5 % 4)].to_string()
                }
                lock => format!(r#"<w:lock w:val="{lock}"/>"#),
            };
            form.fixed[n] = LOCKS[usize::from(byte % 5)].contains("ontentLocked");
            form.props[n] = format!(r#"<w:alias w:val="Name"/><w:id w:val="{n}"/>{lock}<w:text/>"#);
            texts[2 * n + 1] = VALUES[usize::from(byte / 5 % 6)].to_string();
            let own = &mut form.props[n];
            form.blanks[n] = blank(own, byte).filter(|_| texts[2 * n + 1].is_empty());
            if form.blanks[n].is_some() {
                own.insert_str(0, "<w:rPr><w:i/><w:iCs w:val=\"0\"/></w:rPr>");
            }
        }
        let mut first = [1, 3].map(|k| run(&texts[k]));
        for (n, byte) in kinds.into_iter().enumerate() {
            let count = [1, 1, 1, 2, 3, 1, 12][usize::from(byte % 7)];
            if count > 1 && form.blanks[n].is_none() {
                first[n] = split(&texts[2 * n + 1], count, usize::from(byte));
                form.split[n] = Some(without_text(&first[n]).0);
            }
        }
        let field = |n: usize| {
            let own = || control(&form.props[n], &first[n]);
            form.blanks[n].clone().unwrap_or_else(own)
        };
        let paras = [
            [run(&texts[0]), field(0), field(1), run(&texts[4])].concat(),
            run("Ada"),
        ];
        let is_in_cell = (kinds[0] % 7 + kinds[1] % 7) % 7 < 2;
        let body = if is_in_cell {
            // The cells are the first two paragraphs, as those are without a table.
            let cells = paras
                .map(|p| format!("{CELL}<w:p>{p}</w:p></w:tc>"))
                .concat();
            format!("{TABLE}<w:tr>{cells}</w:tr></w:tbl><w:p></w:p>")
        } else {
            paras.map(|p| format!("<w:p>{p}</w:p>")).concat()
        };
        let file = fixture::package(&body);
        let (source, doc) = open(file.clone());
        check(&doc, &texts);
        Run {
            form,
            file,
            source,
            doc,
            saved: [1, 3].map(|k| texts[k].clone()),
            texts,
            undo: Vec::new(),
            redo: Vec::new(),
            is_in_cell,
            did,
        }
    }

    /// Makes the edit `op`, if that is one: `more` says where.
    fn edit(&mut self, op: u8, typed: &str, more: usize) -> Option<Edit> {
        let (doc, texts) = (&mut self.doc, &self.texts);
        // The field, or the place outside, that the edit is in.
        let k = if op < 5 {
            1 + 2 * (more % 2)
        } else {
            2 * (more % 3)
        };
        let (at, more) = (start(texts, k), more / 3);
        let own = (op < 5).then(|| doc.controls_in_text()[k / 2]);
        let typed = if op == 2 { "" } else { typed };
        let mut text = texts[k].clone();
        match op {
            // All of a value goes for another, or for nothing.
            0..=2 if !(text.is_empty() && typed.is_empty()) => {
                let refusal = put(doc, (at, at + text.len()), typed, own);
                let (k, text) = (Some(k), typed.to_string());
                Some(Edit { k, text, refusal })
            }
            // Text in a value or at its edge.
            3 | 4 => {
                let from = place(&text, more);
                text.insert_str(from, typed);
                let refusal = put(doc, (at + from, at + from), typed, own);
                Some(Edit {
                    k: Some(k),
                    text,
                    refusal,
                })
            }
            // The same outside, where nothing says which text it is.
            5 => {
                let at = at + place(&text, more);
                let k = outside(texts, at)?;
                text.clone_from(&texts[k]);
                text.insert_str(at - start(texts, k), typed);
                let refusal = put(doc, (at, at), typed, None);
                Some(Edit {
                    k: Some(k),
                    text,
                    refusal,
                })
            }
            // Any stretch of the text goes.
            6 | 7 => {
                let all = texts.concat();
                let (a, b) = (place(&all, more % 16), place(&all, more / 16 + more));
                let (from, to) = (a.min(b), a.max(b));
                if from == to {
                    return None;
                }
                let holds = |k: &usize| start(texts, *k) <= from && to <= start(texts, k + 1);
                let k = (0..5).find(holds);
                if let Some(k) = k {
                    let start = start(texts, k);
                    text.clone_from(&texts[k]);
                    text.replace_range(from - start..to - start, "");
                }
                let refusal = put(doc, (from, to), "", None);
                Some(Edit { k, text, refusal })
            }
            _ => None,
        }
    }

    /// Checks that `edit` was made, or that it was not to be.
    fn finish(&mut self, edit: Edit) {
        let Edit { k, text, refusal } = edit;
        let was = &self.texts;
        let is_fixed = k.is_some_and(|k| k % 2 == 1 && self.form.fixed[k / 2]);
        let Some(k) = k.filter(|_| !is_fixed) else {
            // A lock can be the reason for one that goes over an edge too.
            let is_known = refusal == Some(Refusal::Locked) || !is_fixed && refusal.is_some();
            assert!(is_known, "{refusal:?} {was:?} {k:?} {text:?}");
            check(&self.doc, was);
            self.did.refused += 1;
            self.did.cell_refusals += usize::from(self.is_in_cell);
            return;
        };
        assert_eq!(refusal, None, "{was:?} {k} {text:?}");
        let mut next = was.clone();
        next[k] = text;
        check(&self.doc, &next);
        self.did.filled += k % 2;
        self.did.cell_fills += usize::from(self.is_in_cell && k % 2 == 1);
        self.did.emptied += usize::from(k % 2 == 1 && next[k].is_empty());
        self.did.beside += usize::from(k % 2 == 0);
        self.undo.push(std::mem::replace(&mut self.texts, next));
        self.redo.clear();
    }

    fn undo(&mut self) {
        if let Some(back) = self.undo.pop() {
            assert!(self.doc.undo().is_some());
            self.redo.push(std::mem::replace(&mut self.texts, back));
        }
        check(&self.doc, &self.texts);
    }

    fn redo(&mut self) {
        if let Some(on) = self.redo.pop() {
            assert!(self.doc.redo().is_some());
            self.undo.push(std::mem::replace(&mut self.texts, on));
        }
        check(&self.doc, &self.texts);
    }

    /// Word types some of each value again and saves, which divides it into runs.
    fn split_in_word(&mut self, seed: usize) {
        let mut all = parts(&self.file);
        let main = all.get_mut(MAIN).unwrap();
        for (n, k) in [(0, 1), (1, 3)] {
            let value = self.texts[k].as_str();
            if value.is_empty() || self.form.split[n].is_some() {
                continue;
            }
            let own = control(&self.form.props[n], &run(value));
            let spaced = own.replace("<w:t>", r#"<w:t xml:space="preserve">"#);
            let runs = split(value, 2 + seed % 3, seed);
            let own = [own, spaced].into_iter().find(|own| main.contains(own));
            let own = own.expect("no field to divide");
            *main = main.replacen(&own, &control(&self.form.props[n], &runs), 1);
            self.form.split[n] = Some(without_text(&runs).0);
            self.form.blanks[n] = None;
        }
        let mut file = quill_formats::zip::Writer::new(0);
        for (name, data) in &all {
            file.add(name, data.as_bytes());
        }
        self.file = file.finish();
        (self.source, self.doc) = open(self.file.clone());
        check(&self.doc, &self.texts);
        self.did.divided += 1;
    }

    /// Goes on in what crash recovery has of the document, which is no file.
    fn recover(&mut self) {
        let bytes = quill_formats::native::write_owned(self.doc.snapshot_for_save(), 0);
        let (back, notes) = quill_formats::native::read_reported(&bytes).unwrap();
        assert!(notes.is_empty());
        check(&back, &self.texts);
        assert_eq!(back.main, self.doc.main);
        assert!(back.has_same_controls(&self.doc), "{:?}", self.texts);
        self.doc = back;
        self.did.recovered += 1;
    }

    /// Goes on in a file that is written whole, which is another file with the same
    /// form in it.
    fn convert(&mut self) {
        let bytes = docx::write(&self.doc, 0);
        let (source, back) = open(bytes.clone());
        check(&back, &self.texts);
        assert_eq!(back.main, self.doc.main);
        assert!(back.has_same_controls(&self.doc), "{:?}", self.texts);
        for n in 0..2 {
            let look = |doc: &Document| doc.control(doc.controls_in_text()[n]).unwrap().look.0;
            assert_eq!(look(&back), look(&self.doc));
            let lock = back
                .control(back.controls_in_text()[n])
                .unwrap()
                .lock
                .name();
            let lock = lock.map_or(String::new(), |lock| format!(r#"<w:lock w:val="{lock}"/>"#));
            self.form.props[n] = format!(
                r#"<w:rPr><w:i/><w:iCs w:val="0"/></w:rPr><w:alias w:val="Name"/><w:id w:val="{n}"/>{lock}<w:text/>"#
            );
            let is_empty = self.texts[2 * n + 1].is_empty();
            self.form.blanks[n] = is_empty.then(|| control(&self.form.props[n], ""));
        }
        self.form.was_filled = [false; 2];
        self.form.split = [None, None];
        check_file(&bytes, &bytes, &self.form, &self.texts);
        (self.file, self.source, self.doc) = (bytes, source, back);
        (self.undo, self.redo) = (Vec::new(), Vec::new());
        self.did.reopened += 1;
        self.did.converted += 1;
    }

    /// A value is saved where Word left nothing.
    fn note_filled(&mut self) {
        for (n, was_filled) in self.form.was_filled.iter_mut().enumerate() {
            let is_blank = self.form.blanks[n].is_some() && !*was_filled;
            if is_blank && !self.texts[2 * n + 1].is_empty() {
                *was_filled = true;
                self.did.blanks += 1;
            }
        }
    }

    /// Saves, and goes on in the document or in what is opened again.
    fn save(&mut self, reopens: bool) {
        let bytes = patched(&self.source, &self.doc, 0).map(|bytes| bytes.into_owned());
        let bytes = bytes.unwrap_or_else(|why| panic!("{why:?} {:?}", self.texts));
        self.note_filled();
        check_file(&bytes, &self.file, &self.form, &self.texts);
        self.did.saved += usize::from(bytes != self.source.bytes());
        for (n, k) in [(0, 1), (1, 3)] {
            let is_new = self.texts[k] != self.saved[n];
            self.did.split += usize::from(is_new && self.form.split[n].is_some());
            self.saved[n].clone_from(&self.texts[k]);
        }
        let (again, back) = open(bytes.clone());
        check(&back, &self.texts);
        assert_eq!(back.main, self.doc.main);
        if reopens {
            (self.source, self.doc) = (again, back);
            (self.undo, self.redo) = (Vec::new(), Vec::new());
            self.did.reopened += 1;
            self.did.cell_reopens += usize::from(self.is_in_cell);
        } else {
            self.source = self.source.edited(bytes, &self.doc);
        }
    }
}

/// The first two bytes say what the fields are and hold. Each two after them are an
/// edit, Undo, Redo, a save, or opening the file again.
pub fn program(data: &[u8]) -> Did {
    let [first, second, steps @ ..] = data else {
        return Did::default();
    };
    let mut run = Run::new([*first, *second]);
    let was = run.texts.clone();
    for step in steps.as_chunks::<2>().0.iter().take(24) {
        let typed = TYPED[usize::from(step[0] / 12) % 8];
        match step[0] % 12 {
            8 => run.undo(),
            9 => run.redo(),
            11 if step[1] >= 64 && step[1] < 128 => {
                run.save(true);
                run.file = run.source.bytes().to_vec();
                run.split_in_word(usize::from(step[1]));
            }
            11 if step[1] >= 128 => {
                if step[1] >= 192 {
                    run.recover();
                }
                run.convert();
            }
            op @ 10..=11 => run.save(op == 11),
            op => {
                if let Some(edit) = run.edit(op, typed, usize::from(step[1])) {
                    run.finish(edit);
                }
            }
        }
    }
    while run.doc.undo().is_some() {}
    if run.did.reopened == 0 {
        check(&run.doc, &was);
        let last = patched(&run.source, &run.doc, 0).expect("refused after Undo");
        if run.did.blanks == 0 {
            assert_eq!(parts(&last), parts(&run.file));
        } else {
            check_file(&last, &run.file, &run.form, &was);
        }
    }
    run.did
}
