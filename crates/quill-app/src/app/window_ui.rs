//! Window chrome geometry and rendering.

use super::menu_track::{MenuSource, MenuTrack};
use super::{Env, WinState};
use crate::app_menus::{Action, MenuContext};
use crate::bars::{Hit, RulerState, SCALE_HEIGHT};
use crate::canvas::{Label, Rect};
use crate::chrome::BAR;
use crate::commands::Cmd;
use crate::docview::{Clipboard, Effect};
use crate::menu::{MENU_BAR_HEIGHT, Menu};
use crate::pane::PaneHit;
use crate::toolbar::ToolState;
use crate::{app_menus, bars, menu, pane, toolbar};
use std::time::{Duration, Instant};
use winit::keyboard::{Key, NamedKey};

impl WinState {
    pub(super) fn open_context(&mut self, x: f32, y: f32, label: &mut Label, clip: &mut Clipboard) {
        let Some((m, actions)) = self.context_menu_at(x, y, clip) else {
            return;
        };
        let (cx, cy) = (x / self.ui, y / self.ui);
        let bounds = Rect::new(0.0, 0.0, self.width, self.height);
        let anchor = Rect::new(cx, 0.0, 0.0, 0.0);
        let mut open = menu::place(label, &m, anchor, bounds, false);
        open.rect.y = cy.min((self.height - open.rect.h - 2.0).max(0.0));
        self.menu = Some(MenuTrack {
            source: MenuSource::Context,
            menus: vec![m],
            actions,
            open,
            submenu: None,
            typed: (String::new(), None),
            opened: Instant::now(),
            held: false,
        });
    }

    /// The address of the link in the main text at (`x`, `y`), if any.
    pub(super) fn link_at_point(&self, x: f32, y: f32) -> Option<String> {
        if self.dialogs.iter().any(|(_, d)| !d.modeless) {
            return None;
        }
        let (cx, cy) = (x / self.ui, y / self.ui);
        if self
            .pane
            .as_ref()
            .is_some_and(|p| p.bounds.contains(cx, cy))
        {
            return None;
        }
        let (dx, dy) = self.document_point(x, y);
        if !self.view.area.contains(dx, dy) {
            return None;
        }
        self.view.link_at(dx, dy)
    }

    /// Right-click at (`x`, `y`): put the insertion point there unless it
    /// is in the selection, and build the menu for that place. None where
    /// the document has no menu to offer.
    pub(super) fn context_menu_at(
        &mut self,
        x: f32,
        y: f32,
        clip: &mut Clipboard,
    ) -> Option<(crate::menu::Menu, Vec<Action>)> {
        // A modal dialog, or the toolbar being edited, has the window: the
        // document under it is left as it is.
        if self.dialogs.iter().any(|(_, d)| !d.modeless) || self.toolbar.edit.is_some() {
            return None;
        }
        let (cx, cy) = (x / self.ui, y / self.ui);
        if let Some((bounds, story)) = self.pane.as_ref().map(|p| (p.bounds, p.story)) {
            if bounds.contains(cx, cy)
                && pane::hit(bounds, story, self.same_as_previous_allowed(), cx, cy)
                    == PaneHit::Text
            {
                self.focus_pane();
            } else if !bounds.contains(cx, cy) {
                self.focus_main();
            } else {
                return None;
            }
        } else if let Some((_, other)) = self.active_rects()
            && other.contains(cx, cy)
        {
            self.switch_pane();
        }
        let (dx, dy) = self.document_point(x, y);
        // Right-clicking a table's handle selects the table and gives the
        // menu its cells have.
        let on_handle = self.view.select_table_at_handle(dx, dy);
        if !on_handle && !self.view.area.contains(dx, dy) {
            return None;
        }
        for (_, dialog) in &mut self.dialogs {
            if dialog.modeless {
                dialog.inactive = true;
            }
        }
        self.view.break_menu = false;
        let on_break = if on_handle {
            None
        } else {
            self.view.section_mark_at(dx, dy)
        };
        if let Some(first) = on_break {
            // A section break's menu changes its kind: the caret goes in the
            // section it starts, which is the one that changes.
            self.view.sel = quill_core::Selection::caret(quill_core::Position::new(first, 0));
            self.view.break_menu = true;
        } else if !on_handle && !self.view.select_picture_at(dx, dy) {
            let (pos, upstream) = self.view.hit(dx, dy);
            self.view.context_at(pos, upstream);
        }
        let forms = clip.forms();
        let can_paste_text = forms.contains(&crate::paste_special::Form::Unformatted);
        let (m, actions) = app_menus::context_menu(&self.view, !forms.is_empty(), can_paste_text);
        Some((m, actions))
    }

