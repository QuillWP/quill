//! The package around the main text, read in order: the parts the text
//! depends on (theme, styles, numbering, settings, sources), the body,
//! then the headers and footers, notes and comments it refers to.

use super::sections::{header_refs, page_setup};
use super::styles::Theme;
use super::{Part, Reader, XmlParts, has_unkept_changes, inline_notes, load_images, load_links};
use crate::report as notes;
use crate::report::ImportReport;
use crate::xml::Element;
use quill_core::APP_NAME;
use quill_core::document::FootnotePosition;
use quill_core::para::{Paragraph, chars};
use quill_core::props::CharProps;
use quill_core::{Document, StoryId};
use std::collections::HashMap;
use std::sync::Arc;

/// Where a relationship's target is: from the package root when it starts
/// with '/', else from `dir`, the folder of the part that names it.
fn part_path(dir: &str, target: &str) -> String {
    match target.strip_prefix('/') {
        Some(abs) => abs.to_string(),
        None => format!("{dir}{target}"),
    }
}

/// The target of the first relationship in `rels` whose type ends with
/// `kind`.
fn target_of_type(rels: Option<&Arc<Element>>, kind: &str) -> Option<String> {
    rels?
        .children_named("Relationship")
        .find(|x| x.attr("Type").is_some_and(|t| t.ends_with(kind)))
        .and_then(|x| x.attr("Target"))
        .map(str::to_string)
}

impl Reader<'_, '_> {
    /// The parts the text depends on, before any of it is read.
    pub(super) fn read_side_parts(
        &mut self,
        parts: &mut XmlParts,
        dir: &str,
    ) -> Result<(), String> {
        // .docm and .dotm files keep their Visual Basic project here.
        if self.zip.names().any(|n| n.ends_with("vbaProject.bin")) {
            self.report.note(notes::MACROS);
        }
        if let Some(theme) = parts.get(&format!("{dir}theme/theme1.xml"))? {
            self.theme = Theme::read(&theme);
        }
        if let Some(styles) = parts.get(&format!("{dir}styles.xml"))? {
            self.read_styles(&styles);
            // Headers and footers the file leaves out are empty ones in its
            // own header and footer styles.
            self.doc.headers = StoryId::HEADERS
                .iter()
                .map(|&id| quill_core::document::blank_header(&self.doc.styles, id))
                .collect();
        }
        if let Some(numbering) = parts.get(&format!("{dir}numbering.xml"))? {
            self.read_numbering(&numbering);
        }
        // So are notes and comments, made once the styles have their lists.
        self.doc.notes = quill_core::document::blank_notes(&self.doc.styles);
        self.doc.annotations = quill_core::document::blank_annotations(&self.doc.styles);
        if let Some(settings) = parts.get(&format!("{dir}settings.xml"))? {
            self.read_settings(&settings);
        }
        if let Some(core) = parts.get("docProps/core.xml")? {
            self.read_core(&core);
        }
        // Sources kept in a custom XML part, which a CITATION field names.
        let source_parts: Vec<String> = self
            .zip
            .names()
            .filter(|n| {
                n.starts_with("customXml/item") && n.ends_with(".xml") && !n.contains("Props")
            })
            .map(str::to_string)
            .collect();
        for name in source_parts {
            let Some(root) = parts.get(&name)? else {
                continue;
            };
            let Some(found) = crate::docx::sources::parse_sources(&root) else {
                continue;
            };
            // Only a style Quill has is taken: another's citations stay the
            // text Word stored for them.
            if let Some(style) = found.style.filter(|_| !found.sources.is_empty()) {
                self.doc.sources = found.sources;
                self.doc.props.citation_style = style;
                self.citing = true;
            }
            break;
        }
        Ok(())
    }

    /// The fonts the file lists, in its order, used or not, so saving the
    /// document again lists the same ones; and their alternate names.
    pub(super) fn read_font_table(
        &mut self,
        parts: &mut XmlParts,
        rels: Option<&Arc<Element>>,
        dir: &str,
    ) -> Result<(), String> {
        let path = target_of_type(rels, "/fontTable").map_or_else(
            || format!("{dir}fontTable.xml"),
            |target| part_path(dir, &target),
        );
        if let Some(table) = parts.get(&path)? {
            for font in table.children_named("font").take(4096) {
                if let Some(name) = font
                    .attr("name")
                    .filter(|n| !n.is_empty() && n.len() <= 255)
                {
                    self.doc.font_id(name);
                }
                if let (Some(name), Some(alternate)) = (
                    font.attr("name"),
                    font.child("altName").and_then(|node| node.attr("val")),
                ) && !name.is_empty()
                    && !alternate.is_empty()
                    && name.len() <= 255
                    && alternate.len() <= 255
                {
                    self.doc
                        .font_alternates
                        .insert(name.to_lowercase(), alternate.to_owned());
                }
            }
        }
        Ok(())
    }

