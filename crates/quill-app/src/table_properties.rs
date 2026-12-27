//! Format > Table Properties: the table, its rows, columns and cells on
//! tabs. The dialog keeps a draft of the table's rows while the person
//! moves between tabs and rows, and OK writes only what differs from the
//! table as it opened.
//!
//! Quill's columns always have a width, so a preferred width is a way to
//! set one, in the person's unit or as a part of the room for the table;
//! an unchecked box leaves the widths as they are.

mod options;

use quill_base::commands::Cmd;
use std::ops::RangeInclusive;

use quill_core::limits::{MAX_LENGTH, MAX_NAME, MAX_PICTURE_TEXT, MAX_TABLE_INDENT};
use quill_core::props::{
    Align, CellProps, RowHeight, RowProps, TableAlt, TableFloat, Twips, VAlign,
};
use quill_core::table::{self, Row};
use quill_core::{Document, Selection, StoryId};

use crate::table_dialogs::{padding_too_wide, too_narrow};
use quill_base::settings::Unit;
use quill_base::units::{self, StepSize};
use quill_view::docview::DocView;
use quill_view::docview::table_edit::{
    confirm_wider, room_for_table, table_selection, widest_after,
};
use quill_widgets::dialog::{Dialog, Heading};

pub use options::{OptionsFor, options_changed};

const TABS: [&str; 5] = ["Table", "Row", "Column", "Cell", "Alt Text"];
const ROW_TAB: usize = 1;
const COLUMN_TAB: usize = 2;
const CELL_TAB: usize = 3;
const ALT_TAB: usize = 4;

const WIDTH: f32 = 432.0;
const HEIGHT: f32 = 400.0;
/// Where the tab pages' contents start.
const LEFT: f32 = 34.0;
const RIGHT: f32 = WIDTH - 34.0;

const ALIGNS: [Align; 3] = [Align::Left, Align::Center, Align::Right];
const VALIGNS: [VAlign; 3] = [VAlign::Top, VAlign::Center, VAlign::Bottom];
const TEXT_ALIGNS: [Align; 4] = [Align::Left, Align::Center, Align::Right, Align::Justify];

/// Why a tab could not be read: None leaves the dialog open without a word
/// (a field that is not a length), Some says what Quill cannot do.
type Refused = Option<String>;

#[derive(Clone, Debug)]
pub struct PropsState {
    tab: usize,
    /// A paragraph in the table, to find it again.
    at: usize,
    /// The table's rows as they were when the dialog opened, and as the
    /// dialog has them now.
    base: Vec<RowProps>,
    draft: Vec<RowProps>,
    pub(crate) border_edits: Vec<crate::border_dialog::BorderEdit>,
    /// The rows the Row tab is on and the columns the Column tab is on.
    rows: RangeInclusive<usize>,
    columns: RangeInclusive<usize>,
    /// The selected cells, which the Cell tab changes.
    cell_rows: RangeInclusive<usize>,
    cell_columns: RangeInclusive<usize>,
    /// The room the table has, which a percentage is a part of.
    room: Twips,
    /// How widths are shown: 0 in the person's unit, 1 as percentages.
    measure: usize,
    /// The alignment of the first selected cell's text when the dialog
    /// opened, and the one asked for since, if it differs. It belongs to
    /// the paragraphs, so it is not part of the draft rows.
    text_align: Align,
    new_text_align: Option<Align>,
    /// The document and selection from before Insert Table's Format…
    /// opened this dialog, so that Cancel inserts nothing.
    pub before_insert: Option<Box<(Document, Selection)>>,
    /// Why the last OK or tab change did nothing, to tell the person.
    pub refusal: Option<String>,
}

/// How the Row tab shows a height.
#[derive(PartialEq)]
struct HeightShown {
    /// None where the rows differ.
    specified: Option<bool>,
    text: String,
    rule: usize,
}

/// What every item gives for `f`, or None where they differ.
fn shared<T: PartialEq>(mut items: impl Iterator<Item = T>) -> Option<T> {
    let first = items.next()?;
    items.all(|v| v == first).then_some(first)
}

fn height_shown(rows: &[RowProps]) -> HeightShown {
    let (specified, text, rule) = match shared(rows.iter().map(|p| p.height)) {
        Some(RowHeight::Auto) => (Some(false), units::length(0), 0),
        Some(RowHeight::AtLeast(t)) => (Some(true), units::length(t), 0),
        Some(RowHeight::Exactly(t)) => (Some(true), units::length(t), 1),
        None => (None, String::new(), 0),
    };
    HeightShown {
        specified,
        text,
        rule,
    }
}

/// "Row 2:" or "Rows 2-4:".
fn span_name(one: &str, span: &RangeInclusive<usize>) -> String {
    let (a, b) = (span.start() + 1, span.end() + 1);
    if a == b {
        format!("{one} {a}:")
    } else {
        format!("{one}s {a}-{b}:")
    }
}

/// The cells of `rows` in `columns`, as far as each row has them.
fn cells_in<'a>(
    rows: &'a [RowProps],
    columns: &'a RangeInclusive<usize>,
) -> impl Iterator<Item = &'a CellProps> {
    rows.iter().flat_map(|p| {
        p.cells
            .iter()
            .enumerate()
            .filter(|(k, _)| columns.contains(k))
            .map(|(_, c)| c)
    })
}

/// The dialog for the table at the selection, or None outside a table.
pub fn table_properties(view: &DocView) -> Option<(Dialog, PropsState)> {
    let ts = table_selection(view)?;
    let paras = &view.doc.main.paras;
    let at = ts.rows[0].first;
    let rows = table::table_rows(paras, at);
    let text_width = view.doc.column_width_at(at);
    let base: Vec<RowProps> = rows
        .iter()
        .map(|r| table::row_props(paras, r, text_width))
        .collect();
    let index = |row: &Row| rows.iter().position(|r| r.end == row.end);
    let first = index(ts.rows.first()?)?;
    let last = index(ts.rows.last()?)?;
    let cells = &ts.rows[0].cells;
    let text_align = paras[cells[ts.from.min(cells.len() - 1)].0].pap.align;
    let state = PropsState {
        tab: 0,
        at,
        draft: base.clone(),
        border_edits: Vec::new(),
        base,
        rows: first..=last,
        columns: ts.from..=ts.to,
        cell_rows: first..=last,
        cell_columns: ts.from..=ts.to,
        room: room_for_table(view, at).0.max(1),
        measure: 0,
        text_align,
        new_text_align: None,
        before_insert: None,
        refusal: None,
    };
    Some((state.build(), state))
}

impl PropsState {
    /// The dialog showing the current tab of the draft.
    fn build(&self) -> Dialog {
        let mut d = Dialog::new(Cmd::TableProperties.title(), WIDTH, HEIGHT);
        d.group("", 14.0, 28.0, WIDTH - 28.0, HEIGHT - 70.0);
        let tabs = TABS.iter().map(|t| t.to_string()).collect();
        d.segmented("tab", tabs, self.tab, 36.0, 12.0, WIDTH - 72.0);
        match self.tab {
            ROW_TAB => self.row_page(&mut d),
            COLUMN_TAB => self.column_page(&mut d),
            CELL_TAB => self.cell_page(&mut d),
            ALT_TAB => self.alt_text_page(&mut d),
            _ => self.table_page(&mut d),
        }
        d.action_buttons(&[("cancel", "Cancel", 69.0, false), ("ok", "OK", 69.0, true)]);
        d.mark_shown();
        d
    }

