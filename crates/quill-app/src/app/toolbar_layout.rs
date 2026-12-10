//! Live rows arranged in the toolbar editor.

use super::{Env, WinState, format_edit};
use crate::app_menus::Action;
use crate::bars::Hit;
use crate::canvas::{Canvas, Label, Rect};
use crate::commands::Cmd;
use crate::docview::{Clipboard, Effect};
use crate::editable_toolbar::{self, Item};
use crate::menu::Menu;
use crate::{app_menus, bars, menu, toolbar};
use winit::window::CursorIcon;

impl WinState {
    pub(super) fn editable_rows(&self) -> Option<&[Vec<Item>]> {
        self.toolbar.rows.as_deref().map(|rows| {
            if self.toolbar.show || self.toolbar.edit.is_some() {
                rows
            } else {
                &[]
            }
        })
    }

    fn row_top(&self, index: usize) -> f32 {
        let rows = self.editable_rows().unwrap_or_default();
        self.toolbar_top() + editable_toolbar::rows_height(&rows[..index.min(rows.len())])
    }

    fn editable_row_at(&self, y: f32) -> Option<(f32, &[Item])> {
        let mut top = self.toolbar_top();
        for row in self.editable_rows()? {
            let bottom = top + editable_toolbar::row_height(row);
            if y >= top && y < bottom {
                return Some((top, row.as_slice()));
            }
            top = bottom;
        }
        None
    }

    pub(super) fn editable_item_at(&self, x: f32, y: f32) -> Option<Item> {
        let (top, row) = self.editable_row_at(y)?;
        editable_toolbar::live_row(row, top, self.width)
            .items
            .into_iter()
            .find(|(item, r)| *item != Item::Spacer && r.contains(x, y))
            .map(|(item, _)| item)
    }

    pub(super) fn editable_item_rect(&self, item: Item) -> Option<Rect> {
        self.editable_rows()?
            .iter()
            .enumerate()
            .find_map(|(i, row)| {
                editable_toolbar::live_row(row, self.row_top(i), self.width)
                    .items
                    .into_iter()
                    .find(|(candidate, _)| *candidate == item)
                    .map(|(_, r)| r)
            })
    }

    pub(super) fn editable_overflow_for(&self, item: Item) -> Option<Rect> {
        self.editable_rows()?
            .iter()
            .enumerate()
            .find_map(|(index, row)| {
                let live = editable_toolbar::live_row(row, self.row_top(index), self.width);
                live.overflow.filter(|_| live.hidden.contains(&item))
            })
    }

    pub(super) fn toolbar_popup_rect(&self, hit: Hit) -> Rect {
        if self.ribbon_height() > 0.0 {
            return self.toolbar.ribbon.item_rect(hit).unwrap_or_default();
        }
        if self.toolbar.rows.is_some() {
            return self
                .editable_item_rect(Item::Control(hit))
                .unwrap_or_default();
        }
        bars::popup_rect(
            hit,
            self.formatting_toolbar_top(),
            self.paragraph_toolbar_top(),
        )
    }