    /// The main text, with the last section's settings.
    pub(super) fn read_body(&mut self, body: &Element) -> Result<(), String> {
        if has_unkept_changes(body) {
            self.report.note(notes::FORMAT_CHANGES);
        }
        let mut paras = Vec::new();
        self.read_block(body, &mut paras, false);
        if let Some(why) = self.budget.too_large() {
            return Err(format!("the document is too large for {APP_NAME}: {why}"));
        }
        if let Some(sect) = body.child("sectPr") {
            // A section with another page size than the last one.
            let last = page_setup(sect);
            if self.page_sizes.iter().any(|p| *p != last) {
                self.report.note(notes::PAGE_SIZES);
            }
            self.read_section(sect);
            // The last section's headers and footers, after the earlier
            // sections' (gathered as their breaks were read).
            self.section_refs.push(header_refs(sect));
        }
        let defaults = self.doc.props.margins();
        for (section, [left, right, top, bottom, gutter]) in paras
            .iter_mut()
            .filter_map(|p| p.section.as_mut())
            .zip(self.section_margin_fields.drain(..))
        {
            let margins = quill_core::SectionMargins {
                left: left.unwrap_or(defaults.left),
                right: right.unwrap_or(defaults.right),
                top: top.unwrap_or(defaults.top),
                bottom: bottom.unwrap_or(defaults.bottom),
                gutter: gutter.unwrap_or(defaults.gutter),
            };
            section.margins = (margins != defaults).then_some(margins);
        }
        if paras.is_empty() {
            let n = self.doc.styles.get(0);
            paras.push(Paragraph::new(n.pap.clone(), n.chp));
        }
        // A table cannot be the very last thing: Word always ends with a
        // plain paragraph.
        if paras.last().is_some_and(|p| p.pap.in_table) {
            let n = self.doc.styles.get(0);
            paras.push(Paragraph::new(n.pap.clone(), n.chp));
        }
        self.doc.main.paras = paras;
        if self.citing && self.saw_bibliography {
            self.read_bibliography_options();
        }
        Ok(())
    }

    /// Reads the pictures and links of the part at `path`, which the text
    /// read next refers to by relationship id.
    fn use_relationships_of(&mut self, parts: &mut XmlParts, path: &str) -> Result<(), String> {
        let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
        let rels = parts.get(&format!("{dir}/_rels/{file}.rels"))?;
        self.images = load_images(rels.as_ref(), &format!("{dir}/"));
        self.links = load_links(rels.as_ref());
        Ok(())
    }

    /// Each section's headers and footers, from the parts its sectPr names.
    /// A section naming none shares the one before's (Same As Previous);
    /// one naming some keeps the before's for the kinds it leaves out, as
    /// Word does.
    pub(super) fn read_headers_and_footers(
        &mut self,
        parts: &mut XmlParts,
        main_rels: Option<&Arc<Element>>,
        dir: &str,
    ) -> Result<(), String> {
        let section_refs = std::mem::take(&mut self.section_refs);
        let mut header_parts: HashMap<String, Arc<quill_core::Story>> = HashMap::new();
        self.part = Part::Header;
        for (k, refs) in section_refs.iter().enumerate() {
            self.doc.header_section = k;
            for (story, rid) in refs {
                let target = main_rels.and_then(|rels| {
                    rels.children_named("Relationship")
                        .find(|x| x.attr("Id") == Some(rid.as_str()))
                        .and_then(|x| x.attr("Target"))
                        .map(str::to_string)
                });
                let Some(target) = target else {
                    continue;
                };
                let path = part_path(dir, &target);
                if let Some(cached) = header_parts.get(&path) {
                    if self.doc.story(*story) != cached.as_ref() {
                        self.doc.set_story(*story, cached.as_ref().clone());
                    }
                    continue;
                }
                if let Some(root) = parts.get(&path)? {
                    self.use_relationships_of(parts, &path)?;
                    let mut hparas = Vec::new();
                    self.read_block(&root, &mut hparas, false);
                    if !hparas.is_empty() {
                        let header = Arc::new(quill_core::Story { paras: hparas });
                        if self.doc.story(*story) != header.as_ref() {
                            self.doc.set_story(*story, header.as_ref().clone());
                        }
                        header_parts.insert(path, header);
                    }
                }
            }
        }
        self.doc.header_section = 0;
        Ok(())
    }

