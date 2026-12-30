//! Edits made with Track Changes on are written into the .docx they were made
//! in as tracked changes, and those of others in it stay as they are.

#[path = "support/docx_audit.rs"]
mod fixtures;

use quill_core::para::chars;
use quill_core::{Document, Position, StoryId};
use quill_formats::docx::patch::{Uncovered, patched};
use quill_formats::docx::source::{DocxSource, Unmapped};
use quill_formats::{docx, xml, zip};
use std::borrow::Cow;

const MAIN: &str = "word/document.xml";
const SETTINGS: &str = "word/settings.xml";

fn part(bytes: &[u8], name: &str) -> String {
    let zip = zip::Archive::open(bytes).unwrap();
    String::from_utf8(zip.read(name).unwrap().unwrap()).unwrap()
}

/// What `body` was opened as, with changes tracked from now on.
fn open(body: &str) -> (DocxSource, Document) {
    let bytes = fixtures::package(body);
    let mut doc = docx::read(&bytes).unwrap();
    doc.keep_in_bounds();
    let source = DocxSource::new(bytes);
    source.identify(&mut doc);
    doc.author = "Me".into();
    (source, doc)
}

fn tracked(body: &str) -> (DocxSource, Document, Document) {
    let (source, before) = open(body);
    let mut doc = before.clone();
    doc.props.track_changes = true;
    (source, before, doc)
}

fn insert(doc: &mut Document, para: usize, at: usize, text: &str) {
    let chp = doc.main.paras[para].chp_at(at);
    doc.insert_text(StoryId::Main, Position::new(para, at), text, chp);
}

fn delete(doc: &mut Document, from: (usize, usize), to: (usize, usize)) {
    let pos = |(para, at)| Position::new(para, at);
    doc.delete(StoryId::Main, pos(from), pos(to));
}

fn bold(doc: &mut Document, para: usize, at: std::ops::Range<usize>, on: bool) {
    let pos = |at| Position::new(para, at);
    doc.format_chars(StoryId::Main, pos(at.start), pos(at.end), |look| {
        look.bold = on;
    });
}

/// The body in `bytes` without its section. New changes lose their numbers
/// and times.
fn body(bytes: &[u8]) -> String {
    let xml = part(bytes, MAIN);
    let start = xml.find("<w:body>").unwrap() + "<w:body>".len();
    let end = xml.rfind("<w:sectPr").unwrap();
    let mut out = String::new();
    let mut rest = &xml[start..end];
    while let Some(at) = rest.find(" w:id=\"") {
        let digits = &rest[at + 7..];
        let close = at + 7 + digits.find('"').unwrap() + 1;
        let me = " w:author=\"Me\" w:date=\"";
        let mine = rest[close..].strip_prefix(me);
        out.push_str(&rest[..if mine.is_some() { at } else { close }]);
        rest = match mine {
            Some(after) => &after[after.find('"').unwrap() + 1..],
            None => &rest[close..],
        };
    }
    out + rest
}

/// Saves `doc`, which must read back with all its changes, and then Undo as
/// far as `before`, which must give the file there was.
fn check(source: &DocxSource, (before, doc): (&Document, &Document), is: &str) -> DocxSource {
    let saved = patched(source, doc, 0).unwrap().into_owned();
    assert_eq!(body(&saved), is);
    let mut back = docx::read(&saved).unwrap();
    back.keep_in_bounds();
    assert_eq!(back.main, doc.main);
    assert_eq!(back.props.track_changes, doc.props.track_changes);
    let xml = part(&saved, MAIN);
    let ids: Vec<&str> = xml.split(" w:id=\"").skip(1).collect();
    let mut ids: Vec<&str> = ids.iter().map(|id| id.split('"').next().unwrap()).collect();
    let all = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), all, "{xml}");
    let edited = source.edited(saved, doc);
    assert!(matches!(patched(&edited, doc, 0), Ok(Cow::Borrowed(_))));
    let undone = patched(&edited, before, 0).unwrap();
    assert_eq!(part(&undone, MAIN), part(source.bytes(), MAIN));
    assert!(undone == source.bytes());
    edited
}