    pub(super) fn editable_toolbar_click(
        &mut self,
        x: f32,
        y: f32,
        label: &mut Label,
        env: &Env,
        clip: &mut Clipboard,
    ) -> Option<Effect> {
        let (top, row) = self.editable_row_at(y)?;
        let editable_toolbar::LiveRow {
            overflow: button,
            hidden,
            ..
        } = editable_toolbar::live_row(row, top, self.width);
        if let Some(anchor) = button.filter(|r| r.contains(x, y)) {
            let hits: Vec<_> = hidden
                .iter()
                .filter_map(|item| {
                    if let Item::Control(hit) = item {
                        Some(*hit)
                    } else {
                        None
                    }
                })
                .collect();
            let (mut menu, mut actions) =
                app_menus::bar_overflow(&self.context(env), &hits, self.toolbar.tab_type);
            if hidden.contains(&Item::Stylesheets) {
                let id = actions.len() as u32;
                actions.push(Action::ToggleStylesPalette);
                menu.items
                    .push(menu::Item::new("Stylesheets", id).checked(Self::palette_shown()));
            }
            if hidden.contains(&Item::Zoom) {
                let (mut sub, zoom_actions) = self.zoom_menu();
                let offset = actions.len() as u32;
                for entry in sub.items.iter_mut().filter(|entry| !entry.separator) {
                    entry.id += offset;
                }
                actions.extend(zoom_actions);
                menu.items.push(menu::Item::new("Zoom", 0).submenu(sub));
            }
            self.show_bar_overflow(menu, actions, anchor, label);
            return Some(Effect::None);
        }
        let effect = match self.editable_item_at(x, y) {
            Some(Item::Control(Hit::Tool(name))) => {
                let command = bars::tool_command(name);
                if toolbar::enabled(command, &self.tool_state()) {
                    self.act(Action::Cmd(command.unwrap()), clip)
                } else {
                    Effect::None
                }
            }
            Some(Item::Control(hit)) => self.bar_click(hit, x, label, env, clip),
            Some(Item::Stylesheets) => self.act(Action::ToggleStylesPalette, clip),
            _ => Effect::None,
        };
        Some(effect)
    }

    /// What the formatting and paragraph controls show for the selection,
    /// with the font and size fields as they are being typed in.
    pub(super) fn bar_states(
        &self,
    ) -> (
        bars::FormattingToolbarState<'_>,
        bars::ParagraphToolbarState<'_>,
    ) {
        let view = &self.view;
        let chp = view.current_chp();
        let font = view.doc.font_name(chp.font);
        let edit = self
            .toolbar
            .field_edit
            .as_ref()
            .map(|edit| bars::FieldEdit {
                hit: match edit.kind {
                    format_edit::Kind::Font => Hit::FontPopup,
                    format_edit::Kind::Size => Hit::SizePopup,
                },
                text: &edit.text,
                anchor: edit.anchor,
                caret: edit.caret,
            });
        let paragraph = bars::ParagraphToolbarState {
            style: view.style_name().into(),
            pap: view.current_pap(),
            tab_type: self.toolbar.tab_type,
            columns: view.current_section().columns,
        };
        (bars::FormattingToolbarState { font, chp, edit }, paragraph)
    }

    pub(super) fn draw_editable_toolbar(&self, c: &mut Canvas, label: &mut Label) {
        let Some(rows) = self.editable_rows() else {
            return;
        };
        let (formatting, paragraph) = self.bar_states();
        let tool_state = self.tool_state();
        let (x, y) = self.pointer;
        for (index, row) in rows.iter().enumerate() {
            let top = self.row_top(index);
            let live = editable_toolbar::live_row(row, top, self.width);
            let height = live.height;
            let main = editable_toolbar::row_bar(row) == editable_toolbar::Bar::Main;
            c.fill(Rect::new(0.0, top, self.width, height), bars::background());
            for &(item, r) in &live.items {
                if item == Item::Stylesheets {
                    editable_toolbar::draw_styles_icon(c, r, Self::palette_shown());
                } else if let Item::Control(hit) = item {
                    let hot = r.contains(x, y);
                    match hit {
                        // Buttons from the standard toolbar look as they do
                        // there; only Show/Hide ¶ shows when it is on.
                        Hit::Tool(name) if main => {
                            let command = bars::tool_command(name);
                            toolbar::draw_button(
                                c,
                                label,
                                r,
                                name,
                                command == Some(Cmd::ShowMarks) && tool_state.show_marks,
                                hot,
                                toolbar::enabled(command, &tool_state),
                            );
                        }
                        _ => {
                            if !bars::draw_formatting_control(
                                c,
                                label,
                                r,
                                hit,
                                &formatting,
                                hot,
                                1.0,
                            ) {
                                bars::draw_paragraph_control(
                                    c, label, r, hit, &paragraph, hot, 1.0,
                                );
                            }
                        }
                    }
                }
            }
            for &divider in &live.dividers {
                c.vline(divider, top + 7.0, top + height - 7.0, bars::line_color());
            }
            if let Some(r) = live.overflow {
                bars::draw_overflow_button(c, label, r, r.contains(x, y));
            }
            let y = top + height - c.hair();
            let (pad, _) = bars::padding();
            c.hline(pad, live.rule_end, y, bars::line_color());
        }
    }

