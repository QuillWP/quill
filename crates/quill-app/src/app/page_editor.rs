//! Editing a header or footer in place in Page Layout view: a double-click
//! opens it, and a click in the text, Escape or Close goes back.

use super::WinState;
use crate::pane::{OnPage, PaneHit, TAG_HEIGHT, tag_width};
use quill_base::canvas::{Canvas, Rect};
use quill_core::StoryId;
use quill_layout::{Fonts, GlyphCache};
use quill_view::docview::{HeaderHit, flows_on_page};

/// The part of `r` inside `within`.
fn overlap(r: Rect, within: Rect) -> Rect {
    let (x, y) = (r.x.max(within.x), r.y.max(within.y));
    Rect::new(
        x,
        y,
        (r.right().min(within.right()) - x).max(0.0),
        (r.bottom().min(within.bottom()) - y).max(0.0),
    )
}

impl WinState {
    /// Whether the open pane is a header or footer shown on its page.
    pub(super) fn editing_on_page(&self) -> bool {
        self.pane.as_ref().is_some_and(|p| p.on_page.is_some())
    }

    /// Open the header or footer that was double-clicked, with the
    /// insertion point where the click was.
    pub(super) fn open_header_hit(&mut self, hit: HeaderHit) {
        self.open_pane_on(hit.story, hit.section, hit.page);
        if let Some(p) = &mut self.pane {
            p.click = Some(hit.at);
        }
    }

    /// Leave a header or footer being edited on its page. False when there
    /// is none.
    pub(super) fn leave_page_editor(&mut self) -> bool {
        let editing = self.editing_on_page();
        if editing {
            self.close_pane();
        }
        editing
    }

    /// Decide whether the pane's text goes on its page or in the pane at
    /// the bottom of the window: Normal and Outline view have no pages,
    /// and tables and positioned frames need the pane.
    pub(super) fn settle_page_editor(&mut self) {
        // It has no title bar to show that the keyboard is elsewhere, so
        // it closes instead, except while the window is being scrolled.
        if self.editing_on_page()
            && self.scroll_press.is_none()
            && self.pane.as_ref().is_some_and(|p| !p.focused)
        {
            self.close_pane();
        }
        let main = self.main_view();
        let page = self.pane.as_ref().and_then(|p| {
            let text = if p.focused { &self.view } else { &p.other };
            let fits = p.story.header_index_checked().is_some()
                && main.page_view
                && flows_on_page(&text.doc.main.paras);
            fits.then(|| main.header_page(p.story, p.section, p.page))?
        });
        let Some(p) = &mut self.pane else {
            return;
        };
        match page {
            Some(page) => {
                p.page = page;
                p.on_page.get_or_insert_default();
            }
            None => {
                p.on_page = None;
                p.click = None;
                if let Some(v) = self.pane_view_mut() {
                    v.leave_page();
                }
            }
        }
    }

