//! Insert > Citation, Manage Sources and Insert > Bibliography: the view's
//! side of them. Each change is one undo step, named for what it did.

use super::DocView;
use crate::build_info::app_text;
use crate::commands::Cmd;
use quill_core::bibstyle::BibStyle;
use quill_core::para::chars;
use quill_core::sources::{BibliographyOptions, Citation, ImportOutcome, Source, SourceError};
use quill_core::{Position, Selection};

impl DocView {
    /// The citation the selection is on, or beside the insertion point:
    /// its id and where its mark is.
    pub fn citation_here(&self) -> Option<(u32, Position)> {
        let (a, b) = self.sel.range();
        self.doc.citation_in(a, b)
    }

    /// Whether a double-click asked to edit a citation; asking again says no.
    pub fn take_citation_edit(&mut self) -> bool {
        std::mem::take(&mut self.citation_edit)
    }

    /// The citation under window point `(wx, wy)`, where the nearest text
    /// position is `pos`: it counts only when the point is on the citation's
    /// own text, not on the word beside it.
    pub(super) fn citation_at_point(
        &self,
        wx: f32,
        wy: f32,
        pos: Position,
    ) -> Option<(u32, Position)> {
        let width = chars::CITATION.len_utf8();
        let para = self.doc.main.paras.get(pos.para)?;
        if !para.text.contains(chars::CITATION)
            || self.layout_cache.layouts.get(pos.para)?.is_none()
        {
            return None;
        }
        let page = self.page_near(wx - self.area.x, wy - self.area.y + self.scroll_y);
        let (x, _) = self.doc_at(
            wx - self.area.x - self.text_x(page),
            wy - self.area.y + self.scroll_y,
        );
        let lx = x - self.layout_cache.xs[pos.para];
        let layout = self.layout(pos.para);
        [Some(pos.offset), pos.offset.checked_sub(width)]
            .into_iter()
            .flatten()
            .find_map(|off| {
                if !para.text.get(off..)?.starts_with(chars::CITATION) {
                    return None;
                }
                let (first, x0) = layout.caret(off, false);
                let (last, x1) = layout.caret(off + width, false);
                (first == last && lx >= x0 - 1.0 && lx <= x1 + 1.0)
                    .then(|| (para.chp_of_char(off).object, Position::new(pos.para, off)))
            })
    }

    /// Turn the citation at the insertion point into the text it shows.
    pub fn convert_citation_to_text(&mut self) {
        let Some((_, at)) = self.citation_here() else {
            return;
        };
        let sel = self.sel;
        self.doc.begin(Cmd::ConvertCitationToText.title(), sel);
        let after = self.doc.citation_to_text(at);
        self.finish_edit(Selection::caret(after.unwrap_or(at)));
    }

    /// Turn every citation into the text it shows, for a document that goes
    /// out as it is.
    pub fn convert_all_citations(&mut self) {
        if !self.doc.has_citations() {
            return;
        }
        let sel = self.sel;
        self.doc.begin(Cmd::ConvertCitationsToText.title(), sel);
        self.doc.all_citations_to_text();
        let end = self.doc.main.paras.len() - 1;
        let caret = if sel.focus.para <= end {
            sel.focus
        } else {
            Position::new(end, 0)
        };
        let caret = Position::new(
            caret.para,
            caret.offset.min(self.doc.main.paras[caret.para].len()),
        );
        self.finish_edit(Selection::caret(caret));
    }

    pub fn add_source(&mut self, source: Source) -> Result<(), SourceError> {
        self.doc.begin("Add Source", self.sel);
        let done = self.doc.add_source(source);
        self.doc.commit(self.sel);
        done
    }

    /// Replace the source tagged `old`; its citations follow a new tag.
    pub fn edit_source(&mut self, old: &str, source: Source) -> Result<(), SourceError> {
        self.doc.begin(Cmd::EditCitationSource.title(), self.sel);
        let done = self.doc.replace_source(old, source);
        self.doc.commit(self.sel);
        done
    }