    // ----- Editing the toolbar where it is -----

    /// Starts editing: the toolbar as it is now, or the standard one, goes
    /// into edit mode with a palette of controls under it.
    pub(super) fn begin_toolbar_edit(&mut self) {
        if self.toolbar.edit.is_some() {
            return;
        }
        let saved = self.toolbar.rows.clone();
        let rows = saved
            .clone()
            .filter(|rows| !rows.is_empty())
            .unwrap_or_else(editable_toolbar::defaults);
        self.toolbar.rows = Some(rows);
        self.toolbar.edit = Some(editable_toolbar::Live::new(saved));
        editable_toolbar::set_editing(true);
    }

    /// Leaves edit mode, keeping the layout (`keep`) or going back to the
    /// one from before.
    pub(super) fn end_toolbar_edit(&mut self, keep: bool) {
        let Some(edit) = self.toolbar.edit.take() else {
            return;
        };
        editable_toolbar::set_editing(false);
        if keep {
            let mut rows = self.toolbar.rows.take().unwrap_or_default();
            rows.retain(|row| !row.is_empty());
            if rows.is_empty() {
                rows.push(Vec::new());
            }
            editable_toolbar::save_rows(&rows);
            self.toolbar.rows = editable_toolbar::current();
        } else {
            self.toolbar.rows = edit.saved;
        }
    }

    /// The card of controls: under the toolbar and a little in from the
    /// window's edges.
    /// It is no taller than the window has room for above the status bar,
    /// and never starts so low that its buttons leave the window: in a
    /// short window it covers the lowest toolbar rows, and its controls
    /// scroll.
    pub(super) fn edit_card(&self) -> Rect {
        let m = editable_toolbar::CARD_MARGIN;
        let w = (self.width - 2.0 * m).max(0.0);
        let Some(edit) = self.toolbar.edit.as_ref() else {
            return Rect::new(m, self.edit_panel_top() + m, w, 0.0);
        };
        let bottom = self.height - crate::chrome::BAR - m;
        let least = editable_toolbar::Live::least_height(w);
        let top = (self.edit_panel_top() + m)
            .min(bottom - least)
            .max(self.toolbar_top());
        let h = edit.panel_height(w).min((bottom - top).max(0.0));
        Rect::new(m, top, w, h)
    }

    /// A wheel or trackpad over the palette of controls scrolls them.
    pub(super) fn toolbar_edit_wheel(&mut self, x: f32, y: f32, dy: f32) -> bool {
        let card = self.edit_card();
        if !card.contains(x, y) || !self.dialogs.is_empty() || self.menu.is_some() {
            return false;
        }
        if let Some(edit) = &mut self.toolbar.edit {
            edit.scroll_by(card, dy / self.ui);
            return true;
        }
        false
    }

    fn edit_panel_top(&self) -> f32 {
        self.toolbar_top() + editable_toolbar::rows_height(self.editable_rows().unwrap_or_default())
    }

    /// The row at a height, and where it starts.
    fn edit_row_at(&self, y: f32) -> Option<(usize, f32)> {
        let mut top = self.toolbar_top();
        for (index, row) in self.editable_rows()?.iter().enumerate() {
            let bottom = top + editable_toolbar::row_height(row);
            if y >= top && y < bottom {
                return Some((index, top));
            }
            top = bottom;
        }
        None
    }

    pub(super) fn remove_toolbar_item(&mut self, row: usize, place: usize) {
        if self.toolbar.edit.is_some()
            && let Some(rows) = &mut self.toolbar.rows
            && rows.get(row).is_some_and(|r| place < r.len())
        {
            rows[row].remove(place);
        }
    }

