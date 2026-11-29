//! Preferences keeps one draft across all panels until Save or Save and Close.
//! Cancel and the close box discard changes since the last save.

use crate::canvas::Rect;
use crate::dialog::{Dialog, Heading};
use crate::settings::{self, Unit};

/// The categories in the Settings sidebar.
const PANELS: [(&str, &str); 9] = [
    ("General", "gearshape"),
    ("View", "eye"),
    ("Open and Save", "doc"),
    ("Fonts", "textformat"),
    ("Font Sources", "square.stack"),
    ("Spelling", "textformat.abc"),
    ("Toolbar", "rectangle.topthird.inset.filled"),
    ("Advanced", "slider.horizontal.3"),
    ("Colors", "paintpalette"),
];

#[cfg(target_os = "macos")]
pub fn sidebar_symbol(label: &str) -> Option<&'static str> {
    PANELS
        .iter()
        .find_map(|&(name, symbol)| (name == label).then_some(symbol))
}

/// The Spelling panel, which the Spelling window's Options… opens.
pub const DEFAULT_FONT_PANEL: usize = 3;
/// Fonts loaded from folders, apps and font files without installing them.
pub const FONT_SOURCES_PANEL: usize = 4;
pub const SPELLING_PANEL: usize = 5;
pub const TOOLBAR_PANEL: usize = 6;
pub const ADVANCED_PANEL: usize = 7;
pub const COLORS_PANEL: usize = 8;

/// How often the recovery copy is saved, in seconds (0 is never).
const AUTOSAVE: [(&str, u32); 6] = [
    ("Never", 0),
    ("Every 30 seconds", 30),
    ("Every minute", 60),
    ("Every 2 minutes", 120),
    ("Every 5 minutes", 300),
    ("Every 10 minutes", 600),
];
/// How large the toolbars, ruler and dialogs are drawn, in percent.
const INTERFACE_SIZES: [u16; 10] = [75, 80, 90, 100, 110, 115, 125, 135, 150, 175];
/// The zooms Preferences > View offers for opening documents.
const DOCUMENT_ZOOMS: [u16; 9] = [50, 75, 90, 100, 110, 125, 150, 175, 200];

/// The zooms to offer, with `now` among them if it is not one of the
/// usual ones (the toolbar can leave any zoom), and which is `now`.
fn zoom_choices(now: f64) -> (Vec<u16>, usize) {
    let now = now.round().clamp(10.0, 800.0) as u16;
    let mut zooms = DOCUMENT_ZOOMS.to_vec();
    if !zooms.contains(&now) {
        zooms.push(now);
        zooms.sort_unstable();
    }
    let at = zooms.iter().position(|z| *z == now).unwrap_or(0);
    (zooms, at)
}
const SIZES: [&str; 11] = [
    "9", "10", "12", "14", "18", "24", "36", "48", "60", "72", "96",
];

/// The Settings window's size, and the width of its sidebar.
const WIDTH: f32 = 442.0;
const HEIGHT: f32 = 448.0;
const SIDEBAR_WIDTH: f32 = 154.0;
/// Every panel's content runs from LEFT to RIGHT, before the sidebar's
/// width is added.
const LEFT: f32 = 16.0;
const RIGHT: f32 = WIDTH - 16.0;
/// A setting on one line, and each line of help under one.
const ROW: f32 = 24.0;
const HELP_LINE: f32 = 14.0;
/// About how wide a character of help text is, to tell whether a line
/// fits beside a row's controls.
const NOTE_CHAR: f32 = 4.6;
/// The height of the Font Sources and Colors lists.
const LIST_H: f32 = 170.0;
/// The usual width of a pop-up against the right edge.
const POPUP_W: f32 = 140.0;

/// The Markdown font rows stay hidden until Markdown support is ready.
const SHOW_MARKDOWN_FONTS: bool = false;

/// Lays out a Settings panel from the top down, so every panel has the
/// same title, section headings and rows: the label at the left with any
/// help under it and the control against the right edge.
struct Rows<'a> {
    d: &'a mut Dialog,
    y: f32,
    first: bool,
}

impl<'a> Rows<'a> {
    fn new(d: &'a mut Dialog, title: &str) -> Self {
        d.heading(title, Heading::Title, LEFT, 12.0, RIGHT - LEFT);
        Rows {
            d,
            y: 40.0,
            first: true,
        }
    }

    fn section(&mut self, label: &str) {
        if !self.first {
            self.y += 10.0;
        }
        self.first = false;
        self.d
            .heading(label, Heading::Section, LEFT, self.y, RIGHT - LEFT);
        self.y += 22.0;
    }

    /// A line of help under a section's heading.
    fn note(&mut self, text: &str) {
        self.d.note("", text, LEFT, self.y, RIGHT - LEFT);
        self.y += HELP_LINE + 2.0;
    }

    /// Start a row: `label` and lines of `help` (id and text),
    /// for controls `control_w` wide against the right edge. Gives the top
    /// of a control 20 high: centered in the row, or level with the label
    /// when the help is too long to fit beside the controls and runs the
    /// full width under them.
    fn row(&mut self, label: &str, help: &[(&'static str, &str)], control_w: f32) -> f32 {
        let beside = RIGHT - LEFT - control_w - 12.0;
        let under = help
            .iter()
            .any(|(_, text)| text.chars().count() as f32 * NOTE_CHAR > beside);
        if !label.is_empty() {
            self.d.text_in(label, LEFT, self.y + 4.0, beside);
        }
        let (first, width) = if under {
            (26.0, RIGHT - LEFT)
        } else {
            (20.0, beside)
        };
        for (k, (id, text)) in help.iter().enumerate() {
            let y = self.y + first + k as f32 * HELP_LINE;
            self.d.note(id, text, LEFT, y, width);
        }
        let h = ROW + (first - 20.0) + HELP_LINE * help.len() as f32;
        let top = if under {
            self.y + 2.0
        } else {
            self.y + (h - 20.0) / 2.0
        };
        self.y += h;
        top
    }

    /// An on/off switch row; the switch sits against the right edge.
    fn toggle(&mut self, id: &'static str, label: &str, help: &[(&'static str, &str)], on: bool) {
        let top = self.y;
        self.row("", help, 40.0);
        // The switch row holds its own label, at the top, with the switch
        // centered in the row.
        self.d.toggle(id, label, LEFT, RIGHT, top + 4.0, on);
        if let Some(item) = self.d.items.last_mut() {
            item.rect.h = self.y - top - 8.0;
        }
    }

