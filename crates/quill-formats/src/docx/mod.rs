//! Office Open XML word processing documents (.docx).

mod align;
mod application;
mod bookmarks;
mod cells;
mod changes;
mod cited;
mod commented;
mod controls;
mod elements;
mod fields;
mod headers;
mod history;
pub(crate) mod kept;
pub mod names;
mod namespaces;
mod new_lists;
mod new_styles;
mod numbers;
pub mod package;
mod paragraph_format;
mod parts;
pub mod patch;
mod pieces;
pub mod read;
mod relink;
mod restored;
mod solids;
pub mod source;
pub(crate) mod sources;
mod spans;
mod together;
mod toggle;
mod track_setting;
mod weave;
pub(crate) mod word_settings;
pub mod write;
pub(crate) mod write_bookmarks;
pub(crate) mod write_fields;
mod zotero;

pub use read::{read, read_fields};
pub use write::write;

/// Read a document whose body is `body_xml`, for tests.
#[cfg(test)]
pub fn tests_read_body(body_xml: &str) -> quill_core::Document {
    let doc = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body_xml}</w:body></w:document>"#
    );
    let mut z = crate::zip::Writer::new(0);
    z.add("word/document.xml", doc.as_bytes());
    read(&z.finish()).expect("test document reads")
}