    /// Where a control let go at (`x`, `y`) would go: its row, its place in
    /// the row and the line that shows it.
    fn edit_drop(&self, x: f32, y: f32) -> Option<(usize, usize, Rect)> {
        // The card covers the rows under it: dropped on the card, a control
        // is out of the rows.
        if self.edit_card().contains(x, y) {
            return None;
        }
        let (index, top) = self.edit_row_at(y)?;
        let row = self.editable_rows()?.get(index)?;
        let live = editable_toolbar::live_row(row, top, self.width);
        let before = live
            .items
            .iter()
            .zip(&live.places)
            .find(|((_, r), _)| x < r.x + r.w / 2.0);
        let (place, at) = match before {
            Some(((_, r), &place)) => (place, r.x),
            None => match (live.items.last(), live.places.last()) {
                (Some((_, r)), Some(&place)) => (place + 1, r.right()),
                _ => (0, bars::padding().0),
            },
        };
        Some((
            index,
            place,
            Rect::new(at - 1.0, top + 2.0, 2.0, live.height - 4.0),
        ))
    }

    /// The pointer's shape while the toolbar is edited: a hand over a control
    /// or button, a closed one while dragging, and the plain arrow over the
    /// document, which is off.
    pub(super) fn edit_cursor(&self, x: f32, y: f32) -> Option<CursorIcon> {
        let edit = self.toolbar.edit.as_ref()?;
        if edit.drag.is_some() {
            return Some(CursorIcon::Grabbing);
        }
        let on_button = edit
            .buttons(self.edit_card())
            .iter()
            .any(|(_, _, r)| r.contains(x, y));
        if on_button || self.edit_item_under(x, y).is_some() {
            return Some(CursorIcon::Pointer);
        }
        Some(CursorIcon::Default)
    }

    /// The control under a point, in the palette or in a row, while editing.
    pub(super) fn edit_item_under(&self, x: f32, y: f32) -> Option<Item> {
        let edit = self.toolbar.edit.as_ref()?;
        if let Some((i, _)) = edit
            .palette_tiles(self.edit_card())
            .into_iter()
            .find(|(_, r)| r.contains(x, y))
        {
            return Some(edit.catalog[i]);
        }
        if self.edit_card().contains(x, y) {
            return None;
        }
        let (row, top) = self.edit_row_at(y)?;
        let live = editable_toolbar::live_row(self.editable_rows()?.get(row)?, top, self.width);
        live.items
            .into_iter()
            .find(|(_, r)| r.contains(x, y))
            .map(|(item, _)| item)
    }

