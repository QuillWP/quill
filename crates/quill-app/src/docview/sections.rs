//! Sections and columns (Format > Section): which settings each part of
//! the text has, how wide its columns are, and where each column's share
//! of the text sits on its page. Normal view shows a section's text one
//! column wide, as the original does; Page Layout view, Print Preview and
//! printing put the columns side by side.

use super::drawing::Painter;
use super::{DocView, SECTION_PAD, TEXT_LEFT, TEXT_TOP};
use crate::commands::Cmd;
use quill_core::para::Mark;
use quill_core::{PageNumberFormat, SectionProps};
use quill_layout::paginate::Band;

/// Per-page section facts for a whole layout pass.
pub(super) struct PageSections {
    /// The section each page starts in.
    pub section: Vec<usize>,
    /// Whether the page gets its section's first page header.
    pub first_page: Vec<bool>,
    /// The number printed on each page and how it is written.
    pub number: Vec<(u32, PageNumberFormat)>,
}

fn starts_on_page(page: usize, first_band_page: Option<usize>) -> bool {
    page == 0 || first_band_page.is_some_and(|first| first >= page)
}

fn next_page_number(previous: u32, section: &SectionProps, starts: bool) -> u32 {
    if section.restart_page_numbers && starts {
        section.page_number_start
    } else {
        previous.saturating_add(1)
    }
}

impl DocView {
    /// Each section's first paragraph and settings.
    pub(super) fn section_list(&self) -> Vec<(usize, SectionProps)> {
        self.doc
            .sections()
            .into_iter()
            .map(|r| (*r.start(), self.doc.section_props_at(*r.start()).clone()))
            .collect()
    }

    /// The section (from 0) paragraph `para` is in, from the last layout.
    pub(super) fn section_index(&self, para: usize) -> usize {
        self.pagination
            .secs
            .partition_point(|(first, _)| *first <= para)
            .saturating_sub(1)
    }

    /// The width of a column in the section holding paragraph `para`.
    pub(super) fn column_twips(&self, para: usize) -> i32 {
        if self.captions {
            return ((self.area.w - 2.0 * TEXT_LEFT).max(24.0) * 20.0) as i32;
        }
        if let Some(place) = self.on_page {
            return place.width;
        }
        let width = self.doc.props.text_width();
        let Some((_, s)) = self.pagination.secs.get(self.section_index(para)) else {
            return width;
        };
        s.column_width(self.section_text_width(s))
    }

    pub(super) fn section_text_width(&self, section: &SectionProps) -> i32 {
        section
            .effective_margins(&self.doc.props)
            .text_width(self.doc.props.page_width)
    }

    pub(super) fn page_horizontal_margins(&self, page: usize) -> (i32, i32) {
        self.page_section(page)
            .effective_margins(&self.doc.props)
            .page_margins(self.doc.props.mirror_margins, page)
    }

    /// The section page `k` starts in.
    pub(super) fn page_section_index(&self, k: usize) -> usize {
        let bands = &self.pagination.bands;
        let at = bands.partition_point(|b| b.page < k);
        bands.get(at).map_or(0, |b| b.section)
    }

    /// The settings that apply to page `k`: its header and footer, page
    /// numbers and so on come from the section it starts in.
    pub fn page_section(&self, k: usize) -> &SectionProps {
        self.pagination
            .secs
            .get(self.page_section_index(k))
            .map_or(&self.doc.section, |(_, s)| s)
    }

    /// Whether page `k` is the first page of its section.
    pub(super) fn starts_section(&self, k: usize) -> bool {
        let s = self.page_section_index(k);
        let first = self.pagination.bands.iter().find(|b| b.section == s);
        starts_on_page(k, first.map(|b| b.page))
    }

    /// Whether page `k` gets its section's first page header.
    pub(super) fn first_page_of_section(&self, k: usize) -> bool {
        self.page_section(k).different_first_page && self.starts_section(k)
    }

    /// The number printed on page `k` and how it is written. Numbering
    /// restarts at the section’s configured starting number.
    pub fn page_number(&self, k: usize) -> (u32, PageNumberFormat) {
        let mut n = 0u32;
        for page in 0..=k {
            let section = self.page_section(page);
            n = next_page_number(n, section, self.starts_section(page));
        }
        (n, self.page_section(k).page_number_format)
    }

