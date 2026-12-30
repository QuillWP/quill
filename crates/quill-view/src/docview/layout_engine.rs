//! Pagination, section geometry, headers, footers, and layout invalidation.

use super::drawing::{Painter, draw_border_box, paint_paragraph};
use super::floating_tables::TableClear;
use super::{
    Block, BoxedRow, DocView, MAIN, MergedDiagonals, NestedRow, RowGeom, SECTION_PAD, TEXT_LEFT,
    comment_cards, drawing, fields, next_generation, notes,
};
use quill_core::document::StoryId;
use quill_core::para::{Mark, Paragraph, chars};
use quill_core::props::Twips;
use quill_core::props::{Align, CellProps, Padding, Rgb, RowProps, VAlign};
use quill_core::table;
use quill_layout::paginate::Keeps;
use quill_layout::{Fonts, Joins, LayoutOptions, ParaLayout, layout_paragraph_joined, paginate};

/// What a header or footer layout depends on besides its text and page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct HfBasis {
    width: u32,
    default_tab: u32,
    show_hidden: bool,
    show_changes: bool,
    /// What the page count field shows.
    pages: u32,
}

/// What `place` builds while walking the paragraphs.
pub(super) struct PlaceBuild {
    pub tops: Vec<f32>,
    xs: Vec<f32>,
    pub blocks: Vec<Block>,
    frames: Vec<super::frames::FrameBox>,
    clears: Vec<quill_layout::Clear>,
    /// Floating tables: their rows, and what each one keeps clear.
    floats: Vec<Vec<Block>>,
    pub table_clears: Vec<TableClear>,
    /// The first of `blocks` not yet moved clear of the floating tables.
    pub unsettled: usize,
    want_wrap: Vec<Vec<quill_layout::Clear>>,
    /// The foot of the floating objects on the page being filled.
    floor: f32,
    want_break_pad: Vec<(usize, f32)>,
    pads: Vec<f32>,
    spans: Vec<MergeSpan>,
    endnotes: Vec<notes::EndNotes>,
    pub y: f32,
    pad_marks: bool,
}

impl DocView {
    fn refresh_sections(&mut self) -> bool {
        let sections = self.section_list();
        if sections == self.pagination.secs {
            return false;
        }
        self.pagination.secs = sections;
        self.story_layout.notes_dirty = true;
        true
    }

    /// Whether hidden text is drawn: View > Hidden Text shows it, and so do
    /// the paragraph marks. Printing leaves it to Hidden Text alone. The
    /// spelling checkers read the same text.
    pub fn hidden_text_shown(&self) -> bool {
        if self.printing {
            self.print_settings.hidden_text
        } else {
            self.show_marks || quill_base::settings::with(|s| s.show_hidden)
        }
    }

    pub(super) fn options(&self) -> LayoutOptions {
        let p = &self.doc.props;
        LayoutOptions {
            width: if self.captions {
                (self.area.w - 2.0 * TEXT_LEFT).max(24.0)
            } else {
                p.text_width() as f32 / 20.0
            },
            default_tab: p.default_tab as f32 / 20.0,
            // Hidden text prints when View > Hidden Text shows it.
            show_hidden: self.hidden_text_shown(),
            show_marks: self.show_marks && !self.printing,
            show_changes: self.show_changes,
            show_comments: self.comments_shown(),
            page_count: self.shown_page_count(),
            note_labels: self.story_layout.note_labels.clone(),
            annotation_labels: self.story_layout.annotation_labels.clone(),
            citation_labels: self.citation_labels.clone(),
            objects: std::sync::Arc::new(
                self.doc
                    .objects
                    .iter()
                    .enumerate()
                    .map(|(i, o)| match o {
                        quill_core::Object::Picture(p) => (
                            p.size.0 as f32 / 20.0,
                            p.size.1 as f32 / 20.0,
                            match self.caption_lines.get(i).copied().unwrap_or(0) {
                                0 => 0.0,
                                lines => self.caption_look.below(lines),
                            },
                        ),
                        quill_core::Object::Vacant => (0.0, 0.0, 0.0),
                    })
                    .collect(),
            ),
            comment_scale: self.comment_scale,
            page_format: self.on_page.map(|p| p.format).unwrap_or_default(),
            ..fields(self.on_page.map_or(1, |p| p.number))
        }
    }

    /// The number a Page Count field shows: the document's pages, also in
    /// a header being edited on one of them.
    fn shown_page_count(&self) -> u32 {
        self.on_page
            .map_or(self.page_count() as u32, |p| p.pages)
            .max(1)
    }

    /// Find how captions are drawn from the Caption style and how many
    /// lines each takes, and lay the document out again if either changed.
    fn refresh_caption_look(&mut self, fonts: &mut Fonts) {
        let chp = self
            .doc
            .styles
            .find("Caption")
            .map(|id| self.doc.styles.get(id).chp)
            .unwrap_or_default();
        let size = if chp.size > 0 {
            chp.size as f32 / 2.0
        } else {
            10.0
        };
        let name = quill_base::settings::with(|settings| {
            crate::font_names::display_name(
                &self.doc,
                self.doc.font_name(chp.font),
                fonts,
                &settings.font,
            )
            .to_owned()
        });
        let look = drawing::CaptionLook {
            face: Some(fonts.resolve(&name, chp.bold, chp.italic)),
            size,
            color: chp.color.0,
        };
        let lines: Vec<usize> = self
            .doc
            .objects
            .iter()
            .map(|o| match o {
                quill_core::Object::Picture(p) if !p.caption.is_empty() => {
                    look.lines(fonts, &p.caption, p.size.0 as f32 / 20.0).len()
                }
                _ => 0,
            })
            .collect();
        let same_look = self.caption_look.face == look.face
            && self.caption_look.size == look.size
            && self.caption_look.color == look.color;
        if !same_look || self.caption_lines != lines {
            self.caption_look = look;
            self.caption_lines = lines;
            self.invalidate_layout();
        }
    }

    /// Bring the layout cache up to date with the document.
    pub fn update_layout(&mut self, fonts: &mut Fonts) {
        // Break guides are drawn in the interface font, which drawing cannot
        // load, so load it here.
        fonts.resolve(quill_layout::fonts::UI_FONT, false, false);
        self.refresh_caption_look(fonts);
        self.layout_pass(fonts);
        // Hyphenate All reads every paragraph's glyphs.
        if self.hyph_job.is_some() {
            self.restore_all(fonts);
        }
        // Hyphenate All works a line at a time, each against the layout
        // the one before left.
        while self.hyphenate_step() {
            self.layout_pass(fonts);
        }
    }

    /// Count the lists again and lay out the paragraphs whose number or
    /// bullet changed: adding an item renumbers the ones after it.
    pub(super) fn update_list_labels(&mut self) {
        let paras = &self.doc.main.paras;
        let labels = if self.doc.styles.numbering.lists.is_empty() {
            vec![None; paras.len()]
        } else {
            quill_core::numbering::labels(&self.doc.styles.numbering, paras)
        };
        for (i, label) in labels.iter().enumerate() {
            if self.list_labels.get(i) != Some(label)
                && let Some(slot) = self.layout_cache.layouts.get_mut(i)
            {
                *slot = None;
            }
        }
        self.list_labels = labels;
    }

    /// Paragraph `i`'s list number or bullet.
    pub(super) fn list_label(&self, i: usize) -> Option<quill_core::numbering::ListLabel> {
        self.list_labels.get(i).cloned().flatten()
    }

    pub(super) fn layout_pass(&mut self, fonts: &mut Fonts) {
        // A new digit can reflow the field's paragraph and change the total again.
        for _ in 0..4 {
            self.layout_once(fonts);
            let moved = self.settle_page_fields();
            if moved {
                continue;
            }
            if self.layout_cache.laid_out_page_count == self.shown_page_count()
                || !self
                    .doc
                    .main
                    .paras
                    .iter()
                    .chain(&self.doc.notes.paras)
                    .any(has_page_count)
            {
                break;
            }
        }
    }

    /// Give each Page Number field in the main text the number of the page
    /// it is on now, and drop the layout of any paragraph where one
    /// changed so the next pass shows it. True when one did.
    fn settle_page_fields(&mut self) -> bool {
        if self.in_pane || self.captions {
            return false;
        }
        let mut moved = false;
        let mut kept = std::collections::HashMap::new();
        for (i, para) in self.doc.main.paras.iter().enumerate() {
            if !para.text.contains(chars::FIELD_PAGE) {
                continue;
            }
            let mut format = quill_core::PageNumberFormat::default();
            let numbers = para
                .text
                .match_indices(chars::FIELD_PAGE)
                .map(|(offset, _)| {
                    let (k, _) = self.page_label(quill_core::Position::new(i, offset));
                    let (number, f) = self.page_number(k);
                    format = f;
                    (offset as u32, number)
                })
                .collect();
            let want = super::FieldPages { numbers, format };
            if self.layout_cache.field_pages.get(&i) != Some(&want) {
                moved = true;
                if let Some(slot) = self.layout_cache.layouts.get_mut(i) {
                    *slot = None;
                }
            }
            kept.insert(i, want);
        }
        self.layout_cache.field_pages = kept;
        moved
    }

    fn refresh_layout_options(&mut self, opts: &LayoutOptions, fonts_table: &Vec<String>) {
        let fonts_changed = self
            .layout_cache
            .display_fonts
            .iter()
            .zip(fonts_table)
            .any(|(old, new)| old != new);
        if fonts_changed {
            self.story_layout.hf_dirty = true;
            self.story_layout.notes_dirty = true;
        }
        self.layout_cache.display_fonts.clone_from(fonts_table);
        if opts.show_hidden != self.layout_cache.laid_out_hidden
            || opts.show_changes != self.layout_cache.laid_out_changes
            || opts.show_comments != self.layout_cache.laid_out_comments
        {
            self.story_layout.notes_dirty = true;
        }
        if fonts_changed
            || self.layout_cache.layouts.len() != self.doc.main.paras.len()
            || (opts.width - self.layout_cache.laid_out_width).abs() > 0.01
            || opts.show_hidden != self.layout_cache.laid_out_hidden
            || opts.show_changes != self.layout_cache.laid_out_changes
            || opts.show_comments != self.layout_cache.laid_out_comments
        {
            self.layout_cache.layouts.clear();
            self.layout_cache
                .layouts
                .resize(self.doc.main.paras.len(), None);
            self.pagination.wraps.clear();
            self.layout_cache.laid_out_width = opts.width;
            self.layout_cache.laid_out_hidden = opts.show_hidden;
            self.layout_cache.laid_out_changes = opts.show_changes;
            self.layout_cache.laid_out_comments = opts.show_comments;
            self.text_generation = next_generation();
        }
        if self.layout_cache.laid_out_page_count != opts.page_count {
            self.layout_cache.laid_out_page_count = opts.page_count;
            for (cached, para) in self
                .layout_cache
                .layouts
                .iter_mut()
                .zip(&self.doc.main.paras)
            {
                if has_page_count(para) {
                    *cached = None;
                }
            }
            self.story_layout.notes_dirty |= self.doc.notes.paras.iter().any(has_page_count);
        }
    }

