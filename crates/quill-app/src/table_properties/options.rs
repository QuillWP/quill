//! The dialogs Table Properties' buttons open: the margins every cell of
//! the table has unless told otherwise, the margins of the selected cells,
//! and where a floating table sits. Each changes the draft of the dialog
//! under it, so its OK writes them and its Cancel drops them.

use quill_core::FrameRel;
use quill_core::props::{CellPad, MAX_CELL_SPACING, Padding, TableFloat, Twips};

use super::{CELL_TAB, PropsState, Refused, cells_in, shared};
use crate::frame_dialog::{position_groups, read_position};
use crate::table_dialogs::{field_len, pad_side, selected_padding};
use quill_base::units::{self, StepSize};
use quill_widgets::dialog::{Dialog, Heading};

const WIDTH: f32 = 330.0;
/// The spacing Word gives when its box is checked: 0.02 in.
const DEFAULT_CELL_SPACING: Twips = 29;
/// A cell's margin fields, in the order of `pad_side`.
const SIDES: [&str; 4] = ["pad_left", "pad_top", "pad_right", "pad_bottom"];

/// What a floating table's position is measured down from.
const V_RELS: [&str; 3] = ["Margin", "Page", "Paragraph"];
const V_REL_VALUES: [FrameRel; 3] = [FrameRel::Margin, FrameRel::Page, FrameRel::Column];

/// Which button opened the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionsFor {
    Table,
    Cell,
    Position,
}

/// A change in one of these dialogs: Cell Options' box turns its margin
/// fields off and on, and Table Positioning's menus fill its fields.
pub fn options_changed(d: &mut Dialog, id: &str) {
    if matches!(id, "h_menu" | "v_menu" | "v") {
        crate::frame_dialog::changed(d, id);
    } else if id == "spaced" {
        spaced_changed(d);
    } else {
        follow_same(d);
    }
}

/// Table Options' spacing field is on only while its box is checked.
fn follow_spaced(d: &mut Dialog) {
    let on = d.is_on("spaced");
    d.enable("spacing", on);
}

/// Checking the spacing box with no spacing shown puts in Word's usual.
fn spaced_changed(d: &mut Dialog) {
    let none = units::parse_length_from(&d.field_text("spacing"), 0).is_none_or(|s| s <= 0);
    if d.is_on("spaced") && none {
        d.set_field("spacing", &units::length(DEFAULT_CELL_SPACING));
    }
    follow_spaced(d);
}

fn follow_same(d: &mut Dialog) {
    let own = !d.is_on("same");
    for id in SIDES {
        d.enable(id, own);
    }
}

impl PropsState {
    /// The Options or Positioning button: keep what this page holds, then
    /// the dialog for it. None when the page cannot be kept.
    pub fn options(&mut self, d: &mut Dialog, button: &str) -> Option<(Dialog, OptionsFor)> {
        if let Err(why) = self.take(d) {
            self.refusal = why;
            return None;
        }
        self.rebuild(d);
        let which = match (button, self.tab) {
            ("positioning", _) => OptionsFor::Position,
            (_, CELL_TAB) => OptionsFor::Cell,
            _ => OptionsFor::Table,
        };
        let dialog = match which {
            OptionsFor::Table => self.table_options(),
            OptionsFor::Cell => self.cell_options(),
            OptionsFor::Position => self.positioning(),
        };
        Some((dialog, which))
    }

    /// OK in an Options dialog. False leaves it up.
    pub fn take_options(&mut self, d: &Dialog, which: OptionsFor) -> bool {
        let taken = match which {
            OptionsFor::Table => self.take_table_options(d),
            OptionsFor::Cell => self.take_cell_options(d),
            OptionsFor::Position => self.take_positioning(d),
        };
        taken.map_err(|why| self.refusal = why).is_ok()
    }

    /// The table's own margins: top, bottom, and each side's, which is
    /// half the space between columns. None where rows differ.
    fn table_margins(&self) -> [Option<Twips>; 3] {
        [
            shared(self.draft.iter().map(|p| p.spacing.pad_top)),
            shared(self.draft.iter().map(|p| p.spacing.pad_bottom)),
            shared(self.draft.iter().map(|p| p.gap / 2)),
        ]
    }

    /// The spacing between cells, None where rows differ.
    fn cell_spacing(&self) -> Option<Twips> {
        shared(self.draft.iter().map(|p| p.cell_spacing))
    }

