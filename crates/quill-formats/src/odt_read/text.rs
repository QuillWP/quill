//! Paragraphs, headings, sections and the text, fields and marks in
//! them.

use super::lists::ListLabel;
use super::{FIELDS, Reader, length};
use crate::report as notes;
use crate::xml::{Element, Node};
use quill_core::para::{Mark, Paragraph, chars};
use quill_core::props::CharProps;
use quill_core::sources::BibliographyOptions;
use quill_core::{Object, SectionStart, limits};

/// Whether collapsible white space was the last thing written, so more of
/// it collapses into it (ODF keeps one space for each run of them, and
/// none at the start of a paragraph).
pub(super) struct Space(pub(super) bool);

pub(super) fn append(p: &mut Paragraph, text: &str, chp: CharProps) {
    if !text.is_empty() {
        let at = p.len();
        p.insert(at, text, chp);
    }
}

impl<'a> Reader<'a> {
    /// Read block content (paragraphs, lists, tables, sections) into `out`.
    pub(super) fn read_block(&mut self, e: &'a Element, out: &mut Vec<Paragraph>, in_table: bool) {
        for child in e.elements() {
            // Past the limits the file is refused when reading ends, so
            // nothing more is built from it.
            if self.budget.full() {
                return;
            }
            self.read_block_child(child, out, in_table);
        }
    }

    pub(super) fn read_block_child(
        &mut self,
        child: &'a Element,
        out: &mut Vec<Paragraph>,
        in_table: bool,
    ) {
        match child.name.as_str() {
            "p" => {
                let p = self.read_paragraph(child, in_table, None);
                out.append(&mut self.floating);
                self.budget.add_paragraph(&p);
                out.push(p);
                out.append(&mut self.pending);
            }
            "h" => {
                let label = child
                    .int("outline-level")
                    .and_then(|level| self.outline_label(level));
                let p = self.read_paragraph(child, in_table, label);
                out.append(&mut self.floating);
                self.budget.add_paragraph(&p);
                out.push(p);
                out.append(&mut self.pending);
            }
            "list" => self.read_list(child, out, in_table, 0, None),
            "numbered-paragraph" => {
                let depth = child.int("level").unwrap_or(1).clamp(1, 10) as usize - 1;
                let style = child.attr("style-name");
                for p in child.elements().filter(|p| p.name == "p" || p.name == "h") {
                    let label = style.and_then(|s| self.list_label(s, depth, None));
                    let para = self.read_paragraph(p, in_table, label);
                    out.append(&mut self.floating);
                    self.budget.add_paragraph(&para);
                    out.push(para);
                    out.append(&mut self.pending);
                }
            }
            "table" => self.read_table(child, out),
            "section" => self.read_section(child, out, in_table),
            "frame" if self.frame_math(child).is_some() => {
                self.report.note(notes::EQUATIONS);
                let n = self.doc.styles.get(0);
                let mut p = Paragraph::new(n.pap.clone(), n.chp);
                p.pap.in_table = in_table;
                if let Some(m) = self.frame_math(child) {
                    crate::math::mathml(&m, &mut p, n.chp);
                }
                self.budget.add_paragraph(&p);
                out.push(p);
            }
            "frame"
                if self.can_float(child) && self.float_frame(child, self.doc.styles.get(0).chp) =>
            {
                out.append(&mut self.floating);
            }
            "frame" => {
                let picture = self.frame_picture(child);
                self.frame_notes(child, picture.is_some());
                if let Some(pic) = picture {
                    let n = self.doc.styles.get(0);
                    let (pap, chp) = (n.pap.clone(), n.chp);
                    let mut p = Paragraph::new(pap, chp);
                    p.pap.in_table = in_table;
                    let id = self.doc.add_object(Object::Picture(pic));
                    append(
                        &mut p,
                        &chars::OBJECT.to_string(),
                        CharProps { object: id, ..chp },
                    );
                    self.budget.add_paragraph(&p);
                    out.push(p);
                }
                self.read_block(child, out, in_table);
            }
            "tracked-changes" => {
                if child.elements().next().is_some() {
                    self.report.note(notes::TRACKED_CHANGES);
                }
            }
            "bibliography" if self.main && !self.in_table && !in_table => {
                self.read_bibliography(child, out);
            }
            "table-of-content" | "alphabetical-index" | "illustration-index" | "table-index"
            | "object-index" | "user-index" | "bibliography" => {
                self.report.note(notes::GENERATED_INDEXES);
                self.read_block(child, out, in_table);
            }
            // Index templates and declarations: nothing the reader sees
            // on the page.
            "table-of-content-source"
            | "alphabetical-index-source"
            | "illustration-index-source"
            | "table-index-source"
            | "object-index-source"
            | "user-index-source"
            | "bibliography-source"
            | "sequence-decls"
            | "variable-decls"
            | "user-field-decls"
            | "dde-connection-decls"
            | "forms"
            | "soft-page-break"
            | "title"
            | "desc"
            | "image-map"
            | "event-listeners" => {}
            _ => self.read_block(child, out, in_table),
        }
    }

