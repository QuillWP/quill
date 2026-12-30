//! The original's dialogs, built on the dialog toolkit. Layouts follow the
//! original's own.
//!
//! Each dialog remembers the formatting it started from; OK and Apply
//! change only what the user changed, so a selection with mixed formats
//! keeps its mix in every property the dialog was not asked to touch.

use crate::border_dialog::{self, BorderState};
use crate::page_dialogs;
use quill_base::canvas::{Canvas, Label, Rect};
use quill_base::commands::Cmd;
use quill_base::units;
use quill_core::props::{
    Align, CharProps, LineSpacing, ParaProps, Rgb, Script, TabAlign, TabLeader, TabStop, Twips,
    Underline, highlight_choices,
};
use quill_view::docview::DocView;
use quill_widgets::dialog::{Dialog, Heading};

/// Which dialog is open, and what it started from.
#[derive(Clone, Debug)]
pub enum Which {
    /// Its editor, for one color.
    EditColor(quill_widgets::palette::EditState),
    /// Pick a replacement for a document color before deleting it.
    ReplaceColor {
        old: Rgb,
        anchor: &'static str,
    },
    /// Edit a Settings color by its index, or add one when None.
    SavedColor(Option<usize>),
    /// Paste Special, and the forms it offers.
    PasteSpecial(Vec<quill_view::docview::Form>),
    Character(CharProps),
    Paragraph(ParaProps),
    /// Paragraph formatting staged inside the Style dialog.
    StyleParagraph(ParaProps),
    StyleNumbering(Vec<Option<crate::list_dialog::StyleList>>),
    /// The character style editor for style `id`, or a new style when None.
    CharacterStyleEdit(Option<u16>),
    SummaryInfo,
    /// The tabs as they were, the dialog's working copy (shown on the
    /// ruler while it is open), and the tab being edited.
    Tabs {
        base: Vec<TabStop>,
        tabs: Vec<TabStop>,
        selected: Option<Twips>,
    },
    Border(BorderState),
    InsertTable(crate::table_dialogs::InsertState),
    /// Why the last OK or Apply did nothing, to tell the person.
    TableProperties(crate::table_properties::PropsState),
    /// A margins dialog over Table Properties, which takes its OK.
    TableOptions(crate::table_properties::OptionsFor),
    TableLayout,
    PageSetup,
    #[cfg(any(test, target_os = "linux"))]
    Print,
    Document,
    Section,
    /// The style editor, from the Stylesheet list or the Stylesheet palette.
    Style(crate::style_dialog::StyleState),
    /// Format > Stylesheet: the list of styles.
    ParagraphStyles(crate::style_dialog::ListState),
    /// Deleting a style that is in use: what its paragraphs become.
    DeleteStyle {
        id: quill_core::props::StyleId,
        choices: Vec<quill_core::props::StyleId>,
    },
    /// Redefine or reapply a style chosen for a reformatted paragraph.
    Reapply(quill_core::props::StyleId),
    /// The panel showing, and the fonts for the Default Font panel.
    Preferences {
        panel: usize,
        families: Vec<quill_layout::FontFamilyInfo>,
        original: Box<quill_base::settings::Settings>,
        draft: Box<quill_base::settings::Settings>,
        /// Reset List was chosen: Save forgets the Ignore All words, which
        /// are the session's and not a setting.
        reset_ignored: bool,
    },
    Find(crate::find_dialog::FindState),
    GoTo,
    Grep(crate::advanced_dialog::GrepState),
    /// Regex Search; true while the Replace part is showing.
    RegexSearch(bool),
    /// The command of the script Replace Next is at.
    Sed(usize),
    ChangeCase,
    ReviewChanges,
    Footnote,
    Hyperlink(crate::link_dialog::LinkState),
    /// The picture's size and crop.
    Picture(crate::picture_dialog::PictureState),
    /// The description, caption and link of the picture at a place.
    PictureText((quill_core::Position, quill_core::Picture)),
    /// A page of Replace Missing Fonts.
    ReplaceFonts(crate::replace_fonts::ReplaceState),
    Renumber,
    SetNumberingValue,
    /// Format > Bullets and Numbering.
    Lists(crate::list_dialog::ListDialogState),
    /// Its Customize, for the list at the caret.
    CustomizeList(crate::list_dialog::CustomizeState),
    ListLabelFont(CharProps),
    /// The clipboard's text.
    Clipboard(String),
    Alert(Alert),
    Frame,
    DropCap,
    Columns,
    PageBorders(crate::page_border_dialog::PageBorderState),
    Toc,
    /// Insert Citation, or Edit Citation on one in the text.
    Citation(crate::source_dialogs::CitationState),
    ManageSources,
    SourceEditor(crate::source_dialogs::SourceEdit),
    Bibliography,
    /// Waiting for Zotero, which has its own windows open.
    #[cfg(not(target_os = "wasi"))]
    Zotero,
    Index,
    LineNumbers,
    Spelling(crate::lang_dialogs::SpellState),
    PrintMerge,
    PrintMergeAsk(
        Box<crate::merge_dialogs::Session>,
        quill_core::merge::AskRequest,
    ),
    MergeHelper(Vec<String>),
    Hyphenation(crate::lang_dialogs::HyphState),
    #[cfg(target_os = "macos")]
    Grammar(crate::lang_dialogs::GrammarState),
    #[cfg(not(target_os = "macos"))]
    Thesaurus(crate::lang_dialogs::ThesState),
}

