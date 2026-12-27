//! Showing formatting in the document before it is kept: the toolbar's Font
//! Color palette and the Borders and Shading dialog.

use super::WinState;
use crate::format_dialogs::Which;
use quill_layout::fonts::Fonts;
use quill_view::docview::{DocView, Draft};

/// What a draft was made from. It is made again when any of this changes.
#[derive(PartialEq)]
pub(super) struct PreviewKey {
    choice: String,
    sel: quill_core::Selection,
    text: u64,
    table_edits: usize,
}

impl WinState {
    fn table_border_edits(&self) -> &[crate::border_dialog::BorderEdit] {
        self.dialogs
            .iter()
            .rev()
            .find_map(|(which, _)| match which {
                Which::TableProperties(st) => Some(st.border_edits.as_slice()),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// The formatting being tried, if any.
    fn preview_choice(&self) -> Option<String> {
        if let Some((Which::Border(state), dialog)) = self.dialogs.last()
            && crate::border_dialog::has_preview(state, dialog)
        {
            let space = dialog.field_text("space");
            return Some(format!("{state:?} {space} {}", dialog.selected("applyto")));
        }
        if !self.table_border_edits().is_empty() {
            return Some(String::new());
        }
        let color = self.tool_palette_preview()?;
        (!self.view.sel.is_empty()).then(|| format!("{color:?}"))
    }

    /// The document with the formatting being tried, as a copy.
    pub(super) fn preview_document(&self) -> Option<quill_core::Document> {
        self.preview_choice()?;
        let mut doc = self.view.doc.snapshot_for_save();
        doc.header_section = self.view.doc.header_section;
        let mut view = DocView::new(doc, String::new());
        view.sel = self.view.sel;
        for edit in self.table_border_edits() {
            edit.apply(&mut view);
        }
        if let Some((Which::Border(state), dialog)) = self.dialogs.last() {
            if crate::border_dialog::has_preview(state, dialog) {
                if let Some(edit) = crate::border_dialog::read_edit(state, dialog) {
                    edit.apply(&mut view);
                } else if self.table_border_edits().is_empty() {
                    return None;
                }
            }
        } else if self.table_border_edits().is_empty() {
            view.set_color(self.tool_palette_preview()?);
        }
        Some(view.doc)
    }

    /// Put the draft in the view for painting. The caller hands it back to
    /// `hide_preview` once painted, so everything else sees the real
    /// document.
    pub(super) fn show_preview(&mut self, fonts: &mut Fonts) -> Option<(PreviewKey, Draft)> {
        let Some(choice) = self.preview_choice() else {
            self.preview = None;
            return None;
        };
        self.view.update_layout(fonts);
        let key = PreviewKey {
            choice,
            sel: self.view.sel,
            text: self.view.text_generation,
            table_edits: self.table_border_edits().len(),
        };
        let mut shown = match self.preview.take() {
            Some(kept) if kept.0 == key => kept,
            _ => {
                let doc = self.preview_document()?;
                (key, self.view.draft(doc))
            }
        };
        self.view.swap_draft(&mut shown.1);
        self.view.update_layout(fonts);
        Some(shown)
    }

    pub(super) fn hide_preview(&mut self, shown: Option<(PreviewKey, Draft)>) {
        if let Some(mut shown) = shown {
            self.view.swap_draft(&mut shown.1);
            self.preview = Some(shown);
        }
    }
}
