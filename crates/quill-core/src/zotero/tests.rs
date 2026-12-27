use super::*;
use crate::props::{CharProps, Script};
use crate::story::Selection;

const MAIN: StoryId = StoryId::Main;

fn doc(text: &str) -> Document {
    crate::text::from_plain_text(text)
}

fn at(para: usize, offset: usize) -> Position {
    Position::new(para, offset)
}

fn item(n: usize) -> u32 {
    intern(&format!("ITEM CSL_CITATION {{\"test\":{n}}}"))
}

fn bibl(n: usize) -> u32 {
    intern(&format!("BIBL {{\"test\":{n}}} CSL_BIBLIOGRAPHY"))
}

fn plain(text: &str) -> FieldText {
    text.split('\n')
        .map(|line| {
            vec![Piece {
                text: line.into(),
                look: Look::default(),
            }]
        })
        .collect()
}

fn put(d: &mut Document, para: usize, offset: usize, id: u32, text: &str, note: bool) {
    let chp = d.main.paras[para].chp_at(offset);
    d.insert_zotero_field(MAIN, at(para, offset), chp, id, note)
        .unwrap();
    let f = d.zotero_fields().into_iter().find(|f| f.id == id).unwrap();
    d.set_zotero_text(&f, &plain(text));
}

fn texts(d: &Document) -> Vec<(String, usize)> {
    d.zotero_fields()
        .iter()
        .map(|f| (d.zotero_text(f), f.note))
        .collect()
}

fn lines(d: &Document) -> Vec<&str> {
    d.main.paras.iter().map(|p| p.text.as_str()).collect()
}

#[test]
fn a_code_has_one_number_and_limits_hold() {
    assert_eq!(intern(""), 0);
    assert_eq!(item(1), item(1));
    assert_ne!(item(1), item(2));
    assert_eq!(intern(&"x".repeat(MAX_CODE_BYTES + 1)), 0);
    assert!(code(0).is_none());
}

#[test]
fn text_typed_beside_a_citation_is_not_part_of_it() {
    let mut d = doc("As shown.");
    put(&mut d, 0, 8, item(10), " (A)", false);
    assert_eq!(d.main.paras[0].text, "As shown (A).");
    let p = &d.main.paras[0];
    assert_eq!(p.chp_at(8).zotero, 0);
    assert_eq!(p.chp_at(12).zotero, 0);
    assert_ne!(p.chp_at(10).zotero, 0);
    // At the start of a paragraph and at its end too.
    let mut d = doc("");
    put(&mut d, 0, 0, item(11), "(A)", false);
    assert_eq!(d.main.paras[0].chp_at(0).zotero, 0);
    assert_eq!(d.main.paras[0].chp_at(3).zotero, 0);
}

#[test]
fn fields_come_in_reading_order_with_their_notes() {
    let mut d = doc("one two three");
    put(&mut d, 0, 13, item(23), "[3]", false);
    put(&mut d, 0, 7, item(22), "Two.", true);
    put(&mut d, 0, 3, item(21), "[1]", false);
    assert_eq!(
        texts(&d),
        [("[1]".into(), 0), ("Two.".into(), 1), ("[3]".into(), 0)]
    );
    // The insertion point beside the note's mark finds the note's field.
    let mark = d.main.paras[0].text.find(chars::FOOTNOTE).unwrap();
    assert_eq!(d.zotero_field_near(MAIN, at(0, mark)), Some(1));
    assert_eq!(d.zotero_field_near(MAIN, at(0, 4)), Some(0));
    assert_eq!(d.zotero_field_near(MAIN, at(0, 1)), None);
    // Deleting a note's only field takes the note.
    let f = d.zotero_fields()[1].clone();
    d.delete_zotero_field(&f);
    assert_eq!(texts(&d).len(), 2);
    assert!(!d.main.paras[0].text.contains(chars::FOOTNOTE));
}

