//! What saves took out of a .docx since it was opened. The file cannot give
//! that back, such as which of some deleted words were in a bookmark, but
//! Undo goes back past a save, and the next save then needs it. Undo brings
//! back the very letters there were, so they are what is looked for: text
//! that only reads the same is new text.

use super::align::{by_marks, says_where};
use super::parts::Parts;
use super::relink::only_relinked;
use super::source::{Identities, Revision, SourceMap};
use quill_core::identity::Identity;
use quill_core::{Document, Paragraph};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

/// The most text kept, which is what Undo may keep too. The oldest goes
/// first: then an Undo that far back is saved like any other edit, or is
/// refused if it could belong in a bookmark.
const MOST_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Default)]
pub(super) struct History {
    /// The latest last.
    paragraphs: Vec<Replaced>,
    states: Vec<Arc<State>>,
    /// Which letters there were before the last of `states`, if that save
    /// only took something out of one part beside the main one, or only gave
    /// one link another address, or may have done that and typed in one
    /// paragraph. That it is kept proves nothing (`Restored`).
    revision: Option<Arc<Revision>>,
}

/// A paragraph as it was before a save that changed it.
#[derive(Clone)]
struct Replaced {
    /// Its place in the main text now.
    index: usize,
    identity: Identity,
    /// All of its element.
    xml: Arc<str>,
    /// See `Identities::newest`, for the file that it was in.
    newest: u64,
}

/// A paragraph as it was in the file before a save.
pub(super) struct Earlier<'a> {
    pub xml: &'a str,
    pub identity: &'a Identity,
    /// The letters from this on were typed since.
    pub newest: u64,
}

/// How to get the main part from before a save back from the one after it.
struct State {
    /// Stands for the text there was (`state`).
    text: u64,
    /// Where the two main parts differ, in order.
    changes: Vec<Changed>,
    /// What the save did to the other parts, by their names.
    beside: Vec<(String, Before)>,
}

/// A part from before a save.
enum Before {
    /// It differs in this.
    Differs(Vec<Changed>),
    /// There was none.
    None,
    /// It was this, and there is none after.
    Was(String),
}

/// Some bytes of the main part after a save, and those there were.
struct Changed {
    now: Range<usize>,
    was: String,
}

/// A number that stands for the text of `paras`.
pub(super) fn texts(paras: &[Paragraph]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for para in paras {
        para.text.hash(&mut hasher);
    }
    hasher.finish()
}

/// A number that stands for the letters and marks of `doc` with this look, and
/// no others.
pub(super) fn state(doc: &Document) -> u64 {
    let mut hasher = DefaultHasher::new();
    let text = [&doc.main, &doc.notes].into_iter();
    let stories = text.chain(doc.stored_header_stories());
    for para in stories.flat_map(|story| &story.paras) {
        for letters in para.identity.stretches() {
            letters.hash(&mut hasher);
        }
        (para.identity.mark(), 0usize).hash(&mut hasher);
        para.bookmarks.all().hash(&mut hasher);
        for (start, end, look) in para.run_bounds() {
            (start, end, look).hash(&mut hasher);
        }
        (&para.mark_chp, &para.pap).hash(&mut hasher);
    }
    hasher.finish()
}

impl History {
    /// This history once a save has made `new` of `old`, each with the letters
    /// it had. `revision` gives all that the old one had.
    pub fn after_save(
        &self,
        old: (&SourceMap, &Identities),
        new: (&SourceMap, &Identities),
        revision: impl FnOnce() -> Option<Revision>,
    ) -> History {
        let mut history = self.clone();
        let state = State::before(old, new);
        let is_one_thing = state.only_took_out_beside()
            || only_relinked(old.0, new.0)
            || state.may_have_linked_and_typed(old, new);
        let revision = is_one_thing.then(revision);
        history.revision = revision.flatten().map(Arc::new);
        history.states.push(Arc::new(state));
        let ((old, letters), (new, letters_now)) = (old, new);
        let (was, is) = (old.spellings(), new.spellings());
        if was.len() == is.len() {
            let both = was.zip(is).zip(&letters.paragraphs).enumerate();
            // The same word can be typed over itself: it is spelled the same, and
            // the letters are others.
            let changed = both.filter(|(index, ((was, is), letters))| {
                let now = letters_now.paragraphs.get(*index);
                was != is || now.is_some_and(|now| !now.is_same(letters))
            });
            let replaced = changed.filter_map(|(index, ((was, _), identity))| {
                Some(Replaced {
                    index,
                    identity: identity.clone(),
                    xml: was?.into(),
                    newest: letters.newest,
                })
            });
            history.paragraphs.extend(replaced);
        } else {
            history.renumber(old, new);
        }
        history.forget_beyond(MOST_BYTES);
        history
    }