    /// What `page_section_index`, `headers_for_page` and `page_number` say
    /// for every page, worked out in one sweep for loops over all pages.
    pub(super) fn page_sections(&self) -> PageSections {
        let pages = self.pagination.pages.len();
        let sections = self
            .pagination
            .bands
            .iter()
            .map(|b| b.section + 1)
            .max()
            .unwrap_or(0);
        let mut first_band = vec![None; sections];
        for b in &self.pagination.bands {
            first_band[b.section].get_or_insert(b.page);
        }
        let mut out = PageSections {
            section: Vec::with_capacity(pages),
            first_page: Vec::with_capacity(pages),
            number: Vec::with_capacity(pages),
        };
        let mut band = 0;
        let mut n = 0u32;
        for k in 0..pages {
            while band < self.pagination.bands.len() && self.pagination.bands[band].page < k {
                band += 1;
            }
            let s = self.pagination.bands.get(band).map_or(0, |b| b.section);
            let props = self
                .pagination
                .secs
                .get(s)
                .map_or(&self.doc.section, |(_, p)| p);
            let starts = starts_on_page(k, first_band.get(s).copied().flatten());
            n = next_page_number(n, props, starts);
            out.section.push(s);
            out.first_page.push(props.different_first_page && starts);
            out.number.push((n, props.page_number_format));
        }
        out
    }

    /// The width of the column the insertion point is in.
    pub fn caret_column_twips(&self) -> i32 {
        self.column_twips(self.sel.focus.para)
    }

    /// The window x of the left edge of the column the insertion point
    /// is in, for the ruler.
    pub fn column_left_window(&self) -> f32 {
        let ready = self
            .layout_cache
            .layouts
            .get(self.sel.focus.para)
            .is_some_and(Option::is_some);
        if !self.page_view || !ready {
            return self.text_left_window();
        }
        let (_, y, _) = self.caret_geometry(self.sel.focus, self.upstream);
        self.text_left_window() + self.on_page(y).1
    }

    /// The settings of the section the insertion point is in.
    pub fn current_section(&self) -> &SectionProps {
        self.doc.section_props_at(self.sel.focus.para)
    }

    /// Change the settings of every section the selection touches, as one
    /// undoable step.
    pub fn format_sections(&mut self, f: impl FnMut(&mut SectionProps)) {
        let (s, e) = self.sel.range();
        let sel = self.sel;
        self.doc.begin("Format Section", sel);
        self.doc.format_sections(s.para, e.para, f);
        self.doc.commit(sel);
    }

    /// Change the settings of the section the insertion point is in and
    /// every section after it, as one undoable step.
    pub fn format_sections_forward(&mut self, f: impl FnMut(&mut SectionProps)) {
        let last = self.doc.sections().last().map_or(0, |r| *r.end());
        let sel = self.sel;
        self.doc.begin("Format Section", sel);
        self.doc.format_sections(sel.focus.para, last, f);
        self.doc.commit(sel);
    }

    /// Change the settings of every section in the document, as one
    /// undoable step.
    pub fn format_all_sections(&mut self, f: impl FnMut(&mut SectionProps)) {
        let last = self.doc.sections().last().map_or(0, |r| *r.end());
        let sel = self.sel;
        self.doc.begin("Format Section", sel);
        self.doc.format_sections(0, last, f);
        self.doc.commit(sel);
    }

    /// The column band holding continuous y `y`.
    pub(super) fn band_at(&self, y: f32) -> Option<&Band> {
        let y = self.unpad(y);
        let k = self
            .pagination
            .bands
            .partition_point(|b| b.y <= y)
            .checked_sub(1)?;
        self.pagination.bands.get(k)
    }

    /// Where continuous y `y` is on its page: the page, and the band's
    /// offset across and down the page's text area.
    pub(super) fn on_page(&self, y: f32) -> (usize, f32, f32) {
        match self.band_at(y) {
            Some(b) => (b.page, b.x, b.top + (y - b.y)),
            None => (0, 0.0, y),
        }
    }

    /// The continuous y of a point `local` down page `k`'s text area, in
    /// its first column.
    pub(super) fn doc_y_on_page(&self, k: usize, local: f32) -> f32 {
        let on = self.pagination.bands.iter().filter(|b| b.page == k);
        let row = on.clone().rev().find(|b| b.column_top() <= local);
        let b = row
            .and_then(|row| on.clone().find(|b| b.column_top() == row.column_top()))
            .or_else(|| on.clone().next())
            .or_else(|| self.pagination.bands.iter().find(|b| b.page > k));
        match b {
            Some(b) => b.y + local - b.top,
            None => local,
        }
    }