#[test]
fn new_text_takes_the_look_around_it_and_the_same_text_changes_nothing() {
    let mut d = doc("plain end");
    d.format_chars(MAIN, at(0, 0), at(0, 9), |c| c.size = 30);
    put(&mut d, 0, 5, item(30), "x", false);
    let look = |italic, script| Look {
        italic,
        script,
        ..Look::default()
    };
    let text = vec![vec![
        Piece {
            text: "Ibid".into(),
            look: look(true, Script::None),
        },
        Piece {
            text: "2".into(),
            look: look(false, Script::Super),
        },
    ]];
    let f = d.zotero_fields()[0].clone();
    d.set_zotero_text(&f, &text);
    let p = &d.main.paras[0];
    assert_eq!(p.text, "plainIbid2 end");
    assert!(p.chp_of_char(5).italic && p.chp_of_char(5).size == 30);
    assert!(p.chp_of_char(9).script == Script::Super && !p.chp_of_char(9).italic);
    assert!(!p.chp_of_char(10).italic);
    // Italic from Zotero is not taken for the text's own the next time.
    d.commit(Selection::default());
    let before = d.main.clone();
    let depth = d.undo_depth();
    let f = d.zotero_fields()[0].clone();
    d.set_zotero_text(&f, &text);
    d.commit(Selection::default());
    assert_eq!((&d.main, d.undo_depth()), (&before, depth));
    d.set_zotero_text(&f, &plain("Ibid"));
    assert!(!d.main.paras[0].chp_of_char(5).italic);
}

#[test]
fn a_bibliography_takes_paragraphs_of_its_own() {
    let mut d = doc("before after\nlast");
    put(&mut d, 0, 7, bibl(40), "A\nB\nC", false);
    assert_eq!(lines(&d), ["before ", "A", "B", "C", "after", "last"]);
    assert_eq!(texts(&d), [("A\nB\nC".into(), 0)]);
    let style = d.styles.find(crate::sources::BIBLIOGRAPHY).unwrap();
    assert!(d.main.paras[1..4].iter().all(|p| p.pap.style == style));
    assert_ne!(d.main.paras[4].pap.style, style);
    // Shorter, then longer, keeping a change to its look.
    d.format_paras(MAIN, 1, 3, |p| p.after = 99);
    for text in ["A", "A\nB\nC\nD"] {
        let f = d.zotero_fields()[0].clone();
        d.set_zotero_text(&f, &plain(text));
        assert_eq!(texts(&d), [(text.into(), 0)]);
    }
    assert!(d.main.paras[1..5].iter().all(|p| p.pap.after == 99));
    assert_eq!(d.main.paras[5].text, "after");
}

#[test]
fn text_typed_into_a_bibliography_stays_when_it_is_updated() {
    let mut d = doc("");
    put(&mut d, 0, 0, bibl(50), "A\nB\nC", false);
    let below = d.split_paragraph(MAIN, at(0, 1));
    d.insert_text(MAIN, below, "Mine", CharProps::default());
    assert_eq!(lines(&d), ["A", "Mine", "B", "C"]);
    let f = d.zotero_fields();
    assert_eq!(f.len(), 1, "{f:?}");
    d.set_zotero_text(&f[0], &plain("X\nY"));
    let left: Vec<&str> = lines(&d).into_iter().filter(|t| !t.is_empty()).collect();
    assert_eq!(left, ["X", "Y", "Mine"]);
}

#[test]
fn citations_move_between_the_text_and_footnotes() {
    let mut d = doc("See here.");
    put(&mut d, 0, 8, item(60), "(A)", false);
    let f = d.zotero_fields()[0].clone();
    d.move_zotero_field(&f, true);
    assert_eq!(texts(&d), [("(A)".into(), 1)]);
    assert_eq!(
        d.main.paras[0].text,
        format!("See here{}.", chars::FOOTNOTE)
    );
    let f = d.zotero_fields()[0].clone();
    d.move_zotero_field(&f, false);
    assert_eq!(texts(&d), [("(A)".into(), 0)]);
    assert_eq!(d.main.paras[0].text, "See here(A).");
}

