//! Format > Document and Format > Section. Layouts measured from the original.

use quill_base::commands::Cmd;
use quill_base::units;
use quill_core::document::FootnotePosition;
use quill_core::{DocumentProps, PageNumberFormat, SectionProps, SectionStart};
use quill_view::docview::DocView;
use quill_widgets::dialog::Dialog;

const FOOTNOTE_POSITIONS: [(&str, FootnotePosition); 4] = [
    ("Bottom of Page", FootnotePosition::BottomOfPage),
    ("Beneath Text", FootnotePosition::BeneathText),
    ("End of Section", FootnotePosition::EndOfSection),
    ("End of Document", FootnotePosition::EndOfDocument),
];

pub fn document(view: &DocView) -> Dialog {
    let p = &view.doc.props;
    // Everything below the paper row sits 30 points lower than it did.
    let dy = 30.0;
    let mut d = Dialog::new(Cmd::DocumentDialog.title(), 501.0, 212.0 + dy);
    let at_paper = paper_row(&paper_choices(false), p.page_width, p.page_height);
    let names: Vec<String> = paper_choices(offers_manage())
        .into_iter()
        .map(|x| x.0)
        .collect();
    d.text("Paper:", 15.0, 14.0);
    d.popup_owned("paper", names, at_paper, 70.0, 10.0, 170.0);
    custom_size_fields(&mut d, 250.0, 10.0, p);
    d.group("Margins", 10.0, 7.0 + dy, 359.0, 87.0);
    d.text_as("left_label", "", 15.0, 25.0 + dy);
    d.field("left", &units::length(p.margin_left), 70.0, 22.0 + dy, 69.0);
    d.text_as("right_label", "", 15.0, 50.0 + dy);
    d.field(
        "right",
        &units::length(p.margin_right),
        70.0,
        47.0 + dy,
        69.0,
    );
    // Only shown with facing pages, where the gutter is part of the layout.
    d.text_as("gutter_label", "Gutter:", 15.0, 73.0 + dy);
    d.field("gutter", &units::length(p.gutter), 70.0, 70.0 + dy, 69.0);
    let rules = ["At Least", "Exactly"];
    d.text("Top:", 151.0, 25.0 + dy);
    d.field("top", &units::length(p.margin_top), 208.0, 22.0 + dy, 69.0);
    d.popup(
        "top_rule",
        &rules,
        p.top_exact as usize,
        283.0,
        22.0 + dy,
        79.0,
    );
    d.text("Bottom:", 151.0, 50.0 + dy);
    d.field(
        "bottom",
        &units::length(p.margin_bottom),
        208.0,
        47.0 + dy,
        69.0,
    );
    d.popup(
        "bottom_rule",
        &rules,
        p.bottom_exact as usize,
        283.0,
        47.0 + dy,
        79.0,
    );
    d.check("mirror", "Facing Pages", 153.0, 72.0 + dy, p.mirror_margins);
    // Where the margins are kept while Facing Pages is off, so that turning
    // it on again brings them back. Empty until it is turned off here.
    for id in ["mem_left", "mem_right", "mem_gutter"] {
        d.text_as(id, "", 0.0, 0.0);
        d.set_hidden(id, true);
    }
    d.tab_in_order = true;
    mirror_changed(&mut d);

    d.group("Footnotes", 10.0, 97.0 + dy, 218.0, 78.0);
    d.text("Position:", 15.0, 115.0 + dy);
    let names: Vec<&str> = FOOTNOTE_POSITIONS.iter().map(|f| f.0).collect();
    let at = FOOTNOTE_POSITIONS
        .iter()
        .position(|f| f.1 == p.footnote_position)
        .unwrap_or(0);
    d.popup("fn_pos", &names, at, 78.0, 112.0 + dy, 144.0);
    d.radio(
        "fn_restart",
        "Restart Each Page",
        17.0,
        133.0 + dy,
        1,
        p.footnote_restart_each_page,
    );
    d.radio(
        "fn_from",
        "Number From:",
        17.0,
        153.0 + dy,
        1,
        !p.footnote_restart_each_page,
    );
    d.field(
        "fn_start",
        &p.footnote_start.to_string(),
        127.0,
        150.0 + dy,
        58.0,
    );

    d.check(
        "evenodd",
        "Even/Odd Headers",
        237.0,
        105.0 + dy,
        p.even_odd_headers,
    );
    d.text("Default Tab Stops:", 237.0, 126.0 + dy);
    d.field(
        "deftab",
        &units::length(p.default_tab),
        358.0,
        124.0 + dy,
        67.0,
    );

    d.button("usedefault", "Use as Default", 382.0, 16.0, 101.0, false);
    d.action_buttons(&[("cancel", "Cancel", 82.0, false), ("ok", "OK", 82.0, true)]);
    d.focus("left");
    d
}

/// The settings the Document dialog shows, or None if a field is not a
/// valid measurement.
fn read_document(d: &Dialog, base: &DocumentProps) -> Option<DocumentProps> {
    let mut p = base.clone();
    let len = |id, old| units::parse_length_from(&d.field_text(id), old);
    // With Facing Pages unticked here, the margin fields show the equal
    // margins, which the shown text only rounds; the exact ones are worked
    // out again from the facing margins that were remembered.
    let (old_left, old_right) = match remembered(d, base) {
        Some((l, r, g)) if !d.is_on("mirror") => equal_margins(l, r, g),
        _ => (base.margin_left, base.margin_right),
    };
    p.margin_left = len("left", old_left)?;
    p.margin_right = len("right", old_right)?;
    p.margin_top = len("top", base.margin_top)?.max(0);
    p.margin_bottom = len("bottom", base.margin_bottom)?.max(0);
    if d.is_on("mirror") {
        p.gutter = len("gutter", base.gutter)?.max(0);
        p.mirror_margins = true;
    } else {
        // Unticking Facing Pages already showed the equal margins, with the
        // gutter folded in (see `mirror_toggled`), so they are taken as shown.
        p.gutter = 0;
        p.mirror_margins = false;
    }
    // Only a changed paper size is applied, and a standard size keeps the
    // orientation the document has. Margins that no longer fit the paper are
    // brought in, as File > Page Setup does.
    let (w, h) = read_paper(d, base, None)?;
    if (w - base.page_width).abs() >= 20 || (h - base.page_height).abs() >= 20 {
        (p.page_width, p.page_height) = (w, h);
        p.keep_in_bounds();
    }
    p.top_exact = d.selected("top_rule") == 1;
    p.bottom_exact = d.selected("bottom_rule") == 1;
    p.footnote_position = FOOTNOTE_POSITIONS[d.selected("fn_pos").min(3)].1;
    p.footnote_restart_each_page = d.is_on("fn_restart");
    p.footnote_start = d
        .field_text("fn_start")
        .trim()
        .parse()
        .ok()
        .filter(|&n| n > 0)?;
    p.even_odd_headers = d.is_on("evenodd");
    p.default_tab = len("deftab", base.default_tab)?;
    // Text needs some room between the margins.
    if p.default_tab <= 0 || p.text_width() < 720 {
        return None;
    }
    Some(p)
}

