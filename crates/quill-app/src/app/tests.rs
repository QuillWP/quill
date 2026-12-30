use super::*;
use crate::app::doc_windows::{RECOVERED, strip_ext};
use crate::app::doc_windows::{hand_over, initial_window_size};
use crate::app::sessions::restore_frame;
use crate::bars::Hit;
use crate::format_dialogs;
use crate::pane;
use crate::pane::PaneHit;
use crate::styles_palette::{Entry, Tab};
use quill_base::canvas::Canvas;
use quill_base::canvas::Label;
use quill_base::commands::Mods;
use quill_core::Document;
use quill_view::docview::DialogId;
use quill_view::docview::Port;
use quill_widgets::chrome::BAR;
use quill_widgets::dialog::Outcome;
use winit::dpi::LogicalSize;
use winit::window::CursorIcon;

#[test]
fn formatted_paste_special_requests_replacement_after_pasting() {
    use quill_core::{CharProps, Position, StoryId};
    use quill_view::docview::Form;

    quill_view::font_names::set(&quill_layout::Catalog::scan_system());
    let mut copied = Document::new();
    let missing = "Quill Test Font That Does Not Exist";
    let font = copied.font_id(missing);
    let style = copied.styles.get(0).chp;
    copied.insert_plain(
        StoryId::Main,
        Position::new(0, 0),
        "Pasted words",
        CharProps { font, ..style },
    );
    let mut clip = Clipboard::with_test_external_text(copied);
    let mut state = WinState::new(DocView::new(Document::new(), "Paste Special".into()));
    state.open_paste_special(clip.forms());
    assert!(
        matches!(state.dialogs.last(), Some((Which::PasteSpecial(forms), _)) if forms[0] == Form::Formatted)
    );

    quill_view::questions::set_test_fonts_answer(true);
    state.dialog_key(DKey::Return, None, &mut clip);

    assert!(state.dialogs.is_empty());
    assert_eq!(
        state.pending_dialog_effect.take(),
        Some(Effect::ReplaceFonts)
    );
    let doc = &state.view.doc;
    assert_eq!(doc.main.paras[0].text, "Pasted words");
    assert_eq!(
        doc.font_name(doc.main.paras[0].chp_of_char(0).font),
        missing
    );
}

#[test]
fn the_window_icon_picture_decodes_to_a_square_with_alpha() {
    // Windows and Linux windows build their icon from this file.
    let png = include_bytes!("../../../../assets/quill-64.png");
    let (w, h, rgba) =
        quill_base::image::decode_rgba(png, quill_core::ImageFormat::Png).expect("icon decodes");
    assert_eq!((w, h), (64, 64));
    assert_eq!(rgba.len(), 64 * 64 * 4);
    assert!(rgba.chunks(4).any(|p| p[3] == 255));
}

#[cfg(target_os = "macos")]
#[test]
fn formatting_pop_ups_are_handed_to_the_system_menu_on_the_mac() {
    let Some(mut fonts) = quill_view::test_support::test_fonts() else {
        return;
    };
    let families = fonts.family_info();
    let mut cache = GlyphCache::new();
    let mut label = Label {
        fonts: &mut fonts,
        cache: &mut cache,
    };
    let env = Env {
        font_names: &[],
        font_families: &families,
        recent: &[],
        windows: &[],
    };
    let mut state = WinState::new(DocView::new(Document::new(), "Pop-ups".into()));
    state.width = 900.0;
    state.height = 700.0;
    state.ui = 1.5;
    for hit in [
        Hit::FontPopup,
        Hit::SizePopup,
        Hit::HighlightPopup,
        Hit::StylePopup,
    ] {
        state.open_popup(hit, &mut label, &env);
        let rect = state.menu.as_ref().expect("a pop-up opens").open.rect;
        let (menu, _, at) = state.take_popup_menu().expect("the pop-up's menu");
        assert!(state.menu.is_none(), "{hit:?}: Quill draws nothing itself");
        assert!(!menu.items.is_empty(), "{hit:?}");
        if hit == Hit::FontPopup {
            // Font names keep their own faces in the native menu.
            assert!(menu.items.iter().any(|it| it.font.is_some()));
        }
        assert_eq!(at, ((rect.x * 1.5) as f64, (rect.y * 1.5) as f64));
    }
}
use quill_core::{Position, Selection};

#[test]
fn paragraph_styles_lists_styles_and_its_buttons_make_edit_and_delete_them() {
    let doc = quill_core::text::from_plain_text("One\nTwo");
    let mut state = WinState::new(DocView::new(doc, "Doc".into()));
    let env = Env {
        font_names: &[],
        font_families: &[],
        recent: &[],
        windows: &[],
    };
    let mut clip = Clipboard::new();
    state.open_dialog(DialogId::Style, &env);
    assert!(matches!(state.dialogs[0].0, Which::ParagraphStyles(_)));
    // New opens the editor; OK saves the style without applying it, and
    // the list comes back on it.
    state.dialog_outcome(Outcome::Button("new"), &mut clip);
    assert!(matches!(&state.dialogs[1].0, Which::Style(st) if st.selected == 0));
    state.dialogs[1].1.set_field("name", "Quote");
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(state.dialogs.len(), 1);
    let quote = state.view.doc.styles.find("Quote").unwrap();
    assert_eq!(state.view.doc.main.paras[0].pap.style, 0);
    let selected = |state: &WinState| match &state.dialogs[0] {
        (Which::ParagraphStyles(st), d) => crate::style_dialog::list_selected(st, d),
        _ => None,
    };
    assert_eq!(
        selected(&state),
        Some(crate::styles_palette::Entry::Paragraph(quote))
    );
    // Edit opens the editor on the chosen style.
    state.dialog_outcome(Outcome::Button("edit"), &mut clip);
    assert!(matches!(
        &state.dialogs[1].0,
        Which::Style(st) if crate::style_dialog::editing(st) == Some(quote)
    ));
    state.dialog_outcome(Outcome::Cancel, &mut clip);
    // Delete on a style in use asks; Cancel leaves it.
    state
        .view
        .set_selection(Selection::caret(Position::new(1, 0)));
    state.view.set_style(quote);
    state.dialog_outcome(Outcome::Button("delete"), &mut clip);
    assert!(matches!(state.dialogs[1].0, Which::DeleteStyle { .. }));
    state.dialog_outcome(Outcome::Cancel, &mut clip);
    assert!(state.view.doc.styles.find("Quote").is_some());
    // Delete there sets the paragraph to No Style and the list moves on.
    state.dialog_outcome(Outcome::Button("delete"), &mut clip);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(state.dialogs.len(), 1);
    assert!(state.view.doc.styles.find("Quote").is_none());
    assert_eq!(state.view.doc.main.paras[1].pap.style, 0);
    assert!(selected(&state).is_some());
}

/// Save what the style editor in front shows, keeping it open.
fn define_in_editor(state: &mut WinState) {
    let Some((Which::Style(st), d)) = state.dialogs.last_mut() else {
        panic!("the style editor is in front");
    };
    crate::style_dialog::define(st, d, &mut state.view);
}

#[test]
fn the_style_dialogs_character_style_menu_makes_a_new_style_and_comes_back_to_it() {
    let doc = quill_core::text::from_plain_text("Body text");
    let mut state = WinState::new(DocView::new(doc, "Doc".into()));
    let (d, st) =
        crate::style_dialog::editor(&state.view, &[], Some(state.view.current_pap().style));
    state.dialogs.push((Which::Style(st), d));
    let mut clip = Clipboard::new();
    // Normal is not a choice: the menu has only the New Character Style.
    let last = 0;
    // The menu's last choice is the one that makes a style.
    assert_eq!(
        state.dialogs[0]
            .1
            .options("character_style")
            .last()
            .map(String::as_str),
        Some("New Character Style\u{2026}")
    );
    state.dialogs[0].1.set_selected("character_style", last);
    state.dialog_outcome(Outcome::Changed("character_style"), &mut clip);
    assert!(matches!(
        state.dialogs[1].0,
        Which::CharacterStyleEdit(None)
    ));
    // The menu goes back to what the style had until the new one is saved.
    assert_eq!(state.dialogs[0].1.selected("character_style"), 0);
    state.dialogs[1].1.set_field("name", "Aside");
    state.dialogs[1].1.set_on("bold", true);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(state.dialogs.len(), 1, "back in the Style dialog");
    let id = state.view.doc.styles.find_character("Aside").unwrap();
    let d = &state.dialogs[0].1;
    assert_eq!(d.selected("character_style"), 0);
    assert_eq!(d.selected("charmode"), 1);
    assert!(d.options("character_style").iter().any(|o| o == "Aside"));
    let Which::Style(st) = &state.dialogs[0].0 else {
        panic!("the Style dialog");
    };
    assert_eq!(st.character, id);
    // Cancelling the editor leaves everything as it was.
    let count = state.view.doc.styles.characters.len();
    state.dialogs[0].1.set_selected("character_style", 1);
    state.dialog_outcome(Outcome::Changed("character_style"), &mut clip);
    state.dialog_outcome(Outcome::Cancel, &mut clip);
    assert_eq!(state.dialogs.len(), 1);
    assert_eq!(state.view.doc.styles.characters.len(), count);
    assert_eq!(state.dialogs[0].1.selected("character_style"), 0);
}

#[test]
fn the_stylesheet_list_edits_and_adds_character_styles_through_its_editor() {
    let mut doc = quill_core::text::from_plain_text("Body text");
    doc.add_character_style(
        "Callout",
        quill_core::character_styles::CharacterFormat::default(),
    )
    .unwrap();
    doc.forget_history();
    let original = quill_formats::native::write(&doc, 0);
    let mut state = WinState::new(DocView::new(doc, "Doc".into()));
    let (mut d, mut st) = crate::style_dialog::list(&state.view);
    (st.tab, st.all) = (Tab::Character, true);
    crate::style_dialog::refresh_list(&mut st, &mut d, &state.view, Some(Entry::Character(2)));
    state.dialogs.push((Which::ParagraphStyles(st), d));
    let mut clip = Clipboard::new();

    // Cancel leaves the style and the document alone.
    state.dialog_outcome(Outcome::Button("edit"), &mut clip);
    assert!(matches!(
        state.dialogs[1].0,
        Which::CharacterStyleEdit(Some(2))
    ));
    state.dialogs[1].1.set_field("size", "18");
    state.dialog_outcome(Outcome::Cancel, &mut clip);
    assert_eq!(state.dialogs.len(), 1);
    assert_eq!(quill_formats::native::write(&state.view.doc, 0), original);

    // OK saves what the editor shows into the style; the text is untouched.
    state.dialog_outcome(Outcome::Button("edit"), &mut clip);
    let editor = &mut state.dialogs[1].1;
    editor.set_field("size", "18");
    editor.set_on("bold", true);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(state.dialogs.len(), 1, "back in the list");
    let format = state.view.doc.styles.character(2).unwrap().format;
    assert_eq!(format.mask, (1 << 1) | (1 << 2));
    assert_eq!(format.props.size, 36);
    assert_eq!(
        state.view.doc.main.paras[0].chp_of_char(0).character_style,
        0
    );
    assert_eq!(
        state.dialogs[0].1.item_label("description"),
        "Sets: 18 pt, Bold"
    );

    // + makes a new style; a name already in use keeps the editor open.
    state.dialog_outcome(Outcome::Button("new"), &mut clip);
    assert!(matches!(
        state.dialogs[1].0,
        Which::CharacterStyleEdit(None)
    ));
    state.dialogs[1].1.set_field("name", "Callout");
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert!(state.dialogs.len() > 2, "an alert over the editor");
    state.dialogs.truncate(2);
    state.dialogs[1].1.set_field("name", "Aside");
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(state.dialogs.len(), 1);
    assert_eq!(state.view.doc.styles.find_character("Aside"), Some(3));
    let (Which::ParagraphStyles(st), d) = &state.dialogs[0] else {
        panic!("the Stylesheet list");
    };
    let chosen = crate::style_dialog::list_selected(st, d);
    assert_eq!(chosen, Some(Entry::Character(3)));
    state.view.doc.undo();
    state.view.doc.undo();
    assert_eq!(quill_formats::native::write(&state.view.doc, 0), original);
}

#[test]
fn character_style_dialog_edits_stay_pending_and_cancel_does_not_add_fonts() {
    let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
    let original = quill_formats::native::write(&state.view.doc, 0);
    let (d, st) =
        crate::style_dialog::editor(&state.view, &[], Some(state.view.current_pap().style));
    state.dialogs.push((Which::Style(st), d));
    let mut clip = Clipboard::new();
    let editor = &mut state.dialogs.last_mut().unwrap().1;
    editor.set_options("font", vec!["A pending font".into()], 0);
    editor.set_field("size", "18");
    editor.set_on("bold", true);
    for id in ["font", "size", "bold"] {
        state.dialog_outcome(Outcome::Changed(id), &mut clip);
    }
    assert!(matches!(&state.dialogs[0].0, Which::Style(st)
        if st.chp.bold && st.chp.size == 36 && st.fonts.contains(&"A pending font".into())));
    assert_eq!(quill_formats::native::write(&state.view.doc, 0), original);
    state.dialog_outcome(Outcome::Cancel, &mut clip);
    assert_eq!(quill_formats::native::write(&state.view.doc, 0), original);
    assert!(!state.view.doc.is_modified());

    let (d, st) =
        crate::style_dialog::editor(&state.view, &[], Some(state.view.current_pap().style));
    state.dialogs.push((Which::Style(st), d));
    state.dialogs.last_mut().unwrap().1.set_field("size", "22");
    state.dialog_outcome(Outcome::Changed("size"), &mut clip);
    state.dialog_outcome(Outcome::Cancel, &mut clip);
    assert_eq!(quill_formats::native::write(&state.view.doc, 0), original);
    assert!(!state.view.doc.is_modified());
}

#[test]
fn character_editor_defines_manual_defaults_and_apply_applies_the_defined_style() {
    let doc = quill_core::text::from_plain_text("Body text");
    let mut state = WinState::new(DocView::new(doc, "Doc".into()));
    let (d, st) = crate::style_dialog::editor(&state.view, &[], None);
    state.dialogs.push((Which::Style(st), d));
    let mut clip = Clipboard::new();
    state
        .dialogs
        .last_mut()
        .unwrap()
        .1
        .set_field("name", "Large body");
    let editor = &mut state.dialogs.last_mut().unwrap().1;
    editor.set_field("size", "18");
    editor.set_on("bold", true);
    editor.set_options("font", vec!["A new style font".into()], 0);
    for id in ["size", "bold", "font"] {
        state.dialog_outcome(Outcome::Changed(id), &mut clip);
    }
    assert!(!state.view.doc.fonts.contains(&"A new style font".into()));
    define_in_editor(&mut state);
    let id = state.view.doc.styles.find("Large body").unwrap();
    assert_eq!(state.view.doc.styles.get(id).chp.size, 36);
    assert!(state.view.doc.styles.get(id).chp.bold);
    assert_eq!(
        state
            .view
            .doc
            .font_name(state.view.doc.styles.get(id).chp.font),
        "A new style font"
    );
    assert_eq!(
        state.view.doc.main.paras[0].pap.style, 0,
        "Define does not apply the new style"
    );
    assert_eq!(state.dialogs.len(), 1, "Define keeps the dialog open");
    state.dialog_outcome(Outcome::Apply, &mut clip);
    assert_eq!(state.dialogs.len(), 1, "Apply keeps the editor open");
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert!(state.dialogs.is_empty());
    assert_eq!(state.view.doc.main.paras[0].pap.style, id);
    assert_eq!(state.view.doc.main.paras[0].chp_of_char(0).size, 36);
    assert!(state.view.doc.main.paras[0].chp_of_char(0).bold);
    let bytes = quill_formats::native::write(&state.view.doc, 0);
    let saved = quill_formats::native::read(&bytes).unwrap();
    assert_eq!(saved.styles.get(id).chp, state.view.doc.styles.get(id).chp);
}

#[test]
fn the_sed_windows_keys_and_buttons_run_the_script() {
    let doc = quill_core::text::from_plain_text("sed and sed");
    let mut state = WinState::new(DocView::new(doc, "Sed".into()));
    let mut clip = Clipboard::new();
    let d = crate::advanced_dialog::sed();
    state.dialogs.push((Which::Sed(0), d));
    state.dialog_key(DKey::SelectAll, None, &mut clip);
    state.dialog_key(DKey::Char, Some("s/sed/find/g"), &mut clip);
    // Return is Replace Next: it selects the first change, then makes it.
    state.dialog_key(DKey::Return, None, &mut clip);
    assert_eq!(state.view.doc.main.paras[0].text, "sed and sed");
    state.dialog_key(DKey::Return, None, &mut clip);
    assert_eq!(state.view.doc.main.paras[0].text, "find and sed");
    state.dialog_outcome(Outcome::Button("replaceall"), &mut clip);
    assert_eq!(state.view.doc.main.paras[0].text, "find and find");
    assert_eq!(state.dialogs.len(), 1, "Sed stays open");
}

#[test]
#[cfg(target_os = "macos")]
fn regex_search_and_sed_use_the_systems_controls() {
    for d in [
        crate::advanced_dialog::sed(),
        crate::advanced_dialog::regex_search(false),
        crate::advanced_dialog::regex_search(true),
    ] {
        assert!(quill_widgets::mac_dialog::supported(&d), "{}", d.title);
    }
}

#[test]
fn grep_counts_one_paragraph_in_the_singular() {
    let doc = quill_core::text::from_plain_text("one\ntwo\nthree");
    let view = DocView::new(doc, "Grep".into());
    let (mut d, mut st) = crate::advanced_dialog::grep(&view);
    let mut said = |pattern: &str, invert: bool| {
        d.set_field("pattern", pattern);
        d.set_on("invert", invert);
        crate::advanced_dialog::grep_search(&mut st, &mut d, &view);
        d.items
            .iter()
            .find(|i| i.id == "status1")
            .unwrap()
            .label
            .clone()
    };
    assert_eq!(said("one", false), "1 paragraph matches.");
    assert_eq!(said("o", false), "2 paragraphs match.");
    assert_eq!(said("o", true), "1 paragraph does not match.");
    assert_eq!(said("one", true), "2 paragraphs do not match.");
}

#[test]
fn choosing_a_character_style_in_format_style_links_it_and_normal_restores_paragraph_formatting() {
    let mut doc = quill_core::text::from_plain_text("Body text");
    doc.add_character_style(
        "Emphasis",
        quill_core::character_styles::CharacterFormat::new(
            quill_core::CharProps {
                italic: true,
                ..Default::default()
            },
            1 << 3,
        ),
    )
    .unwrap();
    doc.forget_history();
    let original = quill_formats::native::write(&doc, 0);
    let mut state = WinState::new(DocView::new(doc, "Doc".into()));
    let (mut d, st) =
        crate::style_dialog::editor(&state.view, &[], Some(state.view.current_pap().style));
    let manual = st.chp;
    assert_eq!(
        d.options("character_style"),
        &["Emphasis", "New Character Style\u{2026}"]
    );
    d.set_selected("charmode", 1);
    state.dialogs.push((Which::Style(st), d));
    let mut clip = Clipboard::new();
    state.dialog_outcome(Outcome::Changed("charmode"), &mut clip);
    assert!(
        state.dialogs[0]
            .1
            .items
            .iter()
            .filter(|item| ["ok", "apply", "define"].contains(&item.id))
            .all(|item| item.enabled),
        "saving works with a style chosen"
    );
    assert!(
        state.dialogs[0]
            .1
            .item_label("character_status")
            .starts_with("Emphasis sets Italic")
    );

    // Define saves the link; the text in that style takes Italic.
    define_in_editor(&mut state);
    let normal = state.view.doc.styles.get(0);
    assert_eq!(normal.character, 2);
    assert_eq!(normal.own(), manual);
    assert!(state.view.doc.main.paras[0].chp_of_char(0).italic);
    // Choosing the style again shows its link.
    let Which::Style(st) = &state.dialogs[0].0 else {
        unreachable!()
    };
    assert_eq!(st.character, 2);
    assert_eq!(state.dialogs[0].1.selected("character_style"), 0);
    assert_eq!(state.dialogs[0].1.selected("charmode"), 1);

    // Manual Formatting brings the paragraph style's own formatting back.
    state.dialogs[0].1.set_selected("charmode", 0);
    state.dialog_outcome(Outcome::Changed("charmode"), &mut clip);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert!(state.dialogs.is_empty());
    assert_eq!(state.view.doc.styles.get(0).character, 1);
    assert!(!state.view.doc.main.paras[0].chp_of_char(0).italic);
    state.view.doc.undo();
    state.view.doc.undo();
    assert_eq!(quill_formats::native::write(&state.view.doc, 0), original);
}

#[test]
fn paragraph_style_editor_stages_changes_and_cancel_keeps_the_document_clean() {
    let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
    let (d, st) =
        crate::style_dialog::editor(&state.view, &[], Some(state.view.current_pap().style));
    state.dialogs.push((Which::Style(st), d));
    let original = state.view.doc.styles.clone();
    let mut clip = Clipboard::new();
    state.dialog_outcome(Outcome::Button("paragraph"), &mut clip);
    state
        .dialogs
        .last_mut()
        .unwrap()
        .1
        .set_field("before", "18 pt");
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(state.dialogs.len(), 1);
    assert_eq!(state.view.doc.styles, original);
    assert!(!state.view.doc.is_modified());
    assert!(matches!(&state.dialogs[0].0, Which::Style(st) if st.pap.before == 360));
    state.dialog_outcome(Outcome::Cancel, &mut clip);
    assert!(state.dialogs.is_empty());
    assert_eq!(state.view.doc.styles, original);
    assert!(!state.view.doc.is_modified());

    let (d, st) =
        crate::style_dialog::editor(&state.view, &[], Some(state.view.current_pap().style));
    state.dialogs.push((Which::Style(st), d));
    state.dialog_outcome(Outcome::Button("paragraph"), &mut clip);
    state
        .dialogs
        .last_mut()
        .unwrap()
        .1
        .set_field("before", "18 pt");
    state.dialog_outcome(Outcome::Cancel, &mut clip);
    assert_eq!(state.view.doc.styles, original);
    assert!(!state.view.doc.is_modified());
    assert!(state.view.doc.undo_label().is_none());
}

