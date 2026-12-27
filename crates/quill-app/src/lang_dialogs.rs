//! Tools > Spelling, Hyphenation and Thesaurus: three windows, laid out
//! from the original. Each works on the document while
//! it stays open.

use crate::build_info::app_text;
use quill_base::commands::Cmd;
use quill_core::Position;
#[cfg(not(target_os = "macos"))]
use quill_core::thesaurus::Meaning;
use quill_view::docview::{DocView, HyphenSpot};
use quill_widgets::dialog::Dialog;

/// What the window asks of the app after a button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    /// Close the window, with a message to show if any.
    Close(Option<&'static str>),
    /// Open Preferences at its Spelling panel.
    Options,
}

const DONE: &str = "The entire document has been checked.";
const NO_DICTIONARY: &str = "No spelling service is installed for the current system language.";
const SPELLING_RESTART: &str = "The document changed. Run Spelling again to check the edited text.";

// ----- Spelling -----

#[derive(Clone, Debug)]
pub struct SpellState {
    /// The unknown word, where it is and as written.
    at: (Position, Position),
    scan: quill_core::spell::WordScan,
    shown: bool,
    word: String,
    suggestions: Vec<String>,
    revision: u64,
    /// Where checking began, and whether it has gone round from the top.
    start: Position,
    wrapped: bool,
}

/// Tools > Spelling: the window on the first unknown word from the
/// insertion point, or a message when there is none.
pub fn spelling(view: &mut DocView) -> Result<(Dialog, SpellState), &'static str> {
    if let Err(error) = quill_view::language::prepare_dictionary() {
        crate::app::alert(
            app_text!("", " could not load its custom dictionary."),
            &error,
        );
    }
    if !quill_view::spellcheck::available() {
        return Err(NO_DICTIONARY);
    }
    let mut d = spelling_window();
    let start = view.sel.range().0;
    let mut st = SpellState {
        at: (start, start),
        word: String::new(),
        suggestions: Vec::new(),
        revision: view.doc.main_story_revision(),
        scan: Default::default(),
        shown: view.hidden_text_shown(),
        start,
        wrapped: false,
    };
    if !next_word(&mut st, &mut d, view, start) {
        return Err(DONE);
    }
    Ok((d, st))
}

fn spelling_window() -> Dialog {
    let mut d = Dialog::new(Cmd::Spelling.title(), 458.0, 150.0);
    d.modeless = true;
    d.close_box = true;
    d.text("Not in Dictionary:", 14.0, 8.0);
    d.text_as("word", "", 133.0, 8.0);
    d.text("Change To:", 14.0, 35.0);
    d.field("to", "", 109.0, 32.0, 158.0);
    d.text("Suggestions:", 14.0, 56.0);
    d.popup("list", &["No suggestions yet"], 0, 109.0, 52.0, 158.0);
    d.button("ignore", "Ignore", 280.0, 32.0, 75.0, true);
    d.button("ignoreall", "Ignore All", 366.0, 32.0, 78.0, false);
    d.button("change", "Change", 280.0, 58.0, 75.0, false);
    d.button("changeall", "Change All", 366.0, 58.0, 78.0, false);
    d.button("add", "Add", 280.0, 84.0, 75.0, false);
    d.button("cancel", "Close", 366.0, 84.0, 78.0, false);
    d.button("suggest", "Suggest", 280.0, 110.0, 75.0, false);
    d.button("options", "Options…", 366.0, 110.0, 78.0, false);
    d.text("Add Words To:", 14.0, 125.0);
    d.popup(
        "dict",
        &["Custom Dictionary", "System Dictionary"],
        usize::from(quill_base::settings::with(|s| s.words_to_system)),
        109.0,
        122.0,
        159.0,
    );
    d
}

