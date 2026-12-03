//! Sections and document settings: section breaks, each section's
//! settings, Document and Summary Info.

use super::history::Record;
use super::{Document, DocumentProps, SectionProps, StoryId, SummaryInfo};
use crate::para::Mark;
use crate::props::Twips;
use crate::story::{Position, Selection};

impl Document {
    /// Every section's settings, in order, found in one pass over the main
    /// story. The same sections as `nth_section(0..sections().len())`, which
    /// walks from the top for each one.
    pub fn section_props_iter(&self) -> impl Iterator<Item = &SectionProps> {
        let paras = &self.main.paras;
        let ends = paras
            .iter()
            .enumerate()
            .filter(move |(i, p)| p.mark == Mark::SectionBreak && i + 1 < paras.len())
            .map(move |(_, p)| p.section.as_deref().unwrap_or(&self.section));
        ends.chain(std::iter::once(&self.section))
    }

    /// Section `k`'s settings.
    pub fn nth_section(&self, k: usize) -> &SectionProps {
        let paras = &self.main.paras;
        let mut s = 0;
        for (i, p) in paras.iter().enumerate() {
            if p.mark == Mark::SectionBreak && i + 1 < paras.len() {
                if s == k {
                    return p.section.as_deref().unwrap_or(&self.section);
                }
                s += 1;
            }
        }
        &self.section
    }

    /// Section `k`'s settings to change in place, outside undo: for header
    /// stories, whose changes the header pane keeps.
    pub(super) fn nth_section_mut(&mut self, k: usize) -> &mut SectionProps {
        let ranges = self.sections();
        match ranges.get(k) {
            Some(r) if k + 1 < ranges.len() => {
                let end = *r.end();
                let fallback = self.section.clone();
                self.main.paras[end]
                    .section
                    .get_or_insert_with(|| Box::new(fallback))
            }
            _ => &mut self.section,
        }
    }

    /// The main story's sections, as the paragraphs each one covers: each
    /// ends with a section break, the last with the document.
    pub fn sections(&self) -> Vec<std::ops::RangeInclusive<usize>> {
        let paras = &self.main.paras;
        let mut out = Vec::new();
        let mut first = 0;
        for (i, p) in paras.iter().enumerate() {
            if p.mark == Mark::SectionBreak && i + 1 < paras.len() {
                out.push(first..=i);
                first = i + 1;
            }
        }
        out.push(first..=paras.len() - 1);
        out
    }

    /// The section (from 0) paragraph `para` of the main story is in.
    pub fn section_at(&self, para: usize) -> usize {
        self.main.paras[..para.min(self.main.paras.len())]
            .iter()
            .filter(|p| p.mark == Mark::SectionBreak)
            .count()
    }

    /// The width of a column in the section paragraph `para` is in: the
    /// room a table or a paragraph there has.
    pub fn column_width_at(&self, para: usize) -> Twips {
        self.section_props_at(para)
            .column_width(self.props.text_width())
    }

    /// The settings of the section that paragraph `para` is in.
    pub fn section_props_at(&self, para: usize) -> &SectionProps {
        let paras = &self.main.paras;
        paras[para.min(paras.len() - 1)..paras.len() - 1]
            .iter()
            .find(|p| p.mark == Mark::SectionBreak)
            .and_then(|p| p.section.as_deref())
            .unwrap_or(&self.section)
    }

    /// Give the sections from the one holding paragraph `first` to the one
    /// holding `last` the settings `f` makes, as one undoable change.
    pub fn format_sections(
        &mut self,
        first: usize,
        last: usize,
        mut f: impl FnMut(&mut SectionProps),
    ) {
        let ranges = self.sections();
        let (a, b) = (self.section_at(first), self.section_at(last));
        for k in a..=b {
            let end = *ranges[k].end();
            if k + 1 == ranges.len() {
                let mut s = self.section.clone();
                f(&mut s);
                if s != self.section {
                    self.record_section();
                    self.section = s;
                }
                continue;
            }
            let mut p = self.main.paras[end].clone();
            let mut s = p
                .section
                .as_deref()
                .cloned()
                .unwrap_or_else(|| self.section.clone());
            f(&mut s);
            if p.section.as_deref() != Some(&s) {
                p.section = Some(Box::new(s));
                self.splice(StoryId::Main, end, 1, vec![p]);
            }
        }
    }

    /// Replace document-wide settings as one undoable action.
    pub fn set_document_props(
        &mut self,
        label: &'static str,
        props: DocumentProps,
        sel: Selection,
    ) -> bool {
        if self.props == props {
            return false;
        }
        self.commit_open();
        self.begin(label, sel);
        let old = std::mem::replace(&mut self.props, props);
        let (was, now) = (old.text_width(), self.props.text_width());
        self.history.open.as_mut().unwrap().records.push(Record {
            story: StoryId::Main,
            first: 0,
            old: Vec::new(),
            new_len: 0,
            sheet: None,
            section: None,
            props: Some(Box::new(old)),
            summary: None,
            refs: None,
            hf_section: 0,
        });
        self.fit_full_width_tables(was, now);
        self.commit(sel);
        true
    }

    /// Change the document settings as part of the step already open (see
    /// `begin`), so they undo with the rest of it.
    pub fn change_document_props(&mut self, props: DocumentProps) {
        if self.props == props {
            return;
        }
        let old = std::mem::replace(&mut self.props, props);
        if let Some(step) = self.history.open.as_mut() {
            step.records.push(Record {
                story: StoryId::Main,
                first: 0,
                old: Vec::new(),
                new_len: 0,
                sheet: None,
                section: None,
                props: Some(Box::new(old)),
                summary: None,
                refs: None,
                hf_section: 0,
            });
        }
    }

    /// Replace File > Summary Info as one undoable action.
    pub fn set_summary(&mut self, summary: SummaryInfo, sel: Selection) -> bool {
        if self.summary == summary {
            return false;
        }
        self.commit_open();
        self.begin("Summary Info", sel);
        let old = std::mem::replace(&mut self.summary, summary);
        self.history.open.as_mut().unwrap().records.push(Record {
            story: StoryId::Main,
            first: 0,
            old: Vec::new(),
            new_len: 0,
            sheet: None,
            section: None,
            props: None,
            summary: Some(Box::new(old)),
            refs: None,
            hf_section: 0,
        });
        self.commit(sel);
        true
    }

    /// Replace the final section's settings as one undoable action.
    pub fn set_last_section(
        &mut self,
        label: &'static str,
        section: SectionProps,
        sel: Selection,
    ) -> bool {
        if self.section == section {
            return false;
        }
        self.commit_open();
        self.begin(label, sel);
        self.record_section();
        self.section = section;
        self.commit(sel);
        true
    }

    /// ⌘Enter: end the section at `at` with a section break. The section
    /// before it keeps the settings the whole section had. Returns the
    /// start of the new section.
    pub fn insert_section_break(&mut self, at: Position) -> Position {
        let props = self.section_props_at(at.para).clone();
        let mut head = self.main.paras[at.para].clone();
        let tail = head.split_off(at.offset);
        head.mark = Mark::SectionBreak;
        head.section = Some(Box::new(props));
        self.splice(StoryId::Main, at.para, 1, vec![head, tail]);
        // The new section after the break shows the one before's headers
        // and footers (Same As Previous), as in the original.
        self.format_sections(at.para + 1, at.para + 1, |s| s.headers = None);
        Position::new(at.para + 1, 0)
    }
}
