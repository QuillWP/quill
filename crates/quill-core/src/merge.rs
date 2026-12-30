//! File > Mail Merge, as the original does it. The main document starts with
//! «DATA file» naming the data document; merge fields are written between
//! « and » (Option-\ and Option-Shift-\). The data document's first
//! paragraph (or a table's first row) names the fields, separated by tabs
//! or commas, and each following paragraph (or row) is a record.
//!
//! Fields: «name» for a value; «IF name="text"» … «ELSE» … «ENDIF» (also
//! <>, <, >, or «IF name» for "not empty"); «NEXT» to go on to the next
//! record in the same copy; «NEXTIF test» conditionally does the same;
//! «SKIPIF test» omits a record; «INCLUDE file» inserts another document;
//! and «SET name=text» and «ASK name=text» define reusable values.

use crate::app_text;
use crate::document::Document;
use crate::para::{Mark, Paragraph};
use crate::props::{CharProps, ParaProps};
use crate::story::{Position, Story};
use std::collections::HashMap;

pub const OPEN: char = '\u{00AB}';
pub const CLOSE: char = '\u{00BB}';

/// The data: field names and records.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Data {
    pub fields: Vec<String>,
    pub records: Vec<Vec<String>>,
}

// Empty fields still cost a String slot. Bound that overhead separately
// from document text, and reject rather than silently omit recipients.
const MAX_DATA_FIELDS_PER_RECORD: usize = 1024;
const MAX_DATA_CELLS: usize = 1_000_000;
const MAX_DATA_BYTES: usize = crate::limits::MAX_CHARACTERS * 4;

struct DataBudget {
    cells: usize,
    bytes: usize,
}

impl DataBudget {
    fn cell(&mut self, in_record: usize) -> Result<(), String> {
        if in_record >= MAX_DATA_FIELDS_PER_RECORD {
            return Err(format!(
                "Mail Merge data has more than {MAX_DATA_FIELDS_PER_RECORD} fields in one record"
            ));
        }
        if self.cells == 0 {
            return Err(format!(
                "Mail Merge data has more than {MAX_DATA_CELLS} cells"
            ));
        }
        self.cells -= 1;
        Ok(())
    }

    fn text(&mut self, bytes: usize) -> Result<(), String> {
        self.bytes = self
            .bytes
            .checked_sub(bytes)
            .ok_or_else(|| "Mail Merge data has too much text".to_string())?;
        Ok(())
    }
}

/// Split one record: by tabs if it has any, else by commas, with the original's
/// quotes around values that hold commas.
fn split_record(line: &str, budget: &mut DataBudget) -> Result<Vec<String>, String> {
    budget.text(line.len())?;
    budget.cell(0)?;
    let mut out = Vec::new();
    if line.contains('\t') {
        for field in line.split('\t') {
            if !out.is_empty() {
                budget.cell(out.len())?;
            }
            out.push(field.trim().to_string());
        }
        return Ok(out);
    }
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => {
                budget.cell(out.len() + 1)?;
                out.push(std::mem::take(&mut cur).trim().to_string());
            }
            c => cur.push(c),
        }
    }
    out.push(cur.trim().to_string());
    Ok(out)
}

impl Data {
    /// The data in a document: a table's rows, or its paragraphs.
    /// Excessive data returns an error without a partial recipient list.
    pub fn from_document(doc: &Document) -> Result<Data, String> {
        Self::from_document_with_budget(
            doc,
            DataBudget {
                cells: MAX_DATA_CELLS,
                bytes: MAX_DATA_BYTES,
            },
        )
    }

    fn from_document_with_budget(doc: &Document, mut budget: DataBudget) -> Result<Data, String> {
        let paras = &doc.main.paras;
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut i = 0;
        while i < paras.len() {
            if rows.len() >= crate::limits::MAX_PARAGRAPHS {
                return Err("Mail Merge data has too many records".into());
            }
            if paras[i].pap.in_table
                && let Some(row) = crate::table::row_at(paras, i)
            {
                let mut cells = Vec::new();
                for &(a, b) in &row.cells {
                    budget.cell(cells.len())?;
                    let mut text = String::new();
                    for (j, p) in paras[a..=b].iter().enumerate() {
                        budget.text(p.text.len() + usize::from(j != 0))?;
                        if j != 0 {
                            text.push('\n');
                        }
                        text.push_str(&p.text);
                    }
                    cells.push(text.trim().to_string());
                }
                rows.push(cells);
                i = row.end + 1;
                continue;
            }
            let t = paras[i].text.as_str();
            if !t.trim().is_empty() || t.contains('\t') {
                rows.push(split_record(t, &mut budget)?);
            }
            i += 1;
        }
        let mut rows = rows.into_iter();
        let fields = rows.next().unwrap_or_default();
        Ok(Data {
            fields,
            records: rows.collect(),
        })
    }

