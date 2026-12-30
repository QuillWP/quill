//! What a person does in the window, saved into the .docx it came from:
//! typing is written there, and anything the file would not get is refused.

#[path = "../../quill-formats/tests/support/docx_audit.rs"]
mod fixtures;

use quill_base::commands::Cmd;
use quill_core::{Position, Selection};
use quill_formats::docx::patch::{Uncovered, patched};
use quill_formats::docx::source::{DocxSource, Unmapped};
use quill_formats::{docx, zip};
use quill_view::docview::{Clipboard, DocView};
use std::borrow::Cow;

struct Window {
    view: DocView,
    source: DocxSource,
    clip: Clipboard,
}

impl Window {
    fn open(body: &str) -> Window {
        Window::open_bytes(fixtures::package(body))
    }

    fn open_bytes(bytes: Vec<u8>) -> Window {
        let mut doc = docx::read(&bytes).unwrap();
        doc.keep_in_bounds();
        let source = DocxSource::new(bytes);
        source.identify(&mut doc);
        let mut window = Window {
            view: DocView::new(doc, "Test.docx".into()),
            source,
            clip: Clipboard::without_system(),
        };
        window.caret(0, 5);
        window
    }

    fn caret(&mut self, para: usize, offset: usize) {
        self.select((para, offset), (para, offset));
    }

    fn select(&mut self, from: (usize, usize), to: (usize, usize)) {
        let at = |(para, offset)| Position::new(para, offset);
        self.view.set_selection(Selection::new(at(from), at(to)));
    }

    fn keys(&mut self, text: &str) {
        for c in text.chars() {
            self.view.type_text(&c.to_string());
        }
    }

    fn run(&mut self, cmd: Cmd) {
        self.view.exec(cmd, false, &mut self.clip);
    }

    fn save(&mut self) -> Result<Cow<'_, [u8]>, Uncovered> {
        // Save notes the view first.
        self.view.doc.props.view = Some(self.view.current_view());
        patched(&self.source, &self.view.doc, 0)
    }

    /// The first paragraph as the saved file spells it, once the rest of
    /// the main part is known to be the source's.
    fn saved(&mut self) -> String {
        const MAIN: &str = "word/document.xml";
        let read = |bytes: &[u8]| {
            let zip = zip::Archive::open(bytes).unwrap();
            String::from_utf8(zip.read(MAIN).unwrap().unwrap()).unwrap()
        };
        let source = read(self.source.bytes());
        let saved = read(&self.save().unwrap());
        let (before, after) = source.split_once(fixtures::PLAIN).unwrap();
        saved
            .strip_prefix(before)
            .and_then(|rest| rest.strip_suffix(after))
            .expect("only the first paragraph changed")
            .to_string()
    }
}

#[test]
fn typing_correcting_and_undoing_are_written_as_text() {
    let mut w = Window::open(fixtures::RICH);
    w.keys("! It's \"on\"");
    assert_eq!(
        w.saved(),
        "<w:p><w:r><w:t>First! It\u{2019}s \u{201c}on\u{201d}</w:t></w:r></w:p>"
    );
    w.run(Cmd::Backspace);
    w.keys(". then");
    // The capital is a step of its own; either way it is only text.
    let typed = w.view.doc.main.paras[0].text.clone();
    assert!(w.saved().contains(&typed));
    while w.view.can_undo() {
        w.run(Cmd::Undo);
    }
    assert!(matches!(w.save(), Ok(Cow::Borrowed(_))));
    while w.view.can_redo() {
        w.run(Cmd::Redo);
    }
    assert_eq!(w.view.doc.main.paras[0].text, typed);
    assert!(w.saved().contains(&typed));
}

/// Changing how the document is looked at is not an edit.
#[test]
fn another_view_does_not_stand_in_the_way() {
    let mut w = Window::open(fixtures::PLAIN);
    w.view.set_view(Cmd::OutlineView);
    assert!(matches!(w.save(), Ok(Cow::Borrowed(_))));
    w.view.set_view(Cmd::NormalView);
    w.caret(0, 5);
    w.keys("!");
    assert_eq!(w.saved(), fixtures::PLAIN.replace("First", "First!"));
}

/// The text of a plain field of a form is typed in, and Undo takes it back.
#[test]
fn a_field_of_a_form_is_filled_in() {
    let main = |bytes: &[u8]| {
        let zip = zip::Archive::open(bytes).unwrap();
        String::from_utf8(zip.read("word/document.xml").unwrap().unwrap()).unwrap()
    };
    let mut w = Window::open(fixtures::RICH);
    let first = main(w.source.bytes());
    w.caret(2, 4);
    w.keys("x&");
    let filled = first.replace(">Editable<", ">Editx&amp;able<");
    assert_eq!(main(&w.save().unwrap()), filled);
    w.run(Cmd::Undo);
    assert_eq!(main(&w.save().unwrap()), first);
    w.run(Cmd::Redo);
    assert_eq!(main(&w.save().unwrap()), filled);
}

#[test]
fn typing_after_another_kind_of_edit_does_not_hide_it() {
    type Edit = fn(&mut Window);
    let cases: [(&str, Uncovered, Edit); 3] = [
        (
            "a web address made a link",
            Uncovered::Other("styles"),
            |w| {
                w.keys(" www.example.com ");
            },
        ),
        (
            "text in a control that is tied to data",
            Uncovered::Text(2, Unmapped::OtherMarkup),
            |w| {
                w.caret(2, 3);
                w.keys("x");
                w.caret(0, 5);
            },
        ),
        ("joined paragraphs", Uncovered::Paragraphs, |w| {
            w.caret(1, 0);
            w.run(Cmd::Backspace);
        }),
    ];
    let bound = r#"<w:dataBinding w:xpath="/a"/><w:text/>"#;
    let body = fixtures::RICH.replace("<w:text/>", bound);
    for (label, why, edit) in cases {
        let mut w = Window::open(&body);
        edit(&mut w);
        w.keys("z");
        assert_eq!(w.save().err(), Some(why), "{label}");
        // Taking everything back makes it the file again.
        while w.view.can_undo() {
            w.run(Cmd::Undo);
        }
        assert!(matches!(w.save(), Ok(Cow::Borrowed(_))), "{label}");
    }
}

