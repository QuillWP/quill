//! Format > Stylesheet (⌘T): a list of the document's paragraph
//! styles, or of every style, with New, Edit and Delete beside it. New and
//! Edit open the style editor, which shows a style's description, Based On
//! and Next Style; Paragraph and Character there edit the pending
//! formatting, OK saves it to the style, and Apply also puts the style on
//! the selected paragraphs. Deleting a style that is in use asks what its
//! paragraphs become.

use crate::canvas::Rect;
use crate::dialog::{Dialog, units};
use crate::docview::DocView;
use crate::styles_palette::{self as palette, Entry, Tab};
use quill_core::props::{
    Align, BorderStyle, CharProps, LineSpacing, ParaProps, StyleId, TabAlign, Underline,
    WORD_COLORS,
};
use quill_core::{Document, StoryId};

#[derive(Clone, Debug)]
pub struct StyleState {
    /// The styles the editor can be on: None is a new style.
    pub entries: Vec<Option<StyleId>>,
    pub selected: usize,
    /// Formatting being edited; the document changes only on Define or Apply.
    pub pap: ParaProps,
    pub numbering: Option<crate::list_dialog::StyleList>,
    pub chp: CharProps,
    pub fonts: Vec<String>,
    /// The character style the paragraph style takes, numbered from one;
    /// zero for none, when `chp` is used as it is.
    pub character: u16,
    /// Styles in the Based On and Next Style popups, after a blank first
    /// choice (no style; for Next Style, the style itself).
    pub choices: Vec<StyleId>,
    /// Fonts the Character controls offer.
    pub families: Vec<quill_layout::FontFamilyInfo>,
    /// The Character Formatting menu is on Character Style, not Manual
    /// Formatting.
    pub style_mode: bool,
    /// The character styles the picker lists (Normal is not one), numbered
    /// from one.
    pub style_ids: Vec<u16>,
    /// Dialog items of the manual Character controls.
    pub manual: std::ops::Range<usize>,
    /// A manual Character control was changed: read them before saving.
    pub touched: bool,
    /// Document and selection before the first preview, including edit history.
    preview: Option<(Box<Document>, quill_core::Selection)>,
}

/// Where the manual Character controls, or the character style picker,
/// start in the editor.
const CHARACTER_TOP: f32 = 262.0;

/// Styles sorted by name, the way the list and popups show them.
fn sorted(doc: &Document, ids: impl Iterator<Item = StyleId>) -> Vec<StyleId> {
    let mut v: Vec<StyleId> = ids.collect();
    v.sort_by_key(|&id| doc.styles.get(id).name.to_lowercase());
    v.dedup();
    v
}

/// Every style the editor can be on: a new one, then all the styles.
fn entries(view: &DocView) -> Vec<Option<StyleId>> {
    std::iter::once(None)
        .chain(
            sorted(&view.doc, 0..view.doc.styles.styles.len() as StyleId)
                .into_iter()
                .map(Some),
        )
        .collect()
}

// ----- the Stylesheet list -----

/// What the Stylesheet list shows: which kind of style, the styles in use
/// or all of them, and what each row is. The rows are the Stylesheet
/// palette's own (`styles_palette::entries`), less its fixed "No Style" and
/// "Clear Formatting" rows, which the buttons below the list stand in for.
#[derive(Clone, Debug)]
pub struct ListState {
    pub tab: Tab,
    pub all: bool,
    pub rows: Vec<Entry>,
}

/// Format > Stylesheet: the list, on the current paragraph's style.
pub fn list(view: &DocView) -> (Dialog, ListState) {
    let mut d = Dialog::new("Stylesheet", 460.0, 380.0);
    let kinds = Tab::ALL.map(|tab| tab.name().to_string()).to_vec();
    let kinds = kinds.into_iter().enumerate().map(|(i, name)| {
        if i == 0 {
            "All Styles".to_string()
        } else {
            name
        }
    });
    d.segmented("kinds", kinds.collect(), 0, 12.0, 10.0, 256.0);
    let mut st = ListState {
        tab: Tab::All,
        all: false,
        rows: Vec::new(),
    };
    d.list(
        "list",
        Vec::new(),
        0,
        Rect::new(12.0, 42.0, 256.0, 170.0),
        Some("edit"),
    );
    d.radio("docstyles", "Styles in Use", 12.0, 220.0, 1, true);
    d.radio("allstyles", "All Styles", 140.0, 220.0, 1, false);
    d.button("new", "+", 12.0, 248.0, 30.0, false);
    d.button("delete", "\u{2212}", 46.0, 248.0, 30.0, false);
    d.button("edit", "Edit\u{2026}", 84.0, 248.0, 84.0, false);
    d.button("duplicate", "Duplicate", 174.0, 248.0, 94.0, false);
    d.button("apply", "Apply", 282.0, 42.0, 166.0, false);
    d.button("remove", "Remove Style", 282.0, 72.0, 166.0, false);
    d.button("update", "Update to Selection", 282.0, 102.0, 166.0, false);
    d.button("clear", "Clear Formatting", 282.0, 142.0, 166.0, false);
    d.note("description", "", 12.0, 284.0, 436.0);
    d.note("description2", "", 12.0, 300.0, 436.0);
    d.note("status", "", 12.0, 320.0, 436.0);
    d.action_buttons(&[("ok", "Close", 100.0, true)]);
    let current = Entry::Paragraph(view.current_pap().style);
    refresh_list(&mut st, &mut d, view, Some(current));
    (d, st)
}

/// A row's text: the symbol that marks a paragraph or a character style
/// (the palette's), then its name.
fn row_text(doc: &Document, e: Entry) -> String {
    let mark = match e {
        Entry::Character(_) | Entry::ClearCharacter => "A",
        _ => "\u{b6}",
    };
    format!("{mark}  {}", palette::name(doc, e))
}

/// The palette's rows for the chosen kind and scope, the styles only.
fn list_rows(view: &DocView, st: &ListState) -> Vec<Entry> {
    let keep = Some(view.current_pap().style);
    palette::entries_keeping(&view.doc, st.tab, st.all, keep)
        .into_iter()
        .filter(|e| matches!(e, Entry::Paragraph(_) | Entry::Character(1..)))
        .collect()
}

/// The style chosen in the list.
pub fn list_selected(st: &ListState, d: &Dialog) -> Option<Entry> {
    d.list_selected("list")
        .and_then(|row| st.rows.get(row).copied())
}

/// List the styles again, on style `keep` when it is there.
pub fn refresh_list(st: &mut ListState, d: &mut Dialog, view: &DocView, keep: Option<Entry>) {
    let keep = keep.or_else(|| list_selected(st, d));
    st.rows = list_rows(view, st);
    // A style that was deleted from the list leaves the row it had chosen.
    let row = keep
        .and_then(|k| st.rows.iter().position(|&e| e == k))
        .or_else(|| d.list_selected("list"))
        .unwrap_or(0)
        .min(st.rows.len().saturating_sub(1));
    let names = st.rows.iter().map(|&e| row_text(&view.doc, e)).collect();
    d.set_rows("list", names, row);
    show_chosen(st, d, view);
}

