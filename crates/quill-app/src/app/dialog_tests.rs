//! Every button of every dialog does something, and Cancel leaves no trace.
//!
//! The tests find the dialogs by themselves: they open each one a command
//! opens, over several documents, and follow the buttons that open more. A
//! new dialog fails to build until it is listed here, and a new button is
//! pressed without being listed.

use super::*;
use crate::format_dialogs::{Alert, Which};
use quill_core::{Document, Position, Selection, StoryId};
use quill_view::docview::DialogId;
use quill_widgets::dialog::{DKey, Dialog, Kind, Outcome, PopItem};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

macro_rules! dialog_ids {
    ($($id:ident),* $(,)?) => {
        /// Every dialog a command opens.
        pub(super) const IDS: &[DialogId] = &[LANGUAGE_ID, $(DialogId::$id),*];
        const _: fn(DialogId) = |id| match id {
            LANGUAGE_ID => {}
            $(DialogId::$id => {})*
        };
    };
}
macro_rules! dialog_kinds {
    ($($kind:ident),* $(,)?) => {
        /// The name of a dialog's `Which`.
        fn kind_of(which: &Which) -> &'static str {
            match which {
                $(Which::$kind { .. } => stringify!($kind),)*
                #[cfg(target_os = "macos")]
                Which::Grammar { .. } => LANGUAGE_KIND,
                #[cfg(not(target_os = "macos"))]
                Which::Thesaurus { .. } => LANGUAGE_KIND,
            }
        }
        /// Every kind of dialog, which the tests must all reach.
        const KINDS: &[&str] = &[LANGUAGE_KIND, $(stringify!($kind)),*];
    };
}
// The Mac has Check Grammar where the others have the Thesaurus.
#[cfg(target_os = "macos")]
const LANGUAGE_ID: DialogId = DialogId::Grammar;
#[cfg(target_os = "macos")]
const LANGUAGE_KIND: &str = "Grammar";
#[cfg(not(target_os = "macos"))]
const LANGUAGE_ID: DialogId = DialogId::Thesaurus;
#[cfg(not(target_os = "macos"))]
const LANGUAGE_KIND: &str = "Thesaurus";
dialog_ids!(
    InsertTable,
    PasteSpecial,
    PrintMerge,
    MergeHelper,
    Spelling,
    Hyphenation,
    Footnote,
    Toc,
    Index,
    Citation,
    CitationSource,
    Sources,
    Bibliography,
    TableProperties,
    TableLayout,
    PageSetup,
    Print,
    Character,
    Paragraph,
    SummaryInfo,
    Section,
    Columns,
    PageBorders,
    Document,
    Border,
    BorderCells,
    BorderTable,
    Style,
    Preferences,
    Find,
    Replace,
    GoTo,
    Grep,
    RegexSearch,
    Sed,
    ChangeCase,
    Renumber,
    ShowClipboard,
    Frame,
    DropCap,
    Hyperlink,
    Picture,
    PictureMetadata,
    ReviewChanges,
    SetNumberingValue,
    BulletsAndNumbering,
);
dialog_kinds!(
    EditColor,
    ReplaceColor,
    SavedColor,
    PasteSpecial,
    Character,
    Paragraph,
    StyleParagraph,
    StyleNumbering,
    CharacterStyleEdit,
    SummaryInfo,
    Tabs,
    Border,
    InsertTable,
    TableProperties,
    TableOptions,
    TableLayout,
    PageSetup,
    Print,
    Document,
    Section,
    Style,
    ParagraphStyles,
    DeleteStyle,
    Reapply,
    Preferences,
    Find,
    GoTo,
    Grep,
    RegexSearch,
    Sed,
    ChangeCase,
    ReviewChanges,
    Footnote,
    Hyperlink,
    Picture,
    PictureText,
    ReplaceFonts,
    Renumber,
    SetNumberingValue,
    Lists,
    CustomizeList,
    ListLabelFont,
    Clipboard,
    Alert,
    Frame,
    DropCap,
    Columns,
    PageBorders,
    Toc,
    Citation,
    ManageSources,
    Zotero,
    SourceEditor,
    Bibliography,
    Index,
    LineNumbers,
    Spelling,
    PrintMerge,
    PrintMergeAsk,
    MergeHelper,
    Hyphenation,
);

const ENV: Env = Env {
    font_names: &[],
    font_families: &[],
    recent: &[],
    windows: &[],
};

/// The one color saved in Settings.
const SAVED_COLOR: u32 = 0x12_34_56;