    pub fn delete_source(&mut self, tag: &str) -> bool {
        self.doc.begin("Delete Source", self.sel);
        let done = self.doc.remove_source(tag);
        self.doc.commit(self.sel);
        done
    }

    /// Add the sources read from a reference file, as one step.
    pub fn import_sources(&mut self, list: Vec<Source>) -> ImportOutcome {
        self.doc.begin("Import Sources", self.sel);
        let done = self.doc.import_sources(list);
        self.doc.commit(self.sel);
        done
    }

    /// Insert > Citation: a citation of `c` at the insertion point, in the
    /// text's own format. Returns its id, or None if it was refused.
    pub fn insert_citation(&mut self, c: Citation) -> Option<u32> {
        self.doc.begin(Cmd::InsertCitation.title(), self.sel);
        let at = self.delete_selection();
        let chp = self
            .editing
            .typing_chp
            .unwrap_or_else(|| self.doc.main.paras[at.para].chp_at(at.offset));
        let id = self.doc.insert_citation(at, chp, c);
        let end = if id.is_some() {
            Position::new(at.para, at.offset + chars::CITATION.len_utf8())
        } else {
            at
        };
        self.finish_edit(Selection::caret(end));
        self.editing.typing_chp = Some(chp);
        id
    }

    /// Change citation `id` to `c`, leaving the text as it is.
    pub fn edit_citation(&mut self, id: u32, c: Citation) -> bool {
        if self.doc.citation(id) == Some(&c) {
            return true;
        }
        self.doc.begin(Cmd::InsertCitation.edit_title(), self.sel);
        let done = self.doc.set_citation(id, c);
        self.doc.commit(self.sel);
        done
    }

    /// Insert > Bibliography: make it at the end of the document, or make
    /// the one there again, in `style`.
    pub fn insert_bibliography(&mut self, o: BibliographyOptions, style: BibStyle) {
        let sel = self.sel;
        self.doc.begin(Cmd::InsertBibliography.title(), sel);
        self.doc.change_document_props(quill_core::DocumentProps {
            citation_style: style,
            ..self.doc.props.clone()
        });
        let start = self.doc.make_bibliography(o);
        self.finish_edit(Selection::caret(Position::new(start, 0)));
    }

    /// Change the citation style: every citation shows in it at once, and a
    /// bibliography is made again in it. One undo step.
    pub fn set_citation_style(&mut self, style: BibStyle) {
        if self.doc.props.citation_style == style {
            return;
        }
        let sel = self.sel;
        self.doc.begin("Citation Style", sel);
        self.doc.change_document_props(quill_core::DocumentProps {
            citation_style: style,
            ..self.doc.props.clone()
        });
        let mut after = sel;
        if let Some(start) = self.doc.update_bibliography()
            && sel.range().0.para >= start
        {
            after = Selection::caret(Position::new(start, 0));
        }
        self.finish_edit(after);
    }

    pub(crate) fn can_update_bibliography(&self) -> bool {
        self.doc.existing_bibliography().is_some()
    }