/// The chosen style's description, and which buttons can work on it.
fn show_chosen(st: &ListState, d: &mut Dialog, view: &DocView) {
    let chosen = list_selected(st, d);
    let (text, uses) = match chosen {
        Some(Entry::Paragraph(id)) => {
            let s = view.doc.styles.get(id);
            let uses = match view.doc.style_uses(id) {
                0 => "Not used in this document.".to_string(),
                1 => "Used by 1 paragraph.".to_string(),
                n => format!("Used by {n} paragraphs."),
            };
            (describe(&view.doc, s.based_on, &s.pap, &s.own()), uses)
        }
        Some(Entry::Character(id)) => {
            let text = view
                .doc
                .styles
                .character(id)
                .map(|s| crate::character_style_dialog::summary(&view.doc, s.format))
                .unwrap_or_default();
            (text, String::new())
        }
        _ => (String::new(), String::new()),
    };
    show_lines(d, &["description", "description2"], &text, false);
    d.set_label("status", &uses);
    for id in ["edit", "duplicate", "apply", "remove", "update"] {
        d.enable(id, palette::can_edit(chosen));
    }
    d.enable("delete", palette::can_delete(&view.doc, chosen));
}

/// A control in the list changed: the row, the kind of style, or which
/// styles it shows.
pub fn list_changed(st: &mut ListState, d: &mut Dialog, view: &DocView, id: &str) {
    match id {
        "docstyles" | "allstyles" => {
            st.all = id == "allstyles";
            refresh_list(st, d, view, None);
        }
        "kinds" => {
            st.tab = Tab::from_index(d.selected("kinds") as u8);
            refresh_list(st, d, view, None);
        }
        _ => show_chosen(st, d, view),
    }
}

/// The list's own buttons: Apply, Remove Style, Update to Selection,
/// Duplicate and Clear Formatting, on a paragraph or a character style
/// as the chosen row is. The ones that open other windows (+, Edit, Close)
/// and Delete, which may ask a question first, are handled by the window.
pub fn list_button(st: &mut ListState, d: &mut Dialog, view: &mut DocView, action: &str) {
    let chosen = list_selected(st, d);
    if action == "clear" {
        if matches!(chosen, Some(Entry::Character(_))) {
            view.clear_character_formatting();
            refresh_list(st, d, view, chosen);
            d.set_label(
                "status",
                "Formatting cleared from the selection or the next text you type.",
            );
        } else {
            view.clear_formatting();
            refresh_list(st, d, view, chosen);
            d.set_label("status", "Formatting cleared. Changes can be undone.");
        }
        return;
    }
    let (keep, message) = match chosen {
        Some(Entry::Paragraph(id)) => match paragraph_button(view, id, action) {
            Ok(done) => done,
            Err(message) => {
                d.set_label("status", message);
                return;
            }
        },
        Some(Entry::Character(id)) => match character_button(view, id, action) {
            Ok(done) => done,
            Err(message) => {
                d.set_label("status", message);
                return;
            }
        },
        _ => return,
    };
    refresh_list(st, d, view, Some(keep));
    d.set_label("status", message);
}

