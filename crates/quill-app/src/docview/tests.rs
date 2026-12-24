use super::*;
use crate::canvas::{Canvas, color};
use quill_core::para::{Mark, Paragraph, chars};
use quill_core::props::{Align, ParaProps};
use quill_core::table;
use quill_layout::GlyphCache;

#[test]
fn status_counts_refresh_with_main_text_layout() {
    let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
        return;
    };
    let mut view = DocView::new(quill_core::text::from_plain_text("One"), "Counts".into());
    assert_eq!(view.status_count.paragraphs, 1);
    assert_eq!(view.status_count.characters, 4);
    view.set_selection(Selection::caret(Position::new(0, 3)));
    view.type_text(" two");
    view.exec(Cmd::NewParagraph, false, &mut Clipboard::new());
    view.type_text("three");
    view.update_layout(&mut fonts);
    assert_eq!(view.status_count.paragraphs, 2);
    assert_eq!(view.status_count.characters, 14);
    view.exec(Cmd::NewParagraph, false, &mut Clipboard::new());
    view.type_text("   \t");
    view.update_layout(&mut fonts);
    assert_eq!(view.status_count.paragraphs, 2);
}

#[test]
fn moving_and_scrolling_leave_the_text_and_line_generations_alone() {
    let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
        return;
    };
    let text = "A line of text that wraps a little. ".repeat(40);
    let text = vec![text; 30].join("\n");
    let mut view = DocView::new(quill_core::text::from_plain_text(&text), "Gen".into());
    view.area = Rect {
        x: 0.0,
        y: 0.0,
        w: 600.0,
        h: 400.0,
    };
    view.update_layout(&mut fonts);
    let before = (view.text_generation, view.geometry_generation);
    // Caret moves, selections, scrolling and redrawing are what the Mac
    // accessibility mirror must not rebuild the whole document for.
    view.set_selection(Selection::caret(Position::new(3, 10)));
    view.exec(Cmd::Down, false, &mut Clipboard::new());
    view.exec(Cmd::Right, true, &mut Clipboard::new());
    view.scroll_by(500.0);
    view.update_layout(&mut fonts);
    view.update_layout(&mut fonts);
    assert_eq!((view.text_generation, view.geometry_generation), before);
    // Typing changes both.
    view.type_text("x");
    view.update_layout(&mut fonts);
    assert_ne!(view.text_generation, before.0);
    assert_ne!(view.geometry_generation, before.1);
    // So does showing tracked changes differently, which hides deletions.
    let typed = view.text_generation;
    view.show_changes = !view.show_changes;
    view.update_layout(&mut fonts);
    assert_ne!(view.text_generation, typed);
}

#[cfg(target_os = "macos")]
#[test]
fn read_aloud_uses_the_selection_or_the_whole_document() {
    let mut view = DocView::new(
        quill_core::text::from_plain_text("First line\nSecond line"),
        "Speech".into(),
    );
    assert_eq!(view.read_aloud_text(), "First line\nSecond line");
    view.set_selection(Selection::new(Position::new(0, 6), Position::new(1, 6)));
    assert_eq!(view.read_aloud_text(), "line\nSecond");
}

#[cfg(target_os = "macos")]
#[test]
fn text_services_insert_paragraphs_safely_as_one_undo_step() {
    let mut view = DocView::new(
        quill_core::text::from_plain_text("Before selected after"),
        "Dictation".into(),
    );
    view.set_selection(Selection::new(Position::new(0, 7), Position::new(0, 15)));
    view.insert_text(&format!(
        "dictated\r\nsecond\0{}{}",
        quill_core::para::chars::OBJECT,
        quill_core::para::chars::ANNOTATION
    ));
    assert_eq!(
        quill_core::text::to_plain_text(&view.doc, "\n"),
        "Before dictated\nsecond after"
    );
    assert_eq!(view.undo_label(), "Undo Insert Text");
    view.exec(Cmd::Undo, false, &mut Clipboard::new());
    assert_eq!(
        quill_core::text::to_plain_text(&view.doc, "\n"),
        "Before selected after"
    );
}

#[test]
fn redo_has_its_own_command_and_repeat_is_only_repeat() {
    let mut clip = Clipboard::new();
    let mut view = DocView::new(Document::new(), "t".into());
    view.type_text("hello");
    view.doc.break_typing();
    view.exec(Cmd::Undo, false, &mut clip);
    assert_eq!(view.doc.main.paras[0].text, "");
    assert!(view.can_redo());
    assert!(view.redo_label().starts_with("Redo"));
    view.exec(Cmd::Redo, false, &mut clip);
    assert_eq!(view.doc.main.paras[0].text, "hello");
    assert!(!view.can_redo());
    assert_eq!(view.redo_label(), "Can't Redo");
    // Repeat is only Repeat: its label never says Redo.
    view.exec(Cmd::Undo, false, &mut clip);
    assert!(!view.repeat_label().starts_with("Redo"));
}

#[test]
fn finds_tables_wider_than_their_column() {
    let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
        return;
    };
    // Two columns of about 2.9 in on a 6 in text width, as in the
    // report: four 1.5 in cells run over the second column; two
    // 1.25 in cells fit.
    for (cols, width, expected) in [(4, 2160, vec![1]), (2, 1800, vec![])] {
        let mut v = DocView::new(Document::new(), "t".into());
        v.type_text("Before");
        v.doc.section.columns = 2;
        v.doc.section.column_spacing = 360;
        v.doc
            .insert_table(MAIN, Position::new(0, 0), 2, cols, width);
        v.update_layout(&mut fonts);
        assert_eq!(v.wide_table_pages(), expected, "{cols} cells of {width}");
    }
    // In a single column the same wide table is left alone.
    let mut v = DocView::new(Document::new(), "t".into());
    v.doc.insert_table(MAIN, Position::new(0, 0), 2, 4, 2160);
    v.update_layout(&mut fonts);
    assert!(v.wide_table_pages().is_empty());
}

#[test]
fn secondary_click_preserves_backward_selection_and_moves_only_when_outside() {
    let mut view = DocView::new(Document::new(), "Context".into());
    view.type_text("one two three");
    let selected = Selection::new(Position::new(0, 7), Position::new(0, 4));
    view.sel = selected;
    view.context_at(Position::new(0, 5), false);
    assert_eq!(view.sel, selected);
    view.context_at(Position::new(0, 11), true);
    assert_eq!(view.sel, Selection::caret(Position::new(0, 11)));
    assert!(view.upstream);
    assert_eq!(view.doc.main.paras[0].text, "one two three");
    assert!(view.editing.last_click.is_none());
    assert!(view.drag.is_none());
}

#[test]
fn hostile_text_and_extreme_settings_survive_layout_editing_and_saving() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let markers = "a\u{E000}b\u{E001}c\u{E002}d\u{E003}e\u{E004}f\u{FFFC}g\u{E0FF}\u{0}\u{7}";
    for case in 0..7 {
        let mut doc = quill_core::text::from_plain_text(&format!("x{markers}\nsecond {markers}"));
        let p = &mut doc.main.paras[0].pap;
        match case {
            0 => {}
            1 => {
                doc.props.margin_left = i32::MAX;
                doc.props.margin_right = i32::MAX;
            }
            2 => {
                p.left = i32::MAX;
                p.first = i32::MIN;
                p.right = i32::MAX;
            }
            3 => {
                p.before = i32::MAX;
                p.after = i32::MAX;
                p.line = quill_core::props::LineSpacing::Exactly(i32::MAX);
            }
            6 => {
                // 11 inches wide with 6-inch margins either side.
                doc.props.page_width = 15840;
                doc.props.margin_left = 8640;
                doc.props.margin_right = 8640;
            }
            4 => {
                doc.props.page_width = 1;
                doc.props.page_height = 1;
                doc.props.margin_top = i32::MAX;
            }
            _ => {
                for r in &mut doc.main.paras[0].runs {
                    r.chp.size = u16::MAX;
                    r.chp.position = i32::MAX;
                    r.chp.spacing = i32::MIN;
                }
            }
        }
        // As every reader does with what it reads.
        doc.keep_in_bounds();
        let mut view = DocView::new(doc, "Hostile".into());
        view.area = Rect::new(0.0, 0.0, 400.0, 300.0);
        for page_view in [false, true] {
            view.page_view = page_view;
            view.invalidate_layout();
            view.update_layout(&mut fonts);
            let mut px = vec![0u32; 400 * 300];
            let cache = &mut GlyphCache::default();
            view.draw(
                &mut Canvas::new(&mut px, 400, 300, 1.0),
                &fonts,
                cache,
                true,
            );
        }
        view.type_text(markers);
        let _ = view.doc.note_labels(None);
        for format in [
            quill_formats::Format::Quill,
            quill_formats::Format::Docx,
            quill_formats::Format::Rtf,
            quill_formats::Format::Odt,
            quill_formats::Format::Html,
            quill_formats::Format::Markdown,
            quill_formats::Format::Text,
        ] {
            let path = std::env::temp_dir().join(format!("quill-hostile-{case}.{format:?}"));
            quill_formats::save(&view.doc, &path, format).unwrap();
            // A format may refuse such a document, but a reader must not
            // panic on it, and `load` returns a panic as an error.
            let read = quill_formats::load(&path);
            assert!(
                !matches!(read, Err(quill_formats::LoadError::ReaderFault(_))),
                "case {case}: the {format:?} reader panicked"
            );
            let _ = std::fs::remove_file(&path);
        }
    }
}

#[test]
fn paste_as_text_with_only_a_picture_preserves_the_selection() {
    let doc = quill_core::text::from_plain_text("Keep these words");
    let mut view = DocView::new(doc, "Paste as Text".into());
    let sel = Selection::new(Position::new(0, 0), Position::new(0, 4));
    view.set_selection(sel);
    let png = include_bytes!("../../../../assets/quill-64.png");
    let mut clip = Clipboard::with_test_picture(png.to_vec());

    view.exec(crate::commands::Cmd::PasteText, false, &mut clip);

    assert_eq!(view.doc.main.paras[0].text, "Keep these words");
    assert_eq!(view.sel, sel);
    assert!(view.doc.undo_label().is_none());
}

#[test]
fn pastes_that_would_make_the_document_too_large_are_refused() {
    let mut view = DocView::new(Document::new(), "Paste".into());
    let huge = quill_core::limits::Size {
        paragraphs: quill_core::limits::MAX_PARAGRAPHS,
        ..Default::default()
    };
    assert!(!view.room_for(huge));
    assert!(
        view.status
            .as_deref()
            .is_some_and(|s| s.contains("too large"))
    );
    assert!(view.room_for(quill_core::limits::Size::of_text("a few words")));
}

#[test]
fn smart_quotes_open_and_close() {
    assert_eq!(
        editing::smart_quotes("\"Hi,\" she said. 'Don't'", None),
        "\u{201C}Hi,\u{201D} she said. \u{2018}Don\u{2019}t\u{2019}"
    );
    // Typed one character at a time, after a word.
    assert_eq!(editing::smart_quotes("'", Some('n')), "\u{2019}");
    assert_eq!(editing::smart_quotes("\"", Some('(')), "\u{201C}");
}

#[test]
fn page_break_rule_stays_on_the_line_that_ends_at_the_break() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let mut doc = Document::new();
    let at = doc.insert_section_break(Position::default());
    let chp = doc.main.paras[at.para].mark_chp;
    doc.insert_text(MAIN, at, "\u{000C}After", chp);
    let mut view = DocView::new(doc, "Breaks".into());
    view.update_layout(&mut fonts);
    let l = view.layout_cache.layouts[at.para].as_ref().unwrap();
    assert_eq!(l.lines.len(), 2);
    assert!(l.lines[0].hard_break);
    assert!(!l.lines[1].hard_break);

    let ys: Vec<_> = drawing::manual_page_break_rule_ys(l, 10.0).collect();
    assert_eq!(ys, [10.0 + l.lines[0].top + l.lines[0].height / 2.0]);
}

#[test]
fn a_selected_page_break_is_highlighted_only_across_its_own_column() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let mut view = DocView::new(Document::new(), "Breaks".into());
    view.type_text("HelloAfter");
    view.sel = Selection::caret(Position::new(0, 5));
    view.exec(Cmd::PageBreak, false, &mut Clipboard::new());
    view.update_layout(&mut fonts);
    // As if the paragraph were in a narrow column or table cell.
    view.layout_cache.widths[0] = 100.0;
    let l = view.layout_cache.layouts[0].as_ref().unwrap();
    let line = l.lines.iter().find(|x| x.hard_break).unwrap();
    let y = (line.top + line.height / 2.0) as usize;
    let mut px = vec![0u32; 400 * 100];
    view.draw_selection(
        &mut Canvas::new(&mut px, 400, 100, 1.0),
        0,
        l,
        (0.0, 0.0),
        (Position::new(0, 5), Position::new(0, 6)),
        true,
    );
    let at = |x: usize| px[y * 400 + x];
    assert_eq!(at(60), color::HIGHLIGHT);
    // Past the column's right edge nothing is drawn.
    assert_eq!(at(150), 0);
    assert_eq!(at(300), 0);
}

