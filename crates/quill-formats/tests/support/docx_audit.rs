//! DOCX packages holding things Quill does not keep, for the preservation
//! tests and the `docx_audit` example.
use quill_formats::{docx, zip};

/// One plain paragraph, "First".
pub const PLAIN: &str = "<w:p><w:r><w:t>First</w:t></w:r></w:p>";

/// A paragraph to edit beside a bookmark, a content control and an equation.
pub const RICH: &str = r#"<w:p><w:r><w:t>First</w:t></w:r></w:p>
<w:p w:rsidR="11223344" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" w14:paraId="1234ABCD">
<w:bookmarkStart w:id="17" w:name="AuditBookmark"/>
<w:r><w:rPr><w:b/><w:kern w:val="26"/></w:rPr><w:t>Target</w:t></w:r>
<w:bookmarkEnd w:id="17"/></w:p>
<w:p><w:sdt><w:sdtPr><w:tag w:val="AuditControl"/><w:id w:val="123"/><w:text/></w:sdtPr>
<w:sdtContent><w:r><w:t>Editable</w:t></w:r></w:sdtContent></w:sdt></w:p>
<w:p><m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math">
<m:f><m:num><m:r><m:t>7</m:t></m:r></m:num><m:den><m:r><m:t>9</m:t></m:r></m:den></m:f></m:oMath></w:p>"#;

/// A DOCX package whose body is `body`, related to a custom XML part that
/// Quill has no reader for.
pub fn package(body: &str) -> Vec<u8> {
    let base = docx::write(&quill_core::Document::new(), 0);
    let source = zip::Archive::open(&base).unwrap();
    let mut out = zip::Writer::new(0);
    for name in source.names() {
        let mut data = source.read(name).unwrap().unwrap();
        if name == "word/document.xml" {
            let mut xml = String::from_utf8(data).unwrap();
            let start = xml.find("<w:body>").unwrap() + "<w:body>".len();
            let end = xml[start..].find("<w:sectPr").unwrap() + start;
            xml.replace_range(start..end, body);
            data = xml.into_bytes();
        } else if name == "word/_rels/document.xml.rels" {
            data = String::from_utf8(data).unwrap().replace("</Relationships>",
                r#"<Relationship Id="rIdAudit" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/customXml" Target="../customXml/item7.xml"/></Relationships>"#).into_bytes();
        }
        out.add(name, &data);
    }
    out.add(
        "customXml/item7.xml",
        br#"<record xmlns="urn:example:audit">AuditRecord</record>"#,
    );
    out.finish()
}
