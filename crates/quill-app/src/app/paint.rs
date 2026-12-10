//! Drawing the whole window, in layers from the documents up to the menus,
//! dialogs and tips. The order of the steps is the order things are
//! painted, so a later one draws over an earlier one.

use super::menu_track::MenuSource;
use super::{Env, SPLIT_BOX, WinState, format_edit, revisions};
use crate::bars::{FormattingToolbarState, Hit, ParagraphToolbarState};
use crate::canvas::{Canvas, Label, Rect, color};
use crate::chrome::BAR;
use crate::docview::DocView;
use crate::format_dialogs::Which;
use crate::{bars, chrome, format_dialogs, menu, pane, toolbar};
use quill_core::StoryId;
use quill_layout::{Fonts, GlyphCache};

/// Where the window's parts went this time, for the steps after layout.
struct Layout {
    /// The window's size in points.
    w: f32,
    h: f32,
    /// The window's scale and the document's zoom.
    k: f32,
    z: f32,
    /// The top of the text area.
    top: f32,
    /// The width kept at the right for the scroll bar.
    gutter: f32,
    /// Whether the Review list is open at the side.
    sidebar: bool,
    /// Whether the split box sits above the scroll bar.
    split_box: bool,
    /// The two panes of a split window: the active one and the other.
    panes: Option<(Rect, Rect)>,
}

/// The status bar's text, taken before the panes are drawn.
struct StatusText {
    page: String,
    style: String,
    words: String,
    zoom: String,
    paragraphs: String,
    characters: String,
    message: Option<String>,
}

impl WinState {
    /// Draw the whole window.
    pub fn paint(
        &mut self,
        c: &mut Canvas,
        fonts: &mut Fonts,
        cache: &mut GlyphCache,
        env: &Env,
        focused: bool,
    ) {
        let layout = self.lay_out_window(c);
        // Only painting sees formatting being tried.
        let preview = self.show_preview(fonts);
        let editor_active = self.draw_documents(c, fonts, cache, &layout, focused);
        let old = c.zoom(layout.k);
        self.draw_scroll_bars(c, &layout);
        let status = self.status_text();
        self.draw_panes(c, fonts, cache, &layout, focused, editor_active);
        self.hide_preview(preview);
        let mut label = Label { fonts, cache };
        self.draw_status_bar(c, &mut label, &layout, &status);
        self.draw_bars(c, &mut label, env, layout.w);
        self.draw_overlays(c, &mut label, layout.w, layout.h);
        c.set_scale(old);
    }

