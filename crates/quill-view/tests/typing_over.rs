//! Text that takes the place of a selection looks like what it replaced.

use quill_base::commands::Cmd;
use quill_core::props::CharProps;
use quill_core::{Document, Position, Selection};
use quill_view::docview::{Clipboard, DocView};

/// "one two three" with "two" changed by `format`, and "two" selected.
fn selected(format: impl Fn(&mut CharProps)) -> DocView {
    let mut doc = Document::new();
    let chp = doc.main.paras[0].mark_chp;
    doc.main.paras[0].insert(0, "one two three", chp);
    doc.main.paras[0].format_range(4, 7, &mut |chp| format(chp));
    let mut view = DocView::new(doc, "t".into());
    select(&mut view, 4, 7);
    view
}

fn select(view: &mut DocView, from: usize, to: usize) {
    let at = |offset| Position::new(0, offset);
    view.set_selection(Selection::new(at(from), at(to)));
}

/// The text that has `has`.
fn having(view: &DocView, has: impl Fn(&CharProps) -> bool) -> String {
    let p = &view.doc.main.paras[0];
    p.run_bounds()
        .filter(|(_, _, chp)| has(chp))
        .map(|(s, e, _)| &p.text[s..e])
        .collect()
}

#[test]
fn every_way_of_putting_in_text_keeps_the_look() {
    type Put = fn(&mut DocView);
    let ways: [(&str, Put); 4] = [
        ("typing", |v| {
            v.type_text("f");
            v.type_text("our");
        }),
        ("dictation", |v| v.insert_text("four")),
        ("paste", |v| {
            let mut clip = Clipboard::without_system();
            clip.put_text("four");
            v.exec(Cmd::PasteText, false, &mut clip);
        }),
        ("a tool", |v| v.insert_plain_text("Tool", "four")),
    ];
    for (label, put) in ways {
        let mut v = selected(|chp| {
            chp.bold = true;
            chp.size = 40;
        });
        put(&mut v);
        assert_eq!(v.doc.main.paras[0].text, "one four three", "{label}");
        assert_eq!(having(&v, |c| c.bold && c.size == 40), "four", "{label}");
        // Undo brings back the word as it was.
        while v.can_undo() {
            v.exec(Cmd::Undo, false, &mut Clipboard::without_system());
        }
        assert_eq!(having(&v, |c| c.bold), "two", "{label}");
    }
}

#[test]
fn a_whole_paragraph_and_a_mixed_selection_take_the_first_look() {
    let mut v = selected(|chp| chp.bold = true);
    select(&mut v, 5, 13);
    v.type_text("x");
    assert_eq!(v.doc.main.paras[0].text, "one tx");
    assert_eq!(having(&v, |c| c.bold), "tx");

    let mut v = selected(|chp| chp.bold = true);
    select(&mut v, 0, 13);
    v.type_text("x");
    assert_eq!(having(&v, |c| c.bold), "");

    let mut v = selected(|_| {});
    v.doc.main.paras[0].format_range(0, 13, &mut |chp| chp.italic = true);
    select(&mut v, 0, 13);
    v.type_text("all");
    let text = v.doc.main.paras[0].text.clone();
    assert_eq!(having(&v, |c| c.italic), text);
}

#[test]
fn tracked_text_looks_like_what_it_replaces() {
    let mut v = selected(|chp| chp.bold = true);
    v.doc.props.track_changes = true;
    v.type_text("2");
    assert_eq!(v.doc.main.paras[0].text.replace('2', ""), "one two three");
    assert_eq!(having(&v, |c| c.bold).replace("two", ""), "2");
    let changed = having(&v, |c| c.rev != 0);
    assert_eq!(changed.replace("two", ""), "2");
}

/// Typing over a whole link does not extend it, hidden text does not hide
/// what is typed, and a format chosen first still wins.
#[test]
fn what_is_not_the_texts_own_look_is_left_behind() {
    let link = quill_core::link::intern(quill_core::Link::new("https://example.com/"));
    let mut v = selected(|chp| chp.link = link);
    v.type_text("2");
    assert_eq!(having(&v, |c| c.link != 0), "");

    let mut v = selected(|chp| chp.hidden = true);
    v.type_text("2");
    assert_eq!(having(&v, |c| c.hidden), "");

    let mut v = selected(|chp| chp.bold = true);
    select(&mut v, 3, 3);
    v.exec(Cmd::Italic, false, &mut Clipboard::without_system());
    v.type_text("x");
    assert_eq!(having(&v, |c| c.italic && !c.bold), "x");
}