    /// A row with a pop-up `w` wide against the right edge.
    fn popup(
        &mut self,
        id: &'static str,
        label: &str,
        help: &[(&'static str, &str)],
        options: Vec<String>,
        at: usize,
        w: f32,
    ) {
        let y = self.row(label, help, w);
        self.d.popup_owned(id, options, at, RIGHT - w, y, w);
    }

    /// A row of buttons from the left, for actions with no setting of
    /// their own.
    fn buttons(&mut self, buttons: &[(&'static str, &str, f32)]) {
        let mut x = LEFT;
        for &(id, label, w) in buttons {
            self.d.button(id, label, x, self.y + 6.0, w, false);
            x += w + 8.0;
        }
        self.y += 32.0;
    }
}

/// Whether the toolbar has been laid out by hand rather than left standard.
pub fn toolbar_customized(s: &settings::Settings) -> bool {
    !s.use_standard_toolbar && s.editable_toolbar.is_some()
}

/// What the Toolbar panel says about the layout.
pub fn toolbar_state_text(customized: bool) -> &'static str {
    if customized {
        "The toolbar has been customized. Change it with Edit > Customize Toolbar."
    } else {
        "The standard toolbar is in use. Change it with Edit > Customize Toolbar."
    }
}

/// The Preferences window showing `panel`, with `families` for Default Font.
pub fn preferences(panel: usize, families: &[quill_layout::FontFamilyInfo]) -> Dialog {
    preferences_with(panel, families, &settings::get())
}

pub fn preferences_with(
    panel: usize,
    families: &[quill_layout::FontFamilyInfo],
    s: &settings::Settings,
) -> Dialog {
    let panel = panel.min(PANELS.len() - 1);
    let mut d = Dialog::new("Settings", WIDTH + SIDEBAR_WIDTH, HEIGHT);
    d.close_box = true;
    d.modeless = true;
    d.sidebar(
        "panel",
        PANELS.iter().map(|(name, _)| (*name).to_owned()).collect(),
        panel,
        Rect::new(12.0, 12.0, 130.0, HEIGHT - 56.0),
    );
    let content_start = d.items.len();
    let mut p = Rows::new(&mut d, PANELS[panel].0);
    match panel {
        0 => {
            p.section("Identity");
            let y = p.row("Your Name", &[], 220.0);
            p.d.field("name", &s.name, RIGHT - 220.0, y, 220.0);
            let y = p.row("Your Initials", &[], 60.0);
            p.d.field("initials", &s.initials, RIGHT - 60.0, y, 60.0);
            p.section("Editing");
            let names = Unit::ALL.iter().map(|u| u.label().to_owned()).collect();
            let at = Unit::ALL.iter().position(|u| *u == s.unit).unwrap_or(0);
            p.popup("unit", "Measurement Unit", &[], names, at, 120.0);
            p.toggle(
                "autolinks",
                "Make Typed Web and Mail Addresses Links",
                &[],
                s.auto_links,
            );
            p.toggle(
                "fmtclip",
                "Include Formatted Text in Clipboard",
                &[],
                s.formatted_clipboard,
            );
            p.toggle(
                "autolists",
                "Start Lists from Typed Markers",
                &[("", "Typing *, -, 1. or 1) and a space starts a list.")],
                s.auto_lists,
            );
            p.section("New Documents");
            let y = p.row(
                "Default Paper",
                &[(
                    "paper_help",
                    "For new documents. Page Setup changes the current document.",
                )],
                280.0,
            );
            let papers = crate::page_dialogs::paper_choices(false);
            let current = crate::page_dialogs::paper_row(
                &papers,
                s.document.page_width,
                s.document.page_height,
            );
            p.d.popup_owned(
                "paper",
                papers.into_iter().map(|x| x.0).collect(),
                current,
                RIGHT - 280.0,
                y,
                160.0,
            );
            crate::page_dialogs::custom_size_fields(p.d, RIGHT - 112.0, y, &s.document);
            p.d.focus("name");
        }
        1 => {
            p.section("Display");
            p.toggle("hidden", "Hidden Text", &[], s.show_hidden);
            p.toggle("gridlines", "Table Gridlines", &[], s.table_gridlines);
            p.toggle(
                "boundaries",
                "Text Boundaries in Page Layout View",
                &[],
                s.text_boundaries,
            );
            p.section("When Opening Documents");
            let views = settings::DefaultView::ALL
                .iter()
                .map(|v| v.label().to_owned())
                .collect();
            let at = settings::DefaultView::ALL
                .iter()
                .position(|v| *v == s.default_view)
                .unwrap_or(0);
            p.popup("defaultview", "Document View", &[], views, at, POPUP_W);
            let (zooms, at) = zoom_choices(s.document_zoom);
            let names = zooms.iter().map(|z| format!("{z}%")).collect();
            p.popup("defaultzoom", "Document Zoom", &[], names, at, POPUP_W);
            p.toggle(
                "formatting",
                "Show Formatting Toolbar",
                &[],
                s.open_with_formatting_toolbar,
            );
            p.toggle(
                "paragraph",
                "Show Paragraph Toolbar",
                &[],
                s.open_with_paragraph_toolbar,
            );
            p.toggle("ruler", "Show Ruler", &[], s.open_with_ruler);
            p.section("Interface");
            let names = settings::Appearance::ALL
                .iter()
                .map(|a| a.label().to_owned())
                .collect();
            let at = settings::Appearance::ALL
                .iter()
                .position(|a| *a == s.appearance)
                .unwrap_or(0);
            p.popup("appearance", "Appearance", &[], names, at, POPUP_W);
            let names = INTERFACE_SIZES.iter().map(|z| format!("{z}%")).collect();
            let at = INTERFACE_SIZES
                .iter()
                .enumerate()
                .min_by_key(|(_, z)| z.abs_diff(s.interface_scale))
                .map_or(0, |(i, _)| i);
            p.popup("ui_size", "Interface Size", &[], names, at, POPUP_W);
            p.toggle("recent", "List Recent Documents", &[], s.recent_files);
        }
        2 => {
            p.section("Opening");
            p.toggle("rtf", "Always Interpret RTF", &[], s.interpret_rtf);
            let choices = settings::Reopen::ALL
                .iter()
                .map(|r| r.label().to_owned())
                .collect();
            let at = settings::Reopen::ALL
                .iter()
                .position(|r| *r == s.reopen)
                .unwrap_or(2);
            p.popup(
                "reopen",
                "Reopen Last Session's Documents",
                &[],
                choices,
                at,
                POPUP_W,
            );
            p.section("Saving");
            p.toggle("backup", "Always Make Backup", &[], s.make_backup);
            p.toggle(
                "foreign_quill",
                "Save Foreign Files in Quill Format by Default",
                &[("foreign_help", "Highly recommended.")],
                s.foreign_as_quill,
            );
        }
        SPELLING_PANEL => {
            p.section("Checking");
            p.toggle(
                "live_spelling",
                "Check Spelling as You Type",
                &[],
                s.spelling_as_you_type,
            );
            p.toggle("suggest", "Always Suggest", &[], s.always_suggest);
            p.section("Ignore");
            p.toggle("upper", "Words in Uppercase", &[], s.ignore_uppercase);
            p.toggle("numbers", "Words with Numbers", &[], s.ignore_numbers);
            let y = p.row("Words Added with Ignore All", &[], 100.0);
            p.d.button("reset", "Reset List", RIGHT - 100.0, y, 100.0, false);
            p.section("Dictionary");
            let path = s
                .custom_dictionary
                .clone()
                .or_else(crate::local_dictionary::path);
            let name = path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Quill Dictionary".into());
            let y = p.row(
                "Custom Dictionary",
                &[("dictionary_path", &format!("Current: {name}"))],
                174.0,
            );
            p.d.button("dictionary_new", "New…", RIGHT - 174.0, y, 80.0, false);
            p.d.button("dictionary_choose", "Choose…", RIGHT - 86.0, y, 86.0, false);
            p.popup(
                "add_words",
                "Add New Words To",
                &[(
                    "dictionary_help",
                    "Custom words stay in Quill. System words are shared with other apps.",
                )],
                vec!["Custom Dictionary".into(), "System Dictionary".into()],
                usize::from(s.words_to_system),
                POPUP_W + 20.0,
            );
        }
        TOOLBAR_PANEL => {
            p.section("Visibility");
            p.toggle("viewtb", "View Toolbar", &[], s.view_toolbar);
            p.toggle(
                "tabbuttons",
                "Tab Buttons on the Paragraph Toolbar",
                &[],
                s.paragraph_toolbar_tabs,
            );
            p.section("Layout");
            let custom = toolbar_customized(s);
            // While a window customizes the toolbar, Reset waits: Done
            // there would undo it.
            let editing = crate::editable_toolbar::editing();
            p.d.note(
                "toolbar_state",
                if editing {
                    TOOLBAR_BEING_EDITED
                } else {
                    toolbar_state_text(custom)
                },
                LEFT,
                p.y,
                RIGHT - LEFT,
            );
            p.y += HELP_LINE + 2.0;
            p.buttons(&[("restore_toolbar", "Reset Toolbar", 120.0)]);
            p.d.enable("restore_toolbar", custom && !editing);
        }
        FONT_SOURCES_PANEL => font_sources_panel(&mut p, s),
        COLORS_PANEL => colors_panel(&mut p, s),
        ADVANCED_PANEL => {
            p.section("Recovery");
            let at = AUTOSAVE
                .iter()
                .position(|a| a.1 == s.autosave_secs)
                .unwrap_or(1);
            let names = AUTOSAVE.iter().map(|a| a.0.to_owned()).collect();
            p.popup(
                "autosave",
                "Save a Recovery Copy",
                &[],
                names,
                at,
                POPUP_W + 20.0,
            );
            let names = settings::AutosaveAlert::ALL
                .iter()
                .map(|a| a.label().to_owned())
                .collect();
            let at = settings::AutosaveAlert::ALL
                .iter()
                .position(|a| *a == s.autosave_failures)
                .unwrap_or(0);
            p.popup(
                "autosave_alert",
                "If a Recovery Copy Can't Be Saved, Show",
                &[],
                names,
                at,
                POPUP_W + 40.0,
            );
            p.section("Editing");
            p.toggle("smart", "\u{201C}Smart\u{201D} Quotes", &[], s.smart_quotes);
            p.section("Recent Documents");
            let y = p.row("Documents in Open Recent", &[("", "From 1 to 50.")], 48.0);
            p.d.field(
                "recent_count",
                &s.recent_count.to_string(),
                RIGHT - 48.0,
                y,
                48.0,
            );
            p.section("Warnings");
            let y = p.row(
                "Messages Turned Off",
                &[
                    (
                        "reset_warnings_help",
                        "Shows again every message turned off with \u{201C}Don't show this again\u{201D},",
                    ),
                    (
                        "reset_warnings_help2",
                        "and the missing-font warning for documents whose fonts were kept.",
                    ),
                ],
                130.0,
            );
            p.d.button(
                "reset_warnings",
                "Reset Warnings",
                RIGHT - 130.0,
                y,
                130.0,
                false,
            );
            p.d.enable("reset_warnings", has_warnings_to_reset(s));
        }
        _ => {
            p.section("New Documents");
            // Each row previews its face. Bold and Italic are in the Style
            // pop-up beside it, which lists the faces the chosen family
            // has. A saved font that is not installed stays listed first
            // so saving does not change it.
            let mut list = families.to_vec();
            if !list.iter().any(|f| f.has_font(&s.font)) {
                list.insert(0, quill_layout::FontFamilyInfo::missing(&s.font));
            }
            // The saved font is a family, or one of its faces ("Avenir
            // Light" is a face of Avenir).
            let at = list.iter().position(|f| f.has_font(&s.font)).unwrap_or(0);
            let style: Vec<&str> = list[at].faces.iter().map(|f| f.label.as_str()).collect();
            let chosen = list[at]
                .face_of(&s.font, s.font_bold, s.font_italic)
                .unwrap_or(0);
            let plain: Vec<quill_layout::FontFamilyInfo> =
                list.iter().map(|f| f.without_faces()).collect();
            // Font, style and size side by side, the size a field with its
            // list of common sizes against it.
            let y = p.row("Default Font", &[], 318.0);
            p.d.font_popup("font", &plain, at, RIGHT - 318.0, y, 150.0);
            p.d.popup("style", &style, chosen, RIGHT - 162.0, y, 96.0);
            p.d.field(
                "size",
                &crate::bars::format_size(s.size),
                RIGHT - 60.0,
                y,
                40.0,
            );
            let at = SIZES
                .iter()
                .position(|z| crate::bars::format_size(s.size) == *z)
                .unwrap_or(2);
            p.d.popup("sizes", &SIZES, at, RIGHT - 18.0, y, 18.0);
            let sc = s.document.scripts;
            p.section("Superscript and Subscript");
            p.note("For new documents. Format > Document changes the current one.");
            let rows = [
                (
                    "Superscript",
                    "raised",
                    "raise",
                    sc.raise,
                    "supsize",
                    sc.super_size,
                ),
                (
                    "Subscript",
                    "lowered",
                    "drop",
                    sc.drop,
                    "subsize",
                    sc.sub_size,
                ),
            ];
            for (label, verb, offset_id, offset, size_id, size) in rows {
                let y = p.row(label, &[], 280.0);
                p.d.text_in(verb, RIGHT - 280.0, y + 3.0, 52.0);
                p.d.field(offset_id, &offset.to_string(), RIGHT - 226.0, y, 40.0);
                p.d.text_in("% of the size,", RIGHT - 182.0, y + 3.0, 90.0);
                p.d.field(size_id, &size.to_string(), RIGHT - 96.0, y, 40.0);
                p.d.text_in("% as big", RIGHT - 52.0, y + 3.0, 52.0);
            }
            p.section("Options");
            p.toggle(
                "private_fonts",
                "Show Private System Fonts",
                &[],
                s.show_private_fonts,
            );
            p.toggle("ligatures", "Ligatures (fi, fl, ff)", &[], s.ligatures);
            // Fonts for Markdown: the plain text of Source view, and the
            // formatted document made from a Markdown file.
            if SHOW_MARKDOWN_FONTS {
                p.section("Markdown");
                let rows = [
                    (
                        "Source",
                        "md_source_font",
                        "md_source_size",
                        &s.markdown_source_font,
                        s.markdown_source_size,
                    ),
                    (
                        "Display",
                        "md_display_font",
                        "md_display_size",
                        &s.markdown_display_font,
                        s.markdown_display_size,
                    ),
                ];
                for (label, font_id, size_id, name, size) in rows {
                    let (list, at) = plain_families(families, name);
                    let y = p.row(label, &[], 318.0);
                    p.d.font_popup(font_id, &list, at, RIGHT - 318.0, y, 242.0);
                    p.d.text_in("Size", RIGHT - 66.0, y + 3.0, 30.0);
                    p.d.field(
                        size_id,
                        &crate::bars::format_size(size),
                        RIGHT - 40.0,
                        y,
                        40.0,
                    );
                }
            }
            p.d.focus("size");
        }
    }
    for item in &mut d.items[content_start..] {
        item.rect.x += SIDEBAR_WIDTH;
    }
    d.rule(SIDEBAR_WIDTH, HEIGHT - 45.0, WIDTH);
    d.action_buttons(&[
        ("cancel", "Cancel", 80.0, false),
        ("save", "Save", 70.0, false),
        ("ok", "Save and Close", 130.0, true),
    ]);
    d
}

thread_local! {
    static SOURCES_CUT_SHORT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Record whether the last search of the font sources stopped at its
/// limit, for the sources dialog to say so.
pub fn set_sources_cut_short(cut: bool) {
    SOURCES_CUT_SHORT.set(cut);
}

/// The items of the font sources dialog that change its list, for the
/// window to pass to `font_sources_event`.
const SOURCE_ITEMS: [&str; 5] = [
    "sources",
    "source_on",
    "source_add",
    "source_change",
    "source_remove",
];

/// Preferences > Font Sources: each source a row of a scrolling list, its
/// name over where it is, with Add, Change and Remove for the chosen row.
fn font_sources_panel(p: &mut Rows, s: &settings::Settings) {
    p.d.text_in(
        "Fonts here are available in Quill without installing them.",
        LEFT,
        p.y,
        RIGHT - LEFT,
    );
    let (rows, icons) = source_rows(s);
    p.d.tall_list(
        "sources",
        rows,
        icons,
        0,
        LEFT,
        p.y + 22.0,
        RIGHT - LEFT,
        LIST_H,
    );
    let y = p.y + 30.0 + LIST_H;
    p.d.button("source_add", "Add…", LEFT, y, 76.0, false);
    p.d.button("source_change", "Change…", LEFT + 84.0, y, 84.0, false);
    p.d.button("source_remove", "Remove", LEFT + 176.0, y, 76.0, false);
    p.y = y + 32.0;
    p.toggle("source_on", "Use Fonts from This Source", &[], false);
    let y = p.row("Folder Levels to Search", &[("", "From 0 to 7.")], 40.0);
    p.d.field(
        "font_levels",
        &s.font_folder_levels.to_string(),
        RIGHT - 40.0,
        y,
        40.0,
    );
    let mut notes = vec![
        format!(
            "Up to {} sources: a folder, an app or a single font file.",
            settings::MAX_FONT_FOLDERS
        ),
        "Their fonts are available only in Quill, while the source is in use.".to_string(),
        "Moving or removing a source can change how documents look.".to_string(),
    ];
    if SOURCES_CUT_SHORT.get() {
        notes.push("The last search stopped early, so some fonts may be missing.".to_string());
    }
    let ids = ["source_help", "source_help2", "source_help3", "source_cut"];
    for (k, (id, note)) in ids.into_iter().zip(&notes).enumerate() {
        p.d.note(
            id,
            note,
            LEFT,
            p.y + 8.0 + k as f32 * HELP_LINE,
            RIGHT - LEFT,
        );
    }
    sync_sources(p.d, s, 0);
}

/// The list's rows, "name\nwhere", and the path each row's icon comes from.
fn source_rows(s: &settings::Settings) -> (Vec<String>, Vec<std::path::PathBuf>) {
    s.font_folders
        .iter()
        .map(|f| {
            let mut detail = shorten_to(&f.path, 64);
            if !f.enabled {
                detail.push_str("  (not in use)");
            }
            (
                format!("{}\n{detail}", source_name(&f.path)),
                f.path.clone(),
            )
        })
        .unzip()
}

/// What a source is called in the list: its folder or file name, and an
/// app's name without ".app".
fn source_name(path: &std::path::Path) -> String {
    let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
        return path.to_string_lossy().into_owned();
    };
    match name.rsplit_once('.') {
        Some((app, ext)) if ext.eq_ignore_ascii_case("app") && !app.is_empty() => app.to_string(),
        _ => name,
    }
}

/// Show `s`'s sources with row `selected` chosen, and set the checkbox and
/// buttons for it.
fn sync_sources(d: &mut Dialog, s: &settings::Settings, selected: usize) {
    let (rows, icons) = source_rows(s);
    d.set_tall_rows("sources", rows, icons, selected);
    let chosen = d
        .list_selected("sources")
        .and_then(|i| s.font_folders.get(i));
    d.set_on("source_on", chosen.is_some_and(|f| f.enabled));
    for id in ["source_on", "source_change", "source_remove"] {
        d.enable(id, chosen.is_some());
    }
    d.enable(
        "source_add",
        s.font_folders.len() < settings::MAX_FONT_FOLDERS,
    );
}

/// Whether `id` is an item of the font sources dialog that changes its list.
pub fn is_source_item(id: &str) -> bool {
    SOURCE_ITEMS.contains(&id)
}

/// Act on a row chosen, the checkbox, or Add, Change or Remove.
pub fn font_sources_event(id: &str, d: &mut Dialog, s: &mut settings::Settings) {
    let chosen = d
        .list_selected("sources")
        .filter(|&i| i < s.font_folders.len());
    let mut selected = chosen.unwrap_or(0);
    match id {
        "source_on" => {
            if let Some(i) = chosen {
                s.font_folders[i].enabled = d.is_on("source_on");
            }
        }
        "source_add" => {
            if s.font_folders.len() < settings::MAX_FONT_FOLDERS
                && let Some(path) = choose_font_source(None)
                && let Ok(i) = add_source_in(s, path)
            {
                selected = i;
            }
        }
        "source_change" => {
            if let Some(i) = chosen
                && let Some(path) = choose_font_source(Some(&s.font_folders[i].path))
            {
                selected = change_source_in(s, i, path);
            }
        }
        "source_remove" => {
            if let Some(i) = chosen {
                s.font_folders.remove(i);
                selected = i.min(s.font_folders.len().saturating_sub(1));
            }
        }
        _ => {}
    }
    sync_sources(d, s, selected);
}

/// Add `path` as a source in use and say which row it is. One already
/// listed is switched on rather than listed twice. Err when the list is full.
pub fn add_source_in(s: &mut settings::Settings, path: std::path::PathBuf) -> Result<usize, ()> {
    if let Some(i) = s.font_folders.iter().position(|f| f.path == path) {
        s.font_folders[i].enabled = true;
        return Ok(i);
    }
    if s.font_folders.len() >= settings::MAX_FONT_FOLDERS {
        return Err(());
    }
    s.font_folders.push(settings::FontFolder {
        path,
        enabled: true,
    });
    Ok(s.font_folders.len() - 1)
}

/// Put `path` in row `i`, switched on, and say which row now holds it: the
/// row that already had it when it was listed, with `i` left alone.
fn change_source_in(s: &mut settings::Settings, i: usize, path: std::path::PathBuf) -> usize {
    if let Some(at) = s.font_folders.iter().position(|f| f.path == path) {
        return at;
    }
    s.font_folders[i] = settings::FontFolder {
        path,
        enabled: true,
    };
    i
}

/// A path for the list: the home folder as ~, and the middle cut out when
/// it is longer than `max` characters.
fn shorten_to(path: &std::path::Path, max: usize) -> String {
    let mut text = path.to_string_lossy().into_owned();
    if let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from)
        && let Ok(rest) = path.strip_prefix(&home)
    {
        text = format!("~/{}", rest.display());
    }
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return text;
    }
    let head: String = chars[..max / 3].iter().collect();
    let tail: String = chars[chars.len() - (max - max / 3 - 1)..].iter().collect();
    format!("{head}…{tail}")
}

/// Ask for a font folder, app or font file, starting at `current`, and
/// refuse one that is too broad to search. None when nothing usable was
/// chosen.
pub fn choose_font_source(current: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    let start = current.map(|p| {
        if p.is_file() {
            p.parent().unwrap_or(p)
        } else {
            p
        }
    });
    let path = pick_font_source(start)?;
    if let Some(why) = quill_layout::fonts::source_refusal(&path) {
        crate::app::warn(
            "Quill cannot use this as a font source.",
            &format!("{why} Choose a folder that holds fonts, an application, or a font file."),
        );
        return None;
    }
    Some(path)
}

fn pick_font_source(directory: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let picked = crate::mac_dialog::pick_font_folder(directory);
        if let Some(path) = &picked {
            crate::bookmarks::remember(path);
        }
        picked
    }
    #[cfg(not(target_os = "macos"))]
    {
        let mut dialog = crate::file_dialog::FileDialog::new().set_title("Choose a Font Folder");
        if let Some(directory) = directory {
            dialog = dialog.set_directory(directory);
        }
        dialog.pick_folder()
    }
}