    pub(super) fn toolbar_top(&self) -> f32 {
        if self.native.own_menu_bar {
            MENU_BAR_HEIGHT
        } else {
            0.0
        }
    }

    pub(super) fn formatting_toolbar_top(&self) -> f32 {
        self.toolbar_top()
            + if self.toolbar.show {
                toolbar::thickness(false)
            } else {
                0.0
            }
    }

    /// Where the toolbar is and how long it is, if it is showing.
    pub(super) fn toolbar_place(&self) -> Option<(toolbar::Place, f32)> {
        if !self.toolbar.show || self.toolbar.rows.is_some() {
            return None;
        }
        Some((
            toolbar::Place {
                x: 0.0,
                y: self.toolbar_top(),
                vertical: false,
            },
            (self.width - 128.0).max(0.0),
        ))
    }

    /// How far the text area starts from the left, and how much narrower
    /// it is, for a toolbar docked at the side.
    pub(super) fn side_toolbar(&self) -> (f32, f32) {
        let (x, narrower) = self.toolbar_side();
        (x, narrower + self.palette_dock_width())
    }

    /// The same for the toolbar alone, without the docked Style Sheets
    /// palette that sits between it and the text.
    pub(super) fn toolbar_side(&self) -> (f32, f32) {
        (0.0, 0.0)
    }

    /// The toolbar button under a point, if the point is on the toolbar.
    pub(super) fn toolbar_hit(&self, x: f32, y: f32) -> Option<Option<usize>> {
        let (at, len) = self.toolbar_place()?;
        let strip = if at.vertical {
            Rect::new(at.x, at.y, toolbar::thickness(true), len)
        } else {
            Rect::new(at.x, at.y, len, toolbar::thickness(false))
        };
        strip
            .contains(x, y)
            .then(|| toolbar::hit(at, len, x, y, &self.tool_state()))
    }

    /// The toolbar button under a point, enabled or not, for its tooltip.
    pub(super) fn toolbar_button_at(&self, x: f32, y: f32) -> Option<usize> {
        let (at, len) = self.toolbar_place()?;
        toolbar::button_at(at, len, x, y)
    }

    pub(super) fn formatting_controls_width(&self) -> f32 {
        self.width
            - if self.styles_undock_rect().is_some() {
                58.0
            } else {
                32.0
            }
    }

    pub(super) fn styles_toggle_rect(&self) -> Rect {
        let top = self.formatting_toolbar_top();
        Rect::new(
            self.width - 29.0,
            top + 3.0,
            24.0,
            self.paragraph_toolbar_top() - top - 6.0,
        )
    }

    pub(super) fn styles_undock_rect(&self) -> Option<Rect> {
        (self.palette_dock_width() > 0.0).then(|| {
            let toggle = self.styles_toggle_rect();
            Rect::new(toggle.x - 26.0, toggle.y, toggle.w, toggle.h)
        })
    }

    /// The formatting or paragraph toolbar control under a point.
    pub(super) fn bar_hit(&self, x: f32, y: f32) -> Option<Hit> {
        if self.toolbar.rows.is_some() {
            return match self.editable_item_at(x, y) {
                Some(crate::editable_toolbar::Item::Control(hit)) => Some(hit),
                _ => None,
            };
        }
        if y < self.formatting_toolbar_top() {
            return None;
        }
        if self.toolbar.show_formatting && y < self.paragraph_toolbar_top() {
            return bars::formatting_toolbar_hit(
                self.formatting_toolbar_top(),
                self.formatting_controls_width(),
                x,
                y,
            );
        }
        if self.toolbar.show_paragraph && y < self.ruler_top() {
            return bars::paragraph_toolbar_hit(self.paragraph_toolbar_top(), self.width, x, y);
        }
        None
    }