    /// Draw the pages with their text faded, and the open header or footer
    /// over its place on its page. `units` turns document points into
    /// interface units.
    pub(super) fn draw_page_editor(
        &mut self,
        c: &mut Canvas,
        fonts: &mut Fonts,
        cache: &mut GlyphCache,
        live: bool,
        units: f32,
    ) {
        let Some(p) = &mut self.pane else {
            return;
        };
        let (main, editor) = if p.focused {
            (&mut p.other, &mut self.view)
        } else {
            (&mut self.view, &mut p.other)
        };
        main.update_layout(fonts);
        main.scroll_y = main.scroll_y.clamp(0.0, main.max_scroll());
        // Typing can take the page away; the next frame finds another.
        p.page = p.page.min(main.page_count().saturating_sub(1));
        let mut spot = main.header_spot(p.story, p.page);
        editor.put_on_page(&spot, fonts);
        if let Some((x, y)) = p.click.take() {
            let area = editor.area;
            let y = (spot.paper.y + y).clamp(area.y, area.bottom() - 1.0);
            editor.mouse_down(spot.paper.x + x, y, false, false);
            editor.mouse_up();
        }
        // Follow the insertion point, but leave a scrolled window alone.
        let caret = (editor.sel.focus, editor.text_generation);
        if p.shown_caret != Some(caret) {
            if p.shown_caret.is_none() {
                // Just opened: show all of it, with its tag.
                let (zone, tag) = (spot.zone, TAG_HEIGHT / units);
                let top = zone.y - if p.story.is_footer() { tag } else { 0.0 };
                let all = Rect::new(editor.caret_rect().x, top, 1.0, zone.h + tag);
                main.reveal_rect(all);
                spot = main.header_spot(p.story, p.page);
                editor.put_on_page(&spot, fonts);
            }
            p.shown_caret = Some(caret);
            main.reveal_rect(editor.caret_rect());
            spot = main.header_spot(p.story, p.page);
            editor.put_on_page(&spot, fonts);
        }
        main.prepare(fonts);
        main.edited_header = Some((p.page, p.story));
        main.draw(c, fonts, cache, false);
        main.edited_header = None;
        main.dim_text(c);
        let clip = c.set_clip(main.area);
        editor.prepare(fonts);
        editor.draw(c, fonts, cache, live);
        c.restore_clip(clip);

        let scaled = |r: Rect| Rect::new(r.x * units, r.y * units, r.w * units, r.h * units);
        let (window, zone) = (scaled(main.area), scaled(spot.zone));
        let width = tag_width(main.doc.sections().len() > 1, p.section);
        let left = zone.x.max(window.x) + 12.0;
        let top = if p.story.is_footer() {
            zone.y - TAG_HEIGHT
        } else {
            zone.bottom()
        };
        p.bounds = overlap(zone, window);
        p.on_page = Some(OnPage {
            window,
            line: if p.story.is_footer() {
                zone.y
            } else {
                zone.bottom()
            },
            tag: Rect::new(left, top, width, TAG_HEIGHT),
        });
    }

    /// A click while a header or footer is edited on its page. False
    /// passes it on, with the editor closed if it was in the text.
    pub(super) fn click_page_editor(
        &mut self,
        (cx, cy): (f32, f32),
        (dx, dy): (f32, f32),
        extend: (bool, bool),
    ) -> bool {
        let Some((p, on)) = self.pane.as_ref().and_then(|p| Some((p, p.on_page?))) else {
            return false;
        };
        if !on.window.contains(cx, cy) {
            return false;
        }
        let (story, section, page, bounds) = (p.story, p.section, p.page, p.bounds);
        match on.hit(section, self.same_as_previous_allowed(), cx, cy) {
            Some(PaneHit::Close) => {
                self.close_pane();
                return true;
            }
            Some(PaneHit::SameAsPrevious) => {
                self.share_previous_headers(story, section, page);
                return true;
            }
            Some(_) => return true,
            None => {}
        }
        self.focus_pane();
        let area = self.view.area;
        if bounds.contains(cx, cy) || area.contains(dx, dy) {
            let y = dy.clamp(area.y, area.bottom() - 1.0);
            self.view.mouse_down(dx, y, extend.0, extend.1);
            return true;
        }
        // One click goes from a header to the footer, or another page's.
        if let Some(hit) = self.main_view().header_at(dx, dy) {
            self.open_header_hit(hit);
            return true;
        }
        self.close_pane();
        false
    }

    /// Same as Previous: go back to the headers of the section before, and
    /// show what this section shares with it.
    pub(super) fn share_previous_headers(&mut self, story: StoryId, section: usize, page: usize) {
        self.close_pane();
        let v = &mut self.view;
        let sel = v.sel;
        v.doc.begin("Same as Previous", sel);
        v.doc.link_headers(section);
        v.doc.commit(sel);
        self.open_pane_on(story, section, page);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Env;
    use quill_base::canvas::Label;
    use quill_base::commands::{Cmd, Mods};
    use quill_core::{Document, Position};
    use quill_view::docview::{Clipboard, DocView};

    const WIDTH: u32 = 900;
    const HEIGHT: u32 = 700;

    /// A window on a document in Page Layout view.
    struct Desk {
        state: WinState,
        fonts: Fonts,
        cache: GlyphCache,
        clip: Clipboard,
        pixels: Vec<u32>,
    }

    fn env() -> Env<'static> {
        Env {
            font_names: &[],
            font_families: &[],
            recent: &[],
            windows: &[],
        }
    }