    fn table_page(&self, d: &mut Dialog) {
        d.heading("Size", Heading::Section, LEFT, 50.0, 200.0);
        self.width_row(d, Some(self.table_width()), false, 74.0);

        d.rule(LEFT, 104.0, RIGHT - LEFT);
        d.heading("Alignment", Heading::Section, LEFT, 114.0, 120.0);
        d.segmented(
            "align",
            ["Left", "Center", "Right"].map(String::from).to_vec(),
            align_index(self.draft[0].align),
            LEFT,
            136.0,
            200.0,
        );
        d.text_in("Indent from left:", 262.0, 118.0, 130.0);
        let indent = shared(self.draft.iter().map(|p| p.indent));
        let indent = indent.map(units::length).unwrap_or_default();
        d.field("indent", &indent, 262.0, 138.0, 80.0);
        d.stepper("indent_step", "indent", StepSize::Coarse);
        d.step_below_zero("indent_step");
        // The width field is off until its box is checked.
        d.focus("indent");

        d.rule(LEFT, 172.0, RIGHT - LEFT);
        d.heading("Text Wrapping", Heading::Section, LEFT, 182.0, 160.0);
        let around = self.draft[0].float.is_some();
        d.radio("wrap_none", "None", LEFT, 206.0, 0, !around);
        d.radio("wrap_around", "Around", 104.0, 206.0, 0, around);
        d.button("positioning", "Positioning…", 262.0, 206.0, 100.0, false);
        d.enable("positioning", around);

        d.rule(LEFT, 238.0, RIGHT - LEFT);
        d.heading("Space Around Table", Heading::Section, LEFT, 248.0, 200.0);
        // The first row carries the room above, the last the room below.
        let (above, below) = self.space_around();
        d.text_in("Above:", LEFT, 272.0, 50.0);
        d.field("space_before", &units::length(above), 88.0, 270.0, 80.0);
        d.stepper("space_before_step", "space_before", StepSize::Coarse);
        d.text_in("Below:", 196.0, 272.0, 50.0);
        d.field("space_after", &units::length(below), 250.0, 270.0, 80.0);
        d.stepper("space_after_step", "space_after", StepSize::Coarse);

        d.rule(LEFT, 304.0, RIGHT - LEFT);
        d.button(
            "border",
            Cmd::BorderDialog.name(),
            LEFT,
            318.0,
            150.0,
            false,
        );
        d.button("options", "Options…", 196.0, 318.0, 90.0, false);
    }

    fn space_around(&self) -> (Twips, Twips) {
        let first = self.draft.first().map_or(0, |p| p.spacing.before);
        let last = self.draft.last().map_or(0, |p| p.spacing.after);
        (first, last)
    }

    fn row_page(&self, d: &mut Dialog) {
        let rows = &self.draft[self.rows.clone()];
        let name = span_name("Row", &self.rows);
        d.heading(&name, Heading::Section, LEFT, 50.0, 200.0);
        d.heading("Size", Heading::Section, LEFT, 74.0, 200.0);
        let shown = height_shown(rows);
        size_row(
            d,
            SizeRow {
                ids: ["height_on", "height", "rule"],
                label: "Specify height:",
                on: shown.specified,
                text: &shown.text,
                side: "Row height is:",
                options: &["At least", "Exactly"],
                selected: shown.rule,
                y: 98.0,
            },
        );

        d.rule(LEFT, 128.0, RIGHT - LEFT);
        d.heading("Options", Heading::Section, LEFT, 138.0, 200.0);
        let whole = shared(rows.iter().map(|p| p.keep_whole));
        let label = "Allow row to break across pages";
        d.check("break", label, LEFT, 162.0, whole == Some(false));
        if whole.is_none() {
            d.set_check3("break", None);
        }
        let header = shared(rows.iter().map(|p| p.repeat_header));
        let label = "Repeat as header row at the top of each page";
        d.check("header", label, LEFT, 186.0, header == Some(true));
        if header.is_none() {
            d.set_check3("header", None);
        }
        step_buttons(d, "Row", &self.rows, self.draft.len());
    }

    fn column_page(&self, d: &mut Dialog) {
        let name = span_name("Column", &self.columns);
        d.heading(&name, Heading::Section, LEFT, 50.0, 200.0);
        d.heading("Size", Heading::Section, LEFT, 74.0, 200.0);
        self.width_row(d, self.column_width(), true, 98.0);
        step_buttons(d, "Column", &self.columns, self.column_count());
    }

    fn cell_page(&self, d: &mut Dialog) {
        d.heading("Size", Heading::Section, LEFT, 50.0, 200.0);
        self.width_row(d, self.cell_width(), true, 74.0);
        d.rule(LEFT, 106.0, RIGHT - LEFT);
        d.heading("Vertical Alignment", Heading::Section, LEFT, 116.0, 200.0);
        d.segmented(
            "valign",
            ["Top", "Center", "Bottom"].map(String::from).to_vec(),
            self.shown_valign(),
            LEFT,
            138.0,
            220.0,
        );
        d.rule(LEFT, 174.0, RIGHT - LEFT);
        d.heading("Text Alignment", Heading::Section, LEFT, 184.0, 200.0);
        d.segmented(
            "halign",
            ["Left", "Centered", "Right", "Justified"]
                .map(String::from)
                .to_vec(),
            self.shown_text_align(),
            LEFT,
            206.0,
            300.0,
        );
        d.rule(LEFT, 242.0, RIGHT - LEFT);
        d.button("options", "Options…", LEFT, 256.0, 90.0, false);
    }

    fn shown_text_align(&self) -> usize {
        let align = self.new_text_align.unwrap_or(self.text_align);
        TEXT_ALIGNS.iter().position(|v| *v == align).unwrap_or(0)
    }

    /// The first selected cell's vertical alignment.
    fn shown_valign(&self) -> usize {
        let rows = &self.draft[self.cell_rows.clone()];
        let first = cells_in(rows, &self.cell_columns).next();
        first.map_or(0, |c| {
            VALIGNS.iter().position(|v| *v == c.valign).unwrap_or(0)
        })
    }

    fn column_count(&self) -> usize {
        self.draft.iter().map(|p| p.cells.len()).max().unwrap_or(1)
    }

    fn table_width(&self) -> Twips {
        self.draft.iter().map(RowProps::width).max().unwrap_or(0)
    }

    /// The width the Column tab's columns share, if they do.
    fn column_width(&self) -> Option<Twips> {
        shared(cells_in(&self.draft, &self.columns).map(|c| c.width))
    }

    /// The width the selected cells share, if they do.
    fn cell_width(&self) -> Option<Twips> {
        let rows = &self.draft[self.cell_rows.clone()];
        shared(cells_in(rows, &self.cell_columns).map(|c| c.width))
    }

    /// A width as the current page's field shows it.
    fn width_text(&self, width: Option<Twips>, measure: usize) -> String {
        match (width, measure) {
            (None, _) => String::new(),
            (Some(w), 0) => units::length(w),
            (Some(w), _) => {
                let tenths = (f64::from(w) * 1000.0 / f64::from(self.room)).round();
                format!("{}%", tenths / 10.0)
            }
        }
    }

    /// What `text` says as a width in `measure`.
    fn width_from(&self, text: &str, measure: usize) -> Option<Twips> {
        if measure == 0 {
            return units::parse_length(text);
        }
        let number = text.trim().trim_end_matches('%').trim();
        let percent: f64 = number.parse().ok()?;
        (0.0..=1000.0)
            .contains(&percent)
            .then(|| (percent * f64::from(self.room) / 100.0).round() as Twips)
    }

    fn width_row(&self, d: &mut Dialog, width: Option<Twips>, on: bool, y: f32) {
        let unit = match quill_base::settings::with(|s| s.unit) {
            Unit::Inch => "Inches",
            Unit::Cm => "Centimeters",
            Unit::Mm => "Millimeters",
            Unit::Point => "Points",
            Unit::Pica => "Picas",
        };
        size_row(
            d,
            SizeRow {
                ids: ["width_on", "width", "measure"],
                label: "Preferred width:",
                on: Some(on),
                text: &self.width_text(width, self.measure),
                side: "Measure in:",
                options: &[unit, "Percent"],
                selected: self.measure,
                y,
            },
        );
    }

    /// The widest percentage a width can be, to a tenth: 1000%, or less
    /// where that would be wider than a file can hold.
    fn most_percent(&self) -> f64 {
        let fits = f64::from(quill_core::limits::MAX_LENGTH) * 1000.0 / f64::from(self.room.max(1));
        fits.floor().min(10_000.0) / 10.0
    }