/// The documents the dialogs are opened over.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Over {
    /// A list, a misspelling, tracked changes, a source and a style.
    Text,
    /// The same, with a word selected and on the Clipboard.
    Selected,
    /// The same, at the end.
    End,
    Table,
    Picture,
    /// A form letter with its data, which asks a question.
    Letter,
}
const OVER: [Over; 6] = [
    Over::Text,
    Over::Selected,
    Over::End,
    Over::Table,
    Over::Picture,
    Over::Letter,
];

/// Held by the tests here that press Ignore All, each with words of its own, and
/// alone by one that needs the list of all words to be empty.
static IGNORED_WORDS: RwLock<()> = RwLock::new(());
const WORDS: [&str; 4] = ["Zzqxbutton", "Zzqxdialog", "Zzqxwindow", "Zzqxcancel"];

fn with_ignored_words() -> RwLockReadGuard<'static, ()> {
    IGNORED_WORDS.read().unwrap_or_else(|e| e.into_inner())
}

/// Keeps the tests here from ignoring words. Those that one left are taken back, and
/// so is `word` in the end, however the test goes.
pub(super) struct NoIgnoredWords {
    word: &'static str,
    _alone: RwLockWriteGuard<'static, ()>,
}

impl NoIgnoredWords {
    pub fn but(word: &'static str) -> NoIgnoredWords {
        let _alone = IGNORED_WORDS.write().unwrap_or_else(|e| e.into_inner());
        WORDS
            .iter()
            .for_each(|word| quill_view::language::stop_ignoring(word));
        NoIgnoredWords { word, _alone }
    }
}

impl Drop for NoIgnoredWords {
    fn drop(&mut self) {
        quill_view::language::stop_ignoring(self.word);
    }
}

/// The misspelled word of this test's documents. Ignore All is kept for the
/// whole program, so tests running at the same time each have their own.
fn unknown_word() -> &'static str {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    thread_local! {
        static WORD: &'static str = WORDS[NEXT.fetch_add(1, Ordering::Relaxed) % WORDS.len()];
    }
    WORD.with(|word| *word)
}

/// This test's data for the form letter, beside where the letter would be,
/// so the letter holds its name and not the folder's.
fn letter_data() -> std::path::PathBuf {
    let name = format!("{}-{}.txt", unknown_word(), std::process::id());
    std::env::temp_dir().join(name)
}

fn window_over(over: Over) -> WinState {
    let window = |doc| WinState::new(DocView::new(doc, "Dialogs".into()));
    match over {
        Over::Picture => {
            let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x40\0\0\0\x30\x08\x02\0\0\0".to_vec();
            let mut state = window(Document::new());
            let picture = quill_core::Picture::from_bytes(png).unwrap();
            state.view.insert_picture(picture);
            let end = Position::new(0, quill_core::para::chars::OBJECT.len_utf8());
            let all = Selection::new(Position::new(0, 0), end);
            state.view.set_selection(all);
            state
        }
        Over::Letter => {
            let data = letter_data();
            std::fs::write(&data, "Name,Town\nAnn,Rome\nBob,Oslo\n").unwrap();
            let letter = "«ASK day=?Which day?»Dear «Name» on «day»";
            let mut state = window(quill_core::text::from_plain_text(letter));
            state.view.path = Some(data.with_file_name("Letter.qwp"));
            crate::merge_dialogs::attach_data(&mut state.view, &data);
            state
        }
        Over::Text | Over::Selected | Over::End | Over::Table => {
            let text = format!(
                "First line about hyphenation\nSecond {} line\nThird line",
                unknown_word()
            );
            let mut state = window(quill_core::text::from_plain_text(&text));
            fill_document(&mut state.view, over);
            state
        }
    }
}

