//! The formatting toolbar's Font Color: the same palette that pops out
//! beside a dialog's color box, opened below the toolbar button. A click on
//! a box marks it, so it can be edited or deleted; OK (or Return, or a
//! double-click on the box) colors the selection and puts the palette away.

use super::dialogs::Deleted;
use super::*;
use crate::dialog::Popout;
use crate::palette::{self, PaletteState, Target};

pub(super) struct ToolPalette {
    /// Where the panel is, in interface units.
    pub(super) panel: Rect,
    pub(super) pop: Popout,
    st: PaletteState,
    /// The item under the pointer, for its tooltip and the pointer's shape.
    pub(super) hover: Option<&'static str>,
    /// Whether a box was chosen since it opened, so OK has a color to apply.
    picked: bool,
    /// Shown by the system as a popover rather than drawn here.
    pub(super) native: bool,
    /// The last box pressed and when, to see a double-click.
    last: Option<(Instant, &'static str)>,
}

impl WinState {
    /// Open the palette below `anchor` (the toolbar button), marking the selection's color.
    pub(super) fn open_tool_palette(&mut self, anchor: Rect) {
        self.tool_anchor = anchor;
        let start = Some(self.view.current_chp().color);
        let st = PaletteState::new(start, &self.view.doc);
        let pop = palette::tool_popout(&st, "");
        let (w, h) = pop.size;
        let x = anchor.x.min(self.width - w - 8.0).max(8.0);
        self.tool_pal = Some(ToolPalette {
            panel: Rect::new(x, anchor.bottom() + 2.0, w, h),
            pop,
            st,
            hover: None,
            native: cfg!(target_os = "macos") && self.on_screen,
            picked: false,
            last: None,
        });
    }

    /// The clickable item of the palette at a point, if it is open.
    pub(super) fn tool_palette_item_at(&self, x: f32, y: f32) -> Option<&'static str> {
        let t = self.tool_pal.as_ref()?;
        let (lx, ly) = (x - t.panel.x, y - t.panel.y);
        t.pop
            .items
            .iter()
            .find(|it| it.enabled && (it.rgb.is_some() || it.framed) && it.rect.contains(lx, ly))
            .map(|it| it.id)
    }

    /// What the pointer shows over the item it rests on.
    pub(super) fn tool_palette_tip(&self) -> Option<String> {
        let t = self.tool_pal.as_ref()?;
        let id = t.hover?;
        t.pop.items.iter().find(|it| it.id == id)?.tip.clone()
    }

    /// A box or button of the palette was pressed. `double` says whether a
    /// box press was a double-click, when the system knows.
    pub(super) fn tool_palette_press(&mut self, id: &'static str, double: Option<bool>) {
        let Some(t) = self.tool_pal.as_mut() else {
            return;
        };
        match id {
            "ok" => self.tool_palette_ok(),
            "cancel" => self.tool_pal = None,
            "delete_color" => {
                if let Some(c) = palette::deletable(&t.st) {
                    match self.delete_palette_color(c, "") {
                        Deleted::Asked => self.tool_pal = None,
                        Deleted::Gone => {
                            if let Some(t) = &mut self.tool_pal {
                                palette::forget(&mut t.st, c, &self.view.doc);
                                t.pop = palette::tool_popout(&t.st, "");
                            }
                        }
                    }
                }
            }
            // New: a color for the palette, made in the color editor.
            "new_color" => {
                let start = t.st.current;
                self.tool_pal = None;
                self.tool_return = true;
                self.edit_color(start, Target::Text);
            }
            // Edit: a custom color changes wherever it is used.
            "edit_color" => {
                let (start, target) = palette::edit_of(&t.st, None);
                self.tool_pal = None;
                self.tool_return = true;
                self.edit_color(start, target);
            }
            _ => {
                let now = Instant::now();
                let double = double.unwrap_or_else(|| {
                    t.last.is_some_and(|(at, last)| {
                        last == id && now - at < Duration::from_millis(500)
                    })
                });
                t.last = Some((now, id));
                if palette::pop_swatch(&mut t.st, id, false).is_some() {
                    t.picked = true;
                    t.pop = palette::tool_popout(&t.st, "");
                    if double {
                        self.tool_palette_ok();
                    }
                }
            }
        }
    }

    /// The palette comes back after the color editor, with `color` marked.
    pub(super) fn reopen_tool_palette(&mut self, color: Option<quill_core::props::Rgb>) {
        self.open_tool_palette(self.tool_anchor);
        if let (Some(color), Some(t)) = (color, &mut self.tool_pal) {
            palette::select(&mut t.st, color);
            t.picked = true;
            t.pop = palette::tool_popout(&t.st, "");
        }
    }

    /// OK: the marked color goes on the selected text, if one was chosen.
    pub(super) fn tool_palette_ok(&mut self) {
        if let Some(t) = self.tool_pal.take()
            && t.picked
        {
            self.view.set_color(t.st.current);
        }
    }

    pub(super) fn draw_tool_palette(&self, c: &mut Canvas, label: &mut Label) {
        if let Some(t) = &self.tool_pal
            && !t.native
        {
            crate::dialog::draw_popout_panel(c, label, t.panel, &t.pop);
        }
    }

    /// A press while the palette is open: a box colors the text, Edit
    /// Color… opens the editor, and a press anywhere else puts it away.
    /// None when the palette is not open.
    pub(super) fn tool_palette_down(&mut self, x: f32, y: f32) -> Option<Effect> {
        let t = self.tool_pal.as_mut()?;
        if t.native || !t.panel.contains(x, y) {
            self.tool_pal = None;
            return Some(Effect::None);
        }
        let (lx, ly) = (x - t.panel.x, y - t.panel.y);
        let hit = t
            .pop
            .items
            .iter()
            .find(|it| it.enabled && it.rect.contains(lx, ly))
            .map(|it| it.id);
        if let Some(id) = hit {
            self.tool_palette_press(id, None);
        }
        Some(Effect::None)
    }
}