    /// The width typed on the current page, where it asks for one other
    /// than `old`.
    fn typed_width(&self, d: &Dialog, old: Option<Twips>) -> Result<Option<Twips>, Refused> {
        let text = d.field_text("width");
        let measure = d.selected("measure").min(1);
        let unchanged = text.trim() == self.width_text(old, measure);
        if !d.is_on("width_on") || text.trim().is_empty() || unchanged {
            return Ok(None);
        }
        let width = match self.width_from(&text, measure) {
            Some(w) if w <= quill_core::limits::MAX_LENGTH => w,
            _ if measure == 1 => {
                return Err(Some(format!(
                    "The width must be a percentage from 0% to {}%.",
                    self.most_percent()
                )));
            }
            found => {
                return crate::table_dialogs::in_range(
                    "The width",
                    &text,
                    found,
                    0,
                    quill_core::limits::MAX_LENGTH,
                )
                .map(|_| None);
            }
        };
        Ok((Some(width) != old).then_some(width))
    }

    /// A change that only affects how the dialog looks: a size's box turns
    /// its field and pop-up on and off, and Measure In rewrites the width.
    pub fn changed(&mut self, d: &mut Dialog, id: &str) {
        match id {
            "wrap_none" | "wrap_around" => {
                let around = d.radio_on(0) == "wrap_around";
                d.enable("positioning", around);
            }
            "height_on" | "width_on" => {
                let on = d.check3_state(id) != Some(false);
                let [field, popup] = match id {
                    "height_on" => ["height", "rule"],
                    _ => ["width", "measure"],
                };
                d.enable(field, on);
                d.enable(popup, on);
            }
            "measure" => {
                let (from, to) = (self.measure, d.selected("measure").min(1));
                let old = match self.tab {
                    COLUMN_TAB => self.column_width(),
                    CELL_TAB => self.cell_width(),
                    _ => Some(self.table_width()),
                };
                let text = d.field_text("width");
                let width = if text.trim() == self.width_text(old, from) {
                    old
                } else {
                    self.width_from(&text, from)
                };
                if from != to && width.is_some() {
                    d.set_field("width", &self.width_text(width, to));
                }
                self.measure = to;
            }
            _ => {}
        }
    }

    /// Another tab, or Previous or Next: keep what this page holds, then
    /// show the other one. A page that cannot be kept stays up.
    pub fn turn(&mut self, d: &mut Dialog, id: &str) {
        let tab = d.selected("tab").min(TABS.len() - 1);
        if let Err(why) = self.take(d) {
            self.refusal = why;
            d.set_selected("tab", self.tab);
            return;
        }
        match (id, self.tab) {
            ("tab", _) => self.tab = tab,
            (_, ROW_TAB) => self.rows = step(&self.rows, id, self.draft.len()),
            (_, COLUMN_TAB) => self.columns = step(&self.columns, id, self.column_count()),
            _ => return,
        }
        self.rebuild(d);
    }

    /// The dialog again from the draft, where it is on the screen.
    fn rebuild(&self, d: &mut Dialog) {
        let origin = d.origin;
        *d = self.build();
        d.origin = origin;
    }

    /// Put what the current page changed into the draft.
    fn take(&mut self, d: &Dialog) -> Result<(), Refused> {
        match self.tab {
            0 => self.take_table(d),
            ROW_TAB => self.take_row(d),
            COLUMN_TAB => {
                let old = self.column_width();
                let rows = 0..=self.draft.len() - 1;
                let columns = self.columns.clone();
                self.take_width(d, old, rows, columns)
            }
            CELL_TAB => self.take_cell(d),
            _ => {
                self.take_alt(d);
                Ok(())
            }
        }
    }

    fn take_table(&mut self, d: &Dialog) -> Result<(), Refused> {
        let old = self.table_width();
        if let Some(width) = self.typed_width(d, Some(old))? {
            let rows = self.draft.iter().map(|p| scaled(p, old, width)).collect();
            self.put_rows(0, rows)?;
        }
        let around = d.radio_on(0) == "wrap_around";
        if around != self.draft[0].float.is_some() {
            let float = around.then(TableFloat::default);
            self.draft.iter_mut().for_each(|p| p.float = float);
        }
        let align = d.selected("align").min(2);
        if align != align_index(self.draft[0].align) {
            self.draft.iter_mut().for_each(|p| p.align = ALIGNS[align]);
        }
        if d.field_edited("indent") && !d.field_text("indent").trim().is_empty() {
            let old = shared(self.draft.iter().map(|p| p.indent));
            let indent = parse(
                &d.field_text("indent"),
                old,
                "The indent",
                (-MAX_TABLE_INDENT, MAX_TABLE_INDENT),
            )?;
            self.draft.iter_mut().for_each(|p| p.indent = indent);
        }
        let (above, below) = self.space_around();
        if let Some(v) = typed_space(d, "space_before", above, "The space above the table")?
            && let Some(row) = self.draft.first_mut()
        {
            row.spacing.before = v;
        }
        if let Some(v) = typed_space(d, "space_after", below, "The space below the table")?
            && let Some(row) = self.draft.last_mut()
        {
            row.spacing.after = v;
        }
        Ok(())
    }

    /// Put `rows` into the draft from row `first`, unless a cell they
    /// change would be too narrow for itself or its text.
    fn put_rows(&mut self, first: usize, mut rows: Vec<RowProps>) -> Result<(), Refused> {
        let before = &self.draft[first..first + rows.len()];
        for (old, new) in before.iter().zip(&mut rows) {
            for k in 0..new.cells.len() {
                let (was, mut width) = (old.cells[k].width, new.cells[k].width);
                let least = new.narrowest(k);
                // The narrowest width as the dialog shows it, which is
                // rounded, means the narrowest itself.
                if width != was && width < least && units::length(width) == units::length(least) {
                    width = least;
                    new.cells[k].width = least;
                }
                if width < was && width < least {
                    return Err(Some(too_narrow(least)));
                }
                let squeezed = width != was || new.padding_wanted(k) != old.padding_wanted(k);
                if squeezed && !new.padding_fits(k) {
                    return Err(Some(padding_too_wide(width)));
                }
            }
        }
        for (at, row) in rows.into_iter().enumerate() {
            self.draft[first + at] = row;
        }
        Ok(())
    }

    fn take_row(&mut self, d: &Dialog) -> Result<(), Refused> {
        let rows = &mut self.draft[self.rows.clone()];
        let shown = height_shown(rows);
        let now = HeightShown {
            specified: d.check3_state("height_on"),
            text: d.field_text("height"),
            rule: d.selected("rule").min(1),
        };
        if now != shown
            && let Some(height) = height_asked(&now, rows)?
        {
            rows.iter_mut().for_each(|p| p.height = height);
        }
        if let Some(on) = d.check3_state("header")
            && Some(on) != shared(rows.iter().map(|p| p.repeat_header))
        {
            rows.iter_mut().for_each(|p| p.repeat_header = on);
        }
        if let Some(may_break) = d.check3_state("break")
            && Some(!may_break) != shared(rows.iter().map(|p| p.keep_whole))
        {
            rows.iter_mut().for_each(|p| p.keep_whole = !may_break);
        }
        Ok(())
    }

    fn take_cell(&mut self, d: &Dialog) -> Result<(), Refused> {
        let old = self.cell_width();
        self.take_width(d, old, self.cell_rows.clone(), self.cell_columns.clone())?;
        let across = d.selected("halign").min(3);
        if across != self.shown_text_align() {
            // Back to what it opened with leaves cells that differ alone.
            let align = TEXT_ALIGNS[across];
            self.new_text_align = (align != self.text_align).then_some(align);
        }
        let at = d.selected("valign").min(2);
        if at != self.shown_valign() {
            for row in self.cell_rows.clone() {
                for k in self.cell_columns.clone() {
                    if let Some(cell) = self.draft[row].cells.get_mut(k) {
                        cell.valign = VALIGNS[at];
                    }
                }
            }
        }
        Ok(())
    }

    /// A width typed for the cells of `rows` in `columns`.
    fn take_width(
        &mut self,
        d: &Dialog,
        old: Option<Twips>,
        rows: RangeInclusive<usize>,
        columns: RangeInclusive<usize>,
    ) -> Result<(), Refused> {
        let Some(width) = self.typed_width(d, old)? else {
            return Ok(());
        };
        let mut changed = self.draft[rows.clone()].to_vec();
        for p in &mut changed {
            for k in columns.clone() {
                if let Some(cell) = p.cells.get_mut(k) {
                    cell.width = width;
                }
            }
        }
        self.put_rows(*rows.start(), changed)
    }