    fn table_options(&self) -> Dialog {
        let [top, bottom, sides] = self.table_margins().map(text);
        let mut d = Dialog::new("Table Options", WIDTH, 230.0);
        d.heading("Default Cell Margins", Heading::Section, 20.0, 14.0, 200.0);
        d.text_in("Top:", 20.0, 42.0, 56.0);
        d.field("top", &top, 78.0, 40.0, 62.0);
        d.text_in("Bottom:", 20.0, 70.0, 56.0);
        d.field("bottom", &bottom, 78.0, 68.0, 62.0);
        d.text_in("Left and right:", 160.0, 42.0, 90.0);
        d.field("sides", &sides, 252.0, 40.0, 54.0);
        for (step, field) in [
            ("top_step", "top"),
            ("bottom_step", "bottom"),
            ("sides_step", "sides"),
        ] {
            d.stepper(step, field, StepSize::Fine);
        }
        let note = "Cells with margins of their own keep them.";
        d.note("note", note, 20.0, 100.0, WIDTH - 40.0);
        d.heading("Default Cell Spacing", Heading::Section, 20.0, 130.0, 200.0);
        let spacing = self.cell_spacing();
        d.check(
            "spaced",
            "Allow spacing between cells",
            20.0,
            156.0,
            spacing.is_some_and(|s| s > 0),
        );
        let shown = match spacing {
            Some(0) => units::length(0),
            other => text(other),
        };
        d.field("spacing", &shown, 240.0, 154.0, 62.0);
        d.stepper("spacing_step", "spacing", StepSize::Fine);
        follow_spaced(&mut d);
        finish(&mut d, "top");
        d
    }

    fn take_table_options(&mut self, d: &Dialog) -> Result<(), Refused> {
        let [top0, bottom0, sides0] = self.table_margins();
        let top = edited(d, "top", top0, "The top margin")?;
        let bottom = edited(d, "bottom", bottom0, "The bottom margin")?;
        let sides = edited(d, "sides", sides0, "The left and right margin")?;
        let spacing = self.spacing_asked(d)?;
        let mut rows = self.draft.clone();
        for p in &mut rows {
            p.spacing.pad_top = top.unwrap_or(p.spacing.pad_top);
            p.spacing.pad_bottom = bottom.unwrap_or(p.spacing.pad_bottom);
            if let Some(side) = sides {
                p.gap = side.saturating_mul(2);
            }
        }
        if let Some(spacing) = spacing {
            quill_core::table::set_cell_spacing(&mut rows, spacing);
        }
        self.put_rows(0, rows)
    }

    /// The spacing between cells Table Options asks for, or None to leave
    /// it: unchecking the box takes it away, and checking it gives the
    /// spacing typed, or Word's usual, 0.02 in, when none is.
    fn spacing_asked(&self, d: &Dialog) -> Result<Option<Twips>, Refused> {
        let old = self.cell_spacing();
        let shown_on = old.is_some_and(|s| s > 0);
        match (shown_on, d.is_on("spaced")) {
            (false, false) => return Ok(None),
            (true, false) => return Ok(Some(0)),
            _ => {}
        }
        let typed = field_len(d, "spacing", old, "The spacing between cells")?;
        if typed.is_some_and(|s| s > MAX_CELL_SPACING) {
            return Err(Some(format!(
                "The spacing between cells can be at most {}.",
                units::length(MAX_CELL_SPACING)
            )));
        }
        let asked = match typed {
            Some(s) if s > 0 => s,
            _ if shown_on => return Ok(Some(0)),
            _ => DEFAULT_CELL_SPACING,
        };
        Ok(Some(asked).filter(|s| Some(*s) != old))
    }

    /// Whether none of the selected cells has a margin of its own.
    fn cells_follow_table(&self) -> bool {
        let rows = &self.draft[self.cell_rows.clone()];
        cells_in(rows, &self.cell_columns).all(|c| c.pad == CellPad::default())
    }

    fn cell_margins(&self) -> [Option<Twips>; 4] {
        selected_padding(
            &self.draft[self.cell_rows.clone()],
            self.cell_columns.clone(),
        )
    }

    fn cell_options(&self) -> Dialog {
        let [left, top, right, bottom] = self.cell_margins().map(text);
        let mut d = Dialog::new("Cell Options", WIDTH, 176.0);
        d.heading("Cell Margins", Heading::Section, 20.0, 14.0, 200.0);
        let same = self.cells_follow_table();
        d.check("same", "Same as the whole table", 20.0, 40.0, same);
        d.text_in("Top:", 20.0, 74.0, 56.0);
        d.field("pad_top", &top, 78.0, 72.0, 62.0);
        d.text_in("Bottom:", 20.0, 102.0, 56.0);
        d.field("pad_bottom", &bottom, 78.0, 100.0, 62.0);
        d.text_in("Left:", 182.0, 74.0, 56.0);
        d.field("pad_left", &left, 240.0, 72.0, 62.0);
        d.text_in("Right:", 182.0, 102.0, 56.0);
        d.field("pad_right", &right, 240.0, 100.0, 62.0);
        for (step, field) in [
            ("pad_top_step", "pad_top"),
            ("pad_bottom_step", "pad_bottom"),
            ("pad_left_step", "pad_left"),
            ("pad_right_step", "pad_right"),
        ] {
            d.stepper(step, field, StepSize::Fine);
        }
        follow_same(&mut d);
        finish(&mut d, "pad_top");
        d
    }

