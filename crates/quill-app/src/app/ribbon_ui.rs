//! The ribbon in a document window: where it sits, what it draws and what
//! a click on it does.

use super::{Env, WinState, format_edit};
use crate::app_menus::Action;
use crate::bars::{self, Hit};
use crate::canvas::{Canvas, Label, Rect};
use crate::commands::Cmd;
use crate::docview::{Clipboard, Effect};
use crate::ribbon::{self, Target};
use quill_core::StoryId;
use quill_layout::fonts::UI_FONT;

impl WinState {
    /// How much window height the ribbon takes: nothing when View > Ribbon
    /// hides it.
    pub(super) fn ribbon_height(&self) -> f32 {
        if self.toolbar.show {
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

    /// The contextual tab for the selection: Picture for a selected
    /// picture (even in a table), else Table in a table.
    fn ribbon_context(&self) -> Option<ribbon::Tab> {
        if self.view.selected_picture().is_some() {
            Some(ribbon::Tab::Picture)
        } else if self.view.current_pap().in_table {
            Some(ribbon::Tab::Table)
        } else {
            None
        }
    }

    pub(super) fn draw_ribbon(&self, c: &mut Canvas, label: &mut Label) {
        if self.ribbon_height() == 0.0 {
            return;
        }
        let state = &self.toolbar.ribbon;
        let context = self.ribbon_context();
        let tab = state.shown_tab(context);
        let edge = self.zoom_box().map_or(self.width, |r| r.x);
        let mut layout = ribbon::build_scrolled(
            self.toolbar_top(),
            (tab, context, state.folded),
            (self.width, edge),
            state.scroll(),
            &mut |size, text| label.width(UI_FONT, size, false, text),
        );
        layout.show_reopen(self.view.annotation_thread_resolved() == Some(true));
        let (formatting, paragraph) = self.bar_states();
        let available = self.view.availability();
        let enabled = |cmd| available.can(cmd);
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
            Cmd::ShowStylesheets => crate::settings::with(|s| s.show_styles_palette),
            Cmd::ViewFootnotes => self.pane_shows(|s| s == StoryId::Notes),
            Cmd::ViewAnnotations => self.pane_shows(|s| s == StoryId::Annotations),
            Cmd::Header => {
                self.pane_shows(|s| s.header_index_checked().is_some() && !s.is_footer())
            }
            Cmd::Footer => self.pane_shows(StoryId::is_footer),
            // As the context menu checks them: one of the two is on while
            // a picture is selected.
            Cmd::CropInPlace => view.cropping_in_place(),
            Cmd::ResizeInPlace => view.selected_picture().is_some() && !view.cropping_in_place(),
            Cmd::SplitWindow => self.split.panes.is_some(),
            Cmd::NormalView => !main.page_view && !main.outline,
            Cmd::PageLayoutView => main.page_view,
            Cmd::OutlineView => main.outline,
            _ => false,
        }
    }

    /// Whether the pane is open on a story `which` accepts.
    fn pane_shows(&self, which: impl Fn(StoryId) -> bool) -> bool {
        self.pane.as_ref().is_some_and(|p| which(p.story))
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
            Target::Cmd(cmd) if self.view.can(cmd) => self.act(Action::Cmd(cmd), clip),
            Target::Cmd(_) => Effect::None,
            Target::Bar(hit) => self.bar_click(hit, x, label, env, clip),
        })
    }

    /// Where a ribbon field's popup (font, size, color, style) opens.
    pub(super) fn toolbar_popup_rect(&self, hit: Hit) -> Rect {
        self.toolbar.ribbon.item_rect(hit).unwrap_or_default()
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
            columns: view.current_section().columns,
        };
        (bars::FormattingToolbarState { font, chp, edit }, paragraph)
    }
}