    /// The table's alternative text goes on its first row.
    fn take_alt(&mut self, d: &Dialog) {
        if !d.field_edited("alt_title") && !d.field_edited("alt_description") {
            return;
        }
        // A field left alone keeps its text exactly, spaces and all.
        let was = table::alt_text(&self.draft).map(|a| (**a).clone());
        let was = was.unwrap_or_default();
        let value = |id, most, old: String| -> String {
            if d.field_edited(id) {
                d.field_text(id).trim().chars().take(most).collect()
            } else {
                old
            }
        };
        let alt = TableAlt::new(
            value("alt_title", MAX_NAME, was.title),
            value("alt_description", MAX_PICTURE_TEXT, was.description),
        );
        self.draft.iter_mut().for_each(|p| p.alt = None);
        self.draft[0].alt = alt;
    }

    fn alt_text_page(&self, d: &mut Dialog) {
        let alt = table::alt_text(&self.draft).map(|a| (**a).clone());
        let alt = alt.unwrap_or_default();
        let w = RIGHT - LEFT;
        d.heading("Title", Heading::Section, LEFT, 50.0, 100.0);
        d.field("alt_title", &alt.title, LEFT, 70.0, w);
        d.heading("Description", Heading::Section, LEFT, 102.0, 160.0);
        d.field_wrapped("alt_description", &alt.description, LEFT, 122.0, w, 130.0);
        let notes = [
            (
                "alt_note1",
                "A title and description let a screen reader say what a table is about",
                266.0,
            ),
            (
                "alt_note2",
                "to someone who cannot see it or finds it hard to follow.",
                280.0,
            ),
            (
                "alt_note3",
                "Say what the table compares and what to take from it, rather than",
                302.0,
            ),
            ("alt_note4", "repeating every cell.", 316.0),
        ];
        for (id, text, y) in notes {
            d.note(id, text, LEFT, y, w);
        }
    }

    /// A temporary view showing borders already accepted in the child dialog.
    pub(crate) fn border_view(&self, view: &DocView) -> Option<DocView> {
        if self.border_edits.is_empty() {
            return None;
        }
        let mut draft = DocView::new(view.doc.snapshot_for_save(), String::new());
        draft.sel = view.sel;
        for edit in &self.border_edits {
            edit.apply(&mut draft);
        }
        Some(draft)
    }

    /// OK: write what differs from the table as it opened, as one change.
    pub fn apply(&mut self, d: &Dialog, view: &mut DocView) -> bool {
        if let Err(why) = self.take(d) {
            self.refusal = why;
            return false;
        }
        let paras = &view.doc.main.paras;
        let text_width = view.doc.column_width_at(self.at);
        // Apply only the settings changed in this dialog.
        let changes: Vec<(usize, RowProps)> = table::table_rows(paras, self.at)
            .iter()
            .zip(self.base.iter().zip(&self.draft))
            .filter(|(_, (base, draft))| base != draft)
            .map(|(row, (base, draft))| {
                let mut now = table::row_props(paras, row, text_width);
                carry_over(base, draft, &mut now);
                (row.end, now)
            })
            .collect();
        if changes.is_empty() && self.new_text_align.is_none() && self.border_edits.is_empty() {
            return true;
        }
        let widths: Vec<(usize, Twips)> =
            changes.iter().map(|(end, p)| (*end, p.width())).collect();
        let before = widest_after(view, self.at, &[]);
        let after = widest_after(view, self.at, &widths);
        if after > before && !confirm_wider(view, self.at, before, after, "Apply") {
            return false;
        }
        view.doc.begin(Cmd::TableProperties.title(), view.sel);
        for (end, mut props) in changes {
            // A file cannot hold more than the limits allow, so what the
            // dialog writes is held to them too.
            props.keep_in_bounds();
            view.doc.set_row(StoryId::Main, end, props);
        }
        for edit in &self.border_edits {
            edit.apply(view);
        }
        if let Some(align) = self.new_text_align {
            self.align_text(view, align);
        }
        let sel = view.sel;
        view.doc.commit(sel);
        true
    }

    /// Align the text of the selected cells, in the open undo step.
    fn align_text(&self, view: &mut DocView, align: Align) {
        let rows = table::table_rows(&view.doc.main.paras, self.at);
        for row in rows.get(self.cell_rows.clone()).unwrap_or_default() {
            for k in self.cell_columns.clone() {
                if let Some(&(a, b)) = row.cells.get(k) {
                    view.doc
                        .format_paras(StoryId::Main, a, b, |pap| pap.align = align);
                }
            }
        }
    }

    /// Cancel: take away the table this dialog was opened to format.
    pub fn discard_insert(&mut self, view: &mut DocView) {
        if let Some(before) = self.before_insert.take() {
            let (doc, selection) = *before;
            view.doc = doc;
            view.sel = selection;
            view.invalidate_layout();
        }
    }
}

/// Copy onto `now` each setting `draft` has changed from `base`.
fn carry_over(base: &RowProps, draft: &RowProps, now: &mut RowProps) {
    macro_rules! carry {
        ($from:expr, $to:expr, $into:expr) => {
            if $to != $from {
                $into = $to.clone();
            }
        };
    }
    carry!(base.align, draft.align, now.align);
    carry!(base.indent, draft.indent, now.indent);
    carry!(base.height, draft.height, now.height);
    carry!(base.repeat_header, draft.repeat_header, now.repeat_header);
    carry!(base.keep_whole, draft.keep_whole, now.keep_whole);
    carry!(base.alt, draft.alt, now.alt);
    carry!(base.float, draft.float, now.float);
    carry!(base.gap, draft.gap, now.gap);
    carry!(base.cell_spacing, draft.cell_spacing, now.cell_spacing);
    carry!(base.outline, draft.outline, now.outline);
    carry!(
        base.spacing.before,
        draft.spacing.before,
        now.spacing.before
    );
    carry!(base.spacing.after, draft.spacing.after, now.spacing.after);
    carry!(
        base.spacing.pad_top,
        draft.spacing.pad_top,
        now.spacing.pad_top
    );
    carry!(
        base.spacing.pad_bottom,
        draft.spacing.pad_bottom,
        now.spacing.pad_bottom
    );
    let cells = now
        .cells
        .iter_mut()
        .zip(base.cells.iter().zip(&draft.cells));
    for (now, (base, draft)) in cells {
        carry!(base.width, draft.width, now.width);
        carry!(base.valign, draft.valign, now.valign);
        carry!(base.pad, draft.pad, now.pad);
        // Cell spacing taken away puts the outline on the edge cells.
        carry!(base.borders, draft.borders, now.borders);
    }
}

/// Row `p`, of a table `from` wide, as it is when the table is `to` wide:
/// its boundaries move in proportion, so columns that line up still do.
fn scaled(p: &RowProps, from: Twips, to: Twips) -> RowProps {
    let from = i64::from(from.max(1));
    let at = |x: i64| (x * i64::from(to) + from / 2) / from;
    let mut row = p.clone();
    let mut edge = 0i64;
    for cell in &mut row.cells {
        let next = edge + i64::from(cell.width);
        cell.width = (at(next) - at(edge)).clamp(0, i64::from(Twips::MAX)) as Twips;
        edge = next;
    }
    row
}

/// The height the Row tab asks for, or None to leave the rows as they are.
fn height_asked(now: &HeightShown, rows: &[RowProps]) -> Result<Option<RowHeight>, Refused> {
    if now.specified == Some(false) {
        return Ok(Some(RowHeight::Auto));
    }
    // Rows that differ, with no height typed: leave them.
    if now.text.trim().is_empty() {
        return Ok(None);
    }
    let old = shared(rows.iter().map(|p| p.height)).map(|h| match h {
        RowHeight::Auto => 0,
        RowHeight::AtLeast(t) | RowHeight::Exactly(t) => t,
    });
    let by = parse(&now.text, old, "The row height", (0, MAX_LENGTH))?;
    // No height at all is as tall as the text needs.
    Ok(Some(match now.rule {
        _ if by == 0 => RowHeight::Auto,
        1 => RowHeight::Exactly(by),
        _ => RowHeight::AtLeast(by),
    }))
}

