//! Word's formatting settings that Quill has nothing for: kept when a .docx
//! is opened, edited and saved, and in a .qwp between.

use quill_core::props::{CharProps, Underline};
use quill_core::{Align, Document, Fragment, Position, Rgb, StoryId};
use quill_formats::docx::{read, write};
use quill_formats::{native, zip};

const HEAD: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math""#;

/// A .docx with these insides of its text, styles and settings.
fn package(body: &str, styles: &str, settings: &str) -> Vec<u8> {
    let mut z = zip::Writer::new(0);
    z.add("[Content_Types].xml", b"<Types/>");
    for (name, root, inside) in [
        ("document", "document", format!("<w:body>{body}</w:body>")),
        ("styles", "styles", styles.to_string()),
        ("settings", "settings", settings.to_string()),
    ] {
        let xml = format!("<w:{root} {HEAD}>{inside}</w:{root}>");
        z.add(&format!("word/{name}.xml"), xml.as_bytes());
    }
    z.finish()
}

fn part(doc: &Document, name: &str) -> String {
    let file = write(doc, 0);
    let z = zip::Archive::open(&file).unwrap();
    String::from_utf8(z.read(name).unwrap().unwrap()).unwrap()
}

fn text_of(doc: &Document) -> String {
    part(doc, "word/document.xml")
}

/// A paragraph of one run with these properties.
fn run(rpr: &str) -> String {
    format!("<w:p><w:r><w:rPr>{rpr}</w:rPr><w:t>text</w:t></w:r></w:p>")
}

fn open_run(rpr: &str) -> Document {
    read(&package(&run(rpr), "", "")).unwrap()
}

/// Change the look of all the text, as a person would.
fn change(doc: &mut Document, f: impl Fn(&mut CharProps)) {
    let end = doc.main.paras[0].len();
    let (a, b) = (Position::new(0, 0), Position::new(0, end));
    doc.format_chars(StoryId::Main, a, b, f);
}

/// That each of `settings` is in the saved file, and still is after the
/// document has been a .qwp and after a second trip through .docx.
#[track_caller]
fn keeps(doc: &Document, name: &str, settings: &[&str]) {
    let as_qwp = native::read(&native::write(doc, 0)).unwrap();
    let again = read(&write(doc, 0)).unwrap();
    for (how, doc) in [("saved", doc), (".qwp", &as_qwp), ("again", &again)] {
        let xml = part(doc, name);
        for setting in settings {
            assert!(xml.contains(setting), "{how}: no {setting} in {xml}");
        }
    }
    assert_eq!(part(&again, name), part(doc, name));
}

const RUN: [&str; 18] = [
    r#"<w:outline/>"#,
    r#"<w:emboss/>"#,
    r#"<w:noProof/>"#,
    r#"<w:snapToGrid w:val="0"/>"#,
    r#"<w:webHidden/>"#,
    r#"<w:w w:val="150"/>"#,
    r#"<w:kern w:val="28"/>"#,
    r#"<w:effect w:val="shimmer"/>"#,
    r#"<w:bdr w:val="single" w:sz="4" w:space="0" w:color="auto"/>"#,
    r#"<w:fitText w:val="1440"/>"#,
    r#"<w:rtl/>"#,
    r#"<w:em w:val="dot"/>"#,
    r#"<w:eastAsianLayout w:id="1" w:vert="1"/>"#,
    r#"<w:specVanish/>"#,
    r#"<w14:glow w14:rad="63500"><w14:srgbClr w14:val="FF0000"/></w14:glow>"#,
    r#"<w14:ligatures w14:val="standardContextual"/>"#,
    r#"<w14:numForm w14:val="oldStyle"/>"#,
    r#"<w14:stylisticSets><w14:styleSet w14:id="1"/></w14:stylisticSets>"#,
];

#[test]
fn text_keeps_each_setting() {
    for setting in RUN {
        keeps(&open_run(setting), "word/document.xml", &[setting]);
    }
    let all: String = RUN.concat();
    keeps(&open_run(&all), "word/document.xml", &RUN);
}