    fn layout_once(&mut self, fonts: &mut Fonts) {
        let n = self.doc.main.paras.len();
        let main_changed = self.apply_changes();
        if main_changed {
            self.status_paras.refresh(&self.doc);
            self.status_count = self.status_paras.count(&self.doc);
            self.text_generation = next_generation();
        }
        self.outline_state.collapsed.resize(n, false);
        if let Some((first, flags)) = self.outline_state.collapse_after.take() {
            for (k, f) in flags.into_iter().enumerate() {
                if let Some(slot) = self.outline_state.collapsed.get_mut(first + k) {
                    *slot = f;
                }
            }
        }
        self.scroll_sideways(0.0);
        self.update_note_labels();
        self.update_list_labels();
        let opts = self.options();
        let fonts_table = crate::font_names::display_table(&self.doc, fonts);
        self.refresh_layout_options(&opts, &fonts_table);
        let name = |id: u16| fonts_table.get(id as usize).cloned().unwrap_or_default();
        let mut changed = self.layout_cache.tops.len() != n + 1
            || std::mem::take(&mut self.outline_state.outline_dirty);
        changed |= self.refresh_sections();
        let want = self.wanted_widths(n);
        self.layout_cache.widths.resize(n, 0.0);
        for (i, &w) in want.iter().enumerate() {
            let stale = match &self.layout_cache.layouts[i] {
                Some(_) => (self.layout_cache.widths[i] - w).abs() > 0.01,
                None => true,
            };
            if stale {
                self.layout_cache.widths[i] = w;
                let mut l = self.layout_one(i, fonts, &opts, &name);
                if self.strip_now(i) {
                    l.strip();
                }
                self.layout_cache.layouts[i] = Some(std::sync::Arc::new(l));
                changed = true;
            }
        }
        self.pagination.wraps.resize(n, Vec::new());
        if self.story_layout.notes_dirty {
            self.layout_notes(fonts, &opts);
            changed = true;
        }
        self.place_or_repaginate(fonts, &opts, changed);
        if self.refresh_contents_rounds(fonts) {
            return;
        }
        // Numbers that restart on each page depend on the pages just
        // worked out.
        // A wider number can move its reference to another page, so this
        // stops after a few rounds like the contents above.
        if self.doc.props.footnote_restart_each_page
            && self.note_rounds < 3
            && self.update_note_labels()
        {
            self.note_rounds += 1;
            self.update_layout(fonts);
            return;
        }
        self.note_rounds = 0;
    }

    /// Apply the document's changes to the per-paragraph caches, keeping
    /// the status counts in step, and return whether the main text changed.
    fn apply_changes(&mut self) -> bool {
        let mut main_changed = false;
        for ch in self.doc.take_changes() {
            if ch.story == StoryId::Notes {
                self.story_layout.notes_dirty = true;
                continue;
            }
            if ch.story != MAIN {
                self.story_layout.hf_dirty = true;
                continue;
            }
            main_changed = true;
            self.status_paras.splice(ch.first, ch.removed, ch.inserted);
            // Paragraph indices and spelling ranges may have changed. Reuse word
            // verdicts, but never paint ranges from before an edit or Undo.
            self.spelling.invalidate();
            let end = (ch.first + ch.removed).min(self.layout_cache.layouts.len());
            let first = ch.first.min(self.layout_cache.layouts.len());
            self.layout_cache
                .layouts
                .splice(first..end, std::iter::repeat_n(None, ch.inserted));
            let cend = end.min(self.outline_state.collapsed.len());
            let cfirst = first.min(cend);
            self.outline_state
                .collapsed
                .splice(cfirst..cend, std::iter::repeat_n(false, ch.inserted));
            let wend = end.min(self.pagination.wraps.len());
            let wfirst = first.min(wend);
            self.pagination
                .wraps
                .splice(wfirst..wend, std::iter::repeat_n(Vec::new(), ch.inserted));
            let lend = end.min(self.list_labels.len());
            let lfirst = first.min(lend);
            self.list_labels
                .splice(lfirst..lend, std::iter::repeat_n(None, ch.inserted));
            // Neighbors may join or leave a border box with the change.
            if first > 0 {
                self.layout_cache.layouts[first - 1] = None;
            }
            if let Some(next) = self.layout_cache.layouts.get_mut(first + ch.inserted) {
                *next = None;
            }
        }
        main_changed
    }

    /// The width each paragraph is laid out at: its section's column, a
    /// table cell's own width, a frame's set width or an outline indent.
    fn wanted_widths(&self, n: usize) -> Vec<f32> {
        // Paragraphs are as wide as their section's columns, and cells
        // are laid out at their own width.
        let mut want: Vec<f32> = (0..n).map(|i| self.column_twips(i) as f32 / 20.0).collect();
        let paras = &self.doc.main.paras;
        let mut i = 0;
        while i < n {
            if !paras[i].pap.in_table {
                i += 1;
                continue;
            }
            let Some(row) = table::row_at_level(paras, i, 1) else {
                i += 1;
                continue;
            };
            let props = table::row_props(paras, &row, self.column_twips(i));
            for (k, &(a, b)) in row.cells.iter().enumerate() {
                let avail = props.cells[k].width - props.room(k).across();
                want[a..=b].fill((avail as f32 / 20.0).max(12.0));
                size_nested(paras, a, b, 1, avail, &mut want);
            }
            want[row.end] = 12.0;
            i = row.end + 1;
        }
        // A frame with a set width has its paragraphs laid out at that
        // width where frames are placed, so a caption under a picture wraps
        // inside the frame. The last paragraph is never framed (see
        // place_frame).
        if self.frames_on() {
            for (i, w) in want.iter_mut().enumerate().take(n.saturating_sub(1)) {
                if paras[i].pap.in_table {
                    continue;
                }
                if let Some(t) = paras[i].pap.frame.and_then(|f| f.width) {
                    // A column can be narrower than the least frame width.
                    *w = (t as f32 / 20.0).max(12.0).min(*w);
                }
            }
        }
        // Outline view indents each paragraph by its level. A table of
        // contents keeps its width, or its page numbers would wrap at the
        // right tab.
        if self.outline {
            let toc_end = self.doc.existing_toc();
            for (i, w) in want.iter_mut().enumerate() {
                if !paras[i].pap.in_table && toc_end.as_ref().is_none_or(|r| !r.contains(&i)) {
                    *w = (*w - self.outline_x(i).1).max(36.0);
                }
            }
        }
        want
    }

    /// Place the frames and floating tables on the pages worked out without
    /// them. Rows moved out of a floating table's way can change the pages,
    /// and with them where it is, so go on until they stay as they are.
    fn place_page_frames(&mut self, fonts: &mut Fonts, opts: &LayoutOptions) {
        for round in 0..6 {
            let bands = self.pagination.bands.clone();
            let clears = self.pagination.table_clears.clone();
            self.place_and_wrap(fonts, opts);
            self.repaginate();
            if self.pagination.table_clears.is_empty() || bands == self.pagination.bands {
                break;
            }
            if round > 1 {
                self.hold_moving_tables(&clears);
            }
        }
    }

    /// Place frames and wrap pages when the layout or frames changed,
    /// repaginate, then settle the header and footer heights.
    fn place_or_repaginate(&mut self, fonts: &mut Fonts, opts: &LayoutOptions, changed: bool) {
        if changed
            || self.frames_on() != self.pagination.placed_frames_on
            || self.page_view != self.layout_cache.placed_page_view
        {
            self.pagination.held_clears.clear();
            self.place_and_wrap(fonts, opts);
            self.repaginate();
            self.toc_stale = true;
            // Frames placed by page need the new pages.
            if self.has_page_frames() {
                self.place_page_frames(fonts, opts);
            }
        } else {
            let p = &self.doc.props;
            if self.pagination.laid_out_page != (p.page_height, p.margin_top, p.margin_bottom) {
                self.repaginate();
                self.toc_stale = true;
            }
        }
        // Header/footer height participates in pagination when a margin is
        // At Least. Page assignments choose first/even/ordinary headers,
        // so settle the small dependency loop until the body rooms stop
        // changing (normally one extra pass).
        self.layout_headers(fonts, opts);
        for _ in 0..4 {
            let wanted = self.wanted_page_body_extra();
            let same = wanted.len() == self.pagination.page_body_extra.len()
                && wanted
                    .iter()
                    .zip(&self.pagination.page_body_extra)
                    .all(|(a, b)| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01);
            if same {
                break;
            }
            self.pagination.page_body_extra = wanted;
            if self.frames_on() {
                self.place_and_wrap(fonts, opts);
            }
            self.repaginate();
            self.layout_headers(fonts, opts);
        }
    }

    /// Refresh a new table of contents or a live one, restarting the
    /// layout when it changed. Returns whether the layout restarted.
    fn refresh_contents_rounds(&mut self, fonts: &mut Fonts) -> bool {
        // A new table of contents now has its pages: number it again.
        if self.toc_refresh.is_some() && self.refresh_toc() {
            self.update_layout(fonts);
            return true;
        }
        if self.word_toc_refresh.is_some() && self.refresh_word_toc() {
            self.update_layout(fonts);
            return true;
        }
        // A live table of contents follows its headings and their pages. A
        // few rounds settle it; a contents that keeps changing its own
        // page numbers stops there.
        if std::mem::take(&mut self.toc_stale) {
            if self.toc_rounds < 3 && self.keep_toc_live() {
                self.toc_rounds += 1;
                self.update_layout(fonts);
                return true;
            }
            self.toc_rounds = 0;
        }
        false
    }

    /// The header and footer page `k` (from 0) uses.
    pub fn headers_for_page(&self, k: usize) -> (StoryId, StoryId) {
        page_header_stories(
            self.first_page_of_section(k),
            self.doc.props.even_odd_headers,
            k,
        )
    }

    /// The header or footer `story` as page `k` shows it: its section's,
    /// or the one before's it shares.
    pub(super) fn page_header(&self, story: StoryId, k: usize) -> &quill_core::Story {
        self.doc.header_story(self.page_section_index(k), story)
    }

    /// The layout key for a header or footer on page `k`: which section's
    /// it is, and the page when it shows the page number.
    pub(super) fn hf_key(&self, story: StoryId, k: usize) -> (StoryId, usize, u32, i32) {
        let source = self.doc.header_source(self.page_section_index(k));
        (
            story,
            source,
            hf_page_key(&self.page_header(story, k).paras, k),
            self.section_text_width(self.page_section(k)),
        )
    }

