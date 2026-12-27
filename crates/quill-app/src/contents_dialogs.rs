//! Insert > Table of Contents, Insert > Index and Section > Line Numbers.
//! Their controls are the original's; the layouts are
//! Quill's own, as these dialogs were not measured.

use quill_base::commands::Cmd;
use quill_base::units;
use quill_core::LineNumbering;
use quill_core::contents::{IndexOptions, TocOptions};
use quill_view::docview::DocView;
use quill_widgets::dialog::Dialog;

// Contents and index share the same range controls and actions. Keep their
// layout together so spacing and keyboard order cannot drift apart.
fn collection_dialog(
    title: &str,
    choices: [(&'static str, &str); 2],
    group: &str,
    page_numbers: bool,
) -> Dialog {
    let mut d = Dialog::new(title, 360.0, 154.0);
    d.text(
        if page_numbers { "Collect:" } else { "Format:" },
        10.0,
        10.0,
    );
    for (i, (id, label)) in choices.into_iter().enumerate() {
        if page_numbers {
            // A table of contents can collect both kinds of line.
            d.check(id, label, 70.0 + 80.0 * i as f32, 10.0, true);
        } else {
            d.radio(id, label, 70.0 + 80.0 * i as f32, 10.0, 1, i == 0);
        }
    }
    if page_numbers {
        d.check("numbers", "Show Page Numbers", 10.0, 36.0, true);
    }
    let y = if page_numbers { 60.0 } else { 40.0 };
    d.group(group, 10.0, y, 250.0, 48.0);
    d.radio("all", "All", 18.0, y + 20.0, 2, true);
    d.radio("range", "From:", 70.0, y + 20.0, 2, false);
    d.field("from", "", 128.0, y + 17.0, 36.0);
    d.text("To:", 174.0, y + 20.0);
    d.field("to", "", 204.0, y + 17.0, 36.0);
    d.action_buttons(&[
        ("cancel", "Cancel", 74.0, false),
        ("ok", "Start", 74.0, true),
    ]);
    d
}

/// Insert > Table of Contents.
pub fn toc() -> Dialog {
    collection_dialog(
        Cmd::InsertToc.title(),
        [("outline", "Headings"), ("entries", "TOC Entries")],
        "Level",
        true,
    )
}

/// Typing a level picks From/To.
pub fn level_changed(d: &mut Dialog, id: &str) {
    if matches!(id, "from" | "to") && !d.field_text(id).is_empty() {
        d.set_on("range", true);
        d.set_on("all", false);
    }
}

pub fn read_toc(d: &Dialog) -> Option<TocOptions> {
    let mut o = TocOptions {
        outline: d.is_on("outline"),
        entries: d.is_on("entries"),
        page_numbers: d.is_on("numbers"),
        ..TocOptions::default()
    };
    // With neither ticked there would be nothing to list.
    if !o.outline && !o.entries {
        o.outline = true;
    }
    if d.radio_on(2) == "range" {
        let n = |id| {
            d.field_text(id)
                .trim()
                .parse::<u8>()
                .ok()
                .filter(|n| (1..=9).contains(n))
        };
        o.from = n("from")?;
        o.to = n("to").unwrap_or(9).max(o.from);
    }
    Some(o)
}

/// Insert > Index.
pub fn index() -> Dialog {
    collection_dialog(
        Cmd::InsertIndex.title(),
        [("nested", "Nested"), ("runin", "Run-in")],
        "Index Characters",
        false,
    )
}

pub fn read_index(d: &Dialog) -> Option<IndexOptions> {
    let mut o = IndexOptions {
        nested: d.radio_on(1) == "nested",
        letters: None,
    };
    if d.radio_on(2) == "range" {
        let c = |id| {
            d.field_text(id)
                .trim()
                .chars()
                .next()
                .filter(char::is_ascii_alphabetic)
        };
        let a = c("from")?;
        o.letters = Some((a, c("to").unwrap_or('z')));
    }
    Some(o)
}

const NUMBERING: [(&str, LineNumbering); 4] = [
    ("Off", LineNumbering::Off),
    ("By Page", LineNumbering::ByPage),
    ("By Section", LineNumbering::BySection),
    ("Continuous", LineNumbering::Continuous),
];

/// Section > Line Numbers….
pub fn line_numbers(view: &DocView) -> Dialog {
    let s = view.current_section();
    let mut d = Dialog::new("Line Numbers", 290.0, 140.0);
    let names: Vec<&str> = NUMBERING.iter().map(|x| x.0).collect();
    let at = NUMBERING
        .iter()
        .position(|x| x.1 == s.line_numbers)
        .unwrap_or(0);
    d.popup("numbering", &names, at, 10.0, 8.0, 124.0);
    d.text("Count By:", 10.0, 44.0);
    d.field("countby", &s.line_count_by.to_string(), 96.0, 41.0, 60.0);
    d.text("From Text:", 10.0, 72.0);
    let from = s.line_from_text.map_or("Auto".to_string(), units::length);
    d.field("from", &from, 96.0, 69.0, 60.0);
    d.action_buttons(&[("cancel", "Cancel", 74.0, false), ("ok", "OK", 74.0, true)]);
    d
}

/// OK in Line Numbers: the settings go to the selected sections.
pub fn apply_line_numbers(d: &Dialog, view: &mut DocView) -> bool {
    let numbering = NUMBERING[d.selected("numbering").min(3)].1;
    let Some(count) = d
        .field_text("countby")
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|n| *n >= 1)
    else {
        return false;
    };
    let old = view.current_section().clone();
    let from = match d.field_text("from").trim() {
        f if f.is_empty() || f.eq_ignore_ascii_case("auto") => None,
        f => match units::parse_length_from(f, old.line_from_text.unwrap_or(0)) {
            Some(t) => Some(t.max(0)),
            None => return false,
        },
    };
    view.format_sections(|s| {
        if numbering != old.line_numbers {
            s.line_numbers = numbering;
        }
        if count != old.line_count_by {
            s.line_count_by = count;
        }
        if from != old.line_from_text {
            s.line_from_text = from;
        }
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_core::para::{Mark, Paragraph};
    use quill_core::{Document, Position, Selection};

    #[test]
    fn line_numbers_preserve_rounded_lengths_and_unedited_sections() {
        let mut doc = Document::new();
        doc.section.line_from_text = Some(240);
        doc.main.paras[0].mark = Mark::SectionBreak;
        let mut first = doc.section.clone();
        first.line_from_text = Some(425);
        doc.main.paras[0].section = Some(Box::new(first));
        doc.main
            .paras
            .push(Paragraph::new(Default::default(), Default::default()));
        let mut view = DocView::new(doc, "Lines".into());
        view.sel = Selection::new(Position::new(0, 0), Position::new(1, 0));
        let mut d = line_numbers(&view);
        assert!(apply_line_numbers(&d, &mut view));
        assert_eq!(view.doc.section_props_at(0).line_from_text, Some(425));
        assert_eq!(view.doc.section_props_at(1).line_from_text, Some(240));
        assert!(!view.doc.is_modified());
        d.set_field("countby", "5");
        assert!(apply_line_numbers(&d, &mut view));
        for para in [0, 1] {
            assert_eq!(view.doc.section_props_at(para).line_count_by, 5);
        }
        assert_eq!(view.doc.section_props_at(1).line_from_text, Some(240));
        d.set_field("from", "0.5 in");
        assert!(apply_line_numbers(&d, &mut view));
        for para in [0, 1] {
            assert_eq!(view.doc.section_props_at(para).line_from_text, Some(720));
        }
    }
}
