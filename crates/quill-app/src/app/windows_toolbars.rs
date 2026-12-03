//! Map Quill's toolbar layout to Windows controls.

use super::{WinState, zoom};
use crate::bars::{Hit, ParagraphToolbarState};
use crate::commands::Cmd;
use crate::editable_toolbar::{self, Item};
use crate::win_toolbar::{Button, Picture};
use crate::{bars, toolbar};

const STYLES: &str = "rect k 1 2 14 11\nrect W 2 3 12 9\nline k 10 3 10 12";
const UNDOCK: &str = "rect k 1 4 12 10\nrect W 2 5 10 8\nline k 6 1 15 1\nline k 15 1 15 9";

impl WinState {
    pub(super) fn windows_toolbar_visible(&self) -> bool {
        self.toolbar.edit.is_none()
            && self.menu.is_none()
            && self.dialogs.is_empty()
            && self.toolbar.color_palette.is_none()
            && self.toolbar.field_edit.is_none()
            && self.zoom.edit.is_none()
    }

    pub(super) fn windows_toolbar_buttons(&self) -> Vec<Button> {
        let view = &self.view;
        let chp = view.current_chp();
        let paragraph = ParagraphToolbarState {
            style: view.style_name().into(),
            pap: view.current_pap(),
            tab_type: self.toolbar.tab_type,
            columns: view.current_section().columns,
        };
        let tools = self.tool_state();
        let mut buttons = Vec::new();
        let make_icon = |spec, grid| Some(Picture::Vector(spec, grid));
        let make_button = |item, rect| {
            let (caption, picture, split, checked, enabled) = match item {
                Item::Spacer => return None,
                Item::Zoom => (
                    zoom::percent_text(f64::from(self.zoom.scale) * 100.0),
                    None,
                    true,
                    false,
                    true,
                ),
                Item::Stylesheets => (
                    "Stylesheets".into(),
                    make_icon(STYLES, (16, 16)),
                    false,
                    Self::palette_shown(),
                    true,
                ),
                Item::Control(hit) => {
                    let caption = || bars::tip(hit).unwrap_or_default();
                    match hit {
                        Hit::FontPopup => {
                            (view.doc.font_name(chp.font).into(), None, true, false, true)
                        }
                        Hit::SizePopup => (bars::format_size(chp.size), None, true, false, true),
                        Hit::StylePopup => (paragraph.style.to_string(), None, true, false, true),
                        Hit::ColorPopup => (
                            caption(),
                            Some(Picture::Swatch(chp.color.0)),
                            true,
                            false,
                            true,
                        ),
                        Hit::FormattingOverflow | Hit::ParagraphOverflow => (
                            caption(),
                            make_icon(bars::OVERFLOW_ICON, (16, 16)),
                            false,
                            false,
                            true,
                        ),
                        Hit::Tool(name) => {
                            let (spec, grid, command) = toolbar::picture_named(name)?;
                            let enabled = command != Some(Cmd::RepaginateNow)
                                && toolbar::enabled(command, &tools);
                            (
                                caption(),
                                make_icon(spec, grid),
                                false,
                                command == Some(Cmd::ShowMarks) && tools.show_marks,
                                enabled,
                            )
                        }
                        _ => {
                            let (spec, checked) = bars::character_button(hit, chp)
                                .or_else(|| bars::paragraph_button(hit, &paragraph))?;
                            (caption(), make_icon(spec, (16, 16)), false, checked, true)
                        }
                    }
                }
            };
            let tip = item.label();
            Some(Button {
                rect,
                caption,
                tip,
                picture,
                split,
                checked,
                enabled,
            })
        };

        if let Some(rows) = self.editable_rows() {
            let mut top = self.toolbar_top();
            for row in rows {
                let live = editable_toolbar::live_row(row, top, self.width);
                buttons.extend(
                    live.items
                        .into_iter()
                        .filter_map(|(item, rect)| make_button(item, rect)),
                );
                if let Some(rect) = live.overflow {
                    buttons.extend(make_button(Item::Control(Hit::FormattingOverflow), rect));
                }
                top += live.height;
            }
            return buttons;
        }

        if let Some((place, length)) = self.toolbar_place() {
            buttons.extend(
                toolbar::visible_buttons(place, length)
                    .into_iter()
                    .filter_map(|(index, rect)| {
                        let hit = if index == toolbar::overflow_index() {
                            Hit::FormattingOverflow
                        } else {
                            Hit::Tool(toolbar::picture_name(toolbar::slot(index).0))
                        };
                        make_button(Item::Control(hit), rect)
                    }),
            );
        }
        if self.toolbar.show_formatting {
            let controls = bars::visible_controls(
                false,
                self.formatting_toolbar_top(),
                self.formatting_controls_width(),
            );
            buttons.extend(
                controls
                    .into_iter()
                    .filter_map(|(hit, rect)| make_button(Item::Control(hit), rect)),
            );
            buttons.extend(make_button(Item::Stylesheets, self.styles_toggle_rect()));
            if let Some(rect) = self.styles_undock_rect() {
                buttons.push(Button {
                    rect,
                    caption: "Float Stylesheets".into(),
                    tip: "Float Stylesheets".into(),
                    picture: make_icon(UNDOCK, (16, 16)),
                    split: false,
                    checked: false,
                    enabled: true,
                });
            }
        }
        if self.toolbar.show_paragraph {
            let controls = bars::visible_controls(true, self.paragraph_toolbar_top(), self.width);
            buttons.extend(
                controls
                    .into_iter()
                    .filter_map(|(hit, rect)| make_button(Item::Control(hit), rect)),
            );
        }
        if let Some(rect) = self.zoom_box() {
            buttons.extend(make_button(Item::Zoom, rect));
        }
        buttons
    }
}