/// The installed families as plain rows, with `name` listed first when it
/// is not installed so saving does not change it, and the row for `name`.
fn plain_families(
    families: &[quill_layout::FontFamilyInfo],
    name: &str,
) -> (Vec<quill_layout::FontFamilyInfo>, usize) {
    let mut list: Vec<quill_layout::FontFamilyInfo> =
        families.iter().map(|f| f.without_faces()).collect();
    if !list.iter().any(|f| f.name.eq_ignore_ascii_case(name)) {
        list.insert(
            0,
            quill_layout::FontFamilyInfo::missing(name).without_faces(),
        );
    }
    let at = list
        .iter()
        .position(|f| f.name.eq_ignore_ascii_case(name))
        .unwrap_or(0);
    (list, at)
}

/// After the Default Font's family changes: Bold and Italic stay if the new
/// family has that face, else it is the family's plain face. The window is
/// then built again so its Style pop-up lists the new family's faces.
pub fn font_changed(families: &[quill_layout::FontFamilyInfo], s: &mut settings::Settings) {
    let keeps = families
        .iter()
        .find(|f| f.has_font(&s.font))
        .is_some_and(|f| f.face_of(&s.font, s.font_bold, s.font_italic).is_some());
    if !keeps {
        s.font_bold = false;
        s.font_italic = false;
    }
}

