//! The settings file schema. Each key has one entry for reading and
//! writing. The order of the entries also sets the order on disk.

use super::{
    Appearance, AutosaveAlert, DEFAULT_AUTOSAVE_SECS, DEFAULT_FONT_LEVELS, DefaultView, FontFolder,
    MAX_ACCEPTED_DOCUMENTS, MAX_ALLOWED_FOLDERS, MAX_FONT_FOLDERS, MAX_FONT_LEVELS,
    MAX_NAMED_COLORS, MAX_RECENT_DOCUMENTS, Reopen, Settings, Unit, Warning, escape_path,
    unescape_path,
};
use quill_core::{PageNumberFormat, SectionStart, Twips, document::FootnotePosition};

/// A color written as six hex digits, "#DDDDDD" or "DDDDDD", as 0xRRGGBB.
fn html_color(v: &str) -> Option<u32> {
    let hex = v.trim().trim_start_matches('#');
    quill_core::props::Rgb::from_hex(hex).map(|c| c.0)
}

fn write_flag(value: bool) -> String {
    (if value { "1" } else { "0" }).to_string()
}

/// One `key = value` line of the settings file.
fn put(out: &mut String, key: &str, value: String) {
    out.push_str(key);
    out.push_str(" = ");
    out.push_str(&value);
    out.push('\n');
}

/// A blank line, then `# Title` and an optional `## description`.
fn section(out: &mut String, title: &str, about: Option<&str>) {
    out.push_str("\n# ");
    out.push_str(title);
    out.push('\n');
    if let Some(about) = about {
        out.push_str("## ");
        out.push_str(about);
        out.push('\n');
    }
}

type Writer = fn(&Settings, &mut dyn FnMut(String));
type Reader = fn(&mut Settings, &str);

enum Entry {
    Heading {
        title: &'static str,
        description: Option<&'static str>,
        visible: fn(&Settings) -> bool,
    },
    Value {
        key: &'static str,
        write: Writer,
        read: Reader,
    },
}

macro_rules! heading {
    ($title:expr, $description:expr) => {
        heading!($title, $description, |_| true)
    };
    ($title:expr, $description:expr, $visible:expr) => {
        Entry::Heading {
            title: $title,
            description: $description,
            visible: $visible,
        }
    };
}

macro_rules! entry {
    ($key:literal, $write:expr, $read:expr) => {
        Entry::Value {
            key: $key,
            write: $write,
            read: $read,
        }
    };
}

macro_rules! scalar {
    ($key:literal, |$s:ident| $value:expr, $read:expr) => {
        entry!($key, |$s, emit| emit($value), $read)
    };
}

macro_rules! flag {
    ($key:literal, $($field:ident).+) => {
        scalar!($key, |s| write_flag(s.$($field).+), |s, v| s.$($field).+ = v == "1")
    };
}

// An invalid length leaves the current (possibly seeded) value in place.
macro_rules! twips {
    ($key:literal, $($field:ident).+) => {
        scalar!($key, |s| s.$($field).+.to_string(), |s, v| {
            s.$($field).+ = v.parse::<Twips>().unwrap_or(s.$($field).+);
        })
    };
}

macro_rules! text {
    ($key:literal, $field:ident) => {
        scalar!($key, |s| s.$field.clone(), |s, v| s.$field = v.into())
    };
}