    fn value(&self, record: usize, name: &str) -> Option<String> {
        let k = self
            .fields
            .iter()
            .position(|f| f.eq_ignore_ascii_case(name))?;
        Some(
            self.records
                .get(record)?
                .get(k)
                .cloned()
                .unwrap_or_default(),
        )
    }
}

/// The data document a main document names in its «DATA file», and where
/// that instruction is.
pub fn data_instruction(doc: &Document) -> Option<(String, Position, Position)> {
    for (i, p) in doc.main.paras.iter().enumerate().take(3) {
        if let Some(s) = p.text.find(OPEN) {
            let inner = &p.text[s + OPEN.len_utf8()..];
            let e = inner.find(CLOSE)?;
            let body = inner[..e].trim();
            let name = body
                .strip_prefix("DATA")
                .or_else(|| body.strip_prefix("data"))?;
            let end = s + OPEN.len_utf8() + e + CLOSE.len_utf8();
            return Some((
                name.trim().trim_matches('"').to_string(),
                Position::new(i, s),
                Position::new(i, end),
            ));
        }
    }
    None
}

/// A problem found while merging (Only Check for Errors lists them).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeError {
    pub message: String,
}

/// One ASK response, identified by the data record and variable name.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AskKey {
    pub record: usize,
    pub name: String,
}

/// Input needed before an interactive merge can continue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskRequest {
    pub key: AskKey,
    pub prompt: String,
    pub default: String,
}

/// Something in the main document: a character with its format, a
/// paragraph's end, or a field.
enum Item {
    Text(char, CharProps),
    End(Box<Paragraph>),
    Field(String, CharProps),
}

const MAX_INCLUDE_DEPTH: usize = 8;
/// What the main document and everything it includes may come to, in
/// characters, fields and paragraph ends: about 1,300 pages. Each item
/// carries its formatting, so this is kept well under Quill's document
/// limit to bound the memory INCLUDE fan-out can take.
const MAX_ITEMS: usize = 4_000_000;
/// How many items a whole merge may go through, records times items. It
/// bounds the time a merge takes when records are skipped and so make no
/// output to count.
const MAX_STEPS: usize = 4 * MAX_ITEMS;

const TOO_LARGE: &str = app_text!("The merged document would be larger than ", " can hold");

fn too_large(what: &str) -> MergeError {
    MergeError {
        message: format!("{TOO_LARGE} ({what})"),
    }
}

/// The main document as items, without its «DATA» instruction.
fn items(doc: &Document) -> Vec<Item> {
    let skip = data_instruction(doc).map(|(_, s, e)| (s, e));
    let mut out = Vec::new();
    for (i, p) in doc.main.paras.iter().enumerate() {
        let mut field: Option<(String, CharProps)> = None;
        for (off, c) in p.text.char_indices() {
            let here = Position::new(i, off);
            if skip.is_some_and(|(s, e)| here >= s && here < e) {
                continue;
            }
            let chp = p.chp_of_char(off);
            match (c, &mut field) {
                (OPEN, None) => field = Some((String::new(), chp)),
                (CLOSE, Some(_)) => {
                    let (f, chp) = field.take().unwrap();
                    out.push(Item::Field(f.trim().to_string(), chp));
                }
                (c, Some((f, _))) => f.push(c),
                (c, None) => out.push(Item::Text(c, chp)),
            }
        }
        // The «DATA» paragraph itself goes if nothing else is in it.
        let only_data = skip.is_some_and(|(s, e)| {
            s.para == i
                && e.para == i
                && p.text[..s.offset].trim().is_empty()
                && p.text[e.offset..].trim().is_empty()
        });
        if !only_data {
            out.push(Item::End(Box::new(p.clone())));
        }
    }
    out
}