type Done = Result<(Entry, &'static str), &'static str>;

fn paragraph_button(view: &mut DocView, id: StyleId, action: &str) -> Done {
    let saved = "Style saved in this document. Changes can be undone.";
    let keep = Entry::Paragraph(id);
    match action {
        "apply" => {
            view.set_style(id);
            Ok((keep, "Applied to the selected paragraphs."))
        }
        "remove" => {
            view.set_style(0);
            Ok((keep, "The selected paragraphs are back to Normal."))
        }
        "update" => {
            if !update(view, id) {
                return Err("No changes: the selection already matches.");
            }
            view.set_style(id);
            Ok((keep, saved))
        }
        "duplicate" => Ok((Entry::Paragraph(duplicate(view, id)), saved)),
        _ => Err(""),
    }
}

fn character_button(view: &mut DocView, id: u16, action: &str) -> Done {
    let saved = "Style saved in this document. Changes can be undone.";
    match action {
        "apply" | "remove" => {
            view.set_character_style(if action == "remove" { 0 } else { id });
            Ok((
                Entry::Character(id),
                "Applied to the selection or to the next text you type.",
            ))
        }
        "update" => {
            let id = crate::character_style_dialog::update(view, id).ok_or("No changes.")?;
            view.set_character_style(id);
            Ok((Entry::Character(id), saved))
        }
        "duplicate" => crate::character_style_dialog::duplicate(view, id)
            .map(|copy| (Entry::Character(copy), saved))
            .ok_or("No changes."),
        _ => Err(""),
    }
}

/// Redefine style `id` from the selection's paragraph and character
/// formatting, as one undoable step. False when the style already looks
/// like the selection.
pub fn update(view: &mut DocView, id: StyleId) -> bool {
    let mut pap = view.current_pap().clone();
    let chp = view.current_chp();
    let s = view.doc.styles.get(id);
    pap.style = id;
    pap.in_table = s.pap.in_table;
    if pap == s.pap && chp == s.chp {
        return false;
    }
    view.doc.begin("Define Style", view.sel);
    view.doc.redefine_style(id, pap, chp);
    view.doc.commit(view.sel);
    view.invalidate_layout();
    true
}

/// Delete style `id` from the list, or None when its paragraphs need a
/// new style first: then the question to ask, and the styles it offers.
pub fn delete_from_list(view: &mut DocView, id: StyleId) -> Option<(Dialog, Vec<StyleId>)> {
    let uses = view.doc.style_uses(id);
    if uses == 0 {
        delete_style(view, id, 0);
        return None;
    }
    let s = view.doc.styles.get(id);
    let name = s.display_name();
    let choices: Vec<StyleId> = sorted(&view.doc, 1..view.doc.styles.styles.len() as StyleId)
        .into_iter()
        .filter(|&k| k != id)
        .collect();
    let mut options = vec!["No Style (Normal)".to_string()];
    options.extend(
        choices
            .iter()
            .map(|&k| view.doc.styles.get(k).display_name()),
    );
    let mut d = Dialog::new("Delete Style", 380.0, 104.0);
    let paragraphs = if uses == 1 {
        "1 paragraph uses".to_string()
    } else {
        format!("{uses} paragraphs use")
    };
    d.text(&format!("{paragraphs} \u{201c}{name}\u{201d}."), 14.0, 12.0);
    d.text("Change them to:", 14.0, 42.0);
    d.popup_owned("replacement", options, 0, 120.0, 39.0, 160.0);
    d.action_buttons(&[
        ("cancel", "Cancel", 70.0, false),
        ("ok", "Delete", 70.0, true),
    ]);
    Some((d, choices))
}

/// Delete in that question: the style goes and its paragraphs take the
/// style chosen, or Normal.
pub fn delete_question_ok(id: StyleId, choices: &[StyleId], d: &Dialog, view: &mut DocView) {
    let with = d
        .selected("replacement")
        .checked_sub(1)
        .and_then(|k| choices.get(k).copied())
        .unwrap_or(0);
    delete_style(view, id, with);
}

// ----- the style editor -----

/// The style editor on style `id`, or on a new style made from the
/// selection's formatting when `id` is None.
pub fn editor(
    view: &DocView,
    families: &[quill_layout::FontFamilyInfo],
    id: Option<StyleId>,
) -> (Dialog, StyleState) {
    let title = match id {
        Some(id) => format!(
            "Paragraph Style: {}",
            view.doc.styles.get(id).display_name()
        ),
        None => "New Paragraph Style".to_string(),
    };
    let mut d = Dialog::new(&title, 514.0, 644.0);
    d.close_box = true;
    d.button("paragraph", "Paragraph…", 350.0, 92.0, 120.0, false);
    d.text("Style:", 15.0, 12.0);
    d.field("name", "", 14.0, 28.0, 320.0);
    d.button(
        "numbering",
        "Bullets and Numbering…",
        350.0,
        118.0,
        150.0,
        false,
    );
    d.group("Paragraph Formatting", 14.0, 56.0, 320.0, 92.0);
    for (id, y) in [
        ("desc0", 72.0),
        ("desc1", 90.0),
        ("desc2", 108.0),
        ("desc3", 126.0),
    ] {
        d.note(id, "", 21.0, y, 305.0);
    }
    let (choices, style_ids, manual) = add_lower_half(&mut d, view, families);
    d.action_buttons(&[
        ("cancel", "Cancel", 100.0, false),
        ("apply", "Apply", 100.0, false),
        ("ok", "OK", 100.0, true),
    ]);
    let mut st = StyleState {
        numbering: None,
        entries: entries(view),
        selected: 0,
        pap: view.current_pap().clone(),
        chp: view.current_chp(),
        fonts: view.doc.fonts.clone(),
        character: 0,
        choices,
        families: families.to_vec(),
        style_mode: false,
        style_ids,
        manual,
        touched: false,
        preview: None,
    };
    let i = st.entries.iter().position(|e| *e == id).unwrap_or(0);
    select(&mut st, &mut d, view, i);
    (d, st)
}

/// The editor's Based On and Next Style popups, the Character Formatting
/// menu, the sample and the character controls. Returns the styles the
/// popups list, the picker's character styles and the manual controls'
/// items.
fn add_lower_half(
    d: &mut Dialog,
    view: &DocView,
    families: &[quill_layout::FontFamilyInfo],
) -> (Vec<StyleId>, Vec<u16>, std::ops::Range<usize>) {
    let choices = sorted(&view.doc, 0..view.doc.styles.styles.len() as StyleId);
    let names = choice_names(view, &choices);
    d.text("Character:", 15.0, 162.0);
    d.popup(
        "charmode",
        &["Manual Formatting", "Character Style"],
        0,
        90.0,
        159.0,
        184.0,
    );
    d.group("Sample", 14.0, 190.0, 486.0, 62.0);
    d.sample("sample", SAMPLE_TEXT, 24.0, 208.0, 466.0, 38.0);
    // One of these shows, by the menu: the manual formatting's controls,
    // the Character dialog's, or a picker of character styles.
    let start = d.items.len();
    crate::format_dialogs::add_character_controls(d, view, families, 14.0, CHARACTER_TOP);
    let manual = start..d.items.len();
    d.text_as(
        "character_text",
        "Character Style:",
        15.0,
        CHARACTER_TOP + 6.0,
    );
    let style_ids = character_style_ids(view);
    d.popup_owned(
        "character_style",
        character_choices(view, &style_ids),
        0,
        116.0,
        CHARACTER_TOP + 3.0,
        218.0,
    );
    d.note("character_status", "", 15.0, CHARACTER_TOP + 34.0, 486.0);
    d.text("Based On:", 15.0, 536.0);
    d.text("Next Style:", 15.0, 562.0);
    d.popup_owned("basedon", names.clone(), 0, 116.0, 533.0, 218.0);
    d.popup_owned("next", names, 0, 116.0, 559.0, 218.0);
    d.note("validation", "", 15.0, 590.0, 486.0);
    (choices, style_ids, manual)
}

/// The sample's words: capitals, lower case and a run of text.
const SAMPLE_TEXT: &str = "AaBbYyZz  The quick brown fox jumps over the lazy dog";

/// OK in the editor: save the style. False when there is nothing to save
/// yet (a new style with no name), so the editor stays open.
pub fn save(st: &mut StyleState, d: &mut Dialog, view: &mut DocView) -> bool {
    define(st, d, view).is_some()
}

/// The style the editor is on, once it has one.
pub fn editing(st: &StyleState) -> Option<StyleId> {
    st.entries.get(st.selected).copied().flatten()
}

/// The character styles the picker offers: all but Normal, whose
/// formatting is the manual formatting.
fn character_style_ids(view: &DocView) -> Vec<u16> {
    let normal = view.doc.styles.normal_character();
    (1..=view.doc.styles.characters.len() as u16)
        .filter(|&id| id != normal)
        .collect()
}

/// The picker's rows: those styles, and a last choice that makes a new one.
fn character_choices(view: &DocView, ids: &[u16]) -> Vec<String> {
    ids.iter()
        .filter_map(|&id| view.doc.styles.character(id))
        .map(|s| s.name.clone())
        .chain(std::iter::once("New Character Style\u{2026}".to_string()))
        .collect()
}

/// A character style was made from the picker's New Character Style: list
/// it and link the style being edited to it.
pub fn character_saved(st: &mut StyleState, d: &mut Dialog, view: &DocView, id: u16) {
    st.style_mode = true;
    st.character = id;
    refresh_picker(st, d, view);
    show_mode(st, d);
    update_description(st, d, view);
}

/// List the character styles again, with the linked one chosen.
fn refresh_picker(st: &mut StyleState, d: &mut Dialog, view: &DocView) {
    st.style_ids = character_style_ids(view);
    let at = st.style_ids.iter().position(|&id| id == st.character);
    d.set_options(
        "character_style",
        character_choices(view, &st.style_ids),
        at.unwrap_or(0),
    );
}

/// Show the manual Character controls or the style picker, as the menu
/// says.
fn show_mode(st: &StyleState, d: &mut Dialog) {
    d.set_selected("charmode", usize::from(st.style_mode));
    for i in st.manual.clone() {
        d.items[i].hidden = st.style_mode;
    }
    for id in ["character_text", "character_style", "character_status"] {
        d.set_hidden(id, !st.style_mode);
    }
}

/// Fill the manual Character controls from the pending formatting.
fn reload_manual(st: &StyleState, d: &mut Dialog) {
    let pending = character_view(st);
    let mut fresh = Dialog::new("", 0.0, 0.0);
    crate::format_dialogs::add_character_controls(
        &mut fresh,
        &pending,
        &st.families,
        14.0,
        CHARACTER_TOP,
    );
    for (slot, item) in d.items[st.manual.clone()].iter_mut().zip(fresh.items) {
        *slot = item;
    }
}

/// Read the manual Character controls into the pending formatting. False
/// when one holds something that is not a value yet.
fn read_manual(st: &mut StyleState, d: &Dialog) -> bool {
    let mut pending = character_view(st);
    let Some(chp) = crate::format_dialogs::read_character(d, &st.chp, &mut pending) else {
        return false;
    };
    st.chp = chp;
    st.fonts = pending.doc.fonts;
    true
}

/// A manual Character control changed, perhaps through its color pop-out.
pub fn manual_edited(st: &mut StyleState, d: &mut Dialog, view: &DocView) {
    st.touched = true;
    if read_manual(st, d) {
        update_description(st, d, view);
    }
}

/// Show entry `i` in the fields.
fn select(st: &mut StyleState, d: &mut Dialog, view: &DocView, i: usize) {
    st.selected = i.min(st.entries.len() - 1);
    st.numbering = None;
    let at = |id: Option<StyleId>| {
        id.and_then(|id| st.choices.iter().position(|&c| c == id))
            .map_or(0, |k| k + 1)
    };
    match st.entries[st.selected] {
        None => {
            st.pap = view.current_pap().clone();
            st.pap.list = view.doc.styles.get(st.pap.style).pap.list;
            st.chp = view.current_chp();
            st.character = view.doc.styles.normal_character();
            d.set_field("name", "");
            d.set_selected("basedon", at(Some(view.current_pap().style)));
            d.set_selected("next", 0);
        }
        Some(id) => {
            let s = view.doc.styles.get(id);
            st.pap = s.pap.clone();
            st.chp = s.own();
            st.character = s.character;
            d.set_field("name", &s.display_name());
            d.set_selected("basedon", at(s.based_on));
            d.set_selected("next", if s.next == id { 0 } else { at(Some(s.next)) });
        }
    }
    st.touched = false;
    st.style_mode = view
        .doc
        .styles
        .character(st.character)
        .is_some_and(|c| !c.is_normal());
    refresh_picker(st, d, view);
    reload_manual(st, d);
    show_mode(st, d);
    update_description(st, d, view);
    d.focus("name");
}

/// The Based On and Next Style popup items: a blank, then `choices`.
fn choice_names(view: &DocView, choices: &[StyleId]) -> Vec<String> {
    std::iter::once(String::new())
        .chain(
            choices
                .iter()
                .map(|&id| view.doc.styles.get(id).display_name()),
        )
        .collect()
}

fn show_lines(d: &mut Dialog, ids: &[&str], text: &str, struck: bool) {
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        if lines
            .last()
            .is_some_and(|line| !line.is_empty() && line.len() + word.len() + 1 > 58)
            && lines.len() < ids.len()
        {
            lines.push(word.to_string());
        } else {
            let line = lines.last_mut().unwrap();
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
    }
    for (index, id) in ids.iter().enumerate() {
        d.set_label(id, lines.get(index).map_or("", String::as_str));
        d.set_struck(id, struck);
    }
}

pub fn update_description(st: &StyleState, d: &mut Dialog, view: &DocView) {
    let base = st
        .entries
        .get(st.selected)
        .copied()
        .flatten()
        .map_or(Some(view.current_pap().style), |id| {
            view.doc.styles.get(id).based_on
        });
    let mut doc = Document::new();
    doc.fonts = st.fonts.clone();
    doc.styles = view.doc.styles.clone();
    let mut paragraph = describe_component(&doc, base, &st.pap, &st.chp, false, true);
    use crate::list_dialog::{StyleList, Tab};
    let list = match st.numbering {
        Some(StyleList::Clear) => None,
        Some(StyleList::Preset(tab, _, level)) => Some((tab == Tab::Bulleted, level)),
        Some(StyleList::Existing(list)) => Some((doc.is_bulleted(list), list.level)),
        None => st.pap.list.map(|list| (doc.is_bulleted(list), list.level)),
    };
    if let Some((bullets, level)) = list {
        let kind = if bullets { "Bulleted" } else { "Numbered" };
        paragraph = format!("{kind}, level {}. {paragraph}", level + 1);
    }
    show_lines(d, &["desc0", "desc1", "desc2", "desc3"], &paragraph, false);
    let linked = view
        .doc
        .styles
        .character(st.character)
        .filter(|style| st.style_mode && !style.is_normal());
    let status = match linked {
        Some(c) => {
            let summary = crate::character_style_dialog::summary(&view.doc, c.format);
            let sets = summary.strip_prefix("Sets: ").unwrap_or("nothing yet");
            format!("{} sets {sets}.", c.name)
        }
        None => String::new(),
    };
    d.set_label("character_status", &status);
    show_sample(st, d, linked.map(|c| c.format));
}

/// The sample text in the character formatting the style gives: the manual
/// formatting, or a character style over the paragraph's own.
fn show_sample(
    st: &StyleState,
    d: &mut Dialog,
    style: Option<quill_core::character_styles::CharacterFormat>,
) {
    let chp = style.map_or(st.chp, |format| format.resolved(st.chp));
    let text = if chp.all_caps {
        SAMPLE_TEXT.to_uppercase()
    } else {
        SAMPLE_TEXT.to_string()
    };
    d.set_label("sample", &text);
    d.set_sample(
        "sample",
        crate::dialog::Sample {
            font: st.fonts.get(chp.font as usize).cloned().unwrap_or_default(),
            size: chp.size as f32 / 2.0,
            bold: chp.bold,
            italic: chp.italic,
            underline: chp.underline,
            strike: chp.strike,
            color: chp.color.0,
        },
    );
}

/// A private document holds pending font names without changing the real one.
pub fn character_view(st: &StyleState) -> DocView {
    let mut doc = Document::new();
    doc.fonts = st.fonts.clone();
    doc.styles.styles[0].chp = st.chp;
    doc.main.paras[0].mark_chp = st.chp;
    DocView::new(doc, "Style character formatting".into())
}

/// The style a popup names, if any.
fn chosen(st: &StyleState, d: &Dialog, id: &str) -> Option<StyleId> {
    let k = d.selected(id);
    (k > 0).then(|| st.choices.get(k - 1).copied()).flatten()
}

pub fn changed(st: &mut StyleState, d: &mut Dialog, view: &DocView, id: &str) {
    let normal = view.doc.styles.normal_character();
    match id {
        "charmode" => {
            st.style_mode = d.selected("charmode") == 1;
            st.character = if st.style_mode {
                let at = d.selected("character_style");
                st.style_ids.get(at).copied().unwrap_or(normal)
            } else {
                normal
            };
            show_mode(st, d);
            update_description(st, d, view);
        }
        "character_style" => {
            if let Some(&style) = st.style_ids.get(d.selected("character_style")) {
                st.character = style;
                update_description(st, d, view);
            }
        }
        _ if d.items[st.manual.clone()].iter().any(|i| i.id == id) => {
            crate::format_dialogs::character_changed(d, id);
            manual_edited(st, d, view);
        }
        _ => {}
    }
}

fn numbering_format(
    st: &StyleState,
    doc: &mut Document,
    style: StyleId,
    based: Option<StyleId>,
) -> ParaProps {
    use crate::list_dialog::StyleList;

    let mut pap = st.pap.clone();
    let Some(choice) = st.numbering else {
        return pap;
    };
    let list = match choice {
        StyleList::Clear => None,
        StyleList::Existing(list) => Some(list),
        StyleList::Preset(_, _, level) => choice
            .definition()
            .and_then(|def| doc.add_style_list(def, style, level)),
    };
    if list == pap.list {
        return pap;
    }
    if let Some(level) = list.and_then(|list| doc.list_level(list)) {
        pap.left = level.left;
        pap.first = -level.hanging;
    } else if let Some(old) = pap.list.and_then(|list| doc.list_level(list)) {
        let base = doc.styles.get(based.unwrap_or(0));
        if pap.left == old.left {
            pap.left = base.pap.left;
        }
        if pap.first == -old.hanging {
            pap.first = base.pap.first;
        }
    }
    pap.list = list;
    pap
}

/// Define: make a new style from the selection, or change the chosen
/// style's name, formatting, Based On and Next Style. Returns the style, or None if
/// there is nothing to define (New Style with no name).
pub fn define(st: &mut StyleState, d: &mut Dialog, view: &mut DocView) -> Option<StyleId> {
    d.set_label("validation", "");
    // Controls changed by hand and not yet read, say a size still being
    // typed. A value that is not one yet keeps what was last read.
    if st.touched {
        read_manual(st, d);
    }
    let name = d.field_text("name").trim().to_string();
    let based = chosen(st, d, "basedon");
    let next = chosen(st, d, "next");
    if st.entries[st.selected].is_none() && name.is_empty() {
        d.set_label("validation", "Enter a name for the paragraph style.");
        return None;
    }
    if let Some(id) = st.entries[st.selected]
        && view.doc.styles.find(&name).is_some_and(|other| other != id)
    {
        d.set_label(
            "validation",
            "A paragraph style with this name already exists.",
        );
        return None;
    }
    if matches!(
        st.numbering,
        Some(crate::list_dialog::StyleList::Preset(..))
    ) && (view.doc.styles.numbering.definitions.len()
        >= quill_core::limits::MAX_LIST_DEFINITIONS
        || view.doc.styles.numbering.lists.len() >= quill_core::limits::MAX_LISTS)
    {
        d.set_label("validation", "This document has reached its list limit.");
        return None;
    }
    let mut chp = st.chp;
    if let Some(font) = st.fonts.get(chp.font as usize) {
        chp.font = view.doc.font_id(font);
    }
    let id = match st.entries[st.selected] {
        None => {
            let pap = st.pap.clone();
            view.doc.begin("Define Style", view.sel);
            let id = match view.doc.styles.find(&name) {
                // Defining an existing name redefines it from the selection.
                Some(id) => id,
                None => view
                    .doc
                    .add_style(&name, based.unwrap_or(0), next, pap.clone(), chp),
            };
            let pap = numbering_format(st, &mut view.doc, id, based);
            view.doc.redefine_style_linked(id, pap, chp, st.character);
            view.doc.commit(view.sel);
            id
        }
        Some(id) => {
            let s = view.doc.styles.get(id);
            // The field shows the title-case name of an automatic style;
            // leaving it alone must not change the stored name.
            let new_name = if name.is_empty() || name == s.display_name() {
                s.name.clone()
            } else {
                name
            };
            let formatting_changed =
                s.pap != st.pap || s.own() != chp || s.character != st.character;
            view.doc.begin("Define Style", view.sel);
            if formatting_changed || st.numbering.is_some() {
                let pap = numbering_format(st, &mut view.doc, id, based);
                view.doc.redefine_style_linked(id, pap, chp, st.character);
            }
            view.doc
                .rename_style(id, &new_name, based, next.unwrap_or(id));
            view.doc.commit(view.sel);
            id
        }
    };
    view.invalidate_layout();
    // The list may have gained the style.
    st.fonts = view.doc.fonts.clone();
    st.choices = sorted(&view.doc, 0..view.doc.styles.styles.len() as StyleId);
    let names = choice_names(view, &st.choices);
    d.set_options("basedon", names.clone(), 0);
    d.set_options("next", names, 0);
    st.entries = entries(view);
    let i = st.entries.iter().position(|e| *e == Some(id)).unwrap_or(0);
    select(st, d, view, i);
    // A new style is now this one, under its own name.
    d.title = format!(
        "Paragraph Style: {}",
        view.doc.styles.get(id).display_name()
    );
    Some(id)
}

/// Apply shows the pending style on the selected paragraphs.
pub fn apply(st: &mut StyleState, d: &mut Dialog, view: &mut DocView) -> bool {
    let before = st
        .preview
        .is_none()
        .then(|| (Box::new(view.doc.clone()), view.sel));
    if !apply_style(st, d, view) {
        return false;
    }
    if let Some(before) = before {
        st.preview = Some(before);
    }
    true
}

/// Cancel restores the document and its original undo and redo history.
pub fn discard_preview(st: &mut StyleState, view: &mut DocView) {
    if let Some((doc, selection)) = st.preview.take() {
        view.doc = *doc;
        view.sel = selection;
        view.invalidate_layout();
    }
}

fn apply_style(st: &mut StyleState, d: &mut Dialog, view: &mut DocView) -> bool {
    let Some(id) = define(st, d, view) else {
        return false;
    };
    view.set_style(id);
    true
}

/// A name for a copy of `name` that `taken` says is free, as the Finder
/// names copies: "Emphasis copy", then "Emphasis copy 2", whichever is
/// copied. Paragraph and character styles both name their copies this way.
pub fn copy_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut base = name;
    if let Some((stem, n)) = base.rsplit_once(" copy ")
        && n.parse::<u32>().is_ok()
    {
        base = stem;
    }
    let base = base.strip_suffix(" copy").unwrap_or(base);
    let base: String = base.chars().take(240).collect();
    let mut candidate = format!("{base} copy");
    let mut n = 2;
    while taken(&candidate) {
        candidate = format!("{base} copy {n}");
        n += 1;
    }
    candidate
}

