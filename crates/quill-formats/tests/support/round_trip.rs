use quill_core::Document;

#[path = "../common/mod.rs"]
pub mod common;

/// Arbitrary imported documents may contain intentionally unsupported exchange
/// features. Every export must reopen; native saves must preserve the full model.
#[allow(dead_code)]
pub fn check_imported(doc: &Document) {
    let native = quill_formats::native::read(&quill_formats::native::write(doc, 0))
        .expect("Quill must reopen its own native save");
    // A save writes the compacted document: no unused pictures or lists.
    assert_same_named(&doc.compact_for_save(), &native, "native");
    let docx = quill_formats::docx::read(&quill_formats::docx::write(doc, 0))
        .expect("Quill must reopen its own DOCX export");
    let rtf = quill_formats::rtf::read(&quill_formats::rtf::write(doc))
        .expect("Quill must reopen its own RTF export");
    // Whatever else an exchange format drops, a symbol from Word keeps its
    // code and its font, or a check box becomes a letter.
    let symbols = symbol_chars(doc);
    assert_eq!(symbols, symbol_chars(&docx), "DOCX symbols");
    assert_eq!(symbols, symbol_chars(&rtf), "RTF symbols");
    // A page-number field in the text stays a live field through DOCX and RTF.
    let pages = page_fields(doc);
    assert_eq!(pages, page_fields(&docx), "DOCX page fields");
    assert_eq!(pages, page_fields(&rtf), "RTF page fields");
    quill_formats::html::read_file(&quill_formats::html::write(doc))
        .expect("Quill must reopen its own HTML save");
    let odt = quill_formats::odt_read::read(&quill_formats::odt::write(doc, 0))
        .expect("Quill must reopen its own ODT save");
    assert_odt_tabs(doc, &odt);
}

/// ODT keeps a paragraph's tab stops (not bar tabs) with their kind and
/// leader, and a decimal tab's character, counted from the indent.
fn odt_tabs(p: &quill_core::para::Paragraph) -> Vec<quill_core::props::TabStop> {
    use quill_core::props::{TabAlign, TabStop};
    p.pap
        .tabs
        .iter()
        .filter(|t| t.align != TabAlign::Bar)
        .map(|t| TabStop {
            on: if t.align == TabAlign::Decimal {
                t.on
            } else {
                TabStop::POINT
            },
            ..*t
        })
        .collect()
}

fn assert_odt_tabs(doc: &Document, back: &Document) {
    // Paragraphs can merge or split in an export; compare only when they line up.
    if doc.main.paras.len() != back.main.paras.len() {
        return;
    }
    for (i, (a, b)) in doc.main.paras.iter().zip(&back.main.paras).enumerate() {
        // Table structure is not a text paragraph in ODT: a row's end mark
        // and the cells merged down have none, so their tab stops go.
        let row_end = a.pap.in_table;
        // A stop left of the indent cannot be counted from it.
        if row_end || a.pap.tabs.iter().any(|t| t.pos < a.pap.left) || a.pap.left != b.pap.left {
            continue;
        }
        assert_eq!(odt_tabs(a), odt_tabs(b), "ODT tab stops of paragraph {i}");
    }
}

/// How many PAGE and NUMPAGES fields the main text holds. Headers and
/// footers are left out: their first-page, even and odd variants move
/// fields between stories on export, and notes do not keep them.
fn page_fields(doc: &Document) -> (usize, usize) {
    use quill_core::para::chars;
    let n = |c| {
        doc.main
            .paras
            .iter()
            .map(|p| p.text.matches(c).count())
            .sum()
    };
    (n(chars::FIELD_PAGE), n(chars::FIELD_PAGES))
}

/// The characters set in symbol fonts in the main text, in order, with
/// their font's name.
fn symbol_chars(doc: &Document) -> Vec<(char, String)> {
    let mut out = Vec::new();
    for para in &doc.main.paras {
        for (a, b, c) in para.run_bounds() {
            // XML cannot carry a control character in a font name, so DOCX
            // drops it: "Wingdi\0ngs" is Wingdings after saving. Compare
            // the names as every format can keep them.
            let font: String = doc
                .font_name(c.font)
                .chars()
                .filter(|ch| !ch.is_control())
                .collect();
            if !matches!(
                font.as_str(),
                "Wingdings"
                    | "Wingdings 2"
                    | "Wingdings 3"
                    | "Webdings"
                    | "Symbol"
                    | "Zapf Dingbats"
            ) {
                continue;
            }
            // Stray control characters (\u{1} or DEL from a damaged file)
            // have no place in XML or RTF text; the writers drop them,
            // symbol or not. Quill's own field, note and picture marks are
            // not symbols either.
            let kept = para.text[a..b].chars().filter(|&ch| {
                (!ch.is_ascii_control() || matches!(ch, '\t' | '\u{B}' | '\u{C}'))
                    && !('\u{E000}'..='\u{E004}').contains(&ch)
                    && ch != '\u{FFFC}'
            });
            out.extend(kept.map(|ch| (ch, font.clone())));
        }
    }
    out
}

