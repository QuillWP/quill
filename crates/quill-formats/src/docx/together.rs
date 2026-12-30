//! Another address for one link, and typing in another paragraph, in one save.
//! Each is checked and written by itself, as when a save comes between them:
//! the file with the link alone is made in memory, and the typing is an ordinary
//! edit of that. What comes of both is then compared with the file on disk.

use super::parts::same_but;
use super::patch::{with_edits, written};
use super::relink::{before_and_now, only_relinked, with_address};
use super::restored::{is_typing, known};
use super::source::{DocxSource, SourceMap};
use quill_core::{Document, Paragraph};

/// The package of `source` with one link going where it does in `doc`, and what
/// was typed in one other paragraph. None if that is not all that changed, or it
/// is not certain.
pub(super) fn relinked_and_typed(
    source: &DocxSource,
    doc: &Document,
    secs: u64,
) -> Option<Vec<u8>> {
    let (was, is) = before_and_now(source, doc)?;
    let typed = only_typed(&was.main.paras, &is.main.paras, source.newest())?;
    let mut linked = is.clone();
    linked.main.paras[typed].clone_from(&was.main.paras[typed]);
    let bytes = with_address(source, (&was, &linked), secs)?;
    // It has the very letters of the file on disk.
    let between = source.as_at(bytes, &source.revision()?);
    let (map, linked) = (source.map().ok()?, between.map().ok()?);
    if !only_relinked(map, linked) {
        return None;
    }
    let done = with_edits(&between, doc, secs).ok()?.into_owned();
    let done = source.with(done);
    let done = done.map().ok()?;
    let parts = done.parts();
    if parts.beside != *linked.beside() || !differs_only_in(typed, linked, done) {
        return None;
    }
    // All else comes from the file on disk again, and is read back.
    written((source, map), &parts, &is, secs)
}

/// Whether a save that made `new` of `old` did no more than `relinked_and_typed`
/// does: doing the same to `old` again gives `new`, with every part the same.
pub(super) fn only_relinked_and_typed(old: &DocxSource, new: &DocxSource, secs: u64) -> bool {
    let again = || {
        let map = new.map().ok()?;
        let doc = known(new, &[])?;
        let bytes = relinked_and_typed(old, &doc, secs)?;
        same_but(new.bytes(), &bytes, map, &map.parts())
    };
    again() == Some(true)
}

/// The one paragraph of `new` that has other letters than in `old`, if those were
/// typed there. New ones are from `newest` on.
fn only_typed(old: &[Paragraph], new: &[Paragraph], newest: u64) -> Option<usize> {
    if old.len() != new.len() {
        return None;
    }
    let is_other = |i: &usize| {
        let (old, new) = (&old[*i], &new[*i]);
        old.text != new.text || !old.identity.is_same(&new.identity)
    };
    let mut others = (0..old.len()).filter(is_other);
    let (Some(i), None) = (others.next(), others.next()) else {
        return None;
    };
    is_typing(&old[i..=i], &new[i..=i], newest).then_some(i)
}

/// Whether the main parts are the same but for the paragraph `i`.
fn differs_only_in(i: usize, old: &SourceMap, new: &SourceMap) -> bool {
    around(old, i).is_some_and(|old| around(new, i) == Some(old))
}

/// What is before and after the paragraph `i` in the main part.
fn around(map: &SourceMap, i: usize) -> Option<[&str; 2]> {
    let at = map.element(i)?;
    Some([map.xml().get(..at.start)?, map.xml().get(at.end..)?])
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_core::text::from_plain_text;
    use quill_core::{Position, StoryId};

    /// A file with these paragraphs, open.
    fn open(text: &str) -> (DocxSource, Document) {
        let bytes = crate::docx::write(&from_plain_text(text), 0);
        let mut doc = crate::docx::read(&bytes).unwrap();
        doc.keep_in_bounds();
        let source = DocxSource::new(bytes);
        source.identify(&mut doc);
        (source, doc)
    }

    fn type_in(doc: &mut Document, para: usize) {
        let look = doc.main.paras[para].chp_at(1);
        doc.insert_text(StoryId::Main, Position::new(para, 1), "!", look);
    }

    #[test]
    fn typing_is_in_one_paragraph() {
        let (source, was) = open("One\nTwo\nThree");
        let typed = |is: &Document| only_typed(&was.main.paras, &is.main.paras, source.newest());
        let mut is = was.clone();
        assert_eq!(typed(&is), None);
        type_in(&mut is, 1);
        assert_eq!(typed(&is), Some(1));
        type_in(&mut is, 2);
        assert_eq!(typed(&is), None);
    }

    #[test]
    fn a_main_part_differs_only_in_the_paragraph_named() {
        let (old, _) = open("One\nTwo\nThree");
        let (new, _) = open("One\nTwo!\nThree");
        let (old, new) = (old.map().unwrap(), new.map().unwrap());
        assert!(differs_only_in(1, old, new));
        assert!(!differs_only_in(0, old, new));
        assert!(!differs_only_in(2, old, new));
        assert!(!differs_only_in(9, old, new));
    }
}
