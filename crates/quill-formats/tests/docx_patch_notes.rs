//! Edits of the text of footnotes are written into the part of the .docx that
//! has them, and those of endnotes into the other. The notes keep their numbers
//! and references, and the separators stay as they are. Notes that come or go
//! are refused.

#[path = "support/docx_audit.rs"]
mod fixtures;

use quill_core::notes::note_ids;
use quill_core::para::chars;
use quill_core::props::CharProps;
use quill_core::{Document, Position, Selection, StoryId};
use quill_formats::docx::patch::{Uncovered, patched};
use quill_formats::docx::source::{DocxSource, Unmapped};
use quill_formats::{docx, zip};
use std::collections::BTreeMap;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const MAIN: &str = "word/document.xml";
const FOOTNOTES: &str = "word/footnotes.xml";
const ENDNOTES: &str = "word/endnotes.xml";
const NOTES: StoryId = StoryId::Notes;

/// A file with a footnote 5, an endnote 2 and a footnote 2, in this order in
/// the text and in another in the part. The first footnote has a link.
const FIRST: &str = r#"<w:footnote w:id="5"><w:p w:rsidR="00AA11BB"><w:pPr><w:pStyle w:val="FootnoteText"/></w:pPr><w:r><w:rPr><w:rStyle w:val="FootnoteReference"/></w:rPr><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> See the </w:t></w:r><w:hyperlink r:id="rId1"><w:r><w:t>site</w:t></w:r></w:hyperlink><w:r><w:t xml:space="preserve"> for more.</w:t></w:r></w:p><w:p><w:r><w:t>A second paragraph.</w:t></w:r></w:p></w:footnote>"#;
const SECOND: &str = r#"<w:footnote w:id = '2'><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> Short.</w:t></w:r></w:p></w:footnote>"#;
const SEPARATORS: &str = r#"<w:footnote w:type="separator" w:id="-1"><w:p><w:pPr><w:spacing w:after="0"/></w:pPr><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>"#;

fn footnotes(first: &str, second: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:footnotes xmlns:w="{W}" xmlns:r="{R}" xmlns:q="urn:q" q:keep="yes">{SEPARATORS}{second}{first}</w:footnotes>"#
    )
}