    /// Size the window's parts and give each view and scroll bar its
    /// place. Clears the text area to white.
    fn lay_out_window(&mut self, c: &mut Canvas) -> Layout {
        let (ww, wh) = c.size();
        c.dark = self.dark;
        let k = self.ui;
        let z = self.view_zoom();
        let (w, h) = (ww / k, wh / k);
        self.width = w;
        self.height = h;
        self.ensure_review();
        #[cfg(target_os = "macos")]
        {
            self.view.grammar_mark = self.dialogs.iter_mut().find_map(|(which, dialog)| {
                if let Which::Grammar(state) = which {
                    state.mark(dialog, self.view.text_generation)
                } else {
                    None
                }
            });
        }
        self.sync_pane();
        if self.toolbar.edit.is_none() {
            self.toolbar.ribbon_on = crate::settings::ribbon_enabled();
            // The ribbon takes the place of every classic row, so the rows
            // are empty while it is showing.
            self.toolbar.rows = if self.toolbar.ribbon_on {
                Some(Vec::new())
            } else {
                crate::editable_toolbar::current()
            };
        }
        self.toolbar.show = crate::settings::with(|s| s.view_toolbar);
        let top = self.text_top();
        let bottom = h - BAR;
        let (x0, narrower) = self.side_toolbar();
        let gutter = self.right_gutter();
        let sidebar = self
            .pane
            .as_ref()
            .is_some_and(|p| p.story == StoryId::Annotations);
        let available = Rect::new(
            x0,
            top,
            w - if sidebar { BAR } else { gutter } - narrower,
            (bottom - top).max(0.0),
        );
        let background_scale = c.zoom(k);
        c.fill(
            Rect::new(0.0, top, w, (bottom - top).max(0.0)),
            color::WHITE,
        );
        c.set_scale(background_scale);
        let panel = self.pane.as_ref().map(|p| {
            if p.story == StoryId::Annotations {
                self.review_bounds(available)
            } else {
                pane::bounds(p.story, available)
            }
        });
        let split = panel.filter(|_| !sidebar).map_or(bottom, |r| r.y);
        let main_right = panel
            .filter(|_| sidebar)
            .map_or(available.right(), |r| r.x - revisions::DIVIDER_WIDTH);
        let badges = self.main_view().show_changes && self.main_view().doc.has_changes();
        let badge_lane = if badges { revisions::BADGE_LANE } else { 0.0 };
        let main_area = Rect::new(
            x0 * k / z,
            top * k / z,
            (main_right - x0 - badge_lane).max(0.0) * k / z,
            (split - top) * k / z,
        );
        let pane_text = if sidebar {
            0.0
        } else {
            pane::TITLE
                + self
                    .pane
                    .as_ref()
                    .map_or(pane::ICONS, |p| pane::icons(p.story))
        };
        let panel = panel.unwrap_or_default();
        let pane_area = Rect::new(
            panel.x * k / z,
            (panel.y + pane_text) * k / z,
            (panel.w - BAR).max(0.0) * k / z,
            (panel.h - pane_text).max(0.0) * k / z,
        );
        self.main_view_mut().area = main_area;
        if let Some(p) = &mut self.pane {
            p.bounds = panel;
        }
        if sidebar {
            // The comments view is the open annotation's text field: its
            // width is the field's here, its place the list's when drawn.
            let (x, width) = WinState::review_editor_span(panel);
            if let Some(v) = self.pane_view_mut() {
                v.area.x = x * k / z;
                v.area.w = width * k / z;
            }
        } else if let Some(v) = self.pane_view_mut() {
            v.area = pane_area;
        }
        // Without a split, the split box sits above the scroll bar.
        let split_box =
            !self.native.scrollbars && self.pane.is_none() && self.split.panes.is_none();
        let box_h = if split_box { SPLIT_BOX } else { 0.0 };
        self.vscroll = Rect::new(
            if sidebar {
                w - narrower - BAR
            } else {
                main_right - if self.native.scrollbars { BAR } else { 0.0 }
            },
            top + box_h,
            BAR,
            split - top - box_h,
        );
        if sidebar {
            self.split.other_scrollbar = Rect::default();
        } else if self.pane.is_some() {
            self.split.other_scrollbar = Rect::new(
                panel.right() - BAR,
                panel.y + pane_text,
                BAR,
                (panel.h - pane_text).max(0.0),
            );
        }
        let panes = self.active_rects();
        if let Some((a, o)) = panes {
            self.view.area = Rect::new(a.x * k / z, a.y * k / z, a.w * k / z, a.h * k / z);
            self.vscroll = Rect::new(w - BAR, a.y, BAR, a.h);
            self.split.other_scrollbar = Rect::new(w - BAR, o.y, BAR, o.h);
        }
        Layout {
            w,
            h,
            k,
            z,
            top,
            gutter,
            sidebar,
            split_box,
            panes,
        }
    }

    /// Lay out and draw the document views at the document's zoom: the
    /// main view, the pane's, the other half of a split window, and a
    /// frame being dragged. Returns whether the comments view, which the
    /// Review list draws later, has the keyboard.
    fn draw_documents(
        &mut self,
        c: &mut Canvas,
        fonts: &mut Fonts,
        cache: &mut GlyphCache,
        layout: &Layout,
        focused: bool,
    ) -> bool {
        let Layout {
            k,
            z,
            sidebar,
            panes,
            ..
        } = *layout;
        let editor_has_text = self.text_target() == super::input::TextTarget::Document;
        if !editor_has_text {
            self.view.end_composing();
        }
        let live = focused && editor_has_text;
        // Hyphenation looks for its next place once a change is laid out.
        if let Some((Which::Hyphenation(st), d)) = self.dialogs.last_mut() {
            self.view.update_layout(fonts);
            // It reads the glyphs of paragraphs anywhere in the document.
            self.view.restore_all(fonts);
            crate::lang_dialogs::hyphenation_refresh(st, d, &mut self.view);
        }
        self.refresh_review();
        let (rev, comment) = if sidebar {
            self.review_emphasis()
        } else {
            (0, 0)
        };
        crate::docview::set_review_emphasis(rev, comment);
        let resize_text_width = self.review.resize.and(self.review.resize_text_width);
        let mut views: Vec<(&mut DocView, bool)> = Vec::new();
        match &mut self.pane {
            Some(p) => {
                let (a, b) = (&mut self.view, &mut p.other);
                views.push((a, live));
                views.push((b, false));
            }
            None => views.push((&mut self.view, live)),
        }
        let document_scale = c.zoom(z);
        // The Review list draws the comments view on its open row, later.
        let mut editor_active = false;
        for (v, active) in views {
            // Move and clip the pane immediately during a drag, reusing its
            // existing wrapping. Reflow once at the final width on release.
            let width = v.area.w;
            if v.captions
                && let Some(frozen) = resize_text_width
            {
                v.area.w = frozen;
            }
            if v.captions {
                v.set_comment_scale(k / z);
            }
            v.update_layout(fonts);
            v.scroll_y = v.scroll_y.clamp(0.0, v.max_scroll());

            if v.captions && sidebar {
                v.area.w = width;
                editor_active = active;
                continue;
            }
            v.prepare(fonts);
            v.area.w = width;
            v.draw(c, fonts, cache, active);
        }
        crate::docview::set_review_emphasis(0, 0);
        // The other pane of a split window: the same view, scrolled and
        // placed as that pane.
        if let (Some((a, o)), Some(sp)) = (panes, &mut self.split.panes) {
            let v = &mut self.view;
            sp.other_scroll = sp.other_scroll.clamp(0.0, v.max_scroll());
            std::mem::swap(&mut v.scroll_y, &mut sp.other_scroll);
            v.area = Rect::new(o.x * k / z, o.y * k / z, o.w * k / z, o.h * k / z);
            v.prepare(fonts);
            v.draw(c, fonts, cache, false);
            v.area = Rect::new(a.x * k / z, a.y * k / z, a.w * k / z, a.h * k / z);
            std::mem::swap(&mut v.scroll_y, &mut sp.other_scroll);
        }
        if let Some(d) = &self.frame_drag {
            let view = self.main_view();
            let clip = c.set_clip(view.area);
            c.frame(view.frame_target_rect(d.page, d.target), 0x0A84FF);
            c.restore_clip(clip);
        }
        c.set_scale(document_scale);
        editor_active
    }