#[test]
fn tall_headers_push_at_least_margins_but_not_exact_ones() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let mut doc = Document::new();
    doc.props.page_height = 3_600;
    doc.props.margin_top = 400;
    doc.props.margin_bottom = 400;
    doc.section.header_from_top = 100;
    let chp = doc.main.paras[0].mark_chp;
    doc.insert_plain(
        StoryId::Header,
        Position::default(),
        "Header one\nHeader two\nHeader three\nHeader four\n",
        chp,
    );
    doc.insert_plain(
        StoryId::Footer,
        Position::default(),
        "Footer one\nFooter two\nFooter three\nFooter four\n",
        chp,
    );
    doc.insert_plain(
        MAIN,
        Position::default(),
        &(0..30).map(|_| "Body line\n").collect::<String>(),
        chp,
    );
    doc.forget_history();

    let mut at_least = DocView::new(doc.clone(), "At Least".into());
    at_least.update_layout(&mut fonts);
    assert!(at_least.pagination.page_body_extra[0].0 > 0.0);
    assert!(at_least.pagination.page_body_extra[0].1 > 0.0);

    doc.props.top_exact = true;
    doc.props.bottom_exact = true;
    let mut exact = DocView::new(doc, "Exact".into());
    exact.update_layout(&mut fonts);
    assert_eq!(exact.pagination.page_body_extra[0], (0.0, 0.0));
    assert!(at_least.pagination.pages.len() > exact.pagination.pages.len());
}
#[test]
fn sed_edits_the_document_keeps_formats_and_undoes_in_one_step() {
    let mut clip = Clipboard::new();
    let paras =
        |v: &DocView| -> Vec<String> { v.doc.main.paras.iter().map(|p| p.text.clone()).collect() };
    let mut view = DocView::new(Document::new(), "t".into());
    view.type_text("plain ");
    view.exec(Cmd::Bold, false, &mut clip);
    view.type_text("cat cat");
    view.exec(Cmd::Bold, false, &mut clip);
    view.exec(Cmd::NewParagraph, false, &mut clip);
    view.type_text("a cat, a dog");
    let before = paras(&view);
    assert_eq!(before, ["plain cat cat", "a cat, a dog"]);

    let sed = crate::advanced::Sed::parse("s/cat/bird/g; s/, /,\\n/").unwrap();
    assert_eq!(view.sed(&sed), Ok(4));
    assert_eq!(paras(&view), ["plain bird bird", "a bird,", "a dog"]);
    // The new words are bold where the old ones were.
    let p = &view.doc.main.paras[0];
    assert!(!p.chp_of_char(0).bold);
    assert!(p.chp_of_char(6).bold && p.chp_of_char(11).bold);
    assert_eq!(view.status.as_deref(), Some("4 Changes"));

    // One Undo puts it all back, and the count goes with it.
    view.exec(Cmd::Undo, false, &mut clip);
    assert_eq!(paras(&view), before);
    assert_eq!(view.status, None);
    view.exec(Cmd::Redo, false, &mut clip);
    assert_eq!(view.status, None);
    view.exec(Cmd::Undo, false, &mut clip);
    // Nothing to change is not an undo step.
    let none = crate::advanced::Sed::parse("s/zebra/x/").unwrap();
    assert_eq!(view.sed(&none), Ok(0));
    assert_eq!(view.status.as_deref(), Some("No Changes"));
    assert_eq!(paras(&view), before);
}

/// Press Replace Next in Sed until the script starts over or has nothing
/// left to change, from the top of `text`. Returns the text it leaves and
/// the number of presses.
fn sed_step_through(script: &str, text: &str, tracked: bool) -> (Vec<String>, usize) {
    let doc = quill_core::text::from_plain_text(text);
    let mut view = DocView::new(doc, "t".into());
    view.doc.props.track_changes = tracked;
    let mut d = crate::advanced_dialog::sed();
    d.set_field("script", script);
    let mut index = 0;
    for presses in 1..100 {
        crate::advanced_dialog::sed_replace_next(&mut d, &mut view, &mut index);
        let said = d.item_label("status1");
        if said.starts_with("Reached") || said.starts_with("1 change.") || said == "No changes." {
            let lines = view.search_lines();
            let left = lines.iter().map(|l| l.visible_text()).collect();
            return (left, presses);
        }
    }
    panic!("{script} never came to an end");
}

#[test]
fn sed_replace_next_steps_through_what_replace_all_does() {
    let text = "cat cat red\nno\ncat red";
    for script in [
        "s/cat/dog/g",
        "s/cat/dog/",
        "s/cat/dog/2",
        "s/cat/dog/g; s/dog/ox/g",
        "s/cat/dog/; s/cat/cow/",
        "s/cat/[&]/g; s/red/blue/",
        "s/^/> /",
        "s/x*/-/g",
        "s/ /\\n/g",
        "3s/cat/dog/; $s/red/blue/",
        "s/zebra/x/",
    ] {
        let doc = quill_core::text::from_plain_text(text);
        let mut view = DocView::new(doc, "t".into());
        let sed = crate::advanced::Sed::parse(script).unwrap();
        view.sed(&sed).unwrap();
        let all: Vec<String> = view.doc.main.paras.iter().map(|p| p.text.clone()).collect();
        assert_eq!(sed_step_through(script, text, false).0, all, "{script}");
    }
    // The text a tracked change keeps is not changed again.
    let (left, presses) = sed_step_through("s/cat/cats/g", text, true);
    assert_eq!(left, ["cats cats red", "no", "cats red"]);
    assert_eq!(presses, 4, "one to find the first, then one for each");
}

#[test]
fn sed_replace_next_shows_a_change_before_making_it() {
    let mut clip = Clipboard::new();
    let doc = quill_core::text::from_plain_text("a cat\na cat");
    let mut view = DocView::new(doc, "t".into());
    let mut d = crate::advanced_dialog::sed();
    d.set_field("script", "s/cat/dog/");
    let mut index = 0;
    // From the second paragraph, the match there is selected, not changed.
    view.set_selection(Selection::caret(Position::new(1, 0)));
    crate::advanced_dialog::sed_replace_next(&mut d, &mut view, &mut index);
    assert_eq!(view.sel.range(), (Position::new(1, 2), Position::new(1, 5)));
    assert!(view.doc.undo_label().is_none());
    // Then it is changed, and the search goes round to the first.
    crate::advanced_dialog::sed_replace_next(&mut d, &mut view, &mut index);
    assert_eq!(view.doc.main.paras[1].text, "a dog");
    assert_eq!(view.sel.range(), (Position::new(0, 2), Position::new(0, 5)));
    assert_eq!(
        d.item_label("status1"),
        "Reached the end; continued from the top."
    );
    // Each change is its own Undo step.
    view.exec(Cmd::Undo, false, &mut clip);
    assert_eq!(view.doc.main.paras[1].text, "a cat");
}

#[test]
fn regex_search_finds_replaces_and_wraps() {
    let mut clip = Clipboard::new();
    let mut view = DocView::new(Document::new(), "t".into());
    view.type_text("cat 12 dog 345");
    view.exec(Cmd::NewParagraph, false, &mut clip);
    view.type_text("bird 6");
    view.set_selection(Selection::caret(Position::new(0, 0)));
    let mut d = crate::advanced_dialog::regex_search(false);
    assert!(
        !d.items
            .iter()
            .any(|i| matches!(i.id, "with" | "replace" | "replaceall"))
    );
    d.set_field("pattern", "([a-z]+) (\\d+)");
    crate::advanced_dialog::rx_switch(&mut d, true);
    assert_eq!(d.field_text("pattern"), "([a-z]+) (\\d+)");
    d.set_field("pattern", "([a-z]+) (\\d+)");
    d.set_field("with", "\\2 \\1");
    crate::advanced_dialog::rx_check(&mut d, true);
    assert!(d.is_enabled("findnext"));

    // Find Next walks the matches, then wraps.
    assert!(crate::advanced_dialog::rx_find_next(
        &mut d, &mut view, true
    ));
    assert_eq!(view.sel.range(), (Position::new(0, 0), Position::new(0, 6)));
    assert!(crate::advanced_dialog::rx_find_next(
        &mut d, &mut view, true
    ));
    assert_eq!(
        view.sel.range(),
        (Position::new(0, 7), Position::new(0, 14))
    );
    assert!(crate::advanced_dialog::rx_find_next(
        &mut d, &mut view, true
    ));
    assert_eq!(view.sel.start(), Position::new(1, 0));
    assert!(crate::advanced_dialog::rx_find_next(
        &mut d, &mut view, true
    ));
    assert_eq!(view.sel.start(), Position::new(0, 0));

    // Replace changes the selected match and moves to the next.
    crate::advanced_dialog::rx_replace(&mut d, &mut view);
    assert_eq!(view.doc.main.paras[0].text, "12 cat dog 345");
    assert_eq!(view.sel.start(), Position::new(0, 7));
    // Replace All is one Undo step.
    crate::advanced_dialog::rx_replace_all(&mut d, &mut view);
    assert_eq!(view.doc.main.paras[0].text, "12 cat 345 dog");
    assert_eq!(view.doc.main.paras[1].text, "6 bird");
    view.exec(Cmd::Undo, false, &mut clip);
    assert_eq!(view.doc.main.paras[0].text, "12 cat dog 345");
    assert_eq!(view.doc.main.paras[1].text, "bird 6");

    // A bad pattern turns the buttons off and says why.
    d.set_field("pattern", "(");
    crate::advanced_dialog::rx_check(&mut d, true);
    assert!(!d.is_enabled("findnext") && !d.is_enabled("replaceall"));
}

#[test]
fn sed_refuses_a_script_that_would_make_the_document_too_large() {
    use quill_core::limits::MAX_CHARACTERS;
    let mut clip = Clipboard::new();
    let mut view = DocView::new(Document::new(), "t".into());
    // Ten thousand letters, and a replacement of 3,900 for each.
    view.type_text(&"a".repeat(10_000));
    let before = view.doc.main.paras[0].text.clone();
    const { assert!(10_000 * 3_900 > MAX_CHARACTERS) };
    let script = format!("s/a/{}/g", "b".repeat(3_900));
    let sed = crate::advanced::Sed::parse(&script).unwrap();
    let err = view.sed(&sed).unwrap_err();
    assert!(err.contains("too large"), "{err}");
    assert!(view.doc.main.paras[0].text == before);
    assert!(view.doc.size().too_large().is_none());
    // Within the limit it runs, and a script whose later command is too
    // much changes nothing at all, the earlier commands included.
    let ok = crate::advanced::Sed::parse("s/a/bb/g").unwrap();
    assert_eq!(view.sed(&ok), Ok(10_000));
    view.exec(Cmd::Undo, false, &mut clip);
    assert!(view.doc.main.paras[0].text == before);
    let two = format!("s/a/b/g; s/b/{}/g", "c".repeat(3_900));
    let sed = crate::advanced::Sed::parse(&two).unwrap();
    assert!(view.sed(&sed).is_err());
    assert!(view.doc.main.paras[0].text == before);
}

#[test]
fn sed_counts_the_text_a_tracked_replacement_keeps() {
    use quill_core::limits::MAX_CHARACTERS;
    // Half the limit and a bit: replacing it all fits, but not with the
    // old text kept beside the new, struck through.
    let n = MAX_CHARACTERS / 2 + 1_000;
    let mut doc = Document::new();
    let chp = doc.main.paras[0].mark_chp;
    let pap = doc.main.paras[0].pap.clone();
    doc.main.paras = vec![Paragraph::with_text(&"a".repeat(n), chp, pap)];
    doc.forget_history();
    let mut view = DocView::new(doc, "t".into());
    view.doc.props.track_changes = true;
    let sed = crate::advanced::Sed::parse("s/a+/X&/").unwrap();
    let err = view.sed(&sed).unwrap_err();
    assert!(err.contains("too large"), "{err}");
    assert_eq!(view.doc.main.paras[0].text.len(), n);
    assert!(view.doc.size().too_large().is_none());
    assert!(view.doc.undo_label().is_none());
}

#[test]
fn a_refused_script_leaves_undo_and_redo_as_they_were() {
    use quill_core::limits::MAX_CHARACTERS;
    let mut clip = Clipboard::new();
    let mut view = DocView::new(Document::new(), "t".into());
    view.type_text(&"a".repeat(10_000));
    view.doc.break_typing();
    view.type_text("z");
    view.exec(Cmd::Undo, false, &mut clip);
    let (undo, redo) = (view.doc.undo_label(), view.doc.redo_label());
    assert!(redo.is_some());
    let before = view.doc.main.paras[0].text.clone();
    // The first command runs, the second is too much.
    const { assert!(10_000 * 3_900 > MAX_CHARACTERS) };
    let two = format!("s/a/b/g; s/b/{}/g", "c".repeat(3_900));
    let sed = crate::advanced::Sed::parse(&two).unwrap();
    assert!(view.sed(&sed).is_err());
    assert_eq!(view.doc.main.paras[0].text, before);
    assert_eq!((view.doc.undo_label(), view.doc.redo_label()), (undo, redo));
    // Redo still brings back what was undone.
    view.doc.redo();
    assert!(view.doc.main.paras[0].text.ends_with('z'));
}

#[test]
fn sed_leaves_tracked_deleted_text_alone() {
    let mut view = DocView::new(Document::new(), "t".into());
    view.type_text("one cat two");
    let sel = view.sel;
    view.doc.props.track_changes = true;
    view.doc.begin("Delete", sel);
    view.doc
        .delete(MAIN, Position::new(0, 4), Position::new(0, 7));
    view.doc.commit(sel);
    view.doc.props.track_changes = false;
    // The word is still in the text, marked as deleted.
    assert_eq!(view.doc.main.paras[0].text, "one cat two");
    assert_eq!(view.search_lines()[0].deleted, [(4, 7)]);
    let sed = crate::advanced::Sed::parse("s/cat/dog/").unwrap();
    assert_eq!(view.sed(&sed), Ok(0));
    assert_eq!(view.doc.main.paras[0].text, "one cat two");
}

#[test]
fn stale_grep_positions_never_split_a_character() {
    let mut view = DocView::new(Document::new(), "t".into());
    view.type_text("caf\u{e9} cat");
    let (mut d, mut st) = crate::advanced_dialog::grep(&view);
    d.set_field("pattern", "cat");
    crate::advanced_dialog::grep_search(&mut st, &mut d, &view);
    d.set_selected("hits", 0);
    // The text changes under the list: the match now points into the
    // middle of the accent, and then past the end of the paragraph.
    for (start, end) in [(4, 5), (500, 600)] {
        st.hits[0].start = start;
        st.hits[0].end = end;
        crate::advanced_dialog::grep_go(&mut st, &mut d, &mut view);
        let (a, b) = view.sel.range();
        let text = &view.doc.main.paras[0].text;
        assert!(text.is_char_boundary(a.offset) && text.is_char_boundary(b.offset));
        // Editing there does not panic.
        view.type_text("x");
    }
}

#[test]
fn grep_searches_again_instead_of_going_to_moved_text() {
    let mut clip = Clipboard::new();
    let mut view = DocView::new(Document::new(), "t".into());
    view.type_text("one fish");
    view.exec(Cmd::NewParagraph, false, &mut clip);
    view.type_text("red fish");
    let (mut d, mut st) = crate::advanced_dialog::grep(&view);
    d.set_field("pattern", "red");
    crate::advanced_dialog::grep_search(&mut st, &mut d, &view);
    assert_eq!(st.hits[0].para, 1);
    // A paragraph goes in at the top: row one's place now holds the
    // first fish, not the red one.
    view.sel = Selection::caret(Position::new(0, 0));
    view.type_text("Title");
    view.exec(Cmd::NewParagraph, false, &mut clip);
    let before = view.sel;
    d.set_selected("hits", 0);
    crate::advanced_dialog::grep_go(&mut st, &mut d, &mut view);
    assert_eq!(view.sel, before, "nothing selected from the old list");
    assert_eq!(st.hits[0].para, 2, "the list is up to date");
    // Now it goes to the red fish.
    crate::advanced_dialog::grep_go(&mut st, &mut d, &mut view);
    assert_eq!(view.sel.range(), (Position::new(2, 0), Position::new(2, 3)));
}