/// What an alert is about.
#[derive(Clone, Debug)]
pub enum Alert {
    /// Just a message with OK.
    Info,
    /// Find reached the end: OK goes on from the other end.
    ContinueSearch(Box<quill_view::docview::search::Search>),
    /// Delete a color text uses: OK keeps that text's color, Replace…
    /// asks for another.
    DeleteColor(quill_core::props::Rgb, &'static str),
    /// Picture Metadata's OK would take a description away (Decorative):
    /// OK puts the picture at this position as it was edited.
    DropDescription(quill_core::Position, Box<quill_core::Picture>),
    /// The Hyperlink dialog, which is under the alert, has a new address that
    /// is not secure: OK makes the link.
    NotSecure,
    /// A command needs Zotero, which is closed: OK opens it.
    #[cfg(not(target_os = "wasi"))]
    OpenZotero(crate::zotero_launch::Installed),
}

/// Use as Default in the Document or Section dialog: make the dialog's
/// settings the defaults for new documents, and apply them here too.
/// False if a field is bad.
pub fn use_as_default(which: &mut Which, d: &mut Dialog, view: &mut DocView) -> bool {
    match which {
        Which::Document => {
            let Some(mut p) = page_dialogs::document_defaults(d, view) else {
                return false;
            };
            // What belongs to this file (its view, window and template
            // flag, and what Word keeps in it) is not a default for new
            // documents.
            p.view = None;
            p.window = None;
            p.template = false;
            p.word = 0;
            quill_base::settings::update(|s| s.document = p);
        }
        Which::Section => {
            let Some(mut p) = page_dialogs::section_defaults(d, view) else {
                return false;
            };
            p.word = 0;
            quill_base::settings::update(|s| s.section = p);
        }
        _ => return false,
    }
    apply(which, d, view)
}

/// Draw a dialog's custom items.
pub fn draw_custom(which: &Which, id: &str, r: Rect, c: &mut Canvas, label: &mut Label) {
    if id == "alert_icon" {
        draw_note_icon(r, c);
        return;
    }
    if let Which::Lists(st) = which {
        crate::list_dialog::draw(st, id, r, c, label);
    }
    if let Which::CustomizeList(st) = which {
        crate::list_dialog::draw_customize(st, id, r, c, label);
    }
}

/// The note icon of an alert: a page with lines of text, as the original's.
fn draw_note_icon(r: Rect, c: &mut Canvas) {
    use quill_base::canvas::color;
    let page = Rect::new(r.x + 4.0, r.y, 24.0, 30.0);
    c.fill(page, color::WHITE);
    c.frame(page, color::BLACK);
    for k in 0..6 {
        let y = page.y + 6.0 + 4.0 * k as f32;
        c.hline(page.x + 4.0, page.right() - 4.0, y, color::GRAY_DARK);
    }
}

/// A checkbox, radio button, popup or field changed.
pub fn changed(which: &mut Which, d: &mut Dialog, view: &DocView, id: &str) {
    match which {
        Which::Lists(st) => crate::list_dialog::tab_changed(d, st, id),
        Which::CustomizeList(st) => crate::list_dialog::customize_changed(d, st, id),
        Which::Style(st) => crate::style_dialog::changed(st, d, view, id),
        Which::ParagraphStyles(st) => crate::style_dialog::list_changed(st, d, view, id),
        Which::Character(_) => character_changed(d, id),
        Which::Border(st) if id == "applyto" => border_dialog::target_changed(st, d, view),
        Which::Border(st) if border_dialog::is_line(id) => border_dialog::line_toggled(st, d, id),
        Which::Border(st) => border_dialog::changed(st, d, id),
        Which::Document if id == "mirror" => page_dialogs::mirror_toggled(d, &view.doc.props),
        Which::Document if matches!(id, "paper" | "paper_w" | "paper_h") => {
            let wide = view.doc.props.page_width > view.doc.props.page_height;
            page_dialogs::paper_changed(d, id, wide, quill_base::settings::with(|s| s.unit))
        }
        Which::PageSetup if matches!(id, "paper" | "paper_w" | "paper_h" | "tall" | "wide") => {
            let id = if matches!(id, "tall" | "wide") {
                "paper"
            } else {
                id
            };
            {
                let wide = d.is_on("wide");
                page_dialogs::paper_changed(d, id, wide, quill_base::settings::with(|s| s.unit))
            }
        }
        Which::Columns => page_dialogs::columns_changed(d, id),
        Which::PageBorders(_) => crate::page_border_dialog::changed(d, id),
        Which::Section if id == "margin_numbers" => page_dialogs::margin_numbers_changed(d),
        Which::Section if id == "section_margins" => page_dialogs::section_margins_changed(d),
        Which::Toc | Which::Index => crate::contents_dialogs::level_changed(d, id),
        Which::SourceEditor(_) if id == "kind" => crate::source_dialogs::kind_changed(d),
        Which::Citation(st) if id == "search" => crate::source_dialogs::search_changed(st, d, view),
        #[cfg(any(test, target_os = "linux"))]
        Which::Print => page_dialogs::print_changed(d, id),
        Which::InsertTable(_) => crate::table_dialogs::insert_changed(view, d, id),
        Which::TableLayout => crate::table_dialogs::table_layout_changed(d),
        Which::Preferences {
            panel,
            families,
            draft,
            reset_ignored,
            ..
        } => {
            if crate::prefs_dialog::is_source_item(id) {
                // A row chosen or the checkbox in Font Sources.
                crate::prefs_dialog::changed_in(*panel, d, id, draft);
                crate::prefs_dialog::font_sources_event(id, d, draft);
            } else if id == "panel" {
                crate::prefs_dialog::changed_in(*panel, d, id, draft);
                let selected = d.list_selected("panel").unwrap_or(*panel);
                if selected != *panel {
                    *panel = selected;
                    crate::prefs_dialog::rebuild(d, selected, families, draft, *reset_ignored);
                }
            } else if id == "style" {
                crate::prefs_dialog::changed_in(*panel, d, id, draft);
                crate::prefs_dialog::style_changed(families, d, draft);
            } else if id == "font" {
                // The Style pop-up lists the new family's faces.
                crate::prefs_dialog::changed_in(*panel, d, id, draft);
                crate::prefs_dialog::font_changed(families, draft);
                crate::prefs_dialog::rebuild(d, *panel, families, draft, *reset_ignored);
            } else {
                crate::prefs_dialog::changed_in(*panel, d, id, draft);
            }
        }
        _ => {}
    }
}

/// The Type choices. Decimal lines up on the character in the box under
/// it (`dec`), which is open only while Decimal is chosen, as in
/// LibreOffice. Bar is Word's, which LibreOffice lacks.
const TAB_TYPES: [(&str, &str, TabAlign); 5] = [
    ("t_left", "Left", TabAlign::Left),
    ("t_right", "Right", TabAlign::Right),
    ("t_center", "Center", TabAlign::Center),
    ("t_bar", "Bar", TabAlign::Bar),
    ("t_decimal", "Decimal", TabAlign::Decimal),
];

/// The Fill Character choices: Word's three leaders, shown as they look,
/// then any one character in the box beside Character (`fill`), open
/// only while Character is chosen.
const FILLS: [(&str, &str, TabLeader); 4] = [
    ("f_none", "None", TabLeader::None),
    ("f_dots", "........", TabLeader::Dots),
    ("f_dashes", "--------", TabLeader::Dashes),
    ("f_line", "________", TabLeader::Underline),
];

/// The Tabs dialog, laid out as LibreOffice's: Position with the
/// paragraph's tab stops listed under it, Type, Fill Character, and New,
/// Delete All and Delete. The tab at `selected` (a position) is chosen if
/// there is one, else the first.
pub fn tabs(view: &DocView, selected: Option<Twips>) -> (Dialog, Which) {
    let tabs = view.current_pap().tabs.clone();
    let row = selected
        .and_then(|p| tabs.iter().position(|t| t.pos == p))
        .or((!tabs.is_empty()).then_some(0));
    let mut d = Dialog::new("Tabs", 560.0, 236.0);

    d.heading("Position", Heading::Section, 16.0, 12.0, 120.0);
    d.field("pos", "", 16.0, 36.0, 120.0);
    let list = Rect::new(16.0, 66.0, 120.0, 112.0);
    d.list("tabs", tab_rows(&tabs), row.unwrap_or(0), list, None);

    d.heading("Type", Heading::Section, 160.0, 12.0, 120.0);
    for (k, (id, label, _)) in TAB_TYPES.into_iter().enumerate() {
        d.radio(id, label, 160.0, 36.0 + 22.0 * k as f32, 1, k == 0);
    }
    d.text("Character", 178.0, 152.0);
    d.field("dec", ".", 250.0, 148.0, 32.0);

    d.heading("Fill Character", Heading::Section, 304.0, 12.0, 130.0);
    for (k, (id, label, _)) in FILLS.into_iter().enumerate() {
        d.radio(id, label, 304.0, 36.0 + 22.0 * k as f32, 2, k == 0);
    }
    d.radio("f_char", "Character", 304.0, 124.0, 2, false);
    d.field("fill", "", 396.0, 122.0, 32.0);

    d.button("new", "New", 452.0, 34.0, 92.0, false);
    d.button("deleteall", "Delete All", 452.0, 66.0, 92.0, false);
    d.button("delete", "Delete", 452.0, 98.0, 92.0, false);
    d.action_buttons(&[("cancel", "Cancel", 60.0, false), ("ok", "OK", 60.0, true)]);
    show_tab(&mut d, &row.map_or_else(TabStop::default, |r| tabs[r]));
    if row.is_none() {
        d.set_field("pos", "");
    }
    d.focus("pos");
    let mut which = Which::Tabs {
        base: tabs.clone(),
        selected: row.map(|r| tabs[r].pos),
        tabs,
    };
    sync_tab_buttons(&mut which, &mut d);
    (d, which)
}

/// The list's rows: each tab stop's position.
fn tab_rows(tabs: &[TabStop]) -> Vec<String> {
    tabs.iter().map(|t| units::length(t.pos)).collect()
}

/// Show a tab's settings in the dialog, as choosing it in the list or
/// clicking it on the ruler does.
fn show_tab(d: &mut Dialog, t: &TabStop) {
    d.set_field("pos", &units::length(t.pos));
    for (id, _, align) in TAB_TYPES {
        d.set_on(id, align == t.align);
    }
    d.set_field("dec", &t.on.to_string());
    for (id, _, leader) in FILLS {
        d.set_on(id, leader == t.leader);
    }
    let own = match t.leader {
        TabLeader::Char(c) => Some(c),
        _ => None,
    };
    d.set_on("f_char", own.is_some());
    d.set_field("fill", &own.map(String::from).unwrap_or_default());
    sync_tab_fields(d);
}

/// The Decimal and fill Character boxes are open only while their
/// choice is.
fn sync_tab_fields(d: &mut Dialog) {
    let decimal = d.is_on("t_decimal");
    d.enable("dec", decimal);
    let own = d.is_on("f_char");
    d.enable("fill", own);
}

/// New only for a position not in the list yet, Delete only with a tab
/// chosen, Delete All only with tabs to delete.
fn sync_tab_buttons(which: &mut Which, d: &mut Dialog) {
    let Which::Tabs { tabs, selected, .. } = which else {
        return;
    };
    let fresh = tab_pos(d, *selected).is_some_and(|p| p >= 0 && tabs.iter().all(|t| t.pos != p));
    d.enable("new", fresh);
    d.enable("delete", selected.is_some());
    d.enable("deleteall", !tabs.is_empty());
}

/// The tab the dialog's Position, Type and Fill Character describe.
/// `old` is the chosen tab: its position stays exact while its field is
/// unedited, and its characters stay while their boxes are closed or
/// empty.
fn tab_from(d: &Dialog, old: Option<TabStop>) -> Option<TabStop> {
    if d.field_text("pos").trim().is_empty() {
        return None;
    }
    let pos = tab_pos(d, old.map(|t| t.pos)).filter(|&p| p >= 0)?;
    let align = TAB_TYPES
        .iter()
        .find(|(id, _, _)| d.is_on(id))
        .map_or(TabAlign::Left, |t| t.2);
    // As LibreOffice: the first character typed, not a space or control
    // character.
    let first = |id: &str| {
        d.field_text(id)
            .chars()
            .find(|c| !c.is_whitespace() && !c.is_control())
    };
    let kept_on = old.map_or(TabStop::POINT, |t| t.on);
    let on = match align {
        TabAlign::Decimal => first("dec").unwrap_or(kept_on),
        _ => kept_on,
    };
    let leader = match FILLS.iter().find(|(id, _, _)| d.is_on(id)) {
        Some(f) => f.2,
        None => match (first("fill"), old.map(|t| t.leader)) {
            (Some(c), _) => TabLeader::from_char(c),
            (None, Some(l @ TabLeader::Char(_))) => l,
            (None, _) => TabLeader::None,
        },
    };
    Some(TabStop {
        pos,
        align,
        leader,
        on,
    })
}

/// The Position field, as the chosen tab's exact position while it is
/// unedited.
fn tab_pos(d: &Dialog, selected: Option<Twips>) -> Option<Twips> {
    let text = d.field_text("pos");
    match selected {
        Some(old) => units::parse_length_from(&text, old),
        None => units::parse_length(&text),
    }
}

/// Add `t` to the list, replacing a tab at its position, and choose it.
fn put_tab(tabs: &mut Vec<TabStop>, t: TabStop) -> usize {
    tabs.retain(|x| x.pos != t.pos);
    let at = tabs.partition_point(|x| x.pos < t.pos);
    tabs.insert(at, t);
    at
}

/// Choose the tab at `pos` in an open Tabs dialog, as clicking it on the
/// ruler does.
pub fn choose_tab(which: &mut Which, d: &mut Dialog, pos: Twips) {
    if let Which::Tabs { tabs, selected, .. } = which
        && let Some(row) = tabs.iter().position(|t| t.pos == pos)
    {
        *selected = Some(pos);
        d.set_rows("tabs", tab_rows(tabs), row);
        show_tab(d, &tabs[row]);
    }
    sync_tab_buttons(which, d);
}

/// Something changed in the Tabs dialog. Choosing a row shows that tab;
/// New adds the tab the dialog describes; Delete and Delete All remove
/// tabs; a new Type, Decimal character or Fill Character changes the
/// chosen tab at once, as in LibreOffice, unless Position names another
/// place, which New or OK will add.
pub fn tabs_event(which: &mut Which, d: &mut Dialog, id: &str) {
    let Which::Tabs { tabs, selected, .. } = which else {
        return;
    };
    let old = selected
        .and_then(|p| tabs.iter().find(|t| t.pos == p))
        .copied();
    match id {
        "tabs" => {
            if let Some(t) = d.list_selected("tabs").and_then(|r| tabs.get(r)).copied() {
                *selected = Some(t.pos);
                show_tab(d, &t);
            }
        }
        "new" => {
            if let Some(t) = tab_from(d, old)
                && tabs.iter().all(|x| x.pos != t.pos)
            {
                let at = put_tab(tabs, t);
                *selected = Some(t.pos);
                d.set_rows("tabs", tab_rows(tabs), at);
            }
        }
        "delete" => {
            if let Some(at) = old.and_then(|o| tabs.iter().position(|t| t.pos == o.pos)) {
                tabs.remove(at);
                let next = at.min(tabs.len().saturating_sub(1));
                d.set_rows("tabs", tab_rows(tabs), next);
                *selected = tabs.get(next).map(|t| t.pos);
                match tabs.get(next) {
                    Some(t) => show_tab(d, &t.clone()),
                    None => d.set_field("pos", ""),
                }
            }
        }
        "deleteall" => {
            tabs.clear();
            *selected = None;
            d.set_rows("tabs", Vec::new(), 0);
            d.set_field("pos", "");
        }
        "pos" => {}
        _ => {
            sync_tab_fields(d);
            if let Some(old) = old
                && tab_pos(d, Some(old.pos)) == Some(old.pos)
                && let Some(t) = tab_from(d, Some(old))
            {
                put_tab(tabs, t);
            }
        }
    }
    sync_tab_buttons(which, d);
}

const UNDERLINES: [&str; 5] = ["None", "Single", "Word", "Double", "Dotted"];

fn underline_index(u: Underline) -> usize {
    match u {
        Underline::None => 0,
        Underline::Single => 1,
        Underline::Word => 2,
        Underline::Double => 3,
        Underline::Dotted => 4,
    }
}

pub(crate) const UNDERLINE_KINDS: [Underline; 5] = [
    Underline::None,
    Underline::Single,
    Underline::Word,
    Underline::Double,
    Underline::Dotted,
];

/// Format > Character (⌘D). Its color is a box that pops out the color
/// palette, on every platform.
pub fn character(
    view: &DocView,
    font_families: &[quill_layout::FontFamilyInfo],
) -> (Dialog, Which) {
    build_character(view, font_families)
}

/// The Character dialog's controls, from (`ox`, `oy`): the style editor
/// shows the same ones for a style's manual formatting. They show the
/// text formatting `view` has at its selection.
pub fn add_character_controls(
    d: &mut Dialog,
    view: &DocView,
    font_families: &[quill_layout::FontFamilyInfo],
    ox: f32,
    oy: f32,
) {
    let first = d.items.len();
    let c = view.current_chp();
    let current = view.doc.font_name(c.font).to_string();
    let mut families = font_families.to_vec();
    if !families.iter().any(|f| f.has_font(&current)) {
        families.insert(0, quill_layout::FontFamilyInfo::missing(&current));
    }
    // The family the font is, or has as one of its faces ("Avenir Light"
    // is a face of Avenir); the pop-up reads as that face's font name.
    let sel = families
        .iter()
        .position(|f| f.has_font(&current))
        .unwrap_or(0);
    d.text("Font:", 12.0, 8.0);
    d.font_popup("font", &families, sel, 12.0, 26.0, 200.0);
    d.set_font_name("font", sel, &current);
    d.text("Size:", 228.0, 8.0);
    d.field("size", &crate::bars::format_size(c.size), 228.0, 26.0, 52.0);
    d.text("Underline:", 12.0, 56.0);
    d.popup(
        "underline",
        &UNDERLINES,
        underline_index(c.underline),
        12.0,
        74.0,
        100.0,
    );
    d.text("Color:", 124.0, 56.0);
    d.swatch_button("color", 124.0, 74.0, 44.0, 22.0, c.color.0);
    d.text_as("color_hex", &quill_base::units::hex(c.color), 174.0, 78.0);
    d.text("Highlight:", 276.0, 56.0);
    let (names, at) = highlight_options(c.highlight);
    d.popup("highlight", &names, at, 276.0, 74.0, 96.0);

    d.group("Style", 12.0, 104.0, 128.0, 152.0);
    let styles = [
        ("bold", "Bold", c.bold),
        ("italic", "Italic", c.italic),
        ("strike", "Strikethrough", c.strike),
        ("smallcaps", "Small Caps", c.small_caps),
        ("allcaps", "All Caps", c.all_caps),
        ("hidden", "Hidden", c.hidden),
    ];
    for (k, (id, label, on)) in styles.into_iter().enumerate() {
        d.check(id, label, 20.0, 122.0 + 16.0 * k as f32, on);
    }

    d.group("Position", 150.0, 104.0, 222.0, 74.0);
    d.radio(
        "pos_normal",
        "Normal",
        158.0,
        122.0,
        1,
        c.script == Script::None,
    );
    d.radio(
        "pos_super",
        "Superscript",
        158.0,
        140.0,
        1,
        c.script == Script::Super,
    );
    d.radio(
        "pos_sub",
        "Subscript",
        158.0,
        158.0,
        1,
        c.script == Script::Sub,
    );
    // A shift set by hand, apart from the superscript or subscript, which
    // the document's settings size: up, or down when negative.
    d.text("Raised By:", 290.0, 122.0);
    let by = if c.position == 0 {
        String::new()
    } else {
        units::points(c.position)
    };
    d.field("pos_by", &by, 296.0, 140.0, 66.0);

    d.group("Spacing", 150.0, 182.0, 222.0, 74.0);
    d.radio("sp_normal", "Normal", 158.0, 200.0, 2, c.spacing == 0);
    d.radio("sp_cond", "Condensed", 158.0, 218.0, 2, c.spacing < 0);
    d.radio("sp_exp", "Expanded", 158.0, 236.0, 2, c.spacing > 0);
    d.text("By:", 296.0, 200.0);
    let by = if c.spacing == 0 {
        String::new()
    } else {
        units::points(c.spacing.abs())
    };
    d.field("sp_by", &by, 296.0, 218.0, 66.0);
    for item in &mut d.items[first..] {
        item.rect.x += ox;
        item.rect.y += oy;
    }
}

/// The highlight popup's choices, and which one `now` is. A color that is not
/// one of Word's is listed last, as Other.
pub fn highlight_options(now: Option<Rgb>) -> (Vec<&'static str>, usize) {
    let choices = highlight_choices();
    let mut names = vec!["None"];
    names.extend(choices.iter().map(|(_, name, _)| *name));
    let Some(now) = now else {
        return (names, 0);
    };
    if let Some(i) = choices.iter().position(|(_, _, c)| *c == now) {
        return (names, i + 1);
    }
    names.push("Other");
    let last = names.len() - 1;
    (names, last)
}

/// The highlight at place `at` of `highlight_options`, whose Other is `old`.
pub fn highlight_chosen(at: usize, old: Option<Rgb>) -> Option<Rgb> {
    let choice = highlight_choices().get(at.checked_sub(1)?);
    choice.map_or(old, |(_, _, c)| Some(*c))
}

fn build_character(
    view: &DocView,
    font_families: &[quill_layout::FontFamilyInfo],
) -> (Dialog, Which) {
    let c = view.current_chp();
    let mut d = Dialog::new(Cmd::CharacterDialog.title(), 384.0, 298.0);
    add_character_controls(&mut d, view, font_families, 0.0, 0.0);
    d.action_buttons(&[
        ("cancel", "Cancel", 68.0, false),
        ("apply", "Apply", 68.0, false),
        ("ok", "OK", 68.0, true),
    ]);
    d.focus("size");
    // Left over if a window closed under its dialog.
    quill_widgets::palette::drop_edits();
    (d, Which::Character(c))
}

/// Keep the "By:" fields in step with their radio buttons, filling in the
/// original's defaults (3 pt up, 2 pt down, 1.5 pt condensed, 3 pt expanded).
pub fn character_changed(d: &mut Dialog, id: &str) {
    // The color popup's Other… is taken up by the window, which opens
    // the palette.
    if id == "color" {
        return;
    }
    let default = match id {
        "pos_normal" | "sp_normal" => Some(""),
        "pos_super" => Some("3 pt"),
        "pos_sub" => Some("2 pt"),
        "sp_cond" => Some("1.5 pt"),
        "sp_exp" => Some("3 pt"),
        _ => None,
    };
    if let Some(v) = default {
        let field = if id.starts_with("pos") {
            "pos_by"
        } else {
            "sp_by"
        };
        d.set_field(field, v);
    }
}

/// The character format the dialog describes, starting from `base`.
/// A font size typed in a dialog, in half-points. It has to be a real
/// number of points from 1 to 1638: "nan", "inf", a negative number or a
/// huge one is no size, and None says so.
pub fn parse_font_size(text: &str) -> Option<u16> {
    let size: f32 = text.trim().trim_end_matches("pt").trim().parse().ok()?;
    (1.0..=1638.0)
        .contains(&size)
        .then(|| (size * 2.0).round() as u16)
}

pub fn read_character(d: &Dialog, base: &CharProps, view: &mut DocView) -> Option<CharProps> {
    let mut c = *base;
    let font = d.selected_text("font");
    if !font.is_empty() {
        c.font = view.doc.font_id(&font);
    }
    c.size = parse_font_size(&d.field_text("size"))?;
    c.underline = UNDERLINE_KINDS[d.selected("underline").min(4)];
    // The color button says what it shows.
    c.color = d.swatch_rgb("color").map_or(base.color, Rgb);
    c.highlight = highlight_chosen(d.selected("highlight"), base.highlight);
    c.bold = d.is_on("bold");
    c.italic = d.is_on("italic");
    c.strike = d.is_on("strike");
    c.small_caps = d.is_on("smallcaps");
    c.all_caps = d.is_on("allcaps");
    c.hidden = d.is_on("hidden");
    let by = |id| units::parse(&d.field_text(id), "pt").map(|t| t.abs());
    c.script = match d.radio_on(1) {
        "pos_super" => Script::Super,
        "pos_sub" => Script::Sub,
        _ => Script::None,
    };
    let raised = d.field_text("pos_by");
    c.position = if raised.trim().is_empty() {
        0
    } else {
        units::parse(&raised, "pt")?
    };
    c.spacing = match d.radio_on(2) {
        "sp_cond" => -by("sp_by")?,
        "sp_exp" => by("sp_by")?,
        _ => 0,
    };
    Some(c)
}

/// Format > Paragraph.
/// The Line popup in Paragraph. Multiple is a share of the auto height
/// ("1.5 li"); the original had no such setting, but documents from elsewhere
/// use it.
pub const LINE_RULES: [&str; 4] = ["Auto", "At Least", "Exactly", "Multiple"];

/// A Multiple line spacing (240 = single) as the field shows it.
pub fn lines(m: u16) -> String {
    let v = format!("{:.2}", m as f32 / 240.0);
    format!("{} li", v.trim_end_matches('0').trim_end_matches('.'))
}

/// Read the Line popup choice `rule` (an index into `LINE_RULES`) and
/// its "line_by" field. None means the field could not be read. `old` is
/// the spacing the dialog showed: the field is rounded (241 shows as
/// "1 li"), so text left as shown gives that exact value back.
pub fn read_line_rule(d: &Dialog, rule: usize, old: LineSpacing) -> Option<Option<LineSpacing>> {
    let text = d.field_text("line_by");
    if rule == 3 {
        if let LineSpacing::Multiple(m) = old
            && text.trim() == lines(m)
        {
            return Some(Some(old));
        }
        let m = units::parse(&text, "li")?.abs();
        return Some(Some(match m {
            0 => LineSpacing::Auto,
            m => LineSpacing::Multiple(m.clamp(60, 2400) as u16),
        }));
    }
    let by = if text.trim().is_empty() {
        0
    } else {
        units::parse(&text, "pt")?.abs()
    };
    Some(Some(match rule {
        0 => LineSpacing::Auto,
        1 if by == 0 => LineSpacing::Auto,
        1 => LineSpacing::AtLeast(by),
        _ => LineSpacing::Exactly(by.max(20)),
    }))
}

pub fn paragraph(view: &DocView) -> (Dialog, Which) {
    let p = view.current_pap().clone();
    (paragraph_properties(&p), Which::Paragraph(p))
}

const PARA_ALIGNMENTS: [(Align, &str); 4] = [
    (Align::Left, "Left"),
    (Align::Center, "Centered"),
    (Align::Right, "Right"),
    (Align::Justify, "Justified"),
];

pub fn paragraph_properties(p: &ParaProps) -> Dialog {
    let mut d = Dialog::new(Cmd::ParagraphDialog.title(), 438.0, 278.0);
    d.group("Spacing", 10.0, 4.0, 334.0, 70.0);
    d.text("Before:", 18.0, 24.0);
    d.field("before", &units::length(p.before), 84.0, 22.0, 66.0);
    d.text("After:", 18.0, 48.0);
    d.field("after", &units::length(p.after), 84.0, 46.0, 66.0);
    d.text("Line Spacing:", 164.0, 24.0);
    let (rule, value) = match p.line {
        LineSpacing::Auto => (0, String::new()),
        LineSpacing::AtLeast(t) => (1, units::points(t)),
        LineSpacing::Exactly(t) => (2, units::points(t)),
        LineSpacing::Multiple(m) => (3, lines(m)),
    };
    d.popup("line", &LINE_RULES, rule, 164.0, 46.0, 72.0);
    d.field("line_by", &value, 240.0, 46.0, 54.0);

    d.group("Indentation", 10.0, 80.0, 140.0, 102.0);
    d.text("Left:", 18.0, 100.0);
    d.field("left", &units::length(p.left), 70.0, 98.0, 70.0);
    d.text("Right:", 18.0, 126.0);
    d.field("right", &units::length(p.right), 70.0, 124.0, 70.0);
    d.text("First:", 18.0, 152.0);
    d.field("first", &units::length(p.first), 70.0, 150.0, 70.0);

    d.group("Pagination", 158.0, 80.0, 186.0, 98.0);
    d.check(
        "pagebreak",
        "Page Break Before",
        166.0,
        98.0,
        p.page_break_before,
    );
    d.check("keepnext", "Keep with Next", 166.0, 116.0, p.keep_with_next);
    d.check(
        "keeplines",
        "Keep Lines Together",
        166.0,
        134.0,
        p.keep_together,
    );
    d.check("widow", "Widow Control", 166.0, 152.0, p.widow_control);

    d.button("dropcap", Cmd::DropCap.name(), 358.0, 80.0, 68.0, false);
    d.button("tabs", "Tabs…", 358.0, 108.0, 68.0, false);
    d.button("border", "Borders…", 358.0, 136.0, 68.0, false);
    d.button("frame", Cmd::FrameDialog.name(), 358.0, 164.0, 68.0, false);
    d.text("Alignment:", 18.0, 207.0);
    d.popup(
        "alignment",
        &PARA_ALIGNMENTS.map(|(_, label)| label),
        PARA_ALIGNMENTS
            .iter()
            .position(|&(align, _)| align == p.align)
            .unwrap_or(0),
        84.0,
        205.0,
        108.0,
    );
    d.action_buttons(&[
        ("cancel", "Cancel", 68.0, false),
        ("apply", "Apply", 68.0, false),
        ("ok", "OK", 68.0, true),
    ]);
    d.focus("left");
    d
}

pub fn read_paragraph(d: &Dialog, base: &ParaProps) -> Option<ParaProps> {
    let mut p = base.clone();
    p.align = PARA_ALIGNMENTS.get(d.selected("alignment"))?.0;
    let len = |id, old| units::parse_length_from(&d.field_text(id), old);
    p.before = len("before", base.before)?.max(0);
    p.after = len("after", base.after)?.max(0);
    // Automatic spacing shows as its 14 pt and stays unless a value is
    // typed, even 14 pt; there is no going back to it from here.
    let typed = |id, old| d.field_text(id) != units::length(old);
    p.before_is_auto &= !typed("before", base.before);
    p.after_is_auto &= !typed("after", base.after);
    p.line = read_line_rule(d, d.selected("line"), base.line)?.unwrap_or_default();
    p.left = len("left", base.left)?;
    p.right = len("right", base.right)?;
    p.first = len("first", base.first)?;
    p.page_break_before = d.is_on("pagebreak");
    p.keep_with_next = d.is_on("keepnext");
    p.keep_together = d.is_on("keeplines");
    p.widow_control = d.is_on("widow");
    Some(p)
}

/// File > Properties.
pub fn summary_info(view: &DocView) -> (Dialog, Which) {
    let s = &view.doc.summary;
    let mut d = Dialog::new(Cmd::SummaryInfo.title(), 380.0, 186.0);
    let rows = [
        ("title", "Title:", &s.title),
        ("subject", "Subject:", &s.subject),
        ("author", "Author:", &s.author),
        ("version", "Version:", &s.version),
        ("keywords", "Keywords:", &s.keywords),
    ];
    for (k, (id, label, value)) in rows.into_iter().enumerate() {
        let y = 10.0 + 27.0 * k as f32;
        d.text(label, 10.0, y + 2.0);
        d.field(id, value, 90.0, y, 200.0);
    }
    d.action_buttons(&[("cancel", "Cancel", 68.0, false), ("ok", "OK", 68.0, true)]);
    d.focus("title");
    (d, Which::SummaryInfo)
}

/// Apply a Character dialog: only the fields that changed from `base`.
fn apply_character(d: &Dialog, base: &mut CharProps, view: &mut DocView) -> bool {
    let Some(target) = read_character(d, base, view) else {
        return false;
    };
    let base = *base;
    quill_widgets::palette::drop_edits();
    view.format_chars("Formatting", move |c| {
        macro_rules! changed {
            ($($f:ident),*) => { $( if target.$f != base.$f { c.$f = target.$f; } )* };
        }
        changed!(
            font, size, bold, italic, underline, strike, small_caps, all_caps, hidden, color,
            position, spacing, script, highlight
        );
    });
    true
}

/// Apply a Paragraph dialog: only the fields that changed from `base`.
fn apply_paragraph(d: &Dialog, base: &mut ParaProps, view: &mut DocView) -> bool {
    let Some(target) = read_paragraph(d, base) else {
        return false;
    };
    let base = base.clone();
    view.format_paras("Paragraph Formatting", move |p| {
        macro_rules! changed {
            ($($f:ident),*) => { $( if target.$f != base.$f { p.$f = target.$f.clone(); } )* };
        }
        changed!(
            align,
            before,
            after,
            before_is_auto,
            after_is_auto,
            line,
            left,
            right,
            first,
            page_break_before,
            keep_with_next,
            keep_together,
            widow_control
        );
    });
    true
}

/// Apply a dialog's settings to the document. Returns false (and changes
/// nothing) when a field holds something that is not a valid measurement,
/// so the dialog can stay open, as the original's does.
pub fn apply(which: &mut Which, d: &mut Dialog, view: &mut DocView) -> bool {
    match which {
        #[cfg(any(test, target_os = "linux"))]
        Which::Print => false,
        // OK saves the style; Apply, handled by the window, also applies it.
        Which::Style(st) => crate::style_dialog::save(st, d, view),
        Which::ParagraphStyles(_) => true,
        Which::DeleteStyle { id, choices } => {
            crate::style_dialog::delete_question_ok(*id, choices, d, view);
            true
        }
        Which::Reapply(id) => crate::style_dialog::reapply_ok(*id, d, view),
        Which::ReplaceFonts(st) => crate::replace_fonts::apply(st, d, view),
        Which::Character(base) => apply_character(d, base, view),
        Which::Paragraph(base) => apply_paragraph(d, base, view),
        Which::Tabs {
            base,
            tabs,
            selected,
        } => {
            // OK sets what the dialog shows: the chosen tab as changed,
            // or, with Position naming another place, a new tab there, as
            // in Word and LibreOffice.
            let mut tabs = tabs.clone();
            let old = selected.and_then(|p| tabs.iter().find(|t| t.pos == p).copied());
            if let Some(t) = tab_from(d, old) {
                put_tab(&mut tabs, t);
            }
            if tabs != *base {
                view.format_paras("Paragraph Formatting", move |p| p.tabs = tabs.clone());
            }
            true
        }
        Which::Border(st) => border_dialog::apply(st, d, view),
        Which::Document => page_dialogs::apply_document(d, view),
        Which::PageSetup => page_dialogs::apply_page_setup(d, view),
        Which::InsertTable(st) => crate::table_dialogs::insert_apply(st, d, view),
        Which::TableProperties(st) => st.apply(d, view),
        Which::TableLayout => true,
        // `table_options_outcome` gives these to the dialog under them.
        Which::TableOptions(_) => false,
        // Preferences take effect as they change.
        Which::Preferences { .. } => true,
        // The milestone 8 dialogs are handled by the window.
        Which::Find(_)
        | Which::StyleNumbering(_)
        | Which::StyleParagraph(_)
        | Which::CharacterStyleEdit(_)
        | Which::GoTo
        | Which::Grep(_)
        | Which::RegexSearch(_)
        | Which::Sed(_)
        | Which::ChangeCase
        | Which::ReviewChanges
        | Which::Footnote
        | Which::Hyperlink(_)
        | Which::Picture(_)
        | Which::PictureText(_)
        | Which::Spelling(_)
        | Which::PrintMerge
        | Which::PrintMergeAsk(..)
        | Which::MergeHelper(_)
        | Which::Hyphenation(_)
        | Which::Renumber
        | Which::SetNumberingValue
        | Which::Lists(_)
        | Which::CustomizeList(_)
        | Which::ListLabelFont(_)
        | Which::Clipboard(_)
        | Which::PasteSpecial(_)
        | Which::Alert(_)
        | Which::EditColor(_)
        | Which::ReplaceColor { .. }
        | Which::SavedColor(_)
        | Which::Frame
        | Which::DropCap => true,
        #[cfg(target_os = "macos")]
        Which::Grammar(_) => true,
        #[cfg(not(target_os = "macos"))]
        Which::Thesaurus(_) => true,
        Which::Section => page_dialogs::apply_section(d, view),
        Which::Columns => page_dialogs::apply_columns(d, view),
        Which::PageBorders(st) => crate::page_border_dialog::apply(st, d, view),
        Which::LineNumbers => crate::contents_dialogs::apply_line_numbers(d, view),
        Which::ManageSources => true,
        #[cfg(not(target_os = "wasi"))]
        Which::Zotero => true,
        Which::SourceEditor(st) => crate::source_dialogs::save_source(st, d, view).is_ok(),
        Which::Citation(st) => crate::source_dialogs::apply_citation(st, d, view),
        Which::Bibliography => {
            crate::source_dialogs::apply_bibliography(d, view);
            true
        }
        Which::Toc => match crate::contents_dialogs::read_toc(d) {
            Some(o) => {
                view.insert_toc(o);
                true
            }
            None => false,
        },
        Which::Index => match crate::contents_dialogs::read_index(d) {
            Some(o) => {
                view.insert_index(o);
                true
            }
            None => false,
        },
        Which::SummaryInfo => {
            let new = quill_core::SummaryInfo {
                title: d.field_text("title"),
                subject: d.field_text("subject"),
                author: d.field_text("author"),
                version: d.field_text("version"),
                keywords: d.field_text("keywords"),
            };
            view.set_summary(new);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_typed_font_size_has_to_be_a_real_size() {
        assert_eq!(parse_font_size("12"), Some(24));
        assert_eq!(parse_font_size(" 10.5 pt "), Some(21));
        assert_eq!(parse_font_size("1"), Some(2));
        assert_eq!(parse_font_size("1638"), Some(3276));
        // Not numbers of points, and not sizes saturating casts would fix.
        for bad in [
            "", "pt", "abc", "nan", "NaN", "inf", "-inf", "infinity", "0", "-12", "0.4", "1638.5",
            "99999",
        ] {
            assert_eq!(parse_font_size(bad), None, "{bad:?}");
        }
    }

    use super::*;
    use quill_core::{Document, Position, Selection};

    fn view(text: &str) -> DocView {
        let mut v = DocView::new(Document::new(), "t".into());
        v.type_text(text);
        v.set_selection(Selection::new(
            Position::new(0, 0),
            Position::new(0, text.len()),
        ));
        v
    }

    /// The Tabs dialog is AppKit's on the Mac, shows a tab's fill and
    /// character, changes nothing on OK when nothing was edited, and
    /// stores a typed fill and character.
    #[test]
    fn the_tabs_dialog_keeps_and_sets_fill_and_character() {
        let mut v = view("Total");
        let own = TabStop {
            pos: 2880,
            align: TabAlign::Decimal,
            leader: TabLeader::Char('>'),
            on: ',',
        };
        v.format_paras("Tabs", |p| p.set_tab(own));
        let (mut d, mut which) = tabs(&v, Some(2880));
        #[cfg(target_os = "macos")]
        assert!(quill_widgets::mac_dialog::supported(&d));
        assert_eq!(d.field_text("fill"), ">");
        assert!(d.is_on("f_char") && d.is_enabled("fill"));
        assert_eq!(d.field_text("dec"), ",");
        assert!(d.is_on("t_decimal") && d.is_enabled("dec"));
        let before = v.doc.undo_label();
        assert!(apply(&mut which, &mut d, &mut v));
        assert_eq!(v.doc.undo_label(), before, "OK with nothing edited");

        // Only the first character counts, as in LibreOffice.
        let (mut d, mut which) = tabs(&v, Some(2880));
        d.set_field("fill", "*+");
        d.set_field("dec", ":");
        assert!(apply(&mut which, &mut d, &mut v));
        let t = v.current_pap().tabs[0];
        assert_eq!((t.leader, t.on), (TabLeader::Char('*'), ':'));
        // A period is Word's dot leader, which other formats keep.
        let (mut d, mut which) = tabs(&v, Some(2880));
        d.set_field("fill", ".");
        assert!(apply(&mut which, &mut d, &mut v));
        assert_eq!(v.current_pap().tabs[0].leader, TabLeader::Dots);
        // Choosing Left closes the Decimal box and keeps its character.
        let (mut d, mut which) = tabs(&v, Some(2880));
        d.set_on("t_decimal", false);
        d.set_on("t_left", true);
        tabs_event(&mut which, &mut d, "t_left");
        assert!(!d.is_enabled("dec"));
        assert!(apply(&mut which, &mut d, &mut v));
        let t = v.current_pap().tabs[0];
        assert_eq!((t.align, t.on), (TabAlign::Left, ':'));
    }

    /// New adds the tab at a new position, the list follows, and Delete
    /// and Delete All remove from it; Cancel changes nothing.
    #[test]
    fn the_tabs_dialog_adds_and_deletes_from_its_list() {
        let mut v = view("Total");
        let (mut d, mut which) = tabs(&v, None);
        assert!(!d.is_enabled("delete") && !d.is_enabled("deleteall"));
        for pos in ["1 in", "2 in"] {
            d.set_field("pos", pos);
            tabs_event(&mut which, &mut d, "pos");
            assert!(d.is_enabled("new"));
            tabs_event(&mut which, &mut d, "new");
        }
        assert_eq!(d.list_selected("tabs"), Some(1));
        assert!(!d.is_enabled("new"), "2 in is in the list");
        d.set_on("f_none", false);
        d.set_on("f_dashes", true);
        tabs_event(&mut which, &mut d, "f_dashes");
        assert!(apply(&mut which, &mut d, &mut v));
        let got: Vec<_> = v
            .current_pap()
            .tabs
            .iter()
            .map(|t| (t.pos, t.leader))
            .collect();
        assert_eq!(got, [(1440, TabLeader::None), (2880, TabLeader::Dashes)]);

        let (mut d, mut which) = tabs(&v, Some(1440));
        tabs_event(&mut which, &mut d, "delete");
        assert_eq!(d.field_text("pos"), units::length(2880));
        assert!(apply(&mut which, &mut d, &mut v));
        assert_eq!(v.current_pap().tabs.len(), 1);
        let (mut d, mut which) = tabs(&v, None);
        tabs_event(&mut which, &mut d, "deleteall");
        assert!(apply(&mut which, &mut d, &mut v));
        assert!(v.current_pap().tabs.is_empty());
    }

    /// Use as Default in the Document dialog of a template saved with its
    /// window makes the page the default, but not the template flag, the
    /// view or the window: those belong to that file.
    #[test]
    fn use_as_default_leaves_the_files_own_settings_out() {
        let mut v = view("Letter");
        v.doc.props.template = true;
        v.doc.props.view = Some(quill_core::document::SavedView::Outline);
        v.doc.props.window = Some(quill_core::document::SavedWindow {
            frame: Some([10, 20, 900, 700]),
            zoom: 20000,
        });
        v.doc.props.margin_left = 1000;
        let mut d = crate::page_dialogs::document(&v);
        assert!(use_as_default(&mut Which::Document, &mut d, &mut v));
        let defaults = quill_base::settings::get().document;
        assert_eq!(defaults.margin_left, 1000);
        assert!(!defaults.template);
        assert_eq!(defaults.view, None);
        assert_eq!(defaults.window, None);
        assert!(v.doc.props.template);
        assert!(v.doc.props.window.is_some());
    }

    #[test]
    fn ok_without_changes_keeps_spacing_and_indents_exact() {
        // None of these shows exactly in inches: 12 pt is "0.17 in", which
        // would read back as 12.25 pt, and 0.5 cm is "0.2 in".
        let mut v = view("Some text");
        let pap = &mut v.doc.main.paras[0].pap;
        (pap.before, pap.after, pap.left, pap.right, pap.first) = (240, 120, 284, 567, -170);
        let before = v.doc.main.paras[0].pap.clone();
        let (mut d, mut which) = paragraph(&v);
        assert_eq!(d.field_text("before"), "0.17 in");
        assert!(apply(&mut which, &mut d, &mut v));
        assert_eq!(v.doc.main.paras[0].pap, before);
        // A field that is edited is read as typed.
        let (mut d, mut which) = paragraph(&v);
        d.set_field("before", "0.25 in");
        assert!(apply(&mut which, &mut d, &mut v));
        assert_eq!(v.doc.main.paras[0].pap.before, 360);
        assert_eq!(v.doc.main.paras[0].pap.after, 120);
    }

    #[test]
    fn automatic_spacing_stays_until_a_value_is_typed() {
        let mut v = view("Some text");
        let pap = &mut v.doc.main.paras[0].pap;
        pap.set_auto_before(true);
        pap.set_auto_after(true);
        // It shows as 14 pt, and OK without changes keeps it automatic.
        let (mut d, mut which) = paragraph(&v);
        assert_eq!(d.field_text("before"), "0.19 in");
        assert!(apply(&mut which, &mut d, &mut v));
        let pap = &v.doc.main.paras[0].pap;
        assert!(pap.auto_before() && pap.auto_after());
        // A typed value replaces it, even one that comes to 14 pt again.
        let (mut d, mut which) = paragraph(&v);
        d.set_field("before", "14 pt");
        d.set_field("after", "6 pt");
        assert!(apply(&mut which, &mut d, &mut v));
        let pap = &v.doc.main.paras[0].pap;
        assert_eq!((pap.before, pap.after), (280, 120));
        assert!(!pap.auto_before() && !pap.auto_after());
    }

    #[test]
    fn paragraph_alignment_preserves_a_mixed_selection_until_changed() {
        let doc = quill_core::text::from_plain_text("First\nSecond");
        let mut v = DocView::new(doc, "t".into());
        v.doc.main.paras[1].pap.align = Align::Right;
        v.set_selection(Selection::new(Position::new(0, 0), Position::new(1, 6)));
        let (mut d, mut which) = paragraph(&v);
        assert!(apply(&mut which, &mut d, &mut v));
        assert_eq!(v.doc.main.paras[0].pap.align, Align::Left);
        assert_eq!(v.doc.main.paras[1].pap.align, Align::Right);

        d.set_selected("alignment", 3);
        assert!(apply(&mut which, &mut d, &mut v));
        assert!(
            v.doc
                .main
                .paras
                .iter()
                .all(|p| p.pap.align == Align::Justify)
        );
    }

    #[test]
    fn paragraph_offers_drop_cap_with_the_related_dialogs() {
        let d = paragraph_properties(&ParaProps::default());
        assert_eq!(d.item_label("dropcap"), "Drop Cap…");
    }

    #[test]
    fn the_character_dialog_sets_a_highlight_and_keeps_one_it_cannot_name() {
        use quill_core::{Position, Selection};
        let mut v = view("Some text");
        v.sel = Selection::new(Position::new(0, 0), Position::new(0, 4));
        let seen = |v: &DocView| v.doc.main.paras[0].chp_of_char(0).highlight;
        // None, one from the list, and one from another program.
        for (now, shown) in [
            (None, "None"),
            (Some(Rgb(0xFFFF00)), "Yellow"),
            (Some(Rgb(0xFFE8A0)), "Other"),
        ] {
            v.set_highlight(now);
            let (mut d, mut which) = character(&v, &[]);
            assert_eq!(d.selected_text("highlight"), shown);
            assert!(apply(&mut which, &mut d, &mut v));
            assert_eq!(seen(&v), now, "OK changes nothing");
        }
        let (mut d, mut which) = character(&v, &[]);
        let names = d.options("highlight");
        let at = |name| names.iter().position(|n| n == name).unwrap();
        d.set_selected("highlight", at("Bright Green"));
        assert!(apply(&mut which, &mut d, &mut v));
        assert_eq!(seen(&v), Some(Rgb(0x00FF00)));
        let (mut d, mut which) = character(&v, &[]);
        d.set_selected("highlight", 0);
        assert!(apply(&mut which, &mut d, &mut v));
        assert_eq!(seen(&v), None);
    }

    #[test]
    fn ok_without_changes_keeps_line_spacing() {
        for line in [
            LineSpacing::Auto,
            LineSpacing::AtLeast(300),
            LineSpacing::Exactly(280),
            LineSpacing::Multiple(360),
            LineSpacing::Multiple(276),
            // Shown as "1 li", which would read back as 240.
            LineSpacing::Multiple(241),
            LineSpacing::Multiple(245),
        ] {
            let mut v = view("Some text");
            v.doc.main.paras[0].pap.line = line;
            let (mut d, mut which) = paragraph(&v);
            assert!(apply(&mut which, &mut d, &mut v));
            assert_eq!(v.doc.main.paras[0].pap.line, line);
        }
        assert_eq!(lines(360), "1.5 li");
        assert_eq!(lines(480), "2 li");
        // Typing a different value still changes it.
        let mut v = view("Some text");
        v.doc.main.paras[0].pap.line = LineSpacing::Multiple(241);
        let (mut d, mut which) = paragraph(&v);
        d.set_field("line_by", "1.5 li");
        assert!(apply(&mut which, &mut d, &mut v));
        assert_eq!(v.doc.main.paras[0].pap.line, LineSpacing::Multiple(360));
    }

    #[test]
    fn ok_without_changes_keeps_the_color() {
        let mut v = view("Some text");
        v.format_chars("Formatting", |c| c.color = Rgb(0x123456));
        // With the color button, it shows what the color is.
        let (mut d, mut which) = build_character(&v, &[]);
        assert_eq!(d.swatch_rgb("color"), Some(0x123456));
        assert_eq!(d.item_label("color_hex"), "#123456");
        assert!(apply(&mut which, &mut d, &mut v));
        assert_eq!(v.doc.main.paras[0].chp_of_char(0).color, Rgb(0x123456));
        // A color chosen is read from the button.
        d.set_swatch("color", 0xFF8000);
        assert!(apply(&mut which, &mut d, &mut v));
        assert_eq!(v.doc.main.paras[0].chp_of_char(0).color, Rgb(0xFF8000));
    }
}