/// Go on to the next unknown word from `from`, going round from the top
/// once. False when the whole document has been checked.
fn next_word(st: &mut SpellState, d: &mut Dialog, view: &mut DocView, from: Position) -> bool {
    let top = Position::new(0, 0);
    if st.revision != view.doc.main_story_revision() || from != st.at.1 {
        st.scan = Default::default();
    }
    let mut found = view.next_misspelling(from, &mut st.scan);
    if st.wrapped {
        // Round from the top: stop where checking began.
        found = found.filter(|(s, _, _)| *s < st.start);
    } else if found.is_none() && st.start != top {
        st.wrapped = true;
        found = view
            .next_misspelling(top, &mut st.scan)
            .filter(|(s, _, _)| *s < st.start);
    }
    let Some((s, e, word)) = found else {
        return false;
    };
    st.at = (s, e);
    st.word = word;
    st.revision = view.doc.main_story_revision();
    view.set_selection(quill_core::Selection::new(s, e));
    view.scroll_to_caret();
    d.set_label("word", &st.word);
    st.suggestions.clear();
    d.set_options("list", vec!["No suggestions yet".to_string()], 0);
    d.enable("suggest", true);
    if quill_base::settings::with(|s| s.always_suggest) {
        suggest(st, d);
    } else {
        d.set_field("to", &st.word);
    }
    true
}

fn suggest(st: &mut SpellState, d: &mut Dialog) {
    st.suggestions = quill_view::spellcheck::suggest(&st.word, 12);
    let choices = if st.suggestions.is_empty() {
        vec!["No suggestions".to_string()]
    } else {
        st.suggestions.clone()
    };
    d.set_options("list", choices, 0);
    d.set_field("to", st.suggestions.first().map_or(&st.word, |s| s));
    d.enable("suggest", false);
}

/// A button in the Spelling window.
pub fn spelling_button(
    st: &mut SpellState,
    d: &mut Dialog,
    view: &mut DocView,
    id: &str,
) -> Action {
    if st.revision != view.doc.main_story_revision() || st.shown != view.hidden_text_shown() {
        return Action::Close(Some(SPELLING_RESTART));
    }
    let (s, e) = st.at;
    let to = d.field_text("to");
    let after = match id {
        "ignore" => e,
        "ignoreall" => {
            quill_view::language::ignore_all(&st.word);
            e
        }
        "add" => {
            let system = d.selected("dict") == 1;
            let result = if quill_base::system_reach::held_back() {
                Ok(())
            } else if system {
                quill_view::spellcheck::learn(&st.word)
            } else {
                quill_view::language::add_word(&st.word)
            };
            if let Err(error) = result {
                crate::app::alert(
                    if system {
                        app_text!("", " could not add that word to the system dictionary.")
                    } else {
                        app_text!("", " could not add that word to its dictionary.")
                    },
                    &error,
                );
                return Action::None;
            }
            quill_view::language::spelling_changed();
            e
        }
        "change" => {
            if to != st.word && !to.is_empty() {
                let before = view.doc.main.paras[s.para].len();
                view.replace_word(s, e, &to);
                // The stopping point follows the original text, including
                // any hidden runs and tracked deletions left behind.
                if st.start.para == s.para && st.start > s {
                    st.start.offset = if st.start <= e {
                        view.sel.focus.offset
                    } else {
                        view.doc.main.paras[s.para].len() - (before - st.start.offset)
                    };
                }
            }
            view.sel.focus
        }
        "changeall" => {
            if to != st.word && !to.is_empty() && view.change_all(&st.word, &to, &mut st.start) == 0
            {
                return Action::Close(Some("Could not change all words."));
            }
            view.sel.range().1
        }
        "suggest" => {
            suggest(st, d);
            return Action::None;
        }
        "options" => return Action::Options,
        _ => return Action::None,
    };
    if next_word(st, d, view, after) {
        Action::None
    } else {
        Action::Close(Some(DONE))
    }
}

pub fn spelling_changed(st: &SpellState, d: &mut Dialog, id: &str) {
    if id == "dict" {
        quill_base::settings::update(|s| s.words_to_system = d.selected("dict") == 1);
    }

    if id == "list"
        && let Some(suggestion) = st.suggestions.get(d.selected("list"))
    {
        d.set_field("to", suggestion);
    }
}

// ----- Hyphenation -----

#[derive(Clone, Debug)]
pub struct HyphState {
    spot: Option<HyphenSpot>,
    /// Search again once the layout has caught up, from here.
    pending: Option<Position>,
    end: Option<Position>,
}

