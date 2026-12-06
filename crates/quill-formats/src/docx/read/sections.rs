//! Document and section settings: settings.xml, the core properties,
//! page setup, headers and footers and note settings.

use super::{Reader, twips_or};
use crate::xml::Element;
use quill_core::document::{
    FootnotePosition, PageBorderDisplay, PageBorderLine, PageBorders, SavedView,
};
use quill_core::{PageNumberFormat, SectionProps, SectionStart, StoryId};

fn report_page_format(sect: &Element, report: &mut crate::report::ImportReport) {
    if sect.child("docGrid").is_some_and(|g| {
        matches!(
            g.attr("type"),
            Some("lines" | "linesAndChars" | "snapToChars")
        )
    }) {
        report.note(crate::report::PAGE_GRID);
    }
}

// Enable with controls to add, edit and remove page borders.
const IMPORT_PAGE_BORDERS: bool = false;

fn page_borders(e: &Element, report: &mut crate::report::ImportReport) -> Option<Box<PageBorders>> {
    let e = e.child("pgBorders")?;
    let edges = ["top", "left", "bottom", "right"];
    if !IMPORT_PAGE_BORDERS {
        if edges
            .iter()
            .filter_map(|side| e.child(side))
            .any(|side| !matches!(side.attr("val"), Some("nil" | "none")))
        {
            report.note(crate::report::PAGE_BORDERS);
        }
        return None;
    }
    let sides = edges.map(|name| {
        let side = e.child(name)?;
        let style = side.attr("val").unwrap_or("single");
        if matches!(style, "nil" | "none") {
            return None;
        }
        if !matches!(style, "single" | "thick" | "double" | "dotted" | "dashed") {
            report.note(crate::report::DECORATIVE_PAGE_BORDERS);
        }
        if style.len() > 64 || !style.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        let number = |key: &str, default| {
            side.attr(key)
                .and_then(|v| v.parse().ok())
                .unwrap_or(default)
        };
        Some(PageBorderLine {
            style: style.to_owned(),
            size: number("sz", 4),
            space: number("space", 0),
            color: side
                .attr("color")
                .and_then(quill_core::props::Rgb::from_hex),
            shadow: side
                .attr("shadow")
                .is_some_and(|s| matches!(s, "1" | "true" | "on")),
        })
    });
    Some(Box::new(PageBorders {
        sides,
        display: match e.attr("display") {
            Some("firstPage") => PageBorderDisplay::First,
            Some("notFirstPage") => PageBorderDisplay::ExceptFirst,
            _ => PageBorderDisplay::All,
        },
        from_page_edge: e.attr("offsetFrom") == Some("page"),
        behind_text: e.attr("zOrder") == Some("back"),
    }))
}

/// Page sizes are still document-wide.
pub(super) fn page_setup(sect: &Element) -> [Option<i32>; 2] {
    let size = sect.child("pgSz");
    ["w", "h"].map(|a| size.and_then(|e| e.int(a)))
}

pub(super) fn section_margins(
    e: &Element,
    defaults: quill_core::SectionMargins,
) -> quill_core::SectionMargins {
    let Some(m) = e.child("pgMar") else {
        return defaults;
    };
    quill_core::SectionMargins {
        left: twips_or(m, "left", defaults.left),
        right: twips_or(m, "right", defaults.right),
        top: twips_or(m, "top", defaults.top),
        bottom: twips_or(m, "bottom", defaults.bottom),
        gutter: twips_or(m, "gutter", defaults.gutter),
    }
}

/// Read note placement and numbering from either a section (the standard
/// OOXML location) or settings.xml (accepted for Quill's older output).
pub(super) fn read_note_properties(e: &Element, p: &mut quill_core::DocumentProps) {
    for el in ["footnotePr", "endnotePr"] {
        let Some(pr) = e.child(el) else {
            continue;
        };
        let pos = pr.child("pos").and_then(|x| x.attr("val"));
        let start = pr.child("numStart").and_then(|x| x.int("val"));
        let restart = pr.child("numRestart");
        // Word's settings.xml contains footnotePr/endnotePr elements whose
        // only children identify separator notes. They are not formatting.
        if pos.is_none() && start.is_none() && restart.is_none() {
            continue;
        }
        if let Some(pos) = pos {
            p.footnote_position = match pos {
                "beneathText" => FootnotePosition::BeneathText,
                "sectEnd" => FootnotePosition::EndOfSection,
                "docEnd" => FootnotePosition::EndOfDocument,
                _ => FootnotePosition::BottomOfPage,
            };
        }
        if let Some(n) = start {
            p.footnote_start = n.clamp(1, 32767) as u16;
        }
        p.footnote_restart_each_page = restart.and_then(|x| x.attr("val")) == Some("eachPage");
    }
}

/// A sectPr's header and footer references: the kind and relationship id.
pub(super) fn header_refs(sect: &Element) -> Vec<(StoryId, String)> {
    let mut out = Vec::new();
    for reference in sect.elements() {
        let footer = match reference.name.as_str() {
            "headerReference" => false,
            "footerReference" => true,
            _ => continue,
        };
        let story = match (reference.attr("type"), footer) {
            (Some("first"), false) => StoryId::FirstHeader,
            (Some("first"), true) => StoryId::FirstFooter,
            (Some("even"), false) => StoryId::EvenHeader,
            (Some("even"), true) => StoryId::EvenFooter,
            (_, false) => StoryId::Header,
            (_, true) => StoryId::Footer,
        };
        if let Some(id) = reference.attr("id") {
            out.push((story, id.to_string()));
        }
    }
    out
}

