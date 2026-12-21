use super::valid;
use quill_core::numbering::{ListDefinition, ListRef, labels};
use quill_core::styles::StyleSheet;
use quill_core::{Document, Position, Selection, Story, StoryId};

const MAIN: StoryId = StoryId::Main;
type Snapshot = (Story, StyleSheet);

fn snapshot(doc: &Document) -> Snapshot {
    (doc.main.clone(), doc.styles.clone())
}

fn assign(doc: &mut Document, style: u16, reference: Option<ListRef>) {
    let st = doc.styles.get(style);
    let mut pap = st.pap.clone();
    let chp = st.own();
    pap.list = reference;
    (pap.left, pap.first) = reference
        .and_then(|r| doc.list_level(r))
        .map_or((0, 0), |level| (level.left, -level.hanging));
    doc.redefine_style(style, pap, chp);
}

fn label_text(doc: &Document) -> Vec<Option<String>> {
    labels(&doc.styles.numbering, &doc.main.paras)
        .into_iter()
        .map(|label| label.map(|label| label.text))
        .collect()
}

fn inspect(doc: &Document) {
    valid(doc);
    let labels = labels(&doc.styles.numbering, &doc.main.paras);
    for (p, label) in doc.main.paras.iter().zip(labels) {
        if let Some(reference) = p.pap.list {
            let level = doc
                .list_level(reference)
                .expect("list item has a valid level");
            let label = label.expect("list item has a label");
            if level.is_bullet() {
                assert_eq!(label.number, 0);
                assert_eq!(label.text, quill_core::numbering::bullet_text(&level.text));
            }
        } else {
            assert!(label.is_none(), "ordinary text has no label");
        }
    }
    for style in &doc.styles.styles {
        if let Some(reference) = style.pap.list {
            assert!(
                doc.list_level(reference).is_some(),
                "style has a valid list"
            );
        }
    }
}

fn check_save(doc: &Document, exchange: bool) {
    let back = quill_formats::native::read(&quill_formats::native::write(doc, 0))
        .expect("native save reopens");
    // Saving drops lists nothing uses and renumbers the rest
    // (`prune_lists`), so the file holds the compacted document's lists.
    assert_eq!(
        snapshot(&back),
        snapshot(&doc.compact_for_save()),
        "native save keeps list state"
    );
    assert_eq!(label_text(&back), label_text(doc));
    if exchange {
        let back = quill_formats::docx::read(&quill_formats::docx::write(doc, 0))
            .expect("DOCX save reopens");
        assert_eq!(
            label_text(&back),
            label_text(doc),
            "DOCX keeps visible list labels"
        );
        let styles = |d: &Document| {
            d.styles
                .styles
                .iter()
                .filter_map(|s| Some((s.name.clone(), s.pap.list?.level)))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            styles(&back),
            styles(doc),
            "DOCX keeps paragraph style list levels"
        );
    }
}

/// One list fuzz action's inputs.
struct ListAction {
    action: u8,
    index: u8,
    value: u8,
    para: usize,
    caret: Position,
}

/// Apply one list or style edit action to `doc`.
fn apply_list_action(
    doc: &mut Document,
    a: &ListAction,
    styles: [u16; 3],
    (numbers, bullets): (ListRef, ListRef),
    before: &Snapshot,
) {
    let (para, caret, value, index) = (a.para, a.caret, a.value, a.index);
    let selected_style = styles[usize::from(value) % styles.len()];
    let (parent, child) = (styles[1], styles[2]);
    match a.action {
        0 => doc.apply_style(MAIN, para, para, selected_style),
        1 => doc.toggle_list(MAIN, para, para, value % 2 == 0),
        2 => {
            doc.change_list_level(MAIN, para, para, value % 2 == 0);
        }
        3 => {
            doc.restart_numbering(MAIN, para, Some(i32::from(value)));
            if let Some(label) = &labels(&doc.styles.numbering, &doc.main.paras)[para]
                && let Some(reference) = doc.main.paras[para].pap.list
                && !doc.is_bulleted(reference)
            {
                assert_eq!(
                    label.number,
                    i32::from(value),
                    "restart sets the item's number"
                );
            }
        }
        4 => {
            doc.continue_numbering(MAIN, para);
        }
        5 => {
            let style = if index % 2 == 0 { parent } else { child };
            let old = doc.styles.get(style).pap.list;
            let reference = match value % 4 {
                0 => None,
                1 => Some(bullets),
                2 => Some(numbers),
                _ => Some(ListRef {
                    level: 1,
                    ..numbers
                }),
            };
            assign(doc, style, reference);
            for (prev, now) in before.0.paras.iter().zip(&doc.main.paras) {
                if prev.pap.style == style {
                    let expected = if prev.pap.list == old {
                        reference
                    } else {
                        prev.pap.list
                    };
                    assert_eq!(now.pap.list, expected, "only inherited lists change");
                }
            }
        }
        6 => {
            let end = doc.split_paragraph(MAIN, caret);
            assert_eq!(end.para, para + 1);
        }
        7 => doc.remove_list_number(MAIN, para),
        _ => doc.revert_to_style(MAIN, para, para),
    }
}

