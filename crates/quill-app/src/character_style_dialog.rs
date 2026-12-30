//! The character style editor, which shows everything a style sets on one page,
//! and the changes the Stylesheet list and palette make to character styles.
//! A blank control in the editor means the style leaves that property to the
//! paragraph, so what a style sets is always in view.
use crate::build_info::app_text;
use quill_core::character_styles::CharacterFormat;
use quill_core::find::CharSpec;
use quill_core::{CharProps, Document};
use quill_view::docview::DocView;
use quill_widgets::dialog::Dialog;

/// The on/off properties, as the Character dialog names its check boxes.
const SWITCHES: [&str; 6] = ["bold", "italic", "strike", "smallcaps", "allcaps", "hidden"];

macro_rules! fields {
    ($apply:ident) => {
        $apply!(font, FONT);
        $apply!(size, SIZE);
        $apply!(underline, UNDERLINE);
        $apply!(color, COLOR);
        $apply!(position, POSITION);
        $apply!(spacing, SPACING);
        $apply!(script, SCRIPT);
        $apply!(highlight, HIGHLIGHT);
    };
}

macro_rules! switches {
    ($apply:ident) => {
        $apply!(bold, BOLD);
        $apply!(italic, ITALIC);
        $apply!(strike, STRIKE);
        $apply!(small_caps, SMALL_CAPS);
        $apply!(all_caps, ALL_CAPS);
        $apply!(hidden, HIDDEN);
    };
}

/// A style as the Character dialog's "any" settings: what it sets is Some.
pub fn spec_of(f: CharacterFormat) -> CharSpec {
    let mut s = CharSpec::default();
    macro_rules! get {
        ($field:ident, $bit:ident) => {
            if f.mask & CharacterFormat::$bit != 0 {
                s.$field = Some(f.props.$field);
            }
        };
    }
    fields!(get);
    switches!(get);
    s
}

/// The style the dialog's settings describe. An on/off property is set only
/// when it is on in a custom style. Normal also stores the off state
/// so it can supply the paragraph styles' baseline.
fn format_of(s: &CharSpec, normal: bool) -> CharacterFormat {
    let mut props = CharProps::default();
    let mut mask = 0;
    macro_rules! put {
        ($field:ident, $bit:ident) => {
            if let Some(v) = s.$field {
                props.$field = v;
                mask |= CharacterFormat::$bit;
            }
        };
    }
    fields!(put);
    macro_rules! on {
        ($field:ident, $bit:ident) => {
            if let Some(value) = s.$field
                && (normal || value)
            {
                props.$field = value;
                mask |= CharacterFormat::$bit;
            }
        };
    }
    switches!(on);
    CharacterFormat::new(props, mask)
}

/// Character Style: (name) for style `id`, or New Character Style when `id`
/// is None: the Character dialog with every control blank where the style
/// sets nothing, and the name above it.
pub fn editor(view: &DocView, fonts: &[quill_layout::FontFamilyInfo], id: Option<u16>) -> Dialog {
    let style = id.and_then(|id| view.doc.styles.character(id));
    let spec = style.map(|s| spec_of(s.format)).unwrap_or_default();
    // A font the style names stays chosen even when it is not installed.
    let mut families = fonts.to_vec();
    if let Some(font) = spec.font {
        let name = view.doc.font_name(font).to_string();
        if !families.iter().any(|f| f.has_font(&name)) {
            families.insert(0, quill_layout::FontFamilyInfo::missing(&name));
        }
    }
    let mut d = crate::find_dialog::character_spec(view, &families, &spec);
    d.title = if let Some(style) = style {
        format!("Character Style: {}", style.name)
    } else {
        "New Character Style".into()
    };
    d.items.retain(|item| item.id != "apply");
    // Room for the name across the top.
    const NAME: f32 = 36.0;
    for item in &mut d.items {
        item.rect.y += NAME;
    }
    d.height += NAME;
    d.text("Name:", 12.0, 12.0);
    d.field(
        "name",
        style.map_or("New Style", |s| s.name.as_str()),
        66.0,
        8.0,
        214.0,
    );
    if style.is_some_and(|style| style.is_normal()) {
        d.enable("name", false);
    } else {
        for id in SWITCHES {
            let on = d.check3_state(id) == Some(true);
            d.set_two_state(id, on);
        }
        d.focus("name");
    }
    d
}

/// The character style editor's OK: save the style, or say why not. `id` is the
/// style edited, None for a new one. Returns the style's number.
pub fn finish_editor(
    editor: &Dialog,
    view: &mut DocView,
    id: Option<u16>,
) -> Result<u16, &'static str> {
    let name = editor.field_text("name").trim().to_string();
    let taken = view
        .doc
        .styles
        .find_character(&name)
        .is_some_and(|other| Some(other) != id);
    if name.is_empty() || name.chars().count() > 255 || taken || name.eq_ignore_ascii_case("Normal")
    {
        return Err("Choose a name of 1 to 255 characters that no other style has.");
    }
    let old = id.and_then(|id| view.doc.styles.character(id));
    let old = old.map(|s| s.format.props).unwrap_or_default();
    let Some(spec) = crate::find_dialog::read_character_spec(editor, old.highlight, view) else {
        return Err("Type a size, position or spacing as a number of points.");
    };
    let normal = id.is_some_and(|id| id == view.doc.styles.normal_character());
    let format = format_of(&spec, normal).with_word(old.word);
    view.doc.begin("Character Style", view.sel);
    let saved = match id {
        None => view.doc.add_character_style(&name, format),
        Some(id) => {
            view.doc.redefine_character_style(id, format);
            view.doc.rename_character_style(id, &name);
            Some(id)
        }
    };
    view.doc.commit(view.sel);
    let id = saved.ok_or(app_text!("", " could not add another style."))?;
    view.finish_character_style_edit(None);
    Ok(id)
}