    fn take_cell_options(&mut self, d: &Dialog) -> Result<(), Refused> {
        let shown = self.cell_margins();
        let mut asked = [None; 4];
        for (i, id) in SIDES.into_iter().enumerate() {
            asked[i] = edited(d, id, shown[i], "A cell margin")?;
        }
        let drop_own = d.is_on("same") && !self.cells_follow_table();
        let mut rows = self.draft[self.cell_rows.clone()].to_vec();
        for p in &mut rows {
            for k in self.cell_columns.clone() {
                let Some(cell) = p.cells.get_mut(k) else {
                    continue;
                };
                if drop_own {
                    cell.pad = CellPad::default();
                } else if !d.is_on("same") {
                    for (i, v) in asked.iter().enumerate() {
                        if v.is_some() {
                            *pad_side(&mut cell.pad, i) = *v;
                        }
                    }
                }
            }
        }
        self.put_rows(*self.cell_rows.start(), rows)
    }
}

impl PropsState {
    /// The table's place: its first row's, which every row shares.
    fn place(&self) -> TableFloat {
        self.draft[0].float.unwrap_or_default()
    }

    fn positioning(&self) -> Dialog {
        let place = self.place();
        let v_rel = V_REL_VALUES.iter().position(|r| *r == place.v_rel);
        let mut d = Dialog::new("Table Positioning", 286.0, 222.0);
        position_groups(
            &mut d,
            (place.h, place.h_rel),
            place.v,
            (&V_RELS, v_rel.unwrap_or(0)),
        );
        d.heading("Distance from Text", Heading::Section, 8.0, 104.0, 200.0);
        let from = place.from_text;
        for (id, step, label, value, x, y) in [
            ("top", "top_step", "Top:", from.top, 8.0, 128.0),
            ("bottom", "bottom_step", "Bottom:", from.bottom, 8.0, 154.0),
            ("left", "left_step", "Left:", from.left, 140.0, 128.0),
            ("right", "right_step", "Right:", from.right, 140.0, 154.0),
        ] {
            d.text_in(label, x, y + 2.0, 52.0);
            d.field(id, &units::length(value), x + 56.0, y, 56.0);
            d.stepper(step, id, StepSize::Fine);
        }
        crate::frame_dialog::changed(&mut d, "");
        finish(&mut d, "h");
        d
    }

    fn take_positioning(&mut self, d: &Dialog) -> Result<(), Refused> {
        let old = self.place();
        let ((h, h_rel), v) = read_position(d, (old.h, old.v)).map_err(Some)?;
        let side = |id, old| {
            Ok::<_, Refused>(edited(d, id, Some(old), "A distance from text")?.unwrap_or(old))
        };
        let from = old.from_text;
        let place = TableFloat {
            h,
            h_rel,
            v,
            v_rel: V_REL_VALUES[d.selected("v_rel").min(2)],
            from_text: Padding {
                left: side("left", from.left)?,
                top: side("top", from.top)?,
                right: side("right", from.right)?,
                bottom: side("bottom", from.bottom)?,
            },
        };
        if place != old {
            self.draft.iter_mut().for_each(|p| p.float = Some(place));
        }
        Ok(())
    }
}

fn text(v: Option<Twips>) -> String {
    v.map(units::length).unwrap_or_default()
}

/// A margin typed over the one shown, `old`.
fn edited(d: &Dialog, id: &str, old: Option<Twips>, what: &str) -> Result<Option<Twips>, Refused> {
    let value = field_len(d, id, old, what)?;
    Ok(value.filter(|v| Some(*v) != old))
}

fn finish(d: &mut Dialog, first: &'static str) {
    d.action_buttons(&[("cancel", "Cancel", 69.0, false), ("ok", "OK", 69.0, true)]);
    d.focus(first);
    d.mark_shown();
}

#[cfg(test)]
mod tests {
    use quill_core::{Document, Position, StoryId};
    use quill_view::docview::DocView;

    #[test]
    fn positioning_reports_each_invalid_offset() {
        let mut doc = Document::new();
        doc.insert_table(StoryId::Main, Position::new(0, 0), 1, 2, 2000);
        let view = DocView::new(doc, "Table".into());
        let (_, mut state) = super::super::table_properties(&view).unwrap();
        let mut dialog = state.positioning();
        dialog.set_field("h", "23 in");
        let warning = state.take_positioning(&dialog).unwrap_err().unwrap();
        assert!(warning.contains("horizontal offset") && warning.contains("22 in"));
        dialog.set_field("h", "Left");
        dialog.set_field("v", "bad");
        let warning = state.take_positioning(&dialog).unwrap_err().unwrap();
        assert!(warning.contains("vertical offset"));
        dialog.set_field("v", "-22 in");
        assert!(state.take_positioning(&dialog).is_ok());
    }
}