/// Give the document something for each dialog to work on.
fn fill_document(view: &mut DocView, over: Over) {
    let clip = &mut Clipboard::without_system();
    let source = quill_core::sources::Source {
        tag: "Smi20".into(),
        title: "A Book".into(),
        ..Default::default()
    };
    view.add_source(source).unwrap();
    for (at, text) in [(Position::new(0, 5), " one"), (Position::new(2, 0), "two ")] {
        view.set_selection(Selection::caret(at));
        view.toggle_tracking();
        view.insert_text(text);
        view.toggle_tracking();
    }
    // A word in the color Settings holds.
    view.set_selection(Selection::new(Position::new(0, 0), Position::new(0, 5)));
    view.format_chars("Color", |c| c.color = quill_core::Rgb(SAVED_COLOR));
    // A paragraph in a style of its own, reformatted since.
    let style = view
        .doc
        .add_style("Own Style", 0, None, Default::default(), Default::default());
    view.set_selection(Selection::caret(Position::new(2, 0)));
    view.set_style(style);
    view.exec(Cmd::AlignCenter, false, clip);
    view.set_selection(Selection::caret(Position::new(1, 0)));
    view.exec(Cmd::NumberedList, false, clip);
    match over {
        Over::Selected => {
            let word = Selection::new(Position::new(0, 0), Position::new(0, 5));
            view.set_selection(word);
        }
        Over::End => {
            let last = Position::new(2, view.doc.main.paras[2].text.len());
            view.set_selection(Selection::caret(last));
        }
        Over::Table => {
            let start = Position::new(0, 0);
            let at = view.doc.insert_table(StoryId::Main, start, 2, 2, 2000);
            view.set_selection(Selection::caret(at));
        }
        _ => {}
    }
}

/// What opens the first dialog.
#[derive(Clone, Copy, Debug)]
enum Opener {
    Command(DialogId),
    /// Choosing the style a reformatted paragraph already has.
    Reapply,
    /// Replace Missing Fonts, which only a window with fonts opens.
    MissingFonts,
    /// Waiting for Zotero, once a command has been sent to it.
    Zotero,
    /// Zotero is closed: open it?
    ZoteroClosed,
}

impl Opener {
    fn open(self, state: &mut WinState, clip: &mut Clipboard) {
        match self {
            Opener::Command(id) => state.open_dialog_with_clipboard(id, &ENV, clip),
            Opener::Reapply => {
                let id = state.view.current_pap().style;
                if let Some(d) = crate::style_dialog::reapply(&state.view, id) {
                    state.dialogs.push((Which::Reapply(id), d));
                }
            }
            Opener::Zotero => state.wait_for_zotero(quill_view::zotero::Command::Refresh, "test"),
            Opener::ZoteroClosed => {
                let app = crate::zotero_launch::Installed("/Zotero.app".into());
                state.alert("Open it?", Alert::OpenZotero(app));
            }
            Opener::MissingFonts => {
                let missing = [("Calibri".to_string(), "Times".to_string())];
                let (d, st) = crate::replace_fonts::dialog(&missing, &[]);
                state.dialogs.push((Which::ReplaceFonts(st), d));
            }
        }
    }
}

/// One thing done to the dialog in front.
#[derive(Clone, Debug)]
enum Step {
    Press(&'static str),
    /// Press this box of the open color pop-out.
    Color(&'static str),
    /// Choose this row or option of a list or pop-up.
    Choose(&'static str, usize),
    /// Fill in the text fields.
    Fill,
}

fn front(state: &mut WinState) -> &mut Dialog {
    &mut state.dialogs.last_mut().expect("a dialog is open").1
}

fn front_kind(state: &WinState) -> &'static str {
    kind_of(&state.dialogs.last().expect("a dialog is open").0)
}

/// Text that suits field `id`, which holds `now`: something the document
/// holds where a dialog searches, and another valid value elsewhere.
fn sample(id: &str, now: &str) -> String {
    match id {
        "script" => return "s/line/row/".into(),
        "find" | "pattern" => return "line".into(),
        "replace" | "with" => return "row".into(),
        "url" => return "https://example.com/".into(),
        "hex" => return "#123456".into(),
        _ if now.is_empty() => return "1".into(),
        _ => {}
    }
    // A number goes up by one; other text gets a letter more.
    let rest = now.trim_start_matches(|c: char| c.is_ascii_digit());
    match now[..now.len() - rest.len()].parse::<u32>() {
        Ok(n) => format!("{}{rest}", n + 1),
        Err(_) => format!("{now}a"),
    }
}

fn take(state: &mut WinState, step: &Step, clip: &mut Clipboard) {
    match *step {
        Step::Press(id) => {
            let outcome = front(state).press(id);
            state.dialog_outcome(outcome, clip);
        }
        Step::Color(id) => {
            state.dialog_outcome(Outcome::Swatch { id, double: false }, clip);
        }
        Step::Choose(id, row) => {
            let d = front(state);
            if d.list_selected(id).is_some() {
                d.select_row(id, row);
            } else {
                d.set_selected(id, row);
            }
            state.dialog_outcome(Outcome::Changed(id), clip);
        }
        Step::Fill => {
            for (id, kind) in usable(front(state)) {
                if let Kind::Field { text, .. } = kind {
                    front(state).set_field(id, &sample(id, &text));
                    state.dialog_outcome(Outcome::Changed(id), clip);
                }
            }
        }
    }
}

/// The controls a person can use now.
fn usable(d: &Dialog) -> Vec<(&'static str, Kind)> {
    d.items
        .iter()
        .filter(|i| i.enabled && !i.hidden && !i.id.is_empty())
        .map(|i| (i.id, i.kind.clone()))
        .collect()
}

/// The buttons a person can press now, the open color pop-out's too.
fn buttons(d: &Dialog) -> Vec<&'static str> {
    let own = usable(d).into_iter().filter_map(|(id, kind)| {
        matches!(
            kind,
            Kind::Button { .. } | Kind::Swatch { button: true, .. }
        )
        .then_some(id)
    });
    own.chain(popped(d, |item| item.framed)).collect()
}

/// The items `keep` picks from the open color pop-out.
fn popped(d: &Dialog, keep: impl Fn(&PopItem) -> bool) -> Vec<&'static str> {
    let items = d.popout.iter().flat_map(|p| &p.items);
    items
        .filter(|item| item.enabled && keep(item))
        .map(|item| item.id)
        .collect()
}