#[test]
fn an_unreadable_hidden_replacement_does_not_stop_a_search() {
    let mut d = crate::advanced_dialog::regex_search(true);
    d.set_field("pattern", "a");
    // \\9 names a group the pattern does not have.
    d.set_field("with", "\\9");
    crate::advanced_dialog::rx_check(&mut d, true);
    assert!(!d.is_enabled("findnext"));
    // Hide the Replace part: the search works, and the text is kept.
    crate::advanced_dialog::rx_switch(&mut d, false);
    crate::advanced_dialog::rx_check(&mut d, false);
    assert!(d.is_enabled("findnext"));
    crate::advanced_dialog::rx_switch(&mut d, true);
    assert_eq!(d.field_text("with"), "\\9");
}

#[test]
fn grep_lists_paragraphs_and_goes_to_the_one_chosen() {
    let mut clip = Clipboard::new();
    let mut view = DocView::new(Document::new(), "t".into());
    view.type_text("one fish");
    view.exec(Cmd::NewParagraph, false, &mut clip);
    view.type_text("two");
    view.exec(Cmd::NewParagraph, false, &mut clip);
    view.type_text("red fish");
    let (mut d, mut st) = crate::advanced_dialog::grep(&view);
    d.set_field("pattern", "fi.h");
    crate::advanced_dialog::grep_search(&mut st, &mut d, &view);
    let found: Vec<usize> = st.hits.iter().map(|h| h.para).collect();
    assert_eq!(found, [0, 2]);
    d.select_row("hits", 1);
    crate::advanced_dialog::grep_go(&mut st, &mut d, &mut view);
    assert_eq!(view.sel.range(), (Position::new(2, 4), Position::new(2, 8)));
    // A bad pattern lists nothing and says so.
    d.set_field("pattern", "(");
    crate::advanced_dialog::grep_search(&mut st, &mut d, &view);
    assert!(st.hits.is_empty());
    assert!(
        d.item_label("status1")
            .starts_with("The pattern is not valid")
    );
}

#[test]
fn page_and_section_breaks_cut_paste_and_delete_like_characters() {
    let mut clip = Clipboard::new();
    let text = |v: &DocView| -> Vec<(String, Mark)> {
        v.doc
            .main
            .paras
            .iter()
            .map(|p| (p.text.clone(), p.mark))
            .collect()
    };
    let page = |t: &str| vec![(t.to_string(), Mark::Paragraph)];

    let mut view = DocView::new(Document::new(), "t".into());
    view.type_text("HelloAfter");
    view.sel = Selection::caret(Position::new(0, 5));
    view.exec(Cmd::PageBreak, false, &mut clip);
    assert_eq!(text(&view), page("Hello\u{c}After"));
    // Cut the break alone, then put it back.
    view.sel = Selection::new(Position::new(0, 5), Position::new(0, 6));
    view.exec(Cmd::Cut, false, &mut clip);
    assert_eq!(text(&view), page("HelloAfter"));
    view.exec(Cmd::Paste, false, &mut clip);
    assert_eq!(text(&view), page("Hello\u{c}After"));
    // Backspace after it and Delete before it both remove it.
    view.sel = Selection::caret(Position::new(0, 6));
    view.exec(Cmd::Backspace, false, &mut clip);
    assert_eq!(text(&view), page("HelloAfter"));
    view.exec(Cmd::Undo, false, &mut clip);
    view.sel = Selection::caret(Position::new(0, 5));
    view.exec(Cmd::DeleteForward, false, &mut clip);
    assert_eq!(text(&view), page("HelloAfter"));

    // A section break is the end of its paragraph; the same keys work.
    let mut view = DocView::new(Document::new(), "t".into());
    view.type_text("One");
    view.exec(Cmd::SectionBreak, false, &mut clip);
    view.type_text("Two");
    let split = vec![
        ("One".to_string(), Mark::SectionBreak),
        ("Two".to_string(), Mark::Paragraph),
    ];
    assert_eq!(text(&view), split);
    view.sel = Selection::new(Position::new(0, 3), Position::new(1, 0));
    view.exec(Cmd::Cut, false, &mut clip);
    assert_eq!(text(&view), page("OneTwo"));
    view.exec(Cmd::Paste, false, &mut clip);
    assert_eq!(text(&view), split);
    view.sel = Selection::caret(Position::new(1, 0));
    view.exec(Cmd::Backspace, false, &mut clip);
    assert_eq!(text(&view), page("OneTwo"));
    view.exec(Cmd::Undo, false, &mut clip);
    view.sel = Selection::caret(Position::new(0, 3));
    view.exec(Cmd::DeleteForward, false, &mut clip);
    assert_eq!(text(&view), page("OneTwo"));
}

#[test]
fn save_anyway_shows_what_the_file_holds_and_undo_takes_it_back() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let mut clip = Clipboard::new();
    let doc = quill_core::text::from_plain_text("One\nTwo\nThree");
    let mut view = DocView::new(doc.clone(), "t".into());
    view.update_layout(&mut fonts);
    // As if the file read back with the middle paragraph changed and a
    // paragraph added.
    let mut back = doc;
    back.main.paras[1].pap.left += 720;
    let extra = back.main.paras[2].clone();
    back.main.paras.push(extra);
    assert!(view.doc.match_saved(&back, "Save Anyway", view.sel));
    view.invalidate_layout();
    view.doc.mark_saved();
    view.update_layout(&mut fonts);
    assert_eq!(view.layout_cache.layouts.len(), 4);
    assert!(view.layout_cache.layouts.iter().all(Option::is_some));
    assert_eq!(view.doc.main, back.main);
    assert!(!view.doc.is_modified());
    view.exec(Cmd::Undo, false, &mut clip);
    view.update_layout(&mut fonts);
    assert_eq!(view.layout_cache.layouts.len(), 3);
    assert_eq!(view.doc.main.paras[1].pap.left, 0);
    assert!(view.doc.is_modified());
}

#[test]
fn a_page_break_at_the_end_shows_the_next_page_as_a_line_break_does() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let mut clip = Clipboard::new();
    let texts =
        |v: &DocView| -> Vec<String> { v.doc.main.paras.iter().map(|p| p.text.clone()).collect() };
    // A document ending in a page break, as an imported one can: the
    // break has an empty line after it, on a page of its own.
    let mut view = DocView::new(quill_core::text::from_plain_text("Hello\u{c}"), "t".into());
    view.update_layout(&mut fonts);
    let spans = |v: &DocView| -> Vec<(usize, usize, bool)> {
        v.layout_cache.layouts[0]
            .as_ref()
            .unwrap()
            .lines
            .iter()
            .map(|x| (x.start, x.end, x.hard_break))
            .collect()
    };
    assert_eq!(spans(&view), [(0, 5, false), (5, 6, true), (6, 6, false)]);
    assert_eq!(view.pagination.pages.len(), 2);
    // In the middle of a document the empty line takes no room: the
    // next paragraph starts the new page, at the top.
    let mut view = DocView::new(
        quill_core::text::from_plain_text("Hello\u{c}\nNext"),
        "t".into(),
    );
    view.update_layout(&mut fonts);
    assert_eq!(spans(&view), [(0, 5, false), (5, 6, true), (6, 6, false)]);
    assert_eq!(view.pagination.pages.len(), 2);
    assert_eq!(
        (view.pagination.pages[1].para, view.pagination.pages[1].line),
        (1, 0)
    );
    assert_eq!(view.pagination.pages[1].y, view.layout_cache.tops[1]);
    // Insert Page Break at the end of a paragraph adds no paragraph:
    // the insertion point is on that empty line, on the new page.
    let mut view = DocView::new(Document::new(), "t".into());
    view.type_text("Hello");
    view.exec(Cmd::PageBreak, false, &mut clip);
    assert_eq!(texts(&view), ["Hello\u{c}"]);
    assert_eq!(view.sel, Selection::caret(Position::new(0, 6)));
    view.update_layout(&mut fonts);
    assert_eq!(view.pagination.pages.len(), 2);
    view.type_text("After");
    assert_eq!(texts(&view), ["Hello\u{c}After"]);
    // One Undo takes the break back.
    view.sel = Selection::caret(Position::new(0, 11));
    view.exec(Cmd::PageBreak, false, &mut clip);
    view.exec(Cmd::Undo, false, &mut clip);
    assert_eq!(texts(&view), ["Hello\u{c}After"]);
}

#[test]
fn arrows_cross_a_continuous_section_break_in_normal_view() {
    let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
        return;
    };
    let mut clip = Clipboard::new();
    let mut view = DocView::new(Document::new(), "Breaks".into());
    view.type_text("Same width");
    view.exec(Cmd::SectionBreakContinuous, false, &mut clip);
    view.type_text("Same width");
    view.update_layout(&mut fonts);
    let before = Position::new(0, 4);
    let after = Position::new(1, 4);
    view.set_caret(before, false);
    view.exec(Cmd::Down, false, &mut clip);
    assert_eq!(view.sel, Selection::caret(after));
    view.exec(Cmd::Up, false, &mut clip);
    assert_eq!(view.sel, Selection::caret(before));
    view.exec(Cmd::Down, true, &mut clip);
    assert_eq!(view.sel, Selection::new(before, after));
}

#[test]
fn page_layout_reveals_a_break_before_the_next_paragraph() {
    let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
        return;
    };
    let mut clip = Clipboard::new();
    let mut doc = quill_core::text::from_plain_text("Before\nAfter");
    doc.main.paras[0].pap.after = 240;
    let mut view = DocView::new(doc, "Breaks".into());
    view.page_view = true;
    view.area = Rect::new(0.0, 0.0, 800.0, 600.0);
    view.update_layout(&mut fonts);
    view.sel = Selection::caret(Position::new(0, 6));
    view.exec(Cmd::PageBreak, false, &mut clip);
    view.update_layout(&mut fonts);
    assert_eq!(view.pagination.pages.len(), 2);
    assert_eq!(view.sel.focus, Position::new(0, 7));
    assert_eq!(view.caret_page(), 1);
    view.scroll_to_caret();
    assert!(view.scroll_y > 0.0);
    view.exec(Cmd::Undo, false, &mut clip);
    view.update_layout(&mut fonts);
    assert_eq!(view.pagination.pages.len(), 1);
    assert_eq!(view.sel.focus, Position::new(0, 6));
}

#[test]
fn a_page_break_stands_on_its_own_line_between_the_text_around_it() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let mut clip = Clipboard::new();
    let mut view = DocView::new(Document::new(), "t".into());
    view.type_text("HelloAfter");
    view.sel = Selection::caret(Position::new(0, 5));
    view.exec(Cmd::PageBreak, false, &mut clip);
    view.update_layout(&mut fonts);
    let l = view.layout_cache.layouts[0].as_ref().unwrap();
    let spans: Vec<_> = l
        .lines
        .iter()
        .map(|x| (x.start, x.end, x.hard_break))
        .collect();
    assert_eq!(spans, [(0, 5, false), (5, 6, true), (6, 11, false)]);
}

#[test]
fn paragraph_formats_stop_at_a_selection_ending_at_a_paragraph_start() {
    // Selecting "Alpha" through the start of "Beta" centers only Alpha,
    // whichever way the selection was made.
    let mut clip = Clipboard::new();
    for backward in [false, true] {
        let mut view = DocView::new(Document::new(), "t".into());
        view.type_text("Alpha");
        view.exec(Cmd::NewParagraph, false, &mut clip);
        view.type_text("Beta");
        let (a, b) = (Position::new(0, 0), Position::new(1, 0));
        view.sel = if backward {
            Selection::new(b, a)
        } else {
            Selection::new(a, b)
        };
        view.exec(Cmd::AlignCenter, false, &mut clip);
        let align = |i: usize| view.doc.main.paras[i].pap.align;
        assert_ne!(align(0), align(1), "backward: {backward}");
    }
}

#[test]
fn undo_takes_back_a_format_chosen_with_nothing_typed() {
    let mut clip = Clipboard::new();
    let mut view = DocView::new(Document::new(), "t".into());
    view.exec(Cmd::Bold, false, &mut clip);
    assert_eq!(view.undo_label(), "Undo Formatting");
    view.exec(Cmd::Undo, false, &mut clip);
    view.type_text("abc");
    assert!(!view.doc.main.paras[0].chp_of_char(0).bold);
    // Once typed, Undo takes back the typing as usual.
    let mut view = DocView::new(Document::new(), "t".into());
    view.exec(Cmd::Bold, false, &mut clip);
    view.type_text("abc");
    assert!(view.doc.main.paras[0].chp_of_char(0).bold);
    view.exec(Cmd::Undo, false, &mut clip);
    assert_eq!(view.doc.main.paras[0].text, "");
}
#[test]
fn shift_f3_cycles_the_case() {
    let mut clip = Clipboard::new();
    let mut view = DocView::new(Document::new(), "t".into());
    view.type_text("big red dog");
    view.sel = Selection::new(Position::new(0, 0), Position::new(0, 11));
    let mut seen = Vec::new();
    for _ in 0..3 {
        view.exec(Cmd::CycleCase, false, &mut clip);
        seen.push(view.doc.main.paras[0].text.clone());
    }
    assert_eq!(seen, ["BIG RED DOG", "Big Red Dog", "big red dog"]);
    // With nothing selected, the word at the insertion point.
    view.sel = Selection::caret(Position::new(0, 5));
    view.exec(Cmd::CycleCase, false, &mut clip);
    assert_eq!(view.doc.main.paras[0].text, "big RED dog");
    assert_eq!(view.sel, Selection::caret(Position::new(0, 5)));
}
#[test]
fn a_font_chosen_at_the_insertion_point_carries_on_after_return() {
    let mut clip = Clipboard::new();
    let mut v = DocView::new(Document::new(), "t".into());
    let typewriter = v.doc.font_id("American Typewriter");
    let normal = v.doc.main.paras[0].mark_chp.font;
    assert_ne!(typewriter, normal);
    v.format_chars("Font", |c| c.font = typewriter);
    // A typo put right: Backspace forgets the chosen format, so Return
    // has to take it from the text before the insertion point.
    v.type_text("Helloo");
    v.exec(Cmd::Backspace, false, &mut clip);
    v.exec(Cmd::NewParagraph, false, &mut clip);
    v.type_text("World");
    assert_eq!(v.doc.main.paras[1].chp_of_char(0).font, typewriter);
    // Chosen and then Return straight away, before typing anything.
    v.exec(Cmd::NewParagraph, false, &mut clip);
    let bold = !v.current_chp().bold;
    v.format_chars("Bold", |c| c.bold = bold);
    v.exec(Cmd::NewParagraph, false, &mut clip);
    v.type_text("Again");
    let c = v.doc.main.paras[3].chp_of_char(0);
    assert_eq!((c.font, c.bold), (typewriter, bold));
    // Return in the middle of a paragraph splits it as before.
    v.sel = Selection::caret(Position::new(1, 2));
    v.exec(Cmd::NewParagraph, false, &mut clip);
    assert_eq!(v.doc.main.paras[2].text, "rld");
    assert_eq!(v.doc.main.paras[2].chp_of_char(0).font, typewriter);
}

