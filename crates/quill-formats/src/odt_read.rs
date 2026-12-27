//! Reading OpenDocument Text: .odt packages and flat .fodt files.
//!
//! Like the .docx reader, it keeps what the original can express and maps the
//! rest to the nearest feature of the original. List numbers and bullets become
//! literal text and a tab, character styles become direct formatting, and the
//! text of frames and shapes follows the paragraph they are anchored to. Text
//! is never dropped on purpose.

use crate::report::{self as notes, ImportReport};
use crate::xml::{self, Element};
use crate::zip::Archive;
use quill_core::document::FootnotePosition;
use quill_core::notes::NoteKind;
use quill_core::para::Paragraph;
use quill_core::props::{CharProps, ParaProps, StyleId, Twips};
use quill_core::sources::BibliographyOptions;
use quill_core::{APP_NAME, app_text};
use quill_core::{Document, Picture, SectionStart, Story};
use std::collections::HashMap;
use std::sync::Arc;

mod footnotes;
mod formatting;
mod frames;
mod lists;
mod settings;
mod styles;
mod tables;
mod text;

use footnotes::annotation_ends;
use lists::OpenList;
use styles::{ParaStyle, Styles};

/// Columns, rows and repeated cells beyond these are not expanded, so a
/// hostile file cannot ask for millions of empty cells.
const MAX_COLUMNS: usize = 255;
const MAX_REPEATED_ROWS: usize = 1000;
/// The most rows a cell spanning down is read as covering.
const MAX_ROWS_SPANNED: i32 = 10_000;

/// Fields Quill keeps as their current text.
const FIELDS: &[&str] = &[
    "page-count",
    "page-continuation",
    "sequence",
    "sequence-ref",
    "chapter",
    "title",
    "subject",
    "description",
    "keywords",
    "author-name",
    "author-initials",
    "creator",
    "initial-creator",
    "file-name",
    "template-name",
    "user-defined",
    "variable-get",
    "variable-set",
    "variable-input",
    "user-field-get",
    "user-field-input",
    "expression",
    "text-input",
    "drop-down",
    "bookmark-ref",
    "reference-ref",
    "note-ref",
    "conditional-text",
    "database-display",
    "database-name",
    "database-row-number",
    "word-count",
    "character-count",
    "paragraph-count",
    "table-count",
    "image-count",
    "object-count",
    "editing-cycles",
    "editing-duration",
    "creation-date",
    "creation-time",
    "modification-date",
    "modification-time",
    "print-date",
    "print-time",
    "printed-by",
    "placeholder",
    "sender-firstname",
    "sender-lastname",
    "sender-company",
    "sender-street",
    "sender-city",
    "sender-email",
];

/// Read an .odt (or .ott) package.
pub fn read(data: &[u8]) -> Result<Document, String> {
    read_reported(data).map(|(doc, _)| doc)
}

/// Like `read`, with what could not be kept exactly.
pub fn read_reported(data: &[u8]) -> Result<(Document, ImportReport), String> {
    let zip = Archive::open(data).map_err(|e| e.to_string())?;
    let mut xml_budget = xml::Budget::new();
    let mut part = |name: &str| -> Result<Option<Element>, String> {
        match zip.read(name).map_err(|e| e.to_string())? {
            Some(bytes) => xml::parse_with_budget(&bytes, &mut xml_budget).map(Some),
            None => Ok(None),
        }
    };
    let encrypted = zip
        .read("META-INF/manifest.xml")
        .ok()
        .flatten()
        .is_some_and(|m| m.windows(15).any(|w| w == b"encryption-data"));
    if encrypted {
        return Err(app_text!(
            "the document is protected by a password, which ",
            " cannot open"
        )
        .into());
    }
    let content = part("content.xml")?.ok_or("the file has no content.xml")?;
    let styles = part("styles.xml")?;
    let meta = part("meta.xml")?;
    let settings = part("settings.xml")?;
    let pictures = |href: &str| -> Option<Arc<[u8]>> {
        let path = href.trim_start_matches("./");
        zip.read(path).ok().flatten().map(Into::into)
    };
    let picture_size = |href: &str| zip.entry_size(href.trim_start_matches("./"));
    build(
        &content,
        styles.as_ref(),
        meta.as_ref(),
        settings.as_ref(),
        &pictures,
        &picture_size,
    )
}

/// Whether `bytes` look like a flat OpenDocument Text file: one XML
/// document holding styles and content together.
pub fn is_flat(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(8192)]);
    head.contains("<office:document ")
        && head.contains("urn:oasis:names:tc:opendocument:xmlns:office:1.0")
        && head.contains("application/vnd.oasis.opendocument.text")
}

/// Read a flat .fodt file, with what could not be kept exactly. Its
/// pictures are inline, as base64.
pub fn read_flat_reported(data: &[u8]) -> Result<(Document, ImportReport), String> {
    let root = xml::parse(data)?;
    if root.name != "document" {
        return Err("the file is not an OpenDocument document".into());
    }
    build(
        &root,
        Some(&root),
        Some(&root),
        Some(&root),
        &|_| None,
        &|_| None,
    )
}