/// Mirror Even/Odd changes which edges the two fields name.
pub fn mirror_changed(d: &mut Dialog) {
    let (left, right) = if d.is_on("mirror") {
        ("Inside:", "Outside:")
    } else {
        ("Left:", "Right:")
    };
    d.set_label("left_label", left);
    d.set_label("right_label", right);
    let on = d.is_on("mirror");
    d.set_hidden("gutter_label", !on);
    d.set_hidden("gutter", !on);
}

/// Left and right margins that are equal and add up to the same total.
/// An odd twip goes to the left, as in `DocumentProps::set_facing_pages`.
fn equal_margins(left: i32, right: i32, gutter: i32) -> (i32, i32) {
    let total = left.saturating_add(right).saturating_add(gutter);
    (total - total / 2, total / 2)
}

/// The facing margins kept when Facing Pages was unticked, if it was.
fn remembered(d: &Dialog, base: &DocumentProps) -> Option<(i32, i32, i32)> {
    if d.item_label("mem_left").is_empty() {
        return None;
    }
    let len = |id, old| units::parse_length_from(d.item_label(id), old);
    Some((
        len("mem_left", base.margin_left)?,
        len("mem_right", base.margin_right)?,
        len("mem_gutter", base.gutter)?,
    ))
}

/// Facing Pages was ticked or unticked in the Document dialog. Unticking
/// shows the equal margins the document would get (the same total, so the
/// text keeps its width) and remembers the facing margins; ticking again puts
/// them back.
pub fn mirror_toggled(d: &mut Dialog, base: &DocumentProps) {
    if d.is_on("mirror") {
        if !d.item_label("mem_left").is_empty() {
            for (field, mem) in [
                ("left", "mem_left"),
                ("right", "mem_right"),
                ("gutter", "mem_gutter"),
            ] {
                let text = d.item_label(mem).to_string();
                d.set_field(field, &text);
                d.set_label(mem, "");
            }
        }
    } else if d.item_label("mem_left").is_empty() {
        let len = |id, old| units::parse_length_from(&d.field_text(id), old);
        if let (Some(l), Some(r), Some(g)) = (
            len("left", base.margin_left),
            len("right", base.margin_right),
            len("gutter", base.gutter),
        ) {
            for (mem, field) in [
                ("mem_left", "left"),
                ("mem_right", "right"),
                ("mem_gutter", "gutter"),
            ] {
                let text = d.field_text(field);
                d.set_label(mem, &text);
            }
            let (left, right) = equal_margins(l, r, g);
            d.set_field("left", &units::length(left));
            d.set_field("right", &units::length(right));
            d.set_field("gutter", &units::length(0));
        }
    }
    mirror_changed(d);
}

/// OK in the Document dialog. False (nothing changed) if a field is bad.
pub fn apply_document(d: &Dialog, view: &mut DocView) -> bool {
    let Some(p) = read_document(d, &view.doc.props) else {
        return false;
    };
    view.set_document_props(Cmd::DocumentDialog.title(), p);
    true
}

/// The Document dialog's settings, for Use as Default.
pub fn document_defaults(d: &Dialog, view: &DocView) -> Option<DocumentProps> {
    read_document(d, &view.doc.props)
}

/// Built-in paper sizes in twips, portrait. Used when the computer offers
/// none of its own.
pub(crate) const PAPERS: [(&str, i32, i32); 6] = [
    ("US Letter", 12240, 15840),
    ("US Legal", 12240, 20160),
    ("A4 Letter", 11906, 16838),
    ("A5 Letter", 8391, 11906),
    ("B5 Letter", 9979, 14175),
    ("Tabloid", 15840, 24480),
];

/// The standard paper sizes: the computer's, or the built-in ones.
pub(crate) fn standard_papers() -> Vec<(String, i32, i32)> {
    let v = crate::system_paper::system_papers();
    if !v.is_empty() {
        return v;
    }
    PAPERS
        .iter()
        .map(|(n, w, h)| (n.to_string(), *w, *h))
        .collect()
}

/// The paper choices: the standard sizes, then the custom ones defined in
/// the system, then "Custom" (no size of its own; the Width and Height
/// fields hold it). `manage` adds a last row, "Manage Custom Sizes…", which
/// is not a size.
pub(crate) fn paper_choices(manage: bool) -> Vec<(String, i32, i32)> {
    let mut v = standard_papers();
    v.extend(crate::system_paper::custom_papers());
    v.push(("Custom".to_string(), 0, 0));
    if manage {
        v.push((MANAGE.to_string(), 0, 0));
    }
    v
}

/// The Document dialog's pop-up row that opens the system's custom size
/// manager (the Mac's Page Setup panel), if this system has one.
pub(crate) const MANAGE: &str = "Manage Custom Sizes\u{2026}";

/// Whether the Document dialog offers `MANAGE`.
pub(crate) fn offers_manage() -> bool {
    cfg!(all(target_os = "macos", not(test)))
}

/// The pop-up row of Custom.
fn custom_row() -> usize {
    paper_choices(false).len() - 1
}

fn same_paper(x: &(String, i32, i32), w: i32, h: i32) -> bool {
    (x.1 - w).abs() < 20 && (x.2 - h).abs() < 20
}

