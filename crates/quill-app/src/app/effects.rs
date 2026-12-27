//! Carrying out what a window asks the app to do.

use super::{App, Env, WinState, about, licenses, open_page};
use quill_base::commands::Cmd;
use quill_view::docview::{Clipboard, DialogId, Effect};
use winit::event_loop::ActiveEventLoop;
use winit::window::WindowId;

impl App {
    pub(super) fn handle_effect(&mut self, el: &ActiveEventLoop, id: WindowId, effect: Effect) {
        // A browser dialog stops everything while it waits, so the menu that
        // asked for it has to be gone from the page before.
        #[cfg(target_os = "wasi")]
        if effect != Effect::None {
            self.redraw(id);
        }
        if effect != Effect::None {
            quill_base::ev!("effect: {effect:?}");
        }
        self.effect(el, id, effect);
        if let Some(i) = self.index(id)
            && let Some(effect) = self.windows[i].1.st.pending_dialog_effect.take()
        {
            self.effect(el, id, effect);
        }
        // A dialog or command may have asked for printing, or for a new
        // window.
        if let Some(i) = self.index(id)
            && let Some(job) = self.windows[i].1.st.pending_print.take()
        {
            self.print(i, job);
        }
        if let Some(i) = self.index(id)
            && let Some((doc, title)) = self.windows[i].1.st.pending_window.take()
        {
            self.new_window(el, doc, Some(title));
        }
    }

    /// Runs `act` on a window's state and redraws it, if the window is
    /// still open.
    fn on_window(&mut self, id: WindowId, act: impl FnOnce(&mut WinState)) {
        if let Some(i) = self.index(id) {
            act(&mut self.windows[i].1.st);
            self.windows[i].1.window.request_redraw();
        }
    }

    pub(super) fn effect(&mut self, el: &ActiveEventLoop, id: WindowId, effect: Effect) {
        match effect {
            Effect::None => {}
            Effect::About => about(),
            Effect::CheckForUpdates => self.check_for_updates(),
            Effect::Licenses => licenses(),
            Effect::Help => open_page(crate::app_menus::HELP_PAGE),
            Effect::ReplaceFonts => self.replace_missing_fonts(id),
            Effect::LocateFont => self.locate_font(id),
            Effect::OpenRecent(index) => self.open_recent(el, index),
            Effect::RemoveRecent(index) => {
                crate::recent::remove(&mut self.recent, index);
                self.sync_menus();
            }
            Effect::ClearRecent => {
                crate::recent::clear(&mut self.recent);
                self.sync_menus();
            }
            Effect::NewWindow => {
                self.new_window(el, quill_base::settings::get().new_document(), None);
            }
            Effect::Dialog(d) => self.dialog_effect(id, d),
            Effect::Open => self.open_dialog(el, Some(id), false),
            Effect::OpenAsTemplate => self.open_dialog(el, Some(id), true),
            Effect::FindAgain => self.on_window(id, |st| st.find_again(false)),
            Effect::FindPrevious => self.on_window(id, |st| st.find_again(true)),
            Effect::Split => self.on_window(id, |st| st.toggle_split()),
            Effect::Mirror => self.mirror(el, id),
            Effect::MainView(cmd) => self.on_window(id, |st| st.main_view_mut().set_view(cmd)),
            Effect::FullScreen => self.toggle_full_screen(id),
            Effect::LookUp => self.look_up(id),
            #[cfg(not(target_os = "wasi"))]
            Effect::Zotero(command) => self.ask_zotero(id, command),
            Effect::Zoom(step) => self.on_window(id, |st| st.zoom_step(step)),
            Effect::MergeHelper => self.merge_helper(id),
            Effect::Pane(story) => self.on_window(id, |st| st.open_pane(story)),
            Effect::OpenNote(story, note) => {
                self.on_window(id, |st| st.open_note_in(story, note));
            }
            Effect::ReplyToAnnotation | Effect::ResolveAnnotation => {
                let reply = matches!(effect, Effect::ReplyToAnnotation);
                self.on_window(id, |st| st.annotation_command(reply));
            }
            Effect::InsertField(ch) => self.on_window(id, |st| st.insert_field(ch)),
            Effect::DeleteAnnotation => self.on_window(id, |st| st.delete_annotation()),
            Effect::InsertPicture => self.choose_picture(id),
            Effect::NativePreview => {
                #[cfg(target_os = "macos")]
                self.effect(el, id, Effect::Dialog(DialogId::Print));
                #[cfg(not(target_os = "macos"))]
                if let Some(i) = self.index(id) {
                    self.preview_in_system_viewer(i);
                }
            }
            Effect::Print => {
                // The common dispatcher preserves native Windows/macOS printing
                // and the existing Linux print workflow.
                self.effect(el, id, Effect::Dialog(DialogId::Print));
            }
            Effect::SavePdf => {
                if let Some(i) = self.index(id) {
                    self.windows[i].1.st.pending_print = Some(crate::page_dialogs::PrintJob {
                        copies: 1,
                        pages: None,
                        pdf: true,
                    });
                }
            }
            Effect::Save => {
                self.save(id, false);
            }
            Effect::SaveAs => {
                self.save(id, true);
            }
            #[cfg(target_os = "macos")]
            Effect::Close if crate::mac_licenses::close_if_key() => {}
            Effect::Close => self.close_effect(el, id),
            Effect::Quit => self.quit_effect(el),
        }
    }