/// Tools > Hyphenation: the window on the first line that could take part
/// of the next one's first word.
pub fn hyphenation(view: &mut DocView) -> Result<(Dialog, HyphState), &'static str> {
    if !quill_view::language::can_hyphenate() {
        return Err(if cfg!(target_os = "macos") {
            "Hyphenation is not available for the system's language."
        } else {
            app_text!(
                "The hyphenation patterns could not be found. ",
                " looks for them in the data folder beside the program."
            )
        });
    }
    let mut d = Dialog::new(Cmd::Hyphenation.title(), 460.0, 84.0);
    d.modeless = true;
    d.close_box = true;
    d.text("Hyphenate:", 14.0, 9.0);
    d.field("word", "", 104.0, 5.0, 344.0);
    d.check("caps", "Hyphenate Capitalized Words", 16.0, 30.0, false);
    d.button("nochange", "No Change", 13.0, 53.0, 131.0, true);
    d.button("change", "Change", 150.0, 53.0, 81.0, false);
    let all = if view.sel.is_empty() {
        "Hyphenate All"
    } else {
        "Hyphenate Selection"
    };
    d.button("all", all, 241.0, 53.0, 142.0, false);
    d.button("cancel", "Cancel", 392.0, 53.0, 53.0, false);
    let (s, e) = view.sel.range();
    let mut st = HyphState {
        spot: None,
        pending: None,
        end: (!view.sel.is_empty()).then_some(e),
    };
    let from = if view.sel.is_empty() {
        Position::new(0, 0)
    } else {
        s
    };
    show_spot(&mut st, &mut d, view, from);
    Ok((d, st))
}

/// Show the next place from `from`, with its proposed hyphen.
fn show_spot(st: &mut HyphState, d: &mut Dialog, view: &mut DocView, from: Position) {
    st.spot = view.next_hyphenation(from, st.end, d.is_on("caps"));
    match &st.spot {
        Some(spot) => {
            let shown: String = spot
                .word
                .chars()
                .enumerate()
                .flat_map(|(k, c)| (k == spot.proposed).then_some('-').into_iter().chain([c]))
                .collect();
            d.set_field("word", &shown);
            view.set_selection(quill_core::Selection::new(spot.start, spot.end));
            view.scroll_to_caret();
        }
        None => d.set_field("word", ""),
    }
    d.enable("change", st.spot.is_some());
    d.enable("nochange", st.spot.is_some());
}

/// Called each frame: search again once a change has been laid out.
pub fn hyphenation_refresh(st: &mut HyphState, d: &mut Dialog, view: &mut DocView) {
    if let Some(from) = st.pending.take() {
        show_spot(st, d, view, from);
    }
}

pub fn hyphenation_button(
    st: &mut HyphState,
    d: &mut Dialog,
    view: &mut DocView,
    id: &str,
) -> Action {
    match id {
        "nochange" => {
            if let Some(spot) = st.spot.clone() {
                show_spot(st, d, view, Position::new(spot.end.para, spot.end.offset));
            }
        }
        "change" => {
            if let Some(spot) = st.spot.clone() {
                // The hyphen goes where the field shows it.
                let field = d.field_text("word");
                let at = field
                    .chars()
                    .position(|c| c == '-')
                    .filter(|&k| k > 0 && k < spot.word.chars().count())
                    .unwrap_or(spot.proposed);
                view.insert_hyphen(&spot, at);
                st.pending = Some(Position::new(spot.end.para, spot.end.offset + 2));
                st.spot = None;
            }
        }
        "all" => {
            let from = st.spot.as_ref().map_or(Position::new(0, 0), |s| s.start);
            view.hyphenate_all(from, st.end, d.is_on("caps"));
            return Action::Close(None);
        }
        _ => {}
    }
    Action::None
}

pub fn hyphenation_changed(st: &mut HyphState, d: &mut Dialog, view: &mut DocView, id: &str) {
    if id == "caps" {
        let from = st.spot.as_ref().map_or(Position::new(0, 0), |s| s.start);
        show_spot(st, d, view, from);
    }
}