/// The row of `list` (made without `manage`) that matches a page size, in
/// either orientation, or the Custom row (the last) if none does.
pub(crate) fn paper_row(list: &[(String, i32, i32)], width: i32, height: i32) -> usize {
    let (w, h) = (width.min(height), width.max(height));
    list[..list.len() - 1]
        .iter()
        .position(|x| same_paper(x, w, h))
        .unwrap_or(list.len() - 1)
}

/// True if the Document dialog's paper pop-up is on the manage row.
pub(crate) fn manage_picked(d: &Dialog) -> bool {
    offers_manage() && d.selected("paper") > custom_row()
}

/// Width and height fields next to the paper pop-up. They show the size of
/// the paper picked, and typing in them picks Custom (see `paper_changed`).
pub(crate) fn custom_size_fields(d: &mut Dialog, x: f32, y: f32, p: &DocumentProps) {
    d.field("paper_w", &units::length(p.page_width), x, y, 48.0);
    d.text_as("paper_x", "x", x + 52.0, y + 3.0);
    d.field("paper_h", &units::length(p.page_height), x + 64.0, y, 48.0);
}

/// The paper pop-up or a size field (`id`) changed. A new paper fills the
/// fields with its size, turned to `wide` if the page is wide. Typing a size
/// picks the listed paper of that size, or Custom.
pub(crate) fn paper_changed(
    d: &mut Dialog,
    id: &str,
    wide: bool,
    unit: quill_base::settings::Unit,
) {
    let list = paper_choices(false);
    let custom = list.len() - 1;
    let oriented = |x: &(String, i32, i32)| if wide { (x.2, x.1) } else { (x.1, x.2) };
    if id == "paper" {
        if let Some(x) = list[..custom].get(d.selected("paper")) {
            let (w, h) = oriented(x);
            d.set_field("paper_w", &units::length_in(unit, w));
            d.set_field("paper_h", &units::length_in(unit, h));
        }
        return;
    }
    let row = match (
        units::parse(&d.field_text("paper_w"), unit.abbrev()),
        units::parse(&d.field_text("paper_h"), unit.abbrev()),
    ) {
        (Some(w), Some(h)) => list[..custom]
            .iter()
            .position(|x| {
                let (pw, ph) = oriented(x);
                (pw - w).abs() < 20 && (ph - h).abs() < 20
            })
            .unwrap_or(custom),
        _ => custom,
    };
    d.set_selected("paper", row);
}

/// The default paper picked in Preferences, in the orientation `base` has.
pub(crate) fn read_default_paper(d: &Dialog, base: &DocumentProps) -> Option<(i32, i32)> {
    read_paper(d, base, Some(base.page_width > base.page_height))
}

/// The page size the paper row asks for, as (width, height). `wide` is the
/// orientation for a standard size; None keeps the page's own. A Custom size
/// is read as typed (turned to `wide` if given). None if a field is bad or
/// out of range.
fn read_paper(d: &Dialog, base: &DocumentProps, wide: Option<bool>) -> Option<(i32, i32)> {
    use quill_core::limits::{MAX_LENGTH, MIN_PAGE};
    let list = paper_choices(false);
    let at = d.selected("paper");
    let wide_now = base.page_width > base.page_height;
    // The manage row is not a size: the page stays as it is.
    if at > custom_row() {
        return Some((base.page_width, base.page_height));
    }
    if at == custom_row() {
        let w = units::parse_length_from(&d.field_text("paper_w"), base.page_width)?;
        let h = units::parse_length_from(&d.field_text("paper_h"), base.page_height)?;
        if !(MIN_PAGE..=MAX_LENGTH).contains(&w) || !(MIN_PAGE..=MAX_LENGTH).contains(&h) {
            return None;
        }
        return Some(match wide {
            Some(true) => (w.max(h), w.min(h)),
            Some(false) => (w.min(h), w.max(h)),
            None => (w, h),
        });
    }
    let &(_, w, h) = list.get(at)?;
    Some(if wide.unwrap_or(wide_now) {
        (h, w)
    } else {
        (w, h)
    })
}

/// File > Page Setup: paper size and orientation. (The original showed the
/// printer driver's dialog here, with its own Document… button added.)
pub fn page_setup(view: &DocView) -> Dialog {
    let p = &view.doc.props;
    let list = paper_choices(false);
    let at = paper_row(&list, p.page_width, p.page_height);
    let mut d = Dialog::new(Cmd::PageSetup.title(), 422.0, 146.0);
    d.text("Paper:", 12.0, 13.0);
    d.popup_owned(
        "paper",
        list.into_iter().map(|x| x.0).collect(),
        at,
        100.0,
        10.0,
        170.0,
    );
    custom_size_fields(&mut d, 278.0, 10.0, p);
    d.text("Orientation:", 12.0, 45.0);
    let wide = p.page_width > p.page_height;
    d.radio("tall", "Tall", 100.0, 45.0, 1, !wide);
    d.radio("wide", "Wide", 170.0, 45.0, 1, wide);
    d.button(
        "document",
        Cmd::DocumentDialog.name(),
        12.0,
        80.0,
        120.0,
        false,
    );
    d.action_buttons(&[("cancel", "Cancel", 70.0, false), ("ok", "OK", 70.0, true)]);
    d
}

/// OK in Page Setup. False (nothing changed) if a custom size is bad.
pub fn apply_page_setup(d: &Dialog, view: &mut DocView) -> bool {
    let Some((w, h)) = read_paper(d, &view.doc.props, Some(d.is_on("wide"))) else {
        return false;
    };
    set_paper_size(view, w, h);
    true
}

/// Apply paper dimensions picked in either Page Setup panel.
pub(crate) fn set_paper_size(view: &mut DocView, width: i32, height: i32) {
    view.edit_document_props(Cmd::PageSetup.title(), |p| {
        if (p.page_width, p.page_height) != (width, height) {
            p.page_width = width;
            p.page_height = height;
            // Margins set for a larger paper shrink to fit this one.
            p.keep_in_bounds();
        }
    });
}

