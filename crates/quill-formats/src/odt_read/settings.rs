//! Document settings, metadata and page layout.

use super::{Reader, length};
use crate::xml::Element;
use quill_core::document::FootnotePosition;
use quill_core::{Story, StoryId};

impl<'a> Reader<'a> {
    pub(super) fn read_settings(&mut self, root: &Element) {
        fn find<'e>(e: &'e Element, name: &str) -> Option<&'e Element> {
            for c in e.elements() {
                if c.name == "config-item" && c.attr("name") == Some(name) {
                    return Some(c);
                }
                if let Some(d) = find(c, name) {
                    return Some(d);
                }
            }
            None
        }
        if let Some(settings) = root.child("settings")
            && let Some(item) = find(settings, "TabsRelativeToIndent")
        {
            self.tabs_relative = item.text().trim() != "false";
        }
    }

    pub(super) fn read_meta(&mut self, m: &Element) {
        let get = |name: &str| m.child(name).map(|x| x.text()).unwrap_or_default();
        let s = &mut self.doc.summary;
        s.title = get("title");
        s.subject = get("subject");
        s.author = Some(get("initial-creator"))
            .filter(|a| !a.is_empty())
            .unwrap_or_else(|| get("creator"));
        s.keywords = m
            .children_named("keyword")
            .map(|k| k.text())
            .collect::<Vec<_>>()
            .join(", ");
    }

    /// Apply a master page's layout properties: mirror margins, page size,
    /// margins and columns. Returns the room from the header and footer
    /// styles: their height plus the gap from the text.
    fn read_page_layout(
        &mut self,
        layout: &Element,
    ) -> (Option<quill_core::Twips>, Option<quill_core::Twips>) {
        self.doc.props.mirror_margins = layout.attr("page-usage") == Some("mirrored");
        if let Some(pp) = layout.child("page-layout-properties") {
            let p = &mut self.doc.props;
            let len = |n: &str| pp.attr(n).and_then(length);
            if let Some(w) = len("page-width").filter(|w| *w > 0) {
                p.page_width = w;
            }
            if let Some(h) = len("page-height").filter(|h| *h > 0) {
                p.page_height = h;
            }
            p.margin_top = len("margin-top").unwrap_or(p.margin_top).max(0);
            p.margin_bottom = len("margin-bottom").unwrap_or(p.margin_bottom).max(0);
            p.margin_left = len("margin-left").unwrap_or(p.margin_left).max(0);
            p.margin_right = len("margin-right").unwrap_or(p.margin_right).max(0);
            if let Some(c) = pp.child("columns")
                && let Some(n) = c.int("column-count").filter(|n| *n > 1)
            {
                self.doc.section.columns = n.clamp(1, 12) as u16;
                if let Some(g) = c.attr("column-gap").and_then(length) {
                    self.doc.section.column_spacing = g;
                }
            }
        }
        let space = |name: &str, gap: &str| {
            layout
                .child(name)
                .and_then(|h| h.child("header-footer-properties"))
                .map(|p| {
                    let h = p
                        .attr("min-height")
                        .or(p.attr("height"))
                        .and_then(length)
                        .unwrap_or(0);
                    h + p.attr(gap).and_then(length).unwrap_or(0)
                })
        };
        (
            space("header-style", "margin-bottom"),
            space("footer-style", "margin-top"),
        )
    }

    /// The page size, margins, columns, headers and footers, from the
    /// master page the text starts on.
    pub(super) fn read_page(&mut self) {
        let masters = self.st.master_pages.clone();
        let find = |name: &str| {
            masters
                .iter()
                .find(|m| m.attr("name") == Some(name))
                .copied()
        };
        let first = self
            .first_master
            .as_deref()
            .and_then(find)
            .or_else(|| find("Standard"))
            .or_else(|| masters.first().copied());
        let Some(first) = first else {
            return;
        };
        // LibreOffice's First Page style leads on to another for the rest.
        let next = first
            .attr("next-style-name")
            .filter(|n| Some(*n) != first.attr("name"))
            .and_then(find);
        let (title, main) = match next {
            Some(n) => (Some(first), n),
            None => (None, first),
        };
        let layout = main
            .attr("page-layout-name")
            .and_then(|n| self.st.page_layouts.get(n).copied());
        let (header_space, footer_space) = match layout {
            Some(layout) => self.read_page_layout(layout),
            None => (None, None),
        };
        let shown = |e: Option<&'a Element>| e.filter(|e| e.attr("display") != Some("false"));
        self.in_master = true;
        self.resolved.clear();
        let mut any_header = false;
        let mut any_footer = false;
        let mut stories = vec![
            (StoryId::Header, shown(main.child("header"))),
            (StoryId::Footer, shown(main.child("footer"))),
            (StoryId::EvenHeader, shown(main.child("header-left"))),
            (StoryId::EvenFooter, shown(main.child("footer-left"))),
            (StoryId::FirstHeader, shown(main.child("header-first"))),
            (StoryId::FirstFooter, shown(main.child("footer-first"))),
        ];
        if let Some(t) = title {
            stories.push((StoryId::FirstHeader, shown(t.child("header"))));
            stories.push((StoryId::FirstFooter, shown(t.child("footer"))));
            self.doc.section.different_first_page = true;
        }
        for (story, e) in stories {
            let Some(e) = e else {
                continue;
            };
            match story {
                StoryId::EvenHeader | StoryId::EvenFooter => self.doc.props.even_odd_headers = true,
                StoryId::FirstHeader | StoryId::FirstFooter => {
                    self.doc.section.different_first_page = true
                }
                _ => {}
            }
            if story.is_footer() {
                any_footer = true;
            } else {
                any_header = true;
            }
            let paras = self.read_aside(Some(e));
            if !paras.is_empty() {
                self.doc.set_story(story, Story { paras });
            }
        }
        self.in_master = false;
        self.resolved.clear();
        // ODF measures the margin to the header; Word measures it to the
        // text and puts the header inside it.
        let p = &mut self.doc.props;
        if any_header && let Some(space) = header_space {
            self.doc.section.header_from_top = p.margin_top;
            p.margin_top += space;
        }
        if any_footer && let Some(space) = footer_space {
            self.doc.section.footer_from_bottom = p.margin_bottom;
            p.margin_bottom += space;
        }
        for c in &self.st.notes_config {
            if c.attr("note-class") == Some("endnote") {
                continue;
            }
            if let Some(n) = c.int("start-value") {
                p.footnote_start = (n + 1).clamp(1, 32767) as u16;
            }
            if c.attr("footnotes-position") == Some("document") {
                p.footnote_position = FootnotePosition::EndOfDocument;
            }
            p.footnote_restart_each_page = c.attr("start-numbering-at") == Some("page");
        }
    }
}