/// Bounded programs of list and paragraph-style edits with saved-state
/// checks for direct overrides, history, and list labels after reopening.
pub fn exercise(data: &[u8]) {
    let mut doc = quill_core::text::from_plain_text("One\nDetail\nTwo\nAnother detail\nText");
    let parent = doc.add_style("Step", 0, None, Default::default(), Default::default());
    let child = doc.add_style("Substep", 0, None, Default::default(), Default::default());
    let mut outline = ListDefinition::standard(false);
    outline.levels[1].text = "%1.%2.".into();
    outline.levels[1].format = "decimal".into();
    let numbers = doc.add_style_list(outline, parent, 0).unwrap();
    let bullets = doc
        .add_style_list(ListDefinition::standard(true), child, 0)
        .unwrap();
    assign(&mut doc, parent, Some(numbers));
    assign(
        &mut doc,
        child,
        Some(ListRef {
            level: 1,
            ..numbers
        }),
    );
    for (para, style) in [parent, child, parent, child].into_iter().enumerate() {
        doc.apply_style(MAIN, para, para, style);
    }
    assert_eq!(
        label_text(&doc),
        ["1.", "1.1.", "2.", "2.1."]
            .into_iter()
            .map(|s| Some(s.to_string()))
            .chain([None])
            .collect::<Vec<_>>()
    );
    doc.forget_history();
    let mut undo = Vec::new();
    let mut redo = Vec::new();
    for [action, index, value] in data.as_chunks::<3>().0.iter().copied().take(48) {
        let para = usize::from(index) % doc.main.paras.len();
        let caret = Position::new(para, doc.main.paras[para].len());
        let selection = Selection::caret(caret);
        let styles = [0, parent, child];
        match action % 12 {
            9 => {
                if let Some(step) = undo.pop() {
                    redo.push(snapshot(&doc));
                    doc.undo().expect("an Undo step");
                    assert_eq!(snapshot(&doc), step, "Undo restores list state");
                }
            }
            10 => {
                if let Some(step) = redo.pop() {
                    undo.push(snapshot(&doc));
                    doc.redo().expect("a Redo step");
                    assert_eq!(snapshot(&doc), step, "Redo restores list state");
                }
            }
            11 => check_save(&doc, value % 2 == 0),
            action => {
                let before = snapshot(&doc);
                doc.mark_saved();
                doc.begin("Fuzz list edit", selection);
                let a = ListAction {
                    action,
                    index,
                    value,
                    para,
                    caret,
                };
                apply_list_action(&mut doc, &a, styles, (numbers, bullets), &before);
                doc.commit(selection);
                assert_eq!(
                    before
                        .0
                        .paras
                        .iter()
                        .map(|p| p.text.as_str())
                        .collect::<String>(),
                    doc.main
                        .paras
                        .iter()
                        .map(|p| p.text.as_str())
                        .collect::<String>(),
                    "list edits leave text intact"
                );
                if doc.is_modified() {
                    undo.push(before);
                    redo.clear();
                }
            }
        }
        inspect(&doc);
        assert_eq!(doc.undo_label().is_some(), !undo.is_empty());
        assert_eq!(doc.redo_label().is_some(), !redo.is_empty());
    }
    check_save(&doc, false);
}