    pub(super) fn toolbar_edit_down(&mut self, x: f32, y: f32, label: &mut Label) {
        let width = self.width;
        let card = self.edit_card();
        // In a short window the card covers the lowest rows, and a press on
        // it is the card's: only a press in a row in view chooses that row
        // for Delete Row.
        if !card.contains(x, y)
            && let Some((row, _)) = self.edit_row_at(y)
            && let Some(edit) = &mut self.toolbar.edit
        {
            edit.selected = row;
        }
        let Some(edit) = &self.toolbar.edit else {
            return;
        };
        if let Some((id, _, _)) = edit
            .buttons(card)
            .into_iter()
            .find(|(_, _, r)| r.contains(x, y))
        {
            match id {
                "done" => self.end_toolbar_edit(true),
                "cancel" => self.end_toolbar_edit(false),
                "clear" => self.toolbar.rows = Some(vec![Vec::new()]),
                "default" => self.toolbar.rows = Some(editable_toolbar::defaults()),
                // The row's controls are not lost: the palette lists them all.
                "delete_row" => {
                    if let Some(rows) = &mut self.toolbar.rows {
                        let at = edit.selected.min(rows.len() - 1);
                        rows.remove(at);
                        if rows.is_empty() {
                            rows.push(Vec::new());
                        }
                    }
                }
                _ => {
                    if let Some(rows) = &mut self.toolbar.rows
                        && rows.len() < editable_toolbar::MAX_ROWS
                    {
                        rows.push(Vec::new());
                        if let Some(edit) = &mut self.toolbar.edit {
                            edit.selected = rows.len() - 1;
                        }
                    }
                }
            }
            let rows = self.toolbar.rows.as_ref().map_or(1, Vec::len);
            if let Some(edit) = &mut self.toolbar.edit {
                edit.selected = edit.selected.min(rows - 1);
            }
            return;
        }
        if let Some((i, _)) = edit
            .palette_tiles(card)
            .into_iter()
            .find(|(_, r)| r.contains(x, y))
        {
            let item = edit.catalog[i];
            if let Some(edit) = &mut self.toolbar.edit {
                edit.drag = Some(editable_toolbar::Drag { item, source: None });
            }
            return;
        }
        // Anywhere else on the card is the card's, not the rows under it.
        if card.contains(x, y) {
            return;
        }
        // The button for controls that do not fit: list them so each can be
        // taken off.
        let hidden = self
            .editable_rows()
            .into_iter()
            .flatten()
            .enumerate()
            .find_map(|(index, row)| {
                let live = editable_toolbar::live_row(row, self.row_top(index), width);
                live.overflow
                    .filter(|r| r.contains(x, y))
                    .map(|anchor| (index, anchor, live.hidden, live.hidden_places))
            });
        if let Some((row, anchor, items, places)) = hidden {
            let mut actions = vec![Action::None];
            let entries = items
                .iter()
                .zip(&places)
                .map(|(item, &place)| {
                    let id = actions.len() as u32;
                    actions.push(Action::RemoveToolbarItem(row as u8, place as u8));
                    menu::Item::new(format!("Remove {}", item.label()), id)
                })
                .collect();
            let menu = Menu {
                title: String::new(),
                items: entries,
            };
            self.show_bar_overflow(menu, actions, anchor, label);
            return;
        }
        if let Some((row, top)) = self.edit_row_at(y)
            && let Some(rows) = self.editable_rows()
            && let Some(live) = rows
                .get(row)
                .map(|r| editable_toolbar::live_row(r, top, width))
            && let Some((&(item, _), &place)) = live
                .items
                .iter()
                .zip(&live.places)
                .find(|((_, r), _)| r.contains(x, y))
            && let Some(edit) = &mut self.toolbar.edit
        {
            edit.drag = Some(editable_toolbar::Drag {
                item,
                source: Some((row, place)),
            });
        }
    }

    pub(super) fn toolbar_edit_up(&mut self, x: f32, y: f32) {
        let Some(drag) = self.toolbar.edit.as_mut().and_then(|e| e.drag.take()) else {
            return;
        };
        let target = self.edit_drop(x, y);
        let Some(rows) = &mut self.toolbar.rows else {
            return;
        };
        match target {
            Some((row, place, _)) => {
                editable_toolbar::place_in(rows, drag, row, place);
            }
            None => editable_toolbar::discard_from(rows, drag),
        }
    }

    /// The edit mode's own drawing: the document under the toolbar is
    /// dimmed and the palette sits over it, and a line shows where a dragged
    /// control would go.
    pub(super) fn draw_toolbar_edit(&self, c: &mut Canvas, label: &mut Label) {
        let Some(edit) = &self.toolbar.edit else {
            return;
        };
        let top = self.edit_panel_top();
        c.shade(
            Rect::new(0.0, top, self.width, (self.height - top).max(0.0)),
            0x000000,
            if self.dark { 120 } else { 70 },
        );
        // With more than one row, the one Delete Row would take is tinted.
        if let Some(rows) = self.editable_rows()
            && rows.len() > 1
        {
            let at = edit.selected.min(rows.len() - 1);
            let y = self.toolbar_top() + editable_toolbar::rows_height(&rows[..at]);
            let height = editable_toolbar::row_height(&rows[at]);
            c.shade(Rect::new(0.0, y, self.width, height), 0x1674D5, 36);
        }
        edit.draw_panel(c, label, self.edit_card());
        if edit.drag.is_some()
            && let Some((_, _, line)) = self.edit_drop(edit.pointer.0, edit.pointer.1)
        {
            c.fill(line, 0x1674D5);
        }
    }
}
