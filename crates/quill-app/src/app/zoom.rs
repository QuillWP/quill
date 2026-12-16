//! Editable toolbar zoom and one-shot fitting of the visible page.
use super::WinState;
use super::menu_track::{MenuSource, MenuTrack};
use crate::app_menus::Action;
use crate::app_menus::{ZOOM_FILL_HORIZONTAL, ZOOM_FILL_VERTICAL};
use crate::canvas::{Canvas, Label, Rect, color};
use crate::canvas::{LabelFont, round_rect};
use crate::dialog::DKey;
use crate::menu::Menu;
use crate::{bars, menu, toolbar};
use std::time::Instant;

const WIDTH: f32 = 112.0;
const NARROW_WIDTH: f32 = 80.0;
const PRESETS: [f64; 5] = [50.0, 75.0, 100.0, 125.0, 150.0];
const CUSTOM: usize = PRESETS.len();
pub(super) const MIN: f64 = 10.0;
pub(super) const MAX: f64 = 800.0;

/// The scale `doc` was saved at, kept within the zoom box's range. None if
/// it does not say.
pub(super) fn saved_zoom(doc: &quill_core::Document) -> Option<f32> {
    let percent = f64::from(doc.props.window?.zoom) / 100.0;
    Some((percent.clamp(MIN, MAX) / 100.0) as f32)
}

pub(super) struct Edit {
    text: String,
    anchor: usize,
    caret: usize,
}

