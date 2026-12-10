#![no_main]

use libfuzzer_sys::fuzz_target;
use quill_core::limits::{MAX_LIST_DEFINITIONS, MAX_LISTS};
use quill_core::{Document, Position, Selection, StoryId};
use std::sync::OnceLock;

#[path = "../support/editing.rs"]
mod editing;

/// Twelve paragraphs in a document whose lists and definitions are a few
/// short of the limits, so a program can reach them.
fn nearly_full() -> Document {
    static DOC: OnceLock<Document> = OnceLock::new();
    DOC.get_or_init(|| {
        let lines: Vec<String> = (0..12).map(|i| format!("Item {i}")).collect();
        let mut doc = quill_core::text::from_plain_text(&lines.join("\n"));
        let numbering = &mut doc.styles.numbering;
        // Every other list shares the first definition.
        while numbering.lists.len() < MAX_LISTS - 3 {
            let added = if numbering.lists.len() % 2 == 0 {
                numbering.add_standard(false)
            } else {
                numbering.add_list(0)
            };
            if added.is_none() {
                break;
            }
        }
        doc.forget_history();
        doc
    })
    .clone()
}

fn position(doc: &Document, a: u8, b: u8) -> Position {
    let para = usize::from(a) % doc.main.paras.len();
    let text = &doc.main.paras[para].text;
    let offsets: Vec<_> = text
        .char_indices()
        .map(|(i, _)| i)
        .chain([text.len()])
        .collect();
    Position::new(para, offsets[usize::from(b) % offsets.len()])
}

fn within_limits(doc: &Document) {
    let numbering = &doc.styles.numbering;
    assert!(
        numbering.lists.len() <= MAX_LISTS,
        "{} lists",
        numbering.lists.len()
    );
    assert!(
        numbering.definitions.len() <= MAX_LIST_DEFINITIONS,
        "{} definitions",
        numbering.definitions.len()
    );
}

/// After saving, every list a paragraph or style names is there.
fn lists_resolve(doc: &Document) {
    let numbering = &doc.styles.numbering;
    let refs = doc
        .main
        .paras
        .iter()
        .chain(&doc.notes.paras)
        .chain(doc.headers.iter().flat_map(|h| &h.paras))
        .filter_map(|p| p.pap.list)
        .chain(doc.styles.styles.iter().filter_map(|s| s.pap.list));
    for r in refs {
        assert!(numbering.list(r.list).is_some(), "list {} is gone", r.list);
    }
}

// The first byte picks the document: the program's own twelve items, one
// nearly out of lists, or a .qwp or .docx after the program. Then come
// four-byte operations: what to do and where.
fuzz_target!(|data: &[u8]| {
    let Some((&choice, rest)) = data.split_first() else {
        return;
    };
    let ops = usize::from(choice >> 2).min(rest.len() / 4);
    let (program, body) = rest.split_at(ops * 4);
    let mut doc = match choice & 3 {
        0 => quill_core::text::from_plain_text("One\nTwo\nThree\nFour\nFive\nSix"),
        1 => nearly_full(),
        _ => {
            let read = if body.starts_with(b"PK") {
                quill_formats::docx::read(body)
            } else {
                quill_formats::native::read(body)
            };
            let Ok(doc) = read else {
                return;
            };
            doc
        }
    };
    doc.keep_in_bounds();
    doc.forget_history();
    within_limits(&doc);

    for op in program.chunks_exact(4) {
        let a = position(&doc, op[1], 0);
        let b = position(&doc, op[2], 0);
        let (first, last) = (a.para.min(b.para), a.para.max(b.para));
        let selection = Selection::new(a, b);
        doc.begin("List", selection);
        match op[0] % 8 {
            0 => doc.toggle_list(StoryId::Main, first, last, false),
            1 => doc.toggle_list(StoryId::Main, first, last, true),
            2 => {
                doc.change_list_level(StoryId::Main, first, last, op[3] & 1 == 0);
            }
            3 => doc.restart_numbering(StoryId::Main, first, Some(i32::from(op[3]) - 8)),
            4 => doc.restart_numbering(StoryId::Main, first, None),
            5 => {
                let (s, e) = Selection::new(a, position(&doc, op[2], op[3])).range();
                doc.delete(StoryId::Main, s, e);
            }
            6 => {
                doc.commit(selection);
                doc.undo();
                within_limits(&doc);
                continue;
            }
            _ => {
                doc.commit(selection);
                doc.redo();
                within_limits(&doc);
                continue;
            }
        }
        doc.commit(selection);
        editing::valid(&doc);
        within_limits(&doc);
    }

    // Saving drops the unused lists and keeps every one still named, and
    // what was saved opens again.
    let saved = doc.compact_for_save();
    within_limits(&saved);
    lists_resolve(&saved);
    let back = quill_formats::native::read(&quill_formats::native::write(&doc, 0))
        .expect("Quill must reopen its own save");
    lists_resolve(&back);
    // Exports are written from the compacted document, as saving does.
    let back = quill_formats::docx::read(&quill_formats::docx::write(&saved, 0))
        .expect("Quill must reopen its own DOCX export");
    within_limits(&back);
});
