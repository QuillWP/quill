//! Finding the system's fonts and the extra font folders at launch.

use super::{App, UserEvent};
use quill_base::background::{self, Task};
use quill_layout::{Catalog, Fonts, GlyphCache};
use std::path::PathBuf;

/// The extra font folders that are switched on, and how deep to search them.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FontFolders {
    pub(super) paths: Vec<PathBuf>,
    pub(super) levels: u8,
}

impl FontFolders {
    /// The sources switched on in the settings. One that is too broad to
    /// search (the settings file can be edited by hand) is left out.
    pub(super) fn current() -> Self {
        quill_base::settings::with(|s| FontFolders {
            paths: s
                .font_folders
                .iter()
                .filter(|f| f.enabled)
                .filter(|f| quill_layout::fonts::source_refusal(&f.path).is_none())
                .map(|f| f.path.clone())
                .collect(),
            levels: s.font_folder_levels,
        })
    }

    pub(super) fn apply(&self, system: &Catalog) -> Catalog {
        system.with_folders(&self.paths, self.levels)
    }
}

/// Finding the fonts at launch: the system's, then the extra sources'
/// with them, on a thread of its own while the window system starts up.
pub struct FontLoad {
    pub(super) folders: FontFolders,
    /// The system's fonts alone, and with the sources added.
    pub(super) found: Option<Task<(Catalog, Catalog)>>,
}

/// Start finding the fonts. Call it after the settings are loaded.
pub fn start_font_load() -> FontLoad {
    quill_base::settings::drop_missing_font_folders();
    let folders = FontFolders::current();
    let wanted = folders.clone();
    let found = background::spawn("quill-fonts", move || {
        let system = Catalog::scan_system();
        let all = wanted.apply(&system);
        (system, all)
    })
    .ok();
    FontLoad { folders, found }
}

impl App {
    pub(super) fn ensure_fonts(&mut self) {
        if self.fonts.is_none() {
            quill_base::ev!("waiting for the first font scan to finish");
            let (system, catalog) = self
                .fonts_scan
                .take()
                .and_then(|load| load.found?.join().ok())
                .unwrap_or_default();
            self.system_catalog = Some(system);
            self.use_catalog(catalog);
            quill_base::ev!("fonts ready");
        }
    }

    /// Preferences > Fonts turned Show Private System Fonts on or off: list
    /// the fonts again so the menus follow.
    pub(super) fn refresh_private_fonts(&mut self) {
        let private = quill_base::settings::with(|s| s.show_private_fonts);
        if private == self.private_fonts_shown {
            return;
        }
        self.private_fonts_shown = private;
        if let Some(fonts) = self.fonts.as_mut() {
            fonts.set_show_private(private);
            self.font_names = fonts.family_names().iter().map(|s| s.to_string()).collect();
            self.font_families = fonts.family_info();
        }
    }

    /// Make `catalog` the fonts every document draws with.
    fn use_catalog(&mut self, catalog: Catalog) {
        quill_view::font_names::set(&catalog);
        crate::prefs_dialog::set_sources_cut_short(catalog.sources_cut_short());
        let mut fonts = Fonts::new(catalog.clone());
        let private = quill_base::settings::with(|s| s.show_private_fonts);
        fonts.set_show_private(private);
        self.private_fonts_shown = private;
        self.font_names = fonts.family_names().iter().map(|s| s.to_string()).collect();
        self.font_families = fonts.family_info();
        self.font_catalog = Some(catalog);
        self.fonts = Some(fonts);
    }

    /// Preferences > Fonts switched a font source on or off, or changed
    /// how deep to search: search the sources again on a thread of its
    /// own, so a big source cannot stop the window, and when it is done
    /// rebuild the font list and lay every document out again with it.
    pub(super) fn refresh_font_folders(&mut self) {
        if self
            .font_rescan
            .as_ref()
            .is_some_and(|(_, found)| found.is_finished())
        {
            let (folders, found) = self.font_rescan.take().unwrap();
            // Taken as done even if the search failed, so it is not
            // started again and again.
            self.font_folders_loaded = folders;
            if let Ok(catalog) = found.join() {
                self.use_new_fonts(catalog);
            }
        }
        if self.font_rescan.is_some() {
            return;
        }
        quill_base::settings::drop_missing_font_folders();
        let folders = FontFolders::current();
        if folders == self.font_folders_loaded {
            self.relist_after_locate();
            return;
        }
        quill_base::ev!("font sources changed: searching them in the background");
        // Before the fonts are first in use, this runs again once they are.
        let Some(system) = self.system_catalog.clone() else {
            return;
        };
        let wanted = folders.clone();
        let proxy = self.proxy.clone();
        let found = background::spawn("quill-fonts", move || {
            let catalog = wanted.apply(&system);
            // Wake the event loop to put the fonts in.
            let _ = proxy.send_event(UserEvent::FontsFound);
            catalog
        });
        self.font_rescan = found.ok().map(|found| (folders, found));
    }

    fn use_new_fonts(&mut self, catalog: Catalog) {
        self.use_catalog(catalog);
        self.cache = GlyphCache::new();
        for (_, w) in &mut self.windows {
            w.st.view.invalidate_layout();
            if let Some(pane) = &mut w.st.pane {
                pane.other.invalidate_layout();
            }
            w.window.request_redraw();
        }
    }
}