#[test]
fn text_keeps_its_languages_and_fonts_for_other_scripts() {
    let doc = open_run(concat!(
        r#"<w:rFonts w:ascii="Georgia" w:hAnsi="Arial" w:eastAsia="MS Mincho" w:cs="Tahoma" w:hint="eastAsia"/>"#,
        r#"<w:b/><w:iCs/><w:sz w:val="24"/><w:szCs w:val="30"/>"#,
        r#"<w:lang w:val="fr-FR" w:eastAsia="ja-JP" w:bidi="he-IL"/>"#
    ));
    let settings = [
        r#"w:ascii="Georgia""#,
        r#"w:hAnsi="Arial""#,
        r#"w:eastAsia="MS Mincho""#,
        r#"w:cs="Tahoma""#,
        r#"w:hint="eastAsia""#,
        r#"<w:b/><w:bCs w:val="0"/><w:iCs/>"#,
        r#"<w:sz w:val="24"/><w:szCs w:val="30"/>"#,
        r#"w:val="fr-FR""#,
        r#"w:eastAsia="ja-JP""#,
        r#"w:bidi="he-IL""#,
    ];
    keeps(&doc, "word/document.xml", &settings);
}

#[test]
fn a_size_or_font_changed_in_quill_is_for_every_script() {
    let mut doc = open_run(
        r#"<w:rFonts w:ascii="Georgia" w:hAnsi="Arial" w:cs="Tahoma"/><w:sz w:val="24"/><w:szCs w:val="30"/><w:kern w:val="28"/>"#,
    );
    let font = doc.font_id("Verdana");
    change(&mut doc, |c| (c.size, c.font) = (40, font));
    let xml = text_of(&doc);
    for setting in [
        r#"<w:sz w:val="40"/><w:szCs w:val="40"/>"#,
        r#"w:ascii="Verdana" w:hAnsi="Verdana" w:cs="Verdana""#,
        r#"<w:kern w:val="28"/>"#,
    ] {
        assert!(xml.contains(setting), "{setting}: {xml}");
    }
}

