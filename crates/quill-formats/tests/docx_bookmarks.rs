//! What is in a bookmark, in every story of a file, when the document says the
//! edges of those itself (`quill_core::bookmark`). The file is read here by the
//! tags in it, not as a save reads it.

#[allow(dead_code)]
#[path = "support/letters.rs"]
mod letters;

use letters::{HOMES, Home, MAIN, edit, file, find, open, open_followed, parts};
use quill_core::{Document, Position, Selection, StoryId};
use quill_formats::docx::patch::patched;
use quill_formats::docx::source::DocxSource;
use quill_formats::{docx, zip};
use std::collections::BTreeMap;

/// A step of a program. Places are bytes of the text of the first paragraph.
#[derive(Clone, Copy, Debug)]
enum Do {
    /// Put text in place of what is from one place to another.
    Over(usize, usize, &'static str),
    Split(usize),
    /// Delete from a place to one in the paragraph after.
    Join(usize, usize),
    Undo,
    Redo,
    Save,
}
use Do::{Join, Over, Redo, Save, Split, Undo};

/// Runs with the text of `shown`: `[` and `]` are the edges of one bookmark, and
/// `(` and `)` those of another. Each stretch between is a run.
fn spelled(shown: &str) -> String {
    let mut out = String::new();
    let mut rest = shown;
    while let Some(c) = rest.chars().next() {
        let tag = match c {
            '[' => r#"<w:bookmarkStart w:id="4" w:name="One"/>"#,
            ']' => r#"<w:bookmarkEnd w:id="4"/>"#,
            '(' => r#"<w:bookmarkStart w:name="Two" w:id="12"/>"#,
            ')' => r#"<w:bookmarkEnd w:id="12"/>"#,
            _ => "",
        };
        out += tag;
        let end = match tag {
            "" => rest.find(['[', ']', '(', ')']).unwrap_or(rest.len()),
            _ => 1,
        };
        if tag.is_empty() {
            out += &format!("<w:r><w:t>{}</w:t></w:r>", &rest[..end]);
        }
        rest = &rest[end..];
    }
    out
}

/// The paragraphs of `xml` from the first with a bookmark to the last, as
/// `spelled` takes them, with `|` between.
fn shown(xml: &str) -> String {
    let first = xml.find("<w:bookmark").expect("the bookmarks stay");
    let start = xml[..first].rfind("<w:p>").unwrap();
    let last = xml.rfind("<w:bookmark").unwrap();
    let end = last + xml[last..].find("</w:p>").unwrap();
    let mut out = String::new();
    for tag in xml[start..end].split('<').skip(2) {
        let (name, text) = tag.split_once('>').unwrap();
        match name.trim_end_matches('/') {
            r#"w:bookmarkStart w:id="4" w:name="One""# => out.push('['),
            r#"w:bookmarkEnd w:id="4""# => out.push(']'),
            r#"w:bookmarkStart w:name="Two" w:id="12""# => out.push('('),
            r#"w:bookmarkEnd w:id="12""# => out.push(')'),
            "w:p" => out.push('|'),
            name if name == "w:t" || name.starts_with("w:t ") => out += text,
            name => assert!(!name.contains("bookmark"), "{name}"),
        }
    }
    // The space after the mark of a note.
    out.trim_start().to_string()
}

fn run(doc: &mut Document, (story, start): (StoryId, Position), step: Do) {
    let at = |offset| Position::new(start.para, start.offset + offset);
    let caret = Selection::caret(at(0));
    match step {
        Over(from, to, text) => edit(doc, story, at(from), (to - from, text)),
        Split(offset) => {
            doc.begin("Edit", caret);
            doc.split_paragraph(story, at(offset));
            doc.commit(caret);
        }
        Join(from, to) => {
            doc.begin("Edit", caret);
            doc.delete(story, at(from), Position::new(start.para + 1, to));
            doc.commit(caret);
        }
        Undo => drop(doc.undo().unwrap()),
        Redo => drop(doc.redo().unwrap()),
        Save => {}
    }
}

fn save(source: &DocxSource, doc: &Document) -> DocxSource {
    let saved = patched(source, doc, 0).unwrap().into_owned();
    source.edited(saved, doc)
}

/// The part that `parts` leaves out, byte for byte.
fn times(bytes: &[u8]) -> Vec<u8> {
    let zip = zip::Archive::open(bytes).unwrap();
    zip.read("docProps/core.xml").unwrap().unwrap()
}

/// What the file has after `steps`, saved where they say and at the end, or else
/// after each.
fn result(
    (bytes, home): (Vec<u8>, Home),
    from: &str,
    steps: &[Do],
    always: bool,
) -> BTreeMap<String, String> {
    let (story, _) = home;
    let was = parts(&bytes);
    let times_were = times(&bytes);
    let (mut source, mut doc) = open_followed(bytes);
    let plain = from.replace(['[', ']', '(', ')'], "");
    let start = find(&doc, story, &plain);
    for step in steps {
        run(&mut doc, (story, start), *step);
        if always || matches!(step, Save) {
            source = save(&source, &doc);
        }
    }
    source = save(&source, &doc);
    let is = parts(source.bytes());
    for (name, xml) in &is {
        assert!(name == home.1 || *xml == was[name], "{name} is as it was");
    }
    assert_eq!(is.len(), was.len());
    assert!(times(source.bytes()) == times_were);
    // It can be opened again so, with as many bookmarks.
    let back = docx::read(source.bytes()).unwrap();
    let texts = |doc: &Document| -> Vec<String> {
        let paras = &doc.story(story).paras;
        paras.iter().map(|p| p.text.clone()).collect()
    };
    assert_eq!(texts(&back), texts(&doc));
    is
}

/// `file` with its header a footer.
fn with_footer(letters: &str) -> Vec<u8> {
    let bytes = file("word/header1.xml", letters);
    let zip = zip::Archive::open(&bytes).unwrap();
    let mut out = zip::Writer::new(0);
    for name in zip.names() {
        let xml = String::from_utf8(zip.read(name).unwrap().unwrap()).unwrap();
        // The margins of a page have a number for each.
        let around = xml.split(" w:header=");
        let around = around.map(|xml| xml.replace("header", "footer"));
        let xml = around.collect::<Vec<_>>().join(" w:header=");
        let xml = xml.replace("w:hdr", "w:ftr");
        out.add(&name.replace("header", "footer"), xml.as_bytes());
    }
    out.finish()
}

/// `steps` on `from` in every story, however often they are saved.
#[track_caller]
fn check(from: &str, steps: &[Do], want: &str) {
    let footer = (StoryId::Footer, "word/footer1.xml");
    for home in HOMES.into_iter().chain([footer]) {
        let bytes = || match home == footer {
            true => with_footer(&spelled(from)),
            false => file(home.1, &spelled(from)),
        };
        for always in [false, true] {
            let is = result((bytes(), home), from, steps, always);
            let context = format!("{} {from} {steps:?} always {always}", home.1);
            assert_eq!(shown(&is[home.1]), want, "{context}");
        }
    }
}

#[test]
fn text_typed_at_an_edge_is_in_what_begins_there() {
    check("x[AA]A.", &[Over(1, 1, "A")], "x[AAA]A.");
    check("x[AA]A.", &[Over(3, 3, "A")], "x[AA]AA.");
    check("x[AA]A.", &[Over(2, 2, "A")], "x[AAA]A.");
    // At the start of a paragraph it is in what begins there.
    check("x[é]é.", &[Over(1, 3, ""), Save, Over(1, 1, "é")], "xé[]é.");
}

#[test]
fn text_in_place_of_the_words_of_a_bookmark_is_in_it() {
    check("x[AA]A.", &[Over(1, 3, "A")], "x[A]A.");
    check("x[éü]é.", &[Over(1, 5, "ß")], "x[ß]é.");
    check(
        "x[éü]é.",
        &[Over(3, 5, "é"), Save, Over(1, 3, "")],
        "x[é]é.",
    );
    check("x[AA]A.", &[Over(1, 3, "AA")], "x[AA]A.");
}

/// The bookmark lost its words in a step of its own, so what is typed in their
/// place later is as new as text anywhere else.
#[test]
fn letters_typed_again_do_not_go_back_into_a_bookmark() {
    check("x[A]A.", &[Over(1, 2, ""), Over(1, 1, "A")], "xA[]A.");
    check("x[A]A.", &[Over(1, 2, ""), Undo], "x[A]A.");
    check("x[A]A.", &[Over(1, 2, ""), Save, Undo], "x[A]A.");
    let again = [Over(1, 2, ""), Save, Undo, Redo, Over(1, 1, "A"), Save];
    check("x[A]A.", &again, "xA[]A.");
}

#[test]
fn what_undo_brings_back_is_where_it_was() {
    let steps = |save: Do| [Over(1, 2, ""), save, Undo, Over(3, 4, "")];
    check("x[AA]AA.", &steps(Save), "x[AA]A.");
    let steps = [Over(1, 3, ""), Save, Undo, Save, Over(2, 3, "A"), Undo];
    check("x[AA]AA.", &steps, "x[AA]AA.");
    let steps = [Over(0, 5, "n"), Save, Undo, Over(1, 2, "")];
    check("x[AA]AA.", &steps, "x[A]AA.");
}

#[test]
fn bookmarks_that_cross_or_hold_each_other() {
    check("x[A(A]A)A.", &[Over(2, 3, "")], "x[A(]A)A.");
    check("x[A(A]A)A.", &[Over(2, 3, "A")], "x[A(A]A)A.");
    let undone = [Over(2, 3, ""), Save, Undo, Over(1, 2, "")];
    check("x[A(A]A)A.", &undone, "x[(A]A)A.");
    check("x[A(A)A]A.", &undone, "x[(A)A]A.");
    check("x[A(A)A]A.", &[Over(1, 4, "A")], "x[A()]A.");
}

/// A save must keep the order of tags that are in one place.
#[test]
fn bookmarks_with_nothing_in_them_keep_their_order() {
    check("x[A](A)y.", &[Over(1, 3, "")], "x[]()y.");
    let undone = [Over(1, 3, ""), Save, Undo, Over(1, 2, "")];
    check("x[A](A)y.", &undone, "x[](A)y.");
}

#[test]
fn a_bookmark_goes_over_a_new_paragraph_and_back() {
    check("x[AA]A.", &[Split(2)], "x[A|A]A.");
    check("x[AA]A.", &[Split(2), Undo], "x[AA]A.");
    check("x[AA]A.", &[Split(2), Join(2, 0)], "x[AA]A.");
    check("x[AA]A.", &[Split(2), Join(2, 1)], "x[A]A.");
}

/// What `spelled` takes with paragraphs between `|`, for a part of a file.
fn over_paragraphs(shown: &str) -> String {
    shown
        .split('|')
        .map(spelled)
        .collect::<Vec<_>>()
        .join("</w:p><w:p>")
}

/// `steps` on the first paragraph of `from`, which is all of the main text, a header,
/// or a note.
#[track_caller]
fn check_over(from: &str, steps: &[Do], want: &str) {
    for home in HOMES {
        for always in [false, true] {
            let bytes = file(home.1, &over_paragraphs(from));
            let is = result(
                (bytes, home),
                from.split('|').next().unwrap(),
                steps,
                always,
            );
            let context = format!("{} {from} {steps:?} always {always}", home.1);
            assert_eq!(shown(&is[home.1]), want, "{context}");
        }
    }
}

#[test]
fn a_bookmark_over_paragraphs_is_followed() {
    for home in HOMES {
        let (_, doc) = open_followed(file(home.1, &over_paragraphs("x[AA|Bb|C]c.")));
        let ids = doc.bookmarks_in_text();
        assert_eq!(ids.len(), 1, "{}", home.1);
    }
    check_over("x[AA|C]c.", &[Over(1, 1, "A")], "x[AAA|C]c.");
    check_over("x[AA|C]c.", &[Over(1, 3, "A")], "x[A|C]c.");
    check_over("x[AA|C]c.", &[Over(3, 3, "A")], "x[AAA|C]c.");
    check_over("x[AA|C]c.", &[Over(1, 3, ""), Save, Undo], "x[AA|C]c.");
    // Joined to the paragraph it ends in, and that divided again.
    check_over("x[AA|C]c.", &[Join(3, 0)], "x[AAC]c.");
    check_over("x[AA|C]c.", &[Join(2, 1)], "x[A]c.");
    check_over("x[AA|C]c.", &[Join(3, 0), Undo], "x[AA|C]c.");
    check_over("x[AA|C]c.", &[Join(3, 0), Save, Undo], "x[AA|C]c.");
    check_over("x[AA|C]c.", &[Split(2)], "x[A|A|C]c.");
    // Others that end or begin where it goes on.
    check_over("x[A(A|C]c)c.", &[Over(2, 2, "n")], "x[A(nA|C]c)c.");
    check_over("x[(A)A|]Cc.", &[Over(2, 2, "n")], "x[(A)nA|]Cc.");
    // Paragraphs with nothing in them, and letters of more than one byte.
    let long = "x[\u{e9}A||(|\u{1f642}]c)c.";
    let is = "x[\u{e9}\u{e9}A||(|\u{1f642}]c)c.";
    check_over(long, &[Over(3, 3, "\u{e9}")], is);
    check_over(long, &[Over(3, 3, "\u{e9}"), Undo, Save, Redo], is);
    check_over(long, &[Split(3), Save, Join(3, 0)], long);
    check_over(long, &[Join(4, 0)], "x[\u{e9}A|(|\u{1f642}]c)c.");
}

/// A tag between two paragraphs is at the start of the second. One that is before a
/// table, or after all paragraphs, is at no text.
#[test]
fn tags_between_paragraphs_are_at_the_start_of_the_next() {
    let (start, end) = (spelled("["), spelled("]"));
    let p = |inside: &str| format!("<w:p>{inside}</w:p>");
    let table = format!("<w:tbl><w:tr><w:tc>{}</w:tc></w:tr></w:tbl>", p(""));
    let all = [
        (p("") + &start + &p(&(spelled("Ada") + &end)), 1),
        (p("") + &start + &p(&spelled("Ada")) + &end + &p(""), 1),
        (p("") + &start + &table + &p(&(spelled("Ada") + &end)), 0),
        (p(&(start + &spelled("Ada"))) + &end + &table, 0),
    ];
    for (body, count) in all {
        let bytes = file(MAIN, "<w:r><w:t>First</w:t></w:r>");
        let zip = zip::Archive::open(&bytes).unwrap();
        let mut out = zip::Writer::new(0);
        for part in zip.names() {
            let xml = String::from_utf8(zip.read(part).unwrap().unwrap()).unwrap();
            let xml = xml.replacen("<w:body>", &format!("<w:body>{body}"), 1);
            out.add(part, xml.as_bytes());
        }
        let bytes = out.finish();
        let was = parts(&bytes);
        let mut doc = docx::read(&bytes).unwrap();
        doc.keep_in_bounds();
        let source = DocxSource::new(bytes);
        assert_eq!(source.identify_with_bookmarks(&mut doc), count, "{body}");
        let at = find(&doc, StoryId::Main, "Ada");
        let edges = doc.main.paras[at.para].bookmarks.all();
        assert_eq!(edges.first().map(|edge| edge.at), (count == 1).then_some(0));
        edit(&mut doc, StoryId::Main, at, (0, "n"));
        let is = parts(save(&source, &doc).bytes());
        assert_eq!(is[MAIN].replacen(">nAda<", ">Ada<", 1), was[MAIN], "{body}");
    }
}

/// The paragraph after the bookmark has a link, which is then in the one with it.
#[test]
fn a_paragraph_with_a_link_can_be_joined_to_a_bookmark() {
    let link = r#"<w:hyperlink w:anchor="One"><w:r><w:t>there</w:t></w:r></w:hyperlink>"#;
    for home in HOMES {
        let bytes = file(home.1, &(over_paragraphs("x[Ada]|See") + link));
        let is = result(
            (bytes, home),
            "xAda",
            &[Join(4, 0), Save, Over(2, 2, "n")],
            false,
        );
        assert_eq!(shown(&is[home.1]), "x[Anda]Seethere", "{}", home.1);
    }
}

/// `(` has a number with a zero before it, so that one is not followed. The other is.
#[test]
fn a_clear_bookmark_beside_an_unclear_one_is_followed() {
    let odd = |xml: String| xml.replace(r#"w:id="12""#, r#"w:id="012""#);
    let all: &[(&str, &[Do], &str)] = &[
        ("x[A(A]A)A.", &[Over(2, 2, "n")], "x[A(nA]A)A."),
        ("x[A(A]A)A.", &[Over(1, 1, "n")], "x[nA(A]A)A."),
        ("x[A(A]A)A.", &[Over(3, 3, "n")], "x[A(A]nA)A."),
        ("x[A](A)y.", &[Over(1, 2, "n")], "x[n](A)y."),
        ("x[A](A)y.", &[Over(1, 2, "")], "x[](A)y."),
        ("x[AA|C(]c)c.", &[Over(2, 2, "n")], "x[AnA|C(]c)c."),
        ("(x[AA|C]c)c.", &[Join(3, 0)], "(x[AAC]c)c."),
    ];
    for home in HOMES {
        for (from, steps, want) in all {
            for always in [false, true] {
                let bytes = file(home.1, &odd(over_paragraphs(from)));
                let (_, doc) = open_followed(bytes.clone());
                assert_eq!(doc.bookmarks_in_text().len(), 1, "{from}");
                let first = from.split('|').next().unwrap();
                let is = result((bytes, home), first, steps, always);
                let is = is[home.1].replace(r#"w:id="012""#, r#"w:id="12""#);
                let context = format!("{} {from} {steps:?} always {always}", home.1);
                assert_eq!(shown(&is), *want, "{context}");
            }
        }
    }
}

/// Files with something more to a bookmark than the document can say.
#[test]
fn what_is_not_clear_is_not_followed() {
    let marked = |start: &str, inside: &str, more: &str| {
        format!(
            r#"<w:bookmarkStart {start}/>{inside}<w:bookmarkEnd w:id="4"/>{more}<w:r><w:t>A.</w:t></w:r>"#
        )
    };
    let run = "<w:r><w:t>AA</w:t></w:r>";
    let link = format!(r#"<w:hyperlink w:anchor="One">{run}</w:hyperlink>"#);
    let tracked = format!(
        r#"<w:hyperlink w:anchor="One"><w:ins w:id="7" w:author="a">{run}</w:ins></w:hyperlink>"#
    );
    let plain = r#"w:id="4" w:name="One""#;
    let all = [
        // A table column, no name, a name with a reference in it.
        marked(
            r#"w:id="4" w:name="One" w:colFirst="0" w:colLast="1""#,
            run,
            "",
        ),
        marked(r#"w:id="4""#, run, ""),
        marked(r#"w:id="4" w:name="A&amp;B""#, run, ""),
        // Something else divides the text.
        marked(plain, &link, ""),
        marked(plain, &tracked, ""),
        // Its number or name is there twice.
        marked(plain, run, &spelled("[A]").replace("One", "Other")),
        marked(plain, run, &spelled("(A)").replace("Two", "one")),
        // One edge is not there, or they are the wrong way round.
        format!(r#"{run}<w:bookmarkEnd w:id="4"/>"#),
        format!(r#"<w:bookmarkStart {plain}/>{run}"#),
        format!(r#"<w:bookmarkEnd w:id="4"/>{run}<w:bookmarkStart {plain}/>"#),
    ];
    for home in HOMES {
        for xml in &all {
            let bytes = file(home.1, xml);
            let mut doc = docx::read(&bytes).unwrap();
            doc.keep_in_bounds();
            let source = DocxSource::new(bytes.clone());
            assert_eq!(source.identify_with_bookmarks(&mut doc), 0, "{xml}");
            // What it does then is what it does without.
            let (plain, mut other) = open(bytes);
            for doc in [&mut doc, &mut other] {
                let last = doc
                    .story(home.0)
                    .paras
                    .iter()
                    .rposition(|p| p.text.ends_with("A."));
                if let Some(para) = last {
                    let end = doc.story(home.0).paras[para].len();
                    edit(doc, home.0, Position::new(para, end), (0, "n"));
                }
            }
            let (one, two) = (patched(&source, &doc, 0), patched(&plain, &other, 0));
            assert_eq!(one, two, "{xml}");
        }
    }
}

/// A bookmark with the same name in another part, even one the document says
/// nothing of, makes both unclear. One with the same number there does not.
#[test]
fn names_are_of_the_whole_file_and_numbers_of_a_part() {
    let bytes = file("word/footnotes.xml", &spelled("x[AA]A."));
    let zip = zip::Archive::open(&bytes).unwrap();
    for (name, want) in [("ONE", 0), ("Else", 2)] {
        let more = spelled("[A]").replace("One", name);
        let mut out = zip::Writer::new(0);
        for part in zip.names() {
            let xml = String::from_utf8(zip.read(part).unwrap().unwrap()).unwrap();
            let xml = match part {
                "word/endnotes.xml" => {
                    xml.replace("<w:r><w:t>Other.", &format!("{more}<w:r><w:t>Other."))
                }
                _ => xml,
            };
            out.add(part, xml.as_bytes());
        }
        let bytes = out.finish();
        let was = parts(&bytes);
        assert!(was["word/endnotes.xml"].contains(name));
        let mut doc = docx::read(&bytes).unwrap();
        doc.keep_in_bounds();
        let source = DocxSource::new(bytes);
        assert_eq!(source.identify_with_bookmarks(&mut doc), want, "{name}");
        if want == 0 {
            continue;
        }
        // Both notes are numbered 4, and both bookmarks.
        let start = find(&doc, StoryId::Notes, "xAAA.");
        let at = Position::new(start.para, start.offset + 1);
        edit(&mut doc, StoryId::Notes, at, (1, ""));
        let source = save(&source, &doc);
        doc.undo().unwrap();
        edit(
            &mut doc,
            StoryId::Notes,
            Position::new(at.para, at.offset + 2),
            (1, ""),
        );
        let is = parts(save(&source, &doc).bytes());
        assert_eq!(shown(&is["word/footnotes.xml"]), "x[AA].");
        for part in ["word/endnotes.xml", "word/header1.xml", MAIN] {
            assert_eq!(is[part], was[part]);
        }
    }
}