/// Expand INCLUDE instructions before processing records. Included documents
/// retain their paragraphs and formatting, and may themselves contain merge
/// fields. The depth bound prevents a pair of documents from including one
/// another forever.
///
/// The items come back in `target`'s numbers for fonts, styles, pictures and
/// the like, with what an included document brings added to it.
fn expand_includes(
    target: &mut Document,
    source: Vec<Item>,
    include: &mut dyn FnMut(&str) -> Result<Document, String>,
    depth: usize,
    room: &mut usize,
    errors: &mut Vec<MergeError>,
) -> Vec<Item> {
    let mut out = Vec::new();
    // What is left of MAX_ITEMS is shared by every level of INCLUDE.
    *room = room.saturating_sub(source.len());
    for item in source {
        let Item::Field(field, _) = &item else {
            out.push(item);
            continue;
        };
        let Some((word, rest)) = field.split_once(char::is_whitespace) else {
            out.push(item);
            continue;
        };
        if !word.eq_ignore_ascii_case("INCLUDE") {
            out.push(item);
            continue;
        }
        let name = rest.trim().trim_matches('"');
        if name.is_empty() {
            errors.push(MergeError {
                message: "INCLUDE has no document name".into(),
            });
        } else if depth >= MAX_INCLUDE_DEPTH {
            errors.push(MergeError {
                message: format!("Too many nested INCLUDE instructions at “{name}”"),
            });
        } else {
            match include(name) {
                Ok(mut doc) => {
                    if items(&doc).len() > *room {
                        errors.push(too_large(&format!("INCLUDE \u{201C}{name}\u{201D}")));
                        continue;
                    }
                    doc.main.paras = target.adopt_document(&doc);
                    let more = items(&doc);
                    out.extend(expand_includes(
                        target,
                        more,
                        include,
                        depth + 1,
                        room,
                        errors,
                    ));
                }
                Err(message) => errors.push(MergeError { message }),
            }
        }
    }
    out
}

/// Evaluate an IF's test against record values and SET values.
fn test(cond: &str, value: &dyn Fn(&str) -> Option<String>) -> bool {
    for op in ["<>", "=", "<", ">"] {
        if let Some((name, want)) = cond.split_once(op) {
            let have = value(name.trim()).unwrap_or_default();
            let want = want.trim().trim_matches('"');
            let num = |s: &str| s.trim().parse::<f64>().ok();
            return match (op, num(&have), num(want)) {
                ("=", _, _) => have.eq_ignore_ascii_case(want),
                ("<>", _, _) => !have.eq_ignore_ascii_case(want),
                ("<", Some(a), Some(b)) => a < b,
                (">", Some(a), Some(b)) => a > b,
                ("<", _, _) => have.to_lowercase() < want.to_lowercase(),
                _ => have.to_lowercase() > want.to_lowercase(),
            };
        }
    }
    !value(cond.trim()).unwrap_or_default().is_empty()
}

/// Merge `main` with `data` for records `from..to` (all if None): one
/// copy of the main document per record, each in a section of its own.
/// Returns the merged document and any problems found.
pub fn merge(
    main: &Document,
    data: &Data,
    range: Option<(usize, usize)>,
) -> (Document, Vec<MergeError>) {
    merge_with_includes(main, data, range, &mut |name| {
        Err(format!(
            "The included document “{name}” could not be opened"
        ))
    })
}

/// Merge while resolving each INCLUDE instruction to a document. The caller
/// owns path resolution and file decoding so the document model remains
/// independent of storage formats.
pub fn merge_with_includes(
    main: &Document,
    data: &Data,
    range: Option<(usize, usize)>,
    include: &mut dyn FnMut(&str) -> Result<Document, String>,
) -> (Document, Vec<MergeError>) {
    merge_using(main, data, range, include, None).unwrap()
}

/// Merge with per-record responses for ASK instructions. If an active ASK
/// has no response yet, return it without producing a partial document. Add
/// the response to `answers` and call again; this keeps the UI asynchronous
/// while the merge evaluator itself remains deterministic.
pub fn merge_interactive(
    main: &Document,
    data: &Data,
    range: Option<(usize, usize)>,
    include: &mut dyn FnMut(&str) -> Result<Document, String>,
    answers: &HashMap<AskKey, String>,
) -> Result<(Document, Vec<MergeError>), AskRequest> {
    merge_using(main, data, range, include, Some(answers))
}

