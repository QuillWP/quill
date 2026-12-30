//! Highlighted text, in every format that has it.

use quill_core::props::HIGHLIGHTS;
use quill_core::{Document, Position, Rgb, StoryId, text};
use quill_formats::{docx, html, native, odt, odt_read, rtf, zip};

const YELLOW: Rgb = Rgb(0xFFFF00);

/// "ab" for each of `colors`, with only the b highlighted.
fn highlighted(colors: &[Rgb]) -> Document {
    let mut doc = text::from_plain_text(&"ab".repeat(colors.len()));
    for (i, &color) in colors.iter().enumerate() {
        let at = |n| Position::new(0, 2 * i + n);
        doc.format_chars(StoryId::Main, at(1), at(2), |c| c.highlight = Some(color));
    }
    doc
}

fn seen(doc: &Document) -> Vec<Option<Rgb>> {
    let p = &doc.main.paras[0];
    (0..p.text.len())
        .map(|i| p.chp_of_char(i).highlight)
        .collect()
}

fn word_text(doc: &Document) -> String {
    let file = docx::write(doc, 0);
    let z = zip::Archive::open(&file).unwrap();
    String::from_utf8(z.read("word/document.xml").unwrap().unwrap()).unwrap()
}

/// A .docx whose text is `body`, with `styles` as its style sheet.
fn word_file(styles: &str, body: &str) -> Vec<u8> {
    let ns = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
    let mut z = zip::Writer::new(0);
    z.add("[Content_Types].xml", b"<Types/>");
    let text = format!("<w:document {ns}><w:body><w:p>{body}</w:p></w:body></w:document>");
    z.add("word/document.xml", text.as_bytes());
    let styles = format!("<w:styles {ns}>{styles}</w:styles>");
    z.add("word/styles.xml", styles.as_bytes());
    z.finish()
}

#[test]
fn every_format_keeps_the_highlight() {
    // Each color Word's highlighter has, and one it does not.
    let mut colors: Vec<Rgb> = HIGHLIGHTS.iter().map(|(_, _, c)| *c).collect();
    colors.push(Rgb(0xFFE8A0));
    let doc = highlighted(&colors);
    let want = seen(&doc);
    assert_eq!(want.iter().flatten().count(), 17);
    let read = [
        ("qwp", native::read(&native::write(&doc, 0)).unwrap()),
        ("docx", docx::read(&docx::write(&doc, 0)).unwrap()),
        ("rtf", rtf::read(&rtf::write(&doc)).unwrap()),
        ("odt", odt_read::read(&odt::write(&doc, 0)).unwrap()),
    ];
    for (name, back) in &read {
        assert_eq!(seen(back), want, "{name}");
    }
    // White behind text is what most web pages have, so HTML drops it.
    let page = html::read_file(&html::write(&doc)).unwrap().0;
    let white = Some(Rgb(0xFF_FFFF));
    let but_white: Vec<_> = want.iter().map(|&c| c.filter(|_| c != white)).collect();
    assert_eq!(seen(&page), but_white, "html");
    assert_eq!(page.main.paras[0].pap.shading_color, None);
}

