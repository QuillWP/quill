//! Structured inputs shared by integration tests and libFuzzer.
#[allow(dead_code)]
#[path = "docx_audit.rs"]
mod fixture;
use quill_core::{Document, Position, StoryId};
use quill_formats::{
    docx::{self, patch::patched, source::DocxSource},
    zip,
};
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const MAIN: &str = "word/document.xml";
const LEAD: &str = r#"<w:bookmarkStart w:id="90" w:name="lead"/><w:r><w:t>Before</w:t></w:r><w:bookmarkEnd w:id="90"/></w:p><w:p>"#;

/// `led` puts a paragraph with a bookmark before the text of each note.
pub fn package(mixed: bool, id: u32, reverse: bool, led: bool) -> Vec<u8> {
    let lead = if led { LEAD } else { "" };
    let kinds = if mixed {
        &["footnote", "endnote"][..]
    } else {
        &["footnote"][..]
    };
    let mut body = fixture::PLAIN.to_owned();
    let mut rel = String::new();
    let mut types = String::new();
    let mut extra = vec![];
    for &k in kinds {
        let name = format!("{k}s.xml");
        rel += &format!(r#"<Relationship Id="rId{k}" Type="{R}/{k}s" Target="{name}"/>"#);
        types += &format!(
            r#"<Override PartName="/word/{name}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{k}s+xml"/>"#
        );
        let mut part = format!(
            r#"<w:{k}s xmlns:w="{W}"><w:{k} w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:{k}><w:{k} w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:{k}>"#
        );
        let mut ids = [id, id + 7];
        for n in ids {
            body += &format!(
                r#"<w:p><w:r><w:t>ref</w:t></w:r><w:r><w:{k}Reference w:id="{n}"/></w:r></w:p>"#
            );
        }
        if reverse {
            ids.reverse();
        }
        for n in ids {
            part += &format!(
                r#"<w:{k} w:id="{n}"><w:p><w:r><w:{k}Ref/></w:r>{lead}<w:r><w:t>Same</w:t></w:r></w:p></w:{k}>"#
            );
        }
        part += &format!("</w:{k}s>");
        extra.push((format!("word/{name}"), part));
    }
    let raw = fixture::package(&body);
    let z = zip::Archive::open(&raw).unwrap();
    let mut out = zip::Writer::new(0);
    for n in z.names() {
        let mut bytes = z.read(n).unwrap().unwrap();
        for (key, end, add) in [
            ("[Content_Types].xml", "</Types>", &types),
            ("word/_rels/document.xml.rels", "</Relationships>", &rel),
        ] {
            if n == key {
                let mut xml = String::from_utf8(bytes).unwrap();
                xml.insert_str(xml.rfind(end).unwrap(), add);
                bytes = xml.into_bytes();
            }
        }
        out.add(n, &bytes);
    }
    for (n, p) in extra {
        out.add(&n, p.as_bytes());
    }
    out.finish()
}

/// A state that Undo and Redo go to: the document, and the text of the body
/// and of each note.
#[derive(Clone)]
struct State {
    doc: Document,
    body: String,
    notes: Vec<String>,
}

fn escaped(text: &str) -> String {
    let text = text.replace('&', "&amp;").replace('<', "&lt;");
    text.replace('>', "&gt;").replace('"', "&quot;")
}

/// Edits, saves, Undo, Redo and opening again, three bytes for each, after two
/// for the file. Every save must be written and change just the text that did.
pub fn program(data: &[u8]) {
    let [flags, base, steps @ ..] = data else {
        return;
    };
    let id = 1 + u32::from(*base);
    // Each note's element is found by its kind and number, as Word does.
    let mut owners = Vec::new();
    let kinds = if flags & 1 != 0 { 2 } else { 1 };
    for kind in ["footnote", "endnote"].into_iter().take(kinds) {
        owners.extend([(kind, id), (kind, id + 7)]);
    }
    let first = package(kinds == 2, id, flags & 2 != 0, false);
    let mut source = DocxSource::new(first.clone());
    let mut doc = docx::read(&first).unwrap();
    doc.keep_in_bounds();
    source.identify(&mut doc);
    let mut now = State {
        doc,
        body: "First".into(),
        notes: vec!["Same".into(); owners.len()],
    };
    let expected = |state: &State| -> Vec<(String, Vec<u8>)> {
        let old = zip::Archive::open(&first).unwrap();
        let part = |name: &str| {
            let mut xml = old.read(name).unwrap().unwrap();
            if name == MAIN {
                let is = String::from_utf8(xml).unwrap();
                xml = is.replacen("First", &escaped(&state.body), 1).into_bytes();
            }
            for ((kind, id), text) in owners.iter().zip(&state.notes) {
                if name == format!("word/{kind}s.xml") {
                    let is = String::from_utf8(xml).unwrap();
                    let note = is.find(&format!(r#"<w:{kind} w:id="{id}">"#)).unwrap();
                    let at = note + is[note..].find("Same").unwrap();
                    let rest = &is[at + "Same".len()..];
                    xml = format!("{}{}{rest}", &is[..at], escaped(text)).into_bytes();
                }
            }
            (name.to_string(), xml)
        };
        old.names().map(part).collect()
    };
    let (mut undo, mut redo): (Vec<State>, Vec<State>) = Default::default();
    for step in steps.as_chunks::<3>().0.iter().take(24) {
        let (op, which, at) = (step[0] % 8, usize::from(step[1]), usize::from(step[2]));
        match op {
            0..=3 => {
                let before = now.clone();
                edit(&mut now, &owners, (op, which, at));
                undo.push(before);
                redo.clear();
            }
            4 => {
                if let Some(before) = undo.pop() {
                    redo.push(std::mem::replace(&mut now, before));
                }
            }
            5 => {
                if let Some(after) = redo.pop() {
                    undo.push(std::mem::replace(&mut now, after));
                }
            }
            _ => {
                let saved = patched(&source, &now.doc, 0).unwrap().into_owned();
                check(&saved, &expected(&now));
                source = source.edited(saved.clone(), &now.doc);
                if op == 7 {
                    let mut doc = docx::read(&saved).unwrap();
                    doc.keep_in_bounds();
                    assert_eq!((&doc.main, &doc.notes), (&now.doc.main, &now.doc.notes));
                    source = DocxSource::new(saved);
                    source.identify(&mut doc);
                    now.doc = doc;
                    (undo, redo) = Default::default();
                }
            }
        }
    }
    check(&patched(&source, &now.doc, 0).unwrap(), &expected(&now));
}

/// The package `saved` has just the parts `expected`.
fn check(saved: &[u8], expected: &[(String, Vec<u8>)]) {
    let zip = zip::Archive::open(saved).unwrap();
    assert!(zip.names().eq(expected.iter().map(|(name, _)| name)));
    for (name, was) in expected {
        let is = zip.read(name).unwrap().unwrap();
        let text = String::from_utf8_lossy;
        assert_eq!(text(&is), text(was), "{name}");
    }
}

/// Type in the body (`op` 0) or a note, delete a letter of one, or type over it.
fn edit(now: &mut State, owners: &[(&str, u32)], (op, which, at): (u8, usize, usize)) {
    let typed = ["!", "é", "🪶", "&", "<", "中", "]]>", "\""][at / 16 % 8];
    let place = |text: &str, letters: usize| {
        let mut all = text.char_indices().map(|(i, _)| i).chain([text.len()]);
        all.nth(at % 16 % (letters + 1)).unwrap_or(text.len())
    };
    if op == 0 {
        let look = now.doc.main.paras[0].chp_at(0);
        let i = place(&now.body, now.body.chars().count());
        now.doc
            .insert_text(StoryId::Main, Position::new(0, i), typed, look);
        now.body.insert_str(i, typed);
        return;
    }
    let k = which % owners.len();
    let reference = now.doc.main.paras[1 + k].chp_of_char(3).object;
    let start = now.doc.note_text_start(reference).unwrap();
    let text = &mut now.notes[k];
    let look = now.doc.notes.paras[start.para].chp_of_char(start.offset);
    let letters = text.chars().count();
    let mut i = place(text, letters);
    if op > 1 && (op == 3 || letters > 1) {
        // The letter before the end, if it is there.
        i = place(text, letters - 1).min(text.char_indices().last().map_or(0, |(i, _)| i));
        let end = i + text[i..].chars().next().map_or(0, char::len_utf8);
        let place = |at: usize| Position::new(start.para, start.offset + at);
        now.doc.delete(StoryId::Notes, place(i), place(end));
        text.replace_range(i..end, "");
    }
    if op != 2 {
        let at = Position::new(start.para, start.offset + i);
        now.doc.insert_text(StoryId::Notes, at, typed, look);
        text.insert_str(i, typed);
    }
}

// mode 0 edits only the body, 1 a footnote, 2 an endnote, 3 both a note and the body twice.
// Refusals are allowed only in exploratory fuzzing. Positive tests require a write.
pub fn exercise(mode: u8, data: &[u8], required: bool) {
    let b = |i: usize| data.get(i).copied().unwrap_or(0);
    let mixed = mode >= 2 || b(0) & 1 != 0;
    let end = mode == 2 || (mode == 3 && b(0) & 2 != 0);
    let led = b(3) & 2 != 0;
    let index = usize::from(b(1) & 1);
    let id = 1 + u32::from(b(2));
    let choice = id + 7 * index as u32;
    let mut source = DocxSource::new(package(mixed, id, b(3) & 1 != 0, led));
    let mut doc = docx::read(source.bytes()).unwrap();
    doc.keep_in_bounds();
    source.identify(&mut doc);
    assert_eq!(patched(&source, &doc, 0).unwrap().as_ref(), source.bytes());
    let kind = if end { "endnote" } else { "footnote" };
    let name = format!("word/{kind}s.xml");
    let mark = format!(r#"<w:{kind} w:id="{choice}">"#);
    let mut expected = "Same".to_owned();
    let mut body = "First".to_owned();
    for step in 0..if mode == 3 { 2 } else { 1 } {
        let ch = ["!", "é", "🪶", "中", "a", "ß", "א", "π"][usize::from(b(4 + step) % 8)];
        let old_text = expected.clone();
        let old_body = body.clone();
        if mode != 0 {
            let p = &doc.main.paras[1 + index + if end { 2 } else { 0 }];
            let internal = p.chp_of_char(3).object;
            let mut start = doc
                .note_text_start(internal)
                .expect("reference must resolve");
            if led {
                start = Position::new(start.para + 1, 0);
            }
            let note = &doc.notes.paras[start.para];
            assert_eq!(&note.text[start.offset..], expected);
            let offset = expected
                .char_indices()
                .nth(usize::from(b(6 + step)) % (expected.chars().count() + 1))
                .map_or(expected.len(), |(i, _)| i);
            let at = Position::new(start.para, start.offset + offset);
            let look = note.chp_of_char(start.offset);
            doc.insert_text(StoryId::Notes, at, ch, look);
            expected.insert_str(offset, ch);
        }
        if mode == 0 || mode == 3 {
            let look = doc.main.paras[0].chp_at(0);
            doc.insert_text(StoryId::Main, Position::new(0, body.len()), "!", look);
            body.push('!');
        }
        let saved = match patched(&source, &doc, 0) {
            Ok(v) => v.into_owned(),
            Err(e) => {
                assert!(!required, "mode {mode}, step {step}: {e:?}");
                return;
            }
        };
        let old = zip::Archive::open(source.bytes()).unwrap();
        let new = zip::Archive::open(&saved).unwrap();
        assert!(old.names().eq(new.names()));
        for n in old.names() {
            let mut want = old.read(n).unwrap().unwrap();
            if n == name && mode != 0 {
                let mut s = String::from_utf8(want).unwrap();
                let a = s.find(&mark).unwrap();
                let i = a + s[a..].find(&old_text).unwrap();
                s.replace_range(i..i + old_text.len(), &expected);
                want = s.into_bytes();
            } else if n == MAIN && body != old_body {
                want = String::from_utf8(want)
                    .unwrap()
                    .replacen(&old_body, &body, 1)
                    .into_bytes();
            }
            assert_eq!(
                new.read(n).unwrap().unwrap(),
                want,
                "unexpected bytes in {n}"
            );
        }
        let mut reopened = docx::read(&saved).unwrap();
        reopened.keep_in_bounds();
        assert_eq!(
            doc.notes.paras.iter().map(|p| &p.text).collect::<Vec<_>>(),
            reopened
                .notes
                .paras
                .iter()
                .map(|p| &p.text)
                .collect::<Vec<_>>()
        );
        source = source.edited(saved, &doc);
        source.identify(&mut doc);
        assert_eq!(patched(&source, &doc, 0).unwrap().as_ref(), source.bytes());
    }
}
