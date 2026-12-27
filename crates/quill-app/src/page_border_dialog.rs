//! Format > Page Borders: the lines drawn round each page of a section.
//!
//! The line shapes, widths and color are the ones Borders and Shading
//! offers (`border_dialog::SHAPES` and `WIDTHS`), so a style added there
//! shows up here too.

use crate::border_dialog::{
    CUSTOM, SHAPES, WIDTHS, parse_width, shape_index, shape_styles, width_index, width_text,
};
use quill_base::commands::Cmd;
use quill_base::units;
use quill_core::SectionProps;
use quill_core::document::{PageBorderDisplay, PageBorderLine};
use quill_core::props::{BorderStyle, Rgb};
use quill_view::docview::DocView;
use quill_widgets::dialog::Dialog;

/// The sides in .docx order, with the dialog's id for each.
const SIDES: [&str; 4] = ["top", "left", "bottom", "right"];
/// The farthest a page border can be from its edge, in points.
const MAX_SPACE: u16 = 31;
/// What a page with no border starts from: a 1 pt line 24 pt from the text.
const START_WIDTH: u8 = 8;
const START_SPACE: u16 = 24;

const DISPLAYS: [(&str, PageBorderDisplay); 3] = [
    ("All Pages", PageBorderDisplay::All),
    ("First Page Only", PageBorderDisplay::First),
    ("All Except First Page", PageBorderDisplay::ExceptFirst),
];

/// What the dialog showed when it opened, to tell what the person changed.
#[derive(Clone, Debug, PartialEq)]
pub struct PageBorderState {
    sides: [bool; 4],
    style: BorderStyle,
    width: u8,
    color: Rgb,
    shadow: bool,
    space: u16,
    from_page_edge: bool,
    behind_text: bool,
    display: PageBorderDisplay,
}

/// The values the dialog shows for the borders of `section`.
fn read_state(section: &SectionProps) -> PageBorderState {
    let borders = section.page_borders.as_deref();
    let first = borders.and_then(|b| b.sides.iter().flatten().next());
    let line_style = first.and_then(PageBorderLine::line_style);
    PageBorderState {
        sides: borders.map_or([false; 4], |b| b.sides.each_ref().map(Option::is_some)),
        style: line_style
            .filter(|s| *s != BorderStyle::None)
            .unwrap_or(BorderStyle::Single),
        // Art borders count whole points, not eighths: show the start.
        width: first
            .filter(|_| line_style.is_some())
            .map_or(START_WIDTH, |l| l.size.clamp(1, 96) as u8),
        color: first.and_then(|l| l.color).unwrap_or(Rgb::BLACK),
        shadow: first.is_some_and(|l| l.shadow),
        space: first.map_or(START_SPACE, |l| l.space.min(MAX_SPACE)),
        from_page_edge: borders.is_some_and(|b| b.from_page_edge),
        behind_text: borders.is_some_and(|b| b.behind_text),
        display: borders.map_or(PageBorderDisplay::All, |b| b.display),
    }
}

