//! The bookmarks of a DOCX in a `.qwp`: what each is (Document tag 22), and where
//! it begins and ends (Paragraph tag 10), so that a document that comes back
//! after a crash still has them. The file has numbers of its own for them. If
//! anything of them makes no sense, none is read: the text is there all the same.

use super::{Damaged, Out, fields, flag, uint};
use quill_core::Document;
use quill_core::bookmark::{Bookmark, BookmarkId, Edge, Edges, Owner, Side};
use std::cell::RefCell;
use std::collections::HashMap;

/// Those of a file being read.
#[derive(Default)]
struct BookmarksRead {
    /// The file's numbers and this process's.
    ids: HashMap<u32, BookmarkId>,
    are_damaged: bool,
}

thread_local! {
    /// The numbers in the file being written.
    static WRITTEN: RefCell<HashMap<BookmarkId, u32>> = Default::default();
    static READ: RefCell<BookmarksRead> = Default::default();
}

/// Number the bookmarks of a compact document from one, in the order of the
/// text, for all that is then written.
pub(super) fn number(doc: &Document) -> Vec<BookmarkId> {
    let all = doc.bookmarks_in_text();
    WRITTEN.set(all.iter().copied().zip(1..).collect());
    all
}

/// Document tag 22, for each of `all`, once all the text is written.
pub(super) fn write(o: &mut Out, doc: &Document, all: &[BookmarkId]) {
    WRITTEN.take();
    for (number, id) in (1..).zip(all) {
        let Some(bookmark) = doc.bookmark(*id) else {
            continue;
        };
        let Bookmark {
            part,
            number: in_word,
            name,
            owner,
        } = bookmark;
        let (kind, note) = match owner {
            Owner::Body => (0, None),
            Owner::Header => (1, None),
            Owner::Footnote(note) => (2, Some(note)),
            Owner::Endnote(note) => (3, Some(note)),
        };
        o.nest(22, |o| {
            o.uint(1, number);
            o.text(2, part);
            o.text(3, in_word);
            o.text(4, name);
            o.uint(5, kind);
            if let Some(note) = note {
                o.text(6, note);
            }
        });
    }
}

/// Paragraph tag 10, for each of `edges`.
pub(super) fn write_edges(o: &mut Out, edges: &Edges) {
    for Edge { at, side, id } in edges.all() {
        if let Some(number) = WRITTEN.with_borrow(|written| written.get(id).copied()) {
            o.nest(10, |o| {
                o.uint(1, number.into());
                o.uint(2, *at as u64);
                if *side == Side::End {
                    o.flag(3, true);
                }
            });
        }
    }
}

/// Forget those of the last file.
pub(super) fn begin() {
    READ.take();
}

fn note_damage() {
    READ.with_borrow_mut(|read| read.are_damaged = true);
}

/// Document tag 22, before any paragraph is read.
pub(super) fn read(doc: &mut Document, b: &[u8]) {
    let added = bookmark_of(b).ok().and_then(|(number, bookmark)| {
        let id = doc.add_bookmark(bookmark)?;
        let is_first = READ.with_borrow_mut(|read| read.ids.insert(number, id).is_none());
        is_first.then_some(())
    });
    if added.is_none() {
        note_damage();
    }
}

fn bookmark_of(b: &[u8]) -> Result<(u32, Bookmark), Damaged> {
    let (mut number, mut kind, mut note) = (None, 0, None);
    let (mut part, mut in_word, mut name) = (None, None, None);
    let text = |f: &[u8]| {
        let text = std::str::from_utf8(f).map_err(|_| Damaged)?;
        Ok(Some(text.to_owned()))
    };
    for (tag, f) in fields(b)? {
        match tag {
            1 => number = Some(number_of(f)?),
            2 => part = text(f)?,
            3 => in_word = text(f)?,
            4 => name = text(f)?,
            5 => kind = uint(f)?,
            6 => note = text(f)?,
            _ => {}
        }
    }
    let owner = match (kind, note) {
        (0, None) => Owner::Body,
        (1, None) => Owner::Header,
        (2, Some(note)) => Owner::Footnote(note),
        (3, Some(note)) => Owner::Endnote(note),
        _ => return Err(Damaged),
    };
    let bookmark = Bookmark {
        part: part.ok_or(Damaged)?,
        number: in_word.ok_or(Damaged)?,
        name: name.ok_or(Damaged)?,
        owner,
    };
    Ok((number.ok_or(Damaged)?, bookmark))
}

/// One too large is none, not the largest there is.
fn number_of(b: &[u8]) -> Result<u32, Damaged> {
    u32::try_from(uint(b)?).map_err(|_| Damaged)
}

/// Paragraph tag 10: the edges in a paragraph, in order. `settle` looks at
/// whether they fit the text.
pub(super) fn read_edges(all: &[&[u8]]) -> Edges {
    let mut edges = Edges::default();
    for b in all {
        if !edge_of(b).is_ok_and(|Edge { at, side, id }| edges.push(at, side, id)) {
            note_damage();
        }
    }
    edges
}

fn edge_of(b: &[u8]) -> Result<Edge, Damaged> {
    let (mut id, mut at, mut side) = (None, None, Side::Start);
    for (tag, f) in fields(b)? {
        match tag {
            1 => {
                let number = number_of(f)?;
                id = READ.with_borrow(|read| read.ids.get(&number).copied());
            }
            2 => at = Some(usize::try_from(uint(f)?).map_err(|_| Damaged)?),
            3 if flag(f)? => side = Side::End,
            _ => {}
        }
    }
    Ok(Edge {
        at: at.ok_or(Damaged)?,
        side,
        id: id.ok_or(Damaged)?,
    })
}

/// Whether the bookmarks read are as the rest of Quill has them. If not, all of
/// them are taken out.
pub(super) fn settle(doc: &mut Document) -> bool {
    let is_damaged = READ.take().are_damaged | doc.settle_bookmarks();
    if is_damaged {
        doc.forget_bookmarks();
    }
    !is_damaged
}
