//! Document windows: opening, mirroring, titling and closing them, and
//! following the system's light or dark appearance.

use super::sessions::restore_frame;
#[cfg(not(target_os = "macos"))]
use super::window_icon;
use super::{App, Env, WinState, Window, alert, ask, message_box};
use crate::build_info::{APP_NAME, app_text};
use crate::docview::{Clipboard, DocView, Port};
use quill_core::Document;
use quill_layout::{Fonts, GlyphCache};
use std::path::PathBuf;
use std::rc::Rc;
use winit::dpi::LogicalSize;
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::ModifiersState;
use winit::window::WindowId;

pub(super) type WindowSurface = softbuffer::Surface<Rc<Window>, Rc<Window>>;

pub(super) fn window_surface(
    window: &Rc<Window>,
) -> Result<WindowSurface, softbuffer::SoftBufferError> {
    let context = softbuffer::Context::new(window.clone())?;
    softbuffer::Surface::new(&context, window.clone())
}

/// Interface scale. At 100% (`interface_scale`) the 1992 app's 16-point
/// controls are drawn at 1.2375, about 20 points tall: a little under a
/// Mac's own 22 (Pages) and the original's 26, which looked best next to the
/// document. Points, not pixels, so a Retina display shows the same size
/// as any other; icons are vector and text is drawn at size, so the uneven
/// pixel scale does not blur them. Windows and Linux use 1.25, nearer
/// their own menus.
/// Make `window` light, dark or as the system is, for Preferences >
/// View > Appearance. On macOS the whole application takes the setting
/// instead (`App::sync_appearance`), so its alerts and panels match.
pub(super) fn set_window_appearance(window: &Window, appearance: crate::settings::Appearance) {
    #[cfg(not(target_os = "macos"))]
    window.set_theme(match appearance {
        crate::settings::Appearance::Auto => None,
        crate::settings::Appearance::Light => Some(winit::window::Theme::Light),
        crate::settings::Appearance::Dark => Some(winit::window::Theme::Dark),
    });
    #[cfg(target_os = "macos")]
    let _ = (window, appearance);
}

/// Whether `window` should draw dark: the Appearance setting, or the
/// system's look when that is Auto.
pub(super) fn appearance_is_dark(window: &Window) -> bool {
    #[cfg(target_os = "linux")]
    let system = {
        let _ = window;
        crate::linux_window::system_dark()
    };
    #[cfg(not(target_os = "linux"))]
    let system = window.theme() == Some(winit::window::Theme::Dark);
    crate::settings::with(|s| s.appearance).is_dark(system)
}

/// Use a comfortable share of the display instead of the original's narrow
/// document window.  Caps keep an enormous or ultrawide screen from making
/// the first window comical; the lower bounds only apply when the display has
/// room for them.
pub(super) fn initial_window_size(screen_width: f64, screen_height: f64) -> LogicalSize<f64> {
    let width = (screen_width * 0.85)
        .min(1400.0)
        .max(screen_width.min(720.0));
    let height = (screen_height * 0.85)
        .min(1000.0)
        .max(screen_height.min(640.0));
    LogicalSize::new(width, height)
}

