#[path = "support/editing.rs"]
mod editing;
use editing::round_trip;
#[path = "support/table_spacing.rs"]
mod table_spacing;

#[test]
fn generated_editing_programs_preserve_documents_and_history() {
    for seed in 0..128u64 {
        let mut state = seed + 1;
        let program: Vec<u8> = (0..6 * 64)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state as u8
            })
            .collect();
        let result = std::panic::catch_unwind(|| editing::exercise(&program));
        assert!(result.is_ok(), "editing seed {seed}, program {program:?}");
    }
}

#[test]
fn generated_section_and_contents_programs_keep_text_and_save_in_every_format() {
    for seed in 0..128u64 {
        let mut state = seed + 1;
        let program: Vec<u8> = (0..6 * 64)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state as u8
            })
            .collect();
        let result = std::panic::catch_unwind(|| editing::sections::exercise(&program));
        assert!(result.is_ok(), "sections seed {seed}, program {program:?}");
    }
}

#[test]
fn generated_character_style_programs_preserve_documents_and_history() {
    for seed in 0..128u64 {
        let mut state = seed + 1;
        let program: Vec<u8> = (0..6 * 64)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state as u8
            })
            .collect();
        let result = std::panic::catch_unwind(|| editing::character_styles::exercise(&program));
        assert!(result.is_ok(), "style seed {seed}, program {program:?}");
    }
}

#[test]
fn generated_list_editing_programs_keep_labels_styles_and_history() {
    for seed in 1..=128u64 {
        let mut state = seed;
        let program: Vec<u8> = (0..3 * 48)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state as u8
            })
            .collect();
        let result = std::panic::catch_unwind(|| editing::list_editing::exercise(&program));
        assert!(
            result.is_ok(),
            "list editing seed {seed}, program {program:?}"
        );
    }
}

#[test]
fn generated_tables_keep_their_spacing_and_padding_in_every_format() {
    for seed in 1..=256u64 {
        let mut state = seed;
        let program: Vec<u8> = (0..256)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state as u8
            })
            .collect();
        let result = std::panic::catch_unwind(|| table_spacing::exercise(&program));
        assert!(
            result.is_ok(),
            "table spacing seed {seed}, program {program:?}"
        );
    }
}

#[test]
#[should_panic(expected = "changed")]
fn semantic_oracle_detects_silent_text_loss() {
    let doc = quill_core::text::from_plain_text("Keep this text");
    let back = quill_core::text::from_plain_text("Keep text");
    round_trip::assert_same(&doc, &back);
}

#[test]
fn restoring_original_format_keeps_the_tracked_editor_through_saves() {
    use quill_core::{CharProps, Position, StoryId};
    let mut doc = quill_core::text::from_plain_text("Edit me");
    doc.props.track_changes = true;
    doc.author = "Ada".into();
    let start = Position::new(0, 0);
    let end = Position::new(0, 4);
    doc.format_chars(StoryId::Main, start, end, |c| c.bold = true);
    // Tracking can be switched off before the appearance is restored.
    doc.props.track_changes = false;
    doc.format_chars(StoryId::Main, start, end, |c| c.bold = false);
    let c = doc.main.paras[0].chp_at(0);
    let revision = quill_core::revision::get(c.rev).unwrap();
    let (by, old) = revision.formatted.as_ref().unwrap();
    assert_eq!(by.author, "Ada");
    assert_eq!(*old, CharProps { rev: 0, ..c });
    round_trip::check_supported(&doc);
}

#[test]
#[should_panic(expected = "changed")]
fn semantic_oracle_detects_lost_revision_authorship() {
    use quill_core::{Position, StoryId};
    let mut doc = quill_core::text::from_plain_text("Original");
    doc.props.track_changes = true;
    doc.author = "Ada".into();
    doc.insert_text(
        StoryId::Main,
        Position::new(0, 0),
        "New",
        Default::default(),
    );
    let mut back = doc.clone();
    back.resolve_all_changes(true);
    round_trip::assert_same(&doc, &back);
}

