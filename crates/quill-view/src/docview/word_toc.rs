//! Update Table of Contents on one made in Word, or on a list of captions:
//! its lines are made again inside Word's own field, only when asked, as
//! Word does. Page numbers come from Quill's own pages.

use super::DocView;
use crate::questions;
use quill_base::commands::Cmd;
use quill_core::APP_NAME;
use quill_core::contents::FieldPair;
use quill_core::word_toc::WordToc;
use quill_core::{Position, Selection, app_text};

/// Passes over the page numbers at most: the contents' own length can move
/// the pages it lists.
const ROUNDS: u8 = 3;

/// An update waiting for the layout, to number its lines again.
#[derive(Clone, Copy)]
pub(super) struct WordTocRefresh {
    /// The paragraph the field starts in.
    para: usize,
    rounds: u8,
}

impl DocView {
    /// The Word contents that Update acts on: the one at the insertion
    /// point, or the first when Quill has made none of its own.
    pub(super) fn word_toc_to_update(&self) -> Option<FieldPair> {
        let here = self.sel.start().para;
        let mut all = self.doc.word_tocs();
        if let Some(i) = all.iter().position(|t| (t.first..=t.last).contains(&here)) {
            return Some(all.swap_remove(i));
        }
        let own = self
            .doc
            .existing_toc()
            .is_some_and(|r| !all.iter().any(|t| r.contains(&t.first)));
        (!own && !all.is_empty()).then(|| all.swap_remove(0))
    }

    /// Whether the insertion point is in contents made in Word.
    pub fn in_word_toc(&self) -> bool {
        let here = self.sel.start().para;
        let all = self.doc.word_tocs();
        all.iter().any(|t| (t.first..=t.last).contains(&here))
    }

    /// Make the lines of `pair` again, or say why that cannot be done.
    pub(super) fn update_word_toc(&mut self, pair: &FieldPair) {
        if pair.start.flags == "locked" {
            self.status = Some("This table of contents is locked. Unlock it in Word.".into());
            return;
        }
        let Some(toc) = WordToc::parse(&pair.start.text) else {
            self.status = Some(
                app_text!(
                    "This table of contents uses Word settings ",
                    " does not have. Update it in Word."
                )
                .into(),
            );
            return;
        };
        if !self.doc.can_replace_word_toc(pair) {
            self.status = Some(
                "A table of contents in a table, or with a section break in it, can only be updated in Word."
                    .into(),
            );
            return;
        }
        if self.doc.word_toc_lines(&toc).is_empty() {
            self.status = Some(
                "Nothing was found to list, so the table of contents was left as it is.".into(),
            );
            return;
        }
        let lost = self.doc.word_toc_lost_lines(pair, &toc);
        if lost > 0 && !confirm_lost_lines(lost) {
            return;
        }
        self.doc.begin(Cmd::UpdateToc.title(), self.sel);
        self.make_word_toc(pair, &toc);
        self.word_toc_refresh = Some(WordTocRefresh {
            para: pair.first,
            rounds: ROUNDS,
        });
        self.status = Some("Table of contents updated.".into());
    }

    /// Replace the lines of `pair` if they differ. Returns whether they did.
    fn make_word_toc(&mut self, pair: &FieldPair, toc: &WordToc) -> bool {
        let lines: Vec<_> = self
            .doc
            .word_toc_lines(toc)
            .into_iter()
            .map(|line| {
                let page = self.page_label(line.at).1;
                (line, page)
            })
            .collect();
        if lines.is_empty() {
            return false;
        }
        let new = self.doc.word_toc_paragraphs(pair, toc, &lines);
        if new[..] == self.doc.main.paras[pair.first..=pair.last] {
            return false;
        }
        let grown = self.doc.place_word_toc(pair, new);
        // Keep the selection on the same text after the contents.
        let moved = |p: Position| {
            if p.para > pair.last {
                Position::new(p.para.saturating_add_signed(grown), p.offset)
            } else if p.para >= pair.first {
                Position::new(pair.first, pair.start.end)
            } else {
                p
            }
        };
        self.sel = Selection::new(moved(self.sel.anchor), moved(self.sel.focus));
        true
    }