    /// Lay out the headers and footers the pages need.
    pub(super) fn layout_headers(&mut self, fonts: &mut Fonts, opts: &LayoutOptions) {
        // A header's layout depends on the text width, the tab stops, what
        // is shown, as well as on its text.
        let basis = HfBasis {
            width: opts.width.to_bits(),
            default_tab: opts.default_tab.to_bits(),
            show_hidden: opts.show_hidden,
            show_changes: opts.show_changes,
            pages: self.pagination.pages.len() as u32,
        };
        if self.story_layout.hf_dirty || self.story_layout.hf_basis != Some(basis) {
            self.story_layout.hf.clear();
            self.story_layout.hf_numbers.clear();
            self.story_layout.hf_basis = Some(basis);
            self.story_layout.hf_dirty = false;
        }
        let fonts_table = crate::font_names::display_table(&self.doc, fonts);
        let name = |id: u16| fonts_table.get(id as usize).cloned().unwrap_or_default();
        let pages = self.page_sections();
        let sets = self.doc.header_sets();
        let even_odd = self.doc.props.even_odd_headers;
        for k in 0..self.pagination.pages.len() {
            let (h, f) = page_header_stories(pages.first_page[k], even_odd, k);
            let (source, set) = sets[pages.section[k].min(sets.len() - 1)];
            for story in [h, f] {
                let paras = &set[story.header_index()].paras;
                let empty = paras.len() == 1 && paras[0].text.is_empty();
                let width = self.section_text_width(self.page_section(k));
                let key = (story, source, hf_page_key(paras, k), width);
                let (number, format) = pages.number[k];
                // The page number only matters to a header that shows it.
                let shown = if key.2 != 0 {
                    (number, format)
                } else {
                    Default::default()
                };
                if empty
                    || (self.story_layout.hf.contains_key(&key)
                        && self.story_layout.hf_numbers.get(&key) == Some(&shown))
                {
                    continue;
                }
                let o = LayoutOptions {
                    width: width as f32 / 20.0,
                    page_number: number,
                    page_count: basis.pages,
                    page_format: format,
                    ..opts.clone()
                };
                let ls = paras
                    .iter()
                    .map(|p| {
                        if let Some(width) = p.pap.frame.filter(|f| f.overlay).and_then(|f| f.width)
                        {
                            let frame_opts = LayoutOptions {
                                width: width as f32 / 20.0,
                                ..o.clone()
                            };
                            layout_paragraph_joined(p, &name, fonts, &frame_opts, Joins::default())
                        } else {
                            layout_paragraph_joined(p, &name, fonts, &o, Joins::default())
                        }
                    })
                    .collect();
                self.story_layout.hf.insert(key, ls);
                self.story_layout.hf_numbers.insert(key, shown);
            }
        }
    }

    /// Extra room a page's tall header/footer claims from the text body.
    /// Exact margins deliberately allow overlap, matching the Document
    /// dialog; At Least margins grow just enough to avoid it.
    fn wanted_page_body_extra(&self) -> Vec<(f32, f32)> {
        let p = &self.doc.props;
        let pages = self.page_sections();
        let sets = self.doc.header_sets();
        (0..self.pagination.pages.len())
            .map(|k| {
                let sec = self
                    .pagination
                    .secs
                    .get(pages.section[k])
                    .map_or(&self.doc.section, |(_, s)| s);
                let margins = sec.effective_margins(p);
                let margin_top = margins.top.unsigned_abs() as f32 / 20.0;
                let margin_bottom = margins.bottom.unsigned_abs() as f32 / 20.0;
                let width = self.section_text_width(sec);
                let (header, footer) =
                    page_header_stories(pages.first_page[k], p.even_odd_headers, k);
                let (source, set) = sets[pages.section[k].min(sets.len() - 1)];
                let depth = |story: StoryId| {
                    let paras = &set[story.header_index()].paras;
                    let key = (story, source, hf_page_key(paras, k), width);
                    let Some(layouts) = self.story_layout.hf.get(&key) else {
                        return 0.0;
                    };
                    let (pw, ph) = self.page_size();
                    let (left, right) = self.page_horizontal_margins(k);
                    let text_width = pw - (left + right) as f32 / 20.0;
                    let flow_height = header_flow_height(paras, layouts);
                    let mut depth = if story.is_footer() {
                        sec.footer_from_bottom as f32 / 20.0 + flow_height
                    } else {
                        sec.header_from_top as f32 / 20.0 + flow_height
                    };
                    if paras
                        .iter()
                        .any(|p| p.pap.frame.is_some_and(|f| f.avoid_body))
                    {
                        self.visit_header_positions(k, story, paras, layouts, |p, l, x, y, w| {
                            if p.pap.frame.is_some_and(|f| f.avoid_body)
                                && x < text_width
                                && x + w > 0.0
                            {
                                // Picture ink ends at the baseline. Its line descent
                                // belongs to the layout, not to the floating logo.
                                let picture = l.lines.first().and_then(|line| {
                                    let pic = self.doc.picture(p.chp_of_char(0).object)?;
                                    (p.text.chars().eq([chars::OBJECT])).then(|| {
                                        let base = line.top + line.baseline;
                                        (base - pic.size.1 as f32 / 20.0, base)
                                    })
                                });
                                let (above, below) = picture.unwrap_or((0.0, l.height));
                                depth = depth.max(if story.is_footer() {
                                    ph - y - above
                                } else {
                                    y + below
                                });
                            }
                        });
                    }
                    depth
                };
                let top = if sec.margins.map_or(p.top_exact, |m| m.top < 0) {
                    0.0
                } else {
                    (depth(header) - margin_top).max(0.0)
                };
                let bottom = if sec.margins.map_or(p.bottom_exact, |m| m.bottom < 0) {
                    0.0
                } else {
                    (depth(footer) - margin_bottom).max(0.0)
                };
                (top, bottom)
            })
            .collect()
    }

    pub(super) fn page_body_top(&self, k: usize) -> f32 {
        self.page_section(k)
            .effective_margins(&self.doc.props)
            .top
            .unsigned_abs() as f32
            / 20.0
            + self
                .pagination
                .page_body_extra
                .get(k)
                .map_or(0.0, |extra| extra.0)
    }

    pub(super) fn page_body_bottom_margin(&self, k: usize) -> f32 {
        self.page_section(k)
            .effective_margins(&self.doc.props)
            .bottom
            .unsigned_abs() as f32
            / 20.0
            + self
                .pagination
                .page_body_extra
                .get(k)
                .map_or(0.0, |extra| extra.1)
    }

    pub(super) fn page_body_height(&self, k: usize) -> f32 {
        (self.doc.props.page_height as f32 / 20.0
            - self.page_body_top(k)
            - self.page_body_bottom_margin(k))
        .max(36.0)
    }

    /// Draw page `k`'s header and footer, with the page's top at `top`.
    pub(super) fn draw_headers(&self, paint: &mut Painter, k: usize, ox: f32, top: f32) {
        let (h, f) = self.headers_for_page(k);
        for story in [h, f] {
            // The one being edited draws itself here.
            if self.edited_header == Some((k, story)) {
                continue;
            }
            let Some(layouts) = self.story_layout.hf.get(&self.hf_key(story, k)) else {
                continue;
            };
            let paras = &self.page_header(story, k).paras;
            self.visit_header_positions(k, story, paras, layouts, |p, l, x, y, _| {
                if let Some(b) = &l.border {
                    draw_border_box(paint.c, b, ox + x, top + y);
                }
                paint_paragraph(paint, p, l, ox + x, top + y, &self.para_look(false));
            });
        }
    }

    /// Positions measured from the page top and left body margin.
    fn visit_header_positions(
        &self,
        k: usize,
        story: StoryId,
        paras: &[Paragraph],
        layouts: &[ParaLayout],
        mut visit: impl FnMut(&Paragraph, &ParaLayout, f32, f32, f32),
    ) {
        use quill_core::{FrameRel, FrameV};
        let (pw, ph) = self.page_size();
        let sec = self.page_section(k);
        let margins = sec.effective_margins(&self.doc.props);
        let mt = margins.top.unsigned_abs() as f32 / 20.0;
        let mb = margins.bottom.unsigned_abs() as f32 / 20.0;
        let (left, right) = self.page_horizontal_margins(k);
        let body_width = pw - (left + right) as f32 / 20.0;
        let total = header_flow_height(paras, layouts);
        let mut y = if story.is_footer() {
            ph - sec.footer_from_bottom as f32 / 20.0 - total
        } else {
            sec.header_from_top as f32 / 20.0
        };
        let n = paras.len().min(layouts.len());
        let mut i = 0;
        while i < n {
            let Some(frame) = paras[i].pap.frame.filter(|f| f.overlay) else {
                visit(&paras[i], &layouts[i], 0.0, y, body_width);
                y += layouts[i].height;
                i += 1;
                continue;
            };
            let end = i
                + 1
                + paras[i + 1..n]
                    .iter()
                    .take_while(|p| p.pap.frame == Some(frame))
                    .count();
            let group = &layouts[i..end];
            let height = group.iter().map(|l| l.height).sum();
            let w = frame.width.map_or_else(
                || {
                    group
                        .iter()
                        .flat_map(|l| &l.lines)
                        .map(|line| line.end_x)
                        .fold(0.0, f32::max)
                },
                |w| w as f32 / 20.0,
            );
            let (lo, width) = if frame.h_rel == FrameRel::Page {
                (-(left as f32) / 20.0, pw)
            } else {
                (0.0, body_width)
            };
            let x = super::frames::frame_left(&frame, lo, width, w, k);
            let (origin, region_height) = match frame.v_rel {
                FrameRel::Column => (y, total),
                FrameRel::Margin => (mt, ph - mt - mb),
                FrameRel::Page => (0.0, ph),
            };
            let offset = match frame.v {
                FrameV::At(t) => t as f32 / 20.0,
                _ => super::frames::frame_top(&frame, height, region_height, ph, 0.0),
            };
            let mut py = origin + offset;
            for (p, l) in paras[i..end].iter().zip(group) {
                visit(p, l, x, py, w);
                py += l.height;
            }
            i = end;
        }
    }

    /// A paragraph's placed height, less the empty line after a closing page
    /// break unless it is the last paragraph (see `break_tail`).
    fn place_height(&self, i: usize, n: usize) -> f32 {
        self.layout_cache.layouts[i].as_ref().map_or(0.0, |l| {
            l.height - if i + 1 < n { break_tail(l) } else { 0.0 }
        })
    }

    /// Put the endnotes that follow paragraph `after` at the current y.
    fn place_end_notes(&self, pb: &mut PlaceBuild, after: usize, groups: &[(usize, Vec<u32>)]) {
        for (_, ids) in groups.iter().filter(|g| g.0 == after) {
            let height = notes::NOTE_SEP + ids.iter().map(|&id| self.note_height(id)).sum::<f32>();
            pb.endnotes.push(notes::EndNotes {
                after,
                y: pb.y,
                ids: ids.clone(),
                height,
            });
            pb.y += height;
        }
    }

    /// Place a floating table whose row starts at `i`, if there is one.
    /// Returns the next paragraph index to place.
    fn place_floating_row(
        &self,
        i: usize,
        has_row: bool,
        height: &dyn Fn(usize) -> f32,
        pb: &mut PlaceBuild,
    ) -> Option<usize> {
        if !has_row {
            return None;
        }
        let (y, index) = (pb.y, pb.floats.len());
        let float = self.place_floating_table(i, y, index, height, (&mut pb.tops, &mut pb.xs))?;
        pb.clears.push(float.clear);
        pb.table_clears.push(self.table_clear(&float, y));
        pb.floor = pb.floor.max(self.foot_on_page(&float.frame, y));
        let next = float.frame.last + 1;
        pb.frames.push(float.frame);
        pb.floats.push(float.rows);
        Some(next)
    }