#[test]
fn defining_paragraph_format_changes_the_chosen_style_and_undo_restores_it() {
    let mut doc = quill_core::text::from_plain_text("Body\nHeading one\nHeading two");
    let heading = doc.styles.find("heading 1").unwrap();
    doc.apply_style(quill_core::StoryId::Main, 1, 2, heading);
    doc.forget_history();
    let original = quill_formats::native::write(&doc, 0);
    let mut state = WinState::new(DocView::new(doc, "Doc".into()));
    let (d, st) = crate::style_dialog::editor(&state.view, &[], Some(heading));
    state.dialogs.push((Which::Style(st), d));
    let mut clip = Clipboard::new();
    let body = state.view.doc.main.paras[0].clone();
    let font = state.view.doc.styles.get(heading).chp;
    state.dialog_outcome(Outcome::Button("paragraph"), &mut clip);
    let editor = &mut state.dialogs.last_mut().unwrap().1;
    for (id, value) in [
        ("before", "18 pt"),
        ("after", "6 pt"),
        ("left", "0.5 in"),
        ("right", "0.25 in"),
        ("first", "0.125 in"),
        ("line_by", "18"),
    ] {
        editor.set_field(id, value);
    }
    editor.set_selected("line", 2);
    editor.set_selected("alignment", 1);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(state.view.doc.main.paras[0], body);
    assert!(!state.view.doc.is_modified());
    // OK saves the style and closes, without restyling the selection.
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert!(state.dialogs.is_empty());
    let style = state.view.doc.styles.get(heading);
    assert_eq!(style.chp, font);
    assert_eq!(
        (
            style.pap.before,
            style.pap.after,
            style.pap.left,
            style.pap.right,
            style.pap.first
        ),
        (360, 120, 720, 360, 180)
    );
    assert_eq!(style.pap.line, quill_core::LineSpacing::Exactly(360));
    assert_eq!(style.pap.align, quill_core::Align::Center);
    for para in &state.view.doc.main.paras[1..] {
        assert_eq!(para.pap, style.pap);
    }
    assert_eq!(state.view.doc.main.paras[0], body);
    assert!(state.view.doc.is_modified());
    state.view.doc.undo();
    assert_eq!(quill_formats::native::write(&state.view.doc, 0), original);
    assert!(!state.view.doc.is_modified());
}

#[test]
fn global_character_style_changes_refresh_inactive_headers_without_copying_old_text_back() {
    use quill_core::character_styles::CharacterFormat;
    let mut doc = Document::new();
    doc.headers[0] = quill_core::text::from_plain_text("Header").main;
    let format = CharacterFormat::new(
        quill_core::CharProps {
            italic: true,
            ..Default::default()
        },
        1 << 3,
    );
    let id = doc.add_character_style("Emphasis", format).unwrap();
    doc.apply_character_style(
        quill_core::StoryId::Header,
        Position::new(0, 0),
        Position::new(0, 6),
        id,
    );
    let mut state = WinState::new(DocView::new(doc, "Test".into()));
    state.open_pane(quill_core::StoryId::Header);
    state.focus_main();
    let format = CharacterFormat::new(
        quill_core::CharProps {
            italic: true,
            color: quill_core::Rgb(0xCC2200),
            ..Default::default()
        },
        (1 << 3) | (1 << 11),
    );
    state.view.doc.redefine_character_style(id, format);
    state.sync_pane();
    state.focus_pane();
    assert_eq!(
        state.view.doc.main.paras[0].chp_of_char(0).color,
        quill_core::Rgb(0xCC2200)
    );
}

#[test]
fn pasted_character_styles_in_a_header_are_imported_with_their_definitions() {
    use quill_core::character_styles::CharacterFormat;
    let mut doc = Document::new();
    doc.headers[0] = quill_core::text::from_plain_text("Header").main;
    let mut state = WinState::new(DocView::new(doc, "Test".into()));
    state.open_pane(quill_core::StoryId::Header);
    let id = state
        .view
        .doc
        .add_character_style(
            "Pasted",
            CharacterFormat::new(
                quill_core::CharProps {
                    italic: true,
                    ..Default::default()
                },
                1 << 3,
            ),
        )
        .unwrap();
    state.view.doc.apply_character_style(
        quill_core::StoryId::Main,
        Position::new(0, 0),
        Position::new(0, 6),
        id,
    );
    state.sync_pane();
    let main = state.main_view();
    let id = main.doc.styles.find_character("Pasted").unwrap();
    assert_eq!(
        main.doc.headers[0].paras[0].chp_of_char(0).character_style,
        id
    );
    assert!(main.doc.headers[0].paras[0].chp_of_char(0).italic);
}

#[test]
fn a_recovered_window_is_saved_under_its_own_name() {
    let title = format!("Long.qwp{RECOVERED}");
    assert_eq!(title, "Long.qwp - Recovered");
    assert_eq!(strip_ext(&title), "Long");
    assert_eq!(strip_ext(&format!("Untitled1{RECOVERED}")), "Untitled1");
    assert_eq!(strip_ext("Notes.docx"), "Notes");
    assert_eq!(strip_ext("Notes.docx-backup"), "Notes");
}

fn paint_editor(state: &mut WinState, width: u32, height: u32, fonts: &mut Fonts) {
    let mut cache = GlyphCache::new();
    let env = Env {
        font_names: &[],
        font_families: &[],
        recent: &[],
        windows: &[],
    };
    let mut pixels = vec![0; (width * height) as usize];
    state.paint(
        &mut Canvas::new(&mut pixels, width, height, 1.0),
        fonts,
        &mut cache,
        &env,
        true,
    );
}

#[test]
fn comment_sidebar_resizes_scrolls_independently_and_keeps_edits() {
    use quill_core::{StoryId, notes::AnnotationInfo};
    let Some(mut fonts) = quill_view::test_support::test_fonts() else {
        return;
    };
    let mut doc = quill_core::text::from_plain_text(&"Body paragraph\n".repeat(100));
    let id = doc.insert_annotation(
        Position::new(0, 4),
        Default::default(),
        AnnotationInfo {
            author: "Lucas".into(),
            initials: "L".into(),
            ..Default::default()
        },
    );
    let at = doc.annotation_text_start(id).unwrap();
    doc.insert_text(
        StoryId::Annotations,
        at,
        &"Long comment text. ".repeat(150),
        Default::default(),
    );
    let mut state = WinState::new(DocView::new(doc, "Review".into()));
    state.zoom.scale = 1.0;
    state.open_note_in(StoryId::Annotations, id);
    paint_editor(&mut state, 900, 700, &mut fonts);
    let panel = state.pane.as_ref().unwrap().bounds;
    assert_eq!(panel.right(), 900.0 - BAR);
    assert_eq!(panel.y, state.text_top());
    assert!(state.main_view().area.right() <= panel.x);
    // The open annotation's field holds all of its long text, so the
    // Review list scrolls, apart from the document.
    assert!(state.pane_view().unwrap().area.h > 100.0);
    state.pointer = (20.0, 200.0);
    state.wheel(60.0);
    let body_scroll = state.main_view().scroll_y;
    assert!(body_scroll > 0.0);
    assert_eq!(state.review.scroll, 0.0);
    state.pointer = (panel.x + 20.0, panel.y + 140.0);
    state.wheel(60.0);
    assert!(state.review.scroll > 0.0);
    assert_eq!(state.main_view().scroll_y, body_scroll);
    state.view.type_text("Edited comment. ");
    state.focus_main();
    assert!(
        state
            .main_view()
            .doc
            .annotation_text(id)
            .contains("Edited comment.")
    );
    paint_editor(&mut state, 480, 700, &mut fonts);
    let panel = state.pane.as_ref().unwrap().bounds;
    assert_eq!(panel.right(), 480.0 - BAR);
    assert!(state.pane_view().unwrap().area.w < 240.0);
    assert_eq!(
        pane::hit(
            panel,
            StoryId::Annotations,
            false,
            panel.right() - 20.0,
            panel.y + 16.0
        ),
        PaneHit::Close
    );
    state.native.scrollbars = true;
    paint_editor(&mut state, 480, 700, &mut fonts);
    // The field scrolls with the list: no scroll bar of its own.
    assert_eq!(state.split.other_scrollbar, Rect::default());
    assert!(state.pane_view().unwrap().area.right() <= panel.right());
    assert!(state.main_view().area.right() <= state.vscroll.x);
    state.close_pane();
    paint_editor(&mut state, 480, 700, &mut fonts);
    assert!(state.pane.is_none());
    assert!(
        state
            .view
            .doc
            .annotation_text(id)
            .contains("Edited comment.")
    );
}

#[test]
fn shared_review_filters_preserve_comment_edits_and_badges_reopen_the_pane() {
    use quill_core::notes::AnnotationInfo;
    let Some(mut fonts) = quill_view::test_support::test_fonts() else {
        return;
    };
    let mut doc = quill_core::text::from_plain_text("first second");
    let comment = doc.insert_annotation_on(
        Position::new(0, 0),
        Position::new(0, 5),
        Default::default(),
        AnnotationInfo {
            author: "Alex".into(),
            ..Default::default()
        },
    );
    let at = doc.annotation_text_start(comment).unwrap();
    doc.insert_text(
        quill_core::StoryId::Annotations,
        at,
        "Original comment",
        Default::default(),
    );
    for (word, author) in [("first", "Ada"), ("second", "Grace")] {
        let a = doc.main.paras[0].text.find(word).unwrap();
        let b = a + word.len();
        let id = quill_core::revision::intern(quill_core::revision::Revision {
            inserted: Some(quill_core::revision::Stamp::new(author, "2026-10-23")),
            ..Default::default()
        });
        doc.format_chars(
            quill_core::StoryId::Main,
            Position::new(0, a),
            Position::new(0, b),
            |c| c.rev = id,
        );
    }
    let mut state = WinState::new(DocView::new(doc, "Review".into()));
    paint_editor(&mut state, 900, 700, &mut fonts);
    assert_eq!(
        state.pane.as_ref().unwrap().story,
        quill_core::StoryId::Annotations
    );
    let panel = state.pane.as_ref().unwrap().bounds;
    // The annotation and the two changes, in the order of the text.
    assert_eq!(state.review.rows.len(), 3);
    assert_eq!(state.pane_view().unwrap().area.h, 0.0);
    state.focus_pane();
    state.view.set_selection(Selection::caret(at));
    state.view.insert_text("Edited ");
    // The window paints between events: editing the annotation selects it.
    paint_editor(&mut state, 900, 700, &mut fonts);
    state.revision_click(panel.x + panel.w * 0.85, panel.y + 45.0);
    assert!(state.review.filter == revisions::Filter::Changes);
    paint_editor(&mut state, 900, 700, &mut fonts);
    assert_eq!(state.pane_view().unwrap().area.h, 0.0);
    assert!(
        state
            .main_view()
            .doc
            .annotation_text(comment)
            .contains("Edited Original")
    );
    state.revision_click(panel.x + panel.w * 0.5, panel.y + 45.0);
    paint_editor(&mut state, 900, 700, &mut fonts);
    assert!(state.review.filter == revisions::Filter::Comments);
    // Clicking the annotation's row opens its text to edit.
    let row = state.review.rows[0].rect;
    state.revision_click(row.x + 20.0, row.y + 10.0);
    paint_editor(&mut state, 900, 700, &mut fonts);
    assert!(state.pane_view().unwrap().area.h > 0.0);
    assert_eq!(state.review.badges.len(), 1);
    assert!(state.review.badges[0].tip.contains("Ada"));
    assert!(state.review.badges[0].tip.contains("Grace"));
    state.review.badge_hover = Some(0);
    state.retip(0.0, 0.0);
    assert!(
        state
            .toolbar
            .tip
            .as_ref()
            .unwrap()
            .text
            .contains("Inserted by Ada")
    );
    assert!(
        state
            .toolbar
            .tip
            .as_ref()
            .unwrap()
            .text
            .contains("Inserted by Grace")
    );
    let badge = state.review.badges[0].rect;
    state.revision_click(badge.x + 5.0, badge.y + 5.0);
    assert!(state.review.filter == revisions::Filter::All);
    let first = state.main_view().change_here().unwrap();
    state.revision_click(badge.x + 5.0, badge.y + 5.0);
    assert_ne!(state.main_view().change_here().unwrap(), first);
    state.close_pane();
    paint_editor(&mut state, 480, 700, &mut fonts);
    assert!(state.pane.is_none());
    let badge = state.review.badges[0].rect;
    // The page is wider than this window, so no strip is kept for the
    // badge: it is drawn over the page's right edge.
    assert_eq!(state.review.lane, 0.0);
    assert!(badge.right() <= state.main_view().area.right() * state.zoom.scale / state.ui);
    state.revision_click(badge.x + 5.0, badge.y + 5.0);
    paint_editor(&mut state, 480, 700, &mut fonts);
    assert!(state.pane.is_some());
    assert!(
        state
            .main_view()
            .doc
            .annotation_text(comment)
            .contains("Edited Original")
    );
    state.main_view_mut().show_changes = false;
    paint_editor(&mut state, 480, 700, &mut fonts);
    assert!(state.review.badges.is_empty());
}

#[test]
fn review_accept_reject_keeps_comments_and_is_undoable() {
    let mut view = DocView::new(
        quill_core::text::from_plain_text("Anchor "),
        "Review".into(),
    );
    view.set_selection(Selection::caret(Position::new(0, 7)));
    view.doc.props.track_changes = true;
    view.doc.author = "Ada".into();
    view.insert_text("inserted");
    view.doc.props.track_changes = false;
    let id = view.doc.insert_annotation(
        Position::new(0, 0),
        Default::default(),
        quill_core::notes::AnnotationInfo {
            author: "Grace".into(),
            ..Default::default()
        },
    );
    let at = view.doc.annotation_text_start(id).unwrap();
    view.doc.insert_text(
        quill_core::StoryId::Annotations,
        at,
        "Keep this discussion",
        Default::default(),
    );
    view.doc.forget_history();
    let mut state = WinState::new(view);
    state.width = 900.0;
    state.height = 700.0;
    state.ensure_review();
    state.review.filter = revisions::Filter::Changes;
    state.step_review(true);
    state.resolve_selected(true);
    assert!(!state.main_view().doc.has_changes());
    assert_eq!(
        state.main_view().doc.annotation_text(id),
        "Keep this discussion"
    );
    assert!(state.main_view_mut().doc.undo().is_some());
    assert!(state.main_view().doc.has_changes());
    state.refresh_review();
    state.step_review(true);
    state.resolve_selected(false);
    assert!(!state.main_view().doc.has_changes());
    assert!(
        state.main_view().doc.main.paras[0]
            .text
            .contains(quill_core::para::chars::ANNOTATION)
    );
    assert_eq!(
        state.main_view().doc.annotation_text(id),
        "Keep this discussion"
    );
}

#[test]
fn review_divider_drag_resizes_both_sides_without_editing() {
    let Some(mut fonts) = quill_view::test_support::test_fonts() else {
        return;
    };
    for ui in [1.0, 1.5] {
        let mut doc = quill_core::text::from_plain_text("Document body");
        let id = doc.insert_annotation(Position::new(0, 0), Default::default(), Default::default());
        let at = doc.annotation_text_start(id).unwrap();
        doc.insert_text(
            quill_core::StoryId::Annotations,
            at,
            "Comment text",
            Default::default(),
        );
        doc.forget_history();
        let mut state = WinState::new(DocView::new(doc, "Review".into()));
        state.ui = ui;
        state.zoom.scale = 1.25;
        paint_editor(&mut state, 900, 700, &mut fonts);
        let before = state.pane.as_ref().unwrap().bounds;
        let body_width = state.main_view().area.w;
        let main = state.main_view().doc.main.clone();
        let modified = state.main_view().doc.is_modified();
        let env = Env {
            font_names: &[],
            font_families: &[],
            recent: &[],
            windows: &[],
        };
        let mut cache = GlyphCache::new();
        let mut label = Label {
            fonts: &mut fonts,
            cache: &mut cache,
        };
        let mut clip = Clipboard::new();
        let x = before.x * ui;
        let y = (before.y + 120.0) * ui;
        assert_eq!(state.cursor_icon(x, y), CursorIcon::ColResize);
        state.mouse_down(x, y, Mods::default(), &mut label, &env, &mut clip);
        assert!(state.review.resize.is_some());
        state.mouse_move(x - 40.0 * ui, y, &mut label, &env);
        state.mouse_up(x - 40.0 * ui, y, &mut clip);
        assert!(state.review.resize.is_none());
        paint_editor(&mut state, 900, 700, &mut fonts);
        let after = state.pane.as_ref().unwrap().bounds;
        assert!((after.w - before.w - 40.0).abs() < 0.01);
        assert!(state.main_view().area.w < body_width);
        assert!(state.pane_view().unwrap().area.w > 0.0);
        assert_eq!(state.main_view().doc.main, main);
        assert_eq!(state.main_view().doc.annotation_text(id), "Comment text");
        assert_eq!(state.main_view().doc.is_modified(), modified);
        assert!(state.main_view().doc.undo_label().is_none());
        state.close_pane();
        state.open_pane(quill_core::StoryId::Annotations);
        paint_editor(&mut state, 900, 700, &mut fonts);
        assert_eq!(state.pane.as_ref().unwrap().bounds.w, after.w);
        state.review.resize = Some(0.0);
        state.resize_review(-10000.0);
        assert!(state.revisions_bounds().unwrap().x >= 240.0);
        state.resize_review(10000.0);
        assert_eq!(state.revisions_bounds().unwrap().w, 200.0);
        state.review.resize = None;
    }
}