    /// Paragraphs came or went: the others have new numbers.
    fn renumber(&mut self, old: &SourceMap, new: &SourceMap) {
        let (was, is) = (old.spellings(), new.spellings());
        let (old_len, new_len) = (was.len(), is.len());
        let (before, after) = shared_ends(was, is);
        self.paragraphs.retain_mut(|was_at| {
            if was_at.index >= old_len - after {
                was_at.index = was_at.index + new_len - old_len;
                true
            } else {
                was_at.index < before
            }
        });
    }

    fn bytes(&self) -> usize {
        let paragraphs = self.paragraphs.iter().map(|was| was.xml.len());
        let states = self.states.iter().map(|state| state.bytes());
        let revision = self.revision.iter().map(|revision| revision.owned_bytes());
        paragraphs.sum::<usize>() + states.sum::<usize>() + revision.sum::<usize>()
    }

    fn forget_beyond(&mut self, most: usize) {
        // It says nothing without the last state, so it goes before any.
        if self.bytes() > most {
            self.revision = None;
        }
        let mut over = self.bytes().saturating_sub(most);
        let mut goes = |bytes: usize| {
            let goes = over > 0;
            over = over.saturating_sub(bytes);
            goes
        };
        let old = self.states.iter().take_while(|state| goes(state.bytes()));
        let old = old.count();
        self.states.drain(..old);
        let old = self.paragraphs.iter().take_while(|was| goes(was.xml.len()));
        let old = old.count();
        self.paragraphs.drain(..old);
    }

    /// Whether `before_last` can give anything.
    pub fn has_revision(&self) -> bool {
        self.revision.is_some()
    }

    /// The parts that are `now` as they were before the last save, and the
    /// letters there were, if those are kept.
    pub fn before_last(&self, mut now: Parts) -> Option<(Parts, &Revision)> {
        let (state, revision) = (self.states.last()?, self.revision.as_ref()?);
        take_back(&mut now.main, &state.changes)?;
        state.take_back_beside(&mut now)?;
        Some((now, revision))
    }

    /// How paragraph `index` was spelled when it had these very letters.
    pub fn paragraph(&self, index: usize, identity: &Identity) -> Option<&str> {
        let mut latest_first = self.paragraphs.iter().rev();
        latest_first
            .find(|was| was.index == index && was.identity.is_same(identity))
            .map(|was| &*was.xml)
    }

    /// Paragraph `index` as it was the last time that this says where all of `now`
    /// goes (`says_where`).
    pub fn paragraph_for(&self, index: usize, now: &Identity) -> Option<Earlier<'_>> {
        let mut latest_first = self.paragraphs.iter().rev();
        latest_first
            .find(|was| was.index == index && says_where(&was.identity, was.newest, now))
            .map(|was| Earlier {
                xml: &was.xml,
                identity: &was.identity,
                newest: was.newest,
            })
    }

    /// The parts that are `now`, as they were each time they had the text
    /// that `text` stands for, the latest first.
    pub fn parts(&self, text: u64, mut now: Parts) -> impl Iterator<Item = Parts> {
        // Nothing is worked out for text there never was.
        let first = self.states.iter().position(|s| s.text == text);
        let states = &self.states[first.unwrap_or(self.states.len())..];
        let parts = states.iter().rev().map_while(move |state| {
            take_back(&mut now.main, &state.changes)?;
            state.take_back_beside(&mut now)?;
            Some((state.text == text).then(|| now.clone()))
        });
        parts.flatten()
    }
}

