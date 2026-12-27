//! Paragraphs and the runs in them: text, breaks, notes and comment
//! marks, ruby and content controls.

use super::drawings::{vml_frame, vml_length, vml_shape, vml_style, vml_wraps};
use super::fields::{
    FieldState, button_text, field_begin, field_kind, hyperlink_field, known_field, ruby_brackets,
};
use super::sections::{header_refs, page_setup, section_settings};
use super::{Part, Reader, descendant, wrapped};
use crate::report as notes;
use crate::xml::Element;
use quill_core::para::{Mark, Paragraph, chars};
use quill_core::props::CharProps;

impl Reader<'_, '_> {
    /// Apply an rPr element on top of `c`.
    /// A comment's text starting or ending (w:commentRangeStart or End),
    /// in the main text.
    fn comment_edge(&mut self, e: &Element) {
        if self.part != Part::Main {
            return;
        }
        let key = e.attr("id").unwrap_or_default().to_string();
        let next = crate::comments::PROVISIONAL + self.range_keys.len() as u32;
        let id = *self.range_keys.entry(key).or_insert(next);
        self.open_comments.retain(|&c| c != id);
        if e.name == "commentRangeStart" {
            self.open_comments.push(id);
        }
    }

    /// Read block content (paragraphs and tables) into `out`.
    pub(super) fn read_block(&mut self, e: &Element, out: &mut Vec<Paragraph>, in_table: bool) {
        for child in e.elements() {
            if self.budget.full() {
                return;
            }
            match child.name.as_str() {
                "p" => {
                    let p = self.read_paragraph(child, in_table);
                    self.budget.add_paragraph(&p);
                    out.append(&mut self.floating);
                    out.push(p);
                    out.append(&mut self.pending);
                }
                "tbl" => self.read_table(child, out),
                "sdt" => {
                    self.note_control(child);
                    if let Some(c) = child.child("sdtContent") {
                        let start = out.len();
                        self.read_block(c, out, in_table);
                        if self.citing
                            && self.part == Part::Main
                            && !in_table
                            && child
                                .child("sdtPr")
                                .is_some_and(|pr| pr.child("bibliography").is_some())
                        {
                            let entries = &mut out[start..];
                            let end = entries
                                .iter()
                                .rposition(|p| !p.is_empty())
                                .map_or(0, |last| last + 1);
                            for p in &mut entries[..end] {
                                p.bibliography_entry = !p.pap.in_table && p.mark == Mark::Paragraph;
                            }
                        }
                    }
                }
                "customXml" | "ins" | "moveTo" => self.read_block(child, out, in_table),
                "commentRangeStart" | "commentRangeEnd" => self.comment_edge(child),
                "del" | "moveFrom" => self.report.note(notes::TRACKED_CHANGES),
                "altChunk" => self.report.note(notes::EMBEDDED_DOCUMENTS),
                _ => {}
            }
        }
    }