#[cfg(target_os = "macos")]
#[derive(Clone, Debug)]
pub struct GrammarState {
    generation: u64,
    issues: Vec<(quill_core::Selection, String)>,
    current: usize,
    wrap_at: Option<Position>,
    wrapped: bool,
}

#[cfg(target_os = "macos")]
pub fn grammar(view: &mut DocView) -> Result<(Dialog, GrammarState), &'static str> {
    let (start, mut end) = view.sel.range();
    let wrap_at = if view.sel.is_empty() {
        end = view.doc.main.end();
        (start > Position::new(0, 0)).then_some(start)
    } else {
        None
    };
    let issues = view.grammar_issues(start, end);
    if issues.is_empty() && wrap_at.is_none() {
        return Err("macOS found no grammar issues in the text checked.");
    }
    let mut d = Dialog::new(Cmd::Grammar.title(), 470.0, 177.0);
    d.modeless = true;
    d.close_box = true;
    d.text_as("progress", "", 14.0, 12.0);
    d.note("status", "", 14.0, 34.0, 442.0);
    for (line, y) in GRAMMAR_LINES.iter().zip([57.0, 72.0, 87.0, 102.0, 117.0]) {
        d.note(line, "", 14.0, y, 442.0);
    }
    d.button("previous", "Find Previous", 14.0, 145.0, 106.0, false);
    d.button("next", "Find Next", 126.0, 145.0, 94.0, true);
    d.button("wrap", "Wrap to Beginning", 226.0, 145.0, 140.0, false);
    d.button("close", "Close", 376.0, 145.0, 80.0, false);
    let state = GrammarState {
        generation: view.text_generation,
        issues,
        current: 0,
        wrap_at,
        wrapped: false,
    };
    state.reveal(&mut d, view);
    Ok((d, state))
}

#[cfg(target_os = "macos")]
const GRAMMAR_LINES: [&str; 5] = ["line1", "line2", "line3", "line4", "line5"];

#[cfg(target_os = "macos")]
impl GrammarState {
    fn reveal(&self, d: &mut Dialog, view: &mut DocView) {
        let has_next = self.current + 1 < self.issues.len();
        d.enable("previous", self.current > 0);
        d.enable("next", has_next);
        d.enable("wrap", !has_next && self.wrap_at.is_some());
        let status = if has_next {
            ""
        } else if self.wrap_at.is_some() {
            "End of document. Wrap to check the text before the original cursor."
        } else if self.wrapped {
            "Reached the original cursor position."
        } else {
            ""
        };
        d.set_label("status", status);
        let Some((range, explanation)) = self.issues.get(self.current) else {
            d.set_label("progress", "No grammar issues found.");
            return;
        };
        d.set_label(
            "progress",
            &format!("Sentence {} of {}", self.current + 1, self.issues.len()),
        );
        let explanation = if explanation.is_empty() {
            "macOS flagged this sentence for review."
        } else {
            explanation
        };
        let lines = quill_widgets::dialog::wrap(explanation, 75);
        for (index, id) in GRAMMAR_LINES.iter().enumerate() {
            d.set_label(id, lines.get(index).map_or("", String::as_str));
        }
        view.set_selection(quill_core::Selection::caret(range.range().0));
        view.scroll_to_caret();
    }

    pub fn step(&mut self, d: &mut Dialog, view: &mut DocView, direction: isize) {
        if self.generation == view.text_generation
            && let Some(index) = self.current.checked_add_signed(direction)
            && index < self.issues.len()
        {
            self.current = index;
            self.reveal(d, view);
        }
    }

    pub fn wrap(&mut self, d: &mut Dialog, view: &mut DocView) {
        if self.generation != view.text_generation || self.current + 1 < self.issues.len() {
            return;
        }
        let Some(end) = self.wrap_at.take() else {
            return;
        };
        self.wrapped = true;
        let next = self.issues.len();
        self.issues
            .extend(view.grammar_issues(Position::new(0, 0), end));
        if next < self.issues.len() {
            self.current = next;
        }
        self.reveal(d, view);
    }