    /// Opens a dialog. Print and Page Setup go to the system on Windows and
    /// the Mac, and Print to the browser on the web.
    fn dialog_effect(&mut self, id: WindowId, d: DialogId) {
        // The browser has its own Print panel too.
        #[cfg(any(windows, target_os = "wasi"))]
        if d == DialogId::Print {
            if let Some(i) = self.index(id) {
                self.print(
                    i,
                    crate::page_dialogs::PrintJob {
                        copies: 1,
                        pages: None,
                        pdf: false,
                    },
                );
            }
            return;
        }
        #[cfg(target_os = "macos")]
        if matches!(d, DialogId::Print | DialogId::PageSetup) {
            if let Some(i) = self.index(id) {
                if d == DialogId::Print {
                    // Quill's own choices are a pane in the system
                    // Print panel.
                    self.print(
                        i,
                        crate::page_dialogs::PrintJob {
                            copies: 1,
                            pages: None,
                            pdf: false,
                        },
                    );
                } else {
                    self.native_page_setup(i);
                }
            }
            return;
        }
        let list = self.window_list(id);
        if let Some(i) = self.index(id) {
            let env = Env {
                font_names: &self.font_names,
                font_families: &self.font_families,
                recent: &self.recent,
                windows: &list,
            };
            let clip = self.clipboard.get_or_insert_with(Clipboard::new);
            self.windows[i]
                .1
                .st
                .open_dialog_with_clipboard(d, &env, clip);
            #[cfg(target_os = "macos")]
            if matches!(d, DialogId::Find | DialogId::Replace)
                && let Some(native) = &self.windows[i].1.dialog
            {
                native.activate_find();
            }
            self.windows[i].1.window.request_redraw();
        }
    }

    fn toggle_full_screen(&mut self, id: WindowId) {
        if let Some(i) = self.index(id) {
            let w = &self.windows[i].1.window;
            // On the Mac, Borderless is the system's own full screen,
            // in a space of its own, as the green button gives.
            w.set_fullscreen(match w.fullscreen() {
                Some(_) => None,
                None => Some(winit::window::Fullscreen::Borderless(None)),
            });
        }
    }