    impl Desk {
        fn new(doc: Document) -> Option<Desk> {
            let fonts = quill_view::test_support::test_fonts()?;
            let mut state = WinState::new(DocView::new(doc, "Test".into()));
            state.zoom.scale = 1.0;
            state.view.set_view(Cmd::PageLayoutView);
            let mut desk = Desk {
                state,
                fonts,
                cache: GlyphCache::new(),
                clip: Clipboard::without_system(),
                pixels: Vec::new(),
            };
            desk.paint();
            Some(desk)
        }

        fn paint(&mut self) {
            self.pixels = vec![0; (WIDTH * HEIGHT) as usize];
            self.state.paint(
                &mut Canvas::new(&mut self.pixels, WIDTH, HEIGHT, 1.0),
                &mut self.fonts,
                &mut self.cache,
                &env(),
                true,
            );
        }

        /// Click at a point of the document, in points.
        fn click(&mut self, (dx, dy): (f32, f32)) {
            let z = self.state.view_zoom();
            let (x, y) = (dx * z, dy * z);
            let mut label = Label {
                fonts: &mut self.fonts,
                cache: &mut self.cache,
            };
            let env = env();
            self.state
                .mouse_down(x, y, Mods::default(), &mut label, &env, &mut self.clip);
            self.state.mouse_up(x, y, &mut self.clip);
        }

        fn double_click(&mut self, at: (f32, f32)) {
            self.click(at);
            self.click(at);
            self.paint();
        }

        /// The middle of the part of `page` that `story` has.
        fn zone(&self, story: StoryId, page: usize) -> (f32, f32) {
            let zone = self.state.main_view().header_spot(story, page).zone;
            (zone.x + zone.w / 2.0, zone.y + zone.h / 2.0)
        }

        fn text(&self, story: StoryId) -> &str {
            &self.state.main_view().doc.story(story).paras[0].text
        }
    }

    fn plain(text: &str) -> Document {
        quill_core::text::from_plain_text(text)
    }

    #[test]
    fn a_double_click_makes_a_header_and_a_click_in_the_text_leaves_it() {
        let Some(mut desk) = Desk::new(plain("Body text")) else {
            return;
        };
        let at = desk.zone(StoryId::Header, 0);
        desk.click(at);
        desk.paint();
        assert!(desk.state.pane.is_none(), "one click only moves the caret");
        desk.click(at);
        desk.paint();
        assert!(desk.state.editing_on_page());
        let window = desk.state.main_view().area;
        assert!(window.bottom() > desk.state.height - 40.0, "no strip below");

        desk.state.view.type_text("Report");
        desk.paint();
        assert_eq!(desk.text(StoryId::Header), "Report");
        assert_eq!(desk.text(StoryId::Main), "Body text");

        let area = desk.state.main_view().area;
        let spot = desk.state.main_view().header_spot(StoryId::Header, 0);
        desk.click((area.x + area.w / 2.0, spot.zone.bottom() + 60.0));
        desk.paint();
        assert!(desk.state.pane.is_none());
        assert_eq!(desk.text(StoryId::Header), "Report");
        desk.state.view.type_text("!");
        assert_eq!(desk.text(StoryId::Main), "Body text!");
    }