    pub fn mark(&self, d: &mut Dialog, generation: u64) -> Option<(u64, quill_core::Selection)> {
        if self.generation == generation {
            return self
                .issues
                .get(self.current)
                .map(|(range, _)| (generation, *range));
        }
        d.set_label("progress", "Run Check Grammar again.");
        d.set_label("status", "");
        for id in GRAMMAR_LINES {
            d.set_label(id, "");
        }
        d.enable("previous", false);
        d.enable("next", false);
        d.enable("wrap", false);
        None
    }
}

// ----- Thesaurus -----

#[cfg(not(target_os = "macos"))]
#[derive(Clone, Debug)]
pub struct ThesState {
    /// The word to replace and where it is.
    original: String,
    range: Option<(Position, Position)>,
    meanings: Vec<Meaning>,
    /// Words near an unknown one, shown instead of meanings.
    nearby: Vec<String>,
    left: usize,
    right: usize,
    history: Vec<String>,
}

/// Tools > Thesaurus: meanings and synonyms of the selected word.
#[cfg(not(target_os = "macos"))]
pub fn thesaurus(view: &mut DocView) -> Result<(Dialog, ThesState), &'static str> {
    if quill_view::language::thesaurus().is_none() {
        return Err(app_text!(
            "The thesaurus could not be found. ",
            " looks for it in the data folder beside the program."
        ));
    }
    let range = view.word_at_caret();
    let original = range.map_or(String::new(), |(s, e)| {
        view.doc.main.paras[s.para].text[s.offset..e.offset].to_string()
    });
    if let Some((s, e)) = range {
        view.set_selection(quill_core::Selection::new(s, e));
    }
    let mut d = Dialog::new(Cmd::Thesaurus.title(), 454.0, 230.0);
    d.modeless = true;
    d.close_box = true;
    d.text("Replace:", 10.0, 10.0);
    d.text_as("original", &original, 87.0, 10.0);
    d.text("With:", 10.0, 37.0);
    d.field("with", &original, 82.0, 32.0, 194.0);
    d.menu_button("history", "", &[""], 282.0, 32.0, 19.0);
    d.button("replace", "Replace", 318.0, 5.0, 61.0, false);
    d.button("original_word", "Original", 386.0, 5.0, 59.0, false);
    d.button("lookup", "Look Up", 318.0, 32.0, 61.0, true);
    d.button("cancel", "Cancel", 386.0, 32.0, 59.0, false);
    d.text_as("left_title", "", 10.0, 61.0);
    d.popup("meanings", &["No meanings"], 0, 6.0, 78.0, 221.0);
    d.text("Synonyms:", 236.0, 61.0);
    d.popup("synonyms", &["No synonyms"], 0, 233.0, 78.0, 214.0);
    d.enable("replace", range.is_some());
    let mut st = ThesState {
        original: original.clone(),
        range,
        meanings: Vec::new(),
        nearby: Vec::new(),
        left: 0,
        right: usize::MAX,
        history: Vec::new(),
    };
    look_up(&mut st, &mut d, &original);
    Ok((d, st))
}

/// The synonyms shown for meaning `k`: its words less the one that names
/// it.
#[cfg(not(target_os = "macos"))]
fn synonyms(st: &ThesState) -> Vec<&str> {
    let Some(m) = st.meanings.get(st.left) else {
        return Vec::new();
    };
    let skip = usize::from(m.pos != "antonym" && m.words.len() > 1);
    m.words[skip..].iter().map(String::as_str).collect()
}