pub(super) struct DocWindow {
    #[cfg(target_os = "macos")]
    pub(super) print_settings: crate::mac_print::Settings,
    // Drop a native child panel before its parent winit window.
    #[cfg(target_os = "macos")]
    pub(super) dialog: Option<crate::mac_dialog::NativeDialog>,
    /// The Font Color palette as the system's popover.
    #[cfg(target_os = "macos")]
    pub(super) tool_popover: Option<crate::mac_dialog::ToolPopover>,
    #[cfg(windows)]
    pub(super) dialog: Option<crate::win_dialog::NativeDialog>,
    /// Native dialogs under the one showing, as Edit Color over Preferences.
    #[cfg(windows)]
    pub(super) dialog_below: Vec<crate::win_dialog::NativeDialog>,
    #[cfg(windows)]
    pub(super) native_menu: Option<crate::win_menu::NativeMenu>,
    #[cfg(windows)]
    pub(super) native_toolbar: Option<crate::win_toolbar::Toolbar>,
    pub(super) window: Rc<Window>,
    pub(super) surface: WindowSurface,
    pub(super) st: WinState,
    pub(super) mods: ModifiersState,
    pub(super) cursor: (f32, f32),
    pub(super) focused: bool,
    /// Windows made with Window > New Window share a document and a
    /// group number (0 for a window on its own). Only one of them holds
    /// the document at a time; it moves to whichever window is being used
    /// or drawn, and the others keep their scroll position and selection
    /// in `port`.
    pub(super) group: u32,
    pub(super) holds: bool,
    port: Port,
    /// Atomic native-format autosave for the document currently held here.
    pub(super) recovery: Option<PathBuf>,
    /// A recovered document stays quarantined until its first successful draw.
    pub(super) recovery_opening: Option<crate::recovery::Opening>,
    /// The last autosave failed and the person was told, so the next
    /// failure stays quiet until one succeeds.
    pub(super) autosave_warned: bool,
    #[cfg(target_os = "macos")]
    pub(super) scrollbars: Option<crate::mac_widgets::MacScrollbars>,
    /// An invisible native text view that gives VoiceOver the document text.
    #[cfg(target_os = "macos")]
    pub(super) text_mirror: Option<crate::mac_text_mirror::TextMirror>,
}

impl DocWindow {
    /// Open, change or close the Font Color popover to match the palette.
    #[cfg(target_os = "macos")]
    pub(super) fn sync_tool_popover(&mut self) {
        let want = self
            .st
            .toolbar
            .color_palette
            .as_ref()
            .filter(|t| t.native)
            .map(|t| t.pop.clone());
        let Some(pop) = want else {
            self.tool_popover = None;
            return;
        };
        match &mut self.tool_popover {
            // A press outside, or Escape, put it away: forget the palette.
            Some(p) if p.dismissed() => {
                self.tool_popover = None;
                self.st.toolbar.color_palette = None;
            }
            Some(p) if p.shows(&pop) => {}
            Some(p) => p.update(&pop),
            None => {
                // The toolbar's color control, in the window's points from
                // its top left (not the panel, which may be moved over to
                // fit in a narrow window).
                let k = f64::from(self.st.ui);
                let a = self.st.toolbar.color_anchor;
                let anchor = (
                    f64::from(a.x) * k,
                    f64::from(a.y) * k,
                    f64::from(a.w) * k,
                    f64::from(a.h) * k,
                );
                self.tool_popover =
                    crate::mac_dialog::ToolPopover::show(&self.window, anchor, &pop);
            }
        }
    }

    /// Tell the person a recovery copy could not be written, as their
    /// Preferences > Advanced setting says, and only once until a save
    /// works again. The alert's "don't show this warning again" lasts
    /// until Quill quits.
    pub(super) fn autosave_failed(&mut self, error: &str) {
        use crate::settings::Warning;
        eprintln!("quill: autosave failed: {error}");
        if self.autosave_warned {
            return;
        }
        self.autosave_warned = true;
        let how = crate::settings::with(|s| s.autosave_failures);
        if how == crate::settings::AutosaveAlert::Nothing {
            return;
        }
        if how == crate::settings::AutosaveAlert::WarningAndStatus
            && crate::settings::shows(Warning::AutosaveFailed)
        {
            self.window.request_redraw();
            let detail = format!(
                "{error}\n\nThe disk may be full, the drive may have been disconnected or be \
                 read-only, or {APP_NAME} may not be allowed to write to its recovery folder. \
                 Your document is not lost, but edits since you last saved it could be if \
                 {APP_NAME} stops unexpectedly. Saving the document now, or to another place, \
                 keeps your work safe.\n\nQuill will keep trying, and the status line shows \
                 this problem until a recovery copy is saved."
            );
            const MESSAGE: &str =
                app_text!("", " could not save a recovery copy of this document.");
            #[cfg(target_os = "macos")]
            if crate::mac_alert::warn_with_checkbox(
                MESSAGE,
                &detail,
                "Don't show this warning again this session",
            ) {
                crate::settings::suppress(Warning::AutosaveFailed);
            }
            // Only the Mac's alert has the checkbox, so elsewhere the
            // warning shows once for the session.
            #[cfg(not(target_os = "macos"))]
            {
                crate::alerts::warn(MESSAGE, &detail);
                crate::settings::suppress(Warning::AutosaveFailed);
            }
        }
        self.st.view.status = Some(format!(
            "{APP_NAME} could not save a recovery copy of this document. {error}"
        ));
        self.window.request_redraw();
    }
}