/// "Before", a 2 by 2 table holding a, b, c, d, then "After".
fn with_table(clip: &mut Clipboard) -> DocView {
    // The cells are typed in lowercase to tell them apart.
    crate::settings::update(|s| s.auto_capitalize = false);
    let mut v = DocView::new(Document::new(), "t".into());
    v.type_text("Before");
    v.exec(Cmd::NewParagraph, false, clip);
    v.type_text("After");
    v.doc.insert_table(MAIN, Position::new(1, 0), 2, 2, 1440);
    for (p, t) in [(1, "a"), (2, "b"), (4, "c"), (5, "d")] {
        v.sel = Selection::caret(Position::new(p, 0));
        v.type_text(t);
    }
    v.doc.forget_history();
    v
}

/// Each paragraph's text, with T for a table paragraph and c or r for
/// a cell or row end.
fn shape(v: &DocView) -> String {
    v.doc
        .main
        .paras
        .iter()
        .map(|p| {
            let kind = match p.mark {
                Mark::CellEnd => "c",
                Mark::RowEnd => "r",
                _ => "",
            };
            let t = if p.pap.in_table { "T" } else { "" };
            format!("{}{t}{kind}", p.text)
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A 3 by 3 table with "r0c0" and so on in its cells, then an empty
/// paragraph. Cell (r, k) is paragraph 4r + k.
fn grid() -> DocView {
    let mut v = DocView::new(Document::new(), "t".into());
    v.doc.insert_table(MAIN, Position::new(0, 0), 3, 3, 1440);
    for r in 0..3 {
        for k in 0..3 {
            v.sel = Selection::caret(Position::new(4 * r + k, 0));
            v.type_text(&format!("r{r}c{k}"));
        }
    }
    v.doc.forget_history();
    v
}

#[test]
fn dragging_across_cells_selects_a_rectangle_of_whole_cells() {
    let mut clip = Clipboard::new();
    let mut v = grid();
    // From the middle of r0c1 to the middle of r1c2.
    v.sel = Selection::new(Position::new(1, 2), Position::new(6, 1));
    let block = v.cell_block().unwrap();
    assert_eq!((block.rows.len(), block.from, block.to), (2, 1, 2));
    assert_eq!(block.cells(), [(1, 1), (2, 2), (5, 5), (6, 6)]);
    // Dragged up and to the left, it is the same rectangle.
    v.sel = Selection::new(Position::new(6, 1), Position::new(1, 2));
    assert_eq!(v.cell_block(), Some(block));
    // Within one cell it is ordinary text.
    v.sel = Selection::new(Position::new(1, 0), Position::new(1, 2));
    assert!(v.cell_block().is_none());

    // Bold goes on the selected cells only, all of their text.
    v.sel = Selection::new(Position::new(1, 2), Position::new(6, 1));
    v.exec(Cmd::Bold, false, &mut clip);
    let bold = |v: &DocView, p: usize| v.doc.main.paras[p].chp_at(0).bold;
    assert!([1, 2, 5, 6].iter().all(|&p| bold(&v, p)));
    assert!([0, 4, 8, 9, 10].iter().all(|&p| !bold(&v, p)));
    assert!(v.doc.main.paras[1].chp_of_char(0).bold);

    // Copy makes a 2 by 2 table of just those cells.
    let block = v.cell_block().unwrap();
    let frag = v
        .doc
        .copy_cells(MAIN, &block.rows, block.from, block.to, 9360);
    let rows: Vec<_> = frag
        .paras
        .iter()
        .filter(|p| p.mark == Mark::RowEnd)
        .collect();
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .all(|r| r.row.as_ref().unwrap().cells.len() == 2)
    );
    assert_eq!(frag.paras[0].text, "r0c1");

    // Delete empties them and leaves the table in shape.
    v.exec(Cmd::Backspace, false, &mut clip);
    let text = |v: &DocView, p: usize| v.doc.main.paras[p].text.clone();
    assert!([1, 2, 5, 6].iter().all(|&p| text(&v, p).is_empty()));
    assert_eq!(text(&v, 0), "r0c0");
    assert_eq!(text(&v, 10), "r2c2");
    assert_eq!(table::table_rows(&v.doc.main.paras, 0).len(), 3);
    assert_eq!(v.sel, Selection::caret(Position::new(1, 0)));
    v.exec(Cmd::Undo, false, &mut clip);
    assert_eq!(text(&v, 6), "r1c2");
}

#[test]
fn pasting_into_selected_cells_fills_them_one_for_one() {
    let mut clip = Clipboard::without_system();
    let mut v = grid();
    let text = |v: &DocView, p: usize| v.doc.main.paras[p].text.clone();
    // Copy the first row's first two cells, paste into a block that
    // starts at r1c0: the two cells land there, the rest is untouched.
    v.sel = Selection::new(Position::new(0, 1), Position::new(1, 1));
    v.exec(Cmd::Copy, false, &mut clip);
    v.sel = Selection::new(Position::new(4, 1), Position::new(10, 1));
    v.exec(Cmd::Paste, false, &mut clip);
    assert_eq!(text(&v, 4), "r0c0");
    assert_eq!(text(&v, 5), "r0c1");
    assert_eq!(text(&v, 6), "r1c2");
    assert_eq!(text(&v, 8), "r2c0");
    assert_eq!(table::table_rows(&v.doc.main.paras, 0).len(), 3);
    v.exec(Cmd::Undo, false, &mut clip);
    assert_eq!(text(&v, 4), "r1c0");

    // One value fills every selected cell.
    v.sel = Selection::new(Position::new(2, 0), Position::new(2, 4));
    v.exec(Cmd::Copy, false, &mut clip);
    v.sel = Selection::new(Position::new(4, 1), Position::new(9, 1));
    v.exec(Cmd::Paste, false, &mut clip);
    assert!([4, 5, 8, 9].iter().all(|&p| text(&v, p) == "r0c2"));
    assert_eq!(text(&v, 6), "r1c2");
    assert_eq!(text(&v, 10), "r2c2");

    // Text from another program: tabs across, line ends down.
    let mut other = Clipboard::without_system();
    other.put_text("x\ty\nz\tw");
    v.sel = Selection::new(Position::new(0, 1), Position::new(5, 1));
    v.exec(Cmd::Paste, false, &mut other);
    assert_eq!([0, 1, 4, 5].map(|p| text(&v, p)), ["x", "y", "z", "w"]);
    assert_eq!(text(&v, 2), "r0c2");
}

#[test]
fn pasting_cells_brings_their_notes() {
    let mut clip = Clipboard::without_system();
    let mut v = grid();
    // A footnote in r0c0, with text.
    let base = v.doc.main.paras[0].chp_at(0);
    let end = v.doc.main.paras[0].len();
    let id = v.doc.insert_note(Position::new(0, end), base, None);
    let at = v.doc.note_text_start(id).unwrap();
    let chp = v.doc.notes.paras[at.para].mark_chp;
    v.doc
        .insert_text(quill_core::StoryId::Notes, at, "Cell note.", chp);
    v.doc.forget_history();
    let refs = |v: &DocView| quill_core::notes::note_ids(&v.doc.main.paras).len();
    assert_eq!(refs(&v), 1);
    // Copy the first row's first two cells, and paste them one row down.
    v.sel = Selection::new(Position::new(0, 1), Position::new(1, 1));
    v.exec(Cmd::Copy, false, &mut clip);
    v.sel = Selection::new(Position::new(4, 1), Position::new(10, 1));
    v.exec(Cmd::Paste, false, &mut clip);
    // The copy has a note of its own, with the same text.
    assert_eq!(refs(&v), 2);
    let notes: Vec<&str> = v.doc.notes.paras.iter().map(|p| p.text.as_str()).collect();
    assert_eq!(notes.iter().filter(|t| t.contains("Cell note.")).count(), 2);
}

#[test]
fn headers_are_laid_out_again_when_the_page_or_its_numbering_changes() {
    let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
        return;
    };
    let mut v = DocView::new(Document::new(), "t".into());
    v.type_text("Body");
    // A header of many words, and one that shows the page number.
    let long = "word ".repeat(120);
    let at = StoryId::Header.header_index();
    let para = |text: &str| Paragraph::with_text(text, CharProps::default(), ParaProps::default());
    v.doc.headers[at] = quill_core::Story {
        paras: vec![para(&long)],
    };
    v.update_layout(&mut fonts);
    let height = |v: &DocView| -> f32 {
        v.story_layout
            .hf
            .values()
            .next()
            .map(|ls| ls.iter().map(|l| l.height).sum())
            .unwrap()
    };
    let before = height(&v);
    // A narrower page wraps the header onto more lines.
    v.edit_document_props("Page", |p| p.page_width -= 4000);
    v.update_layout(&mut fonts);
    assert!(height(&v) > before, "{} vs {before}", height(&v));

    // The page number's look: the same header, a different number.
    let number = format!("{}", chars::FIELD_PAGE);
    v.doc.headers[at] = quill_core::Story {
        paras: vec![para(&number)],
    };
    v.story_layout.hf_dirty = true;
    v.update_layout(&mut fonts);
    let glyph = |v: &DocView| v.story_layout.hf.values().next().unwrap()[0].fields[0].1[0].id;
    let arabic = glyph(&v);
    v.doc.section.restart_page_numbers = true;
    v.doc.section.page_number_start = 3;
    v.invalidate_layout();
    v.update_layout(&mut fonts);
    assert_eq!(v.page_number(0).0, 3);
    assert_eq!(v.page_sections().number[0].0, 3);
    assert_ne!(glyph(&v), arabic);

    v.doc.section.page_number_format = quill_core::PageNumberFormat::UpperRoman;
    v.invalidate_layout();
    v.update_layout(&mut fonts);
    assert_ne!(glyph(&v), arabic);
}

#[test]
fn the_page_count_field_shows_the_pages_in_the_document() {
    let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
        return;
    };
    let mut v = DocView::new(Document::new(), "t".into());
    v.type_text(&format!("Total pages: {}", chars::FIELD_PAGES));
    let at = StoryId::Header.header_index();
    v.doc.headers[at] = quill_core::Story {
        paras: vec![Paragraph::with_text(
            &chars::FIELD_PAGES.to_string(),
            CharProps::default(),
            ParaProps::default(),
        )],
    };
    v.update_layout(&mut fonts);
    let glyph = |v: &DocView| v.story_layout.hf.values().next().unwrap()[0].fields[0].1[0].id;
    let one = glyph(&v);
    let body_glyph = |v: &DocView| v.layout(0).fields[0].1[0].id;
    assert_eq!(body_glyph(&v), one);
    // A second page changes what every page's header shows.
    v.exec(Cmd::PageBreak, false, &mut Clipboard::new());
    v.type_text("More");
    v.invalidate_layout();
    v.update_layout(&mut fonts);
    assert_eq!(v.pagination.pages.len(), 2);
    assert_ne!(glyph(&v), one);
    assert_eq!(body_glyph(&v), glyph(&v));
}

#[test]
fn cell_alignment_goes_on_each_selected_cell() {
    use quill_core::props::VAlign;
    let mut v = grid();
    v.sel = Selection::new(Position::new(4, 1), Position::new(9, 1));
    v.align_cells(VAlign::Bottom, Align::Center);
    let paras = &v.doc.main.paras;
    let rows = table::table_rows(paras, 0);
    let valign = |r: usize, k: usize| table::row_props(paras, &rows[r], 9360).cells[k].valign;
    assert_eq!(valign(1, 0), VAlign::Bottom);
    assert_eq!(valign(2, 1), VAlign::Bottom);
    assert_eq!(valign(1, 2), VAlign::Top);
    assert_eq!(valign(0, 0), VAlign::Top);
    assert_eq!(paras[5].pap.align, Align::Center);
    assert_eq!(paras[6].pap.align, Align::Left);
    // With just an insertion point, its own cell.
    v.sel = Selection::caret(Position::new(10, 0));
    v.align_cells(VAlign::Center, Align::Right);
    assert_eq!(v.cell_alignment(), Some((VAlign::Center, Align::Right)));
    v.sel = Selection::caret(Position::new(4, 0));
    assert_eq!(v.cell_alignment(), Some((VAlign::Bottom, Align::Center)));
}

#[test]
fn centered_and_bottom_cells_sit_lower_in_a_tall_row() {
    use quill_core::props::VAlign;
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    let mut v = grid();
    // Cell r0c0 gets three lines, so the first row is three lines tall.
    v.sel = Selection::caret(Position::new(0, 4));
    let mut clip = Clipboard::new();
    v.exec(Cmd::NewParagraph, false, &mut clip);
    v.exec(Cmd::NewParagraph, false, &mut clip);
    v.sel = Selection::caret(Position::new(3, 0));
    v.align_cells(VAlign::Center, Align::Left);
    v.sel = Selection::caret(Position::new(4, 0));
    v.align_cells(VAlign::Bottom, Align::Left);
    v.update_layout(&mut fonts);
    let line = v.layout_cache.tops[1] - v.layout_cache.tops[0];
    assert!(
        (v.layout_cache.tops[3] - (v.layout_cache.tops[0] + line)).abs() < 1.5,
        "centered"
    );
    assert!(
        (v.layout_cache.tops[4] - (v.layout_cache.tops[0] + 2.0 * line)).abs() < 1.5,
        "bottom"
    );
}

#[test]
fn a_right_click_in_any_selected_cell_keeps_the_selection() {
    let mut clip = Clipboard::new();
    let mut v = with_table(&mut clip);
    let (first, second) = {
        let rows = quill_core::table::table_rows(&v.doc.main.paras, 2);
        (rows[0].cells[0].0, rows[1].cells[0].0)
    };
    v.sel = Selection::new(Position::new(first, 0), Position::new(second, 0));
    let sel = v.sel;
    // The second cell is at the end of the range, and past it.
    v.context_at(Position::new(second, 1), false);
    assert_eq!(v.sel, sel);
    // Outside the block the selection goes, as anywhere else.
    v.context_at(Position::new(first + 1, 0), false);
    assert!(v.sel.is_empty());
}

#[test]
fn a_selected_table_has_no_hyperlink_in_its_context_menu() {
    let mut clip = Clipboard::new();
    let mut v = with_table(&mut clip);
    v.sel = Selection::caret(Position::new(2, 0));
    v.exec(Cmd::SelectTable, false, &mut clip);
    let (menu, _) = crate::app_menus::context_menu(&v, false, false);
    assert!(!menu.items.iter().any(|i| i.label.starts_with("Hyperlink")));
    assert!(
        menu.items
            .iter()
            .any(|i| i.label.starts_with("Borders and"))
    );
}