fn align_index(a: Align) -> usize {
    ALIGNS.iter().position(|v| *v == a).unwrap_or(0)
}

/// A length field's value; a field showing `old` reads back as exactly that.
/// Text that is a measurement but outside `lowest..=highest` is refused
/// with a warning naming `what` and the range in the unit typed.
fn parse(
    text: &str,
    old: Option<Twips>,
    what: &str,
    range: (Twips, Twips),
) -> Result<Twips, Refused> {
    let value = match old {
        Some(old) => units::parse_length_from(text, old),
        None => units::parse_length(text),
    };
    // A value the table already has is not refused for being past a limit
    // that only the dialog holds.
    if value.is_some() && value == old {
        return Ok(value.unwrap_or_default());
    }
    crate::table_dialogs::in_range(what, text, value, range.0, range.1)
}

/// Room above or below the table, where its field asks for a change.
fn typed_space(d: &Dialog, id: &str, old: Twips, what: &str) -> Result<Option<Twips>, Refused> {
    let text = d.field_text(id);
    if !d.field_edited(id) || text.trim().is_empty() {
        return Ok(None);
    }
    Ok(Some(parse(&text, Some(old), what, (0, MAX_LENGTH))?))
}

/// The row or column before or after `span`.
fn step(span: &RangeInclusive<usize>, id: &str, count: usize) -> RangeInclusive<usize> {
    let to = match id {
        "prev" => span.start().saturating_sub(1),
        _ => (span.end() + 1).min(count - 1),
    };
    to..=to
}

fn step_buttons(d: &mut Dialog, what: &str, span: &RangeInclusive<usize>, count: usize) {
    let y = HEIGHT - 80.0;
    let (prev, next) = (format!("Previous {what}"), format!("Next {what}"));
    d.button("prev", &prev, WIDTH / 2.0 - 124.0, y, 120.0, false);
    d.button("next", &next, WIDTH / 2.0 + 4.0, y, 120.0, false);
    d.enable("prev", *span.start() > 0);
    d.enable("next", span.end() + 1 < count);
}

/// A size on a page: a box that turns it on, its field, and a pop-up
/// saying how the number is meant.
struct SizeRow<'a> {
    /// The box, the field and the pop-up.
    ids: [&'static str; 3],
    label: &'a str,
    /// None where the rows differ.
    on: Option<bool>,
    text: &'a str,
    /// The pop-up's own label.
    side: &'a str,
    options: &'a [&'a str],
    selected: usize,
    y: f32,
}

fn size_row(d: &mut Dialog, row: SizeRow) {
    let [check, field, popup] = row.ids;
    d.check(check, row.label, LEFT, row.y, row.on == Some(true));
    if row.on.is_none() {
        d.set_check3(check, None);
    }
    d.field(field, row.text, 148.0, row.y - 2.0, 58.0);
    let step = if field == "height" {
        "height_step"
    } else {
        "width_step"
    };
    d.stepper(step, field, StepSize::Coarse);
    d.text_in(row.side, 230.0, row.y, 88.0);
    d.popup(popup, row.options, row.selected, 318.0, row.y - 2.0, 80.0);
    if popup == "measure" {
        d.step_percent_with(step, popup);
    }
    d.enable(field, row.on != Some(false));
    d.enable(popup, row.on != Some(false));
}

#[cfg(test)]
mod tests {
    use super::*;
    use quill_core::props::Padding;
    use quill_core::{Document, FrameH, FrameV, Position, Selection};
    use quill_view::questions;
    use quill_widgets::dialog::Outcome;

    /// A table of two rows of three 2000-twip cells, the cursor in the
    /// first.
    fn view() -> DocView {
        let mut v = DocView::new(Document::new(), "T".into());
        let (mut d, st) = crate::table_dialogs::insert_table(&v);
        d.set_field("rows", "2");
        d.set_field("cols", "3");
        d.set_field("width", &units::length(2000));
        assert!(crate::table_dialogs::insert_apply(&st, &d, &mut v));
        v.set_selection(Selection::caret(Position::new(0, 0)));
        v
    }

    fn rows(v: &DocView) -> Vec<RowProps> {
        let paras = &v.doc.main.paras;
        let width = v.doc.column_width_at(0);
        table::table_rows(paras, 0)
            .iter()
            .map(|r| table::row_props(paras, r, width))
            .collect()
    }

    fn show_tab(st: &mut PropsState, d: &mut Dialog, tab: usize) {
        d.set_selected("tab", tab);
        st.turn(d, "tab");
        assert_eq!(st.refusal, None);
    }

    #[test]
    fn every_tab_is_native_on_the_mac_and_titled_like_its_command() {
        let v = view();
        let (mut d, mut st) = table_properties(&v).unwrap();
        for tab in 0..TABS.len() {
            show_tab(&mut st, &mut d, tab);
            assert_eq!(d.title, "Table Properties");
            assert!(!d.needs_canvas(), "tab {tab}");
            #[cfg(target_os = "macos")]
            assert!(quill_widgets::mac_dialog::supported(&d), "tab {tab}");
            for item in &d.items {
                let r = item.rect;
                assert!(r.x >= 0.0 && r.right() <= WIDTH, "tab {tab} {}", item.id);
                assert!(r.y >= 0.0 && r.y + r.h <= HEIGHT, "tab {tab} {}", item.id);
            }
        }
    }

    #[test]
    fn ok_after_looking_at_every_tab_changes_nothing() {
        let mut v = view();
        let before = v.doc.main.paras.clone();
        let (mut d, mut st) = table_properties(&v).unwrap();
        for tab in [1, 2, 3, 4, 0] {
            show_tab(&mut st, &mut d, tab);
        }
        assert!(st.apply(&d, &mut v));
        assert_eq!(v.doc.main.paras, before);
    }

    #[test]
    fn changes_on_several_tabs_are_one_undo_step() {
        let mut v = view();
        let before = rows(&v);
        let (mut d, mut st) = table_properties(&v).unwrap();
        d.set_selected("align", 1);
        d.set_field("indent", &units::length(360));
        show_tab(&mut st, &mut d, ROW_TAB);
        d.set_on("height_on", true);
        st.changed(&mut d, "height_on");
        assert!(d.is_enabled("height"));
        d.set_field("height", &units::length(720));
        d.set_selected("rule", 1);
        d.set_on("header", true);
        st.turn(&mut d, "next");
        assert_eq!(d.items.iter().filter(|i| i.label == "Row 2:").count(), 1);
        assert!(!d.is_enabled("next"));
        show_tab(&mut st, &mut d, COLUMN_TAB);
        st.turn(&mut d, "next");
        d.set_field("width", &units::length(1440));
        show_tab(&mut st, &mut d, CELL_TAB);
        d.set_selected("valign", 2);
        assert!(st.apply(&d, &mut v));
        let after = rows(&v);
        for p in &after {
            assert_eq!((p.align, p.indent), (Align::Center, 360));
            assert_eq!(p.cells[1].width, 1440);
            assert_eq!(p.cells[0].width, before[0].cells[0].width);
        }
        assert_eq!(after[0].height, RowHeight::Exactly(720));
        assert!(after[0].repeat_header);
        assert_eq!(after[1].height, RowHeight::Auto);
        assert!(!after[1].repeat_header);
        assert_eq!(after[0].cells[0].valign, VAlign::Bottom);
        assert_eq!(after[1].cells[0].valign, VAlign::Top);
        let mut clip = quill_view::docview::Clipboard::new();
        v.exec(quill_base::commands::Cmd::Undo, false, &mut clip);
        assert_eq!(rows(&v), before);
    }

    #[test]
    fn rows_that_differ_keep_their_heights_unless_one_is_given() {
        let mut v = view();
        let (mut d, mut st) = table_properties(&v).unwrap();
        show_tab(&mut st, &mut d, ROW_TAB);
        d.set_on("height_on", true);
        d.set_field("height", &units::length(720));
        assert!(st.apply(&d, &mut v));
        let end = v.doc.main.paras.len() - 2;
        v.set_selection(Selection::new(Position::new(0, 0), Position::new(end, 0)));
        let before = rows(&v);
        let (mut d, mut st) = table_properties(&v).unwrap();
        show_tab(&mut st, &mut d, ROW_TAB);
        assert_eq!(d.check3_state("height_on"), None);
        assert!(st.apply(&d, &mut v));
        assert_eq!(rows(&v), before);
        d.set_on("height_on", false);
        assert!(st.apply(&d, &mut v));
        assert!(rows(&v).iter().all(|p| p.height == RowHeight::Auto));
    }