    /// Place the frame whose first paragraph is `i`, if there is one.
    /// Returns the next paragraph index to place.
    fn place_frame_at(&self, i: usize, fonts: &Fonts, pb: &mut PlaceBuild) -> Option<usize> {
        let f = self.place_frame(i, pb.y, fonts)?;
        let mut fy = f.y + self.drop_cap_ink_offset(&f, fonts);
        for p in f.first..=f.last {
            pb.tops[p] = fy;
            pb.xs[p] = f.x;
            fy += self.place_height(p, self.doc.main.paras.len());
        }
        // A frame at the top of a page keeps no text out above it:
        // that is the page before.
        let mut clear = f.clear();
        if !self.pagination.pages.is_empty() && self.on_page(f.y).2 <= 0.0 {
            clear.top = clear.top.max(f.y);
        }
        if !self.doc.main.paras[i].pap.frame.is_some_and(|f| f.overlay) {
            pb.clears.push(clear);
        }
        pb.floor = pb.floor.max(self.foot_on_page(&f, pb.y));
        let next = f.last + 1;
        pb.frames.push(f);
        Some(next)
    }

    /// Place one paragraph shown in Outline view. Returns the next index.
    fn place_outline_row(&self, i: usize, n: usize, pb: &mut PlaceBuild) -> usize {
        pb.xs[i] = self.outline_x(i).1;
        let first_only = self.outline_state.first_line_only && self.level(i) == 10;
        let h = match self.layout_cache.layouts[i].as_ref() {
            Some(l) if first_only && !l.lines.is_empty() => l.lines[0].top + l.lines[0].height,
            _ => self.place_height(i, n),
        };
        pb.tops[i] = pb.y;
        pb.blocks.push(Block {
            first: i,
            last: i,
            top: pb.y,
            height: h,
            row: None,
            gap: Default::default(),
        });
        pb.y += h;
        if pb.pad_marks && self.doc.main.paras[i].mark == Mark::SectionBreak && i + 1 < n {
            pb.pads.push(pb.y);
            pb.y += SECTION_PAD;
        }
        i + 1
    }

    /// Place one ordinary paragraph (not a table row or outline item).
    /// Returns the next index.
    fn place_plain_row(&self, i: usize, n: usize, pb: &mut PlaceBuild) -> usize {
        let paras = &self.doc.main.paras;
        // A forced new page starts below the floating objects of
        // the one before: positions down the document would
        // otherwise put their lower part on the next page.
        if paras[i].pap.page_break_before {
            pb.y = pb.y.max(pb.floor);
            pb.floor = 0.0;
        }
        let layout = self.layout_cache.layouts[i].as_ref();
        if let Some(bottom) = layout.and_then(|l| l.break_bottom()) {
            pb.want_break_pad
                .push((i, (pb.floor - pb.y - bottom).max(0.0)));
            pb.floor = 0.0;
        }
        let h = self.place_height(i, n);
        if !pb.clears.is_empty() {
            pb.want_wrap[i] = clears_over(&pb.clears, pb.y, h);
        }
        pb.tops[i] = pb.y;
        pb.blocks.push(Block {
            first: i,
            last: i,
            top: pb.y,
            height: h,
            row: None,
            gap: Default::default(),
        });
        pb.y += h;
        // Normal view: room under a section's last paragraph for
        // its mark, so the mark's label covers no text.
        if pb.pad_marks && paras[i].mark == Mark::SectionBreak && i + 1 < n {
            pb.pads.push(pb.y);
            pb.y += SECTION_PAD;
        }
        // The comments pane: room between one comment's box and the
        // next.
        if self.captions
            && paras
                .get(i + 1)
                .is_some_and(|p| p.text.starts_with(chars::ANNOTATION))
        {
            pb.y += comment_cards::CARD_GAP * self.comment_scale;
        }
        i + 1
    }

    /// Work out where every paragraph sits: one under another, and table
    /// cells side by side with each row as tall as its tallest cell.
    pub(super) fn place(&mut self, fonts: &Fonts) {
        self.geometry_generation = next_generation();
        let paras = &self.doc.main.paras;
        let n = paras.len();
        let frames_on = self.frames_on();
        let end_groups = self.end_note_groups();
        let mut pb = PlaceBuild {
            tops: vec![0.0; n + 1],
            xs: vec![0.0; n],
            blocks: Vec::new(),
            frames: Vec::new(),
            clears: Vec::new(),
            floats: Vec::new(),
            table_clears: Vec::new(),
            unsettled: 0,
            want_wrap: vec![Vec::new(); n],
            floor: 0.0,
            want_break_pad: Vec::new(),
            pads: Vec::new(),
            spans: Vec::new(),
            endnotes: Vec::new(),
            y: 0.0,
            pad_marks: !self.page_view,
        };
        let mut i = 0;
        while i < n {
            if i > 0 {
                self.place_end_notes(&mut pb, i - 1, &end_groups);
            }
            let row = paras[i]
                .pap
                .in_table
                .then(|| table::row_at_level(paras, i, 1))
                .flatten();
            // Merges this row does not continue end with the row above,
            // which grows if their text needs more room.
            let lefts_here = self.merge_continues(paras, row.as_ref(), i);
            let continues = |s: &MergeSpan| lefts_here.iter().any(|l| (l - s.left).abs() < 1.0);
            end_merges(
                &mut pb.spans,
                continues,
                &mut pb.blocks,
                &mut pb.tops,
                &mut pb.y,
            );
            // Rows joined by a merge move together.
            if pb.spans.is_empty() {
                self.settle_rows(&mut pb);
            }
            // A floating table: its rows go where it floats, and the text
            // after it flows round it.
            let height = |k: usize| self.place_height(k, n);
            if let Some(next) = self.place_floating_row(i, row.is_some(), &height, &mut pb) {
                i = next;
                continue;
            }
            // A frame: its paragraphs go where the frame says, and the text
            // after them flows round it.
            // A drop cap is placed in every view, since the text beside it
            // has to wrap round it. Other frames only where frames are on.
            let placed = frames_on || paras[i].pap.frame.is_some_and(|f| f.drop_lines > 0);
            if placed
                && row.is_none()
                && let Some(next) = self.place_frame_at(i, fonts, &mut pb)
            {
                i = next;
                continue;
            }
            // Outline view: collapsed paragraphs take no room, and body
            // text may show its first line only.
            if self.outline_hidden(i) {
                let last = row.as_ref().map_or(i, |r| r.end);
                pb.tops[i..=last].fill(pb.y);
                i = last + 1;
                continue;
            }
            if self.outline && row.is_none() {
                i = self.place_outline_row(i, n, &mut pb);
                continue;
            }
            let Some(row) = row else {
                i = self.place_plain_row(i, n, &mut pb);
                continue;
            };
            let out = RowOut {
                y: &mut pb.y,
                tops: &mut pb.tops,
                xs: &mut pb.xs,
                blocks: &mut pb.blocks,
                spans: &mut pb.spans,
            };
            self.place_row(paras, &height, &row, i, out);
            i = row.end + 1;
        }
        // A merge in a table's last row ends with the document.
        end_merges(
            &mut pb.spans,
            |_| false,
            &mut pb.blocks,
            &mut pb.tops,
            &mut pb.y,
        );
        self.settle_rows(&mut pb);
        self.place_end_notes(&mut pb, n - 1, &end_groups);
        pb.tops[n] = pb.y;
        wrap_text_above(&mut pb.want_wrap, &pb.blocks, &pb.table_clears);
        self.story_layout.endnotes = pb.endnotes;
        self.layout_cache.tops = pb.tops;
        self.layout_cache.xs = pb.xs;
        place_merged_diagonals(&mut pb.blocks);
        self.layout_cache.blocks = pb.blocks;
        self.layout_cache.floats = pb.floats;
        self.pagination.frames = pb.frames;
        self.pagination.table_clears = pb.table_clears;
        self.pagination.want_wrap = pb.want_wrap;
        self.pagination.want_break_pad = pb.want_break_pad;
        self.pagination.placed_frames_on = frames_on;
        self.layout_cache.section_pads = pb.pads;
        self.layout_cache.placed_page_view = self.page_view;
    }

    /// The rows of the table in paragraphs `first..=last`, laid out from
    /// the top of the column, for a floating table to be moved from.
    pub(super) fn table_rows_at_origin(
        &self,
        first: usize,
        last: usize,
        height: &dyn Fn(usize) -> f32,
        (tops, xs): (&mut [f32], &mut [f32]),
    ) -> Vec<Block> {
        let paras = &self.doc.main.paras;
        let (mut y, mut blocks, mut spans) = (0.0, Vec::new(), Vec::<MergeSpan>::new());
        let mut i = first;
        while i <= last {
            let Some(row) = table::row_at_level(paras, i, 1) else {
                break;
            };
            let lefts = self.merge_continues(paras, Some(&row), i);
            let continues = |s: &MergeSpan| lefts.iter().any(|l| (l - s.left).abs() < 1.0);
            end_merges(&mut spans, continues, &mut blocks, tops, &mut y);
            let out = RowOut {
                y: &mut y,
                tops,
                xs,
                blocks: &mut blocks,
                spans: &mut spans,
            };
            self.place_row(paras, height, &row, i, out);
            i = row.end + 1;
        }
        end_merges(&mut spans, |_| false, &mut blocks, tops, &mut y);
        blocks
    }

    /// The left edges (in points) of the cells in `row` that continue a
    /// vertical merge from the row above.
    fn merge_continues(&self, paras: &[Paragraph], row: Option<&table::Row>, i: usize) -> Vec<f32> {
        row.map_or(Vec::new(), |r| {
            let props = table::row_props(paras, r, self.column_twips(i));
            props
                .lefts(self.column_twips(i))
                .iter()
                .zip(&props.cells)
                .filter(|(_, c)| c.vmerge == quill_core::VMerge::Continue)
                .map(|(l, _)| *l as f32 / 20.0)
                .collect()
        })
    }