#[test]
#[ignore = "manual divider redraw timing; run with --release --ignored --nocapture"]
fn review_divider_redraw_timing() {
    let Some(mut fonts) = quill_view::test_support::test_fonts() else {
        return;
    };
    let mut doc = quill_core::text::from_plain_text(&"Document paragraph.\n".repeat(30));
    for _ in 0..20 {
        let id = doc.insert_annotation(Position::new(0, 0), Default::default(), Default::default());
        let at = doc.annotation_text_start(id).unwrap();
        doc.insert_text(
            quill_core::StoryId::Annotations,
            at,
            &"Review comment with enough text to wrap at several widths. ".repeat(35),
            Default::default(),
        );
    }
    doc.forget_history();
    let mut state = WinState::new(DocView::new(doc, "Resize timing".into()));
    state.zoom.scale = 1.0;
    state.review.filter = revisions::Filter::Comments;
    let env = Env {
        font_names: &[],
        font_families: &[],
        recent: &[],
        windows: &[],
    };
    let mut cache = GlyphCache::new();
    let mut pixels = vec![0; 1200 * 800];
    state.paint(
        &mut Canvas::new(&mut pixels, 1200, 800, 1.0),
        &mut fonts,
        &mut cache,
        &env,
        true,
    );
    let panel = state.revisions_bounds().unwrap();
    state.mouse_down(
        panel.x,
        panel.y + 120.0,
        Mods::default(),
        &mut Label {
            fonts: &mut fonts,
            cache: &mut cache,
        },
        &env,
        &mut Clipboard::new(),
    );
    let mut timings = Vec::new();
    for i in 0..24 {
        let start = Instant::now();
        state.mouse_move(
            550.0 + (i * 17 % 200) as f32,
            panel.y + 120.0,
            &mut Label {
                fonts: &mut fonts,
                cache: &mut cache,
            },
            &env,
        );
        state.paint(
            &mut Canvas::new(&mut pixels, 1200, 800, 1.0),
            &mut fonts,
            &mut cache,
            &env,
            true,
        );
        timings.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    timings.sort_by(f64::total_cmp);
    eprintln!(
        "Divider redraw: mean {:.2} ms, p95 {:.2} ms",
        timings.iter().sum::<f64>() / timings.len() as f64,
        timings[22]
    );
}

#[test]
fn divider_moves_live_but_rewraps_comments_only_on_release() {
    let Some(mut fonts) = quill_view::test_support::test_fonts() else {
        return;
    };
    let mut doc = quill_core::text::from_plain_text("Body text");
    let id = doc.insert_annotation(Position::new(0, 0), Default::default(), Default::default());
    let at = doc.annotation_text_start(id).unwrap();
    let text = "A longer comment to check wrapping during divider movement. ".repeat(60);
    doc.insert_text(
        quill_core::StoryId::Annotations,
        at,
        &text,
        Default::default(),
    );
    doc.forget_history();
    let mut state = WinState::new(DocView::new(doc, "Review".into()));
    state.zoom.scale = 1.0;
    state.open_note_in(quill_core::StoryId::Annotations, id);
    paint_editor(&mut state, 900, 700, &mut fonts);
    let panel = state.revisions_bounds().unwrap();
    let old_height = state.pane_view().unwrap().total_height();
    let env = Env {
        font_names: &[],
        font_families: &[],
        recent: &[],
        windows: &[],
    };
    let mut cache = GlyphCache::new();
    let mut clip = Clipboard::new();
    state.mouse_down(
        panel.x,
        panel.y + 120.0,
        Mods::default(),
        &mut Label {
            fonts: &mut fonts,
            cache: &mut cache,
        },
        &env,
        &mut clip,
    );
    for x in [panel.x - 160.0, panel.x + 60.0] {
        state.mouse_move(
            x,
            panel.y + 120.0,
            &mut Label {
                fonts: &mut fonts,
                cache: &mut cache,
            },
            &env,
        );
        paint_editor(&mut state, 900, 700, &mut fonts);
        assert!(
            (state.revisions_bounds().unwrap().x - x).abs() < 0.01,
            "border must follow each pointer position"
        );
        assert_eq!(
            state.pane_view().unwrap().total_height(),
            old_height,
            "dragging must reuse the comment layout"
        );
    }
    // Editing during a held drag must still invalidate and prepare safely.
    state.view.type_text("Added ");
    paint_editor(&mut state, 900, 700, &mut fonts);
    state.mouse_up(panel.x + 60.0, panel.y + 120.0, &mut clip);
    assert!(state.review.resize_text_width.is_none());
    paint_editor(&mut state, 900, 700, &mut fonts);
    assert!(
        state.pane_view().unwrap().total_height() > old_height,
        "release must wrap to the narrower width"
    );
    state.close_pane();
    assert!(state.main_view().doc.annotation_text(id).contains("Added "));
    assert!(
        state
            .main_view()
            .doc
            .annotation_text(id)
            .contains(text.trim())
    );
}

#[test]
fn every_divider_grab_point_is_clear_of_the_native_scrollbar() {
    let Some(mut fonts) = quill_view::test_support::test_fonts() else {
        return;
    };
    let env = Env {
        font_names: &[],
        font_families: &[],
        recent: &[],
        windows: &[],
    };
    let mut cache = GlyphCache::new();
    let mut clip = Clipboard::new();
    for ui in [1.0, 1.5, 2.0] {
        for native in [false, true] {
            for grab in [-7.0, -4.0, -1.0, 3.0] {
                let mut doc = quill_core::text::from_plain_text("Document body");
                doc.insert_annotation(Position::new(0, 0), Default::default(), Default::default());
                let mut state = WinState::new(DocView::new(doc, "Review".into()));
                state.ui = ui;
                state.native.scrollbars = native;
                paint_editor(&mut state, 1200, 800, &mut fonts);
                let r = state.revisions_bounds().unwrap();
                // mac_widgets positions the native NSScrollView by this
                // right edge, even while its overlay thumb is invisible.
                let native_right = state.vscroll.right() * ui;
                let native_left = state.vscroll.x * ui;
                let grab_left = (r.x - revisions::DIVIDER_WIDTH) * ui;
                let grab_right = (r.x + 4.0) * ui;
                assert!(
                    native_right <= grab_left || native_left >= grab_right,
                    "native scroll view must not cover any of the grab strip"
                );
                let (x, y) = ((r.x + grab) * ui, (r.y + 120.0) * ui);
                assert_eq!(state.cursor_icon(x, y), CursorIcon::ColResize);
                state.mouse_down(
                    x,
                    y,
                    Mods::default(),
                    &mut Label {
                        fonts: &mut fonts,
                        cache: &mut cache,
                    },
                    &env,
                    &mut clip,
                );
                assert!(
                    state.review.resize.is_some(),
                    "the first click must grab the divider"
                );
                state.mouse_move(
                    x - 30.0 * ui,
                    y,
                    &mut Label {
                        fonts: &mut fonts,
                        cache: &mut cache,
                    },
                    &env,
                );
                state.mouse_up(x - 30.0 * ui, y, &mut clip);
                assert!((state.revisions_bounds().unwrap().x - (r.x - 30.0)).abs() < 0.01);
            }
        }
    }
}

#[test]
fn review_resizing_keeps_document_scrollbar_at_the_window_edge() {
    let Some(mut fonts) = quill_view::test_support::test_fonts() else {
        return;
    };
    let env = Env {
        font_names: &[],
        font_families: &[],
        recent: &[],
        windows: &[],
    };
    let mut cache = GlyphCache::new();
    let mut clip = Clipboard::new();
    for native in [false, true] {
        let mut doc = quill_core::text::from_plain_text(&"Body paragraph\n".repeat(100));
        let id = doc.insert_annotation(Position::new(0, 0), Default::default(), Default::default());
        let at = doc.annotation_text_start(id).unwrap();
        doc.insert_text(
            quill_core::StoryId::Annotations,
            at,
            &"Comment text. ".repeat(200),
            Default::default(),
        );
        let mut state = WinState::new(DocView::new(doc, "Review".into()));
        state.native.scrollbars = native;
        state.zoom.scale = 1.0;
        paint_editor(&mut state, 900, 700, &mut fonts);
        let bar = state.vscroll;
        let comments_bar_x = state.split.other_scrollbar.x;
        assert_eq!(bar.right(), 900.0);
        assert_eq!(state.revisions_bounds().unwrap().right(), bar.x);
        let panel = state.revisions_bounds().unwrap();
        state.mouse_down(
            panel.x,
            panel.y + 120.0,
            Mods::default(),
            &mut Label {
                fonts: &mut fonts,
                cache: &mut cache,
            },
            &env,
            &mut clip,
        );
        for x in [panel.x - 100.0, panel.x + 60.0] {
            state.mouse_move(
                x,
                panel.y + 120.0,
                &mut Label {
                    fonts: &mut fonts,
                    cache: &mut cache,
                },
                &env,
            );
            paint_editor(&mut state, 900, 700, &mut fonts);
            assert_eq!(
                state.vscroll, bar,
                "document scrollbar must not follow the divider"
            );
            assert_eq!(state.split.other_scrollbar.x, comments_bar_x);
            assert!((state.revisions_bounds().unwrap().x - x).abs() < 0.01);
        }
        state.mouse_up(panel.x + 60.0, panel.y + 120.0, &mut clip);
        paint_editor(&mut state, 900, 700, &mut fonts);
        // The rightmost control scrolls the document, even if comments
        // previously had keyboard focus. Wheel scrolling in Review stays local.
        let comments = state.pane_view().unwrap().area;
        state.pointer = (comments.x + 20.0, comments.y + 30.0);
        state.wheel(60.0);
        let comment_scroll = state.pane_view().unwrap().scroll_y;
        assert!(comment_scroll > 0.0);
        assert_eq!(state.main_view().scroll_y, 0.0);
        if !native {
            state.focus_pane();
            let (x, y) = (bar.x + BAR / 2.0, bar.bottom() - 3.0);
            state.mouse_down(
                x,
                y,
                Mods::default(),
                &mut Label {
                    fonts: &mut fonts,
                    cache: &mut cache,
                },
                &env,
                &mut clip,
            );
            state.mouse_up(x, y, &mut clip);
            assert!(state.main_view().scroll_y > 0.0);
            assert_eq!(state.pane_view().unwrap().scroll_y, comment_scroll);
        }
        state.close_pane();
        paint_editor(&mut state, 900, 700, &mut fonts);
        assert_eq!(state.vscroll.x, bar.x);
    }
}

#[cfg(target_os = "macos")]
fn assert_visual_baseline(
    name: &str,
    width: u32,
    height: u32,
    scale: f32,
    script: &str,
    expected: &[u8],
) {
    let path = std::env::temp_dir().join(format!("quill-visual-{name}-{}.png", std::process::id()));
    quill_base::settings::update(|settings| *settings = quill_base::settings::Settings::default());
    snapshot(&path, width, height, scale, None, script);
    let actual = std::fs::read(&path).expect("read rendered visual snapshot");
    let _ = std::fs::remove_file(path);
    let (ew, eh, expected) = quill_base::image::decode_rgba(expected, quill_core::ImageFormat::Png)
        .expect("decode visual baseline");
    let (aw, ah, actual) = quill_base::image::decode_rgba(&actual, quill_core::ImageFormat::Png)
        .expect("decode rendered visual snapshot");
    assert_eq!((aw, ah), (ew, eh), "{name} dimensions changed");

    let mut changed = 0usize;
    let mut total_delta = 0u64;
    let (expected, expected_tail) = expected.as_chunks::<4>();
    let (actual, actual_tail) = actual.as_chunks::<4>();
    assert!(expected_tail.is_empty() && actual_tail.is_empty());
    for (before, after) in expected.iter().zip(actual) {
        let delta = before[..3]
            .iter()
            .zip(&after[..3])
            .map(|(&a, &b)| a.abs_diff(b) as u64)
            .sum::<u64>();
        total_delta += delta;
        changed += usize::from(delta > 24);
    }
    let pixels = (aw as usize) * (ah as usize);
    let changed_fraction = changed as f64 / pixels as f64;
    let mean_channel_delta = total_delta as f64 / (pixels * 3) as f64;
    assert!(
        changed_fraction <= 0.025 && mean_channel_delta <= 1.5,
        "{name} changed visually: {:.2}% pixels, mean channel delta {:.2}",
        changed_fraction * 100.0,
        mean_channel_delta
    );
}

#[cfg(target_os = "macos")]
#[test]
fn representative_window_visuals_match_baselines() {
    let sample = "type:Quill visual baseline\\nThe quick brown fox jumps over the lazy dog.";
    // The ribbon, with room for every caption and squeezed to icons.
    assert_visual_baseline(
        "ribbon-retina-150",
        900,
        700,
        2.0,
        &format!("zoom:150|{sample}"),
        include_bytes!("../../../../tests/visual/ribbon-retina-150.png"),
    );
    assert_visual_baseline(
        "ribbon-narrow",
        650,
        620,
        1.0,
        "",
        include_bytes!("../../../../tests/visual/ribbon-narrow.png"),
    );
}

#[test]
fn initial_window_uses_the_display_without_filling_it() {
    let laptop = initial_window_size(1512.0, 982.0);
    assert!((laptop.width - 1285.2).abs() < 0.01);
    assert!((laptop.height - 834.7).abs() < 0.01);

    let large = initial_window_size(2560.0, 1440.0);
    assert_eq!(large, LogicalSize::new(1400.0, 1000.0));

    let small = initial_window_size(640.0, 480.0);
    assert_eq!(small, LogicalSize::new(640.0, 480.0));
}

#[test]
fn document_zoom_and_pointer_coordinates_are_inverse() {
    let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
    state.zoom.scale = 1.25;
    assert_eq!(state.document_point(125.0, 250.0), (100.0, 200.0));
}

#[cfg(target_os = "macos")]
#[test]
fn native_scrollbar_actions_move_and_clamp() {
    assert_eq!(native_scroll_value(200.0, 500.0, 100.0, 1, 0.0), 100.0);
    assert_eq!(native_scroll_value(200.0, 500.0, 100.0, 3, 0.0), 300.0);
    assert_eq!(native_scroll_value(200.0, 500.0, 100.0, 4, 0.0), 184.0);
    assert_eq!(native_scroll_value(200.0, 500.0, 100.0, 5, 0.0), 216.0);
    assert_eq!(native_scroll_value(200.0, 500.0, 100.0, 2, 0.75), 375.0);
    assert_eq!(native_scroll_value(10.0, 500.0, 100.0, 1, 0.0), 0.0);
    assert_eq!(native_scroll_value(490.0, 500.0, 100.0, 3, 0.0), 500.0);
}

#[test]
fn choosing_a_font_family_applies_its_normal_variant() {
    let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
    state.view.type_text("x");
    state.view.sel = Selection::new(Position::new(0, 0), Position::new(0, 1));
    state.view.format_chars("Formatting", |c| {
        c.bold = true;
        c.italic = true;
    });
    state.act(
        Action::FontVariant("Arial".into(), false, false),
        &mut Clipboard::new(),
    );
    let chp = state.view.current_chp();
    assert_eq!(state.view.doc.font_name(chp.font), "Arial");
    assert!(!chp.bold);
    assert!(!chp.italic);
}

#[test]
fn application_menu_actions_escape_the_portable_window() {
    let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
    let clip = &mut Clipboard::new();
    assert_eq!(state.act(Action::About, clip), Effect::About);
    assert_eq!(state.act(Action::Recent(2), clip), Effect::OpenRecent(2));
    assert_eq!(
        state.act(Action::RemoveRecent(1), clip),
        Effect::RemoveRecent(1)
    );
    assert_eq!(state.act(Action::ClearRecent, clip), Effect::ClearRecent);
}

#[test]
fn help_opens_the_guide_where_the_help_menu_has_it() {
    let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
    let clip = &mut Clipboard::new();
    // F1 and the Help menu item run the same command; Linux's Help menu
    // has no page items yet, so there it does nothing.
    let expected = if Cmd::Help.is_it_available_for_this_os() {
        Effect::Help
    } else {
        Effect::None
    };
    assert_eq!(state.act(Action::Cmd(Cmd::Help), clip), expected);
}

#[test]
fn find_and_replace_are_one_window_titled_for_the_part_showing() {
    let view = DocView::new(Document::new(), "Find".into());
    let (mut d, mut st) = crate::find_dialog::dialog(&view, false);
    assert_eq!(d.title, "Find");
    assert!(d.find_window);
    d.origin = (40.0, 60.0);
    crate::find_dialog::switch_mode(&mut st, &mut d, &view, true);
    assert_eq!(d.title, "Find and Replace");
    assert!(d.find_window);
    assert_eq!(d.origin, (40.0, 60.0), "the same window, where it was");
    crate::find_dialog::switch_mode(&mut st, &mut d, &view, false);
    assert_eq!(d.title, "Find");
    // Edit > Replace... opens it with Replace showing.
    let (d, _) = crate::find_dialog::dialog(&view, true);
    assert_eq!(d.title, "Find and Replace");
    assert!(d.items.iter().any(|i| i.id == "with"));
}

#[test]
fn collapsed_replace_cannot_change_document_from_stale_actions() {
    let mut state = WinState::new(DocView::new(Document::new(), "Find".into()));
    state.view.insert_text("cat dog cat");
    let (mut d, mut st) = crate::find_dialog::dialog(&state.view, false);
    d.set_field("find", "cat");
    crate::find_dialog::switch_mode(&mut st, &mut d, &state.view, true);
    d.set_field("with", "bird");
    crate::find_dialog::switch_mode(&mut st, &mut d, &state.view, false);
    assert!(
        !d.items
            .iter()
            .any(|i| matches!(i.id, "with" | "replace" | "replaceall" | "spc_rep"))
    );
    state.dialogs.push((Which::Find(st), d));
    state
        .view
        .set_selection(quill_core::Selection::caret(Position::new(0, 0)));
    let mut clip = Clipboard::without_system();
    for outcome in [
        Outcome::Button("replace"),
        Outcome::Button("replaceall"),
        Outcome::Ok,
    ] {
        state.dialog_outcome(outcome, &mut clip);
        assert_eq!(state.view.doc.main.paras[0].text, "cat dog cat");
        assert_eq!(state.dialogs.len(), 1);
    }
    let (Which::Find(st), _) = &mut state.dialogs[0] else {
        panic!("expected Find")
    };
    assert_eq!(
        crate::find_dialog::replace(st, &mut state.view, &mut clip),
        quill_view::docview::search::Hit::NotFound
    );
    assert_eq!(
        crate::find_dialog::replace_all(st, &mut state.view, &mut clip),
        (0, false)
    );
    assert_eq!(state.view.doc.main.paras[0].text, "cat dog cat");
    state.dialog_outcome(Outcome::Button("mode"), &mut clip);
    assert_eq!(state.dialogs[0].1.field_text("with"), "bird");
    state.dialog_outcome(Outcome::Button("replace"), &mut clip);
    assert_eq!(state.view.doc.main.paras[0].text, "bird dog cat");
}

#[test]
fn native_find_releases_document_input_after_a_search() {
    let Some(mut fonts) = quill_view::test_support::test_fonts() else {
        return;
    };
    let mut state = WinState::new(DocView::new(Document::new(), "Find".into()));
    state.view.insert_text("cat dog");
    let (mut d, mut st) = crate::find_dialog::dialog(&state.view, false);
    d.set_field("find", "cat");
    crate::find_dialog::update(&mut st, &mut d, &state.view);
    let search = st.search.clone();
    state.dialogs.push((Which::Find(st), d));
    state
        .view
        .set_selection(quill_core::Selection::caret(Position::new(0, 0)));
    let hit = quill_view::docview::search::find_next(&mut state.view, &search);
    state.after_search(hit, &search);
    assert_eq!(hit, quill_view::docview::search::Hit::Match);
    state.native.dialogs = true;
    let env = Env {
        font_names: &[],
        font_families: &[],
        recent: &[],
        windows: &[],
    };
    let mut cache = GlyphCache::new();
    let mut label = Label {
        fonts: &mut fonts,
        cache: &mut cache,
    };
    let mut clip = Clipboard::without_system();
    // This point lies inside the old canvas panel rectangle, but the
    // event came from the document, not the separate native panel.
    assert!(state.dialogs[0].1.contains(200.0, 120.0));
    state.mouse_down(
        200.0 * state.ui,
        120.0 * state.ui,
        Mods::default(),
        &mut label,
        &env,
        &mut clip,
    );
    assert!(!state.dialog_has_keys());
    assert!(state.dialogs[0].1.modeless);
}

#[test]
fn modal_dialogs_block_commands_but_find_remains_modeless() {
    let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
    assert!(!state.modal_dialog_open());

    let mut find = Dialog::new("Find", 100.0, 50.0);
    find.modeless = true;
    state.dialogs.push((Which::GoTo, find));
    assert!(!state.modal_dialog_open());
    assert!(state.dialog_has_keys());

    state.dialogs.last_mut().unwrap().1.inactive = true;
    assert!(!state.dialog_has_keys());

    state
        .dialogs
        .push((Which::GoTo, Dialog::new("Character", 100.0, 50.0)));
    assert!(state.modal_dialog_open());
    assert!(state.dialog_has_keys());
}

#[test]
fn the_color_button_pops_out_a_palette_and_boxes_choose_and_edit() {
    let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
    let (character, which) = format_dialogs::character(&state.view, &[]);
    state.dialogs.push((which, character));
    let mut clip = Clipboard::without_system();
    let rgb = |s: &WinState| s.dialogs[0].1.swatch_rgb("color").unwrap();
    assert_eq!(rgb(&state), 0x000000);
    assert_eq!(state.dialogs[0].1.item_label("color_hex"), "#000000");

    // Pressing the button pops the palette out; pressing it again puts it away.
    state.dialog_outcome(Outcome::Button("color"), &mut clip);
    let pop = state.dialogs[0]
        .1
        .popout
        .clone()
        .expect("the palette is out");
    assert_eq!(pop.anchor, "color");
    assert_eq!(pop.items.iter().filter(|i| i.label.is_empty()).count(), 32);
    assert!(pop.items.iter().any(|i| i.id == "std0" && i.selected));
    state.dialog_outcome(Outcome::Button("color"), &mut clip);
    assert!(state.dialogs[0].1.popout.is_none());

    // A box chooses its color and the palette stays out, showing it marked.
    state.dialog_outcome(Outcome::Button("color"), &mut clip);
    state.dialog_outcome(
        Outcome::Swatch {
            id: "std5",
            double: false,
        },
        &mut clip,
    );
    assert_eq!(rgb(&state), 0xFF0000);
    assert_eq!(state.dialogs[0].1.item_label("color_hex"), "#FF0000");
    let pop = state.dialogs[0].1.popout.clone().unwrap();
    assert!(pop.items.iter().any(|i| i.id == "std5" && i.selected));
    assert!(!pop.items.iter().any(|i| i.id == "std0" && i.selected));

    // A double-click edits it: the editor opens and the palette goes in.
    state.dialog_outcome(
        Outcome::Swatch {
            id: "std9",
            double: true,
        },
        &mut clip,
    );
    assert!(matches!(state.dialogs[1].0, Which::EditColor(_)));
    assert!(state.dialogs[0].1.popout.is_none());
    state.dialogs[1].1.set_field("hex", "#102030");
    state.dialog_outcome(Outcome::Changed("hex"), &mut clip);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(state.dialogs.len(), 1);
    assert_eq!(rgb(&state), 0x102030);
    assert_eq!(state.dialogs[0].1.item_label("color_hex"), "#102030");

    // The next time the palette is out, the edited color is a custom one.
    state.dialog_outcome(Outcome::Button("color"), &mut clip);
    let pop = state.dialogs[0].1.popout.clone().unwrap();
    assert!(
        pop.items
            .iter()
            .any(|i| i.id == "cus0" && i.rgb == Some(0x102030) && i.selected)
    );
    // Edit Color… in the palette edits the one chosen, in its box.
    state.dialog_outcome(Outcome::Button("edit"), &mut clip);
    assert!(matches!(state.dialogs[1].0, Which::EditColor(_)));
    state.dialogs[1].1.set_field("hex", "#445566");
    state.dialog_outcome(Outcome::Changed("hex"), &mut clip);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(rgb(&state), 0x445566);
    state.dialog_outcome(Outcome::Button("color"), &mut clip);
    let pop = state.dialogs[0].1.popout.clone().unwrap();
    assert!(
        pop.items
            .iter()
            .any(|i| i.id == "cus0" && i.rgb == Some(0x445566))
    );
    assert!(!pop.items.iter().any(|i| i.rgb == Some(0x102030)));
}

use quill_core::Rgb;

/// A window on "Blue words, plain", its first word in #336699 and the
/// Character dialog open with its color button.
fn blue_words() -> WinState {
    let mut doc = quill_core::text::from_plain_text("Blue words, plain");
    doc.format_chars(
        quill_core::StoryId::Main,
        Position::new(0, 0),
        Position::new(0, 4),
        |c| c.color = Rgb(0x336699),
    );
    doc.forget_history();
    let mut state = WinState::new(DocView::new(doc, "Doc".into()));
    let (character, which) = format_dialogs::character(&state.view, &[]);
    state.dialogs.push((which, character));
    state
}

fn pop_item(state: &WinState, id: &str) -> quill_widgets::dialog::PopItem {
    let pop = state.dialogs.last().unwrap().1.popout.clone().expect("out");
    pop.items.into_iter().find(|i| i.id == id).expect(id)
}

#[test]
fn deleting_a_color_the_document_uses_asks_and_can_keep_the_text() {
    let mut state = blue_words();
    let mut clip = Clipboard::without_system();
    let blue = |s: &WinState| s.view.doc.main.paras[0].chp_of_char(0).color;
    state.dialog_outcome(Outcome::Button("color"), &mut clip);
    // Pointing at a box shows its HTML code when it has no name.
    assert_eq!(pop_item(&state, "cus0").rgb, Some(0x336699));
    assert_eq!(pop_item(&state, "cus0").tip.as_deref(), Some("#336699"));
    assert_eq!(pop_item(&state, "std5").tip.as_deref(), Some("#FF0000"));
    // Delete is for the document's own colors: the text's is one.
    assert!(pop_item(&state, "cus0").selected);
    assert!(pop_item(&state, "delete_color").enabled);
    let pick = |state: &mut WinState, id| {
        state.dialog_outcome(
            Outcome::Swatch { id, double: false },
            &mut Clipboard::without_system(),
        )
    };
    pick(&mut state, "std5");
    assert!(!pop_item(&state, "delete_color").enabled);
    pick(&mut state, "cus0");
    assert!(pop_item(&state, "delete_color").enabled);

    state.dialog_outcome(Outcome::Button("delete_color"), &mut clip);
    assert_eq!(state.dialogs.len(), 2);
    assert!(matches!(
        state.dialogs[1].0,
        Which::Alert(format_dialogs::Alert::DeleteColor(Rgb(0x336699), "color"))
    ));
    // Cancel changes nothing.
    state.dialog_outcome(Outcome::Cancel, &mut clip);
    assert_eq!(blue(&state), Rgb(0x336699));
    assert!(!state.view.doc.is_modified());

    state.dialog_outcome(Outcome::Button("color"), &mut clip);
    pick(&mut state, "cus0");
    state.dialog_outcome(Outcome::Button("delete_color"), &mut clip);
    // Keep: the text stays as it was and the palette comes back without
    // the color.
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(state.dialogs.len(), 1);
    assert_eq!(blue(&state), Rgb(0x336699));
    assert!(!state.view.doc.is_modified());
    assert_eq!(pop_item(&state, "cus0").rgb, None);
    assert_eq!(state.dialogs[0].1.swatch_rgb("color"), Some(0x336699));
}

#[test]
fn deleting_a_color_can_choose_its_replacement() {
    let mut state = blue_words();
    let mut clip = Clipboard::without_system();
    state.dialog_outcome(Outcome::Button("color"), &mut clip);
    state.dialog_outcome(
        Outcome::Swatch {
            id: "cus0",
            double: false,
        },
        &mut clip,
    );
    state.dialog_outcome(Outcome::Button("delete_color"), &mut clip);
    state.dialog_outcome(Outcome::Button("choose"), &mut clip);
    assert!(matches!(state.dialogs[1].0, Which::ReplaceColor { .. }));
    // The color being deleted is not one of the choices.
    assert_eq!(state.dialogs[1].1.swatch_rgb("cus0"), None);
    state.dialog_outcome(Outcome::Button("std5"), &mut clip);
    assert_eq!(state.dialogs[1].1.swatch_rgb("replacement"), Some(0xFF0000));
    assert!(!state.view.doc.is_modified());
    state.dialog_outcome(Outcome::Button("new_color"), &mut clip);
    assert!(matches!(state.dialogs[2].0, Which::EditColor(_)));
    state.dialogs[2].1.set_field("hex", "#AA2200");
    state.dialog_outcome(Outcome::Changed("hex"), &mut clip);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(state.dialogs[1].1.swatch_rgb("replacement"), Some(0xAA2200));
    assert!(!state.view.doc.is_modified());
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(state.dialogs.len(), 1);
    assert_eq!(
        state.view.doc.main.paras[0].chp_of_char(0).color,
        Rgb(0xAA2200)
    );
    assert_eq!(
        state.view.doc.main.paras[0].chp_of_char(6).color,
        Rgb::BLACK
    );
    assert_eq!(pop_item(&state, "cus0").rgb, Some(0xAA2200));
}

#[test]
fn the_background_palette_marks_no_box_without_a_background() {
    let doc = quill_core::text::from_plain_text("No background");
    let mut state = WinState::new(DocView::new(doc, "Test".into()));
    let mut clip = Clipboard::without_system();
    let (d, st) = crate::border_dialog::border(&state.view);
    state.dialogs.push((Which::Border(st), d));
    let press = |state: &mut WinState, clip: &mut Clipboard, id| {
        state.dialog_outcome(Outcome::Button(id), clip);
    };
    let marked = |state: &WinState| {
        let pop = state.dialogs.last().unwrap().1.popout.clone().expect("out");
        pop.items.iter().filter(|i| i.selected).count()
    };

    press(&mut state, &mut clip, "shading_color");
    assert_eq!(marked(&state), 0);

    // Black chosen on purpose is marked, until No Color puts it away.
    state.dialog_outcome(
        Outcome::Swatch {
            id: "std0",
            double: false,
        },
        &mut clip,
    );
    assert!(pop_item(&state, "std0").selected);
    // No Color puts the palette away too.
    press(&mut state, &mut clip, "shading_clear");
    press(&mut state, &mut clip, "shading_color");
    assert_eq!(marked(&state), 0);
}

/// Random presses on the color boxes, the palette and No Color. Whatever
/// came before, an open palette marks at most the one color its box shows,
/// and nothing when no background is set.
#[test]
fn the_border_palette_marks_only_the_color_in_its_box() {
    const BOXES: [&str; 8] = [
        "std0", "std1", "std5", "std15", "cus0", "cus1", "cus2", "cus9",
    ];
    for seed in 0..200u64 {
        let mut state = blue_words();
        state.dialogs.clear();
        let mut clip = Clipboard::without_system();
        let (d, st) = crate::border_dialog::border(&state.view);
        state.dialogs.push((Which::Border(st), d));
        let mut random = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        for step in 0..60 {
            random ^= random << 13;
            random ^= random >> 7;
            random ^= random << 17;
            let id = BOXES[(random >> 8) as usize % BOXES.len()];
            let o = match random % 8 {
                0 | 1 => Outcome::Button("shading_color"),
                2 => Outcome::Button("line_color"),
                3 => Outcome::Button("shading_clear"),
                _ => Outcome::Swatch { id, double: false },
            };
            state.dialog_outcome(o, &mut clip);

            let (which, d) = state.dialogs.last().unwrap();
            let Which::Border(st) = which else {
                panic!("seed {seed} step {step}: the dialog is gone");
            };
            let Some(pop) = &d.popout else {
                continue;
            };
            let marked: Vec<_> = pop.items.iter().filter(|i| i.selected).collect();
            assert!(marked.len() <= 1, "seed {seed} step {step}: two marks");
            let shown = crate::border_dialog::color_start(st, pop.anchor).map(|c| c.0);
            assert_eq!(
                marked.first().and_then(|i| i.rgb),
                shown,
                "seed {seed} step {step}: {}",
                pop.anchor
            );
        }
    }
}

#[test]
fn borders_and_shading_preview_without_editing_until_ok() {
    let doc = quill_core::text::from_plain_text("Preview this paragraph");
    let mut state = WinState::new(DocView::new(doc, "Test".into()));
    let mut clip = Clipboard::without_system();
    let prepare = |state: &mut WinState| {
        let (mut d, mut st) = crate::border_dialog::border(&state.view);
        crate::border_dialog::changed(&mut st, &mut d, "p_box");
        crate::border_dialog::set_color(&mut st, &mut d, "shading_color", Some(Rgb(0xFF0000)));
        state.dialogs.push((Which::Border(st), d));
    };

    prepare(&mut state);
    let preview = state.preview_document().unwrap();
    let style = &preview.main.paras[0].pap;
    assert!(!style.borders.top.is_none());
    assert_eq!(style.shading_color, Some(Rgb(0xFF0000)));
    assert!(!state.view.doc.is_modified());
    state.dialog_outcome(Outcome::Cancel, &mut clip);
    assert!(state.preview_document().is_none());
    assert!(state.view.doc.main.paras[0].pap.borders.is_none());
    assert_eq!(state.view.doc.main.paras[0].pap.shading_color, None);

    prepare(&mut state);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(&state.view.doc.main.paras[0].pap, style);
    assert_eq!(state.view.doc.undo_label(), Some("Borders and Shading"));
}

#[test]
fn every_pop_out_control_reaches_its_dialog_on_every_platform() {
    use quill_widgets::dialog::Outcome;
    // The Mac, Windows and Linux front ends all turn a press on the pop-out
    // into an outcome with this one function, so none can miss a button.
    assert_eq!(
        quill_widgets::palette::pop_outcome("edit", false),
        Some(Outcome::Button("edit"))
    );
    assert_eq!(
        quill_widgets::palette::pop_outcome("delete_color", false),
        Some(Outcome::Button("delete_color"))
    );
    assert_eq!(
        quill_widgets::palette::pop_outcome("cus3", true),
        Some(Outcome::Swatch {
            id: "cus3",
            double: true
        })
    );
    assert_eq!(
        quill_widgets::palette::pop_outcome("std0", false),
        Some(Outcome::Swatch {
            id: "std0",
            double: false
        })
    );
    assert_eq!(quill_widgets::palette::pop_outcome("ok", false), None);
    // And every button the pop-out has is one of them.
    let st = quill_widgets::palette::PaletteState::new(None, &Document::new());
    for it in quill_widgets::palette::popout(&st, "color").items {
        if !it.label.is_empty() && it.enabled {
            assert!(
                quill_widgets::palette::pop_outcome(it.id, false).is_some(),
                "{}",
                it.id
            );
        }
    }
}

#[test]
fn modifying_a_color_changes_it_wherever_it_is_used() {
    let mut state = blue_words();
    let mut clip = Clipboard::without_system();
    let first = |s: &WinState| s.view.doc.main.paras[0].chp_of_char(0).color;
    state.dialog_outcome(Outcome::Button("color"), &mut clip);
    state.dialog_outcome(
        Outcome::Swatch {
            id: "cus0",
            double: false,
        },
        &mut clip,
    );
    state.dialog_outcome(Outcome::Button("edit"), &mut clip);
    state.dialogs[1].1.set_field("hex", "#AA2200");
    state.dialog_outcome(Outcome::Changed("hex"), &mut clip);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(first(&state), Rgb(0xAA2200));
    assert_eq!(
        state.view.doc.main.paras[0].chp_of_char(6).color,
        Rgb::BLACK
    );
    assert_eq!(state.view.doc.undo_label(), Some("Change Color"));
    assert_eq!(state.dialogs[0].1.swatch_rgb("color"), Some(0xAA2200));
    state.view.doc.undo();
    assert_eq!(first(&state), Rgb(0x336699));
}

#[test]
fn modifying_a_saved_color_changes_preferences_and_not_the_document() {
    let mut state = blue_words();
    let mut clip = Clipboard::without_system();
    quill_base::settings::update(|s| s.named_colors = vec![(0xABCDEF, "Brand".into())]);
    state.dialog_outcome(Outcome::Button("color"), &mut clip);
    // The saved color leads the row; the text's own follows it.
    assert_eq!(pop_item(&state, "cus0").rgb, Some(0xABCDEF));
    state.dialog_outcome(
        Outcome::Swatch {
            id: "cus0",
            double: false,
        },
        &mut clip,
    );
    state.dialog_outcome(Outcome::Button("edit"), &mut clip);
    state.dialogs[1].1.set_field("hex", "#010203");
    state.dialog_outcome(Outcome::Changed("hex"), &mut clip);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    let saved = quill_base::settings::with(|s| s.named_colors.clone());
    quill_base::settings::update(|s| s.named_colors.clear());
    quill_widgets::palette::drop_edits();
    assert_eq!(saved, [(0x010203, "Brand".to_string())]);
    assert_eq!(
        state.view.doc.main.paras[0].chp_of_char(0).color,
        Rgb(0x336699)
    );
    assert!(!state.view.doc.is_modified());
}

#[test]
fn deleting_a_saved_color_in_preferences_clears_its_row_for_save() {
    quill_base::settings::update(|s| s.named_colors = vec![(0x336699, "Brand".into())]);
    let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
    let d = crate::prefs_dialog::preferences(crate::prefs_dialog::COLORS_PANEL, &[]);
    state.dialogs.push((
        Which::Preferences {
            panel: crate::prefs_dialog::COLORS_PANEL,
            families: Vec::new(),
            original: Box::new(quill_base::settings::get()),
            draft: Box::new(quill_base::settings::get()),
            reset_ignored: false,
        },
        d,
    ));
    let mut clip = Clipboard::without_system();
    assert_eq!(state.dialogs[0].1.list_selected("saved_colors"), Some(0));
    state.dialog_outcome(Outcome::Button("saved_color_remove"), &mut clip);
    assert_eq!(state.dialogs.len(), 1);
    assert_eq!(state.dialogs[0].1.list_selected("saved_colors"), None);
    assert!(!state.dialogs[0].1.is_enabled("saved_color_edit"));
    assert!(!state.dialogs[0].1.is_enabled("saved_color_remove"));
    // The removal is staged until Settings saves it.
    assert_eq!(quill_base::settings::with(|s| s.named_colors.len()), 1);
    state.dialog_outcome(Outcome::Button("save"), &mut clip);
    let saved = quill_base::settings::with(|s| s.named_colors.clone());
    quill_base::settings::update(|s| s.named_colors.clear());
    assert!(saved.is_empty());
}

#[test]
fn deleting_an_unused_or_saved_color() {
    let mut state = blue_words();
    let mut clip = Clipboard::without_system();
    quill_base::settings::update(|s| s.named_colors = vec![(0x336699, "Brand".into())]);
    state.dialog_outcome(Outcome::Button("color"), &mut clip);
    // A color saved in Preferences that the text uses asks at once. Keep
    // takes it off both lists and leaves the text alone.
    assert_eq!(pop_item(&state, "cus0").tip.as_deref(), Some("Brand"));
    state.dialog_outcome(
        Outcome::Swatch {
            id: "cus0",
            double: false,
        },
        &mut clip,
    );
    assert!(pop_item(&state, "delete_color").enabled);
    state.dialog_outcome(Outcome::Button("delete_color"), &mut clip);
    assert_eq!(state.dialogs.len(), 2);
    state.dialog_outcome(Outcome::Cancel, &mut clip);
    assert!(!quill_base::settings::with(|s| s.named_colors.is_empty()));
    state.dialog_outcome(Outcome::Button("color"), &mut clip);
    state.dialog_outcome(Outcome::Button("delete_color"), &mut clip);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(state.dialogs.len(), 1);
    assert!(quill_base::settings::with(|s| s.named_colors.is_empty()));
    assert_eq!(
        state.view.doc.main.paras[0].chp_of_char(0).color,
        Rgb(0x336699)
    );
    assert!(!state.view.doc.is_modified());
    assert_eq!(pop_item(&state, "cus0").rgb, None);
    quill_base::settings::update(|s| s.named_colors.clear());

    // A color made with Edit Color but not used yet goes at once.
    state.dialog_outcome(
        Outcome::Swatch {
            id: "std0",
            double: false,
        },
        &mut clip,
    );
    state.dialog_outcome(Outcome::Button("edit"), &mut clip);
    state.dialogs[1].1.set_field("hex", "#123456");
    state.dialog_outcome(Outcome::Changed("hex"), &mut clip);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    state.dialog_outcome(Outcome::Button("color"), &mut clip);
    assert_eq!(pop_item(&state, "cus0").rgb, Some(0x123456));
    assert!(pop_item(&state, "cus0").selected);
    state.dialog_outcome(Outcome::Button("delete_color"), &mut clip);
    assert_eq!(state.dialogs.len(), 1);
    assert!(!state.view.doc.is_modified());
    // The color kept above stays off the palette.
    assert_eq!(pop_item(&state, "cus0").rgb, None);
    quill_widgets::palette::drop_edits();
}

#[test]
fn font_sources_are_staged_until_preferences_save_and_cancel_discards_edits() {
    let before = quill_base::settings::get();
    let mut draft = before.clone();
    draft.font_folders = vec![quill_base::settings::FontFolder {
        path: "/Fonts/Test".into(),
        enabled: true,
    }];
    let panel = crate::prefs_dialog::FONT_SOURCES_PANEL;
    let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
    state.dialogs.push((
        Which::Preferences {
            panel,
            families: Vec::new(),
            original: Box::new(before.clone()),
            draft: Box::new(draft.clone()),
            reset_ignored: false,
        },
        crate::prefs_dialog::preferences_with(panel, &[], &draft),
    ));
    let mut clip = Clipboard::without_system();
    // Switching the only source off is staged in the draft.
    state
        .dialogs
        .last_mut()
        .unwrap()
        .1
        .set_on("source_on", false);
    state.dialog_outcome(Outcome::Changed("source_on"), &mut clip);
    state
        .dialogs
        .last_mut()
        .unwrap()
        .1
        .set_field("font_levels", "6");
    state.dialog_outcome(Outcome::Button("save"), &mut clip);
    let saved = quill_base::settings::get();
    assert_eq!(saved.font_folders.len(), 1);
    assert!(!saved.font_folders[0].enabled);
    assert_eq!(saved.font_folder_levels, 6);
    // Remove, then Cancel, leaves the saved source in place.
    state.dialog_outcome(Outcome::Button("source_remove"), &mut clip);
    if let Which::Preferences { draft, .. } = &state.dialogs[0].0 {
        assert!(draft.font_folders.is_empty(), "Remove takes the source out");
    }
    state.dialog_outcome(Outcome::Cancel, &mut clip);
    assert_eq!(quill_base::settings::get().font_folders.len(), 1);
    quill_base::settings::update(|s| *s = before);
}

/// A window with Settings open on Colors, as `blue_words` has it: blue text
/// and the Character dialog under Settings.
fn settings_over_blue_words() -> WinState {
    let mut state = blue_words();
    let panel = crate::prefs_dialog::COLORS_PANEL;
    let d = crate::prefs_dialog::preferences(panel, &[]);
    state.dialogs.push((
        Which::Preferences {
            panel,
            families: Vec::new(),
            original: Box::new(quill_base::settings::get()),
            draft: Box::new(quill_base::settings::get()),
            reset_ignored: false,
        },
        d,
    ));
    state
}

/// Add a color in Settings > Colors with the Add Color dialog.
fn add_saved_color(state: &mut WinState, clip: &mut Clipboard, hex: &str, name: &str) {
    state.dialog_outcome(Outcome::Button("saved_color_add"), clip);
    assert!(matches!(
        state.dialogs.last().unwrap().0,
        Which::SavedColor(None)
    ));
    state.dialogs.last_mut().unwrap().1.set_field("hex", hex);
    state.dialogs.last_mut().unwrap().1.set_field("name", name);
    state.dialog_outcome(Outcome::Ok, clip);
}

#[test]
fn colors_saved_in_settings_reach_every_color_palette() {
    quill_base::settings::update(|s| s.named_colors.clear());
    let mut state = settings_over_blue_words();
    let mut clip = Clipboard::without_system();
    add_saved_color(&mut state, &mut clip, "#C04000", "Brick");
    add_saved_color(&mut state, &mut clip, "0A8", "");
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(
        quill_base::settings::get().named_colors,
        [(0xC04000, "Brick".into()), (0x00AA88, String::new())]
    );
    assert!(matches!(
        state.dialogs.last().unwrap().0,
        Which::Character(_)
    ));

    // The pop-out beside a dialog's color box: saved colors lead the
    // custom row in their Settings order, then the document's own blue.
    state.dialog_outcome(Outcome::Button("color"), &mut clip);
    assert_eq!(pop_item(&state, "cus0").rgb, Some(0xC04000));
    assert_eq!(pop_item(&state, "cus0").tip.as_deref(), Some("Brick"));
    assert_eq!(pop_item(&state, "cus1").rgb, Some(0x00AA88));
    // An unnamed color shows its HTML code.
    assert_eq!(pop_item(&state, "cus1").tip.as_deref(), Some("#00AA88"));
    assert_eq!(pop_item(&state, "cus2").rgb, Some(0x336699));
    // Choosing one puts it in the dialog's color box.
    state.dialog_outcome(
        Outcome::Swatch {
            id: "cus0",
            double: false,
        },
        &mut clip,
    );
    assert_eq!(state.dialogs[0].1.swatch_rgb("color"), Some(0xC04000));

    // The toolbar's Font Color.
    state.dialogs.clear();
    state.open_tool_palette(quill_base::canvas::Rect::new(10.0, 10.0, 20.0, 20.0));
    let tool = state
        .toolbar
        .color_palette
        .as_ref()
        .expect("the palette opens");
    let cus0 = tool.pop.items.iter().find(|i| i.id == "cus0").unwrap();
    assert_eq!(cus0.rgb, Some(0xC04000));
    assert_eq!(cus0.tip.as_deref(), Some("Brick"));
    quill_base::settings::update(|s| s.named_colors.clear());
}

#[test]
fn every_color_saved_in_settings_reaches_the_palettes_with_the_documents_own() {
    // As many colors as Settings allows, all different.
    let most = quill_base::settings::MAX_NAMED_COLORS;
    let saved: Vec<(u32, String)> = (0..most as u32)
        .map(|i| (0x100000 + i * 0x101, format!("Color {i}")))
        .collect();
    quill_base::settings::update(|s| s.named_colors = saved.clone());
    let mut state = blue_words();
    let mut clip = Clipboard::without_system();
    state.dialog_outcome(Outcome::Button("color"), &mut clip);
    // The pop-out beside the Character dialog's color box.
    let last = format!("cus{}", most - 1);
    assert_eq!(pop_item(&state, "cus0").rgb, Some(saved[0].0));
    assert_eq!(pop_item(&state, &last).rgb, Some(saved[most - 1].0));
    assert_eq!(
        pop_item(&state, &last).tip.as_deref(),
        Some(format!("Color {}", most - 1).as_str())
    );
    // The document's blue still shows, after the saved ones.
    let own = format!("cus{most}");
    assert_eq!(pop_item(&state, &own).rgb, Some(0x336699));
    assert!(pop_item(&state, &own).selected);
    // Choosing the last saved color fills the dialog's color box.
    let id = quill_widgets::palette::popout(
        &quill_widgets::palette::PaletteState::new(None, &state.view.doc),
        "color",
    )
    .items
    .iter()
    .find(|i| i.id == last)
    .unwrap()
    .id;
    state.dialog_outcome(Outcome::Swatch { id, double: false }, &mut clip);
    assert_eq!(
        state.dialogs[0].1.swatch_rgb("color"),
        Some(saved[most - 1].0)
    );

    // The toolbar's Font Color.
    state.dialogs.clear();
    state.open_tool_palette(quill_base::canvas::Rect::new(10.0, 10.0, 20.0, 20.0));
    let tool = state
        .toolbar
        .color_palette
        .as_ref()
        .expect("the palette opens");
    assert!(
        tool.pop
            .items
            .iter()
            .any(|i| i.id == last && i.rgb == Some(saved[most - 1].0))
    );
    quill_base::settings::update(|s| s.named_colors.clear());
}

#[test]
fn colors_added_in_settings_reach_no_palette_until_saved() {
    quill_base::settings::update(|s| s.named_colors.clear());
    let mut state = settings_over_blue_words();
    let mut clip = Clipboard::without_system();
    add_saved_color(&mut state, &mut clip, "#C04000", "Brick");
    // Still a draft: no palette has it yet.
    let st = quill_widgets::palette::PaletteState::new(None, &state.view.doc);
    assert!(!st.custom.contains(&Rgb(0xC04000)));
    state.dialog_outcome(Outcome::Cancel, &mut clip);
    assert!(quill_base::settings::get().named_colors.is_empty());
    state.dialog_outcome(Outcome::Button("color"), &mut clip);
    assert_eq!(pop_item(&state, "cus0").rgb, Some(0x336699));
}

#[test]
fn a_color_renamed_or_changed_in_settings_shows_that_way_in_the_palette() {
    quill_base::settings::update(|s| s.named_colors = vec![(0x112233, "Old".into())]);
    let mut state = settings_over_blue_words();
    let mut clip = Clipboard::without_system();
    state.dialog_outcome(Outcome::Button("saved_color_edit"), &mut clip);
    let editor = &mut state.dialogs.last_mut().unwrap().1;
    assert_eq!(editor.field_text("hex"), "#112233");
    editor.set_field("hex", "#445566");
    editor.set_field("name", "New");
    state.dialog_outcome(Outcome::Ok, &mut clip);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    state.dialog_outcome(Outcome::Button("color"), &mut clip);
    assert_eq!(pop_item(&state, "cus0").rgb, Some(0x445566));
    assert_eq!(pop_item(&state, "cus0").tip.as_deref(), Some("New"));
    // The old color is gone from the row; the text never used it.
    assert!(
        (0..quill_widgets::palette::SLOTS)
            .all(|i| pop_item(&state, &format!("cus{i}")).rgb != Some(0x112233))
    );
    quill_base::settings::update(|s| s.named_colors.clear());
}

#[test]
fn reset_list_waits_for_save_and_cancel_keeps_the_ignored_words() {
    let word = "zzquillreset";
    let _alone = super::dialog_tests::NoIgnoredWords::but(word);
    let panel = crate::prefs_dialog::SPELLING_PANEL;
    let open = || {
        let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
        let which = Which::Preferences {
            panel,
            families: Vec::new(),
            original: Box::new(quill_base::settings::get()),
            draft: Box::new(quill_base::settings::get()),
            reset_ignored: false,
        };
        let d = crate::prefs_dialog::preferences(panel, &[]);
        state.dialogs.push((which, d));
        state
    };
    let mut clip = Clipboard::without_system();
    assert!(!open().dialogs[0].1.is_enabled("reset"), "an empty list");
    quill_view::language::ignore_all(word);

    let mut state = open();
    assert!(state.dialogs[0].1.is_enabled("reset"));
    state.dialog_outcome(Outcome::Button("reset"), &mut clip);
    assert!(!state.dialogs[0].1.is_enabled("reset"));
    assert!(
        quill_view::language::word_added(word),
        "nothing happens yet"
    );
    // Another panel and back: the button still shows it was chosen.
    for row in [0, panel] {
        state.dialogs[0].1.set_selected("panel", row);
        state.dialog_outcome(Outcome::Changed("panel"), &mut clip);
    }
    assert!(!state.dialogs[0].1.is_enabled("reset"));
    state.dialog_outcome(Outcome::Cancel, &mut clip);
    assert!(state.dialogs.is_empty());
    assert!(
        quill_view::language::word_added(word),
        "Cancel keeps the list"
    );

    let mut state = open();
    assert!(state.dialogs[0].1.is_enabled("reset"), "offered again");
    state.dialog_outcome(Outcome::Button("reset"), &mut clip);
    state.dialog_outcome(Outcome::Button("save"), &mut clip);
    assert!(!quill_view::language::word_added(word));
    assert!(!state.dialogs[0].1.is_enabled("reset"));
}

#[test]
fn preferences_colors_add_edit_and_remove_in_the_draft() {
    let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
    let before = quill_base::settings::get();
    let draft = quill_base::settings::Settings {
        named_colors: vec![(0x010203, "Existing".into())],
        ..before.clone()
    };
    let panel = crate::prefs_dialog::COLORS_PANEL;
    let d = crate::prefs_dialog::preferences_with(panel, &[], &draft);
    state.dialogs.push((
        Which::Preferences {
            panel,
            families: Vec::new(),
            original: Box::new(before.clone()),
            draft: Box::new(draft),
            reset_ignored: false,
        },
        d,
    ));
    let mut clip = Clipboard::without_system();
    state.dialog_outcome(Outcome::Button("saved_color_add"), &mut clip);
    state.dialogs[1].1.set_field("hex", "invalid");
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(state.dialogs.len(), 2);
    state.dialogs[1].1.set_field("hex", "#0A0B0C");
    state.dialogs[1].1.set_field("name", "Ink");
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(state.dialogs[0].1.list_selected("saved_colors"), Some(1));

    state.dialog_outcome(Outcome::Button("saved_color_edit"), &mut clip);
    assert_eq!(state.dialogs[1].1.field_text("name"), "Ink");
    state.dialogs[1].1.set_field("hex", "#112233");
    state.dialog_outcome(Outcome::Ok, &mut clip);

    state.dialogs[0].1.select_row("saved_colors", 0);
    state.dialog_outcome(Outcome::Button("saved_color_remove"), &mut clip);
    let Which::Preferences { draft, .. } = &state.dialogs[0].0 else {
        panic!("Settings should still be open");
    };
    assert_eq!(draft.named_colors, [(0x112233, "Ink".into())]);
    assert_eq!(
        quill_base::settings::get().named_colors,
        before.named_colors
    );
    state.dialog_outcome(Outcome::Cancel, &mut clip);
    assert_eq!(
        quill_base::settings::get().named_colors,
        before.named_colors
    );
}

#[test]
fn nested_modal_keyboard_actions_close_one_layer_at_a_time() {
    let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
    let (paragraph, which) = format_dialogs::paragraph(&state.view);
    state.dialogs.push((which, paragraph));

    let mut clip = Clipboard::new();
    state.dialog_outcome(Outcome::Button("tabs"), &mut clip);
    assert_eq!(state.dialogs.len(), 2);
    assert!(matches!(
        state.dialogs.last(),
        Some((Which::Tabs { .. }, _))
    ));

    state.dialog_key(DKey::Escape, None, &mut clip);
    assert_eq!(state.dialogs.len(), 1);
    assert!(matches!(
        state.dialogs.last(),
        Some((Which::Paragraph(_), _))
    ));

    state.dialog_key(DKey::Escape, None, &mut clip);
    assert!(state.dialogs.is_empty());
}

#[test]
fn split_divider_uses_a_vertical_resize_cursor() {
    let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
    state.width = 800.0;
    state.height = 600.0;
    state.ui = 1.5;
    state.toggle_split();

    let hover = |state: &WinState| {
        let r = state.split_divider().unwrap();
        state.cursor_icon((r.x + r.w / 2.0) * state.ui, (r.y + r.h / 2.0) * state.ui)
    };
    assert_eq!(hover(&state), CursorIcon::NsResize);
    state.switch_pane();
    assert_eq!(hover(&state), CursorIcon::NsResize);
    assert_ne!(state.cursor_icon(250.0, 20.0), CursorIcon::NsResize);

    state.split.drag = Some(state.split_divider().unwrap().y);
    assert_eq!(state.cursor_icon(250.0, 20.0), CursorIcon::NsResize);
}

#[test]
fn split_panes_keep_independent_scroll_positions() {
    let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
    state.width = 800.0;
    state.height = 600.0;
    state.view.scroll_y = 40.0;
    state.toggle_split();

    let split = state.split.panes.unwrap();
    assert!(!split.upper_active);
    assert_eq!(split.other_scroll, 40.0);

    state.view.scroll_y = 120.0;
    state.switch_pane();
    let split = state.split.panes.unwrap();
    assert!(split.upper_active);
    assert_eq!(state.view.scroll_y, 40.0);
    assert_eq!(split.other_scroll, 120.0);

    state.view.scroll_y = 75.0;
    state.switch_pane();
    let split = state.split.panes.unwrap();
    assert!(!split.upper_active);
    assert_eq!(state.view.scroll_y, 120.0);
    assert_eq!(split.other_scroll, 75.0);
}

#[test]
fn joining_a_split_keeps_the_surviving_panes_scroll_position() {
    let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
    state.width = 800.0;
    state.height = 600.0;
    state.view.scroll_y = 90.0;
    state.toggle_split();
    state.view.scroll_y = 180.0;
    state.switch_pane();
    state.view.scroll_y = 30.0;

    let bottom = state.height - BAR;
    state.finish_split_drag(bottom);
    assert!(state.split.panes.is_none());
    assert_eq!(state.view.scroll_y, 30.0);

    state.toggle_split();
    state.view.scroll_y = 180.0;
    state.switch_pane();
    state.view.scroll_y = 30.0;
    let top = state.text_top();
    state.finish_split_drag(top);
    assert!(state.split.panes.is_none());
    assert_eq!(state.view.scroll_y, 180.0);
}

#[test]
fn a_shared_document_moves_between_windows() {
    let mut doc = Document::new();
    doc.main.paras[0].insert(0, "shared text", Default::default());
    let mut a = WinState::new(DocView::new(doc, "Doc".into()));
    let mut b = WinState::new(DocView::new(Document::new(), "Doc".into()));
    a.view.sel = Selection::caret(Position::new(0, 3));
    a.view.scroll_y = 40.0;
    let (mut ap, mut bp) = (
        Port::default(),
        Port {
            scroll_y: 0.0,
            scroll_x: 0.0,
            sel: Selection::caret(Position::new(0, 7)),
            upstream: false,
        },
    );
    hand_over(&mut a, &mut ap, &mut b, &mut bp);
    assert_eq!(b.view.doc.main.paras[0].text, "shared text");
    assert_eq!(b.view.sel.focus, Position::new(0, 7));
    assert_eq!(b.view.scroll_y, 0.0);
    b.view.insert_text("!");
    // And back: each window finds its own place again.
    hand_over(&mut b, &mut bp, &mut a, &mut ap);
    assert_eq!(a.view.doc.main.paras[0].text, "shared !text");
    assert_eq!(a.view.sel.focus, Position::new(0, 3));
    assert_eq!(a.view.scroll_y, 40.0);
    assert_eq!(bp.sel.focus, Position::new(0, 8));
}
#[test]
fn saved_window_frames_stay_on_a_connected_screen() {
    let laptop = [0.0, 0.0, 1512.0, 982.0];
    let monitor = [1512.0, -200.0, 2560.0, 1440.0];
    // On the laptop: as remembered.
    assert_eq!(
        restore_frame([100, 50, 900, 700], &[laptop], &[]),
        Some([100.0, 50.0, 900.0, 700.0])
    );
    // Left on the monitor, which is now unplugged: the main screen's top
    // left corner, at the saved size.
    assert_eq!(
        restore_frame([2000, 100, 900, 700], &[laptop], &[]),
        Some([0.0, 0.0, 900.0, 700.0])
    );
    assert_eq!(
        restore_frame([2000, 100, 900, 700], &[monitor, laptop], &[]),
        Some([2000.0, 100.0, 900.0, 700.0])
    );
    assert_eq!(restore_frame([2000, 100, 900, 700], &[], &[]), None);
    // Too big for the screen now: shrunk to fit.
    assert_eq!(
        restore_frame([0, 0, 3000, 2000], &[laptop], &[]),
        Some([0.0, 0.0, 1512.0, 982.0])
    );
    // A window already there: the next one steps down and right.
    assert_eq!(
        restore_frame(
            [100, 50, 900, 700],
            &[laptop],
            &[(100.0, 50.0), (124.0, 74.0)]
        ),
        Some([148.0, 98.0, 900.0, 700.0])
    );
}
#[test]
fn zooming_far_down_a_long_document_stays_on_the_same_page() {
    let Some(mut fonts) = quill_view::test_support::test_fonts() else {
        return;
    };
    let paragraph = "A paragraph of ordinary text that runs on for a few lines. ".repeat(8);
    let doc = quill_core::text::from_plain_text(&format!("{paragraph}\n").repeat(1200));
    for page_view in [false, true] {
        let mut state = WinState::new(DocView::new(doc.clone(), "Zoom".into()));
        state.zoom.scale = 1.0;
        state.ui = 1.0;
        state.view.page_view = page_view;
        paint_editor(&mut state, 900, 700, &mut fonts);
        state.view.scroll_y = (state.view.max_scroll() * 0.4).floor();
        paint_editor(&mut state, 900, 700, &mut fonts);
        let page = state.view.visible_page();
        assert!(page > 20, "the test document is long enough");
        // The caret is still on page 1; zooming must not go back to it.
        for _ in 0..6 {
            state.zoom_by(1.1, false);
            paint_editor(&mut state, 900, 700, &mut fonts);
            assert!(state.view.visible_page().abs_diff(page) <= 1);
        }
        state.zoom_step(1);
        paint_editor(&mut state, 900, 700, &mut fonts);
        assert!(state.view.visible_page().abs_diff(page) <= 1);
        for _ in 0..6 {
            state.zoom_by(1.0 / 1.1, false);
            paint_editor(&mut state, 900, 700, &mut fonts);
            assert!(state.view.visible_page().abs_diff(page) <= 1);
        }
    }
    quill_base::settings::update(|s| *s = quill_base::settings::Settings::default());
}

#[test]
fn zooming_in_on_a_page_keeps_it_centered_sideways() {
    let Some(mut fonts) = quill_view::test_support::test_fonts() else {
        return;
    };
    let doc = quill_core::text::from_plain_text(&"A paragraph of text.\n".repeat(200));
    let mut state = WinState::new(DocView::new(doc, "Zoom".into()));
    state.zoom.scale = 1.0;
    state.ui = 1.0;
    state.view.page_view = true;
    paint_editor(&mut state, 900, 700, &mut fonts);
    assert_eq!(state.view.scroll_x, 0.0);
    state.zoom_by(3.0, false);
    paint_editor(&mut state, 900, 700, &mut fonts);
    // The page is wider than the window now: its middle is the
    // window's middle, not its left edge.
    let (pw, _) = state.view.page_size();
    let want = quill_view::docview::PAGE_GAP + pw / 2.0 - state.view.area.w / 2.0;
    assert!(state.view.scroll_x > 0.0);
    assert!(
        (state.view.scroll_x - want).abs() < 1.5,
        "{} vs {want}",
        state.view.scroll_x
    );
    state.zoom_by(1.0 / 3.0, false);
    paint_editor(&mut state, 900, 700, &mut fonts);
    assert_eq!(state.view.scroll_x, 0.0);
}

#[test]
fn stationary_selection_drag_keeps_scrolling_until_release() {
    let Some(mut fonts) = quill_view::test_support::test_fonts() else {
        return;
    };
    let doc = quill_core::text::from_plain_text(&"A paragraph for selection.\n".repeat(150));
    let mut state = WinState::new(DocView::new(doc, "Selection".into()));
    state.zoom.scale = 1.0;
    state.ui = 1.0;
    paint_editor(&mut state, 720, 480, &mut fonts);
    let a = state.view.area;
    state.view.mouse_down(a.x + 40.0, a.y + 30.0, false, false);
    let anchor = state.view.sel.anchor;
    state.pointer = (a.x + 40.0, a.bottom() + 40.0);
    for _ in 0..5 {
        assert!(state.selection_scroll(true));
    }
    assert!(state.view.scroll_y >= 190.0);
    assert_eq!(state.view.sel.anchor, anchor);
    assert!(state.view.sel.focus > anchor);
    // Just past the edge, as at the bottom of the screen, it still moves
    // at a useful pace.
    let y = state.view.scroll_y;
    state.pointer = (a.x + 40.0, a.bottom() + 1.0);
    for _ in 0..5 {
        assert!(state.selection_scroll(true));
    }
    assert!(state.view.scroll_y >= y + 50.0);
    state.view.mouse_up();
    let y = state.view.scroll_y;
    assert!(!state.selection_scroll(true));
    assert_eq!(state.view.scroll_y, y);
}

#[test]
fn horizontal_pan_keeps_page_hit_testing_and_shared_ports_aligned() {
    let Some(mut fonts) = quill_view::test_support::test_fonts() else {
        return;
    };
    let mut state = WinState::new(DocView::new(
        quill_core::text::from_plain_text("Hello world"),
        "Pan".into(),
    ));
    state.zoom.scale = 1.0;
    state.view.page_view = true;
    paint_editor(&mut state, 420, 480, &mut fonts);
    let a = state.view.area;
    let x = state.view.text_left_window() + 12.0;
    let y = a.y + quill_view::docview::PAGE_GAP + 72.0 + 4.0;
    let before = state.view.hit(x, y);
    state.view.scroll_sideways(100.0);
    assert_eq!(state.view.scroll_x, 100.0);
    assert_eq!(state.view.hit(x - 100.0, y), before);
    let mut port = Port::default();
    state.view.swap_port(&mut port);
    assert_eq!(port.scroll_x, 100.0);
    assert_eq!(state.view.scroll_x, 0.0);
    state.view.swap_port(&mut port);
    state.view.area.w = 1200.0;
    state.view.scroll_sideways(0.0);
    assert_eq!(state.view.scroll_x, 0.0);
}
#[test]
fn deleting_a_comment_from_its_focused_editor_preserves_text_for_undo() {
    use quill_core::{StoryId, notes::AnnotationInfo};
    let mut doc = quill_core::text::from_plain_text("Body text");
    let id = doc.insert_annotation(
        Position::new(0, 4),
        Default::default(),
        AnnotationInfo::default(),
    );
    doc.forget_history(); // A loaded document, before editing the comment.
    let mut state = WinState::new(DocView::new(doc, "Comments".into()));
    state.open_note_in(StoryId::Annotations, id);
    state.view.type_text("Edited comment");
    state.delete_annotation();
    assert!(state.pane.is_none());
    assert_eq!(state.view.doc.main.paras[0].text, "Body text");
    assert!(state.view.doc.annotation_ranges().is_empty());
    state.view.doc.undo();
    assert!(state.view.doc.annotation_mark(id).is_some());
    assert!(
        state
            .view
            .doc
            .annotation_text(id)
            .contains("Edited comment")
    );
}
#[test]
fn status_bar_opens_go_to_and_applies_a_zoom_preset() {
    let Some(mut fonts) = quill_view::test_support::test_fonts() else {
        return;
    };
    let mut state = WinState::new(DocView::new(Document::new(), "Status".into()));
    state.zoom.scale = 1.0;
    paint_editor(&mut state, 820, 480, &mut fonts);
    let env = Env {
        font_names: &[],
        font_families: &[],
        recent: &[],
        windows: &[],
    };
    let mut cache = GlyphCache::new();
    let mut clip = Clipboard::new();
    let mut label = Label {
        fonts: &mut fonts,
        cache: &mut cache,
    };
    let page = state.status_controls.page;
    let zoom = state.status_controls.zoom;
    let k = state.ui;
    assert_eq!(
        state.mouse_down(
            (page.x + 6.0) * k,
            (page.y + 8.0) * k,
            Mods::default(),
            &mut label,
            &env,
            &mut clip
        ),
        Effect::Dialog(DialogId::GoTo)
    );
    let (x, y) = ((zoom.x + 6.0) * k, (zoom.y + 8.0) * k);
    state.mouse_down(x, y, Mods::default(), &mut label, &env, &mut clip);
    state.mouse_up(x, y, &mut clip);
    let menu = state.menu.as_ref().unwrap();
    assert!(menu.open.rect.bottom() <= zoom.y);
    let row = quill_widgets::menu::item_rect(menu.menu(), &menu.open, 3).unwrap();
    let (x, y) = ((row.x + 6.0) * k, (row.y + row.h / 2.0) * k);
    state.mouse_down(x, y, Mods::default(), &mut label, &env, &mut clip);
    state.mouse_up(x, y, &mut clip);
    assert_eq!(state.zoom.scale, 1.25);
    assert!(!state.view.doc.is_modified());
}

#[test]
fn horizontal_scrollbar_click_drag_and_release_pan_the_document() {
    let Some(mut fonts) = quill_view::test_support::test_fonts() else {
        return;
    };
    let mut state = WinState::new(DocView::new(Document::new(), "Horizontal".into()));
    state.zoom.scale = 1.0;
    state.view.page_view = true;
    paint_editor(&mut state, 420, 480, &mut fonts);
    let bar = state.horizontal_bar();
    let env = Env {
        font_names: &[],
        font_families: &[],
        recent: &[],
        windows: &[],
    };
    let mut cache = GlyphCache::new();
    let mut clip = Clipboard::new();
    let mut label = Label {
        fonts: &mut fonts,
        cache: &mut cache,
    };
    state.mouse_down(
        bar.right() - 4.0,
        bar.y + 8.0,
        Mods::default(),
        &mut label,
        &env,
        &mut clip,
    );
    assert!(state.main_view().scroll_x > 0.0);
    state.mouse_up(bar.right() - 4.0, bar.y + 8.0, &mut clip);
    state.main_view_mut().scroll_x = 0.0;
    state.mouse_down(
        bar.x + BAR + 4.0,
        bar.y + 8.0,
        Mods::default(),
        &mut label,
        &env,
        &mut clip,
    );
    state.mouse_move(bar.right() - BAR - 8.0, bar.y + 8.0, &mut label, &env);
    assert!(state.main_view().scroll_x > 50.0);
    state.mouse_up(bar.right() - BAR - 8.0, bar.y + 8.0, &mut clip);
    assert!(state.horizontal_press.is_none());
}

#[test]
fn paragraph_style_numbering_is_staged_and_applied_through_the_editor() {
    use crate::list_dialog::{StyleList, Tab};
    use quill_core::numbering::labels;

    let mut state = WinState::new(DocView::new(
        quill_core::text::from_plain_text("One\nTwo"),
        "Example".into(),
    ));
    let mut clip = Clipboard::without_system();
    state.view.exec(Cmd::SelectAll, false, &mut clip);
    let (mut dialog, style) = crate::style_dialog::editor(&state.view, &[], None);
    dialog.set_field("name", "Steps");
    state.dialogs.push((Which::Style(style), dialog));
    state.dialog_outcome(Outcome::Button("numbering"), &mut clip);
    let (Which::StyleNumbering(choices), dialog) = state.dialogs.last_mut().unwrap() else {
        panic!("expected the style numbering picker");
    };
    let index = choices
        .iter()
        .position(|choice| *choice == Some(StyleList::Preset(Tab::Numbered, 0, 0)))
        .unwrap();
    dialog.set_selected("list_style", index);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert!(state.view.doc.styles.find("Steps").is_none());
    assert!(state.view.doc.styles.numbering.lists.is_empty());
    state.dialog_outcome(Outcome::Apply, &mut clip);

    let doc = &state.view.doc;
    let id = doc.styles.find("Steps").unwrap();
    let list = doc.styles.get(id).pap.list.unwrap();
    let label_text: Vec<_> = labels(&doc.styles.numbering, &doc.main.paras)
        .into_iter()
        .map(|label| label.unwrap().text)
        .collect();
    assert_eq!(label_text, ["1.", "2."]);

    let end = doc.main.paras[1].len();
    state
        .view
        .doc
        .split_paragraph(quill_core::StoryId::Main, Position::new(1, end));
    assert_eq!(state.view.doc.main.paras[2].pap.style, id);
    assert_eq!(state.view.doc.main.paras[2].pap.list, Some(list));
    state.dialog_outcome(Outcome::Button("numbering"), &mut clip);
    let (_, dialog) = state.dialogs.last_mut().unwrap();
    dialog.set_selected("list_style", 1); // None.
    state.dialog_outcome(Outcome::Ok, &mut clip);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert!(
        state
            .view
            .doc
            .main
            .paras
            .iter()
            .all(|p| p.pap.list.is_none())
    );
    state.view.doc.undo();
    assert_eq!(state.view.doc.main.paras[0].pap.list, Some(list));

    let doc = &mut state.view.doc;
    doc.toggle_list(quill_core::StoryId::Main, 1, 1, true);
    let direct = doc.main.paras[1].pap.list.unwrap();
    assert!(doc.is_bulleted(direct));
    let mut pap = doc.styles.get(id).pap.clone();
    pap.list = None;
    doc.redefine_style(id, pap, Default::default());
    assert!(doc.main.paras[0].pap.list.is_none());
    assert_eq!(doc.main.paras[1].pap.list, Some(direct));
}

#[test]
fn list_label_font_is_staged_then_applied_to_the_number_only() {
    use quill_core::numbering::labels;

    let mut state = WinState::new(DocView::new(Document::new(), "List".into()));
    let mut clip = Clipboard::without_system();
    state.view.exec(Cmd::NumberedList, false, &mut clip);
    let (dialog, list) = crate::list_dialog::customize(&state.view).unwrap();
    let original_size = state.view.current_chp().size;
    state.dialogs.push((Which::CustomizeList(list), dialog));
    state.dialog_outcome(Outcome::Button("label_font"), &mut clip);
    let (_, font) = state.dialogs.last_mut().unwrap();
    font.set_field("size", "18");
    state.dialog_outcome(Outcome::Ok, &mut clip);

    let label_size = |doc: &Document| {
        labels(&doc.styles.numbering, &doc.main.paras)[0]
            .as_ref()
            .unwrap()
            .chp
            .size
    };
    assert_eq!(label_size(&state.view.doc), original_size);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(label_size(&state.view.doc), 36);
    assert_eq!(state.view.current_chp().size, original_size);
    state.view.doc.undo();
    assert_eq!(label_size(&state.view.doc), original_size);
}

#[test]
fn a_styles_manual_formatting_picks_colors_from_the_palette() {
    let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
    let (d, st) =
        crate::style_dialog::editor(&state.view, &[], Some(state.view.current_pap().style));
    state.dialogs.push((Which::Style(st), d));
    let mut clip = Clipboard::new();
    state.dialog_outcome(Outcome::Button("color"), &mut clip);
    assert!(
        state.dialogs.last().unwrap().1.popout.is_some(),
        "the palette opens beside the color box"
    );
}

#[test]
fn a_character_style_editor_picks_colors_from_the_palette_and_can_clear_them() {
    let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
    let editor = crate::character_style_dialog::editor(&state.view, &[], None);
    assert_eq!(crate::find_dialog::spec_color(&editor), None);
    state
        .dialogs
        .push((Which::CharacterStyleEdit(None), editor));
    let mut clip = Clipboard::new();
    state.dialog_outcome(Outcome::Button("color"), &mut clip);
    assert!(
        state.dialogs.last().unwrap().1.popout.is_some(),
        "the palette opens beside the color box"
    );
    state.show_chosen_color("color", quill_core::props::Rgb(0x123456));
    let d = &state.dialogs.last().unwrap().1;
    assert_eq!(
        crate::find_dialog::spec_color(d),
        Some(quill_core::props::Rgb(0x123456))
    );
    state.dialog_outcome(Outcome::Button("color_clear"), &mut clip);
    let d = &state.dialogs.last().unwrap().1;
    assert_eq!(crate::find_dialog::spec_color(d), None);
    assert!(d.popout.is_none());
}

#[test]
fn the_hyperlink_dialog_picks_each_of_its_colors_from_the_palette() {
    use quill_core::props::Rgb;
    let mut view = DocView::new(Document::new(), "Doc".into());
    view.type_text("site");
    view.sel = Selection::new(Position::new(0, 0), Position::new(0, 4));
    let (mut d, st) = crate::link_dialog::dialog(&view);
    d.set_field("url", "https://example.com");
    let mut state = WinState::new(view);
    state.dialogs.push((Which::Hyperlink(st), d));
    let mut clip = Clipboard::new();
    for (id, hex, rgb) in [
        ("color", "color_hex", 0x112233),
        ("hover", "hover_hex", 0x445566),
        ("visited", "visited_hex", 0x778899),
    ] {
        state.dialog_outcome(Outcome::Button(id), &mut clip);
        assert!(
            state.dialogs.last().unwrap().1.popout.is_some(),
            "{id} opens the palette"
        );
        state.show_chosen_color(id, Rgb(rgb));
        let d = &state.dialogs.last().unwrap().1;
        assert_eq!(d.swatch_rgb(id), Some(rgb));
        assert_eq!(d.item_label(hex), quill_base::units::hex(Rgb(rgb)));
    }
    let (d, st) = match state.dialogs.last() {
        Some((Which::Hyperlink(st), d)) => (d, st),
        _ => panic!("the dialog is still open"),
    };
    let (_, link, color) = crate::link_dialog::read(d, st).unwrap();
    assert_eq!(color, Rgb(0x112233));
    assert_eq!((link.hover, link.visited), (Rgb(0x445566), Rgb(0x778899)));
}

#[test]
fn the_hyperlink_dialog_asks_before_it_uses_an_http_address() {
    let mut view = DocView::new(Document::new(), "Doc".into());
    view.type_text("site");
    view.sel = Selection::new(Position::new(0, 0), Position::new(0, 4));
    let (mut d, st) = crate::link_dialog::dialog(&view);
    d.set_field("url", "http://example.com");
    let mut state = WinState::new(view);
    state.dialogs.push((Which::Hyperlink(st), d));
    let mut clip = Clipboard::without_system();
    let url = |s: &WinState| quill_core::link::url(s.view.doc.main.paras[0].chp_of_char(0).link);
    // Cancel goes back to the dialog, with what was typed and no link made.
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert!(matches!(
        state.dialogs[1].0,
        Which::Alert(format_dialogs::Alert::NotSecure)
    ));
    state.dialog_outcome(Outcome::Cancel, &mut clip);
    assert_eq!(state.dialogs.len(), 1);
    assert_eq!(state.dialogs[0].1.field_text("url"), "http://example.com");
    assert_eq!(url(&state), "");
    // The question's own button makes the link and closes both.
    state.dialog_outcome(Outcome::Ok, &mut clip);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert!(state.dialogs.is_empty());
    assert_eq!(url(&state), "http://example.com");
    // Nothing is asked for the address it has, or for https.
    for new in ["http://example.com", "https://example.com"] {
        state.view.sel = Selection::caret(Position::new(0, 2));
        let (mut d, st) = crate::link_dialog::dialog(&state.view);
        d.set_field("url", new);
        state.dialogs.push((Which::Hyperlink(st), d));
        state.dialog_outcome(Outcome::Ok, &mut clip);
        assert!(state.dialogs.is_empty(), "{new}");
        assert_eq!(url(&state), new);
    }
}

#[test]
fn apply_in_paragraph_styles_gives_the_style_to_the_paragraph() {
    let mut doc = Document::new();
    let id = doc.add_style(
        "Loud",
        0,
        None,
        doc.styles.get(0).pap.clone(),
        doc.styles.get(0).chp,
    );
    let mut state = WinState::new(DocView::new(doc, "Doc".into()));
    let (mut d, st) = crate::style_dialog::list(&state.view);
    let mut st = st;
    crate::style_dialog::refresh_list(
        &mut st,
        &mut d,
        &state.view,
        Some(crate::styles_palette::Entry::Paragraph(id)),
    );
    state.dialogs.push((Which::ParagraphStyles(st), d));
    let mut clip = Clipboard::new();
    state.dialog_outcome(Outcome::Apply, &mut clip);
    assert_eq!(state.view.current_pap().style, id);
}

#[test]
fn the_ribbon_color_button_opens_the_palette_and_a_box_colors_the_text() {
    use quill_core::props::Rgb;
    let mut doc = quill_core::text::from_plain_text("Some text");
    doc.main.paras[0].format_range(0, 9, &mut |c| c.color = Rgb(0x336699));
    let mut state = WinState::new(DocView::new(doc, "Doc".into()));
    state.width = 900.0;
    state.height = 700.0;
    state.view.sel = Selection::new(Position::new(0, 0), Position::new(0, 4));
    let Some(mut fonts) = quill_view::test_support::test_fonts() else {
        return;
    };
    let mut cache = GlyphCache::new();
    let mut label = Label {
        fonts: &mut fonts,
        cache: &mut cache,
    };
    let env = Env {
        font_names: &[],
        font_families: &[],
        recent: &[],
        windows: &[],
    };
    state.open_popup(Hit::ColorPopup, &mut label, &env);
    assert!(state.menu.is_none(), "the palette is not a menu");
    let t = state
        .toolbar
        .color_palette
        .as_ref()
        .expect("the palette opens");
    // The selection's own color is in the custom row, marked.
    assert!(
        t.pop
            .items
            .iter()
            .any(|i| i.rgb == Some(0x336699) && i.selected)
    );
    // Press the red standard box.
    let red = t
        .pop
        .items
        .iter()
        .find(|i| i.rgb == Some(0xFF0000))
        .unwrap();
    let (x, y) = (t.panel.x + red.rect.x + 2.0, t.panel.y + red.rect.y + 2.0);
    // The red box has the color's name for a tooltip.
    assert_eq!(state.tool_palette_item_at(x, y), Some(red.id));
    assert!(red.tip.is_some());
    // The palette stays open and painting sees a preview.
    state.tool_palette_down(x, y);
    assert!(
        state.toolbar.color_palette.is_some(),
        "choosing only marks the box"
    );
    assert_eq!(
        state.view.doc.main.paras[0].chp_of_char(0).color,
        Rgb(0x336699)
    );
    let preview = state
        .preview_document()
        .expect("the selected swatch previews");
    assert_eq!(preview.main.paras[0].chp_of_char(0).color, Rgb(0xFF0000));
    assert_eq!(preview.main.paras[0].chp_of_char(5).color, Rgb(0x336699));
    // OK colors the text and puts the palette away.
    let t = state.toolbar.color_palette.as_ref().unwrap();
    let ok = t.pop.items.iter().find(|i| i.id == "ok").unwrap();
    let (x, y) = (t.panel.x + ok.rect.x + 2.0, t.panel.y + ok.rect.y + 2.0);
    assert_eq!(state.tool_palette_item_at(x, y), Some("ok"));
    state.tool_palette_down(x, y);
    assert!(state.toolbar.color_palette.is_none(), "OK puts it away");
    assert_eq!(
        state.view.doc.main.paras[0].chp_of_char(0).color,
        Rgb(0xFF0000)
    );
    assert_eq!(
        state.view.doc.main.paras[0].chp_of_char(5).color,
        Rgb(0x336699)
    );
    // A press outside only puts it away.
    state.open_popup(Hit::ColorPopup, &mut label, &env);
    assert!(state.tool_palette_down(2.0, 2.0).is_some());
    assert!(state.toolbar.color_palette.is_none());
    assert!(state.preview_document().is_none());
}

#[test]
fn the_toolbar_palette_deletes_a_custom_color_with_the_same_question() {
    use quill_core::props::Rgb;
    let mut doc = quill_core::text::from_plain_text("Some text");
    doc.main.paras[0].format_range(0, 9, &mut |c| c.color = Rgb(0x336699));
    let mut state = WinState::new(DocView::new(doc, "Doc".into()));
    state.width = 900.0;
    state.height = 700.0;
    state.view.sel = Selection::new(Position::new(0, 0), Position::new(0, 4));
    state.open_tool_palette(Rect::new(100.0, 40.0, 30.0, 20.0));
    let press = |state: &mut WinState, id: &str| {
        let t = state
            .toolbar
            .color_palette
            .as_ref()
            .expect("the palette is out");
        let it = t.pop.items.iter().find(|i| i.id == id).unwrap();
        assert!(it.enabled, "{id}");
        let (x, y) = (t.panel.x + it.rect.x + 2.0, t.panel.y + it.rect.y + 2.0);
        state.tool_palette_down(x, y);
    };
    // The selection's color is chosen when it opens, so Delete is ready.
    press(&mut state, "delete_color");
    assert!(state.toolbar.color_palette.is_none());
    assert!(matches!(
        state.dialogs[0].0,
        Which::Alert(format_dialogs::Alert::DeleteColor(Rgb(0x336699), _))
    ));
    // Cancel changes nothing.
    let mut clip = Clipboard::without_system();
    state.dialog_outcome(Outcome::Cancel, &mut clip);
    assert!(state.dialogs.is_empty());
    assert_eq!(
        state.view.doc.main.paras[0].chp_of_char(0).color,
        Rgb(0x336699)
    );
    assert!(!state.view.doc.is_modified());
    state.open_tool_palette(Rect::new(100.0, 40.0, 30.0, 20.0));
    press(&mut state, "delete_color");
    // Replace starts on black.
    state.dialog_outcome(Outcome::Button("choose"), &mut clip);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(
        state.view.doc.main.paras[0].chp_of_char(8).color,
        Rgb::BLACK
    );
    assert_eq!(state.view.doc.undo_label(), Some("Delete Color"));
}

#[test]
fn a_point_is_in_the_window_only_inside_its_size() {
    let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
    state.width = 800.0;
    state.height = 600.0;
    assert!(state.point_in_window(10.0, 10.0));
    assert!(state.point_in_window(799.0, 599.0));
    assert!(!state.point_in_window(-1.0, 10.0));
    assert!(!state.point_in_window(10.0, 601.0));
    assert!(!state.point_in_window(900.0, 10.0));
}

#[test]
fn right_clicking_a_tables_handle_selects_the_table_not_the_line_above() {
    let Some(mut fonts) = quill_view::test_support::test_fonts() else {
        return;
    };
    let mut doc = quill_core::text::from_plain_text("A line before the table");
    let end = doc.main.paras[0].text.len();
    doc.begin("t", Default::default());
    doc.insert_table(quill_core::StoryId::Main, Position::new(0, end), 2, 2, 4000);
    doc.commit(Default::default());
    let mut state = WinState::new(DocView::new(doc, "Doc".into()));
    state.width = 900.0;
    state.height = 700.0;
    state.view.area = Rect::new(40.0, 40.0, 800.0, 600.0);
    let first_table_para = state
        .view
        .doc
        .main
        .paras
        .iter()
        .position(|p| p.pap.in_table)
        .expect("a table");
    assert!(first_table_para > 0, "text comes before the table");
    state.view.sel = Selection::caret(Position::new(first_table_para, 0));
    state.view.update_layout(&mut fonts);
    let (_, _, r) = state.view.table_handle().expect("the table has a handle");
    let z = state.view_zoom();
    let mut clip = Clipboard::new();
    let (menu, _) = state
        .context_menu_at((r.x + r.w / 2.0) * z, (r.y + r.h / 2.0) * z, &mut clip)
        .expect("a menu opens on the handle");
    assert!(menu.items.iter().any(|i| i.label.starts_with("Borders")));
    let ts =
        quill_view::docview::table_edit::table_selection(&state.view).expect("a table is selected");
    assert_eq!(ts.rows.len(), 2, "the whole table is selected");
    assert_eq!((ts.from, ts.to), (0, 1));
    assert!(state.view.sel.start().para >= first_table_para);
}

/// The choices, the enabled state and the labels of the front dialog.
fn paste_special_summary(
    state: &WinState,
) -> (Vec<quill_view::docview::Form>, Vec<(String, bool)>) {
    let (which, d) = state.dialogs.last().expect("a dialog");
    let Which::PasteSpecial(forms) = which else {
        panic!("not Paste Special");
    };
    (
        forms.clone(),
        d.items
            .iter()
            .map(|i| (i.label.clone(), i.enabled))
            .collect(),
    )
}

#[test]
fn paste_special_opens_alike_from_the_menu_and_from_a_script() {
    use quill_core::{CharProps, Position, StoryId};

    let env = Env {
        font_names: &[],
        font_families: &[],
        recent: &[],
        windows: &[],
    };
    let mut copied = Document::new();
    let style = copied.styles.get(0).chp;
    copied.insert_plain(
        StoryId::Main,
        Position::new(0, 0),
        "Words",
        CharProps { ..style },
    );
    for mut clip in [
        Clipboard::without_system(),
        Clipboard::with_test_external_text(copied),
    ] {
        // What the window opens for its clipboard ...
        let mut menu = WinState::new(DocView::new(Document::new(), "Menu".into()));
        menu.open_paste_special(clip.forms());
        // ... is what the menu command and --snapshot's cmd step open.
        let mut script = WinState::new(DocView::new(Document::new(), "Script".into()));
        script.open_dialog_with_clipboard(DialogId::PasteSpecial, &env, &mut clip);
        assert_eq!(paste_special_summary(&menu), paste_special_summary(&script));
        // Choosing Paste does the same in both.
        quill_view::questions::set_test_fonts_answer(false);
        let mut pasted = Vec::new();
        for state in [&mut menu, &mut script] {
            state.dialog_key(DKey::Return, None, &mut clip);
            pasted.push(state.view.doc.main.paras[0].text.clone());
        }
        assert_eq!(pasted[0], pasted[1]);
        // An empty clipboard pastes nothing; the other pastes its words.
        assert_eq!(pasted[0].is_empty(), clip.forms().is_empty());
    }
}

/// The arrow beside the ribbon's Paste lists the other ways to paste, live
/// only when the clipboard has something for them.
#[test]
fn the_paste_arrow_offers_paste_special_and_paste_as_text() {
    let Some(mut fonts) = quill_view::test_support::test_fonts() else {
        return;
    };
    let mut cache = GlyphCache::new();
    let mut label = Label {
        fonts: &mut fonts,
        cache: &mut cache,
    };
    let copied = quill_core::text::from_plain_text("Words");
    for (mut clip, live) in [
        (Clipboard::without_system(), false),
        (Clipboard::with_test_external_text(copied), true),
    ] {
        let mut state = WinState::new(DocView::new(Document::new(), "Paste".into()));
        (state.width, state.height) = (900.0, 700.0);
        state.open_paste_menu(&mut label, &mut clip);
        let track = state.menu.as_ref().expect("the menu opens");
        let shown: Vec<_> = track
            .menu()
            .items
            .iter()
            .map(|i| (track.actions[i.id as usize].clone(), i.enabled))
            .collect();
        let want = [Cmd::PasteSpecial, Cmd::PasteText].map(|c| (Action::Cmd(c), live));
        assert_eq!(shown, want);
    }
}

#[test]
fn an_empty_clipboard_says_so_and_cannot_paste() {
    let mut clip = Clipboard::without_system();
    let mut state = WinState::new(DocView::new(Document::new(), "Empty".into()));
    state.open_paste_special(clip.forms());
    let (forms, items) = paste_special_summary(&state);
    assert!(forms.is_empty());
    assert!(items.iter().any(|(l, _)| l == "The Clipboard is empty."));
    let (_, d) = state.dialogs.last().unwrap();
    assert!(!d.is_enabled("ok"));
}

#[test]
fn a_new_color_from_the_toolbar_palette_joins_the_palette_and_brings_it_back() {
    use quill_core::props::Rgb;
    let before = quill_base::settings::with(|s| s.named_colors.clone());
    quill_base::settings::update(|s| s.named_colors.clear());
    let mut doc = quill_core::text::from_plain_text("Some text");
    doc.main.paras[0].format_range(0, 9, &mut |c| c.color = Rgb(0x336699));
    let mut state = WinState::new(DocView::new(doc, "Doc".into()));
    state.width = 900.0;
    state.height = 700.0;
    state.open_tool_palette(Rect::new(100.0, 40.0, 30.0, 20.0));
    let t = state.toolbar.color_palette.as_ref().unwrap();
    let new = t.pop.items.iter().find(|i| i.id == "new_color").unwrap();
    let (x, y) = (t.panel.x + new.rect.x + 2.0, t.panel.y + new.rect.y + 2.0);
    state.tool_palette_down(x, y);
    assert!(state.toolbar.color_palette.is_none() && state.toolbar.return_to_color);
    // The editor hands the color back.
    state.color_edited(quill_widgets::palette::Target::Text, Rgb(0x123456));
    let t = state
        .toolbar
        .color_palette
        .as_ref()
        .expect("the palette comes back");
    let chip = t.pop.items.iter().find(|i| i.rgb == Some(0x123456));
    assert!(
        chip.is_some_and(|i| i.selected),
        "the new color is a marked chip"
    );
    assert!(quill_base::settings::with(|s| s
        .named_colors
        .iter()
        .any(|(c, _)| *c == 0x123456)));
    // The text is not colored until OK.
    assert_eq!(
        state.view.doc.main.paras[0].chp_of_char(0).color,
        Rgb(0x336699)
    );
    quill_base::settings::update(|s| s.named_colors = before);
}

#[test]
fn picture_metadata_asks_before_decorative_removes_the_description() {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&72u32.to_be_bytes());
    png.extend_from_slice(&72u32.to_be_bytes());
    png.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut pic = quill_core::Picture::from_bytes(png).unwrap();
    pic.description = "A red dot".into();
    let mut view = DocView::new(Document::new(), "Pictures".into());
    view.insert_picture(pic);
    let object = quill_core::para::chars::OBJECT.len_utf8();
    view.sel = Selection::new(Position::new(0, 0), Position::new(0, object));
    let mut state = WinState::new(view);
    let env = Env {
        font_names: &[],
        font_families: &[],
        recent: &[],
        windows: &[],
    };
    let mut clip = Clipboard::without_system();
    let description = |s: &WinState| s.view.selected_picture_copy().unwrap().1.description;
    state.open_dialog(DialogId::PictureMetadata, &env);
    assert!(matches!(state.dialogs[0].0, Which::PictureText(_)));
    state.dialogs[0].1.set_on("decorative", true);
    state.dialog_outcome(Outcome::Changed("decorative"), &mut clip);
    // OK asks first; Cancel goes back to the dialog with nothing changed.
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(state.dialogs.len(), 2);
    assert!(matches!(
        state.dialogs[1].0,
        Which::Alert(format_dialogs::Alert::DropDescription(..))
    ));
    state.dialog_outcome(Outcome::Cancel, &mut clip);
    assert_eq!(state.dialogs.len(), 1);
    assert_eq!(description(&state), "A red dot");
    // OK to the question closes both and marks the picture.
    state.dialog_outcome(Outcome::Ok, &mut clip);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert!(state.dialogs.is_empty());
    let (_, pic) = state.view.selected_picture_copy().unwrap();
    assert!(pic.decorative && pic.description.is_empty());
    // A description too long to keep is refused with a message, and the
    // dialog stays open with the text as typed.
    state.open_dialog(DialogId::PictureMetadata, &env);
    state.dialogs[0].1.set_on("decorative", false);
    state.dialog_outcome(Outcome::Changed("decorative"), &mut clip);
    let long = "x".repeat(1_001);
    state.dialogs[0].1.set_field("description", &long);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert!(matches!(
        state.dialogs[1].0,
        Which::Alert(format_dialogs::Alert::Info)
    ));
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(state.dialogs.len(), 1);
    assert_eq!(state.dialogs[0].1.field_text("description"), long);
    assert!(description(&state).is_empty());
}