/// Typing with Track Changes on is marked. Undo takes back the typing and
/// then the command, and the file is the same again.
#[test]
fn typing_with_track_changes_on_is_marked() {
    let mut w = Window::open(fixtures::RICH);
    w.run(Cmd::TrackChanges);
    w.keys("z");
    let bytes = w.save().unwrap().into_owned();
    assert!(body(&bytes).contains("<w:ins "));
    assert!(docx::read(&bytes).unwrap().props.track_changes);
    while w.view.can_undo() {
        w.run(Cmd::Undo);
    }
    assert!(!w.view.doc.props.track_changes);
    assert!(matches!(w.save(), Ok(Cow::Borrowed(_))));
}

/// The commands for alignment, indents and spacing, with typing and Undo.
#[test]
fn paragraphs_are_aligned_indented_and_spaced() {
    const TEXT: &str = "<w:r><w:t>First</w:t></w:r></w:p>";
    for (cmd, to) in [
        (Cmd::AlignCenter, r#"<w:jc w:val="center"/>"#),
        (Cmd::AlignRight, r#"<w:jc w:val="right"/>"#),
        (Cmd::Justify, r#"<w:jc w:val="both"/>"#),
        (
            Cmd::DoubleSpace,
            r#"<w:spacing w:line="480" w:lineRule="atLeast"/>"#,
        ),
        (Cmd::Nest, r#"<w:ind w:left="720"/>"#),
        (
            Cmd::HangingIndent,
            r#"<w:ind w:left="720" w:hanging="720"/>"#,
        ),
    ] {
        let mut w = Window::open(fixtures::PLAIN);
        w.run(cmd);
        w.keys("!");
        let after = format!(
            "<w:p><w:pPr>{to}</w:pPr>{}",
            TEXT.replace("First", "First!")
        );
        assert_eq!(w.saved(), after, "{cmd:?}");
        while w.view.can_undo() {
            w.run(Cmd::Undo);
        }
        assert!(matches!(w.save(), Ok(Cow::Borrowed(_))), "{cmd:?}");
    }
}

/// The style commands, with typing in the same save, and Undo of all of it.
#[test]
fn paragraphs_get_styles_by_command() {
    for (cmd, to) in [
        (Cmd::ApplyHeading1, r#"<w:pStyle w:val="Heading1"/>"#),
        (Cmd::ApplyHeading3, r#"<w:pStyle w:val="Heading3"/>"#),
    ] {
        let mut w = Window::open(fixtures::PLAIN);
        w.run(cmd);
        w.keys("!");
        let after = format!("<w:p><w:pPr>{to}</w:pPr><w:r><w:t>First!</w:t></w:r></w:p>");
        assert_eq!(w.saved(), after, "{cmd:?}");
        w.run(Cmd::ApplyNormalStyle);
        assert_eq!(w.saved(), "<w:p><w:r><w:t>First!</w:t></w:r></w:p>");
        while w.view.can_undo() {
            w.run(Cmd::Undo);
        }
        assert!(matches!(w.save(), Ok(Cow::Borrowed(_))), "{cmd:?}");
    }
}

/// A list by its button and by typing, in the file and out of it again.
#[test]
fn lists_are_made_by_button_and_by_typing() {
    let by_button: fn(&mut Window) = |w| w.run(Cmd::Bullet);
    let by_typing: fn(&mut Window) = |w| {
        w.caret(0, 0);
        w.keys("1. ");
    };
    for make in [by_button, by_typing] {
        let mut w = Window::open(fixtures::PLAIN);
        make(&mut w);
        let saved = w.saved();
        assert!(
            saved.contains(r#"<w:numPr><w:ilvl w:val="0"/><w:numId "#),
            "{saved}"
        );
        assert!(saved.contains("<w:t>First</w:t>"), "{saved}");
        while w.view.can_undo() {
            w.run(Cmd::Undo);
        }
        assert!(matches!(w.save(), Ok(Cow::Borrowed(_))));
    }
}

/// Filling in a table: text, Return, a style and bold in its cells.
#[test]
fn the_cells_of_a_table_are_edited() {
    let cell = "<w:tc><w:p/></w:tc>";
    let row = format!("<w:tr>{cell}{cell}</w:tr>");
    let mut w = Window::open(&format!(
        "{}<w:tbl>{row}{row}</w:tbl><w:p/>",
        fixtures::PLAIN
    ));
    let opened = w.view.doc.main.clone();
    w.caret(1, 0);
    w.keys("Name");
    w.caret(2, 0);
    w.keys("One\nTwo");
    w.select((1, 0), (1, 4));
    w.run(Cmd::Bold);
    w.view.set_style(1);
    assert!(w.view.doc.main.paras[1].pap.in_table);
    let filled = w.view.doc.main.clone();
    let saved = w.save().unwrap().into_owned();
    let mut back = docx::read(&saved).unwrap();
    back.keep_in_bounds();
    let texts = |paras: &[quill_core::Paragraph]| -> Vec<_> {
        let of = |p: &quill_core::Paragraph| (p.text.clone(), p.mark, p.pap.level());
        paras.iter().map(of).collect()
    };
    assert_eq!(texts(&back.main.paras), texts(&filled.paras));
    while w.view.can_undo() {
        w.run(Cmd::Undo);
    }
    assert_eq!(w.view.doc.main, opened);
    assert!(matches!(w.save(), Ok(Cow::Borrowed(_))));
}

/// Text typed over a whole paragraph looks like the text it replaced, also
/// when that was made bold first.
#[test]
fn retyping_a_paragraph_keeps_its_look() {
    let bold = "<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>First</w:t></w:r></w:p>";
    let mut w = Window::open(bold);
    w.select((0, 0), (0, 5));
    w.keys("New");
    let saved = w.save().unwrap().into_owned();
    let zip = zip::Archive::open(&saved).unwrap();
    let main = zip.read("word/document.xml").unwrap().unwrap();
    let retyped = bold.replace("First", "New");
    assert!(String::from_utf8(main).unwrap().contains(&retyped));

    let mut w = Window::open(fixtures::RICH);
    w.select((0, 0), (0, 5));
    w.run(Cmd::Bold);
    w.save().unwrap();
    // The new text has a run of its own, bold as it is in the window.
    w.keys("New");
    w.save().unwrap();
}

/// Pasted words and paragraphs are written into the file.
#[test]
fn pasted_words_and_paragraphs_are_written() {
    let mut w = Window::open(fixtures::PLAIN);
    w.clip.put_text(" pasted");
    w.run(Cmd::PasteText);
    assert_eq!(w.saved(), fixtures::PLAIN.replace("First", "First pasted"));
    w.clip.put_text(" one\ntwo");
    w.run(Cmd::PasteText);
    let two = r#"First pasted one</w:t></w:r></w:p><w:p><w:r><w:t xml:space="preserve">two"#;
    assert_eq!(w.saved(), fixtures::PLAIN.replace("First", two));
}

/// Return, Backspace and Delete at the ends of paragraphs, each saved, and
/// all of it undone after the last save.
#[test]
fn return_and_backspace_are_written_and_undone() {
    let body = ["One two", "Three"].map(|text| format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>"));
    let mut w = Window::open(&body.concat());
    let main = |bytes: &[u8]| {
        let zip = zip::Archive::open(bytes).unwrap();
        String::from_utf8(zip.read("word/document.xml").unwrap().unwrap()).unwrap()
    };
    let source = main(w.source.bytes());
    let mut saves = vec![source.clone()];
    type Edit = fn(&mut Window);
    let edits: [Edit; 6] = [
        |w| {
            w.caret(0, 3);
            w.run(Cmd::NewParagraph);
        },
        |w| w.keys("and"),
        |w| {
            w.caret(2, 5);
            w.run(Cmd::NewParagraph);
            w.run(Cmd::NewParagraph);
        },
        |w| w.keys("Last"),
        |w| {
            w.caret(1, 0);
            w.run(Cmd::Backspace);
        },
        |w| {
            w.select((0, 2), (2, 0));
            w.run(Cmd::Backspace);
        },
    ];
    for edit in edits {
        edit(&mut w);
        let saved = w.save().unwrap().into_owned();
        w.source = w.source.edited(saved, &w.view.doc);
        saves.push(main(w.source.bytes()));
    }
    while w.view.can_undo() {
        w.run(Cmd::Undo);
        let saved = w.save().unwrap().into_owned();
        w.source = w.source.edited(saved, &w.view.doc);
    }
    assert_eq!(main(w.source.bytes()), source);
    // Redone at once, it is the last save again.
    while w.view.can_redo() {
        w.run(Cmd::Redo);
    }
    let saved = w.save().unwrap();
    assert_eq!(Some(&main(&saved)), saves.last());
}

/// Save into a new file, edit, save, undo past that save and redo: each save
/// has the bytes that text had before, and typing the words again does not
/// bring back what Undo does.
#[test]
fn undo_past_a_save_is_not_the_same_as_typing_again() {
    const BODY: &str = concat!(
        r#"<w:p><w:r><w:t xml:space="preserve">See </w:t></w:r><w:bookmarkStart w:id="1" w:name="a"/>"#,
        r#"<w:r w:rsidR="00B2"><w:t>figure</w:t></w:r><w:bookmarkEnd w:id="1"/></w:p>"#,
        r#"<w:p><w:bookmarkStart w:id="2" w:name="b"/><w:r><w:t>Same</w:t></w:r><w:bookmarkEnd w:id="2"/></w:p>"#,
        r#"<w:p><w:r><w:t>Same</w:t></w:r></w:p>"#
    );
    let main = |bytes: &[u8]| {
        let zip = zip::Archive::open(bytes).unwrap();
        String::from_utf8(zip.read("word/document.xml").unwrap().unwrap()).unwrap()
    };
    let mut w = Window::open(BODY);
    let resave = |w: &mut Window| {
        let saved = w.save().unwrap().into_owned();
        w.source = w.source.edited(saved, &w.view.doc);
        main(w.source.bytes())
    };
    w.caret(2, 4);
    w.keys("!");
    let first = resave(&mut w);
    // The word in the bookmark, and the paragraph in the other.
    w.select((0, 4), (0, 10));
    w.run(Cmd::Clear);
    let no_word = resave(&mut w);
    assert_eq!(no_word, first.replace(">figure<", "><"));
    w.select((1, 0), (2, 0));
    w.run(Cmd::Clear);
    let no_paragraph = resave(&mut w);
    assert!(no_paragraph.contains(r#"w:name="b"/><w:bookmarkEnd w:id="2"/>"#));
    assert_eq!(no_paragraph.matches(">Same").count(), 1);

    // Undone and saved one by one, and redone.
    for (cmd, expected) in [
        (Cmd::Undo, &no_word),
        (Cmd::Undo, &first),
        (Cmd::Redo, &no_word),
        (Cmd::Redo, &no_paragraph),
        (Cmd::Undo, &no_word),
        (Cmd::Undo, &first),
        (Cmd::Redo, &no_word),
    ] {
        w.run(cmd);
        assert_eq!(resave(&mut w), *expected);
    }

    // The same word typed is not the one that was in the bookmark.
    w.caret(0, 4);
    w.keys("figure");
    let typed = resave(&mut w);
    assert_eq!(typed, no_word.replace(">See <", ">See figure<"));
    // Nor is it after closing and opening again, with no Undo left.
    let mut w = Window::open_bytes(w.source.bytes().to_vec());
    assert!(!w.view.can_undo());
    w.select((0, 4), (0, 10));
    w.run(Cmd::Clear);
    assert_eq!(main(&w.save().unwrap()), no_word);
}

/// The Bold command on all of a run, with typing, saves and Undo.
#[test]
fn bold_on_a_word_is_saved_and_undone() {
    const LINE: &str = r#"<w:p><w:r><w:t xml:space="preserve">One </w:t></w:r><w:r w:rsidR="00B2"><w:t>two</w:t></w:r></w:p>"#;
    let main = |bytes: &[u8]| {
        let zip = zip::Archive::open(bytes).unwrap();
        String::from_utf8(zip.read("word/document.xml").unwrap().unwrap()).unwrap()
    };
    let mut w = Window::open(LINE);
    let source = main(w.source.bytes());
    w.caret(0, 7);
    w.keys("s");
    w.select((0, 4), (0, 8));
    w.run(Cmd::Bold);
    let saved = w.save().unwrap().into_owned();
    let bold = source.replace("<w:t>two<", "<w:rPr><w:b/><w:bCs/></w:rPr><w:t>twos<");
    assert_eq!(main(&saved), bold);
    w.source = w.source.edited(saved, &w.view.doc);
    // Off again by the command, by Undo of that, and all the way back.
    w.run(Cmd::Bold);
    let saved = w.save().unwrap().into_owned();
    assert_eq!(main(&saved), source.replace(">two<", ">twos<"));
    w.source = w.source.edited(saved, &w.view.doc);
    w.run(Cmd::Undo);
    assert_eq!(main(&w.save().unwrap()), bold);
    while w.view.can_undo() {
        w.run(Cmd::Undo);
    }
    assert_eq!(main(&w.save().unwrap()), source);
}

/// The Bold and Italic commands on words in the middle of a run.
#[test]
fn bold_and_italic_on_words_of_a_run_are_saved_and_undone() {
    const LINE: &str = "<w:p><w:r><w:t>One two three</w:t></w:r></w:p>";
    let mut w = Window::open(LINE);
    let source = w.source.bytes().to_vec();
    w.select((0, 4), (0, 7));
    w.run(Cmd::Bold);
    w.select((0, 6), (0, 9));
    w.run(Cmd::Italic);
    w.caret(0, 5);
    w.keys("t");
    let run = |props: &str, text: &str| format!("<w:r>{props}<w:t>{text}</w:t></w:r>");
    let props = |toggles: &str| format!("<w:rPr>{toggles}</w:rPr>");
    let (b, i) = ("<w:b/><w:bCs/>", "<w:i/><w:iCs/>");
    let parts = [
        run("", "One "),
        run(&props(b), "ttw"),
        run(&props(&format!("{b}{i}")), "o"),
        run(&props(i), " t"),
        run("", "hree"),
    ];
    let parts = parts
        .concat()
        .replace("<w:t>One ", r#"<w:t xml:space="preserve">One "#);
    let parts = parts.replace("<w:t> t", r#"<w:t xml:space="preserve"> t"#);
    let saved = w.save().unwrap().into_owned();
    let zip = zip::Archive::open(&saved).unwrap();
    let main = zip.read("word/document.xml").unwrap().unwrap();
    let main = String::from_utf8(main).unwrap();
    assert!(main.contains(&format!("<w:p>{parts}</w:p>")), "{main}");
    w.source = w.source.edited(saved, &w.view.doc);
    while w.view.can_undo() {
        w.run(Cmd::Undo);
    }
    let back = w.save().unwrap();
    let main = |bytes: &[u8]| {
        let zip = zip::Archive::open(bytes).unwrap();
        zip.read("word/document.xml").unwrap().unwrap()
    };
    assert_eq!(main(&back), main(&source));
}

/// The paragraphs of the main part of a file.
fn body(bytes: &[u8]) -> String {
    let zip = zip::Archive::open(bytes).unwrap();
    let main = zip.read("word/document.xml").unwrap().unwrap();
    let main = String::from_utf8(main).unwrap();
    let (start, end) = (main.find("<w:body>").unwrap(), main.rfind("<w:sectPr"));
    main[start + "<w:body>".len()..end.unwrap()].to_string()
}

/// Words typed after Bold or Italic is turned on, in the middle of a run and
/// at its ends, and over words that were there.
#[test]
fn words_typed_in_bold_get_a_run_of_their_own() {
    type Edit = fn(&mut Window);
    const LINE: &str = r#"<w:p><w:r w:rsidR="00B2"><w:rPr><w:lang w:val="fr-FR"/></w:rPr><w:t>One two</w:t></w:r></w:p>"#;
    let run = |toggles: &str, text: &str| {
        let space = match text.trim() == text {
            true => "",
            false => r#" xml:space="preserve""#,
        };
        format!(
            r#"<w:r w:rsidR="00B2"><w:rPr>{toggles}<w:lang w:val="fr-FR"/></w:rPr><w:t{space}>{text}</w:t></w:r>"#
        )
    };
    let (b, i) = ("<w:b/><w:bCs/>", "<w:i/><w:iCs/>");
    let cases: [(&str, String, Edit); 6] = [
        (
            "in the middle",
            [run("", "One "), run(b, "new "), run("", "two")].concat(),
            |w| {
                w.caret(0, 4);
                w.run(Cmd::Bold);
                w.keys("new ");
            },
        ),
        (
            "on and off again",
            [run("", "One "), run(b, "big"), run("", ", two")].concat(),
            |w| {
                w.caret(0, 4);
                w.run(Cmd::Bold);
                w.keys("big");
                w.run(Cmd::Bold);
                w.keys(", ");
            },
        ),
        (
            "at the end",
            [run("", "One two"), run(i, " new"), run("", " end")].concat(),
            |w| {
                w.caret(0, 7);
                w.run(Cmd::Italic);
                w.keys(" new");
                w.run(Cmd::Italic);
                w.keys(" end");
            },
        ),
        (
            "at the start",
            [run(b, "New "), run("", "One two")].concat(),
            |w| {
                w.caret(0, 0);
                w.run(Cmd::Bold);
                w.keys("New ");
            },
        ),
        (
            "over the last word",
            [run("", "One "), run(b, "new")].concat(),
            |w| {
                w.select((0, 4), (0, 7));
                w.run(Cmd::Bold);
                w.keys("new");
            },
        ),
        (
            "one after the other",
            [run("", "One "), run(b, "b"), run(i, "i"), run("", "two")].concat(),
            |w| {
                w.caret(0, 4);
                w.run(Cmd::Bold);
                w.keys("b");
                w.run(Cmd::Bold);
                w.run(Cmd::Italic);
                w.keys("i");
            },
        ),
    ];
    for (label, expected, edit) in cases {
        let mut w = Window::open(LINE);
        let source = body(w.source.bytes());
        edit(&mut w);
        let saved = w.save().expect(label).into_owned();
        assert_eq!(body(&saved), format!("<w:p>{expected}</w:p>"), "{label}");
        w.source = w.source.edited(saved, &w.view.doc);
        while w.view.can_undo() {
            w.run(Cmd::Undo);
        }
        assert_eq!(body(&w.save().unwrap()), source, "{label}");
    }
}

/// Strikethrough and each kind of underline are saved as bold is: on words,
/// on what is typed and over paragraphs.
#[test]
fn strikethrough_and_underline_are_saved_and_undone() {
    type Edit = fn(&mut Window);
    let line = |runs: &str| format!("<w:p>{runs}</w:p><w:p><w:r><w:t>Last</w:t></w:r></w:p>");
    let run = |props: &str, text: &str| {
        let space = match text.trim() == text {
            true => "",
            false => r#" xml:space="preserve""#,
        };
        match props {
            "" => format!("<w:r><w:t{space}>{text}</w:t></w:r>"),
            _ => format!("<w:r><w:rPr>{props}</w:rPr><w:t{space}>{text}</w:t></w:r>"),
        }
    };
    let u = |kind: &str| format!(r#"<w:u w:val="{kind}"/>"#);
    let both = format!("<w:strike/>{}", u("single"));
    let marked = |text: &str| {
        let mark = format!("<w:pPr><w:rPr>{both}</w:rPr></w:pPr>");
        format!("<w:p>{mark}{}</w:p>", run(&both, text))
    };
    let last = format!("<w:p>{}</w:p>", run(&both, "Last"));
    let on = |cmd: Cmd, props: &str| (cmd, line(&[run("", "One "), run(props, "two")].concat()));
    for (cmd, to) in [
        on(Cmd::Strikethru, "<w:strike/>"),
        on(Cmd::Underline, &u("single")),
        on(Cmd::WordUnderline, &u("words")),
        on(Cmd::DoubleUnderline, &u("double")),
        on(Cmd::DottedUnderline, &u("dotted")),
    ] {
        let from = line(&run("", "One two"));
        let mut w = Window::open(&from);
        w.select((0, 4), (0, 7));
        w.run(cmd);
        let saved = w.save().unwrap().into_owned();
        assert_eq!(body(&saved), to, "{cmd:?}");
        w.source = w.source.edited(saved, &w.view.doc);
        w.run(Cmd::Undo);
        assert_eq!(body(&w.save().unwrap()), from, "{cmd:?}");
    }
    let cases: [(String, Edit); 2] = [
        (
            line(&[run("", "One "), run(&both, "new "), run("", "two")].concat()),
            |w| {
                w.caret(0, 4);
                w.run(Cmd::Underline);
                w.run(Cmd::Strikethru);
                w.keys("new ");
            },
        ),
        // The mark at the end of the document is not selected.
        ([marked("One two"), last].concat(), |w| {
            w.run(Cmd::SelectAll);
            w.run(Cmd::Underline);
            w.run(Cmd::Strikethru);
        }),
    ];
    for (to, edit) in cases {
        let from = line(&run("", "One two"));
        let mut w = Window::open(&from);
        edit(&mut w);
        let saved = w.save().unwrap().into_owned();
        assert_eq!(body(&saved), to);
        w.source = w.source.edited(saved, &w.view.doc);
        while w.view.can_undo() {
            w.run(Cmd::Undo);
        }
        assert_eq!(body(&w.save().unwrap()), from);
    }
}

/// So is all other formatting of text.
#[test]
fn other_formatting_of_text_is_saved_and_undone() {
    use quill_core::props::Rgb;
    type Edit = fn(&mut Window);
    fn in_verdana(w: &mut Window) {
        let font = w.view.doc.font_id("Verdana");
        w.view.format_chars("Font", |c| c.font = font);
    }
    const LAST: &str = "<w:p><w:r><w:t>Last</w:t></w:r></w:p>";
    let from = format!("<w:p><w:r><w:t>One two</w:t></w:r></w:p>{LAST}");
    let verdana = r#"<w:rFonts w:ascii="Verdana" w:hAnsi="Verdana" w:cs="Verdana"/>"#;
    let sized = r#"<w:sz w:val="40"/><w:szCs w:val="40"/>"#;
    let red = r#"<w:color w:val="C00000"/>"#;
    let cases: [(String, Edit); 10] = [
        (verdana.into(), in_verdana),
        (sized.into(), |w| w.view.set_size(40)),
        (red.into(), |w| w.view.set_color(Rgb(0xC00000))),
        (r#"<w:highlight w:val="yellow"/>"#.into(), |w| {
            w.view.set_highlight(Some(Rgb(0xFFFF00)))
        }),
        ("<w:caps/>".into(), |w| w.run(Cmd::AllCaps)),
        ("<w:smallCaps/>".into(), |w| w.run(Cmd::SmallCaps)),
        ("<w:vanish/>".into(), |w| w.run(Cmd::Hidden)),
        (r#"<w:vertAlign w:val="superscript"/>"#.into(), |w| {
            w.run(Cmd::Superscript)
        }),
        (r#"<w:vertAlign w:val="subscript"/>"#.into(), |w| {
            w.run(Cmd::Subscript)
        }),
        ([verdana, "<w:b/><w:bCs/>", red, sized].concat(), |w| {
            w.view.set_size(40);
            w.run(Cmd::Bold);
            w.view.set_color(Rgb(0xC00000));
            in_verdana(w);
        }),
    ];
    let one = r#"<w:r><w:t xml:space="preserve">One </w:t></w:r>"#;
    for (props, edit) in cases {
        let run = |text: &str| format!("<w:r><w:rPr>{props}</w:rPr><w:t>{text}</w:t></w:r>");
        let mark = format!("<w:pPr><w:rPr>{props}</w:rPr></w:pPr>");
        // On a word, on words typed and on all there is.
        let word = format!("<w:p>{one}{}</w:p>{LAST}", run("two"));
        let typed = format!(
            "<w:p>{one}{}<w:r><w:t>two</w:t></w:r></w:p>{LAST}",
            run("x")
        );
        let all = format!(
            "<w:p>{mark}{}</w:p><w:p>{}</w:p>",
            run("One two"),
            run("Last")
        );
        for (k, to) in [word, typed, all].iter().enumerate() {
            let mut w = Window::open(&from);
            match k {
                0 => w.select((0, 4), (0, 7)),
                1 => w.caret(0, 4),
                _ => w.run(Cmd::SelectAll),
            }
            edit(&mut w);
            if k == 1 {
                w.keys("x");
            }
            let saved = w.save().unwrap().into_owned();
            assert_eq!(body(&saved), *to);
            w.source = w.source.edited(saved, &w.view.doc);
            while w.view.can_undo() {
                w.run(Cmd::Undo);
            }
            assert_eq!(body(&w.save().unwrap()), from);
        }
    }
}

/// Bold words typed at the end of a link go where other words do.
#[test]
fn bold_words_at_the_end_of_a_link_go_where_others_do() {
    let link = r#"<w:hyperlink w:anchor="a"><w:r><w:t>two</w:t></w:r></w:hyperlink>"#;
    let one = r#"<w:r><w:t xml:space="preserve">One </w:t></w:r>"#;
    let three = r#"<w:r><w:t xml:space="preserve"> three</w:t></w:r>"#;
    for line in [
        format!("<w:p>{one}{link}</w:p>"),
        format!("<w:p>{one}{link}{three}</w:p>"),
    ] {
        let typed = |bold: bool| {
            let mut w = Window::open(&line);
            w.caret(0, 7);
            if bold {
                w.run(Cmd::Bold);
            }
            w.keys("new");
            let saved = w.save().unwrap().into_owned();
            let is = body(&saved);
            w.source = w.source.edited(saved, &w.view.doc);
            while w.view.can_undo() {
                w.run(Cmd::Undo);
            }
            assert_eq!(body(&w.save().unwrap()), line);
            is
        };
        let in_link = |xml: &str| xml.find("new") < xml.find("</w:hyperlink>");
        let (plain, bold) = (typed(false), typed(true));
        assert!(bold.contains("<w:rPr><w:b/>"), "{bold}");
        assert_eq!(in_link(&plain), in_link(&bold), "{plain} {bold}");
    }
}

/// Bold on several paragraphs is on their marks too.
#[test]
fn bold_over_several_paragraphs_is_saved_and_undone() {
    const LINES: &str = concat!(
        "<w:p><w:r><w:t>One two</w:t></w:r></w:p>",
        r#"<w:p w:rsidR="00A1"/>"#,
        r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r><w:t>Three</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:rPr><w:lang w:val="fr-FR"/></w:rPr></w:pPr><w:r><w:t>Four</w:t></w:r></w:p>"#,
        "<w:p><w:r><w:t>Five six</w:t></w:r></w:p>"
    );
    const PROPS: &str = "<w:rPr><w:b/><w:bCs/></w:rPr>";
    let mut w = Window::open(LINES);
    w.select((0, 4), (4, 4));
    w.run(Cmd::Bold);
    let saved = w.save().unwrap().into_owned();
    let expected = [
        &format!(r#"<w:p><w:pPr>{PROPS}</w:pPr><w:r><w:t xml:space="preserve">One </w:t></w:r>"#),
        &format!("<w:r>{PROPS}<w:t>two</w:t></w:r></w:p>"),
        &format!(r#"<w:p w:rsidR="00A1"><w:pPr>{PROPS}</w:pPr></w:p>"#),
        &format!(r#"<w:p><w:pPr><w:jc w:val="center"/>{PROPS}</w:pPr>"#),
        &format!("<w:r>{PROPS}<w:t>Three</w:t></w:r></w:p>"),
        r#"<w:p><w:pPr><w:rPr><w:b/><w:bCs/><w:lang w:val="fr-FR"/></w:rPr></w:pPr>"#,
        &format!("<w:r>{PROPS}<w:t>Four</w:t></w:r></w:p>"),
        &format!("<w:p><w:r>{PROPS}<w:t>Five</w:t></w:r>"),
        r#"<w:r><w:t xml:space="preserve"> six</w:t></w:r></w:p>"#,
    ];
    assert_eq!(body(&saved), expected.concat());
    w.source = w.source.edited(saved, &w.view.doc);
    w.run(Cmd::Undo);
    assert_eq!(body(&w.save().unwrap()), LINES);

    // All of it, with typing, a new paragraph and one that is gone.
    let mut w = Window::open(LINES);
    w.run(Cmd::SelectAll);
    w.run(Cmd::Bold);
    w.run(Cmd::Italic);
    w.caret(0, 3);
    w.keys("!");
    w.run(Cmd::NewParagraph);
    w.caret(2, 0);
    w.run(Cmd::Backspace);
    let saved = w.save().unwrap().into_owned();
    w.source = w.source.edited(saved, &w.view.doc);
    while w.view.can_undo() {
        w.run(Cmd::Undo);
    }
    assert_eq!(body(&w.save().unwrap()), LINES);
}

/// Which of two equal paragraphs goes is what the person selected.
#[test]
fn the_paragraph_that_was_selected_is_the_one_deleted() {
    const BODY: &str = concat!(
        r#"<w:p><w:bookmarkStart w:id="1" w:name="a"/><w:r><w:t>Same</w:t></w:r><w:bookmarkEnd w:id="1"/></w:p>"#,
        r#"<w:p><w:r><w:t>Same</w:t></w:r></w:p><w:p><w:r><w:t>End</w:t></w:r></w:p>"#
    );
    let around = r#"w:name="a"/><w:r><w:t>Same</w:t></w:r><w:bookmarkEnd w:id="1"/>"#;
    for (para, stays) in [(0, false), (1, true)] {
        let mut w = Window::open(BODY);
        w.select((para, 0), (para + 1, 0));
        w.run(Cmd::Clear);
        let saved = w.save().unwrap();
        let zip = zip::Archive::open(&saved).unwrap();
        let xml = String::from_utf8(zip.read("word/document.xml").unwrap().unwrap()).unwrap();
        assert_eq!(xml.contains(around), stays, "{xml}");
        assert_eq!(xml.matches(">Same<").count(), 1);
        drop(saved);
        w.run(Cmd::Undo);
        assert!(matches!(w.save(), Ok(Cow::Borrowed(_))));
    }
}

/// Word divides a paragraph wherever it likes. Typing goes into the piece
/// the caret is in, and a saved deletion can be undone and saved again.
#[test]
fn typing_in_a_divided_paragraph_is_written_in_its_piece() {
    const DIVIDED: &str = concat!(
        r#"<w:p><w:r w:rsidR="00A1"><w:t xml:space="preserve">One </w:t></w:r>"#,
        r#"<w:proofErr w:type="spellStart"/><w:r><w:rPr><w:b/></w:rPr>"#,
        r#"<w:t>two</w:t></w:r><w:proofErr w:type="spellEnd"/>"#,
        r#"<w:r w:rsidR="00B2"><w:t xml:space="preserve"> three</w:t></w:r></w:p>"#
    );
    let main = |bytes: &[u8]| {
        let zip = zip::Archive::open(bytes).unwrap();
        String::from_utf8(zip.read("word/document.xml").unwrap().unwrap()).unwrap()
    };
    let mut window = Window::open(DIVIDED);
    let source = main(window.source.bytes());
    window.caret(0, 7);
    window.keys("fold");
    window.caret(0, 17);
    window.keys("s");
    let typed = source
        .replace(">two<", ">twofold<")
        .replace("> three<", "> threes<");
    assert_eq!(main(&window.save().unwrap()), typed);

    window.select((0, 4), (0, 12));
    window.run(Cmd::Clear);
    let bytes = window.save().unwrap().into_owned();
    assert_eq!(
        main(&bytes),
        typed
            .replace(">twofold<", "><")
            .replace("> threes<", ">threes<")
    );
    window.source = DocxSource::new(bytes);
    window.run(Cmd::Undo);
    assert_eq!(main(&window.save().unwrap()), typed);
}

/// A line with a tab, a link inside the document and a bookmark: typing,
/// the Tab key and Undo past a save.
#[test]
fn typing_beside_tabs_links_and_bookmarks_is_written() {
    const LINE: &str = concat!(
        r#"<w:p><w:bookmarkStart w:id="7" w:name="here"/><w:r><w:t>Name:</w:t></w:r><w:bookmarkEnd w:id="7"/>"#,
        r#"<w:r w:rsidR="00A1"><w:tab/></w:r><w:hyperlink w:anchor="here"><w:r><w:t>One</w:t></w:r></w:hyperlink></w:p>"#
    );
    let main = |bytes: &[u8]| {
        let zip = zip::Archive::open(bytes).unwrap();
        String::from_utf8(zip.read("word/document.xml").unwrap().unwrap()).unwrap()
    };
    let mut window = Window::open(LINE);
    let source = main(window.source.bytes());
    window.caret(0, 4);
    window.keys("s");
    window.caret(0, 8);
    window.run(Cmd::Tab);
    let typed = source
        .replace(">Name:<", ">Names:<")
        .replace(">One<", r#">O</w:t><w:tab/><w:t xml:space="preserve">ne<"#);
    let bytes = window.save().unwrap().into_owned();
    assert_eq!(main(&bytes), typed);
    window.source = window.source.edited(bytes, &window.view.doc);
    while window.view.can_undo() {
        window.run(Cmd::Undo);
    }
    assert_eq!(main(&window.save().unwrap()), source);
}

/// Typing around the mark of a note, a field and a line break takes the look
/// that the window gives it. Bold for all of it reaches the field too.
#[test]
fn a_paragraph_with_a_note_and_a_field_is_edited_around_them() {
    let note = r#"<w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteReference w:id="2"/></w:r>"#;
    let field = r#"<w:fldSimple w:instr=" REF a "><w:r><w:t>5</w:t></w:r></w:fldSimple>"#;
    let body = format!(
        "{}<w:p><w:r><w:t xml:space=\"preserve\">See </w:t></w:r>{field}{note}</w:p>",
        fixtures::PLAIN
    );
    let mut w = Window::open(&body);
    let len = w.view.doc.main.paras[1].len();
    w.caret(1, len);
    w.keys(" after");
    w.caret(1, 4);
    w.keys("no. ");
    w.caret(1, 3);
    w.run(Cmd::LineBreak);
    let text = w.view.doc.main.paras[1].text.clone();
    let saved = w.save().unwrap().into_owned();
    let back = docx::read(&saved).unwrap();
    assert_eq!(back.main.paras[1].text, text);
    let xml = zip::Archive::open(&saved).unwrap();
    let xml = String::from_utf8(xml.read("word/document.xml").unwrap().unwrap()).unwrap();
    // What is typed after the note has its look, so it is in its run.
    let typed = r#"<w:footnoteReference w:id="2"/><w:t xml:space="preserve"> after</w:t></w:r>"#;
    assert!(xml.contains(field) && xml.contains(typed) && xml.contains("<w:br/>"));

    w.select((1, 0), (1, w.view.doc.main.paras[1].len()));
    w.run(Cmd::Bold);
    w.save().unwrap();
    while w.view.can_undo() {
        w.run(Cmd::Undo);
    }
    assert!(matches!(w.save(), Ok(Cow::Borrowed(_))));
}

/// A file with two footnotes, numbered 7 and 3, whose text is the same but
/// for a bookmark in the second.
fn with_footnotes() -> Vec<u8> {
    const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let mark = |id: u32| format!(r#"<w:r><w:footnoteReference w:id="{id}"/></w:r>"#);
    let body = format!(
        "<w:p><w:r><w:t>First</w:t></w:r>{}{}</w:p>",
        mark(7),
        mark(3)
    );
    let note = |id: u32, word: &str| {
        format!(
            r#"<w:footnote w:id="{id}"><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t xml:space="preserve"> See </w:t></w:r>{word}</w:p></w:footnote>"#
        )
    };
    let word = r#"<w:r><w:t>figure</w:t></w:r>"#;
    let marked =
        format!(r#"<w:bookmarkStart w:id="1" w:name="kept"/>{word}<w:bookmarkEnd w:id="1"/>"#);
    let package = fixtures::package(&body);
    let from = zip::Archive::open(&package).unwrap();
    let mut to = zip::Writer::new(0);
    for name in from.names() {
        let mut data = from.read(name).unwrap().unwrap();
        for (part, end, more) in [
            (
                "[Content_Types].xml",
                "</Types>",
                r#"<Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/>"#.to_string(),
            ),
            (
                "word/_rels/document.xml.rels",
                "</Relationships>",
                format!(r#"<Relationship Id="rNotes" Type="{R}/footnotes" Target="footnotes.xml"/>"#),
            ),
        ] {
            if name == part {
                let xml = String::from_utf8(data).unwrap();
                assert!(xml.contains(end));
                data = xml.replacen(end, &format!("{more}{end}"), 1).into_bytes();
            }
        }
        to.add(name, &data);
    }
    let notes = format!(
        r#"<w:footnotes xmlns:w="{W}">{}{}</w:footnotes>"#,
        note(3, &marked),
        note(7, word)
    );
    to.add("word/footnotes.xml", notes.as_bytes());
    to.finish()
}

/// Notes and the main text in one history: each save is opened again, Undo
/// goes back over the saves, and a word typed again is not the one that was
/// in the bookmark.
#[test]
fn undo_past_saves_of_notes_gives_back_each_file() {
    use quill_core::StoryId;
    let part = |bytes: &[u8], name: &str| {
        let zip = zip::Archive::open(bytes).unwrap();
        String::from_utf8(zip.read(name).unwrap().unwrap()).unwrap()
    };
    let resave = |w: &mut Window| {
        let saved = w.save().unwrap().into_owned();
        w.source = w.source.edited(saved, &w.view.doc);
        let bytes = w.source.bytes();
        assert_eq!(docx::read(bytes).unwrap().notes, w.view.doc.notes);
        (
            part(bytes, "word/document.xml"),
            part(bytes, "word/footnotes.xml"),
        )
    };
    // Put `text` in place of the end of a note, from `from` on.
    let replace = |w: &mut Window, note: usize, from: usize, text: &str| {
        let doc = &mut w.view.doc;
        let (start, end) = (from, doc.notes.paras[note].len());
        let (start, end) = (Position::new(note, start), Position::new(note, end));
        let look = doc.notes.paras[note].chp_at(from.saturating_sub(1));
        doc.begin("Note", Selection::caret(start));
        doc.delete(StoryId::Notes, start, end);
        if !text.is_empty() {
            doc.insert_text(StoryId::Notes, start, text, look);
        }
        doc.commit(Selection::caret(start));
    };

    let mut w = Window::open_bytes(with_footnotes());
    let word = w.view.doc.notes.paras[0].text.find("figure").unwrap();
    assert_eq!(w.view.doc.notes.paras[1].text.find("figure"), Some(word));
    let original = resave(&mut w);

    // Save A: a word in the main text and the end of the first note, 7.
    w.keys("!");
    let end = w.view.doc.notes.paras[0].len();
    replace(&mut w, 0, end, " 1");
    let a = resave(&mut w);
    let (before, after) = original.1.rsplit_once("figure<").unwrap();
    assert_eq!(a.1, format!("{before}figure 1<{after}"));
    assert_eq!(a.0, original.0.replace(">First<", ">First!<"));

    // Save B: the word in the bookmark of the other note is gone.
    replace(&mut w, 1, word, "");
    let b = resave(&mut w);
    assert_eq!(b.0, a.0);
    assert_eq!(b.1, a.1.replacen(">figure<", "><", 1));

    let step = (
        original.0.replace(">First<", ">First!<"),
        original.1.clone(),
    );
    for (cmd, expected) in [
        (Cmd::Undo, &a),
        (Cmd::Undo, &step),
        (Cmd::Undo, &original),
        (Cmd::Redo, &step),
        (Cmd::Redo, &a),
        (Cmd::Redo, &b),
    ] {
        w.run(cmd);
        assert_eq!(resave(&mut w), *expected, "{cmd:?}");
    }

    // Typed again it goes before the bookmark, which stays empty, and so it
    // does once the file is closed and opened.
    let typed = b.1.replacen("> See <", "> See figure<", 1);
    let mut again = Window::open_bytes(w.source.bytes().to_vec());
    for w in [&mut w, &mut again] {
        replace(w, 1, word, "figure");
        assert_eq!(resave(w), (b.0.clone(), typed.clone()));
    }
}