#[test]
fn whole_tables_cut_copy_and_paste_in_one_piece() {
    let mut clip = Clipboard::new();
    let table = "aTc bTc Tr cTc dTc Tr";
    let mut v = with_table(&mut clip);
    assert_eq!(shape(&v), format!("Before {table} After"));
    v.sel = Selection::caret(Position::new(2, 0));
    v.exec(Cmd::SelectTable, false, &mut clip);
    // Every cell shows as selected, though the selection ends past them.
    let block = v.selected_cells().unwrap();
    assert_eq!((block.rows.len(), block.from, block.to), (2, 0, 1));
    v.exec(Cmd::Cut, false, &mut clip);
    assert_eq!(shape(&v), "Before After");
    v.exec(Cmd::Undo, false, &mut clip);
    assert_eq!(shape(&v), format!("Before {table} After"));

    // Pasted in the middle of a paragraph, the table splits it.
    v.exec(Cmd::SelectTable, false, &mut clip);
    v.exec(Cmd::Copy, false, &mut clip);
    v.sel = Selection::caret(Position::new(0, 3));
    v.exec(Cmd::Paste, false, &mut clip);
    assert_eq!(shape(&v), format!("Bef {table} ore {table} After"));
    assert_eq!(v.sel, Selection::caret(Position::new(7, 0)));
    v.exec(Cmd::Undo, false, &mut clip);

    // At the start of a paragraph, it goes before it.
    v.sel = Selection::caret(Position::new(0, 0));
    v.exec(Cmd::Paste, false, &mut clip);
    assert_eq!(shape(&v), format!("{table} Before {table} After"));
    v.exec(Cmd::Undo, false, &mut clip);

    // Inside a cell, the table arrives as a table in that cell, after
    // the text before the insertion point and before the text after.
    v.sel = Selection::caret(Position::new(2, 1));
    v.exec(Cmd::Paste, false, &mut clip);
    assert_eq!(
        shape(&v),
        format!("Before aTc bT {table} Tc Tr cTc dTc Tr After")
    );
    let levels: Vec<u8> = v.doc.main.paras.iter().map(|p| p.pap.level()).collect();
    assert_eq!(levels, [0, 1, 1, 2, 2, 2, 2, 2, 2, 1, 1, 1, 1, 1, 0]);
    v.exec(Cmd::Undo, false, &mut clip);

    // Cells copied without the rest of their row paste as a table of
    // just those cells.
    v.sel = Selection::new(Position::new(1, 0), Position::new(2, 1));
    v.exec(Cmd::Copy, false, &mut clip);
    v.sel = Selection::caret(Position::new(7, 5));
    v.exec(Cmd::Paste, false, &mut clip);
    assert_eq!(shape(&v), format!("Before {table} After aTc bTc Tr "));
}

/// An outer table of one row and two cells; the first holds "before",
/// a table of one row and two cells ("in1", "in2") and "after".
fn nested_view() -> DocView {
    let mut doc = Document::new();
    doc.insert_table(MAIN, Position::new(0, 0), 1, 2, 4000);
    let chp = doc.styles.get(0).chp;
    doc.insert_text(MAIN, Position::new(0, 0), "before", chp);
    doc.split_paragraph(MAIN, Position::new(0, 6));
    doc.insert_table(MAIN, Position::new(1, 0), 1, 2, 1500);
    doc.insert_text(MAIN, Position::new(1, 0), "in1", chp);
    doc.insert_text(MAIN, Position::new(2, 0), "in2", chp);
    doc.insert_text(MAIN, Position::new(4, 0), "after", chp);
    doc.insert_text(MAIN, Position::new(5, 0), "side", chp);
    doc.forget_history();
    DocView::new(doc, "T".into())
}

#[test]
fn a_cell_merged_down_inside_a_nested_table_shares_its_rows() {
    use quill_core::{Position, StoryId, VMerge};

    let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
        return;
    };
    let mut doc = quill_core::Document::new();
    doc.insert_table(StoryId::Main, Position::new(0, 0), 1, 1, 6000);
    doc.insert_table(StoryId::Main, Position::new(0, 0), 2, 2, 2000);
    let rows: Vec<usize> = (0..doc.main.paras.len())
        .filter(|&p| doc.main.paras[p].row.is_some() && doc.main.paras[p].pap.level() == 2)
        .collect();
    assert_eq!(rows.len(), 2, "the second table is inside the first");
    let chp = doc.styles.get(0).chp;
    doc.main.paras[0].insert(0, "one", chp);
    let mut at = Position::new(0, 3);
    for _ in 0..3 {
        at = doc.split_paragraph(StoryId::Main, at);
    }
    for (i, end) in rows.iter().enumerate() {
        let cell = &mut doc.main.paras[end + 3].row.as_mut().unwrap().cells[0];
        cell.vmerge = if i == 0 {
            VMerge::Restart
        } else {
            VMerge::Continue
        };
    }
    let mut view = DocView::new(doc, "Nested merge".into());
    view.page_view = true;
    view.area = crate::canvas::Rect::new(0.0, 0.0, 900.0, 700.0);
    view.update_layout(&mut fonts);
    let nested = &view.layout_cache.blocks[0].row.as_ref().unwrap().nested;
    let line = nested[0].height;
    // The four lines run beside both rows: the first stays one line tall
    // and the second takes the rest.
    assert!(nested[1].height > 2.5 * line, "{line} {}", nested[1].height);
    assert_eq!(nested[0].geom.joined_below, [true, false]);
    assert_eq!(nested[1].geom.joined_above, [true, false]);
}

#[test]
fn rows_of_a_merged_cell_grow_to_hold_its_text() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let mut doc = quill_core::text::from_plain_text("one\ttwo\nthree\tfour");
    doc.convert_to_table(MAIN, 0, 1, quill_core::table::Convert::Tabs, |_| 2000);
    let rows = quill_core::table::table_rows(&doc.main.paras, 0);
    doc.merge_cells_down(MAIN, &rows, &[0, 0], 8640);
    // Six lines in the merged cell, one in each of the others.
    let chp = doc.main.paras[0].chp_at(0);
    for i in 0..5 {
        doc.split_paragraph(MAIN, Position::new(i, doc.main.paras[i].len()));
        doc.insert_text(MAIN, Position::new(i + 1, 0), "more", chp);
    }
    doc.forget_history();
    let mut v = DocView::new(doc, "T".into());
    v.area = Rect::new(0.0, 0.0, 800.0, 600.0);
    v.update_layout(&mut fonts);
    let rows: Vec<&Block> = v
        .layout_cache
        .blocks
        .iter()
        .filter(|b| b.row.is_some())
        .collect();
    assert_eq!(rows.len(), 2);
    let (top, under) = (rows[0].row.as_ref().unwrap(), rows[1].row.as_ref().unwrap());
    assert_eq!(top.joined_below, [true, false]);
    assert_eq!(under.joined_above, [true, false]);
    // The two rows together hold the merged cell's six paragraphs.
    let line = v.layout(1).height;
    assert!(rows[0].height + rows[1].height >= 6.0 * line - 0.5);
    assert!(rows[0].height < 2.0 * line + 0.5);
    // A click under the merge lands in the top cell.
    let x = top.cells[0].2 + 5.0;
    let (at, _) = v.hit_doc(x, rows[1].top + 1.0);
    assert!(at.para <= top.cells[0].1);
}

#[test]
fn a_table_two_levels_in_is_drawn_after_the_one_holding_it() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let mut v = nested_view();
    v.doc.insert_table(MAIN, Position::new(1, 0), 1, 2, 600);
    v.area = Rect::new(0.0, 0.0, 800.0, 600.0);
    v.update_layout(&mut fonts);
    // Rows are drawn in this order: the middle table's shading must go
    // down before the deepest table's lines.
    let row = v.layout_cache.blocks[0].row.as_ref().unwrap();
    let levels: Vec<u8> = row.nested.iter().map(|n| n.level).collect();
    assert_eq!(levels, [2, 3]);
}

#[test]
fn a_table_in_a_cell_is_laid_out_inside_the_cell() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let mut v = nested_view();
    v.area = Rect::new(0.0, 0.0, 800.0, 600.0);
    v.update_layout(&mut fonts);
    let levels: Vec<u8> = v.doc.main.paras.iter().map(|p| p.pap.level()).collect();
    assert_eq!(levels, [1, 2, 2, 2, 1, 1, 1, 0]);
    // One block for the outer row, with the inner row in it.
    let b = &v.layout_cache.blocks[0];
    let row = b.row.as_ref().unwrap();
    assert_eq!((b.first, b.last), (0, 6));
    assert_eq!(row.nested.len(), 1);
    let inner = &row.nested[0];
    let (outer_x0, outer_x1) = (row.cells[0].2, row.cells[0].3);
    assert!(inner.geom.cells[0].2 >= outer_x0);
    assert!(inner.geom.cells[1].3 <= outer_x1 + 0.01);
    // Text sits in order: before, the inner cells side by side, after.
    assert!(v.layout_cache.tops[0] < v.layout_cache.tops[1]);
    assert_eq!(v.layout_cache.tops[1], v.layout_cache.tops[2]);
    assert!(v.layout_cache.xs[1] < v.layout_cache.xs[2]);
    assert!(v.layout_cache.tops[4] >= inner.top + inner.height - 0.01);
    // The second outer cell starts at the row's top.
    assert_eq!(v.layout_cache.tops[5], b.top);
    assert!(b.height >= v.layout_cache.tops[4] + v.layout(4).height - b.top - 0.01);
    // A point in the second inner cell hits its text.
    let (x, y) = (v.layout_cache.xs[2] + 1.0, v.layout_cache.tops[2] + 1.0);
    assert_eq!(v.hit_doc(x, y).0.para, 2);
    let (x, y) = (v.layout_cache.xs[1] + 1.0, v.layout_cache.tops[1] + 1.0);
    assert_eq!(v.hit_doc(x, y).0.para, 1);
    let (x, y) = (v.layout_cache.xs[4] + 1.0, v.layout_cache.tops[4] + 1.0);
    assert_eq!(v.hit_doc(x, y).0.para, 4);
}

/// The x of a point well inside the first cell of the outer row.
fn row_x(v: &DocView) -> f32 {
    v.layout_cache.blocks[0].row.as_ref().unwrap().cells[0].2 + 12.0
}
#[test]
fn a_table_at_the_end_of_a_cell_leaves_only_a_sliver_below_it() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    // An empty cell with a table in it: nothing before, nothing after.
    let mut doc = Document::new();
    doc.insert_table(MAIN, Position::new(0, 0), 1, 2, 4000);
    doc.insert_table(MAIN, Position::new(0, 0), 1, 1, 1500);
    doc.forget_history();
    let mut v = DocView::new(doc, "T".into());
    v.area = Rect::new(0.0, 0.0, 800.0, 600.0);
    v.update_layout(&mut fonts);
    let b = &v.layout_cache.blocks[0];
    let inner = &b.row.as_ref().unwrap().nested[0];
    // The row ends just under the inner row.
    let gap = b.top + b.height - (inner.top + inner.height);
    assert!(gap > 0.0 && gap <= 3.01, "{gap}");
    // Typing under the table makes room for the text.
    v.sel = Selection::caret(Position::new(2, 0));
    v.type_text("after");
    v.update_layout(&mut fonts);
    let b = &v.layout_cache.blocks[0];
    let inner = &b.row.as_ref().unwrap().nested[0];
    assert!(b.top + b.height - (inner.top + inner.height) > 8.0);
}

#[test]
fn dragging_after_a_double_click_grows_by_character() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let mut v = DocView::new(Document::new(), "Drag".into());
    v.area = Rect::new(0.0, 0.0, 800.0, 600.0);
    v.type_text("alpha bravo charlie");
    v.update_layout(&mut fonts);
    let at = |v: &DocView, offset: usize| {
        let (x, top, h) = v.caret_geometry(Position::new(0, offset), false);
        v.to_window(x + 1.0, top + h / 2.0)
    };
    // Double-click inside "alpha", then drag into the middle of "bravo".
    let (wx, wy) = at(&v, 2);
    v.mouse_down(wx, wy, false, false);
    v.mouse_down(wx, wy, false, false);
    assert_eq!(v.sel.range(), (Position::new(0, 0), Position::new(0, 6)));
    let (dx, dy) = at(&v, 8);
    v.mouse_drag(dx, dy);
    v.mouse_up();
    assert_eq!(v.sel.range(), (Position::new(0, 0), Position::new(0, 8)));
}

#[test]
fn dragging_a_cell_border_changes_cell_widths_and_row_heights() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let mut clip = Clipboard::new();
    let mut v = nested_view();
    v.area = Rect::new(0.0, 0.0, 800.0, 600.0);
    v.update_layout(&mut fonts);
    let widths = |v: &DocView, para: usize| -> Vec<i32> {
        let paras = &v.doc.main.paras;
        let row = table::row_at(paras, para).unwrap();
        let props = table::row_props(paras, &row, 9000);
        props.cells.iter().map(|c| c.width).collect()
    };
    assert_eq!(widths(&v, 1), [1500, 1500]);

    // The border between the two inner cells: 10 points is 200 twips,
    // taken from the cell on its right.
    let row = v.layout_cache.blocks[0].row.as_ref().unwrap();
    let (bx, top) = (row.nested[0].geom.cells[0].3, row.nested[0].top);
    let (wx, wy) = v.to_window(bx, top + 2.0);
    assert_eq!(v.border_cursor(wx, wy), Some(BorderKind::Column));
    v.mouse_down(wx, wy, false, false);
    assert!(v.dragging());
    v.mouse_drag(wx + 10.0, wy);
    v.mouse_up();
    assert_eq!(widths(&v, 1), [1700, 1300]);
    // The outer table is as it was.
    assert_eq!(widths(&v, 0), [4000, 4000]);
    // One step to undo.
    v.exec(Cmd::Undo, false, &mut clip);
    assert_eq!(widths(&v, 1), [1500, 1500]);
    v.update_layout(&mut fonts);

    // The bottom of the outer row: 20 points taller.
    let b = &v.layout_cache.blocks[0];
    let (wx, wy) = v.to_window(row_x(&v), b.top + b.height);
    assert_eq!(v.border_cursor(wx, wy), Some(BorderKind::Row));
    let tall = b.height;
    v.mouse_down(wx, wy, false, false);
    v.mouse_drag(wx, wy + 20.0);
    v.mouse_up();
    let paras = &v.doc.main.paras;
    let row = table::row_at_level(paras, 0, 1).unwrap();
    let props = table::row_props(paras, &row, 9000);
    assert_eq!(
        props.height,
        quill_core::RowHeight::AtLeast(((tall + 20.0) * 20.0).round() as i32)
    );
    v.update_layout(&mut fonts);
    assert!((v.layout_cache.blocks[0].height - (tall + 20.0)).abs() < 0.6);

    // Away from any border, a press is an ordinary click.
    let (wx, wy) = v.to_window(row_x(&v) + 5.0, v.layout_cache.tops[0] + 3.0);
    assert_eq!(v.border_cursor(wx, wy), None);
}