#[test]
fn table_properties_says_why_it_refuses_a_column_too_narrow() {
    let mut doc = quill_core::text::from_plain_text("");
    doc.begin("t", Default::default());
    doc.insert_table(quill_core::StoryId::Main, Position::new(0, 0), 2, 2, 2000);
    doc.commit(Default::default());
    let mut view = DocView::new(doc, "Table".into());
    view.sel = Selection::caret(Position::new(0, 0));
    let mut state = WinState::new(view);
    let env = Env {
        font_names: &[],
        font_families: &[],
        recent: &[],
        windows: &[],
    };
    let mut clip = Clipboard::without_system();
    state.open_dialog(DialogId::TableProperties, &env);
    assert!(matches!(state.dialogs[0].0, Which::TableProperties(_)));
    // The Column tab.
    state.dialogs[0].1.set_selected("tab", 2);
    state.dialog_outcome(Outcome::Changed("tab"), &mut clip);
    state.dialogs[0].1.set_field("width", "0.1 in");
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(state.dialogs.len(), 2);
    assert!(matches!(
        state.dialogs[1].0,
        Which::Alert(format_dialogs::Alert::Info)
    ));
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(state.dialogs.len(), 1);
}

#[test]
fn table_properties_keeps_borders_in_its_draft_until_ok() {
    let mut doc = quill_core::Document::new();
    let sel = Selection::caret(Position::new(0, 0));
    doc.begin("Insert Table", sel);
    doc.insert_table(quill_core::StoryId::Main, Position::new(0, 0), 2, 2, 2000);
    doc.commit(sel);
    let mut state = WinState::new(DocView::new(doc, "Table".into()));
    let original = state.view.doc.main.paras.clone();
    let env = Env {
        font_names: &[],
        font_families: &[],
        recent: &[],
        windows: &[],
    };
    let mut clip = Clipboard::without_system();
    for accept in [false, true] {
        state.open_dialog(DialogId::TableProperties, &env);
        state.dialog_outcome(Outcome::Button("border"), &mut clip);
        state.dialogs[1].1.set_on("p_box", true);
        state.dialog_outcome(Outcome::Changed("p_box"), &mut clip);
        state.dialog_outcome(Outcome::Ok, &mut clip);
        assert_eq!(state.view.doc.main.paras, original);
        assert_ne!(state.preview_document().unwrap().main.paras, original);
        state.dialog_outcome(
            if accept { Outcome::Ok } else { Outcome::Cancel },
            &mut clip,
        );
        assert!(state.dialogs.is_empty());
        if accept {
            assert_ne!(state.view.doc.main.paras, original);
            assert_eq!(state.view.doc.undo_label(), Some("Table Properties"));
            state.view.doc.undo().unwrap();
        }
        assert_eq!(state.view.doc.main.paras, original);
    }
}