/// A face chosen in the Default Font's Style pop-up: its font name, Bold
/// and Italic ("Avenir Light" in italic for Light Oblique).
pub fn style_changed(
    families: &[quill_layout::FontFamilyInfo],
    d: &Dialog,
    s: &mut settings::Settings,
) {
    let family = d.selected_text("font");
    let face = families
        .iter()
        .find(|f| f.name.eq_ignore_ascii_case(&family))
        .and_then(|f| f.faces.get(d.selected("style")));
    if let Some(face) = face {
        s.font = face.font.clone();
        s.font_bold = face.bold;
        s.font_italic = face.italic;
    }
}

/// Capture the current panel in the shared draft.
pub fn changed_in(panel: usize, d: &mut Dialog, id: &str, s: &mut settings::Settings) {
    if id == "sizes" {
        let z = SIZES[d.selected("sizes").min(SIZES.len() - 1)];
        d.set_field("size", z);
    }
    if matches!(id, "paper" | "paper_w" | "paper_h") {
        let wide = s.document.page_width > s.document.page_height;
        crate::page_dialogs::paper_changed(d, id, wide, s.unit);
        if let Some(size) = crate::page_dialogs::read_default_paper(d, &s.document) {
            (s.document.page_width, s.document.page_height) = size;
        }
    }
    let on = |id| d.is_on(id);
    match panel {
        0 => {
            let unit = Unit::ALL[d.selected("unit").min(Unit::ALL.len() - 1)];
            {
                s.name = d.field_text("name");
                s.initials = d.field_text("initials");
                s.unit = unit;
                s.auto_links = on("autolinks");
                s.formatted_clipboard = on("fmtclip");
                s.auto_lists = on("autolists");
            }
        }
        1 => {
            s.show_hidden = on("hidden");
            s.text_boundaries = on("boundaries");
            s.table_gridlines = on("gridlines");
            s.default_view = settings::DefaultView::ALL
                .get(d.selected("defaultview"))
                .copied()
                .unwrap_or_default();
            s.open_with_ruler = on("ruler");
            s.open_with_formatting_toolbar = on("formatting");
            s.open_with_paragraph_toolbar = on("paragraph");
            s.recent_files = on("recent");
            s.appearance = settings::Appearance::ALL
                .get(d.selected("appearance"))
                .copied()
                .unwrap_or_default();
            if id == "ui_size" {
                s.interface_scale =
                    INTERFACE_SIZES[d.selected("ui_size").min(INTERFACE_SIZES.len() - 1)];
            }
            // Only a choice made here changes it: the list rounds an odd zoom
            // left by the toolbar to the nearest whole percent.
            if id == "defaultzoom" {
                let (zooms, _) = zoom_choices(s.document_zoom);
                if let Some(z) = zooms.get(d.selected("defaultzoom")) {
                    s.document_zoom = *z as f64;
                }
            }
        }
        2 => {
            s.interpret_rtf = on("rtf");
            s.make_backup = on("backup");
            s.foreign_as_quill = on("foreign_quill");
            s.reopen = settings::Reopen::ALL
                .get(d.selected("reopen"))
                .copied()
                .unwrap_or_default();
        }
        TOOLBAR_PANEL => {
            s.view_toolbar = on("viewtb");
            s.paragraph_toolbar_tabs = on("tabbuttons");
        }
        SPELLING_PANEL => {
            s.always_suggest = on("suggest");
            s.spelling_as_you_type = on("live_spelling");
            s.words_to_system = d.selected("add_words") == 1;
            s.ignore_uppercase = on("upper");
            s.ignore_numbers = on("numbers");
        }
        FONT_SOURCES_PANEL => {
            if let Ok(levels) = d.field_text("font_levels").trim().parse::<u8>()
                && levels <= settings::MAX_FONT_LEVELS
            {
                s.font_folder_levels = levels;
            }
        }
        ADVANCED_PANEL => {
            s.smart_quotes = on("smart");
            if id == "autosave"
                && let Some(&(_, secs)) = AUTOSAVE.get(d.selected("autosave"))
            {
                s.autosave_secs = secs;
            }
            if id == "autosave_alert"
                && let Some(&how) = settings::AutosaveAlert::ALL.get(d.selected("autosave_alert"))
            {
                s.autosave_failures = how;
            }
            if let Ok(count) = d.field_text("recent_count").trim().parse::<usize>()
                && (1..=50).contains(&count)
            {
                s.recent_count = count;
            }
        }
        DEFAULT_FONT_PANEL => {
            let font = d.selected_text("font");
            let size: Option<f32> = d.field_text("size").trim().parse().ok();
            s.show_private_fonts = on("private_fonts");
            s.ligatures = on("ligatures");
            {
                // The family pop-up names a family; the face in it is the
                // Style pop-up's (see style_changed), so only a new family
                // changes the font here.
                if id == "font" && !font.is_empty() {
                    s.font = font;
                }
                if let Some(z) = size.filter(|z| (1.0..=1638.0).contains(z)) {
                    s.size = (z * 2.0).round() as u16;
                }
                for (font_id, size_id, font, size) in [
                    (
                        "md_source_font",
                        "md_source_size",
                        &mut s.markdown_source_font,
                        &mut s.markdown_source_size,
                    ),
                    (
                        "md_display_font",
                        "md_display_size",
                        &mut s.markdown_display_font,
                        &mut s.markdown_display_size,
                    ),
                ] {
                    let chosen = d.selected_text(font_id);
                    if !chosen.is_empty() {
                        *font = chosen;
                    }
                    // The shown size is rounded, so only a size the person
                    // changed is read back.
                    let typed = d.field_text(size_id);
                    if let Ok(z) = typed.trim().parse::<f32>()
                        && (1.0..=1638.0).contains(&z)
                        && crate::bars::format_size(*size) != typed.trim()
                    {
                        *size = (z * 2.0).round() as u16;
                    }
                }
                // A field left as it was, or not a number, keeps its value.
                let pct = |id: &str, old: u16, range: std::ops::RangeInclusive<u16>| {
                    d.field_text(id)
                        .trim()
                        .trim_end_matches('%')
                        .parse::<u16>()
                        .map_or(old, |n| n.clamp(*range.start(), *range.end()))
                };
                let sc = &mut s.document.scripts;
                use quill_core::ScriptSizes as Sizes;
                sc.raise = pct("raise", sc.raise, Sizes::OFFSETS);
                sc.super_size = pct("supsize", sc.super_size, Sizes::SIZES);
                sc.drop = pct("drop", sc.drop, Sizes::OFFSETS);
                sc.sub_size = pct("subsize", sc.sub_size, Sizes::SIZES);
            }
        }
        // Colors has no switches or fields to read back here.
        _ => {}
    }
}