pub fn page_borders(view: &DocView) -> (Dialog, PageBorderState) {
    let st = read_state(view.current_section());
    let several = view.doc.sections().len() > 1;
    let mut d = Dialog::new(Cmd::PageBordersDialog.title(), 386.0, 366.0);
    d.group("Lines", 12.0, 6.0, 179.0, 100.0);
    d.check("top", "Top", 21.0, 26.0, st.sides[0]);
    d.check("bottom", "Bottom", 105.0, 26.0, st.sides[2]);
    d.check("left", "Left", 21.0, 50.0, st.sides[1]);
    d.check("right", "Right", 105.0, 50.0, st.sides[3]);
    d.radio("p_none", "None", 19.0, 78.0, 1, false);
    d.radio("p_box", "Box", 105.0, 78.0, 1, false);
    d.group("Position", 12.0, 112.0, 179.0, 106.0);
    d.text("Measure From", 21.0, 130.0);
    d.popup(
        "measure",
        &["Text", "Page Edge"],
        usize::from(st.from_page_edge),
        21.0,
        146.0,
        161.0,
    );
    d.text("Distance", 21.0, 182.0);
    d.field(
        "space",
        &units::points(i32::from(st.space) * 20),
        110.0,
        179.0,
        71.0,
    );
    d.group("Line", 204.0, 6.0, 170.0, 212.0);
    let shapes: Vec<&str> = SHAPES.iter().map(|(name, _)| *name).collect();
    d.popup("shape", &shapes, shape_index(st.style), 214.0, 25.0, 147.0);
    d.shape_previews("shape", &shape_styles());
    d.text("Width", 214.0, 57.0);
    let mut widths: Vec<&str> = WIDTHS.iter().map(|(name, _)| *name).collect();
    widths.push("Custom\u{2026}");
    d.popup("width", &widths, width_index(st.width), 214.0, 74.0, 147.0);
    let drawn: Vec<f32> = WIDTHS.iter().map(|&(_, w)| f32::from(w) / 8.0).collect();
    d.line_previews("width", &drawn);
    d.field("width_custom", &width_text(st.width), 214.0, 98.0, 71.0);
    d.set_hidden("width_custom", width_index(st.width) != CUSTOM);
    d.text("Color", 214.0, 126.0);
    d.swatch_button("color", 214.0, 143.0, 44.0, 22.0, st.color.0);
    d.text_as("color_hex", &quill_base::units::hex(st.color), 264.0, 146.0);
    d.check("shadow", "Shadow", 214.0, 181.0, st.shadow);
    d.text("Show On", 12.0, 230.0);
    let names: Vec<&str> = DISPLAYS.iter().map(|x| x.0).collect();
    let at = DISPLAYS.iter().position(|x| x.1 == st.display).unwrap_or(0);
    d.popup("display", &names, at, 12.0, 247.0, 179.0);
    d.check("behind", "Behind Text", 204.0, 250.0, st.behind_text);
    d.group("Apply To", 12.0, 278.0, 362.0, 46.0);
    d.radio("whole", "Whole Document", 19.0, 298.0, 2, true);
    d.radio("forward", "This Section Forward", 135.0, 298.0, 2, false);
    d.radio("this", "This Section", 275.0, 298.0, 2, false);
    d.enable("forward", several);
    d.enable("this", several);
    d.action_buttons(&[("cancel", "Cancel", 68.0, false), ("ok", "OK", 68.0, true)]);
    let mut dialog = d;
    sides_changed(&mut dialog);
    (dialog, st)
}

/// Light the preset the four sides match.
fn sides_changed(d: &mut Dialog) {
    let on = SIDES.map(|id| d.is_on(id));
    d.set_on("p_none", on == [false; 4]);
    d.set_on("p_box", on == [true; 4]);
}

pub fn changed(d: &mut Dialog, id: &str) {
    match id {
        "p_none" | "p_box" => {
            for side in SIDES {
                d.set_on(side, id == "p_box");
            }
        }
        "width" => {
            let at = d.selected("width");
            if let Some(&(_, width)) = WIDTHS.get(at) {
                d.set_field("width_custom", &width_text(width));
            }
            d.set_hidden("width_custom", at != CUSTOM);
        }
        _ => {}
    }
    sides_changed(d);
}

/// The width the dialog has: the list's choice, or the Custom field.
fn width_of(d: &Dialog) -> Option<u8> {
    match WIDTHS.get(d.selected("width")) {
        Some(&(_, width)) => Some(width),
        None => parse_width(&d.field_text("width_custom")),
    }
}

/// The distance in whole points, if the field holds one a file can keep.
fn space_of(d: &Dialog, old: u16) -> Option<u16> {
    let twips = units::parse_length_from(&d.field_text("space"), i32::from(old) * 20)?;
    let points = (f64::from(twips) / 20.0).round();
    (0.0..=f64::from(MAX_SPACE))
        .contains(&points)
        .then_some(points as u16)
}

