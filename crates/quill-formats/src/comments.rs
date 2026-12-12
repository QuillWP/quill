//! The text each comment is about, as the .docx and RTF readers settle it.
//!
//! A comment's range comes before its mark in both formats, so the readers
//! can't yet know the comment's number when they reach its text. They give
//! the text a provisional number, `PROVISIONAL` plus the range's place in
//! the file, and `settle` swaps in the comment's own once every mark has
//! been read. Numbering comments by their marks keeps the numbers the same
//! when Quill saves a file and opens it again.

use quill_core::Document;
use quill_core::para::chars;
use std::collections::HashMap;

/// Provisional numbers start here, far above any real note number.
pub const PROVISIONAL: u32 = 0x4000_0000;

/// Give each range's text its comment's number (`real` maps provisional
/// numbers to them), or none when the comment is missing. A reply's text
/// belongs to the comment its thread starts with, as Word gives each reply
/// its own copy of the range. Comment marks are never part of a range.
pub fn settle(doc: &mut Document, real: &HashMap<u32, u32>) {
    let info = doc.annotation_info.clone();
    let top = |mut id: u32| {
        for _ in 0..64 {
            match info.get(&id).and_then(|i| i.parent) {
                Some(p) => id = p,
                None => break,
            }
        }
        id
    };
    for p in &mut doc.main.paras {
        if !p.runs.iter().any(|run| run.chp.comment != 0) {
            continue;
        }
        p.format_range(0, p.len(), &mut |c| {
            if c.comment != 0 {
                c.comment = real
                    .get(&c.comment)
                    .copied()
                    .filter(|id| info.contains_key(id))
                    .map_or(0, top);
            }
        });
        let marks: Vec<usize> = p
            .text
            .match_indices(chars::ANNOTATION)
            .map(|(at, _)| at)
            .collect();
        for at in marks {
            p.format_range(at, at + chars::ANNOTATION.len_utf8(), &mut |c| {
                c.comment = 0
            });
        }
    }
}

/// Make the annotations story read from a file Quill's own: tracked
/// changes in it accepted, as Quill does not track changes in annotations
/// (and Word keeps none in comments), and the space after each mark put
/// back.
pub fn finish_annotations(
    story: &mut Vec<quill_core::Paragraph>,
    report: &mut crate::report::ImportReport,
) {
    if quill_core::tracking::any_changes(story) {
        *story = quill_core::tracking::accepted(story);
        report.note(crate::report::COMMENT_CHANGES);
    }
    space_after_marks(story);
}

/// Put back the space Quill keeps between each annotation's mark and its
/// text, which the writers leave out (see `export::annotation_paras`), so
/// that an annotation Quill saves reads back as it was. `paras` is the
/// annotations story.
pub fn space_after_marks(paras: &mut [quill_core::Paragraph]) {
    let mark = chars::ANNOTATION.len_utf8();
    for p in paras {
        if !p.text.starts_with(chars::ANNOTATION) || p.text[mark..].starts_with(' ') {
            continue;
        }
        let chp = space_format(p);
        p.insert(mark, " ", chp);
    }
}

/// The format `space_after_marks` gives the space it puts back after the
/// mark starting `p`: the mark's own, as Quill gives the space it types.
/// The writers leave the space out only when it has this format, so that it
/// reads back the same; a space in another format, as a comment from Word
/// has in its text, is written as text.
pub fn space_format(p: &quill_core::Paragraph) -> quill_core::CharProps {
    quill_core::CharProps {
        object: 0,
        rev: 0,
        ..p.chp_of_char(0)
    }
}