    fn read_paragraph(&mut self, e: &Element, in_table: bool) -> Paragraph {
        let ppr = e.child("pPr");
        if in_table && ppr.and_then(|p| p.child("cnfStyle")).is_some() {
            self.report.note(notes::TABLE_CONDITIONS);
        }
        let style_id = ppr
            .and_then(|p| p.child("pStyle"))
            .and_then(|s| s.attr("val"))
            .unwrap_or("Normal")
            .to_string();
        let style = self.styles.get(&style_id).copied().unwrap_or(0);
        let st = self.doc.styles.get(style);
        let mut pap = st.pap.clone();
        let mut base_chp = st.chp;
        if in_table && !self.cell_layers.is_empty() {
            self.table_style_under(&mut pap, &mut base_chp);
        }
        let mut mark_chp = base_chp;
        if let Some(ppr) = ppr {
            let ppr = ppr.clone();
            self.apply_ppr(&ppr, &mut pap);
            if let Some(rpr) = ppr.child("rPr") {
                self.apply_rpr(rpr, &mut mark_chp);
                mark_chp.rev = 0;
                for e in rpr.elements() {
                    if matches!(e.name.as_str(), "ins" | "del" | "moveTo" | "moveFrom") {
                        mark_chp = self.revised(e, mark_chp);
                    }
                }
                let rpr = rpr.clone();
                self.read_format_change(&rpr, base_chp, &mut mark_chp);
            }
        }
        // The paragraph's own numbering, or else its style's; a level the
        // paragraph does not give is the one numbering its style.
        let own = ppr.and_then(|p| p.child("numPr"));
        let own_id = own
            .and_then(|n| n.child("numId"))
            .and_then(|n| n.attr("val"));
        let own_level = own
            .and_then(|n| n.child("ilvl"))
            .and_then(|l| l.int("val"))
            .map(|l| l.clamp(0, 8) as usize);
        let list = match (own_id, self.style_nums.get(&style_id)) {
            (Some(id), _) => Some((id.to_string(), own_level, (false, false))),
            (None, Some(numbering)) => Some((
                numbering.num_id.clone(),
                own_level.or(numbering.level),
                numbering.indents,
            )),
            (None, None) => None,
        };
        if let Some((id, level, from_style)) = list {
            // Direct numbering takes its indents from the level unless the
            // paragraph overrides them. Style numbering also keeps the
            // indents the style explicitly gives.
            let (left, first) = super::indent_fields(ppr.and_then(|p| p.child("ind")));
            self.put_in_list(
                &id,
                level,
                style,
                &mut pap,
                (left || from_style.0, first || from_style.1),
            );
        }
        pap.style = style;
        pap.in_table = in_table;
        pap.nest = if in_table {
            self.table_depth.saturating_sub(1)
        } else {
            0
        };
        let mut p = Paragraph::new(pap, mark_chp);
        if let Some(sect) = ppr.and_then(|x| x.child("sectPr")) {
            self.page_sizes.push(page_setup(sect));
            self.section_margin_fields.push(
                ["left", "right", "top", "bottom", "gutter"]
                    .map(|key| sect.child("pgMar").and_then(|m| m.int(key))),
            );

            p.mark = Mark::SectionBreak;
            p.section = Some(Box::new(section_settings(sect, &mut self.report)));
            self.section_refs.push(header_refs(sect));
        }
        let mut field = FieldState::default();
        let was = self.in_table;
        self.in_table = in_table;
        self.read_runs(e, &mut p, base_chp, &mut field);
        self.in_table = was;
        p
    }

    /// A simple field (w:fldSimple): page numbers, dates and times become
    /// Quill's fields; a link, an index entry, or a table of contents,
    /// index or sequence number kept for Word is handled as the complex
    /// form of each is; any other keeps its result.
    fn read_simple_field(
        &mut self,
        child: &Element,
        p: &mut Paragraph,
        base: CharProps,
        field: &mut FieldState,
    ) {
        let locked = child
            .attr("fldLock")
            .is_some_and(|v| matches!(v, "1" | "true" | "on"));
        match child.attr("instr").and_then(|instr| {
            // A locked field, or one Quill would show differently,
            // keeps its stored result when it has one.
            let stored = child.child("r").is_some();
            known_field(instr)
                .filter(|_| !locked)
                .or_else(|| field_kind(instr).filter(|_| !stored))
        }) {
            // Page numbers, dates and times become Quill's fields,
            // in the format of the field's first run.
            Some(c) => {
                let mut chp = base;
                if let Some(rpr) = child.child("r").and_then(|r| r.child("rPr")) {
                    let rpr = rpr.clone();
                    self.apply_rpr(&rpr, &mut chp);
                }
                let at = p.len();
                p.insert(at, &c.to_string(), chp);
            }
            None if child.attr("instr").and_then(hyperlink_field).is_some() => {
                let link = child.attr("instr").and_then(hyperlink_field);
                let link = link.map_or(0, quill_core::link::intern);
                self.read_runs(child, p, CharProps { link, ..base }, field)
            }
            None if child
                .attr("instr")
                .is_some_and(|i| self.zotero_field(i) != 0) =>
            {
                let zotero = self.zotero_field(child.attr("instr").unwrap_or_default());
                self.read_runs(child, p, CharProps { zotero, ..base }, field)
            }
            None if child
                .attr("instr")
                .and_then(crate::docx::write::marked_entry)
                .is_some() =>
            {
                let entry = child
                    .attr("instr")
                    .and_then(crate::docx::write::marked_entry)
                    .unwrap_or_default();
                let at = p.len();
                p.insert(
                    at,
                    &entry,
                    CharProps {
                        hidden: true,
                        ..base
                    },
                );
            }
            None if child
                .attr("instr")
                .is_some_and(|i| self.keeps_field(i) && child.child("r").is_some()) =>
            {
                let instr = child.attr("instr").unwrap_or_default();
                self.mark_field_start(p, base, instr, locked);
                self.read_runs(child, p, base, field);
                self.mark_field_end(p, base);
            }
            None => {
                let instr = child.attr("instr").unwrap_or_default();
                self.note_field(instr);
                match button_text(instr).filter(|_| child.child("r").is_none()) {
                    Some(shown) => {
                        let at = p.len();
                        p.insert(at, &shown, base);
                    }
                    None => self.read_runs(child, p, base, field),
                }
            }
        }
    }