fn size(changes: &[Changed]) -> usize {
    changes.iter().map(|change| change.was.len()).sum()
}

/// Make `xml` what it was before `changes`.
fn take_back(xml: &mut String, changes: &[Changed]) -> Option<()> {
    for change in changes.iter().rev() {
        xml.get(change.now.clone())?;
        xml.replace_range(change.now.clone(), &change.was);
    }
    Some(())
}

/// How many items are the same at the start of both, and then at the end.
fn shared_ends<T: PartialEq>(
    was: impl DoubleEndedIterator<Item = T> + ExactSizeIterator + Clone,
    is: impl DoubleEndedIterator<Item = T> + ExactSizeIterator + Clone,
) -> (usize, usize) {
    let same = |(a, b): &(T, T)| a == b;
    let before = was.clone().zip(is.clone()).take_while(same).count();
    let most = was.len().min(is.len()) - before;
    let after = was.rev().zip(is.rev()).take(most).take_while(same).count();
    (before, after)
}

impl State {
    /// Whether the save changed one part beside the main one, in one place,
    /// and left nothing there.
    fn only_took_out_beside(&self) -> bool {
        let [(_, Before::Differs(changes))] = &self.beside[..] else {
            return false;
        };
        self.changes.is_empty() && matches!(&changes[..], [change] if change.now.is_empty())
    }

    /// Whether the save only added to the relationships of the main part and to
    /// no other beside it, and one paragraph has other letters.
    fn may_have_linked_and_typed(
        &self,
        (old, was): (&SourceMap, &Identities),
        (_, is): (&SourceMap, &Identities),
    ) -> bool {
        let [(name, Before::Differs(changes))] = &self.beside[..] else {
            return false;
        };
        let links = old.package().links_of_main();
        let is_added = links.is_some_and(|links| links.name == *name)
            && matches!(&changes[..], [change] if change.was.is_empty());
        let both = was.paragraphs.iter().zip(&is.paragraphs);
        let differ = both.filter(|(was, is)| !was.is_same(is)).take(2).count();
        is_added && was.paragraphs.len() == is.paragraphs.len() && differ == 1
    }

    fn bytes(&self) -> usize {
        let beside = self.beside.iter().map(|(_, before)| match before {
            Before::Differs(changes) => size(changes),
            Before::None => 0,
            Before::Was(was) => was.len(),
        });
        size(&self.changes) + beside.sum::<usize>()
    }

    fn before(
        (old, was_text): (&SourceMap, &Identities),
        (new, is_text): (&SourceMap, &Identities),
    ) -> State {
        let mut changes = Vec::new();
        let mut done = (0, 0);
        let marks = |text: &Identities| -> Vec<u64> {
            text.paragraphs.iter().map(Identity::mark).collect()
        };
        // Edits far apart are kept apart, by the paragraphs that stayed.
        for (i, n) in by_marks(&marks(was_text), &marks(is_text), |_, _| true) {
            if let (Some(was), Some(now)) = (old.element(i), new.element(n)) {
                let ends = (was.end, now.end);
                let (was, now) = (done.0..ends.0, done.1..ends.1);
                add_change(&mut changes, (old.xml(), was), (new.xml(), now));
                done = ends;
            }
        }
        let ends = (done.0..old.xml().len(), done.1..new.xml().len());
        add_change(&mut changes, (old.xml(), ends.0), (new.xml(), ends.1));
        let mut beside = Vec::new();
        for (name, was) in old.beside() {
            let before = match new.beside().get(name) {
                Some(now) => {
                    let mut changes = Vec::new();
                    add_change(&mut changes, (was, 0..was.len()), (now, 0..now.len()));
                    Before::Differs(changes)
                }
                None => Before::Was(was.clone()),
            };
            if !matches!(&before, Before::Differs(changes) if changes.is_empty()) {
                beside.push((name.clone(), before));
            }
        }
        let is_new = |name: &&String| !old.beside().contains_key(*name);
        let added = new.beside().keys().filter(is_new);
        beside.extend(added.map(|name| (name.clone(), Before::None)));
        State {
            text: was_text.state,
            changes,
            beside,
        }
    }