#[test]
fn cancelling_table_properties_after_insert_table_format_inserts_nothing() {
    let doc = quill_core::text::from_plain_text("Body text");
    let mut state = WinState::new(DocView::new(doc, "Table".into()));
    let original = quill_formats::native::write(&state.view.doc, 0);
    let env = Env {
        font_names: &[],
        font_families: &[],
        recent: &[],
        windows: &[],
    };
    let mut clip = Clipboard::without_system();
    // Cancel discards the provisional table and its staged borders.
    for borders_first in [false, true] {
        state.open_dialog(DialogId::InsertTable, &env);
        state.dialog_outcome(Outcome::Button("format"), &mut clip);
        assert!(matches!(state.dialogs[0].0, Which::TableProperties(_)));
        if borders_first {
            state.dialog_outcome(Outcome::Button("border"), &mut clip);
            state.dialogs[1].1.set_on("p_none", true);
            state.dialog_outcome(Outcome::Changed("p_none"), &mut clip);
            state.dialog_outcome(Outcome::Ok, &mut clip);
        }
        state.dialog_outcome(Outcome::Cancel, &mut clip);
        assert!(state.dialogs.is_empty());
        assert_eq!(quill_formats::native::write(&state.view.doc, 0), original);
        assert!(!state.view.doc.is_modified());
        assert_eq!(state.view.doc.undo_label(), None);
    }
    state.open_dialog(DialogId::InsertTable, &env);
    state.dialog_outcome(Outcome::Button("format"), &mut clip);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert!(state.view.current_pap().in_table, "OK keeps the table");
}