/// Move a shared document from window state `a` to `b`. `a` keeps its
/// scroll position and selection in `a_port`; `b` gets back what it kept
/// in `b_port`.
pub(super) fn hand_over(a: &mut WinState, a_port: &mut Port, b: &mut WinState, b_port: &mut Port) {
    std::mem::swap(a.main_view_mut(), b.main_view_mut());
    let v = b.main_view_mut();
    v.swap_port(a_port);
    v.swap_port(b_port);
}

pub(super) fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Untitled".into())
}

/// Added to the title of a window reopened from a recovery file, after the
/// document's name so the name still comes first.
pub(super) const RECOVERED: &str = " - Recovered";

/// A window title without its extension, for naming a saved or printed
/// copy: "Report.qwp" -> "Report". A recovered window's suffix goes too.
pub(super) fn strip_ext(title: &str) -> &str {
    let title = title.strip_suffix(RECOVERED).unwrap_or(title);
    match title.rsplit_once('.') {
        // A backup's name loses its whole extension: Report.qwp-backup is Report.
        Some((stem, ext))
            if !stem.is_empty()
                && ext
                    .strip_suffix(quill_formats::BACKUP_SUFFIX)
                    .unwrap_or(ext)
                    .len()
                    <= 4 =>
        {
            stem
        }
        _ => title,
    }
}

pub(super) struct WindowContext<'a> {
    pub index: usize,
    pub window: &'a mut DocWindow,
    pub env: Env<'a>,
    pub clipboard: &'a mut Option<Clipboard>,
    pub fonts: &'a mut Fonts,
    pub cache: &'a mut GlyphCache,
    #[cfg(windows)]
    pub proxy: &'a winit::event_loop::EventLoopProxy<super::UserEvent>,
}

impl App {
    /// The window whose native dialog has panel number `panel`.
    #[cfg(any(target_os = "macos", windows))]
    pub(super) fn dialog_window(&self, panel: usize) -> Option<WindowId> {
        self.windows
            .iter()
            .find(|(_, w)| w.dialog.as_ref().is_some_and(|d| d.panel_id() == panel))
            .map(|(id, _)| *id)
    }

    pub(super) fn index(&self, id: WindowId) -> Option<usize> {
        self.windows.iter().position(|(w, _)| *w == id)
    }

    pub(super) fn window_list(&self, current: WindowId) -> Vec<(String, bool)> {
        (0..self.windows.len())
            .map(|i| (self.display_title(i), self.windows[i].0 == current))
            .collect()
    }