    /// A bibliography mark: a citation, and the source it names if the
    /// document has not met that one. One whose source it has no name for
    /// stays the text it shows.
    fn read_mark(&mut self, x: &'a Element, p: &mut Paragraph, chp: CharProps) {
        let Some(source) = crate::odt_sources::source_from_mark(x).filter(|_| self.main) else {
            append(p, &x.text(), chp);
            return;
        };
        let tag = source.tag.clone();
        if self.doc.source(&tag).is_none() && self.doc.sources.len() < limits::MAX_SOURCES {
            self.doc.sources.push(source);
        }
        if self.doc.source(&tag).is_none() {
            append(p, &x.text(), chp);
            return;
        }
        let entry = crate::odt_sources::entry_from_mark(x);
        if let Some(style) = crate::odt_sources::style_from_mark(x)
            && self.doc.citations.is_empty()
        {
            self.doc.props.citation_style = style;
        }
        // Another source of the citation before it.
        if x.attr("cite-part").is_some()
            && let Some(id) = self.last_citation
            && let Some(c) = self.doc.citations.get_mut(&id)
        {
            if c.entries.len() < limits::MAX_CITATION_ENTRIES {
                c.entries.push(entry);
            }
            return;
        }
        if self.doc.citations.len() >= limits::MAX_CITATIONS {
            append(p, &x.text(), chp);
            return;
        }
        let id = self.doc.citations.keys().max().map_or(1, |m| m + 1);
        self.doc
            .citations
            .insert(id, crate::odt_sources::citation_of(entry));
        self.last_citation = Some(id);
        append(
            p,
            &chars::CITATION.to_string(),
            CharProps { object: id, ..chp },
        );
    }

    /// A bibliography index: its title and entries are paragraphs in the
    /// bibliography styles, so Update Bibliography can make them again.
    fn read_bibliography(&mut self, e: &'a Element, out: &mut Vec<Paragraph>) {
        self.doc.ensure_bibliography_styles();
        let entry = self.doc.styles.find("bibliography").unwrap_or(0);
        let heading = self.doc.styles.find("bibliography heading").unwrap_or(0);
        let mut title = String::new();
        for body in e.children_named("index-body") {
            for child in body.elements() {
                let start = out.len();
                self.read_block_child(child, out, false);
                let is_title = child.name == "index-title";
                for p in &mut out[start..] {
                    p.pap.style = if is_title { heading } else { entry };
                    p.bibliography_entry = !is_title;
                    if is_title && title.is_empty() {
                        title = quill_core::contents::visible_text(p);
                    }
                }
            }
        }
        self.bibliography = Some(BibliographyOptions {
            title,
            cited_only: e.attr("cited-only") != Some("false"),
        });
    }

    pub(super) fn read_paragraph(
        &mut self,
        e: &'a Element,
        in_table: bool,
        label: Option<ListLabel>,
    ) -> Paragraph {
        let ps = self.resolve(e.attr("style-name"));
        let mut pap = ps.pap;
        pap.style = ps.id;
        pap.in_table = in_table;
        if self.main && !in_table {
            if !self.seen_paragraph {
                self.first_master = ps.master.clone();
                pap.page_break_before = false;
            } else if ps.master.is_some() || self.break_next {
                pap.page_break_before = true;
                if ps.master.is_some() && ps.master != self.first_master {
                    self.report.note(notes::PAGE_STYLES);
                }
            }
            self.seen_paragraph = true;
            self.break_next = ps.break_after;
        }
        if let Some(l) = &label {
            if let Some(left) = l.left.filter(|_| !ps.own_indent.0) {
                pap.left = left;
            }
            if let Some(first) = l.first.filter(|_| !ps.own_indent.1) {
                pap.first = first;
            }
            pap.list = l.list;
        }
        let pap = self.finish_tabs(pap);
        let mut p = Paragraph::new(pap, ps.chp);
        if ps.break_column {
            append(&mut p, &chars::COLUMN_BREAK.to_string(), ps.chp);
        }
        if let Some(text) = label.and_then(|l| l.text) {
            self.report.note(notes::NUMBERING);
            append(&mut p, &text, ps.chp);
        }
        let was = self.in_table;
        self.in_table = in_table;
        self.read_inline(e, &mut p, ps.chp, &mut Space(true));
        self.in_table = was;
        p
    }