    #[test]
    fn escape_and_the_close_button_leave_the_header() {
        let Some(mut desk) = Desk::new(plain("Body")) else {
            return;
        };
        assert!(!desk.state.leave_page_editor());
        desk.state.open_pane(StoryId::Header);
        desk.paint();
        assert!(desk.state.leave_page_editor());
        assert!(desk.state.pane.is_none());

        desk.state.open_pane(StoryId::Header);
        desk.paint();
        let tag = desk.state.pane.as_ref().unwrap().on_page.unwrap().tag;
        let units = desk.state.ui / desk.state.view_zoom();
        desk.click(((tag.right() - 20.0) * units, (tag.y + tag.h / 2.0) * units));
        assert!(desk.state.pane.is_none());
    }

    /// The text must not move when it is opened or closed.
    #[test]
    fn the_editor_draws_the_text_where_the_page_does() {
        for story in [StoryId::Header, StoryId::Footer] {
            let mut doc = plain("");
            let mut text = plain("First line\nPage \u{1} of it").main;
            text.paras[1].pap.left = -360;
            doc.headers[story.header_index()] = text;
            let Some(mut desk) = Desk::new(doc) else {
                return;
            };
            if story.is_footer() {
                desk.state.view.scroll_y = desk.state.view.max_scroll();
            }
            desk.paint();
            let spot = desk.state.main_view().header_spot(story, 0);
            let shown = |desk: &Desk| {
                let (z, zone) = (desk.state.view_zoom(), spot.zone);
                let mut dark = Vec::new();
                // Clear of the line between the footer and the text.
                for y in (zone.y * z) as usize + 2..(zone.bottom() * z) as usize - 2 {
                    for x in (zone.x * z) as usize..(zone.right() * z) as usize {
                        let i = y * WIDTH as usize + x;
                        if desk.pixels.get(i).is_some_and(|p| p & 0xFF < 0x60) {
                            dark.push((x, y));
                        }
                    }
                }
                dark
            };
            let before = shown(&desk);
            assert!(before.len() > 50, "{story:?} shows its text");
            desk.state.open_pane(story);
            desk.paint();
            assert!(desk.state.editing_on_page(), "{story:?}");
            // The caret is a line of its own at the start.
            let caret = desk.state.view.caret_rect();
            let on_caret = |&(x, _): &(usize, usize)| (x as f32 - caret.x).abs() <= 1.5;
            let mut after = shown(&desk);
            after.retain(|p| !on_caret(p));
            let mut before = before;
            before.retain(|p| !on_caret(p));
            assert_eq!(before, after, "{story:?}");
        }
    }

    #[test]
    fn one_click_goes_from_the_header_to_another_and_the_right_one_opens() {
        let mut doc = plain(&"Line\n".repeat(150));
        doc.props.even_odd_headers = true;
        let Some(mut desk) = Desk::new(doc) else {
            return;
        };
        assert!(desk.state.view.page_count() > 1);
        desk.state.view.show_page(1);
        desk.paint();
        let at = desk.zone(StoryId::EvenHeader, 1);
        desk.double_click(at);
        assert_eq!(desk.state.pane.as_ref().unwrap().story, StoryId::EvenHeader);
        assert_eq!(desk.state.pane.as_ref().unwrap().page, 1);

        desk.state.view.type_text("Even");
        desk.paint();
        // The footer of the page before is just above this page.
        let at = desk.zone(StoryId::Footer, 0);
        let area = desk.state.main_view().area;
        desk.state.main_view_mut().scroll_by(at.1 - area.y - 100.0);
        desk.paint();
        let at = desk.zone(StoryId::Footer, 0);
        desk.click(at);
        desk.paint();
        let pane = desk.state.pane.as_ref().unwrap();
        assert_eq!((pane.story, pane.page), (StoryId::Footer, 0));
        assert_eq!(desk.text(StoryId::EvenHeader), "Even");
    }