/// What File > Print was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrintJob {
    pub copies: u32,
    /// First and last page, counting from 1; None for all of them.
    pub pages: Option<(usize, usize)>,
    /// Save a PDF file instead of printing.
    pub pdf: bool,
}

/// File > Print (⌘P). The original added its options to the printer driver's
/// dialog; this is Quill's own, with a Save as PDF… button.
#[cfg(any(test, target_os = "linux"))]
pub fn print() -> Dialog {
    let mut d = Dialog::new(Cmd::Print.title(), 400.0, 156.0);
    d.text("Copies:", 12.0, 12.0);
    d.field("copies", "1", 80.0, 10.0, 40.0);
    d.text("Pages:", 12.0, 44.0);
    d.radio("all", "All", 80.0, 44.0, 1, true);
    d.radio("range", "From:", 130.0, 44.0, 1, false);
    d.field("from", "", 196.0, 42.0, 34.0);
    d.text("To:", 238.0, 44.0);
    d.field("to", "", 264.0, 42.0, 34.0);
    d.action_buttons(&[
        ("savepdf", Cmd::SavePdf.name(), 118.0, false),
        ("cancel", "Cancel", 72.0, false),
        ("ok", "Print", 72.0, true),
    ]);
    d.focus("copies");
    d
}

/// The job the Print dialog describes, or None if a field is not a number.
#[cfg(any(test, target_os = "linux"))]
pub fn print_job(d: &Dialog, pdf: bool) -> Option<PrintJob> {
    let copies: u32 = d.field_text("copies").trim().parse().ok()?;
    let pages = if d.is_on("range") {
        let from: usize = d.field_text("from").trim().parse().unwrap_or(1);
        let to: usize = d.field_text("to").trim().parse().unwrap_or(usize::MAX);
        Some((from.max(1), to.max(from.max(1))))
    } else {
        None
    };
    Some(PrintJob {
        copies: copies.clamp(1, 999),
        pages,
        pdf,
    })
}

/// Typing in From or To picks the range button, as on the Mac.
#[cfg(any(test, target_os = "linux"))]
pub fn print_changed(d: &mut Dialog, id: &str) {
    if id == "from" || id == "to" {
        d.set_on("all", false);
        d.set_on("range", true);
    }
}

const STARTS: [(&str, SectionStart); 5] = [
    ("No Break", SectionStart::NoBreak),
    ("New Column", SectionStart::NewColumn),
    ("New Page", SectionStart::NewPage),
    ("Even Page", SectionStart::EvenPage),
    ("Odd Page", SectionStart::OddPage),
];

const FORMATS: [(&str, PageNumberFormat); 5] = [
    ("1 2 3", PageNumberFormat::Arabic),
    ("I II III", PageNumberFormat::UpperRoman),
    ("i ii iii", PageNumberFormat::LowerRoman),
    ("A B C", PageNumberFormat::UpperLetter),
    ("a b c", PageNumberFormat::LowerLetter),
];

/// How many columns each preset radio button stands for.
const COLUMN_PRESETS: [(&str, u16); 3] = [("one", 1), ("two", 2), ("three", 3)];

/// Format > Columns: the number of columns and the space between them, for
/// the whole document or from the section the insertion point is in to the
/// end. That choice is open only when the document has a section break.
pub fn columns(view: &DocView) -> Dialog {
    let s = view.current_section();
    let sections = view.doc.sections().len() > 1;
    let mut d = Dialog::new(Cmd::ColumnsDialog.title(), 336.0, 212.0);
    d.group("Presets", 9.0, 4.0, 318.0, 52.0);
    d.radio("one", "One", 15.0, 26.0, 1, false);
    d.radio("two", "Two", 125.0, 26.0, 1, false);
    d.radio("three", "Three", 235.0, 26.0, 1, false);
    d.text("Number of columns:", 11.0, 72.0);
    d.field("columns", &s.columns.to_string(), 141.0, 69.0, 51.0);
    d.text("Spacing:", 11.0, 97.0);
    d.field(
        "spacing",
        &units::length(s.column_spacing),
        141.0,
        94.0,
        61.0,
    );
    d.group("Apply To", 9.0, 124.0, 318.0, 52.0);
    d.radio("whole", "Whole Document", 15.0, 146.0, 2, !sections);
    d.radio("section", "This Section Forward", 175.0, 146.0, 2, sections);
    d.enable("section", sections);
    d.action_buttons(&[("cancel", "Cancel", 64.0, false), ("ok", "OK", 64.0, true)]);
    columns_changed(&mut d, "");
    d.focus("columns");
    d
}

/// A preset sets the number, and the number lights the preset it matches
/// (none for four or more columns).
pub fn columns_changed(d: &mut Dialog, id: &str) {
    if let Some(&(_, n)) = COLUMN_PRESETS.iter().find(|p| p.0 == id) {
        d.set_field("columns", &n.to_string());
    }
    let n: Option<u16> = d.field_text("columns").trim().parse().ok();
    for &(preset, count) in &COLUMN_PRESETS {
        d.set_on(preset, n == Some(count));
    }
}

/// Why OK in the Columns dialog did nothing, when a field is bad.
pub fn columns_refusal(d: &Dialog) -> Option<String> {
    let max = quill_core::limits::MAX_COLUMNS;
    let count: Option<u16> = d.field_text("columns").trim().parse().ok();
    if !count.is_some_and(|n| (1..=max).contains(&n)) {
        return Some(format!(
            "The number of columns must be a whole number from 1 to {max}."
        ));
    }
    match units::parse_length_from(&d.field_text("spacing"), 0) {
        None => Some("The spacing must be a measurement, such as 0.5 in.".to_owned()),
        // What the file keeps and Open accepts: more would come back smaller.
        Some(s) if s.abs() > quill_core::limits::MAX_LENGTH => Some(format!(
            "The spacing can be at most {} inches.",
            quill_core::limits::MAX_LENGTH / 1440
        )),
        Some(_) => None,
    }
}

