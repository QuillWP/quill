#![no_main]

use libfuzzer_sys::fuzz_target;

// A .docx file's lists: numbering.xml's definitions, overrides and level
// text, and the paragraphs that sit in them. A file can say anything here,
// such as a start of i32::MIN, nine levels whose text names every level, or
// a level text that names itself. Read it, count it as Word does, then write
// the numbers into the text as the formats that hold lists only as text do.
// None of it may panic, and Quill's own save must reopen what it wrote.
fuzz_target!(|data: &[u8]| {
    let raw = String::from_utf8_lossy(data);

    let mut body = String::new();
    for num in 1..=4 {
        for level in 0..9 {
            body.push_str(&format!(
                r#"<w:p><w:pPr><w:numPr><w:ilvl w:val="{level}"/><w:numId w:val="{num}"/></w:numPr></w:pPr><w:r><w:t>x</w:t></w:r></w:p>"#
            ));
        }
        // One style sets the list, one inherits it, and one changes its level.
        for suffix in ["", "Shared", "Nested"] {
            body.push_str(&format!(
                r#"<w:p><w:pPr><w:pStyle w:val="H{num}{suffix}"/></w:pPr><w:r><w:t>y</w:t></w:r></w:p>"#
            ));
        }
    }

    let mut style_xml = String::new();
    for i in 1..=4 {
        let parent_level = i - 1;
        style_xml.push_str(&format!(
            r#"<w:style w:type="paragraph" w:styleId="H{i}"><w:name w:val="H{i}"/><w:pPr><w:numPr><w:ilvl w:val="{parent_level}"/><w:numId w:val="{i}"/></w:numPr></w:pPr></w:style>
<w:style w:type="paragraph" w:styleId="H{i}Shared"><w:name w:val="H{i}Shared"/><w:basedOn w:val="H{i}"/></w:style>
<w:style w:type="paragraph" w:styleId="H{i}Nested"><w:name w:val="H{i}Nested"/><w:basedOn w:val="H{i}"/><w:pPr><w:numPr><w:ilvl w:val="{i}"/></w:numPr></w:pPr></w:style>"#
        ));
    }

    let document_xml = format!(
        r#"<?xml version="1.0"?><w:document xmlns:w="w"><w:body>{body}</w:body></w:document>"#
    );
    let styles_xml =
        format!(r#"<?xml version="1.0"?><w:styles xmlns:w="w">{style_xml}</w:styles>"#);
    let numbering_xml =
        format!(r#"<?xml version="1.0"?><w:numbering xmlns:w="w">{raw}</w:numbering>"#);

    let mut zip = quill_formats::zip::Writer::new(0);
    zip.add("word/document.xml", document_xml.as_bytes());
    zip.add("word/styles.xml", styles_xml.as_bytes());
    zip.add("word/numbering.xml", numbering_xml.as_bytes());

    let Ok(mut doc) = quill_formats::docx::read(&zip.finish()) else {
        return;
    };
    doc.keep_in_bounds();

    for (i, group) in doc.main.paras.chunks_exact(12).enumerate() {
        let (parent, shared, nested) = (group[9].pap.list, group[10].pap.list, group[11].pap.list);
        assert_eq!(
            shared, parent,
            "a child style inherits the same list and level"
        );
        assert_eq!(
            nested,
            parent.map(|r| quill_core::numbering::ListRef {
                level: i as u8 + 1,
                ..r
            }),
            "an explicit level keeps the inherited list"
        );
    }

    let labels = quill_core::numbering::labels(&doc.styles.numbering, &doc.main.paras);
    assert_eq!(
        labels.len(),
        doc.main.paras.len(),
        "every paragraph gets a label slot"
    );

    let with_text = doc.with_list_numbers_as_text();
    let again = quill_formats::native::read(&quill_formats::native::write(&with_text, 0))
        .expect("Quill must reopen its own native save");
    assert_eq!(again.main.paras.len(), with_text.main.paras.len());
});