/// Copy style `id` under a "... copy" name, as one undoable step, and
/// return the copy. A style whose next style is itself gives a copy whose
/// next style is the copy.
pub fn duplicate(view: &mut DocView, id: StyleId) -> StyleId {
    let s = view.doc.styles.get(id).clone();
    let name = copy_name(&s.display_name(), |n| view.doc.styles.find(n).is_some());
    let next = (s.next != id).then_some(s.next);
    view.doc.begin("Define Style", view.sel);
    let new = view
        .doc
        .add_style(&name, s.based_on.unwrap_or(0), next, s.pap.clone(), s.own());
    view.doc
        .redefine_style_linked(new, s.pap.clone(), s.own(), s.character);
    view.doc.commit(view.sel);
    view.invalidate_layout();
    new
}

/// Delete style `id` as one undoable step; its paragraphs take style
/// `with` (0 for Normal). Normal and the automatic styles stay. True when
/// it went.
pub fn delete_style(view: &mut DocView, id: StyleId, with: StyleId) -> bool {
    if id == 0 || view.doc.styles.get(id).builtin {
        return false;
    }
    view.doc.begin("Delete Style", view.sel);
    view.doc.delete_style_replacing(id, with);
    view.doc.commit(view.sel);
    view.invalidate_layout();
    true
}