#[test]
fn a_set_row_height_leaves_out_the_padding_as_word_does() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    // One short line per row, with 5 pt of padding above and 10 pt below.
    let mut doc = quill_core::text::from_plain_text("p\na\tb\nc\td\ne\tf");
    doc.convert_to_table(MAIN, 1, 3, quill_core::table::Convert::Tabs, |_| 2000);
    let sets = [
        quill_core::RowHeight::AtLeast(1000),
        quill_core::RowHeight::Exactly(1000),
        quill_core::RowHeight::AtLeast(100),
    ];
    for (r, set) in quill_core::table::table_rows(&doc.main.paras, 1)
        .iter()
        .zip(sets)
    {
        let row = doc.main.paras[r.end].row.as_mut().unwrap();
        row.spacing.pad_top = 100;
        row.spacing.pad_bottom = 200;
        row.height = set;
    }
    let mut v = DocView::new(doc, "T".into());
    v.area = Rect::new(0.0, 0.0, 800.0, 600.0);
    v.update_layout(&mut fonts);
    let heights = |v: &DocView| -> Vec<f32> {
        v.layout_cache
            .blocks
            .iter()
            .filter(|b| b.row.is_some())
            .map(|b| b.height)
            .collect()
    };
    let h = heights(&v);
    // At least 50 pt is 50 pt of text room and the padding round it;
    // exactly 50 pt keeps only the padding below on top of it; a minimum
    // under the text's own height leaves the row as tall as its text.
    assert_eq!(h[0], 65.0);
    assert_eq!(h[1], 60.0);
    assert!(h[2] > 15.0 && h[2] < 40.0, "{h:?}");

    // Dragging the first row's bottom 20 pt down makes it 20 pt taller,
    // the padding staying out of the setting.
    let b = v
        .layout_cache
        .blocks
        .iter()
        .find(|b| b.row.is_some())
        .unwrap();
    let x = b.row.as_ref().unwrap().cells[0].2 + 12.0;
    let (wx, wy) = v.to_window(x, b.top + b.height);
    assert_eq!(v.border_cursor(wx, wy), Some(BorderKind::Row));
    v.mouse_down(wx, wy, false, false);
    v.mouse_drag(wx, wy + 20.0);
    v.mouse_up();
    let row = table::row_at_level(&v.doc.main.paras, 1, 1).unwrap();
    let props = table::row_props(&v.doc.main.paras, &row, 9000);
    assert_eq!(props.height, quill_core::RowHeight::AtLeast(1400));
    v.update_layout(&mut fonts);
    assert_eq!(heights(&v)[0], 85.0);
}

#[test]
fn a_break_in_a_table_cell_is_refused_with_a_reason() {
    let mut clip = Clipboard::new();
    let mut v = with_table(&mut clip);
    let before = v.doc.main.paras.clone();
    v.sel = Selection::caret(Position::new(1, 1));
    for cmd in [
        Cmd::PageBreak,
        Cmd::SectionBreak,
        Cmd::SectionBreakNextPage,
        Cmd::SectionBreakContinuous,
        Cmd::SectionBreakOddPage,
        Cmd::SectionBreakEvenPage,
        Cmd::InsertToc,
    ] {
        v.status = None;
        v.exec(cmd, false, &mut clip);
        assert_eq!(v.doc.main.paras, before);
        assert!(
            v.status
                .as_deref()
                .is_some_and(|s| s.contains("inside a table"))
        );
    }
    // In a cell, Insert is the table's: no breaks.
    let insert = |v: &DocView| {
        let (menu, _) = crate::app_menus::context_menu(v, false, false);
        let item = menu
            .items
            .into_iter()
            .find(|i| i.label == "Insert")
            .unwrap();
        let items = item.submenu.unwrap().items;
        items.into_iter().map(|i| i.label).collect::<Vec<_>>()
    };
    assert_eq!(insert(&v)[0], "Row Above");
    v.sel = Selection::caret(Position::new(0, 1));
    // Outside a table: Table, Picture and Page Break, with dividers.
    assert_eq!(insert(&v)[0], "Table\u{2026}");
    assert_eq!(insert(&v)[2], "Picture\u{2026}");
    assert_eq!(insert(&v)[4], "Page Break");
}

#[test]
fn the_move_handle_of_a_table_at_the_top_of_a_page_is_not_the_header() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let mut v = DocView::new(Document::new(), "t".into());
    v.doc.insert_table(MAIN, Position::new(0, 0), 2, 2, 1440);
    v.sel = Selection::caret(Position::new(0, 0));
    v.page_view = true;
    v.area = Rect::new(0.0, 0.0, 800.0, 600.0);
    v.update_layout(&mut fonts);
    let (_, _, r) = v.table_handle().expect("a handle");
    let (hx, hy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    assert!(
        v.header_at(hx, hy + 30.0).is_none(),
        "the table, not the header"
    );
    assert!(
        v.header_at(hx, hy - 30.0).is_some(),
        "above it is the header"
    );
    assert!(v.header_at(hx, hy).is_none(), "the handle comes first");
    v.mouse_down(hx, hy, false, false);
    v.mouse_up();
    assert_eq!(
        v.sel.range(),
        (
            Position::new(0, 0),
            Position::new(v.doc.main.paras.len() - 1, 0)
        )
    );
}

#[test]
fn a_row_taller_than_the_page_carries_on_over_the_next() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let mut clip = Clipboard::new();
    let mut v = with_table(&mut clip);
    v.sel = Selection::caret(Position::new(2, 1));
    v.type_text(&"A line of the tall cell\n".repeat(120));
    v.page_view = true;
    v.area = Rect::new(0.0, 0.0, 800.0, 600.0);
    v.update_layout(&mut fonts);
    let p = &v.doc.props;
    let height = (p.page_height - p.margin_top - p.margin_bottom) as f32 / 20.0;
    assert!(
        v.pagination.pages.len() >= 3,
        "{} pages",
        v.pagination.pages.len()
    );
    for b in &v.pagination.bands {
        assert!(b.end - b.y <= height + 0.5, "{b:?} runs off its page");
    }
}

#[test]
fn a_row_that_may_not_break_moves_to_the_next_page_whole() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let mut clip = Clipboard::new();
    // Whether a page or column starts partway down the row at `first`.
    let broken = |v: &DocView, first: usize| {
        let bands = &v.pagination.bands;
        bands.iter().any(|b| b.para == first && b.line > 0)
    };
    let mut v = with_table(&mut clip);
    // Text above the table leaves too little of page 1 for its first row.
    v.sel = Selection::caret(Position::new(0, 0));
    for _ in 0..35 {
        v.exec(Cmd::NewParagraph, false, &mut clip);
    }
    let start = v
        .doc
        .main
        .paras
        .iter()
        .position(|p| p.pap.in_table)
        .unwrap();
    v.sel = Selection::caret(Position::new(start, 0));
    for _ in 0..20 {
        v.exec(Cmd::NewParagraph, false, &mut clip);
    }
    v.page_view = true;
    v.area = Rect::new(0.0, 0.0, 800.0, 600.0);
    v.update_layout(&mut fonts);
    assert!(broken(&v, start), "it breaks across the pages");
    let rows = quill_core::table::table_rows(&v.doc.main.paras, start);
    let width = v.doc.column_width_at(start);
    let mut props = quill_core::table::row_props(&v.doc.main.paras, &rows[0], width);
    props.keep_whole = true;
    v.doc.begin("t", Default::default());
    v.doc.set_row(MAIN, rows[0].end, props);
    v.doc.commit(Default::default());
    v.update_layout(&mut fonts);
    assert!(!broken(&v, start), "it stays whole");
    let moved = v.pagination.bands.iter().find(|b| b.para == start);
    assert_eq!(moved.map(|b| b.page), Some(1));
}

#[test]
fn return_at_the_start_of_a_table_that_begins_the_document_opens_a_line_above_it() {
    let mut clip = Clipboard::new();
    let mut doc = Document::new();
    doc.begin("t", Default::default());
    doc.insert_table(MAIN, Position::new(0, 0), 2, 2, 4000);
    doc.commit(Default::default());
    let mut view = DocView::new(doc, "t".into());
    view.sel = Selection::caret(Position::new(0, 0));
    assert!(view.doc.main.paras[0].pap.in_table);
    let count = view.doc.main.paras.len();

    view.exec(Cmd::NewParagraph, false, &mut clip);
    assert_eq!(view.doc.main.paras.len(), count + 1);
    assert!(
        !view.doc.main.paras[0].pap.in_table,
        "a plain line now leads"
    );
    assert!(view.doc.main.paras[1].pap.in_table, "the table follows it");
    assert_eq!(view.sel, Selection::caret(Position::new(0, 0)));
    // Typing goes on that line, not in the table.
    view.type_text("Title");
    assert_eq!(view.doc.main.paras[0].text, "Title");
    assert!(view.doc.main.paras[1].text.is_empty());

    // Undo takes the typing and then the line away.
    view.exec(Cmd::Undo, false, &mut clip);
    view.exec(Cmd::Undo, false, &mut clip);
    assert_eq!(view.doc.main.paras.len(), count);
    assert!(view.doc.main.paras[0].pap.in_table);
}

#[test]
fn return_elsewhere_in_a_first_table_still_splits_the_cell() {
    let mut clip = Clipboard::new();
    let mut doc = Document::new();
    doc.begin("t", Default::default());
    doc.insert_table(MAIN, Position::new(0, 0), 2, 2, 4000);
    doc.commit(Default::default());
    let mut view = DocView::new(doc, "t".into());
    view.sel = Selection::caret(Position::new(0, 0));
    view.type_text("ab");
    view.sel = Selection::caret(Position::new(0, 1));
    let count = view.doc.main.paras.len();
    view.exec(Cmd::NewParagraph, false, &mut clip);
    assert_eq!(view.doc.main.paras.len(), count + 1);
    assert!(view.doc.main.paras[0].pap.in_table);
    assert_eq!(view.doc.main.paras[0].text, "a");
}

#[test]
fn ligatures_follow_preferences_on_screen_and_the_copied_choice_in_print() {
    let was = crate::settings::with(|s| s.ligatures);
    let screen = DocView::new(Document::new(), "T".into());
    let mut printing = DocView::new(Document::new(), "T".into()).into_print();
    // On screen the window reads Preferences each time it draws.
    crate::settings::update(|s| s.ligatures = false);
    assert!(!screen.ligatures());
    crate::settings::update(|s| s.ligatures = true);
    assert!(screen.ligatures());
    // A printing copy goes by the choice copied into it, whatever the
    // settings of the thread it runs on say.
    printing.print_ligatures = false;
    assert!(!printing.ligatures());
    printing.print_ligatures = true;
    crate::settings::update(|s| s.ligatures = false);
    assert!(printing.ligatures());
    // Why the copy is needed: a print thread starts with default settings.
    let seen = std::thread::spawn(|| crate::settings::with(|s| s.ligatures))
        .join()
        .unwrap();
    assert!(seen, "a new thread does not see this thread's settings");
    crate::settings::update(|s| s.ligatures = was);
}

#[test]
fn hidden_text_prints_exactly_when_view_hidden_text_shows_it() {
    let was = crate::settings::with(|s| s.show_hidden);
    let mut printing = DocView::new(Document::new(), "T".into()).into_print();
    let mut screen = DocView::new(Document::new(), "T".into());
    crate::settings::update(|s| s.show_hidden = false);
    assert!(!printing.options().show_hidden);
    assert!(!screen.options().show_hidden);
    crate::settings::update(|s| s.show_hidden = true);
    assert!(printing.options().show_hidden);
    assert!(screen.options().show_hidden);
    // Show ¶ shows hidden text on screen, but a printout never does for it.
    crate::settings::update(|s| s.show_hidden = false);
    screen.show_marks = true;
    printing.show_marks = true;
    assert!(screen.options().show_hidden);
    assert!(!printing.options().show_hidden);
    crate::settings::update(|s| s.show_hidden = was);
}

#[test]
fn a_picture_caption_makes_room_under_the_picture_and_wraps_to_its_width() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x02\0\0\0\x01\x08\x02\0\0\0".to_vec();
    let mut pic = quill_core::Picture::from_bytes(png).unwrap();
    pic.size = (200 * 20, 100 * 20);
    let mut doc = Document::new();
    let chp = doc.main.paras[0].mark_chp;
    doc.insert_picture(MAIN, Position::new(0, 0), pic, chp);
    let mut v = DocView::new(doc, "t".into());
    v.page_view = true;
    v.area = Rect::new(0.0, 0.0, 800.0, 600.0);
    v.update_layout(&mut fonts);
    let plain = v.layout_cache.layouts[0].as_ref().unwrap().height;
    // Add a caption: the line grows by the caption's lines.
    let id = v.doc.main.paras[0].chp_of_char(0).object as usize - 1;
    if let Some(quill_core::Object::Picture(p)) = v.doc.objects.get_mut(id) {
        p.caption = "A short caption".into();
    }
    v.invalidate_layout();
    v.update_layout(&mut fonts);
    let one = v.layout_cache.layouts[0].as_ref().unwrap().height;
    // The caption's room replaces the line's usual room below the baseline.
    assert!(one > plain + v.caption_look.line() * 0.5, "{one} {plain}");
    if let Some(quill_core::Object::Picture(p)) = v.doc.objects.get_mut(id) {
        p.caption = "A much longer caption that cannot fit on one line under the picture".into();
    }
    v.invalidate_layout();
    v.update_layout(&mut fonts);
    let lines = v.caption_lines[id];
    assert!(lines >= 2, "{lines}");
    let many = v.layout_cache.layouts[0].as_ref().unwrap().height;
    let extra = (lines - 1) as f32 * v.caption_look.line();
    assert!((many - one - extra).abs() < 0.5, "{many} {one} {extra}");
}