    #[test]
    fn a_row_height_of_nothing_is_as_tall_as_the_text() {
        let mut v = view();
        let (mut d, mut st) = table_properties(&v).unwrap();
        show_tab(&mut st, &mut d, ROW_TAB);
        d.set_on("height_on", true);
        d.set_field("height", &units::length(720));
        d.set_selected("rule", 1);
        assert!(st.apply(&d, &mut v));
        assert_eq!(rows(&v)[0].height, RowHeight::Exactly(720));
        let (mut d, mut st) = table_properties(&v).unwrap();
        show_tab(&mut st, &mut d, ROW_TAB);
        d.set_field("height", "0");
        assert!(st.apply(&d, &mut v));
        assert_eq!(rows(&v)[0].height, RowHeight::Auto);
    }

    #[test]
    fn a_width_too_narrow_stays_on_its_page_and_says_why() {
        let v = view();
        let (mut d, mut st) = table_properties(&v).unwrap();
        show_tab(&mut st, &mut d, COLUMN_TAB);
        d.set_field("width", &units::length(10));
        d.set_selected("tab", 0);
        st.turn(&mut d, "tab");
        assert!(st.refusal.take().unwrap().contains("narrower"));
        assert_eq!(d.selected("tab"), COLUMN_TAB);
    }

    #[test]
    fn the_arrows_step_the_fields_and_follow_them_off() {
        let v = view();
        let (mut d, _) = table_properties(&v).unwrap();
        assert_eq!(d.step("indent_step", false), Outcome::Changed("indent"));
        assert_eq!(d.field_text("indent"), "-0.1 in");
        // The width is off until its box is checked.
        assert!(!d.is_enabled("width_step"));
        assert_eq!(d.step("width_step", true), Outcome::None);
        d.set_on("width_on", true);
        d.enable("width", true);
        d.set_selected("measure", 1);
        d.set_field("width", "40");
        assert_eq!(d.step("width_step", true), Outcome::Changed("width"));
        assert_eq!(d.field_text("width"), "41%");
    }

    #[test]
    fn a_column_goes_as_narrow_as_its_margins_and_a_point_of_text() {
        let mut v = view();
        let least = rows(&v)[0].narrowest(0);
        assert_eq!(least, rows(&v)[0].gap + 20);
        let (mut d, mut st) = table_properties(&v).unwrap();
        show_tab(&mut st, &mut d, COLUMN_TAB);
        // Typed as the dialog would show it, which is rounded.
        d.set_field("width", &units::length(least));
        assert!(st.apply(&d, &mut v));
        assert!(rows(&v).iter().all(|p| p.cells[0].width == least));
    }

    #[test]
    fn declining_a_wider_table_leaves_it_alone() {
        let mut v = view();
        let before = rows(&v);
        let (mut d, mut st) = table_properties(&v).unwrap();
        show_tab(&mut st, &mut d, COLUMN_TAB);
        d.set_field("width", "20 in");
        questions::set_test_answer(false);
        assert!(!st.apply(&d, &mut v));
        questions::set_test_answer(true);
        assert_eq!(rows(&v), before);
    }

    #[test]
    fn a_percentage_wider_than_a_file_can_hold_is_refused() {
        let mut v = view();
        let before = rows(&v);
        let (mut d, mut st) = table_properties(&v).unwrap();
        show_tab(&mut st, &mut d, COLUMN_TAB);
        d.set_on("width_on", true);
        st.changed(&mut d, "width_on");
        d.set_selected("measure", 1);
        st.changed(&mut d, "measure");
        let most = st.most_percent();
        assert!(most < 1000.0, "{most}");
        d.set_field("width", &format!("{}%", most + 0.1));
        assert!(!st.apply(&d, &mut v));
        let why = st.refusal.take().unwrap();
        assert_eq!(
            why,
            format!("The width must be a percentage from 0% to {most}%.")
        );
        assert_eq!(rows(&v), before);
        assert_eq!(v.doc.undo_label(), Some("Insert Table"));
        // The widest it offers is taken as typed.
        d.set_field("width", &format!("{most}%"));
        assert!(st.apply(&d, &mut v));
        let width = rows(&v)[0].cells[0].width;
        assert!(width <= quill_core::limits::MAX_LENGTH);
        assert!(width > quill_core::limits::MAX_LENGTH - 20, "{width}");
    }

    /// Click None or Around under Text Wrapping.
    fn wrap(d: &mut Dialog, around: bool) {
        d.set_on("wrap_none", !around);
        d.set_on("wrap_around", around);
    }

    #[test]
    fn text_wrapping_and_positioning_float_the_table() {
        let mut v = view();
        let (mut d, mut st) = table_properties(&v).unwrap();
        assert!(!d.is_enabled("positioning"));
        wrap(&mut d, true);
        st.changed(&mut d, "wrap_around");
        assert!(d.is_enabled("positioning"));
        let (mut sub, which) = st.options(&mut d, "positioning").unwrap();
        assert_eq!(sub.title, "Table Positioning");
        assert!(!sub.needs_canvas());
        #[cfg(target_os = "macos")]
        assert!(quill_widgets::mac_dialog::supported(&sub));
        assert_eq!(sub.field_text("h"), "Left");
        sub.set_field("h", "Right");
        sub.set_field("v", &units::length(720));
        sub.set_field("left", &units::length(288));
        assert!(st.take_options(&sub, which));
        assert!(st.apply(&d, &mut v));
        let want = TableFloat {
            h: FrameH::Right,
            v: FrameV::At(720),
            from_text: Padding {
                left: 288,
                ..TableFloat::default().from_text
            },
            ..Default::default()
        };
        assert!(rows(&v).iter().all(|p| p.float == Some(want)));
        // Opened and closed again, nothing changes.
        let before = v.doc.main.paras.clone();
        let (mut d, mut st) = table_properties(&v).unwrap();
        let (sub, which) = st.options(&mut d, "positioning").unwrap();
        assert!(st.take_options(&sub, which));
        assert!(st.apply(&d, &mut v));
        assert_eq!(v.doc.main.paras, before);
        // None puts it back in the text.
        let (mut d, mut st) = table_properties(&v).unwrap();
        wrap(&mut d, false);
        assert!(st.apply(&d, &mut v));
        assert!(rows(&v).iter().all(|p| p.float.is_none()));
    }

    #[test]
    fn a_preferred_table_width_scales_its_columns_in_percent_or_length() {
        let mut v = view();
        let room = room_for_table(&v, 0).0;
        let (mut d, mut st) = table_properties(&v).unwrap();
        assert!(!d.is_on("width_on") && !d.is_enabled("width"));
        d.set_on("width_on", true);
        st.changed(&mut d, "width_on");
        d.set_selected("measure", 1);
        st.changed(&mut d, "measure");
        assert!(d.field_text("width").ends_with('%'));
        d.set_field("width", "50%");
        assert!(st.apply(&d, &mut v));
        for p in rows(&v) {
            assert!((p.width() - room / 2).abs() <= 1, "{} {room}", p.width());
            let widths: Vec<Twips> = p.cells.iter().map(|c| c.width).collect();
            assert!(widths.iter().all(|w| (w - widths[0]).abs() <= 1));
        }
    }

    #[test]
    fn switching_the_measure_and_back_changes_no_width() {
        let mut v = view();
        let before = v.doc.main.paras.clone();
        let (mut d, mut st) = table_properties(&v).unwrap();
        for tab in [0, COLUMN_TAB, CELL_TAB] {
            show_tab(&mut st, &mut d, tab);
            d.set_on("width_on", true);
            for measure in [1, 0, 1] {
                d.set_selected("measure", measure);
                st.changed(&mut d, "measure");
            }
        }
        assert!(st.apply(&d, &mut v));
        assert_eq!(v.doc.main.paras, before);
    }