#[cfg(not(target_os = "macos"))]
fn look_up(st: &mut ThesState, d: &mut Dialog, word: &str) {
    let word = word.trim();
    let t = quill_view::language::thesaurus();
    match t.and_then(|t| t.look_up(word)) {
        Some((head, meanings)) => {
            st.meanings = meanings;
            st.nearby.clear();
            d.set_label("left_title", &format!("Meanings For: {head}"));
        }
        None => {
            st.meanings.clear();
            st.nearby = t.map(|t| t.nearby(word, 40)).unwrap_or_default();
            d.set_label("left_title", "Alphabetical List:");
        }
    }
    st.left = 0;
    st.right = usize::MAX;
    let left = if st.meanings.is_empty() {
        if st.nearby.is_empty() {
            vec!["No matches".to_string()]
        } else {
            st.nearby.clone()
        }
    } else {
        st.meanings.iter().map(Meaning::label).collect()
    };
    d.set_options("meanings", left, 0);
    let words: Vec<String> = synonyms(st).into_iter().map(str::to_string).collect();
    d.set_options(
        "synonyms",
        if words.is_empty() {
            vec!["No synonyms".to_string()]
        } else {
            words
        },
        0,
    );
    if !word.is_empty() && st.history.last().map(String::as_str) != Some(word) {
        st.history.push(word.to_string());
        let names: Vec<String> = st.history.iter().rev().cloned().collect();
        d.set_options("history", names, 0);
    }
}

/// Give `to` the capitals of `like`.
#[cfg(not(target_os = "macos"))]
fn match_case(to: &str, like: &str) -> String {
    let caps = like.chars().filter(|c| c.is_alphabetic()).count();
    let upper = like.chars().filter(|c| c.is_uppercase()).count();
    if caps > 1 && upper == caps {
        to.to_uppercase()
    } else if like.chars().next().is_some_and(|c| c.is_uppercase()) {
        let mut c = to.chars();
        c.next()
            .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
    } else {
        to.to_string()
    }
}

#[cfg(not(target_os = "macos"))]
pub fn thesaurus_button(
    st: &mut ThesState,
    d: &mut Dialog,
    view: &mut DocView,
    id: &str,
) -> Action {
    match id {
        "lookup" => {
            let w = d.field_text("with");
            look_up(st, d, &w);
        }
        "original_word" => {
            let w = st.original.clone();
            d.set_field("with", &w);
            look_up(st, d, &w);
        }
        "replace" => {
            if let Some((s, e)) = st.range {
                let with = match_case(d.field_text("with").trim(), &st.original);
                if !with.is_empty() {
                    view.replace_word(s, e, &with);
                }
            }
            return Action::Close(None);
        }
        _ => {}
    }
    Action::None
}