#[test]
fn word_gets_its_highlighter_or_else_shading() {
    let xml = word_text(&highlighted(&[YELLOW, Rgb(0xFFE8A0)]));
    assert!(xml.contains(r#"<w:highlight w:val="yellow"/>"#), "{xml}");
    let shading = r#"<w:shd w:val="clear" w:color="auto" w:fill="FFE8A0"/>"#;
    assert!(xml.contains(shading), "{xml}");
    assert_eq!(xml.matches("<w:shd").count(), 1);
}

#[test]
fn words_highlighter_covers_its_shading() {
    let run = |props: &str| format!("<w:r><w:rPr>{props}</w:rPr><w:t>x</w:t></w:r>");
    let shd = r#"<w:shd w:val="clear" w:color="auto" w:fill="00FFFF"/>"#;
    let body = [
        format!(r#"<w:highlight w:val="yellow"/>{shd}"#),
        shd.to_owned(),
        format!(r#"<w:highlight w:val="none"/>{shd}"#),
        r#"<w:shd w:val="clear" w:color="auto" w:fill="auto"/>"#.to_owned(),
    ];
    let body: String = body.iter().map(|p| run(p)).collect();
    let doc = docx::read(&word_file("", &body)).unwrap();
    let cyan = Some(Rgb(0x00_FFFF));
    assert_eq!(seen(&doc), [Some(YELLOW), cyan, cyan, None]);
}

#[test]
fn text_can_take_off_its_styles_highlight() {
    let styles = r#"<w:style w:type="paragraph" w:default="1" w:styleId="N"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="M"><w:name w:val="Marked"/><w:basedOn w:val="N"/><w:rPr><w:shd w:val="clear" w:color="auto" w:fill="FFFF00"/></w:rPr></w:style>"#;
    let body = r#"<w:pPr><w:pStyle w:val="M"/></w:pPr><w:r><w:t>a</w:t></w:r><w:r><w:rPr><w:highlight w:val="none"/></w:rPr><w:t>b</w:t></w:r>"#;
    let doc = docx::read(&word_file(styles, body)).unwrap();
    assert_eq!(seen(&doc), [Some(YELLOW), None]);
    let file = docx::write(&doc, 0);
    let z = zip::Archive::open(&file).unwrap();
    let styles = z.read("word/styles.xml").unwrap().unwrap();
    // Word has no highlighter in a style, only shading.
    assert!(!String::from_utf8(styles).unwrap().contains("w:highlight"));
    assert_eq!(seen(&docx::read(&file).unwrap()), [Some(YELLOW), None]);
    let back = rtf::read(&rtf::write(&doc)).unwrap();
    assert_eq!(seen(&back), [Some(YELLOW), None]);
}

#[test]
fn text_follows_its_styles_highlight() {
    let mut doc = text::from_plain_text("ab");
    doc.format_chars(
        StoryId::Main,
        Position::new(0, 1),
        Position::new(0, 2),
        |c| c.highlight = Some(Rgb(0x00_FFFF)),
    );
    let mut style = doc.styles.get(0).clone();
    style.chp.highlight = Some(YELLOW);
    doc.redefine_style(0, style.pap, style.chp);
    assert_eq!(seen(&doc), [Some(YELLOW), Some(Rgb(0x00_FFFF))]);
}

#[test]
fn a_table_styles_highlight_reaches_its_cells() {
    let styles = r#"<w:style w:type="table" w:styleId="T"><w:name w:val="T"/><w:rPr><w:shd w:val="clear" w:color="auto" w:fill="FFFF00"/></w:rPr></w:style>"#;
    let body = r#"<w:r><w:t>x</w:t></w:r></w:p><w:tbl><w:tblPr><w:tblStyle w:val="T"/></w:tblPr><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc><w:p><w:r><w:t>c</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p>"#;
    let doc = docx::read(&word_file(styles, body)).unwrap();
    let cell = doc.main.paras.iter().find(|p| p.text == "c").unwrap();
    assert_eq!(cell.chp_of_char(0).highlight, Some(YELLOW));
}

#[test]
fn a_web_pages_marks_are_highlights_and_its_blocks_are_shading() {
    let page = b"<p style=\"background-color:#eeeeee\">a<mark>b</mark><span style=\"background-color:white\">c</span></p>";
    let doc = html::read_file(page).unwrap().0;
    assert_eq!(seen(&doc), [None, Some(YELLOW), None]);
    assert_eq!(doc.main.paras[0].pap.shading_color, Some(Rgb(0xEE_EEEE)));
}

#[test]
fn rtfs_highlighter_covers_its_shading_and_plain_ends_both() {
    let file = br"{\rtf1{\colortbl;\red255\green255\blue0;\red0\green255\blue255;}{\highlight1\chcbpat2 a}{\chcbpat2\highlight1 b}{\chcbpat2 c}\highlight1 d\highlight0 e\highlight1\plain f}";
    let doc = rtf::read(file).unwrap();
    let cyan = Some(Rgb(0x00_FFFF));
    let y = Some(YELLOW);
    assert_eq!(seen(&doc), [y, y, cyan, y, None, None]);
}