struct Reader<'a> {
    /// Stops a small file with repeated rows and cells from building
    /// more than Quill's limits allow.
    budget: crate::ReadBudget,
    /// Spaces made from `text:s` counts so far.
    repeated_spaces: usize,
    doc: Document,
    st: Styles<'a>,
    pictures: &'a dyn Fn(&str) -> Option<Arc<[u8]>>,
    picture_size: &'a dyn Fn(&str) -> Option<usize>,
    picture_cache: HashMap<String, Option<Picture>>,
    /// Named paragraph style -> our style.
    styles: HashMap<&'a str, StyleId>,
    characters: HashMap<&'a str, u16>,
    base: (ParaProps, CharProps),
    resolved: HashMap<(bool, String), ParaStyle>,
    tabs_relative: bool,
    /// Reading the master pages (headers and footers), whose automatic
    /// styles are styles.xml's.
    in_master: bool,
    /// Reading the main text, not a note, annotation or header.
    main: bool,
    /// Comments met in the footnote being read. Quill keeps comments only
    /// in the main text, so these go on the note's mark.
    note_comments: Option<Vec<&'a Element>>,
    in_table: bool,
    /// How many tables deep the cell being read is: 0 outside any table.
    table_depth: u8,
    /// Text of frames and shapes, to follow the paragraph being read.
    pending: Vec<Paragraph>,
    /// Floating pictures and text boxes as framed paragraphs, to go before
    /// the paragraph they are anchored to.
    floating: Vec<Paragraph>,
    /// Reading the text of a frame, whose own frames stay in it.
    in_box: u32,
    break_next: bool,
    seen_paragraph: bool,
    first_master: Option<String>,
    counters: HashMap<(String, usize), i32>,
    /// Lists as Quill keeps them: a definition for each list style, by
    /// name; lists by their xml:id and the last list on each style, for
    /// lists that continue them; the top-level text:list being read; and
    /// the list of numbered headings.
    list_definitions: HashMap<String, u32>,
    lists_by_id: HashMap<String, u32>,
    last_list: HashMap<String, u32>,
    open_list: OpenList,
    outline_list: Option<u32>,
    next_id: u32,
    notes: HashMap<u32, Vec<Paragraph>>,
    footnotes: bool,
    endnotes: bool,
    annotations: HashMap<u32, Vec<Paragraph>>,
    /// Annotations by office:name, for their ends and their replies.
    named_comments: HashMap<String, u32>,
    /// The annotations whose text is being read: an office:annotation
    /// started it and its office:annotation-end has not come yet.
    open_comments: Vec<u32>,
    /// Comments from a footnote are being moved onto its mark: they are
    /// about no text of the main text.
    moving_note_comments: bool,
    /// The names that have an office:annotation-end somewhere in the
    /// body. A named annotation without one is about no text.
    comment_ends: std::collections::HashSet<String>,
    /// Replies, by the office:name of the annotation each answers
    /// (LibreOffice's loext:parent-name).
    comment_parents: Vec<(u32, String)>,
    columns_used: bool,
    /// The citation the last bibliography mark made, which a mark of its
    /// own namespace marked as another part of it adds a source to.
    last_citation: Option<u32>,
    /// The bibliography index met in the main text.
    bibliography: Option<BibliographyOptions>,
    report: ImportReport,
}

/// Move the notes and comments read beside the body into their stories, in
/// document order, and reconcile their ids.
fn finish_notes_and_annotations(r: &mut Reader<'_>) {
    if !r.notes.is_empty() {
        if r.endnotes && !r.footnotes {
            r.doc.props.footnote_position = FootnotePosition::EndOfDocument;
        } else if r.endnotes {
            r.report.note(notes::ENDNOTES);
        }
        let mut story = Vec::new();
        for id in quill_core::notes::note_ids(&r.doc.main.paras) {
            story.extend(r.notes.remove(&id).unwrap_or_default());
        }
        if !story.is_empty() {
            r.doc.set_notes(Story { paras: story });
        }
        r.doc.reconcile_notes();
    }
    if !r.annotations.is_empty() {
        r.finish_comments();
        let mut story = Vec::new();
        for id in quill_core::notes::annotation_ids(&r.doc.main.paras) {
            story.extend(r.annotations.remove(&id).unwrap_or_default());
        }
        if !story.is_empty() {
            crate::comments::finish_annotations(&mut story, &mut r.report);
            r.doc.set_annotations(Story { paras: story });
        }
        r.doc.reconcile(NoteKind::Annotation);
    }
}