    fn read_runs(
        &mut self,
        e: &Element,
        p: &mut Paragraph,
        base: CharProps,
        field: &mut FieldState,
    ) {
        for child in e.elements() {
            match child.name.as_str() {
                "r" => self.read_run(child, p, base, field),
                "fldSimple" => self.read_simple_field(child, p, base, field),
                "hyperlink" => {
                    let target = child.attr("id").and_then(|id| self.links.get(id));
                    if target.is_some() && child.attr("docLocation").is_some_and(|s| !s.is_empty())
                    {
                        self.report.note(notes::LINK_LOCATIONS);
                    }
                    let link = target.map(|url| {
                        let mut url = url.clone();
                        if let Some(anchor) = child.attr("anchor") {
                            url = format!("{url}#{anchor}");
                        }
                        quill_core::link::intern(quill_core::Link {
                            new_window: child.attr("tgtFrame") == Some("_blank"),
                            ..quill_core::Link::new(&url)
                        })
                    });
                    match link {
                        Some(link) => self.read_runs(child, p, CharProps { link, ..base }, field),
                        None => {
                            // A link to a bookmark in this document, which
                            // Quill does not have.
                            self.report.note(notes::HYPERLINKS);
                            self.read_runs(child, p, base, field)
                        }
                    }
                }
                // A break written straight into the paragraph, outside a
                // run. Word shows it, so it is kept, not run together.
                "br" | "cr" => {
                    let c = match child.attr("type") {
                        Some("page") => chars::PAGE_BREAK,
                        Some("column") => chars::COLUMN_BREAK,
                        _ => chars::LINE_BREAK,
                    };
                    let at = p.len();
                    p.insert(at, &c.to_string(), base);
                }
                "smartTag" | "customXml" | "bdo" | "dir" => self.read_runs(child, p, base, field),
                "commentRangeStart" | "commentRangeEnd" => self.comment_edge(child),
                "ins" | "moveTo" | "del" | "moveFrom" => {
                    let base = self.revised(child, base);
                    self.read_runs(child, p, base, field)
                }
                "sdt" => {
                    self.note_control(child);
                    if let Some(c) = child.child("sdtContent") {
                        self.read_runs(c, p, base, field);
                    }
                }
                "oMath" | "oMathPara" => {
                    self.report.note(notes::EQUATIONS);
                    crate::math::omml(child, p, base);
                }
                // Ruby keeps its base text; the reading guide above it goes.
                "ruby" => self.read_ruby(child, p, base, field),
                // Word accepts a table inside a paragraph; its text follows
                // the paragraph.
                "tbl" => {
                    self.report.note(notes::NESTED_TABLES);
                    let mut held = std::mem::take(&mut self.pending);
                    let in_table = self.in_table;
                    for tr in wrapped(child, "tr") {
                        for tc in wrapped(tr, "tc") {
                            self.read_block(tc, &mut held, in_table);
                        }
                    }
                    self.in_table = in_table;
                    self.pending = held;
                }
                // Word marks the last edit with a hidden _GoBack bookmark;
                // only bookmarks someone made are worth a note.
                "bookmarkStart" if !child.attr("name").unwrap_or_default().starts_with('_') => {
                    self.report.note(notes::BOOKMARKS)
                }
                _ => {}
            }
        }
    }