    /// Whether the header pane's Same As Previous can be clicked: its
    /// section is a later one with headers of its own, or the pane's text
    /// (not copied back yet while it has the keyboard) differs from the
    /// section before's.
    pub(super) fn same_as_previous_allowed(&self) -> bool {
        let Some(p) = &self.pane else {
            return false;
        };
        if p.story.header_index_checked().is_none() || p.section == 0 {
            return false;
        }
        let main = &self.main_view().doc;
        let pane_text = if p.focused {
            &self.view.doc.main
        } else {
            &p.other.doc.main
        };
        main.has_own_headers(p.section) || *pane_text != *main.header_story(p.section - 1, p.story)
    }

    pub(super) fn tool_state(&self) -> ToolState {
        ToolState {
            has_selection: !self.view.sel.is_empty(),
            can_undo: self.view.can_undo(),
            can_redo: self.view.can_redo(),
            show_marks: self.view.show_marks,
        }
    }

    pub(super) fn paragraph_toolbar_top(&self) -> f32 {
        self.formatting_toolbar_top()
            + if self.toolbar.show_formatting {
                bars::formatting_toolbar_height()
            } else {
                0.0
            }
    }

    /// Where the ruler starts, or in outline view the outline bar.
    pub(super) fn ruler_top(&self) -> f32 {
        if let Some(rows) = self.editable_rows() {
            return self.toolbar_top()
                + self.ribbon_height()
                + crate::editable_toolbar::rows_height(rows);
        }
        self.paragraph_toolbar_top()
            + if self.toolbar.show_paragraph {
                bars::paragraph_toolbar_height()
            } else {
                0.0
            }
    }

    pub(super) fn text_top(&self) -> f32 {
        if self.main_view().outline {
            return self.ruler_top() + crate::outline_bar::HEIGHT;
        }
        self.ruler_top()
            + if self.toolbar.show_ruler {
                SCALE_HEIGHT
            } else {
                0.0
            }
    }

    pub(super) fn right_gutter(&self) -> f32 {
        if self.native.scrollbars { 0.0 } else { BAR }
    }