#[test]
fn a_special_underline_line_or_shading_lasts_until_it_is_changed() {
    let wavy = r#"<w:u w:val="wave" w:color="FF0000"/>"#;
    let striped = r#"<w:shd w:val="diagStripe" w:color="FF0000" w:fill="FFFF00"/>"#;
    let rpr = format!("<w:dstrike/>{wavy}{striped}");
    let doc = open_run(&rpr);
    let c = doc.main.paras[0].chp_of_char(0);
    assert_eq!((c.underline, c.strike), (Underline::Single, true));
    assert!(c.highlight.is_some());
    keeps(&doc, "word/document.xml", &["<w:dstrike/>", wavy, striped]);
    assert!(!text_of(&doc).contains("<w:strike"));

    // Bold leaves them alone.
    let mut bold = doc.clone();
    change(&mut bold, |c| c.bold = true);
    let xml = text_of(&bold);
    assert!(xml.contains(wavy) && xml.contains(striped) && xml.contains("<w:dstrike/>"));

    // One of Quill's own takes its place.
    let mut other = doc.clone();
    change(&mut other, |c| {
        c.underline = Underline::Double;
        c.strike = false;
        c.highlight = Some(Rgb(0x00FF00));
    });
    let xml = text_of(&other);
    assert!(xml.contains(r#"<w:u w:val="double"/>"#), "{xml}");
    assert!(!xml.contains("wave") && !xml.contains("Stripe") && !xml.contains("dstrike"));
    assert_eq!(
        read(&write(&other, 0)).unwrap().main.paras[0]
            .chp_of_char(0)
            .highlight,
        Some(Rgb(0x00FF00))
    );
}

const PARAGRAPH: [&str; 18] = [
    r#"<w:shd w:val="pct25" w:color="FF0000" w:fill="auto"/>"#,
    r#"<w:suppressAutoHyphens/>"#,
    r#"<w:kinsoku w:val="0"/>"#,
    r#"<w:wordWrap w:val="0"/>"#,
    r#"<w:overflowPunct w:val="0"/>"#,
    r#"<w:topLinePunct/>"#,
    r#"<w:autoSpaceDE w:val="0"/>"#,
    r#"<w:autoSpaceDN w:val="0"/>"#,
    r#"<w:bidi/>"#,
    r#"<w:adjustRightInd w:val="0"/>"#,
    r#"<w:snapToGrid w:val="0"/>"#,
    r#"<w:mirrorIndents/>"#,
    r#"<w:suppressOverlap/>"#,
    r#"<w:jc w:val="distribute"/>"#,
    r#"<w:textDirection w:val="tbRl"/>"#,
    r#"<w:textAlignment w:val="center"/>"#,
    r#"<w:textboxTightWrap w:val="allLines"/>"#,
    r#"<w:outlineLvl w:val="3"/>"#,
];

#[test]
fn a_paragraph_keeps_each_setting() {
    let open = |ppr: &str| {
        let body = format!("<w:p><w:pPr>{ppr}</w:pPr><w:r><w:t>text</w:t></w:r></w:p>");
        read(&package(&body, "", "")).unwrap()
    };
    for setting in PARAGRAPH {
        keeps(&open(setting), "word/document.xml", &[setting]);
    }
    // All together, in the order the format wants.
    let doc = open(&PARAGRAPH.concat());
    keeps(&doc, "word/document.xml", &[&PARAGRAPH.concat()]);

    let mut changed = doc.clone();
    changed.format_paras(StoryId::Main, 0, 0, |p| {
        p.align = Align::Center;
        p.shading_color = None;
    });
    let xml = text_of(&changed);
    assert!(xml.contains(r#"<w:jc w:val="center"/>"#) && !xml.contains("pct25"));
    assert!(xml.contains("<w:bidi/>"));
}

#[test]
fn a_style_gives_settings_and_text_can_take_them_off() {
    let styles = concat!(
        r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>"#,
        r#"<w:style w:type="paragraph" w:styleId="Quote"><w:name w:val="Quote"/><w:basedOn w:val="Normal"/>"#,
        r#"<w:uiPriority w:val="29"/><w:qFormat/><w:pPr><w:bidi/></w:pPr>"#,
        r#"<w:rPr><w:kern w:val="28"/><w:noProof/><w:u w:val="wave"/><w:lang w:val="fr-FR"/></w:rPr></w:style>"#
    );
    let body = concat!(
        r#"<w:p><w:pPr><w:pStyle w:val="Quote"/></w:pPr><w:r><w:t>as it is</w:t></w:r></w:p>"#,
        r#"<w:p><w:pPr><w:pStyle w:val="Quote"/><w:bidi w:val="0"/></w:pPr><w:r>"#,
        r#"<w:rPr><w:noProof w:val="0"/><w:kern w:val="0"/><w:u w:val="single"/><w:lang w:val="de-DE"/></w:rPr>"#,
        r#"<w:t>not</w:t></w:r></w:p>"#
    );
    let doc = read(&package(body, styles, "")).unwrap();
    keeps(
        &doc,
        "word/styles.xml",
        &[
            r#"<w:uiPriority w:val="29"/><w:qFormat/>"#,
            r#"<w:noProof/><w:kern w:val="28"/>"#,
            r#"<w:u w:val="wave"/>"#,
            r#"<w:lang w:val="fr-FR"/>"#,
            "<w:bidi/>",
        ],
    );
    let xml = text_of(&doc);
    // Text like its style says nothing of its own.
    assert!(
        xml.contains(r#"<w:r><w:t xml:space="preserve">as it is</w:t></w:r>"#),
        "{xml}"
    );
    keeps(
        &doc,
        "word/document.xml",
        &[
            r#"<w:bidi w:val="0"/>"#,
            r#"<w:noProof w:val="0"/><w:kern w:val="0"/>"#,
            r#"<w:u w:val="single"/>"#,
            r#"<w:lang w:val="de-DE"/>"#,
        ],
    );

    // Another style takes its own settings away, and leaves the text's.
    let mut doc = doc;
    doc.apply_style(StoryId::Main, 0, 1, 0);
    let xml = text_of(&doc);
    assert!(!xml.contains("w:kern") && !xml.contains("w:bidi"), "{xml}");
    assert!(xml.contains("de-DE") && !xml.contains("fr-FR"), "{xml}");
}

#[test]
fn a_character_style_with_a_font_for_other_scripts_only_keeps_it() {
    let styles = concat!(
        r#"<w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/>"#,
        r#"<w:rPr><w:rFonts w:cs="Tahoma"/><w:szCs w:val="30"/></w:rPr></w:style>"#
    );
    let run = |rpr| {
        format!(
            r#"<w:r><w:rPr><w:rStyle w:val="Hyperlink"/>{rpr}</w:rPr><w:t>text</w:t></w:r><w:r><w:t>, </w:t></w:r>"#
        )
    };
    let body = format!(
        "<w:p>{}{}{}</w:p>",
        run(r#"<w:rFonts w:ascii="Georgia" w:hAnsi="Georgia"/>"#),
        run(r#"<w:rFonts w:ascii="Verdana" w:hAnsi="Verdana" w:cs="Verdana"/>"#),
        run(r#"<w:sz w:val="40"/>"#),
    );
    let doc = read(&package(&body, styles, "")).unwrap();
    let style = r#"<w:rFonts w:cs="Tahoma"/><w:szCs w:val="30"/>"#;
    keeps(&doc, "word/styles.xml", &[style]);
    let georgia = r#"w:cs="Tahoma" w:ascii="Georgia" w:hAnsi="Georgia""#;
    let georgia_too = r#"w:ascii="Georgia" w:hAnsi="Georgia" w:cs="Tahoma""#;
    let xml = text_of(&doc);
    assert!(xml.contains(georgia) || xml.contains(georgia_too), "{xml}");
    keeps(
        &doc,
        "word/document.xml",
        &[
            r#"w:ascii="Verdana" w:hAnsi="Verdana" w:cs="Verdana""#,
            r#"<w:sz w:val="40"/><w:szCs w:val="30"/>"#,
        ],
    );
}

#[test]
fn a_heading_out_of_the_outline_stays_out() {
    let styles = r#"<w:style w:type="paragraph" w:styleId="H1"><w:name w:val="heading 1"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style>"#;
    let body = r#"<w:p><w:pPr><w:pStyle w:val="H1"/><w:outlineLvl w:val="9"/></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#;
    let doc = read(&package(body, styles, "")).unwrap();
    keeps(&doc, "word/document.xml", &[r#"<w:outlineLvl w:val="9"/>"#]);
    keeps(&doc, "word/styles.xml", &[r#"<w:outlineLvl w:val="0"/>"#]);
}

#[test]
fn a_table_keeps_its_settings() {
    let cell = r#"<w:noWrap/>"#;
    let body = format!(
        concat!(
            r#"<w:tbl><w:tblPr><w:bidiVisual/></w:tblPr><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid>"#,
            r#"<w:tr><w:trPr><w:hidden/></w:trPr><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/>"#,
            r#"<w:shd w:val="pct10" w:color="auto" w:fill="FFFFFF"/>{}<w:textDirection w:val="btLr"/><w:tcFitText/></w:tcPr>"#,
            r#"<w:p/></w:tc></w:tr></w:tbl><w:p/>"#
        ),
        cell
    );
    let doc = read(&package(&body, "", "")).unwrap();
    keeps(
        &doc,
        "word/document.xml",
        &[
            "<w:bidiVisual/>",
            "<w:hidden/>",
            r#"<w:shd w:val="pct10" w:color="auto" w:fill="FFFFFF"/><w:noWrap/>"#,
            r#"<w:textDirection w:val="btLr"/><w:tcFitText/>"#,
        ],
    );
}

#[test]
fn a_section_keeps_its_settings() {
    let kept = [
        r#"<w:paperSrc w:first="1" w:other="2"/>"#,
        r#"<w:formProt w:val="0"/><w:vAlign w:val="center"/><w:noEndnote/>"#,
        r#"<w:textDirection w:val="tbRl"/><w:bidi/><w:rtlGutter/><w:docGrid w:linePitch="360"/>"#,
        r#"w:fmt="cardinalText""#,
        r#"w:chapStyle="1""#,
        r#"<w:cols w:num="2" w:equalWidth="0"><w:col w:w="3000" w:space="500"/><w:col w:w="5000"/></w:cols>"#,
    ];
    let body = format!(
        r#"<w:p/><w:sectPr>{}<w:pgNumType w:fmt="cardinalText" w:chapStyle="1"/>{}{}{}</w:sectPr>"#,
        kept[0], kept[5], kept[1], kept[2]
    );
    let mut doc = read(&package(&body, "", "")).unwrap();
    keeps(&doc, "word/document.xml", &kept);

    // Columns and page numbers chosen in Quill are Quill's.
    doc.section.columns = 3;
    doc.section.page_number_format = quill_core::PageNumberFormat::UpperRoman;
    let xml = text_of(&doc);
    assert!(
        xml.contains(r#"w:num="3""#) && !xml.contains("<w:col "),
        "{xml}"
    );
    assert!(xml.contains(r#"w:fmt="upperRoman""#) && xml.contains(r#"w:chapStyle="1""#));
}

#[test]
fn the_document_keeps_its_settings() {
    let kept = [
        r#"<w:documentProtection w:edit="readOnly" w:enforcement="0"/>"#,
        "<w:autoHyphenation/>",
        r#"<w:characterSpacingControl w:val="doNotCompress"/>"#,
        "<w:doNotExpandShiftReturn/>",
        r#"w:name="enableOpenTypeFeatures""#,
        r#"<m:mathPr><m:mathFont m:val="Cambria Math"/></m:mathPr>"#,
        r#"<w:themeFontLang w:val="en-US"/>"#,
        r#"<w:decimalSymbol w:val=","/><w:listSeparator w:val=";"/>"#,
    ];
    let compat = r#"<w:compat><w:doNotExpandShiftReturn/><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="14"/><w:compatSetting w:name="enableOpenTypeFeatures" w:uri="http://schemas.microsoft.com/office/word" w:val="1"/></w:compat>"#;
    let settings = [kept[0], kept[1], kept[2], compat, kept[5], kept[6], kept[7]];
    let latent = r#"<w:latentStyles w:defLockedState="0" w:count="2"><w:lsdException w:name="Normal" w:uiPriority="0" w:qFormat="1"/></w:latentStyles>"#;
    let doc = read(&package(&run(""), latent, &settings.concat())).unwrap();
    assert_eq!(doc.props.word_mode, 14);
    keeps(&doc, "word/settings.xml", &kept);
    let xml = part(&doc, "word/settings.xml");
    assert_eq!(xml.matches("compatibilityMode").count(), 1);
    assert_eq!(xml.matches("<w:compat>").count(), 1);
    keeps(&doc, "word/styles.xml", &[latent]);
}

#[test]
fn what_needs_the_rest_of_the_file_is_left_out() {
    let doc = open_run(concat!(
        r#"<w14:glow w14:rad="1"><w14:schemeClr w14:val="accent1"/></w14:glow>"#,
        r#"<w:shd w:val="pct10" w:color="auto" w:fill="FFFF00" w:themeFill="accent1"/>"#,
        r#"<w:notWord w:val="1"/><w:kern w:val="28"/>"#
    ));
    let xml = text_of(&doc);
    assert!(!xml.contains("glow") && !xml.contains("theme") && !xml.contains("notWord"));
    assert!(xml.contains(r#"<w:shd w:val="pct10" w:color="auto" w:fill="FFFF00"/>"#));
    assert!(xml.contains("<w:kern"));
}

#[test]
fn a_qwp_cannot_put_anything_else_in_a_word_file() {
    let own = |name: &str, value: &str| {
        let mut doc = quill_core::text::from_plain_text("text");
        let set = [(name.to_string(), value.to_string())].into();
        let word = quill_core::word_settings::intern(set);
        change(&mut doc, |c| c.word = word);
        let back = native::read(&native::write(&doc, 0)).unwrap();
        back.main.paras[0].chp_of_char(0).word == word
    };
    assert!(own("kern", r#"<w:kern w:val="28"/>"#));
    assert!(own("lang@val", "fr-FR"));
    for (name, value) in [
        ("kern", r#"<w:kern w:val="28"/><w:b/>"#),
        ("kern", r#"<w:b/>"#),
        ("kern", r#"</w:rPr><w:kern/>"#),
        ("kern", r#"<w:kern w:val="28">"#),
        ("kern", ""),
        ("drawing", "<w:drawing/>"),
        ("lang@val", ""),
        ("lang@val", "a\u{1}"),
        ("lang@other", "fr"),
        ("szCs", "99999|20"),
        ("szCs", "20"),
        ("rFonts@cs", "a|b|c\u{1}"),
    ] {
        assert!(!own(name, value), "{name}: {value}");
    }
}

#[test]
fn text_pasted_from_a_word_file_keeps_its_settings_and_adds_no_styles() {
    let set = |name: &str, value: &str| {
        quill_core::word_settings::intern([(name.to_string(), value.to_string())].into())
    };
    let mut from = quill_core::text::from_plain_text("text");
    from.styles.styles[0].chp.word = set("lang@val", "fr-FR");
    from.styles.styles[0].word = set("qFormat", "<w:qFormat/>");
    let both = quill_core::word_settings::merge(
        set("lang@val", "fr-FR"),
        set("kern", r#"<w:kern w:val="28"/>"#),
    );
    change(&mut from, |c| c.word = both);
    let fragment = Fragment {
        paras: from.main.paras.clone(),
        ..Default::default()
    };
    let mut doc = quill_core::text::from_plain_text("here");
    let before = doc.styles.styles.len();
    let fonts = from.fonts.clone();
    let pasted = doc.adopt_formats(fragment, &fonts, &from.styles);
    assert_eq!(doc.styles.styles.len(), before);
    doc.main.paras = pasted.paras;
    let xml = text_of(&doc);
    assert!(xml.contains(r#"<w:kern w:val="28"/>"#) && xml.contains("fr-FR"));
}

#[test]
fn a_file_with_none_has_none() {
    let doc = quill_core::text::from_plain_text("plain");
    let back = read(&write(&doc, 0)).unwrap();
    assert_eq!(back.props.word, 0);
    assert_eq!(back.main.paras[0].chp_of_char(0).word, 0);
    let sheet = &back.styles;
    assert!(
        sheet
            .styles
            .iter()
            .all(|s| (s.word, s.pap.word, s.chp.word) == (0, 0, 0))
    );
    assert!(sheet.characters.iter().all(|s| s.word == 0));
}
