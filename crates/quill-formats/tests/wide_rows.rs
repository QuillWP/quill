//! A row wider than `Twips` can count: its cell edges must stop at the
//! largest value, not wrap, when it is saved in each format.

use quill_core::Document;
use quill_core::limits::MAX_LENGTH;
use quill_core::para::{Mark, Paragraph};
use quill_core::props::RowProps;
use quill_formats::{docx, native, odt, rtf};

/// One row of cells at the widest a cell may be, more of them than
/// `i32::MAX` twips holds.
fn too_wide() -> Document {
    let n = (i32::MAX / MAX_LENGTH) as usize + 100;
    let mut doc = Document::new();
    let mut paras = Vec::with_capacity(n + 2);
    for _ in 0..n {
        let mut p = Paragraph::default();
        p.pap.set_level(1);
        p.mark = Mark::CellEnd;
        paras.push(p);
    }
    let mut end = Paragraph::default();
    end.pap.set_level(1);
    end.mark = Mark::RowEnd;
    let mut row = RowProps::even(n, MAX_LENGTH);
    // Starting left of the margin, so the last edge minus the first is
    // past `i32::MAX` too.
    row.indent = -MAX_LENGTH;
    end.row = Some(Box::new(row));
    paras.push(end);
    paras.push(Paragraph::default());
    doc.main.paras = paras;
    doc
}

#[test]
fn cell_edges_stop_at_the_largest_twips() {
    let doc = too_wide();
    let row = doc.main.paras[doc.main.paras.len() - 2]
        .row
        .as_ref()
        .unwrap();
    let lefts = row.lefts(12_240);
    assert!(lefts.windows(2).all(|w| w[0] <= w[1]));
    assert_eq!(*lefts.last().unwrap(), i32::MAX);
    assert_eq!(row.width(), i32::MAX);
}

#[test]
fn a_row_wider_than_twips_saves_in_every_format() {
    let doc = too_wide();
    // Debug builds stop on overflow, so these only have to finish.
    assert!(!docx::write(&doc, 0).is_empty());
    assert!(!rtf::write(&doc).is_empty());
    assert!(!odt::write(&doc, 0).is_empty());
    assert!(!native::write(&doc, 0).is_empty());
}