    /// The document point under a point (`x` across from the left margin,
    /// `local` down from the top margin) of page `k`'s text area: the
    /// column under it, or the nearest.
    pub(super) fn doc_at_page(&self, k: usize, x: f32, local: f32) -> (f32, f32) {
        let on: Vec<&Band> = self
            .pagination
            .bands
            .iter()
            .filter(|b| b.page == k)
            .collect();
        let Some(&first) = on.first() else {
            // A blank page: the start of the next one.
            let y = self
                .pagination
                .bands
                .iter()
                .find(|b| b.page > k)
                .map_or(0.0, |b| b.y);
            return (x, y);
        };
        // The row of columns the point is in, then the column across.
        let row_top = on
            .iter()
            .map(|b| b.column_top())
            .filter(|&t| t <= local)
            .fold(first.column_top(), f32::max);
        let row: Vec<&Band> = on
            .into_iter()
            .filter(|b| b.column_top() == row_top)
            .collect();
        let b = row
            .iter()
            .rev()
            .find(|b| x >= b.x - 6.0)
            .copied()
            .unwrap_or(row[0]);
        let y = if let Some(header) = b.header.filter(|_| local < b.top) {
            (header.from + local - b.column_top()).max(header.from)
        } else {
            (b.y + local - b.top).clamp(b.y, (b.end - 0.01).max(b.y))
        };
        (x - b.x, y)
    }

    /// The bands on page `k`.
    pub(super) fn page_bands(&self, k: usize) -> impl Iterator<Item = &Band> {
        self.pagination.bands.iter().filter(move |b| b.page == k)
    }

    /// The first paragraph of the section whose break mark is at view point
    /// (`x`, `y`), in Normal view, where the marks are drawn.
    pub fn section_mark_at(&self, _x: f32, y: f32) -> Option<usize> {
        if self.page_view || self.outline || self.captions {
            return None;
        }
        let oy = self.area.y + TEXT_TOP - self.scroll_y;
        self.pagination
            .secs
            .iter()
            .skip(1)
            .map(|(first, _)| *first)
            .find(|&first| {
                let mark = oy + self.layout_cache.tops[first] - SECTION_PAD / 2.0;
                (y - mark).abs() <= SECTION_PAD / 2.0
            })
    }

    /// Normal view's section mark: a double dotted line across the window
    /// under the paragraph that ends the section.
    pub(super) fn draw_section_mark(
        &self,
        paint: &mut Painter,
        para: usize,
        x0: f32,
        x1: f32,
        y: f32,
    ) {
        if self.doc.main.paras[para].mark != Mark::SectionBreak
            || para + 1 >= self.layout_cache.layouts.len()
        {
            return;
        }
        let label = section_break_label(self.doc.section_props_at(para + 1).start);
        super::drawing::draw_break_rule(paint, x0, x1, y, label, true);
    }
}