    pub(super) fn read_inline(
        &mut self,
        e: &'a Element,
        p: &mut Paragraph,
        chp: CharProps,
        ws: &mut Space,
    ) {
        for n in &e.children {
            // Text between an annotation and its end is what it is about.
            let chp = if self.main {
                CharProps {
                    comment: self.open_comments.last().copied().unwrap_or(0),
                    ..chp
                }
            } else {
                chp
            };
            let x = match n {
                Node::Text(t) => {
                    let mut text = String::with_capacity(t.len());
                    for c in t.chars() {
                        if matches!(c, ' ' | '\t' | '\n' | '\r') {
                            if !ws.0 {
                                text.push(' ');
                                ws.0 = true;
                            }
                        } else {
                            text.push(c);
                            ws.0 = false;
                        }
                    }
                    append(p, &text, chp);
                    continue;
                }
                Node::Element(x) => x,
            };
            let formula = (x.name == "frame").then(|| self.frame_math(x)).flatten();
            match x.name.as_str() {
                "frame" if formula.is_some() => {
                    self.report.note(notes::EQUATIONS);
                    if let Some(m) = &formula {
                        crate::math::mathml(m, p, chp);
                    }
                }
                "s" => {
                    let n = x.int("c").unwrap_or(1).clamp(1, 1000) as usize;
                    // A few bytes in the file make a thousand spaces, so
                    // stop adding them once they alone are past the limit.
                    // The file is refused when its paragraphs are counted.
                    if self.repeated_spaces <= quill_core::limits::MAX_CHARACTERS {
                        self.repeated_spaces += n;
                        append(p, &" ".repeat(n), chp);
                    }
                    ws.0 = false;
                }
                "tab" => {
                    append(p, &chars::TAB.to_string(), chp);
                    ws.0 = false;
                }
                "line-break" => {
                    append(p, &chars::LINE_BREAK.to_string(), chp);
                    ws.0 = false;
                }
                "span" | "a" => {
                    let mut c = chp;
                    match x.attr("href").filter(|_| x.name == "a") {
                        // A link to a place in this document, which Quill
                        // has no bookmarks for.
                        Some(href) if href.starts_with('#') => self.report.note(notes::HYPERLINKS),
                        Some(href) => {
                            c.link = quill_core::link::intern(quill_core::Link {
                                new_window: x.attr("target-frame-name") == Some("_blank"),
                                ..quill_core::Link::new(href)
                            });
                        }
                        None => {}
                    }
                    self.apply_text_style(x.attr("style-name"), &mut c);
                    self.read_inline(x, p, c, ws);
                }
                "hidden-text" => {
                    let c = CharProps {
                        hidden: x.attr("is-hidden") != Some("false"),
                        ..chp
                    };
                    self.read_inline(x, p, c, ws);
                }
                "page-number" => {
                    append(p, &chars::FIELD_PAGE.to_string(), chp);
                    ws.0 = false;
                }
                "page-count" => {
                    append(p, &chars::FIELD_PAGES.to_string(), chp);
                    ws.0 = false;
                }
                "date" | "time" if x.attr("fixed") != Some("true") => {
                    let c = if x.name == "date" {
                        chars::FIELD_DATE
                    } else {
                        chars::FIELD_TIME
                    };
                    append(p, &c.to_string(), chp);
                    ws.0 = false;
                }
                "note" => {
                    self.read_note(x, p, chp);
                    ws.0 = false;
                }
                "annotation" => {
                    self.read_annotation(x, p, chp);
                }
                "frame" if self.can_float(x) && self.float_frame(x, chp) => {}
                "frame" | "g" | "custom-shape" | "rect" | "ellipse" | "circle" | "polygon"
                | "polyline" | "path" | "line" | "connector" | "caption" | "measure"
                | "regular-polygon" | "control" => {
                    let picture = (x.name == "frame").then(|| self.frame_picture(x)).flatten();
                    if x.name == "frame" {
                        self.frame_notes(x, picture.is_some());
                    } else if x.name == "control" {
                        self.report.note(notes::CONTROLS);
                    } else {
                        self.report.note(notes::DRAWINGS);
                    }
                    if let Some(mut pic) = picture {
                        // Its text, and a link around it, belong to the
                        // picture, so copying it keeps them.
                        pic.caption = x.child("title").map(|t| t.text()).unwrap_or_default();
                        pic.description = x.child("desc").map(|t| t.text()).unwrap_or_default();
                        pic.link = quill_core::link::url(chp.link);
                        quill_core::limits::clip_picture_text(&mut pic.description);
                        quill_core::limits::clip_picture_text(&mut pic.caption);
                        if pic.link.len() > quill_core::link::MAX_URL_BYTES {
                            pic.link.clear();
                        }
                        let id = self.doc.add_object(Object::Picture(pic));
                        append(
                            p,
                            &chars::OBJECT.to_string(),
                            CharProps {
                                object: id,
                                link: 0,
                                ..chp
                            },
                        );
                        ws.0 = false;
                    }
                    // Text in a frame or shape follows the paragraph.
                    let mut held = std::mem::take(&mut self.pending);
                    let before = held.len();
                    let in_table = self.in_table;
                    self.read_block(x, &mut held, in_table);
                    self.in_table = in_table;
                    if held[before..].iter().any(|p| !p.text.is_empty()) {
                        self.report.note(notes::TEXT_BOXES);
                    }
                    self.pending = held;
                }
                // Word marks the last edit with a hidden _GoBack bookmark;
                // only bookmarks someone made are worth a note.
                "bookmark" | "bookmark-start"
                    if !x.attr("name").unwrap_or_default().starts_with('_') =>
                {
                    self.report.note(notes::BOOKMARKS);
                }
                "toc-mark"
                | "toc-mark-start"
                | "alphabetical-index-mark"
                | "alphabetical-index-mark-start"
                | "user-index-mark"
                | "user-index-mark-start" => {
                    self.report.note(notes::INDEX_ENTRIES);
                }
                // Quill cannot set the guide above its characters, so it
                // follows them in brackets.
                "ruby-text" => {
                    self.report.note(notes::RUBY);
                    let guide = x.text();
                    let guide = guide.trim();
                    if !guide.is_empty() {
                        let (open, close) = crate::docx::read::ruby_brackets(guide);
                        append(p, &format!("{open}{guide}{close}"), chp);
                    }
                }
                "bibliography-mark" => self.read_mark(x, p, chp),
                name if FIELDS.contains(&name) => {
                    self.report.note(notes::FIELDS);
                    self.read_inline(x, p, chp, ws);
                }
                "annotation-end" => self.annotation_end(x, p, chp),
                "bookmark"
                | "bookmark-start"
                | "bookmark-end"
                | "reference-mark"
                | "reference-mark-start"
                | "reference-mark-end"
                | "toc-mark-end"
                | "alphabetical-index-mark-end"
                | "user-index-mark-end"
                | "soft-page-break"
                | "change"
                | "change-start"
                | "change-end"
                | "event-listeners" => {}
                _ => self.read_inline(x, p, chp, ws),
            }
            // As LibreOffice does, white space after any element starts a
            // new run, even after an empty one like a bookmark.
            ws.0 = false;
        }
    }