fn build<'a>(
    content: &'a Element,
    styles: Option<&'a Element>,
    meta: Option<&'a Element>,
    settings: Option<&'a Element>,
    pictures: &'a dyn Fn(&str) -> Option<Arc<[u8]>>,
    picture_size: &'a dyn Fn(&str) -> Option<usize>,
) -> Result<(Document, ImportReport), String> {
    let mut st = Styles::default();
    st.add_fonts(content);
    if let Some(s) = styles {
        if !std::ptr::eq(s, content) {
            st.add_fonts(s);
        }
        st.add_named(s);
        st.add_automatic(s, true);
    }
    st.add_automatic(content, false);
    if styles.is_some_and(|s| std::ptr::eq(s, content)) {
        // A flat file has one set of automatic styles for both.
        st.master_auto = st.body_auto.clone();
        st.master_lists = st.body_lists.clone();
    }
    // A body other than text (damaged, or from another application) is
    // still read for whatever paragraphs it has.
    let body = content
        .child("body")
        .and_then(|b| b.child("text").or_else(|| b.elements().next()))
        .ok_or("the document has no text body")?;
    let mut doc = Document::for_import();
    for (name, alternate) in std::mem::take(&mut st.font_alternates) {
        doc.set_font_alternate(&name, &alternate);
    }
    let mut r = Reader {
        budget: crate::ReadBudget::default(),
        repeated_spaces: 0,
        doc,
        st,
        pictures,
        picture_size,
        picture_cache: HashMap::new(),
        styles: HashMap::new(),
        characters: HashMap::new(),
        base: (ParaProps::default(), CharProps::default()),
        resolved: HashMap::new(),
        tabs_relative: true,
        in_master: false,
        main: true,
        note_comments: None,
        in_table: false,
        table_depth: 0,
        pending: Vec::new(),
        floating: Vec::new(),
        in_box: 0,
        break_next: false,
        seen_paragraph: false,
        first_master: None,
        counters: HashMap::new(),
        list_definitions: HashMap::new(),
        lists_by_id: HashMap::new(),
        last_list: HashMap::new(),
        open_list: OpenList::default(),
        outline_list: None,
        next_id: 1,
        notes: HashMap::new(),
        footnotes: false,
        endnotes: false,
        annotations: HashMap::new(),
        named_comments: HashMap::new(),
        open_comments: Vec::new(),
        comment_ends: annotation_ends(body),
        moving_note_comments: false,
        comment_parents: Vec::new(),
        columns_used: false,
        last_citation: None,
        bibliography: None,
        report: ImportReport::default(),
    };
    if let Some(s) = settings {
        r.read_settings(s);
    }
    if let Some(m) = meta.and_then(|m| m.child("meta")) {
        r.read_meta(m);
    }
    r.read_styles();
    let mut paras = Vec::new();
    r.read_block(body, &mut paras, false);
    r.budget.note_paragraph_count(paras.len());
    if let Some(why) = r.budget.too_large() {
        return Err(format!("the document is too large for {APP_NAME}: {why}"));
    }
    r.read_page();
    if let Some(m) = meta.and_then(|m| m.child("meta")) {
        crate::odt_sources::read_uncited_metadata(&mut r.doc, m);
    }
    if paras.is_empty() {
        let n = r.doc.styles.get(0);
        paras.push(Paragraph::new(n.pap.clone(), n.chp));
    }
    if paras.last().is_some_and(|p| p.pap.in_table) {
        let n = r.doc.styles.get(0);
        paras.push(Paragraph::new(n.pap.clone(), n.chp));
    }
    if r.columns_used {
        r.doc.section.start = SectionStart::NoBreak;
    }
    r.doc.main.paras = paras;
    // Notes and comments the file leaves out are empty ones in its own
    // styles, not a new document's.
    r.doc.notes = quill_core::document::blank_notes(&r.doc.styles);
    r.doc.annotations = quill_core::document::blank_annotations(&r.doc.styles);
    if let Some(options) = r.bibliography.take() {
        r.doc.props.bibliography = Some(options);
    }
    finish_notes_and_annotations(&mut r);
    r.doc.styles.ensure_normal_character();
    r.doc.forget_history();
    // Headers, footers and notes are read after the body.
    if let Some(why) = r.budget.too_large() {
        return Err(format!("the document is too large for {APP_NAME}: {why}"));
    }
    Ok((r.doc, r.report))
}

/// A length in twips: "2.5cm", "0.5in", "12pt", "3mm", "1pc", "96px".
pub fn length(v: &str) -> Option<Twips> {
    let v = v.trim();
    let split = v
        .find(|c: char| c.is_ascii_alphabetic() || c == '%')
        .unwrap_or(v.len());
    let (num, unit) = v.split_at(split);
    let n: f64 = num.trim().parse().ok()?;
    let per = match unit.trim() {
        "in" | "inch" => 1440.0,
        "cm" => 1440.0 / 2.54,
        "mm" => 144.0 / 2.54,
        "pt" | "" => 20.0,
        "pc" => 240.0,
        "px" => 15.0,
        _ => return None,
    };
    let t = (n * per).round();
    (t.abs() < 2.0e7).then_some(t as Twips)
}

pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0;
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            c if c.is_ascii_whitespace() => continue,
            _ => return None,
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

impl<'a> Reader<'a> {
    fn new_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
}

#[cfg(test)]
mod tests {
    use super::formatting::border;
    use super::styles::{decode_name, quill_style_name};
    use super::*;
    use crate::tests::numbered_paragraphs;
    use quill_core::para::chars;
    use quill_core::props::{FrameH, FrameRel, FrameV, Rgb};
    use quill_core::{Object, StoryId};

    fn content(body: &str, auto: &str) -> String {
        format!(
            r#"<?xml version="1.0"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="t" xmlns:style="s" xmlns:fo="f" xmlns:table="tb" xmlns:draw="d" xmlns:svg="v" xmlns:dc="dc" xmlns:xlink="x"><office:automatic-styles>{auto}</office:automatic-styles><office:body><office:text>{body}</office:text></office:body></office:document-content>"#
        )
    }

    fn read_content(body: &str, auto: &str) -> Document {
        let c = xml::parse(content(body, auto).as_bytes()).unwrap();
        build(&c, None, None, None, &|_| None, &|_| None).unwrap().0
    }