#[test]
fn table_padding_and_space_around_the_table_take_room() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let mut doc = Document::new();
    doc.insert_table(MAIN, Position::new(0, 0), 1, 1, 2000);
    let mut v = DocView::new(doc, "t".into());
    v.page_view = true;
    v.area = Rect::new(0.0, 0.0, 800.0, 600.0);
    v.update_layout(&mut fonts);
    let end = |v: &DocView| *v.layout_cache.tops.last().unwrap();
    let plain = end(&v);
    let paras = &v.doc.main.paras;
    let row = quill_core::table::row_at(paras, 0).unwrap();
    let mut props = quill_core::table::row_props(paras, &row, 8640);
    props.spacing.pad_top = 200;
    props.spacing.pad_bottom = 200;
    props.spacing.before = 100;
    props.spacing.after = 100;
    v.doc.set_row(MAIN, row.end, props);
    v.invalidate_layout();
    v.update_layout(&mut fonts);
    // 10 pt above and below the text, 5 pt above and 5 below the table.
    assert!(
        (end(&v) - plain - 30.0).abs() < 0.5,
        "{} {}",
        end(&v),
        plain
    );
}

#[test]
fn a_pictures_own_link_is_found_under_the_pointer_and_nowhere_else() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x02\0\0\0\x01\x08\x02\0\0\0".to_vec();
    let mut pic = quill_core::Picture::from_bytes(png).unwrap();
    pic.size = (100 * 20, 60 * 20);
    pic.link = "https://example.org".into();
    let mut doc = Document::new();
    let chp = doc.main.paras[0].mark_chp;
    doc.insert_picture(MAIN, Position::new(0, 0), pic, chp);
    let mut v = DocView::new(doc, "t".into());
    v.page_view = true;
    v.area = Rect::new(0.0, 0.0, 800.0, 600.0);
    v.update_layout(&mut fonts);
    let rect = v.picture_rect(Position::new(0, 0)).unwrap();
    let (cx, cy) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    let near = v.hit(cx, cy).0;
    assert_eq!(
        v.picture_link_at(cx, cy, near).as_deref(),
        Some("https://example.org")
    );
    // Beside the picture is not on it.
    let (ox, oy) = (rect.right() + 40.0, cy);
    let near = v.hit(ox, oy).0;
    assert_eq!(v.picture_link_at(ox, oy, near), None);
}

#[test]
fn command_click_follows_a_pictures_own_link_and_leaves_its_handles_alone() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x02\0\0\0\x01\x08\x02\0\0\0".to_vec();
    let mut pic = quill_core::Picture::from_bytes(png).unwrap();
    pic.size = (100 * 20, 60 * 20);
    // A link Quill will not open, so following it only says so: nothing
    // starts outside the test.
    pic.link = "ftp://example.org/file".into();
    let mut doc = Document::new();
    let chp = doc.main.paras[0].mark_chp;
    doc.insert_picture(MAIN, Position::new(0, 0), pic, chp);
    let mut v = DocView::new(doc, "t".into());
    v.page_view = true;
    v.area = Rect::new(0.0, 0.0, 800.0, 600.0);
    v.update_layout(&mut fonts);
    let rect = v.picture_rect(Position::new(0, 0)).unwrap();
    let (cx, cy) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
    // The shared lookup finds it, as Control-click uses it.
    assert_eq!(v.link_at(cx, cy).as_deref(), Some("ftp://example.org/file"));
    // ⌘-click follows the link and does not select the picture.
    v.mouse_down(cx, cy, false, true);
    v.mouse_up();
    assert!(
        v.status
            .as_deref()
            .is_some_and(|s| s.contains("ftp://example.org/file")),
        "{:?}",
        v.status
    );
    assert_eq!(v.selected_picture(), None);
    // A plain click selects it; then ⌘ on a handle stretches, as before.
    v.status = None;
    v.editing.last_click = None;
    v.mouse_down(cx, cy, false, false);
    v.mouse_up();
    assert_eq!(v.selected_picture(), Some(Position::new(0, 0)));
    v.editing.last_click = None;
    v.mouse_down(rect.right(), rect.bottom(), false, true);
    assert!(v.pic_drag.as_ref().is_some_and(|d| d.stretch));
    assert!(!v.status.as_deref().is_some_and(|s| s.contains("ftp")));
}

#[test]
fn page_layout_uses_each_sections_body_size() {
    use quill_core::{SectionMargins, SectionProps, SectionStart};
    let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
        return;
    };
    let mut doc = quill_core::text::from_plain_text("First\nSecond");
    doc.main.paras[0].mark = quill_core::para::Mark::SectionBreak;
    doc.main.paras[0].section = Some(Box::new(SectionProps {
        margins: Some(SectionMargins {
            left: 600,
            right: 800,
            top: -1000,
            bottom: -1600,
            gutter: 0,
        }),
        ..SectionProps::default()
    }));
    doc.section.start = SectionStart::NewPage;
    let default = doc.props.margins();
    let mut v = DocView::new(doc, "Section margins".into());
    v.page_view = true;
    v.update_layout(&mut fonts);
    assert_eq!(v.page_horizontal_margins(0), (600, 800));
    assert_eq!(
        v.page_horizontal_margins(1),
        (default.left + default.gutter, default.right)
    );
    assert_eq!(v.page_body_top(0), 50.0);
    assert_eq!(v.page_body_bottom_margin(0), 80.0);
    assert!(v.column_twips(0) > v.column_twips(1));
}

#[test]
fn insert_frame_is_offered_only_where_it_can_frame_something() {
    let mut view = DocView::new(Document::new(), "Frame".into());
    view.type_text("Text");
    assert!(view.can_insert_frame());
    // A selection wholly inside a table has no paragraph to frame.
    let at = view
        .doc
        .insert_table(quill_core::StoryId::Main, Position::new(0, 0), 2, 2, 2000);
    let _ = at;
    let last = view.doc.main.paras.len() - 1;
    let table_paras: Vec<usize> = (0..=last)
        .filter(|&i| view.doc.main.paras[i].pap.in_table)
        .collect();
    assert!(!table_paras.is_empty());
    let (a, b) = (table_paras[0], *table_paras.last().unwrap());
    view.set_selection(Selection::new(Position::new(a, 0), Position::new(b, 0)));
    assert!(!view.can_insert_frame());
}

#[test]
fn resolve_comment_says_reopen_once_the_thread_is_resolved() {
    let mut view = DocView::new(Document::new(), "Notes".into());
    view.type_text("Text");
    assert_eq!(view.annotation_thread_resolved(), None);
    let id = view.insert_annotation();
    assert_eq!(view.annotation_here(), Some(id));
    assert_eq!(view.resolve_comment_label(), "Resolve Comment");
    let top = view.doc.thread_start(id);
    view.doc.set_annotation_done(top, true);
    assert_eq!(view.annotation_thread_resolved(), Some(true));
    assert_eq!(view.resolve_comment_label(), "Reopen Comment");
}

#[test]
fn insert_frame_keeps_the_view_it_was_in() {
    let mut view = DocView::new(Document::new(), "Frame".into());
    view.type_text("Framed");
    assert!(!view.page_view);
    view.exec(Cmd::InsertFrame, false, &mut Clipboard::new());
    assert!(!view.page_view);
    assert!(view.doc.main.paras[0].pap.frame.is_some());
}

#[test]
fn a_second_comment_click_in_the_annotations_pane_adds_nothing() {
    let mut view = DocView::new(Document::new(), "Notes".into());
    view.type_text("Text");
    view.exec(Cmd::InsertAnnotation, false, &mut Clipboard::new());
    let before = view.doc.annotations.paras.len();
    view.captions = true;
    view.exec(Cmd::InsertAnnotation, false, &mut Clipboard::new());
    assert_eq!(view.doc.annotations.paras.len(), before);
}

#[test]
fn return_in_an_empty_frame_leaves_the_frame() {
    let mut view = DocView::new(Document::new(), "Frame".into());
    view.type_text("Framed");
    view.exec(Cmd::InsertFrame, false, &mut Clipboard::new());
    view.exec(Cmd::NewParagraph, false, &mut Clipboard::new());
    // Return in a frame continues the frame.
    assert_eq!(view.doc.main.paras.len(), 2);
    assert!(view.doc.main.paras[1].pap.frame.is_some());
    // Return again, on the empty framed paragraph, leaves it.
    view.exec(Cmd::NewParagraph, false, &mut Clipboard::new());
    assert_eq!(view.doc.main.paras.len(), 2);
    assert!(view.doc.main.paras[0].pap.frame.is_some());
    assert!(view.doc.main.paras[1].pap.frame.is_none());
}

#[test]
fn a_first_letter_is_capitalized_at_the_start_of_a_paragraph_or_sentence() {
    use super::editing::capitalized;
    // The start of a paragraph, but not after a line break.
    assert_eq!(capitalized("h", ""), "H");
    assert_eq!(capitalized("h", "Line\u{b}"), "h");
    // After a period, exclamation mark or question mark and a space.
    assert_eq!(capitalized("t", "It ended. "), "T");
    assert_eq!(capitalized("t", "Really? "), "T");
    assert_eq!(capitalized("t", "Stop! "), "T");
    assert_eq!(capitalized("t", "He said \"go.\" "), "T");
    // Not in the middle of a sentence, or straight after the mark.
    assert_eq!(capitalized("t", "It ended, "), "t");
    assert_eq!(capitalized("t", "It ended."), "t");
    assert_eq!(capitalized("t", "It "), "t");
    // Not after an initial, an abbreviation or an ellipsis.
    assert_eq!(capitalized("s", "J. "), "s");
    assert_eq!(capitalized("t", "Use e.g. "), "t");
    assert_eq!(capitalized("s", "Mr. "), "s");
    assert_eq!(capitalized("t", "Wait... "), "t");
    // Only a single lowercase letter typed, not pasted text or other keys.
    assert_eq!(capitalized("hello", ""), "hello");
    assert_eq!(capitalized("1", ""), "1");
    assert_eq!(capitalized(" ", ""), " ");
    assert_eq!(capitalized("H", ""), "H");
}

#[test]
fn typing_capitalizes_sentences_and_the_setting_turns_it_off() {
    let mut view = DocView::new(Document::new(), "Caps".into());
    for c in "hello there. how are you? fine! ok".chars() {
        view.type_text(&c.to_string());
    }
    assert_eq!(
        view.doc.main.paras[0].text,
        "Hello there. How are you? Fine! Ok"
    );
    view.exec(Cmd::NewParagraph, false, &mut Clipboard::new());
    view.type_text("n");
    assert_eq!(view.doc.main.paras[1].text, "N");
    crate::settings::update(|s| s.auto_capitalize = false);
    view.type_text("o");
    crate::settings::update(|s| s.auto_capitalize = true);
    assert_eq!(view.doc.main.paras[1].text, "No");
}

#[test]
fn undo_brings_back_the_lowercase_letter_the_capital_replaced() {
    let mut clip = Clipboard::new();
    let mut view = DocView::new(Document::new(), "Caps".into());
    for c in "one. t".chars() {
        view.type_text(&c.to_string());
    }
    assert_eq!(view.doc.main.paras[0].text, "One. T");
    // Undo the capital: the t is lowercase again, and the text before it
    // is untouched.
    view.exec(Cmd::Undo, false, &mut clip);
    assert_eq!(view.doc.main.paras[0].text, "One. t");
    // Typing on, in lowercase, is not capitalized again.
    view.type_text("o");
    assert_eq!(view.doc.main.paras[0].text, "One. to");
}

#[test]
fn footnotes_that_restart_on_each_page_settle() {
    let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
        return;
    };
    let mut view = DocView::new(
        quill_core::text::from_plain_text("One\nTwo"),
        "Notes".into(),
    );
    view.doc.props.footnote_restart_each_page = true;
    view.doc.main.paras[1].pap.page_break_before = true;
    let first = view
        .doc
        .insert_note(Position::new(0, 3), Default::default(), None);
    let second = view
        .doc
        .insert_note(Position::new(1, 3), Default::default(), None);
    view.update_layout(&mut fonts);
    assert_eq!(view.story_layout.note_labels[&first], "1");
    assert_eq!(view.story_layout.note_labels[&second], "1");
    // An edit lays a note's paragraph out again, its page unknown meanwhile.
    view.set_selection(Selection::caret(Position::new(1, 0)));
    view.type_text("More ");
    view.update_layout(&mut fonts);
    assert_eq!(view.story_layout.note_labels[&second], "1");
}

#[test]
fn the_line_between_rows_is_the_heavier_of_the_two() {
    use quill_core::props::{BorderLine, BorderStyle};
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let mut doc = quill_core::text::from_plain_text("a\tb\nc\td");
    doc.convert_to_table(MAIN, 0, 1, quill_core::table::Convert::Tabs, |_| 2000);
    let line = |style, width| BorderLine {
        style,
        width,
        ..Default::default()
    };
    let rows = quill_core::table::table_rows(&doc.main.paras, 0);
    let (upper, lower) = (rows[0].end, rows[1].end);
    fn cells(doc: &mut quill_core::Document, at: usize) -> &mut Vec<quill_core::props::CellProps> {
        &mut doc.main.paras[at].row.as_mut().unwrap().cells
    }
    // Under a: the upper cell's thin-thick line wins. Under b: the lower
    // cell's thick-thin line does.
    cells(&mut doc, upper)[0].borders.bottom = line(BorderStyle::ThinThickSmallGap, 24);
    cells(&mut doc, lower)[0].borders.top = line(BorderStyle::Single, 8);
    cells(&mut doc, upper)[1].borders.bottom = line(BorderStyle::Single, 8);
    cells(&mut doc, lower)[1].borders.top = line(BorderStyle::ThickThinMediumGap, 24);
    let mut v = DocView::new(doc, "T".into());
    v.area = Rect::new(0.0, 0.0, 800.0, 600.0);
    v.update_layout(&mut fonts);
    let rows: Vec<&RowGeom> = v
        .layout_cache
        .blocks
        .iter()
        .filter_map(|b| b.row.as_ref())
        .collect();
    assert_eq!(rows[0].yields_below, [None, Some(6.0)]);
    assert_eq!(rows[1].yields_above, [Some(4.5), None]);
    assert_eq!(rows[0].yields_above, [None, None]);
    assert_eq!(rows[1].yields_below, [None, None]);
}

#[test]
fn rows_make_room_for_the_lines_between_them_as_word_does() {
    use quill_core::props::{BorderLine, BorderStyle};
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let mut doc = quill_core::text::from_plain_text("a\nb\nc\nd");
    doc.convert_to_table(MAIN, 0, 3, quill_core::table::Convert::Tabs, |_| 3000);
    let line = |style, width| BorderLine {
        style,
        width,
        ..Default::default()
    };
    let rows = quill_core::table::table_rows(&doc.main.paras, 0);
    fn cell(doc: &mut quill_core::Document, at: usize) -> &mut quill_core::props::CellProps {
        &mut doc.main.paras[at].row.as_mut().unwrap().cells[0]
    }
    // No lines between a and b; a 6 pt single under b, given by b only;
    // a 9 pt thin-thick-thin over d, given by d only, which wins over c's
    // half-point single.
    for r in &rows {
        let b = &mut cell(&mut doc, r.end).borders;
        (b.top, b.bottom) = (BorderLine::default(), BorderLine::default());
    }
    cell(&mut doc, rows[1].end).borders.bottom = line(BorderStyle::Single, 48);
    cell(&mut doc, rows[2].end).borders.bottom = line(BorderStyle::Single, 4);
    cell(&mut doc, rows[3].end).borders.top = line(BorderStyle::ThinThickThinLargeGap, 24);
    let mut v = DocView::new(doc, "T".into());
    v.area = Rect::new(0.0, 0.0, 800.0, 600.0);
    v.update_layout(&mut fonts);
    let tops: Vec<f32> = rows.iter().map(|r| v.layout_cache.tops[r.first]).collect();
    let pitch = tops[1] - tops[0];
    assert!((tops[2] - tops[1] - pitch - 6.0).abs() < 0.01, "{tops:?}");
    assert!((tops[3] - tops[2] - pitch - 9.0).abs() < 0.01, "{tops:?}");
}

