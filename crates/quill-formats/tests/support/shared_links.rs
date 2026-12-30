//! Files whose links share relationships, and links in them given other
//! addresses, shared by integration tests and libFuzzer. Where each link goes
//! is known from how the file was made and edited, not from reading it.
#[allow(dead_code)]
#[path = "docx_audit.rs"]
pub mod fixture;
use quill_core::link::{self, Link};
use quill_core::{Document, Position, Selection, StoryId};
use quill_formats::docx::{self, patch::patched, source::DocxSource};
use quill_formats::zip;
use std::collections::BTreeMap;

pub const MAIN: &str = "word/document.xml";
pub const LINKS: &str = "word/_rels/document.xml.rels";
pub const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub const OLD: &str = "https://example.org/old";
/// What each link says.
pub const WORDS: &str = "Same";

pub type Parts = BTreeMap<String, String>;

pub fn parts(bytes: &[u8]) -> Parts {
    let zip = zip::Archive::open(bytes).unwrap();
    let read = |name: &str| String::from_utf8(zip.read(name).unwrap().unwrap()).unwrap();
    zip.names().map(|name| (name.into(), read(name))).collect()
}

/// A relationship to `url`, with its characters escaped already.
pub fn row(id: &str, url: &str) -> String {
    format!(
        r#"<Relationship Id="{id}" Type="{R}/hyperlink" Target="{url}" TargetMode="External"/>"#
    )
}

