//! Footnotes, endnotes and comments.

use super::Reader;
use super::text::{Space, append};
use crate::report as notes;
use crate::xml::Element;
use quill_core::notes::AnnotationInfo;
use quill_core::para::{Paragraph, chars};
use quill_core::props::CharProps;
use std::collections::HashMap;

/// The office:name of every office:annotation-end under `e`.
pub(super) fn annotation_ends(e: &Element) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    let mut stack = vec![e];
    while let Some(e) = stack.pop() {
        for c in e.elements() {
            if c.name == "annotation-end"
                && let Some(name) = c.attr("name")
            {
                out.insert(name.to_string());
            }
            stack.push(c);
        }
    }
    out
}

impl<'a> Reader<'a> {
    pub(super) fn read_note(&mut self, x: &'a Element, p: &mut Paragraph, chp: CharProps) {
        if !self.main {
            // Quill keeps notes only in the main text; a note in a header
            // or another note keeps its text in place.
            self.report.note(notes::ASIDE_NOTES);
            if let Some(body) = x.child("note-body") {
                let mut ws = Space(false);
                for para in body.elements() {
                    self.read_inline(para, p, chp, &mut ws);
                }
            }
            return;
        }
        let id = self.new_id();
        if x.attr("note-class") == Some("endnote") {
            self.endnotes = true;
        } else {
            self.footnotes = true;
        }
        // A mark of its own: LibreOffice names it in text:label; other
        // writers just put it in the citation, where a number would be.
        let citation = x.child("note-citation");
        let label = citation
            .and_then(|c| c.attr("label"))
            .map(str::to_string)
            .or_else(|| {
                citation
                    .map(|c| c.text().trim().to_string())
                    .filter(|t| !t.is_empty() && !t.chars().all(|c| c.is_ascii_digit()))
                    .filter(|_| self.numbers_notes())
            })
            .filter(|l| !l.is_empty());
        if let Some(label) = label {
            self.doc.note_marks.insert(id, label);
        }
        let mark = CharProps {
            object: id,
            ..self.doc.note_mark_chp(chp)
        };
        append(p, &chars::FOOTNOTE.to_string(), mark);
        self.note_comments = Some(Vec::new());
        let mut paras = self.read_aside(x.child("note-body"));
        let moved = self.note_comments.take().unwrap_or_default();
        self.moving_note_comments = true;
        for comment in moved {
            self.report.note(notes::NOTE_COMMENTS);
            self.read_annotation(comment, p, chp);
        }
        self.moving_note_comments = false;
        if paras.is_empty() {
            let text = self.doc.styles.find("footnote text").unwrap_or(0);
            let st = self.doc.styles.get(text);
            let mut first = Paragraph::new(st.pap.clone(), st.chp);
            first.pap.style = text;
            paras.push(first);
        }
        let first = &mut paras[0];
        let c = self.doc.note_mark_chp(first.chp_at(0));
        first.insert(
            0,
            &chars::FOOTNOTE.to_string(),
            CharProps { object: id, ..c },
        );
        self.notes.insert(id, paras);
    }

    /// Footnotes are numbered 1, 2, 3, so a citation that is not a number
    /// is a mark of its own.
    fn numbers_notes(&self) -> bool {
        self.st
            .notes_config
            .iter()
            .filter(|c| c.attr("note-class") != Some("endnote"))
            .all(|c| c.attr("num-format").is_none_or(|f| f == "1"))
    }