/// A word chosen from the history menu: look it up.
#[cfg(not(target_os = "macos"))]
pub fn thesaurus_changed(st: &mut ThesState, d: &mut Dialog, id: &str) {
    match id {
        "history" => {
            let k = d.selected("history");
            let names: Vec<String> = st.history.iter().rev().cloned().collect();
            if let Some(w) = names.get(k) {
                d.set_field("with", w);
                look_up(st, d, &w.clone());
            }
        }
        "meanings" => {
            let k = d.selected("meanings");
            if let Some(w) = st.nearby.get(k).cloned() {
                d.set_field("with", &w);
                return;
            }
            st.left = k.min(st.meanings.len().saturating_sub(1));
            st.right = usize::MAX;
            let words: Vec<String> = synonyms(st).into_iter().map(str::to_string).collect();
            d.set_options(
                "synonyms",
                if words.is_empty() {
                    vec!["No synonyms".to_string()]
                } else {
                    words
                },
                0,
            );
            if let Some(m) = st.meanings.get(k)
                && m.pos != "antonym"
            {
                let w = m.words.first().cloned().unwrap_or_default();
                d.set_field("with", &w);
            }
        }
        "synonyms" => {
            let k = d.selected("synonyms");
            st.right = k;
            if let Some(w) = synonyms(st).get(k).map(|s| s.to_string()) {
                d.set_field("with", &w);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spelling_uses_only_standard_controls() {
        let dialog = spelling_window();
        assert!(dialog.modeless);
        assert_eq!(dialog.selected("dict"), 0);
        let dictionary = dialog.items.iter().find(|item| item.id == "dict").unwrap();
        assert!(
            matches!(&dictionary.kind, quill_widgets::dialog::Kind::Popup { options, .. } if options == &["Custom Dictionary", "System Dictionary"])
        );
        assert!(
            !dialog
                .items
                .iter()
                .any(|item| matches!(item.kind, quill_widgets::dialog::Kind::Custom))
        );
    }

    #[test]
    fn spelling_refuses_stale_changes_after_edit_or_undo() {
        use quill_core::{Selection, text::from_plain_text};

        for (undo, button) in [(false, "change"), (true, "changeall")] {
            let mut view = DocView::new(from_plain_text("cats qzxwv dogs"), "Test".into());
            if undo {
                view.insert_plain_text("Insert", "nice ");
            }
            let start = view.doc.main.paras[0].text.find("qzxwv").unwrap();
            let mut st = SpellState {
                at: (Position::new(0, start), Position::new(0, start + 5)),
                word: "qzxwv".into(),
                suggestions: Vec::new(),
                revision: view.doc.main_story_revision(),
                scan: Default::default(),
                shown: view.hidden_text_shown(),
                start: Position::default(),
                wrapped: false,
            };
            let mut d = spelling_window();
            d.set_field("to", "fixed");
            if undo {
                let sel = view.doc.undo().unwrap();
                view.set_selection(sel);
                // Layout may already have consumed the changes.
                view.doc.take_changes();
            } else {
                view.set_selection(Selection::default());
                view.insert_plain_text("Insert", "nice ");
            }
            let before = view.doc.main.paras[0].text.clone();
            let undo_depth = view.doc.undo_depth();
            assert_eq!(
                spelling_button(&mut st, &mut d, &mut view, button),
                Action::Close(Some(SPELLING_RESTART))
            );
            assert_eq!(view.doc.main.paras[0].text, before);
            assert_eq!(view.doc.undo_depth(), undo_depth);
        }
    }

    #[test]
    fn spelling_wrap_follows_edits_before_the_original_caret() {
        for (button, tracking) in [
            ("change", false),
            ("changeall", false),
            ("change", true),
            ("changeall", true),
        ] {
            let mut view = DocView::new(
                quill_core::text::from_plain_text("qzxwv blorf qzxwv"),
                "Test".into(),
            );
            view.doc.props.track_changes = tracking;
            let mut st = SpellState {
                at: (Position::default(), Position::new(0, 5)),
                word: "qzxwv".into(),
                suggestions: Vec::new(),
                revision: view.doc.main_story_revision(),
                scan: Default::default(),
                shown: view.hidden_text_shown(),
                start: Position::new(0, 17),
                wrapped: true,
            };
            view.set_selection(quill_core::Selection::new(st.at.0, st.at.1));
            let mut d = spelling_window();
            d.set_field("to", "the the the the the");
            spelling_button(&mut st, &mut d, &mut view, button);
            let text = &view.doc.main.paras[0].text;
            let expected = if tracking && button == "changeall" {
                text.len() - 5
            } else {
                text.len()
            };
            assert_eq!(st.start, Position::new(0, expected));
            assert!(text.find("blorf").unwrap() < st.start.offset);
        }
    }

    #[test]
    fn spelling_changes_a_current_word() {
        let mut view = DocView::new(quill_core::text::from_plain_text("qzxwv"), "Test".into());
        let mut st = SpellState {
            at: (Position::default(), Position::new(0, 5)),
            word: "qzxwv".into(),
            suggestions: Vec::new(),
            revision: view.doc.main_story_revision(),
            scan: Default::default(),
            shown: view.hidden_text_shown(),
            start: Position::default(),
            wrapped: false,
        };
        let mut d = spelling_window();
        d.set_field("to", "fixed");
        assert_eq!(
            spelling_button(&mut st, &mut d, &mut view, "change"),
            Action::Close(Some(DONE))
        );
        assert_eq!(view.doc.main.paras[0].text, "fixed");
        assert_eq!(view.doc.undo_label(), Some("Change"));
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn thesaurus_uses_only_standard_controls() {
        let mut view = DocView::new(quill_core::Document::new(), "Test".to_string());
        view.type_text("happy");
        let Ok((dialog, _)) = thesaurus(&mut view) else {
            return;
        };
        assert!(dialog.modeless);
        assert!(
            !dialog
                .items
                .iter()
                .any(|item| matches!(item.kind, quill_widgets::dialog::Kind::Custom))
        );
    }
}