    /// A section in columns becomes a Word section of its own; any other
    /// section is just its text.
    fn read_section(&mut self, s: &'a Element, out: &mut Vec<Paragraph>, in_table: bool) {
        // A section linked to another file (as in a master document) shows
        // the copy saved here; the linked file is never opened.
        if s.child("section-source").is_some() {
            self.report.note(notes::LINKED_SECTIONS);
        }
        let columns = s
            .attr("style-name")
            .and_then(|n| self.style("section", n))
            .and_then(|st| st.child("section-properties"))
            .and_then(|p| p.child("columns"));
        let count = columns
            .and_then(|c| c.int("column-count"))
            .unwrap_or(1)
            .clamp(1, 12) as u16;
        if count <= 1 || in_table || !self.main {
            self.read_block(s, out, in_table);
            return;
        }
        let spacing = columns
            .and_then(|c| c.attr("column-gap"))
            .and_then(length)
            .unwrap_or(self.doc.section.column_spacing);
        let outer = self.doc.section.clone();
        if let Some(last) = out.last_mut()
            && last.mark == Mark::Paragraph
        {
            last.mark = Mark::SectionBreak;
            last.section = Some(Box::new(outer.clone()));
        }
        let start = out.len();
        self.read_block(s, out, in_table);
        if out.len() > start
            && let Some(last) = out.last_mut()
            && last.mark == Mark::Paragraph
        {
            last.mark = Mark::SectionBreak;
            last.section = Some(Box::new(quill_core::SectionProps {
                columns: count,
                column_spacing: spacing,
                start: SectionStart::NoBreak,
                ..outer
            }));
            self.columns_used = true;
        }
    }
}