    pub(super) fn read_annotation(&mut self, x: &'a Element, p: &mut Paragraph, chp: CharProps) {
        if !self.main {
            match &mut self.note_comments {
                Some(held) => held.push(x),
                None => self.report.note(notes::ASIDE_COMMENTS),
            }
            return;
        }
        let id = self.new_id();
        let text = |name: &str| x.child(name).map(|c| c.text()).unwrap_or_default();
        // A named annotation is about the text up to its
        // office:annotation-end (ODF 1.3 Part 3, 14.1 and 14.2). Comments
        // moved here from a footnote are about no text.
        if let Some(name) = x.attr("name").filter(|n| !n.is_empty()) {
            self.named_comments.insert(name.to_string(), id);
            if !self.moving_note_comments
                && x.attr("parent-name").is_none()
                && self.comment_ends.contains(name)
            {
                self.open_comments.push(id);
            }
        }
        if let Some(parent) = x.attr("parent-name").filter(|n| !n.is_empty()) {
            self.comment_parents.push((id, parent.to_string()));
        }
        let author = text("creator");
        // LibreOffice writes initials in its own namespace.
        let mut initials = text("creator-initials");
        if initials.is_empty() {
            initials = text("sender-initials");
        }
        if initials.is_empty() {
            initials = author
                .split_whitespace()
                .filter_map(|w| w.chars().next())
                .collect();
        }
        self.doc.annotation_info.insert(
            id,
            AnnotationInfo {
                initials,
                author,
                // dc:date, or meta:date-string for a date that is not an
                // xsd:dateTime.
                date: {
                    let date = text("date");
                    let date = if date.is_empty() {
                        text("date-string")
                    } else {
                        date
                    };
                    date.trim().chars().take(40).collect()
                },
                parent: None,
                done: x.attr("resolved") == Some("true"),
            },
        );
        append(
            p,
            &chars::ANNOTATION.to_string(),
            CharProps {
                object: id,
                comment: 0,
                ..chp
            },
        );
        let mut paras = self.read_aside(Some(x));
        if paras.is_empty() {
            let n = self.doc.styles.get(0);
            paras.push(Paragraph::new(n.pap.clone(), n.chp));
        }
        let first = &mut paras[0];
        let c = first.chp_at(0);
        first.insert(
            0,
            &chars::ANNOTATION.to_string(),
            CharProps { object: id, ..c },
        );
        self.annotations.insert(id, paras);
    }

    /// office:annotation-end: the text annotation `office:name` is about
    /// ends here, and so does its mark, as Quill keeps the mark after the
    /// text. A second mark goes here; `finish_comments` takes away the
    /// first.
    pub(super) fn annotation_end(&mut self, x: &Element, p: &mut Paragraph, chp: CharProps) {
        if !self.main {
            return;
        }
        let Some(&id) = x.attr("name").and_then(|n| self.named_comments.get(n)) else {
            return;
        };
        let Some(at) = self.open_comments.iter().position(|&c| c == id) else {
            return;
        };
        self.open_comments.remove(at);
        append(
            p,
            &chars::ANNOTATION.to_string(),
            CharProps {
                object: id,
                comment: 0,
                ..chp
            },
        );
    }

    /// Once the text is read: each ranged annotation keeps only the mark
    /// at its end, and replies find the annotations they answer.
    pub(super) fn finish_comments(&mut self) {
        let mut marks: HashMap<u32, Vec<(usize, usize)>> = HashMap::new();
        for (i, p) in self.doc.main.paras.iter().enumerate() {
            for (at, c) in p.text.char_indices() {
                if c == chars::ANNOTATION {
                    marks
                        .entry(p.chp_of_char(at).object)
                        .or_default()
                        .push((i, at));
                }
            }
        }
        let mut extra: Vec<(usize, usize)> = marks
            .values()
            .filter(|m| m.len() > 1)
            .flat_map(|m| m[..m.len() - 1].iter().copied())
            .collect();
        // From the end, so the places still to go stay good.
        extra.sort_unstable_by(|a, b| b.cmp(a));
        for (i, at) in extra {
            self.doc.main.paras[i].remove(at, at + chars::ANNOTATION.len_utf8());
        }
        for (id, parent) in std::mem::take(&mut self.comment_parents) {
            if let Some(&parent) = self.named_comments.get(&parent)
                && parent != id
                && let Some(info) = self.doc.annotation_info.get_mut(&id)
            {
                info.parent = Some(parent);
            }
        }
    }

    /// The paragraphs of a note or annotation, read apart from the text
    /// around it.
    pub(super) fn read_aside(&mut self, e: Option<&'a Element>) -> Vec<Paragraph> {
        let Some(e) = e else {
            return Vec::new();
        };
        let held = std::mem::take(&mut self.pending);
        let (main, in_table, break_next) = (self.main, self.in_table, self.break_next);
        self.main = false;
        let mut paras = Vec::new();
        self.read_block(e, &mut paras, false);
        self.main = main;
        self.in_table = in_table;
        self.break_next = break_next;
        self.pending = held;
        paras
    }
}
