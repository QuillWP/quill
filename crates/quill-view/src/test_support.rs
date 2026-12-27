//! What the tests of this crate and of the app both set up. It is compiled
//! for everyone, since one crate's tests can't use another's test code, and
//! the linker leaves it out of the program.

use crate::docview::DocView;
use quill_core::document::StoryId;
use quill_core::{Document, Position, Selection};
use quill_layout::{Catalog, Fonts};

/// The installed fonts, or None on a machine without any.
pub fn test_fonts() -> Option<Fonts> {
    let f = Fonts::new(Catalog::scan_system());
    (!f.family_names().is_empty()).then_some(f)
}

/// A view of a 2 by 3 table with the insertion point in its first cell.
pub fn view_with_table() -> DocView {
    let mut v = DocView::new(Document::new(), "T".into());
    let at = v
        .doc
        .insert_table(StoryId::Main, Position::new(0, 0), 2, 3, 2000);
    v.set_selection(Selection::caret(at));
    v
}