    #[test]
    fn the_wheel_moves_the_page_and_typing_brings_the_header_back() {
        let Some(mut desk) = Desk::new(plain(&"Line\n".repeat(150))) else {
            return;
        };
        let at = desk.zone(StoryId::Header, 0);
        desk.double_click(at);
        desk.state.pointer = (at.0, at.1);
        desk.state.wheel(600.0);
        desk.paint();
        assert!(desk.state.main_view().scroll_y > 400.0, "scrolled away");
        desk.paint();
        assert!(desk.state.main_view().scroll_y > 400.0, "and stays there");
        desk.state.view.type_text("x");
        desk.paint();
        let caret = desk.state.view.caret_rect();
        let area = desk.state.main_view().area;
        assert!(caret.y >= area.y && caret.bottom() <= area.bottom());
    }

    #[test]
    fn a_table_or_normal_view_uses_the_pane_below() {
        let Some(mut desk) = Desk::new(plain("Body")) else {
            return;
        };
        desk.state.open_pane(StoryId::Header);
        desk.paint();
        assert!(desk.state.editing_on_page());
        desk.state.main_view_mut().set_view(Cmd::NormalView);
        desk.paint();
        assert!(desk.state.pane.is_some() && !desk.state.editing_on_page());
        assert!(desk.state.pane.as_ref().unwrap().bounds.h > 80.0);
        desk.state.main_view_mut().set_view(Cmd::PageLayoutView);
        desk.paint();
        assert!(desk.state.editing_on_page());
        desk.state.view.doc.main.paras[0].pap.in_table = true;
        desk.state.settle_page_editor();
        assert!(!desk.state.editing_on_page());
    }

    #[test]
    fn looking_at_a_header_changes_nothing_and_a_tall_one_moves_the_text() {
        let Some(mut desk) = Desk::new(plain("Body")) else {
            return;
        };
        let before = format!("{:?}", desk.state.view.doc);
        let at = desk.zone(StoryId::Header, 0);
        desk.double_click(at);
        desk.state.close_pane();
        assert!(!desk.state.view.doc.is_modified());
        assert_eq!(format!("{:?}", desk.state.view.doc), before);

        desk.state.open_pane(StoryId::Header);
        desk.paint();
        let bottom = desk
            .state
            .main_view()
            .header_spot(StoryId::Header, 0)
            .zone
            .h;
        for _ in 0..12 {
            desk.state
                .view
                .exec(Cmd::NewParagraph, false, &mut desk.clip);
        }
        desk.paint();
        let taller = desk
            .state
            .main_view()
            .header_spot(StoryId::Header, 0)
            .zone
            .h;
        assert!(taller > bottom + 50.0, "{bottom} {taller}");
        let caret = desk.state.view.caret_rect();
        let zone = desk.state.main_view().header_spot(StoryId::Header, 0).zone;
        assert!(caret.bottom() <= zone.bottom() + 1.0);
        assert_eq!(desk.state.view.sel.focus, Position::new(12, 0));
    }

    #[test]
    fn same_as_previous_works_from_the_tag() {
        let mut doc = plain("First");
        doc.insert_section_break(Position::new(0, 5));
        doc.section.start = quill_core::SectionStart::NewPage;
        let Some(mut desk) = Desk::new(doc) else {
            return;
        };
        let page = desk
            .state
            .view
            .header_page(StoryId::Header, 1, 0)
            .expect("a page of its own");
        desk.state.open_pane_on(StoryId::Header, 1, page);
        desk.paint();
        desk.state.view.type_text("Second");
        desk.paint();
        assert!(desk.state.main_view().doc.has_own_headers(1));
        let on = desk.state.pane.as_ref().unwrap().on_page.unwrap();
        assert!(on.window.contains(on.tag.x, on.tag.bottom() - 1.0));
        let y = on.tag.y + on.tag.h / 2.0;
        let x = (on.tag.x as i32..on.tag.right() as i32)
            .map(|x| x as f32)
            .find(|&x| on.hit(1, true, x, y) == Some(PaneHit::SameAsPrevious))
            .expect("the button");
        let units = desk.state.ui / desk.state.view_zoom();
        desk.click((x * units, y * units));
        desk.paint();
        assert!(!desk.state.main_view().doc.has_own_headers(1));
        assert!(desk.state.editing_on_page());
    }
}