    /// The notes the text refers to, from footnotes.xml and endnotes.xml.
    pub(super) fn read_notes(
        &mut self,
        parts: &mut XmlParts,
        main_rels: Option<&Arc<Element>>,
        dir: &str,
    ) -> Result<(), String> {
        self.part = Part::Note;
        if self.note_ids.is_empty() {
            return Ok(());
        }
        let mut notes: HashMap<u32, Vec<Paragraph>> = HashMap::new();
        for (kind, end) in [("footnotes", false), ("endnotes", true)] {
            let Some(target) = target_of_type(main_rels, &format!("/{kind}")) else {
                continue;
            };
            let path = part_path(dir, &target);
            let Some(root) = parts.get(&path)? else {
                continue;
            };
            self.use_relationships_of(parts, &path)?;
            for note in root.elements() {
                let key = (end, note.attr("id").unwrap_or_default().to_string());
                let Some(&id) = self.note_ids.get(&key) else {
                    continue;
                };
                if matches!(note.attr("suppressRef"), Some("1" | "true" | "on")) {
                    self.report.note(notes::SUPPRESSED_NOTE_MARKS);
                }
                self.reading_note = id;
                let mut paras = Vec::new();
                self.read_block(note, &mut paras, false);
                self.custom_mark = None;
                if let Some(first) = paras.first_mut()
                    && quill_core::notes::note_start(first) != Some(id)
                {
                    // A note with a mark of its own: put our mark first in
                    // place of the mark's text.
                    if let Some(m) = self.doc.note_marks.get(&id)
                        && first.text.starts_with(m.as_str())
                    {
                        first.remove(0, m.len());
                    }
                    let chp = self.doc.note_mark_chp(first.chp_at(0));
                    first.insert(
                        0,
                        &chars::FOOTNOTE.to_string(),
                        CharProps { object: id, ..chp },
                    );
                }
                notes.insert(id, paras);
            }
            // Word creates an endnotes.xml containing only separator records
            // even when the document has no endnotes. Do not let that empty
            // boilerplate change ordinary footnotes into endnotes.
            if end
                && self.note_ids.keys().any(|(is_end, _)| *is_end)
                && self.note_ids.keys().any(|(is_end, _)| !*is_end)
            {
                self.report.note(notes::ENDNOTES);
            }
            if end && self.note_ids.keys().any(|(is_end, _)| *is_end) {
                self.doc.props.footnote_position = match self.doc.props.footnote_position {
                    FootnotePosition::EndOfSection => FootnotePosition::EndOfSection,
                    _ => FootnotePosition::EndOfDocument,
                };
            }
        }
        for story in &mut self.doc.headers {
            for p in &mut story.paras {
                if inline_notes(p, &notes) {
                    self.report.note(notes::ASIDE_NOTES);
                }
            }
        }
        for &(note, comment) in &self.note_comments {
            let mark = self.doc.main.paras.iter_mut().find_map(|p| {
                let at = p
                    .text
                    .char_indices()
                    .find(|&(at, c)| c == chars::FOOTNOTE && p.chp_of_char(at).object == note)?;
                Some((p, at.0 + chars::FOOTNOTE.len_utf8()))
            });
            if let Some((p, at)) = mark {
                let chp = p.chp_at(at);
                p.insert(
                    at,
                    &chars::ANNOTATION.to_string(),
                    CharProps {
                        object: comment,
                        ..chp
                    },
                );
                self.report.note(notes::NOTE_COMMENTS);
            }
        }
        let mut story = Vec::new();
        for id in quill_core::notes::note_ids(&self.doc.main.paras) {
            story.extend(notes.remove(&id).unwrap_or_default());
        }
        if !story.is_empty() {
            self.doc.set_notes(quill_core::Story { paras: story });
        }
        self.doc.reconcile_notes();
        Ok(())
    }