/// The question the original asks when a paragraph's own style is chosen for it
/// again but the paragraph no longer looks like the style. None when it
/// does, or when the style is a different one.
pub fn reapply(view: &DocView, id: StyleId) -> Option<Dialog> {
    let pap = view.current_pap();
    let st = view.doc.styles.get(id);
    if pap.style != id {
        return None;
    }
    let mut same_pap = pap.clone();
    same_pap.in_table = st.pap.in_table;
    if same_pap == st.pap && view.current_chp() == st.chp {
        return None;
    }
    let mut d = Dialog::new("Style", 360.0, 128.0);
    d.text(&format!("Style: {}", st.name), 14.0, 10.0);
    d.radio(
        "redefine",
        "Redefine the style based on selection?",
        14.0,
        34.0,
        1,
        true,
    );
    d.radio(
        "return",
        "Return the selection to the style?",
        14.0,
        54.0,
        1,
        false,
    );
    d.action_buttons(&[("cancel", "Cancel", 70.0, false), ("ok", "OK", 70.0, true)]);
    Some(d)
}

/// OK in that question.
pub fn reapply_ok(id: StyleId, d: &Dialog, view: &mut DocView) -> bool {
    if d.is_on("redefine") {
        let pap = view.current_pap().clone();
        let chp = view.current_chp();
        view.doc.begin("Define Style", view.sel);
        view.doc.redefine_style(id, pap, chp);
        view.doc.commit(view.sel);
        view.invalidate_layout();
    } else {
        view.set_style(id);
        let (first, last) = view.selected_paras();
        view.doc.begin("Style", view.sel);
        view.doc.revert_to_style(StoryId::Main, first, last);
        view.doc.commit(view.sel);
    }
    true
}