#[allow(dead_code)]
pub fn assert_same(doc: &Document, back: &Document) {
    assert_same_named(doc, back, "semantic comparison");
}

fn assert_same_named(doc: &Document, back: &Document, format: &str) {
    let differences = common::differences(doc, back);
    assert!(
        differences.is_empty(),
        "{format}: {}",
        differences.join("\n")
    );
}

/// Documents generated from supported editing operations must also retain their
/// semantics in exchange formats. Revision ids are interned in the same process.
#[allow(dead_code)]
pub fn check_supported(doc: &Document) {
    check_imported(doc);
    // A .qwp save checks that it reads back unchanged, so edits must never
    // leave a document it cannot keep exactly.
    // What is saved is the compacted document (unused pictures and lists
    // dropped and the rest renumbered), and that must come back exactly.
    let qwp = quill_formats::native::read(&quill_formats::native::write(doc, 0)).unwrap();
    let saved = doc.compact_for_save();
    assert!(qwp.main == saved.main, "QWP main text changed");
    assert!(qwp.notes == saved.notes, "QWP footnotes changed");
    assert!(qwp.headers == saved.headers, "QWP headers changed");
    assert!(qwp.annotations == saved.annotations, "QWP comments changed");
    assert!(qwp.styles == saved.styles, "QWP styles changed");
    assert!(qwp.props == saved.props, "QWP settings changed");
    assert!(qwp.section == saved.section, "QWP section changed");
    assert!(qwp.objects == saved.objects, "QWP pictures changed");
    assert!(qwp.fonts == saved.fonts, "QWP fonts changed");
    // Quill exports each comment as a continuous first-to-last range. Edits
    // can leave gaps in its internal per-character tags; that representation
    // is lossless in native saves but not an exchange-format feature.
    let expected = with_whole_comments(doc);
    let docx = quill_formats::docx::read(&quill_formats::docx::write(doc, 0)).unwrap();
    assert_same_exchange(&expected, &docx, "DOCX");
    let rtf = quill_formats::rtf::read(&quill_formats::rtf::write(doc)).unwrap();
    assert_same_exchange(&expected, &rtf, "RTF");
}

fn assert_same_exchange(doc: &Document, back: &Document, format: &str) {
    let differences = common::differences(doc, back);
    // Empty notes and comments are editor placeholders. Exchange formats
    // have no note or comment to carry those paragraphs' formatting.
    let changes: Vec<_> = differences
        .into_iter()
        .filter(|change| {
            for (name, before, after) in [
                ("notes", &doc.notes, &back.notes),
                ("annotations", &doc.annotations, &back.annotations),
            ] {
                if matches!(before.paras.as_slice(), [p] if p.text.is_empty())
                    && matches!(after.paras.as_slice(), [p] if p.text.is_empty())
                    && change.starts_with(&format!("changed   {name} 00 mark:"))
                {
                    return false;
                }
            }
            true
        })
        .collect();
    assert!(changes.is_empty(), "{format}: {}", changes.join("\n"));
}

#[allow(dead_code)]
pub fn snapshot(doc: &Document) -> std::collections::BTreeMap<String, String> {
    common::describe(doc)
}

/// `doc` with each comment about one stretch of text, as files hold it.
#[allow(dead_code)]
pub fn with_whole_comments(doc: &Document) -> Document {
    let mut whole = doc.clone();
    for (id, start, end) in comment_spans(doc) {
        whole.set_comment_range(start, end, id);
    }
    // Changing a range works out again what is direct formatting.
    whole.settle_direct_formats();
    whole
}

fn comment_spans(doc: &Document) -> Vec<(u32, quill_core::Position, quill_core::Position)> {
    let mut spans = std::collections::BTreeMap::new();
    let live = quill_core::notes::annotation_ids(&doc.main.paras);
    for (i, para) in doc.main.paras.iter().enumerate() {
        for (a, b, c) in para.run_bounds() {
            if c.comment != 0 && live.contains(&c.comment) {
                spans
                    .entry(c.comment)
                    .or_insert((
                        quill_core::Position::new(i, a),
                        quill_core::Position::new(i, b),
                    ))
                    .1 = quill_core::Position::new(i, b);
            }
        }
    }
    spans.into_iter().map(|(id, (a, b))| (id, a, b)).collect()
}
