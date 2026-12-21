//! A copy of a view's text and layout, for painting formatting that is only
//! being tried. The real document and its layout are left alone.

use super::{DocView, PaginationState, ParagraphCache, StoryLayout, drawing};
use quill_core::Document;

/// What painting reads that follows from the document.
pub(crate) struct Draft {
    doc: Document,
    caption_look: drawing::CaptionLook,
    caption_lines: Vec<usize>,
    status_count: quill_core::text::WordCount,
    status_paras: quill_core::text::StatusCounts,
    list_labels: Vec<Option<quill_core::numbering::ListLabel>>,
    collapsed: Vec<bool>,
    layout_cache: ParagraphCache,
    pagination: PaginationState,
    story_layout: StoryLayout,
    toc_stale: bool,
    toc_rounds: u8,
    text_generation: u64,
    geometry_generation: u64,
}

impl DocView {
    /// A draft of `doc`, this view's document with the formatting being
    /// tried. It starts from this view's layout, so only what `doc` records
    /// as changed is laid out again. The view's layout must be up to date.
    pub(crate) fn draft(&self, doc: Document) -> Draft {
        Draft {
            doc,
            caption_look: self.caption_look.clone(),
            caption_lines: self.caption_lines.clone(),
            status_count: self.status_count,
            status_paras: self.status_paras.clone(),
            list_labels: self.list_labels.clone(),
            collapsed: self.outline_state.collapsed.clone(),
            layout_cache: self.layout_cache.clone(),
            pagination: self.pagination.clone(),
            story_layout: self.story_layout.clone(),
            toc_stale: self.toc_stale,
            toc_rounds: self.toc_rounds,
            text_generation: self.text_generation,
            geometry_generation: self.geometry_generation,
        }
    }

    /// Trade places with `draft`: once to show it, again to put it away.
    pub(crate) fn swap_draft(&mut self, draft: &mut Draft) {
        use std::mem::swap;
        swap(&mut self.doc, &mut draft.doc);
        swap(&mut self.caption_look, &mut draft.caption_look);
        swap(&mut self.caption_lines, &mut draft.caption_lines);
        swap(&mut self.status_count, &mut draft.status_count);
        swap(&mut self.status_paras, &mut draft.status_paras);
        swap(&mut self.list_labels, &mut draft.list_labels);
        swap(&mut self.outline_state.collapsed, &mut draft.collapsed);
        swap(&mut self.layout_cache, &mut draft.layout_cache);
        swap(&mut self.pagination, &mut draft.pagination);
        swap(&mut self.story_layout, &mut draft.story_layout);
        swap(&mut self.toc_stale, &mut draft.toc_stale);
        swap(&mut self.toc_rounds, &mut draft.toc_rounds);
        swap(&mut self.text_generation, &mut draft.text_generation);
        swap(
            &mut self.geometry_generation,
            &mut draft.geometry_generation,
        );
    }
}