/// Why OK in the Page Borders dialog did nothing, when a field is bad.
pub fn refusal(st: &PageBorderState, d: &Dialog) -> Option<String> {
    if width_of(d).is_none() {
        return Some("The line width must be from 1/8 pt to 12 pt.".to_owned());
    }
    space_of(d, st.space)
        .is_none()
        .then(|| format!("The distance must be a measurement from 0 to {MAX_SPACE} pt."))
}

/// What the dialog shows now.
fn read_dialog(st: &PageBorderState, d: &Dialog) -> Option<PageBorderState> {
    let style = SHAPES.get(d.selected("shape")).map_or(st.style, |s| s.1);
    let color = d.swatch_rgb("color").map_or(st.color, Rgb);
    Some(PageBorderState {
        sides: SIDES.map(|id| d.is_on(id)),
        style,
        width: width_of(d)?,
        color,
        shadow: d.is_on("shadow"),
        space: space_of(d, st.space)?,
        from_page_edge: d.selected("measure") == 1,
        behind_text: d.is_on("behind"),
        display: DISPLAYS
            .get(d.selected("display"))
            .map_or(st.display, |x| x.1),
    })
}

/// A side as the dialog describes it, for a side that had none.
fn new_side(now: &PageBorderState) -> PageBorderLine {
    PageBorderLine::from_style(
        now.style,
        now.width,
        (now.color != Rgb::BLACK).then_some(now.color),
        now.space,
        now.shadow,
    )
}

/// Give a section's borders what the person changed, and nothing else: a
/// side keeps its own line, art and all, until its shape, width, color,
/// shadow or distance is changed.
fn change_section(p: &mut SectionProps, before: &PageBorderState, now: &PageBorderState) {
    let mut borders = p.page_borders.take().map(|b| *b).unwrap_or_default();
    for (i, side) in borders.sides.iter_mut().enumerate() {
        match (now.sides[i] != before.sides[i], now.sides[i]) {
            (true, true) => *side = Some(new_side(now)),
            (true, false) => *side = None,
            _ => {}
        }
        let Some(line) = side else { continue };
        if now.sides[i] != before.sides[i] {
            continue;
        }
        if now.style != before.style {
            line.style = now.style.docx_name().to_owned();
        }
        if now.width != before.width {
            line.size = u16::from(now.width);
        }
        if now.color != before.color {
            line.color = (now.color != Rgb::BLACK).then_some(now.color);
        }
        if now.shadow != before.shadow {
            line.shadow = now.shadow;
        }
        if now.space != before.space {
            line.space = now.space;
        }
    }
    if now.from_page_edge != before.from_page_edge {
        borders.from_page_edge = now.from_page_edge;
    }
    if now.behind_text != before.behind_text {
        borders.behind_text = now.behind_text;
    }
    if now.display != before.display {
        borders.display = now.display;
    }
    p.page_borders = borders
        .sides
        .iter()
        .any(Option::is_some)
        .then(|| Box::new(borders));
}