pub(super) fn percent_text(percent: f64) -> String {
    format!("{percent:.2}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_string()
        + "%"
}

fn parse(text: &str) -> Option<f64> {
    let text = text.trim();
    let n: f64 = text.strip_suffix('%').unwrap_or(text).trim().parse().ok()?;
    (n.is_finite() && (MIN..=MAX).contains(&n)).then_some((n * 100.0).round() / 100.0)
}

impl Edit {
    fn replace(&mut self, text: &str) {
        let (a, b) = (self.anchor.min(self.caret), self.anchor.max(self.caret));
        let value: String = text
            .chars()
            .filter(|c| c.is_ascii_digit() || matches!(c, '.' | '%' | ' '))
            .collect();
        if self.text.len() - (b - a) + value.len() > 12 {
            return;
        }
        self.text.replace_range(a..b, &value);
        self.caret = a + value.len();
        self.anchor = self.caret;
    }
}

impl WinState {
    pub(super) fn zoom_box(&self) -> Option<Rect> {
        if self.ribbon_height() > 0.0 {
            // A narrow window gives the tabs room for the Picture tab.
            let narrow = self.width < 560.0;
            return Some(self.ribbon_zoom_box(if narrow { NARROW_WIDTH } else { WIDTH }));
        }
        if self.toolbar.rows.is_some() {
            return self.editable_item_rect(crate::editable_toolbar::Item::Zoom);
        }
        let (top, height) = if self.toolbar.show {
            (self.toolbar_top(), toolbar::thickness(false))
        } else if self.toolbar.show_formatting {
            (
                self.formatting_toolbar_top(),
                bars::formatting_toolbar_height(),
            )
        } else {
            return None;
        };
        Some(Rect::new(
            self.width - WIDTH - 8.0,
            top + 3.0,
            WIDTH,
            (height - 6.0).max(20.0),
        ))
    }

    pub(super) fn begin_zoom_edit(&mut self) {
        let text = percent_text(self.zoom.scale as f64 * 100.0);
        let end = text.len();
        self.zoom.edit = Some(Edit {
            text,
            anchor: 0,
            caret: end,
        });
        for (_, d) in &mut self.dialogs {
            if d.modeless {
                d.inactive = true;
            }
        }
    }

    pub(super) fn apply_zoom(&mut self, percent: f64) {
        if !percent.is_finite() {
            return;
        }
        let percent = (percent.clamp(MIN, MAX) * 100.0).round() / 100.0;
        let old = self.zoom.scale;
        self.zoom.scale = (percent / 100.0) as f32;
        self.zoom.edit = None;
        self.view.status = None;
        let new = self.zoom.scale;
        self.main_view_mut().zoom_around_center(old, new);
    }

    /// The zoom to save with the document, in hundredths of a percent.
    pub(super) fn zoom_hundredths(&self) -> u32 {
        (self.zoom.scale as f64 * 10000.0).round() as u32
    }

    /// Open at the zoom the document was saved at, if it says one; else
    /// the window keeps the Preferences zoom it started with.
    pub(super) fn open_at_saved_zoom(&mut self) {
        if let Some(scale) = saved_zoom(&self.view.doc) {
            self.zoom.scale = scale;
        }
    }

    /// Zoom In (`step` 1) or Out (-1) to the next 10% mark, or back to
    /// 100% (0).
    pub(super) fn zoom_step(&mut self, step: i8) {
        let now = self.zoom.scale as f64 * 100.0;
        let percent = match step {
            0 => 100.0,
            s if s > 0 => ((now + 0.5) / 10.0).floor() * 10.0 + 10.0,
            _ => ((now - 0.5) / 10.0).ceil() * 10.0 - 10.0,
        };
        self.apply_zoom(percent.clamp(MIN, MAX));
    }

    /// Zoom by `factor` about the middle of the window, as a pinch or
    /// ⌘-scroll does: the part of the document in the middle of the window
    /// stays there. `save` is the end of a gesture, which settles the zoom
    /// as the zoom box does.
    pub(super) fn zoom_by(&mut self, factor: f64, save: bool) {
        let old = self.zoom.scale;
        let percent = (old as f64 * 100.0 * factor).clamp(MIN, MAX);
        if !percent.is_finite() {
            return;
        }
        if save {
            self.apply_zoom(percent);
        } else {
            self.zoom.scale = (percent / 100.0) as f32;
            self.zoom.edit = None;
            let new = self.zoom.scale;
            self.main_view_mut().zoom_around_center(old, new);
        }
    }

    pub(super) fn commit_zoom(&mut self) -> bool {
        let Some(edit) = &self.zoom.edit else {
            return true;
        };
        if let Some(n) = parse(&edit.text) {
            self.apply_zoom(n);
            true
        } else {
            self.view.status = Some("Enter a zoom percentage from 10% to 800%.".into());
            false
        }
    }

    pub(super) fn zoom_text(&mut self, text: &str) {
        if let Some(edit) = &mut self.zoom.edit {
            edit.replace(text);
        }
    }

    pub(super) fn zoom_selection(&self) -> Option<String> {
        let e = self.zoom.edit.as_ref()?;
        let (a, b) = (e.anchor.min(e.caret), e.anchor.max(e.caret));
        (a != b).then(|| e.text[a..b].to_string())
    }

    pub(super) fn zoom_key(&mut self, key: DKey, text: Option<&str>) {
        match key {
            DKey::Return | DKey::Tab { .. } => {
                self.commit_zoom();
            }
            DKey::Escape => {
                self.zoom.edit = None;
            }
            _ => {
                if let Some(e) = &mut self.zoom.edit {
                    match key {
                        DKey::SelectAll => {
                            e.anchor = 0;
                            e.caret = e.text.len();
                        }
                        DKey::Backspace => {
                            if e.anchor == e.caret {
                                e.anchor = e.caret.saturating_sub(1);
                            }
                            e.replace("");
                        }
                        DKey::Delete => {
                            if e.anchor == e.caret {
                                e.anchor = (e.caret + 1).min(e.text.len());
                            }
                            e.replace("");
                        }
                        DKey::Left => {
                            e.caret = if e.anchor != e.caret {
                                e.anchor.min(e.caret)
                            } else {
                                e.caret.saturating_sub(1)
                            };
                            e.anchor = e.caret;
                        }
                        DKey::Right => {
                            e.caret = if e.anchor != e.caret {
                                e.anchor.max(e.caret)
                            } else {
                                (e.caret + 1).min(e.text.len())
                            };
                            e.anchor = e.caret;
                        }
                        DKey::Char => {
                            if let Some(text) = text {
                                e.replace(text);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    pub(super) fn choose_zoom(&mut self, choice: u8) {
        self.choose_zoom_in(choice, true);
    }

    /// `choose_zoom`; with `switch_view` false the fill choices zoom the
    /// view the window is in, rather than moving to Page Layout.
    pub(super) fn choose_zoom_in(&mut self, choice: u8, switch_view: bool) {
        if let Some(&n) = PRESETS.get(choice as usize) {
            self.apply_zoom(n);
            return;
        }
        if usize::from(choice) == CUSTOM {
            self.begin_zoom_edit();
            return;
        }
        let horizontal = match choice {
            ZOOM_FILL_HORIZONTAL => true,
            ZOOM_FILL_VERTICAL => false,
            _ => return,
        };
        let current = self.main_view().visible_page();
        let v = self.main_view();
        let (pw, ph) = v.page_size();
        let space = if horizontal { v.area.w } else { v.area.h } as f64 * self.zoom.scale as f64;
        let page = if horizontal && v.page_view {
            v.page_row_width()
        } else if horizontal {
            pw
        } else {
            ph
        } as f64;
        let n = space / (page + 2.0 * crate::docview::PAGE_GAP as f64) * 100.0;
        self.apply_zoom(n);
        if !switch_view {
            return;
        }
        let v = self.main_view_mut();
        v.page_view = true;
        v.headers_wanted = true;
        v.show_page(current);
    }

    pub(super) fn zoom_click(&mut self, x: f32, y: f32, label: &mut Label) -> bool {
        let Some(r) = self.zoom_box() else {
            return false;
        };
        if !r.contains(x, y) {
            return false;
        }
        if x < r.right() - 24.0 {
            self.begin_zoom_edit();
            return true;
        }
        if !self.commit_zoom() {
            return true;
        }
        self.open_zoom_menu(r, label, false);
        true
    }

    pub(super) fn open_zoom_menu(&mut self, r: Rect, label: &mut Label, above: bool) {
        let (mut m, actions) = self.zoom_menu();
        if above && self.zoom_box().is_none() {
            m.items[CUSTOM].enabled = false;
        }
        let bounds = Rect::new(0.0, 0.0, self.width, self.height);
        let anchor = if above {
            Rect::new(r.x, 0.0, r.w, r.h)
        } else {
            r
        };
        let mut open = menu::place(label, &m, anchor, bounds, !above);
        if above {
            open.rect.y = (r.y - open.rect.h).max(0.0);
        }
        self.menu = Some(MenuTrack {
            source: MenuSource::Zoom,
            menus: vec![m],
            actions,
            open,
            submenu: None,
            typed: (String::new(), None),
            opened: Instant::now(),
            held: true,
        });
    }

    pub(super) fn zoom_menu(&self) -> (Menu, Vec<Action>) {
        let labels = [
            "50%",
            "75%",
            "100%",
            "125%",
            "150%",
            "Custom…",
            "Fill Horizontal",
            "Fill Vertical",
        ];
        let mut items = Vec::new();
        let mut actions = Vec::new();
        for (i, name) in labels.iter().enumerate() {
            if i == ZOOM_FILL_HORIZONTAL as usize {
                items.push(menu::Item::separator());
            }
            items.push(
                menu::Item::new(*name, i as u32).checked(
                    PRESETS
                        .get(i)
                        .is_some_and(|n| (*n - self.zoom.scale as f64 * 100.0).abs() < 0.005),
                ),
            );
            actions.push(Action::Zoom(i as u8));
        }
        let m = Menu {
            title: "Zoom".into(),
            items,
        };
        (m, actions)
    }

    pub(super) fn draw_zoom(&self, c: &mut Canvas, label: &mut Label) {
        let Some(r) = self.zoom_box() else {
            return;
        };
        let font = quill_layout::fonts::UI_FONT;
        if self.toolbar.rows.is_none() {
            c.fill(
                Rect::new(r.x - 8.0, r.y - 3.0, self.width - r.x + 8.0, r.h + 6.0),
                bars::background(),
            );
        }
        // The ribbon's controls are square.
        let square = self.ribbon_height() > 0.0;
        let size = if square {
            12.0 * crate::ribbon::text_scale()
        } else {
            12.0
        };
        let shape = |c: &mut Canvas, r: Rect, radius: f32, color: u32| {
            if square {
                c.fill(r, color);
            } else {
                round_rect(c, r, radius, color);
            }
        };
        let rim = if self.zoom.edit.is_some() {
            0x0A84FF
        } else {
            0xB8B8B8
        };
        shape(c, r, 4.0, rim);
        let hair = c.hair();
        shape(c, r.inset(hair), 3.0, color::WHITE);
        c.vline(r.right() - 24.0, r.y + 2.0, r.bottom() - 2.0, 0xDDDDDD);
        label.draw(
            c,
            LabelFont::new(font, 11.0, false),
            r.right() - 17.0,
            r.y + 14.0,
            "▾",
            0x444444,
        );
        let field_clip = c.set_clip(Rect::new(r.x + 4.0, r.y + 1.0, r.w - 32.0, r.h - 2.0));
        let text = self.zoom.edit.as_ref().map_or_else(
            || percent_text(self.zoom.scale as f64 * 100.0),
            |e| e.text.clone(),
        );
        if let Some(e) = &self.zoom.edit {
            let (a, b) = (e.anchor.min(e.caret), e.anchor.max(e.caret));
            let start = label.width(font, size, false, &text[..a]);
            let end = label.width(font, size, false, &text[..b]);
            c.fill(
                Rect::new(r.x + 6.0 + start, r.y + 3.0, end - start, r.h - 6.0),
                0xC5DFFF,
            );
            let caret = label.width(font, size, false, &text[..e.caret]);
            c.vline(r.x + 6.0 + caret, r.y + 3.0, r.bottom() - 3.0, 0x333333);
        }
        label.draw(
            c,
            LabelFont::new(font, size, false),
            r.x + 6.0,
            r.y + 15.0,
            &text,
            0x202020,
        );
        c.restore_clip(field_clip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Env;
    use crate::commands as command_map;
    use crate::commands::{Cmd, Mods};
    use crate::docview::{Clipboard, DocView, Effect};
    use quill_core::Document;
    use quill_layout::GlyphCache;
    use winit::keyboard::Key;
    #[test]
    fn percentage_input_rejects_invalid_and_rounds_to_display_precision() {
        assert_eq!(parse("125.25%"), Some(125.25));
        assert_eq!(parse(" 75 % "), Some(75.0));
        for text in ["", "NaN", "inf", "9", "801", "100%%"] {
            assert_eq!(parse(text), None, "{text}");
        }
        assert_eq!(percent_text(100.0), "100%");
        assert_eq!(percent_text(63.75), "63.75%");
    }

    /// A document saved at a zoom opens at it, kept within the zoom box's
    /// range, and opening it into an empty window takes it too. One that
    /// does not say keeps the window's zoom.
    #[test]
    fn a_document_opens_at_its_saved_zoom() {
        let at = |zoom| {
            let mut doc = quill_core::text::from_plain_text("Zoomed");
            doc.props.window = Some(quill_core::document::SavedWindow { frame: None, zoom });
            doc
        };
        let state = WinState::new(DocView::new(at(12550), "Zoom".into()));
        assert_eq!(state.zoom_hundredths(), 12550);
        for (zoom, percent) in [(0, MIN), (500, MIN), (99_999_999, MAX)] {
            let state = WinState::new(DocView::new(at(zoom), "Zoom".into()));
            assert_eq!(state.zoom_hundredths(), (percent * 100.0) as u32, "{zoom}");
        }
        let mut state = WinState::new(DocView::new(Document::new(), "Untitled1".into()));
        state.zoom.scale = 0.9;
        state.view = DocView::new(at(20000), "Zoom".into());
        state.open_at_saved_zoom();
        assert_eq!(state.zoom_hundredths(), 20000);
        state.view = DocView::new(Document::new(), "Plain".into());
        state.open_at_saved_zoom();
        assert_eq!(state.zoom_hundredths(), 20000);
    }

    #[test]
    fn toolbar_zoom_editing_does_not_change_document_or_its_undo_history() {
        let mut state = WinState::new(DocView::new(
            quill_core::text::from_plain_text("Keep this document"),
            "Zoom".into(),
        ));
        let before = state.view.doc.main.clone();
        let was_modified = state.view.doc.is_modified();
        let undo = state.view.doc.undo_label().map(str::to_string);
        let mut clip = Clipboard::new();
        state.begin_zoom_edit();
        state.zoom_key(DKey::Char, Some("125.5%"));
        state.zoom_key(DKey::Return, None);
        assert!((state.zoom.scale - 1.255).abs() < 0.00001);
        assert_eq!(state.zoom_hundredths(), 12550);
        state.begin_zoom_edit();
        state.act(Action::Cmd(Cmd::SelectAll), &mut clip);
        state.zoom_text("9%");
        assert!(!state.commit_zoom());
        assert!(state.zoom.edit.is_some());
        state.zoom_key(DKey::Escape, None);
        assert!((state.zoom.scale - 1.255).abs() < 0.00001);
        for (i, n) in PRESETS.iter().enumerate() {
            state.choose_zoom(i as u8);
            assert!((state.zoom.scale as f64 * 100.0 - n).abs() < 0.0001);
        }
        assert_eq!(state.view.doc.main, before);
        assert_eq!(state.view.doc.is_modified(), was_modified);
        assert_eq!(state.view.doc.undo_label().map(str::to_string), undo);
    }

    #[test]
    fn fit_uses_visible_page_not_caret_or_total_document_height() {
        let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
            return;
        };
        let doc =
            quill_core::text::from_plain_text(&"A paragraph on a long document.\n".repeat(260));
        let mut state = WinState::new(DocView::new(doc, "Pages".into()));
        state.zoom.scale = 1.0;
        state.view.page_view = true;
        state.view.area = Rect::new(0.0, 100.0, 800.0, 550.0);
        state.view.update_layout(&mut fonts);
        assert!(state.view.page_count() > 3);
        state.view.show_page(3);
        assert_eq!(state.view.caret_page(), 0);
        assert_eq!(state.view.visible_page(), 3);
        let (_, height) = state.view.page_size();
        let expected = (550.0 / (height as f64 + 2.0 * crate::docview::PAGE_GAP as f64) * 10000.0)
            .round()
            / 100.0;
        state.act(Action::Zoom(ZOOM_FILL_VERTICAL), &mut Clipboard::new());
        assert!((state.zoom.scale as f64 * 100.0 - expected).abs() < 0.0001);
        assert_eq!(
            percent_text(state.zoom.scale as f64 * 100.0),
            percent_text(expected)
        );
        assert_eq!(state.view.visible_page(), 3);
        state.zoom.scale = 1.25;
        state.view.area.w = 400.0;
        let (width, _) = state.view.page_size();
        let expected = (500.0 / (width as f64 + 2.0 * crate::docview::PAGE_GAP as f64) * 10000.0)
            .round()
            / 100.0;
        state.act(Action::Zoom(ZOOM_FILL_HORIZONTAL), &mut Clipboard::new());
        assert!((state.zoom.scale as f64 * 100.0 - expected).abs() < 0.0001);
        assert_eq!(state.view.visible_page(), 3);
    }

    #[test]
    fn clicking_the_zoom_dropdown_applies_the_clicked_preset() {
        let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
            return;
        };
        let mut cache = GlyphCache::new();
        let mut label = Label {
            fonts: &mut fonts,
            cache: &mut cache,
        };
        let mut state = WinState::new(DocView::new(Document::new(), "Zoom".into()));
        state.width = 900.0;
        state.height = 700.0;
        state.ui = 1.0;
        let r = state.zoom_box().unwrap();
        assert!(state.zoom_click(r.right() - 10.0, r.y + 10.0, &mut label));
        let m = state.menu.as_ref().unwrap();
        let row = menu::item_rect(m.menu(), &m.open, 2).unwrap();
        let (x, y) = (row.x + row.w / 2.0, row.y + row.h / 2.0);
        let env = Env {
            font_names: &[],
            font_families: &[],
            recent: &[],
            windows: &[],
        };
        let mut clip = Clipboard::new();
        state.mouse_down(x, y, Mods::default(), &mut label, &env, &mut clip);
        state.mouse_up(x, y, &mut clip);
        assert_eq!(state.zoom.scale, 1.0);
        assert!(state.menu.is_none());
        assert!(!state.view.doc.is_modified());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_zoom_dropdown_is_handed_to_the_system_menu_on_the_mac() {
        let Some(mut fonts) = crate::pdf::tests::test_fonts() else {
            return;
        };
        let mut cache = GlyphCache::new();
        let mut label = Label {
            fonts: &mut fonts,
            cache: &mut cache,
        };
        let mut state = WinState::new(DocView::new(Document::new(), "Zoom".into()));
        state.width = 900.0;
        state.height = 700.0;
        state.ui = 2.0;
        let r = state.zoom_box().unwrap();
        assert!(state.zoom_click(r.right() - 10.0, r.y + 10.0, &mut label));
        let rect = state.menu.as_ref().unwrap().open.rect;
        let (menu, actions, at) = state.take_popup_menu().unwrap();
        assert!(state.menu.is_none(), "Quill draws nothing itself");
        assert_eq!(menu.items[2].label, "100%");
        assert_eq!(actions[menu.items[2].id as usize], Action::Zoom(2));
        assert_eq!(at, ((rect.x * 2.0) as f64, (rect.y * 2.0) as f64));
        assert!(state.take_popup_menu().is_none());
    }

    #[test]
    fn preview_command_shortcut_and_saved_toolbar_route_to_platform_preview() {
        let mut view = DocView::new(Document::new(), "Preview".into());
        let mut clip = Clipboard::new();
        assert_eq!(
            view.exec(Cmd::PrintPreview, false, &mut clip),
            Effect::NativePreview
        );
        let cmd = command_map::lookup(
            &Key::Character("i".into()),
            Some('i'),
            Mods {
                cmd: true,
                opt: true,
                ..Default::default()
            },
        );
        assert_eq!(cmd, Some(Cmd::PrintPreview));
        assert_eq!(view.exec(Cmd::Print, false, &mut clip), Effect::Print);
        assert_eq!(view.exec(Cmd::SavePdf, false, &mut clip), Effect::SavePdf);
    }
    #[test]
    fn zoom_keys_step_to_the_next_ten_percent() {
        crate::settings::update(|s| *s = crate::settings::Settings::default());
        let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
        let mut clip = Clipboard::new();
        let key = |c: char, shift: bool| {
            command_map::lookup(
                &Key::Character(c.to_string().into()),
                Some(c),
                Mods {
                    cmd: true,
                    shift,
                    ..Default::default()
                },
            )
        };
        assert_eq!(key('=', false), Some(Cmd::ZoomIn));
        assert_eq!(key('-', false), Some(Cmd::ZoomOut));
        assert_eq!(key('0', false), Some(Cmd::Zoom100));
        assert_eq!(key('=', true), Some(Cmd::Superscript));
        assert_eq!(key('-', true), Some(Cmd::Subscript));
        let pct = |s: &WinState| (s.zoom.scale * 100.0).round() as i32;
        state.zoom.scale = 1.0;
        assert_eq!(
            state.view.exec(Cmd::ZoomIn, false, &mut clip),
            Effect::Zoom(1)
        );
        state.zoom_step(1);
        assert_eq!(pct(&state), 110);
        state.zoom.scale = 0.75;
        state.zoom_step(1);
        assert_eq!(pct(&state), 80);
        state.zoom.scale = 0.75;
        state.zoom_step(-1);
        assert_eq!(pct(&state), 70);
        state.zoom_step(0);
        assert_eq!(pct(&state), 100);
        state.zoom.scale = 0.1;
        state.zoom_step(-1);
        assert_eq!(pct(&state), 10);
        crate::settings::update(|s| *s = crate::settings::Settings::default());
    }

    #[test]
    fn wheel_and_pinch_zoom_keep_the_middle_of_the_window_in_place() {
        let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
        state.zoom.scale = 1.0;
        state.view.area = Rect::new(0.0, 40.0, 800.0, 600.0);
        state.view.scroll_y = 100.0;
        // The spot of the document in the middle of the window.
        let middle = |s: &WinState| s.view.scroll_y + s.view.area.h / 2.0;
        let before = middle(&state);
        state.zoom_by(2.0, false);
        assert!((state.zoom.scale - 2.0).abs() < 1e-6);
        // The window shows half as much of the document at twice the zoom.
        state.view.area = Rect::new(0.0, 20.0, 400.0, 300.0);
        assert!((middle(&state) - before).abs() < 1e-3);
        state.zoom_by(0.5, false);
        state.view.area = Rect::new(0.0, 40.0, 800.0, 600.0);
        assert!((middle(&state) - before).abs() < 1e-3);
        state.zoom_by(1000.0, false);
        assert!((state.zoom.scale as f64 * 100.0 - MAX).abs() < 1e-3);
    }

    #[test]
    fn zoom_steps_presets_and_typed_values_keep_the_middle_too() {
        let mut state = WinState::new(DocView::new(Document::new(), "Doc".into()));
        state.zoom.scale = 1.0;
        state.view.area = Rect::new(0.0, 40.0, 800.0, 600.0);
        state.view.scroll_y = 5000.0;
        let before = state.view.scroll_y + state.view.area.h / 2.0;
        state.zoom_step(1);
        let z = state.zoom.scale;
        state.view.area = Rect::new(0.0, 40.0 / z, 800.0 / z, 600.0 / z);
        assert!((state.view.scroll_y + state.view.area.h / 2.0 - before).abs() < 1e-2);
        state.apply_zoom(250.0);
        let z = state.zoom.scale;
        state.view.area = Rect::new(0.0, 40.0 / z, 800.0 / z, 600.0 / z);
        assert!((state.view.scroll_y + state.view.area.h / 2.0 - before).abs() < 1e-2);
        crate::settings::update(|s| *s = crate::settings::Settings::default());
    }
}
