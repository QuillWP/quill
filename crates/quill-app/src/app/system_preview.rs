//! Windows/Linux preview through the desktop's PDF viewer.
use super::{App, UserEvent, alert};
use crate::build_info::app_text;
use quill_base::background;
use quill_layout::{Fonts, GlyphCache};
use quill_view::docview::DocView;

impl App {
    pub(super) fn preview_in_system_viewer(&mut self, i: usize) {
        self.ensure_fonts();
        let Some(catalog) = self.font_catalog.clone() else {
            return;
        };
        self.take_doc(i);
        let w = &mut self.windows[i].1;
        w.st.sync_pane();
        let doc = w.st.main_view().doc.compact_for_save();
        let title = w.st.main_view().title.clone();
        let look = w.st.main_view().print_look();
        let window = self.windows[i].0;
        let proxy = self.proxy.clone();
        let spawn = background::spawn("quill-system-preview", move || {
            let mut fonts = Fonts::new(catalog);
            let mut cache = GlyphCache::new();
            let mut view = DocView::for_print(doc, title, look);
            view.update_layout(&mut fonts);
            let pages = view.page_count();
            let bytes = quill_view::pdf::write_with_progress(
                &mut view,
                &mut fonts,
                &mut cache,
                0..pages,
                |_, _| {},
            );
            let result = crate::print_job::preview_pdf(&bytes);
            let _ = proxy.send_event(UserEvent::PrintFinished { window, result });
        });
        if let Err(e) = spawn {
            alert(
                app_text!("", " could not open system preview."),
                &e.to_string(),
            );
        }
    }
}