/// A file with a paragraph of `inside` and these relationships more.
pub fn package(inside: &str, rows: &str) -> Vec<u8> {
    let bytes = fixture::package(&format!(r#"<w:p xmlns:r="{R}">{inside}</w:p>"#));
    let mut out = zip::Writer::new(0);
    for (name, mut text) in parts(&bytes) {
        if name == LINKS {
            text = text.replace("</Relationships>", &format!("{rows}</Relationships>"));
        }
        out.add(&name, text.as_bytes());
    }
    out.finish()
}

pub fn open(bytes: Vec<u8>) -> (DocxSource, Document) {
    let mut doc = docx::read(&bytes).unwrap();
    doc.keep_in_bounds();
    let source = DocxSource::new(bytes);
    source.identify(&mut doc);
    (source, doc)
}

/// Where the text at each of `places` in the first paragraph goes.
pub fn urls(doc: &Document, places: &[usize]) -> Vec<String> {
    let para = &doc.main.paras[0];
    let url = |at: &usize| link::url(para.chp_of_char(*at).link);
    places.iter().map(url).collect()
}

/// Have `start..end` of the first paragraph go to `url`, and stay as it is
/// otherwise.
pub fn relink(doc: &mut Document, (start, end): (usize, usize), url: &str) {
    let (a, b) = (Position::new(0, start), Position::new(0, end));
    let old = link::get(doc.main.paras[0].chp_of_char(start).link);
    let old = old.map_or_else(|| Link::new(url), |old| (*old).clone());
    let url = url.to_string();
    let id = link::intern(Link { url, ..old });
    doc.begin("Relink", Selection::new(a, b));
    doc.format_chars(StoryId::Main, a, b, |look| look.link = id);
    doc.commit(Selection::caret(b));
}

/// Check that `saved` is `was` with one more relationship, called `id`, that one
/// link uses in place of its own. Both changes taken back give `was`.
pub fn assert_one_relinked(was: &[u8], saved: &[u8]) -> String {
    let (was, mut now) = (parts(was), parts(saved));
    let (old, new) = (&was[LINKS], &now[LINKS]);
    let end = old.rfind("</Relationships>").unwrap();
    let row = &new[end..end + new.len() - old.len()];
    assert_eq!(new.replacen(row, "", 1), *old, "one relationship is added");
    assert_eq!(row.matches("<Relationship ").count(), 1);
    let id = row.split('"').nth(1).unwrap().to_string();
    assert!(!old.contains(&format!(r#"Id="{id}""#)), "a new id");
    let (old, new) = (&was[MAIN], &now[MAIN]);
    let named = format!(r#""{id}""#);
    assert_eq!(new.matches(&named).count(), 1);
    let at = new.find(&named).unwrap() + 1;
    assert_eq!(old[..at], new[..at]);
    let was_id = &old[at..at + old[at..].find('"').unwrap()];
    let undone = format!("{}{was_id}{}", &new[..at], &new[at + id.len()..]);
    assert_eq!(undone, *old, "one id is another");
    now.insert(MAIN.into(), was[MAIN].clone());
    now.insert(LINKS.into(), was[LINKS].clone());
    assert_eq!(now, was, "nothing else is");
    id
}

/// The address that the relationship called `id` has in the links `rows`.
fn target<'a>(rows: &'a str, id: &str) -> Option<&'a str> {
    let row = rows
        .split("<Relationship ")
        .find(|row| row.contains(&format!(r#"Id="{id}""#)))?;
    row.split(r#"Target=""#).nth(1)?.split('"').next()
}

/// `id` with some of its letters spelled as their numbers, by the bits of `how`.
fn spelled(id: &str, how: u32) -> String {
    let letters = id.chars().enumerate();
    let letters = letters.map(|(k, c)| match how >> (2 * k) & 3 {
        1 => format!("&#{};", u32::from(c)),
        2 => format!("&#x{:x};", u32::from(c)),
        3 => format!("&#x00{:X};", u32::from(c)),
        _ => c.to_string(),
    });
    letters.collect()
}

const URLS: [&str; 10] = [
    OLD,
    "https://example.org/new?a=1&b=2",
    "https://example.org/it's#part",
    "https://b\u{fc}cher.example/%20",
    "https://example.org/other",
    "http://example.org/old",
    // Not all programs can read these.
    "https://example.org/a b",
    "https://example.org/<a>",
    "example.org",
    "",
];
const GOOD: usize = 6;

/// What the text says: where each link goes, and which letters were typed in a
/// paragraph of its own. One typed again is another, though it reads the same.
#[derive(Clone, PartialEq, Eq)]
struct State {
    urls: Vec<String>,
    typed: Vec<usize>,
}

/// How many saves had something to change.
#[derive(Default, Debug)]
pub struct Saves {
    pub all: usize,
    /// Those of a link with another address and typing apart from it.
    pub together: usize,
    /// Those after one of these, once Undo took back the link and not the typing.
    pub back: usize,
}

struct Run {
    source: DocxSource,
    doc: Document,
    is: State,
    in_file: State,
    /// What was in the file before the last save, if all that did was to give
    /// one link a relationship, also with typing, and the relationships there
    /// were.
    before_link: Option<(State, String)>,
    undo: Vec<State>,
    redo: Vec<State>,
    places: Vec<usize>,
    /// The links that can be pointed elsewhere.
    can_go: Vec<bool>,
    saves: Saves,
    /// How many letters were typed in all, and by the last save.
    letters: usize,
    letters_saved: usize,
    /// An id that a link without words names, and where that goes, if it does.
    named: String,
    goes_to: Option<String>,
}

impl Run {
    fn save(&mut self, reopen: bool) {
        let before = self.source.bytes().to_vec();
        let both = self.is.urls.iter().zip(&self.in_file.urls).enumerate();
        let differ: Vec<usize> = both.filter(|(_, (a, b))| a != b).map(|(k, _)| k).collect();
        let is_good = |url: &String| URLS[..GOOD].contains(&url.as_str());
        let has_typing = self.is.typed != self.in_file.typed;
        let goes_back = self.before_link.take();
        let goes_back = goes_back.filter(|(state, _)| state.urls == self.is.urls);
        // A letter that the file had before, and has not now, is not typing.
        let typed = &self.is.typed;
        let is_new = |n: &usize| *n > self.letters_saved || self.in_file.typed.contains(n);
        let has_only_new = typed.iter().all(is_new);
        let must = differ.is_empty()
            || goes_back.is_some()
            || matches!(differ[..], [k] if has_only_new && self.can_go[k] && is_good(&self.is.urls[k]));
        let saved = match patched(&self.source, &self.doc, 0) {
            Ok(saved) => saved.into_owned(),
            Err(why) => {
                assert!(!must, "refused: {why:?}");
                assert_eq!(self.source.bytes(), before);
                return;
            }
        };
        let (source, back) = open(saved.clone());
        assert_eq!(urls(&back, &self.places), self.is.urls);
        assert_eq!(back.main, self.doc.main);
        let (was, now) = (parts(&before), parts(&saved));
        for (name, text) in &was {
            assert!(
                name == MAIN || name == LINKS || now[name] == *text,
                "{name}"
            );
        }
        assert_eq!(was.len(), now.len());
        assert_eq!(target(&now[LINKS], &self.named), self.goes_to.as_deref());
        if let Some((state, links)) = &goes_back {
            let is_after_both = self.in_file.typed != state.typed;
            let keeps_some = self.is.typed != state.typed && now[LINKS] == *links;
            self.saves.back += usize::from(is_after_both && keeps_some);
            // Undo can go back further, to a file with less.
            let mut rows = now[LINKS].split_inclusive('>');
            assert!(rows.all(|row| links.contains(row)), "left of the save");
        }
        // One with letters that Undo and Redo brought is not done again.
        let is_known = differ.len() == 1 && has_only_new;
        if is_known && now[LINKS].len() > was[LINKS].len() {
            self.before_link = Some((self.in_file.clone(), was[LINKS].clone()));
        }
        self.saves.all += usize::from(self.is != self.in_file);
        self.saves.together += usize::from(has_typing && differ.len() == 1);
        self.letters_saved = self.letters;
        if reopen {
            (self.source, self.doc) = (source, back);
            self.undo.clear();
            self.redo.clear();
            self.before_link = None;
        } else {
            self.source = self.source.edited(saved, &self.doc);
        }
        self.in_file.clone_from(&self.is);
    }

    /// Note that the document says `is` now.
    fn edited(&mut self, is: State) {
        self.undo.push(std::mem::replace(&mut self.is, is));
        self.redo.clear();
    }

    /// Type a letter after the others in the paragraph for them.
    fn type_one(&mut self) {
        let place = Position::new(1, self.is.typed.len());
        let look = self.doc.main.paras[1].mark_chp;
        self.doc.begin("Typing", Selection::caret(place));
        self.doc.insert_text(StoryId::Main, place, "!", look);
        self.doc.commit(Selection::caret(place));
        let mut is = self.is.clone();
        self.letters += 1;
        is.typed.push(self.letters);
        self.edited(is);
    }

    fn go(&mut self, back: bool) {
        let (from, to, done) = match back {
            true => (&mut self.undo, &mut self.redo, self.doc.undo()),
            false => (&mut self.redo, &mut self.undo, self.doc.redo()),
        };
        assert_eq!(done.is_some(), !from.is_empty());
        if let Some(is) = from.pop() {
            to.push(std::mem::replace(&mut self.is, is));
        }
    }
}

/// A file with up to six links and an empty paragraph, made from a byte for how
/// many and which ids are taken or only named and then one for each link. Each
/// byte after those gives a link another address, types a letter in that
/// paragraph, saves, goes back or on, or opens the file again. Undo to the start
/// gives the file.
pub fn program(data: &[u8]) -> Saves {
    let [first, rest @ ..] = data else {
        return Saves::default();
    };
    let count = (1 + usize::from(first % 6)).min(rest.len());
    let (made_of, steps) = rest.split_at(count);
    let mut inside = String::new();
    let (mut places, mut can_go) = (Vec::new(), Vec::new());
    let words = "<w:r><w:t>Same</w:t></w:r>";
    let two = r#"<w:r><w:rPr><w:b/></w:rPr><w:t>Sa</w:t></w:r><w:r><w:t>me</w:t></w:r>"#;
    for (k, form) in made_of.iter().enumerate() {
        places.push(k * (WORDS.len() + 1));
        let id = ["shared", "shared", "shared", "alike"][usize::from(form % 4)];
        let more = [
            "",
            r#" w:tooltip="a > b" w:history="1""#,
            r#" w:tgtFrame="_blank""#,
        ][usize::from(form / 4 % 3)];
        let (inner, goes) = match form / 16 % 6 {
            0..=2 => (words, true),
            3 => (two, true),
            // A bookmark in it.
            4 => (
                r#"<w:r><w:t>Sa</w:t></w:r><w:bookmarkStart w:id="1" w:name="b"/><w:bookmarkEnd w:id="1"/><w:r><w:t>me</w:t></w:r>"#,
                false,
            ),
            _ => (r#"<w:r><w:t>Sam</w:t></w:r><w:r><w:t>e</w:t></w:r>"#, true),
        };
        can_go.push(goes);
        inside += &format!(
            r#"<w:hyperlink r:id="{id}"{more}>{inner}</w:hyperlink><w:r><w:t>/</w:t></w:r>"#
        );
    }
    let mut rows = row("shared", OLD) + &row("alike", OLD);
    for k in 0..first / 6 % 4 {
        rows += &row(&format!("rIdLink{}", k + 1), "https://example.org/taken");
    }
    let how = made_of
        .iter()
        .fold(0, |how: u32, form| how.rotate_left(5) ^ u32::from(*form));
    let named = format!("rIdLink{}", 1 + first / 24 % 5);
    let quote = ['"', '\''][usize::from(first / 24 / 5 % 2)];
    let id = spelled(&named, how);
    inside += &format!("<w:hyperlink w:anchor='x' r:id={quote}{id}{quote}/></w:p><w:p>");
    let file = package(&inside, &rows);
    let goes_to = target(&rows, &named).map(str::to_string);
    let (source, doc) = open(file.clone());
    let is = State {
        urls: urls(&doc, &places),
        typed: Vec::new(),
    };
    assert_eq!(is.urls, vec![OLD; count]);
    let in_file = is.clone();
    let mut run = Run {
        source,
        doc,
        is,
        in_file,
        before_link: None,
        undo: Vec::new(),
        redo: Vec::new(),
        places,
        can_go,
        saves: Saves::default(),
        letters: 0,
        letters_saved: 0,
        named,
        goes_to,
    };
    let mut reopened = false;
    for step in steps.iter().take(16) {
        let (op, more) = (step % 10, usize::from(step / 10));
        match op {
            0..=2 => {
                let k = more % count;
                let url = URLS[(more / count + usize::from(op)) % URLS.len()];
                if url.is_empty() || url == run.is.urls[k] {
                    continue;
                }
                let at = run.places[k];
                relink(&mut run.doc, (at, at + WORDS.len()), url);
                let mut is = run.is.clone();
                is.urls[k] = url.to_string();
                run.edited(is);
            }
            3 | 4 => run.save(false),
            5 => run.go(true),
            6 => run.go(false),
            8 | 9 => run.type_one(),
            _ => {
                run.save(true);
                reopened |= run.undo.is_empty();
            }
        }
        assert_eq!(urls(&run.doc, &run.places), run.is.urls);
        assert_eq!(run.doc.main.paras[1].text, "!".repeat(run.is.typed.len()));
    }
    while !run.undo.is_empty() {
        run.go(true);
    }
    run.save(false);
    if !reopened {
        assert_eq!(parts(run.source.bytes()), parts(&file));
    }
    run.saves
}