    /// Ruby text: the base characters, then the guide that goes above
    /// them in brackets, since Quill cannot set it above.
    fn read_ruby(
        &mut self,
        ruby: &Element,
        p: &mut Paragraph,
        base: CharProps,
        field: &mut FieldState,
    ) {
        self.report.note(notes::RUBY);
        if let Some(base_el) = ruby.child("rubyBase") {
            self.read_runs(base_el, p, base, field);
        }
        let Some(rt) = ruby.child("rt") else {
            return;
        };
        let mut guide = Paragraph::new(p.pap.clone(), base);
        self.read_runs(rt, &mut guide, base, field);
        if guide.text.trim().is_empty() {
            return;
        }
        let (open, close) = ruby_brackets(&guide.text);
        let at = p.len();
        p.insert(at, open, p.chp_at(at));
        for (s, e, chp) in guide.run_bounds() {
            let at = p.len();
            p.insert(at, &guide.text[s..e], *chp);
        }
        let at = p.len();
        p.insert(at, close, p.chp_at(at));
    }

    fn read_run(
        &mut self,
        r: &Element,
        p: &mut Paragraph,
        base: CharProps,
        field: &mut FieldState,
    ) {
        let mut chp = base;
        if let Some(rpr) = r.child("rPr") {
            let rpr = rpr.clone();
            self.apply_rpr(&rpr, &mut chp);
            chp.rev = base.rev;
            self.read_format_change(&rpr, base, &mut chp);
        }
        // The text a comment is about, in the main text.
        chp.comment = match self.part {
            Part::Main => self.open_comments.last().copied().unwrap_or(0),
            _ => 0,
        };
        if field.link != 0 {
            chp.link = field.link;
        }
        if self.zotero_open != 0 {
            chp.zotero = self.zotero_open;
        }
        let mut text = String::new();
        for x in r.elements() {
            let text = &mut text;
            match x.name.as_str() {
                "fldChar" => match x.attr("fldCharType") {
                    Some("begin") => field_begin(x, field),
                    Some("separate") => self.field_separate(p, &mut chp, text, field),
                    Some("end") => self.field_end(p, &mut chp, text, field),
                    _ => {}
                },
                "instrText" | "delInstrText" if field.depth == 1 && field.showing < 1 => {
                    field.instr.push_str(&x.text());
                }
                // A tab inside an instruction, such as an index's \e switch.
                "tab" if field.depth == 1 && field.showing < 1 => field.instr.push('\t'),
                "instrText" | "delInstrText"
                    if field.depth == 2 && field.showing == 1 && field.link != 0 =>
                {
                    field.inner.push_str(&x.text());
                }
                _ if field.depth > field.showing => {}
                // A known field's stored result is replaced by the field.
                _ if field.known.is_some() && field.depth > 0 => {}
                // So is a citation's: Quill works out what it shows.
                _ if field.cite.is_some() && field.depth > 0 => {}
                _ if field.inner_known.is_some() && field.depth > 1 => {}
                "t" if self.custom_mark.is_some() => {
                    let id = self.custom_mark.take().unwrap_or(0);
                    if self.reading_note == 0 {
                        self.doc.note_marks.insert(id, x.text());
                    }
                }
                "t" | "delText" => text.push_str(&x.text()),
                "ruby" => {
                    flush(p, text, chp);
                    self.read_ruby(x, p, chp, field);
                }
                "commentReference" if self.part != Part::Main => self.aside_comment_reference(x),
                "commentReference" | "annotationRef" => {
                    self.comment_reference(x, p, chp, text);
                }
                "footnoteReference" | "endnoteReference" | "footnoteRef" | "endnoteRef" => {
                    self.note_reference(x, p, chp, text);
                }
                "tab" | "ptab" => text.push(chars::TAB),
                "br" => text.push(match x.attr("type") {
                    Some("page") => chars::PAGE_BREAK,
                    Some("column") => chars::COLUMN_BREAK,
                    _ => chars::LINE_BREAK,
                }),
                "cr" => text.push(chars::LINE_BREAK),
                // Word's modern shape, with an old VML copy beside it.
                "AlternateContent"
                    if (self.can_float() || self.can_place_overlay())
                        && let Some(d) = x
                            .elements()
                            .find(|c| c.name == "Choice" || c.name == "Fallback")
                            .and_then(|c| c.child("drawing"))
                        && let Some(anchor) = d.child("anchor")
                        && self.float_drawing(d, anchor, chp) => {}
                "pict" if self.can_place_overlay() && self.float_header_box(x, chp) => {}
                "pict" | "object" => self.vml_in_run(x, p, chp, text),
                "AlternateContent" => {
                    if self.read_text_boxes(x) {
                        self.report.note(notes::TEXT_BOXES);
                    } else {
                        self.note_drawing(x);
                    }
                }
                "drawing"
                    if (self.can_float() || self.can_place_overlay())
                        && let Some(anchor) = x.child("anchor")
                        && self.float_drawing(x, anchor, chp) => {}
                "drawing" => self.drawing_in_run(x, p, chp, text),
                "softHyphen" => text.push(chars::OPTIONAL_HYPHEN),
                "noBreakHyphen" => text.push(chars::NONBREAKING_HYPHEN),
                "sym" => self.symbol(x, p, chp, text),
                _ => {}
            }
        }
        // Stray carriage returns or newlines inside text are line breaks.
        let text: String = text
            .chars()
            .map(|c| {
                if c == '\n' || c == '\r' {
                    chars::LINE_BREAK
                } else {
                    c
                }
            })
            .collect();
        let at = p.len();
        p.insert(at, &text, chp);
    }