fn merge_using(
    main: &Document,
    data: &Data,
    range: Option<(usize, usize)>,
    include: &mut dyn FnMut(&str) -> Result<Document, String>,
    answers: Option<&HashMap<AskKey, String>>,
) -> Result<(Document, Vec<MergeError>), AskRequest> {
    let mut errors = Vec::new();
    let mut room = MAX_ITEMS;
    let mut doc = main.clone();
    // Each record would have the same fields of a form again.
    doc.forget_controls();
    let source = items(&doc);
    let items = if source.len() > room {
        errors.push(too_large("the main document"));
        Vec::new()
    } else {
        expand_includes(&mut doc, source, include, 0, &mut room, &mut errors)
    };
    let (first, last) = range.unwrap_or((0, data.records.len().saturating_sub(1)));
    let mut m = Merger {
        data,
        answers,
        // The output so far, counted as it grows, so a merge stops at
        // Quill's limits instead of after building something too big to
        // hold.
        size: crate::limits::Size::default(),
        steps: 0,
        stopped: errors.iter().any(|e| e.message.starts_with(TOO_LARGE)),
        errors,
        last: last.min(data.records.len().saturating_sub(1)),
        out: Vec::new(),
        sets: HashMap::new(),
        known: data.fields.clone(),
        record: first,
    };
    'records: while !m.stopped && m.record <= m.last && !data.records.is_empty() {
        let out_start = m.out.len();
        let mut rec = RecordState::default();
        for it in &items {
            match m.item(it, &mut rec)? {
                Flow::Go => {}
                Flow::SkipRecord => break,
                Flow::Stop => break 'records,
            }
        }
        if !rec.stack.is_empty() {
            m.errors.push(MergeError {
                message: "IF without ENDIF".into(),
            });
        }
        if let Some(p) = rec.para.take() {
            m.size.paragraphs += 1;
            m.size.runs += p.run_bounds().count();
            m.out.push(p);
        }
        if rec.skip {
            m.out.truncate(out_start);
            m.record += 1;
            continue;
        }
        // Each copy ends its own section, starting the next on a new page.
        if m.record < m.last
            && let Some(p) = m.out.last_mut()
        {
            p.mark = Mark::SectionBreak;
            p.section = Some(Box::new(crate::document::SectionProps {
                start: crate::document::SectionStart::NewPage,
                ..main.section.clone()
            }));
        }
        m.record += 1;
    }
    let Merger {
        mut errors,
        mut out,
        stopped,
        ..
    } = m;
    errors.dedup();
    // A merge stopped at the limits has errors and no partial result.
    if stopped {
        out.clear();
    }
    if out.is_empty() {
        out.push(main.main.paras[0].clone());
    }
    doc.main = Story { paras: out };
    // The notes and comments of included documents go into their stories.
    if !doc.note_bank.is_empty() {
        for kind in crate::notes::NoteKind::ALL {
            doc.reconcile(kind);
        }
    }
    doc.section.start = crate::document::SectionStart::NewPage;
    doc.forget_history();
    doc.touch();
    Ok((doc, errors))
}

/// A merge in progress: the data and answers it works from, what it has
/// written, and where it is.
struct Merger<'a> {
    data: &'a Data,
    answers: Option<&'a HashMap<AskKey, String>>,
    errors: Vec<MergeError>,
    /// The output so far, counted as it grows.
    size: crate::limits::Size,
    steps: usize,
    /// Set when a limit was passed: the merge has no result.
    stopped: bool,
    /// The record being merged, and the last one to merge.
    record: usize,
    last: usize,
    out: Vec<Paragraph>,
    /// Values given by SET and ASK, by lower-case name.
    sets: HashMap<String, String>,
    /// Every field name the merge knows: the data's, and those SET or ASK.
    known: Vec<String>,
}

/// One copy of the document being built for a record.
#[derive(Default)]
struct RecordState {
    /// The paragraph being filled.
    para: Option<Paragraph>,
    /// Branches: whether each open IF is taking its text.
    stack: Vec<bool>,
    /// A SKIPIF held: the copy is dropped.
    skip: bool,
}

/// What a step of the merge asks of the loop around it.
enum Flow {
    Go,
    /// Stop reading this copy; it is left out.
    SkipRecord,
    /// A limit was passed: stop the whole merge.
    Stop,
}