/// How to reach a dialog: what it is opened over and what is done then.
#[derive(Clone, Debug)]
struct Path {
    over: Over,
    opener: Opener,
    steps: Vec<Step>,
}

impl Path {
    /// The window as the first `steps` steps leave it, starting each time
    /// as a new Quill does. None when no dialog is open then.
    fn replay_to(&self, steps: usize) -> Option<(WinState, Clipboard)> {
        quill_base::settings::update(|s| {
            *s = quill_base::settings::Settings::default();
            s.named_colors.push((SAVED_COLOR, "Mine".into()));
        });
        crate::find_dialog::forget_last();
        crate::advanced_dialog::forget_last();
        quill_widgets::palette::drop_edits();
        quill_view::language::stop_ignoring(unknown_word());
        let mut clip = Clipboard::without_system();
        let mut state = window_over(self.over);
        if self.over == Over::Selected {
            state.view.exec(Cmd::Copy, false, &mut clip);
        }
        self.opener.open(&mut state, &mut clip);
        for step in &self.steps[..steps] {
            state.dialogs.last()?;
            take(&mut state, step, &mut clip);
        }
        state.dialogs.last()?;
        Some((state, clip))
    }

    fn replay(&self) -> Option<(WinState, Clipboard)> {
        self.replay_to(self.steps.len())
    }

    fn then(&self, step: Step) -> Path {
        let mut next = self.clone();
        next.steps.push(step);
        next
    }

    /// What a person could do next to see more dialogs, or more of this
    /// one: fill it in, turn to another tab or row, or press a button.
    fn next_steps(&self, d: &Dialog) -> Vec<Step> {
        let mut next = Vec::new();
        if !matches!(self.steps.last(), Some(Step::Fill)) {
            next.push(Step::Fill);
        }
        for item in d.items.iter().filter(|i| i.enabled && !i.hidden) {
            let choices = match &item.kind {
                Kind::List { rows, .. } => rows.len(),
                Kind::Popup { options, .. } if item.segmented => options.len(),
                _ => 0,
            };
            next.extend((0..choices.min(10)).map(|row| Step::Choose(item.id, row)));
        }
        // A standard color and a saved one.
        let colors = popped(d, |item| item.rgb.is_some());
        let ends = [colors.first(), colors.last()];
        next.extend(ends.into_iter().flatten().map(|&id| Step::Color(id)));
        let press = buttons(d).into_iter().filter(|&id| id != "cancel");
        next.extend(press.map(Step::Press));
        next
    }
}

/// How many steps to follow from the dialog a command opens.
const DEEPEST: usize = 4;

