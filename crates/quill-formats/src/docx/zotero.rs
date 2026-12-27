//! Zotero's citations and bibliographies in Word documents, as its Word
//! plugin keeps them: an ADDIN field for each, whose instruction holds the
//! code, and Zotero's settings for the document split over custom document
//! properties. A document can go back and forth between Quill and Word with
//! its citations live in both.

use super::write::esc;
use crate::xml::Element;
use std::fmt::Write;

/// What comes before the code in a field's instruction.
const ADDIN: &str = "ADDIN ZOTERO_";
/// The properties holding the settings: this and a number from 1.
const PREF: &str = "ZOTERO_PREF_";
/// Word cuts a text property off after this many characters.
const MAX_PROPERTY: usize = 255;
/// How each program's fields are named in the settings. Zotero refuses a
/// document whose fields are of a kind the program asking does not have.
const QUILL_FIELDS: &str = "Http";
const WORD_FIELDS: &str = "Field";

pub(super) const CUSTOM_PART: &str = "docProps/custom.xml";
pub(super) const CUSTOM_TYPE: &str = r#"<Override PartName="/docProps/custom.xml" ContentType="application/vnd.openxmlformats-officedocument.custom-properties+xml"/>"#;
pub(super) const CUSTOM_REL: &str = r#"<Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom-properties" Target="docProps/custom.xml"/>"#;

/// The number of the code in a field instruction, or 0 when the field is
/// not Zotero's.
pub(super) fn field_code(instr: &str) -> u32 {
    instr
        .trim()
        .strip_prefix(ADDIN)
        .map_or(0, quill_core::zotero::intern)
}

/// Starts the field for the code `id`, inside the tracked change whose tags
/// are `change`. Returns `id`, or 0 when there is none and the text stays
/// plain.
pub(super) fn start_field(id: u32, change: &(String, String), out: &mut String) -> u32 {
    let Some(code) = quill_core::zotero::code(id) else {
        return 0;
    };
    let _ = write!(
        out,
        r#"{}<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> {ADDIN}{} </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>{}"#,
        change.0,
        esc(&code),
        change.1
    );
    id
}