/// What a style or the selection looks like, in the original's words: the base
/// style's name, "+", then what differs ("Normal + Font: Helvetica,
/// Bold, Indent: Left 0.5 in").
pub fn describe(doc: &Document, base: Option<StyleId>, pap: &ParaProps, chp: &CharProps) -> String {
    describe_component(doc, base, pap, chp, true, true)
}

/// Add `name` (or "Not name") to `parts` when a flag differs from its base.
fn flag(parts: &mut Vec<String>, on: bool, was: bool, name: &str) {
    if on != was {
        parts.push(if on {
            name.to_string()
        } else {
            format!("Not {name}")
        });
    }
}

/// The character parts of a description: font, size, weight, decoration,
/// color, script, position and spacing. Returns the number of parts.
fn character_parts(
    doc: &Document,
    bc: &CharProps,
    chp: &CharProps,
    fresh: bool,
    parts: &mut Vec<String>,
) {
    let size = |hp: u16| {
        let s = format!("{:.1}", hp as f32 / 2.0);
        s.trim_end_matches(".0").to_string()
    };
    if fresh || (chp.font != bc.font && chp.size != bc.size) {
        parts.push(format!(
            "Font: {} {} Point",
            doc.font_name(chp.font),
            size(chp.size)
        ));
    } else if chp.font != bc.font {
        parts.push(format!("Font: {}", doc.font_name(chp.font)));
    } else if chp.size != bc.size {
        parts.push(format!("{} Point", size(chp.size)));
    }
    flag(parts, chp.bold, bc.bold, "Bold");
    flag(parts, chp.italic, bc.italic, "Italic");
    if chp.underline != bc.underline {
        parts.push(
            match chp.underline {
                Underline::None => "No Underline",
                Underline::Single => "Underline",
                Underline::Word => "Word Underline",
                Underline::Double => "Double Underline",
                Underline::Dotted => "Dotted Underline",
            }
            .to_string(),
        );
    }
    flag(parts, chp.strike, bc.strike, "Strikethrough");
    flag(parts, chp.small_caps, bc.small_caps, "Small Caps");
    flag(parts, chp.all_caps, bc.all_caps, "All Caps");
    flag(parts, chp.hidden, bc.hidden, "Hidden");
    if chp.color != bc.color
        && let Some((name, _)) = WORD_COLORS.iter().find(|(_, c)| *c == chp.color)
    {
        parts.push(format!("Color: {name}"));
    }
    if chp.script != bc.script {
        parts.push(
            match chp.script {
                quill_core::Script::None => "Not Superscript/Subscript",
                quill_core::Script::Super => "Superscript",
                quill_core::Script::Sub => "Subscript",
            }
            .into(),
        );
    }
    if chp.position != bc.position {
        parts.push(match chp.position {
            0 => "Normal Position".into(),
            p if p > 0 => format!("Raised {}", units::points(p)),
            p => format!("Lowered {}", units::points(-p)),
        });
    }
    if chp.spacing != bc.spacing {
        parts.push(match chp.spacing {
            0 => "Normal Spacing".into(),
            s if s > 0 => format!("Expanded {}", units::points(s)),
            s => format!("Condensed {}", units::points(-s)),
        });
    }
}

/// The paragraph parts of a description: alignment, indents, spacing
/// before and after, keeping, tabs, borders and shading.
fn paragraph_parts(pap: &ParaProps, bp: &ParaProps, fresh: bool, parts: &mut Vec<String>) {
    if fresh || pap.align != bp.align {
        parts.push(
            match pap.align {
                Align::Left => "Flush Left",
                Align::Center => "Centered",
                Align::Right => "Flush Right",
                Align::Justify => "Justified",
            }
            .to_string(),
        );
    }
    let mut indent = Vec::new();
    if pap.left != bp.left {
        indent.push(format!("Left {}", units::length(pap.left)));
    }
    if pap.first != bp.first {
        indent.push(format!("First {}", units::length(pap.first)));
    }
    if pap.right != bp.right {
        indent.push(format!("Right {}", units::length(pap.right)));
    }
    if !indent.is_empty() {
        parts.push(format!("Indent: {}", indent.join(" ")));
    }
    if pap.line != bp.line {
        parts.push(match pap.line {
            LineSpacing::Auto => "Line Spacing: Auto".into(),
            LineSpacing::AtLeast(t) => format!("Line Spacing: At Least {}", units::points(t)),
            LineSpacing::Exactly(t) => format!("Line Spacing: Exactly {}", units::points(t)),
            LineSpacing::Multiple(m) => format!("Line Spacing: {} lines", m as f32 / 240.0),
        });
    }
    if pap.before != bp.before {
        parts.push(format!("Space Before {}", units::points(pap.before)));
    }
    if pap.after != bp.after {
        parts.push(format!("Space After {}", units::points(pap.after)));
    }
    flag(
        parts,
        pap.page_break_before,
        bp.page_break_before,
        "Page Break Before",
    );
    flag(
        parts,
        pap.keep_with_next,
        bp.keep_with_next,
        "Keep with Next",
    );
    flag(
        parts,
        pap.keep_together,
        bp.keep_together,
        "Keep Lines Together",
    );
    flag(parts, pap.widow_control, bp.widow_control, "Widow Control");
    if pap.tabs != bp.tabs && !pap.tabs.is_empty() {
        let tabs: Vec<String> = pap
            .tabs
            .iter()
            .map(|t| {
                let kind: String = match t.align {
                    TabAlign::Center => " Centered".into(),
                    TabAlign::Right => " Flush Right".into(),
                    TabAlign::Decimal if t.on == quill_core::TabStop::POINT => " Decimal".into(),
                    TabAlign::Decimal => format!(" Decimal {}", t.on),
                    TabAlign::Bar => " Vertical Bar".into(),
                    _ => String::new(),
                };
                format!("{}{kind}", units::length(t.pos))
            })
            .collect();
        parts.push(format!("Tabs: {}", tabs.join(", ")));
    }
    if pap.borders != bp.borders && !pap.borders.is_none() {
        let b = &pap.borders;
        let boxed = [b.top, b.bottom, b.left, b.right]
            .iter()
            .all(|l| l.style != BorderStyle::None);
        parts.push(if b.shadow {
            "Border: Shadow".into()
        } else if boxed {
            "Border: Box".into()
        } else {
            "Border".into()
        });
    }
    if pap.shading_color != bp.shading_color {
        parts.push(match pap.shading_color {
            Some(color) => format!("Shading: #{:06X}", color.0),
            None => "Shading: None".into(),
        });
    }
}