/// Call `visit` with a path to every dialog that can be reached, for each
/// document and each set of buttons it offers.
fn each_dialog(mut visit: impl FnMut(&Path)) {
    let commands = IDS.iter().map(|&id| Opener::Command(id));
    let mut waiting: VecDeque<Path> = commands
        .chain([
            Opener::Reapply,
            Opener::MissingFonts,
            Opener::Zotero,
            Opener::ZoteroClosed,
        ])
        .flat_map(|opener| {
            OVER.map(|over| Path {
                over,
                opener,
                steps: Vec::new(),
            })
        })
        .collect();
    let mut seen = BTreeSet::new();
    while let Some(path) = waiting.pop_front() {
        let Some((mut state, _)) = path.replay() else {
            continue;
        };
        let kind = front_kind(&state);
        let d = front(&mut state);
        let filled = matches!(path.steps.last(), Some(Step::Fill));
        let offers: Vec<_> = usable(d).into_iter().map(|(id, _)| id).collect();
        let key = format!("{:?}{kind}{filled}{offers:?}{:?}", path.over, buttons(d));
        if !seen.insert(key) {
            continue;
        }
        visit(&path);
        if path.steps.len() < DEEPEST {
            let next = path.next_steps(d);
            waiting.extend(next.into_iter().map(|step| path.then(step)));
        }
    }
    let _ = std::fs::remove_file(letter_data());
}

/// Everything a button may change: the document and its selection, the
/// dialogs and what they show, the settings, and what waits for the
/// application or the system.
fn everything(state: &WinState) -> String {
    use std::fmt::Write;
    let view = &state.view;
    let mut all = format!(
        "{:?}{:?}{:?}{:?}{:?}{}{}{}{}",
        view.doc,
        view.sel,
        view.status,
        state.pending_print,
        state.pending_dialog_effect,
        state.pending_window.is_some(),
        state.pane.is_some(),
        quill_base::settings::get().to_text(),
        quill_base::system_reach::count(),
    );
    for (which, d) in &state.dialogs {
        let _ = write!(all, "{which:?}{}{:?}{:?}", d.title, d.items, d.popout);
    }
    all
}

/// Buttons that do nothing in these tests, and why that is right.
const DO_NOTHING_HERE: &[(&str, &str)] = &[
    // The Mac's Colors panel, which opens only over a window on the screen.
    ("SavedColor", "pick_color"),
    // Black, which the dialog opens with already chosen.
    ("ReplaceColor", "std0"),
    // Linux only, where it writes to the person's home folder.
    ("Preferences", "app_menu"),
];

#[test]
fn every_dialog_button_does_something() {
    let _words = with_ignored_words();
    // Whether each button did something in any state, and where it was seen.
    let mut pressed: BTreeMap<_, (bool, String)> = BTreeMap::new();
    let mut reached = BTreeSet::new();
    each_dialog(|path| {
        let (mut state, _) = path.replay().unwrap();
        let kind = front_kind(&state);
        reached.insert(kind);
        for id in buttons(front(&mut state)) {
            let (mut state, mut clip) = path.replay().unwrap();
            let before = everything(&state);
            take(&mut state, &Step::Press(id), &mut clip);
            let seen = pressed
                .entry((kind, id))
                .or_insert_with(|| (false, format!("{path:?}")));
            seen.0 |= everything(&state) != before;
        }
    });
    let missed: Vec<_> = KINDS.iter().filter(|k| !reached.contains(*k)).collect();
    assert!(missed.is_empty(), "no button opened {missed:?}");
    let dead: Vec<_> = pressed
        .iter()
        .filter(|(button, (acted, _))| !acted && !DO_NOTHING_HERE.contains(button))
        .collect();
    assert!(dead.is_empty(), "these buttons do nothing: {dead:#?}");
    assert!(pressed.len() > 180, "only {} buttons", pressed.len());
}

/// A button that only writes a note in its own dialog would pass the test
/// above, so the ones whose work is in the document are checked there.
#[test]
fn replace_buttons_change_the_document() {
    let _words = with_ignored_words();
    for (id, mode) in [
        (DialogId::Replace, None),
        (DialogId::RegexSearch, Some("mode")),
        (DialogId::Sed, None),
    ] {
        for button in ["replace", "replaceall"] {
            let path = Path {
                over: Over::Text,
                opener: Opener::Command(id),
                steps: mode
                    .map(Step::Press)
                    .into_iter()
                    .chain([Step::Fill])
                    .collect(),
            };
            let (mut state, mut clip) = path.replay().unwrap();
            // The first press of Replace Next may only select the match.
            for _ in 0..2 {
                take(&mut state, &Step::Press(button), &mut clip);
            }
            let text = quill_core::text::to_plain_text(&state.view.doc, "\n");
            assert!(text.contains("row"), "{id:?} {button}: {text}");
        }
    }
}