/// A name for a copy of character style `name` that no character style has
/// yet. See `style_dialog::copy_name`.
pub fn copy_name(doc: &Document, name: &str) -> String {
    crate::style_dialog::copy_name(name, |n| doc.styles.find_character(n).is_some())
}

/// Copy character style `id` under a "... copy" name, as one undoable step.
/// Returns the copy's number.
pub fn duplicate(view: &mut DocView, id: u16) -> Option<u16> {
    let old = view.doc.styles.character(id).cloned()?;
    let name = copy_name(&view.doc, &old.name);
    view.doc.begin("Character Style", view.sel);
    let made = view.doc.add_character_style(&name, old.format);
    view.doc.commit(view.sel);
    if made.is_some() {
        view.finish_character_style_edit(None);
    }
    made
}

/// Delete character style `id` as one undoable step. The styles after it
/// move down a number, so typing at the caret keeps its look: it loses the
/// style if that was the one deleted, and follows its style down otherwise.
pub fn delete(view: &mut DocView, id: u16) -> bool {
    if !view.doc.styles.can_delete_character(id) {
        return false;
    }
    let props = view.current_chp();
    view.doc.begin("Character Style", view.sel);
    let gone = view.doc.delete_character_style(id);
    view.doc.commit(view.sel);
    if !gone {
        return false;
    }
    let caret = view.sel.is_empty().then(|| {
        let mut c = props;
        if c.character_style == id {
            c.character_style = 0;
            c.direct_format = 0;
        } else if c.character_style > id {
            c.character_style -= 1;
        }
        c
    });
    view.finish_character_style_edit(caret);
    true
}

