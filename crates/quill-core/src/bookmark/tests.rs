use super::*;
use crate::StoryId;
use crate::props::CharProps;
use crate::story::{Position, Selection};

const MAIN: StoryId = StoryId::Main;

/// A document with the paragraphs `lines`, where `[`, `(` and `{` begin a
/// bookmark each and `]`, `)` and `}` end it.
fn marked(lines: &str) -> Document {
    let is_letter = |c: &char| !"[](){}".contains(*c);
    let plain: String = lines.chars().filter(is_letter).collect();
    let mut doc = crate::text::from_plain_text(&plain);
    let ids = ["a", "b", "c"].map(|name| {
        let bookmark = Bookmark {
            part: "part".into(),
            number: "9".into(),
            name: name.into(),
            owner: Owner::Body,
        };
        doc.add_bookmark(bookmark).unwrap()
    });
    for (i, line) in lines.split('\n').enumerate() {
        let mut at = 0;
        for c in line.chars() {
            let edge = |all: &str| all.find(c).map(|k| ids[k]);
            if let Some(id) = edge("[({") {
                assert!(doc.main.paras[i].bookmarks.push(at, Side::Start, id));
            } else if let Some(id) = edge("])}") {
                assert!(doc.main.paras[i].bookmarks.push(at, Side::End, id));
            } else {
                at += c.len_utf8();
            }
        }
    }
    doc.identify_text();
    doc.forget_history();
    assert_eq!(shown(&doc), lines);
    doc
}

fn shown_in(paras: &[Paragraph]) -> String {
    let mut ids: Vec<BookmarkId> = Vec::new();
    let all = paras.iter().flat_map(|p| p.bookmarks.all());
    ids.extend(all.map(|edge| edge.id));
    ids.sort_unstable();
    ids.dedup();
    let one = |p: &Paragraph| {
        let (mut out, mut from) = (String::new(), 0);
        for edge in p.bookmarks.all() {
            out += &p.text[from..edge.at];
            from = edge.at;
            let k = ids.iter().position(|id| *id == edge.id).unwrap();
            out.push(match edge.side {
                Side::Start => ['[', '(', '{'][k],
                Side::End => [']', ')', '}'][k],
            });
        }
        out + &p.text[from..]
    };
    paras.iter().map(one).collect::<Vec<_>>().join("\n")
}

fn shown(doc: &Document) -> String {
    assert!(are_sound(&doc.main.paras));
    shown_in(&doc.main.paras)
}

fn at(para: usize, offset: usize) -> Position {
    Position::new(para, offset)
}

/// One step that puts `text` in place of what is from `start` to `end`.
fn replace(doc: &mut Document, start: Position, end: Position, text: &str) {
    doc.begin("Edit", Selection::caret(start));
    let start = doc.delete(MAIN, start, end);
    doc.insert_text(MAIN, start, text, CharProps::default());
    doc.commit(Selection::caret(start));
}

fn typed(lines: &str, offset: usize, text: &str) -> String {
    let mut doc = marked(lines);
    replace(&mut doc, at(0, offset), at(0, offset), text);
    shown(&doc)
}

#[test]
fn typing_at_an_edge_is_in_what_begins_there() {
    assert_eq!(typed("x[AB]y", 2, "n"), "x[AnB]y");
    assert_eq!(typed("x[AB]y", 1, "n"), "x[nAB]y");
    assert_eq!(typed("x[AB]y", 3, "n"), "x[AB]ny");
    assert_eq!(typed("[AB]", 2, "n"), "[AB]n");
    assert_eq!(typed("x[]y", 1, "n"), "xn[]y");
    assert_eq!(typed("x[A](B)y", 2, "n"), "x[A](nB)y");
    assert_eq!(typed("x[A(]B)y", 2, "n"), "x[A(]nB)y");
    assert_eq!(typed("x[]{}(B)y", 1, "n"), "x[]{}(nB)y");
    assert_eq!(typed("[AB]", 0, "n"), "[nAB]");
    assert_eq!(typed("x[A(é]B)y", 4, "ü"), "x[A(é]üB)y");
}

#[test]
fn text_in_place_of_other_text_is_where_that_was() {
    let over = |lines: &str, start: usize, end: usize| {
        let mut doc = marked(lines);
        replace(&mut doc, at(0, start), at(0, end), "n");
        shown(&doc)
    };
    assert_eq!(over("x[AB]y", 1, 3), "x[n]y");
    assert_eq!(over("x[AB]y", 1, 2), "x[nB]y");
    assert_eq!(over("x[AB]y", 2, 3), "x[An]y");
    // Not all of it was in the bookmark.
    assert_eq!(over("x[AB]y", 0, 2), "n[B]y");
    assert_eq!(over("x[AB]y", 2, 4), "x[A]n");
    assert_eq!(over("x[A(B]C)y", 1, 4), "xn[(])y");
    assert_eq!(over("x[A(B]C)y", 2, 3), "x[A(n]C)y");
    assert_eq!(over("x[A](B)y", 1, 3), "xn[]()y");
    assert_eq!(over("x[A(B)C]y", 1, 4), "x[n()]y");
}

#[test]
fn typing_goes_on_where_it_was_until_the_step_is_over() {
    let mut doc = marked("x[A]y");
    replace(&mut doc, at(0, 1), at(0, 2), "");
    assert_eq!(shown(&doc), "x[]y");
    // Another step: it is not in place of that.
    let mut other = doc.clone();
    replace(&mut other, at(0, 1), at(0, 1), "A");
    assert_eq!(shown(&other), "xA[]y");
    doc.undo();
    assert_eq!(shown(&doc), "x[A]y");
    let mut from = at(0, 1);
    for (k, text) in ["n", "o", "p"].into_iter().enumerate() {
        doc.begin_typing(Selection::caret(from));
        if k == 0 {
            doc.delete(MAIN, from, at(0, 2));
        }
        from = doc.insert_text(MAIN, from, text, CharProps::default());
        doc.commit(Selection::caret(from));
    }
    assert_eq!(shown(&doc), "x[nop]y");
    doc.break_typing();
    replace(&mut doc, from, from, "q");
    assert_eq!(shown(&doc), "x[nop]qy");
}