/// A `w:sectPr`'s section settings (the page size and margins are the
/// document's and read separately).
pub(super) fn section_settings(
    e: &Element,
    report: &mut crate::report::ImportReport,
) -> SectionProps {
    report_page_format(e, report);
    let mut s = SectionProps {
        page_borders: page_borders(e, report),
        ..SectionProps::default()
    };
    let sec = &mut s;
    // With no w:type, a section starts on a new page.
    sec.start = match e.child("type").and_then(|t| t.attr("val")) {
        Some("continuous") => SectionStart::NoBreak,
        Some("nextColumn") => SectionStart::NewColumn,
        Some("evenPage") => SectionStart::EvenPage,
        Some("oddPage") => SectionStart::OddPage,
        _ => SectionStart::NewPage,
    };
    if let Some(n) = e.child("pgNumType") {
        sec.page_number_format = match n.attr("fmt") {
            Some("upperRoman") => PageNumberFormat::UpperRoman,
            Some("lowerRoman") => PageNumberFormat::LowerRoman,
            Some("upperLetter") => PageNumberFormat::UpperLetter,
            Some("lowerLetter") => PageNumberFormat::LowerLetter,
            _ => PageNumberFormat::Arabic,
        };
        if let Some(start) = n.attr("start").and_then(|v| v.parse::<u32>().ok()) {
            sec.restart_page_numbers = true;
            sec.page_number_start = start.max(1);
        }
    }
    if let Some(c) = e.child("cols") {
        sec.columns = c
            .attr("num")
            .and_then(|v| v.parse().ok())
            .unwrap_or(1u16)
            .max(1);
        sec.column_spacing = twips_or(c, "space", sec.column_spacing);
    }
    sec.different_first_page = e.child("titlePg").is_some_and(|t| t.on());
    if let Some(l) = e.child("lnNumType")
        && let Some(n) = l.int("countBy").filter(|n| *n > 0)
    {
        sec.line_count_by = n.min(100) as u16;
        sec.line_from_text = l.int("distance");
        sec.line_numbers = match l.attr("restart") {
            Some("newSection") => quill_core::LineNumbering::BySection,
            Some("continuous") => quill_core::LineNumbering::Continuous,
            _ => quill_core::LineNumbering::ByPage,
        };
    }
    if let Some(m) = e.child("pgMar") {
        sec.header_from_top = twips_or(m, "header", sec.header_from_top);
        sec.footer_from_bottom = twips_or(m, "footer", sec.footer_from_bottom);
    }
    // Quill's own settings (quill: namespace; prefixes are dropped on reading).
    if let Some(m) = e.child("marginPageNumbers") {
        sec.margin_page_numbers = true;
        sec.page_number_from_top = twips_or(m, "top", sec.page_number_from_top);
        sec.page_number_from_right = twips_or(m, "right", sec.page_number_from_right);
    }
    s
}

impl Reader<'_, '_> {
    pub(super) fn read_settings(&mut self, e: &Element) {
        self.doc.props.view = match e.child("view").and_then(|v| v.attr("val")) {
            Some("normal") => Some(SavedView::Normal),
            Some("outline") => Some(SavedView::Outline),
            Some("print") => Some(SavedView::PageLayout),
            _ => None,
        };
        if let Some(v) = e.child("defaultTabStop").and_then(|t| t.int("val"))
            && v > 0
        {
            self.doc.props.default_tab = v;
        }
        self.doc.props.even_odd_headers = e.child("evenAndOddHeaders").is_some_and(|x| x.on());
        self.doc.props.mirror_margins = e.child("mirrorMargins").is_some_and(|x| x.on());
        self.doc.props.track_changes = e.child("trackRevisions").is_some_and(|x| x.on());
        read_note_properties(e, &mut self.doc.props);
    }

    pub(super) fn read_core(&mut self, e: &Element) {
        let get = |name: &str| e.child(name).map(|x| x.text()).unwrap_or_default();
        let s = &mut self.doc.summary;
        s.title = get("title");
        s.subject = get("subject");
        s.author = get("creator");
        s.keywords = get("keywords");
        s.version = get("version");
    }

    pub(super) fn read_section(&mut self, e: &Element) {
        self.doc.section = section_settings(e, &mut self.report);
        read_note_properties(e, &mut self.doc.props);
        let p = &mut self.doc.props;
        if let Some(sz) = e.child("pgSz") {
            p.page_width = twips_or(sz, "w", p.page_width);
            p.page_height = twips_or(sz, "h", p.page_height);
            if sz.attr("orient") == Some("landscape") && p.page_width < p.page_height {
                std::mem::swap(&mut p.page_width, &mut p.page_height);
            }
        }
        let m = section_margins(e, p.margins());
        p.top_exact = m.top < 0;
        p.bottom_exact = m.bottom < 0;
        p.margin_top = m.top.saturating_abs();
        p.margin_bottom = m.bottom.saturating_abs();
        p.margin_left = m.left;
        p.margin_right = m.right;
        p.gutter = m.gutter;
    }
}