    /// A comment reference in a note, header or footer. Quill keeps
    /// comments only in the main text, so a note's go on its mark.
    fn aside_comment_reference(&mut self, x: &Element) {
        let key = x.attr("id").unwrap_or_default().to_string();
        if self.part == Part::Note {
            let next = (self.note_ids.len() + self.comment_ids.len()) as u32 + 1;
            let id = *self.comment_ids.entry(key).or_insert(next);
            self.note_comments.push((self.reading_note, id));
        } else {
            self.report.note(notes::ASIDE_COMMENTS);
        }
    }

    /// A comment's mark: its reference in the main text, or the mark at
    /// the start of its own text in comments.xml.
    fn comment_reference(
        &mut self,
        x: &Element,
        p: &mut Paragraph,
        chp: CharProps,
        text: &mut String,
    ) {
        let id = if x.name == "annotationRef" {
            self.reading_note
        } else {
            let key = x.attr("id").unwrap_or_default().to_string();
            let next = (self.note_ids.len() + self.comment_ids.len()) as u32 + 1;
            *self.comment_ids.entry(key).or_insert(next)
        };
        flush(p, text, chp);
        insert_object(p, chars::ANNOTATION, id, chp);
    }

    /// A footnote or endnote's mark: its reference in the text, or the
    /// mark at the start of the note's own text.
    fn note_reference(
        &mut self,
        x: &Element,
        p: &mut Paragraph,
        chp: CharProps,
        text: &mut String,
    ) {
        let id = if x.name.ends_with("Ref") {
            self.reading_note
        } else {
            let key = (
                x.name.starts_with("end"),
                x.attr("id").unwrap_or_default().to_string(),
            );
            let next = (self.note_ids.len() + self.comment_ids.len()) as u32 + 1;
            *self.note_ids.entry(key).or_insert(next)
        };
        if x.attr("customMarkFollows")
            .is_some_and(|v| v == "1" || v == "true")
        {
            self.custom_mark = Some(id);
        }
        flush(p, text, chp);
        insert_object(p, chars::FOOTNOTE, id, chp);
    }