    /// Places one table row at `y`: each cell's paragraphs side by side, the
    /// row as tall as its tallest cell, and the vertical merges it starts or
    /// continues. `y` moves down past the row and the room a table carries.
    fn place_row(
        &self,
        paras: &[Paragraph],
        height: &dyn Fn(usize) -> f32,
        row: &table::Row,
        i: usize,
        out: RowOut,
    ) {
        let RowOut {
            y,
            tops,
            xs,
            blocks,
            spans,
        } = out;
        let n = paras.len();
        let text_width = self.column_twips(i);
        let props = table::row_props(paras, row, text_width);
        let lefts = props.lefts(text_width);
        let pad = props.gap as f32 / 40.0;
        // Room above a table, which its first row carries.
        let space_after = props.spacing.after as f32 / 20.0;
        let starts = i == 0 || !paras[i - 1].pap.in_table;
        let ends = row.end + 1 >= n || !paras[row.end + 1].pap.in_table;
        let spaced = Spaced::new(&props, starts, ends);
        if starts {
            *y += props.spacing.before as f32 / 20.0;
            // The first row's top lines are centered on its top edge.
            if spaced.is_none() {
                *y += half_line(&props, |b| b.top);
            }
        }
        let lead = spaced.as_ref().map_or(0.0, |s| s.lead);
        let rooms = if spaced.is_some() {
            (0.0, 0.0)
        } else {
            row_line_rooms(paras, row, text_width, &props, &lefts)
        };
        let mut tallest: f32 = 0.0;
        let mut cells = Vec::new();
        let mut used = Vec::new();
        let mut nested = Vec::new();
        let first_line = |p| self.first_line(p, height);
        let hidden_mark = |p, alone| self.hidden_mark(p, alone, height);
        let text = CellText {
            paras,
            height,
            first_line: &first_line,
            hidden_mark: &hidden_mark,
        };
        let boxes = cell_boxes(&props, &lefts, 0.0);
        let box_top = *y + lead;
        let mut room = SetRoom::default();
        for (k, &(a, b)) in row.cells.iter().enumerate() {
            let (x0, x1) = boxes[k];
            let (cell_pad, avail) = cell_room(&props, k, (x0, x1));
            room.add(cell_pad, rooms);
            let end = place_cell(
                &text,
                tops,
                xs,
                (a, b),
                1,
                x0 + cell_pad.left as f32 / 20.0,
                avail,
                box_top + rooms.0 + cell_pad.top as f32 / 20.0,
                &mut nested,
            ) + cell_pad.bottom as f32 / 20.0
                + rooms.1
                - hides(&props.cells[k], &text, (a, b), row.first == 0);
            let first = first_line(a) + rooms.0;
            let wants = row_wants(&props.cells[k], (first, cell_pad), end - box_top);
            tallest = tallest.max(wants);
            used.push(end - box_top);
            cells.push((a, b, x0, x1));
        }
        let (h, over) = room.height(props.height, tallest);
        align_cells(&props, &cells, &used, h, tops, &mut nested);
        let hang_below = if spaced.is_some() {
            0.0
        } else {
            half_line(&props, |b| b.bottom)
        };
        let boxed = spaced.map(|s| s.boxed(&props, &boxes, h));
        let row_height = boxed.as_ref().map_or(h, |b| b.bottom + b.tail);
        let over_setting = over + row_height - h;
        let mut props = props;
        let block = blocks.len();
        let above = match blocks.last_mut() {
            Some(Block { row: Some(r), .. }) => Some(r),
            _ => None,
        };
        let placed = RowCells {
            cells: &cells,
            used: &used,
            height: h,
            block,
        };
        let mut above = above;
        let joined_above = join_merges(spans, &placed, &mut props, above.as_deref_mut());
        let yields_above = share_row_edges(above, &cells, &props, &joined_above);
        tops[row.end] = *y;
        xs[row.end] = cells.last().map_or(0.0, |c| c.3) + pad;
        let joined_below = vec![false; cells.len()];
        blocks.push(Block {
            first: row.first,
            last: row.end,
            top: *y,
            height: row_height,
            gap: Default::default(),
            row: Some(RowGeom {
                cells,
                props,
                nested,
                yields_below: vec![None; yields_above.len()],
                joined_below,
                joined_above,
                yields_above,
                merged_diagonals: Vec::new(),
                boxed,
                over_setting,
            }),
        });
        *y += row_height;
        // Room below a table, which its last row carries.
        if row.end + 1 >= n || !paras[row.end + 1].pap.in_table {
            *y += hang_below + space_after;
        }
    }

    /// How much of paragraph `p`'s height its first line takes.
    fn first_line(&self, p: usize, height: &dyn Fn(usize) -> f32) -> f32 {
        self.layout_cache.layouts[p]
            .as_ref()
            .and_then(|l| l.lines.first().map(|line| line.top + line.height))
            .unwrap_or_else(|| height(p))
    }

    /// How much of paragraph `p`'s height its last line takes, with the
    /// space below it, when that line holds no text: an empty paragraph,
    /// or the line a closing line break leaves. Nothing otherwise, nor
    /// when `keep_first` and the line is the paragraph's first.
    fn hidden_mark(&self, p: usize, keep_first: bool, height: &dyn Fn(usize) -> f32) -> f32 {
        self.layout_cache.layouts[p]
            .as_ref()
            .filter(|l| !keep_first || l.lines.len() > 1)
            .and_then(|l| l.lines.last())
            .filter(|line| line.start == line.end)
            .map_or(0.0, |line| (height(p) - line.top).max(0.0))
    }

    /// The block holding continuous y `y`.
    pub(super) fn block_at(&self, y: f32) -> usize {
        self.layout_cache
            .blocks
            .partition_point(|b| b.top <= y)
            .saturating_sub(1)
            .min(self.layout_cache.blocks.len().saturating_sub(1))
    }

    /// Break the laid-out text into pages.
    /// `y` down the text as pages count it: without Normal view's room
    /// for section marks, so every view numbers pages alike.
    pub(super) fn unpad(&self, y: f32) -> f32 {
        let mut out = y;
        for &s in &self.layout_cache.section_pads {
            if y >= s + SECTION_PAD {
                out -= SECTION_PAD;
            } else if y > s {
                out -= y - s;
            }
        }
        out
    }

    /// The other way: where page-counting `y` is down the text as shown.
    pub(super) fn pad(&self, y: f32) -> f32 {
        let mut v = y;
        for &s in &self.layout_cache.section_pads {
            if v >= s {
                v += SECTION_PAD;
            }
        }
        v
    }

    /// The room between the margins of a page of `section`, before its
    /// headers and footers take any more.
    fn section_body_height(&self, section: usize) -> f32 {
        let sec = self
            .pagination
            .secs
            .get(section)
            .map_or(&self.doc.section, |(_, s)| s);
        let p = &self.doc.props;
        let margins = sec.effective_margins(p);
        (p.page_height as f32
            - margins.top.unsigned_abs() as f32
            - margins.bottom.unsigned_abs() as f32)
            / 20.0
    }

    /// A table row, or the rows that merged cells tie together, as
    /// pagination units: slices cut where no line of any cell is cut in two,
    /// so a row taller than what is left of the page carries on over the
    /// next, as in the original. Rows with nowhere to cut are one unit.
    fn row_units(&self, rows: &[Block]) -> Vec<paginate::Unit> {
        let start = rows[0].top;
        let height = rows.last().map_or(0.0, |b| b.top + b.height - start);
        // Every cell line's top and bottom, from the first row's top.
        let mut lines = Vec::new();
        let cells = rows.iter().filter_map(|b| b.row.as_ref());
        for &(first, last, _, _) in cells.flat_map(|row| &row.cells) {
            for p in first..=last {
                let Some(l) = self.layout_cache.layouts.get(p).and_then(|l| l.as_ref()) else {
                    continue;
                };
                let top = self.layout_cache.tops[p] - start;
                lines.extend(
                    l.lines
                        .iter()
                        .map(|line| (top + line.top, top + line.top + line.height)),
                );
            }
        }
        let mut cuts: Vec<f32> = lines
            .iter()
            .map(|&(_, bottom)| bottom)
            .chain(rows.iter().skip(1).map(|b| b.top - start))
            .filter(|&c| c > 0.5 && c < height - 0.5)
            .filter(|&c| !lines.iter().any(|&(t, bm)| t < c - 0.01 && bm > c + 0.01))
            .collect();
        for b in rows.iter().filter(|b| self.stays_whole(b)) {
            let (top, bottom) = (b.top - start, b.top - start + b.height);
            cuts.retain(|&c| c <= top + 0.01 || c >= bottom - 0.01);
        }
        cuts.sort_by(f32::total_cmp);
        cuts.dedup_by(|a, b| (*a - *b).abs() < 0.01);
        let top = self.unpad(start);
        let edges: Vec<f32> = std::iter::once(0.0)
            .chain(cuts)
            .chain(std::iter::once(height))
            .collect();
        let mut units: Vec<paginate::Unit> = Vec::with_capacity(edges.len() - 1);
        for edge in edges.windows(2) {
            // The row the slice starts in.
            let row = rows.partition_point(|b| b.top - start <= edge[0] + 0.01);
            let para = rows[row.saturating_sub(1)].first;
            let before = units.last_mut().filter(|u| u.para == para);
            let line = before.map_or(0, |u| {
                u.last = false;
                u.line + 1
            });
            units.push(paginate::Unit {
                para,
                line,
                top: top + edge[0],
                bottom: top + edge[1],
                first: line == 0,
                last: true,
                hard_break: false,
                break_only: false,
                spare: 0.0,
                column_break: false,
                notes: 0.0,
                before: 0.0,
                gap: if edge[0] == 0.0 {
                    rows[0].gap
                } else {
                    Default::default()
                },
            });
        }
        units
    }

    /// Whether a row kept whole can be: it is cut only when its section's
    /// pages, with the tallest headers and footers among them, could not
    /// hold it.
    fn stays_whole(&self, b: &Block) -> bool {
        if !b.row.as_ref().is_some_and(|row| row.props.keep_whole) {
            return false;
        }
        let secs = &self.pagination.secs;
        let section = secs.partition_point(|(first, _)| *first <= b.first);
        let extra = &self.pagination.page_body_extra;
        let extra = extra.iter().map(|(top, bottom)| top + bottom);
        b.height <= self.section_body_height(section.saturating_sub(1)) - extra.fold(0.0, f32::max)
    }

    /// Only consecutive rows at the start of a table repeat.
    fn repeated_table_headers(&self, keeps: &mut [Keeps]) -> Vec<Option<paginate::RepeatedHeader>> {
        let mut headers = Vec::new();
        let mut blocks = self.layout_cache.blocks.iter().peekable();
        while let Some(first) = blocks.next() {
            if first
                .row
                .as_ref()
                .is_none_or(|row| !row.props.repeat_header)
            {
                // A flag later in this table does not start a new header.
                while first.row.is_some() && blocks.peek().is_some_and(|b| b.row.is_some()) {
                    blocks.next();
                }
                continue;
            }
            let mut last = first;
            while blocks.peek().is_some_and(|block| {
                block
                    .row
                    .as_ref()
                    .is_some_and(|row| row.props.repeat_header)
            }) {
                last = blocks.next().unwrap();
            }
            let Some(body) = blocks.peek().filter(|b| b.row.is_some()) else {
                continue;
            };
            let header = paginate::RepeatedHeader {
                from: self.unpad(first.top),
                to: self.unpad(body.top),
                first_para: first.first,
                end_para: last.last + 1,
            };
            for keep in &mut keeps[first.first..=last.last] {
                keep.keep_together = true;
                keep.keep_with_next = true;
            }
            if headers.is_empty() {
                headers.resize(keeps.len(), None);
            }
            while let Some(body) = blocks.next_if(|b| b.row.is_some()) {
                headers[body.first] = Some(header);
            }
        }
        headers
    }

