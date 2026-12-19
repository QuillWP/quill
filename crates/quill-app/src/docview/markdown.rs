//! Markdown files: a document opened from or saved to Markdown is an
//! ordinary document in the window. Only list marks and quotes behave a
//! little differently in one (see lists.rs).

use super::DocView;

impl DocView {
    /// Whether the window's file is Markdown.
    pub fn is_markdown_file(&self) -> bool {
        self.path
            .as_deref()
            .and_then(quill_formats::Format::from_path)
            == Some(quill_formats::Format::Markdown)
    }
}
