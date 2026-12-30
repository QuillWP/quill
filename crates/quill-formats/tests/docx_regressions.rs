//! What a .docx could lose on its way through Quill, one small file for each
//! fault that the generated documents (docx_properties.rs) and Word's own
//! files turned up.

use quill_core::para::chars;
use quill_core::props::{RowProps, VMerge};
use quill_core::sources::{Citation, CitationEntry, Source, SourceKind};
use quill_core::{Document, Paragraph, Position, link, revision};
use quill_formats::{docx, zip};

mod common;

const SPACES: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math""#;
const TYPE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const BY: &str = r#"w:id="9" w:author="Ada" w:date="2026-12-27T09:00:00Z""#;

/// A .docx with this body and these other parts of `word/`, by name.
fn file(body: &str, parts: &[(&str, &str)]) -> Vec<u8> {
    let mut z = zip::Writer::new(0);
    z.add("[Content_Types].xml", br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/></Types>"#);
    z.add("_rels/.rels", format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{TYPE}/officeDocument" Target="word/document.xml"/></Relationships>"#).as_bytes());
    let mut links = format!(
        r#"<Relationship Id="rIdLink" Type="{TYPE}/hyperlink" Target="https://example.com/a" TargetMode="External"/>"#
    );
    for (name, xml) in parts {
        let kind = name.trim_end_matches(char::is_numeric);
        links +=
            &format!(r#"<Relationship Id="{name}" Type="{TYPE}/{kind}" Target="{name}.xml"/>"#);
        let root = match kind {
            "header" => "hdr",
            kind => kind,
        };
        let xml = format!("<w:{root} {SPACES}>{xml}</w:{root}>");
        z.add(&format!("word/{name}.xml"), xml.as_bytes());
    }
    let links = format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{links}</Relationships>"#
    );
    z.add("word/_rels/document.xml.rels", links.as_bytes());
    let body = format!("<w:document {SPACES}><w:body>{body}</w:body></w:document>");
    z.add("word/document.xml", body.as_bytes());
    z.finish()
}

/// Reads the file, checks that Quill's own save of it changes nothing, and
/// gives the document.
fn opened(body: &str, parts: &[(&str, &str)]) -> Document {
    let doc = docx::read(&file(body, parts)).unwrap();
    survives(&doc);
    doc
}

fn survives(doc: &Document) -> Document {
    let back = docx::read(&docx::write(doc, 0)).unwrap();
    let changes = common::differences(doc, &back);
    assert!(changes.is_empty(), "{}", changes.join("\n"));
    back
}

fn p(inside: &str) -> String {
    format!("<w:p>{inside}</w:p>")
}

fn r(text: &str) -> String {
    format!(r#"<w:r><w:t xml:space="preserve">{text}</w:t></w:r>"#)
}

fn mark(kind: &str) -> String {
    format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#)
}

/// A field with this code and result, all of it runs.
fn field(code: &str, result: &str) -> String {
    format!(
        r#"{}<w:r><w:instrText xml:space="preserve"> {code} </w:instrText></w:r>{}{result}{}"#,
        mark("begin"),
        mark("separate"),
        mark("end")
    )
}

fn table(props: &str, rows: &str) -> String {
    format!(
        r#"<w:tbl><w:tblPr>{props}</w:tblPr><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid>{rows}</w:tbl>"#
    )
}

fn row(cell_props: &str, text: &str) -> String {
    format!(
        r#"<w:tr><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/>{cell_props}</w:tcPr>{}</w:tc></w:tr>"#,
        p(&r(text))
    )
}

/// The address each stretch of linked text in `p` goes to, with the text.
fn links(p: &Paragraph) -> Vec<(String, String)> {
    p.run_bounds()
        .filter(|(_, _, c)| c.link != 0)
        .map(|(s, e, c)| (p.text[s..e].to_string(), link::url(c.link).to_string()))
        .collect()
}

fn row_of(p: &Paragraph) -> Option<&RowProps> {
    p.row.as_deref()
}

const LINK: &str = r#"<w:hyperlink r:id="rIdLink">"#;

#[test]
fn tables_that_touch_stay_apart_when_their_outlines_differ() {
    let outlined = |color: &str| {
        table(
            &format!(
                r#"<w:tblCellSpacing w:w="40" w:type="dxa"/><w:tblBorders><w:top w:val="single" w:sz="8" w:color="{color}"/></w:tblBorders>"#
            ),
            &row("", "a"),
        )
    };
    let doc = opened(
        &format!("{}{}{}", outlined("FF0000"), outlined("0000FF"), p("")),
        &[],
    );
    let tops: Vec<_> = doc
        .main
        .paras
        .iter()
        .filter_map(row_of)
        .map(|row| row.outline.top)
        .collect();
    assert_eq!(tops.len(), 2);
    assert_ne!(tops[0], tops[1]);
}

/// Rows with no space between their cells have no outline to tell by: the
/// table under them took the outline of the table they are in.
#[test]
fn a_table_under_a_row_without_cell_spacing_keeps_its_own_outline() {
    let spacing = r#"<w:tblCellSpacing w:w="40" w:type="dxa"/>"#;
    let line = r#"<w:tblBorders><w:top w:val="single" w:sz="8" w:color="FF0000"/></w:tblBorders>"#;
    let close = r#"<w:tr><w:tblPrEx><w:tblCellSpacing w:w="0" w:type="dxa"/></w:tblPrEx><w:tc><w:p/></w:tc></w:tr>"#;
    let first = table(
        &format!("{spacing}{line}"),
        &format!("{}{close}", row("", "a")),
    );
    let second = table(spacing, &row("", "b"));
    let doc = opened(&format!("{first}{second}{}", p("")), &[]);
    let rows: Vec<_> = doc.main.paras.iter().filter_map(row_of).collect();
    assert_eq!(rows.len(), 3);
    assert!(!rows[0].outline.top.is_none());
    assert!(rows[2].outline.top.is_none());
}

#[test]
fn a_merge_with_nothing_under_it_keeps_its_top() {
    let doc = opened(
        &format!(
            "{}{}",
            table("", &row(r#"<w:vMerge w:val="restart"/>"#, "alone")),
            p("")
        ),
        &[],
    );
    let row = doc.main.paras.iter().find_map(row_of).unwrap();
    assert_eq!(row.cells[0].vmerge, VMerge::Restart);
}

/// Saving used to put the link round the whole field, or drop it.
#[test]
fn a_link_in_the_first_line_of_a_kept_field_stays_on_its_words() {
    for code in [r#"TOC \o "1-3""#, "BIBLIOGRAPHY", r#"INDEX \c "2""#] {
        let linked = format!("{LINK}{}</w:hyperlink>{}", r("linked"), r(" plain"));
        let doc = opened(&p(&field(code, &linked)), &[]);
        let found: Vec<_> = doc.main.paras.iter().flat_map(links).collect();
        let want = ("linked".to_string(), "https://example.com/a".to_string());
        assert_eq!(found, [want], "{code}");
    }
}

#[test]
fn an_index_entry_inside_a_link_leaves_the_link_whole() {
    let inside = format!("{}{}{}", r("one"), field(r#"XE "Entry""#, ""), r("two"));
    let doc = opened(&p(&format!("{LINK}{inside}</w:hyperlink>")), &[]);
    let words: String = links(&doc.main.paras[0]).into_iter().map(|l| l.0).collect();
    assert!(
        words.starts_with("one") && words.ends_with("two"),
        "{words}"
    );
}

/// Quill marks its fields and notes with characters from Unicode's private
/// range, so one of those in a file's own text used to turn into a page
/// number or a note.
#[test]
fn private_characters_in_the_text_are_not_quills_marks() {
    let doc = opened(
        &p(&r("a\u{e000}b\u{e003}c\u{e004}d\u{e006}e\u{fffc}f")),
        &[],
    );
    assert_eq!(
        doc.main.paras[0].text,
        "a\u{fffd}b\u{fffd}c\u{fffd}d\u{fffd}e\u{fffd}f"
    );
}

#[test]
fn a_note_keeps_its_own_mark_however_it_is_written() {
    let marks = [
        "<w:t>*</w:t>",
        "<w:delText>*</w:delText>",
        r#"<w:sym w:font="Symbol" w:char="F02A"/>"#,
    ];
    for own in marks {
        let reference =
            format!(r#"<w:r><w:footnoteReference w:id="2" w:customMarkFollows="1"/>{own}</w:r>"#);
        let note = format!(r#"<w:footnote w:id="2">{}</w:footnote>"#, p(&r("* words")));
        let doc = opened(&p(&reference), &[("footnotes", &note)]);
        assert_eq!(doc.main.paras[0].text.matches(chars::FOOTNOTE).count(), 1);
        assert!(doc.notes.paras.iter().any(|p| p.text.contains("words")));
    }
}

/// Word lets a note show its number again further on.
#[test]
fn a_note_keeps_its_number_wherever_its_text_has_it() {
    let own = "<w:r><w:footnoteRef/></w:r>";
    let text = format!("{own}{}{own}{}", r(" one "), r(" two"));
    let note = format!(r#"<w:footnote w:id="2">{}</w:footnote>"#, p(&text));
    let doc = opened(
        &p(r#"<w:r><w:footnoteReference w:id="2"/></w:r>"#),
        &[("footnotes", &note)],
    );
    assert_eq!(doc.notes.paras[0].text.matches(chars::FOOTNOTE).count(), 2);
    // At the start of a later paragraph it would begin another note, and
    // the rest of this one would be lost.
    let more = format!("{}{}", p(&text), p(&format!("{own}{}", r("more"))));
    let note = format!(r#"<w:footnote w:id="2">{more}</w:footnote>"#);
    let doc = opened(
        &p(r#"<w:r><w:footnoteReference w:id="2"/></w:r>"#),
        &[("footnotes", &note)],
    );
    assert_eq!(doc.notes.paras[1].text, "more");
}

#[test]
fn a_note_in_a_sections_header_shows_its_words() {
    let section = r#"<w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="header1"/></w:sectPr></w:pPr></w:p>"#;
    let note = format!(r#"<w:footnote w:id="2">{}</w:footnote>"#, p(&r("the note")));
    let header = p(&format!(
        r#"{}<w:r><w:footnoteReference w:id="2"/></w:r>"#,
        r("head ")
    ));
    let mut doc = opened(
        &format!("{section}{}", p(&r("body"))),
        &[("footnotes", &note), ("header1", &header)],
    );
    let mut heads = Vec::new();
    doc.for_each_story(&mut |_, story, paras| {
        if story == quill_core::StoryId::Header {
            heads.extend(paras.iter().map(|p| p.text.clone()));
        }
    });
    assert!(heads.iter().any(|h| h == "head the note"), "{heads:?}");
}

/// A small file can point at one long note any number of times.
#[test]
fn a_note_repeated_in_a_header_cannot_fill_memory() {
    let section = r#"<w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="header1"/></w:sectPr></w:pPr></w:p>"#;
    let long = "long note ".repeat(20_000);
    let note = format!(r#"<w:footnote w:id="2">{}</w:footnote>"#, p(&r(&long)));
    let header = p(&r#"<w:r><w:footnoteReference w:id="2"/></w:r>"#.repeat(5_000));
    let bytes = file(
        &format!("{section}{}", p(&r("body"))),
        &[("footnotes", &note), ("header1", &header)],
    );
    let mut doc = docx::read(&bytes).unwrap();
    let mut size = 0;
    doc.for_each_story(&mut |_, _, paras| size += paras.iter().map(Paragraph::len).sum::<usize>());
    assert!(size < 5_000_000, "{size}");
}

/// The deleted mark at the end of one comment used to join the next to it.
#[test]
fn a_comment_whose_end_was_deleted_leaves_the_next_alone() {
    let comment = |id: u8, inside: &str| {
        format!(r#"<w:comment w:id="{id}" w:author="Ada">{inside}</w:comment>"#)
    };
    let gone = format!(
        "<w:p><w:pPr><w:rPr><w:del {BY}/></w:rPr></w:pPr>{}</w:p>",
        r("first")
    );
    let comments = comment(1, &gone) + &comment(2, &p(&r("second")));
    let body = p(&format!(
        r#"{}<w:r><w:commentReference w:id="1"/></w:r><w:r><w:commentReference w:id="2"/></w:r>"#,
        r("text")
    ));
    let doc = opened(&body, &[("comments", &comments)]);
    assert_eq!(doc.annotations.paras.len(), 2);
    assert!(doc.annotations.paras[1].text.contains("second"));
}

#[test]
fn a_comment_that_starts_with_a_space_keeps_it() {
    let comment = format!(
        r#"<w:comment w:id="1" w:author="Ada">{}</w:comment>"#,
        p(&r("  two spaces"))
    );
    let body = p(&format!(
        r#"{}<w:r><w:commentReference w:id="1"/></w:r>"#,
        r("text")
    ));
    let doc = opened(&body, &[("comments", &comment)]);
    assert!(doc.annotations.paras[0].text.ends_with("  two spaces"));
}

#[test]
fn an_entry_keeps_a_tracked_change_of_its_look() {
    let mut doc = Document::new();
    let was = doc.main.paras[0].chp_at(0);
    doc.main.paras[0].insert(0, "word", was);
    let look = revision::Revision {
        formatted: Some((
            revision::Stamp {
                author: "Ada".into(),
                date: "2026-12-27T09:00:00Z".into(),
            },
            was,
        )),
        ..Default::default()
    };
    let mut entry = was;
    entry.hidden = true;
    entry.bold = true;
    entry.rev = revision::intern(look);
    doc.main.paras[0].insert(4, ".i.Entry;", entry);
    doc.settle_direct_formats();
    survives(&doc);
}

/// The date was left out, and quotation marks went without a word.
#[test]
fn a_source_keeps_when_it_was_accessed_and_a_citation_its_quotes() {
    let mut doc = Document::new();
    for (tag, accessed) in [("a", "3 February 2021"), ("b", "2026-12-03"), ("c", "")] {
        let mut source = Source::new(tag, SourceKind::Website);
        source.accessed = accessed.into();
        doc.add_source(source).unwrap();
    }
    let mut entry = CitationEntry::new("a");
    entry.prefix = "\"so-called\"".into();
    let look = doc.main.paras[0].chp_at(0);
    let entries = vec![entry];
    doc.insert_citation(Position::new(0, 0), look, Citation { entries });
    let back = survives(&doc);
    assert_eq!(back.sources, doc.sources);
    // A field's code has no way to say a double quote.
    let id = back.citation_ids()[0];
    let prefix = &back.citation(id).unwrap().entries[0].prefix;
    assert_eq!(prefix, "'so-called'");
}

/// They came back as styles of the person's own, named in lower case.
#[test]
fn the_bibliography_styles_stay_quills_own() {
    let mut doc = Document::new();
    doc.ensure_bibliography_styles();
    let back = survives(&doc);
    let id = back.styles.find("bibliography").unwrap();
    assert!(back.styles.get(id).builtin);
    let style = r#"<w:style w:type="paragraph" w:styleId="BH"><w:name w:val="Bibliography Heading"/></w:style>"#;
    let other = opened(&p(&r("text")), &[("styles", style)]);
    let id = other.styles.find("bibliography heading").unwrap();
    assert!(!other.styles.get(id).builtin);
}

/// With one of the marks taken out, the other started a note, and all from
/// there on was left out.
#[test]
fn a_note_whose_later_paragraph_starts_with_two_marks_stays_whole() {
    let own = "<w:r><w:footnoteRef/></w:r>";
    let first = p(&format!("{own}{}", r("first")));
    let second = p(&format!("{own}{own}{}", r("second")));
    let note = format!(
        r#"<w:footnote w:id="1">{first}{second}{}</w:footnote>"#,
        p(&r("third"))
    );
    let body = p(r#"<w:r><w:footnoteReference w:id="1"/></w:r>"#);
    let doc = opened(&body, &[("footnotes", &note)]);
    let texts: Vec<&str> = doc.notes.paras.iter().map(|p| p.text.as_str()).collect();
    assert_eq!(
        texts,
        [&format!("{}first", chars::FOOTNOTE), "second", "third"]
    );
}

/// The second section came back sharing the first's (Same as Previous), so
/// that changing one changed both.
#[test]
fn a_sections_own_header_stays_its_own_while_it_says_the_same() {
    let sect = |id: &str| {
        format!(r#"<w:sectPr><w:headerReference w:type="default" r:id="{id}"/></w:sectPr>"#)
    };
    let body = |second: &str| {
        format!(
            "{}{}{}",
            p(&format!("<w:pPr>{}</w:pPr>", sect("header1"))),
            p(&r("text")),
            sect(second)
        )
    };
    let same = p(&r("same"));
    let parts = [("header1", same.as_str()), ("header2", same.as_str())];
    assert!(opened(&body("header2"), &parts).has_own_headers(1));
    // One part for both sections is one header.
    assert!(!opened(&body("header1"), &parts).has_own_headers(1));
}

/// `w:hMerge` was passed over: the cells came apart, the first as narrow as
/// its own grid column.
#[test]
fn cells_merged_across_the_older_way_are_one_cell() {
    let cell = |merge: &str, text: &str| {
        let text = if text.is_empty() {
            String::new()
        } else {
            r(text)
        };
        format!("<w:tc><w:tcPr>{merge}</w:tcPr>{}</w:tc>", p(&text))
    };
    let first = cell(r#"<w:hMerge w:val="restart"/>"#, "across");
    let opened = |rest: &str| {
        let grid = r#"<w:tblGrid><w:gridCol w:w="100"/><w:gridCol w:w="2900"/><w:gridCol w:w="3000"/></w:tblGrid>"#;
        let row = format!("<w:tr>{first}{rest}{}</w:tr>", cell("", "third"));
        opened(&format!("<w:tbl>{grid}{row}</w:tbl>{}", p("")), &[])
    };
    let shape = |doc: &Document| {
        let widths: Vec<i32> = doc
            .main
            .paras
            .iter()
            .filter_map(row_of)
            .flat_map(|row| row.cells.iter().map(|c| c.width))
            .collect();
        let texts: Vec<String> = doc
            .main
            .paras
            .iter()
            .map(|p| p.text.clone())
            .filter(|t| !t.is_empty())
            .collect();
        (widths, texts)
    };
    let (widths, texts) = shape(&opened(&cell("<w:hMerge/>", "")));
    assert_eq!(widths, [3000, 3000]);
    assert_eq!(texts, ["across", "third"]);
    // Text in a cell that is merged away is still the person's.
    let (widths, texts) = shape(&opened(&cell(r#"<w:hMerge w:val="continue"/>"#, "more")));
    assert_eq!(widths, [3000, 3000]);
    assert_eq!(texts, ["across", "more", "third"]);
    // With no merge to carry on, it is a cell like any other.
    let (widths, _) = shape(&opened(&format!(
        "{}{}",
        cell("", "x"),
        cell("<w:hMerge/>", "y")
    )));
    assert_eq!(widths.len(), 4);
}

/// Word showed them as i, ii, iii.
#[test]
fn endnotes_say_that_they_are_numbered_1_2_3() {
    let body = p(r#"<w:r><w:endnoteReference w:id="1"/></w:r>"#);
    let note = format!(r#"<w:endnote w:id="1">{}</w:endnote>"#, p(&r("note")));
    let mut doc = opened(&body, &[("endnotes", &note)]);
    doc.props.footnote_start = 4;
    doc.props.footnote_restart_each_page = true;
    let back = survives(&doc);
    assert_eq!(back.props.footnote_start, 4);
    let saved = docx::write(&doc, 0);
    let part = zip::Archive::open(&saved)
        .unwrap()
        .read("word/document.xml");
    let xml = String::from_utf8(part.unwrap().unwrap()).unwrap();
    assert!(xml.contains(
        r#"<w:endnotePr><w:numFmt w:val="decimal"/><w:numStart w:val="4"/></w:endnotePr>"#
    ));
}

/// One end of a kept field, its other end edited away, is not written.
#[test]
fn half_a_kept_field_is_left_out() {
    let mut doc = opened(&p(&field("SEQ Figure", &r("7"))), &[]);
    let para = &mut doc.main.paras[0];
    let start = para.text.find(".quill-field.begin").unwrap();
    let stop = start + para.text[start..].find(';').unwrap() + 1;
    para.remove(start, stop);
    let back = docx::read(&docx::write(&doc, 0)).unwrap();
    assert_eq!(back.main.paras[0].text, "7");
}

/// Word lays a document out by the rules of the version its settings name.
/// Marking every file for the newest moved text in files from older Words.
#[test]
fn the_word_version_a_file_is_laid_out_for_is_kept() {
    let mode = |v: &str| {
        format!(
            r#"<w:compat><w:useFELayout/><w:compatSetting w:name="overrideTableStyleFontSizeAndJustification" w:uri="http://schemas.microsoft.com/office/word" w:val="1"/><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="{v}"/></w:compat>"#
        )
    };
    for (xml, want) in [
        (mode("15"), 15),
        (mode("14"), 14),
        (mode("12"), 12),
        (mode("11"), 11),
        (mode("99"), 15),
        (mode("-3"), 11),
        (mode("new"), 12),
        // Word takes a file that names no version for one from Word 2007.
        (String::new(), 12),
        ("<w:compat/>".to_string(), 12),
    ] {
        let doc = opened(&p(&r("Text")), &[("settings", &xml)]);
        assert_eq!(doc.props.word_mode, want, "{xml}");
        assert_eq!(survives(&doc).props.word_mode, want, "{xml}");
        let saved = docx::write(&doc, 0);
        let part = zip::Archive::open(&saved)
            .unwrap()
            .read("word/settings.xml")
            .unwrap()
            .unwrap();
        let named = format!(
            r#"compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="{want}""#
        );
        assert!(String::from_utf8(part).unwrap().contains(&named), "{xml}");
        // Saving as .qwp first, as Quill suggests, loses nothing.
        let qwp = quill_formats::native::read(&quill_formats::native::write(&doc, 0)).unwrap();
        assert_eq!(qwp.props.word_mode, want, "{xml}");
    }
    assert_eq!(opened(&p(&r("Text")), &[]).props.word_mode, 12);
    // A document that did not come from Word has the newest layout.
    assert_eq!(survives(&Document::new()).props.word_mode, 15);
}