    pub(super) fn repaginate(&mut self) {
        self.geometry_generation = next_generation();
        let p = &self.doc.props;
        // Lines of paragraphs, and table rows in slices that can go on
        // different pages.
        let mut units = Vec::new();
        let n = self.doc.main.paras.len();
        let mut blocks = &self.layout_cache.blocks[..];
        while let Some(b) = blocks.first() {
            let tied = tied_rows(blocks);
            let (group, rest) = blocks.split_at(tied);
            blocks = rest;
            match &b.row {
                None => {
                    let l = self.layout(b.first);
                    units.extend(paginate::line_units(b.first, l, self.unpad(b.top)));
                    // The empty line after a closing page break is placed
                    // only at the end of the document; elsewhere the next
                    // paragraph starts the new page.
                    if b.first + 1 < n && break_tail(l) > 0.0 {
                        units.pop();
                        if let Some(u) = units.last_mut() {
                            u.last = true;
                        }
                    }
                }
                Some(_) => units.extend(self.row_units(group)),
            }
        }
        for u in self.end_note_units() {
            let k = units.partition_point(|x| x.para <= u.para);
            units.insert(k, u);
        }
        self.note_room(&mut units);
        let mut keeps: Vec<Keeps> = self
            .doc
            .main
            .paras
            .iter()
            .map(|p| Keeps {
                page_break_before: p.pap.page_break_before,
                keep_with_next: p.pap.keep_with_next,
                keep_together: p.pap.keep_together,
                blank_section_break: p.mark == Mark::SectionBreak && p.is_empty(),
                widow_control: p.pap.widow_control,
            })
            .collect();
        let sections: Vec<paginate::SectionLayout> = self
            .pagination
            .secs
            .iter()
            .map(|(first, s)| paginate::SectionLayout {
                first_para: *first,
                start: s.start,
                columns: s.columns.max(1) as usize,
                column_width: s.column_width(self.section_text_width(s)) as f32 / 20.0,
                spacing: s.column_spacing as f32 / 20.0,
            })
            .collect();
        let headers = self.repeated_table_headers(&mut keeps);
        let mut bands = paginate::paginate_with_section_heights(
            &units,
            &keeps,
            &sections,
            notes::NOTE_SEP,
            &headers,
            |page, section| {
                let (top, bottom) = self
                    .pagination
                    .page_body_extra
                    .get(page)
                    .copied()
                    .unwrap_or_default();
                self.section_body_height(section) - top - bottom
            },
        );
        let left_margin = |section, page| {
            self.pagination
                .secs
                .get(section)
                .map_or(&self.doc.section, |(_, s)| s)
                .effective_margins(p)
                .page_margins(p.mirror_margins, page)
                .0
        };
        let (mut page, mut left) = (usize::MAX, 0);
        for band in &mut bands {
            let band_left = left_margin(band.section, band.page);
            if page != band.page {
                page = band.page;
                left = band_left;
            }
            band.x += (band_left - left) as f32 / 20.0;
        }
        self.pagination.bands = bands;
        self.pagination.pages = paginate::page_starts(&self.pagination.bands);
        self.pagination.laid_out_page = (p.page_height, p.margin_top, p.margin_bottom);
    }
}

/// The height of the empty line a paragraph ending in a page break has
/// after the break, or 0. That line holds the insertion point on the next
/// page. Only the document's last paragraph gives it room, so a document
/// that ends in a page break shows the page after it, while a break in
/// the middle lets the next paragraph start at the top of the new page.
fn break_tail(l: &ParaLayout) -> f32 {
    match l.lines.as_slice() {
        [.., before, last] if before.hard_break && last.start == last.end => last.height,
        _ => 0.0,
    }
}

/// A row of a table inside a cell, fitted to the `avail` twips of text in
/// that cell: it starts at the cell's left, and is narrowed (its cells in
/// proportion) if it would stick out.
fn fitted_row(paras: &[Paragraph], row: &table::Row, avail: Twips) -> quill_core::RowProps {
    let mut props = table::row_props(paras, row, avail);
    if props.align == Align::Left {
        props.indent = props.gap / 2;
    }
    let width = props.width();
    let room = avail.max(props.gap + 72);
    if width > room {
        for c in &mut props.cells {
            c.width = ((c.width as i64 * room as i64 / width as i64) as Twips).max(props.gap + 12);
        }
    }
    props
}

/// The layout widths of the paragraphs in the tables inside cell `a..=b`,
/// whose cell paragraphs are `level` tables deep and `avail` twips wide.
fn size_nested(paras: &[Paragraph], a: usize, b: usize, level: u8, avail: Twips, want: &mut [f32]) {
    let mut j = a;
    while j <= b {
        if paras[j].pap.level() > level
            && let Some(row) = table::row_at_level(paras, j, level + 1)
            && row.end <= b
        {
            let props = fitted_row(paras, &row, avail);
            for (k, &(ia, ib)) in row.cells.iter().enumerate() {
                let w = props.cells[k].width - props.room(k).across();
                want[ia..=ib].fill((w as f32 / 20.0).max(12.0));
                size_nested(paras, ia, ib, level + 1, w, want);
            }
            want[row.end] = 12.0;
            j = row.end + 1;
        } else {
            j += 1;
        }
    }
}

/// One cell being placed: its text, where its paragraphs are written in
/// the layout arrays, and the tables inside it.
struct CellPlace<'a, 'b, 't> {
    text: &'a CellText<'t>,
    tops: &'a mut [f32],
    xs: &'a mut [f32],
    a: usize,
    b: usize,
    level: u8,
    left: f32,
    avail: Twips,
    y: f32,
    nested: &'b mut Vec<NestedRow>,
    spans: Vec<MergeSpan>,
    above: Option<usize>,
}

impl CellPlace<'_, '_, '_> {
    /// Place one nested table row at the cell's current y.
    fn place_nested_row(&mut self, row: &table::Row) {
        let paras = self.text.paras;
        let props = fitted_row(paras, row, self.avail);
        let lefts = props.lefts(self.avail);
        let carries_on = |span: &MergeSpan| {
            lefts.iter().zip(&props.cells).any(|(l, c)| {
                c.vmerge == quill_core::VMerge::Continue
                    && (self.left + *l as f32 / 20.0 - span.left).abs() < 1.0
            })
        };
        if let Some(last) = self.above {
            self.y += end_nested_merges(&mut self.spans, carries_on, self.nested, last, self.tops);
        }
        let mut props = props;
        let deeper = |q: usize| (self.a..=self.b).contains(&q) && paras[q].pap.level() > self.level;
        let starts = row.first == 0 || !deeper(row.first - 1);
        let spaced = Spaced::new(&props, starts, !deeper(row.end + 1));
        let lead = spaced.as_ref().map_or(0.0, |s| s.lead);
        let rooms = if spaced.is_some() {
            (0.0, 0.0)
        } else {
            let near = |r: Option<table::Row>| {
                r.map(|r| {
                    let props = fitted_row(paras, &r, self.avail);
                    let lefts = props.lefts(self.avail);
                    (props, lefts)
                })
            };
            let before = (row.first > 0 && deeper(row.first - 1))
                .then(|| table::row_at_level(paras, row.first - 1, self.level + 1))
                .flatten();
            let after = deeper(row.end + 1)
                .then(|| table::row_at_level(paras, row.end + 1, self.level + 1))
                .flatten();
            line_rooms(
                near(before).as_ref(),
                (&props, &lefts),
                near(after).as_ref(),
            )
        };
        let pad = props.gap as f32 / 40.0;
        let mark = self.nested.len();
        let mut tallest: f32 = 0.0;
        let mut cells = Vec::new();
        let mut used = Vec::new();
        let boxes = cell_boxes(&props, &lefts, self.left);
        let box_top = self.y + lead;
        let mut set_room = SetRoom::default();
        for (k, &(ia, ib)) in row.cells.iter().enumerate() {
            let (x0, x1) = boxes[k];
            let (cell_pad, room) = cell_room(&props, k, (x0, x1));
            set_room.add(cell_pad, rooms);
            let end = place_cell(
                self.text,
                self.tops,
                self.xs,
                (ia, ib),
                self.level + 1,
                x0 + cell_pad.left as f32 / 20.0,
                room,
                box_top + rooms.0 + cell_pad.top as f32 / 20.0,
                self.nested,
            ) + cell_pad.bottom as f32 / 20.0
                + rooms.1
                - hides(&props.cells[k], self.text, (ia, ib), false);
            let first = (self.text.first_line)(ia) + rooms.0;
            let wants = row_wants(&props.cells[k], (first, cell_pad), end - box_top);
            tallest = tallest.max(wants);
            used.push(end - box_top);
            cells.push((ia, ib, x0, x1));
        }
        let (h, over) = set_room.height(props.height, tallest);
        align_cells(
            &props,
            &cells,
            &used,
            h,
            self.tops,
            &mut self.nested[mark..],
        );
        let boxed = spaced.map(|s| s.boxed(&props, &boxes, h));
        let row_height = boxed.as_ref().map_or(h, |b| b.bottom + b.tail);
        let placed = RowCells {
            cells: &cells,
            used: &used,
            height: h,
            block: mark,
        };
        let mut geom = self.above.map(|last| &mut self.nested[last].geom);
        let joined_above = join_merges(&mut self.spans, &placed, &mut props, geom.as_deref_mut());
        let yields_above = share_row_edges(geom, &cells, &props, &joined_above);
        let joined_below = vec![false; cells.len()];
        self.tops[row.end] = self.y;
        self.xs[row.end] = cells.last().map_or(self.left, |c| c.3) + pad;
        // Before the tables in its own cells, which were placed first:
        // rows are drawn in this order, and a row's shading must not
        // cover the lines of a table inside it.
        self.nested.insert(
            mark,
            NestedRow {
                first: row.first,
                last: row.end,
                level: self.level + 1,
                top: self.y,
                height: row_height,
                geom: RowGeom {
                    cells,
                    props,
                    nested: Vec::new(),
                    yields_below: vec![None; yields_above.len()],
                    joined_below,
                    joined_above,
                    yields_above,
                    merged_diagonals: Vec::new(),
                    boxed,
                    over_setting: over + row_height - h,
                },
            },
        );
        self.above = Some(mark);
        self.y += row_height;
    }

    /// Place one paragraph of the cell that is not a nested table row.
    fn place_plain_para(&mut self, j: usize) {
        let paras = self.text.paras;
        if let Some(last) = self.above.take() {
            self.y += end_nested_merges(&mut self.spans, |_| false, self.nested, last, self.tops);
        }
        self.tops[j] = self.y;
        self.xs[j] = self.left;
        // The empty paragraph a cell needs after a table in it takes
        // only a sliver of room, until something is typed in it.
        let after_table = j == self.b
            && j > self.a
            && paras[j].text.is_empty()
            && paras[j - 1].mark == Mark::RowEnd
            && paras[j - 1].pap.level() > self.level;
        self.y += if after_table {
            (self.text.height)(j).min(AFTER_TABLE)
        } else {
            (self.text.height)(j)
        };
    }
}