/// Redefine character style `id` from the selection, as one undoable step.
/// The selection's own formatting joins what the style already set.
pub fn update(view: &mut DocView, id: u16) -> Option<u16> {
    let old = view.doc.styles.character(id).cloned()?;
    let base = view.doc.styles.get(view.current_pap().style).chp;
    let props = view.current_chp();
    let format = if old.is_normal() {
        let mask = CharacterFormat::difference(props, base) | old.format.mask;
        CharacterFormat::new(props, mask)
    } else {
        let mut format = CharacterFormat::from_selection(props, base);
        format.mask |= old.format.mask;
        format
    };
    view.doc.begin("Character Style", view.sel);
    let format = format.with_word(old.format.props.word);
    let changed = view.doc.redefine_character_style(id, format);
    view.doc.commit(view.sel);
    if changed {
        view.finish_character_style_edit(None);
    }
    changed.then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_core::Underline;
    use quill_core::{Position, Selection};

    fn bold_format() -> CharacterFormat {
        CharacterFormat::new(
            CharProps {
                bold: true,
                size: 36,
                ..Default::default()
            },
            (1 << 1) | (1 << 2),
        )
    }

    #[test]
    fn a_style_round_trips_through_the_dialogs_settings() {
        let f = CharacterFormat::new(
            CharProps {
                font: 1,
                size: 36,
                italic: true,
                underline: Underline::Single,
                color: quill_core::Rgb(0xFF0000),
                position: 60,
                ..Default::default()
            },
            (1 << 0) | (1 << 1) | (1 << 3) | (1 << 4) | (1 << 11) | (1 << 12),
        );
        assert_eq!(format_of(&spec_of(f), false), f);
        assert_eq!(format_of(&CharSpec::default(), false).mask, 0);
        // Bold switched off would change nothing, so it is not kept.
        let off = CharSpec {
            bold: Some(false),
            ..Default::default()
        };
        assert_eq!(format_of(&off, false).mask, 0);
    }

    #[test]
    fn the_editor_shows_only_what_the_style_sets_and_saves_it_back() {
        let mut view = DocView::new(
            quill_core::text::from_plain_text("Some text"),
            "Test".into(),
        );
        let mut ed = editor(&view, &[], None);
        assert_eq!(ed.title, "New Character Style");
        assert_eq!(ed.field_text("name"), "New Style");
        assert_eq!(ed.field_text("size"), "", "nothing is set to begin with");
        assert_eq!(ed.check3_state("bold"), Some(false), "plain check boxes");
        ed.set_field("name", "Callout");
        ed.set_field("size", "18");
        ed.set_on("bold", true);
        let id = finish_editor(&ed, &mut view, None).unwrap();
        let format = view.doc.styles.character(id).unwrap().format;
        assert_eq!(format, bold_format());
        assert_eq!(
            quill_view::format_words::character_style_summary(&view.doc, format),
            "Sets: 18 pt, Bold"
        );
        assert_eq!(view.doc.main.paras[0].chp_of_char(0).character_style, 0);

        let mut ed = editor(&view, &[], Some(id));
        assert_eq!(ed.title, "Character Style: Callout");
        assert_eq!(ed.field_text("size"), "18");
        assert!(ed.is_on("bold"));
        ed.set_field("size", "");
        ed.set_field("name", "Loud");
        finish_editor(&ed, &mut view, Some(id)).unwrap();
        let style = view.doc.styles.character(id).unwrap();
        assert_eq!(style.name, "Loud");
        assert_eq!(style.format.mask, 1 << 2, "a blank size is no longer set");
        view.doc.undo();
        assert_eq!(view.doc.styles.character(id).unwrap().format, bold_format());
        assert_eq!(view.doc.styles.character(id).unwrap().name, "Callout");
    }

    #[test]
    fn names_must_be_new_and_sizes_numbers() {
        let mut view = DocView::new(Document::new(), "Test".into());
        view.doc
            .add_character_style("Taken", bold_format())
            .unwrap();
        let mut ed = editor(&view, &[], None);
        ed.set_field("name", "Taken");
        assert!(finish_editor(&ed, &mut view, None).is_err());
        ed.set_field("name", "  ");
        assert!(finish_editor(&ed, &mut view, None).is_err());
        ed.set_field("name", "Fresh");
        ed.set_field("size", "big");
        assert!(finish_editor(&ed, &mut view, None).is_err());
        assert_eq!(view.doc.styles.characters.len(), 2);
        // Keeping its own name is fine.
        let ed = editor(&view, &[], Some(2));
        assert!(finish_editor(&ed, &mut view, Some(2)).is_ok());
    }

    #[test]
    fn a_style_keeps_a_font_that_is_not_installed() {
        let mut view = DocView::new(Document::new(), "Test".into());
        let font = view.doc.font_id("Nowhere Sans");
        let format = CharacterFormat::new(
            CharProps {
                font,
                ..Default::default()
            },
            1,
        );
        let id = view.doc.add_character_style("Odd", format).unwrap();
        let ed = editor(&view, &[], Some(id));
        assert_eq!(ed.selected_text("font"), "Nowhere Sans");
        finish_editor(&ed, &mut view, Some(id)).unwrap();
        assert_eq!(view.doc.styles.character(id).unwrap().format, format);
    }

    #[test]
    fn apply_update_duplicate_and_delete() {
        let mut view = DocView::new(quill_core::text::from_plain_text("One two"), "Test".into());
        let id = view
            .doc
            .add_character_style("Emphasis", bold_format())
            .unwrap();
        view.set_selection(Selection::new(Position::new(0, 0), Position::new(0, 3)));
        view.set_character_style(id);
        assert_eq!(view.doc.main.paras[0].chp_of_char(0).character_style, id);
        assert!(view.doc.main.paras[0].chp_of_char(0).bold);
        view.format_chars("Italic", |c| c.italic = true);
        assert_eq!(update(&mut view, id), Some(id));
        let format = view.doc.styles.character(id).unwrap().format;
        assert_eq!(format.mask, (1 << 1) | (1 << 2) | (1 << 3));
        assert_eq!(duplicate(&mut view, id), Some(3));
        assert_eq!(view.doc.styles.characters[2].name, "Emphasis copy");
        assert_eq!(duplicate(&mut view, 3), Some(4));
        assert_eq!(view.doc.styles.characters[3].name, "Emphasis copy 2");
        assert!(delete(&mut view, id));
        assert_eq!(view.doc.styles.characters.len(), 3);
        assert_eq!(view.doc.main.paras[0].chp_of_char(0).character_style, 0);
        assert!(
            view.doc.main.paras[0].chp_of_char(0).italic,
            "its look stays"
        );
        view.set_character_style(0);
        assert_eq!(view.doc.main.paras[0].chp_of_char(0).character_style, 0);
    }

    #[test]
    fn a_style_sets_a_highlight_takes_one_off_or_leaves_it_alone() {
        use quill_core::Rgb;
        let mut view = DocView::new(Document::new(), "t".into());
        for (n, now, shown) in [
            (0, None, ""),
            (1, Some(None), "None"),
            (2, Some(Some(Rgb(0xFFFF00))), "Yellow"),
            (3, Some(Some(Rgb(0xFFE8A0))), "Other"),
        ] {
            let spec = CharSpec {
                highlight: now,
                bold: Some(true),
                ..Default::default()
            };
            let format = format_of(&spec, false);
            let id = view
                .doc
                .add_character_style(&format!("S{n}"), format)
                .unwrap();
            let d = editor(&view, &[], Some(id));
            assert_eq!(d.selected_text("highlight"), shown);
            assert_eq!(finish_editor(&d, &mut view, Some(id)), Ok(id));
            assert_eq!(view.doc.styles.character(id).unwrap().format, format);
        }
    }
}