fn describe_component(
    doc: &Document,
    base: Option<StyleId>,
    pap: &ParaProps,
    chp: &CharProps,
    characters: bool,
    paragraph: bool,
) -> String {
    let mut parts: Vec<String> = Vec::new();
    let (bp, bc) = match base {
        Some(b) => {
            let s = doc.styles.get(b);
            (s.pap.clone(), s.chp)
        }
        None => (ParaProps::default(), CharProps::default()),
    };
    character_parts(doc, &bc, chp, base.is_none(), &mut parts);
    let character_count = parts.len();
    if paragraph {
        paragraph_parts(pap, &bp, base.is_none(), &mut parts);
    }
    if !paragraph {
        parts.truncate(character_count);
    }
    if !characters {
        parts.drain(..character_count);
    }
    let body = parts.join(", ");
    match base {
        Some(b) => {
            let name = doc.styles.get(b).display_name();
            if body.is_empty() {
                name
            } else {
                format!("{name} + {body}")
            }
        }
        None => body,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> DocView {
        let mut v = DocView::new(Document::new(), "Untitled1".into());
        v.type_text("Hello");
        v
    }

    /// A document with a "Loud" style (bold, based on Normal) and a "Quiet"
    /// style that is based on Loud and followed by Loud.
    fn styled() -> Document {
        let mut doc = Document::new();
        let loud = doc.add_style(
            "Loud",
            0,
            None,
            doc.styles.get(0).pap.clone(),
            CharProps {
                bold: true,
                ..doc.styles.get(0).chp
            },
        );
        doc.add_style(
            "Quiet",
            loud,
            Some(loud),
            doc.styles.get(0).pap.clone(),
            doc.styles.get(0).chp,
        );
        doc
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_style_editor_uses_native_controls() {
        let (d, _) = editor(&view(), &[], None);
        assert!(crate::mac_dialog::supported(&d));
    }

    #[test]
    fn clear_formatting_goes_back_to_plain_normal_and_undoes_in_one_step() {
        let mut v = DocView::new(styled(), "Untitled1".into());
        v.type_text("Hello");
        let loud = v.doc.styles.find("Loud").unwrap();
        v.set_style(loud);
        v.set_selection(quill_core::Selection {
            anchor: quill_core::Position::new(0, 0),
            focus: quill_core::Position::new(0, 5),
        });
        v.format_chars("Italic", |c| c.italic = true);
        v.doc.begin("t", v.sel);
        v.doc
            .format_paras(quill_core::StoryId::Main, 0, 0, |p| p.left = 720);
        v.doc.commit(v.sel);
        assert!(v.current_chp().bold && v.current_chp().italic);
        v.clear_formatting();
        assert_eq!(v.current_pap().style, 0);
        assert_eq!(v.current_pap().left, 0);
        let c = v.doc.main.paras[0].chp_of_char(0);
        assert!(!c.bold && !c.italic);
        assert_eq!(c.character_style, 0);
        assert_eq!(v.doc.main.paras[0].text, "Hello");
        v.doc.undo();
        assert_eq!(v.doc.main.paras[0].pap.style, loud);
        assert_eq!(v.doc.main.paras[0].pap.left, 720);
        assert!(v.doc.main.paras[0].chp_of_char(0).italic);
    }

    #[test]
    fn the_lists_clear_formatting_buttons_work_on_paragraphs_and_on_text() {
        let mut v = DocView::new(styled(), "Untitled1".into());
        v.type_text("Hello World");
        let loud = v.doc.styles.find("Loud").unwrap();
        v.set_style(loud);
        v.doc.begin("t", v.sel);
        v.doc
            .format_paras(quill_core::StoryId::Main, 0, 0, |p| p.left = 720);
        v.doc.commit(v.sel);
        let select = |v: &mut DocView, end: usize| {
            v.set_selection(quill_core::Selection {
                anchor: quill_core::Position::new(0, 0),
                focus: quill_core::Position::new(0, end),
            })
        };
        select(&mut v, 11);
        v.format_chars("Italic", |c| c.italic = true);
        select(&mut v, 5);
        // Character Styles: only the selected text loses what was set by
        // hand. It goes back to the paragraph's style, which is bold here.
        let mut c = crate::character_style_dialog::dialog(&v);
        crate::character_style_dialog::button(&mut c, &mut v, "clear");
        assert!(!v.doc.main.paras[0].chp_of_char(0).italic);
        assert!(v.doc.main.paras[0].chp_of_char(0).bold);
        assert!(
            v.doc.main.paras[0].chp_of_char(8).italic,
            "other text is left"
        );
        assert_eq!(v.doc.main.paras[0].pap.style, loud);
        assert_eq!(v.doc.main.paras[0].pap.left, 720);
        // Stylesheet: the whole paragraph goes back to plain Normal.
        let (mut d, mut st) = list(&v);
        list_button(&mut st, &mut d, &mut v, "clear");
        assert_eq!(v.current_pap().style, 0);
        assert_eq!(v.current_pap().left, 0);
        assert!(!v.doc.main.paras[0].chp_of_char(8).bold);
        assert!(!v.doc.main.paras[0].chp_of_char(8).italic);
    }

    #[test]
    fn the_list_has_the_same_buttons_as_character_styles() {
        let v = view();
        let (d, _) = list(&v);
        let c = crate::character_style_dialog::dialog(&v);
        for id in [
            "list",
            "new",
            "delete",
            "edit",
            "duplicate",
            "apply",
            "remove",
            "update",
            "clear",
            "ok",
        ] {
            let a = d.items.iter().find(|i| i.id == id).expect(id);
            let b = c.items.iter().find(|i| i.id == id).expect(id);
            assert_eq!(a.label, b.label, "{id}");
            assert_eq!(a.rect.x, b.rect.x, "{id}");
            assert_eq!(a.rect.w, b.rect.w, "{id}");
        }
    }

    #[test]
    fn this_document_agrees_with_the_palette_about_styles_outside_main_text() {
        let mut doc = Document::new();
        let header = doc.styles.find("header").unwrap();
        let props = doc.styles.get(0).chp;
        doc.insert_plain(
            StoryId::FirstHeader,
            quill_core::Position::new(0, 0),
            "Title",
            props,
        );
        doc.apply_style(StoryId::FirstHeader, 0, 0, header);
        let view = DocView::new(doc, "Untitled1".into());

        let (_, mut st) = list(&view);
        st.tab = Tab::Paragraph;
        let dialog = list_rows(&view, &st);
        let palette: Vec<_> = palette::entries(&view.doc, Tab::Paragraph, false)
            .into_iter()
            .filter(|entry| matches!(entry, Entry::Paragraph(_)))
            .collect();

        assert!(dialog.contains(&Entry::Paragraph(header)));
        assert_eq!(dialog, palette);
    }

    #[test]
    fn update_to_selection_redefines_only_when_the_selection_differs() {
        let mut v = view();
        let id = v.doc.add_style(
            "Loud",
            0,
            None,
            v.current_pap().clone(),
            v.doc.styles.get(0).chp,
        );
        // The selection already looks like it: nothing to do.
        assert!(!update(&mut v, id));
        v.format_chars("Bold", |c| c.bold = true);
        assert!(update(&mut v, id));
        assert!(v.doc.styles.get(id).chp.bold);
        v.doc.undo();
        assert!(!v.doc.styles.get(id).chp.bold);
    }

    #[test]
    fn list_buttons_duplicate_apply_and_remove() {
        let mut v = DocView::new(styled(), "Untitled1".into());
        v.type_text("Hello");
        let (mut d, mut st) = list(&v);
        let loud = v.doc.styles.find("Loud").unwrap();
        refresh_list(&mut st, &mut d, &v, Some(Entry::Paragraph(loud)));
        list_button(&mut st, &mut d, &mut v, "apply");
        assert_eq!(v.current_pap().style, loud);
        list_button(&mut st, &mut d, &mut v, "remove");
        assert_eq!(v.current_pap().style, 0);
        list_button(&mut st, &mut d, &mut v, "duplicate");
        let copy = v.doc.styles.find("Loud copy").expect("the copy");
        assert_eq!(list_selected(&st, &d), Some(Entry::Paragraph(copy)));
    }

    #[test]
    fn the_editor_opens_on_the_style_it_was_given() {
        let v = view();
        let (d, st) = editor(&v, &[], Some(0));
        assert!(
            !d.items
                .iter()
                .any(|item| matches!(item.kind, crate::dialog::Kind::Custom))
        );
        assert_eq!(st.entries[0], None);
        assert_eq!(editing(&st), Some(0));
        assert_eq!(d.field_text("name"), "Normal");
        assert_eq!(d.title, "Paragraph Style: Normal");
        assert!(
            d.items
                .iter()
                .find(|item| item.id == "desc0")
                .is_some_and(|item| !item.label.is_empty())
        );
        // It edits one style: no list of its own and no Delete.
        assert!(!d.items.iter().any(|i| matches!(i.id, "list" | "delete")));
    }

    #[test]
    fn defines_and_applies_a_new_style_from_the_selection() {
        let mut v = view();
        v.format_chars("Bold", |c| c.bold = true);
        let (mut d, mut st) = editor(&v, &[], None);
        assert_eq!(d.title, "New Paragraph Style");
        // A new style needs a name before OK can save it.
        assert!(!save(&mut st, &mut d, &mut v));
        d.set_field("name", "Loud");
        assert!(apply(&mut st, &mut d, &mut v));
        let id = v.doc.styles.find("Loud").unwrap();
        assert_eq!(v.current_pap().style, id);
        assert_eq!(editing(&st), Some(id));
        assert_eq!(d.title, "Paragraph Style: Loud");
        // Undo takes the style away again.
        v.doc.undo();
        v.doc.undo();
        assert!(v.doc.styles.find("Loud").is_none());
    }

    #[test]
    fn the_list_shows_the_documents_styles_or_all_of_them() {
        let v = view();
        let (mut d, mut st) = list(&v);
        assert_eq!(d.title, "Stylesheet");
        let few = st.rows.len();
        assert_eq!(
            list_selected(&st, &d),
            Some(Entry::Paragraph(0)),
            "on Normal"
        );
        // Normal cannot be deleted, but can be edited.
        assert!(d.is_enabled("edit"));
        assert!(!d.is_enabled("delete"));
        d.set_on("allstyles", true);
        d.set_on("docstyles", false);
        list_changed(&mut st, &mut d, &v, "allstyles");
        assert!(st.rows.len() > few + 20);
        assert_eq!(
            list_selected(&st, &d),
            Some(Entry::Paragraph(0)),
            "still on Normal"
        );
    }

    #[test]
    fn the_list_shows_paragraph_and_character_styles_with_their_symbols() {
        let mut v = view();
        let (mut d, mut st) = list(&v);
        assert!(st.rows.iter().any(|e| matches!(e, Entry::Paragraph(_))));
        assert!(st.rows.iter().any(|e| matches!(e, Entry::Character(1..))));
        let names: Vec<&str> = match d.items.iter().find(|i| i.id == "list").map(|i| &i.kind) {
            Some(crate::dialog::Kind::List { rows, .. }) => {
                rows.iter().map(String::as_str).collect()
            }
            _ => Vec::new(),
        };
        assert!(names.iter().any(|n| n.starts_with("\u{b6}  ")));
        assert!(names.iter().any(|n| n.starts_with("A  ")));
        // The kind selector narrows the list to one kind.
        d.set_selected("kinds", 2);
        list_changed(&mut st, &mut d, &v, "kinds");
        assert!(st.rows.iter().all(|e| matches!(e, Entry::Character(_))));
        d.set_selected("kinds", 1);
        list_changed(&mut st, &mut d, &v, "kinds");
        assert!(st.rows.iter().all(|e| matches!(e, Entry::Paragraph(_))));
        // A character style can be applied from the list.
        d.set_selected("kinds", 2);
        list_changed(&mut st, &mut d, &v, "kinds");
        let first = st.rows[0];
        let Entry::Character(id) = first else {
            panic!()
        };
        list_button(&mut st, &mut d, &mut v, "apply");
        assert_eq!(v.current_chp().character_style, id);
    }

    #[test]
    fn deleting_a_style_in_use_asks_what_its_paragraphs_become() {
        let mut v = view();
        let pap = v.current_pap().clone();
        let chp = v.current_chp();
        let a = v.doc.add_style("Alpha", 0, None, pap.clone(), chp);
        let b = v.doc.add_style("Beta", 0, None, pap, chp);
        // Not in use: it goes at once.
        assert!(delete_from_list(&mut v, b).is_none());
        assert!(v.doc.styles.find("Beta").is_none());
        let b = v
            .doc
            .add_style("Beta", 0, None, v.current_pap().clone(), chp);
        v.set_style(a);
        let (mut d, choices) = delete_from_list(&mut v, a).expect("asks");
        assert!(v.doc.styles.find("Alpha").is_some(), "nothing goes yet");
        assert_eq!(d.options("replacement")[0], "No Style (Normal)");
        assert!(!choices.contains(&a) && !choices.contains(&0));
        let k = choices.iter().position(|&c| c == b).unwrap();
        d.set_selected("replacement", k + 1);
        delete_question_ok(a, &choices, &d, &mut v);
        let beta = v.doc.styles.find("Beta").unwrap();
        assert_eq!(v.current_pap().style, beta);
        assert!(v.doc.styles.find("Alpha").is_none());
        // Undo brings it back, and No Style gives Normal.
        v.doc.undo();
        let a = v.doc.styles.find("Alpha").unwrap();
        assert_eq!(v.current_pap().style, a);
        let (d, choices) = delete_from_list(&mut v, a).expect("asks");
        delete_question_ok(a, &choices, &d, &mut v);
        assert_eq!(v.current_pap().style, 0);
    }

    #[test]
    fn reapplying_asks_only_when_the_paragraph_was_reformatted() {
        let mut v = view();
        assert!(reapply(&v, 0).is_none());
        v.exec(
            crate::commands::Cmd::AlignCenter,
            false,
            &mut crate::docview::Clipboard::new(),
        );
        let mut d = reapply(&v, 0).expect("asks");
        assert!(reapply_ok(0, &d, &mut v));
        assert_eq!(
            v.doc.styles.get(0).pap.align,
            quill_core::props::Align::Center
        );
        // And the other way: put the paragraph back.
        v.exec(
            crate::commands::Cmd::AlignRight,
            false,
            &mut crate::docview::Clipboard::new(),
        );
        d = reapply(&v, 0).expect("asks");
        d.set_on("redefine", false);
        d.set_on("return", true);
        assert!(reapply_ok(0, &d, &mut v));
        assert_eq!(v.current_pap().align, quill_core::props::Align::Center);
    }

    #[test]
    fn describes_differences_from_the_base_style() {
        let d = Document::new();
        let h1 = d.styles.find("heading 1").unwrap();
        let s = d.styles.get(h1);
        let text = describe(&d, s.based_on, &s.pap, &s.chp);
        assert!(text.starts_with("Normal + "), "{text}");
        // Headings use the default document font, so it is no difference.
        assert!(!text.contains("Font:"), "{text}");
        assert!(text.contains("Bold"), "{text}");
        let n = d.styles.get(0);
        assert_eq!(
            describe(&d, None, &n.pap, &n.chp),
            format!("Font: {} 12 Point, Flush Left", quill_core::default_font())
        );
    }
}