fn file() -> Vec<u8> {
    let note = |kind: &str, id: &str| format!(r#"<w:r><w:{kind}Reference w:id="{id}"/></w:r>"#);
    let body = format!(
        "<w:p><w:r><w:t>One</w:t></w:r>{}<w:r><w:t xml:space=\"preserve\"> two</w:t></w:r>{}</w:p><w:p><w:r><w:t>Three</w:t></w:r>{}</w:p>{}{}",
        note("footnote", "5"),
        note("endnote", "2"),
        note("footnote", "2"),
        fixtures::PLAIN,
        fixtures::RICH,
    );
    let mut all = parts(&fixtures::package(&body));
    let mut add = |name: &str, end: &str, more: &str| {
        let with = all[name].replace(end, &format!("{more}{end}"));
        all.insert(name.to_string(), with);
    };
    for kind in ["footnotes", "endnotes"] {
        add(
            "[Content_Types].xml",
            "</Types>",
            &format!(
                r#"<Override PartName="/word/{kind}.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml"/>"#
            ),
        );
        add(
            "word/_rels/document.xml.rels",
            "</Relationships>",
            &format!(r#"<Relationship Id="r{kind}" Type="{R}/{kind}" Target="{kind}.xml"/>"#),
        );
    }
    all.insert(FOOTNOTES.into(), footnotes(FIRST, SECOND));
    let ends = SEPARATORS.replace("footnote", "endnote");
    all.insert(
        ENDNOTES.into(),
        format!(
            r#"<w:endnotes xmlns:w="{W}">{ends}<w:endnote w:id="2"><w:p><w:r><w:endnoteRef/></w:r><w:r><w:t xml:space="preserve"> At the end.</w:t></w:r></w:p></w:endnote></w:endnotes>"#
        ),
    );
    all.insert(
        "word/_rels/footnotes.xml.rels".into(),
        format!(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{R}/hyperlink" Target="https://example.com/" TargetMode="External"/></Relationships>"#
        ),
    );
    package(&all)
}

fn package(parts: &BTreeMap<String, String>) -> Vec<u8> {
    let mut out = zip::Writer::new(0);
    for (name, text) in parts {
        out.add(name, text.as_bytes());
    }
    out.finish()
}

fn parts(bytes: &[u8]) -> BTreeMap<String, String> {
    let zip = zip::Archive::open(bytes).unwrap();
    let text = |name: &str| String::from_utf8(zip.read(name).unwrap().unwrap()).unwrap();
    zip.names()
        .map(|name| (name.to_string(), text(name)))
        .collect()
}

fn open(bytes: Vec<u8>) -> (DocxSource, Document) {
    let mut doc = docx::read(&bytes).unwrap();
    doc.keep_in_bounds();
    let source = DocxSource::new(bytes);
    source.identify(&mut doc);
    doc.author = "Me".into();
    (source, doc)
}

/// The note paragraph with `text` in it, and where that is.
fn find(doc: &Document, text: &str) -> Position {
    let mut paras = doc.notes.paras.iter().enumerate();
    let found = paras.find_map(|(i, para)| Some((i, para.text.find(text)?)));
    let (para, at) = found.unwrap();
    Position::new(para, at)
}

fn type_at(doc: &mut Document, story: StoryId, at: Position, text: &str) {
    let look = doc.story(story).paras[at.para].chp_at(at.offset);
    let look = CharProps {
        rev: 0,
        object: 0,
        ..look
    };
    doc.insert_text(story, at, text, look);
}

/// Saves `doc`, in which only the footnotes changed, and gives their part and
/// the file with it.
fn save(source: &DocxSource, doc: &Document) -> (DocxSource, String) {
    let saved = patched(source, doc, 0).unwrap().into_owned();
    let (was, is) = (parts(source.bytes()), parts(&saved));
    assert_eq!(was.len(), is.len());
    for (name, text) in &was {
        if name != FOOTNOTES {
            assert_eq!(&is[name], text, "{name}");
        }
    }
    let mut back = docx::read(&saved).unwrap();
    back.keep_in_bounds();
    assert_eq!((&back.main, &back.notes), (&doc.main, &doc.notes));
    (source.edited(saved, doc), is[FOOTNOTES].clone())
}

#[test]
fn text_is_typed_and_deleted_in_footnotes() {
    let (source, before) = open(file());
    let mut doc = before.clone();
    let at = find(&doc, "for more");
    type_at(&mut doc, NOTES, at, "below ");
    let (once, is) = save(&source, &doc);
    let first = FIRST.replace("> for more.", "> below for more.");
    assert_eq!(is, footnotes(&first, SECOND));

    // The other one, and the second paragraph, in a second save.
    let mut more = doc.clone();
    let at = find(&more, "Short");
    more.delete(NOTES, at, Position::new(at.para, at.offset + 5));
    type_at(&mut more, NOTES, at, "Brief");
    let at = find(&more, "second");
    type_at(&mut more, NOTES, at, "real ");
    let (twice, is) = save(&once, &more);
    let first = first.replace("A second", "A real second");
    let second = SECOND.replace("Short", "Brief");
    assert_eq!(is, footnotes(&first, &second));

    // Undo past one save, past both, and Redo.
    let same = |a: &[u8], b: &DocxSource| assert_eq!(parts(a), parts(b.bytes()));
    same(&patched(&twice, &doc, 0).unwrap(), &once);
    let undone = patched(&twice, &before, 0).unwrap().into_owned();
    same(&undone, &source);
    let undone = twice.edited(undone, &before);
    same(&patched(&undone, &more, 0).unwrap(), &twice);

    // Closed and opened, there is nothing to save, and more can be.
    let (source, mut doc) = open(twice.bytes().to_vec());
    assert!(patched(&source, &doc, 0).unwrap() == source.bytes());
    let at = find(&doc, "Brief");
    type_at(&mut doc, NOTES, at, "Very ");
    save(&source, &doc);
}

#[test]
fn the_look_and_paragraphs_of_a_note_change() {
    let (source, before) = open(file());
    let mut doc = before.clone();
    let at = find(&doc, "second");
    let end = Position::new(at.para, at.offset + 6);
    doc.format_chars(NOTES, at, end, |look| look.bold = true);
    let (_, is) = save(&source, &doc);
    let bold = r#"<w:r><w:t xml:space="preserve">A </w:t></w:r><w:r><w:rPr><w:b/><w:bCs/></w:rPr><w:t>second</w:t></w:r><w:r><w:t xml:space="preserve"> paragraph.</w:t></w:r>"#;
    let first = FIRST.replace("<w:r><w:t>A second paragraph.</w:t></w:r>", bold);
    assert_eq!(is, footnotes(&first, SECOND));

    // Return at the end of a note, before the next one, and in the middle.
    for word in ["paragraph.", " paragraph", "for more"] {
        let mut doc = before.clone();
        let at = find(&doc, word);
        let at = match word.ends_with('.') {
            true => Position::new(at.para, at.offset + word.len()),
            false => at,
        };
        let next = doc.split_paragraph(NOTES, at);
        type_at(&mut doc, NOTES, next, "New");
        let (source, is) = save(&source, &doc);
        assert!(is.contains(SECOND) && is.contains(SEPARATORS), "{word}");
        assert_eq!(is.matches("<w:p>").count() + is.matches("<w:p ").count(), 6);
        let undone = patched(&source, &before, 0).unwrap();
        assert_eq!(parts(&undone)[FOOTNOTES], footnotes(FIRST, SECOND));
    }
}

/// In one save with the main text and a new header, with changes tracked.
#[test]
fn notes_are_saved_with_the_rest() {
    let (source, before) = open(file());
    let mut doc = before.clone();
    doc.props.track_changes = true;
    type_at(&mut doc, StoryId::Main, Position::new(2, 5), "!");
    type_at(&mut doc, StoryId::Header, Position::new(0, 0), "Top");
    let at = find(&doc, "Short");
    type_at(&mut doc, NOTES, at, "Very ");
    let saved = patched(&source, &doc, 0).unwrap().into_owned();
    let is = parts(&saved);
    let footnotes = &is[FOOTNOTES];
    assert!(footnotes.contains(FIRST) && footnotes.contains(SEPARATORS));
    assert_eq!(footnotes.matches("<w:ins ").count(), 1);
    assert_eq!(is[ENDNOTES], parts(source.bytes())[ENDNOTES]);
    let texts = [&is[MAIN], footnotes, &is["word/header1.xml"]];
    let mut ids: Vec<&str> = texts
        .iter()
        .flat_map(|xml| xml.split("<w:ins ").skip(1))
        .map(|tag| tag.split('"').nth(1).unwrap())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 3);
    let edited = source.edited(saved, &doc);
    let mut more = doc.clone();
    let at = find(&more, "Very");
    type_at(&mut more, NOTES, at, "So ");
    let again = patched(&edited, &more, 0).unwrap().into_owned();
    let edited = edited.edited(again, &more);
    let undone = patched(&edited, &before, 0).unwrap();
    assert_eq!(parts(&undone), parts(source.bytes()));
    // Taking the change leaves its words.
    let end = Position::new(at.para, more.notes.paras[at.para].text.len());
    more.accept_changes(NOTES, Position::new(at.para, 0), end);
    let is = parts(&patched(&edited, &more, 0).unwrap());
    assert!(!is[FOOTNOTES].contains("<w:ins"));
}

#[test]
fn notes_that_come_or_go_are_refused() {
    let (source, before) = open(file());
    let refused = |edit: fn(&mut Document)| {
        let mut doc = before.clone();
        edit(&mut doc);
        assert_ne!(doc.notes, before.notes);
        patched(&source, &doc, 0).unwrap_err()
    };
    assert_eq!(note_ids(&before.main.paras).len(), 3);
    let notes = Uncovered::Other("footnotes");
    let new = |doc: &mut Document| {
        doc.insert_note(Position::new(2, 2), CharProps::default(), None);
        doc.reconcile_notes();
    };
    assert_eq!(refused(new), notes);
    let gone = |doc: &mut Document| {
        doc.delete(StoryId::Main, Position::new(0, 3), Position::new(0, 6));
        doc.reconcile_notes();
    };
    assert_eq!(refused(gone), notes);
}

/// Endnotes are in the same text, and in a part of their own. This one has the
/// number of a footnote.
#[test]
fn endnotes_are_saved_in_their_part() {
    let (source, before) = open(file());
    let ends = |bytes: &[u8]| parts(bytes)[ENDNOTES].clone();
    let was = ends(source.bytes());
    for is_tracking in [false, true] {
        let mut doc = before.clone();
        doc.props.track_changes = is_tracking;
        let at = find(&doc, "the end");
        type_at(&mut doc, NOTES, at, "very ");
        let once = patched(&source, &doc, 0).unwrap().into_owned();
        assert_eq!(parts(&once)[FOOTNOTES], footnotes(FIRST, SECOND));
        if !is_tracking {
            let is = was.replace("At the end", "At very the end");
            assert_eq!(ends(&once), is);
        }
        assert_eq!(
            ends(&once).matches("<w:ins ").count(),
            usize::from(is_tracking)
        );
        let once = source.edited(once, &doc);

        // Both kinds and the text in one save.
        let mut more = doc.clone();
        for (word, text) in [("Short", "Very "), ("the end", "nearly ")] {
            let at = find(&more, word);
            type_at(&mut more, NOTES, at, text);
        }
        type_at(&mut more, StoryId::Main, Position::new(0, 1), "x");
        let twice = patched(&once, &more, 0).unwrap().into_owned();
        let mut back = docx::read(&twice).unwrap();
        back.keep_in_bounds();
        assert_eq!((&back.main, &back.notes), (&more.main, &more.notes));
        let is = parts(&twice);
        assert!(is[FOOTNOTES].contains(FIRST) && !is[FOOTNOTES].contains("nearly"));
        assert!(is[ENDNOTES].contains("nearly") && !is[ENDNOTES].contains("Very"));
        for (name, text) in parts(source.bytes()) {
            let can_change = [MAIN, FOOTNOTES, ENDNOTES, "word/settings.xml"];
            assert!(can_change.contains(&name.as_str()) || is[&name] == text);
        }

        // Undo of the second save, of both, and Redo.
        let twice = once.edited(twice, &more);
        let undone = patched(&twice, &doc, 0).unwrap();
        assert_eq!(parts(&undone), parts(once.bytes()));
        let undone = patched(&twice, &before, 0).unwrap().into_owned();
        assert_eq!(parts(&undone), parts(source.bytes()));
        let undone = twice.edited(undone, &before);
        let again = patched(&undone, &more, 0).unwrap();
        assert_eq!(parts(&again), parts(twice.bytes()));
    }
}

/// Two notes with one number in a part: which the reference means is not
/// known, so neither changes. All else does.
#[test]
fn a_note_that_is_there_twice_is_refused() {
    let mut all = parts(&file());
    let twice = SECOND.replace("Short", "Other");
    all.insert(
        FOOTNOTES.into(),
        footnotes(FIRST, &format!("{SECOND}{twice}")),
    );
    let (source, before) = open(package(&all));
    for word in ["Short", "Other"] {
        if !before.notes.paras.iter().any(|p| p.text.contains(word)) {
            continue;
        }
        let mut doc = before.clone();
        let at = find(&doc, word);
        type_at(&mut doc, NOTES, at, "x");
        let at = Position::new(0, 1);
        type_at(&mut doc, StoryId::Main, at, "x");
        assert_eq!(
            patched(&source, &doc, 0).unwrap_err(),
            Uncovered::Other("footnotes")
        );
    }
    let mut doc = before.clone();
    let at = find(&doc, "second");
    type_at(&mut doc, NOTES, at, "real ");
    save(&source, &doc);
}

/// The part can have the notes in any order. Two that are next to each other
/// in the text change in one save, though the later is first in the file.
#[test]
fn neighbors_can_be_in_another_order_in_the_file() {
    let mut all = parts(&file());
    let main = all.get_mut(MAIN).unwrap();
    let endnote = r#"<w:r><w:endnoteReference w:id="2"/></w:r>"#;
    assert!(main.contains(endnote));
    *main = main.replace(endnote, "");
    let (source, before) = open(package(&all));
    let mut doc = before.clone();
    for (word, text) in [("second", "real "), ("Short", "Very ")] {
        let at = find(&doc, word);
        type_at(&mut doc, NOTES, at, text);
    }
    let (saved, is) = save(&source, &doc);
    let first = FIRST.replace("A second", "A real second");
    let second = SECOND.replace("Short", "Very Short");
    assert_eq!(is, footnotes(&first, &second));
    let undone = patched(&saved, &before, 0).unwrap();
    assert_eq!(parts(&undone), parts(source.bytes()));

    // The same with a new last paragraph in the one before.
    let mut doc = before.clone();
    let at = find(&doc, "paragraph.");
    let end = Position::new(at.para, at.offset + "paragraph.".len());
    let new = doc.split_paragraph(NOTES, end);
    type_at(&mut doc, NOTES, new, "Third");
    let at = find(&doc, "Short");
    type_at(&mut doc, NOTES, at, "Very ");
    let (saved, is) = save(&source, &doc);
    assert!(is.contains(SEPARATORS) && is.contains(&second));
    let undone = patched(&saved, &before, 0).unwrap();
    assert_eq!(parts(&undone), parts(source.bytes()));
}

/// Quill shows an empty note where the file has none for a reference. Its look
/// is not added to the file when something else changes.
#[test]
fn a_note_that_is_missing_adds_nothing() {
    let mut all = parts(&file());
    let main = all.get_mut(MAIN).unwrap();
    let missing = r#"<w:r><w:footnoteReference w:id="99"/></w:r></w:p>"#;
    *main = main.replacen("</w:p>", missing, 1);
    // Nor has it the style that Quill shows it in.
    let styles = all.get_mut("word/styles.xml").unwrap();
    let mut each = styles.split_inclusive("</w:style>");
    let is_text = |style: &&str| style.contains(r#"w:val="footnote text""#);
    let own = each.find(is_text).unwrap();
    let own = own[own.find("<w:style ").unwrap()..].to_string();
    *styles = styles.replace(&own, "");
    let (source, before) = open(package(&all));
    assert_eq!(note_ids(&before.main.paras).len(), 4);
    assert!(before.notes.paras.last().unwrap().text.contains("Short"));
    let mut doc = before.clone();
    let at = find(&doc, "Short");
    type_at(&mut doc, NOTES, at, "Very ");
    save(&source, &doc);

    let mut doc = before.clone();
    type_at(&mut doc, StoryId::Main, Position::new(0, 1), "x");
    let is = parts(&patched(&source, &doc, 0).unwrap());
    let changed: Vec<_> = is
        .iter()
        .filter(|(name, text)| all[*name] != **text)
        .collect();
    assert!(changed.iter().all(|(name, _)| *name == MAIN));
}

/// The file of `all` with `was` as `is` in the part `name`.
fn with(all: &BTreeMap<String, String>, name: &str, was: &str, is: &str) -> Vec<u8> {
    let mut all = all.clone();
    let part = all.get_mut(name).unwrap();
    assert!(part.contains(was), "{was}");
    *part = part.replacen(was, is, 1);
    package(&all)
}

/// Only the text in its element is written, with what XML has other words for
/// and the spaces at its ends.
#[test]
fn the_text_of_a_note_is_spelled_as_xml() {
    let all = parts(&file());
    let short = r#"<w:t xml:space="preserve"> Short.</w:t>"#;
    let note = |text: &str| with(&all, FOOTNOTES, short, text);
    for (from, (start, end), typed, to) in [
        // Within the text, and all of it.
        (short, (1, 4), "", r#"<w:t xml:space="preserve"> St.</w:t>"#),
        (
            short,
            (0, 6),
            "A < B & C",
            r#"<w:t xml:space="preserve"> A &lt; B &amp; C</w:t>"#,
        ),
        // What was spelled in another way stays so but where it changed.
        (
            "<w:t>A &#38; B &lt; C</w:t>",
            (4, 5),
            "\u{e9}\u{1fab6}",
            "<w:t>A &#38; \u{e9}\u{1fab6} &lt; C</w:t>",
        ),
        ("<w:t>A &#38; B</w:t>", (2, 3), "and", "<w:t>A and B</w:t>"),
        // A space at an end has to be kept.
        (
            "<w:t>Text</w:t>",
            (4, 4),
            " ",
            r#"<w:t xml:space="preserve">Text </w:t>"#,
        ),
        (
            "<w:t>Text</w:t>",
            (0, 1),
            " ",
            r#"<w:t xml:space="preserve"> ext</w:t>"#,
        ),
    ] {
        let (source, before) = open(note(from));
        let mut doc = before.clone();
        let para = doc.notes.paras.len() - 1;
        let first = if from == short { 4 } else { 3 };
        let place = |at: usize| Position::new(para, first + at);
        doc.delete(NOTES, place(start), place(end));
        if !typed.is_empty() {
            let look = before.notes.paras[para].chp_at(first + 1);
            doc.insert_text(NOTES, place(start), typed, look);
        }
        let (saved, is) = save(&source, &doc);
        assert_eq!(is, parts(&note(to))[FOOTNOTES], "{from}");
        let undone = patched(&saved, &before, 0).unwrap();
        assert_eq!(parts(&undone), parts(source.bytes()));
    }
}

/// The parts are found as Word finds them, by the relationships.
#[test]
fn parts_with_notes_can_be_anywhere() {
    let mut all = parts(&file());
    for (was, is) in [("footnotes", "notes/a"), ("endnotes", "notes/b")] {
        let (was, is) = (format!("{was}.xml"), format!("{is}.xml"));
        let xml = all.remove(&format!("word/{was}")).unwrap();
        all.insert(format!("word/{is}"), xml);
        for name in ["[Content_Types].xml", "word/_rels/document.xml.rels"] {
            let part = all.get_mut(name).unwrap();
            *part = part.replace(&was, &is);
        }
    }
    let links = all.remove("word/_rels/footnotes.xml.rels").unwrap();
    all.insert("word/notes/_rels/a.xml.rels".into(), links);
    let (source, before) = open(package(&all));
    let mut doc = before.clone();
    for (word, text) in [("Short", "Very "), ("the end", "nearly ")] {
        let at = find(&doc, word);
        type_at(&mut doc, NOTES, at, text);
    }
    let saved = patched(&source, &doc, 0).unwrap();
    let mut to = all.clone();
    for (name, was, is) in [
        ("word/notes/a.xml", "Short", "Very Short"),
        ("word/notes/b.xml", "the end", "nearly the end"),
    ] {
        let part = to.get_mut(name).unwrap();
        *part = part.replace(was, is);
    }
    assert_eq!(parts(&saved), to);
}

#[test]
fn a_file_can_have_endnotes_alone() {
    let mut all = parts(&file());
    let main = all.get_mut(MAIN).unwrap();
    for id in [5, 2] {
        *main = main.replace(&format!(r#"<w:footnoteReference w:id="{id}"/>"#), "");
    }
    all.remove("word/_rels/footnotes.xml.rels").unwrap();
    all.remove(FOOTNOTES).unwrap();
    for (name, start) in [
        (
            "[Content_Types].xml",
            r#"<Override PartName="/word/footnotes.xml""#,
        ),
        (
            "word/_rels/document.xml.rels",
            r#"<Relationship Id="rfootnotes""#,
        ),
    ] {
        let part = all.get_mut(name).unwrap();
        let at = part.find(start).unwrap();
        let end = at + part[at..].find("/>").unwrap() + 2;
        part.replace_range(at..end, "");
    }
    let (source, before) = open(package(&all));
    let mut doc = before.clone();
    let at = find(&doc, "the end");
    type_at(&mut doc, NOTES, at, "very ");
    let once = patched(&source, &doc, 0).unwrap().into_owned();
    let is = parts(&once);
    let to = all[ENDNOTES].replace("the end", "very the end");
    assert_eq!(is[ENDNOTES], to);
    assert!(
        all.iter()
            .all(|(name, text)| name == ENDNOTES || is[name] == *text)
    );
}

/// What a note has besides plain text is refused, and then nothing is written,
/// not even an edit of the text that alone could be. The other notes and the
/// text can still change.
#[test]
fn what_cannot_change_in_a_note_is_refused_with_all_else() {
    let all = parts(&file());
    let short = r#"<w:r><w:t xml:space="preserve"> Short.</w:t></w:r>"#;
    let control = format!("<w:sdt><w:sdtContent>{short}</w:sdtContent></w:sdt>");
    let table = format!("</w:p><w:tbl><w:tr><w:tc><w:p>{short}</w:p></w:tc></w:tr></w:tbl><w:p>");
    let split = "<w:r><w:t>*</w:t></w:r><w:r><w:t>*</w:t></w:r>";
    let marked = package(&with_own_mark("<w:t>**</w:t>", split));
    for (what, bytes) in [
        ("control", with(&all, FOOTNOTES, short, &control)),
        ("mark", marked),
    ] {
        let (source, before) = open(bytes);
        let mut doc = before.clone();
        type_at(&mut doc, StoryId::Main, Position::new(0, 1), "x");
        let main_only = doc.clone();
        let at = find(&doc, "Short");
        type_at(&mut doc, NOTES, Position::new(at.para, at.offset + 2), "x");
        let is = patched(&source, &doc, 0);
        assert!(is.is_err(), "{what}");

        let is = parts(&patched(&source, &main_only, 0).unwrap());
        assert_eq!(is[FOOTNOTES], parts(source.bytes())[FOOTNOTES]);
        let mut doc = before.clone();
        let at = find(&doc, "second");
        type_at(&mut doc, NOTES, at, "real ");
        save(&source, &doc);
    }

    // The text of a table is as any other.
    let (source, before) = open(with(&all, FOOTNOTES, short, &table));
    let mut doc = before.clone();
    let at = find(&doc, "Short");
    type_at(&mut doc, NOTES, at, "Very ");
    let (_, is) = save(&source, &doc);
    let to = with(
        &all,
        FOOTNOTES,
        short,
        &table.replace("Short", "Very Short"),
    );
    assert_eq!(is, parts(&to)[FOOTNOTES]);
}

/// Words typed again are new ones: they do not come back into the bookmark
/// that a save took them from, as those of Undo do.
#[test]
fn text_typed_again_in_a_note_is_new() {
    let all = parts(&file());
    let short = r#"<w:t xml:space="preserve"> Short.</w:t></w:r>"#;
    let bookmark = r#"<w:t xml:space="preserve"> </w:t></w:r><w:bookmarkStart w:id="9" w:name="b"/><w:r><w:t>Short</w:t></w:r><w:bookmarkEnd w:id="9"/><w:r><w:t>.</w:t></w:r>"#;
    let (source, before) = open(with(&all, FOOTNOTES, short, bookmark));
    let mut doc = before.clone();
    let at = find(&doc, "Short");
    doc.delete(NOTES, at, Position::new(at.para, at.offset + 5));
    let (once, _) = save(&source, &doc);
    let undone = patched(&once, &before, 0).unwrap();
    assert_eq!(parts(&undone), parts(source.bytes()));
    type_at(&mut doc, NOTES, at, "Short");
    match patched(&once, &doc, 0) {
        Err(why) => assert!(matches!(why, Uncovered::Unclear(_)), "{why:?}"),
        Ok(is) => assert!(!parts(&is)[FOOTNOTES].contains(bookmark)),
    }
}

/// The first of two letters is in a bookmark. It is deleted, and one like it
/// typed after the other: neither is in the bookmark now, whether or not the
/// file was saved in between and whether or not the main text changed too.
#[test]
fn a_letter_like_one_in_a_bookmark_is_typed_after_it() {
    let short = r#"<w:t xml:space="preserve"> Short.</w:t></w:r>"#;
    let start = r#"<w:bookmarkStart w:id="9" w:name="b"/>"#;
    let end = r#"<w:bookmarkEnd w:id="9"/>"#;
    let letters = format!(
        r#"<w:t xml:space="preserve"> </w:t></w:r>{start}<w:r><w:t>A</w:t></w:r>{end}<w:r><w:t>A.</w:t></w:r>"#
    );
    for (between, body) in [(false, false), (false, true), (true, false), (true, true)] {
        let (mut source, mut doc) = open(with(&parts(&file()), FOOTNOTES, short, &letters));
        let was = parts(source.bytes());
        let at = find(&doc, "AA.");
        let after = Position::new(at.para, at.offset + 1);
        doc.delete(NOTES, at, after);
        if between {
            source = save(&source, &doc).0;
        }
        type_at(&mut doc, NOTES, after, "A");
        if body {
            type_at(&mut doc, StoryId::Main, Position::new(0, 1), "!");
        }
        assert!(doc.notes.paras[at.para].text.ends_with("AA."));
        let is = parts(&patched(&source, &doc, 0).unwrap());
        let xml = &is[FOOTNOTES];
        assert_eq!(
            (xml.matches(start).count(), xml.matches(end).count()),
            (1, 1)
        );
        let (_, rest) = xml.split_once(start).unwrap();
        let (within, rest) = rest.split_once(end).unwrap();
        let rest = rest.split("</w:p>").next().unwrap();
        assert!(!within.contains(">A"), "{between} {body}: {within}");
        assert_eq!(rest.matches('A').count(), 2, "{between} {body}: {rest}");
        // Nothing but this note, and the main text if it changed.
        let mut expected = was.clone();
        expected.insert(FOOTNOTES.into(), xml.clone());
        if body {
            expected.insert(MAIN.into(), was[MAIN].replacen(">One<", ">O!ne<", 1));
        }
        assert!(is == expected, "{between} {body}");
        assert!(xml.contains(FIRST) && xml.contains(SEPARATORS));
    }
}

/// A field in a note is left as it is when text beside it changes.
#[test]
fn text_is_typed_beside_a_field() {
    let field = r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> CITATION Smith </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>(Smith)</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#;
    let original = parts(&file());
    let (source, mut doc) = open(with(
        &original,
        FOOTNOTES,
        "Short.</w:t></w:r>",
        &format!("Short.</w:t></w:r>{field}"),
    ));
    let at = find(&doc, "Short");
    type_at(&mut doc, NOTES, at, "Very ");
    let saved = patched(&source, &doc, 0).unwrap();
    let mut expected = parts(source.bytes());
    let text = expected.get_mut(FOOTNOTES).unwrap();
    *text = text.replace("Short.", "Very Short.");
    assert!(parts(&saved) == expected);
}

/// The file with a mark of its own for the second footnote: what the text has
/// after the reference, and the runs that the note begins with.
fn with_own_mark(follows: &str, begins: &str) -> BTreeMap<String, String> {
    let mut all = parts(&file());
    let reference = r#"<w:footnoteReference w:id="2"/>"#;
    let own = format!(r#"<w:footnoteReference w:customMarkFollows="1" w:id="2"/>{follows}"#);
    let run = SECOND.find("<w:r>").unwrap();
    let end = SECOND.find("</w:r>").unwrap() + "</w:r>".len();
    let second = format!("{}{begins}{}", &SECOND[..run], &SECOND[end..]);
    for (part, from, to) in [(MAIN, reference, &own), (FOOTNOTES, SECOND, &second)] {
        let xml = all.get_mut(part).unwrap();
        assert_eq!(xml.matches(from).count(), 1);
        *xml = xml.replace(from, to);
    }
    all
}

/// A note with a mark of its own has it as words, which Quill shows as the
/// mark. In a run by itself at the start it stays as it is, with all that the
/// run says, and so does the reference. What follows can change.
#[test]
fn a_note_keeps_a_mark_of_its_own() {
    for mark in ["*", "**", "\u{2020}", "\u{a7}1", "&amp;", "a"] {
        let follows = format!("<w:t>{mark}</w:t>");
        let run = format!(
            r#"<w:r w:rsidR="00AB12CD"><w:rPr><w:rStyle w:val="FootnoteReference"/><w:vertAlign w:val="superscript"/></w:rPr><w:t xml:space="preserve">{mark}</w:t></w:r>"#
        );
        let all = with_own_mark(&follows, &run);
        assert!(all[FOOTNOTES].contains(&run));
        let (source, before) = open(package(&all));
        let mut doc = before.clone();
        let at = find(&doc, "Short");
        type_at(&mut doc, NOTES, at, "Very ");
        let (once, _) = save(&source, &doc);
        let mut expected = all.clone();
        let xml = expected.get_mut(FOOTNOTES).unwrap();
        *xml = xml.replace("Short.", "Very Short.");
        assert!(parts(once.bytes()) == expected, "{mark}");
        // The words after the reference are not in Quill's text, so that
        // paragraph is refused, with nothing lost.
        let mut other = before.clone();
        type_at(&mut other, StoryId::Main, Position::new(1, 1), "x");
        let why = patched(&source, &other, 0).unwrap_err();
        assert_eq!(why, Uncovered::Text(1, Unmapped::Differs));
        // All of the text goes, and Undo brings the very file back.
        let end = Position::new(at.para, doc.notes.paras[at.para].len());
        doc.delete(NOTES, Position::new(at.para, at.offset - 1), end);
        let (twice, is) = save(&once, &doc);
        assert!(is.contains(&run), "{mark}");
        assert_eq!(parts(twice.bytes())[MAIN], all[MAIN]);
        let (back, _) = save(&twice, &before);
        assert!(parts(back.bytes()) == all, "{mark}");
    }
}

/// A tab and a link after the mark are where they are in the file.
#[test]
fn a_note_with_its_own_mark_can_have_more_than_text() {
    for mark in ["*", "****", "\u{2020}"] {
        let begins = format!(
            r#"<w:r><w:t>{mark}</w:t></w:r><w:r><w:tab/></w:r><w:hyperlink w:anchor="b"><w:r><w:t>Link</w:t></w:r></w:hyperlink><w:r><w:t>one</w:t><w:tab/><w:t>two</w:t></w:r>"#
        );
        let all = with_own_mark(&format!("<w:t>{mark}</w:t>"), &begins);
        let (source, mut doc) = open(package(&all));
        for text in ["one", "two", "Short"] {
            let at = find(&doc, text);
            type_at(&mut doc, NOTES, Position::new(at.para, at.offset + 2), "x");
        }
        let (saved, _) = save(&source, &doc);
        let mut expected = all.clone();
        let notes = expected.get_mut(FOOTNOTES).unwrap();
        for (was, is) in [("one<", "onxe<"), ("two<", "twxo<"), ("Short", "Shxort")] {
            *notes = notes.replace(was, is);
        }
        assert!(parts(saved.bytes()) == expected, "{mark}");
    }
}

/// Two notes with the same mark, one of them an endnote, are two marks.
#[test]
fn notes_with_the_same_mark_keep_it_apart() {
    let mut all = with_own_mark("<w:t>*</w:t>", "<w:r><w:t>*</w:t></w:r>");
    let body = all.get_mut(MAIN).unwrap();
    let at = body.find("<w:endnoteReference ").unwrap();
    let end = at + body[at..].find("/>").unwrap() + 2;
    body.insert_str(end, "<w:t>*</w:t>");
    body.insert_str(
        at + "<w:endnoteReference ".len(),
        r#"w:customMarkFollows="1" "#,
    );
    let notes = all.get_mut(ENDNOTES).unwrap();
    assert!(notes.contains("<w:endnoteRef/>"));
    *notes = notes.replacen("<w:endnoteRef/>", "<w:t>*</w:t>", 1);
    let (source, mut doc) = open(package(&all));
    assert_eq!(doc.note_marks.len(), 2);
    let mut expected = all.clone();
    for (part, text) in [(FOOTNOTES, "Short"), (ENDNOTES, "the end")] {
        let at = find(&doc, text);
        type_at(&mut doc, NOTES, at, "very ");
        let xml = expected.get_mut(part).unwrap();
        *xml = xml.replace(text, &format!("very {text}"));
    }
    let saved = patched(&source, &doc, 0).unwrap();
    assert!(parts(&saved) == expected);
    let back = docx::read(&saved).unwrap();
    assert!(back.notes == doc.notes && back.note_marks == doc.note_marks);
}

/// Where the mark ends is not certain, or it is not one run of its own: an edit
/// of that note is refused with all else, and one of another note is not.
#[test]
fn a_note_with_an_unclear_mark_is_refused_alone() {
    let star = "<w:r><w:t>*</w:t></w:r>";
    for (what, follows, begins) in [
        (
            "in one run with text",
            "*",
            "<w:r><w:t>*And</w:t></w:r>".into(),
        ),
        ("split", "**", format!("{star}{star}")),
        ("more than the reference has", "*", format!("{star}{star}")),
        ("another mark", "+", star.into()),
        (
            "not at the start",
            "*",
            format!("<w:r><w:t>a</w:t></w:r>{star}"),
        ),
        (
            "beside a tab",
            "*",
            "<w:r><w:t>*</w:t><w:tab/></w:r>".into(),
        ),
        ("nothing", "*", "<w:r><w:t></w:t></w:r>".into()),
        ("after a tab", "*", "<w:r><w:tab/><w:t>*</w:t></w:r>".into()),
    ] {
        let mut all = with_own_mark(&format!("<w:t>{follows}</w:t>"), &begins);
        let bytes = package(&all);
        let (source, mut doc) = open(bytes.clone());
        let at = find(&doc, "Short");
        type_at(&mut doc, NOTES, at, "Very ");
        type_at(&mut doc, StoryId::Main, Position::new(0, 0), "Now ");
        let why = patched(&source, &doc, 0).unwrap_err();
        assert_eq!(why, Uncovered::Text(at.para, Unmapped::Differs), "{what}");

        let (source, mut doc) = open(bytes);
        let at = find(&doc, "for more");
        type_at(&mut doc, NOTES, at, "here ");
        let (saved, _) = save(&source, &doc);
        let notes = all.get_mut(FOOTNOTES).unwrap();
        *notes = notes.replace("for more", "here for more");
        assert!(parts(saved.bytes()) == all, "{what}");
    }
}

/// Another mark for the note is written in the file or refused, and not lost.
#[test]
fn a_changed_mark_is_not_lost() {
    let all = with_own_mark("<w:t>*</w:t>", "<w:r><w:t>*</w:t></w:r>");
    let (source, mut doc) = open(package(&all));
    let id = *doc.note_marks.keys().next().unwrap();
    doc.note_marks.insert(id, "+".into());
    let at = find(&doc, "Short");
    type_at(&mut doc, NOTES, at, "Very ");
    if let Ok(is) = patched(&source, &doc, 0) {
        let back = docx::read(&is).unwrap();
        assert!(back.note_marks.values().eq(["+"]));
    }
}

/// The text of each note by its reference, in the order of the references, and
/// that every note begins with its mark and no other paragraph has one.
fn by_owner(doc: &Document) -> Vec<(u32, Vec<String>)> {
    let refs = note_ids(&doc.main.paras);
    let ranges = doc.note_ranges();
    assert_eq!(ranges.len(), refs.len(), "one note for each reference");
    let covered: usize = ranges.values().map(|r| r.len()).sum();
    assert_eq!(covered, doc.notes.paras.len());
    let text = |id: &u32| {
        let paras = &doc.notes.paras[ranges[id].clone()];
        assert_eq!(note_ids(paras), [*id]);
        assert!(paras[0].text.starts_with(chars::FOOTNOTE));
        (*id, paras.iter().map(|p| p.text.clone()).collect())
    };
    refs.iter().map(text).collect()
}

/// A step splits a paragraph of a note, and a pane joins the two again and
/// hands its notes back, which have a paragraph less than the step knows of.
/// The step cannot be taken back then, and Undo leaves all as it is. It ran
/// past the end for the last note, and took the mark out of one before it.
#[test]
fn undo_leaves_notes_that_a_pane_made_shorter() {
    for needle in ["second", "end.", "hort."] {
        let (source, before) = open(file());
        let mut doc = before.clone();
        let owners = by_owner(&doc);
        let pos = find(&doc, needle);
        let caret = Selection::caret(pos);
        doc.begin("Split note", caret);
        let after = doc.split_paragraph(NOTES, pos);
        doc.commit(Selection::caret(after));
        assert_ne!(by_owner(&doc), owners);

        let mut pane = doc.copy_story_for_edit(NOTES);
        pane.delete(StoryId::Main, pos, after);
        doc.set_story(NOTES, pane.main);
        assert_eq!(by_owner(&doc), owners, "{needle}");
        let (main, notes) = (doc.main.clone(), doc.notes.clone());
        assert_eq!(doc.undo(), None, "{needle}");
        assert_eq!(doc.redo(), None, "{needle}");
        assert!(doc.main.is_the_very(&main) && doc.notes.is_the_very(&notes));
        assert!(doc.is_modified());
        assert_eq!(by_owner(&doc), owners, "{needle}");
        // It can still be saved, and reads the same when opened again.
        let saved = patched(&source, &doc, 0).unwrap();
        let mut back = docx::read(&saved).unwrap();
        back.keep_in_bounds();
        assert_eq!((&back.main, &back.notes), (&before.main, &before.notes));
    }
}

/// A link of the main text is given another address only if the notes are as
/// they were, to the letter.
#[test]
fn a_link_with_another_address_needs_notes_as_they_were() {
    use quill_core::link::{Link, intern};
    let mut all = parts(&file());
    let link = r#"<w:p><w:hyperlink r:id="web"><w:r><w:t>Go here</w:t></w:r></w:hyperlink></w:p>"#;
    let link = link.replace("<w:p>", &format!(r#"<w:p xmlns:r="{R}">"#));
    let row = format!(
        r#"<Relationship Id="web" Type="{R}/hyperlink" Target="https://example.org/" TargetMode="External"/>"#
    );
    for (name, end, more) in [
        (MAIN, "<w:sectPr", link),
        ("word/_rels/document.xml.rels", "</Relationships>", row),
    ] {
        let with = all[name].replacen(end, &format!("{more}{end}"), 1);
        all.insert(name.into(), with);
    }
    let (source, mut doc) = open(package(&all));
    let mut paras = doc.main.paras.iter();
    let para = paras.position(|para| para.text == "Go here").unwrap();
    let (from, to) = (Position::new(para, 0), Position::new(para, "Go here".len()));
    let id = intern(Link::new("https://example.org/new"));
    doc.format_chars(StoryId::Main, from, to, |look| look.link = id);
    let saved = patched(&source, &doc, 0).unwrap();
    assert_eq!(parts(&saved)[FOOTNOTES], all[FOOTNOTES]);

    // With typing in the main text too, and then with none of the link.
    let look = doc.main.paras[0].chp_of_char(1);
    let opened = doc.clone();
    doc.insert_text(StoryId::Main, Position::new(0, 1), "!", look);
    let saved = patched(&source, &doc, 0).unwrap();
    assert_eq!(parts(&saved)[FOOTNOTES], all[FOOTNOTES]);
    type_at(&mut doc, NOTES, find(&opened, "Short"), "!");
    assert!(patched(&source, &doc, 0).is_err());
    doc = opened;

    // The same word typed again is another word, though it reads the same.
    let from = find(&doc, "Short");
    let to = Position::new(from.para, from.offset + "Short".len());
    doc.delete(NOTES, from, to);
    assert!(patched(&source, &doc, 0).is_err());
    type_at(&mut doc, NOTES, from, "Short");
    assert!(patched(&source, &doc, 0).is_err());
}