#[test]
fn borders_in_a_table_open_on_cells_and_can_go_to_the_paragraph() {
    let mut doc = quill_core::text::from_plain_text("");
    doc.begin("t", Default::default());
    doc.insert_table(quill_core::StoryId::Main, Position::new(0, 0), 2, 2, 2000);
    doc.commit(Default::default());
    let mut view = DocView::new(doc, "Table".into());
    view.sel = Selection::caret(Position::new(0, 0));
    let mut state = WinState::new(view);
    let env = Env {
        font_names: &[],
        font_families: &[],
        recent: &[],
        windows: &[],
    };
    let mut clip = Clipboard::without_system();
    state.open_dialog(DialogId::Border, &env);
    assert_eq!(state.dialogs[0].1.selected("applyto"), 1, "Cells");
    state.dialogs[0].1.set_selected("applyto", 0);
    state.dialog_outcome(Outcome::Changed("applyto"), &mut clip);
    state.dialogs[0].1.set_on("top", true);
    state.dialog_outcome(Outcome::Changed("top"), &mut clip);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert!(state.dialogs.is_empty());
    let paras = &state.view.doc.main.paras;
    assert!(!paras[0].pap.borders.top.is_none(), "the caret's paragraph");
    assert!(paras[1].pap.borders.top.is_none(), "and no other");
}