    /// Annotations, from comments.xml, with their replies and resolved
    /// state from commentsExtended.xml.
    pub(super) fn read_comments(
        &mut self,
        parts: &mut XmlParts,
        main_rels: Option<&Arc<Element>>,
        dir: &str,
    ) -> Result<(), String> {
        self.part = Part::Comment;
        let comments = target_of_type(main_rels, "/comments");
        if self.comment_ids.is_empty() {
            return Ok(());
        }
        let Some(target) = comments else {
            return Ok(());
        };
        let path = part_path(dir, &target);
        let mut notes: HashMap<u32, Vec<Paragraph>> = HashMap::new();
        // Each comment's paragraphs by their w14:paraId, which replies and
        // resolved state (commentsExtended.xml) refer to.
        let mut by_para: HashMap<String, u32> = HashMap::new();
        if let Some(root) = parts.get(&path)? {
            // The comments have their own relationships, for their pictures
            // and links; the ones left from the notes are not theirs.
            self.use_relationships_of(parts, &path)?;
            for c in root.elements() {
                let Some(&id) = self.comment_ids.get(c.attr("id").unwrap_or_default()) else {
                    continue;
                };
                for p in c.children_named("p") {
                    if let Some(pid) = p.attr("paraId") {
                        by_para.insert(pid.to_string(), id);
                    }
                }
                self.doc.annotation_info.insert(
                    id,
                    quill_core::notes::AnnotationInfo {
                        initials: c.attr("initials").unwrap_or_default().to_string(),
                        author: c.attr("author").unwrap_or_default().to_string(),
                        // Midnight is how a day-only date is written.
                        date: {
                            let d = c.attr("date").unwrap_or_default();
                            d.strip_suffix("T00:00:00Z")
                                .unwrap_or(d)
                                .chars()
                                .take(32)
                                .collect()
                        },
                        ..Default::default()
                    },
                );
                self.reading_note = id;
                let mut paras = Vec::new();
                self.read_block(c, &mut paras, false);
                if let Some(first) = paras.first_mut()
                    && !first.text.starts_with(chars::ANNOTATION)
                {
                    let chp = first.chp_at(0);
                    first.insert(
                        0,
                        &chars::ANNOTATION.to_string(),
                        CharProps { object: id, ..chp },
                    );
                }
                notes.insert(id, paras);
            }
        }
        let extended = target_of_type(main_rels, "/commentsExtended").map(|t| part_path(dir, &t));
        if let Some(path) = extended
            && let Some(root) = parts.get(&path)?
        {
            for ex in root.children_named("commentEx") {
                let Some(&id) = ex.attr("paraId").and_then(|p| by_para.get(p)) else {
                    continue;
                };
                let parent = ex
                    .attr("paraIdParent")
                    .and_then(|p| by_para.get(p))
                    .copied();
                if let Some(info) = self.doc.annotation_info.get_mut(&id) {
                    info.parent = parent.filter(|&p| p != id);
                    info.done = ex.attr("done").is_some_and(|v| v == "1" || v == "true");
                }
            }
        }
        let mut story = Vec::new();
        for id in quill_core::notes::annotation_ids(&self.doc.main.paras) {
            story.extend(notes.remove(&id).unwrap_or_default());
        }
        if !story.is_empty() {
            crate::comments::finish_annotations(&mut story, &mut self.report);
            self.doc.set_annotations(quill_core::Story { paras: story });
        }
        self.doc.reconcile(quill_core::notes::NoteKind::Annotation);
        Ok(())
    }

    /// Settles comment ranges and generated fields, and hands over the
    /// document with its report.
    pub(super) fn finish(mut self) -> Result<(Document, ImportReport), String> {
        let real: HashMap<u32, u32> = self
            .range_keys
            .iter()
            .filter_map(|(key, &prov)| Some((prov, *self.comment_ids.get(key)?)))
            .collect();
        crate::comments::settle(&mut self.doc, &real);
        // A TOC field Quill can keep up to date, made as Quill makes its own
        // (at the start, before a section break), stays live.
        let toc_kept = self.toc_field.is_some() && self.doc.existing_toc().is_some();
        let index_kept = self.index_field && self.doc.existing_index().is_some();
        if toc_kept {
            self.doc.props.live_toc = self.toc_field;
        }
        // Every generated field is one Quill can make again.
        if (toc_kept || index_kept)
            && !self.other_generated
            && self.toc_field.is_some() == toc_kept
            && self.index_field == index_kept
        {
            self.report.forget(notes::GENERATED_INDEXES);
        }
        self.doc.styles.ensure_normal_character();
        self.doc.move_picture_links();
        self.doc.forget_history();
        if let Some(why) = self.budget.too_large() {
            return Err(format!("the document is too large for {APP_NAME}: {why}"));
        }
        Ok((self.doc, self.report))
    }
}