    /// Make the parts beside the main one what they were before the save.
    fn take_back_beside(&self, now: &mut Parts) -> Option<()> {
        for (name, before) in &self.beside {
            match before {
                Before::Differs(changes) => take_back(now.beside.get_mut(name)?, changes)?,
                Before::None => {
                    now.beside.remove(name)?;
                }
                Before::Was(was) => {
                    now.beside.insert(name.clone(), was.clone());
                }
            }
        }
        Some(())
    }
}

/// Note how a stretch of a new part differs from one of the old.
fn add_change(
    changes: &mut Vec<Changed>,
    (old, was_at): (&str, Range<usize>),
    (new, now_at): (&str, Range<usize>),
) {
    let (was, now) = (&old[was_at], &new[now_at.clone()]);
    if was == now {
        return;
    }
    let bytes = |c: char| c.len_utf8();
    let same = |(a, b): &(char, char)| a == b;
    let both = was.chars().zip(now.chars()).take_while(same);
    let start: usize = both.map(|(c, _)| bytes(c)).sum();
    let ends = was[start..].chars().rev().zip(now[start..].chars().rev());
    let end: usize = ends.take_while(same).map(|(c, _)| bytes(c)).sum();
    changes.push(Changed {
        now: now_at.start + start..now_at.end - end,
        was: was[start..was.len() - end].to_string(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docx::patch::patched;
    use crate::docx::source::DocxSource;
    use quill_core::{Position, StoryId};
    use std::collections::BTreeMap;

    /// A paragraph more does not make all up to the next edit count as
    /// changed.
    #[test]
    fn only_what_changed_is_kept_when_paragraphs_come() {
        let text = "Some words that stay as they are\n".repeat(50);
        let mut doc = quill_core::text::from_plain_text(&text);
        let source = DocxSource::new(crate::docx::write(&doc, 0));
        source.identify(&mut doc);
        let look = doc.main.paras[0].chp_at(4);
        doc.insert_text(StoryId::Main, Position::new(45, 4), "!", look);
        doc.split_paragraph(StoryId::Main, Position::new(2, 4));
        let saved = patched(&source, &doc, 0).unwrap().into_owned();
        let edited = source.edited(saved, &doc);
        let [state] = &edited.history().states[..] else {
            panic!("one save");
        };
        let kept: usize = state.changes.iter().map(|change| change.was.len()).sum();
        assert!(kept < 100, "{kept} bytes");
        let now = edited.map().unwrap().parts();
        let before: Vec<Parts> = edited.history().parts(state.text, now).collect();
        assert_eq!(before, [source.map().unwrap().parts()]);
    }

    #[test]
    fn the_oldest_goes_when_there_is_too_much() {
        let state = |text, was: &str| {
            Arc::new(State {
                text,
                changes: vec![Changed {
                    now: 0..1,
                    was: was.into(),
                }],
                beside: Vec::new(),
            })
        };
        let mut history = History {
            paragraphs: Vec::new(),
            revision: None,
            states: vec![state(1, "aaaa"), state(2, "bbbb"), state(3, "cccc")],
        };
        history.forget_beyond(8);
        assert_eq!(history.bytes(), 8);
        let now = Parts {
            main: "x-".into(),
            beside: BTreeMap::new(),
        };
        let parts = |text| -> Vec<String> {
            let parts = history.parts(text, now.clone());
            parts.map(|parts| parts.main).collect()
        };
        assert!(parts(1).is_empty());
        assert_eq!(parts(3), ["cccc-"]);
        assert_eq!(parts(2), ["bbbbccc-"]);
        history.forget_beyond(0);
        assert_eq!(history.bytes(), 0);
    }

    /// The file `bytes` with a paragraph before the rest that is a link.
    fn with_link(bytes: &[u8]) -> Vec<u8> {
        with_link_called(bytes, "old", "", "")
    }

    /// The same with this `id` for its relationship, and with these `rows` more
    /// and `styles`.
    fn with_link_called(bytes: &[u8], id: &str, rows: &str, styles: &str) -> Vec<u8> {
        const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let link = format!(
            r#"<w:body><w:p xmlns:r="{R}"><w:hyperlink r:id="{id}"><w:r><w:t>Some</w:t></w:r></w:hyperlink></w:p>"#
        );
        let row = format!(
            r#"<Relationship Id="old" Type="{R}/hyperlink" Target="https://example.org/old" TargetMode="External"/>{rows}</Relationships>"#
        );
        let zip = crate::zip::Archive::open(bytes).unwrap();
        let mut out = crate::zip::Writer::new(0);
        for name in zip.names() {
            let mut data = zip.read(name).unwrap().unwrap();
            if let "word/document.xml" | "word/_rels/document.xml.rels" = name {
                let xml = String::from_utf8(data).unwrap();
                let xml = xml.replace("<w:body>", &link);
                data = xml.replace("</Relationships>", &row).into_bytes();
            } else if name == "word/styles.xml" {
                data.extend_from_slice(styles.as_bytes());
            }
            out.add(name, &data);
        }
        out.finish()
    }

    /// One link has to name one relationship that is new, and all else in the
    /// two files has to be the same.
    #[test]
    fn only_one_link_that_went_elsewhere_is_taken_for_that() {
        const KIND: &str =
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";
        let plain = crate::docx::write(&quill_core::text::from_plain_text("More"), 0);
        let row = |id: &str| {
            format!(
                r#"<Relationship Id="{id}" Type="{KIND}" Target="https://example.org/new" TargetMode="External"/>"#
            )
        };
        let is_that = |rows: [&str; 2], id: &str, styles: &str| {
            let was = DocxSource::new(with_link_called(&plain, "old", rows[0], ""));
            let is = DocxSource::new(with_link_called(&plain, id, rows[1], styles));
            only_relinked(was.map().unwrap(), is.map().unwrap())
        };
        let (new, other) = (row("new"), row("other"));
        assert!(is_that(["", &new], "new", ""));
        // Another relationship as well, or in place of one.
        assert!(!is_that(["", &(new.clone() + &other)], "new", ""));
        assert!(!is_that([&other, &new], "new", ""));
        // The link names one that was there, and another came.
        assert!(!is_that([&other, &(other.clone() + &new)], "other", ""));
        // The link is as it was.
        assert!(!is_that(["", &new], "old", ""));
        // Another part changed.
        assert!(!is_that(["", &new], "new", "<!-- more -->"));
    }

    /// A save that only gave a link another address keeps the letters there
    /// were, until the next save, and so does one with typing in one other
    /// paragraph. One that did more does not.
    #[test]
    fn the_letters_before_a_link_went_elsewhere_are_kept() {
        use quill_core::link::{Link, intern};
        let to = |doc: &mut quill_core::Document, url: &str| {
            let link = intern(Link::new(url));
            let ends = [0, 4].map(|at| Position::new(0, at));
            doc.format_chars(StoryId::Main, ends[0], ends[1], |look| look.link = link);
        };
        let typed = |doc: &mut quill_core::Document| {
            let look = doc.main.paras[1].chp_at(4);
            doc.insert_text(StoryId::Main, Position::new(1, 4), "!", look);
        };
        let bytes = with_link(&crate::docx::write(
            &quill_core::text::from_plain_text("More"),
            0,
        ));
        let mut doc = crate::docx::read(&bytes).unwrap();
        doc.keep_in_bounds();
        let source = DocxSource::new(bytes);
        source.identify(&mut doc);
        to(&mut doc, "https://example.org/new");
        let saved = patched(&source, &doc, 0).unwrap().into_owned();
        let edited = source.edited(saved, &doc);
        assert!(edited.history().has_revision());
        typed(&mut doc);
        let saved = patched(&edited, &doc, 0).unwrap().into_owned();
        let edited = edited.edited(saved.clone(), &doc);
        assert!(!edited.history().has_revision());
        // Both at once, as if one save had done that.
        let both = source.edited(saved, &doc);
        assert!(both.history().has_revision());
        let look = doc.main.paras[0].chp_of_char(1);
        doc.insert_text(StoryId::Main, Position::new(0, 1), "!", look);
        let saved = patched(&both, &doc, 0).unwrap().into_owned();
        assert!(!source.edited(saved, &doc).history().has_revision());
    }

    /// The letters there were before the last save are only kept when it took
    /// something out beside the main text, and go before any state does.
    #[test]
    fn the_letters_before_a_save_are_the_first_to_go() {
        let doc = quill_core::text::from_plain_text("Some words");
        let source = DocxSource::new(crate::docx::write(&doc, 0));
        let mut doc = doc;
        source.identify(&mut doc);
        let look = doc.main.paras[0].chp_at(4);
        doc.insert_text(StoryId::Main, Position::new(0, 4), "!", look);
        let saved = patched(&source, &doc, 0).unwrap().into_owned();
        let mut history = source.edited(saved, &doc).history().clone();
        assert!(history.revision.is_none());
        let now = source.map().unwrap().parts();
        assert!(history.before_last(now.clone()).is_none());

        history.states = vec![Arc::new(State {
            text: 1,
            changes: Vec::new(),
            beside: Vec::new(),
        })];
        history.paragraphs.clear();
        history.revision = source.revision().map(Arc::new);
        let bytes = history.bytes();
        assert!(bytes > 0);
        history.forget_beyond(bytes);
        assert!(history.before_last(now.clone()).is_some());
        history.forget_beyond(bytes - 1);
        assert!(history.before_last(now).is_none());
        assert_eq!(history.states.len(), 1);
    }

    /// A save of a link with another address and typing apart from it is known by
    /// doing it again: a file with anything more in it is not what that gives.
    #[test]
    fn a_link_and_typing_have_to_give_the_very_file() {
        use crate::docx::restored::Restored;
        use crate::docx::together::only_relinked_and_typed;
        use quill_core::link::{Link, intern};
        let plain = crate::docx::write(&quill_core::text::from_plain_text("More"), 0);
        let bytes = with_link(&plain);
        let mut doc = crate::docx::read(&bytes).unwrap();
        doc.keep_in_bounds();
        let source = DocxSource::new(bytes);
        source.identify(&mut doc);
        let look = doc.main.paras[1].chp_at(4);
        doc.insert_text(StoryId::Main, Position::new(1, 4), "!", look);
        let typed = doc.clone();
        let link = intern(Link::new("https://example.org/new"));
        let (a, b) = (Position::new(0, 0), Position::new(0, 4));
        doc.format_chars(StoryId::Main, a, b, |look| look.link = link);
        let saved = patched(&source, &doc, 0).unwrap().into_owned();

        let is_that = |part: &str, from: &str, to: &str| {
            let zip = crate::zip::Archive::open(&saved).unwrap();
            let mut out = crate::zip::Writer::new(0);
            for name in zip.names() {
                let mut data = zip.read(name).unwrap().unwrap();
                if name == part {
                    let text = String::from_utf8(data).unwrap();
                    assert_eq!(text.matches(from).count(), 1, "{part}");
                    data = text.replace(from, to).into_bytes();
                }
                out.add(name, &data);
            }
            let edited = source.edited(out.finish(), &doc);
            let is_known = only_relinked_and_typed(&source, &edited, 0);
            assert_eq!(Restored::of(&edited, &typed, 0).is_some(), is_known);
            is_known
        };
        let (main, links) = ("word/document.xml", "word/_rels/document.xml.rels");
        let end = "</Relationships>";
        assert!(is_that("", "", ""));
        let row = r#"<Relationship Id="more" Type="x" Target="https://example.org/more" TargetMode="External"/></Relationships>"#;
        assert!(!is_that(links, end, row));
        assert!(!is_that(main, "<w:body>", "<w:body><!-- more -->"));
        assert!(!is_that(
            "word/styles.xml",
            "</w:styles>",
            "<!-- more --></w:styles>"
        ));

        // It is kept no longer than the limit allows.
        let edited = source.edited(saved.clone(), &doc);
        let mut history = edited.history().clone();
        assert!(history.has_revision());
        history.forget_beyond(history.bytes() - 1);
        assert!(!history.has_revision());
        // Typing alone is not such a save.
        let saved = patched(&source, &typed, 0).unwrap().into_owned();
        assert!(!source.edited(saved, &typed).history().has_revision());
    }

    #[test]
    fn review_restored_rejects_a_changed_side_part() {
        use crate::docx::restored::Restored;
        use quill_core::link::{Link, intern};
        let bytes = with_link(&crate::docx::write(
            &quill_core::text::from_plain_text("More"),
            0,
        ));
        let mut doc = crate::docx::read(&bytes).unwrap();
        doc.keep_in_bounds();
        let source = DocxSource::new(bytes);
        source.identify(&mut doc);
        let link = intern(Link::new("https://example.org/new"));
        let a = Position::new(0, 0);
        let b = Position::new(0, 4);
        doc.begin("Address", quill_core::Selection::caret(a));
        doc.format_chars(StoryId::Main, a, b, |look| look.link = link);
        doc.commit(quill_core::Selection::caret(b));
        let edited = source.edited(patched(&source, &doc, 0).unwrap().into_owned(), &doc);
        doc.mark_saved();
        doc.undo().unwrap();
        let look = doc.main.paras[1].chp_at(4);
        doc.insert_text(StoryId::Main, Position::new(1, 4), "!", look);
        let valid = patched(&source, &doc, 0).unwrap().into_owned();
        let restored = || Restored::of(&edited, &doc, 0).unwrap();
        assert!(restored().accounts_for(&valid));
        let zip = crate::zip::Archive::open(&valid).unwrap();
        let mut out = crate::zip::Writer::new(0);
        let mut changed = false;
        for name in zip.names() {
            let mut part = zip.read(name).unwrap().unwrap();
            if name == "word/styles.xml" {
                part.extend_from_slice(b"<!-- unrelated -->");
                changed = true;
            }
            out.add(name, &part);
        }
        assert!(changed);
        let altered = out.finish();
        assert_eq!(crate::docx::read(&altered).unwrap().main, doc.main);
        assert!(!restored().accounts_for(&altered));
    }

    /// Where a letter goes that Undo brought back is taken from a paragraph that was
    /// kept, if that is there and has the bookmarks that the file has now. If not, the
    /// save is refused, and nothing is made up.
    #[test]
    fn a_kept_paragraph_has_to_have_the_bookmarks_of_the_file() {
        use crate::docx::patch::Uncovered;
        const TWO: &str = r#"<w:p><w:bookmarkStart w:id="8" w:name="a"/><w:r><w:t>AA</w:t></w:r><w:bookmarkEnd w:id="8"/><w:bookmarkStart w:id="9" w:name="b"/><w:r><w:t>AA</w:t></w:r><w:bookmarkEnd w:id="9"/></w:p>"#;
        let plain = crate::docx::write(&quill_core::text::from_plain_text("AAAA"), 0);
        let zip = crate::zip::Archive::open(&plain).unwrap();
        let mut out = crate::zip::Writer::new(0);
        for name in zip.names() {
            let mut data = zip.read(name).unwrap().unwrap();
            if name == "word/document.xml" {
                let xml = String::from_utf8(data).unwrap();
                let (start, end) = (xml.find("<w:p>").unwrap(), xml.find("</w:p>").unwrap());
                data = [&xml[..start], TWO, &xml[end + 6..]].concat().into_bytes();
            }
            out.add(name, &data);
        }
        let bytes = out.finish();
        let mut doc = crate::docx::read(&bytes).unwrap();
        doc.keep_in_bounds();
        let source = DocxSource::new(bytes);
        source.identify(&mut doc);
        let delete = |doc: &mut quill_core::Document, at: usize| {
            doc.delete(
                StoryId::Main,
                Position::new(0, at),
                Position::new(0, at + 1),
            );
            doc.commit(quill_core::Selection::default());
        };
        delete(&mut doc, 1);
        let saved = patched(&source, &doc, 0).unwrap().into_owned();
        let edited = source.edited(saved, &doc);
        doc.undo().unwrap();
        delete(&mut doc, 2);
        let with = |change: &dyn Fn(&mut History)| {
            let mut history = edited.history().clone();
            change(&mut history);
            let turned = source.edited(edited.bytes().to_vec(), &before_undo(&doc));
            patched(&turned.with_history(history), &doc, 0).map(|bytes| bytes.into_owned())
        };
        // The document that the last save was of has the letters of the file.
        fn before_undo(doc: &quill_core::Document) -> quill_core::Document {
            let mut was = doc.clone();
            was.undo().unwrap();
            delete_again(&mut was);
            was
        }
        fn delete_again(doc: &mut quill_core::Document) {
            doc.delete(StoryId::Main, Position::new(0, 1), Position::new(0, 2));
            doc.commit(quill_core::Selection::default());
        }
        let right = with(&|_| ()).unwrap();
        let main = crate::zip::Archive::open(&right).unwrap();
        let main = main.read("word/document.xml").unwrap().unwrap();
        let main = String::from_utf8(main).unwrap();
        let (first, second) = main.split_once(r#"<w:bookmarkEnd w:id="8"/>"#).unwrap();
        assert_eq!(
            (first.matches('A').count(), second.matches('A').count()),
            (2, 1)
        );
        let respelled = |from: &'static str, to: &'static str| {
            with(&move |history: &mut History| {
                for was in &mut history.paragraphs {
                    assert_eq!(was.xml.matches(from).count(), 1, "{from}");
                    was.xml = was.xml.replace(from, to).into();
                }
            })
        };
        let (start, end) = (
            r#"<w:bookmarkStart w:id="9" w:name="b"/>"#,
            r#"<w:bookmarkEnd w:id="9"/>"#,
        );
        let refused = Err(Uncovered::Unclear(0));
        assert_eq!(with(&|history| history.forget_beyond(0)), refused);
        // One is not there, is there twice, has another name, and one is over another.
        assert_eq!(respelled(start, ""), refused);
        assert_eq!(
            respelled(end, r#"<w:bookmarkEnd w:id="9"/><w:bookmarkEnd w:id="9"/>"#),
            refused
        );
        assert_eq!(
            respelled(start, r#"<w:bookmarkStart w:id="9" w:name="c"/>"#),
            refused
        );
        assert_eq!(respelled(end, r#"<w:bookmarkEnd w:id="7"/>"#), refused);
        let crossed = r#"<w:bookmarkEnd w:id="8"/><w:bookmarkStart w:id="9" w:name="b"/>"#;
        let other = r#"<w:bookmarkStart w:id="9" w:name="b"/><w:bookmarkEnd w:id="8"/>"#;
        assert_eq!(respelled(crossed, other), refused);
        // It does not have the letters that it is said to have.
        let one = r#"<w:r><w:t>AA</w:t></w:r><w:bookmarkEnd w:id="8"/>"#;
        assert_eq!(
            respelled(one, r#"<w:r><w:t>A</w:t></w:r><w:bookmarkEnd w:id="8"/>"#),
            refused
        );
        // Another letter there is taken for one that went: the text is always that of
        // the document, and so is where it goes.
        let other = respelled(one, r#"<w:r><w:t>AB</w:t></w:r><w:bookmarkEnd w:id="8"/>"#);
        assert_eq!(other, with(&|_| ()));
    }
}