#[test]
fn a_row_leaves_out_hidden_empty_end_marks_as_word_does() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    // Row heights of a table of a text row over an empty one, with every
    // cell set to hide its end mark or not, after a paragraph or at the
    // start of the document.
    let heights = |fonts: &mut quill_layout::Fonts, hide: bool, at_start: bool| {
        let text = if at_start { "\t\na\tb" } else { "p\na\tb\n\t" };
        let mut doc = quill_core::text::from_plain_text(text);
        let first = usize::from(!at_start);
        doc.convert_to_table(
            MAIN,
            first,
            first + 1,
            quill_core::table::Convert::Tabs,
            |_| 2000,
        );
        for r in quill_core::table::table_rows(&doc.main.paras, first) {
            let row = doc.main.paras[r.end].row.as_mut().unwrap();
            row.spacing.pad_top = 0;
            row.spacing.pad_bottom = 0;
            for c in &mut row.cells {
                c.hide_mark = hide;
            }
        }
        let mut v = DocView::new(doc, "T".into());
        v.area = Rect::new(0.0, 0.0, 800.0, 600.0);
        v.update_layout(fonts);
        v.layout_cache
            .blocks
            .iter()
            .filter(|b| b.row.is_some())
            .map(|b| b.height)
            .collect::<Vec<f32>>()
    };
    let shown = heights(&mut fonts, false, false);
    let hidden = heights(&mut fonts, true, false);
    // The text row keeps its line, which holds text; the empty row loses
    // its only line.
    assert!(shown[1] > 5.0);
    assert_eq!(hidden, [shown[0], 0.0]);
    // In the row that starts the document an empty cell keeps its line.
    let at_start = heights(&mut fonts, true, true);
    assert_eq!(at_start[0], heights(&mut fonts, false, true)[0]);
    assert!(at_start[0] > 5.0);
}

#[test]
fn spaced_cells_stand_in_boxes_of_their_own_as_word_draws_them() {
    use quill_core::props::{BorderLine, BorderStyle, Borders};
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let mut doc = quill_core::text::from_plain_text("a\tb\nc\td");
    doc.convert_to_table(MAIN, 0, 1, quill_core::table::Convert::Tabs, |_| 2000);
    let line = BorderLine {
        style: BorderStyle::Single,
        width: 8,
        ..Default::default()
    };
    let boxed = Borders {
        top: line,
        bottom: line,
        left: line,
        right: line,
        ..Borders::default()
    };
    // Cells 100 pt wide with 3 pt of spacing, so 6 pt between them; no
    // padding above or below, 5 pt at the sides.
    for r in quill_core::table::table_rows(&doc.main.paras, 0) {
        let row = doc.main.paras[r.end].row.as_mut().unwrap();
        row.cell_spacing = 60;
        row.outline = boxed;
        row.gap = 200;
        row.spacing.pad_top = 0;
        row.spacing.pad_bottom = 0;
        for c in &mut row.cells {
            c.borders = boxed;
        }
    }
    let mut v = DocView::new(doc, "T".into());
    v.area = Rect::new(0.0, 0.0, 800.0, 600.0);
    v.update_layout(&mut fonts);
    let blocks = &v.layout_cache.blocks;
    let rows: Vec<&RowGeom> = blocks.iter().filter_map(|b| b.row.as_ref()).collect();
    let x0 = rows[0].cells[0].2;
    // The first box keeps the cell's left edge, each gives up room for the
    // gaps, and the outline is 6 pt outside them.
    let xs: Vec<(f32, f32)> = rows[0].cells.iter().map(|c| (c.2 - x0, c.3 - x0)).collect();
    assert_eq!(xs, [(0.0, 91.0), (97.0, 188.0)]);
    let first = rows[0].boxed.unwrap();
    let last = rows[1].boxed.unwrap();
    assert_eq!(first.outline_x, (x0 - 6.0, x0 + 194.0));
    // The first row's boxes are below the outline's 1 pt line and the gap;
    // the next row's a gap below; the last row ends a gap and the line on.
    assert_eq!(first.top, 7.0);
    assert_eq!(last.top, 6.0);
    assert_eq!((first.tail, last.tail), (0.0, 7.0));
    assert_eq!(blocks[1].top, blocks[0].top + first.bottom);
    // The text is inside the box's line and its padding.
    let a = 0;
    assert_eq!(v.layout_cache.xs[a], x0 + 1.0 + 5.0);
    assert_eq!(v.layout_cache.tops[a], blocks[0].top + 7.0 + 1.0);
}

/// Formatting keys toggle as Word's do: on for the whole selection unless
/// all of it has the format already, then off; alignment returns to left.
#[test]
fn formatting_keys_toggle_over_the_whole_selection() {
    let mut clip = Clipboard::new();
    let mut view = DocView::new(Document::new(), "t".into());
    view.exec(Cmd::Bold, false, &mut clip);
    view.type_text("bold");
    view.exec(Cmd::Bold, false, &mut clip);
    view.type_text(" plain");
    let all = |v: &DocView, f: &dyn Fn(&CharProps) -> bool| {
        v.doc.main.paras[0].run_bounds().all(|(_, _, c)| f(c))
    };
    let select_all = |v: &mut DocView| {
        v.set_selection(Selection::new(Position::new(0, 0), Position::new(0, 10)))
    };

    // Starting on bold text, mixed: everything becomes bold, then plain.
    select_all(&mut view);
    view.exec(Cmd::Bold, false, &mut clip);
    assert!(all(&view, &|c| c.bold));
    view.exec(Cmd::Bold, false, &mut clip);
    assert!(all(&view, &|c| !c.bold));
    for (cmd, has) in [
        (
            Cmd::SmallCaps,
            (|c: &CharProps| c.small_caps) as fn(&CharProps) -> bool,
        ),
        (Cmd::AllCaps, |c| c.all_caps),
        (Cmd::Hidden, |c| c.hidden),
        (Cmd::Strikethru, |c| c.strike),
        (Cmd::DoubleUnderline, |c| {
            c.underline == quill_core::Underline::Double
        }),
        (Cmd::Superscript, |c| c.script == quill_core::Script::Super),
    ] {
        view.exec(cmd, false, &mut clip);
        assert!(all(&view, &has), "{cmd:?} on");
        view.exec(cmd, false, &mut clip);
        assert!(all(&view, &|c| !has(c)), "{cmd:?} off");
    }

    for (cmd, align) in [
        (Cmd::AlignCenter, Align::Center),
        (Cmd::AlignRight, Align::Right),
        (Cmd::Justify, Align::Justify),
    ] {
        view.exec(cmd, false, &mut clip);
        assert_eq!(view.current_pap().align, align);
        view.exec(cmd, false, &mut clip);
        assert_eq!(view.current_pap().align, Align::Left, "{cmd:?} again");
    }
}

#[test]
fn accept_change_is_offered_only_at_a_change() {
    let mut view = DocView::new(Document::new(), "t".into());
    view.type_text("one two three");
    let sel = view.sel;
    view.doc.props.track_changes = true;
    view.doc.begin("Delete", sel);
    view.doc
        .delete(MAIN, Position::new(0, 4), Position::new(0, 7));
    view.doc.commit(sel);
    view.doc.props.track_changes = false;
    let mut clip = Clipboard::new();
    view.set_selection(Selection::caret(Position::new(0, 1)));
    assert!(view.can(Cmd::NextChange));
    for cmd in [Cmd::AcceptChange, Cmd::RejectChange] {
        assert!(!view.can(cmd), "{cmd:?}");
    }
    // A selection with no change in it is left alone, with a reason.
    view.set_selection(Selection::new(Position::new(0, 0), Position::new(0, 2)));
    let undo = view.doc.undo_label();
    assert!(!view.can(Cmd::AcceptChange));
    view.exec(Cmd::AcceptChange, false, &mut clip);
    assert_eq!(view.doc.undo_label(), undo);
    assert!(view.doc.has_changes());
    assert!(view.status.is_some());
    view.set_selection(Selection::caret(Position::new(0, 5)));
    assert!(view.can(Cmd::AcceptChange));
    assert!(view.can(Cmd::RejectChange));
    view.exec(Cmd::RejectChange, false, &mut clip);
    assert!(!view.doc.has_changes());
}

#[test]
fn an_entry_across_paragraphs_is_refused_with_a_reason() {
    let mut view = DocView::new(quill_core::text::from_plain_text("one\ntwo"), "t".into());
    view.set_selection(Selection::new(Position::new(0, 1), Position::new(1, 2)));
    let before = view.doc.main.clone();
    for cmd in [Cmd::IndexEntry, Cmd::TocEntry] {
        assert!(!view.can(cmd), "{cmd:?}");
        view.status = None;
        view.exec(cmd, false, &mut Clipboard::new());
        assert!(view.status.is_some(), "{cmd:?}");
        assert_eq!(view.doc.main, before);
    }
    view.set_selection(Selection::new(Position::new(0, 0), Position::new(0, 3)));
    assert!(view.can(Cmd::IndexEntry));
}

#[test]
fn pasting_an_empty_clipboard_says_so() {
    let mut view = DocView::new(Document::new(), "t".into());
    view.type_text("Text");
    let mut clip = Clipboard::new();
    for cmd in [Cmd::Paste, Cmd::PasteText] {
        view.status = None;
        view.exec(cmd, false, &mut clip);
        assert!(view.status.is_some(), "{cmd:?}");
        assert_eq!(view.doc.main.paras[0].text, "Text");
    }
}

#[test]
fn insert_frame_on_a_framed_paragraph_says_why_it_does_nothing() {
    let mut view = DocView::new(Document::new(), "Frame".into());
    view.type_text("Framed");
    let mut clip = Clipboard::new();
    view.exec(Cmd::InsertFrame, false, &mut clip);
    assert!(view.doc.main.paras[0].pap.frame.is_some());
    assert!(!view.can(Cmd::InsertFrame));
    view.exec(Cmd::InsertFrame, false, &mut clip);
    assert!(view.status.is_some());
    // One Undo takes the frame off: the second click added no step.
    view.exec(Cmd::Undo, false, &mut clip);
    assert!(view.doc.main.paras[0].pap.frame.is_none());
}

#[test]
fn a_page_number_in_the_text_shows_the_page_it_is_on() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    let f = chars::FIELD_PAGE;
    let text = format!("Page {f}\nPage {f}\nPage {f}");
    let mut doc = quill_core::text::from_plain_text(&text);
    doc.main.paras[1].pap.page_break_before = true;
    doc.main.paras[2].pap.page_break_before = true;
    let mut view = DocView::new(doc, "Pages".into());
    view.update_layout(&mut fonts);
    assert_eq!(view.page_count(), 3);
    let numbers: Vec<u32> = (0..3)
        .map(|i| view.layout_cache.field_pages[&i].numbers[0].1)
        .collect();
    assert_eq!(numbers, [1, 2, 3]);
    // Each is drawn with its own number, not page 1's.
    let glyphs = |i: usize| {
        let l = view.layout_cache.layouts[i].as_ref().unwrap();
        let ids: Vec<_> = l.field_glyphs(5).iter().map(|g| g.id).collect();
        assert_eq!(ids.len(), 1);
        ids
    };
    assert_ne!(glyphs(0), glyphs(1));
    assert_ne!(glyphs(1), glyphs(2));
    // A new page before them moves each field's number on.
    view.set_selection(Selection::caret(Position::new(0, 0)));
    view.exec(Cmd::PageBreak, false, &mut Clipboard::new());
    view.update_layout(&mut fonts);
    let last = view.doc.main.paras.len() - 1;
    assert_eq!(view.layout_cache.field_pages[&last].numbers[0].1, 4);
}

#[test]
fn page_numbers_in_one_paragraph_across_a_page_break_differ() {
    let mut fonts = quill_layout::Fonts::new(quill_layout::Catalog::scan_system());
    if fonts.family_names().is_empty() {
        return;
    }
    // Page Break puts its break in the paragraph, so typing on after it
    // leaves both fields in one paragraph on two pages.
    let f = chars::FIELD_PAGE;
    let mut doc = Document::new();
    let chp = doc.main.paras[0].mark_chp;
    doc.insert_text(MAIN, Position::default(), &format!("A{f}\u{000C}B{f}"), chp);
    let mut view = DocView::new(doc, "Pages".into());
    view.update_layout(&mut fonts);
    assert_eq!(view.page_count(), 2);
    let second = format!("A{f}\u{000C}B").len() as u32;
    assert_eq!(
        view.layout_cache.field_pages[&0].numbers,
        [(1, 1), (second, 2)]
    );
    let l = view.layout_cache.layouts[0].as_ref().unwrap();
    let ids = |offset| {
        l.field_glyphs(offset)
            .iter()
            .map(|g| g.id)
            .collect::<Vec<_>>()
    };
    assert_ne!(ids(1), ids(second));
}

#[test]
fn showing_marks_rewraps_hidden_footnote_text() {
    let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
        return;
    };
    let mut v = DocView::new(quill_core::text::from_plain_text("One"), "Test".into());
    v.doc
        .insert_note(Position::new(0, 3), Default::default(), None);
    let p = &mut v.doc.notes.paras[0];
    let mut chp = p.mark_chp;
    chp.hidden = true;
    p.insert(p.len(), &"long word ".repeat(100), chp);
    v.show_marks = false;
    v.update_layout(&mut fonts);
    let lines = |v: &DocView| v.story_layout.note_layouts[0].lines.len();
    let hidden = lines(&v);
    v.show_marks = true;
    v.invalidate_layout();
    v.update_layout(&mut fonts);
    let shown = lines(&v);
    assert!(shown > hidden);
    v.story_layout.notes_dirty = true;
    v.update_layout(&mut fonts);
    assert_eq!(lines(&v), shown);
    v.show_marks = false;
    v.invalidate_layout();
    v.update_layout(&mut fonts);
    assert_eq!(lines(&v), hidden);
}