#[test]
fn undo_and_redo_put_edges_back() {
    let mut doc = marked("x[A(B]C)y\nz");
    let was = shown(&doc);
    replace(&mut doc, at(0, 1), at(0, 3), "");
    replace(&mut doc, at(0, 1), at(0, 1), "é");
    let is = shown(&doc);
    doc.undo();
    doc.undo();
    assert_eq!(shown(&doc), was);
    doc.redo();
    doc.redo();
    assert_eq!(shown(&doc), is);
    replace(&mut doc, at(0, 3), at(0, 3), "n");
    assert_eq!(shown(&doc).replace('n', ""), is);
}

#[test]
fn edges_go_apart_and_come_together() {
    let mut doc = marked("x[AB]y\nz");
    doc.split_paragraph(MAIN, at(0, 2));
    assert_eq!(shown(&doc), "x[A\nB]y\nz");
    doc.delete(MAIN, at(0, 2), at(1, 0));
    assert_eq!(shown(&doc), "x[AB]y\nz");
    for (offset, want) in [(1, "x\n[AB]y\nz"), (3, "x[AB]\ny\nz"), (4, "x[AB]y\n\nz")] {
        let mut doc = marked("x[AB]y\nz");
        doc.split_paragraph(MAIN, at(0, offset));
        assert_eq!(shown(&doc), want);
    }
    // An empty paragraph is put before the text, or after it.
    let mut doc = marked("[A]");
    doc.split_paragraph(MAIN, at(0, 0));
    doc.split_paragraph(MAIN, at(1, 1));
    assert_eq!(shown(&doc), "\n[A]\n");
}

#[test]
fn a_bookmark_over_a_paragraph_break_stays_whole() {
    let mut doc = marked("x[A\nB(\nC)D]y");
    let was = shown(&doc);
    doc.delete(MAIN, at(0, 1), at(2, 1));
    doc.commit(Selection::default());
    assert_eq!(shown(&doc), "x[()D]y");
    doc.undo();
    assert_eq!(shown(&doc), was);
    replace(&mut doc, at(0, 2), at(2, 0), "n");
    assert_eq!(shown(&doc), "x[An(C)D]y");
}

#[test]
fn two_with_nothing_in_them_keep_their_order() {
    let mut doc = marked("x[](){A}y");
    replace(&mut doc, at(0, 1), at(0, 2), "");
    assert_eq!(shown(&doc), "x[](){}y");
    replace(&mut doc, at(0, 1), at(0, 1), "n");
    assert_eq!(shown(&doc), "xn[](){}y");
}

#[test]
fn a_copy_has_no_bookmark_and_the_text_keeps_its_own() {
    let mut doc = marked("x[AB]y\nz");
    for (start, end) in [(at(0, 1), at(0, 3)), (at(0, 0), at(1, 1))] {
        let copy = doc.copy(MAIN, start, end);
        assert!(copy.paras.iter().all(|p| p.bookmarks.is_empty()));
        let end = doc.insert_fragment(MAIN, at(0, 2), &copy);
        doc.commit(Selection::caret(end));
        assert_eq!(shown_in(&doc.main.paras).matches(['[', ']']).count(), 2);
        assert!(are_sound(&doc.main.paras));
        doc.undo();
        assert_eq!(shown(&doc), "x[AB]y\nz");
    }
    let copy = doc.copy(MAIN, at(0, 1), at(0, 3));
    doc.insert_fragment(MAIN, at(0, 2), &copy);
    assert_eq!(shown(&doc), "x[AABB]y\nz");
}

#[test]
fn moved_edges_are_a_change_though_the_text_is_the_same() {
    let doc = marked("x[AA]A");
    let mut other = doc.clone();
    assert!(doc.main.is_the_very(&other.main));
    let id = doc.main.paras[0].bookmarks.all()[0].id;
    let mut edges = Edges::default();
    edges.push(1, Side::Start, id);
    edges.push(2, Side::End, id);
    other.main.paras[0].bookmarks = edges;
    assert_eq!(doc.main, other.main);
    assert!(!doc.main.is_the_very(&other.main));
}

#[test]
fn what_does_not_fit_is_not_sound() {
    let mut doc = marked("x[Aé]y");
    let id = doc.main.paras[0].bookmarks.all()[0].id;
    let all = [
        vec![(1, Side::Start)],
        vec![(1, Side::End), (2, Side::Start)],
        vec![(1, Side::Start), (3, Side::End)],
        vec![(1, Side::Start), (9, Side::End)],
        vec![
            (1, Side::Start),
            (1, Side::End),
            (2, Side::Start),
            (2, Side::End),
        ],
    ];
    for edges in all {
        let mut wrong = Edges::default();
        for (at, side) in edges {
            assert!(wrong.push(at, side, id));
        }
        doc.main.paras[0].bookmarks = wrong;
        assert!(!are_sound(&doc.main.paras));
    }
    let mut wrong = Edges::default();
    assert!(wrong.push(2, Side::Start, id) && !wrong.push(1, Side::End, id));
}

#[test]
fn a_paragraph_without_bookmarks_pays_a_pointer() {
    assert_eq!(size_of::<Edges>(), size_of::<usize>());
    assert_eq!(Edges::default().owned_bytes(), 0);
}