/// OK in the Columns dialog. False if a field is bad. Only what the person
/// changed goes to the sections, so sections that differ keep their other
/// column settings.
pub fn apply_columns(d: &Dialog, view: &mut DocView) -> bool {
    let base = view.current_section().clone();
    let Some(n) = d
        .field_text("columns")
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|n| (1..=quill_core::limits::MAX_COLUMNS).contains(n))
    else {
        return false;
    };
    let Some(spacing) = units::parse_length_from(&d.field_text("spacing"), base.column_spacing)
    else {
        return false;
    };
    if spacing > quill_core::limits::MAX_LENGTH {
        return false;
    }
    let spacing = spacing.max(0);
    let change = |p: &mut SectionProps| {
        if n != base.columns {
            p.columns = n;
        }
        if spacing != base.column_spacing {
            p.column_spacing = spacing;
        }
    };
    if d.radio_on(2) == "whole" {
        view.format_all_sections(change);
    } else {
        view.format_sections_forward(change);
    }
    true
}

pub fn section(view: &DocView) -> Dialog {
    let s = view.current_section();
    let mut d = Dialog::new(Cmd::SectionDialog.title(), 492.0, 321.0);
    d.text("Start:", 11.0, 8.0);
    let names: Vec<&str> = STARTS.iter().map(|x| x.0).collect();
    let at = STARTS.iter().position(|x| x.1 == s.start).unwrap_or(0);
    d.popup("start", &names, at, 52.0, 6.0, 124.0);

    d.group("Columns", 10.0, 30.0, 169.0, 62.0);
    d.text("Number:", 15.0, 43.0);
    d.field("columns", &s.columns.to_string(), 111.0, 40.0, 61.0);
    d.text("Spacing:", 15.0, 68.0);
    d.field(
        "spacing",
        &units::length(s.column_spacing),
        111.0,
        65.0,
        61.0,
    );

    d.group("Header/Footer", 10.0, 97.0, 169.0, 78.0);
    d.text("From Top:", 15.0, 111.0);
    d.field(
        "hdr_top",
        &units::length(s.header_from_top),
        111.0,
        108.0,
        61.0,
    );
    d.text("From Bottom:", 15.0, 137.0);
    d.field(
        "ftr_bottom",
        &units::length(s.footer_from_bottom),
        111.0,
        134.0,
        61.0,
    );
    d.check(
        "firstpage",
        "Different First Page",
        15.0,
        157.0,
        s.different_first_page,
    );

    d.group("Page Numbers", 185.0, 30.0, 170.0, 131.0);
    d.text("Format:", 194.0, 47.0);
    let names: Vec<&str> = FORMATS.iter().map(|x| x.0).collect();
    let at = FORMATS
        .iter()
        .position(|x| x.1 == s.page_number_format)
        .unwrap_or(0);
    d.popup("format", &names, at, 265.0, 45.0, 80.0);
    d.check(
        "restart",
        &format!("Restart at {}", s.page_number_start),
        192.0,
        70.0,
        s.restart_page_numbers,
    );
    d.check(
        "margin_numbers",
        "Margin Page Numbers",
        192.0,
        87.0,
        s.margin_page_numbers,
    );
    d.text_as("pn_top_label", "From Top:", 194.0, 111.0);
    d.field(
        "pn_top",
        &units::length(s.page_number_from_top),
        278.0,
        108.0,
        70.0,
    );
    d.text_as("pn_right_label", "From Right:", 194.0, 137.0);
    d.field(
        "pn_right",
        &units::length(s.page_number_from_right),
        278.0,
        134.0,
        70.0,
    );
    margin_numbers_changed(&mut d);

    let m = s.effective_margins(&view.doc.props);
    d.group("Margins", 10.0, 180.0, 467.0, 95.0);
    d.check(
        "section_margins",
        "Use section margins",
        17.0,
        193.0,
        s.margins.is_some(),
    );
    let labels = if view.doc.props.mirror_margins {
        ["Inside:", "Outside:"]
    } else {
        ["Left:", "Right:"]
    };
    for (id, label, value, x, y) in [
        ("section_left", labels[0], m.left, 17.0, 218.0),
        ("section_right", labels[1], m.right, 17.0, 245.0),
        ("section_top", "Top:", m.top.saturating_abs(), 165.0, 218.0),
        (
            "section_bottom",
            "Bottom:",
            m.bottom.saturating_abs(),
            165.0,
            245.0,
        ),
        ("section_gutter", "Gutter:", m.gutter, 343.0, 218.0),
    ] {
        d.text(label, x, y + 3.0);
        d.field(id, &units::length(value), x + 59.0, y, 65.0);
    }
    d.check("section_top_exact", "Exact", 292.0, 221.0, m.top < 0);
    d.check("section_bottom_exact", "Exact", 292.0, 248.0, m.bottom < 0);
    section_margins_changed(&mut d);

    d.button("usedefault", "Use as Default", 367.0, 40.0, 110.0, false);
    d.button("linenumbers", "Line Numbers…", 367.0, 142.0, 110.0, false);
    d.action_buttons(&[
        ("cancel", "Cancel", 90.0, false),
        ("apply", "Apply", 90.0, false),
        ("ok", "OK", 90.0, true),
    ]);
    d.focus("columns");
    d
}

/// From Top and From Right only apply to margin page numbers.
pub fn margin_numbers_changed(d: &mut Dialog) {
    let on = d.is_on("margin_numbers");
    for id in ["pn_top_label", "pn_top", "pn_right_label", "pn_right"] {
        d.enable(id, on);
    }
}

pub fn section_margins_changed(d: &mut Dialog) {
    let on = d.is_on("section_margins");
    for id in [
        "section_left",
        "section_right",
        "section_top",
        "section_bottom",
        "section_gutter",
        "section_top_exact",
        "section_bottom_exact",
    ] {
        d.enable(id, on);
    }
}