fn section_break_label(start: quill_core::SectionStart) -> &'static str {
    use quill_core::SectionStart::*;
    match start {
        NoBreak => Cmd::SectionBreakContinuous.title(),
        NewColumn => "Section Break (New Column)",
        NewPage => Cmd::SectionBreakNextPage.title(),
        EvenPage => Cmd::SectionBreakEvenPage.title(),
        OddPage => Cmd::SectionBreakOddPage.title(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::Cmd;
    use crate::docview::Clipboard;
    use quill_core::{Document, Position, Selection};

    #[test]
    fn section_break_deletes_in_both_directions_and_undo_restores_settings() {
        for backspace in [true, false] {
            let mut v = DocView::new(Document::new(), "T".into());
            let clip = &mut Clipboard::new();
            v.type_text("Head");
            v.exec(Cmd::SectionBreak, false, clip);
            v.type_text("Body");
            v.sel = Selection::caret(Position::new(0, 0));
            v.format_sections(|s| s.columns = 2);
            let before = v.doc.main.paras.clone();
            v.sel = Selection::caret(if backspace {
                Position::new(1, 0)
            } else {
                Position::new(0, 4)
            });
            v.exec(
                if backspace {
                    Cmd::Backspace
                } else {
                    Cmd::DeleteForward
                },
                false,
                clip,
            );
            assert_eq!(v.doc.main.paras.len(), 1);
            assert_eq!(v.doc.main.paras[0].text, "HeadBody");
            assert_eq!(
                v.current_section().columns,
                1,
                "the following section's settings survive"
            );
            v.exec(Cmd::Undo, false, clip);
            assert_eq!(v.doc.main.paras, before);
        }
    }

    #[test]
    fn each_kind_of_section_break_starts_the_new_section_that_way() {
        use quill_core::SectionStart::*;
        for (cmd, start, label) in [
            (
                Cmd::SectionBreakNextPage,
                NewPage,
                "Section Break (Next Page)",
            ),
            (
                Cmd::SectionBreakContinuous,
                NoBreak,
                "Section Break (Continuous)",
            ),
            (
                Cmd::SectionBreakOddPage,
                OddPage,
                "Section Break (Odd Page)",
            ),
            (
                Cmd::SectionBreakEvenPage,
                EvenPage,
                "Section Break (Even Page)",
            ),
        ] {
            let mut v = DocView::new(Document::new(), "T".into());
            let clip = &mut Clipboard::new();
            v.type_text("Head");
            v.exec(cmd, false, clip);
            v.type_text("Body");
            assert_eq!(v.doc.section_props_at(1).start, start, "{cmd:?}");
            assert_eq!(section_break_label(start), label);
            // The text before the break keeps its own start.
            assert_eq!(v.doc.section_props_at(0).start, NoBreak);
            // One undo takes the whole break away.
            v.exec(Cmd::Undo, false, clip);
            v.exec(Cmd::Undo, false, clip);
            assert!(
                v.doc
                    .main
                    .paras
                    .iter()
                    .all(|p| p.mark != Mark::SectionBreak)
            );
        }
    }

    #[test]
    fn right_clicking_a_break_mark_changes_the_kind_it_makes() {
        use quill_core::SectionStart::*;
        let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
            return;
        };
        let mut v = DocView::new(Document::new(), "T".into());
        let clip = &mut Clipboard::new();
        v.area = crate::canvas::Rect::new(0.0, 0.0, 600.0, 400.0);
        v.type_text("Head");
        v.exec(Cmd::SectionBreakNextPage, false, clip);
        v.type_text("Body");
        v.update_layout(&mut fonts);
        // The mark sits in the room under the paragraph that ends the section.
        let mark = v.area.y + TEXT_TOP - v.scroll_y + v.layout_cache.tops[1] - SECTION_PAD / 2.0;
        assert_eq!(v.section_mark_at(10.0, mark), Some(1));
        assert_eq!(v.section_mark_at(10.0, mark + 40.0), None);
        // The menu puts the caret in the section it starts and checks its kind.
        v.sel = quill_core::Selection::caret(quill_core::Position::new(1, 0));
        v.break_menu = true;
        let (menu, _) = crate::app_menus::context_menu(&v, false, false);
        let checked: Vec<_> = menu
            .items
            .iter()
            .filter(|i| i.checked)
            .map(|i| i.label.clone())
            .collect();
        assert_eq!(checked, ["Next Page"]);
        v.exec(Cmd::ChangeBreakOddPage, false, clip);
        assert_eq!(v.doc.section_props_at(1).start, OddPage);
        assert_eq!(v.doc.section_props_at(0).start, NoBreak);
        v.exec(Cmd::Undo, false, clip);
        assert_eq!(v.doc.section_props_at(1).start, NewPage);
        // No marks are drawn in Page Layout view, so none can be hit.
        v.page_view = true;
        assert_eq!(v.section_mark_at(10.0, mark), None);
    }

    #[test]
    fn section_break_after_an_empty_paragraph() {
        let mut v = DocView::new(quill_core::Document::new(), "T".into());
        let clip = &mut Clipboard::new();
        v.type_text("Head");
        v.exec(Cmd::NewParagraph, false, clip);
        v.exec(Cmd::SectionBreak, false, clip);
        v.type_text("Body");
        let p: Vec<_> = v
            .doc
            .main
            .paras
            .iter()
            .map(|p| (p.text.clone(), p.mark))
            .collect();
        assert_eq!(
            p,
            [
                ("Head".to_string(), Mark::Paragraph),
                (String::new(), Mark::SectionBreak),
                ("Body".to_string(), Mark::Paragraph)
            ]
        );
    }
}