    /// The main view's scroll bar, the split box, and a split window's
    /// second scroll bar and divider.
    fn draw_scroll_bars(&self, c: &mut Canvas, layout: &Layout) {
        let Layout {
            w, top, split_box, ..
        } = *layout;
        let max = self.main_view().max_scroll();
        let frac = if max > 0.0 {
            self.main_view().scroll_y / max
        } else {
            0.0
        };
        let pressed = self.scroll_press.map(|p| p.0);
        if !self.native.scrollbars {
            chrome::draw_scroll(c, self.vscroll, frac, true, max > 0.0, pressed);
        }
        if split_box {
            // The split box: a grip to drag the window into two panes.
            let r = Rect::new(w - BAR, top, BAR, SPLIT_BOX);
            c.fill(r, chrome::TRACK);
            c.fill(Rect::new(r.x, r.y, c.hair(), r.h), chrome::EDGE);
            c.fill(Rect::new(r.x + 4.0, r.y + 2.0, r.w - 8.0, 1.0), 0xA0A0A0);
            c.fill(Rect::new(r.x + 4.0, r.y + 4.0, r.w - 8.0, 1.0), 0xA0A0A0);
        }
        if let (Some(divider), Some(sp)) = (self.split_divider(), &self.split.panes) {
            let of = if max > 0.0 {
                sp.other_scroll / max
            } else {
                0.0
            };
            if !self.native.scrollbars {
                chrome::draw_scroll(c, self.split.other_scrollbar, of, true, max > 0.0, None);
            }
            // The bar between the panes, flat with hairline edges.
            c.fill(divider, chrome::TRACK);
            c.fill(
                Rect::new(divider.x, divider.y, divider.w, c.hair()),
                chrome::EDGE,
            );
            c.fill(
                Rect::new(divider.x, divider.bottom() - c.hair(), divider.w, c.hair()),
                chrome::EDGE,
            );
        }
        if let Some(dy) = self.split.drag {
            // The divider follows the pointer while it is dragged.
            c.fill(Rect::new(0.0, dy - 1.0, w, 2.0), color::GRAY_DARK);
        }
    }

    /// What the status bar says about the main view.
    fn status_text(&mut self) -> StatusText {
        let selection = self.view.sel;
        let selected = if selection.is_empty() {
            None
        } else {
            let generation = self.view.text_generation;
            let words = match self.selected_words {
                Some((cached, sel, count)) if cached == generation && sel == selection => count,
                _ => {
                    let count = if selection.range()
                        == (self.view.doc.main.start(), self.view.doc.main.end())
                    {
                        self.view.status_count.words
                    } else {
                        quill_core::text::selected_words(&self.view.doc, selection)
                    };
                    self.selected_words = Some((generation, selection, count));
                    count
                }
            };
            Some(words)
        };
        let main = self.main_view();
        let mut words = chrome::count_label(main.status_count.words, "word");
        if let Some(selected) = selected {
            words.push_str(&format!(" · {} selected", chrome::count_number(selected)));
        }
        StatusText {
            page: format!(
                "Page {} of {}",
                main.caret_page() + 1,
                main.page_count().max(1)
            ),
            style: self.view.style_name(),
            words,
            zoom: super::zoom::percent_text(self.zoom.scale as f64 * 100.0) + " ▾",
            paragraphs: chrome::count_label(main.status_count.paragraphs, "paragraph"),
            characters: chrome::count_label(main.status_count.characters, "character"),
            message: self.view.status.clone(),
        }
    }