    #[test]
    fn a_font_list_names_the_font_and_its_stand_in() {
        let first = super::styles::first_family;
        assert_eq!(first("'Foo, Bar', Arial"), "Foo, Bar");
        assert_eq!(first(r"'It\'s', serif"), "It's");
        assert_eq!(first("Liberation Sans"), "Liberation Sans");
        let fonts = r#"<office:font-face-decls><style:font-face style:name="a" svg:font-family="'My Mono', 'Courier New', monospace"/><style:font-face style:name="b" svg:font-family="Plain, serif"/></office:font-face-decls><office:automatic-styles>"#;
        let text = content(r#"<text:p>x</text:p>"#, "").replace("<office:automatic-styles>", fonts);
        let c = xml::parse(text.as_bytes()).unwrap();
        let doc = build(&c, None, None, None, &|_| None, &|_| None).unwrap().0;
        assert_eq!(
            doc.font_alternates.into_iter().collect::<Vec<_>>(),
            [("my mono".to_string(), "Courier New".to_string())]
        );
    }

    #[test]
    fn letter_numbering_preserves_both_odt_sequences() {
        let body = r#"<text:list text:style-name="L"><text:list-item><text:p>Item</text:p></text:list-item></text:list>"#;
        for (attribute, expected) in [
            ("", "ab.|Item"),
            (r#"style:num-letter-sync="false""#, "ab.|Item"),
            (r#"style:num-letter-sync="true""#, "bb.|Item"),
        ] {
            let styles = format!(
                r#"<text:list-style style:name="L"><text:list-level-style-number text:level="1" text:start-value="28" style:num-format="a" style:num-suffix="." {attribute}/></text:list-style>"#
            );
            let doc = read_content(body, &styles);
            assert_eq!(numbered_paragraphs(&doc), [expected]);
            let back = read(&crate::odt::write(&doc, 0)).unwrap();
            assert_eq!(numbered_paragraphs(&back), [expected]);
        }
    }

    #[test]
    fn character_styles_from_other_programs_stay_named_styles() {
        // As LibreOffice writes them: named text styles in styles.xml with no
        // Quill attributes, one based on another, used directly and through
        // an automatic style that adds to it.
        let styles = xml::parse(
            r##"<?xml version="1.0"?><office:document-styles xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="s" xmlns:fo="f" xmlns:text="t"><office:styles><style:style style:name="Emphasis" style:display-name="My Emphasis" style:family="text"><style:text-properties fo:font-style="italic" fo:color="#cc2200" fo:font-weight="normal"/></style:style><style:style style:name="Strong" style:family="text" style:parent-style-name="Emphasis"><style:text-properties fo:font-weight="bold"/></style:style></office:styles></office:document-styles>"##
                .as_bytes(),
        )
        .unwrap();
        let c = xml::parse(
            content(
                r#"<text:p><text:span text:style-name="Emphasis">one</text:span> <text:span text:style-name="T1">two</text:span> <text:span text:style-name="Strong">three</text:span></text:p>"#,
                r#"<style:style style:name="T1" style:family="text" style:parent-style-name="Emphasis"><style:text-properties style:text-underline-style="solid"/></style:style>"#,
            )
            .as_bytes(),
        )
        .unwrap();
        let doc = build(&c, Some(&styles), None, None, &|_| None, &|_| None)
            .unwrap()
            .0;
        let emphasis = doc
            .styles
            .find_character("My Emphasis")
            .expect("named by its display name");
        let strong = doc.styles.find_character("Strong").unwrap();
        let e = doc.styles.character(emphasis).unwrap().format;
        // Italic and color; "normal" weight switches nothing, so it is not kept.
        assert_eq!(e.mask, (1 << 3) | (1 << 11));
        assert_eq!(e.props.color, Rgb(0xCC2200));
        let s = doc.styles.character(strong).unwrap().format;
        assert_eq!(
            s.mask,
            (1 << 2) | (1 << 3) | (1 << 11),
            "it takes its parent's too"
        );
        let p = &doc.main.paras[0];
        let one = p.chp_of_char(0);
        assert_eq!((one.character_style, one.direct_format), (emphasis, 0));
        assert!(one.italic);
        let two = p.chp_of_char(4);
        assert_eq!(two.character_style, emphasis);
        assert_eq!(two.direct_format, 1 << 4, "the underline is its own");
        let three = p.chp_of_char(8);
        assert_eq!(three.character_style, strong);
        assert!(three.bold && three.italic);
    }

    #[test]
    fn plain_paragraphs_stop_at_the_size_limit() {
        // Nine bytes each in the file, and they compress to almost nothing.
        let body = "<text:p/>".repeat(quill_core::limits::MAX_PARAGRAPHS * 2);
        let c = xml::parse(content(&body, "").as_bytes()).unwrap();
        let err = build(&c, None, None, None, &|_| None, &|_| None)
            .err()
            .unwrap();
        // The count in the message shows where building stopped.
        let stopped = format!("{}", quill_core::limits::MAX_PARAGRAPHS + 1);
        assert!(err.contains("too large") && err.contains(&stopped), "{err}");
    }

    #[test]
    fn repeated_spaces_stop_at_the_size_limit() {
        // Each element is a thousand spaces: far more than Quill holds.
        let spaces = r#"<text:s text:c="1000"/>"#.repeat(200_000);
        let c = xml::parse(content(&format!("<text:p>{spaces}</text:p>"), "").as_bytes()).unwrap();
        let err = build(&c, None, None, None, &|_| None, &|_| None)
            .err()
            .unwrap();
        assert!(err.contains("too large"), "{err}");
        // It stopped just past the limit, not at all two hundred million.
        assert!(err.contains("33555000 characters"), "{err}");
    }

    #[test]
    fn repeated_rows_and_cells_stop_at_the_size_limit() {
        // Each table is tiny in the file but repeats into thousands of
        // paragraphs; many of them must not all be built.
        let table = r#"<table:table><table:table-column/><table:table-row table:number-rows-repeated="1000"><table:table-cell table:number-columns-repeated="255"><text:p/></table:table-cell></table:table-row></table:table>"#;
        let c = xml::parse(content(&table.repeat(40), "").as_bytes()).unwrap();
        let err = build(&c, None, None, None, &|_| None, &|_| None)
            .err()
            .unwrap();
        assert!(err.contains("too large"), "{err}");
    }

    #[test]
    fn solid_lines_are_named_as_the_docx_reader_names_them() {
        use quill_core::props::BorderStyle::{Hairline, Single, Thick};
        // (.docx w:sz in eighths, what the reader there names it)
        for (text, style, eighths) in [
            ("0.25pt solid", Hairline, 2),
            ("1pt solid", Single, 8),
            ("1.5pt solid", Single, 12),
            ("2pt solid", Thick, 16),
            ("3pt solid", Single, 24),
        ] {
            let line = border(Some(text), None);
            assert_eq!((line.style, line.eighths()), (style, eighths), "{text}");
        }
    }

    #[test]
    fn border_colors_take_exactly_six_digits() {
        assert_eq!(
            border(Some("0.5pt solid #ff000000"), None).color,
            Rgb::BLACK
        );
        assert_eq!(
            border(Some("0.5pt solid #c0ffee"), None).color,
            Rgb(0xC0FFEE)
        );
    }

    #[test]
    fn lengths_in_every_unit() {
        assert_eq!(length("1in"), Some(1440));
        assert_eq!(length("2.54cm"), Some(1440));
        assert_eq!(length("25.4mm"), Some(1440));
        assert_eq!(length("12pt"), Some(240));
        assert_eq!(length("1pc"), Some(240));
        assert_eq!(length("96px"), Some(1440));
        assert_eq!(length("-0.25in"), Some(-360));
        assert_eq!(length("50%"), None);
        assert_eq!(length("wide"), None);
    }

    #[test]
    fn white_space_collapses_and_text_s_keeps_spaces() {
        let doc = read_content(
            "<text:p>  Hello \n  world<text:s text:c=\"3\"/>again<text:tab/>x<text:line-break/>y</text:p>",
            "",
        );
        assert_eq!(doc.main.paras[0].text, "Hello world   again\tx\u{000B}y");
    }

    #[test]
    fn space_after_any_element_starts_a_new_run_as_in_libreoffice() {
        // From LibreOffice's whitespace.odt: an empty bookmark or a frame
        // between two spaces keeps both.
        let doc = read_content(
            "<text:p>X <text:bookmark text:name=\"b\"/> X</text:p><text:p>X <draw:frame><draw:text-box><text:p/></draw:text-box></draw:frame> X</text:p>",
            "",
        );
        assert_eq!(doc.main.paras[0].text, "X  X");
        assert_eq!(doc.main.paras[1].text, "X  X");
    }

    #[test]
    fn spans_take_their_automatic_text_styles() {
        let doc = read_content(
            r#"<text:p>a<text:span text:style-name="T1">b</text:span><text:span text:style-name="T2">c</text:span></text:p>"#,
            r#"<style:style style:name="T1" style:family="text"><style:text-properties fo:font-weight="bold" fo:font-style="italic"/></style:style><style:style style:name="T2" style:family="text"><style:text-properties style:text-position="super 58%" fo:font-size="20pt"/></style:style>"#,
        );
        let p = &doc.main.paras[0];
        assert!(!p.chp_of_char(0).bold);
        assert!(p.chp_of_char(1).bold && p.chp_of_char(1).italic);
        let sup = p.chp_of_char(2);
        // The text's own size; the superscript is drawn smaller.
        assert_eq!(sup.size, 40);
        assert_eq!(sup.script, quill_core::Script::Super);
        assert_eq!(sup.position, 0);
    }

    #[test]
    fn lists_are_lists_with_their_numbers_bullets_and_indents() {
        let auto = r#"<text:list-style style:name="L1"><text:list-level-style-number text:level="1" style:num-format="1" style:num-suffix="."><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment text:label-followed-by="listtab" fo:margin-left="0.5in" fo:text-indent="-0.25in"/></style:list-level-properties></text:list-level-style-number><text:list-level-style-bullet text:level="2" text:bullet-char="•"/></text:list-style>"#;
        let doc = read_content(
            r#"<text:list text:style-name="L1"><text:list-item><text:p>one</text:p></text:list-item><text:list-item><text:p>two</text:p><text:list><text:list-item><text:p>inner</text:p></text:list-item></text:list></text:list-item><text:list-item><text:p>three</text:p></text:list-item></text:list>"#,
            auto,
        );
        assert_eq!(
            numbered_paragraphs(&doc),
            ["1.|one", "2.|two", "•|inner", "3.|three"]
        );
        assert_eq!(doc.main.paras[0].pap.left, 720);
        assert_eq!(doc.main.paras[0].pap.first, -360);
    }

    #[test]
    fn lists_start_again_unless_they_continue_and_items_can_restart() {
        let auto = r#"<text:list-style style:name="L1"><text:list-level-style-number text:level="1" style:num-format="1" style:num-suffix="."/><text:list-level-style-number text:level="2" style:num-format="a" style:num-suffix=")" text:display-levels="2"/></text:list-style>"#;
        let item = |t: &str| format!("<text:list-item><text:p>{t}</text:p></text:list-item>");
        let body = [
            format!(r#"<text:list xml:id="a" text:style-name="L1">{}{}</text:list>"#, item("one"), item("two")),
            "<text:p>between</text:p>".into(),
            format!(r#"<text:list text:style-name="L1" text:continue-list="a">{}<text:list-item><text:p>four</text:p><text:list>{}</text:list></text:list-item></text:list>"#, item("three"), item("inner")),
            format!(r#"<text:list text:style-name="L1">{}</text:list>"#, item("again")),
            format!(r#"<text:list text:style-name="L1" text:continue-numbering="true"><text:list-item text:start-value="9"><text:p>nine</text:p></text:list-item>{}</text:list>"#, item("ten")),
            // A header and an item's second paragraph have no number.
            r#"<text:list text:style-name="L1"><text:list-header><text:p>head</text:p></text:list-header><text:list-item><text:p>first</text:p><text:p>more</text:p></text:list-item></text:list>"#.into(),
        ]
        .concat();
        let doc = read_content(&body, auto);
        assert_eq!(
            numbered_paragraphs(&doc),
            [
                "1.|one",
                "2.|two",
                "between",
                "3.|three",
                "4.|four",
                "4.a)|inner",
                "1.|again",
                "9.|nine",
                "10.|ten",
                "head",
                "1.|first",
                "more"
            ]
        );
    }

    #[test]
    fn a_list_paragraph_s_own_indent_wins_one_indent_at_a_time() {
        // Word's ODT gives its numbered headings text-indent 0 of their
        // own; their list's left indent still applies.
        let auto = r#"<style:style style:name="P1" style:family="paragraph"><style:paragraph-properties fo:text-indent="0in"/></style:style><style:style style:name="P2" style:family="paragraph"><style:paragraph-properties fo:margin-left="1in"/></style:style><text:list-style style:name="L1"><text:list-level-style-number text:level="1" style:num-format="1" style:num-suffix="."><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment text:label-followed-by="listtab" fo:margin-left="0.5in" fo:text-indent="-0.25in"/></style:list-level-properties></text:list-level-style-number></text:list-style>"#;
        let doc = read_content(
            r#"<text:list text:style-name="L1"><text:list-item><text:p text:style-name="P1">a</text:p></text:list-item><text:list-item><text:p text:style-name="P2">b</text:p></text:list-item></text:list>"#,
            auto,
        );
        let indents: Vec<_> = doc
            .main
            .paras
            .iter()
            .map(|p| (p.pap.left, p.pap.first))
            .collect();
        assert_eq!(indents, [(720, 0), (1440, -360)]);
    }

    #[test]
    fn lists_save_as_odt_lists_and_come_back_the_same() {
        let mut doc = Document::new();
        let normal = doc.styles.get(0).clone();
        doc.main.paras = ["One", "Inner", "Two", "Plain", "Three", "Dot", "Again"]
            .iter()
            .map(|t| Paragraph::with_text(t, normal.chp, normal.pap.clone()))
            .collect();
        let main = StoryId::Main;
        doc.toggle_list(main, 0, 2, false);
        doc.change_list_level(main, 1, 1, true);
        // Past the plain paragraph, the first list goes on.
        doc.main.paras[4].pap = doc.main.paras[2].pap.clone();
        doc.toggle_list(main, 5, 5, true);
        doc.toggle_list(main, 6, 6, false);
        doc.restart_numbering(main, 6, Some(7));
        let before = numbered_paragraphs(&doc);
        assert_eq!(
            before,
            [
                "1.|One",
                "a.|Inner",
                "2.|Two",
                "Plain",
                "3.|Three",
                "\u{2022}|Dot",
                "7.|Again"
            ]
        );
        let back = read(&crate::odt::write(&doc, 0)).unwrap();
        assert_eq!(numbered_paragraphs(&back), before);
        for i in 0..before.len() {
            let (a, b) = (&doc.main.paras[i].pap, &back.main.paras[i].pap);
            assert_eq!((a.left, a.first), (b.left, b.first), "paragraph {i}");
        }
        let again = read(&crate::odt::write(&back, 0)).unwrap();
        assert_eq!(numbered_paragraphs(&again), before);
    }

    #[test]
    fn tables_keep_cells_spans_and_widths() {
        let auto = r#"<style:style style:name="C1" style:family="table-column"><style:table-column-properties style:column-width="1in"/></style:style>"#;
        let doc = read_content(
            r#"<table:table><table:table-column table:style-name="C1" table:number-columns-repeated="2"/><table:table-row><table:table-cell table:number-columns-spanned="2"><text:p>wide</text:p></table:table-cell><table:covered-table-cell/></table:table-row><table:table-row><table:table-cell><text:p>a</text:p></table:table-cell><table:table-cell><text:p>b</text:p></table:table-cell></table:table-row></table:table>"#,
            auto,
        );
        let rows: Vec<_> = doc
            .main
            .paras
            .iter()
            .filter_map(|p| p.row.as_ref())
            .collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].cells.len(), 1);
        assert_eq!(rows[0].cells[0].width, 2880);
        assert_eq!(rows[1].cells.len(), 2);
        assert_eq!(doc.main.paras[0].text, "wide");
        assert!(!doc.main.paras.last().unwrap().pap.in_table);
    }

    /// The cell widths of each row.
    fn widths(doc: &Document) -> Vec<Vec<i32>> {
        doc.main
            .paras
            .iter()
            .filter_map(|p| p.row.as_ref())
            .map(|r| r.cells.iter().map(|c| c.width).collect())
            .collect()
    }

    const THREE_COLUMNS: &str = r#"<style:style style:name="A" style:family="table-column"><style:table-column-properties style:column-width="1in"/></style:style><style:style style:name="B" style:family="table-column"><style:table-column-properties style:column-width="2in"/></style:style><style:style style:name="C" style:family="table-column"><style:table-column-properties style:column-width="3in"/></style:style>"#;

    #[test]
    fn the_columns_covered_by_a_wide_cell_are_counted_once() {
        // A cell two columns wide and two rows tall, as LibreOffice writes
        // it: each covered column an element of its own.
        let body = r#"<table:table><table:table-column table:style-name="A"/><table:table-column table:style-name="B"/><table:table-column table:style-name="C"/><table:table-row><table:table-cell table:number-columns-spanned="2" table:number-rows-spanned="2"><text:p>wide</text:p></table:table-cell><table:covered-table-cell/><table:table-cell><text:p>c</text:p></table:table-cell></table:table-row><table:table-row><table:covered-table-cell/><table:covered-table-cell/><table:table-cell><text:p>f</text:p></table:table-cell></table:table-row></table:table>"#;
        let doc = read_content(body, THREE_COLUMNS);
        assert_eq!(widths(&doc), [[4320, 4320], [4320, 4320]]);
    }

    #[test]
    fn a_filler_cell_someone_typed_in_is_kept() {
        let body = r#"<table:table><table:table-column table:style-name="A"/><table:table-column table:style-name="B"/><table:table-row><table:table-cell xmlns:quill="urn:quill:character-styles:1" quill:filler="true"><text:p/></table:table-cell><table:table-cell><text:p>b</text:p></table:table-cell></table:table-row><table:table-row><table:table-cell quill:filler="true"><text:p>typed</text:p></table:table-cell><table:table-cell><text:p>d</text:p></table:table-cell></table:table-row></table:table>"#;
        let doc = read_content(body, THREE_COLUMNS);
        assert_eq!(widths(&doc), [vec![2880], vec![1440, 2880]]);
        assert!(doc.main.paras.iter().any(|p| p.text == "typed"));
    }

    /// The room above and below each table, one pair a row.
    fn table_room(doc: &Document) -> Vec<(i32, i32)> {
        doc.main
            .paras
            .iter()
            .filter_map(|p| p.row.as_ref())
            .map(|r| (r.spacing.before, r.spacing.after))
            .collect()
    }

    #[test]
    fn the_room_above_and_below_a_table_survives_a_save() {
        // A table of three rows, a nested one in its middle row, then a
        // table of one row with room of its own.
        let body = r#"<table:table table:style-name="T"><table:table-row><table:table-cell><text:p>a</text:p></table:table-cell></table:table-row><table:table-row><table:table-cell><table:table table:style-name="U"><table:table-row><table:table-cell><text:p>in</text:p></table:table-cell></table:table-row></table:table><text:p/></table:table-cell></table:table-row><table:table-row><table:table-cell><text:p>c</text:p></table:table-cell></table:table-row></table:table><text:p/><table:table table:style-name="U"><table:table-row><table:table-cell><text:p>one</text:p></table:table-cell></table:table-row></table:table>"#;
        let auto = r#"<style:style style:name="T" style:family="table"><style:table-properties fo:margin-top="18pt" fo:margin-bottom="36pt"/></style:style><style:style style:name="U" style:family="table"><style:table-properties fo:margin="5pt"/></style:style>"#;
        let doc = read_content(body, auto);
        let expected = [(360, 0), (100, 100), (0, 0), (0, 720), (100, 100)];
        assert_eq!(table_room(&doc), expected);
        let back = read(&crate::odt::write(&doc, 0)).unwrap();
        assert_eq!(table_room(&back), expected);
    }

    #[test]
    fn a_comment_in_a_footnote_goes_on_the_footnote_mark() {
        let c = content(
            r#"<text:p>See<text:note text:note-class="footnote"><text:note-body><text:p>Note<office:annotation><dc:creator>Ada</dc:creator><text:p>Odd.</text:p></office:annotation></text:p></text:note-body></text:note> on.</text:p>"#,
            "",
        );
        let c = xml::parse(c.as_bytes()).unwrap();
        let (doc, report) = build(&c, None, None, None, &|_| None, &|_| None).unwrap();
        assert_eq!(doc.main.paras[0].text, "See\u{E003}\u{E004} on.");
        assert_eq!(doc.notes.paras[0].text, "\u{E003}Note");
        assert_eq!(doc.annotations.paras[0].text, "\u{E004} Odd.");
        assert_eq!(report.notes(), [notes::NOTE_COMMENTS]);
    }

    #[test]
    fn floating_text_boxes_become_frames_before_their_paragraph() {
        let doc = read_content(
            r#"<text:p>Body<draw:frame draw:style-name="fr1" text:anchor-type="paragraph" svg:width="2in"><draw:text-box><text:p>Aside</text:p></draw:text-box></draw:frame></text:p><draw:frame draw:style-name="fr2" text:anchor-type="page" svg:x="1in" svg:y="2in" svg:width="1in"><draw:text-box><text:p>Placed</text:p></draw:text-box></draw:frame><text:p>Next</text:p>"#,
            r#"<style:style style:name="fr1" style:family="graphic"><style:graphic-properties style:horizontal-pos="right" style:horizontal-rel="paragraph" fo:margin-left="0.1in"/></style:style><style:style style:name="fr2" style:family="graphic"><style:graphic-properties style:horizontal-pos="from-left" style:horizontal-rel="page" style:vertical-pos="from-top" style:vertical-rel="page"/></style:style>"#,
        );
        let texts: Vec<&str> = doc.main.paras.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["Aside", "Body", "Placed", "Next"]);
        let aside = doc.main.paras[0].pap.frame.unwrap();
        assert_eq!(
            (aside.h, aside.h_rel, aside.v, aside.width, aside.from_text),
            (
                FrameH::Right,
                FrameRel::Column,
                FrameV::InLine,
                Some(2880),
                144
            )
        );
        let placed = doc.main.paras[2].pap.frame.unwrap();
        assert_eq!(
            (placed.h, placed.h_rel, placed.v, placed.v_rel),
            (
                FrameH::At(1440),
                FrameRel::Page,
                FrameV::At(2880),
                FrameRel::Page
            )
        );
        assert!(doc.main.paras[1].pap.frame.is_none());
    }

    #[test]
    fn linked_sections_show_their_saved_copy() {
        let c = content(
            r#"<text:section text:name="part.odt"><text:section-source xlink:href="../part.odt"/><text:p>Saved copy</text:p></text:section>"#,
            "",
        );
        let c = xml::parse(c.as_bytes()).unwrap();
        let (doc, report) = build(&c, None, None, None, &|_| None, &|_| None).unwrap();
        assert_eq!(doc.main.paras[0].text, "Saved copy");
        assert_eq!(report.notes(), [notes::LINKED_SECTIONS]);
    }

    #[test]
    fn notes_and_annotations_get_their_own_stories() {
        let doc = read_content(
            r#"<text:p>See<text:note text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>The note.</text:p></text:note-body></text:note> here<office:annotation><dc:creator>Ada Lovelace</dc:creator><dc:date>2026-10-21T10:00:00</dc:date><text:p>Check this.</text:p></office:annotation>.</text:p>"#,
            "",
        );
        let p = &doc.main.paras[0];
        assert!(p.text.contains(chars::FOOTNOTE));
        assert!(p.text.contains(chars::ANNOTATION));
        assert!(doc.notes.paras[0].text.ends_with("The note."));
        assert!(doc.annotations.paras[0].text.ends_with("Check this."));
        let info = doc.annotation_info.values().next().unwrap();
        assert_eq!(
            (info.initials.as_str(), info.date.as_str()),
            ("AL", "2026-10-21T10:00:00")
        );
    }

    #[test]
    fn frame_text_follows_its_paragraph_and_fields_become_quills() {
        let doc = read_content(
            r#"<text:p>Page <text:page-number>3</text:page-number><draw:frame><draw:text-box><text:p>boxed</text:p></draw:text-box></draw:frame></text:p><text:p>after</text:p>"#,
            "",
        );
        let texts: Vec<&str> = doc.main.paras.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["Page \u{E000}", "boxed", "after"]);
    }

    #[test]
    fn deleted_text_and_index_templates_are_not_read() {
        let doc = read_content(
            r#"<text:tracked-changes><text:changed-region><text:deletion><text:p>gone</text:p></text:deletion></text:changed-region></text:tracked-changes><text:p>kept</text:p>"#,
            "",
        );
        assert_eq!(doc.main.paras.len(), 1);
        assert_eq!(doc.main.paras[0].text, "kept");
    }

    #[test]
    fn style_names_land_on_word_51_styles() {
        assert_eq!(quill_style_name("Standard"), "Normal");
        assert_eq!(quill_style_name("Contents 2"), "toc 2");
        assert_eq!(quill_style_name("Footnote"), "footnote text");
        assert_eq!(quill_style_name("Heading 1"), "Heading 1");
        assert_eq!(decode_name("Heading_20_1"), "Heading 1");
        assert_eq!(decode_name("My_Style"), "My_Style");
    }

    #[test]
    fn base64_decodes_pictures() {
        assert_eq!(base64_decode("aGVs\nbG8=").unwrap(), b"hello");
        assert!(base64_decode("not*base64").is_none());
    }

    #[test]
    fn repeated_picture_files_are_converted_once() {
        let gif = base64_decode("R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==").unwrap();
        let c = xml::parse(
            content(
                r#"<text:p><draw:frame text:anchor-type="as-char"><draw:image xlink:href="Pictures/a.gif"/></draw:frame></text:p><text:p><draw:frame text:anchor-type="as-char"><draw:image xlink:href="Pictures/a.gif"/></draw:frame></text:p>"#,
                "",
            )
            .as_bytes(),
        )
        .unwrap();
        let (doc, _) = build(&c, None, None, None, &|_| Some(gif.clone().into()), &|_| {
            Some(gif.len())
        })
        .unwrap();
        let Object::Picture(picture) = &doc.objects[0] else {
            panic!("pictures were not read")
        };
        assert_eq!(doc.objects.len(), 1);
        assert_eq!(picture.format, quill_core::ImageFormat::Png);
        assert_eq!(doc.main.paras[0].runs[0].chp.object, 1);
        assert_eq!(doc.main.paras[1].runs[0].chp.object, 1);
    }

    #[test]
    fn rows_repeated_inside_repeated_rows_are_refused() {
        // A thousand rows of a thousand rows, 20 deep, with nothing in them.
        let open =
            r#"<table:table><table:table-row table:number-rows-repeated="1000"><table:table-cell>"#;
        let close = "</table:table-cell></table:table-row></table:table>";
        let body = format!("{}{}", open.repeat(20), close.repeat(20));
        let c = xml::parse(content(&body, "").as_bytes()).unwrap();
        let err = build(&c, None, None, None, &|_| None, &|_| None)
            .err()
            .unwrap();
        assert!(err.contains("table cells"), "{err}");
    }

    #[test]
    fn a_picture_in_repeated_rows_is_decoded_once() {
        let table = |image: &str| {
            format!(
                r#"<table:table><table:table-row table:number-rows-repeated="50"><table:table-cell><text:p><draw:frame svg:width="1in" svg:height="1in">{image}</draw:frame></text:p></table:table-cell></table:table-row></table:table>"#
            )
        };
        // Written in the document itself.
        let inline = "<draw:image><office:binary-data>bm90IGEgcGljdHVyZQ==</office:binary-data></draw:image>";
        let c = xml::parse(content(&table(inline), "").as_bytes()).unwrap();
        let before = super::frames::INLINE_DECODES.get();
        build(&c, None, None, None, &|_| None, &|_| None).unwrap();
        assert_eq!(super::frames::INLINE_DECODES.get() - before, 1);
        // In the package, under several spellings of its name.
        let body: String = ["Pictures/a.png", "./Pictures/a.png", "PICTURES/A.PNG"]
            .map(|h| table(&format!(r#"<draw:image xlink:href="{h}"/>"#)))
            .concat();
        let c = xml::parse(content(&body, "").as_bytes()).unwrap();
        let reads = std::cell::Cell::new(0);
        let picture = |_: &str| {
            reads.set(reads.get() + 1);
            Some(crate::tests::png().into())
        };
        build(&c, None, None, None, &picture, &|_| Some(50)).unwrap();
        assert_eq!(reads.get(), 1);
    }
}