    /// Prepare the shared resources used to draw a window or handle its input.
    /// The caller owns the title list so Env can borrow it for the event.
    pub(super) fn window_context<'a>(
        &'a mut self,
        id: WindowId,
        titles: &'a mut Vec<(String, bool)>,
    ) -> Option<WindowContext<'a>> {
        let index = self.index(id)?;
        self.ensure_fonts();
        *titles = self.window_list(id);
        Some(WindowContext {
            index,
            window: &mut self.windows[index].1,
            env: Env {
                font_names: &self.font_names,
                font_families: &self.font_families,
                recent: &self.recent,
                windows: titles,
            },
            clipboard: &mut self.clipboard,
            fonts: self.fonts.as_mut()?,
            cache: &mut self.cache,
            #[cfg(windows)]
            proxy: &self.proxy,
        })
    }

    /// The window holding the document that window `i` shows.
    fn holder(&self, i: usize) -> usize {
        let g = self.windows[i].1.group;
        if g == 0 || self.windows[i].1.holds {
            return i;
        }
        self.windows
            .iter()
            .position(|(_, w)| w.group == g && w.holds)
            .unwrap_or(i)
    }

    /// A window's title: the document's, numbered ":1", ":2" when more
    /// than one window shows it, as in the original.
    fn display_title(&self, i: usize) -> String {
        let title = self.windows[self.holder(i)].1.st.main_view().title.clone();
        let g = self.windows[i].1.group;
        if g == 0 {
            return title;
        }
        let n = self.windows[..=i]
            .iter()
            .filter(|(_, w)| w.group == g)
            .count();
        format!("{title}:{n}")
    }

    /// Show the system's unsaved-changes dot in each window's close button
    /// while its document has changes that are not saved.
    #[cfg(target_os = "macos")]
    pub(super) fn sync_edited_marks(&mut self) {
        use winit::platform::macos::WindowExtMacOS;
        for i in 0..self.windows.len() {
            let edited = self.windows[self.holder(i)]
                .1
                .st
                .main_view()
                .doc
                .is_modified();
            let window = &self.windows[i].1.window;
            if window.is_document_edited() != edited {
                window.set_document_edited(edited);
            }
        }
    }

    pub(super) fn retitle(&mut self) {
        for i in 0..self.windows.len() {
            let t = self.display_title(i);
            self.windows[i].1.window.set_title(&t);
        }
    }

    /// Move a shared document to window `i`, trading scroll positions and
    /// selections so each window keeps its own.
    pub(super) fn take_doc(&mut self, i: usize) {
        let h = self.holder(i);
        if h == i {
            return;
        }
        let (a, b) = if h < i {
            let (x, y) = self.windows.split_at_mut(i);
            (&mut x[h].1, &mut y[0].1)
        } else {
            let (x, y) = self.windows.split_at_mut(h);
            (&mut y[0].1, &mut x[i].1)
        };
        hand_over(&mut a.st, &mut a.port, &mut b.st, &mut b.port);
        std::mem::swap(&mut a.recovery, &mut b.recovery);
        std::mem::swap(&mut a.recovery_opening, &mut b.recovery_opening);
        a.holds = false;
        b.holds = true;
    }

    /// Redraw the other windows on a document after it changed.
    pub(super) fn redraw_group(&self, i: usize) {
        let g = self.windows[i].1.group;
        if g == 0 {
            return;
        }
        for (k, (_, w)) in self.windows.iter().enumerate() {
            if k != i && w.group == g {
                w.window.request_redraw();
            }
        }
    }

    /// Put the picture in file `path` at the window's insertion point.
    pub(super) fn insert_picture_file(&mut self, id: WindowId, path: &std::path::Path) {
        let Some(i) = self.index(id) else {
            return;
        };
        match quill_formats::read_file_with_limit(path, crate::paste_special::MAX_PICTURE_BYTES) {
            Ok(bytes) => match quill_formats::images::picture(bytes) {
                Some(pic) => {
                    let w = &mut self.windows[i].1;
                    w.st.view.insert_picture(pic);
                    w.st.view.scroll_to_caret();
                    w.window.request_redraw();
                }
                None => alert(
                    &format!(
                        "{APP_NAME} could not read the picture \u{201c}{}\u{201d}.",
                        file_name(path)
                    ),
                    "The file is not a PNG, JPEG, GIF, BMP, TIFF or WebP picture, or its picture data is damaged.",
                ),
            },
            Err(e) => alert(
                &format!(
                    "{APP_NAME} could not open the picture \u{201c}{}\u{201d}.",
                    file_name(path)
                ),
                &e.to_string(),
            ),
        }
    }

    /// Window > New Window: another window on the same document.
    pub(super) fn mirror(&mut self, el: &ActiveEventLoop, id: WindowId) {
        let Some(i) = self.index(id) else {
            return;
        };
        self.take_doc(i);
        let g = match self.windows[i].1.group {
            0 => {
                self.groups += 1;
                self.groups
            }
            g => g,
        };
        let (title, port, formatting, paragraph, ruler) = {
            let w = &mut self.windows[i].1;
            let v = w.st.main_view();
            (
                v.title.clone(),
                Port {
                    scroll_y: v.scroll_y,
                    scroll_x: v.scroll_x,
                    sel: v.sel,
                    upstream: v.upstream,
                },
                w.st.toolbar.show_formatting,
                w.st.toolbar.show_paragraph,
                w.st.toolbar.show_ruler,
            )
        };
        let Some(new) = self.new_window(el, Document::new(), Some(title)) else {
            return;
        };
        self.windows[i].1.group = g;
        self.windows[i].1.holds = true;
        let w = &mut self.windows[new].1;
        w.group = g;
        w.port = port;
        w.st.toolbar.show_formatting = formatting;
        w.st.toolbar.show_paragraph = paragraph;
        w.st.toolbar.show_ruler = ruler;
        self.retitle();
    }

    /// If the pointer is on a link, ask whether to open it and do. False
    /// when there is no link there.
    pub(super) fn ask_to_open_link(&mut self, id: WindowId) -> bool {
        let Some(i) = self.index(id) else {
            return false;
        };
        let w = &self.windows[i].1;
        // The dimmed document under the toolbar editor has no links to open.
        if w.st.toolbar.edit.is_some() {
            return false;
        }
        let (x, y) = w.cursor;
        let Some(url) = w.st.link_at_point(x, y) else {
            return false;
        };
        // A file link asks its own question (see DocView::show_file_link).
        let file = crate::docview::is_file_link(&url);
        if (file || ask("Open this link?", &url, "Open"))
            && let Some(i) = self.index(id)
        {
            self.windows[i].1.st.view.open_link(&url);
            self.windows[i].1.window.request_redraw();
        }
        true
    }

    /// Close a window. The last window on a document asks about saving
    /// first; returns false if the user cancels.
    pub(super) fn close_window(&mut self, id: WindowId) -> bool {
        #[cfg(target_os = "macos")]
        if self.native_print_window == Some(id) {
            return false;
        }
        let Some(i) = self.index(id) else {
            return true;
        };
        // A toolbar still being edited asks what to do with its changes.
        if self.windows[i].1.st.toolbar.edit.is_some() {
            let w = &mut self.windows[i];
            w.1.window.focus_window();
            let answer = message_box(
                rfd::MessageLevel::Warning,
                APP_NAME,
                "Keep your changes to the toolbar?",
                rfd::MessageButtons::YesNoCancelCustom(
                    "Keep".into(),
                    "Discard".into(),
                    "Cancel".into(),
                ),
            );
            let keep = match answer {
                rfd::MessageDialogResult::Yes => true,
                rfd::MessageDialogResult::Custom(c) if c == "Keep" => true,
                rfd::MessageDialogResult::No => false,
                rfd::MessageDialogResult::Custom(c) if c == "Discard" => false,
                _ => return false,
            };
            w.1.st.end_toolbar_edit(keep);
        }
        let g = self.windows[i].1.group;
        let sibling = (g != 0)
            .then(|| {
                self.windows
                    .iter()
                    .position(|(w, x)| *w != id && x.group == g)
            })
            .flatten();
        match sibling {
            Some(k) => {
                // Hand the document to a window that stays open.
                self.take_doc(k);
                #[cfg(target_os = "macos")]
                crate::mac_text_input::unregister(id);
                self.windows.retain(|(w, _)| *w != id);
                let left = self.windows.iter().filter(|(_, w)| w.group == g).count();
                if left == 1
                    && let Some((_, w)) = self.windows.iter_mut().find(|(_, w)| w.group == g)
                {
                    w.group = 0;
                }
                self.retitle();
                true
            }
            None => {
                if !self.confirm_close(id) {
                    return false;
                }
                crate::recovery::remove(self.windows[i].1.recovery.take());
                crate::recovery::discard(self.windows[i].1.recovery_opening.take());
                #[cfg(target_os = "macos")]
                crate::mac_text_input::unregister(id);
                self.windows.retain(|(w, _)| *w != id);
                true
            }
        }
    }

    /// Where to open a window for `doc` (left, top, width, height in
    /// points): where it was saved from, kept on a connected screen and off
    /// the corners of other windows than `reused`, the one it opens in.
    /// None when the document does not say.
    pub(super) fn saved_place(
        &self,
        el: &ActiveEventLoop,
        doc: &Document,
        reused: Option<usize>,
    ) -> Option<[f64; 4]> {
        let frame = doc.props.window?.frame?;
        let main = el.primary_monitor();
        let mut monitors: Vec<_> = el.available_monitors().collect();
        // The main screen first: a frame on no screen goes there.
        monitors.sort_by_key(|m| Some(m) != main.as_ref());
        let screens: Vec<[f64; 4]> = monitors
            .iter()
            .map(|m| {
                let k = m.scale_factor();
                let at = m.position().to_logical::<f64>(k);
                let size = m.size().to_logical::<f64>(k);
                [at.x, at.y, size.width, size.height]
            })
            .collect();
        let taken: Vec<(f64, f64)> = self
            .windows
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != reused)
            .filter_map(|(_, (_, w))| {
                let at = w.window.outer_position().ok()?;
                let at = at.to_logical::<f64>(w.window.scale_factor());
                Some((at.x, at.y))
            })
            .collect();
        restore_frame(frame, &screens, &taken)
    }

    pub(super) fn new_window(
        &mut self,
        el: &ActiveEventLoop,
        doc: Document,
        title: Option<String>,
    ) -> Option<usize> {
        let title = title.unwrap_or_else(|| {
            self.untitled += 1;
            format!("Untitled{}", self.untitled)
        });
        let size = el
            .primary_monitor()
            .map(|m| {
                let scale = m.scale_factor();
                let size = m.size().to_logical::<f64>(scale);
                initial_window_size(size.width, size.height)
            })
            .unwrap_or_else(|| LogicalSize::new(1100.0, 850.0));
        let mut attrs = Window::default_attributes()
            .with_title(&title)
            .with_inner_size(size)
            .with_min_inner_size(LogicalSize::new(480.0, 240.0));
        // A document saved with its window opens where it was; any other
        // opens at the default size, wherever the system puts it.
        let mut top_left = None;
        if let Some([x, y, w, h]) = self.saved_place(el, &doc, None) {
            attrs = attrs
                .with_inner_size(LogicalSize::new(w, h))
                .with_position(winit::dpi::LogicalPosition::new(x, y));
            top_left = Some(winit::dpi::LogicalPosition::new(x, y));
        }
        // The Mac takes the icon from the app bundle; elsewhere the window
        // carries it.
        #[cfg(not(target_os = "macos"))]
        let attrs = attrs.with_window_icon(window_icon());
        #[cfg(windows)]
        let attrs = {
            use winit::platform::windows::WindowAttributesExtWindows;
            if option_env!("QUILL_WINDOWS_DEBUG_ICON").is_some() {
                attrs.with_taskbar_icon(window_icon())
            } else {
                attrs
            }
        };
        // Wayland has no window icons: the desktop looks the icon up from
        // the application ID, which names quill.desktop (and its Icon=).
        // The debug build's ID is quill-debug, so it is a separate program.
        #[cfg(target_os = "linux")]
        let attrs = {
            use winit::platform::wayland::WindowAttributesExtWayland;
            attrs.with_name(crate::linux_window::PROGRAM, crate::linux_window::PROGRAM)
        };
        #[cfg(target_os = "linux")]
        let created = Window::create(el, attrs, self.proxy.clone());
        #[cfg(not(target_os = "linux"))]
        let created = el.create_window(attrs);
        let window = match created {
            Ok(w) => Rc::new(w),
            Err(e) => {
                eprintln!("quill: cannot open a window: {e}");
                return None;
            }
        };
        #[cfg(target_os = "macos")]
        crate::mac_window_geometry::disable_tabbing(&window);
        // `with_position` places the Mac's content area, under the title bar,
        // but frames are saved and compared by the window's outer corner.
        if let Some(at) = top_left {
            window.set_outer_position(at);
        }
        let surface = match window_surface(&window) {
            Ok(surface) => surface,
            Err(e) => {
                eprintln!("quill: cannot draw the document window: {e}");
                return None;
            }
        };
        #[cfg(target_os = "macos")]
        let scrollbars = crate::mac_widgets::MacScrollbars::new(&window);
        #[cfg(target_os = "macos")]
        let text_mirror = crate::mac_text_mirror::TextMirror::new(&window);
        // Input methods (Chinese, Japanese, Korean, dead-key accents, the
        // system's emoji panel) send their text to the window.
        window.set_ime_allowed(true);
        #[cfg(target_os = "macos")]
        crate::mac_text_input::install(&self.proxy, &window);
        let id = window.id();
        let mut st = WinState::new(DocView::new(doc, title));
        #[cfg(target_os = "linux")]
        {
            st.native.own_menu_bar = !window.has_native_menu();
        }
        #[cfg(windows)]
        let native_menu = {
            self.ensure_fonts();
            let (menus, actions) = self.windows_menus(id, &st);
            let client_size = window.inner_size();
            let native =
                crate::win_menu::NativeMenu::install(&window, self.proxy.clone(), menus, actions);
            st.native.own_menu_bar = native.is_none();
            if native.is_some() {
                // The saved frame measures the client area, which now starts
                // beneath the native menu. Keep that size when reopening.
                let _ = window.request_inner_size(client_size);
            }
            native
        };
        self.sync_appearance();
        set_window_appearance(&window, crate::settings::with(|s| s.appearance));
        st.dark = appearance_is_dark(&window);
        #[cfg(target_os = "macos")]
        {
            st.native.scrollbars = scrollbars.is_some();
            st.native.dialogs = false;
            st.native.on_screen = true;
        }
        let index = self.windows.len();
        self.windows.push((
            id,
            DocWindow {
                #[cfg(target_os = "macos")]
                print_settings: crate::mac_print::Settings::default(),
                #[cfg(any(target_os = "macos", windows))]
                dialog: None,
                #[cfg(target_os = "macos")]
                tool_popover: None,
                #[cfg(windows)]
                dialog_below: Vec::new(),
                #[cfg(windows)]
                native_menu,
                #[cfg(windows)]
                native_toolbar: crate::win_toolbar::Toolbar::install(&window, self.proxy.clone()),
                window,
                surface,
                st,
                mods: ModifiersState::empty(),
                cursor: (0.0, 0.0),
                focused: true,
                group: 0,
                holds: false,
                port: Port::default(),
                recovery: None,
                recovery_opening: None,
                autosave_warned: false,
                #[cfg(target_os = "macos")]
                scrollbars,
                #[cfg(target_os = "macos")]
                text_mirror,
            },
        ));
        self.startup = None;
        Some(index)
    }

    /// Give every window the Appearance setting, after Preferences changed
    /// it. Each window then draws dark or light to match.
    pub(super) fn sync_appearance(&mut self) {
        let want = crate::settings::with(|s| s.appearance);
        if self.appearance == Some(want) {
            return;
        }
        self.appearance = Some(want);
        #[cfg(target_os = "macos")]
        crate::mac_widgets::set_app_appearance(match want {
            crate::settings::Appearance::Auto => None,
            crate::settings::Appearance::Light => Some(false),
            crate::settings::Appearance::Dark => Some(true),
        });
        for (_, w) in &mut self.windows {
            set_window_appearance(&w.window, want);
            w.st.dark = appearance_is_dark(&w.window);
            w.window.request_redraw();
        }
        if let Some(p) = &self.palette_window {
            set_window_appearance(&p.window, want);
        }
        self.refresh_palette_window();
    }
}
