//! The suggested format for a document without a writable path.

use quill_base::settings::{self, SaveFormat};
use quill_formats::Format;
use std::path::Path;

pub(super) fn for_unsaved(path: Option<&Path>) -> Format {
    if path.is_some() {
        return Format::Docx;
    }
    match settings::with(|s| s.save_format).unwrap_or_default() {
        SaveFormat::Quill => Format::Quill,
        SaveFormat::Word => Format::Docx,
        SaveFormat::OpenDocument => Format::Odt,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_format_is_for_new_documents_only() {
        let before = settings::get();
        for (saved, format) in [
            (None, Format::Docx),
            (Some(SaveFormat::Quill), Format::Quill),
            (Some(SaveFormat::Word), Format::Docx),
            (Some(SaveFormat::OpenDocument), Format::Odt),
        ] {
            settings::update(|s| s.save_format = saved);
            assert_eq!(for_unsaved(None), format);
            assert_eq!(for_unsaved(Some(Path::new("Old.dot"))), Format::Docx);
        }
        settings::update(|s| *s = before);
    }
}