impl Merger<'_> {
    fn blank(pap: &ParaProps, chp: CharProps) -> Paragraph {
        Paragraph::new(pap.clone(), chp)
    }

    /// The value of field `name` for the current record: one set in the
    /// document, or the data's.
    fn value(&self, name: &str) -> Option<String> {
        self.sets
            .get(&name.to_lowercase())
            .cloned()
            .or_else(|| self.data.value(self.record, name))
    }

    /// One item of the document, for the current record.
    fn item(&mut self, it: &Item, rec: &mut RecordState) -> Result<Flow, AskRequest> {
        self.steps += 1;
        if self.steps > MAX_STEPS {
            self.errors.push(too_large("too many records for its size"));
            self.stopped = true;
            return Ok(Flow::Stop);
        }
        if let Some(why) = self.size.too_large() {
            self.errors.push(too_large(&why));
            self.stopped = true;
            return Ok(Flow::Stop);
        }
        let active = rec.stack.iter().all(|&b| b);
        match it {
            Item::Text(c, chp) if active => {
                let p = rec
                    .para
                    .get_or_insert_with(|| Self::blank(&ParaProps::default(), *chp));
                let at = p.len();
                p.insert(at, &c.to_string(), *chp);
                self.size.characters += 1;
            }
            Item::End(src) if active => {
                let mut p = rec
                    .para
                    .take()
                    .unwrap_or_else(|| Self::blank(&src.pap, src.mark_chp));
                p.pap = src.pap.clone();
                p.mark = if src.mark == Mark::SectionBreak {
                    Mark::Paragraph
                } else {
                    src.mark
                };
                p.mark_chp = src.mark_chp;
                p.row = src.row.clone();
                self.size.paragraphs += 1;
                self.size.runs += p.run_bounds().count();
                self.out.push(p);
            }
            Item::Field(f, chp) => return self.field(f, chp, active, rec),
            _ => {}
        }
        Ok(Flow::Go)
    }

    /// A merge field or instruction.
    fn field(
        &mut self,
        f: &str,
        chp: &CharProps,
        active: bool,
        rec: &mut RecordState,
    ) -> Result<Flow, AskRequest> {
        // The instruction word and the rest, split before
        // upper-casing: a letter can change its length in
        // upper case, so the length of the word's upper-case
        // form is not a place in the original text.
        let text = f.trim_start();
        let (first, rest) = match text.split_once(char::is_whitespace) {
            Some((first, rest)) => (first, rest.trim()),
            None => (text, ""),
        };
        let upper = first.to_uppercase();
        match upper.as_str() {
            // Each IF's own test; text is taken while all hold.
            "IF" => {
                let taken = test(rest, &|name| self.value(name));
                rec.stack.push(taken);
            }
            "ELSE" => {
                if let Some(top) = rec.stack.last_mut() {
                    *top = !*top;
                } else {
                    self.errors.push(MergeError {
                        message: "ELSE without IF".into(),
                    });
                }
            }
            "ENDIF" => {
                if rec.stack.pop().is_none() {
                    self.errors.push(MergeError {
                        message: "ENDIF without IF".into(),
                    });
                }
            }
            "NEXT" if active => {
                if self.record < self.last {
                    self.record += 1;
                }
            }
            "NEXTIF" if active => {
                if test(rest, &|name| self.value(name)) && self.record < self.last {
                    self.record += 1;
                }
            }
            "SKIPIF" if active => {
                if test(rest, &|name| self.value(name)) {
                    rec.skip = true;
                    return Ok(Flow::SkipRecord);
                }
            }
            "SET" if active => {
                if let Some((name, v)) = rest.split_once('=') {
                    let name = name.trim().to_lowercase();
                    self.known.push(name.clone());
                    self.sets
                        .insert(name, v.trim().trim_matches('"').to_string());
                }
            }
            "ASK" if active => self.ask(rest)?,
            _ if active => return Ok(self.field_value(f, chp, rec)),
            _ => {}
        }
        Ok(Flow::Go)
    }

    /// `ASK name = "? prompt"`: the answer given for this record, or a
    /// request for one.
    fn ask(&mut self, rest: &str) -> Result<(), AskRequest> {
        let Some((name, prompt)) = rest.split_once('=') else {
            return Ok(());
        };
        let name = name.trim().to_lowercase();
        self.known.push(name.clone());
        let raw = prompt.trim().trim_matches('"');
        let prompt = raw.strip_prefix('?').unwrap_or(raw).trim();
        let answer = if let Some(answers) = self.answers {
            let key = AskKey {
                record: self.record,
                name: name.clone(),
            };
            match answers.get(&key) {
                Some(answer) => answer.clone(),
                None => {
                    let default = answers
                        .iter()
                        .filter(|(other, _)| other.name == name && other.record < self.record)
                        .max_by_key(|(other, _)| other.record)
                        .map_or_else(String::new, |(_, answer)| answer.clone());
                    return Err(AskRequest {
                        key,
                        prompt: if prompt.is_empty() {
                            format!("Enter text for “{name}”:")
                        } else {
                            prompt.to_string()
                        },
                        default,
                    });
                }
            }
        } else {
            raw.to_string()
        };
        self.sets.insert(name, answer);
        Ok(())
    }

    /// The value of a data field, put in the paragraph being filled.
    fn field_value(&mut self, f: &str, chp: &CharProps, rec: &mut RecordState) -> Flow {
        let v = self.value(f);
        if v.is_none() && !self.known.iter().any(|k| k.eq_ignore_ascii_case(f)) {
            self.errors.push(MergeError {
                message: format!("\u{201C}{f}\u{201D} is not a field in the data document"),
            });
        }
        let v = v.unwrap_or_default();
        self.size.characters += v.chars().count();
        if let Some(why) = self.size.too_large() {
            self.errors.push(too_large(&why));
            self.stopped = true;
            return Flow::Stop;
        }
        let p = rec
            .para
            .get_or_insert_with(|| Self::blank(&ParaProps::default(), *chp));
        let at = p.len();
        p.insert(at, &v, *chp);
        Flow::Go
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(text: &str) -> Document {
        crate::text::from_plain_text(text)
    }

    #[test]
    fn data_from_tabs_commas_and_quotes() {
        let d = Data::from_document(&doc("Name\tCity\nAda\tLondon\n\"Smith, J\",x")).unwrap();
        assert_eq!(d.fields, ["Name", "City"]);
        assert_eq!(d.records[0], ["Ada", "London"]);
        assert_eq!(d.records[1], ["Smith, J", "x"]);
    }

    #[test]
    fn data_limits_fields_in_headers_and_later_records() {
        for delimiter in [",", "\t"] {
            let accepted = format!("a{}", delimiter.repeat(MAX_DATA_FIELDS_PER_RECORD - 1));
            assert_eq!(
                Data::from_document(&doc(&accepted)).unwrap().fields.len(),
                MAX_DATA_FIELDS_PER_RECORD
            );
            let excessive = format!("{accepted}{delimiter}");
            assert!(
                Data::from_document(&doc(&excessive))
                    .unwrap_err()
                    .contains("fields in one record")
            );
            assert!(Data::from_document(&doc(&format!("Name\n{excessive}"))).is_err());
        }
        assert!(Data::from_document(&doc(&",".repeat(8192))).is_err());
        let empty_columns = Data::from_document(&doc("Name\tCity\t\nAda\tLondon\t\n\t\t")).unwrap();
        assert_eq!(empty_columns.fields, ["Name", "City", ""]);
        assert_eq!(
            empty_columns.records,
            [vec!["Ada", "London", ""], vec!["", "", ""]]
        );
        let quoted = format!("\"{}\",\"A\"\"B\"", ",".repeat(8192));
        let data = Data::from_document(&doc(&quoted)).unwrap();
        assert_eq!(data.fields, [",".repeat(8192), "A\"B".into()]);
    }

    #[test]
    fn data_budgets_are_cumulative_for_text_and_tables() {
        let text = doc("Name,City\nAda,London");
        let read = |doc: &Document, cells, bytes| {
            Data::from_document_with_budget(doc, DataBudget { cells, bytes })
        };
        assert!(read(&text, 4, 19).is_ok());
        assert!(read(&text, 3, 19).unwrap_err().contains("cells"));
        assert!(read(&text, 4, 18).unwrap_err().contains("text"));

        let mut table = doc("");
        table.insert_table(crate::StoryId::Main, Position::new(0, 0), 2, 2, 1440);
        let mut cell_number = 0;
        for p in &mut table.main.paras {
            if p.mark == Mark::CellEnd {
                p.text = format!("c{cell_number}");
                cell_number += 1;
            }
        }
        assert_eq!(cell_number, 4);
        let data = read(&table, 4, 8).unwrap();
        assert_eq!(data.fields, ["c0", "c1"]);
        assert_eq!(data.records, [vec!["c2", "c3"]]);
        assert!(read(&table, 3, 8).unwrap_err().contains("cells"));
        assert!(read(&table, 4, 7).unwrap_err().contains("text"));
        assert!(Data::from_document(&doc("")).unwrap().fields.is_empty());
    }

    #[test]
    fn a_field_name_that_changes_length_in_capitals_does_not_panic() {
        // The dotless i is two bytes, and one in capitals, so three of them
        // used to cut a letter in half. The first line is a field named so.
        let main = doc("«DATA people»\n«\u{131}\u{131}\u{131}» «\u{149}\u{149} x»");
        let data = Data::from_document(&doc("Name\nAda")).unwrap();
        let (_, errors) = merge(&main, &data, None);
        // They are not fields in the data, and the merge says so.
        assert_eq!(errors.len(), 2, "{errors:?}");
    }

    #[test]
    fn merges_fields_ifs_and_records() {
        let main = doc(
            "«DATA people»\nDear «Name»,\n«IF City=\"London\"»See you soon.«ELSE»Write soon.«ENDIF»",
        );
        assert_eq!(data_instruction(&main).unwrap().0, "people");
        let data = Data::from_document(&doc("Name,City\nAda,London\nBob,Paris")).unwrap();
        let (out, errors) = merge(&main, &data, None);
        assert!(errors.is_empty(), "{errors:?}");
        let texts: Vec<&str> = out.main.paras.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(
            texts,
            ["Dear Ada,", "See you soon.", "Dear Bob,", "Write soon."]
        );
        assert_eq!(out.main.paras[1].mark, Mark::SectionBreak);
        let (_, errors) = merge(&doc("«DATA x»\n«Nmae»"), &data, Some((0, 0)));
        assert_eq!(errors.len(), 1);
    }

    #[test]
    fn nextif_advances_and_skipif_omits_matching_records() {
        let data = Data::from_document(&doc("Name,City\nAda,London\nBob,Paris\nCy,Rome")).unwrap();
        let (out, errors) = merge(
            &doc("«DATA people»\n«SKIPIF City=\"Paris\"»«Name»"),
            &data,
            None,
        );
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(
            out.main
                .paras
                .iter()
                .map(|p| p.text.as_str())
                .collect::<Vec<_>>(),
            ["Ada", "Cy"]
        );

        let (out, errors) = merge(
            &doc("«DATA people»\n«Name» «NEXTIF City=\"London\"»«Name»"),
            &data,
            Some((0, 1)),
        );
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(out.main.paras[0].text, "Ada Bob");
        assert_eq!(out.main.paras.len(), 1);
    }

    #[test]
    fn include_fan_out_stops_at_the_limit_with_no_result() {
        // Each document includes itself ten times: 10^8 copies unbounded.
        let text = format!(
            "{}{}",
            "x".repeat(50_000),
            "\u{00AB}INCLUDE self\u{00BB}".repeat(10)
        );
        let main = doc(&text);
        let data = Data::from_document(&doc("Name\nA")).unwrap();
        let (out, errors) = merge_with_includes(&main, &data, None, &mut |_| Ok(doc(&text)));
        assert!(
            errors.iter().any(|e| e.message.contains(super::TOO_LARGE)),
            "{errors:?}"
        );
        // Nothing merged comes back: only the main document's first paragraph.
        assert_eq!(out.main.paras, main.main.paras[..1]);
    }

    #[test]
    fn many_records_stop_at_the_document_limit() {
        let main = doc(&format!("{}\u{00AB}Name\u{00BB}", "y".repeat(2_000)));
        let mut records = String::from("Name");
        for _ in 0..20_000 {
            records.push_str("\nA");
        }
        let data = Data::from_document(&doc(&records)).unwrap();
        let (out, errors) = merge(&main, &data, None);
        assert!(
            errors.iter().any(|e| e.message.contains(super::TOO_LARGE)),
            "{errors:?}"
        );
        assert_eq!(out.main.paras.len(), 1);
        // Under the limit, the same merge succeeds.
        let (out, errors) = merge(&main, &data, Some((0, 99)));
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(out.main.paras.len(), 100);
    }

    #[test]
    fn include_inserts_and_merges_another_document() {
        let main = doc("«DATA people»\nBefore\n«INCLUDE \"part.qwp\"»After");
        let data = Data::from_document(&doc("Name\nAda")).unwrap();
        let mut names = Vec::new();
        let (out, errors) = merge_with_includes(&main, &data, None, &mut |name| {
            names.push(name.to_string());
            Ok(doc("Included «Name»"))
        });
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(names, ["part.qwp"]);
        assert_eq!(
            out.main
                .paras
                .iter()
                .map(|p| p.text.as_str())
                .collect::<Vec<_>>(),
            ["Before", "Included Ada", "After"]
        );
    }

    #[test]
    fn an_included_document_keeps_its_own_pictures_fonts_styles_and_notes() {
        use crate::para::chars;
        use crate::{Object, Picture, Position, StoryId};
        // The two number the same things differently.
        let build = |name: &str, width: u8, text: &str| {
            let mut d = doc(text);
            let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0".to_vec();
            png.extend_from_slice(&[width, 0, 0, 0, 1, 8, 2, 0, 0, 0]);
            let mut chp = d.main.paras[0].chp_of_char(0);
            chp.font = d.font_id(&format!("{name} Font"));
            let style = d.add_style(name, 0, None, ParaProps::default(), chp);
            let len = d.main.paras[0].len();
            d.main.paras[0].format_range(0, len, &mut |c| *c = chp);
            d.main.paras[0].pap.style = style;
            let object = d.add_object(Object::Picture(Picture::from_bytes(png).unwrap()));
            let picture = CharProps { object, ..chp };
            d.insert_text(
                StoryId::Main,
                Position::new(0, 0),
                &chars::OBJECT.to_string(),
                picture,
            );
            let end = Position::new(0, d.main.paras[0].len());
            let note = d.insert_note(end, chp, None);
            let at = d.note_text_start(note).unwrap();
            d.insert_text(StoryId::Notes, at, &format!("{name} note"), chp);
            d
        };
        let main = build("Main", 2, "Before\n«INCLUDE part»");
        let part = build("Part", 3, "Included «Name»");
        let data = Data::from_document(&doc("Name\nAda\nBob")).unwrap();
        let (mut out, errors) = merge_with_includes(&main, &data, None, &mut |_| Ok(part.clone()));
        assert!(errors.is_empty(), "{errors:?}");
        let notes = out.note_ranges();
        let shows = |d: &Document, p: &Paragraph| {
            let c = p.chp_of_char(0);
            let mark = p.chp_of_char(p.text.find(chars::FOOTNOTE).unwrap());
            let note = &d.notes.paras[notes[&mark.object].clone()][0].text;
            (
                d.picture(c.object).unwrap().pixels.0,
                d.font_name(p.chp_of_char(chars::OBJECT.len_utf8()).font)
                    .to_string(),
                d.styles.get(p.pap.style).name.clone(),
                note.trim_start_matches(|c: char| !c.is_alphabetic())
                    .to_string(),
            )
        };
        let want = |name: &str, width| {
            (
                width,
                format!("{name} Font"),
                name.to_string(),
                format!("{name} note"),
            )
        };
        let paras = &out.main.paras;
        assert_eq!(paras.len(), 6);
        for (k, name) in ["Ada", "Bob"].iter().enumerate() {
            assert_eq!(shows(&out, &paras[3 * k]), want("Main", 2));
            let included = &paras[3 * k + 1];
            assert!(included.text.contains(&format!("Included {name}")));
            assert_eq!(shows(&out, included), want("Part", 3));
        }
        out.main.paras.truncate(1);
        assert_eq!(out.objects.len(), 2, "each picture is kept once");
    }

    #[test]
    fn an_included_comment_stays_on_its_text() {
        use crate::{Position, StoryId};
        let commented = |text: &str, say: &str| {
            let mut d = doc(text);
            let chp = d.main.paras[0].chp_of_char(0);
            let id = d.insert_annotation(Position::new(0, 4), chp, Default::default());
            d.set_comment_range(Position::new(0, 0), Position::new(0, 4), id);
            let at = d.annotation_text_start(id).unwrap();
            d.insert_text(StoryId::Annotations, at, say, chp);
            d
        };
        let main = commented("Main\n«INCLUDE part»", "of main");
        let part = commented("Part", "of part");
        let data = Data::from_document(&doc("Name\nAda")).unwrap();
        let (out, _) = merge_with_includes(&main, &data, None, &mut |_| Ok(part.clone()));
        for (para, say) in [(0, "of main"), (1, "of part")] {
            let id = out.main.paras[para].chp_of_char(0).comment;
            assert_eq!(out.annotation_text(id), say);
        }
    }

    #[test]
    fn ask_requests_and_reuses_a_response_for_each_record() {
        let main = doc("«DATA people»\n«ASK greeting=?Greeting for this person?»«greeting» «Name»");
        let data = Data::from_document(&doc("Name\nAda\nBob")).unwrap();
        let mut answers = HashMap::new();
        let mut no_includes = |name: &str| Err(format!("unexpected include {name}"));

        let first = merge_interactive(&main, &data, None, &mut no_includes, &answers).unwrap_err();
        assert_eq!(first.key.record, 0);
        assert_eq!(first.key.name, "greeting");
        assert_eq!(first.prompt, "Greeting for this person?");
        assert!(first.default.is_empty());
        answers.insert(first.key, "Hello".into());

        let second = merge_interactive(&main, &data, None, &mut no_includes, &answers).unwrap_err();
        assert_eq!(second.key.record, 1);
        assert_eq!(second.default, "Hello");
        answers.insert(second.key, "Welcome".into());

        let (out, errors) =
            merge_interactive(&main, &data, None, &mut no_includes, &answers).unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(out.main.paras[0].text, "Hello Ada");
        assert_eq!(out.main.paras[1].text, "Welcome Bob");
    }
}
