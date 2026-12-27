//! Finding text from the selection: what to look for, which way, and what
//! happens at the end of the document. The Find window and Find Again both
//! call these.

use super::DocView;
use quill_core::find::{self, Direction, Pattern, Replacement};

/// Search popup choices. Selection is offered only with text selected.
pub const DOWN: usize = 0;
pub const UP: usize = 1;
pub const ALL: usize = 2;
pub const SELECTION: usize = 3;

/// Everything Find and Replace remember.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Search {
    pub find: String,
    pub replace: String,
    pub match_case: bool,
    pub whole_word: bool,
    pub dir: usize,
}

impl Search {
    pub fn pattern(&self) -> Pattern {
        Pattern::new(
            &self.find,
            self.match_case,
            self.whole_word && !find::has_specials(&self.find),
        )
    }

    /// The pattern as `view` shows the text: while deleted text is hidden,
    /// Find looks past it, as the reader does.
    pub fn pattern_in(&self, view: &DocView) -> Pattern {
        let mut pat = self.pattern();
        pat.skip_deleted = !view.show_changes;
        pat
    }

    pub fn replacement(&self) -> Replacement {
        Replacement::new(&self.replace)
    }
}

/// How a search went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Match,
    NotFound,
    /// Reached the end (or start) of the document partway through: ask
    /// whether to go on from the other end.
    ReachedEnd,
}

/// Find the next match from the selection and select it.
pub fn find_next(view: &mut DocView, s: &Search) -> Hit {
    let pat = s.pattern_in(view);
    if pat.is_empty() {
        return Hit::NotFound;
    }
    let story = &view.doc.main;
    let up = s.dir == UP;
    let (from, dir) = if up {
        (view.sel.start(), Direction::Up)
    } else {
        (view.sel.end(), Direction::Down)
    };
    if let Some((a, b)) = find::find(story, &pat, from, dir) {
        view.select_found(a, b);
        return Hit::Match;
    }
    match s.dir {
        ALL => {
            // All goes round to the top without asking.
            match find::find(story, &pat, story.start(), Direction::Down) {
                Some((a, b)) if a < from || view.sel.is_empty() => {
                    view.select_found(a, b);
                    Hit::Match
                }
                _ => Hit::NotFound,
            }
        }
        UP if from == story.end() => Hit::NotFound,
        DOWN if from == story.start() => Hit::NotFound,
        UP | DOWN => Hit::ReachedEnd,
        _ => Hit::NotFound,
    }
}

/// Go on from the other end of the document after `ReachedEnd`.
pub fn find_wrapped(view: &mut DocView, s: &Search) -> bool {
    let pat = s.pattern_in(view);
    let story = &view.doc.main;
    let found = if s.dir == UP {
        find::find(story, &pat, story.end(), Direction::Up)
    } else {
        find::find(story, &pat, story.start(), Direction::Down)
    };
    match found {
        Some((a, b)) => {
            view.select_found(a, b);
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_core::{Document, Position, Selection};

    fn view(text: &str) -> DocView {
        let mut v = DocView::new(Document::new(), "t".into());
        v.insert_text(text);
        v.set_selection(Selection::caret(Position::new(0, 0)));
        v
    }

    fn search(find: &str, dir: usize) -> Search {
        Search {
            find: find.into(),
            dir,
            ..Default::default()
        }
    }

    #[test]
    fn finds_down_then_asks_to_wrap() {
        let mut v = view("one two one two");
        let s = search("two", DOWN);
        assert_eq!(find_next(&mut v, &s), Hit::Match);
        assert_eq!(v.sel.range(), (Position::new(0, 4), Position::new(0, 7)));
        assert_eq!(find_next(&mut v, &s), Hit::Match);
        assert_eq!(v.sel.start(), Position::new(0, 12));
        assert_eq!(find_next(&mut v, &s), Hit::ReachedEnd);
        assert!(find_wrapped(&mut v, &s));
        assert_eq!(v.sel.start(), Position::new(0, 4));
        // From the middle, Word asks before going round, even for text
        // that is nowhere.
        let none = search("zzz", DOWN);
        assert_eq!(find_next(&mut v, &none), Hit::ReachedEnd);
        assert!(!find_wrapped(&mut v, &none));
        v.set_selection(Selection::caret(Position::new(0, 0)));
        assert_eq!(find_next(&mut v, &none), Hit::NotFound);
    }

    #[test]
    fn all_wraps_without_asking() {
        let mut v = view("one two one");
        v.set_selection(Selection::caret(Position::new(0, 9)));
        assert_eq!(find_next(&mut v, &search("one", ALL)), Hit::Match);
        assert_eq!(v.sel.start(), Position::new(0, 0));
    }
}
