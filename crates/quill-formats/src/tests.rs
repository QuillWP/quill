use super::*;
use crate::atomic::{retry_io, transient_windows_replace_error, write_atomic_with};

/// Each paragraph's list label as Quill draws it, followed by its text.
pub(crate) fn numbered_paragraphs(doc: &Document) -> Vec<String> {
    quill_core::numbering::labels(&doc.styles.numbering, &doc.main.paras)
        .into_iter()
        .zip(&doc.main.paras)
        .map(|(label, para)| match label {
            Some(label) => format!("{}|{}", label.text, para.text),
            None => para.text.clone(),
        })
        .collect()
}

#[test]
fn a_qwp_save_must_read_back_unchanged() {
    let doc = quill_core::text::from_plain_text("One\nTwo");
    let back = native::read(&native::write(&doc, 0)).unwrap();
    assert_eq!(native_loss(&doc, &back), None);
    assert!(native_check(&doc).is_none());
    // The message names the paragraph and what changed in it.
    let loss = |lost: &Document| native_loss(&doc, lost).unwrap();
    let mut lost = back.clone();
    lost.main.paras.pop();
    let l = loss(&lost);
    assert_eq!((l.part, l.para), ("text", Some(1)));
    assert_eq!(
        l.to_string(),
        "the text came back different at paragraph 2 (\u{201c}Two\u{201d}): it was missing"
    );
    let mut lost = back.clone();
    lost.main.paras[1].pap.left += 20;
    assert_eq!(
        loss(&lost).detail,
        "at paragraph 2 (\u{201c}Two\u{201d}): its paragraph formatting changed"
    );
    let mut lost = back.clone();
    lost.main.paras[0].text.push('!');
    assert_eq!(loss(&lost).para, Some(0));
    assert!(loss(&lost).detail.ends_with("its text changed"));
    let mut lost = back;
    lost.props.page_width += 20;
    assert_eq!(
        loss(&lost).to_string(),
        "the document settings came back different"
    );
    // A normal save still goes through.
    let dir = std::env::temp_dir().join(format!("quill-verify-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("saved.qwp");
    save(&doc, &path, Format::Quill).unwrap();
    assert_eq!(native_loss(&doc, &load(&path).unwrap()), None);
    // Save Anyway hands back what the file now holds.
    let back = save_anyway(&doc, &path).unwrap();
    assert_eq!(native_loss(&back, &load(&path).unwrap()), None);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_reader_that_panics_refuses_its_file_and_reading_goes_on() {
    let path = Path::new("/nowhere/Broken.rtf");
    let read = quill_core::revision::strict(|| {
        caught(path, || -> Result<(), LoadError> { panic!("a reader bug") })
    });
    let Ok(Err(LoadError::ReaderFault(message))) = read else {
        panic!("{read:?}");
    };
    assert!(message.contains("\u{201c}Broken.rtf\u{201d}"), "{message}");
    // The next file reads as usual.
    let dir = std::env::temp_dir().join(format!("quill-fault-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let good = dir.join("Good.rtf");
    std::fs::write(&good, br"{\rtf1 Fine\par}").unwrap();
    assert_eq!(load(&good).unwrap().main.paras[0].text, "Fine");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_small_text_file_with_a_line_break_or_a_stray_control_opens() {
    let dir = std::env::temp_dir().join(format!("quill-controls-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Word's Text Only writes a manual line break as a vertical tab.
    let path = dir.join("break.txt");
    std::fs::write(&path, "\n\nZufahrt f\u{fc}r \u{000B}Rollstuhlfahrer \n\n").unwrap();
    let doc = load(&path).unwrap();
    assert!(
        doc.main
            .paras
            .iter()
            .any(|p| p.text == "Zufahrt f\u{fc}r \u{000B}Rollstuhlfahrer ")
    );
    // A few stray control characters do not make a short file binary.
    let path = dir.join("stray.txt");
    std::fs::write(&path, "One\u{1}two\u{1b}three").unwrap();
    assert_eq!(
        load(&path).unwrap().main.paras[0].text,
        "One\u{1}two\u{1b}three"
    );
    // Many of them, with no zero byte, still do.
    let path = dir.join("noise.dat");
    std::fs::write(&path, [1u8, 2, 3, 4, 5, 6, 7, 8, 14, 15, b'a', b'b']).unwrap();
    assert!(load(&path).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_text_file_opens_as_its_own_characters_whatever_they_look_like() {
    let dir = std::env::temp_dir().join(format!("quill-literal-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, source) in [
        (
            "page.txt",
            "<html><body><p>Literal source</p></body></html>",
        ),
        ("codes.txt", "{\\rtf1\\ansi Hello}"),
        ("tag.text", "<!DOCTYPE html><p>One</p>"),
        (
            "flat.txt",
            "<?xml version=\"1.0\"?><office:document xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\"/>",
        ),
    ] {
        let path = dir.join(name);
        std::fs::write(&path, source).unwrap();
        let doc = load(&path).unwrap();
        assert_eq!(doc.main.paras[0].text, source, "{name}");
        // What Text Only writes comes back the same.
        let saved = dir.join(format!("saved-{name}"));
        save(&doc, &saved, Format::Text).unwrap();
        assert_eq!(load(&saved).unwrap().main.paras[0].text, source, "{name}");
    }
    // The same markup in a file named for HTML is still HTML.
    let html = dir.join("page.html");
    std::fs::write(&html, "<html><body><p>Literal source</p></body></html>").unwrap();
    assert_eq!(load(&html).unwrap().main.paras[0].text, "Literal source");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn files_that_are_not_what_their_names_say_get_a_clear_answer() {
    let dir = std::env::temp_dir().join(format!("quill-names-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = |name: &str, bytes: &[u8]| {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    };
    let error = |path: &Path| load(path).unwrap_err().to_string();

    // Text with a Word document's name: refused, but it can open as text.
    let fake = file("notes.docx", b"Just some text\r\non two lines\r\n");
    assert!(error(&fake).contains("isn't a Word document: it holds plain text"));
    assert!(matches!(load(&fake), Err(LoadError::PlainTextInstead(_))));
    let doc = load_as_text(&fake).unwrap();
    assert_eq!(doc.main.paras[0].text, "Just some text");
    assert!(matches!(
        load(&file("empty.docx", b"")),
        Err(LoadError::InvalidDocument(_))
    ));

    // An old .doc, whatever its name.
    let mut old = OLD_OFFICE.to_vec();
    old.extend([0; 600]);
    assert!(error(&file("report.docx", &old)).contains("Word 97-2003"));
    assert!(error(&file("report.txt", &old)).contains("Word 97-2003"));

    // A .docx with a password uses the same container.
    old.extend("EncryptedPackage".encode_utf16().flat_map(u16::to_le_bytes));
    let locked = error(&file("locked.docx", &old));
    assert!(locked.contains("protected by a password"), "{locked}");

    // A zip that isn't a document, and a file that isn't text.
    let mut zip = crate::zip::Writer::new(0);
    zip.add("readme.txt", b"hello");
    let archive = file("bundle.zip", &zip.finish());
    let failure = load(&archive).unwrap_err();
    assert!(matches!(failure, LoadError::Unsupported(_)));
    assert!(failure.to_string().contains("zip archive"));
    assert!(
        error(&file("photo.txt", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")).contains("isn't a document")
    );

    // Windows Notepad's Unicode text.
    let mut utf16 = vec![0xFF, 0xFE];
    utf16.extend("Caf\u{e9}".encode_utf16().flat_map(u16::to_le_bytes));
    assert_eq!(
        load(&file("notepad.txt", &utf16)).unwrap().main.paras[0].text,
        "Caf\u{e9}"
    );

    // UTF-16 without its mark, and Windows-1252.
    let bare: Vec<u8> = "Price \u{20ac}5"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    assert_eq!(
        load(&file("bare.txt", &bare)).unwrap().main.paras[0].text,
        "Price \u{20ac}5"
    );
    let bare: Vec<u8> = "Big end"
        .encode_utf16()
        .flat_map(u16::to_be_bytes)
        .collect();
    assert_eq!(
        load(&file("be.txt", &bare)).unwrap().main.paras[0].text,
        "Big end"
    );
    assert_eq!(
        load(&file("w1252.txt", b"\x93Caf\xe9\x94 \x80" as &[u8]))
            .unwrap()
            .main
            .paras[0]
            .text,
        "\u{201c}Caf\u{e9}\u{201d} \u{20ac}"
    );

    // Simplified Chinese with no byte-order mark (GBK, GB18030's two-byte
    // characters), which is not UTF-8.
    let gbk = b"\xb8\xc7\xce\xc5\xcc\xec\xb5\xd8\xd6\xae\xca\xfd\xa3\xac\xd3\xd0\xca\xae\xb6\xfe\n";
    assert_eq!(
        load(&file("gbk.txt", gbk as &[u8])).unwrap().main.paras[0].text,
        "盖闻天地之数，有十二"
    );

    // Text with more paragraphs than Quill holds is refused before it is
    // turned into paragraphs.
    let lines = "\n".repeat(quill_core::limits::MAX_PARAGRAPHS + 1);
    assert!(
        error(&file("lines.txt", lines.as_bytes()))
            .contains(&format!("too large for {}", quill_core::APP_NAME))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn documents_over_the_size_limit_are_not_saved() {
    let mut doc = quill_core::text::from_plain_text("x");
    let p = doc.main.paras[0].clone();
    doc.main.paras = vec![p; quill_core::limits::MAX_PARAGRAPHS + 1];
    let path = std::env::temp_dir().join(format!("quill-over-{}.qwp", std::process::id()));
    let e = save(&doc, &path, Format::Quill).unwrap_err();
    assert!(
        e.contains(&format!("{}'s limit is", quill_core::APP_NAME)),
        "{e}"
    );
    assert!(!path.exists());
}

/// Lists left over from editing are not exported: a .docx carrying all of
/// them would be too large for Quill to open again, so the save would fail.
#[test]
fn unused_lists_are_left_out_of_every_export() {
    let mut doc = quill_core::text::from_plain_text("Text");
    while doc.styles.numbering.add_standard(false).is_some() {}
    let dir = std::env::temp_dir().join(format!("quill-lists-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for format in [Format::Docx, Format::Rtf, Format::Odt] {
        let path = dir.join(format!("Lists.{}", format.extensions()[0]));
        save(&doc, &path, format).unwrap();
        let back = load(&path).unwrap();
        assert!(back.styles.numbering.lists.len() < 2, "{format:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Slow and needs over 2 GB of memory, so it runs only when asked:
/// cargo test --release -p quill-formats -- --ignored at_the_size_limit
#[test]
#[ignore]
fn documents_at_the_size_limit_save_and_open_again() {
    use quill_core::{CharProps, Paragraph, Rgb};
    let mut doc = Document::new();
    let font = doc.font_id("Helvetica Neue");
    let pap = doc.main.paras[0].pap.clone();
    let looks = [
        CharProps {
            bold: true,
            size: 28,
            ..Default::default()
        },
        CharProps {
            italic: true,
            color: Rgb(0xC00000),
            font,
            ..Default::default()
        },
        CharProps {
            underline: quill_core::Underline::Single,
            spacing: 20,
            position: 60,
            ..Default::default()
        },
        CharProps::default(),
    ];
    // Four runs of 32 characters a paragraph, many of them escapes.
    let piece: String = "A <tag> & \u{e9}\u{1F680} words.."
        .chars()
        .cycle()
        .take(32)
        .collect();
    let headers = doc.size().paragraphs - 1;
    doc.main.paras = (0..quill_core::limits::MAX_PARAGRAPHS - headers)
        .map(|_| {
            let mut p = Paragraph::new(pap.clone(), CharProps::default());
            for chp in looks {
                let at = p.len();
                p.insert(at, &piece, chp);
            }
            p
        })
        .collect();
    assert!(doc.size().too_large().is_none());
    for format in [Format::Quill, Format::Docx, Format::Rtf] {
        let path = std::env::temp_dir().join(format!(
            "quill-limit-{}.{}",
            std::process::id(),
            format.extensions()[0]
        ));
        save(&doc, &path, format).unwrap();
        let back = load(&path).unwrap();
        assert_eq!(back.size(), doc.size(), "{format:?}");
        let _ = std::fs::remove_file(&path);
    }
}
use quill_core::{Position, StoryId, text};

#[test]
fn the_saved_view_survives_every_format_that_has_one() {
    use quill_core::document::SavedView;
    let dir = std::env::temp_dir().join(format!("quill-view-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for view in [SavedView::Normal, SavedView::Outline, SavedView::PageLayout] {
        let mut doc = quill_core::Document::new();
        doc.props.view = Some(view);
        for format in [Format::Quill, Format::Docx, Format::Rtf] {
            let path = dir.join(format!("a.{}", format.extensions()[0]));
            save(&doc, &path, format).unwrap();
            assert_eq!(load(&path).unwrap().props.view, Some(view), "{format:?}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn only_formats_without_a_page_say_so() {
    let dir = std::env::temp_dir().join(format!("quill-paper-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut doc = quill_core::Document::new();
    doc.insert_text(StoryId::Main, Position::new(0, 0), "Hi", Default::default());
    for (format, no_page) in [
        (Format::Quill, false),
        (Format::Docx, false),
        (Format::Rtf, false),
        (Format::Odt, false),
        (Format::Html, true),
        (Format::Text, true),
    ] {
        let path = dir.join(format!("a.{}", format.extensions()[0]));
        save(&doc, &path, format).unwrap();
        let (_, report) = load_reported(&path, true).unwrap();
        assert_eq!(report.no_page, no_page, "{format:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn superscripts_and_shifts_by_hand_survive_every_format() {
    use quill_core::Script;
    let mut doc = quill_core::text::from_plain_text("E=mc2 and H2O and up");
    let at = |d: &Document, i: usize| d.main.paras[0].chp_of_char(i);
    let p = &mut doc.main.paras[0];
    p.format_range(4, 5, &mut |c| c.script = Script::Super);
    p.format_range(11, 12, &mut |c| c.script = Script::Sub);
    p.format_range(18, 20, &mut |c| c.position = 60);
    let dir = std::env::temp_dir().join(format!("quill-scripts-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for format in [
        Format::Quill,
        Format::Docx,
        Format::Rtf,
        Format::Odt,
        Format::Html,
        Format::Markdown,
    ] {
        let path = dir.join(format!("a.{}", format.extensions()[0]));
        save(&doc, &path, format).unwrap();
        let back = if format == Format::Markdown {
            let saved = std::fs::read_to_string(&path).unwrap();
            markdown::read(&saved, Some(&dir)).0
        } else {
            load(&path).unwrap()
        };
        assert_eq!(at(&back, 4).script, Script::Super, "{format:?}");
        assert_eq!(at(&back, 11).script, Script::Sub, "{format:?}");
        // The text keeps its own size; only drawing makes it smaller.
        assert_eq!(at(&back, 4).size, at(&back, 0).size, "{format:?}");
        assert_eq!(at(&back, 0).script, Script::None, "{format:?}");
        if format != Format::Markdown {
            assert_eq!(at(&back, 18).position, 60, "{format:?}");
            assert_eq!(at(&back, 18).script, Script::None, "{format:?}");
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn vertical_merges_survive_every_format() {
    use quill_core::VMerge;
    let mut doc = quill_core::text::from_plain_text("a\tb\n\tc\n\td\ne\tf");
    doc.convert_to_table(
        StoryId::Main,
        0,
        3,
        quill_core::table::Convert::Tabs,
        |_| 2000,
    );
    let rows = quill_core::table::table_rows(&doc.main.paras, 0);
    doc.merge_cells_down(StoryId::Main, &rows[..3], &[0, 0, 0], 8640);
    let tw = doc.props.text_width();
    let states = |d: &Document| -> Vec<Vec<VMerge>> {
        quill_core::table::table_rows(&d.main.paras, 0)
            .iter()
            .map(|r| {
                quill_core::table::row_props(&d.main.paras, r, tw)
                    .cells
                    .iter()
                    .map(|c| c.vmerge)
                    .collect()
            })
            .collect()
    };
    let want = states(&doc);
    assert_eq!(want[0][0], VMerge::Restart);
    assert_eq!(want[2][0], VMerge::Continue);
    let dir = std::env::temp_dir().join(format!("quill-vmerge-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for format in [
        Format::Quill,
        Format::Docx,
        Format::Rtf,
        Format::Odt,
        Format::Html,
    ] {
        let path = dir.join(format!("a.{}", format.extensions()[0]));
        save(&doc, &path, format).unwrap();
        let back = load(&path).unwrap();
        assert_eq!(states(&back), want, "{format:?}");
        let top = quill_core::table::row_at(&back.main.paras, 0).unwrap();
        assert!(
            back.main.paras[top.cells[0].1].text.is_empty()
                || back.main.paras[top.cells[0].0].text == "a",
            "{format:?}"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn border_colors_survive_every_format() {
    use quill_core::props::{BorderLine, BorderStyle, Rgb};
    let mut doc = quill_core::Document::new();
    doc.insert_table(StoryId::Main, Position::new(0, 0), 1, 2, 2000);
    let row = quill_core::table::row_at(&doc.main.paras, 0).unwrap();
    let mut props = quill_core::table::row_props(&doc.main.paras, &row, 4000);
    let line = BorderLine {
        style: BorderStyle::Single,
        color: Rgb(0x336699),
        ..Default::default()
    };
    props.cells[0].borders.top = line;
    props.cells[1].borders.left = line;
    doc.set_row(StoryId::Main, row.end, props);
    doc.main.paras.last_mut().unwrap().pap.borders.bottom = line;
    let dir = std::env::temp_dir().join(format!("quill-line-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for format in [Format::Quill, Format::Docx, Format::Rtf, Format::Odt] {
        let path = dir.join(format!("a.{}", format.extensions()[0]));
        save(&doc, &path, format).unwrap();
        let back = load(&path).unwrap();
        let row = quill_core::table::row_at(&back.main.paras, 0).unwrap();
        let props = quill_core::table::row_props(&back.main.paras, &row, 4000);
        assert_eq!(props.cells[0].borders.top.color, line.color, "{format:?}");
        assert_eq!(props.cells[1].borders.left.color, line.color, "{format:?}");
        assert_eq!(
            props.cells[0].borders.bottom.color,
            Rgb::BLACK,
            "{format:?}"
        );
        // ODT export leaves paragraph borders out altogether.
        if format != Format::Odt {
            let last = back.main.paras.last().unwrap();
            assert_eq!(last.pap.borders.bottom.color, line.color, "{format:?}");
        }
    }
    // Another program's RTF says it in the standard words.
    let rtf = br"{\rtf1{\colortbl;\red51\green102\blue153;}
\trowd\clbrdrt\brdrs\brdrw15\brdrcf1\cellx2000 A\cell\row}";
    let back = rtf::read(rtf).unwrap();
    let row = quill_core::table::row_at(&back.main.paras, 0).unwrap();
    let props = quill_core::table::row_props(&back.main.paras, &row, 4000);
    assert_eq!(props.cells[0].borders.top.color, line.color);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn cell_vertical_alignment_survives_every_format() {
    use quill_core::props::VAlign;
    let mut doc = quill_core::Document::new();
    doc.insert_table(StoryId::Main, Position::new(0, 0), 1, 3, 2000);
    let row = quill_core::table::row_at(&doc.main.paras, 0).unwrap();
    let mut props = quill_core::table::row_props(&doc.main.paras, &row, 6000);
    props.cells[1].valign = VAlign::Center;
    props.cells[2].valign = VAlign::Bottom;
    doc.set_row(StoryId::Main, row.end, props);
    let dir = std::env::temp_dir().join(format!("quill-valign-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for format in [Format::Quill, Format::Docx, Format::Rtf] {
        let path = dir.join(format!("a.{}", format.extensions()[0]));
        save(&doc, &path, format).unwrap();
        let back = load(&path).unwrap();
        let row = quill_core::table::row_at(&back.main.paras, 0).unwrap();
        let props = quill_core::table::row_props(&back.main.paras, &row, 6000);
        let got: Vec<VAlign> = props.cells.iter().map(|c| c.valign).collect();
        assert_eq!(
            got,
            [VAlign::Top, VAlign::Center, VAlign::Bottom],
            "{format:?}"
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn save_and_load_files() {
    let dir = std::env::temp_dir().join(format!("quill-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let doc = text::from_plain_text("One\nTwo");
    for (name, fmt) in [
        ("a.qwp", Format::Quill),
        ("a.rtf", Format::Rtf),
        ("a.txt", Format::Text),
    ] {
        let path = dir.join(name);
        assert_eq!(Format::from_path(&path), Some(fmt));
        save(&doc, &path, fmt).unwrap();
        let back = load(&path).unwrap();
        let texts: Vec<_> = back.main.paras.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["One", "Two"], "{name}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn docx_save_keeps_the_old_file_when_readback_would_collapse_cells() {
    use quill_core::{Position, StoryId};

    let dir = std::env::temp_dir().join(format!("quill-wide-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("wide.docx");
    let mut valid = Document::new();
    valid.insert_table(StoryId::Main, Position::new(0, 0), 1, 255, 144);
    save(&valid, &path, Format::Docx).unwrap();
    let before = std::fs::read(&path).unwrap();

    let mut wide = Document::new();
    wide.insert_table(StoryId::Main, Position::new(0, 0), 1, 256, 144);
    let error = save_checked(&wide, &path, Format::Docx).unwrap_err();
    assert!(matches!(error, SaveFailure::ReadBack(message) if message.contains("255 cells")));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    save(&wide, &dir.join("wide.qwp"), Format::Quill).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn text_save_refuses_a_result_open_would_refuse() {
    let dir = std::env::temp_dir().join(format!("quill-text-lines-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Lines.txt");
    std::fs::write(&path, "before").unwrap();
    // One paragraph of soft line breaks, which Text Only writes as lines.
    let mut doc = Document::new();
    doc.main.paras[0].text = "\u{000B}".repeat(quill_core::limits::MAX_PARAGRAPHS);
    assert!(
        doc.size().too_large().is_none(),
        "the document is within the limits"
    );
    let error = save_checked(&doc, &path, Format::Text).unwrap_err();
    assert!(matches!(error, SaveFailure::ReadBack(m) if m.contains("paragraphs")));
    assert_eq!(std::fs::read(&path).unwrap(), b"before");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn qwp_save_refuses_a_value_open_would_change() {
    let dir = std::env::temp_dir().join(format!("quill-qwp-bounds-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Columns.qwp");
    let mut doc = Document::new();
    doc.section.columns = 2;
    doc.section.column_spacing = 144_000;
    let error = save_checked(&doc, &path, Format::Quill).unwrap_err();
    assert!(matches!(error, SaveFailure::ReadBack(_)), "{error:?}");
    assert!(!path.exists());
    // Within the bounds it saves and opens as it was.
    doc.section.column_spacing = quill_core::limits::MAX_LENGTH;
    save_checked(&doc, &path, Format::Quill).unwrap();
    let (back, _) = load_reported(&path, false).unwrap();
    assert_eq!(back.section.column_spacing, quill_core::limits::MAX_LENGTH);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn bounded_file_read_refuses_oversized_input() {
    let dir = std::env::temp_dir().join(format!("quill-read-limit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("large.txt");
    std::fs::write(&path, b"12345").unwrap();

    let error = read_bounded(&path, 4).unwrap_err();
    assert!(matches!(error, LoadError::TooLarge(_)));
    let error = error.to_string();
    assert!(error.contains("too large"), "{error}");
    assert!(error.contains("large.txt"), "{error}");
    assert_eq!(read_file_with_limit(&path, 4).unwrap_err(), error);

    let missing = dir.join("missing.qwp");
    let error = load(&missing).unwrap_err();
    assert!(matches!(error, LoadError::Io { ref source, .. }
        if source.kind() == std::io::ErrorKind::NotFound));
    assert!(error.to_string().contains("missing.qwp"), "{error}");
    assert!(error.to_string().contains("could not be found"), "{error}");
    assert!(!error.to_string().contains("os error"), "{error}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn damaged_document_errors_name_the_file_and_format() {
    let dir = std::env::temp_dir().join(format!("quill-error-context-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("damaged.rtf");
    std::fs::write(&path, b"{\\rtf1 \\'zz}").unwrap();

    let error = load(&path).unwrap_err();
    assert!(matches!(error, LoadError::InvalidDocument(_)));
    let error = error.to_string();

    assert!(error.contains("damaged.rtf"), "{error}");
    assert!(error.contains("RTF"), "{error}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn document_reading_refuses_devices_before_reading() {
    let error = read_file_with_limit(Path::new("/dev/zero"), 8).unwrap_err();
    assert!(error.contains("Not a regular file"), "{error}");
}

#[test]
fn malformed_unicode_is_refused_in_text_and_markdown() {
    let dir = std::env::temp_dir().join(format!("quill-unicode-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["bad.txt", "bad.md"] {
        let path = dir.join(name);
        for bytes in [
            &b"\xff\xfeA\0B"[..],
            b"\xfe\xff\0AB",
            b"\xff\xfeA\0\0\xd8",
            b"\xfe\xff\xdc\0",
            b"\xef\xbb\xbfA\xc3",
        ] {
            std::fs::write(&path, bytes).unwrap();
            assert!(
                matches!(load(&path), Err(LoadError::InvalidDocument(_))),
                "{bytes:?}"
            );
            assert!(matches!(
                load_as_text(&path),
                Err(LoadError::InvalidDocument(_))
            ));
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }
        std::fs::write(&path, "\u{feff}Café").unwrap();
        assert_eq!(load(&path).unwrap().main.paras[0].text, "Café");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_valid_zip_with_invalid_utf8_in_a_native_paragraph_is_refused() {
    let doc = quill_core::text::from_plain_text("ABCDE");
    let bytes = native::write(&doc, 0);
    let original = zip::Archive::open(&bytes).unwrap();
    let mut changed = zip::Writer::new(0);
    for name in original.names() {
        let mut part = original.read(name).unwrap().unwrap();
        if name == "document.bin" {
            let i = part.windows(5).position(|w| w == b"ABCDE").unwrap();
            part[i + 4] = 0xff;
        }
        changed.add(name, &part);
    }
    let bytes = changed.finish();
    assert!(
        zip::Archive::open(&bytes)
            .unwrap()
            .read("document.bin")
            .unwrap()
            .is_some()
    );
    assert!(native::read(&bytes).is_err());
}

#[test]
fn text_and_markdown_export_field_results_without_the_private_markers() {
    let mut zip = zip::Writer::new(0);
    zip.add(
        "word/document.xml",
        r#"<w:document xmlns:w="w"><w:body><w:p>
        <w:r><w:t>Café </w:t></w:r>
        <w:fldSimple w:instr="SEQ Table"><w:r><w:t>1</w:t></w:r></w:fldSimple>
        <w:r><w:t> / </w:t></w:r>
        <w:fldSimple w:instr="SEQ Table" w:fldLock="1"><w:r><w:t>2</w:t></w:r></w:fldSimple>
        </w:p></w:body></w:document>"#
            .as_bytes(),
    );
    let doc = docx::read(&zip.finish()).unwrap();
    let dir = std::env::temp_dir().join(format!("quill-field-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, format) in [
        ("result.txt", Format::Text),
        ("result.md", Format::Markdown),
    ] {
        let path = dir.join(name);
        save(&doc, &path, format).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap().trim_end(),
            "Café 1 / 2"
        );
        assert_eq!(quill_core::contents::field_pairs(&doc.main.paras).len(), 2);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_interrupted_picture_write_never_occupies_the_final_name() {
    let dir = std::env::temp_dir().join(format!("quill-picture-stage-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("image1.png");
    let result = stage_picture(&path, |file| {
        file.write_all(b"part")?;
        assert!(!path.exists());
        Err(std::io::ErrorKind::StorageFull.into())
    });
    assert!(result.is_err());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    // A stopped process can leave the temporary file behind. Retry with it present.
    let leftover = stage_picture(&path, |file| file.write_all(b"part")).unwrap();
    assert!(!path.exists());
    write_picture_file(&path, b"complete").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"complete");
    drop(leftover);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn picture_files_are_created_once_and_never_overwritten() {
    let dir = std::env::temp_dir().join(format!("quill-immutable-pictures-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("image.png");
    write_picture_file(&path, b"first").unwrap();
    write_picture_file(&path, b"first").unwrap();
    // Same length deliberately exercises the content comparison.
    assert!(write_picture_file(&path, b"other").is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"first");
    #[cfg(unix)]
    {
        let link = dir.join("linked.png");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(write_picture_file(&link, b"first").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"first");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn atomic_write_replaces_an_existing_file() {
    let dir = std::env::temp_dir().join(format!("quill-atomic-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("document.qwp");
    std::fs::write(&path, b"old").unwrap();

    write_atomic(&path, b"new").unwrap();

    assert_eq!(std::fs::read(&path).unwrap(), b"new");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn failed_atomic_replace_keeps_the_old_file_and_removes_the_temporary_one() {
    let dir = std::env::temp_dir().join(format!("quill-atomic-fail-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("document.qwp");
    std::fs::write(&path, b"old").unwrap();

    let error = write_atomic_with(&path, b"new", |_, _| {
        Err(std::io::Error::other("pretend replacement failed"))
    })
    .unwrap_err();

    assert!(error.contains("pretend replacement failed"));
    assert_eq!(std::fs::read(&path).unwrap(), b"old");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn transient_windows_replacement_errors_are_retried_with_a_bound() {
    let mut calls = 0;
    let mut waits = Vec::new();
    retry_io(
        || {
            calls += 1;
            if calls < 3 {
                Err(std::io::Error::from_raw_os_error(32))
            } else {
                Ok(())
            }
        },
        transient_windows_replace_error,
        |delay| waits.push(delay),
    )
    .unwrap();
    assert_eq!(calls, 3);
    assert_eq!(
        waits,
        [
            std::time::Duration::from_millis(25),
            std::time::Duration::from_millis(50),
        ]
    );
}

#[test]
fn permanent_replacement_errors_are_not_retried() {
    let mut calls = 0;
    let error = retry_io(
        || {
            calls += 1;
            Err(std::io::Error::from_raw_os_error(3))
        },
        transient_windows_replace_error,
        |_| panic!("a permanent error must not sleep"),
    )
    .unwrap_err();
    assert_eq!(calls, 1);
    assert_eq!(error.raw_os_error(), Some(3));
}

#[test]
fn transient_replacement_retries_stop_after_six_attempts() {
    let mut calls = 0;
    let mut waits = 0;
    let error = retry_io(
        || {
            calls += 1;
            Err(std::io::Error::from_raw_os_error(33))
        },
        transient_windows_replace_error,
        |_| waits += 1,
    )
    .unwrap_err();
    assert_eq!((calls, waits), (6, 5));
    assert_eq!(error.raw_os_error(), Some(33));
}

#[test]
fn a_backup_is_named_after_its_document_and_opens_as_its_format() {
    let at = |name: &str| backup_path(Path::new(name)).map(|p| p.display().to_string());
    assert_eq!(at("/d/Report.qwp").as_deref(), Some("/d/Report.qwp-backup"));
    assert_eq!(
        at("/d/My.Report.DOCX").as_deref(),
        Some("/d/My.Report.DOCX-backup")
    );
    assert_eq!(at("/d/notes.md").as_deref(), Some("/d/notes.md-backup"));
    // No backup of a backup, or of a name Quill does not save.
    assert_eq!(at("/d/Report.qwp-backup"), None);
    assert_eq!(at("/d/Report"), None);
    assert_eq!(at("/d/Report.pages"), None);
    for format in Format::ALL {
        for ext in format.extensions() {
            let backup = backup_path(&Path::new("x").with_extension(ext)).unwrap();
            assert_eq!(
                Format::from_path(&backup),
                Some(format),
                "{}",
                backup.display()
            );
            let ext = backup.extension().unwrap().to_str().unwrap();
            assert!(READABLE.contains(&ext), "{ext} is not readable");
            // The Mac only lets a sandboxed Quill write a backup whose
            // extension its Info.plist declares.
            let plist = include_str!("../../../tools/Info.plist");
            assert!(
                plist.contains(&format!("<string>{ext}</string>")),
                "{ext} is not in Info.plist"
            );
        }
    }
}

#[test]
fn atomic_copy_replaces_an_existing_backup() {
    let dir = std::env::temp_dir().join(format!("quill-backup-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("document.qwp");
    let backup = dir.join("document.qwp-backup");
    std::fs::write(&source, b"current document").unwrap();
    std::fs::write(&backup, b"older backup").unwrap();

    copy_atomic(&source, &backup).unwrap();

    assert_eq!(std::fs::read(&backup).unwrap(), b"current document");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn saving_keeps_a_private_file_private() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;

    let dir = std::env::temp_dir().join(format!("quill-private-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("secret.qwp");
    std::fs::write(&path, b"old").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();

    write_atomic(&path, b"new").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"new");
    assert_eq!(mode(&path), 0o600);

    // A backup of a private document is private too, new or replaced.
    let backup = dir.join("secret.qwp-backup");
    copy_atomic(&path, &backup).unwrap();
    assert_eq!(mode(&backup), 0o600);
    std::fs::set_permissions(&backup, std::fs::Permissions::from_mode(0o640)).unwrap();
    copy_atomic(&path, &backup).unwrap();
    assert_eq!(mode(&backup), 0o640);

    // A file that did not exist gets the usual permissions, those any
    // new file gets under the umask, and not the temporary file's 0600.
    let fresh = dir.join("fresh.qwp");
    write_atomic(&fresh, b"x").unwrap();
    let usual = dir.join("usual");
    std::fs::write(&usual, b"x").unwrap();
    assert_eq!(mode(&fresh), mode(&usual));
    std::fs::remove_file(&usual).unwrap();
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn atomic_copy_replaces_a_read_only_backup_when_the_folder_allows_it() {
    use std::os::unix::fs::PermissionsExt;

    let dir = std::env::temp_dir().join(format!("quill-backup-read-only-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("document.qwp");
    let backup = dir.join("document.qwp-backup");
    std::fs::write(&source, b"current document").unwrap();
    std::fs::write(&backup, b"older backup").unwrap();
    std::fs::set_permissions(&backup, std::fs::Permissions::from_mode(0o444)).unwrap();

    copy_atomic(&source, &backup).unwrap();

    assert_eq!(std::fs::read(&backup).unwrap(), b"current document");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn failed_save_after_backup_preserves_both_saved_versions() {
    let dir = std::env::temp_dir().join(format!("quill-backup-save-fail-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("document.qwp");
    let backup = dir.join("document.qwp-backup");
    std::fs::write(&path, b"last saved version").unwrap();
    copy_atomic(&path, &backup).unwrap();

    write_atomic_with(&path, b"new version", |_, _| {
        Err(std::io::Error::other("pretend save failed"))
    })
    .unwrap_err();

    assert_eq!(std::fs::read(&path).unwrap(), b"last saved version");
    assert_eq!(std::fs::read(&backup).unwrap(), b"last saved version");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rtf_round_trip() {
    let mut doc = text::from_plain_text("Title\nCafé {braces} \\ back\tslash\nThird");
    let h1 = doc.styles.find("heading 1").unwrap();
    doc.apply_style(StoryId::Main, 0, 0, h1);
    doc.format_chars(
        StoryId::Main,
        Position::new(1, 0),
        Position::new(1, 5),
        |c| {
            c.bold = true;
            c.color = quill_core::Rgb(0xFF0000);
        },
    );
    doc.format_paras(StoryId::Main, 2, 2, |p| {
        p.align = quill_core::Align::Right;
        p.set_tab(quill_core::TabStop {
            pos: 2880,
            align: quill_core::TabAlign::Decimal,
            ..Default::default()
        });
    });
    doc.summary.author = "Lucas".into();
    let back = super::rtf::read(&super::rtf::write(&doc)).unwrap();
    let texts: Vec<_> = back.main.paras.iter().map(|p| p.text.as_str()).collect();
    assert_eq!(texts, ["Title", "Café {braces} \\ back\tslash", "Third"]);
    assert_eq!(
        back.styles.get(back.main.paras[0].pap.style).name,
        "heading 1"
    );
    let c = back.main.paras[1].chp_of_char(0);
    assert!(c.bold);
    assert_eq!(c.color, quill_core::Rgb(0xFF0000));
    assert!(!back.main.paras[1].chp_of_char(6).bold);
    assert_eq!(back.main.paras[2].pap.align, quill_core::Align::Right);
    assert_eq!(back.main.paras[2].pap.tabs.len(), 1);
    assert_eq!(back.summary.author, "Lucas");
    assert_eq!(
        back.font_name(back.main.paras[0].chp_of_char(0).font),
        quill_core::default_font()
    );
}

#[test]
fn reads_original_style_mac_rtf() {
    // The shape of RTF the original wrote: \mac character set,
    // fonts listed in one group, Mac Roman bytes.
    let rtf = br"{\rtf1\mac\deff2 {\fonttbl{\f0\fswiss Chicago;}{\f2\froman New York;}{\f22\fmodern Courier;}}
{\stylesheet{\f2 \sbasedon222\snext0 Normal;}}\margl1800\margr1800
\pard\plain \f2 Caf\'8e and \'d2quotes\'d3\par
\pard\plain \qc \f22\b Bold Courier\par }";
    let doc = super::rtf::read(rtf).unwrap();
    let texts: Vec<_> = doc.main.paras.iter().map(|p| p.text.as_str()).collect();
    assert_eq!(texts, ["Café and “quotes”", "Bold Courier"]);
    assert_eq!(
        doc.font_name(doc.main.paras[1].chp_of_char(0).font),
        "Courier"
    );
    assert!(doc.main.paras[1].chp_of_char(0).bold);
    assert_eq!(doc.main.paras[1].pap.align, quill_core::Align::Center);
}

#[test]
fn docx_round_trip() {
    let mut doc = text::from_plain_text("Title\nHello world\nThird");
    let h1 = doc.styles.find("heading 1").unwrap();
    doc.apply_style(StoryId::Main, 0, 0, h1);
    doc.format_chars(
        StoryId::Main,
        Position::new(1, 6),
        Position::new(1, 11),
        |c| c.italic = true,
    );
    doc.format_paras(StoryId::Main, 2, 2, |p| p.align = quill_core::Align::Center);
    doc.summary.title = "Test & check".into();
    let bytes = super::docx::write(&doc, 1_760_000_000);
    let back: Document = super::docx::read(&bytes).unwrap();
    let texts: Vec<_> = back.main.paras.iter().map(|p| p.text.as_str()).collect();
    assert_eq!(texts, ["Title", "Hello world", "Third"]);
    assert_eq!(
        back.styles.get(back.main.paras[0].pap.style).name,
        "heading 1"
    );
    assert!(back.main.paras[1].chp_of_char(7).italic);
    assert!(!back.main.paras[1].chp_of_char(0).italic);
    assert_eq!(back.main.paras[2].pap.align, quill_core::Align::Center);
    assert_eq!(back.summary.title, "Test & check");
    assert_eq!(
        back.font_name(back.main.paras[1].chp_of_char(0).font),
        quill_core::default_font()
    );
}

#[test]
fn docx_keeps_section_and_document_settings() {
    use quill_core::document::FootnotePosition;
    use quill_core::{PageNumberFormat, SectionStart};
    let mut doc = text::from_plain_text("One");
    doc.section.start = SectionStart::OddPage;
    doc.section.columns = 2;
    doc.section.column_spacing = 360;
    doc.section.header_from_top = 1080;
    doc.section.different_first_page = true;
    doc.section.page_number_format = PageNumberFormat::LowerRoman;
    doc.section.restart_page_numbers = true;
    doc.props.margin_left = 2160;
    doc.props.mirror_margins = true;
    doc.props.default_tab = 360;
    doc.props.footnote_position = FootnotePosition::BeneathText;
    doc.props.footnote_restart_each_page = true;
    doc.props.footnote_start = 3;
    doc.format_paras(StoryId::Main, 0, 0, |p| {
        p.borders.top.style = quill_core::props::BorderStyle::Double;
        p.borders.top.space = 80;
        p.shading_color = Some(quill_core::Rgb(0xCCCCCC));
    });
    let back = super::docx::read(&super::docx::write(&doc, 0)).unwrap();
    assert_eq!(back.section, doc.section);
    assert_eq!(back.props, doc.props);
    let p = &back.main.paras[0].pap;
    assert_eq!(p.borders.top.style, quill_core::props::BorderStyle::Double);
    assert_eq!(p.borders.top.space, 80);
    assert_eq!(p.shading_color, Some(quill_core::Rgb(0xCCCCCC)));
}

#[test]
fn docx_keeps_headers_footers_and_fields() {
    use quill_core::para::chars;
    let mut doc = text::from_plain_text("Body");
    let mut header = doc.story(StoryId::Header).clone();
    let chp = header.paras[0].mark_chp;
    header.paras[0].insert(0, &format!("Report\tPage {}", chars::FIELD_PAGE), chp);
    doc.set_story(StoryId::Header, header);
    let mut footer = doc.story(StoryId::FirstFooter).clone();
    let chp = footer.paras[0].mark_chp;
    footer.paras[0].insert(
        0,
        &format!("Printed {} at {}", chars::FIELD_DATE, chars::FIELD_TIME),
        chp,
    );
    doc.set_story(StoryId::FirstFooter, footer);
    doc.section.different_first_page = true;
    let bytes = super::docx::write(&doc, 0);
    let back = super::docx::read(&bytes).unwrap();
    assert_eq!(
        back.story(StoryId::Header).paras[0].text,
        format!("Report\tPage {}", chars::FIELD_PAGE)
    );
    assert_eq!(
        back.story(StoryId::FirstFooter).paras[0].text,
        format!("Printed {} at {}", chars::FIELD_DATE, chars::FIELD_TIME)
    );
    assert!(back.story_is_empty(StoryId::Footer));
    assert_eq!(
        back.styles
            .get(back.story(StoryId::Header).paras[0].pap.style)
            .name,
        "header"
    );
    assert_eq!(back.main.paras[0].text, "Body");
}

#[test]
fn docx_reads_other_fields_as_their_results() {
    // A complex field Quill does not know keeps its shown text.
    let xml = r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> AUTHOR </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>Ada</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:fldSimple w:instr=" PAGE "><w:r><w:t>7</w:t></w:r></w:fldSimple></w:p>"#;
    let doc = super::docx::tests_read_body(xml);
    assert_eq!(
        doc.main.paras[0].text,
        format!("Ada{}", quill_core::para::chars::FIELD_PAGE)
    );
}

#[test]
fn docx_keeps_table_layout() {
    use quill_core::props::BorderStyle;
    use quill_core::table::{row_at, row_props};
    use quill_core::{RowHeight, TABLE_GAP};
    let mut doc = text::from_plain_text("Intro\nEnd");
    doc.insert_table(StoryId::Main, Position::new(1, 0), 2, 3, 2000);
    // Row 1: widen the middle cell, border and shade the first, set a height.
    let r1 = row_at(&doc.main.paras, 1).unwrap();
    let mut p1 = row_props(&doc.main.paras, &r1, 8640);
    p1.cells[1].width = 3000;
    p1.cells[0].borders.top.style = BorderStyle::Single;
    p1.cells[0].shading_color = Some(quill_core::Rgb(0xCCCCCC));
    p1.height = RowHeight::AtLeast(400);
    p1.indent = 360;
    doc.set_row(StoryId::Main, r1.end, p1.clone());
    // Row 2: merge the first two cells.
    let r2 = row_at(&doc.main.paras, r1.end + 1).unwrap();
    let mut p2 = row_props(&doc.main.paras, &r2, 8640);
    p2.indent = 360;
    doc.set_row(StoryId::Main, r2.end, p2.clone());
    let r2 = row_at(&doc.main.paras, r1.end + 1).unwrap();
    doc.merge_cells(StoryId::Main, &r2, &p2, 0, 1);

    let back = super::docx::read(&super::docx::write(&doc, 0)).unwrap();
    let paras = &back.main.paras;
    let b1 = row_at(paras, 1).unwrap();
    let q1 = row_props(paras, &b1, 8640);
    assert_eq!(
        q1.cells.iter().map(|c| c.width).collect::<Vec<_>>(),
        [2000, 3000, 2000]
    );
    assert_eq!(q1.cells[0].borders.top.style, BorderStyle::Single);
    assert_eq!(q1.cells[0].shading_color, Some(quill_core::Rgb(0xCCCCCC)));
    assert_eq!(q1.height, RowHeight::AtLeast(400));
    assert_eq!(q1.indent, 360);
    assert_eq!(q1.gap, TABLE_GAP);
    let b2 = row_at(paras, b1.end + 1).unwrap();
    let q2 = row_props(paras, &b2, 8640);
    assert_eq!(
        q2.cells.iter().map(|c| c.width).collect::<Vec<_>>(),
        [4000, 2000]
    );
    assert_eq!(paras.last().unwrap().text, "End");
}

/// A small PNG (the header is all the size reading needs).
pub(crate) fn png() -> Vec<u8> {
    let mut d = b"\x89PNG\r\n\x1a\n".to_vec();
    d.extend_from_slice(&13u32.to_be_bytes());
    d.extend_from_slice(b"IHDR");
    d.extend_from_slice(&40u32.to_be_bytes());
    d.extend_from_slice(&20u32.to_be_bytes());
    d.extend_from_slice(&[8, 2, 0, 0, 0, 1, 2, 3, 4]);
    d.extend_from_slice(b"rest of the file");
    d
}

fn doc_with_picture() -> Document {
    let mut doc = text::from_plain_text("Before after");
    let chp = doc.main.paras[0].chp_of_char(0);
    let mut pic = quill_core::Picture::from_bytes(png()).unwrap();
    pic.size = (1200, 300);
    pic.crop.left = 10_000;
    pic.crop.right = 10_000;
    doc.insert_picture(
        quill_core::StoryId::Main,
        quill_core::Position::new(0, 7),
        pic,
        chp,
    );
    doc
}

#[test]
fn as_many_pictures_as_allowed_can_be_saved_and_opened_again() {
    use quill_core::limits::MAX_PICTURES;
    let mut doc = text::from_plain_text("Pictures");
    let chp = doc.main.paras[0].chp_of_char(0);
    let add = |doc: &mut Document, i: usize| {
        let mut data = png();
        data.extend_from_slice(format!(" picture {i}").as_bytes());
        let pic = quill_core::Picture::from_bytes(data).unwrap();
        doc.insert_picture(
            quill_core::StoryId::Main,
            quill_core::Position::new(0, 0),
            pic,
            chp,
        );
    };
    for i in 0..MAX_PICTURES {
        add(&mut doc, i);
    }
    assert_eq!(doc.size().pictures, MAX_PICTURES);
    assert!(doc.size().too_large().is_none());
    for format in [Format::Quill, Format::Docx] {
        let path = std::env::temp_dir().join(format!(
            "quill-pictures-{}.{}",
            std::process::id(),
            format.extensions()[0]
        ));
        save(&doc, &path, format).unwrap();
        let back = load(&path).unwrap();
        assert_eq!(back.size().pictures, MAX_PICTURES, "{format:?}");
        let _ = std::fs::remove_file(&path);
    }
    // One more is over the limit, and saving says so instead of
    // writing a file that cannot be opened.
    add(&mut doc, MAX_PICTURES);
    let why = doc.size().too_large().unwrap();
    assert!(why.contains("pictures"), "{why}");
    let path = std::env::temp_dir().join(format!("quill-pictures-over-{}.qwp", std::process::id()));
    assert!(save(&doc, &path, Format::Quill).is_err());
    assert!(!path.exists());
}

#[test]
fn many_sections_with_their_own_headers_save_and_open_again() {
    use quill_core::para::Mark;
    // 700 sections, each with headers of its own, and a picture: a
    // .docx writes each header and footer as a part with its own list
    // of pictures, more parts than the archive reader used to take.
    let mut doc = text::from_plain_text(&"Section\n".repeat(700));
    let chp = doc.main.paras[0].chp_of_char(0);
    let pic = quill_core::Picture::from_bytes(png()).unwrap();
    doc.insert_picture(
        quill_core::StoryId::Main,
        quill_core::Position::new(0, 0),
        pic,
        chp,
    );
    let header = text::from_plain_text("Own header").main;
    let n = doc.main.paras.len();
    for p in &mut doc.main.paras[..n - 1] {
        p.mark = Mark::SectionBreak;
        let mut section = doc.section.clone();
        section.headers = Some(std::sync::Arc::new(vec![header.clone(); 6]));
        p.section = Some(Box::new(section));
    }
    assert!(doc.size().headers > 4_000);
    assert!(doc.size().too_large().is_none());
    let path = std::env::temp_dir().join(format!("quill-sections-{}.docx", std::process::id()));
    save(&doc, &path, Format::Docx).unwrap();
    let back = load(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(back.sections().len(), doc.sections().len());
    assert_eq!(back.size().pictures, 1);
    // Past the limit, it is too large, by its headers.
    let mut more = doc.clone();
    let extra = quill_core::limits::MAX_HEADERS / 6;
    let mut section = doc.section.clone();
    section.headers = Some(std::sync::Arc::new(vec![header.clone(); 6]));
    for _ in 0..extra {
        let mut p = more.main.paras[0].clone();
        p.mark = Mark::SectionBreak;
        p.section = Some(Box::new(section.clone()));
        more.main.paras.insert(0, p);
    }
    let why = more.size().too_large().unwrap();
    assert!(why.contains("headers"), "{why}");
}

#[test]
fn pictures_survive_docx_and_rtf() {
    let doc = doc_with_picture();
    let want = doc.picture(1).unwrap().clone();
    let docx = super::docx::read(&super::docx::write(&doc, 0)).unwrap();
    let rtf = super::rtf::read(&super::rtf::write(&doc)).unwrap();
    for back in [docx, rtf] {
        let p = &back.main.paras[0];
        assert_eq!(p.text, "Before \u{FFFC}after");
        let pic = back.picture(p.chp_of_char(7).object).unwrap();
        assert_eq!(pic.data, want.data);
        // RTF keeps the scale in whole percents.
        assert!((pic.size.0 - want.size.0).abs() <= want.size.0 / 100);
        assert!((pic.size.1 - want.size.1).abs() <= want.size.1 / 100);
        assert_eq!(pic.crop, want.crop);
        assert_eq!(p.chp_of_char(10).object, 0);
    }
}

#[test]
fn docx_reuses_one_image_part_for_repeated_placements() {
    let mut doc = doc_with_picture();
    let chp = doc.main.paras[0].mark_chp;
    let second = doc.picture(1).unwrap().scaled_to(600, 150);
    doc.insert_picture(StoryId::Main, Position::new(0, 0), second, chp);
    let bytes = super::docx::write(&doc, 0);
    let archive = super::zip::Archive::open(&bytes).unwrap();
    assert_eq!(
        archive
            .names()
            .filter(|n| n.starts_with("word/media/"))
            .count(),
        1
    );
    let back = super::docx::read(&bytes).unwrap();
    let first = back
        .picture(back.main.paras[0].chp_of_char(0).object)
        .unwrap();
    let second = back
        .picture(back.main.paras[0].chp_of_char(10).object)
        .unwrap();
    assert!(std::sync::Arc::ptr_eq(&first.data, &second.data));
}

#[test]
fn contextual_spacing_survives_docx_rtf_and_qwp() {
    let doc = super::docx::tests_read_body(
        r#"<w:p><w:pPr><w:spacing w:after="200"/><w:contextualSpacing/></w:pPr><w:r><w:t>One</w:t></w:r></w:p><w:p><w:r><w:t>Two</w:t></w:r></w:p>"#,
    );
    let qwp = super::native::read(&super::native::write(&doc, 0)).unwrap();
    let docx = super::docx::read(&super::docx::write(&doc, 0)).unwrap();
    let rtf = super::rtf::write(&doc);
    assert!(String::from_utf8_lossy(&rtf).contains("\\contextualspace"));
    let rtf = super::rtf::read(&rtf).unwrap();
    for back in [doc, qwp, docx, rtf] {
        assert!(back.main.paras[0].pap.contextual_spacing);
        assert_eq!(back.main.paras[0].pap.after, 200);
        assert!(!back.main.paras[1].pap.contextual_spacing);
    }
}

#[test]
fn section_margins_survive_qwp_and_docx() {
    use quill_core::{SectionMargins, SectionProps, para::Mark};
    let mut doc = text::from_plain_text("First\nSecond");
    let margins = SectionMargins {
        left: 1000,
        right: 1800,
        top: -1300,
        bottom: 1800,
        gutter: 120,
    };
    doc.main.paras[0].mark = Mark::SectionBreak;
    doc.main.paras[0].section = Some(Box::new(SectionProps {
        margins: Some(margins),
        restart_page_numbers: true,
        page_number_start: 3,
        ..SectionProps::default()
    }));
    let qwp = super::native::read(&super::native::write(&doc, 0)).unwrap();
    let (docx, report) = super::docx::read::read_reported(&super::docx::write(&doc, 0)).unwrap();
    assert!(!report.notes().contains(&super::report::PAGE_SIZES));
    for back in [qwp, docx] {
        assert_eq!(back.nth_section(0).margins, Some(margins));
        assert!(back.nth_section(0).restart_page_numbers);
        assert_eq!(back.nth_section(0).page_number_start, 3);
        assert_eq!(back.nth_section(1).margins, None);
        assert_eq!(back.props.margins(), doc.props.margins());
    }
}

#[test]
fn frames_survive_docx_and_rtf() {
    use quill_core::{Frame, FrameH, FrameRel, FrameV};
    let mut doc = text::from_plain_text("O\nnce upon\nPlaced\nEnd");
    let drop = Frame {
        drop_lines: 3,
        from_text: 40,
        ..Default::default()
    };
    let placed = Frame {
        h: FrameH::Right,
        h_rel: FrameRel::Margin,
        v: FrameV::At(1440),
        v_rel: FrameRel::Page,
        width: Some(2880),
        from_text: 180,
        drop_lines: 0,
        in_margin: false,
        overlay: false,
        avoid_body: false,
    };
    doc.main.paras[0].pap.frame = Some(drop);
    doc.main.paras[2].pap.frame = Some(placed);
    let docx = super::docx::read(&super::docx::write(&doc, 0)).unwrap();
    let rtf = super::rtf::read(&super::rtf::write(&doc)).unwrap();
    for back in [docx, rtf] {
        assert_eq!(back.main.paras[0].pap.frame, Some(drop));
        assert_eq!(back.main.paras[1].pap.frame, None);
        assert_eq!(back.main.paras[2].pap.frame, Some(placed));
    }
}

#[test]
fn imported_drop_caps_ignore_horizontal_frame_position_only() {
    use quill_core::{FrameH, FrameRel, FrameV};
    // The cap's frame controls come from the same producer as ordinary
    // frames, but its horizontal position belongs to the following text.
    for (kind, rtf_kind, is_drop) in [("drop", 1, true), ("margin", 2, true), ("none", 0, false)] {
        let body = format!(
            r#"<w:p><w:pPr><w:framePr w:dropCap="{kind}" w:lines="3" w:hAnchor="page" w:xAlign="center" w:vAnchor="text" w:hSpace="40"/></w:pPr><w:r><w:rPr><w:b/><w:sz w:val="96"/></w:rPr><w:t>W</w:t></w:r></w:p><w:p><w:r><w:t>rapped text</w:t></w:r></w:p>"#
        );
        let docx = super::docx::tests_read_body(&body);
        // Check both control orders: normalization must wait until all
        // paragraph properties have been read.
        for drop_first in [false, true] {
            let drop = if is_drop {
                format!(r"\dropcapli3\dropcapt{rtf_kind}")
            } else {
                String::new()
            };
            let position = r"\phpg\posxc\pvpara\dxfrtext40";
            let controls = if drop_first {
                format!("{drop}{position}")
            } else {
                format!("{position}{drop}")
            };
            let rtf = format!(r"{{\rtf1\pard{controls}{{\b\fs96 W}}\par\pard rapped text\par}}");
            let rtf = super::rtf::read(rtf.as_bytes()).unwrap();
            for doc in [&docx, &rtf] {
                let cap = &doc.main.paras[0];
                assert_eq!(cap.text, "W");
                assert!(cap.chp_of_char(0).bold);
                assert_eq!(cap.chp_of_char(0).size, 96);
                let f = cap.pap.frame.unwrap();
                assert_eq!(
                    f.h,
                    if is_drop {
                        FrameH::Left
                    } else {
                        FrameH::Center
                    }
                );
                assert_eq!(
                    f.h_rel,
                    if is_drop {
                        FrameRel::Column
                    } else {
                        FrameRel::Page
                    }
                );
                assert_eq!(f.v, FrameV::InLine);
                assert_eq!(f.width, None);
                assert_eq!(f.from_text, 40);
                assert_eq!(f.drop_lines, if is_drop { 3 } else { 0 });
                assert_eq!(f.in_margin, kind == "margin");
                assert_eq!(doc.main.paras[1].text, "rapped text");
                assert_eq!(doc.main.paras[1].pap.frame, None);
                let native = super::native::read(&super::native::write(doc, 0)).unwrap();
                let saved_docx = super::docx::read(&super::docx::write(&native, 0)).unwrap();
                let saved_rtf = super::rtf::read(&super::rtf::write(&native)).unwrap();
                for back in [
                    super::rtf::read(&super::rtf::write(&saved_docx)).unwrap(),
                    super::docx::read(&super::docx::write(&saved_rtf, 0)).unwrap(),
                    native,
                    saved_docx,
                    saved_rtf,
                ] {
                    // An inline frame's vertical anchor is unused and
                    // DOCX canonicalizes it to Margin.
                    let back_frame = back.main.paras[0].pap.frame.unwrap();
                    assert_eq!(
                        back_frame,
                        quill_core::Frame {
                            v_rel: back_frame.v_rel,
                            ..f
                        }
                    );
                    // RTF has no place for Word's other settings.
                    let look = |doc: &quill_core::Document| quill_core::props::CharProps {
                        word: 0,
                        ..doc.main.paras[0].chp_of_char(0)
                    };
                    assert_eq!(look(&back), look(doc));
                }
            }
        }
    }
}

#[test]
fn sections_survive_docx_and_rtf() {
    use quill_core::{PageNumberFormat, SectionStart};
    // Title, a section break, then the body in two columns.
    let mut doc = text::from_plain_text("Title\nBody");
    doc.insert_section_break(Position::new(0, 5));
    doc.format_sections(0, 0, |s| {
        s.columns = 1;
        s.page_number_format = PageNumberFormat::LowerRoman;
    });
    doc.format_sections(2, 2, |s| {
        s.columns = 2;
        s.column_spacing = 360;
        s.start = SectionStart::NoBreak;
        s.restart_page_numbers = true;
        s.line_numbers = quill_core::LineNumbering::Continuous;
        s.line_count_by = 5;
        s.line_from_text = Some(360);
    });
    for back in [
        super::docx::read(&super::docx::write(&doc, 0)).unwrap(),
        super::rtf::read(&super::rtf::write(&doc)).unwrap(),
    ] {
        assert_eq!(back.sections(), doc.sections());
        for p in [0, 2] {
            assert_eq!(back.section_props_at(p), doc.section_props_at(p));
        }
    }
}

#[test]
fn footnotes_survive_docx_and_rtf() {
    use quill_core::document::FootnotePosition;
    use quill_core::notes::note_ids;
    let mut doc = text::from_plain_text("Text with notes\nMore");
    let a = doc.insert_note(Position::new(0, 4), Default::default(), None);
    let b = doc.insert_note(Position::new(1, 4), Default::default(), Some("*".into()));
    let at = doc.note_text_start(a).unwrap();
    doc.insert_text(StoryId::Notes, at, "First note.", Default::default());
    let at = doc.note_text_start(b).unwrap();
    doc.insert_text(StoryId::Notes, at, "Starred.", Default::default());
    let texts = |d: &Document| -> Vec<String> {
        let labels = d.note_labels(None);
        let ranges = d.note_ranges();
        note_ids(&d.main.paras)
            .into_iter()
            .map(|id| {
                let r = ranges[&id].clone();
                let body: String = d.notes.paras[r].iter().map(|p| p.text.clone()).collect();
                format!("{}|{}", labels[&id], body)
            })
            .collect()
    };
    let want = texts(&doc);
    assert_eq!(want.len(), 2);
    for pos in [
        FootnotePosition::BottomOfPage,
        FootnotePosition::EndOfDocument,
    ] {
        doc.props.footnote_position = pos;
        for back in [
            super::docx::read(&super::docx::write(&doc, 0)).unwrap(),
            super::rtf::read(&super::rtf::write(&doc)).unwrap(),
        ] {
            assert_eq!(texts(&back), want);
            assert_eq!(back.props.footnote_position, pos);
            assert_eq!(back.main.paras[0].text, doc.main.paras[0].text);
        }
    }
}

#[test]
fn a_deleted_annotation_leaves_no_author_in_the_file() {
    use quill_core::notes::AnnotationInfo;
    let mut doc = text::from_plain_text("Some text to annotate");
    let info = AnnotationInfo {
        initials: "LK".into(),
        author: "Lucas K".into(),
        date: "2026-10-14".into(),
        ..Default::default()
    };
    let sel = quill_core::Selection::default();
    doc.begin("Comment", sel);
    let id = doc.insert_annotation(Position::new(0, 4), Default::default(), info);
    doc.commit(sel);
    doc.begin("Delete Comment", sel);
    doc.delete_annotation(id);
    doc.commit(sel);
    // Still there for Undo, but not in what is saved.
    assert!(doc.annotation_info.contains_key(&id));
    let back = native::read(&native::write(&doc, 0)).unwrap();
    assert!(back.annotation_info.is_empty());
}

#[test]
fn annotations_survive_docx_and_rtf() {
    use quill_core::notes::{AnnotationInfo, annotation_ids};
    let mut doc = text::from_plain_text("Some text to annotate");
    let info = AnnotationInfo {
        initials: "LK".into(),
        author: "Lucas K".into(),
        date: "2026-10-14".into(),
        ..Default::default()
    };
    let id = doc.insert_annotation(Position::new(0, 4), Default::default(), info.clone());
    let at = doc.annotation_text_start(id).unwrap();
    doc.insert_text(StoryId::Annotations, at, "Check this.", Default::default());
    for (back, dated) in [
        (
            super::docx::read(&super::docx::write(&doc, 0)).unwrap(),
            true,
        ),
        (super::rtf::read(&super::rtf::write(&doc)).unwrap(), false),
    ] {
        let ids = annotation_ids(&back.main.paras);
        assert_eq!(ids.len(), 1);
        assert_eq!(back.annotation_text(ids[0]), "Check this.");
        let got = &back.annotation_info[&ids[0]];
        assert_eq!(
            (got.initials.as_str(), got.author.as_str()),
            ("LK", "Lucas K")
        );
        if dated {
            assert_eq!(got.date, "2026-10-14");
        }
        assert_eq!(
            back.main.paras[0]
                .text
                .replace(quill_core::para::chars::ANNOTATION, ""),
            "Some text to annotate"
        );
    }
}

#[test]
fn a_picture_nothing_uses_any_more_does_not_stop_a_save() {
    let mut doc = text::from_plain_text("Before after");
    let chp = doc.main.paras[0].chp_of_char(0);
    // The first picture is deleted but stays in the object list, as it does
    // after any delete that Undo could still bring back.
    let pic = quill_core::Picture::from_bytes(png()).unwrap();
    doc.insert_picture(
        quill_core::StoryId::Main,
        quill_core::Position::new(0, 3),
        pic,
        chp,
    );
    let o = quill_core::para::chars::OBJECT.len_utf8();
    doc.delete(
        quill_core::StoryId::Main,
        quill_core::Position::new(0, 3),
        quill_core::Position::new(0, 3 + o),
    );
    // A second picture and a footnote after it. Saving leaves the unused
    // picture out, so the second one is renumbered in the file.
    let mut data = png();
    data.extend_from_slice(b" second");
    let pic = quill_core::Picture::from_bytes(data).unwrap();
    doc.insert_picture(
        quill_core::StoryId::Main,
        quill_core::Position::new(0, 3),
        pic,
        chp,
    );
    let w = quill_core::para::chars::OBJECT.len_utf8();
    doc.insert_note(quill_core::Position::new(0, 3 + w), chp, None);
    assert_eq!(doc.objects.len(), 2);
    assert!(native_check(&doc).is_none());
    let path =
        std::env::temp_dir().join(format!("quill-unused-picture-{}.qwp", std::process::id()));
    save(&doc, &path, Format::Quill).unwrap();
    let back = load(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    assert_eq!(back.objects.len(), 1);
}

#[test]
fn index_entries_and_the_index_are_word_fields_in_docx() {
    let mut doc = quill_core::text::from_plain_text("Cats sleep\nDogs bark");
    let mut hidden = doc.main.paras[0].chp_at(0);
    hidden.hidden = true;
    // "Cats" is the entry; the marker and ';' around it are hidden.
    let after = doc.insert_text(
        quill_core::StoryId::Main,
        quill_core::story::Position::new(0, 4),
        ";",
        hidden,
    );
    assert_eq!(after, quill_core::story::Position::new(0, 5));
    doc.insert_text(
        quill_core::StoryId::Main,
        quill_core::story::Position::new(0, 0),
        ".ib.",
        hidden,
    );
    doc.insert_text(
        quill_core::StoryId::Main,
        quill_core::story::Position::new(1, 0),
        ".i.Dogs:Pugs;",
        hidden,
    );
    let entries = doc.index_entries();
    assert_eq!(entries.len(), 2);
    let numbered: Vec<_> = entries
        .into_iter()
        .enumerate()
        .map(|(k, e)| (e, k, "1".to_string()))
        .collect();
    let options = quill_core::contents::IndexOptions::default();
    let paras = doc.index_paragraphs(&numbered, &options);
    doc.place_index(paras);
    assert!(doc.existing_index().is_some());

    let (bytes, xml) = {
        let bytes = docx::write(&doc, 1_760_000_000);
        let xml = String::from_utf8_lossy(
            &zip::Archive::open(&bytes)
                .unwrap()
                .read("word/document.xml")
                .unwrap()
                .unwrap(),
        )
        .into_owned();
        (bytes, xml)
    };
    assert!(xml.contains(r#" XE &quot;Cats&quot; \b "#), "{xml}");
    assert!(xml.contains(r#" XE &quot;Dogs:Pugs&quot; "#), "{xml}");
    assert!(xml.contains("INDEX"), "{xml}");
    assert!(!xml.contains(".ib."), "marker text must not be written");
    // Word skips an entry whose field runs are formatted as hidden text
    // when it builds an index (checked in Word), so they are plain runs.
    assert!(!xml.contains("<w:vanish/></w:rPr><w:instrText"), "{xml}");

    let (back, report) = docx::read::read_reported(&bytes).unwrap();
    let again = back.index_entries();
    assert_eq!(again.len(), 2);
    assert_eq!(again[0].main, "Cats");
    assert!(again[0].bold);
    assert_eq!(again[1].main, "Dogs");
    assert_eq!(again[1].sub.as_deref(), Some("Pugs"));
    assert!(back.existing_index().is_some());
    assert!(report.notes().is_empty(), "{:?}", report.notes());
}

#[test]
fn table_of_contents_entries_are_word_tc_fields_in_docx() {
    let mut doc = quill_core::text::from_plain_text("Intro text\nMore text");
    let mut hidden = doc.main.paras[0].chp_at(0);
    hidden.hidden = true;
    doc.insert_text(
        quill_core::StoryId::Main,
        quill_core::story::Position::new(0, 0),
        ".c2.Methods;",
        hidden,
    );
    doc.insert_text(
        quill_core::StoryId::Main,
        quill_core::story::Position::new(1, 0),
        ".c.Results;",
        hidden,
    );
    let bytes = docx::write(&doc, 1_760_000_000);
    let xml = String::from_utf8_lossy(
        &zip::Archive::open(&bytes)
            .unwrap()
            .read("word/document.xml")
            .unwrap()
            .unwrap(),
    )
    .into_owned();
    assert!(
        xml.contains(r#" TC &quot;Methods&quot; \f C \l 2 "#),
        "{xml}"
    );
    assert!(!xml.contains("<w:vanish/></w:rPr><w:instrText"), "{xml}");
    assert!(
        xml.contains(r#" TC &quot;Results&quot; \f C \l 1 "#),
        "{xml}"
    );
    assert!(!xml.contains(".c2."), "marker text must not be written");

    let (back, report) = docx::read::read_reported(&bytes).unwrap();
    assert_eq!(back.main.paras[0].text, ".c2.Methods;Intro text");
    assert_eq!(back.main.paras[1].text, ".c.Results;More text");
    assert!(back.main.paras[0].chp_of_char(0).hidden);
    let o = quill_core::contents::TocOptions {
        outline: false,
        ..Default::default()
    };
    let entries = back.toc_entries(&o);
    assert_eq!(entries.len(), 2);
    assert_eq!((entries[0].level, entries[0].text.as_str()), (2, "Methods"));
    assert!(report.notes().is_empty(), "{:?}", report.notes());
}

#[test]
fn a_link_too_long_to_keep_is_reported_when_the_file_opens() {
    let dir = std::env::temp_dir().join(format!("quill-long-link-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.html");
    let long = "a".repeat(quill_core::link::MAX_URL_BYTES + 1);
    std::fs::write(
        &path,
        format!("<p><a href=\"https://example.com/{long}\">long</a> and <a href=\"https://example.com/\">short</a></p>"),
    )
    .unwrap();
    let (doc, report) = load_reported(&path, true).unwrap();
    assert!(report.notes().contains(&report::LINKS_DROPPED));
    let text = &doc.main.paras[0];
    assert_eq!(text.chp_of_char(0).link, 0, "the long link is plain text");
    assert_ne!(text.chp_of_char(text.text.find("short").unwrap()).link, 0);
    // A file whose links all fit says nothing about them.
    std::fs::write(&path, "<p><a href=\"https://example.com/\">short</a></p>").unwrap();
    let (_, report) = load_reported(&path, true).unwrap();
    assert!(!report.notes().contains(&report::LINKS_DROPPED));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn odt_keeps_facing_pages_and_the_text_width() {
    let mut doc = text::from_plain_text("One");
    doc.props.margin_left = 2160;
    doc.props.margin_right = 1440;
    doc.props.gutter = 360;
    doc.props.mirror_margins = true;
    let back = super::odt_read::read(&super::odt::write(&doc, 0)).unwrap();
    // ODF has no gutter, so the inside margin comes back with it added in.
    assert!(back.props.mirror_margins);
    assert_eq!(back.props.page_margins(0), doc.props.page_margins(0));
    assert_eq!(back.props.page_margins(1), doc.props.page_margins(1));
    assert_eq!(back.props.text_width(), doc.props.text_width());

    doc.props.mirror_margins = false;
    let back = super::odt_read::read(&super::odt::write(&doc, 0)).unwrap();
    assert!(!back.props.mirror_margins);
    assert_eq!(back.props.text_width(), doc.props.text_width());
}

/// A folder nobody can add to, or None when this process can anyway (root).
#[cfg(unix)]
fn read_only_folder(tag: &str) -> Option<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("quill-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    if std::fs::write(dir.join("probe"), b"x").is_ok() {
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        return None;
    }
    Some(dir)
}

#[cfg(unix)]
fn forget_read_only_folder(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn only_a_refused_pictures_folder_is_flagged_as_one() {
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
    let with_picture = markdown::read(
        &format!("One ![a][d].\n\n[d]: data:image/png;base64,{png}\n"),
        None,
    )
    .0;
    let text_only = markdown::read("Just text\n", None).0;
    let Some(dir) = read_only_folder("picture-denied") else {
        return;
    };
    // The pictures folder cannot be made here: the one failure that asks
    // for the folder.
    let failure = save_checked(&with_picture, &dir.join("Trip.md"), Format::Markdown).unwrap_err();
    assert!(
        matches!(failure, SaveFailure::PictureFolderDenied(_)),
        "{failure}"
    );
    // The same folder refusing the file itself (nothing to keep beside it)
    // is not that failure, and says so in its own words.
    let failure = save_checked(&text_only, &dir.join("Plain.md"), Format::Markdown).unwrap_err();
    assert!(!matches!(failure, SaveFailure::PictureFolderDenied(_)));
    assert!(failure.to_string().contains("Plain.md"), "{failure}");
    // Nor is any other format's.
    let failure = save_checked(&with_picture, &dir.join("Trip.docx"), Format::Docx).unwrap_err();
    assert!(!matches!(failure, SaveFailure::PictureFolderDenied(_)));
    forget_read_only_folder(&dir);
    // And a save that works is not one.
    let dir = std::env::temp_dir().join(format!("quill-picture-ok-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    save_checked(&with_picture, &dir.join("Trip.md"), Format::Markdown).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn save_as_offers_every_format_markdown_included_in_the_usual_order() {
    assert_eq!(Format::SAVE_AS, Format::ALL);
    assert!(Format::SAVE_AS.contains(&Format::Markdown));
}

/// A document whose picture has a description, a caption and a link.
fn doc_with_described_picture() -> Document {
    let mut doc = doc_with_picture();
    let id = doc.main.paras[0].chp_of_char(7).object;
    let Some(quill_core::Object::Picture(pic)) = doc.objects.get_mut(id as usize - 1) else {
        panic!("the picture is an object");
    };
    pic.description = "A red dot & \"quote\"".to_string();
    pic.caption = "Figure <1>".to_string();
    pic.link = "https://example.org/a?b=1&c=2".to_string();
    doc
}

#[test]
fn a_pictures_script_link_is_not_written_to_html() {
    for (link, kept) in [
        ("javascript:alert(1)", false),
        ("  JaVa\nScript:alert(1)", false),
        ("data:text/html,<b>x</b>", false),
        ("https://example.org/a", true),
    ] {
        let mut doc = doc_with_described_picture();
        let id = doc.main.paras[0].chp_of_char(7).object;
        if let Some(quill_core::Object::Picture(pic)) = doc.objects.get_mut(id as usize - 1) {
            pic.link = link.to_string();
        }
        let file = String::from_utf8(html::write(&doc)).unwrap();
        let clip = html::write_clipboard(&doc, true);
        for out in [&file, &clip] {
            assert_eq!(out.contains("<a href"), kept, "{link}: {out}");
            assert!(out.contains("<img"), "{link}");
            assert!(!out.to_ascii_lowercase().contains("script:"), "{link}");
        }
    }
}

fn picture_of(doc: &Document) -> quill_core::Picture {
    let p = &doc.main.paras[0];
    let at = p.text.find('\u{FFFC}').expect("a picture");
    doc.picture(p.chp_of_char(at).object).unwrap().clone()
}

#[test]
fn a_pictures_description_caption_and_link_survive_save_and_reopen() {
    let doc = doc_with_described_picture();
    let want = picture_of(&doc);
    let native = super::native::read(&super::native::write(&doc, 0)).unwrap();
    let docx = super::docx::read(&super::docx::write(&doc, 0)).unwrap();
    let odt = super::odt_read::read(&super::odt::write(&doc, 0)).unwrap();
    let rtf = super::rtf::read(&super::rtf::write(&doc)).unwrap();
    let html = super::html_read::read_file(&super::html::write(&doc))
        .unwrap()
        .0;
    // RTF keeps all three; HTML keeps the alt text and caption, and its
    // link sits on the image as a link around it.
    for (name, back) in [("rtf", &rtf), ("html", &html)] {
        let pic = picture_of(back);
        assert_eq!(pic.description, want.description, "{name}");
        assert_eq!(pic.caption, want.caption, "{name}");
    }
    assert_eq!(picture_of(&rtf).link, want.link, "rtf link");
    for (name, back) in [("qwp", native), ("docx", docx), ("odt", odt)] {
        let pic = picture_of(&back);
        assert_eq!(pic.description, want.description, "{name}");
        assert_eq!(pic.caption, want.caption, "{name}");
        assert_eq!(pic.link, want.link, "{name}");
    }
}

#[test]
fn a_copied_pictures_link_stays_on_the_picture() {
    let doc = doc_with_described_picture();
    let want = picture_of(&doc).link;
    let html = html::write_clipboard(&doc, true);
    let rtf = super::rtf::write_clipboard(&doc, true);
    for (name, back) in [
        ("html", super::html_read::read_clipboard(&html).unwrap()),
        ("rtf", super::rtf::read(&rtf).unwrap()),
    ] {
        assert_eq!(picture_of(&back).link, want, "{name}");
    }
}

#[test]
fn a_link_on_one_of_two_equal_pictures_stays_off_the_other() {
    let mut doc = doc_with_picture();
    // The same picture again, at the end, and only that one linked.
    let first = doc.main.paras[0].chp_of_char(7);
    let at = doc.main.paras[0].text.len();
    doc.begin("t", Default::default());
    doc.insert_text(
        quill_core::StoryId::Main,
        quill_core::Position::new(0, at),
        "\u{FFFC}",
        first,
    );
    doc.commit(Default::default());
    let link = quill_core::link::intern(quill_core::Link::new("https://example.org/page"));
    doc.main.paras[0].format_range(at, at + 3, &mut |c| c.link = link);
    for (name, back) in [
        (
            "docx",
            super::docx::read(&super::docx::write(&doc, 0)).unwrap(),
        ),
        ("rtf", super::rtf::read(&super::rtf::write(&doc)).unwrap()),
        (
            "html",
            super::html_read::read_file(&super::html::write(&doc))
                .unwrap()
                .0,
        ),
    ] {
        let p = &back.main.paras[0];
        let links: Vec<String> = p
            .text
            .match_indices('\u{FFFC}')
            .map(|(at, _)| back.picture(p.chp_of_char(at).object).unwrap().link.clone())
            .collect();
        assert_eq!(links, ["", "https://example.org/page"], "{name}");
    }
}

#[test]
fn the_narrowest_columns_survive_save_and_reopen() {
    let mut doc = quill_core::text::from_plain_text("");
    doc.begin("t", Default::default());
    doc.insert_table(
        quill_core::StoryId::Main,
        quill_core::Position::new(0, 0),
        1,
        3,
        2000,
    );
    let widths = [20, 236, 2000];
    let row = quill_core::table::row_at(&doc.main.paras, 0).unwrap();
    let mut props = quill_core::table::row_props(&doc.main.paras, &row, 8640);
    props.gap = 0;
    for (cell, width) in props.cells.iter_mut().zip(widths) {
        cell.width = width;
    }
    doc.set_row(quill_core::StoryId::Main, row.end, props);
    doc.commit(Default::default());
    for (name, back) in [
        (
            "qwp",
            super::native::read(&super::native::write(&doc, 0)).unwrap(),
        ),
        (
            "docx",
            super::docx::read(&super::docx::write(&doc, 0)).unwrap(),
        ),
        (
            "odt",
            super::odt_read::read(&super::odt::write(&doc, 0)).unwrap(),
        ),
        ("rtf", super::rtf::read(&super::rtf::write(&doc)).unwrap()),
        (
            "html",
            super::html_read::read_file(&super::html::write(&doc))
                .unwrap()
                .0,
        ),
    ] {
        let row = quill_core::table::row_at(&back.main.paras, 0).unwrap();
        let props = quill_core::table::row_props(&back.main.paras, &row, 8640);
        for (cell, width) in props.cells.iter().zip(widths) {
            // Formats that count in other units round a little.
            assert!((cell.width - width).abs() <= 2, "{name} {}", cell.width);
        }
    }
}

#[test]
fn a_pictures_description_keeps_its_line_breaks() {
    let mut doc = doc_with_described_picture();
    let id = doc.main.paras[0].chp_of_char(7).object;
    let Some(quill_core::Object::Picture(pic)) = doc.objects.get_mut(id as usize - 1) else {
        panic!("the picture is an object");
    };
    pic.description = "A chart of sales.\nNorth rose; south fell.\n\nSee table 2.".to_string();
    let want = pic.description.clone();
    let backs = [
        (
            "qwp",
            super::native::read(&super::native::write(&doc, 0)).unwrap(),
        ),
        (
            "docx",
            super::docx::read(&super::docx::write(&doc, 0)).unwrap(),
        ),
        (
            "odt",
            super::odt_read::read(&super::odt::write(&doc, 0)).unwrap(),
        ),
        ("rtf", super::rtf::read(&super::rtf::write(&doc)).unwrap()),
        (
            "html",
            super::html_read::read_file(&super::html::write(&doc))
                .unwrap()
                .0,
        ),
    ];
    for (name, back) in &backs {
        assert_eq!(picture_of(back).description, want, "{name}");
    }
}

#[test]
fn a_decorative_picture_survives_qwp_and_docx_and_has_no_description() {
    let mut doc = doc_with_described_picture();
    let id = doc.main.paras[0].chp_of_char(7).object;
    let Some(quill_core::Object::Picture(pic)) = doc.objects.get_mut(id as usize - 1) else {
        panic!("the picture is an object");
    };
    pic.decorative = true;
    pic.description.clear();
    for back in [
        super::native::read(&super::native::write(&doc, 0)).unwrap(),
        super::docx::read(&super::docx::write(&doc, 0)).unwrap(),
    ] {
        let pic = picture_of(&back);
        assert!(pic.decorative);
        assert!(pic.description.is_empty());
    }
}

#[test]
fn html_gets_the_alt_text_title_and_link_of_a_picture() {
    let doc = doc_with_described_picture();
    let html = String::from_utf8(super::html::write(&doc)).unwrap();
    assert!(html.contains("alt=\"A red dot &amp; &quot;quote&quot;\""));
    assert!(html.contains("title=\"Figure &lt;1&gt;\""));
    assert!(html.contains("<a href=\"https://example.org/a?b=1&amp;c=2\"><img "));
    let back = super::html_read::read_file(html.as_bytes()).unwrap().0;
    let pic = picture_of(&back);
    assert_eq!(pic.description, "A red dot & \"quote\"");
    assert_eq!(pic.caption, "Figure <1>");
}

#[test]
fn too_long_picture_text_is_cut_when_a_file_is_read() {
    let mut doc = doc_with_described_picture();
    let id = doc.main.paras[0].chp_of_char(7).object;
    let Some(quill_core::Object::Picture(pic)) = doc.objects.get_mut(id as usize - 1) else {
        panic!("the picture is an object");
    };
    pic.description = "x".repeat(5_000);
    let back = super::native::read(&super::native::write(&doc, 0)).unwrap();
    assert_eq!(
        picture_of(&back).description.chars().count(),
        quill_core::limits::MAX_PICTURE_TEXT
    );
}

#[test]
fn a_picture_inside_linked_text_keeps_the_link_on_the_picture() {
    let mut doc = doc_with_picture();
    let link = quill_core::link::intern(quill_core::Link::new("https://example.org/page"));
    // The picture is one object character, three bytes at offset 7.
    doc.main.paras[0].format_range(7, 10, &mut |c| c.link = link);
    for (name, back) in [
        (
            "docx",
            super::docx::read(&super::docx::write(&doc, 0)).unwrap(),
        ),
        ("rtf", super::rtf::read(&super::rtf::write(&doc)).unwrap()),
        (
            "html",
            super::html_read::read_file(&super::html::write(&doc))
                .unwrap()
                .0,
        ),
    ] {
        let p = &back.main.paras[0];
        let at = p.text.find('\u{FFFC}').expect("a picture");
        let pic = back.picture(p.chp_of_char(at).object).unwrap();
        assert_eq!(pic.link, "https://example.org/page", "{name}");
        assert_eq!(p.chp_of_char(at).link, 0, "{name}: the text link is gone");
    }
}

#[test]
fn table_padding_survives_docx_and_outer_spacing_needs_quill_or_rtf() {
    use quill_core::table::{row_at, row_props};
    let mut doc = text::from_plain_text("Intro\nEnd");
    doc.insert_table(StoryId::Main, Position::new(1, 0), 2, 2, 3000);
    let rows = quill_core::table::table_rows(&doc.main.paras, 1);
    assert_eq!(rows.len(), 2);
    // Both rows: padding above and below the text; room above the table on
    // its first row and below it on its last; one cell with its own padding.
    for (n, row) in rows.iter().enumerate() {
        let mut p = row_props(&doc.main.paras, row, 8640);
        p.spacing.pad_top = 40;
        p.spacing.pad_bottom = 60;
        if n == 0 {
            p.spacing.before = 240;
            p.cells[1].pad.left = Some(300);
            p.cells[1].pad.top = Some(0);
        } else {
            p.spacing.after = 360;
        }
        doc.set_row(StoryId::Main, row.end, p);
    }
    assert!(
        super::save_warning::docx_word_rewrite_losses(&doc)
            .contains(&"• Extra space above or below tables")
    );
    let check = |back: &Document, name: &str| {
        let paras = &back.main.paras;
        let first = row_at(paras, 1).unwrap();
        let second = row_at(paras, first.end + 1).unwrap();
        let a = row_props(paras, &first, 8640);
        let b = row_props(paras, &second, 8640);
        assert_eq!(
            (a.spacing.pad_top, a.spacing.pad_bottom),
            (40, 60),
            "{name}"
        );
        let (before, after) = if name == "docx" { (0, 0) } else { (240, 360) };
        assert_eq!((a.spacing.before, a.spacing.after), (before, 0), "{name}");
        assert_eq!((b.spacing.before, b.spacing.after), (0, after), "{name}");
        assert_eq!(a.cells[0].pad, quill_core::CellPad::default(), "{name}");
        assert_eq!(a.cells[1].pad.left, Some(300), "{name}");
        assert_eq!(a.cells[1].pad.top, Some(0), "{name}");
        assert_eq!(a.cells[1].pad.right, None, "{name}");
        // The sides a cell does not set follow the table.
        let used = a.padding(1);
        assert_eq!((used.left, used.top, used.bottom), (300, 0, 60), "{name}");
    };
    check(
        &super::native::read(&super::native::write(&doc, 0)).unwrap(),
        "qwp",
    );
    check(
        &super::docx::read(&super::docx::write(&doc, 0)).unwrap(),
        "docx",
    );
    let rtf = super::rtf::write(&doc);
    assert!(String::from_utf8_lossy(&rtf).contains("\\trpaddt40\\trpaddft3\\trpaddb60\\trpaddfb3"));
    check(&super::rtf::read(&rtf).unwrap(), "rtf");
    // Word reads a cell's own padding from the standard words.
    let text = String::from_utf8_lossy(&rtf);
    assert!(text.contains("\\clpadt300\\clpadft3\\clpadl0\\clpadfl3"));
    // ODT carries the padding of each cell, not the room round the table
    // (its tables have no table style yet).
    let odt = super::odt_read::read(&super::odt::write(&doc, 0)).unwrap();
    let paras = &odt.main.paras;
    let first = quill_core::table::row_at(paras, 1).unwrap();
    let a = quill_core::table::row_props(paras, &first, 8640);
    let used = a.padding(1);
    assert_eq!((used.left, used.top, used.bottom), (300, 0, 60), "odt");
    assert_eq!(a.padding(0).top, 40, "odt");
}

#[test]
fn a_nested_list_keeps_its_levels_through_every_format() {
    use quill_core::tools::{bullet, is_list_item, list_level, numbered};
    let mut doc = text::from_plain_text("item 1\nitem 2\nitem 3\nitem 3a\nitem 3b\nafter");
    bullet(&mut doc, StoryId::Main, 0, 4);
    numbered(&mut doc, StoryId::Main, 3, 4);
    let want: Vec<(String, i32)> = doc.main.paras[..5]
        .iter()
        .map(|p| (p.text.clone(), list_level(p)))
        .collect();
    assert_eq!(want[3], ("1.\titem 3a".to_string(), 2));
    let backs = [
        (
            "qwp",
            super::native::read(&super::native::write(&doc, 0)).unwrap(),
        ),
        (
            "docx",
            super::docx::read(&super::docx::write(&doc, 0)).unwrap(),
        ),
        (
            "odt",
            super::odt_read::read(&super::odt::write(&doc, 0)).unwrap(),
        ),
        ("rtf", super::rtf::read(&super::rtf::write(&doc)).unwrap()),
    ];
    for (name, back) in &backs {
        let got: Vec<(String, i32)> = back.main.paras[..5]
            .iter()
            .map(|p| (p.text.clone(), list_level(p)))
            .collect();
        assert_eq!(got, want, "{name}");
        assert!(
            back.main.paras[..5].iter().all(|p| is_list_item(back, p)),
            "{name}"
        );
    }
}

#[cfg(unix)]
#[test]
#[allow(unsafe_code)]
fn a_named_pipe_is_refused_at_once_not_waited_on() {
    let dir = std::env::temp_dir().join(format!("quill-pipe-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pipe = dir.join("data.txt");
    let _ = std::fs::remove_file(&pipe);
    let name = std::ffi::CString::new(pipe.to_str().unwrap()).unwrap();
    // SAFETY: mkfifo with a valid, NUL-terminated path.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    // With no writer, a blocking open would wait here for ever.
    let started = std::time::Instant::now();
    let error = super::open_regular_file(&pipe).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    assert!(super::read_file_with_limit(&pipe, 1024).is_err());
    assert!(super::load(&pipe).is_err());
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    // A regular file opens and reads as before.
    let file = dir.join("plain.txt");
    std::fs::write(&file, "hello").unwrap();
    assert_eq!(super::read_file_with_limit(&file, 1024).unwrap(), b"hello");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every annotation fact a format must keep, one line each, in the order
/// of the marks: the text it is about, who and when, its parent and
/// resolved state, and its text paragraph by paragraph with bold runs in
/// asterisks.
fn annotation_facts(doc: &Document) -> Vec<String> {
    use quill_core::notes::annotation_ids;
    let ids = annotation_ids(&doc.main.paras);
    let order = |id: u32| ids.iter().position(|&i| i == id);
    let ranges = doc.annotation_ranges();
    let mut out = vec![format!(
        "body: {}",
        doc.main
            .paras
            .iter()
            .map(|p| p.text.replace(quill_core::para::chars::ANNOTATION, "^"))
            .collect::<Vec<_>>()
            .join(" / ")
    )];
    for (n, &id) in ids.iter().enumerate() {
        let about: String = doc
            .main
            .paras
            .iter()
            .flat_map(|p| {
                p.run_bounds()
                    .filter(|(_, _, c)| c.comment == id)
                    .map(|(a, b, _)| p.text[a..b].to_string())
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
            .join("|");
        let info = doc.annotation_info.get(&id).cloned().unwrap_or_default();
        let mut text: Vec<String> = ranges
            .get(&id)
            .map(|r| {
                doc.annotations.paras[r.clone()]
                    .iter()
                    .map(|p| {
                        p.run_bounds()
                            .map(|(a, b, c)| {
                                let t =
                                    p.text[a..b].replace(quill_core::para::chars::ANNOTATION, "");
                                if c.bold { format!("*{t}*") } else { t }
                            })
                            .collect::<String>()
                    })
                    .collect()
            })
            .unwrap_or_default();
        // The space after the mark separates it from the text; it is not
        // part of the text, and the writers leave it out.
        if let Some(first) = text.first_mut()
            && first.starts_with(' ')
        {
            first.remove(0);
        }
        out.push(format!(
            "#{n} about {about:?} by {:?} ({:?}) at {:?} parent {:?} done {} text {:?}",
            info.author,
            info.initials,
            info.date,
            info.parent.and_then(order),
            info.done,
            text
        ));
    }
    out
}

/// A document with every kind of annotation Quill makes.
fn annotated_document() -> Document {
    use quill_core::notes::AnnotationInfo;
    let mut doc = text::from_plain_text("First paragraph here.\nSecond paragraph there.\nThird.");
    let first = doc.insert_annotation_on(
        Position::new(0, 6),
        Position::new(1, 6),
        Default::default(),
        AnnotationInfo {
            initials: "AL".into(),
            author: "Ada Lovelace".into(),
            date: "2026-10-14T14:05:00Z".into(),
            ..Default::default()
        },
    );
    let at = doc.annotation_text_start(first).unwrap();
    doc.insert_text(
        StoryId::Annotations,
        at,
        "Is this right?",
        Default::default(),
    );
    let reply = doc
        .insert_reply(
            first,
            AnnotationInfo {
                initials: "JN".into(),
                author: "José Núñez".into(),
                date: "2026-10-15T09:30:00Z".into(),
                ..Default::default()
            },
        )
        .unwrap();
    let at = doc.annotation_text_start(reply).unwrap();
    doc.insert_text(StoryId::Annotations, at, "Yes, it is.", Default::default());
    let point = doc.insert_annotation(
        Position::new(2, 5),
        Default::default(),
        AnnotationInfo {
            initials: "CT".into(),
            author: "Cy Twombly".into(),
            date: "2026-10-16T16:45:00Z".into(),
            done: true,
            ..Default::default()
        },
    );
    let at = doc.annotation_text_start(point).unwrap();
    doc.insert_plain(
        StoryId::Annotations,
        at,
        "Two paragraphs\nand bold",
        Default::default(),
    );
    let end = doc.annotation_text_start(point).unwrap();
    let para = end.para + 1;
    let len = doc.annotations.paras[para].text.len();
    doc.format_chars(
        StoryId::Annotations,
        Position::new(para, len - 4),
        Position::new(para, len),
        |c| c.bold = true,
    );
    doc
}

#[test]
fn annotations_round_trip_in_every_format() {
    let doc = annotated_document();
    let want = annotation_facts(&doc);
    let formats: Vec<(&str, Document)> = vec![
        (
            "qwp",
            super::native::read(&super::native::write(&doc, 0)).unwrap(),
        ),
        (
            "docx",
            super::docx::read(&super::docx::write(&doc, 0)).unwrap(),
        ),
        ("rtf", super::rtf::read(&super::rtf::write(&doc)).unwrap()),
        (
            "odt",
            super::odt_read::read(&super::odt::write(&doc, 0)).unwrap(),
        ),
    ];
    // QUILL_ANNOTATION_SAMPLES=dir also saves the three files, to open in
    // Word and LibreOffice by hand.
    if let Ok(dir) = std::env::var("QUILL_ANNOTATION_SAMPLES") {
        let _ = std::fs::write(format!("{dir}/annotated.docx"), super::docx::write(&doc, 0));
        let _ = std::fs::write(format!("{dir}/annotated.rtf"), super::rtf::write(&doc));
        let _ = std::fs::write(format!("{dir}/annotated.odt"), super::odt::write(&doc, 0));
    }
    let mut wrong = Vec::new();
    for (name, back) in &formats {
        let got = annotation_facts(back);
        if got != want {
            wrong.push(format!("{name}:\n  want {want:#?}\n  got  {got:#?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A format's reader and writer, for the corpus check.
type Codec = (
    fn(&[u8]) -> Result<Document, String>,
    fn(&Document) -> Vec<u8>,
);

/// The annotations of every file listed (one path a line) in the file
/// QUILL_ANNOTATION_CORPUS names survive a save in the file's own format
/// and a reopen. Run by hand:
/// QUILL_ANNOTATION_CORPUS=list cargo test -p quill-formats -- --ignored annotation_corpus --nocapture
#[test]
#[ignore = "needs QUILL_ANNOTATION_CORPUS"]
fn annotation_corpus_round_trip() {
    let Ok(list) = std::env::var("QUILL_ANNOTATION_CORPUS") else {
        return;
    };
    let (mut checked, mut lost) = (0, 0);
    for path in std::fs::read_to_string(list).unwrap().lines() {
        let Ok(bytes) = std::fs::read(path) else {
            continue;
        };
        let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        let (read, write): Codec = match ext.as_str() {
            "docx" => (super::docx::read, |d| super::docx::write(d, 0)),
            "rtf" => (super::rtf::read, super::rtf::write),
            "odt" => (super::odt_read::read, |d| super::odt::write(d, 0)),
            _ => continue,
        };
        let Ok(doc) = read(&bytes) else {
            continue;
        };
        let want = annotation_facts(&doc);
        if want.len() < 2 {
            continue;
        }
        let replies = want.iter().filter(|f| f.contains(" parent Some")).count();
        let resolved = want.iter().filter(|f| f.contains(" done true")).count();
        if replies + resolved > 0 {
            println!("READ {path} replies {replies} resolved {resolved}");
        }
        checked += 1;
        let got = read(&write(&doc)).map(|d| annotation_facts(&d));
        if got.as_ref() != Ok(&want) {
            lost += 1;
            println!("LOST {path}");
            if let Ok(got) = got {
                for (w, g) in want.iter().zip(got.iter()).filter(|(w, g)| w != g).take(2) {
                    println!("  want {w}\n  got  {g}");
                }
                if want.len() != got.len() {
                    println!("  count {} -> {}", want.len(), got.len());
                }
            }
        }
    }
    println!("checked {checked}, lost something in {lost}");
}

#[test]
fn tracked_changes_inside_comments_are_accepted_on_open() {
    use quill_core::revision::{Revision, Stamp, intern};
    let mut doc = annotated_document();
    // Quill no longer makes these, but another program's file can hold
    // them: an insertion and a deletion in the first annotation's text.
    let by = Stamp::new("Ada", "2026-10-14T14:05:00Z");
    let inserted = intern(Revision {
        inserted: Some(by.clone()),
        ..Default::default()
    });
    let deleted = intern(Revision {
        deleted: Some(by),
        ..Default::default()
    });
    let first = quill_core::notes::annotation_ids(&doc.main.paras)[0];
    let at = doc.annotation_text_start(first).unwrap();
    let to = |n| Position::new(at.para, at.offset + n);
    doc.format_chars(StoryId::Annotations, at, to(3), |c| c.rev = inserted);
    doc.format_chars(StoryId::Annotations, to(3), to(8), |c| c.rev = deleted);
    // ODT is left out: Quill writes no tracked changes to it.
    for (name, (back, report)) in [
        (
            "docx",
            super::docx::read::read_reported(&super::docx::write(&doc, 0)).unwrap(),
        ),
        (
            "rtf",
            super::rtf::read::read_reported(&super::rtf::write(&doc)).unwrap(),
        ),
    ] {
        let id = quill_core::notes::annotation_ids(&back.main.paras)[0];
        assert_eq!(back.annotation_text(id), "Is right?", "{name}");
        assert!(
            !quill_core::tracking::any_changes(&back.annotations.paras),
            "{name}"
        );
        assert!(
            report.notes().contains(&super::report::COMMENT_CHANGES),
            "{name}"
        );
    }
}

/// Files another program saved after opening the sample annotations
/// (`annotated_document`) hold what it did. Run by hand with the paths in
/// a file: QUILL_ANNOTATION_FILES=list cargo test -p quill-formats --
/// --ignored annotation_files --nocapture
#[test]
#[ignore = "needs QUILL_ANNOTATION_FILES"]
fn annotation_files_match_the_sample() {
    let Ok(list) = std::env::var("QUILL_ANNOTATION_FILES") else {
        return;
    };
    let want = annotation_facts(&annotated_document());
    for path in std::fs::read_to_string(list).unwrap().lines() {
        let bytes = std::fs::read(path).unwrap();
        let back = match path.rsplit('.').next() {
            Some("docx") => super::docx::read(&bytes),
            Some("rtf") => super::rtf::read(&bytes),
            Some("odt") => super::odt_read::read(&bytes),
            _ => continue,
        };
        let Ok(back) = back else {
            println!("UNREADABLE {path}");
            continue;
        };
        let got = annotation_facts(&back);
        if got == want {
            println!("SAME {path}");
        } else {
            println!("DIFFERENT {path}");
            for (w, g) in want.iter().zip(&got).filter(|(w, g)| w != g) {
                println!("  want {w}\n  got  {g}");
            }
            if want.len() != got.len() {
                println!("  count {} -> {}", want.len(), got.len());
            }
        }
    }
}

#[test]
fn lists_survive_qwp() {
    use quill_core::numbering::{LevelSuffix, ListRef};
    let mut doc = text::from_plain_text("One\nTwo\nNested\nOther");
    let numbering = &mut doc.styles.numbering;
    let id = numbering.add_standard(false).unwrap();
    let dots = numbering.add_standard(true).unwrap();
    numbering.definitions[0].levels[1].suffix = LevelSuffix::Space;
    numbering.definitions[0].levels[1].restart = Some(0);
    numbering.definitions[0].name = "Outline".into();
    let again = numbering.restart(id, 0, 5).unwrap();
    for (i, r) in [(0, (id, 0)), (1, (id, 0)), (2, (again, 1)), (3, (dots, 0))] {
        doc.main.paras[i].pap.list = Some(ListRef {
            list: r.0,
            level: r.1,
        });
    }
    let back = super::native::read(&super::native::write(&doc, 0)).unwrap();
    assert_eq!(back.styles.numbering, doc.styles.numbering);
    let lists: Vec<_> = back.main.paras.iter().map(|p| p.pap.list).collect();
    let want: Vec<_> = doc.main.paras.iter().map(|p| p.pap.list).collect();
    assert_eq!(lists, want);
}

#[test]
fn lists_survive_docx_as_lists() {
    use quill_core::numbering::{LevelSuffix, ListRef, labels};
    let mut doc = text::from_plain_text("One\nTwo\nNested\nAgain\nDot");
    let numbering = &mut doc.styles.numbering;
    let id = numbering.add_standard(false).unwrap();
    let dots = numbering.add_standard(true).unwrap();
    numbering.definitions[0].levels[1].suffix = LevelSuffix::Space;
    let again = numbering.restart(id, 0, 7).unwrap();
    for (i, (list, level)) in [(id, 0), (id, 0), (id, 1), (again, 0), (dots, 0)]
        .into_iter()
        .enumerate()
    {
        let level_def = doc.styles.numbering.levels(list).unwrap()[level as usize].clone();
        let p = &mut doc.main.paras[i];
        p.pap.list = Some(ListRef { list, level });
        p.pap.left = level_def.left;
        p.pap.first = -level_def.hanging;
    }
    let shown = |d: &Document| -> Vec<Option<String>> {
        labels(&d.styles.numbering, &d.main.paras)
            .into_iter()
            .map(|l| l.map(|l| l.text))
            .collect()
    };
    let back = super::docx::read(&super::docx::write(&doc, 0)).unwrap();
    assert_eq!(
        shown(&back),
        ["1.", "2.", "a.", "7.", "\u{2022}"].map(|s| Some(s.to_string()))
    );
    // The text is the text: no number typed into it.
    assert_eq!(back.main.paras[0].text, "One");
    for (a, b) in doc.main.paras.iter().zip(&back.main.paras) {
        assert_eq!(a.pap.list, b.pap.list);
        assert_eq!((a.pap.left, a.pap.first), (b.pap.left, b.pap.first));
    }
    assert_eq!(
        back.styles.numbering.definitions[0].levels,
        doc.styles.numbering.definitions[0].levels
    );
    assert_eq!(back.styles.numbering.lists, doc.styles.numbering.lists);
}

/// Quill's list numbers match Word's own, as Word's Save As Plain Text
/// writes them (a number, or "*" for a bullet, then a space, then the
/// text). Run by hand with pairs of paths, a .docx and Word's .txt of it,
/// one pair a line, tab between, in the file QUILL_LIST_PAIRS names:
/// QUILL_LIST_PAIRS=list cargo test -p quill-formats -- --ignored word_list_numbers --nocapture
#[test]
#[ignore = "needs QUILL_LIST_PAIRS"]
fn word_list_numbers() {
    use quill_core::para::Mark;
    let Ok(list) = std::env::var("QUILL_LIST_PAIRS") else {
        return;
    };
    let (mut files, mut same, mut checked, mut wrong) = (0, 0, 0, 0);
    for line in std::fs::read_to_string(list).unwrap().lines() {
        let Some((docx, txt)) = line.split_once('\t') else {
            continue;
        };
        let (Ok(bytes), Ok(word)) = (std::fs::read(docx), std::fs::read(txt)) else {
            continue;
        };
        let Ok(doc) = super::docx::read(&bytes) else {
            continue;
        };
        files += 1;
        let word = String::from_utf8_lossy(&word).replace("\r\n", "\r");
        let word: Vec<&str> = word.split(['\r', '\n']).collect();
        let labels = quill_core::numbering::labels(&doc.styles.numbering, &doc.main.paras);
        let mut misses = Vec::new();
        let mut at: usize = 0;
        for (p, label) in doc.main.paras.iter().zip(&labels) {
            if p.mark == Mark::RowEnd {
                continue;
            }
            let Some(label) = label else {
                at += 1;
                continue;
            };
            let bullet = label.text.chars().all(|c| !c.is_alphanumeric());
            let want = if bullet {
                "*".to_string()
            } else {
                label.text.clone()
            };
            // Word's plain text writes what it cannot encode as "?" (or
            // U+FFFD), labels and text alike, so lines are found by the
            // plain ASCII words of their text, and a paragraph with too
            // few of them is not checked.
            let text: String = p
                .text
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == ' ')
                .take(30)
                .collect();
            let text = text.trim();
            if text.len() < 6 {
                at += 1;
                continue;
            }
            let fits = |k: &usize| {
                let ascii: String = word[*k]
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == ' ')
                    .collect();
                ascii.contains(text)
            };
            let found = (at..(at + 8).min(word.len()))
                .find(fits)
                .or_else(|| (at.saturating_sub(3)..at.min(word.len())).find(fits));
            checked += 1;
            let unencoded = bullet || !want.is_ascii();
            match found {
                Some(k)
                    if word[k].starts_with(&format!("{want} "))
                        || word[k].starts_with(&format!("{want}\t"))
                        || (unencoded
                            && (word[k].starts_with('?') || word[k].starts_with('\u{FFFD}'))) => {}
                Some(k) => misses.push(format!("    quill {want:?}  word {:?}", word[k])),
                None => misses.push(format!("    quill {want:?}  no line for {text:?}")),
            }
            at = found.map_or(at + 1, |k| k + 1);
        }
        if misses.is_empty() {
            same += 1;
        } else {
            wrong += misses.len();
            println!("DIFFERENT {docx}");
            for m in misses.iter().take(5) {
                println!("{m}");
            }
        }
    }
    println!(
        "files {files}, all numbers the same in {same}; {checked} numbers checked, {wrong} differ"
    );
}

#[test]
fn formats_without_lists_get_the_numbers_as_text() {
    use quill_core::numbering::ListRef;
    let mut doc = text::from_plain_text("One\nTwo");
    let id = doc.styles.numbering.add_standard(false).unwrap();
    for p in &mut doc.main.paras {
        p.pap.list = Some(ListRef { list: id, level: 0 });
    }
    // RTF, ODT, HTML and Markdown keep lists as lists (see their tests).
    let plain = quill_core::text::to_plain_text(&doc.with_list_numbers_as_text(), "\n");
    assert_eq!(plain.trim_end(), "1.\tOne\n2.\tTwo");
    // The document itself keeps its list.
    assert!(doc.main.paras[0].pap.list.is_some());
    assert_eq!(doc.main.paras[0].text, "One");
}

#[test]
fn automatic_spacing_survives_docx_rtf_and_qwp() {
    let mut doc = text::from_plain_text("Auto\nChanged\nSet");
    doc.format_paras(StoryId::Main, 0, 1, |p| {
        p.set_auto_before(true);
        p.set_auto_after(true);
    });
    // Spacing changed after it was automatic is a set value from then on.
    doc.format_paras(StoryId::Main, 1, 1, |p| p.before = 120);
    doc.format_paras(StoryId::Main, 2, 2, |p| {
        p.before = quill_core::props::AUTO_SPACING
    });
    let spacing = |d: &Document| -> Vec<_> {
        d.main
            .paras
            .iter()
            .map(|p| (p.pap.before, p.pap.auto_before(), p.pap.auto_after()))
            .collect()
    };
    let expected = [(280, true, true), (120, false, true), (280, false, false)];
    assert_eq!(spacing(&doc), expected);
    let docx = super::docx::read(&super::docx::write(&doc, 0)).unwrap();
    let rtf = super::rtf::read(&super::rtf::write(&doc)).unwrap();
    let qwp = native::read(&native::write(&doc, 0)).unwrap();
    for (format, back) in [("docx", docx), ("rtf", rtf), ("qwp", qwp)] {
        assert_eq!(spacing(&back), expected, "{format}");
    }
    // Word writes the value after \sbauto, which must not end it.
    let rtf = br"{\rtf1\ansi\pard\sbauto1\sb100\saauto1\sa100 One\par}";
    let doc = super::rtf::read(rtf).unwrap();
    assert!(doc.main.paras[0].pap.auto_before() && doc.main.paras[0].pap.auto_after());
}

/// A document with two sources, a citation of each, and a bibliography.
fn cited_document() -> Document {
    use quill_core::sources::{
        BibliographyOptions, Citation, CitationEntry, Name, Source, SourceKind,
    };
    let mut doc = quill_core::text::from_plain_text("As shown ");
    doc.add_source(Source {
        tag: "smith20".into(),
        kind: SourceKind::JournalArticle,
        authors: vec![
            Name::Person {
                last: "Smith".into(),
                first: "Jane".into(),
                middle: "Ann".into(),
            },
            Name::Org("Acme Labs".into()),
        ],
        editors: vec![Name::person("Park", "Sam")],
        title: "On writing".into(),
        container: "Journal of Prose".into(),
        volume: "12".into(),
        issue: "3".into(),
        pages: "45-67".into(),
        year: "2020".into(),
        doi: "10.1000/xyz".into(),
        ..Source::default()
    })
    .unwrap();
    doc.add_source(Source {
        authors: vec![Name::person("Zed", "Al")],
        title: "Home page".into(),
        ..Source::new("zed", SourceKind::Website)
    })
    .unwrap();
    let chp = doc.main.paras[0].chp_at(0);
    let mut entry = CitationEntry::new("smith20");
    entry.pages = "5".into();
    entry.prefix = "see".into();
    entry.no_title = true;
    doc.insert_citation(
        quill_core::Position::new(0, 9),
        chp,
        Citation {
            entries: vec![entry, CitationEntry::new("zed")],
        },
    )
    .unwrap();
    doc.make_bibliography(BibliographyOptions {
        title: String::new(),
        cited_only: false,
    });
    doc
}

#[test]
fn sources_citations_and_bibliography_survive_a_qwp_round_trip() {
    let doc = cited_document();
    let back = native::read(&native::write(&doc, 0)).unwrap();
    assert_eq!(native_loss(&doc, &back), None);
    assert_eq!(back.sources, doc.sources);
    assert_eq!(back.citations, doc.citations);
    assert_eq!(back.props.bibliography, doc.props.bibliography);
    assert_eq!(back.citation_labels(), doc.citation_labels());
    assert!(back.existing_bibliography().is_some());
}

#[test]
fn a_qwp_does_not_keep_citations_no_text_names() {
    let mut doc = cited_document();
    let id = doc.citation_ids()[0];
    let n = doc.main.paras[0]
        .text
        .find(quill_core::para::chars::CITATION)
        .unwrap();
    doc.delete(
        quill_core::StoryId::Main,
        quill_core::Position::new(0, n),
        quill_core::Position::new(0, n + quill_core::para::chars::CITATION.len_utf8()),
    );
    assert!(doc.citation(id).is_some(), "kept in memory for Undo");
    let back = native::read(&native::write(&doc, 0)).unwrap();
    assert!(back.citations.is_empty());
    assert_eq!(native_loss(&doc, &back), None);
}

#[test]
fn a_damaged_or_oversized_source_list_is_repaired() {
    use quill_core::limits::*;
    use quill_core::sources::{Source, SourceKind};
    let mut doc = Document::new();
    doc.sources = (0..MAX_SOURCES + 10)
        .map(|i| Source::new(&format!("s{i}"), SourceKind::Misc))
        .collect();
    doc.sources[3].title = "x".repeat(MAX_SOURCE_FIELD * 2);
    let back = native::read(&native::write(&doc, 0)).unwrap();
    assert_eq!(back.sources.len(), MAX_SOURCES);
    assert_eq!(back.sources[3].title.chars().count(), MAX_SOURCE_FIELD);
}

#[test]
fn other_formats_save_the_text_a_citation_shows() {
    let dir = std::env::temp_dir().join(format!("quill-cite-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let doc = cited_document();
    let shown = doc.citation_labels().into_values().next().unwrap();
    assert!(shown.starts_with("(see Smith"), "{shown}");
    for (name, format) in [
        ("a.rtf", Format::Rtf),
        ("a.html", Format::Html),
        ("a.md", Format::Markdown),
        ("a.txt", Format::Text),
    ] {
        let path = dir.join(name);
        save(&doc, &path, format).unwrap_or_else(|e| panic!("{name}: {e}"));
        let text = if format == Format::Markdown {
            std::fs::read_to_string(&path).unwrap()
        } else {
            let back = load(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
            quill_core::text::to_plain_text(&back, "\n")
        };
        assert!(
            text.contains("As shown (see Smith"),
            "{name} lost the citation: {text:?}"
        );
        assert!(
            !text.contains(quill_core::para::chars::CITATION),
            "{name} wrote the citation mark"
        );
        assert!(text.contains("On writing"), "{name} lost the bibliography");
    }
    // .odt does too.
    let path = dir.join("a.odt");
    save(&doc, &path, Format::Odt).unwrap();
    let back = load(&path).unwrap();
    assert!(back.has_citations());
    // .docx keeps the citation as one, with the same text.
    let path = dir.join("a.docx");
    save(&doc, &path, Format::Docx).unwrap();
    let back = load(&path).unwrap();
    assert!(back.has_citations());
    assert!(
        back.citation_labels()
            .into_values()
            .next()
            .unwrap()
            .starts_with("(see Smith")
    );
    std::fs::remove_dir_all(&dir).ok();
}

fn docx_part(bytes: &[u8], name: &str) -> Option<String> {
    let z = crate::zip::Archive::open(bytes).unwrap();
    z.read(name)
        .unwrap()
        .map(|b| String::from_utf8_lossy(&b).into_owned())
}

#[test]
fn docx_keeps_sources_citations_and_the_bibliography() {
    let doc = cited_document();
    let bytes = docx::write(&doc, 0);
    // The parts Word looks for.
    let item = docx_part(&bytes, "customXml/item1.xml").expect("sources part");
    assert!(item.contains("<b:Tag>smith20</b:Tag>") && item.contains("StyleName=\"APA\""));
    assert!(docx_part(&bytes, "customXml/itemProps1.xml").is_some());
    assert!(docx_part(&bytes, "customXml/_rels/item1.xml.rels").is_some());
    let types = docx_part(&bytes, "[Content_Types].xml").unwrap();
    assert!(types.contains("/customXml/itemProps1.xml"));
    let rels = docx_part(&bytes, "word/_rels/document.xml.rels").unwrap();
    assert!(rels.contains("relationships/customXml\" Target=\"../customXml/item1.xml\""));
    let body = docx_part(&bytes, "word/document.xml").unwrap();
    assert!(body.contains("<w:citation/>"));
    assert!(body.contains("CITATION smith20 \\p 5 \\f see \\t \\m zed \\l 1033"));
    assert!(body.contains("<w:bibliography/>") && body.contains("BIBLIOGRAPHY"));
    assert!(body.contains(r#"<w:docPartGallery w:val="Bibliographies"/>"#));

    let back = docx::read(&bytes).unwrap();
    // Word's name lists hold people only, so an organization listed among
    // people comes back as a name with only a family name, which every
    // style shows the same way.
    let mut expected = doc.sources.clone();
    for s in &mut expected {
        for n in &mut s.authors {
            if let quill_core::sources::Name::Org(o) = n {
                *n = quill_core::sources::Name::person(o, "");
            }
        }
    }
    assert_eq!(back.sources, expected);
    assert_eq!(back.props.citation_style, doc.props.citation_style);
    assert_eq!(back.props.bibliography, doc.props.bibliography);
    let ids = |d: &Document| d.citation_ids();
    assert_eq!(ids(&back).len(), 1);
    assert_eq!(
        back.citation(ids(&back)[0]),
        doc.citation(ids(&doc)[0]),
        "the pages, prefix, no-title flag and second source"
    );
    assert_eq!(
        back.citation_labels().into_values().collect::<Vec<_>>(),
        doc.citation_labels().into_values().collect::<Vec<_>>()
    );
    // The bibliography is still one Quill can make again, and the text of
    // the document is the same.
    assert_eq!(back.existing_bibliography(), doc.existing_bibliography());
    let text = |d: &Document| {
        d.main
            .paras
            .iter()
            .map(|p| p.text.clone())
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(text(&back), text(&doc));
    // And writing it again gives the same file.
    let again = docx::write(&back, 0);
    for part in [
        "word/document.xml",
        "customXml/item1.xml",
        "word/styles.xml",
        "[Content_Types].xml",
        "word/_rels/document.xml.rels",
    ] {
        assert_eq!(
            docx_part(&again, part),
            docx_part(&bytes, part),
            "{part} differs after a round trip"
        );
    }
}

#[test]
fn docx_without_sources_has_no_sources_part() {
    let doc = quill_core::text::from_plain_text("Plain");
    let bytes = docx::write(&doc, 0);
    assert!(docx_part(&bytes, "customXml/item1.xml").is_none());
    assert!(
        !docx_part(&bytes, "[Content_Types].xml")
            .unwrap()
            .contains("customXml")
    );
}

#[test]
fn a_citation_whose_source_is_gone_is_saved_as_its_text() {
    let mut doc = cited_document();
    doc.remove_source("smith20");
    doc.remove_source("zed");
    let bytes = docx::write(&doc, 0);
    let body = docx_part(&bytes, "word/document.xml").unwrap();
    assert!(!body.contains("CITATION"), "no field for a missing source");
    assert!(docx_part(&bytes, "customXml/item1.xml").is_none());
    let back = docx::read(&bytes).unwrap();
    let text = quill_core::text::to_plain_text(&back, "\n");
    assert!(
        text.contains("(smith20?; zed?)") || text.contains("smith20?"),
        "{text}"
    );
}

/// A body as Word wrote it: a citation, then a bibliography with Word's own
/// APA 6 text, and Word's sources part.
fn word_bibliography_file(style: &str) -> Vec<u8> {
    let sources = format!(
        r#"<b:Sources SelectedStyle="\{style}.XSL" StyleName="{style}" Version="6" xmlns:b="http://schemas.openxmlformats.org/officeDocument/2006/bibliography" xmlns="http://schemas.openxmlformats.org/officeDocument/2006/bibliography"><b:Source><b:Tag>Kra06</b:Tag><b:SourceType>Book</b:SourceType><b:Guid>{{631296E5-9735-4131-8E10-4ADCD634B588}}</b:Guid><b:Author><b:Author><b:NameList><b:Person><b:Last>Kramer</b:Last><b:First>James</b:First><b:Middle>D</b:Middle></b:Person><b:Person><b:Last>Chen</b:Last><b:First>Jackey</b:First></b:Person></b:NameList></b:Author></b:Author><b:Title>How to Write Bibliographies</b:Title><b:Year>2006</b:Year><b:City>Chicago</b:City><b:Publisher>Adventure Works Press</b:Publisher><b:RefOrder>1</b:RefOrder></b:Source><b:Source><b:Tag>Joh95</b:Tag><b:SourceType>Report</b:SourceType><b:Title>Suburbs</b:Title><b:Year>1995</b:Year><b:City>Paris</b:City><b:Publisher>McNose</b:Publisher><b:Author><b:Author><b:NameList><b:Person><b:Last>John</b:Last><b:First>Billie</b:First></b:Person></b:NameList></b:Author></b:Author><b:RefOrder>2</b:RefOrder></b:Source></b:Sources>"#
    );
    let body = r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t xml:space="preserve">The research </w:t></w:r><w:sdt><w:sdtPr><w:id w:val="-1742860930"/><w:citation/></w:sdtPr><w:sdtEndPr/><w:sdtContent><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> CITATION Kra06 \p 12 \l 1033 </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:rPr><w:noProof/></w:rPr><w:t>(Word's own text)</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:sdtContent></w:sdt><w:r><w:t xml:space="preserve"> and </w:t></w:r><w:sdt><w:sdtPr><w:id w:val="5"/><w:citation/></w:sdtPr><w:sdtEndPr/><w:sdtContent><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> CITATION Nope99 \l 1033 </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>(Nobody, 1999)</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:sdtContent></w:sdt><w:r><w:t>.</w:t></w:r></w:p><w:sdt><w:sdtPr><w:id w:val="-1310472653"/><w:docPartObj><w:docPartGallery w:val="Bibliographies"/><w:docPartUnique/></w:docPartObj></w:sdtPr><w:sdtContent><w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Bibliography</w:t></w:r></w:p><w:sdt><w:sdtPr><w:id w:val="111145805"/><w:bibliography/></w:sdtPr><w:sdtContent><w:p><w:pPr><w:pStyle w:val="Bibliography"/></w:pPr><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> BIBLIOGRAPHY </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t xml:space="preserve">John, B. (1995). </w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t>Suburbs.</w:t></w:r><w:r><w:t xml:space="preserve"> Paris: McNose.</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="Bibliography"/></w:pPr><w:r><w:t>Kramer, J. D., &amp; Chen, J. (2006). How to Write Bibliographies. Chicago: Adventure Works Press.</w:t></w:r></w:p><w:p><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p></w:sdtContent></w:sdt></w:sdtContent></w:sdt><w:p/></w:body></w:document>"#;
    let styles = r#"<?xml version="1.0" encoding="UTF-8"?><w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="Bibliography"><w:name w:val="Bibliography"/><w:basedOn w:val="Normal"/></w:style></w:styles>"#;
    let mut z = crate::zip::Writer::new(0);
    z.add("word/document.xml", body.as_bytes());
    z.add("word/styles.xml", styles.as_bytes());
    z.add("customXml/item1.xml", sources.as_bytes());
    z.finish()
}

#[test]
fn a_word_bibliography_becomes_live_and_keeps_word_s_text_until_updated() {
    let doc = docx::read(&word_bibliography_file("APA")).unwrap();
    assert_eq!(doc.sources.len(), 2);
    assert_eq!(doc.sources[0].kind, quill_core::sources::SourceKind::Book);
    // The citation whose source is there is a citation, and the page is kept.
    let ids = doc.citation_ids();
    assert_eq!(ids.len(), 1);
    let c = doc.citation(ids[0]).unwrap();
    assert_eq!(
        (c.entries[0].tag.as_str(), c.entries[0].pages.as_str()),
        ("Kra06", "12")
    );
    assert_eq!(
        doc.citation_labels()[&ids[0]],
        "(Kramer & Chen, 2006, p. 12)"
    );
    let text = quill_core::text::to_plain_text(&doc, "\n");
    // The one naming a source that is not there keeps Word's text.
    assert!(text.contains("(Nobody, 1999)"), "{text}");
    assert!(!text.contains("Word's own text"), "{text}");
    // The bibliography is Word's, untouched, but can be updated.
    assert!(text.contains("Paris: McNose."), "{text}");
    let o = doc.props.bibliography.clone().unwrap();
    assert_eq!((o.title.as_str(), o.cited_only), ("Bibliography", false));
    let range = doc.existing_bibliography().expect("a bibliography");
    assert_eq!(doc.main.paras[range.start - 1].text, "Bibliography");
    assert_eq!(range.len(), 2, "the two entries");
    let mut doc = doc;
    assert!(doc.update_bibliography().is_some());
    let text = quill_core::text::to_plain_text(&doc, "\n");
    assert!(text.contains("John, B. (1995). Suburbs. McNose."), "{text}");
    assert_eq!(text.matches("Bibliography").count(), 1, "one heading");
}

/// Word can also write the bibliography as a bare BIBLIOGRAPHY field, with
/// no content control round it. Its entries are still the live
/// bibliography, though their text is Word's and not Quill's, and a .docx
/// save keeps the field.
#[test]
fn a_bare_word_bibliography_field_stays_live_through_a_docx_save() {
    let file = word_bibliography_file("APA");
    let package = crate::zip::Archive::open(&file).unwrap();
    let part = |name| package.read(name).unwrap().unwrap();
    let body = String::from_utf8(part("word/document.xml"))
        .unwrap()
        .replace(
            r#"<w:sdt><w:sdtPr><w:id w:val="-1310472653"/><w:docPartObj><w:docPartGallery w:val="Bibliographies"/><w:docPartUnique/></w:docPartObj></w:sdtPr><w:sdtContent>"#,
            "",
        )
        .replace(
            r#"<w:sdt><w:sdtPr><w:id w:val="111145805"/><w:bibliography/></w:sdtPr><w:sdtContent>"#,
            "",
        )
        .replace("</w:sdtContent></w:sdt></w:sdtContent></w:sdt>", "");
    assert!(!body.contains("<w:bibliography/>"));
    let mut z = crate::zip::Writer::new(0);
    z.add("word/document.xml", body.as_bytes());
    for name in ["word/styles.xml", "customXml/item1.xml"] {
        z.add(name, &part(name));
    }
    let doc = docx::read(&z.finish()).unwrap();
    assert!(doc.props.bibliography.is_some());
    let range = doc.existing_bibliography().expect("a bibliography");
    assert_eq!(range.len(), 2, "the two entries");
    let back = docx::read(&docx::write(&doc, 0)).unwrap();
    assert_eq!(back.props.bibliography, doc.props.bibliography);
    assert_eq!(back.existing_bibliography(), Some(range));
}

#[test]
fn another_citation_style_is_left_as_word_stored_it() {
    let doc = docx::read(&word_bibliography_file("ISO690")).unwrap();
    assert!(doc.sources.is_empty());
    assert!(!doc.has_citations());
    let text = quill_core::text::to_plain_text(&doc, "\n");
    assert!(text.contains("(Word's own text)"), "{text}");
    assert!(doc.props.bibliography.is_none());
}

#[test]
fn bibliography_update_preserves_custom_heading_and_following_text_after_reopening() {
    let mut doc = cited_document();
    let range = doc.existing_bibliography().unwrap();
    let mut heading = doc.main.paras[0].slice(0, 0);
    heading.insert(0, "My references", heading.mark_chp);
    doc.main.paras.insert(range.start, heading);
    let entry_style = doc.main.paras[range.start + 1].pap.style;
    let after = doc.main.paras.last_mut().unwrap();
    after.pap.style = entry_style;
    after.insert(0, "Keep this after the bibliography", after.mark_chp);

    for (format, back) in [
        ("QWP", native::read(&native::write(&doc, 0)).unwrap()),
        ("DOCX", docx::read(&docx::write(&doc, 0)).unwrap()),
        ("ODT", odt_read::read(&odt::write(&doc, 0)).unwrap()),
    ] {
        let mut back = back;
        let entries = back.existing_bibliography().unwrap();
        assert_eq!(entries, range.start + 1..range.end + 1, "{format}");
        assert_eq!(back.main.paras[entries.start - 1].text, "My references");
        assert_eq!(back.update_bibliography(), Some(entries.start), "{format}");
        assert_eq!(back.main.paras[entries.start - 1].text, "My references");
        assert_eq!(
            back.main.paras.last().unwrap().text,
            "Keep this after the bibliography"
        );
    }
}

#[test]
fn odt_keeps_citations_their_sources_and_the_bibliography() {
    let mut doc = cited_document();
    let id = doc.citation_ids()[0];
    let mut citation = doc.citation(id).unwrap().clone();
    citation.entries[1].pages = "13-15".into();
    citation.entries[1].suffix = "appendix".into();
    assert!(doc.set_citation(id, citation));

    let bytes = odt::write(&doc, 0);
    let content = {
        let z = crate::zip::Archive::open(&bytes).unwrap();
        String::from_utf8(z.read("content.xml").unwrap().unwrap()).unwrap()
    };
    assert!(content.contains("<text:bibliography-mark"));
    assert!(content.contains(r#"text:identifier="smith20""#));
    assert!(content.contains(r#"text:bibliography-type="article""#));
    assert!(content.contains(r#"qref:cite-pages="5""#));
    assert!(content.contains("<text:bibliography "));
    assert!(!content.contains("<text:index-title "));

    let back = odt_read::read(&bytes).unwrap();
    // Every source here is cited, so every one is in the file.
    assert_eq!(back.sources, doc.sources);
    let ids = |d: &Document| d.citation_ids();
    assert_eq!(ids(&back).len(), 1);
    assert_eq!(
        back.citation(ids(&back)[0]),
        doc.citation(ids(&doc)[0]),
        "the pages, prefix, no-title flag and second source"
    );
    assert_eq!(
        back.citation_labels().into_values().collect::<Vec<_>>(),
        doc.citation_labels().into_values().collect::<Vec<_>>()
    );
    assert_eq!(back.props.bibliography, doc.props.bibliography);
    assert_eq!(back.existing_bibliography(), doc.existing_bibliography());
    let text = |d: &Document| {
        d.main
            .paras
            .iter()
            .map(|p| p.text.clone())
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(text(&back), text(&doc));
    assert_eq!(odt::write(&back, 0), bytes);
}

#[test]
fn odt_keeps_uncited_sources_alongside_bibliography_marks() {
    use quill_core::sources::{Name, Source, SourceKind};

    let mut doc = cited_document();
    let mut source = Source::new("unused", SourceKind::Misc);
    source.authors.push(Name::Person {
        last: "Doe".into(),
        first: String::new(),
        middle: String::new(),
    });
    source.title = "A < B & C".into();
    source.day = "12".into();
    source.accessed = "2026-12-03".into();
    doc.add_source(source.clone()).unwrap();
    let back = odt_read::read(&odt::write(&doc, 0)).unwrap();
    assert_eq!(back.source("unused"), Some(&source));
    assert_eq!(back.source("smith20"), doc.source("smith20"));
    assert_eq!(back.citation_ids().len(), 1);
}

/// A body as LibreOffice writes one: a mark showing its identifier, and a
/// bibliography index with its own templates and title.
fn libreoffice_bibliography_file() -> Vec<u8> {
    let content = r#"<?xml version="1.0" encoding="UTF-8"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><office:body><office:text><text:p>Seen in <text:bibliography-mark text:identifier="ABC" text:bibliography-type="article" text:author="Author1" text:title="Title1" text:year="2017">[ABC]</text:bibliography-mark> and <text:bibliography-mark text:title="No identifier">[?]</text:bibliography-mark> and again <text:bibliography-mark text:identifier="ABC" text:bibliography-type="article" text:author="Author1" text:title="Title1" text:year="2017">[ABC]</text:bibliography-mark>.</text:p><text:bibliography text:name="Bibliography1"><text:bibliography-source><text:index-title-template text:style-name="Bibliography_20_Heading">Bibliography</text:index-title-template><text:bibliography-entry-template text:bibliography-type="article" text:style-name="Bibliography_20_1"><text:index-entry-bibliography text:bibliography-data-field="identifier"/></text:bibliography-entry-template></text:bibliography-source><text:index-body><text:index-title text:name="Bibliography1_Head"><text:p text:style-name="Bibliography_20_Heading">Bibliography</text:p></text:index-title><text:p text:style-name="Bibliography_20_1">[ABC] Author1, Title1, 2017</text:p></text:index-body></text:bibliography><text:p>After.</text:p></office:text></office:body></office:document-content>"#;
    let mut z = crate::zip::Writer::new(0);
    z.add("content.xml", content.as_bytes());
    z.finish()
}

#[test]
fn a_libreoffice_bibliography_becomes_live_and_can_be_updated() {
    let mut doc = odt_read::read(&libreoffice_bibliography_file()).unwrap();
    assert_eq!(doc.sources.len(), 1, "the same identifier is one source");
    let ids = doc.citation_ids();
    assert_eq!(ids.len(), 2, "the mark with no identifier is not one");
    let labels = doc.citation_labels();
    assert_eq!(labels[&ids[0]], "(Author1, 2017)");
    let text = quill_core::text::to_plain_text(&doc, "\n");
    // The mark with no identifier keeps the text it shows.
    assert!(text.contains("[?]"), "{text}");
    assert!(text.contains("[ABC] Author1, Title1, 2017"), "{text}");
    let o = doc.props.bibliography.clone().unwrap();
    assert_eq!((o.title.as_str(), o.cited_only), ("Bibliography", true));
    let range = doc.existing_bibliography().unwrap();
    assert_eq!(range.len(), 1);
    assert!(doc.update_bibliography().is_some());
    let text = quill_core::text::to_plain_text(&doc, "\n");
    assert!(text.contains("Author1. (2017). Title1."), "{text}");
    assert!(text.contains("After."), "text after it stays");
    assert_eq!(text.matches("Bibliography").count(), 1);
}

#[test]
fn reference_files_are_imported_by_content_and_sources_exported() {
    let dir = std::env::temp_dir().join(format!("quill-refs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // BibTeX with a wrong extension, RIS with a .txt one, and RIS by extension.
    let bib = dir.join("a.txt");
    std::fs::write(
        &bib,
        "@book{k1, author={Smith, Jane}, title={One}, year={2020}}",
    )
    .unwrap();
    let got = import_sources(&bib).unwrap();
    assert_eq!(got.sources.len(), 1);
    let ris = dir.join("b.txt");
    std::fs::write(&ris, "TY  - BOOK\nAU  - Lee, Bo\nTI  - Two\nER  -\n").unwrap();
    assert_eq!(import_sources(&ris).unwrap().sources[0].title, "Two");
    let empty = dir.join("c.bib");
    std::fs::write(&empty, "nothing here").unwrap();
    assert!(
        import_sources(&empty)
            .unwrap_err()
            .contains("no BibTeX or RIS")
    );
    assert!(import_sources(&dir.join("missing.bib")).is_err());
    // Export, and read it back.
    let out = dir.join("out.bib");
    save_bibtex(&cited_document().sources, &out).unwrap();
    let back = import_sources(&out).unwrap();
    assert_eq!(back.skipped, 0);
    assert_eq!(back.sources.len(), 2);
    assert_eq!(back.sources[0].tag, "smith20");
    assert_eq!(back.sources[0].container, "Journal of Prose");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_word_file_in_mla_reads_as_mla_and_every_style_survives_docx_odt_and_qwp() {
    let doc = docx::read(&word_bibliography_file("MLA")).unwrap();
    assert_eq!(
        doc.props.citation_style,
        quill_core::bibstyle::BibStyle::Mla
    );
    let ids = doc.citation_ids();
    assert_eq!(doc.citation_labels()[&ids[0]], "(Kramer and Chen 12)");
    for style in quill_core::bibstyle::BibStyle::ALL {
        let mut doc = cited_document();
        doc.props.citation_style = style;
        doc.update_bibliography();
        let shown = doc.citation_labels();
        for (name, back) in [
            ("docx", docx::read(&docx::write(&doc, 0)).unwrap()),
            ("odt", odt_read::read(&odt::write(&doc, 0)).unwrap()),
            ("qwp", native::read(&native::write(&doc, 0)).unwrap()),
        ] {
            assert_eq!(back.props.citation_style, style, "{name} {style:?}");
            assert_eq!(
                back.citation_labels().into_values().collect::<Vec<_>>(),
                shown.clone().into_values().collect::<Vec<_>>(),
                "{name} {style:?}"
            );
        }
    }
}

#[test]
fn paragraph_styles_keep_shared_outline_numbering_in_qwp_and_docx() {
    use quill_core::numbering::{ListDefinition, ListKind, ListRef};
    use quill_core::{Position, StoryId};

    let mut doc = quill_core::text::from_plain_text("One\nSubheading\nTwo\nNew subheading");
    let first = doc.add_style("Step", 0, None, Default::default(), Default::default());
    let child = doc.add_style("Substep", 0, None, Default::default(), Default::default());
    let mut definition = ListDefinition::standard(false);
    definition.kind = ListKind::Multilevel;
    definition.levels[1].format = "decimal".into();
    definition.levels[1].text = "%1.%2.".into();
    definition.levels[1].style = Some(child);
    let list = doc.add_style_list(definition, first, 0).unwrap();
    for (style, level) in [(first, 0), (child, 1)] {
        let mut pap = doc.styles.get(style).pap.clone();
        let reference = ListRef { level, ..list };
        pap.list = Some(reference);
        let format = doc.list_level(reference).unwrap();
        pap.left = format.left;
        pap.first = -format.hanging;
        doc.redefine_style(style, pap, Default::default());
    }
    doc.apply_style(StoryId::Main, 0, 0, first);
    doc.apply_style(StoryId::Main, 1, 1, child);
    doc.apply_style(StoryId::Main, 2, 2, first);
    for (name, mut reopened) in [
        ("QWP", native::read(&native::write(&doc, 0)).unwrap()),
        ("DOCX", docx::read(&docx::write(&doc, 0)).unwrap()),
    ] {
        let child = reopened.styles.find("Substep").unwrap();
        reopened.apply_style(StoryId::Main, 3, 3, child);
        assert_eq!(
            numbered_paragraphs(&reopened),
            ["1.|One", "1.1.|Subheading", "2.|Two", "2.1.|New subheading",],
            "{name}"
        );
        let stop = reopened.main.paras[3].len();
        reopened.split_paragraph(StoryId::Main, Position::new(3, stop));
        assert_eq!(
            reopened.main.paras[4].pap.list,
            reopened.styles.get(child).pap.list
        );
    }
}

#[test]
fn a_qwp_keeps_lists_and_citations_together() {
    // Lists and citations came from two lines of work that each took the
    // same .qwp tags at first; a document with both must read back whole.
    let mut doc = cited_document();
    let chp = doc.main.paras[0].chp_at(0);
    let pap = doc.main.paras[0].pap.clone();
    let list = doc.styles.numbering.add_standard(false).unwrap();
    let mut item = quill_core::para::Paragraph::with_text("Item", chp, pap);
    item.pap.list = Some(quill_core::numbering::ListRef { list, level: 0 });
    doc.main.paras.insert(0, item);
    let back = native::read(&native::write(&doc, 0)).unwrap();
    assert_eq!(native_loss(&doc, &back), None);
    assert_eq!(back.main.paras[0].pap.list, doc.main.paras[0].pap.list);
    assert_eq!(back.styles.numbering, doc.styles.numbering);
    assert_eq!(back.sources, doc.sources);
    assert_eq!(back.citations, doc.citations);
}

#[test]
fn a_large_photo_saves_to_qwp_and_reopens_unchanged() {
    // A 2000 x 1333 JPEG at 72 dpi is 27.8 inches wide, past what a file
    // holds, so a new picture must already be within bounds or the save's
    // read-back check refuses it.
    let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xC0, 0, 17, 8];
    jpeg.extend_from_slice(&1333u16.to_be_bytes());
    jpeg.extend_from_slice(&2000u16.to_be_bytes());
    jpeg.extend_from_slice(&[3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1, 0xFF, 0xD9]);
    let picture = quill_core::Picture::from_bytes(jpeg).expect("a JPEG header is enough");
    let mut doc = quill_core::text::from_plain_text("Before\nAfter");
    let chp = doc.main.paras[0].chp_at(0);
    doc.insert_picture(
        quill_core::StoryId::Main,
        quill_core::Position::new(0, 0),
        picture,
        chp,
    );
    let dir = std::env::temp_dir().join(format!("quill-bigpic-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("big.qwp");
    save(&doc, &path, Format::Quill).expect("a large photo must save as .qwp");
    let (back, _) = load_reported(&path, true).unwrap();
    assert!(back.objects == doc.compact_for_save().objects);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A .qwt is a .qwp marked as a template; only a .qwt is marked, so saving
/// the copy a template opened as, as .qwp, makes an ordinary document.
#[test]
fn a_template_is_a_marked_qwp_and_only_a_qwt_is_marked() {
    let dir = std::env::temp_dir().join(format!("quill-template-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let doc = quill_core::text::from_plain_text("Dear");
    let template = dir.join("Letter.qwt");
    assert_eq!(Format::from_path(&template), Some(Format::Template));
    save_checked(&doc, &template, Format::Template).unwrap();
    let opened = load(&template).unwrap();
    assert!(opened.props.template);
    assert_eq!(opened.main.paras[0].text, "Dear");
    // The same bytes read as a template whatever the file is called.
    let renamed = dir.join("Letter copy.qwp");
    std::fs::copy(&template, &renamed).unwrap();
    assert!(load(&renamed).unwrap().props.template);
    // Saved as .qwp, the copy is a document.
    let document = dir.join("Letter to Ann.qwp");
    save_checked(&opened, &document, Format::Quill).unwrap();
    assert!(!load(&document).unwrap().props.template);
    // Save Anyway keeps a .qwt a template.
    let back = save_anyway(&doc, &template).unwrap();
    assert!(back.props.template);
    assert!(load(&template).unwrap().props.template);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_docx_names_no_note_or_comment_it_does_not_write() {
    // Word refuses a file whose text refers to a footnote or comment that
    // footnotes.xml or comments.xml leaves out, so a reference with no
    // text behind it is written with an empty one.
    use quill_core::{CharProps, para::chars};
    let mut doc = quill_core::text::from_plain_text("ab");
    let p = &mut doc.main.paras[0];
    let note = CharProps {
        object: 7,
        ..p.chp_of_char(0)
    };
    let comment = CharProps { object: 9, ..note };
    p.insert(1, &chars::FOOTNOTE.to_string(), note);
    p.insert(p.len(), &chars::ANNOTATION.to_string(), comment);
    let bytes = docx::write(&doc, 0);
    let archive = zip::Archive::open(&bytes).unwrap();
    let part = |name: &str| String::from_utf8(archive.read(name).unwrap().unwrap()).unwrap();
    assert!(part("word/document.xml").contains(r#"<w:footnoteReference w:id="7"/>"#));
    assert!(
        part("word/footnotes.xml").contains(r#"<w:footnote w:id="7"><w:p></w:p></w:footnote>"#)
    );
    assert!(part("word/document.xml").contains(r#"<w:commentReference w:id="9"/>"#));
    assert!(part("word/comments.xml").contains(r#"<w:comment w:id="9""#));
    assert!(docx::read(&bytes).is_ok());
}