    pub(super) fn ruler_state(&self) -> RulerState<'_> {
        let v = &self.view;
        let z = self.view_zoom();
        // In a table the ruler measures from the current cell.
        let (text_left, text_width, columns) = match v.table_ruler() {
            Some((x, w, edges)) => (
                x * z / self.ui,
                w,
                edges.iter().map(|e| e * z / self.ui).collect(),
            ),
            None => (
                v.column_left_window() * z / self.ui,
                v.caret_column_twips() as f32 / 20.0,
                Vec::new(),
            ),
        };
        RulerState {
            pap: v.current_pap(),
            text_left,
            text_width,
            paper_edges: v
                .paper_edges_window()
                .map(|(left, right)| (left * z / self.ui, right * z / self.ui)),
            columns,
            inch: 72.0 * z / self.ui,
            tabs: self.dialog_tabs().map(|t| t.0),
            chosen: self.dialog_tabs().and_then(|t| t.1),
            dragging: self.toolbar.scale_drag.as_ref().map(|drag| drag.grab),
        }
    }

    pub(super) fn context<'a>(&'a self, env: &Env<'a>) -> MenuContext<'a> {
        MenuContext {
            view: &self.view,
            main: self.main_view(),
            font_families: env.font_families,
            show_formatting_toolbar: self.toolbar.show_formatting,
            show_paragraph_toolbar: self.toolbar.show_paragraph,
            show_ruler: self.toolbar.show_ruler,
            full_screen: self.native.full_screen,
            recent: env.recent,
            windows: env.windows,
        }
    }

    /// The bar's menus as they would open now.
    pub(super) fn bar_menus(&self, env: &Env) -> Vec<Menu> {
        match &self.menu {
            Some(t) if matches!(t.source, MenuSource::Bar(_)) => t.menus.clone(),
            _ => app_menus::build(&self.context(env)).0,
        }
    }

    pub(super) fn title_at(&self, label: &mut Label, env: &Env, x: f32, y: f32) -> Option<usize> {
        if !self.native.own_menu_bar || y >= MENU_BAR_HEIGHT {
            return None;
        }
        let titles = menu::title_rects(label, &self.bar_menus(env), self.width);
        titles.iter().position(|r| r.contains(x, y))
    }

    pub(super) fn open_bar_menu(&mut self, i: usize, label: &mut Label, env: &Env) {
        let (menus, actions) = app_menus::build(&self.context(env));
        let titles = menu::title_rects(label, &menus, self.width);
        let bounds = Rect::new(0.0, 0.0, self.width, self.height);
        let Some(anchor) = titles.get(i).copied() else {
            return;
        };
        let mut open = menu::place(label, &menus[i], anchor, bounds, true);
        open.menu = i;
        self.menu = Some(MenuTrack {
            source: MenuSource::Bar(i),
            menus,
            actions,
            open,
            submenu: None,
            typed: (String::new(), None),
            opened: Instant::now(),
            held: true,
        });
    }

    /// Drop the commands that did not fit in a narrow standard toolbar.
    pub(super) fn open_toolbar_overflow(&mut self, label: &mut Label) {
        let Some((at, length)) = self.toolbar_place() else {
            return;
        };
        let Some(anchor) = toolbar::overflow_rect(at, length) else {
            return;
        };
        let state = self.tool_state();
        let items: Vec<_> = toolbar::hidden_slots(at, length)
            .into_iter()
            .map(|i| {
                let command = toolbar::command(i);
                (
                    toolbar::slot_name(i).to_string(),
                    command,
                    toolbar::is_enabled(i, &state),
                    command == Some(Cmd::ShowMarks) && state.show_marks,
                )
            })
            .collect();
        let (menu, actions) = app_menus::toolbar_overflow(&items);
        self.show_bar_overflow(menu, actions, anchor, label);
    }

    pub(super) fn show_bar_overflow(
        &mut self,
        menu: Menu,
        actions: Vec<Action>,
        anchor: Rect,
        label: &mut Label,
    ) {
        let bounds = Rect::new(0.0, 0.0, self.width, self.height);
        let open = menu::place(label, &menu, anchor, bounds, true);
        self.menu = Some(MenuTrack {
            source: MenuSource::Context,
            menus: vec![menu],
            actions,
            open,
            submenu: None,
            typed: (String::new(), None),
            opened: Instant::now(),
            held: true,
        });
    }

    /// Drop the controls that did not fit in one of the formatting rows.
    pub(super) fn open_bar_overflow(&mut self, paragraph: bool, label: &mut Label, env: &Env) {
        let top = if paragraph {
            self.paragraph_toolbar_top()
        } else {
            self.formatting_toolbar_top()
        };
        let width = if paragraph {
            self.width
        } else {
            self.formatting_controls_width()
        };
        let Some(anchor) = bars::overflow_rect(paragraph, top, width) else {
            return;
        };
        let hits = if paragraph {
            bars::hidden_paragraph(self.width)
        } else {
            bars::hidden_formatting(width)
        };
        let (menu, actions) =
            app_menus::bar_overflow(&self.context(env), &hits, self.toolbar.tab_type);
        let bounds = Rect::new(0.0, 0.0, self.width, self.height);
        let open = menu::place(label, &menu, anchor, bounds, true);
        self.menu = Some(MenuTrack {
            source: MenuSource::Context,
            menus: vec![menu],
            actions,
            open,
            submenu: None,
            typed: (String::new(), None),
            opened: Instant::now(),
            held: true,
        });
    }

    /// A key while a menu of Quill's own is open: the arrows move through
    /// it and in and out of a submenu, Return chooses, and typing jumps to
    /// the item that starts with what was typed.
    pub(super) fn menu_key(
        &mut self,
        key: &Key,
        text: Option<&str>,
        label: &mut Label,
        clip: &mut Clipboard,
    ) -> Effect {
        let bounds = Rect::new(0.0, 0.0, self.width, self.height);
        let Some(t) = &mut self.menu else {
            return Effect::None;
        };
        let menu = t.index();
        let in_child = t.submenu.as_ref().is_some_and(|(_, c)| c.hot.is_some());
        match key {
            Key::Named(NamedKey::ArrowDown | NamedKey::ArrowUp) => {
                let down = *key == Key::Named(NamedKey::ArrowDown);
                if let (true, Some((parent, child))) = (in_child, &mut t.submenu) {
                    if let Some(m) = t.menus[menu].items[*parent].submenu.as_ref() {
                        menu::step(m, child, down);
                    }
                } else {
                    t.submenu = None;
                    menu::step(&t.menus[menu], &mut t.open, down);
                }
            }
            Key::Named(NamedKey::ArrowRight) if !in_child => {
                let Some(i) = t.open.hot else {
                    return Effect::None;
                };
                let m = &t.menus[menu];
                if let (Some(child), Some(parent)) =
                    (m.items[i].submenu.as_ref(), menu::item_rect(m, &t.open, i))
                {
                    let mut open = menu::place_side(label, child, parent, bounds);
                    menu::step(child, &mut open, true);
                    t.submenu = Some((i, open));
                }
            }
            Key::Named(NamedKey::ArrowLeft) if in_child => t.submenu = None,
            Key::Named(NamedKey::Enter) => {
                let m = t.menu();
                let chosen = match &t.submenu {
                    Some((parent, child)) if in_child => m.items[*parent]
                        .submenu
                        .as_ref()
                        .zip(child.hot)
                        .map(|(sub, i)| sub.items[i].id),
                    _ => t.open.hot.map(|i| m.items[i].id),
                };
                let Some(id) = chosen else {
                    return Effect::None;
                };
                let action = t.actions.get(id as usize).cloned().unwrap_or(Action::None);
                self.menu = None;
                return self.act(action, clip);
            }
            _ => {
                // On the Mac typed letters come as the key, with no text.
                let typed = match key {
                    Key::Character(c) => Some(c.as_str()),
                    Key::Named(NamedKey::Space) => Some(" "),
                    _ => text,
                };
                let typed = typed.filter(|s| s.chars().all(|c| !c.is_control()));
                let Some(typed) = typed.filter(|s| !s.is_empty()) else {
                    return Effect::None;
                };
                let fresh = t
                    .typed
                    .1
                    .is_some_and(|at| at.elapsed() < Duration::from_secs(1));
                if !fresh {
                    t.typed.0.clear();
                }
                t.typed.0.push_str(typed);
                t.typed.1 = Some(Instant::now());
                let found = t.typed.0.clone();
                if let (true, Some((parent, child))) = (in_child, &mut t.submenu) {
                    if let Some(m) = t.menus[menu].items[*parent].submenu.as_ref() {
                        menu::jump(m, child, &found);
                    }
                } else if menu::jump(&t.menus[menu], &mut t.open, &found) {
                    t.submenu = None;
                }
            }
        }
        Effect::None
    }

    pub(super) fn open_popup(&mut self, hit: Hit, label: &mut Label, env: &Env) {
        if hit == Hit::ColorPopup {
            // Font Color is the palette, not a list of names.
            let anchor = self.toolbar_popup_rect(hit);
            self.open_tool_palette(anchor);
            return;
        }
        let cx = self.context(env);
        let (m, actions) = match hit {
            Hit::FontPopup => app_menus::font_popup(&cx),
            Hit::SizePopup => app_menus::size_popup(&cx),
            _ => app_menus::style_popup(&cx),
        };
        let anchor = self.toolbar_popup_rect(hit);
        let bounds = Rect::new(0.0, 0.0, self.width, self.height);
        let open = menu::place(label, &m, anchor, bounds, true);
        self.menu = Some(MenuTrack {
            source: MenuSource::Popup(hit),
            menus: vec![m],
            actions,
            open,
            submenu: None,
            typed: (String::new(), None),
            opened: Instant::now(),
            held: true,
        });
    }
}