    /// Update Bibliography: make it again from the sources as they are now.
    pub fn update_bibliography(&mut self) {
        if !self.can_update_bibliography() {
            self.status = Some(if self.doc.props.bibliography.is_some() {
                app_text!("", " could not identify the bibliography entries safely.").into()
            } else {
                "This document has no bibliography.".into()
            });
            return;
        }
        let sel = self.sel;
        self.doc.begin(Cmd::InsertBibliography.title(), sel);
        let start = self.doc.update_bibliography();
        let caret = start.map_or(sel, |s| Selection::caret(Position::new(s, 0)));
        self.finish_edit(caret);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Rect;
    use quill_core::sources::{CitationEntry, Name, SourceKind};

    fn view_with_citation() -> (DocView, u32) {
        let mut doc = quill_core::text::from_plain_text("Before  after the mark");
        let mut s = Source::new("smith", SourceKind::Book);
        s.authors = vec![Name::person("Smith", "Jane")];
        s.year = "2020".into();
        doc.add_source(s).unwrap();
        let chp = doc.main.paras[0].chp_at(0);
        let id = doc
            .insert_citation(
                Position::new(0, 7),
                chp,
                Citation {
                    entries: vec![CitationEntry::new("smith")],
                },
            )
            .unwrap();
        doc.commit(Selection::default());
        let mut v = DocView::new(doc, "Test".into());
        v.area = Rect::new(0.0, 0.0, 600.0, 400.0);
        (v, id)
    }

    /// The window point at the middle of the characters `a..b` of the first
    /// paragraph's first line.
    fn point(v: &DocView, a: usize, b: usize) -> (f32, f32) {
        let l = v.layout(0);
        let (line, x0) = l.caret(a, false);
        let (_, x1) = l.caret(b, false);
        let ln = &l.lines[line];
        (
            v.area.x + v.text_x(0) + v.layout_cache.xs[0] + (x0 + x1) / 2.0,
            v.area.y - v.scroll_y + v.layout_cache.tops[0] + ln.top + ln.height / 2.0,
        )
    }

    #[test]
    fn a_double_click_on_a_citation_selects_it_and_asks_for_its_dialog() {
        let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
            return;
        };
        let (mut v, _) = view_with_citation();
        v.update_layout(&mut fonts);
        let w = chars::CITATION.len_utf8();
        let (x, y) = point(&v, 7, 7 + w);
        v.mouse_down(x, y, false, false);
        assert!(!v.take_citation_edit(), "one click only places the caret");
        v.mouse_down(x, y, false, false);
        assert!(v.take_citation_edit());
        assert_eq!(
            v.sel.range(),
            (Position::new(0, 7), Position::new(0, 7 + w))
        );
        assert!(!v.take_citation_edit(), "asked for once");
        // A double-click on the word after it is just a word.
        v.mouse_up();
        let (wx, wy) = point(&v, 7 + w + 2, 7 + w + 4);
        v.editing.last_click = None;
        v.mouse_down(wx, wy, false, false);
        v.mouse_up();
        v.mouse_down(wx, wy, false, false);
        assert!(!v.take_citation_edit());
    }

    #[test]
    fn converting_a_citation_to_text_is_one_undo_step() {
        let (mut v, id) = view_with_citation();
        v.set_selection(Selection::caret(Position::new(0, 7)));
        v.convert_citation_to_text();
        assert!(!v.doc.has_citations());
        assert_eq!(
            v.doc.main.paras[0].text,
            "Before (Smith, 2020) after the mark"
        );
        assert_eq!(
            v.sel,
            Selection::caret(Position::new(0, 7 + "(Smith, 2020)".len()))
        );
        assert_eq!(v.doc.undo_label(), Some("Convert Citation to Text"));
        v.doc.undo();
        assert!(v.doc.citation(id).is_some() && v.doc.has_citations());
        // With the caret nowhere near one, nothing happens.
        v.set_selection(Selection::caret(Position::new(0, 0)));
        let before = v.doc.undo_label();
        v.convert_citation_to_text();
        assert_eq!(v.doc.undo_label(), before);
    }

    #[test]
    fn converting_all_citations_leaves_ordinary_text() {
        let (mut v, _) = view_with_citation();
        v.set_selection(Selection::caret(Position::new(0, 0)));
        v.convert_all_citations();
        assert!(!v.doc.has_citations());
        assert!(v.doc.main.paras[0].text.contains("(Smith, 2020)"));
        assert_eq!(v.doc.undo_label(), Some("Convert Citations to Text"));
        v.doc.undo();
        assert!(v.doc.has_citations());
        // None left: nothing to do.
        v.convert_all_citations();
        v.convert_all_citations();
    }
}