/// Saved colors use the same two-line list and controls as Font Sources.
fn colors_panel(p: &mut Rows, s: &settings::Settings) {
    p.d.text_in("Use these colors in any document.", LEFT, p.y, RIGHT - LEFT);
    p.d.swatch_list(
        "saved_colors",
        LEFT,
        p.y + 22.0,
        RIGHT - LEFT,
        LIST_H,
        "saved_color_edit",
    );
    let y = p.y + 30.0 + LIST_H;
    p.d.button("saved_color_add", "Add…", LEFT, y, 76.0, false);
    p.d.button("saved_color_edit", "Edit…", LEFT + 84.0, y, 84.0, false);
    p.d.button("saved_color_remove", "Remove", LEFT + 176.0, y, 76.0, false);
    p.d.note("saved_color_count", "", RIGHT - 150.0, y + 5.0, 150.0);
    sync_colors(p.d, s, 0);
}

pub fn sync_colors(d: &mut Dialog, s: &settings::Settings, selected: usize) {
    let rows = s
        .named_colors
        .iter()
        .map(|(rgb, name)| {
            let name = if name.is_empty() {
                "Unnamed Color"
            } else {
                name
            };
            let name = name.replace(['\r', '\n'], " ");
            format!(
                "{name}\n{}",
                crate::palette::hex(quill_core::props::Rgb(*rgb))
            )
        })
        .collect();
    d.set_rows("saved_colors", rows, selected);
    let count = s.named_colors.len();
    let limit = settings::MAX_NAMED_COLORS;
    d.enable("saved_color_add", count < limit);
    d.enable("saved_color_edit", count != 0);
    d.enable("saved_color_remove", count != 0);
    let label = if count == 0 {
        "No saved colors".to_owned()
    } else {
        format!("{count} of {limit} colors")
    };
    d.set_label("saved_color_count", &label);
}

pub fn saved_color_editor(color: Option<&(u32, String)>) -> Dialog {
    let mut d = Dialog::new(
        if color.is_some() {
            "Edit Color"
        } else {
            "Add Color"
        },
        320.0,
        136.0,
    );
    let (rgb, name) = color.map_or((0, ""), |(rgb, name)| (*rgb, name.as_str()));
    d.text("Name (optional)", 12.0, 17.0);
    d.field("name", name, 120.0, 14.0, 188.0);
    d.text("Hex", 12.0, 50.0);
    d.field(
        "hex",
        &crate::palette::hex(quill_core::props::Rgb(rgb)),
        120.0,
        47.0,
        95.0,
    );
    #[cfg(target_os = "macos")]
    d.swatch_button("pick_color", 227.0, 47.0, 36.0, 20.0, rgb);
    d.action_buttons(&[("cancel", "Cancel", 76.0, false), ("ok", "OK", 76.0, true)]);
    d.focus("hex");
    d
}

pub fn update_saved_color_editor(d: &mut Dialog) {
    let color = crate::palette::parse_hex(&d.field_text("hex"));
    d.enable("ok", color.is_some());
    if let Some(color) = color {
        d.set_swatch("pick_color", color.0);
    }
}

/// Apply only settings edited in Preferences, preserving unrelated changes made elsewhere.
/// Whether Reset Warnings has anything to bring back.
fn has_warnings_to_reset(s: &settings::Settings) -> bool {
    let mut reset = s.clone();
    settings::reset_warnings(&mut reset);
    reset != *s
}

/// Reset Warnings: bring the turned-off messages back in the draft, so
/// Save keeps it and Cancel does not.
pub fn reset_warnings(d: &mut Dialog, draft: &mut settings::Settings) {
    settings::reset_warnings(draft);
    d.enable("reset_warnings", false);
}

/// Reset Toolbar: back to the standard toolbar in the draft, so Save keeps
/// it and Cancel does not.
/// What Settings > Toolbar says while a window customizes the toolbar.
pub const TOOLBAR_BEING_EDITED: &str =
    "The toolbar is being customized. Click Done or Cancel there to reset it.";

pub fn restore_toolbar(d: &mut Dialog, draft: &mut settings::Settings) {
    draft.use_standard_toolbar = true;
    d.set_label("toolbar_state", toolbar_state_text(false));
    d.enable("restore_toolbar", false);
}

pub fn save(original: &mut settings::Settings, draft: &settings::Settings) {
    settings::update(|current| {
        macro_rules! copy_changes {
            ($($field:ident),* $(,)?) => {$(
                if draft.$field != original.$field {
                    current.$field.clone_from(&draft.$field);
                }
            )*};
        }
        copy_changes!(
            name,
            initials,
            unit,
            auto_links,
            formatted_clipboard,
            auto_lists,
            show_hidden,
            text_boundaries,
            table_gridlines,
            default_view,
            appearance,
            open_with_ruler,
            open_with_formatting_toolbar,
            open_with_paragraph_toolbar,
            recent_files,
            interpret_rtf,
            make_backup,
            foreign_as_quill,
            reopen,
            view_toolbar,
            paragraph_toolbar_tabs,
            use_standard_toolbar,
            always_suggest,
            spelling_as_you_type,
            words_to_system,
            ignore_uppercase,
            ignore_numbers,
            named_colors,
            font_folders,
            font_folder_levels,
            smart_quotes,
            interface_scale,
            autosave_secs,
            autosave_failures,
            recent_count,
            font,
            font_bold,
            font_italic,
            size,
            show_private_fonts,
            ligatures,
            suppressed,
            accepted_fonts,
            markdown_source_font,
            markdown_source_size,
            markdown_display_font,
            markdown_display_size,
            document_zoom,
            custom_dictionary,
        );
        if draft.document.page_width != original.document.page_width {
            current.document.page_width = draft.document.page_width;
        }
        if draft.document.page_height != original.document.page_height {
            current.document.page_height = draft.document.page_height;
        }
        if draft.document.scripts != original.document.scripts {
            current.document.scripts = draft.document.scripts;
        }
    });
    *original = draft.clone();
    crate::language::reload_dictionary();
}