/// OK in the Page Borders dialog. False if a field is bad.
pub fn apply(st: &PageBorderState, d: &Dialog, view: &mut DocView) -> bool {
    let Some(now) = read_dialog(st, d) else {
        return false;
    };
    if now == *st {
        return true;
    }
    let change = |p: &mut SectionProps| change_section(p, st, &now);
    match d.radio_on(2) {
        "forward" => view.format_sections_forward(change),
        "this" => view.format_sections(change),
        _ => view.format_all_sections(change),
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_base::commands::Cmd;
    use quill_core::document::PageBorders;
    use quill_core::{Position, Selection};
    use quill_view::docview::Clipboard;

    fn sample() -> DocView {
        DocView::new(quill_core::Document::new(), "Test".into())
    }

    fn three_sections() -> DocView {
        let mut v = sample();
        for text in ["one", "two", "three"] {
            v.type_text(text);
            if text != "three" {
                v.exec(Cmd::SectionBreak, false, &mut Clipboard::new());
            }
        }
        v
    }

    fn borders_of(v: &DocView, section: usize) -> Option<PageBorders> {
        v.doc.nth_section(section).page_borders.as_deref().cloned()
    }

    #[test]
    fn the_dialog_is_native() {
        let (d, _) = page_borders(&sample());
        assert!(!d.needs_canvas());
        #[cfg(target_os = "macos")]
        assert!(quill_widgets::mac_dialog::supported(&d));
        assert!(!d.is_enabled("this"));
    }

    #[test]
    fn a_box_goes_on_every_page_of_the_document() {
        let mut v = sample();
        let (mut d, st) = page_borders(&v);
        d.set_on("p_box", true);
        changed(&mut d, "p_box");
        assert!(apply(&st, &d, &mut v));
        let b = borders_of(&v, 0).unwrap();
        assert!(b.sides.iter().all(Option::is_some));
        let side = b.sides[0].as_ref().unwrap();
        assert_eq!(
            (side.style.as_str(), side.size, side.space),
            ("single", 8, 24)
        );
        // The same lines Format > Borders and Shading draws, by name.
        assert_eq!(side.line_style(), Some(BorderStyle::Single));
    }

    #[test]
    fn a_dialog_that_changes_nothing_leaves_the_borders_as_they_were() {
        let mut v = sample();
        let art = PageBorderLine {
            style: "apples".into(),
            color: None,
            size: 12,
            space: 9,
            shadow: false,
        };
        let b = PageBorders {
            sides: [Some(art.clone()), None, None, None],
            ..Default::default()
        };
        v.format_all_sections(|p| p.page_borders = Some(Box::new(b.clone())));
        let (d, st) = page_borders(&v);
        assert!(apply(&st, &d, &mut v));
        assert_eq!(borders_of(&v, 0), Some(b.clone()));
        // Changing only the distance leaves the art's name and size.
        let (mut d, st) = page_borders(&v);
        d.set_field("space", "12 pt");
        assert!(apply(&st, &d, &mut v));
        let side = borders_of(&v, 0).unwrap().sides[0].clone().unwrap();
        assert_eq!(
            (side.style.as_str(), side.size, side.space),
            ("apples", 12, 12)
        );
    }

    #[test]
    fn a_side_can_be_removed_and_the_last_removal_clears_the_borders() {
        let mut v = sample();
        let (mut d, st) = page_borders(&v);
        d.set_on("p_box", true);
        changed(&mut d, "p_box");
        apply(&st, &d, &mut v);
        let (mut d, st) = page_borders(&v);
        d.set_on("top", false);
        changed(&mut d, "top");
        apply(&st, &d, &mut v);
        let b = borders_of(&v, 0).unwrap();
        assert!(b.sides[0].is_none() && b.sides[1].is_some());
        let (mut d, st) = page_borders(&v);
        d.set_on("p_none", true);
        changed(&mut d, "p_none");
        apply(&st, &d, &mut v);
        assert_eq!(borders_of(&v, 0), None);
    }

    #[test]
    fn bad_widths_and_distances_are_refused() {
        let (mut d, st) = page_borders(&sample());
        assert_eq!(refusal(&st, &d), None);
        d.set_field("space", "3 in");
        assert!(refusal(&st, &d).is_some());
        d.set_field("space", "6 pt");
        d.set_selected("width", CUSTOM);
        d.set_field("width_custom", "wide");
        assert!(refusal(&st, &d).is_some());
        d.set_field("width_custom", "2 pt");
        assert_eq!(refusal(&st, &d), None);
        assert_eq!(width_of(&d), Some(16));
    }

    #[test]
    fn borders_can_go_on_one_section_or_from_it_forward() {
        let mut v = three_sections();
        assert_eq!(v.doc.sections().len(), 3);
        v.set_selection(Selection::caret(Position::new(1, 0)));
        let (mut d, st) = page_borders(&v);
        assert!(d.is_enabled("this"));
        d.set_on("p_box", true);
        changed(&mut d, "p_box");
        d.set_on("whole", false);
        d.set_on("this", true);
        apply(&st, &d, &mut v);
        assert!(borders_of(&v, 0).is_none());
        assert!(borders_of(&v, 1).is_some());
        assert!(borders_of(&v, 2).is_none());
    }
}
