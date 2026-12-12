//! The ribbon in a document window: where it sits, what it draws and what
//! a click on it does.

use super::{Env, WinState};
use crate::canvas::{Canvas, Label, Rect};
use crate::commands::Cmd;
use crate::docview::{Clipboard, Effect};
use crate::ribbon::{self, Target};
use crate::{app_menus::Action, toolbar};
use quill_core::StoryId;
use quill_layout::fonts::UI_FONT;

impl WinState {
    /// How much window height the ribbon takes: nothing when the classic
    /// toolbars are in use or the toolbar is hidden.
    pub(super) fn ribbon_height(&self) -> f32 {
        if self.toolbar.ribbon_on && self.toolbar.edit.is_none() && self.toolbar.show {
            self.toolbar.ribbon.height()
        } else {
            0.0
        }
    }

    /// The zoom box, at the right end of the tab strip.
    pub(super) fn ribbon_zoom_box(&self, width: f32) -> Rect {
        Rect::new(
            self.width - width - 8.0,
            self.toolbar_top() + 3.0,
            width,
            ribbon::TAB_H - 6.0,
        )
    }

    fn ribbon_picture(&self) -> bool {
        self.view.selected_picture().is_some()
    }

    pub(super) fn draw_ribbon(&self, c: &mut Canvas, label: &mut Label) {
        if self.ribbon_height() == 0.0 {
            return;
        }
        let state = &self.toolbar.ribbon;
        let picture = self.ribbon_picture();
        let tab = state.shown_tab(picture);
        let edge = self.zoom_box().map_or(self.width, |r| r.x);
        let mut layout = ribbon::build_scrolled(
            self.toolbar_top(),
            (tab, picture, state.folded),
            (self.width, edge),
            state.scroll(),
            &mut |size, text| label.width(UI_FONT, size, false, text),
        );
        layout.show_reopen(self.view.annotation_thread_resolved() == Some(true));
        let (formatting, paragraph) = self.bar_states();
        let tool = self.tool_state();
        let view = &self.view;
        let enabled = |cmd| ribbon_command_enabled(cmd, view, &tool);
        let on = |cmd| self.ribbon_command_on(cmd);
        let look = ribbon::Look {
            formatting: &formatting,
            paragraph: &paragraph,
            enabled: &enabled,
            pointer: self.pointer,
            on: &on,
        };
        ribbon::draw(c, label, &layout, (tab, state.folded, self.width), &look);
        state.set_layout(layout);
    }

    /// Whether a button's command is something that is on now, so the
    /// button shows pressed.
    pub(super) fn ribbon_command_on(&self, cmd: Cmd) -> bool {
        let view = &self.view;
        let main = self.main_view();
        match cmd {
            Cmd::Strikethru => view.current_chp().strike,
            Cmd::Bullet => view.in_bulleted_list(),
            Cmd::NumberedList => view.in_numbered_list(),
            Cmd::ShowMarks => view.show_marks,
            Cmd::TrackChanges => view.doc.props.track_changes,
            Cmd::ShowChanges => view.show_changes,
            Cmd::ViewFootnotes => self
                .pane
                .as_ref()
                .is_some_and(|p| p.story == StoryId::Notes),
            Cmd::SplitWindow => self.split.panes.is_some(),
            Cmd::NormalView => !main.page_view && !main.outline,
            Cmd::PageLayoutView => main.page_view,
            Cmd::OutlineView => main.outline,
            _ => false,
        }
    }

    /// The ribbon button under a point, as an index, for hover and tips.
    pub(super) fn ribbon_index_at(&self, x: f32, y: f32) -> Option<usize> {
        (self.ribbon_height() > 0.0)
            .then(|| self.toolbar.ribbon.index_at(x, y))
            .flatten()
    }

    /// A click on the ribbon: a tab, a button, or the panel behind them.
    pub(super) fn ribbon_click(
        &mut self,
        (x, y): (f32, f32),
        label: &mut Label,
        env: &Env,
        clip: &mut Clipboard,
    ) -> Option<Effect> {
        let top = self.toolbar_top();
        if y < top || y >= top + self.ribbon_height() {
            return None;
        }
        // The fold arrow, drawn in the strip, comes before the tabs.
        if let Some(item) = self.toolbar.ribbon.item_at(x, y)
            && item.target == Target::Fold
        {
            self.toolbar.ribbon.folded = !self.toolbar.ribbon.folded;
            return Some(Effect::None);
        }
        if let Some(tab) = self.toolbar.ribbon.tab_at(x, y) {
            self.toolbar.ribbon.show_tab(tab);
            self.toolbar.ribbon.folded = false;
            return Some(Effect::None);
        }
        let Some(item) = self.toolbar.ribbon.item_at(x, y) else {
            return Some(Effect::None);
        };
        Some(match item.target {
            Target::Fold => {
                self.toolbar.ribbon.folded = !self.toolbar.ribbon.folded;
                Effect::None
            }
            Target::Scroll(right) => {
                self.toolbar.ribbon.scroll_page(right);
                Effect::None
            }
            Target::Cmd(cmd) if ribbon_command_enabled(cmd, &self.view, &self.tool_state()) => {
                self.act(Action::Cmd(cmd), clip)
            }
            Target::Cmd(_) => Effect::None,
            Target::Bar(hit) => self.bar_click(hit, x, label, env, clip),
        })
    }

    /// Edit > Customize Toolbar works on the classic toolbars, so it takes
    /// the window off the ribbon first.
    pub(super) fn leave_ribbon(&mut self) {
        crate::settings::update(|s| s.ribbon = false);
        self.toolbar.ribbon_on = false;
        self.toolbar.rows = crate::editable_toolbar::current();
    }
}

fn ribbon_command_enabled(
    cmd: Cmd,
    view: &crate::docview::DocView,
    tool: &toolbar::ToolState,
) -> bool {
    match cmd {
        Cmd::UpdateBibliography => view.can_update_bibliography(),
        Cmd::InsertFrame => view.can_insert_frame(),
        Cmd::ReplyToAnnotation | Cmd::ResolveAnnotation => view.annotation_here().is_some(),
        _ => toolbar::enabled(Some(cmd), tool),
    }
}