    #[test]
    fn an_unchecked_width_box_leaves_the_widths() {
        let mut v = view();
        let before = v.doc.main.paras.clone();
        let (mut d, mut st) = table_properties(&v).unwrap();
        show_tab(&mut st, &mut d, COLUMN_TAB);
        d.set_field("width", &units::length(1440));
        d.set_on("width_on", false);
        assert!(st.apply(&d, &mut v));
        assert_eq!(v.doc.main.paras, before);
    }

    #[test]
    fn row_breaking_and_alt_text_are_applied_and_shown_again() {
        let mut v = view();
        let (mut d, mut st) = table_properties(&v).unwrap();
        show_tab(&mut st, &mut d, ROW_TAB);
        assert!(d.is_on("break"));
        d.set_on("break", false);
        show_tab(&mut st, &mut d, ALT_TAB);
        d.set_field("alt_title", " Prices ");
        d.set_field("alt_description", "What each plan costs.");
        assert!(st.apply(&d, &mut v));
        let after = rows(&v);
        assert!(after[0].keep_whole && !after[1].keep_whole);
        let alt = table::alt_text(&after).unwrap();
        assert_eq!(alt.title, "Prices");
        assert_eq!(alt.description, "What each plan costs.");
        let (mut d, mut st) = table_properties(&v).unwrap();
        show_tab(&mut st, &mut d, ALT_TAB);
        assert_eq!(d.field_text("alt_title"), "Prices");
        d.set_field("alt_title", "");
        d.set_field("alt_description", "");
        assert!(st.apply(&d, &mut v));
        assert!(table::alt_text(&rows(&v)).is_none());
    }

    #[test]
    fn editing_one_alt_text_field_leaves_the_other_as_it_was() {
        let mut v = view();
        // A title with spaces round it, as a file can have.
        let end = table::table_rows(&v.doc.main.paras, 0)[0].end;
        let mut first = rows(&v).remove(0);
        first.alt = TableAlt::new("  Prices  ".into(), "Old".into());
        v.doc.set_row(StoryId::Main, end, first);
        let (mut d, mut st) = table_properties(&v).unwrap();
        show_tab(&mut st, &mut d, ALT_TAB);
        d.set_field("alt_description", " New ");
        assert!(st.apply(&d, &mut v));
        let alt = table::alt_text(&rows(&v)).unwrap().clone();
        assert_eq!(alt.title, "  Prices  ");
        assert_eq!(alt.description, "New");
    }

    /// Open the Options dialog of `tab`.
    fn options(st: &mut PropsState, d: &mut Dialog, tab: usize) -> (Dialog, OptionsFor) {
        show_tab(st, d, tab);
        let (sub, which) = st.options(d, "options").unwrap();
        assert!(!sub.needs_canvas());
        #[cfg(target_os = "macos")]
        assert!(quill_widgets::mac_dialog::supported(&sub));
        (sub, which)
    }

    #[test]
    fn table_and_cell_margins_go_through_the_options_dialogs() {
        let mut v = view();
        let before = v.doc.main.paras.clone();
        let (mut d, mut st) = table_properties(&v).unwrap();
        for tab in [0, CELL_TAB] {
            let (sub, which) = options(&mut st, &mut d, tab);
            assert!(st.take_options(&sub, which));
        }
        assert!(st.apply(&d, &mut v));
        assert_eq!(v.doc.main.paras, before, "OK alone changes nothing");

        let (mut d, mut st) = table_properties(&v).unwrap();
        let (mut sub, which) = options(&mut st, &mut d, 0);
        assert_eq!(sub.title, "Table Options");
        sub.set_field("top", &units::length(144));
        sub.set_field("sides", &units::length(216));
        assert!(st.take_options(&sub, which));
        let (mut sub, which) = options(&mut st, &mut d, CELL_TAB);
        assert_eq!(sub.title, "Cell Options");
        assert!(sub.is_on("same") && !sub.is_enabled("pad_left"));
        sub.set_on("same", false);
        options_changed(&mut sub, "same");
        sub.set_field("pad_left", &units::length(72));
        assert!(st.take_options(&sub, which));
        assert!(st.apply(&d, &mut v));
        let after = rows(&v);
        assert!(
            after
                .iter()
                .all(|p| p.gap == 432 && p.spacing.pad_top == 144)
        );
        assert_eq!(after[0].cells[0].pad.left, Some(72));
        assert_eq!(after[0].cells[0].pad.top, None);
        assert_eq!(after[0].cells[1].pad, Default::default());

        let (mut d, mut st) = table_properties(&v).unwrap();
        let (mut sub, which) = options(&mut st, &mut d, CELL_TAB);
        assert!(!sub.is_on("same"));
        sub.set_on("same", true);
        assert!(st.take_options(&sub, which));
        assert!(st.apply(&d, &mut v));
        assert_eq!(rows(&v)[0].cells[0].pad, Default::default());
    }

    #[test]
    fn cell_spacing_is_turned_on_changed_and_off_in_table_options() {
        let mut v = view();
        let before = v.doc.main.paras.clone();
        let edge = rows(&v)[0].cells[0].borders.top;
        let (mut d, mut st) = table_properties(&v).unwrap();
        let (mut sub, which) = options(&mut st, &mut d, 0);
        assert!(!sub.is_on("spaced") && !sub.is_enabled("spacing"));
        // Checking the box offers Word's usual spacing.
        sub.set_on("spaced", true);
        options_changed(&mut sub, "spaced");
        assert!(sub.is_enabled("spacing"));
        assert_eq!(sub.field_text("spacing"), units::length(29));
        assert!(st.take_options(&sub, which));
        assert!(st.apply(&d, &mut v));
        let after = rows(&v);
        assert!(after.iter().all(|p| p.cell_spacing == 29));
        // The outline is the table's edge as it was.
        assert_eq!(after[0].outline.top, edge);

        // OK with the spacing shown changes nothing; a new one is taken.
        let (mut d, mut st) = table_properties(&v).unwrap();
        let (sub, which) = options(&mut st, &mut d, 0);
        assert!(sub.is_on("spaced") && st.take_options(&sub, which));
        assert!(st.apply(&d, &mut v));
        assert!(rows(&v).iter().all(|p| p.cell_spacing == 29));
        let (mut d, mut st) = table_properties(&v).unwrap();
        let (mut sub, which) = options(&mut st, &mut d, 0);
        sub.set_field("spacing", &units::length(72));
        assert!(st.take_options(&sub, which));
        assert!(st.apply(&d, &mut v));
        assert!(rows(&v).iter().all(|p| p.cell_spacing == 72));
        let (mut d, mut st) = table_properties(&v).unwrap();
        let (mut sub, which) = options(&mut st, &mut d, 0);
        sub.set_field("spacing", "30 in");
        assert!(!st.take_options(&sub, which), "too much spacing is refused");

        // Unchecked, the outline goes back on the edge cells.
        let (mut d, mut st) = table_properties(&v).unwrap();
        let (mut sub, which) = options(&mut st, &mut d, 0);
        sub.set_on("spaced", false);
        options_changed(&mut sub, "spaced");
        assert!(st.take_options(&sub, which));
        assert!(st.apply(&d, &mut v));
        assert_eq!(v.doc.main.paras, before);
    }