/// Place the paragraphs of cell `a..=b` (`level` tables deep, text
/// starting at `left` and `avail` twips wide) one under another from `y`,
/// the tables inside it laid out as rows of cells side by side. Returns
/// where the cell's contents end.
// It recurses into nested tables, so it carries the arrays it fills (tops,
// xs, nested) and the cell's place in points and twips. They have
// different types and no value of their own, so they stay separate.
#[allow(clippy::too_many_arguments)]
fn place_cell(
    text: &CellText,
    tops: &mut [f32],
    xs: &mut [f32],
    (a, b): (usize, usize),
    level: u8,
    left: f32,
    avail: Twips,
    y: f32,
    nested: &mut Vec<NestedRow>,
) -> f32 {
    let mut cell = CellPlace {
        text,
        tops,
        xs,
        a,
        b,
        level,
        left,
        avail,
        y,
        nested,
        spans: Vec::new(),
        above: None,
    };
    let paras = text.paras;
    let mut j = a;
    while j <= b {
        if paras[j].pap.level() > level
            && let Some(row) = table::row_at_level(paras, j, level + 1)
            && row.end <= b
        {
            cell.place_nested_row(&row);
            j = row.end + 1;
        } else {
            cell.place_plain_para(j);
            j += 1;
        }
    }
    if let Some(last) = cell.above.take() {
        cell.y += end_nested_merges(&mut cell.spans, |_| false, cell.nested, last, cell.tops);
    }
    cell.y
}

/// A vertical merge being laid out: its cell's left boundary, its cell
/// in the last row placed, the height its text needs and the height of its
/// rows so far, in points.
/// The frames' clear areas that reach a paragraph of height `h` at `y`,
/// with their tops and bottoms measured from the paragraph's top.
fn clears_over(clears: &[quill_layout::Clear], y: f32, h: f32) -> Vec<quill_layout::Clear> {
    clears
        .iter()
        .filter(|c| c.bottom > y && c.top < y + h.max(1.0))
        .map(|c| quill_layout::Clear {
            top: c.top - y,
            bottom: c.bottom - y,
            ..*c
        })
        .collect()
}

/// What laying out cells reads: the paragraphs, their heights and the
/// height of their first lines.
struct CellText<'a> {
    paras: &'a [Paragraph],
    height: &'a dyn Fn(usize) -> f32,
    first_line: &'a dyn Fn(usize) -> f32,
    /// What `hidden_mark` gives.
    hidden_mark: &'a dyn Fn(usize, bool) -> f32,
}

/// What a cell asks of its row's height, `used` being all its contents
/// take. The top of a vertical merge has the rows below for its text: it
/// asks of this row only its first line, and the last row of the merge
/// grows for the rest, as in the original.
/// What a row with cell spacing keeps above and below its cells' boxes.
struct Spaced {
    /// From the row's top to its boxes: the gap, and on a table's first
    /// row the outline's top line too.
    lead: f32,
    /// Below its boxes: on a table's last row, the gap and the outline's
    /// bottom line.
    tail: f32,
    first: bool,
    last: bool,
}

impl Spaced {
    fn new(props: &RowProps, first: bool, last: bool) -> Option<Spaced> {
        if props.cell_spacing <= 0 {
            return None;
        }
        let gap = props.cell_gap();
        let line = |l: &quill_core::props::BorderLine| if l.is_none() { 0.0 } else { l.points() };
        Some(Spaced {
            lead: gap + if first { line(&props.outline.top) } else { 0.0 },
            tail: if last {
                gap + line(&props.outline.bottom)
            } else {
                0.0
            },
            first,
            last,
        })
    }

    /// Where the row's boxes and outline sit, `height` being the boxes'.
    fn boxed(self, props: &RowProps, boxes: &[(f32, f32)], height: f32) -> BoxedRow {
        let gap = props.cell_gap();
        let (left, right) = match (boxes.first(), boxes.last()) {
            (Some(a), Some(b)) => (a.0 - gap, b.1 + gap),
            _ => (0.0, 0.0),
        };
        BoxedRow {
            top: self.lead,
            bottom: self.lead + height,
            tail: self.tail,
            outline_x: (left, right),
            first: self.first,
            last: self.last,
        }
    }
}

/// Each cell's left and right edges, from `left`: where the cell's
/// columns are, or with cell spacing its box, as Word draws it. The first
/// box stays where the first cell would be and the outline goes round it
/// twice the spacing further out; each box gives up room for the gaps, so
/// the table keeps its width.
fn cell_boxes(props: &RowProps, lefts: &[Twips], left: f32) -> Vec<(f32, f32)> {
    let gap = if props.cell_spacing > 0 {
        props.cell_gap()
    } else {
        0.0
    };
    let n = props.cells.len().min(lefts.len());
    (0..n)
        .map(|k| {
            let x0 = left + lefts[k] as f32 / 20.0;
            let x1 = x0 + props.cells[k].width as f32 / 20.0;
            if gap == 0.0 {
                return (x0, x1);
            }
            let x0 = if k == 0 { x0 } else { x0 - gap / 2.0 };
            let x1 = x1 - gap * if k + 1 == n { 2.0 } else { 1.5 };
            (x0, x1.max(x0 + 1.0))
        })
        .collect()
}

/// The room round cell `k`'s text and the width left for it, in twips:
/// `(x0, x1)` is the cell's box when the row has cell spacing.
fn cell_room(props: &RowProps, k: usize, (x0, x1): (f32, f32)) -> (Padding, Twips) {
    if props.cell_spacing <= 0 {
        let pad = props.room(k);
        return (pad, props.cells[k].width - pad.across());
    }
    let pad = props.boxed_room(k);
    let width = ((x1 - x0) * 20.0).round() as Twips;
    (
        pad,
        (width - pad.across()).max(quill_core::props::MIN_CELL_TEXT),
    )
}

/// The room a row keeps for the lines along its top and bottom edges, as
/// Word gives them: each line takes its whole width, half in the row on
/// either side of it, so the text clears it. `before` and `after` are the
/// rows above and below in the same table, with their cells' left edges.
/// Room above and below a row's lines: none when the row is spaced;
/// otherwise the room left by the lines directly above and below it.
fn row_line_rooms(
    paras: &[Paragraph],
    row: &table::Row,
    text_width: Twips,
    props: &RowProps,
    lefts: &Vec<Twips>,
) -> (f32, f32) {
    let n = paras.len();
    let near = |r: Option<table::Row>| {
        r.map(|r| {
            let props = table::row_props(paras, &r, text_width);
            let lefts = props.lefts(text_width);
            (props, lefts)
        })
    };
    let before = (row.first > 0 && paras[row.first - 1].pap.level() >= 1)
        .then(|| table::row_at_level(paras, row.first - 1, 1))
        .flatten();
    let after = (row.end + 1 < n && paras[row.end + 1].pap.level() >= 1)
        .then(|| table::row_at_level(paras, row.end + 1, 1))
        .flatten();
    line_rooms(near(before).as_ref(), (props, lefts), near(after).as_ref())
}

fn line_rooms(
    before: Option<&(RowProps, Vec<Twips>)>,
    (props, lefts): (&RowProps, &Vec<Twips>),
    after: Option<&(RowProps, Vec<Twips>)>,
) -> (f32, f32) {
    let this = (props, lefts.as_slice());
    let above = before.map(|(p, l)| (p, l.as_slice()));
    let below = after.map(|(p, l)| (p, l.as_slice()));
    (
        edge_line(above, Some(this)) / 2.0,
        edge_line(Some(this), below) / 2.0,
    )
}

/// The thickest line drawn along the edge between rows `upper` and
/// `lower`, either of which may be missing at a table's top or bottom:
/// where two cells meet edge to edge, the line that wins (`stronger`),
/// none under a cell merged down, and elsewhere each cell's own.
fn edge_line(upper: Option<(&RowProps, &[Twips])>, lower: Option<(&RowProps, &[Twips])>) -> f32 {
    use quill_core::VMerge;
    let span = |(p, l): (&RowProps, &[Twips]), k: usize| (l[k], l[k] + p.cells[k].width);
    let count = |r: Option<(&RowProps, &[Twips])>| r.map_or(0, |(p, l)| p.cells.len().min(l.len()));
    let mut widest: f32 = 0.0;
    let mut matched = vec![false; count(upper)];
    for k in 0..count(lower) {
        let lower = lower.expect("counted");
        let cell = &lower.0.cells[k];
        let at = span(lower, k);
        let j = upper.and_then(|u| {
            (0..count(upper)).find(|&j| {
                let s = span(u, j);
                (s.0 - at.0).abs() < 10 && (s.1 - at.1).abs() < 10
            })
        });
        if let Some(j) = j {
            matched[j] = true;
        }
        if cell.vmerge == VMerge::Continue {
            continue;
        }
        let line = match (upper, j) {
            (Some(u), Some(j)) => {
                super::drawing::stronger(u.0.cells[j].borders.bottom, cell.borders.top)
            }
            _ => cell.borders.top,
        };
        widest = widest.max(line.points());
    }
    if let Some(u) = upper {
        for (j, done) in matched.iter().enumerate() {
            if !done {
                widest = widest.max(u.0.cells[j].borders.bottom.points());
            }
        }
    }
    widest
}

/// Half the thickest line `side` picks from a row's cells: how far lines
/// centered on the row's edge reach beyond it.
fn half_line(
    props: &RowProps,
    side: impl Fn(&quill_core::props::Borders) -> quill_core::props::BorderLine,
) -> f32 {
    props
        .cells
        .iter()
        .map(|c| side(&c.borders).points() / 2.0)
        .fold(0.0, f32::max)
}

/// The room a row's cells keep round their text, which a height set for
/// the row does not include. Word draws a row of at least some height
/// that much and its padding above and below, and the lines along its
/// edges; a row of an exact height that much and its padding below.
#[derive(Default)]
struct SetRoom {
    /// The most padding and line room above and below any cell's text.
    padded: f32,
    /// The most padding below any cell's text.
    below: f32,
}

impl SetRoom {
    /// Take in a cell's padding and the row's line rooms above and below.
    fn add(&mut self, pad: Padding, (above, under): (f32, f32)) {
        let pt = |t: Twips| t as f32 / 20.0;
        self.padded = self
            .padded
            .max(above + under + pt(pad.top) + pt(pad.bottom));
        self.below = self.below.max(pt(pad.bottom));
    }

    /// The row's height, `tallest` being what its cells ask, and how much
    /// taller than a height setting it is drawn: with a minimum, which
    /// an automatic row takes when its edge is dragged, or an exact one.
    fn height(&self, set: quill_core::RowHeight, tallest: f32) -> (f32, f32) {
        match set {
            quill_core::RowHeight::Auto => (tallest, self.padded),
            quill_core::RowHeight::AtLeast(t) => {
                (tallest.max(t as f32 / 20.0 + self.padded), self.padded)
            }
            quill_core::RowHeight::Exactly(t) => (t as f32 / 20.0 + self.below, self.below),
        }
    }
}