    /// The passes after `update_word_toc`, from `update_layout`, once the
    /// new lines have pages. Returns true if the contents changed.
    pub(super) fn refresh_word_toc(&mut self) -> bool {
        let Some(refresh) = self.word_toc_refresh.take() else {
            return false;
        };
        let pair = self
            .doc
            .word_tocs()
            .into_iter()
            .find(|t| t.first == refresh.para);
        if refresh.rounds > 0
            && let Some(pair) = pair
            && let Some(toc) = WordToc::parse(&pair.start.text)
            && self.make_word_toc(&pair, &toc)
        {
            self.word_toc_refresh = Some(WordTocRefresh {
                rounds: refresh.rounds - 1,
                ..refresh
            });
            return true;
        }
        let sel = self.sel;
        if self.commit_edit(sel) {
            self.set_selection(sel);
        }
        false
    }
}

/// Ask before an update drops lines Word lists for an outline level set on
/// the paragraph itself, which Quill does not read. True to go ahead.
fn confirm_lost_lines(lines: usize) -> bool {
    questions::ask(
        "Some lines will be left out of the table of contents.",
        &format!(
            "{} not in a heading style. Word lists such paragraphs by their outline level, \
             which {APP_NAME} does not keep. To keep every line, update the table of contents \
             in Word.",
            match lines {
                1 => "1 line is for a paragraph".to_string(),
                n => format!("{n} lines are for paragraphs"),
            }
        ),
        "Update",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::docview::Clipboard;
    use quill_core::contents::visible_text;

    /// A document as Word saves it: contents out of date, then headings.
    fn from_word(instruction: &str, body: &str) -> DocView {
        let run = |inner: &str| format!("<w:r>{inner}</w:r>");
        let xml = format!(
            r#"<w:p><w:r><w:t>Before</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="TOC1"/></w:pPr>{}{}{}<w:r><w:t>Old name</w:t><w:tab/><w:t>9</w:t></w:r></w:p><w:p>{}</w:p>{body}"#,
            run(r#"<w:fldChar w:fldCharType="begin"/>"#),
            run(&format!(
                "<w:instrText xml:space=\"preserve\"> {instruction} </w:instrText>"
            )),
            run(r#"<w:fldChar w:fldCharType="separate"/>"#),
            run(r#"<w:fldChar w:fldCharType="end"/>"#),
        );
        let mut zip = quill_formats::zip::Writer::new(0);
        zip.add(
            "word/document.xml",
            format!(r#"<w:document xmlns:w="w"><w:body>{xml}</w:body></w:document>"#).as_bytes(),
        );
        zip.add("word/styles.xml", br#"<w:styles xmlns:w="w"><w:style w:type="paragraph" w:styleId="TOC1"><w:name w:val="toc 1"/></w:style><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/></w:style></w:styles>"#);
        let doc = quill_formats::docx::read(&zip.finish()).unwrap();
        DocView::new(doc, "From Word".into())
    }

    fn heading(text: &str) -> String {
        format!(
            r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/><w:pageBreakBefore/></w:pPr><w:r><w:t>{text}</w:t></w:r></w:p>"#
        )
    }

    fn lines(v: &DocView) -> Vec<String> {
        v.doc.main.paras.iter().map(visible_text).collect()
    }

    #[test]
    fn update_numbers_word_contents_by_quills_pages_as_one_undo_step() {
        let Some(mut fonts) = crate::test_support::test_fonts() else {
            return;
        };
        // So many headings that the contents themselves need more pages,
        // which moves every heading they list.
        let count = 90;
        let body: String = (1..=count).map(|n| heading(&format!("Part {n}"))).collect();
        let mut v = from_word(r#"TOC \o "1-3" \h \z"#, &body);
        v.update_layout(&mut fonts);
        assert!(v.can(Cmd::UpdateToc));
        let old = lines(&v);
        // Opening it and laying it out changes nothing.
        assert_eq!(old[1], "Old name 9");
        assert!(!v.doc.is_modified());
        // The insertion point stays with its text.
        let last = v.doc.main.paras.len() - 1;
        v.set_selection(Selection::caret(Position::new(last, 2)));
        v.exec(Cmd::UpdateToc, false, &mut Clipboard::without_system());
        v.update_layout(&mut fonts);
        let last = v.doc.main.paras.len() - 1;
        assert_eq!(v.sel.focus, Position::new(last, 2));
        let first_page = v.page_label(Position::new(last + 1 - count, 0)).1;
        assert!(first_page.parse::<usize>().unwrap() > 2, "{first_page}");
        for n in 0..count {
            let page = v.page_label(Position::new(last + 1 - count + n, 0)).1;
            assert_eq!(lines(&v)[1 + n], format!("Part {} {page}", n + 1));
        }
        // Word still finds its own field.
        let again = quill_formats::docx::read(&quill_formats::docx::write(&v.doc, 0)).unwrap();
        let tocs = again.word_tocs();
        assert_eq!(tocs.len(), 1);
        assert_eq!(tocs[0].start.text, r#"TOC \o "1-3" \h \z"#);
        assert_eq!(tocs[0].last - tocs[0].first, count);
        v.exec(Cmd::Undo, false, &mut Clipboard::without_system());
        assert_eq!(lines(&v), old);
    }

    #[test]
    fn update_numbers_a_heading_after_a_page_break_by_its_own_page() {
        let Some(mut fonts) = crate::test_support::test_fonts() else {
            return;
        };
        let body: String = ["One", "Two"]
            .map(|name| {
                format!(
                    r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:br w:type="page"/><w:t>{name}</w:t></w:r></w:p>"#
                )
            })
            .concat();
        let mut v = from_word(r#"TOC \o "1-3" \h \z"#, &body);
        v.update_layout(&mut fonts);
        v.exec(Cmd::UpdateToc, false, &mut Clipboard::without_system());
        v.update_layout(&mut fonts);
        assert_eq!(lines(&v)[1..3], ["One 2", "Two 3"]);
    }

    #[test]
    fn update_leaves_contents_only_word_can_make_and_says_so() {
        let Some(mut fonts) = crate::test_support::test_fonts() else {
            return;
        };
        let mut v = from_word(r#"TOC \b Chapter \o "1-3""#, &heading("New name"));
        v.update_layout(&mut fonts);
        let old = v.doc.main.clone();
        v.exec(Cmd::UpdateToc, false, &mut Clipboard::without_system());
        v.update_layout(&mut fonts);
        assert_eq!(v.doc.main, old);
        assert!(!v.doc.is_modified());
        assert!(v.status.as_deref().is_some_and(|s| s.contains("in Word")));
    }

    #[test]
    fn with_no_headings_the_old_lines_stay() {
        let Some(mut fonts) = crate::test_support::test_fonts() else {
            return;
        };
        let mut v = from_word(r#"TOC \o "1-3""#, "<w:p><w:r><w:t>Text</w:t></w:r></w:p>");
        v.update_layout(&mut fonts);
        v.exec(Cmd::UpdateToc, false, &mut Clipboard::without_system());
        v.update_layout(&mut fonts);
        assert_eq!(lines(&v)[1], "Old name 9");
        assert!(!v.doc.is_modified());
    }

    #[test]
    fn declining_to_lose_lines_changes_nothing() {
        let Some(mut fonts) = crate::test_support::test_fonts() else {
            return;
        };
        let by_level = "<w:p><w:r><w:t>Old name</w:t></w:r></w:p>";
        let mut v = from_word(r#"TOC \o "1-3" \u"#, &(heading("New name") + by_level));
        v.update_layout(&mut fonts);
        let old = v.doc.main.clone();
        for answer in [false, true] {
            questions::set_test_answer(answer);
            v.exec(Cmd::UpdateToc, false, &mut Clipboard::without_system());
            v.update_layout(&mut fonts);
            assert_eq!(v.doc.main != old, answer);
        }
        assert_eq!(lines(&v)[1], "New name 2");
    }
}