static ENTRIES: &[Entry] = &[
    heading!("General", Some("Preferences > General")),
    text!("name", name),
    text!("initials", initials),
    scalar!("unit", |s| s.unit.abbrev().into(), |s, v| {
        s.unit = Unit::ALL
            .into_iter()
            .find(|u| u.abbrev() == v)
            .unwrap_or_default()
    }),
    flag!("smart_quotes", smart_quotes),
    flag!("auto_links", auto_links),
    flag!("auto_lists", auto_lists),
    flag!("formatted_clipboard", formatted_clipboard),
    heading!("View", Some("Preferences > View")),
    flag!("show_hidden", show_hidden),
    flag!("table_gridlines", table_gridlines),
    scalar!(
        "table_border_color",
        |s| format!("{:06X}", s.table_border_color & 0xFF_FFFF),
        |s, v| {
            if let Some(c) = html_color(v) {
                s.table_border_color = c;
            }
        }
    ),
    flag!("table_border_dotted", table_border_dotted),
    scalar!(
        "table_gridline_color",
        |s| format!("{:06X}", s.table_gridline_color & 0xFF_FFFF),
        |s, v| {
            if let Some(c) = html_color(v) {
                s.table_gridline_color = c;
            }
        }
    ),
    flag!("table_gridline_dotted", table_gridline_dotted),
    scalar!(
        "page_layout_color_background",
        |s| format!("{:06X}", s.page_layout_color_background & 0xFF_FFFF),
        |s, v| {
            if let Some(c) = html_color(v) {
                s.page_layout_color_background = c;
            }
        }
    ),
    scalar!(
        "page_layout_color_page_border",
        |s| format!("{:06X}", s.page_layout_color_page_border & 0xFF_FFFF),
        |s, v| {
            if let Some(c) = html_color(v) {
                s.page_layout_color_page_border = c;
            }
        }
    ),
    flag!("text_boundaries", text_boundaries),
    scalar!(
        "default_view",
        |s| s.default_view.key().to_string(),
        |s, v| {
            s.default_view = DefaultView::ALL
                .into_iter()
                .find(|view| view.key() == v)
                .unwrap_or_default()
        }
    ),
    scalar!("appearance", |s| s.appearance.key().to_string(), |s, v| {
        s.appearance = Appearance::ALL
            .into_iter()
            .find(|a| a.key() == v)
            .unwrap_or_default()
    }),
    flag!("open_with_ruler", open_with_ruler),
    flag!("open_with_formatting_toolbar", open_with_formatting_toolbar),
    flag!("open_with_paragraph_toolbar", open_with_paragraph_toolbar),
    flag!("recent_files", recent_files),
    scalar!("recent_count", |s| s.recent_count.to_string(), |s, v| s
        .recent_count =
        v.parse().unwrap_or(10usize).clamp(1, 50)),
    heading!("Advanced", Some("Preferences > Advanced")),
    scalar!("autosave_secs", |s| s.autosave_secs.to_string(), |s, v| {
        s.autosave_secs = v.parse().unwrap_or(DEFAULT_AUTOSAVE_SECS).min(3600)
    }),
    scalar!(
        "autosave_failures",
        |s| s.autosave_failures.key().into(),
        |s, v| {
            s.autosave_failures = AutosaveAlert::ALL
                .into_iter()
                .find(|a| a.key() == v)
                .unwrap_or_default()
        }
    ),
    scalar!(
        "font_folder_levels",
        |s| s.font_folder_levels.to_string(),
        |s, v| {
            s.font_folder_levels = v
                .parse()
                .unwrap_or(DEFAULT_FONT_LEVELS)
                .min(MAX_FONT_LEVELS)
        }
    ),
    entry!(
        "font_folder",
        |s, emit| {
            for folder in &s.font_folders {
                emit(format!(
                    "{}|{}",
                    write_flag(folder.enabled),
                    escape_path(&folder.path)
                ));
            }
        },
        |s, v| {
            if let Some((on, path)) = v.split_once('|')
                && !path.is_empty()
                && s.font_folders.len() < MAX_FONT_FOLDERS
            {
                s.font_folders.push(FontFolder {
                    path: unescape_path(path),
                    enabled: on == "1",
                });
            }
        }
    ),
    heading!(
        "Interface",
        Some("Sizes are percentages. Quit Quill before editing.")
    ),
    scalar!("document_zoom", |s| s.document_zoom.to_string(), |s, v| {
        let zoom = v
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .unwrap_or(150.0)
            .clamp(10.0, 800.0);
        s.document_zoom = zoom;
    }),
    entry!(
        "window_frame",
        |s, emit| {
            if let Some([x, y, w, h]) = s.window_frame {
                emit(format!("{x} {y} {w} {h}"));
            }
        },
        |s, v| {
            let n: Vec<i32> = v
                .split_whitespace()
                .filter_map(|n| n.parse().ok())
                .collect();
            s.window_frame = match n[..] {
                [x, y, w, h] if w > 0 && h > 0 => Some([x, y, w, h]),
                _ => None,
            };
        }
    ),
    scalar!(
        "interface_scale",
        |s| s.interface_scale.to_string(),
        |s, v| s.interface_scale = v.parse().unwrap_or(100u16).clamp(50, 300)
    ),
    heading!("Colors", Some("HTML codes like #DDDDDD.")),
    scalar!(
        "ruler_background",
        |s| format!("#{c:06X}", c = s.ruler_background),
        |s, v| { s.ruler_background = html_color(v).unwrap_or(s.ruler_background) }
    ),
    scalar!(
        "ruler_foreground",
        |s| format!("#{c:06X}", c = s.ruler_foreground),
        |s, v| { s.ruler_foreground = html_color(v).unwrap_or(s.ruler_foreground) }
    ),
    heading!("Open and Save", Some("Preferences > Open And Save")),
    flag!("interpret_rtf", interpret_rtf),
    flag!("make_backup", make_backup),
    flag!("foreign_as_quill", foreign_as_quill),
    scalar!("reopen_documents", |s| s.reopen.key().into(), |s, v| {
        s.reopen = Reopen::ALL
            .into_iter()
            .find(|r| r.key() == v)
            .unwrap_or_default()
    }),
    flag!("quit_cleanly", quit_cleanly),
    heading!("Fonts", Some("Preferences > Fonts; size is in half-points")),
    scalar!("font", |s| s.font.clone(), |s, v| {
        if !v.is_empty() {
            s.font = v.into();
        }
    }),
    flag!("font_bold", font_bold),
    flag!("font_italic", font_italic),
    scalar!("size", |s| s.size.to_string(), |s, v| s.size =
        v.parse().unwrap_or(24u16).clamp(2, 3276)),
    scalar!(
        "superscript_raise",
        |s| s.document.scripts.raise.to_string(),
        |s, v| {
            if let Ok(n) = v.parse() {
                s.document.scripts.raise = n;
                s.document.scripts = s.document.scripts.clamped();
            }
        }
    ),
    scalar!(
        "superscript_size",
        |s| s.document.scripts.super_size.to_string(),
        |s, v| {
            if let Ok(n) = v.parse() {
                s.document.scripts.super_size = n;
                s.document.scripts = s.document.scripts.clamped();
            }
        }
    ),
    scalar!(
        "subscript_drop",
        |s| s.document.scripts.drop.to_string(),
        |s, v| {
            if let Ok(n) = v.parse() {
                s.document.scripts.drop = n;
                s.document.scripts = s.document.scripts.clamped();
            }
        }
    ),
    scalar!(
        "subscript_size",
        |s| s.document.scripts.sub_size.to_string(),
        |s, v| {
            if let Ok(n) = v.parse() {
                s.document.scripts.sub_size = n;
                s.document.scripts = s.document.scripts.clamped();
            }
        }
    ),
    heading!("Spelling", Some("Preferences > Spelling")),
    flag!("always_suggest", always_suggest),
    flag!("spelling_as_you_type", spelling_as_you_type),
    flag!("ignore_uppercase", ignore_uppercase),
    flag!("ignore_numbers", ignore_numbers),
    flag!("words_to_system", words_to_system),
    entry!(
        "custom_dictionary",
        |s, emit| {
            if let Some(path) = &s.custom_dictionary {
                emit(escape_path(path));
            }
        },
        |s, v| {
            if !v.is_empty() {
                s.custom_dictionary = Some(unescape_path(v));
            }
        }
    ),
    heading!("Toolbar", Some("Preferences > Toolbar")),
    flag!("view_toolbar", view_toolbar),
    flag!("paragraph_toolbar_tabs", paragraph_toolbar_tabs),
    flag!("show_styles_palette", show_styles_palette),
    flag!("styles_palette_docked", styles_palette_docked),
    scalar!(
        "styles_palette_tab",
        |s| s.styles_palette_tab.to_string(),
        |s, v| s.styles_palette_tab = v.parse().unwrap_or(0u8).min(2)
    ),
    flag!("styles_palette_all", styles_palette_all),
    entry!(
        "styles_palette_at",
        |s, emit| {
            if let Some((x, y)) = s.styles_palette_at {
                emit(format!("{x},{y}"));
            }
        },
        |s, v| {
            s.styles_palette_at = v
                .split_once(',')
                .and_then(|(x, y)| Some((x.trim().parse().ok()?, y.trim().parse().ok()?)))
        }
    ),
    entry!(
        "editable_toolbar",
        |s, emit| {
            if let Some(layout) = &s.editable_toolbar {
                emit(layout.clone());
            }
        },
        |s, v| s.editable_toolbar = Some(v.to_owned())
    ),
    entry!(
        "use_standard_toolbar",
        |s, emit| {
            if s.editable_toolbar.is_some() {
                emit(write_flag(s.use_standard_toolbar));
            }
        },
        |s, v| s.use_standard_toolbar = v == "1"
    ),
    heading!(
        "Colors",
        Some("Saved colors in Settings order, as HTML codes, each with its name")
    ),
    entry!(
        "accepted_fonts",
        |s, emit| {
            for (path, fonts) in &s.accepted_fonts {
                emit(format!("{}\t{}", escape_path(path), fonts.join("\t")));
            }
        },
        |s, v| {
            let mut parts = v.split('\t');
            if let Some(path) = parts.next()
                && s.accepted_fonts.len() < MAX_ACCEPTED_DOCUMENTS
            {
                let fonts: Vec<String> = parts.map(str::to_string).collect();
                if !fonts.is_empty() {
                    s.accepted_fonts.push((unescape_path(path), fonts));
                }
            }
        }
    ),
    flag!("show_private_fonts", show_private_fonts),
    flag!("ligatures", ligatures),
    flag!("highlight_missing_fonts", highlight_missing_fonts),
    scalar!(
        "suppressed_warnings",
        |s| s
            .suppressed
            .iter()
            .filter(|w| !w.session_only())
            .map(|w| w.key())
            .collect::<Vec<_>>()
            .join(", "),
        |s, v| {
            s.suppressed = v
                .split(',')
                .filter_map(|k| Warning::from_key(k.trim()))
                .filter(|w| !w.session_only())
                .collect();
        }
    ),
    scalar!(
        "markdown_source_font",
        |s| s.markdown_source_font.clone(),
        |s, v| {
            if !v.is_empty() {
                s.markdown_source_font = v.into();
            }
        }
    ),
    scalar!(
        "markdown_source_size",
        |s| s.markdown_source_size.to_string(),
        |s, v| { s.markdown_source_size = v.parse().unwrap_or(20u16).clamp(2, 3276) }
    ),
    scalar!(
        "markdown_display_font",
        |s| s.markdown_display_font.clone(),
        |s, v| {
            if !v.is_empty() {
                s.markdown_display_font = v.into();
            }
        }
    ),
    scalar!(
        "markdown_display_size",
        |s| s.markdown_display_size.to_string(),
        |s, v| { s.markdown_display_size = v.parse().unwrap_or(24u16).clamp(2, 3276) }
    ),
    entry!(
        "named_color",
        |s, emit| {
            for (color, name) in &s.named_colors {
                emit(format!("{color:06X}\t{name}"));
            }
        },
        |s, v| {
            // A color with no name has nothing after its tab.
            let (color, name) = v.split_once('\t').unwrap_or((v, ""));
            if let Some(color) = html_color(color)
                && s.named_colors.len() < MAX_NAMED_COLORS
            {
                s.named_colors.push((color, name.to_string()));
            }
        }
    ),
    heading!(
        "Document Defaults",
        Some("Saved by Use As Default; lengths in twips, 1440 to the inch")
    ),
    scalar!(
        "doc.page_width",
        |s| s.document.page_width.to_string(),
        |s, v| s.document.page_width = v
            .parse::<Twips>()
            .unwrap_or(s.document.page_width)
            .clamp(1440, 31680)
    ),
    scalar!(
        "doc.page_height",
        |s| s.document.page_height.to_string(),
        |s, v| s.document.page_height = v
            .parse::<Twips>()
            .unwrap_or(s.document.page_height)
            .clamp(1440, 31680)
    ),
    twips!("doc.margin_left", document.margin_left),
    twips!("doc.margin_right", document.margin_right),
    twips!("doc.margin_top", document.margin_top),
    twips!("doc.margin_bottom", document.margin_bottom),
    flag!("doc.top_exact", document.top_exact),
    flag!("doc.bottom_exact", document.bottom_exact),
    twips!("doc.gutter", document.gutter),
    flag!("doc.mirror_margins", document.mirror_margins),
    scalar!(
        "doc.default_tab",
        |s| s.document.default_tab.to_string(),
        |s, v| s.document.default_tab = v.parse::<Twips>().unwrap_or(s.document.default_tab).max(1)
    ),
    flag!("doc.even_odd_headers", document.even_odd_headers),
    scalar!(
        "doc.footnote_position",
        |s| (s.document.footnote_position as u8).to_string(),
        |s, v| {
            s.document.footnote_position = match v {
                "1" => FootnotePosition::BeneathText,
                "2" => FootnotePosition::EndOfSection,
                "3" => FootnotePosition::EndOfDocument,
                _ => FootnotePosition::BottomOfPage,
            }
        }
    ),
    flag!(
        "doc.footnote_restart_each_page",
        document.footnote_restart_each_page
    ),
    scalar!(
        "doc.footnote_start",
        |s| s.document.footnote_start.to_string(),
        |s, v| s.document.footnote_start = v.parse().unwrap_or(1)
    ),
    scalar!(
        "sec.start",
        |s| (s.section.start as u8).to_string(),
        |s, v| {
            s.section.start = match v {
                "1" => SectionStart::NewColumn,
                "2" => SectionStart::NewPage,
                "3" => SectionStart::EvenPage,
                "4" => SectionStart::OddPage,
                _ => SectionStart::NoBreak,
            }
        }
    ),
    scalar!("sec.columns", |s| s.section.columns.to_string(), |s, v| s
        .section
        .columns =
        v.parse().unwrap_or(1u16).max(1)),
    twips!("sec.column_spacing", section.column_spacing),
    twips!("sec.header_from_top", section.header_from_top),
    twips!("sec.footer_from_bottom", section.footer_from_bottom),
    flag!("sec.different_first_page", section.different_first_page),
    scalar!(
        "sec.page_number_format",
        |s| (s.section.page_number_format as u8).to_string(),
        |s, v| {
            s.section.page_number_format = match v {
                "1" => PageNumberFormat::UpperRoman,
                "2" => PageNumberFormat::LowerRoman,
                "3" => PageNumberFormat::UpperLetter,
                "4" => PageNumberFormat::LowerLetter,
                _ => PageNumberFormat::Arabic,
            }
        }
    ),
    flag!("sec.restart_page_numbers", section.restart_page_numbers),
    flag!("sec.margin_page_numbers", section.margin_page_numbers),
    twips!("sec.page_number_from_top", section.page_number_from_top),
    scalar!(
        "sec.page_number_from_right",
        |s| s.section.page_number_from_right.to_string(),
        |s, v| {
            s.section.page_number_from_right = v
                .parse::<Twips>()
                .unwrap_or(s.section.page_number_from_right)
        }
    ),
    scalar!(
        "sec.line_numbers",
        |s| (s.section.line_numbers as u8).to_string(),
        |s, v| {
            use quill_core::LineNumbering as L;
            s.section.line_numbers = match v {
                "1" => L::ByPage,
                "2" => L::BySection,
                "3" => L::Continuous,
                _ => L::Off,
            }
        }
    ),
    scalar!(
        "sec.line_count_by",
        |s| s.section.line_count_by.to_string(),
        |s, v| s.section.line_count_by = v.parse().unwrap_or(1u16).max(1)
    ),
    scalar!(
        "sec.line_from_text",
        |s| s
            .section
            .line_from_text
            .map_or("auto".into(), |t| t.to_string()),
        |s, v| s.section.line_from_text = v.parse().ok()
    ),
    heading!("Recent Documents", None, |s| !s.recent_documents.is_empty()),
    entry!(
        "recent_document",
        |s, emit| {
            for path in &s.recent_documents {
                emit(escape_path(path));
            }
        },
        |s, v| {
            if !v.is_empty() && s.recent_documents.len() < MAX_RECENT_DOCUMENTS {
                s.recent_documents.push(unescape_path(v));
            }
        }
    ),
    heading!("Open When Quill Last Quit", None, |s| !s
        .last_session
        .is_empty()),
    entry!(
        "last_session_document",
        |s, emit| {
            for path in &s.last_session {
                emit(escape_path(path));
            }
        },
        |s, v| {
            if !v.is_empty() && s.last_session.len() < 200 {
                s.last_session.push(unescape_path(v));
            }
        }
    ),
    heading!("Folders Quill May Use", None, |s| !s
        .allowed_folders
        .is_empty()),
    entry!(
        "allowed_folder",
        |s, emit| {
            for path in &s.allowed_folders {
                emit(escape_path(path));
            }
        },
        |s, v| {
            if !v.is_empty() && s.allowed_folders.len() < MAX_ALLOWED_FOLDERS {
                s.allowed_folders.push(unescape_path(v));
            }
        }
    ),
];

pub(super) fn write(settings: &Settings) -> String {
    let mut out = String::from("# Quill Settings\n");
    for entry in ENTRIES {
        match entry {
            Entry::Heading {
                title,
                description,
                visible,
            } => {
                if visible(settings) {
                    section(&mut out, title, *description);
                }
            }
            Entry::Value { key, write, .. } => {
                write(settings, &mut |value| put(&mut out, key, value));
            }
        }
    }
    out
}

pub(super) fn read(settings: &mut Settings, key: &str, value: &str) {
    for entry in ENTRIES {
        if let Entry::Value {
            key: name, read, ..
        } = entry
            && *name == key
        {
            read(settings, value);
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ENTRIES, Entry};

    #[test]
    fn each_settings_key_is_declared_once() {
        let mut keys = std::collections::HashSet::new();
        for entry in ENTRIES {
            if let Entry::Value { key, .. } = entry {
                assert!(keys.insert(*key), "duplicate settings key {key}");
            }
        }
    }
}