#[test]
fn view_commands_in_a_pane_change_the_main_text() {
    use quill_base::commands::Cmd;
    use quill_view::docview::Effect;
    let mut doc = quill_core::text::from_plain_text("Body");
    doc.headers[0] = quill_core::text::from_plain_text("Header").main;
    let mut clip = quill_view::docview::Clipboard::without_system();
    for story in [
        quill_core::StoryId::Annotations,
        quill_core::StoryId::Header,
    ] {
        let mut state = WinState::new(DocView::new(doc.clone(), "Test".into()));
        state.open_pane(story);
        assert!(state.view.in_pane);
        for cmd in [Cmd::PageLayoutView, Cmd::OutlineView, Cmd::NormalView] {
            // The pane asks for the main text's view to change, and stays
            // in Normal itself with the keyboard.
            assert_eq!(
                state.view.exec(cmd, false, &mut clip),
                Effect::MainView(cmd)
            );
            state.main_view_mut().set_view(cmd);
            assert!(
                !state.view.page_view && !state.view.outline,
                "{story:?} {cmd:?}"
            );
            assert!(state.view.in_pane);
            let main = state.main_view();
            assert_eq!(
                main.page_view,
                cmd == Cmd::PageLayoutView,
                "{story:?} {cmd:?}"
            );
            assert_eq!(main.outline, cmd == Cmd::OutlineView, "{story:?} {cmd:?}");
        }
        state.main_view_mut().set_view(Cmd::PageLayoutView);
        state.focus_main();
        assert!(!state.view.in_pane && state.view.page_view);
        assert_eq!(
            state.view.exec(Cmd::NormalView, false, &mut clip),
            Effect::None
        );
        assert!(!state.view.page_view);
    }
}

#[test]
fn formatting_an_annotation_stays_with_its_text_when_the_pane_closes() {
    use quill_core::props::{Rgb, Underline};

    let mut doc = quill_core::text::from_plain_text("Body text");
    let id = doc.insert_annotation(Position::new(0, 4), Default::default(), Default::default());
    let mut state = WinState::new(DocView::new(doc, "Test".into()));
    state.open_note_in(quill_core::StoryId::Annotations, id);
    let mut clipboard = Clipboard::without_system();
    for cmd in [Cmd::Bold, Cmd::Italic, Cmd::Underline, Cmd::Strikethru] {
        state.view.exec(cmd, false, &mut clipboard);
    }
    let color = Rgb(0x275AB5);
    state.view.set_color(color);
    state.view.type_text("Formatted remark");
    state.close_pane();

    let doc = &state.main_view().doc;
    let at = doc.annotation_text_start(id).unwrap();
    let format = doc.annotations.paras[at.para].chp_of_char(at.offset);
    assert!(format.bold && format.italic && format.strike);
    assert_eq!(format.underline, Underline::Single);
    assert_eq!(format.color, color);
    assert!(!doc.main.paras[0].chp_of_char(0).bold);
    assert_eq!(doc.annotation_text(id), "Formatted remark");
}

#[test]
fn typing_in_an_annotation_is_not_tracked_and_tracking_stays_on() {
    use quill_core::notes::AnnotationInfo;
    let mut doc = quill_core::text::from_plain_text("Body text");
    let id = doc.insert_annotation(
        Position::new(0, 4),
        Default::default(),
        AnnotationInfo::default(),
    );
    doc.props.track_changes = true;
    let mut state = WinState::new(DocView::new(doc, "Test".into()));
    state.open_note_in(quill_core::StoryId::Annotations, id);
    state.view.type_text("Untracked remark");
    state.focus_main();
    state.sync_pane();
    let main = state.main_view();
    assert!(main.doc.annotation_text(id).contains("Untracked remark"));
    assert!(!quill_core::tracking::any_changes(
        &main.doc.annotations.paras
    ));
    assert!(main.doc.props.track_changes);
    // Typing in the text is still tracked.
    state.view.type_text("x");
    assert!(state.main_view().doc.has_changes());
}

#[test]
fn the_badge_strip_is_left_out_when_it_would_cut_the_page_short() {
    let mut doc = quill_core::text::from_plain_text("Body text");
    doc.props.track_changes = true;
    let mut state = WinState::new(DocView::new(doc, "Test".into()));
    state.view.type_text("x");
    assert!(state.main_view().doc.has_changes());
    state.view.page_view = true;
    let page = state.main_view().content_width() * state.view_zoom() / state.ui;
    // Room for the page and the strip: the strip is kept beside it.
    let wide = page + revisions::BADGE_LANE + 1.0;
    assert_eq!(state.badge_lane(wide), revisions::BADGE_LANE);
    // Room for the page only: the page keeps it, and badges go over its edge.
    assert_eq!(state.badge_lane(page + 1.0), 0.0);
    assert_eq!(state.badge_lane(page / 2.0), 0.0);
}

#[test]
fn pane_sync_keeps_edits_to_an_inherited_final_section_header() {
    let mut doc = quill_core::text::from_plain_text("First");
    doc.insert_section_break(Position::new(0, 5));
    let story = quill_core::StoryId::Header;
    let mut state = WinState::new(DocView::new(doc, "Test".into()));
    state.open_pane_in(story, 1);
    assert_eq!(state.main_view().doc.header_source(1), 0);

    state.view.type_text("Final header");
    state.sync_pane();
    state.view.type_text(" edit");
    state.close_pane();

    let doc = &state.main_view().doc;
    assert_eq!(doc.header_source(1), 1);
    assert_eq!(
        doc.header_story(1, story).paras[0].text,
        "Final header edit"
    );
    assert!(doc.header_story(0, story).paras[0].text.is_empty());
}

#[test]
fn ime_candidates_follow_the_focused_field() {
    use super::input::TextTarget;

    let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
    state.ui = 2.0;
    let mut dialog = Dialog::new("Find", 200.0, 100.0);
    dialog.modeless = true;
    dialog.field("find", "", 10.0, 20.0, 80.0);
    dialog.place(600.0, 400.0, 50.0);
    let field = dialog.item_rect("find").unwrap();
    state.dialogs.push((Which::GoTo, dialog));

    assert_eq!(state.text_target(), TextTarget::Dialog);
    let area = state.ime_cursor_area().unwrap();
    assert_eq!((area.x, area.y), (field.x * 2.0, field.y * 2.0));

    state.dialogs.last_mut().unwrap().1.inactive = true;
    assert_eq!(state.text_target(), TextTarget::Document);
    state.begin_zoom_edit();
    assert_eq!(state.text_target(), TextTarget::Zoom);
}

#[test]
fn the_ribbon_leaves_room_below_a_menu_bar_in_the_window() {
    use quill_widgets::menu::MENU_BAR_HEIGHT;
    let mut state = WinState::new(DocView::new(Document::new(), "Gap".into()));
    state.toolbar.show = true;
    state.native.own_menu_bar = true;
    let gap = crate::ribbon::MENU_GAP;
    assert_eq!(state.toolbar_top(), MENU_BAR_HEIGHT + gap);
    assert_eq!(
        state.ruler_top(),
        state.toolbar_top() + state.ribbon_height()
    );
    // The Mac's menu bar is not in the window; Windows' and GTK's are.
    state.native.own_menu_bar = false;
    let alone = if cfg!(target_os = "macos") { 0.0 } else { gap };
    assert_eq!(state.toolbar_top(), alone);
    // Without a ribbon there are no tabs to keep clear of the menu bar.
    state.toolbar.show = false;
    state.native.own_menu_bar = true;
    assert_eq!(state.ruler_top(), MENU_BAR_HEIGHT);
}

#[test]
fn the_ribbon_switches_tabs_runs_buttons_folds_and_anchors_pop_ups() {
    use crate::ribbon::Tab;
    let Some(mut fonts) = quill_view::test_support::test_fonts() else {
        return;
    };
    let mut cache = GlyphCache::new();
    let mut clip = Clipboard::new();
    let env = Env {
        font_names: &[],
        font_families: &[],
        recent: &[],
        windows: &[],
    };
    let mut state = WinState::new(DocView::new(Document::new(), "Ribbon".into()));
    state.width = 900.0;
    state.height = 700.0;
    paint_editor(&mut state, 900, 700, &mut fonts);
    let ribbon_top = state.toolbar_top();
    assert_eq!(
        state.ribbon_height(),
        crate::ribbon::TAB_H + crate::ribbon::panel_height()
    );
    assert_eq!(state.ruler_top(), ribbon_top + state.ribbon_height());

    let mut click = |state: &mut WinState, x: f32, y: f32| {
        let mut label = Label {
            fonts: &mut fonts,
            cache: &mut cache,
        };
        state.mouse_down(x, y, Mods::default(), &mut label, &env, &mut clip);
        state.mouse_up(x, y, &mut clip);
    };

    // A click on the Insert tab shows it.
    click(&mut state, 90.0, ribbon_top + 14.0);
    assert_eq!(state.toolbar.ribbon.tab, Tab::Insert);
    click(&mut state, 30.0, ribbon_top + 14.0);
    assert_eq!(state.toolbar.ribbon.tab, Tab::Home);

    // The pop-ups open under their own fields.
    let font_field = state
        .toolbar
        .ribbon
        .item_rect(Hit::FontPopup)
        .expect("Font field");
    assert_eq!(state.toolbar_popup_rect(Hit::FontPopup), font_field);

    // Bold on the ribbon turns bold on at the insertion point.
    assert!(!state.view.current_chp().bold);
    let bold = state
        .toolbar
        .ribbon
        .item_rect(Hit::Bold)
        .expect("Bold button");
    click(&mut state, bold.x + bold.w / 2.0, bold.y + bold.h / 2.0);
    assert!(state.view.current_chp().bold);

    // Buttons for things that can be on show whether they are.
    for cmd in [
        Cmd::Strikethru,
        Cmd::Bullet,
        Cmd::NumberedList,
        Cmd::SplitWindow,
        Cmd::ViewFootnotes,
    ] {
        assert!(!state.ribbon_command_on(cmd), "{cmd:?}");
    }
    let mut private = Clipboard::without_system();
    state.view.exec(Cmd::Strikethru, false, &mut private);
    assert!(state.ribbon_command_on(Cmd::Strikethru));
    state.view.exec(Cmd::Bullet, false, &mut private);
    assert!(state.ribbon_command_on(Cmd::Bullet));
    assert!(!state.ribbon_command_on(Cmd::NumberedList));
    state.view.exec(Cmd::NumberedList, false, &mut private);
    assert!(state.ribbon_command_on(Cmd::NumberedList));
    assert!(!state.ribbon_command_on(Cmd::Bullet));
    state.toggle_split();
    assert!(state.ribbon_command_on(Cmd::SplitWindow));
    state.toggle_split();
    state.open_pane(quill_core::StoryId::Notes);
    assert!(state.ribbon_command_on(Cmd::ViewFootnotes));
    state.close_pane();

    // Folding leaves the tabs and gives the room back.
    let fold = state
        .toolbar
        .ribbon
        .item_at(state.width - 150.0, ribbon_top + 14.0)
        .expect("the fold arrow");
    click(&mut state, fold.rect.x + 4.0, fold.rect.y + 4.0);
    assert!(state.toolbar.ribbon.folded);
    assert_eq!(state.ribbon_height(), crate::ribbon::TAB_H);
}