/// Ends the field `id`, if it is one, inside the same `change`.
pub(super) fn end_field(id: u32, change: &(String, String), out: &mut String) {
    if id != 0 {
        out.push_str(&change.0);
        out.push_str(r#"<w:r><w:fldChar w:fldCharType="end"/></w:r>"#);
        out.push_str(&change.1);
    }
}

/// `data` with its fields of the kind `to`.
fn with_field_type(data: &str, from: &[&str], to: &str) -> String {
    let mut out = data.to_string();
    for from in from {
        out = out
            .replace(
                &format!(r#"name="fieldType" value="{from}""#),
                &format!(r#"name="fieldType" value="{to}""#),
            )
            .replace(
                &format!(r#""fieldType":"{from}""#),
                &format!(r#""fieldType":"{to}""#),
            );
    }
    out
}

/// `docProps/custom.xml` holding the settings `data`.
pub(super) fn custom_xml(data: &str) -> String {
    let data = with_field_type(data, &[QUILL_FIELDS], WORD_FIELDS);
    let chars: Vec<char> = data.chars().collect();
    let mut out = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/custom-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes">"#,
    );
    for (i, piece) in chars.chunks(MAX_PROPERTY).enumerate() {
        let piece: String = piece.iter().collect();
        let _ = write!(
            out,
            r#"<property fmtid="{{D5CDD505-2E9C-101B-9397-08002B2CF9AE}}" pid="{}" name="{PREF}{}"><vt:lpwstr>{}</vt:lpwstr></property>"#,
            i + 2,
            i + 1,
            esc(&piece)
        );
    }
    out.push_str("</Properties>");
    out
}

/// The settings in a document's custom properties, or "".
pub(super) fn read_custom(root: &Element) -> String {
    let mut pieces: Vec<(u32, String)> = root
        .children_named("property")
        .filter_map(|p| {
            let n = p.attr("name")?.strip_prefix(PREF)?.parse().ok()?;
            Some((n, p.elements().next()?.text()))
        })
        .collect();
    pieces.sort_by_key(|(n, _)| *n);
    let data: String = pieces.into_iter().map(|(_, text)| text).collect();
    if data.len() > quill_core::zotero::MAX_DATA_BYTES {
        return String::new();
    }
    with_field_type(&data, &[WORD_FIELDS, "Bookmark"], QUILL_FIELDS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_core::zotero::{Look, Piece};
    use quill_core::{CharProps, Document, Position, StoryId};

    const DATA: &str = r#"<data data-version="3" zotero-version="7.0"><session id="aB"/><style id="http://www.zotero.org/styles/apa" hasBibliography="1"/><prefs><pref name="fieldType" value="Http"/><pref name="note" value="é&amp;&quot;"/></prefs></data>"#;

    fn piece(text: &str, italic: bool) -> Piece {
        let look = Look {
            italic,
            ..Look::default()
        };
        Piece {
            text: text.into(),
            look,
        }
    }

    /// A citation in the text, one in a footnote and a bibliography.
    fn sample() -> Document {
        let mut doc = quill_core::text::from_plain_text("One here, two there.\nEnd");
        let chp = CharProps::default();
        let item = |n: u32| {
            quill_core::zotero::intern(&format!(
                r#"ITEM CSL_CITATION {{"citationID":"t{n}","note":"a < b & \"c\""}}"#
            ))
        };
        let bib = quill_core::zotero::intern(r#"BIBL {"uncited":[]} CSL_BIBLIOGRAPHY"#);
        for (at, id, note) in [
            (Position::new(1, 3), bib, false),
            (Position::new(0, 19), item(2), true),
            (Position::new(0, 8), item(1), false),
        ] {
            doc.insert_zotero_field(StoryId::Main, at, chp, id, note)
                .unwrap();
        }
        let text = [
            vec![vec![
                piece("(", false),
                piece("Ants", true),
                piece(", 2001)", false),
            ]],
            vec![vec![piece("Bees", true), piece(", 2002.", false)]],
            vec![
                vec![piece("Ants. ", false), piece("A Book", true)],
                vec![piece("Bees. ", false), piece("B Book", true)],
                vec![piece("Wasps.", false)],
            ],
        ];
        for (i, t) in text.iter().enumerate() {
            let f = doc.zotero_fields()[i].clone();
            doc.set_zotero_text(&f, t);
        }
        doc.set_zotero_data(DATA);
        doc
    }

    fn shape(doc: &Document) -> Vec<(String, String, usize)> {
        doc.zotero_fields()
            .iter()
            .map(|f| (f.code().to_string(), doc.zotero_text(f), f.note))
            .collect()
    }

    #[test]
    fn fields_and_settings_come_back_from_word_and_qwp_files() {
        let doc = sample();
        let want = shape(&doc);
        assert_eq!(want.len(), 3);
        assert_eq!(want[0].1, "(Ants, 2001)");
        assert_eq!((want[1].1.as_str(), want[1].2), ("Bees, 2002.", 1));
        assert_eq!(want[2].1, "Ants. A Book\nBees. B Book\nWasps.");

        let docx = crate::docx::write(&doc, 0);
        let back = crate::docx::read(&docx).unwrap();
        assert_eq!(shape(&back), want);
        assert_eq!(back.props.zotero_data, DATA);
        let look = |d: &Document| d.main.paras[0].chp_of_char(9).italic;
        assert!(look(&doc) && look(&back));
        let note = |d: &Document| {
            let f = d.zotero_fields()[1].clone();
            d.notes.paras[f.start.para]
                .chp_of_char(f.start.offset)
                .italic
        };
        assert!(note(&doc) && note(&back));

        assert!(crate::native_check(&doc).is_none());
        let qwp = crate::native::read(&crate::native::write(&doc, 0)).unwrap();
        assert_eq!(shape(&qwp), want);
        assert_eq!(qwp.props.zotero_data, DATA);
    }

    #[test]
    fn a_bibliography_ends_in_the_empty_paragraph_after_it() {
        let body = |doc: &Document| {
            let docx = crate::docx::write(doc, 0);
            let zip = crate::zip::Archive::open(&docx).unwrap();
            let xml = zip.read("word/document.xml").unwrap().unwrap();
            let count = |s: &str| String::from_utf8_lossy(&xml).matches(s).count();
            assert_eq!(count(r#""begin""#), count(r#""end""#));
            let end = r#"</w:pPr><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#;
            (count(end), crate::docx::read(&docx).unwrap())
        };
        // With no empty paragraph the field ends with the last entry.
        let mut doc = sample();
        assert_eq!(body(&doc).0, 0);
        let last = doc.zotero_fields()[2].end;
        doc.split_paragraph(StoryId::Main, last);
        assert!(doc.main.paras[last.para + 1].text.is_empty());
        let (ends, back) = body(&doc);
        assert_eq!(ends, 1);
        assert_eq!(shape(&back), shape(&doc));
        assert_eq!(back.main.paras.len(), doc.main.paras.len());
        assert_eq!(body(&back).0, 1);
    }

    #[test]
    fn word_sees_its_own_kind_of_field() {
        let docx = crate::docx::write(&sample(), 0);
        let zip = crate::zip::Archive::open(&docx).unwrap();
        let part = |name: &str| String::from_utf8(zip.read(name).unwrap().unwrap()).unwrap();
        let custom = part(CUSTOM_PART);
        assert!(
            custom.contains("fieldType&quot; value=&quot;Field&quot;")
                || custom.contains(r#"fieldType" value="Field""#),
            "{custom}"
        );
        assert!(part("[Content_Types].xml").contains("custom-properties"));
        assert!(part("_rels/.rels").contains(CUSTOM_PART));
        let body = part("word/document.xml");
        assert!(body.contains(" ADDIN ZOTERO_ITEM CSL_CITATION {"));
        assert!(body.contains(" ADDIN ZOTERO_BIBL {"));
        let count = |s: &str| body.matches(s).count();
        assert_eq!(
            count(r#"fldCharType="begin""#),
            count(r#"fldCharType="end""#)
        );
        // A document Zotero has not touched has none of this.
        let plain = crate::docx::write(&Document::new(), 0);
        let zip = crate::zip::Archive::open(&plain).unwrap();
        assert!(zip.read(CUSTOM_PART).unwrap().is_none());
    }

    #[test]
    fn a_tracked_citation_goes_with_its_field_when_rejected() {
        let field = |text: &str| {
            format!(
                r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> ADDIN ZOTERO_ITEM CSL_CITATION {{"b":1}} </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>{text}<w:r><w:fldChar w:fldCharType="end"/></w:r>"#
            )
        };
        let ins = |x: &str| {
            format!(r#"<w:ins w:id="1" w:author="A" w:date="2026-01-01T00:00:00Z">{x}</w:ins>"#)
        };
        let run = |t: &str| format!("<w:r><w:t>{t}</w:t></w:r>");
        // Zotero's text for the citation when every insertion is rejected.
        let rejected = |body: &str| {
            let doc = crate::docx::tests_read_body(&format!("<w:p>{body}</w:p>"));
            let zip = crate::docx::write(&doc, 0);
            let zip = crate::zip::Archive::open(&zip).unwrap();
            let xml = zip.read("word/document.xml").unwrap().unwrap();
            let mut xml = String::from_utf8(xml).unwrap();
            while let Some(at) = xml.find("<w:ins ") {
                let end = at + xml[at..].find("</w:ins>").unwrap() + "</w:ins>".len();
                xml.replace_range(at..end, "");
            }
            let count = |s: &str| xml.matches(s).count();
            (count("fldChar "), count("ZOTERO_ITEM"))
        };
        assert_eq!(rejected(&ins(&field(&run("(Ants)")))), (0, 0));
        // Partly inserted: the field stays whole.
        let part = field(&format!("{}{}", ins(&run("(An")), run("ts)")));
        assert_eq!(rejected(&part), (3, 1));
        assert_eq!(rejected(&field(&run("(Ants)"))), (3, 1));
    }

    #[test]
    fn a_field_word_split_into_runs_reads_whole() {
        let doc = crate::docx::tests_read_body(
            r#"<w:p><w:r><w:t xml:space="preserve">See </w:t></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> ADDIN ZOTERO_ITEM CSL_</w:instrText></w:r><w:r><w:instrText>CITATION {"a":1} </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>(Ant</w:t></w:r><w:r><w:rPr><w:i/></w:rPr><w:t>s)</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:t>.</w:t></w:r></w:p>"#,
        );
        assert_eq!(
            shape(&doc),
            [(r#"ITEM CSL_CITATION {"a":1}"#.into(), "(Ants)".into(), 0)]
        );
        assert_eq!(doc.main.paras[0].text, "See (Ants).");
    }
}