#[cfg(test)]
pub fn changed(panel: usize, d: &mut Dialog, id: &str) {
    settings::update(|s| changed_in(panel, d, id, s));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialog::Kind;

    fn family(name: &str) -> quill_layout::FontFamilyInfo {
        let face = |label: &str, bold| quill_layout::FaceChoice {
            label: label.into(),
            font: name.into(),
            bold,
            italic: false,
            postscript: String::new(),
        };
        quill_layout::FontFamilyInfo {
            name: name.into(),
            draws_name: true,
            faces: vec![face("Regular", false), face("Bold", true)],
        }
    }

    #[test]
    fn default_font_menu_lists_families_with_their_styles() {
        settings::update(|s| *s = settings::Settings::default());
        settings::update(|s| s.font = "Georgia".into());
        let d = preferences(DEFAULT_FONT_PANEL, &[family("Arial"), family("Georgia")]);
        assert_eq!(d.options("font"), ["Arial", "Georgia"]);
        assert_eq!(d.selected_text("font"), "Georgia");
        // A saved font that is not installed stays listed and selected.
        settings::update(|s| s.font = "Gone Sans".into());
        let d = preferences(DEFAULT_FONT_PANEL, &[family("Arial")]);
        assert_eq!(d.options("font"), ["Gone Sans", "Arial"]);
        assert_eq!(d.selected_text("font"), "Gone Sans");
        settings::update(|s| *s = settings::Settings::default());
    }

    #[test]
    fn show_private_fonts_is_off_until_chosen_and_is_saved() {
        settings::update(|s| *s = settings::Settings::default());
        let mut original = settings::get();
        let mut draft = original.clone();
        assert!(!draft.show_private_fonts);
        let mut d = preferences_with(DEFAULT_FONT_PANEL, &[family("Arial")], &draft);
        assert!(!d.is_on("private_fonts"));
        d.set_on("private_fonts", true);
        changed_in(DEFAULT_FONT_PANEL, &mut d, "private_fonts", &mut draft);
        save(&mut original, &draft);
        assert!(settings::get().show_private_fonts);
        let back = settings::Settings::from_text(&settings::get().to_text());
        assert!(back.show_private_fonts);
        settings::update(|s| *s = settings::Settings::default());
    }

    #[test]
    fn ligatures_are_on_until_turned_off_and_the_choice_is_saved() {
        settings::update(|s| *s = settings::Settings::default());
        let mut original = settings::get();
        let mut draft = original.clone();
        assert!(draft.ligatures);
        let mut d = preferences_with(DEFAULT_FONT_PANEL, &[family("Arial")], &draft);
        assert!(d.is_on("ligatures"));
        // It sits under Show Private System Fonts.
        let rect = |id: &str| d.items.iter().find(|i| i.id == id).unwrap().rect;
        assert!(rect("ligatures").y >= rect("private_fonts").bottom());
        d.set_on("ligatures", false);
        changed_in(DEFAULT_FONT_PANEL, &mut d, "ligatures", &mut draft);
        save(&mut original, &draft);
        assert!(!settings::get().ligatures);
        let back = settings::Settings::from_text(&settings::get().to_text());
        assert!(!back.ligatures);
        assert!(settings::Settings::from_text("").ligatures);
        settings::update(|s| *s = settings::Settings::default());
    }

    #[test]
    fn saving_keeps_every_choice_the_font_panel_makes() {
        settings::update(|s| *s = settings::Settings::default());
        settings::update(|s| s.font = "Georgia".into());
        let families = [family("Arial"), family("Georgia")];
        let mut original = settings::get();
        let existing = original.new_document();
        let saved_document = quill_formats::native::write(&existing, 0);
        let mut draft = original.clone();
        let mut d = preferences_with(DEFAULT_FONT_PANEL, &families, &draft);
        d.set_selected("font", 0);
        changed_in(DEFAULT_FONT_PANEL, &mut d, "font", &mut draft);
        let mut d = preferences_with(DEFAULT_FONT_PANEL, &families, &draft);
        d.set_selected("style", 1);
        d.set_field("raise", "40");
        // As the window's Save does.
        changed_in(DEFAULT_FONT_PANEL, &mut d, "save", &mut draft);
        style_changed(&families, &d, &mut draft);
        save(&mut original, &draft);
        let s = settings::get();
        assert_eq!(
            (s.font.as_str(), s.font_bold, s.font_italic),
            ("Arial", true, false)
        );
        assert_eq!(s.document.scripts.raise, 40);

        let reopened_settings = settings::Settings::from_text(&s.to_text());
        let new = reopened_settings.new_document();
        let normal = new.styles.normal_character();
        let format = new.styles.character(normal).unwrap().format;
        assert_eq!(new.font_name(format.props.font), "Arial");
        assert!(format.props.bold);
        assert!(
            new.styles
                .styles
                .iter()
                .all(|style| style.character == normal)
        );
        assert_eq!(quill_formats::native::write(&existing, 0), saved_document);
        let reopened = quill_formats::native::read(&saved_document).unwrap();
        assert_eq!(reopened.styles, existing.styles);
        assert_eq!(reopened.main, existing.main);
        assert_eq!(reopened.fonts, existing.fonts);
        assert_eq!(
            reopened.font_name(reopened.styles.get(0).chp.font),
            "Georgia"
        );
        settings::update(|s| *s = settings::Settings::default());
    }

    #[test]
    #[ignore = "the Markdown font rows are hidden for now"]
    fn saving_keeps_the_markdown_fonts() {
        settings::update(|s| *s = settings::Settings::default());
        let families = [family("Arial"), family("Georgia")];
        let mut original = settings::get();
        let mut draft = original.clone();
        let mut d = preferences_with(DEFAULT_FONT_PANEL, &families, &draft);
        // The saved fonts are not installed here, so each is listed first.
        d.set_selected("md_source_font", 2);
        d.set_selected("md_display_font", 1);
        d.set_field("md_source_size", "13");
        d.set_field("md_display_size", "15");
        changed_in(DEFAULT_FONT_PANEL, &mut d, "save", &mut draft);
        save(&mut original, &draft);
        let s = settings::get();
        assert_eq!(
            (
                s.markdown_source_font.as_str(),
                s.markdown_source_size,
                s.markdown_display_font.as_str(),
                s.markdown_display_size
            ),
            ("Georgia", 26, "Arial", 30)
        );
        // And they reach the file and come back.
        let back = settings::Settings::from_text(&s.to_text());
        assert_eq!(back.markdown_display_size, 30);
        settings::update(|s| *s = settings::Settings::default());
    }

    #[test]
    fn the_default_fonts_bold_and_italic_choices_are_kept_and_used() {
        settings::update(|s| *s = settings::Settings::default());
        settings::update(|s| s.font = "Georgia".into());
        let mut arial = family("Arial");
        arial.faces.push(quill_layout::FaceChoice {
            label: "Bold Italic".into(),
            font: "Arial".into(),
            bold: true,
            italic: true,
            postscript: String::new(),
        });
        let mut plain = family("Plain Sans");
        plain.faces.truncate(1);
        let families = [arial, family("Georgia"), plain];
        let mut d = preferences(DEFAULT_FONT_PANEL, &families);
        // The family pop-up has no submenus; the Style pop-up lists the
        // chosen family's faces.
        d.set_selected("font", 0);
        settings::update(|s| font_changed(&families, s));
        changed(DEFAULT_FONT_PANEL, &mut d, "font");
        let mut d = preferences(DEFAULT_FONT_PANEL, &families);
        assert_eq!(d.options("style"), ["Regular", "Bold", "Bold Italic"]);
        d.set_selected("style", 2);
        settings::update(|s| {
            changed_in(DEFAULT_FONT_PANEL, &mut d, "style", s);
            style_changed(&families, &d, s);
        });
        let s = settings::get();
        assert_eq!(
            (s.font.as_str(), s.font_bold, s.font_italic),
            ("Arial", true, true)
        );
        // They are written to the settings file and read back.
        let back = settings::Settings::from_text(&s.to_text());
        assert_eq!((back.font_bold, back.font_italic), (true, true));
        // New documents start in them: Normal, and a style based on it.
        let doc = s.new_document();
        let normal = doc.styles.get(0).chp;
        assert!(normal.bold && normal.italic);
        let note = doc.styles.find("footnote text").unwrap();
        assert!(doc.styles.get(note).chp.italic);
        // Changing only the size leaves the style as it was, and so does a
        // window built again.
        d.set_field("size", "14");
        changed(DEFAULT_FONT_PANEL, &mut d, "size");
        assert!(settings::get().font_bold);
        let d = preferences(DEFAULT_FONT_PANEL, &families);
        assert_eq!(d.selected_text("style"), "Bold Italic");
        // A family with only one face takes the Style back to its plain face.
        let mut d = d;
        d.set_selected("font", 2);
        changed(DEFAULT_FONT_PANEL, &mut d, "font");
        settings::update(|s| font_changed(&families, s));
        assert!(!settings::get().font_bold && !settings::get().font_italic);
        let d = preferences(DEFAULT_FONT_PANEL, &families);
        assert_eq!(d.options("style"), ["Regular"]);
        settings::update(|s| *s = settings::Settings::default());
    }

    #[test]
    fn reopen_documents_preference_saves_and_reads_back() {
        settings::update(|s| *s = settings::Settings::default());
        let mut d = preferences(2, &[]);
        assert_eq!(d.selected("reopen"), 2);
        d.set_selected("reopen", 0);
        changed(2, &mut d, "reopen");
        assert_eq!(settings::get().reopen, settings::Reopen::Always);
        settings::update(|s| s.last_session = vec!["/a/One.qwp".into(), "/b/Two.rtf".into()]);
        let back = settings::Settings::from_text(&settings::get().to_text());
        assert_eq!(back.reopen, settings::Reopen::Always);
        assert_eq!(back.last_session, settings::get().last_session);
        for item in &d.items {
            assert!(
                item.rect.right() <= d.width,
                "{} falls outside Preferences",
                item.id
            );
        }
        settings::update(|s| *s = settings::Settings::default());
    }

    #[test]
    fn the_autosave_failure_setting_is_chosen_in_advanced_and_saved() {
        settings::update(|s| *s = settings::Settings::default());
        assert_eq!(
            settings::get().autosave_failures,
            settings::AutosaveAlert::WarningAndStatus
        );
        let mut d = preferences(ADVANCED_PANEL, &[]);
        d.set_selected("autosave_alert", 2);
        changed(ADVANCED_PANEL, &mut d, "autosave_alert");
        assert_eq!(
            settings::get().autosave_failures,
            settings::AutosaveAlert::Nothing
        );
        let text = settings::get().to_text();
        assert!(text.contains("autosave_failures = none"));
        let back = settings::Settings::from_text(&text);
        assert_eq!(back.autosave_failures, settings::AutosaveAlert::Nothing);
        assert_eq!(
            settings::Settings::from_text("autosave_failures = bogus\n").autosave_failures,
            settings::AutosaveAlert::WarningAndStatus
        );
        settings::update(|s| *s = settings::Settings::default());
    }

    #[test]
    fn recent_count_and_save_format_preferences_are_live_and_bounded() {
        settings::update(|s| *s = settings::Settings::default());
        assert_eq!(settings::get().recent_count, 10);
        let mut d = preferences(ADVANCED_PANEL, &[]);
        d.set_field("recent_count", "25");
        changed(ADVANCED_PANEL, &mut d, "recent_count");
        assert_eq!(settings::get().recent_count, 25);
        d.set_field("recent_count", "0");
        changed(ADVANCED_PANEL, &mut d, "recent_count");
        assert_eq!(settings::get().recent_count, 25);
        let mut d = preferences(2, &[]);
        assert!(d.is_on("foreign_quill"));
        d.set_on("foreign_quill", false);
        changed(2, &mut d, "foreign_quill");
        assert!(!settings::get().foreign_as_quill);
        settings::update(|s| *s = settings::Settings::default());
    }

    #[test]
    fn custom_dictionary_is_default_but_system_is_an_explicit_preference() {
        settings::update(|s| *s = settings::Settings::default());
        let mut d = preferences(SPELLING_PANEL, &[]);
        assert_eq!(d.selected("add_words"), 0);
        assert!(d.is_enabled("dictionary_new"));
        assert!(d.is_enabled("dictionary_choose"));
        d.set_selected("add_words", 1);
        changed(SPELLING_PANEL, &mut d, "add_words");
        assert!(settings::get().words_to_system);
        settings::update(|s| *s = settings::Settings::default());
    }

    #[test]
    fn live_spelling_checkbox_applies_and_fits_the_panel() {
        settings::update(|s| *s = settings::Settings::default());
        let mut d = preferences(SPELLING_PANEL, &[]);
        assert!(d.is_on("live_spelling"));
        d.set_on("live_spelling", false);
        changed(SPELLING_PANEL, &mut d, "live_spelling");
        assert!(!settings::get().spelling_as_you_type);
        assert!(!settings::Settings::from_text(&settings::get().to_text()).spelling_as_you_type);
        for item in &d.items {
            assert!(
                item.rect.bottom() <= d.height,
                "{} falls outside Preferences",
                item.id
            );
        }
        settings::update(|s| *s = settings::Settings::default());
    }

    #[test]
    fn leaving_colors_keeps_the_font_switches() {
        let mut draft = settings::get();
        draft.ligatures = true;
        draft.show_private_fonts = true;
        let mut d = preferences_with(COLORS_PANEL, &[family("Arial")], &draft);
        changed_in(COLORS_PANEL, &mut d, "panel", &mut draft);
        assert!(draft.ligatures);
        assert!(draft.show_private_fonts);
    }

    #[test]
    fn every_panel_builds() {
        for p in 0..PANELS.len() {
            let d = preferences(p, &[family("Arial")]);
            assert!(d.close_box);
            assert!(d.modeless);
            assert!(
                !d.items
                    .iter()
                    .any(|item| matches!(item.kind, crate::dialog::Kind::Custom))
            );
            assert_eq!(d.list_selected("panel"), Some(p));
            for id in ["cancel", "save", "ok"] {
                let button = d.items.iter().find(|i| i.id == id).unwrap();
                assert!(button.rect.bottom() <= d.height);
                assert!(button.rect.y >= d.height - 40.0);
            }
            assert!(
                d.items
                    .iter()
                    .filter(|i| !["cancel", "save", "ok"].contains(&i.id))
                    .all(|i| i.rect.bottom() <= d.height - 44.0)
            );
            assert!(
                d.items
                    .iter()
                    .filter(|item| !item.enabled)
                    .all(|item| item.id == "reset_warnings"
                        || item.id == "restore_toolbar"
                        || is_source_item(item.id)
                        || item.id.starts_with("saved_color_")),
                "only Reset Warnings, Reset Toolbar and the source buttons start off"
            );
        }
    }

    #[test]
    fn reset_toolbar_waits_for_save() {
        settings::update(|s| {
            s.editable_toolbar = Some("-".into());
            s.use_standard_toolbar = false;
        });
        let mut original = settings::get();
        let mut draft = original.clone();
        let mut d = preferences_with(TOOLBAR_PANEL, &[], &draft);
        assert!(d.is_enabled("restore_toolbar"));
        restore_toolbar(&mut d, &mut draft);
        assert!(!d.is_enabled("restore_toolbar"));
        // Cancel saves nothing, so the toolbar stays customized.
        assert!(toolbar_customized(&settings::get()));
        save(&mut original, &draft);
        assert!(!toolbar_customized(&settings::get()));
        settings::update(|s| *s = settings::Settings::default());
    }

    #[test]
    fn reset_toolbar_waits_while_a_window_customizes_it() {
        settings::update(|s| {
            s.editable_toolbar = Some("-".into());
            s.use_standard_toolbar = false;
        });
        crate::editable_toolbar::set_editing(true);
        let d = preferences_with(TOOLBAR_PANEL, &[], &settings::get());
        assert!(!d.is_enabled("restore_toolbar"));
        assert_eq!(d.item_label("toolbar_state"), TOOLBAR_BEING_EDITED);
        crate::editable_toolbar::set_editing(false);
        let d = preferences_with(TOOLBAR_PANEL, &[], &settings::get());
        assert!(d.is_enabled("restore_toolbar"));
        settings::update(|s| *s = settings::Settings::default());
    }

    #[test]
    fn changes_take_effect_at_once() {
        let mut d = preferences(0, &[]);
        d.set_field("name", "Ada");
        d.set_selected("unit", 1);
        changed(0, &mut d, "unit");
        let s = settings::get();
        assert_eq!(s.name, "Ada");
        assert_eq!(s.unit, Unit::Cm);
        settings::update(|s| *s = settings::Settings::default());
    }

    #[test]
    fn interface_size_is_a_live_view_preference() {
        let mut d = preferences(1, &[]);
        assert_eq!(d.selected_text("ui_size"), "100%");
        let largest = INTERFACE_SIZES.len() - 1;
        d.set_selected("ui_size", largest);
        changed(1, &mut d, "ui_size");
        assert_eq!(settings::get().interface_scale, 175);
        assert_eq!(preferences(1, &[]).selected_text("ui_size"), "175%");
        settings::update(|s| *s = settings::Settings::default());
    }

    #[test]
    fn appearance_is_chosen_in_the_view_panel() {
        let mut d = preferences(1, &[]);
        assert_eq!(d.selected("appearance"), 0);
        d.set_selected("appearance", 2);
        changed(1, &mut d, "appearance");
        assert_eq!(settings::get().appearance, settings::Appearance::Dark);
        let d = preferences(1, &[]);
        assert_eq!(d.selected("appearance"), 2);
        settings::update(|s| *s = settings::Settings::default());
    }

    #[test]
    fn recent_files_is_a_live_view_preference() {
        let mut d = preferences(1, &[]);
        d.set_on("recent", false);
        changed(1, &mut d, "recent");
        assert!(!settings::get().recent_files);
        settings::update(|s| *s = settings::Settings::default());
    }
    #[test]
    fn superscript_and_subscript_amounts_are_set_in_default_font() {
        settings::update(|s| *s = settings::Settings::default());
        let mut d = preferences(DEFAULT_FONT_PANEL, &[family("Georgia")]);
        assert_eq!(d.field_text("raise"), "33");
        d.set_field("raise", "25");
        d.set_field("supsize", "100%");
        d.set_field("subsize", "nonsense");
        changed(DEFAULT_FONT_PANEL, &mut d, "raise");
        let sc = settings::get().document.scripts;
        assert_eq!(
            (sc.raise, sc.super_size, sc.drop, sc.sub_size),
            (25, 100, 17, 67)
        );
        let back = settings::Settings::from_text(&settings::get().to_text());
        assert_eq!(back.document.scripts, sc);
        // New documents take them.
        assert_eq!(settings::get().new_document().props.scripts, sc);
        settings::update(|s| *s = settings::Settings::default());
    }

    #[test]
    fn default_zoom_is_chosen_in_the_view_panel() {
        settings::update(|s| *s = settings::Settings::default());
        settings::update(|s| s.document_zoom = 133.0);
        let mut d = preferences(1, &[]);
        // An odd zoom from the toolbar is listed so it shows as it is.
        let (zooms, at) = zoom_choices(133.0);
        assert_eq!(zooms[at], 133);
        assert_eq!(d.selected("defaultzoom"), at);
        let z125 = zooms.iter().position(|z| *z == 125).unwrap();
        d.set_selected("defaultzoom", z125);
        changed(1, &mut d, "defaultzoom");
        assert_eq!(settings::get().document_zoom, 125.0);
        // Another change in the panel leaves it alone.
        changed(1, &mut d, "hidden");
        assert_eq!(settings::get().document_zoom, 125.0);
        settings::update(|s| *s = settings::Settings::default());
    }

    #[test]
    fn default_paper_is_persistent_and_only_affects_new_documents() {
        settings::update(|s| *s = settings::Settings::default());
        let existing = settings::get().new_document();
        let mut d = preferences(0, &[]);
        d.set_selected("paper", 2);
        changed(0, &mut d, "paper");
        let s = settings::get();
        assert_eq!(
            (s.document.page_width, s.document.page_height),
            (11906, 16838)
        );
        assert_eq!(existing.props.page_width, 12240);
        assert_eq!(
            settings::Settings::from_text(&s.to_text())
                .new_document()
                .props
                .page_width,
            11906
        );
    }

    fn folder(path: &str, enabled: bool) -> settings::FontFolder {
        settings::FontFolder {
            path: path.into(),
            enabled,
        }
    }

    #[test]
    fn font_sources_list_names_over_paths_and_toggle_the_chosen_row() {
        let mut s = settings::Settings {
            font_folders: vec![
                folder("/Fonts/Google", true),
                folder("/Applications/Microsoft Word.app", true),
                folder("/Fonts/Carlito-Regular.ttf", false),
            ],
            ..Default::default()
        };
        let mut d = preferences_with(FONT_SOURCES_PANEL, &[], &s);
        let rows = match d.item("sources").map(|i| &i.kind) {
            Some(Kind::List { rows, icons, .. }) => {
                assert_eq!(icons.len(), 3);
                rows.clone()
            }
            _ => panic!("expected the source list"),
        };
        assert_eq!(rows[0], "Google\n/Fonts/Google");
        assert_eq!(rows[1], "Microsoft Word\n/Applications/Microsoft Word.app");
        assert_eq!(
            rows[2],
            "Carlito-Regular.ttf\n/Fonts/Carlito-Regular.ttf  (not in use)"
        );
        assert!(d.is_on("source_on"), "the first row is in use");
        d.select_row("sources", 2);
        font_sources_event("sources", &mut d, &mut s);
        assert!(!d.is_on("source_on"));
        assert!(!s.font_folders[2].enabled, "choosing a row changes nothing");
        d.set_on("source_on", true);
        font_sources_event("source_on", &mut d, &mut s);
        assert!(s.font_folders[2].enabled);
        assert!(s.font_folders[0].enabled && s.font_folders[1].enabled);
        // An off source keeps its place and survives a save and reload.
        s.font_folders[1].enabled = false;
        let back = settings::Settings::from_text(&s.to_text());
        assert_eq!(back.font_folders, s.font_folders);
        d.select_row("sources", 0);
        font_sources_event("source_remove", &mut d, &mut s);
        assert_eq!(s.font_folders.len(), 2);
        assert_eq!(d.list_selected("sources"), Some(0));
        for item in &d.items {
            assert!(item.rect.right() <= d.width, "{} is too wide", item.id);
            assert!(item.rect.bottom() <= d.height, "{} is too low", item.id);
        }
    }

    #[test]
    fn an_empty_source_list_offers_only_add() {
        let s = settings::Settings::default();
        let d = preferences_with(FONT_SOURCES_PANEL, &[], &s);
        assert_eq!(d.list_selected("sources"), None);
        assert!(d.is_enabled("source_add"));
        assert!(!d.is_enabled("source_change") && !d.is_enabled("source_remove"));
        assert!(!d.is_enabled("source_on"));
    }

    #[test]
    fn font_search_depth_and_autosave_are_bounded_and_saved() {
        settings::update(|s| *s = settings::Settings::default());
        assert_eq!(settings::get().font_folder_levels, 4);
        assert_eq!(settings::get().autosave_secs, 30);
        let mut d = preferences(ADVANCED_PANEL, &[]);
        let mut sources = preferences(FONT_SOURCES_PANEL, &[]);
        sources.set_field("font_levels", "7");
        changed(FONT_SOURCES_PANEL, &mut sources, "font_levels");
        assert_eq!(settings::get().font_folder_levels, 7);
        sources.set_field("font_levels", "8");
        changed(FONT_SOURCES_PANEL, &mut sources, "font_levels");
        assert_eq!(settings::get().font_folder_levels, 7);
        d.set_selected("autosave", 4);
        changed(ADVANCED_PANEL, &mut d, "autosave");
        assert_eq!(settings::get().autosave_secs, 300);
        let back = settings::Settings::from_text(&settings::get().to_text());
        assert_eq!((back.font_folder_levels, back.autosave_secs), (7, 300));
        d.set_selected("autosave", 0);
        changed(ADVANCED_PANEL, &mut d, "autosave");
        assert_eq!(settings::get().autosave_secs, 0);
        assert_eq!(
            settings::Settings::from_text("font_folder_levels = 99\n").font_folder_levels,
            7
        );
        settings::update(|s| *s = settings::Settings::default());
    }

    #[test]
    fn sources_are_added_once_and_stop_at_the_limit() {
        let mut draft = settings::Settings::default();
        assert_eq!(add_source_in(&mut draft, "/Fonts/0".into()), Ok(0));
        draft.font_folders[0].enabled = false;
        assert_eq!(add_source_in(&mut draft, "/Fonts/0".into()), Ok(0));
        assert!(
            draft.font_folders[0].enabled,
            "adding it again switches it on"
        );
        for i in 1..20 {
            let _ = add_source_in(&mut draft, format!("/Fonts/{i}").into());
        }
        assert_eq!(draft.font_folders.len(), settings::MAX_FONT_FOLDERS);
        assert_eq!(add_source_in(&mut draft, "/Fonts/more".into()), Err(()));
        assert_eq!(change_source_in(&mut draft, 1, "/Fonts/0".into()), 0);
        assert_eq!(draft.font_folders[1].path, std::path::Path::new("/Fonts/1"));
        assert_eq!(change_source_in(&mut draft, 1, "/Fonts/new".into()), 1);
        assert_eq!(
            draft.font_folders[1].path,
            std::path::Path::new("/Fonts/new")
        );
        let d = preferences_with(FONT_SOURCES_PANEL, &[], &draft);
        assert!(!d.is_enabled("source_add"));
        let fonts = preferences_with(DEFAULT_FONT_PANEL, &[], &draft);
        assert!(!fonts.items.iter().any(|i| i.id == "sources"));
        let advanced = preferences_with(ADVANCED_PANEL, &[], &draft);
        assert!(
            !advanced
                .items
                .iter()
                .any(|i| i.id == "sources" || i.id == "font_levels")
        );
    }

    #[test]
    fn reset_warnings_is_staged_and_offered_only_when_needed() {
        let mut draft = settings::Settings::default();
        let d = preferences_with(ADVANCED_PANEL, &[], &draft);
        assert!(!d.is_enabled("reset_warnings"), "nothing is turned off");
        draft.suppressed.insert(settings::Warning::FontLink);
        draft.accepted_fonts = vec![("/a.qwp".into(), vec!["Gone".into()])];
        let mut d = preferences_with(ADVANCED_PANEL, &[], &draft);
        assert!(d.is_enabled("reset_warnings"));
        let mut original = draft.clone();
        reset_warnings(&mut d, &mut draft);
        assert!(draft.suppressed.is_empty() && draft.accepted_fonts.is_empty());
        assert!(!d.is_enabled("reset_warnings"));
        for item in &d.items {
            assert!(item.rect.right() <= d.width, "{} is too wide", item.id);
        }
        let before = settings::get();
        settings::update(|s| {
            s.suppressed.insert(settings::Warning::FontLink);
            s.suppressed.insert(settings::Warning::MissingFontReminder);
        });
        save(&mut original, &draft);
        assert!(settings::shows(settings::Warning::FontLink));
        settings::update(|s| *s = before);
    }

    #[test]
    fn sources_are_named_by_their_folder_file_or_app() {
        use std::path::Path;
        assert_eq!(source_name(Path::new("/Applications/Pages.app")), "Pages");
        assert_eq!(source_name(Path::new("/Fonts/Tinos.ttf")), "Tinos.ttf");
        assert_eq!(source_name(Path::new("/Users/pat/Fonts")), "Fonts");
        assert_eq!(source_name(Path::new("/")), "/");
    }

    #[test]
    fn long_folder_paths_are_shortened_in_the_middle() {
        let long = std::path::Path::new("/Volumes/Archive/Fonts/Collections/Downloads/Latest");
        let text = shorten_to(long, 46);
        assert!(text.chars().count() <= 46);
        assert!(text.contains('…') && text.starts_with("/Volumes") && text.ends_with("Latest"));
        assert_eq!(shorten_to(std::path::Path::new("/Fonts"), 46), "/Fonts");
    }
}