#[test]
fn undo_unlink_and_copy() {
    let mut d = doc("See here.");
    d.commit(Selection::default());
    let before = d.main.clone();
    d.begin("Zotero Citation", Selection::default());
    put(&mut d, 0, 8, item(70), "(A)", false);
    d.set_zotero_data("data");
    d.commit(Selection::default());
    // A copy in another document is a citation there too.
    let copy = d.copy(MAIN, at(0, 0), at(0, 11));
    let mut other = doc("");
    other.insert_fragment(MAIN, at(0, 0), &copy);
    assert_eq!(texts(&other), [("(A)".into(), 0)]);
    d.undo();
    assert_eq!((&d.main, d.props.zotero_data.as_str()), (&before, ""));
    d.redo();
    assert_eq!(d.props.zotero_data, "data");
    let f = d.zotero_fields()[0].clone();
    d.unlink_zotero_field(&f);
    assert!(!d.has_zotero_fields());
    assert_eq!(d.main.paras[0].text, "See here(A).");
}

#[test]
fn tracked_updates_can_be_rejected() {
    let mut d = doc("See here.");
    put(&mut d, 0, 8, item(80), "(A)", false);
    d.props.track_changes = true;
    let f = d.zotero_fields()[0].clone();
    d.set_zotero_text(&f, &plain("(B)"));
    assert_eq!(texts(&d), [("(B)".into(), 0)]);
    // A new code changes nothing to see, so it is not a tracked change.
    let revs =
        |d: &Document| -> Vec<u32> { d.main.paras[0].runs.iter().map(|r| r.chp.rev).collect() };
    let before = revs(&d);
    let f = d.zotero_fields()[0].clone();
    d.set_zotero_code(&f, item(81));
    assert_eq!(revs(&d), before);
    let end = d.main.paras[0].len();
    d.reject_changes(MAIN, at(0, 0), at(0, end));
    assert_eq!(texts(&d), [("(A)".into(), 0)]);
}

/// Found by fuzzing: only the main text was searched for the bibliography's
/// parts, so one in a footnote, as Word allows, could not be unlinked.
#[test]
fn a_bibliography_in_a_footnote_is_changed_and_unlinked() {
    let mut d = doc("One.\nTwo.");
    put(&mut d, 0, 3, bibl(1), "Ant.", true);
    let f = d.zotero_fields()[0].clone();
    assert_eq!(f.story, StoryId::Notes);
    d.set_zotero_code(&f, bibl(2));
    let f = d.zotero_fields()[0].clone();
    assert_eq!(f.id, bibl(2));
    // A copy in the text and the one in the note stay alike.
    put(&mut d, 1, 4, bibl(3), "Bee.", false);
    let copy = d.zotero_fields()[1].clone();
    d.set_zotero_code(&copy, bibl(2));
    let f = d.zotero_fields()[0].clone();
    d.unlink_zotero_field(&f);
    assert!(!d.has_zotero_fields());
    assert!(d.notes.paras.iter().any(|p| p.text.contains("Ant.")));
}

/// Found by fuzzing: a citation went on being counted after a tracked change
/// deleted its footnote, so Zotero's next request was refused.
#[test]
fn a_citation_in_a_footnote_deleted_by_a_tracked_change_is_gone() {
    let mut d = doc("One.\nTwo.");
    put(&mut d, 0, 3, item(1), "Ant.", true);
    put(&mut d, 1, 3, item(2), "Bee.", true);
    d.props.track_changes = true;
    let f = d.zotero_fields()[0].clone();
    d.delete_zotero_field(&f);
    // The footnote after it keeps its number until the change is accepted.
    assert_eq!(texts(&d), [("Bee.".to_string(), 2)]);
}