    /// An old VML shape (w:pict or w:object): a picture, text boxes, or
    /// both.
    fn vml_in_run(&mut self, x: &Element, p: &mut Paragraph, chp: CharProps, text: &mut String) {
        let shape = vml_shape(x);
        let style = shape.map(vml_style).unwrap_or_default();
        let picture = self.vml_picture(x, &style);
        let width = style.get("width").and_then(|w| vml_length(w));
        if self.can_float()
            && vml_wraps(x)
            && let Some(frame) = vml_frame(&style)
            && self.float_parts(x, picture.clone(), frame, width, chp)
        {
            if x.name == "object" {
                self.report.note(notes::OBJECTS);
            }
            return;
        }
        if self.read_text_boxes(x) {
            self.report.note(notes::TEXT_BOXES);
        }
        match picture {
            Some(pic) => {
                if x.name == "object" {
                    self.report.note(notes::OBJECTS);
                }
                flush(p, text, chp);
                let id = self.doc.add_object(quill_core::Object::Picture(pic));
                insert_object(p, chars::OBJECT, id, chp);
            }
            None if descendant(x, "txbxContent").is_none() => self.note_drawing(x),
            None => {}
        }
    }

    /// A DrawingML shape in the line of text: a picture, text boxes, or
    /// both.
    fn drawing_in_run(
        &mut self,
        x: &Element,
        p: &mut Paragraph,
        chp: CharProps,
        text: &mut String,
    ) {
        let picture = self.read_drawing(x);
        // A group can hold a picture and text boxes both.
        let boxes = self.read_text_boxes(x);
        if boxes {
            self.report.note(notes::TEXT_BOXES);
        }
        match &picture {
            Some(_) if x.child("anchor").is_some() => self.report.note(notes::ANCHORED),
            Some(_) => {}
            None if boxes => {}
            None => self.note_drawing(x),
        }
        if let Some(pic) = picture {
            // The picture is its own character in its own run.
            flush(p, text, chp);
            let id = self.doc.add_object(quill_core::Object::Picture(pic));
            insert_object(p, chars::OBJECT, id, chp);
        }
    }

    /// A w:sym character.
    fn symbol(&mut self, x: &Element, p: &mut Paragraph, chp: CharProps, text: &mut String) {
        let Some(c) = x.attr("char").and_then(|h| u32::from_str_radix(h, 16).ok()) else {
            return;
        };
        // Symbol font characters sit at F0xx; the low byte is the classic
        // Symbol code.
        let c = if (0xF000..0xF100).contains(&c) {
            c - 0xF000
        } else {
            c
        };
        // The symbol is in its own font (w:font), whatever the run's font
        // is: "J" in Wingdings is a smiley, in the run's font only a J.
        match x.attr("font").filter(|f| !f.is_empty()) {
            Some(font) => {
                flush(p, text, chp);
                let font = self.doc.font_id(font);
                let at = p.len();
                p.insert(
                    at,
                    &char::from_u32(c).map(String::from).unwrap_or_default(),
                    CharProps { font, ..chp },
                );
            }
            None => text.extend(char::from_u32(c)),
        }
    }
}

/// Ends the run's text gathered so far, before something that takes its
/// own character or properties.
pub(super) fn flush(p: &mut Paragraph, text: &mut String, chp: CharProps) {
    let at = p.len();
    p.insert(at, &std::mem::take(text), chp);
}

/// The character `c` standing for object, note or citation `id`.
pub(super) fn insert_object(p: &mut Paragraph, c: char, id: u32, chp: CharProps) {
    let at = p.len();
    p.insert(at, &c.to_string(), CharProps { object: id, ..chp });
}