    /// Shows the system's dictionary panel for the word at the insertion
    /// point (Mac only).
    #[cfg(target_os = "macos")]
    fn look_up(&mut self, id: WindowId) {
        if let Some(i) = self.index(id) {
            let w = &self.windows[i].1;
            let z = w.st.zoom.scale;
            match w.st.view.look_up_spot() {
                Some((word, font, size, x, y)) => crate::mac_lookup::show(
                    &w.window,
                    &word,
                    &font,
                    (size * z) as f64,
                    (x * z) as f64,
                    (y * z) as f64,
                ),
                None => {
                    let w = &mut self.windows[i].1;
                    w.st.view.status =
                        Some("Put the insertion point in a word to look it up.".into());
                    w.window.request_redraw();
                }
            }
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn look_up(&mut self, _id: WindowId) {}

    /// Opens the merge helper, once the document has data to merge.
    fn merge_helper(&mut self, id: WindowId) {
        let Some(i) = self.index(id) else {
            return;
        };
        if crate::merge_dialogs::data_needs_picker(&self.windows[i].1.st.view) {
            self.choose_merge_data(id);
        } else {
            self.dialog_effect(id, DialogId::MergeHelper);
        }
    }

    /// Asks for a data document, attaches it to the window's mail merge and
    /// opens the merge helper.
    fn choose_merge_data(&mut self, id: WindowId) {
        let dialog = quill_widgets::file_dialog::FileDialog::new()
            .set_title("Open Data Document")
            .add_filter("Documents", quill_formats::READABLE);
        let file = quill_base::events::timed("Open Data Document dialog", || dialog.pick_file());
        let list = self.window_list(id);
        if let (Some(path), Some(i)) = (file, self.index(id)) {
            let env = Env {
                font_names: &self.font_names,
                font_families: &self.font_families,
                recent: &self.recent,
                windows: &list,
            };
            let st = &mut self.windows[i].1.st;
            crate::merge_dialogs::attach_data(&mut st.view, &path);
            st.open_dialog(DialogId::MergeHelper, &env);
            self.windows[i].1.window.request_redraw();
        }
    }

    /// Asks for a picture, starting in the document's folder, and inserts it.
    fn choose_picture(&mut self, id: WindowId) {
        let mut dialog = quill_widgets::file_dialog::FileDialog::new()
            .set_title(Cmd::InsertPicture.title())
            .add_filter(
                "Pictures",
                &["png", "jpg", "jpeg", "gif", "bmp", "tif", "tiff", "webp"],
            );
        if let Some(dir) = self
            .index(id)
            .and_then(|i| self.windows[i].1.st.main_view().path.clone())
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        {
            dialog = dialog.set_directory(dir);
        }
        let picked = quill_base::events::timed("Insert Picture dialog", || dialog.pick_file());
        if let Some(path) = picked {
            self.insert_picture_file(id, &path);
        }
    }

    fn close_effect(&mut self, el: &ActiveEventLoop, id: WindowId) {
        // A Mac app stays open with no windows; elsewhere the last
        // window closing quits.
        let session = self.open_paths();
        if self.close_window(id) && self.windows.is_empty() && !cfg!(target_os = "macos") {
            self.remember_palette_position();
            quill_base::settings::update(|s| {
                s.last_session = session;
                s.quit_cleanly = true;
            });
            self.leave(el);
        }
    }

    fn quit_effect(&mut self, el: &ActiveEventLoop) {
        let session = self.open_paths();
        let ids: Vec<WindowId> = self.windows.iter().map(|(w, _)| *w).collect();
        for w in ids {
            if !self.close_window(w) {
                return;
            }
        }
        self.remember_palette_position();
        quill_base::settings::update(|s| {
            s.last_session = session;
            s.quit_cleanly = true;
        });
        self.leave(el);
    }

    /// End the event loop. On Windows a dropped window is only destroyed
    /// when winit handles the message its drop posted, and winit stops
    /// handling messages as soon as the loop is told to exit, so the last
    /// window stayed on screen and the process did not end. There the
    /// palette and startup windows are dropped too, and `about_to_wait`
    /// ends the loop once those messages have been handled.
    pub(super) fn leave(&mut self, el: &ActiveEventLoop) {
        #[cfg(windows)]
        {
            // `about_to_wait` ends the loop, with its own `el`.
            let _ = el;
            quill_base::ev!("quitting: leaving the event loop once the windows are gone");
            self.palette_window = None;
            self.startup = None;
            self.leaving = true;
        }
        #[cfg(not(windows))]
        el.exit();
    }
}