fn run(props: &str, text: &str) -> String {
    let props = match props {
        "" => String::new(),
        _ => format!("<w:rPr>{props}</w:rPr>"),
    };
    let edge = text.starts_with(' ') || text.ends_with(' ');
    let space = if edge { r#" xml:space="preserve""# } else { "" };
    format!("<w:r>{props}<w:t{space}>{text}</w:t></w:r>")
}

/// The same as a save divides a run.
fn part_of(props: &str, text: &str) -> String {
    let run = run(props, text);
    run.replace("<w:t>", r#"<w:t xml:space="preserve">"#)
}

fn gone(run: &str) -> String {
    let run = run
        .replace("<w:t", "<w:delText")
        .replace("w:t>", "w:delText>");
    format!("<w:del>{run}</w:del>")
}

fn new(run: &str) -> String {
    format!("<w:ins>{run}</w:ins>")
}

fn p(inside: &str) -> String {
    format!("<w:p>{inside}</w:p>")
}

#[test]
fn words_typed_and_deleted_are_marked() {
    let props = r#"<w:b/><w:kern w:val="26"/>"#;
    let from = p(&run(props, "One two three"));
    let (source, before, mut doc) = tracked(&from);
    delete(&mut doc, (0, 4), (0, 7));
    insert(&mut doc, 0, 7, "2");
    let to = [
        part_of(props, "One "),
        gone(&part_of(props, "two")),
        new(&part_of(props, "2")),
        part_of(props, " three"),
    ];
    let edited = check(&source, (&before, &doc), &p(&to.concat()));
    // The file says that changes are tracked.
    assert!(part(edited.bytes(), SETTINGS).contains("<w:trackRevisions/>"));

    // Taking all of it back is as if nothing was tracked.
    let mut accepted = doc.clone();
    let end = Position::new(0, doc.main.paras[0].text.len());
    accepted.accept_changes(StoryId::Main, Position::new(0, 0), end);
    let to = [
        part_of(props, "One "),
        part_of(props, "2"),
        part_of(props, " three"),
    ];
    let saved = patched(&edited, &accepted, 0).unwrap();
    assert_eq!(body(&saved), p(&to.concat()));
}

/// Who made each change in the part `name`, with its number, as any reader of
/// XML finds them.
fn changes(bytes: &[u8], name: &str) -> Vec<(String, String, String)> {
    fn all(at: &xml::Element, out: &mut Vec<(String, String, String)>) {
        let is = |kind| matches!(kind, "ins" | "del" | "rPrChange" | "pPrChange");
        if is(at.name.as_str()) {
            let of = |name| at.attr(name).unwrap_or_default().trim().to_string();
            out.push((of("author"), of("id"), of("date")));
        }
        at.elements().for_each(|inside| all(inside, out));
    }
    let mut out = Vec::new();
    all(&xml::parse(part(bytes, name).as_bytes()).unwrap(), &mut out);
    out
}

/// A change keeps the number it has, however that is spelled, and a new one
/// has another.
#[test]
fn new_changes_have_numbers_that_are_not_taken() {
    const DATE: &str = "2025-02-01T10:00:00Z";
    for id in [
        r#"w:id="1""#,
        r#"w:id = "1""#,
        "w:id='1'",
        "w:id\n= '1'",
        r#"w:id="&#49;""#,
        r#"w:id="&#x31;""#,
        r#"w:id=" 1 ""#,
    ] {
        let hello = "<w:r><w:t>Hello</w:t></w:r>";
        let of = |id: &str| format!(r#"<w:ins {id} w:author='Jane "J" > Doe' w:date="{DATE}">"#);
        let from = p(&run("", "First")) + &p(&(of(id) + hello + "</w:ins>"));
        let (source, before, mut doc) = tracked(&from);
        insert(&mut doc, 0, 5, "!");
        let saved = patched(&source, &doc, 0).unwrap().into_owned();
        let jane = |is: &[(String, String, String)]| {
            let mut hers = is.iter().filter(|(by, ..)| by.starts_with("Jane"));
            hers.next().map(|(_, id, date)| (id.clone(), date.clone()))
        };
        let is = changes(&saved, MAIN);
        assert_eq!(is.len(), 2, "{id}");
        assert_eq!(jane(&is), Some(("1".into(), DATE.into())), "{id}");
        assert_ne!(is[0].1, is[1].1, "{id}");
        // Not a byte of the other paragraph changed.
        assert!(part(&saved, MAIN).contains(&(of(id) + hello + "</w:ins>")));

        // Once more, inside the change that was there, which divides it.
        let edited = source.edited(saved, &doc);
        let mut more = doc.clone();
        insert(&mut more, 1, 2, "--");
        let again = patched(&edited, &more, 0).unwrap().into_owned();
        let is = changes(&again, MAIN);
        let mut ids: Vec<&String> = is.iter().map(|(_, id, _)| id).collect();
        assert_eq!(jane(&is), Some(("1".into(), DATE.into())), "{id}");
        assert_eq!(ids.len(), 4, "{id}: {is:?}");
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 4, "{id}: {is:?}");
        let twice = edited.edited(again, &more);
        assert!(patched(&twice, &before, 0).unwrap() == source.bytes());

        // One of the two can be taken or left without the other.
        for (para, accept) in [(0, true), (0, false), (1, true), (1, false)] {
            let mut one = doc.clone();
            let end = Position::new(para, one.main.paras[para].text.len());
            let start = Position::new(para, 0);
            if accept {
                one.accept_changes(StoryId::Main, start, end);
            } else {
                one.reject_changes(StoryId::Main, start, end);
            }
            let is = changes(&patched(&edited, &one, 0).unwrap(), MAIN);
            assert_eq!(is.len(), 1, "{id} {para} {accept}");
            assert_eq!(jane(&is).is_some(), para == 0, "{id} {para} {accept}");
        }
    }
}

/// Bookmarks are numbered with the changes, and greater numbers are left be.
#[test]
fn new_changes_leave_room_for_what_else_is_numbered() {
    let mark = r#"<w:bookmarkStart w:id = '7' w:name="B"/><w:bookmarkEnd w:id = '7'/>"#;
    let far = r#"<w:ins w:id="2147483647" w:author="A"><w:r><w:t>x</w:t></w:r></w:ins>"#;
    let from = p(&run("", "First")) + &p(&(mark.to_string() + far));
    let (source, _, mut doc) = tracked(&from);
    insert(&mut doc, 0, 5, "!");
    let saved = patched(&source, &doc, 0).unwrap();
    let ids: Vec<String> = changes(&saved, MAIN).into_iter().map(|is| is.1).collect();
    assert_eq!(ids, ["8", "2147483647"]);
    assert!(part(&saved, MAIN).contains(mark));
}

#[test]
fn a_new_format_says_what_was_there() {
    let kern = r#"<w:kern w:val="26"/>"#;
    let from = p(&run(kern, "One two"));
    let (source, before, mut doc) = tracked(&from);
    bold(&mut doc, 0, 0..3, true);
    let was = format!("<w:rPrChange><w:rPr>{kern}</w:rPr></w:rPrChange>");
    let to = [
        run(&format!("<w:b/><w:bCs/>{kern}{was}"), "One"),
        part_of(kern, " two"),
    ];
    let edited = check(&source, (&before, &doc), &p(&to.concat()));
    // Back by hand: no change is left.
    bold(&mut doc, 0, 0..3, false);
    let saved = patched(&edited, &doc, 0).unwrap();
    assert!(!body(&saved).contains("rPrChange"));
}

#[test]
fn a_new_paragraph_has_a_marked_end() {
    let from = p(&run("", "One two"));
    let (source, before, mut doc) = tracked(&from);
    doc.split_paragraph(StoryId::Main, Position::new(0, 3));
    let saved = patched(&source, &doc, 0).unwrap();
    let is = body(&saved);
    assert_eq!(
        is.matches("<w:pPr><w:rPr><w:ins/></w:rPr></w:pPr>").count(),
        1,
        "{is}"
    );
    check(&source, (&before, &doc), &is);

    let two = format!("{from}{}", fixtures::PLAIN);
    let (source, before, mut doc) = tracked(&two);
    delete(&mut doc, (0, 7), (1, 0));
    let to = two.replacen("<w:p>", "<w:p><w:pPr><w:rPr><w:del/></w:rPr></w:pPr>", 1);
    check(&source, (&before, &doc), &to);
}

/// What a save divides is there twice after it, with what it says of a change.
/// The second gets a number of its own.
#[test]
fn copies_of_changes_have_numbers_of_their_own() {
    // Return again in a paragraph that Return made.
    let (source, before, mut doc) = tracked(&p(&run("", "One two three")));
    doc.split_paragraph(StoryId::Main, Position::new(0, 3));
    let saved = patched(&source, &doc, 0).unwrap().into_owned();
    let edited = source.edited(saved, &doc);
    let mut more = doc.clone();
    more.split_paragraph(StoryId::Main, Position::new(1, 4));
    let saved = patched(&edited, &more, 0).unwrap().into_owned();
    numbered_apart(&saved, 2);
    let edited = edited.edited(saved, &more);
    more.split_paragraph(StoryId::Main, Position::new(0, 1));
    let saved = patched(&edited, &more, 0).unwrap().into_owned();
    numbered_apart(&saved, 3);
    let edited = edited.edited(saved, &more);
    assert!(patched(&edited, &before, 0).unwrap() == source.bytes());

    // A format that was changed, of text and of a paragraph.
    let by = r#"w:author="Ada" w:date="2026-10-23T10:00:00Z""#;
    let look = format!(r#"<w:b/><w:rPrChange w:id="7" {by}><w:rPr/></w:rPrChange>"#);
    let format =
        format!(r#"<w:jc w:val="center"/><w:pPrChange w:id="8" {by}><w:pPr/></w:pPrChange>"#);
    let text = p(&format!("<w:pPr>{format}</w:pPr>{}", run(&look, "Bold")));
    for is_tracking in [false, true] {
        let (source, before) = open(&text);
        let mut doc = before.clone();
        doc.props.track_changes = is_tracking;
        doc.split_paragraph(StoryId::Main, Position::new(0, 2));
        let saved = patched(&source, &doc, 0).unwrap().into_owned();
        numbered_apart(&saved, 4 + usize::from(is_tracking));
        let edited = source.edited(saved, &doc);
        assert!(patched(&edited, &before, 0).unwrap() == source.bytes());

        let (source, mut doc) = open(&text);
        doc.props.track_changes = is_tracking;
        let plain = quill_core::props::CharProps::default();
        doc.insert_text(StoryId::Main, Position::new(0, 2), "X", plain);
        let saved = patched(&source, &doc, 0).unwrap().into_owned();
        numbered_apart(&saved, 3 + usize::from(is_tracking));
    }
}

/// The main text of `saved` has `count` tracked changes, and no two have the
/// same number.
fn numbered_apart(saved: &[u8], count: usize) {
    let all = changes(saved, MAIN);
    let ids: std::collections::HashSet<_> = all.iter().map(|(_, id, _)| id).collect();
    assert_eq!((all.len(), ids.len()), (count, count), "{all:?}");
}

/// Changes of another author: text goes on in them, and they stay but where
/// something changed.
#[test]
fn changes_that_are_there_stay() {
    let by = r#"w:author="Ada" w:date="2026-10-23T10:00:00Z""#;
    let ins = |id: u32, runs: &str| format!(r#"<w:ins w:id="{id}" {by}>{runs}</w:ins>"#);
    let del = format!(r#"<w:del w:id="8" {by}><w:r><w:delText>old</w:delText></w:r></w:del>"#);
    let from = |a: &str, b: &str| p(&format!("{}{del}{}", ins(7, a), run("", b)));
    let start = from(&run("", "Added"), "Text");

    // With tracking off, the words beside them change as others do.
    let (source, before) = open(&start);
    let mut doc = before.clone();
    insert(&mut doc, 0, "AddedoldText".len(), "s");
    check(&source, (&before, &doc), &from(&run("", "Added"), "Texts"));

    // What another added and is deleted is both.
    let (source, before, mut doc) = tracked(&start);
    delete(&mut doc, (0, 1), (0, 3));
    let inside = [
        part_of("", "A"),
        gone(&part_of("", "dd")),
        part_of("", "ed"),
    ];
    check(&source, (&before, &doc), &from(&inside.concat(), "Text"));

    // New text in the middle divides it. The rest has a number of its own.
    let (source, before, mut doc) = tracked(&start);
    insert(&mut doc, 0, 3, "X");
    let to = [
        ins(7, &part_of("", "Add")),
        new(&part_of("", "X")),
        ins(10, &part_of("", "ed")),
        del.clone(),
        run("", "Text"),
    ];
    check(&source, (&before, &doc), &p(&to.concat()));

    // Rejecting them leaves nothing of them.
    let (source, before) = open(&start);
    let mut doc = before.clone();
    let end = Position::new(0, doc.main.paras[0].text.len());
    doc.reject_changes(StoryId::Main, Position::new(0, 0), end);
    assert_eq!(doc.main.paras[0].text, "oldText");
    let to = p(&format!("{}{}", run("", "old"), run("", "Text")));
    check(&source, (&before, &doc), &to);
}

#[test]
fn a_page_number_can_come_and_go_as_a_change() {
    let from = p(&run("", "Page here"));
    let (source, before, mut doc) = tracked(&from);
    insert(&mut doc, 0, 5, &chars::FIELD_PAGE.to_string());
    let saved = patched(&source, &doc, 0).unwrap().into_owned();
    let is = body(&saved);
    assert_eq!(is.matches("<w:ins>").count(), 1, "{is}");
    check(&source, (&before, &doc), &is);

    let mut other = docx::read(&saved).unwrap();
    other.keep_in_bounds();
    let source = DocxSource::new(saved);
    source.identify(&mut other);
    other.author = "Bob".into();
    let before = other.clone();
    let end = 5 + chars::FIELD_PAGE.len_utf8();
    delete(&mut other, (0, 5), (0, end));
    let saved = patched(&source, &other, 0).unwrap().into_owned();
    let is = part(&saved, MAIN);
    assert!(
        is.contains("<w:delInstrText") && !is.contains("<w:instrText"),
        "{is}"
    );
    let edited = source.edited(saved, &other);
    let undone = patched(&edited, &before, 0).unwrap();
    assert!(undone == source.bytes());
}

/// Where Word noted that a page began goes with the text after it.
#[test]
fn what_is_no_text_goes_with_the_text_beside_it() {
    let note = "<w:lastRenderedPageBreak/>";
    let from = p(&format!("<w:r>{note}<w:t>One two</w:t><w:tab/></w:r>"));
    let (source, before, mut doc) = tracked(&from);
    delete(&mut doc, (0, 0), (0, 3));
    let one = format!(r#"<w:r>{note}<w:delText xml:space="preserve">One</w:delText></w:r>"#);
    let rest = r#"<w:r><w:t xml:space="preserve"> two</w:t><w:tab/></w:r>"#;
    let to = p(&format!("<w:del>{one}</w:del>{rest}"));
    check(&source, (&before, &doc), &to);
}

/// What another author did to a format stays, also where that changes again.
#[test]
fn a_format_that_was_tracked_can_change_again() {
    let was = r#"<w:rPrChange w:id="5" w:author="A"><w:rPr><w:i/></w:rPr></w:rPrChange>"#;
    let from = p(&run(was, "One two"));
    let (source, before) = open(&from);
    let mut doc = before.clone();
    bold(&mut doc, 0, 0..7, true);
    let to = p(&run(&format!("<w:b/><w:bCs/>{was}"), "One two"));
    check(&source, (&before, &doc), &to);

    let (source, before, mut doc) = tracked(&from);
    bold(&mut doc, 0, 0..7, true);
    let mine = was.replace(r#" w:id="5" w:author="A""#, "");
    let to = p(&run(&format!("<w:b/><w:bCs/>{mine}"), "One two"));
    check(&source, (&before, &doc), &to);
}

#[test]
fn track_changes_alone_is_a_setting() {
    let (source, before, doc) = tracked(fixtures::RICH);
    let saved = patched(&source, &doc, 0).unwrap().into_owned();
    assert_eq!(part(&saved, MAIN), part(source.bytes(), MAIN));
    let settings = part(&saved, SETTINGS);
    let was = part(source.bytes(), SETTINGS);
    assert_eq!(settings.replacen("<w:trackRevisions/>", "", 1), was);
    let edited = source.edited(saved, &doc);
    assert!(patched(&edited, &before, 0).unwrap() == source.bytes());

    // Some programs begin a part with a byte order mark.
    let zip = zip::Archive::open(source.bytes()).unwrap();
    let mut out = zip::Writer::new(0);
    for name in zip.names() {
        let mark: &[u8] = if name == SETTINGS {
            b"\xEF\xBB\xBF"
        } else {
            b""
        };
        out.add(name, &[mark, &zip.read(name).unwrap().unwrap()].concat());
    }
    let marked = DocxSource::new(out.finish());
    let saved = patched(&marked, &doc, 0).unwrap();
    assert_eq!(part(&saved, SETTINGS), format!("\u{feff}{settings}"));
}

/// `bytes` with `settings` in place of its own; none if that is empty.
fn with_settings(bytes: &[u8], settings: &str) -> Vec<u8> {
    let zip = zip::Archive::open(bytes).unwrap();
    let mut out = zip::Writer::new(0);
    for name in zip.names() {
        let own = zip.read(name).unwrap().unwrap();
        let text = || String::from_utf8(own.clone()).unwrap();
        let line = |text: String| {
            let entries = text.split_inclusive("/>");
            let left = entries.filter(|entry| !entry.contains("settings.xml"));
            left.collect::<String>().into_bytes()
        };
        match name {
            SETTINGS if settings.is_empty() => {}
            SETTINGS => out.add(name, settings.as_bytes()),
            _ if settings.is_empty() && !name.ends_with("document.xml") => {
                out.add(name, &line(text()));
            }
            _ => out.add(name, &own),
        }
    }
    out.finish()
}

/// Tracking goes on, off and on again, in a file whose setting another program
/// put more on, one with no settings in it, and one that has no such part.
#[test]
fn the_setting_keeps_what_others_put_on_it() {
    const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let root = |inside: &str| format!(r#"<w:settings xmlns:w="{W}">{inside}</w:settings>"#);
    let kept = |val: &str| {
        root(&format!(
            r#"<w:zoom w:percent="90"/><w:trackRevisions xmlns:q="urn:q" q:metadata="keep" w:val="{val}"/><w:rsids/>"#
        ))
    };
    let plain = root("<w:trackRevisions/>");
    let made = format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>{plain}"#);
    for (from, on, off) in [
        (kept("0"), kept("1"), kept("0")),
        (format!(r#"<w:settings xmlns:w="{W}"/>"#), plain, root("")),
        (
            String::new(),
            made.clone(),
            made.replace("<w:trackRevisions/>", ""),
        ),
    ] {
        let bytes = with_settings(&fixtures::package(fixtures::PLAIN), &from);
        let mut before = docx::read(&bytes).unwrap();
        before.keep_in_bounds();
        assert!(!before.props.track_changes);
        let mut source = DocxSource::new(bytes);
        source.identify(&mut before);
        let first = source.bytes().to_vec();
        let mut doc = before.clone();
        doc.author = "Me".into();
        for (step, is) in [(true, &on), (false, &off), (true, &on)] {
            doc.props.track_changes = step;
            // Not the same as any earlier state.
            let end = doc.main.paras[0].text.len();
            insert(&mut doc, 0, end, "!");
            let saved = patched(&source, &doc, 0).unwrap().into_owned();
            assert_eq!(part(&saved, SETTINGS), *is);
            assert_eq!(docx::read(&saved).unwrap().props.track_changes, step);
            let (was, now) = (
                zip::Archive::open(source.bytes()),
                zip::Archive::open(&saved),
            );
            let (was, now) = (was.unwrap(), now.unwrap());
            for name in was.names().filter(|name| ![MAIN, SETTINGS].contains(name)) {
                let is_new = from.is_empty() && !was.names().any(|name| name == SETTINGS);
                if !is_new {
                    assert!(was.read(name).unwrap() == now.read(name).unwrap(), "{name}");
                }
            }
            source = source.edited(saved, &doc);
        }
        assert!(patched(&source, &before, 0).unwrap() == first);
    }
}

#[test]
fn moves_and_changes_in_fields_are_refused() {
    let moved = format!(
        r#"<w:moveFrom w:id="1" w:author="A">{}</w:moveFrom>"#,
        run("", "gone")
    );
    let (source, _, mut doc) = tracked(&p(&format!("{moved}{}", run("", "Text"))));
    insert(&mut doc, 0, 8, "s");
    let refused = Uncovered::Text(0, Unmapped::Tracked);
    assert_eq!(patched(&source, &doc, 0), Err(refused));
}

/// Two readings of a file can number its fonts in another order. The look
/// from before a tracked change is numbered with the rest.
#[test]
fn the_old_look_of_a_change_keeps_its_font() {
    let (_, mut doc) = open(&p(&run("", "One two")));
    let (old, new) = (doc.font_id("Old Font"), doc.font_id("New Font"));
    let end = Position::new(0, 7);
    let mut look = doc.main.paras[0].chp_at(0);
    look.font = new;
    let mut was = look;
    was.font = old;
    look.rev = quill_core::revision::intern(quill_core::revision::Revision {
        formatted: Some((quill_core::revision::Stamp::new("A", ""), was)),
        ..Default::default()
    });
    doc.format_chars(StoryId::Main, Position::new(0, 0), end, |c| *c = look);
    let rev = quill_core::revision::get(doc.main.paras[0].chp_at(0).rev).unwrap();
    assert_eq!(rev.formatted.as_ref().unwrap().1.font, old);
    let mut names = doc.fonts.clone();
    names.reverse();
    doc.number_fonts_as(&names);
    let now = doc.main.paras[0].chp_at(0);
    let rev = quill_core::revision::get(now.rev).unwrap();
    let (_, was) = rev.formatted.as_ref().unwrap();
    assert_eq!(doc.fonts[usize::from(now.font)], "New Font");
    assert_eq!(doc.fonts[usize::from(was.font)], "Old Font");
}
