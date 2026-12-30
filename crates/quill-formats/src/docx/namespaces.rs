//! The XML namespaces of a .docx that Quill looks for. The elements of Word's
//! text are in one of two: that of the transitional form of the format, which
//! nearly every file has, or that of the ISO strict form.

use quick_xml::name::{Namespace, ResolveResult};

pub(super) const WORD: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
/// The same elements in the ISO strict form of the format.
pub(super) const WORD_STRICT: &str = "http://purl.oclc.org/ooxml/wordprocessingml/main";
/// What later versions of Word add to them, such as the look of a control.
pub(super) const WORD_2012: &str = "http://schemas.microsoft.com/office/word/2012/wordml";
/// Attributes that name a relationship.
pub(super) const RELATIONSHIPS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
/// The same in the ISO strict form of the format.
pub(super) const RELATIONSHIPS_STRICT: &str =
    "http://purl.oclc.org/ooxml/officeDocument/relationships";
pub(super) const XML: &str = "http://www.w3.org/XML/1998/namespace";

/// Whether `space` is that of Word's text, in either form.
pub(super) fn is_word(space: &ResolveResult) -> bool {
    is_either(space, WORD, WORD_STRICT)
}

/// Whether `space` is that of relationships, in either form.
pub(super) fn is_relationships(space: &ResolveResult) -> bool {
    is_either(space, RELATIONSHIPS, RELATIONSHIPS_STRICT)
}

fn is_either(space: &ResolveResult, transitional: &str, strict: &str) -> bool {
    matches!(space, ResolveResult::Bound(Namespace(uri)) if *uri == transitional || *uri == strict)
}

/// Whether the part `xml` names the strict form anywhere.
pub(super) fn is_strict(xml: &str) -> bool {
    xml.contains(WORD_STRICT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use quick_xml::NsReader;
    use quick_xml::events::Event;

    /// What `test` says of the element `<x:a>` with `x` for `uri`.
    fn holds(uri: &str, test: fn(&ResolveResult) -> bool) -> bool {
        let xml = format!(r#"<x:a xmlns:x="{uri}"/>"#);
        let mut reader = NsReader::from_str(&xml);
        let (space, event) = reader.read_resolved_event().unwrap();
        assert!(matches!(event, Event::Empty(_)));
        test(&space)
    }

    /// The names are the format's own, so they are written out here again.
    #[test]
    fn both_forms_of_the_format_are_known() {
        let transitional = "http://schemas.openxmlformats.org";
        let strict = "http://purl.oclc.org/ooxml";
        let cases = [
            (
                format!("{transitional}/wordprocessingml/2006/main"),
                true,
                false,
            ),
            (format!("{strict}/wordprocessingml/main"), true, false),
            (
                format!("{transitional}/officeDocument/2006/relationships"),
                false,
                true,
            ),
            (
                format!("{strict}/officeDocument/relationships"),
                false,
                true,
            ),
            (format!("{transitional}/drawingml/2006/main"), false, false),
            (format!("{strict}/wordprocessingml/2006/main"), false, false),
            (WORD_2012.to_string(), false, false),
            ("urn:q".to_string(), false, false),
        ];
        for (uri, word, relationships) in cases {
            assert_eq!(holds(&uri, is_word), word, "{uri}");
            assert_eq!(holds(&uri, is_relationships), relationships, "{uri}");
        }
        assert!(is_strict(&format!(r#"<w:p xmlns:w="{WORD_STRICT}"/>"#)));
        assert!(!is_strict(&format!(r#"<w:p xmlns:w="{WORD}"/>"#)));
    }

    /// Nothing without a prefix that means something is Word's.
    #[test]
    fn an_element_in_no_namespace_is_not_words() {
        let mut reader = NsReader::from_str("<p/>");
        let (space, _) = reader.read_resolved_event().unwrap();
        assert!(!is_word(&space) && !is_relationships(&space));
    }
    /// The writer has them in a longer text of its own.
    #[test]
    fn the_namespaces_written_are_the_ones_looked_for() {
        let bytes = crate::docx::write(&quill_core::text::from_plain_text("Text"), 0);
        let zip = crate::zip::Archive::open(&bytes).unwrap();
        let xml = zip.read("word/document.xml").unwrap().unwrap();
        let xml = String::from_utf8(xml).unwrap();
        let ours = format!(r#"<w:document xmlns:w="{WORD}" xmlns:r="{RELATIONSHIPS}" "#);
        assert!(xml.contains(&ours));
        assert!(!is_strict(&xml));
    }
}