fn read_section_margins(
    d: &Dialog,
    base: &SectionProps,
    doc: &DocumentProps,
) -> Option<Option<quill_core::SectionMargins>> {
    if !d.is_on("section_margins") {
        return Some(None);
    }
    let old = base.effective_margins(doc);
    let len = |id, old| units::parse_length_from(&d.field_text(id), old);
    let vertical = |id, check, old: i32| {
        let value = len(id, old.saturating_abs())?;
        (value >= 0).then_some(if d.is_on(check) { -value } else { value })
    };
    let m = quill_core::SectionMargins {
        left: len("section_left", old.left)?,
        right: len("section_right", old.right)?,
        top: vertical("section_top", "section_top_exact", old.top)?,
        bottom: vertical("section_bottom", "section_bottom_exact", old.bottom)?,
        gutter: len("section_gutter", old.gutter)?,
    };
    let mut checked = SectionProps {
        margins: Some(m),
        ..SectionProps::default()
    };
    checked.keep_in_bounds();
    (checked.margins == Some(m)
        && m.text_width(doc.page_width) >= 720
        && doc.page_height as i64 - i64::from(m.top).abs() - i64::from(m.bottom).abs() >= 720)
        .then_some(Some(m))
}

fn read_section(d: &Dialog, base: &SectionProps) -> Option<SectionProps> {
    let mut s = base.clone();
    let len = |id, old| units::parse_length_from(&d.field_text(id), old);
    s.start = STARTS[d.selected("start").min(4)].1;
    s.columns = d.field_text("columns").trim().parse().ok()?;
    if !(1..=quill_core::limits::MAX_COLUMNS).contains(&s.columns) {
        return None;
    }
    s.column_spacing = len("spacing", base.column_spacing)?.max(0);
    s.header_from_top = len("hdr_top", base.header_from_top)?.max(0);
    s.footer_from_bottom = len("ftr_bottom", base.footer_from_bottom)?.max(0);
    s.different_first_page = d.is_on("firstpage");
    s.page_number_format = FORMATS[d.selected("format").min(4)].1;
    s.restart_page_numbers = d.is_on("restart");
    s.margin_page_numbers = d.is_on("margin_numbers");
    if s.margin_page_numbers {
        s.page_number_from_top = len("pn_top", base.page_number_from_top)?.max(0);
        s.page_number_from_right = len("pn_right", base.page_number_from_right)?.max(0);
    }
    Some(s)
}

/// OK or Apply in the Section dialog.
pub fn apply_section(d: &Dialog, view: &mut DocView) -> bool {
    let base = view.current_section().clone();
    let Some(mut s) = read_section(d, &base) else {
        return false;
    };
    let Some(margins) = read_section_margins(d, &base, &view.doc.props) else {
        return false;
    };
    s.margins = margins;
    // Only what was changed goes to every selected section, so sections
    // that differ keep their other settings.
    view.format_sections(|p| {
        macro_rules! take {
            ($($f:ident),*) => {$(
                if s.$f != base.$f {
                    p.$f = s.$f.clone();
                }
            )*};
        }
        take!(
            start,
            columns,
            column_spacing,
            margins,
            header_from_top,
            footer_from_bottom,
            different_first_page,
            page_number_format,
            restart_page_numbers,
            margin_page_numbers,
            page_number_from_top,
            page_number_from_right
        );
    });
    true
}