#[test]
fn style_editor_apply_previews_and_cancel_takes_it_back() {
    let mut doc = quill_core::text::from_plain_text("Body text");
    let selection = quill_core::Selection::caret(quill_core::Position::new(0, 0));
    for _ in 0..100 {
        doc.begin("Edit", selection);
        doc.insert_text(
            quill_core::StoryId::Main,
            selection.focus,
            "x",
            doc.main.paras[0].mark_chp,
        );
        doc.commit(selection);
    }
    let undo_depth = doc.undo_depth();
    let mut state = WinState::new(DocView::new(doc, "Doc".into()));
    let original = quill_formats::native::write(&state.view.doc, 0);
    let (d, st) = crate::style_dialog::editor(&state.view, &[], None);
    state.dialogs.push((Which::Style(st), d));
    let mut clip = Clipboard::new();
    {
        let d = &mut state.dialogs.last_mut().unwrap().1;
        d.set_field("name", "Preview me");
        d.set_on("bold", true);
    }
    state.dialog_outcome(Outcome::Changed("bold"), &mut clip);
    state.dialog_outcome(Outcome::Apply, &mut clip);
    let id = state.view.doc.styles.find("Preview me").unwrap();
    assert_eq!(state.view.doc.main.paras[0].pap.style, id, "Apply shows it");
    state.dialog_outcome(Outcome::Cancel, &mut clip);
    assert!(state.dialogs.is_empty());
    assert_eq!(state.view.doc.undo_depth(), undo_depth);
    assert_eq!(state.view.doc.redo_label(), None);
    assert_eq!(state.view.doc.styles.find("Preview me"), None);
    assert_eq!(quill_formats::native::write(&state.view.doc, 0), original);
}

#[test]
fn style_editor_ok_closes_after_edits_and_after_apply() {
    for apply_first in [false, true] {
        for new_style in [false, true] {
            let doc = quill_core::text::from_plain_text("Body text");
            let mut state = WinState::new(DocView::new(doc, "Doc".into()));
            let id = (!new_style).then(|| state.view.current_pap().style);
            let (d, st) = crate::style_dialog::editor(&state.view, &[], id);
            state.dialogs.push((Which::Style(st), d));
            let mut clip = Clipboard::new();
            {
                let d = &mut state.dialogs.last_mut().unwrap().1;
                if new_style {
                    d.set_field("name", "Fresh");
                }
                d.set_on("bold", true);
            }
            state.dialog_outcome(Outcome::Changed("bold"), &mut clip);
            if apply_first {
                state.dialog_outcome(Outcome::Apply, &mut clip);
            }
            state.dialog_outcome(Outcome::Ok, &mut clip);
            assert!(
                state.dialogs.is_empty(),
                "apply_first {apply_first}, new {new_style}"
            );
        }
    }
}

#[test]
fn style_editor_ok_closes_over_the_stylesheets_list() {
    let doc = quill_core::text::from_plain_text("Body text");
    let mut state = WinState::new(DocView::new(doc, "Doc".into()));
    let (d, st) = crate::style_dialog::list(&state.view);
    state.dialogs.push((Which::ParagraphStyles(st), d));
    let mut clip = Clipboard::new();
    state.dialog_outcome(Outcome::Button("edit"), &mut clip);
    assert!(matches!(state.dialogs[1].0, Which::Style(_)));
    state.dialogs[1].1.set_on("bold", true);
    state.dialog_outcome(Outcome::Changed("bold"), &mut clip);
    state.dialog_outcome(Outcome::Ok, &mut clip);
    assert_eq!(state.dialogs.len(), 1, "back at the list");
}

#[test]
fn painting_a_preview_leaves_the_real_text_and_its_layout_alone() {
    use quill_core::props::Rgb;
    let doc = quill_core::text::from_plain_text("Some text\nMore text");
    let mut state = WinState::new(DocView::new(doc, "Doc".into()));
    (state.width, state.height) = (900.0, 700.0);
    state.view.sel = Selection::new(Position::new(0, 0), Position::new(0, 4));
    let Some(mut fonts) = quill_view::test_support::test_fonts() else {
        return;
    };
    let mut cache = GlyphCache::new();
    let env = Env {
        font_names: &[],
        font_families: &[],
        recent: &[],
        windows: &[],
    };
    let mut pixels = vec![0; 900 * 700];
    let mut paint = |state: &mut WinState| {
        let mut canvas = Canvas::new(&mut pixels, 900, 700, 1.0);
        state.paint(&mut canvas, &mut fonts, &mut cache, &env, true);
        pixels.iter().any(|p| p & 0xFF_FFFF == 0xFF0000)
    };
    assert!(!paint(&mut state));
    state.open_tool_palette(Rect::default());
    state.tool_palette_press("std5", Some(false));
    // Painted twice: the second paint reuses the draft.
    paint(&mut state);
    paint(&mut state);
    assert!(state.preview.is_some());
    assert_eq!(
        state.view.doc.main.paras[0].chp_of_char(0).color,
        Rgb::BLACK
    );
    assert!(!state.view.doc.is_modified());
    // Clicking in the text reads the real layout between paints.
    state.view.caret_in_window();
    state.tool_palette_press("cancel", None);
    assert!(!paint(&mut state), "Cancel puts the old color back");
    assert!(state.preview.is_none());
}

#[test]
fn main_text_commands_do_nothing_in_a_pane() {
    use quill_base::commands::Cmd;
    use quill_core::StoryId;
    let mut clip = quill_view::docview::Clipboard::new();
    for story in [StoryId::Header, StoryId::Notes, StoryId::Annotations] {
        let mut doc = quill_core::text::from_plain_text("Body text.");
        doc.headers[0] = quill_core::text::from_plain_text("Header").main;
        let mut state = WinState::new(DocView::new(doc, "Test".into()));
        match story {
            StoryId::Notes => drop(state.view.insert_footnote(None)),
            StoryId::Annotations => drop(state.view.insert_annotation()),
            _ => {}
        }
        let before = state.view.doc.story(story).clone();
        let comments = state.view.doc.annotations.clone();
        state.open_pane(story);
        // A comment made here would leave its mark without its text; a
        // break or a table of contents has no place in a header or a note.
        for cmd in [
            Cmd::InsertAnnotation,
            Cmd::PageBreak,
            Cmd::ColumnBreak,
            Cmd::SectionBreakNextPage,
            Cmd::InsertToc,
            Cmd::InsertIndex,
        ] {
            assert!(!state.view.can(cmd), "{story:?} {cmd:?}");
            let effect = state.view.exec(cmd, false, &mut clip);
            assert_eq!(
                effect,
                quill_view::docview::Effect::None,
                "{story:?} {cmd:?}"
            );
        }
        assert!(state.view.status.is_some());
        state.close_pane();
        assert_eq!(state.view.doc.story(story), &before, "{story:?}");
        assert_eq!(state.view.doc.annotations, comments, "{story:?}");
        // The main text still takes them.
        assert!(state.view.can(Cmd::PageBreak));
    }
    // Formatting still reaches the pane's text.
    let mut doc = Document::new();
    doc.headers[0] = quill_core::text::from_plain_text("Header").main;
    let mut state = WinState::new(DocView::new(doc, "Test".into()));
    state.open_pane(StoryId::Header);
    state.view.exec(Cmd::SelectAll, false, &mut clip);
    state.view.exec(Cmd::Bold, false, &mut clip);
    state.close_pane();
    assert!(
        state.view.doc.story(StoryId::Header).paras[0]
            .chp_of_char(0)
            .bold
    );
}

#[test]
fn insert_page_number_goes_in_at_the_insertion_point() {
    use quill_base::commands::Cmd;
    use quill_core::StoryId;
    use quill_core::para::chars;
    let mut clip = quill_view::docview::Clipboard::new();
    let doc = quill_core::text::from_plain_text("Body text.");
    let mut state = WinState::new(DocView::new(doc, "Test".into()));
    state
        .view
        .set_selection(Selection::caret(Position::new(0, 4)));
    let effect = state.view.exec(Cmd::InsertPageNumber, false, &mut clip);
    assert_eq!(
        effect,
        quill_view::docview::Effect::InsertField(chars::FIELD_PAGE)
    );
    state.insert_field(chars::FIELD_PAGE);
    assert!(state.pane.is_none(), "the footer stays closed");
    assert_eq!(
        state.view.doc.main.paras[0].text,
        format!("Body{} text.", chars::FIELD_PAGE)
    );

    // In a header it goes in the header, at its insertion point.
    state.open_pane(StoryId::Header);
    state.insert_field(chars::FIELD_PAGES);
    assert!(
        state.view.doc.main.paras[0]
            .text
            .contains(chars::FIELD_PAGES)
    );
    state.close_pane();
    assert!(
        !state.view.doc.main.paras[0]
            .text
            .contains(chars::FIELD_PAGES)
    );

    // A footnote is not laid out by page, so it takes no page number.
    let _ = state.view.insert_footnote(None);
    state.open_pane(StoryId::Notes);
    let before = state.view.doc.main.clone();
    state.view.status = None;
    state.insert_field(chars::FIELD_PAGE);
    assert_eq!(state.view.doc.main, before);
    assert!(state.view.status.is_some());
}

/// Every dialog a command opens, and every Settings panel, uses only
/// controls the Mac draws natively, so none falls back to the canvas.
#[cfg(target_os = "macos")]
#[test]
fn every_dialog_a_command_opens_is_native_on_the_mac() {
    let env = Env {
        font_names: &[],
        font_families: &[],
        recent: &[],
        windows: &[],
    };
    // Text with a misspelling and a list item, the same in a table, and a
    // picture, so the dialogs that need one of them open.
    let text = || {
        let doc = quill_core::text::from_plain_text("Teh first line\nSecond line");
        let mut state = WinState::new(DocView::new(doc, "Dialogs".into()));
        state
            .view
            .set_selection(Selection::caret(Position::new(1, 0)));
        state
            .view
            .exec(Cmd::NumberedList, false, &mut Clipboard::new());
        state
    };
    let table = || {
        let mut state = text();
        let at =
            state
                .view
                .doc
                .insert_table(quill_core::StoryId::Main, Position::new(0, 0), 2, 2, 2000);
        state.view.set_selection(Selection::caret(at));
        state
    };
    let picture = || {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x40\0\0\0\x30\x08\x02\0\0\0".to_vec();
        let mut state = WinState::new(DocView::new(quill_core::Document::new(), "P".into()));
        state
            .view
            .insert_picture(quill_core::Picture::from_bytes(png).unwrap());
        let end = Position::new(0, quill_core::para::chars::OBJECT.len_utf8());
        state
            .view
            .set_selection(Selection::new(Position::new(0, 0), end));
        state
    };
    let mut opened = 0;
    for &id in super::dialog_tests::IDS {
        for mut state in [text(), table(), picture()] {
            state.open_dialog_with_clipboard(id, &env, &mut Clipboard::new());
            for (_, d) in &state.dialogs {
                assert!(
                    quill_widgets::mac_dialog::supported(d),
                    "{id:?}: {}",
                    d.title
                );
                opened += 1;
            }
        }
    }
    assert!(opened > 100, "only {opened} dialogs opened");
    for panel in 0..8 {
        let d = crate::prefs_dialog::preferences(panel, &[]);
        assert!(
            quill_widgets::mac_dialog::supported(&d),
            "Settings panel {panel}"
        );
    }
}

#[test]
fn pane_buttons_show_pressed_while_their_pane_is_open() {
    use quill_core::StoryId;
    let mut state = WinState::new(DocView::new(
        quill_core::text::from_plain_text("Text"),
        "Panes".into(),
    ));
    for cmd in [Cmd::ViewAnnotations, Cmd::Header, Cmd::Footer] {
        assert!(!state.ribbon_command_on(cmd), "{cmd:?}");
    }
    state.open_pane(StoryId::Header);
    assert!(state.ribbon_command_on(Cmd::Header));
    assert!(!state.ribbon_command_on(Cmd::Footer));
    state.close_pane();
    state.open_pane(StoryId::Footer);
    assert!(state.ribbon_command_on(Cmd::Footer));
    assert!(!state.ribbon_command_on(Cmd::Header));
    state.close_pane();
    let _ = state.view.insert_annotation();
    state.open_pane(StoryId::Annotations);
    assert!(state.ribbon_command_on(Cmd::ViewAnnotations));
}

/// Show Changes and Show Comments are about the main text, even while the
/// comments pane has the keyboard, as it does once a comment is opened.
#[test]
fn show_changes_and_show_comments_reach_the_main_text_from_a_pane() {
    use quill_core::StoryId;
    let mut state = WinState::new(DocView::new(
        quill_core::text::from_plain_text("Text"),
        "Markup".into(),
    ));
    let _ = state.view.insert_annotation();
    state.open_pane(StoryId::Annotations);
    let mut clip = Clipboard::new();
    for cmd in [Cmd::ShowChanges, Cmd::ShowComments] {
        assert!(state.ribbon_command_on(cmd), "{cmd:?}");
        state.act(Action::Cmd(cmd), &mut clip);
        assert!(!state.ribbon_command_on(cmd), "{cmd:?}");
    }
    let main = state.main_view();
    assert!(!main.show_changes && !main.show_comments);
    // A pane opened now follows the main text.
    state.close_pane();
    state.open_pane(StoryId::Header);
    assert!(!state.view.show_comments);
    state.act(Action::Cmd(Cmd::ShowComments), &mut clip);
    assert!(state.main_view().show_comments && state.view.show_comments);
}

#[test]
fn comments_pane_closes_the_pane_it_opened() {
    use quill_core::StoryId;
    let Some(mut fonts) = quill_view::test_support::test_fonts() else {
        return;
    };
    let mut state = WinState::new(DocView::new(
        quill_core::text::from_plain_text("Text"),
        "Pane".into(),
    ));
    let id = state.view.insert_annotation();
    let mut clip = Clipboard::new();
    // Drawing opens the pane by itself in a document with comments.
    paint_editor(&mut state, 900, 700, &mut fonts);
    assert!(state.ribbon_command_on(Cmd::ViewAnnotations));
    // It closes with the keyboard in the text or in the pane, stays closed
    // when the window draws, and opens again.
    for in_pane in [false, true] {
        if in_pane {
            state.focus_pane();
        }
        state.act(Action::Cmd(Cmd::ViewAnnotations), &mut clip);
        paint_editor(&mut state, 900, 700, &mut fonts);
        assert!(state.pane.is_none() && state.revisions_bounds().is_none());
        assert!(!state.ribbon_command_on(Cmd::ViewAnnotations));
        let effect = state.act(Action::Cmd(Cmd::ViewAnnotations), &mut clip);
        assert_eq!(effect, Effect::OpenNote(StoryId::Annotations, id));
        state.open_note_in(StoryId::Annotations, id);
        assert!(state.ribbon_command_on(Cmd::ViewAnnotations));
    }
}

#[test]
fn header_footer_and_footnotes_close_the_pane_they_opened() {
    use quill_core::StoryId;
    let env = Env {
        font_names: &[],
        font_families: &[],
        recent: &[],
        windows: &[],
    };
    let mut doc = quill_core::text::from_plain_text("Text");
    doc.props.even_odd_headers = true;
    let mut state = WinState::new(DocView::new(doc, "Panes".into()));
    let mut clip = Clipboard::new();
    // The View menu's items that are checked.
    let checked = |state: &WinState| {
        let (menus, _) = crate::app_menus::build(&state.context(&env));
        let view = menus.into_iter().find(|m| m.title == "View").unwrap();
        let panes = ["Odd Header", "Odd Footer", "Even Header", "Footnotes"];
        let on = view.items.into_iter().filter(|i| i.checked);
        on.map(|i| i.label)
            .filter(|l| panes.contains(&l.as_str()))
            .collect::<Vec<_>>()
    };
    for (action, story, label) in [
        (Action::Cmd(Cmd::Header), StoryId::Header, "Odd Header"),
        (Action::Cmd(Cmd::Footer), StoryId::Footer, "Odd Footer"),
        (
            Action::Pane(StoryId::EvenHeader),
            StoryId::EvenHeader,
            "Even Header",
        ),
        (Action::Cmd(Cmd::ViewFootnotes), StoryId::Notes, "Footnotes"),
    ] {
        state.act(action.clone(), &mut clip);
        assert_eq!(state.pane.as_ref().map(|p| p.story), Some(story));
        assert_eq!(checked(&state), [label]);
        // What was typed in the pane is kept when it closes.
        state.view.type_text("Kept");
        state.act(action, &mut clip);
        assert!(state.pane.is_none(), "{label}");
        assert!(checked(&state).is_empty(), "{label}");
        if story != StoryId::Notes {
            let text = &state.view.doc.story(story).paras[0].text;
            assert!(text.contains("Kept"), "{label}: {text}");
        }
    }
    // Another header's item changes the pane to that header.
    state.act(Action::Pane(StoryId::EvenHeader), &mut clip);
    state.act(Action::Cmd(Cmd::Header), &mut clip);
    assert_eq!(state.pane.as_ref().map(|p| p.story), Some(StoryId::Header));
}

/// The ribbon's Header is pressed for the even pages' header too, and a
/// click on a pressed button closes the pane, whichever header it shows.
#[test]
fn a_click_on_the_pressed_header_button_closes_any_header() {
    use quill_core::StoryId;
    let Some(mut fonts) = quill_view::test_support::test_fonts() else {
        return;
    };
    let env = Env {
        font_names: &[],
        font_families: &[],
        recent: &[],
        windows: &[],
    };
    let mut state = WinState::new(DocView::new(Document::new(), "Header".into()));
    state.toolbar.ribbon.show_tab(crate::ribbon::Tab::Layout);
    let mut cache = GlyphCache::new();
    let mut clip = Clipboard::new();
    for (story, open_after) in [(StoryId::EvenHeader, false), (StoryId::Footer, true)] {
        state.open_pane(story);
        paint_editor(&mut state, 900, 700, &mut fonts);
        let button = (0..100)
            .filter_map(|i| {
                let (x, y) = state.toolbar.ribbon.item_corner(i)?;
                state.toolbar.ribbon.item_at(x + 2.0, y + 2.0)
            })
            .find(|i| i.target == crate::ribbon::Target::Cmd(Cmd::Header))
            .expect("the Header button");
        let mut label = Label {
            fonts: &mut fonts,
            cache: &mut cache,
        };
        let at = (button.rect.x + 2.0, button.rect.y + 2.0);
        state.ribbon_click(at, &mut label, &env, &mut clip);
        assert_eq!(state.pane.is_some(), open_after, "{story:?}");
    }
    assert_eq!(state.pane.as_ref().map(|p| p.story), Some(StoryId::Header));
}

/// Dialogs the Mac shows with its own controls.
#[cfg(target_os = "macos")]
mod native_dialogs {
    use quill_widgets::dialog::Dialog;
    use quill_widgets::mac_dialog::supported;

    #[test]
    fn the_character_dialog_with_its_color_button_is_native() {
        let view = quill_view::docview::DocView::new(quill_core::Document::new(), "t".into());
        let (dialog, _) = crate::format_dialogs::character(&view, &[]);
        assert!(supported(&dialog));
        let mut swatch = Dialog::new("Colors", 200.0, 100.0);
        swatch.swatch("preview", 10.0, 10.0, 40.0, 40.0, 0);
        assert!(!supported(&swatch));
    }

    #[test]
    fn borders_and_shading_is_native_and_titled_like_its_menu_command() {
        let view = quill_view::docview::DocView::new(quill_core::Document::new(), "t".into());
        let (dialog, _) = crate::border_dialog::border(&view);
        assert!(supported(&dialog));
        assert_eq!(dialog.title, "Borders and Shading");
        assert_eq!(
            quill_base::commands::Cmd::BorderDialog
                .name()
                .trim_end_matches('…'),
            dialog.title
        );
    }

    #[test]
    fn stylesheets_is_native_with_a_segmented_kind_selector() {
        let view = quill_view::docview::DocView::new(quill_core::Document::new(), "t".into());
        let (dialog, _) = crate::style_dialog::list(&view);
        assert!(supported(&dialog));
        assert_eq!(dialog.title, "Stylesheet");
        assert!(dialog.items.iter().any(|i| i.id == "kinds" && i.segmented));
    }

    #[test]
    fn the_paragraph_style_editor_is_native_with_a_character_menu_and_sample() {
        let view = quill_view::docview::DocView::new(quill_core::Document::new(), "t".into());
        let (dialog, _) = crate::style_dialog::editor(&view, &[], Some(0));
        assert!(supported(&dialog));
        assert!(dialog.title.starts_with("Paragraph Style"));
        for id in ["charmode", "character_style", "sample", "font", "size"] {
            assert!(dialog.items.iter().any(|i| i.id == id), "{id}");
        }
        let sample = dialog.items.iter().find(|i| i.id == "sample").unwrap();
        assert!(sample.sample.is_some());
    }
}