    /// The pane's title bar and scroll bar, the Review list with the
    /// change badges and the comments view on its open row, and the ring
    /// and link that tie a comment to its text.
    fn draw_panes(
        &mut self,
        c: &mut Canvas,
        fonts: &mut Fonts,
        cache: &mut GlyphCache,
        layout: &Layout,
        focused: bool,
        editor_active: bool,
    ) {
        let Layout { k, z, sidebar, .. } = *layout;
        let pressed = self.scroll_press.map(|p| p.0);
        let mut label = Label {
            fonts: &mut *fonts,
            cache: &mut *cache,
        };
        if let Some(p) = &self.pane {
            let title = if p.story == StoryId::Annotations {
                "Comments".to_string()
            } else if p.story.header_index_checked().is_some()
                && self.main_view().doc.sections().len() > 1
            {
                format!("{} · Section {}", p.story.name(), p.section + 1)
            } else {
                p.story.name().to_string()
            };
            let same = self.same_as_previous_allowed();
            if p.story != StoryId::Annotations {
                pane::draw(
                    c,
                    &mut label,
                    p.bounds,
                    &title,
                    p.focused && focused,
                    p.story,
                    same,
                );
            }
            if !self.native.scrollbars {
                let v = self.pane_view().unwrap();
                let max = v.max_scroll();
                let frac = if max > 0.0 { v.scroll_y / max } else { 0.0 };
                chrome::draw_scroll(
                    c,
                    self.split.other_scrollbar,
                    frac,
                    true,
                    max > 0.0,
                    if p.focused { pressed } else { None },
                );
            }
        }
        self.draw_revisions(c, &mut label, z / k);
        self.draw_revision_badges(c, &mut label);
        if sidebar && let Some(p) = &mut self.pane {
            let v = if self.view.captions {
                &mut self.view
            } else {
                &mut p.other
            };
            if v.area.h > 0.0 {
                // The views draw at the document's zoom; the window's is
                // in effect here.
                let scale = c.zoom(z / k);
                v.prepare(fonts);
                v.draw(c, fonts, cache, editor_active);
                c.set_scale(scale);
            }
        }
        self.draw_editor_ring(c);
        self.draw_review_link(c, z / k);
    }

    /// The status bar, the horizontal scroll bar in it, and the grow box.
    fn draw_status_bar(
        &mut self,
        c: &mut Canvas,
        label: &mut Label,
        layout: &Layout,
        status: &StatusText,
    ) {
        let Layout { w, h, gutter, .. } = *layout;
        self.status_controls = chrome::draw_status(
            c,
            label,
            Rect::new(0.0, h - BAR, w - gutter, BAR),
            chrome::Status {
                page: &status.page,
                words: &status.words,
                zoom: &status.zoom,
                style: &status.style,
                paragraphs: &status.paragraphs,
                characters: &status.characters,
                message: status.message.as_deref(),
            },
        );
        if !self.native.scrollbars {
            let v = self.main_view();
            let max = v.max_scroll_x();
            chrome::draw_scroll(
                c,
                self.status_controls.horizontal,
                if max > 0.0 { v.scroll_x / max } else { 0.0 },
                false,
                max > 0.0,
                self.horizontal_press.map(|p| p.0),
            );
            chrome::draw_grow_box(c, Rect::new(w - BAR, h - BAR, BAR, BAR));
        }
    }