pub fn section_defaults(d: &Dialog, view: &DocView) -> Option<SectionProps> {
    let mut section = read_section(d, view.current_section())?;
    section.margins = None;
    Some(section)
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_base::commands::Cmd;
    use quill_core::{Document, Position, Selection};
    use quill_view::docview::Clipboard;

    fn view() -> DocView {
        DocView::new(Document::new(), "Test".into())
    }

    #[test]
    fn mirrored_margin_fields_change_labels_without_changing_values() {
        let mut view = DocView::new(quill_core::Document::new(), String::new());
        view.doc.props.margin_left = 2160;
        view.doc.props.margin_right = 1440;
        view.doc.props.gutter = 360;
        let mut dialog = document(&view);
        assert_eq!(dialog.item_label("left_label"), "Left:");
        assert_eq!(dialog.item_label("right_label"), "Right:");
        dialog.set_on("mirror", true);
        mirror_toggled(&mut dialog, &view.doc.props);
        assert_eq!(dialog.item_label("left_label"), "Inside:");
        assert_eq!(dialog.item_label("right_label"), "Outside:");
        let props = read_document(&dialog, &view.doc.props).unwrap();
        assert_eq!(props.page_margins(0), (2520, 1440));
        assert_eq!(props.page_margins(1), (1440, 2520));
        dialog.set_on("mirror", false);
        mirror_toggled(&mut dialog, &view.doc.props);
        assert_eq!(dialog.item_label("left_label"), "Left:");
        assert_eq!(dialog.item_label("right_label"), "Right:");
        // Clearing the box shows equal margins with the same total.
        let props = read_document(&dialog, &view.doc.props).unwrap();
        assert_eq!(props.page_margins(1), (1980, 1980));
    }

    #[test]
    fn facing_pages_off_in_the_dialog_keeps_the_text_width() {
        let mut view = DocView::new(quill_core::Document::new(), String::new());
        view.doc.props.mirror_margins = true;
        view.doc.props.margin_left = 2160;
        view.doc.props.margin_right = 1440;
        view.doc.props.gutter = 360;
        view.page_view = true;
        let width = view.doc.props.text_width();
        let mut dialog = document(&view);
        dialog.set_on("mirror", false);
        mirror_toggled(&mut dialog, &view.doc.props);
        assert!(apply_document(&dialog, &mut view));
        assert!(!view.doc.props.mirror_margins);
        assert!(!view.facing_pages());
        assert_eq!(view.doc.props.text_width(), width);
    }

    #[test]
    fn unticking_facing_pages_equalizes_and_ticking_restores() {
        let mut view = DocView::new(quill_core::Document::new(), String::new());
        view.doc.props.mirror_margins = true;
        view.doc.props.margin_left = 2160;
        view.doc.props.margin_right = 1440;
        view.doc.props.gutter = 360;
        let base = view.doc.props.clone();
        let mut d = document(&view);
        for _ in 0..2 {
            d.set_on("mirror", false);
            mirror_toggled(&mut d, &base);
            assert_eq!(d.field_text("left"), units::length(1980));
            assert_eq!(d.field_text("right"), units::length(1980));
            d.set_on("mirror", true);
            mirror_toggled(&mut d, &base);
            assert_eq!(d.field_text("left"), units::length(2160));
            assert_eq!(d.field_text("right"), units::length(1440));
            assert_eq!(d.field_text("gutter"), units::length(360));
        }
        // OK with the box left ticked changes nothing.
        assert_eq!(read_document(&d, &base), Some(base.clone()));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn document_dialog_uses_native_controls() {
        assert!(quill_widgets::mac_dialog::supported(&document(&view())));
    }

    #[test]
    fn document_dialog_round_trips_the_settings() {
        let mut v = view();
        v.doc.props.margin_left = 2160;
        v.doc.props.bottom_exact = true;
        let d = document(&v);
        assert_eq!(d.field_text("left"), "1.5 in");
        assert_eq!(read_document(&d, &v.doc.props), Some(v.doc.props.clone()));
    }

    #[test]
    fn document_and_section_ok_without_changes_keep_metric_lengths() {
        // 2 cm and 1.25 cm show as "0.79 in" and "0.49 in", which would
        // read back as 1138 and 706 twips.
        let mut v = view();
        v.doc.props.margin_left = 1134;
        v.doc.props.default_tab = 709;
        let d = document(&v);
        assert_eq!(read_document(&d, &v.doc.props), Some(v.doc.props.clone()));
        // 0.75 cm shows as "0.3 in".
        v.doc.section.column_spacing = 425;
        let d = section(&v);
        assert_eq!(d.field_text("spacing"), "0.3 in");
        let s = v.current_section().clone();
        assert_eq!(read_section(&d, &s), Some(s.clone()));
    }

    #[test]
    fn document_dialog_refuses_bad_margins() {
        let mut v = view();
        let mut d = document(&v);
        d.set_field("left", "lots");
        assert!(!apply_document(&d, &mut v));
        d.set_field("left", "4 in");
        d.set_field("right", "4.25 in");
        assert!(!apply_document(&d, &mut v), "no room left for text");
        d.set_field("left", "2 in");
        d.set_field("right", "1");
        assert!(apply_document(&d, &mut v));
        assert_eq!(v.doc.props.margin_left, 2880);
        assert!(v.doc.is_modified());
    }

    #[test]
    fn dialogs_refuse_values_the_document_limits_would_change() {
        let v = view();
        let mut document = document(&v);
        document.set_field("fn_start", "0");
        assert!(read_document(&document, &v.doc.props).is_none());

        let mut section = section(&v);
        section.set_field(
            "columns",
            &(quill_core::limits::MAX_COLUMNS + 1).to_string(),
        );
        assert!(read_section(&section, &v.doc.section).is_none());
    }

    #[test]
    fn print_dialog_reads_the_job() {
        let mut d = print();
        assert_eq!(
            print_job(&d, false),
            Some(PrintJob {
                copies: 1,
                pages: None,
                pdf: false,
            })
        );
        d.set_field("copies", "3");
        d.set_field("from", "2");
        print_changed(&mut d, "from");
        let job = print_job(&d, true).unwrap();
        assert_eq!(job.copies, 3);
        assert_eq!(job.pages, Some((2, usize::MAX)));
        assert!(job.pdf);
        d.set_field("copies", "lots");
        assert_eq!(print_job(&d, false), None);
    }

    #[test]
    fn changing_paper_keeps_room_for_text() {
        let mut view = view();
        view.doc.props.margin_left = 4320;
        view.doc.props.margin_right = 4320;
        set_paper_size(&mut view, 7200, 10080);

        assert_eq!(view.doc.props.page_width, 7200);
        assert!(view.doc.props.text_width() >= quill_core::limits::MIN_TEXT);
        assert_eq!(view.doc.undo_label(), Some("Page Setup"));
        view.doc.undo().unwrap();
        assert_eq!(view.doc.props.margin_left, 4320);
        assert_eq!(view.doc.props.margin_right, 4320);
    }

    #[test]
    fn page_setup_sets_paper_and_orientation() {
        let mut v = view();
        let mut d = page_setup(&v);
        assert_eq!(d.selected_text("paper"), "US Letter");
        d.set_selected("paper", 2);
        d.set_on("tall", false);
        d.set_on("wide", true);
        assert!(apply_page_setup(&d, &mut v));
        assert_eq!(
            (v.doc.props.page_width, v.doc.props.page_height),
            (16838, 11906)
        );
        let d = page_setup(&v);
        assert_eq!(d.selected_text("paper"), "A4 Letter");
        assert!(d.is_on("wide"));
    }

    #[test]
    fn custom_paper_size_is_read_from_the_fields() {
        let mut v = view();
        let mut d = document(&v);
        // The fields follow the paper picked, and typing in them picks Custom.
        d.set_selected("paper", 2);
        paper_changed(&mut d, "paper", false, quill_base::settings::get().unit);
        assert_eq!(d.field_text("paper_w"), units::length(11906));
        d.set_field("paper_w", "5 in");
        paper_changed(&mut d, "paper_w", false, quill_base::settings::get().unit);
        assert_eq!(d.selected_text("paper"), "Custom");
        d.set_field("paper_w", "5 in");
        d.set_field("paper_h", "8 in");
        assert!(apply_document(&d, &mut v));
        assert_eq!(
            (v.doc.props.page_width, v.doc.props.page_height),
            (7200, 11520)
        );
        // The dialog now opens on Custom, and OK without edits changes nothing.
        let d = document(&v);
        assert_eq!(d.selected_text("paper"), "Custom");
        assert!(apply_document(&d, &mut v));
        assert_eq!(v.doc.props.page_width, 7200);
        // Too small a page is refused.
        let mut d = document(&v);
        d.set_field("paper_w", "0.2 in");
        assert!(!apply_document(&d, &mut v));
    }

    #[test]
    fn section_dialog_reads_its_fields() {
        let mut v = view();
        let mut d = section(&v);
        assert!(!d.is_enabled("pn_top"));
        d.set_field("columns", "2");
        d.set_selected("start", 2);
        d.set_selected("format", 2);
        assert!(apply_section(&d, &mut v));
        assert_eq!(v.doc.section.columns, 2);
        assert_eq!(v.doc.section.start, SectionStart::NewPage);
        assert_eq!(
            v.doc.section.page_number_format,
            PageNumberFormat::LowerRoman
        );
        d.set_field("columns", "0");
        assert!(!apply_section(&d, &mut v));
        v.doc.undo();
        assert_eq!(v.doc.section.columns, 1);
    }

    #[test]
    fn section_margins_override_and_reset_the_document_default() {
        let mut v = view();
        v.type_text("one");
        v.exec(Cmd::SectionBreak, false, &mut Clipboard::new());
        v.type_text("two");
        v.set_selection(Selection::caret(Position::new(0, 0)));
        let default = v.doc.props.margins();
        let mut d = section(&v);
        assert!(!d.is_enabled("section_left"));
        d.set_on("section_margins", true);
        section_margins_changed(&mut d);
        d.set_field("section_left", "1.50 in");
        assert!(apply_section(&d, &mut v));
        assert_eq!(v.doc.nth_section(0).margins.unwrap().left, 2160);
        assert_eq!(
            v.doc.nth_section(1).effective_margins(&v.doc.props),
            default
        );
        let mut d = section(&v);
        d.set_on("section_margins", false);
        assert!(apply_section(&d, &mut v));
        assert!(v.doc.nth_section(0).margins.is_none());
    }

    fn two_sections() -> DocView {
        let mut v = view();
        v.type_text("one");
        v.exec(Cmd::SectionBreak, false, &mut Clipboard::new());
        v.type_text("two");
        v.set_selection(Selection::caret(Position::new(0, 0)));
        v
    }

    #[test]
    fn columns_dialog_is_native_and_offers_this_section_only_with_a_break() {
        let one = columns(&view());
        assert!(!one.needs_canvas());
        #[cfg(target_os = "macos")]
        assert!(quill_widgets::mac_dialog::supported(&one));
        assert!(!one.is_enabled("section"));
        assert_eq!(one.radio_on(2), "whole");
        let two = columns(&two_sections());
        assert!(!two.needs_canvas());
        #[cfg(target_os = "macos")]
        assert!(quill_widgets::mac_dialog::supported(&two));
        assert!(two.is_enabled("section"));
        assert_eq!(two.radio_on(2), "section");
    }

    #[test]
    fn columns_presets_and_number_follow_each_other() {
        let mut d = columns(&view());
        assert_eq!(d.radio_on(1), "one");
        d.set_on("three", true);
        columns_changed(&mut d, "three");
        assert_eq!(d.field_text("columns"), "3");
        d.set_field("columns", "2");
        columns_changed(&mut d, "columns");
        assert_eq!(d.radio_on(1), "two");
        d.set_field("columns", "5");
        columns_changed(&mut d, "columns");
        assert_eq!(d.radio_on(1), "");
    }

    #[test]
    fn columns_apply_from_this_section_on_or_to_the_whole_document() {
        let mut v = two_sections();
        // From the last section on, only it changes.
        v.set_selection(Selection::caret(Position::new(
            v.doc.main.paras.len() - 1,
            0,
        )));
        let mut d = columns(&v);
        d.set_field("columns", "4");
        assert!(apply_columns(&d, &mut v));
        assert_eq!(v.doc.section_props_at(0).columns, 1);
        assert_eq!(v.doc.section.columns, 4);
        v.doc.undo();
        v.set_selection(Selection::caret(Position::new(0, 0)));
        // From the first section on, every section changes, even with a
        // selection that starts earlier.
        let mut d = columns(&v);
        d.set_field("columns", "2");
        assert!(apply_columns(&d, &mut v));
        assert_eq!(v.doc.section_props_at(0).columns, 2);
        assert_eq!(v.doc.section.columns, 2);
        v.doc.undo();
        let mut d = columns(&v);
        d.set_field("columns", "3");
        d.set_on("section", false);
        d.set_on("whole", true);
        assert!(apply_columns(&d, &mut v));
        assert_eq!(v.doc.section_props_at(0).columns, 3);
        assert_eq!(v.doc.section.columns, 3);
        v.doc.undo();
        assert_eq!(v.doc.section_props_at(0).columns, 1);
        assert_eq!(v.doc.section.columns, 1);
    }

    #[test]
    fn columns_change_only_what_was_changed_and_refuse_bad_numbers() {
        let mut v = two_sections();
        v.format_sections(|s| s.column_spacing = 360);
        let mut d = columns(&v);
        d.set_field("columns", "2");
        d.set_on("section", false);
        d.set_on("whole", true);
        assert!(apply_columns(&d, &mut v));
        // The spacing was not touched, so the last section keeps its own.
        assert_eq!(v.doc.section_props_at(0).column_spacing, 360);
        assert_eq!(v.doc.section.column_spacing, 720);
        for bad in ["0", "46", "x"] {
            d.set_field("columns", bad);
            assert!(!apply_columns(&d, &mut v), "{bad}");
            // And the person is told why.
            let why = columns_refusal(&d).expect(bad);
            assert!(why.contains("1 to 45"), "{why}");
        }
        d.set_field("columns", "2");
        assert!(columns_refusal(&d).is_none());
        d.set_field("spacing", "wide");
        assert!(!apply_columns(&d, &mut v));
        assert!(columns_refusal(&d).unwrap().contains("measurement"));
        // More than a section can hold would come back smaller after a save.
        d.set_field("spacing", "100 in");
        assert!(!apply_columns(&d, &mut v));
        assert!(columns_refusal(&d).unwrap().contains("at most 22 inches"));
        d.set_field("spacing", "22 in");
        assert!(columns_refusal(&d).is_none());
    }

    #[test]
    fn section_dialog_changes_the_section_at_the_caret() {
        let mut v = view();
        v.type_text("one");
        v.exec(Cmd::SectionBreak, false, &mut Clipboard::new());
        v.type_text("two");
        v.set_selection(Selection::caret(Position::new(0, 0)));
        let mut d = section(&v);
        d.set_field("columns", "3");
        assert!(apply_section(&d, &mut v));
        assert_eq!(v.doc.section_props_at(0).columns, 3);
        assert_eq!(v.doc.section.columns, 1);
        v.doc.undo();
        assert_eq!(v.doc.section_props_at(0).columns, 1);
    }
}