/// How much of the cell holding paragraphs `a..=b` its row leaves out:
/// its last line, when the cell is set to hide its end mark (Word's
/// `hideMark`) and that line holds only the mark. Even a cell's only line
/// goes, so a row of empty cells is as tall as their padding, except in
/// the row that starts the document (`at_start`), where Word keeps it.
fn hides(cell: &CellProps, text: &CellText, (a, b): (usize, usize), at_start: bool) -> f32 {
    if cell.hide_mark {
        (text.hidden_mark)(b, at_start && a == b)
    } else {
        0.0
    }
}

fn row_wants(cell: &CellProps, (first_line, pad): (f32, Padding), used: f32) -> f32 {
    if cell.vmerge == quill_core::VMerge::Restart {
        (first_line + pad.top as f32 / 20.0).min(used)
    } else {
        used
    }
}

/// How far down a cell's text moves into `spare` room.
fn aligned_down(valign: VAlign, spare: f32) -> f32 {
    let spare = spare.max(0.0);
    match valign {
        VAlign::Top => 0.0,
        VAlign::Center => (spare / 2.0).round(),
        VAlign::Bottom => spare,
    }
}

/// Move the contents of the cell holding paragraphs `a..=b` down.
fn move_cell(tops: &mut [f32], nested: &mut [NestedRow], (a, b): (usize, usize), down: f32) {
    if down > 0.0 {
        tops[a..=b].iter_mut().for_each(|t| *t += down);
        for n in nested.iter_mut().filter(|n| n.first >= a && n.last <= b) {
            n.top += down;
        }
    }
}

/// Cells set to Center or Bottom move their text down into the room the
/// row has spare. A merged cell does so when its last row is known.
fn align_cells(
    props: &RowProps,
    cells: &[(usize, usize, f32, f32)],
    used: &[f32],
    height: f32,
    tops: &mut [f32],
    nested: &mut [NestedRow],
) {
    for (k, &(a, b, ..)) in cells.iter().enumerate() {
        if props.cells[k].vmerge != quill_core::VMerge::Restart {
            let down = aligned_down(props.cells[k].valign, height - used[k]);
            move_cell(tops, nested, (a, b), down);
        }
    }
}

/// A row as placed: its cells, the height each one's contents take, its
/// own height and where it is among the rows placed.
struct RowCells<'a> {
    cells: &'a [(usize, usize, f32, f32)],
    used: &'a [f32],
    height: f32,
    block: usize,
}

/// Join a row to the merges open above it, `above` being the row before,
/// and open the ones it starts. Returns which cells carry on from above;
/// those take the top cell's shading, as in the original.
fn join_merges(
    spans: &mut Vec<MergeSpan>,
    row: &RowCells,
    props: &mut RowProps,
    above: Option<&mut RowGeom>,
) -> Vec<bool> {
    let mut joined_above = vec![false; row.cells.len()];
    if let Some(above) = above {
        for s in spans.iter_mut() {
            s.have += row.height;
            above.joined_below[s.cell] = true;
            if let Some(k) = row.cells.iter().position(|c| (c.2 - s.left).abs() < 1.0) {
                s.cell = k;
                joined_above[k] = true;
                props.cells[k].shading_color = s.shading;
            }
        }
    }
    for (k, c) in row.cells.iter().enumerate() {
        if props.cells[k].vmerge == quill_core::VMerge::Restart {
            spans.push(MergeSpan {
                left: c.2,
                cell: k,
                need: row.used[k],
                have: row.height,
                shading: props.cells[k].shading_color,
                valign: props.cells[k].valign,
                text: (c.0, c.1),
                block: row.block,
            });
        }
    }
    joined_above
}

/// Where a cell sits right under a cell of the row above, edge to edge,
/// the line between them is one line, as in Word: the heavier of the upper
/// cell's bottom and the lower cell's top, drawn by its own cell. Records
/// which side gives way, in `above` and in the result for this row.
fn share_row_edges(
    above: Option<&mut RowGeom>,
    cells: &[(usize, usize, f32, f32)],
    props: &RowProps,
    joined_above: &[bool],
) -> Vec<Option<f32>> {
    let mut yields = vec![None; cells.len()];
    let Some(above) = above else {
        return yields;
    };
    // Cells set apart share no edges.
    if props.cell_spacing > 0 || above.props.cell_spacing > 0 {
        return yields;
    }
    for (k, c) in cells.iter().enumerate() {
        if joined_above[k] {
            continue;
        }
        let Some(j) = above
            .cells
            .iter()
            .position(|u| (u.2 - c.2).abs() < 0.5 && (u.3 - c.3).abs() < 0.5)
        else {
            continue;
        };
        if above.joined_below.get(j) == Some(&true) {
            continue;
        }
        let upper = above.props.cells[j].borders.bottom;
        let lower = props.cells[k].borders.top;
        let line = super::drawing::stronger(upper, lower);
        if line == upper {
            yields[k] = Some(line.points());
        } else {
            above.yields_below[j] = Some(line.points());
        }
    }
    yields
}

/// Take the merges the next row does not continue out of `spans`, with how
/// much their last row must grow for their text.
fn close_merges(
    spans: &mut Vec<MergeSpan>,
    continues: impl Fn(&MergeSpan) -> bool,
) -> (f32, Vec<MergeSpan>) {
    let (open, closed): (Vec<_>, Vec<_>) = spans.drain(..).partition(|s| continues(s));
    *spans = open;
    let extra = closed
        .iter()
        .map(|s| s.need - s.have)
        .fold(0.0f32, f32::max);
    (extra, closed)
}

/// Close the merges the next row does not continue: the row above, the
/// last of `blocks`, grows if their text needs more room.
fn end_merges(
    spans: &mut Vec<MergeSpan>,
    continues: impl Fn(&MergeSpan) -> bool,
    blocks: &mut [Block],
    tops: &mut [f32],
    y: &mut f32,
) {
    let (extra, closed) = close_merges(spans, continues);
    if extra > 0.0
        && let Some(last) = blocks.last_mut()
    {
        last.height += extra;
        *y += extra;
    }
    for s in closed {
        let down = aligned_down(s.valign, s.have + extra - s.need);
        if let Some(row) = blocks.get_mut(s.block).and_then(|b| b.row.as_mut()) {
            move_cell(tops, &mut row.nested, s.text, down);
        }
    }
}

/// `end_merges` for a table inside a cell, whose last row is `nested[last]`.
/// Returns how much that row grew.
fn end_nested_merges(
    spans: &mut Vec<MergeSpan>,
    continues: impl Fn(&MergeSpan) -> bool,
    nested: &mut [NestedRow],
    last: usize,
    tops: &mut [f32],
) -> f32 {
    let (extra, closed) = close_merges(spans, continues);
    nested[last].height += extra;
    for s in closed {
        let down = aligned_down(s.valign, s.have + extra - s.need);
        move_cell(tops, &mut nested[s.block..], s.text, down);
    }
    extra
}

/// How many of the first `blocks` go to the page breaker together: the rows
/// tied by cells merged down, or one block.
fn tied_rows(blocks: &[Block]) -> usize {
    let tied = |b: &&Block| {
        b.row
            .as_ref()
            .is_some_and(|r| r.joined_below.iter().any(|&j| j))
    };
    (blocks.iter().take_while(tied).count() + 1).min(blocks.len())
}

/// A floating table placed above where it comes in the text also pushes
/// aside the paragraphs already placed there.
fn wrap_text_above(
    want_wrap: &mut [Vec<quill_layout::Clear>],
    blocks: &[Block],
    clears: &[TableClear],
) {
    for &TableClear { clear, anchor, .. } in clears.iter().filter(|c| c.clear.top < c.anchor) {
        for b in blocks.iter().filter(|b| b.row.is_none() && b.top < anchor) {
            want_wrap[b.first].extend(clears_over(&[clear], b.top, b.height));
        }
    }
}

/// What placing a table row moves: where the next block starts, the
/// paragraph positions, the blocks so far and the merges still open.
struct RowOut<'a> {
    y: &'a mut f32,
    tops: &'a mut [f32],
    xs: &'a mut [f32],
    blocks: &'a mut Vec<Block>,
    spans: &'a mut Vec<MergeSpan>,
}

/// Use the restart cell's diagonals across the full height of the merge,
/// clipping them to each row so later cell shading cannot cover them.
pub(super) fn place_merged_diagonals(blocks: &mut [Block]) {
    for first in 0..blocks.len() {
        let (head, rest) = blocks[first..].split_first_mut().unwrap();
        let Some(row) = &mut head.row else {
            continue;
        };
        for (cell, props) in row.props.cells.iter().enumerate() {
            if !row.joined_below[cell]
                || row.joined_above[cell]
                || (props.diagonal_down.is_none() && props.diagonal_up.is_none())
            {
                continue;
            }
            let left = row.cells[cell].2;
            let mut continued = Vec::new();
            let mut bottom = head.top + head.height;
            for b in rest.iter_mut() {
                let Some(next) = &mut b.row else {
                    break;
                };
                let Some(k) = next
                    .cells
                    .iter()
                    .enumerate()
                    .position(|(k, c)| next.joined_above[k] && (c.2 - left).abs() < 1.0)
                else {
                    break;
                };
                bottom = b.top + b.height;
                continued.push((&mut next.merged_diagonals, k));
                if !next.joined_below[k] {
                    break;
                }
            }
            let line = MergedDiagonals {
                cell,
                top: head.top,
                bottom,
                down: props.diagonal_down,
                up: props.diagonal_up,
            };
            row.merged_diagonals.push(line);
            for (diagonals, cell) in continued {
                diagonals.push(MergedDiagonals { cell, ..line });
            }
        }
    }
}

struct MergeSpan {
    left: f32,
    cell: usize,
    need: f32,
    have: f32,
    /// The top cell's shading and where its text sits.
    shading: Option<Rgb>,
    valign: VAlign,
    /// The top cell's paragraphs and the row they are in.
    text: (usize, usize),
    block: usize,
}

/// The room left under a table at the end of a cell, in points.
const AFTER_TABLE: f32 = 3.0;

/// The header and footer stories page `k` uses, from `page_sections`.
fn page_header_stories(first_page: bool, even_odd: bool, k: usize) -> (StoryId, StoryId) {
    if first_page {
        (StoryId::FirstHeader, StoryId::FirstFooter)
    } else if even_odd && k % 2 == 1 {
        (StoryId::EvenHeader, StoryId::EvenFooter)
    } else {
        (StoryId::Header, StoryId::Footer)
    }
}

/// The height of header content that can extend the body margin.
fn header_flow_height(paras: &[Paragraph], layouts: &[quill_layout::ParaLayout]) -> f32 {
    paras
        .iter()
        .zip(layouts)
        .filter(|(p, _)| !p.pap.frame.is_some_and(|frame| frame.overlay))
        .map(|(_, layout)| layout.height)
        .sum()
}

fn has_page_count(para: &Paragraph) -> bool {
    para.text.contains(chars::FIELD_PAGES)
}

/// The page part of a header's layout key: the page when it shows the page
/// number, 0 when every page looks the same.
fn hf_page_key(paras: &[quill_core::Paragraph], k: usize) -> u32 {
    if paras.iter().any(|p| p.text.contains(chars::FIELD_PAGE)) {
        k as u32 + 1
    } else {
        0
    }
}