/// Change every control of the front dialog, stopping if that opens or
/// closes one.
fn change_everything(state: &mut WinState, clip: &mut Clipboard) {
    let open = state.dialogs.len();
    for (id, _) in usable(front(state)) {
        // An earlier change may have hidden or disabled it.
        let now = usable(front(state)).into_iter().find(|c| c.0 == id);
        let step = match now {
            Some((_, Kind::Check { .. } | Kind::Radio { .. })) => Step::Press(id),
            Some((
                _,
                Kind::Popup {
                    options, selected, ..
                },
            )) if options.len() > 1 => Step::Choose(id, selected.wrapping_add(1) % options.len()),
            Some((_, Kind::List { rows, state, .. })) if rows.len() > 1 => {
                Step::Choose(id, state.selected.wrapping_add(1) % rows.len())
            }
            _ => continue,
        };
        take(state, &step, clip);
        if state.dialogs.len() != open {
            return;
        }
    }
    take(state, &Step::Fill, clip);
}

/// The document and its undo history, without the count of edits so far,
/// which is never the same twice.
fn contents(doc: &Document) -> String {
    const COUNT: &str = "main_story_revision: ";
    let all = format!("{doc:?}");
    let (before, after) = all.split_once(COUNT).expect("the count is there");
    format!(
        "{before}{}",
        after.trim_start_matches(|c: char| c.is_ascii_digit())
    )
}

/// What Cancel must leave alone: the document, its Undo, the settings, and
/// the `below` dialogs under it but for the notes they show.
fn lasting(state: &WinState, below: usize) -> [(&'static str, String); 5] {
    let under: Vec<_> = state.dialogs[..below]
        .iter()
        .map(|(which, d)| {
            let items = d.items.iter().filter(|i| !matches!(i.kind, Kind::Note));
            format!("{which:?}{:?}", items.collect::<Vec<_>>())
        })
        .collect();
    [
        ("document", contents(&state.view.doc)),
        ("undo", state.view.undo_label()),
        ("settings", quill_base::settings::get().to_text()),
        ("printing", format!("{:?}", state.pending_print)),
        ("dialog below", under.concat()),
    ]
}

/// What a dialog's controls change at once, by design. Each of these has a
/// Close button and no Cancel.
const CHANGES_AT_ONCE: &[(&str, &str)] = &[
    // The document's citation style.
    ("ManageSources", "document"),
    ("ManageSources", "undo"),
    // Which dictionary Add uses is remembered.
    ("Spelling", "settings"),
    // Its menus put merge fields in the text.
    ("MergeHelper", "document"),
    ("MergeHelper", "undo"),
];

#[test]
fn cancel_closes_every_dialog_and_changes_nothing() {
    let _words = with_ignored_words();
    let mut wrong = BTreeMap::new();
    let mut reached = BTreeSet::new();
    each_dialog(|path| {
        for escape in [false, true] {
            let (mut state, mut clip) = path.replay().unwrap();
            let kind = front_kind(&state);
            reached.insert(kind);
            let below = state.dialogs.len() - 1;
            let before = lasting(&state, below);
            change_everything(&mut state, &mut clip);
            // A change may have opened another dialog over this one.
            while state.dialogs.len() > below {
                let open = state.dialogs.len();
                let d = front(&mut state);
                let outcome = if escape || !buttons(d).contains(&"cancel") {
                    d.key(DKey::Escape, None)
                } else {
                    d.press("cancel")
                };
                state.dialog_outcome(outcome, &mut clip);
                if state.dialogs.len() >= open {
                    wrong.insert((kind, "stays open"), path.clone());
                    return;
                }
            }
            if state.dialogs.len() < below {
                wrong.insert((kind, "closed the dialog below"), path.clone());
                return;
            }
            let after = lasting(&state, below);
            // Cancel may also take back what the dialog itself did, such as
            // the Style dialog's Apply.
            let took_back = |what: usize| {
                (0..path.steps.len()).any(|n| {
                    path.replay_to(n)
                        .is_some_and(|(earlier, _)| lasting(&earlier, 0)[what] == after[what])
                })
            };
            for (i, (was, is)) in before.iter().zip(&after).enumerate() {
                let known = CHANGES_AT_ONCE.contains(&(kind, was.0));
                if was != is && !known && !(i < 2 && took_back(i)) {
                    wrong.insert((kind, was.0), path.clone());
                }
            }
        }
    });
    assert!(wrong.is_empty(), "Cancel is not clean: {wrong:#?}");
    let missed: Vec<_> = KINDS.iter().filter(|k| !reached.contains(*k)).collect();
    assert!(missed.is_empty(), "never opened {missed:?}");
}