#[test]
#[should_panic(expected = "lost")]
fn semantic_oracle_detects_lost_comment_text_and_author() {
    use quill_core::{Position, StoryId};
    let mut doc = quill_core::text::from_plain_text("About this");
    let id = doc.insert_annotation_on(
        Position::new(0, 0),
        Position::new(0, 5),
        Default::default(),
        quill_core::notes::AnnotationInfo {
            author: "Ada".into(),
            ..Default::default()
        },
    );
    let at = doc.annotation_text_start(id).unwrap();
    doc.insert_text(
        StoryId::Annotations,
        at,
        "Keep this comment",
        Default::default(),
    );
    let mut back = doc.clone();
    let mark = back.annotation_mark(id).unwrap();
    back.delete(
        StoryId::Main,
        mark,
        Position::new(mark.para, mark.offset + '\u{e004}'.len_utf8()),
    );
    round_trip::assert_same(&doc, &back);
}

/// Inputs the rtf target found, shrunk: hand overrides with no character
/// style in a format change's earlier format, and in the last section's own
/// header. Opening must leave nothing that a .qwp save would change.
#[test]
fn rtf_found_by_fuzzing_saves_as_qwp_unchanged() {
    for input in [
        &br"{\rtf\quillchardirect4\oldcprops"[..],
        br"{\rtf\sect
e\header\quillchardirect2a",
    ] {
        let mut doc = quill_formats::rtf::read(input).unwrap();
        doc.keep_in_bounds();
        round_trip::check_imported(&doc);
    }
}

/// An input the rtf target found, shrunk: a font named "\0" over a style
/// set in Symbol. XML cannot carry the name, and an empty one read back as
/// no font, so the text came back from .docx in Symbol, and the font
/// table listed a font with no name, which Word cannot open.
#[test]
fn a_font_named_with_control_characters_saves_to_docx_in_the_normal_font() {
    let input = br"{\rtf\deff3a{\fonttbl{\f1Symbol;s\f3}{\stylesheet{\f1f}}{ \'00}}{\pard\plain ad";
    let mut doc = quill_formats::rtf::read(input).unwrap();
    doc.keep_in_bounds();
    let bytes = quill_formats::docx::write(&doc, 0);
    let docx = quill_formats::docx::read(&bytes).unwrap();
    let normal = docx.font_name(docx.styles.get(0).chp.font).to_string();
    for para in &docx.main.paras {
        for (a, b, c) in para.run_bounds() {
            assert_eq!(docx.font_name(c.font), normal, "{:?}", &para.text[a..b]);
        }
    }
    let zip = quill_formats::zip::Archive::open(&bytes).unwrap();
    let table = zip.read("word/fontTable.xml").unwrap().unwrap();
    assert!(!String::from_utf8_lossy(&table).contains(r#"w:name="""#));
}

/// The rtf target found the same font over a Normal style set in Symbol: the
/// Normal font was named in its place, and letters became symbols.
#[test]
fn a_font_named_with_control_characters_never_becomes_a_symbol_font() {
    let mut doc = quill_core::Document::new();
    let symbol = doc.font_id("Symbol");
    let unnamed = doc.font_id("\0");
    doc.styles.styles[0].chp.font = symbol;
    let mut para = quill_core::Paragraph::default();
    let chp = quill_core::props::CharProps {
        font: unnamed,
        ..doc.styles.get(0).chp
    };
    para.insert(0, "letters", chp);
    doc.main.paras = vec![para];
    round_trip::check_imported(&doc);
    let back = quill_formats::docx::read(&quill_formats::docx::write(&doc, 0)).unwrap();
    let (_, _, c) = back.main.paras[0].run_bounds().next().unwrap();
    assert_eq!(back.font_name(c.font), "Times New Roman");
}

/// The rtf target found a style named "\u{1}\0Normal". XML cannot carry the
/// control characters, so .docx held two styles called Normal, and the
/// second one's font and color took the place of the real one's.
#[test]
fn a_second_style_called_normal_does_not_replace_normal_in_docx() {
    let mut doc = quill_core::Document::new();
    let plain = doc.styles.get(0).clone();
    let red = quill_core::props::Rgb(0xFF0000);
    let symbol = doc.font_id("Symbol");
    doc.styles.styles[0].chp.color = red;
    doc.styles.styles[0].chp.font = symbol;
    doc.styles
        .add("\u{1}\0Normal", 0, plain.pap.clone(), plain.chp);
    let back = quill_formats::docx::read(&quill_formats::docx::write(&doc, 0)).unwrap();
    let normal = back.styles.get(0);
    assert_eq!(normal.name, "Normal");
    assert_eq!(normal.chp.color, red);
    assert_eq!(back.font_name(normal.chp.font), "Symbol");
    let second = back.styles.get(back.styles.find("Normal 2").unwrap());
    assert_eq!(second.chp.color, plain.chp.color);
}