    #[test]
    fn space_around_the_table_and_text_alignment_are_applied() {
        let mut v = view();
        // Rows that differ keep their own indent when other things change.
        let (mut d, mut st) = table_properties(&v).unwrap();
        st.draft[1].indent = 200;
        assert!(st.apply(&d, &mut v));
        let (mut d2, mut st2) = table_properties(&v).unwrap();
        d2.set_field("space_before", &units::length(360));
        d2.set_field("space_after", &units::length(720));
        show_tab(&mut st2, &mut d2, CELL_TAB);
        assert_eq!(d2.selected("halign"), 0);
        d2.set_selected("halign", 1);
        let before = v.doc.main.paras.clone();
        assert!(st2.apply(&d2, &mut v));
        let after = rows(&v);
        assert_eq!(after[0].spacing.before, 360);
        assert_eq!(after[1].spacing.after, 720);
        assert_eq!(after[1].indent, 200);
        let paras = &v.doc.main.paras;
        assert_eq!(paras[0].pap.align, Align::Center, "the selected cell");
        assert_eq!(paras[1].pap.align, Align::Left, "and no other");
        let mut clip = quill_view::docview::Clipboard::new();
        v.exec(quill_base::commands::Cmd::Undo, false, &mut clip);
        assert_eq!(v.doc.main.paras, before, "one undo step");
        // Another alignment and back again changes nothing.
        show_tab(&mut st, &mut d, CELL_TAB);
        let (mut d, mut st) = table_properties(&v).unwrap();
        show_tab(&mut st, &mut d, CELL_TAB);
        d.set_selected("halign", 2);
        show_tab(&mut st, &mut d, 0);
        show_tab(&mut st, &mut d, CELL_TAB);
        assert_eq!(d.selected("halign"), 2);
        d.set_selected("halign", 0);
        assert!(st.apply(&d, &mut v));
        assert_eq!(v.doc.main.paras, before);
    }

    #[test]
    fn margins_that_leave_no_room_for_text_are_refused() {
        let v = view();
        let (mut d, mut st) = table_properties(&v).unwrap();
        let (mut sub, which) = options(&mut st, &mut d, 0);
        sub.set_field("sides", "3 in");
        assert!(!st.take_options(&sub, which));
        assert!(st.refusal.take().unwrap().contains("padding"));
    }

    /// Text a person or a paste could put in a length field.
    const HOSTILE: &[&str] = &[
        "-1",
        "-999 in",
        "0",
        "1e9",
        "1e3 in",
        "NaN",
        "inf",
        "-inf",
        "999999 in",
        "1000000",
        "1000001",
        "0.0000001",
        "500 in",
        "70 in",
        "50 in",
        "1.2.3",
        "--1",
        "+-1",
        "1 2",
        "12 parsecs",
        "\u{663}",
        "\u{ff11}",
        "%",
        "0%",
        "-5%",
        "1001%",
        "50%%",
        "9223372036854775808",
        "\0",
        "1\n2",
        "   ",
        "",
    ];

    #[test]
    fn hostile_length_text_is_refused_or_kept_in_range() {
        for id in ["width", "indent", "space_before", "space_after", "height"] {
            for text in HOSTILE {
                for percent in [false, true] {
                    let mut v = view();
                    let before = rows(&v);
                    let (mut d, mut st) = table_properties(&v).unwrap();
                    if id == "width" {
                        show_tab(&mut st, &mut d, COLUMN_TAB);
                        d.set_selected("measure", usize::from(percent));
                    } else if id == "height" {
                        show_tab(&mut st, &mut d, ROW_TAB);
                        d.set_on("height_on", true);
                        st.changed(&mut d, "height_on");
                    }
                    d.set_field(id, text);
                    questions::set_test_answer(true);
                    let ok = st.apply(&d, &mut v);
                    let after = rows(&v);
                    if !ok {
                        assert_eq!(after, before, "{id} {text:?}: refused but changed");
                        continue;
                    }
                    for row in &after {
                        assert!(
                            row.cells.iter().all(|c| c.width >= 0),
                            "{id} {text:?}: negative width"
                        );
                        assert!(
                            row.cells.iter().map(|c| i64::from(c.width)).sum::<i64>() <= 2_000_000,
                            "{id} {text:?}: row wider than any page"
                        );
                        assert!(
                            row.spacing.before >= 0 && row.spacing.after >= 0,
                            "{id} {text:?}: negative space"
                        );
                        assert!(row.spacing.before <= 1_000_000 && row.spacing.after <= 1_000_000);
                        assert!(
                            row.indent.abs() <= 1_000_000,
                            "{id} {text:?}: indent {}",
                            row.indent
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn hostile_margin_and_distance_text_is_refused_or_kept_in_range() {
        for (tab, ids) in [
            (0, &["top", "bottom", "sides"][..]),
            (
                CELL_TAB,
                &["pad_left", "pad_top", "pad_right", "pad_bottom"][..],
            ),
        ] {
            for id in ids {
                for text in HOSTILE {
                    let mut v = view();
                    let before = rows(&v);
                    let (mut d, mut st) = table_properties(&v).unwrap();
                    let (mut sub, which) = options(&mut st, &mut d, tab);
                    if tab == CELL_TAB {
                        sub.set_on("same", false);
                        options_changed(&mut sub, "same");
                    }
                    sub.set_field(id, text);
                    if !st.take_options(&sub, which) || !st.apply(&d, &mut v) {
                        assert_eq!(rows(&v), before, "{id} {text:?}: refused but changed");
                        continue;
                    }
                    for row in rows(&v) {
                        let s = row.spacing;
                        assert!(
                            [s.pad_top, s.pad_bottom, row.gap]
                                .iter()
                                .all(|n| (0..=quill_core::limits::MAX_LENGTH).contains(n)),
                            "{id} {text:?}: pad {} {} gap {}",
                            s.pad_top,
                            s.pad_bottom,
                            row.gap
                        );
                        for c in &row.cells {
                            for n in [c.pad.left, c.pad.top, c.pad.right, c.pad.bottom]
                                .into_iter()
                                .flatten()
                            {
                                assert!(
                                    (0..=quill_core::limits::MAX_LENGTH).contains(&n),
                                    "{id} {text:?}: cell pad {n}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn hostile_positioning_distance_text_is_refused_or_kept_in_range() {
        for id in ["top", "bottom", "left", "right"] {
            for text in HOSTILE {
                let mut v = view();
                let before = rows(&v);
                let (mut d, mut st) = table_properties(&v).unwrap();
                let (mut sub, which) = options(&mut st, &mut d, 0);
                let _ = (&mut sub, which);
                let Some((mut pos, which)) = ({ st.options(&mut d, "positioning") }) else {
                    continue;
                };
                pos.set_field(id, text);
                if !st.take_options(&pos, which) || !st.apply(&d, &mut v) {
                    assert_eq!(rows(&v), before, "{id} {text:?}: refused but changed");
                    continue;
                }
                for row in rows(&v) {
                    if let Some(f) = row.float {
                        let p = f.from_text;
                        assert!(
                            [p.left, p.top, p.right, p.bottom]
                                .iter()
                                .all(|n| (0..=quill_core::limits::MAX_LENGTH).contains(n)),
                            "{id} {text:?}: distance {p:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_length_past_the_limit_is_refused_naming_the_limit_in_the_unit_typed() {
        for (id, text, said) in [
            (
                "space_before",
                "5000 pt",
                "The space above the table must be a distance from 0 pt to 1584 pt.",
            ),
            (
                "space_after",
                "99 cm",
                "The space below the table must be a distance from 0 cm to 55.88 cm.",
            ),
            (
                "indent",
                "-16 in",
                "The indent must be a distance from -15 in to 15 in.",
            ),
            (
                "indent",
                "-99 cm",
                "The indent must be a distance from -38.1 cm to 38.1 cm.",
            ),
            (
                "space_before",
                "500",
                "The space above the table must be a distance from 0 in to 22 in.",
            ),
        ] {
            let mut v = view();
            let before = rows(&v);
            let (mut d, mut st) = table_properties(&v).unwrap();
            d.set_field(id, text);
            assert!(!st.apply(&d, &mut v), "{id} {text}");
            assert_eq!(st.refusal.take().as_deref(), Some(said));
            assert_eq!(rows(&v), before);
        }
        let mut v = view();
        let (mut d, mut st) = table_properties(&v).unwrap();
        let (mut sub, which) = options(&mut st, &mut d, 0);
        sub.set_field("top", "5000 pt");
        assert!(!st.take_options(&sub, which));
        assert_eq!(
            st.refusal.take().as_deref(),
            Some("The top margin must be a distance from 0 pt to 1584 pt.")
        );
        let (mut d, mut st) = table_properties(&v).unwrap();
        show_tab(&mut st, &mut d, ROW_TAB);
        d.set_on("height_on", true);
        st.changed(&mut d, "height_on");
        d.set_field("height", "999 mm");
        assert!(!st.apply(&d, &mut v));
        assert_eq!(
            st.refusal.take().as_deref(),
            Some("The row height must be a distance from 0 mm to 558.8 mm.")
        );
    }
}