    /// The toolbar, the palettes, the formatting and paragraph toolbars,
    /// the ruler or outline bar, the zoom box and Quill's own menu bar.
    fn draw_bars(&mut self, c: &mut Canvas, label: &mut Label, env: &Env, w: f32) {
        if let Some((at, len)) = self.toolbar_place() {
            let ts = self.tool_state();
            let clip = c.set_clip(if at.vertical {
                Rect::new(at.x, at.y, toolbar::thickness(true), len)
            } else {
                Rect::new(at.x, at.y, len, toolbar::thickness(false))
            });
            toolbar::draw(
                c,
                label,
                at,
                len,
                &ts,
                self.toolbar.hover,
                self.toolbar.pressed,
            );
            c.restore_clip(clip);
        }
        self.draw_palette(c, label);
        self.draw_editable_toolbar(c, label);
        self.draw_ribbon(c, label);
        if self.toolbar.rows.is_none() && self.toolbar.show_formatting {
            self.draw_formatting_toolbar(c, label);
        }
        if self.toolbar.rows.is_none() && self.toolbar.show_paragraph {
            let v = &self.view;
            let ps = ParagraphToolbarState {
                style: v.style_name().into(),
                pap: v.current_pap(),
                tab_type: self.toolbar.tab_type,
                columns: v.current_section().columns,
            };
            bars::draw_paragraph_toolbar(
                c,
                label,
                self.paragraph_toolbar_top(),
                w,
                &ps,
                self.toolbar.bar_hover,
            );
        }
        let outline = self.main_view().outline;
        if outline {
            let v = self.main_view();
            crate::outline_bar::draw(
                c,
                label,
                self.ruler_top(),
                w,
                v.outline_state.first_line_only,
                v.outline_state.show_formatting,
            );
        } else if self.toolbar.show_ruler {
            let rs = self.ruler_state();
            bars::draw_ruler(c, label, self.ruler_top(), w, &rs);
        }
        self.draw_zoom(c, label);
        if self.native.own_menu_bar {
            let open_title = match self.menu.as_ref().map(|t| t.source) {
                Some(MenuSource::Bar(i)) => Some(i),
                _ => None,
            };
            let titles = self.bar_menus(env);
            menu::draw_bar(c, label, &titles, w, open_title);
        }
    }

    /// The formatting toolbar, with the font and size fields as they are
    /// being typed in, and the styles palette's toggle and docking icon.
    fn draw_formatting_toolbar(&self, c: &mut Canvas, label: &mut Label) {
        let chp = self.view.current_chp();
        let font = self.view.doc.font_name(chp.font).to_string();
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
        let rs = FormattingToolbarState {
            font: &font,
            chp,
            edit,
        };
        bars::draw_formatting_toolbar(
            c,
            label,
            self.formatting_toolbar_top(),
            self.formatting_controls_width(),
            &rs,
            self.toolbar.bar_hover,
        );
        let toggle = self.styles_toggle_rect();
        c.fill(
            Rect::new(
                self.formatting_controls_width(),
                self.formatting_toolbar_top(),
                self.width - self.formatting_controls_width(),
                bars::formatting_toolbar_height(),
            ),
            bars::background(),
        );
        if let Some(undock) = self.styles_undock_rect() {
            crate::styles_palette::draw_docking_icon(c, label, undock, false);
        }
        if Self::palette_shown() {
            crate::canvas::round_rect(c, toggle, 4.0, 0xD8E8FA);
        }
        let icon = Rect::new(
            toggle.x + 5.0,
            toggle.y + (toggle.h - 11.0) / 2.0,
            14.0,
            11.0,
        );
        c.frame(icon, 0x505058);
        c.vline(icon.right() - 5.0, icon.y, icon.bottom(), 0x505058);
    }

    /// What floats over everything else: the toolbar being customized,
    /// open menus, the tool palette, Quill's own dialogs and the tip.
    fn draw_overlays(&mut self, c: &mut Canvas, label: &mut Label, w: f32, h: f32) {
        self.draw_toolbar_edit(c, label);
        if let Some(t) = &self.menu {
            let draw = if t.source == MenuSource::Context {
                menu::draw_context_menu
            } else {
                menu::draw_menu
            };
            draw(c, label, t.menu(), &t.open);
            if let Some((parent, open)) = &t.submenu
                && let Some(submenu) = t.menu().items[*parent].submenu.as_ref()
            {
                draw(c, label, submenu, open);
            }
        }
        self.draw_tool_palette(c, label);
        let below_ruler = self.text_top() + 8.0;
        for (which, d) in &mut self.dialogs {
            #[cfg(target_os = "macos")]
            if self.native.dialogs && crate::mac_dialog::supported(d) {
                continue;
            }
            #[cfg(windows)]
            if self.native.dialogs && crate::win_dialog::supported(d) {
                continue;
            }
            if d.origin == (0.0, 0.0) {
                d.place(w, h, below_ruler);
            }
            d.draw(c, label, &mut |c, label, id, r| {
                format_dialogs::draw_custom(which, id, r, c, label)
            });
        }
        if let Some(t) = &self.toolbar.tip
            && t.shown
            && self.menu.is_none()
            && self.dialogs.is_empty()
        {
            chrome::draw_tip(c, label, &t.text, t.x, t.y, w, h);
        }
    }
}
