//! Native menu construction and command dispatch for the application shell.

#[cfg(not(target_os = "macos"))]
use super::Env;
#[cfg(windows)]
use super::WinState;
use super::{App, about, licenses};
#[cfg(target_os = "macos")]
use super::{UserEvent, preferences};
use crate::app_menus;
use crate::app_menus::Action;
#[cfg(target_os = "macos")]
use crate::app_menus::MenuContext;
use crate::commands::{Cmd, Mods};
use crate::docview::{Clipboard, DialogId, Effect};
#[cfg(any(target_os = "macos", windows))]
use crate::menu::Menu;
use winit::event_loop::ActiveEventLoop;
#[cfg(windows)]
use winit::window::WindowId;

impl App {
    /// The menus as they should look now, for the window in front.
    #[cfg(target_os = "macos")]
    fn current_menus(&self) -> (Vec<Menu>, Vec<Action>) {
        let front = self
            .front
            .and_then(|id| self.index(id))
            .or(if self.windows.is_empty() {
                None
            } else {
                Some(self.windows.len() - 1)
            });
        let list = match front {
            Some(i) => self.window_list(self.windows[i].0),
            None => Vec::new(),
        };
        let (view, main, formatting, paragraph, ruler, full_screen) = match front {
            Some(i) => {
                let st = &self.windows[i].1.st;
                (
                    &st.view,
                    st.main_view(),
                    st.toolbar.show_formatting,
                    st.toolbar.show_paragraph,
                    st.toolbar.show_ruler,
                    st.native.full_screen,
                )
            }
            None => (&self.blank, &self.blank, true, true, true, false),
        };
        let cx = MenuContext {
            view,
            main,
            font_families: &self.font_families,
            show_formatting_toolbar: formatting,
            show_paragraph_toolbar: paragraph,
            show_ruler: ruler,
            full_screen,
            recent: &self.recent,
            windows: &list,
        };
        app_menus::build(&cx)
    }

    /// Bring the system menu bar up to date.
    pub(super) fn sync_menus(&mut self) {
        crate::ev_all!("sync menus");
        if let Some(i) = self.front.and_then(|id| self.index(id)) {
            self.take_doc(i);
        }
        // Runs after anything that opens, saves or closes a document.
        self.note_session();
        #[cfg(target_os = "linux")]
        {
            self.ensure_fonts();
            for (id, w) in &self.windows {
                let list = self.window_list(*id);
                let env = Env {
                    font_names: &self.font_names,
                    font_families: &self.font_families,
                    recent: &self.recent,
                    windows: &list,
                };
                let (menus, actions) = app_menus::build(&w.st.context(&env));
                w.window
                    .sync_menus(&menus, &actions, w.st.modal_dialog_open());
            }
        }
        #[cfg(windows)]
        self.sync_windows_menus();
        #[cfg(target_os = "macos")]
        {
            self.ensure_fonts();
            if let Some(preferences) = &mut self.preferences {
                preferences.sync();
                if preferences.is_closed() {
                    self.preferences = None;
                }
            }
            let (menus, actions) = self.current_menus();
            match &mut self.native {
                Some(n) => n.sync(&menus, actions),
                None => {
                    let proxy = self.proxy.clone();
                    self.native =
                        crate::native_menu::NativeMenu::install(&menus, actions, move |id| {
                            let _ = proxy.send_event(UserEvent::Menu(id.0));
                        });
                }
            }
        }
    }

    #[cfg(windows)]
    pub(super) fn windows_menus(&self, id: WindowId, st: &WinState) -> (Vec<Menu>, Vec<Action>) {
        let list = self.window_list(id);
        let env = Env {
            font_names: &self.font_names,
            font_families: &self.font_families,
            recent: &self.recent,
            windows: &list,
        };
        app_menus::build(&st.context(&env))
    }

    #[cfg(windows)]
    fn sync_windows_menus(&mut self) {
        self.ensure_fonts();
        for i in 0..self.windows.len() {
            let (id, w) = &self.windows[i];
            if w.native_menu.is_none() {
                continue;
            }
            let (menus, actions) = self.windows_menus(*id, &w.st);
            let blocked = w.st.modal_dialog_open();
            let w = &mut self.windows[i].1;
            if let Some(menu) = &mut w.native_menu
                && let Err(error) = menu.sync(menus, actions, blocked)
            {
                eprintln!("quill: cannot update Windows menu: {error}");
                w.native_menu = None;
                w.st.native.own_menu_bar = true;
                w.window.request_redraw();
            }
        }
    }

    /// A choice from the system menu bar.
    #[cfg(target_os = "macos")]
    pub(super) fn menu_choice(&mut self, el: &ActiveEventLoop, id: &str) {
        #[cfg(target_os = "macos")]
        let action = {
            match crate::native_menu::context_index(id) {
                Some(i) => self.context_actions.get(i).cloned(),
                None => {
                    let index = crate::native_menu::action_index(&muda::MenuId::new(id));
                    index.and_then(|i| self.native.as_ref().and_then(|n| n.actions.get(i).cloned()))
                }
            }
        };
        #[cfg(not(target_os = "macos"))]
        let action: Option<Action> = {
            let _ = id;
            None
        };
        let Some(action) = action else {
            return;
        };
        self.menu_action(el, action);
    }

    /// Do what a menu item chose, for the window in front.
    #[cfg(any(target_os = "macos", target_os = "linux", windows))]
    pub(super) fn menu_action(&mut self, el: &ActiveEventLoop, action: Action) {
        // While a text field in a dialog is being edited (Find, Replace and
        // the like), Cut, Copy, Paste, Select All, Undo and Redo are the field's.
        #[cfg(target_os = "macos")]
        if let Action::Cmd(cmd) = &action
            && crate::mac_dialog::edit_in_field(*cmd)
        {
            return;
        }
        let front = self
            .front
            .filter(|id| self.index(*id).is_some())
            .or(self.windows.last().map(|w| w.0));
        if front
            .and_then(|id| self.index(id))
            .is_some_and(|i| self.windows[i].1.st.modal_dialog_open())
        {
            return;
        }
        #[cfg(target_os = "macos")]
        if self.preferences.as_ref().is_some_and(|p| p.is_modal()) {
            if let Some(preferences) = &self.preferences {
                preferences.activate();
            }
            return;
        }
        match (action, front) {
            #[cfg(target_os = "macos")]
            (Action::Cmd(Cmd::Preferences), front)
                if front.is_none() || self.preferences.is_some() =>
            {
                if let Some(preferences) = &self.preferences {
                    preferences.activate();
                } else {
                    self.ensure_fonts();
                    self.preferences = Some(preferences::ApplicationPreferences::new(
                        &self.font_names,
                        &self.font_families,
                    ));
                }
            }
            (Action::About, _) => about(),
            (Action::CheckForUpdates, _) => self.check_for_updates(),
            (Action::Licenses, _) => licenses(),
            #[cfg(target_os = "macos")]
            (Action::ReadAloud, Some(id)) => {
                if let Some(i) = self.index(id) {
                    self.take_doc(i);
                    let text = self.windows[i].1.st.main_view().read_aloud_text();
                    crate::mac_speech::speak(&text);
                }
            }
            #[cfg(target_os = "macos")]
            (Action::StopReading, _) => crate::mac_speech::stop(),
            #[cfg(target_os = "macos")]
            (Action::SizeWindow, Some(id)) => {
                if let Some(i) = self.index(id) {
                    crate::mac_window_geometry::size_to(&self.windows[i].1.window);
                }
            }
            #[cfg(target_os = "macos")]
            (Action::MoveWindow, Some(id)) => {
                if let Some(i) = self.index(id) {
                    crate::mac_window_geometry::move_to(&self.windows[i].1.window);
                }
            }
            (Action::Recent(index), _) => self.open_recent(el, index),
            (Action::RemoveRecent(index), _) => {
                crate::recent::remove(&mut self.recent, index);
                self.sync_menus();
                self.startup_list_changed();
            }
            (Action::ClearRecent, _) => {
                crate::recent::clear(&mut self.recent);
                self.sync_menus();
                self.startup_list_changed();
            }
            (Action::Window(n), _) => {
                if let Some((_, w)) = self.windows.get(n) {
                    w.window.focus_window();
                }
            }
            (Action::Cmd(Cmd::New), None) => {
                self.new_window(el, crate::settings::get().new_document(), None);
            }
            (Action::Cmd(Cmd::Open), None) => self.open_dialog(el, None, false),
            (Action::Cmd(Cmd::OpenAsTemplate), None) => self.open_dialog(el, None, true),
            (Action::Cmd(Cmd::Close), None) if self.startup.is_some() => self.close_startup(el),
            (Action::Cmd(Cmd::Quit), None) => {
                crate::settings::update(|s| {
                    s.last_session.clear();
                    s.quit_cleanly = true;
                });
                el.exit()
            }
            (_, None) => {}
            (action, Some(id)) => {
                let Some(i) = self.index(id) else {
                    return;
                };
                self.take_doc(i);
                self.redraw_group(i);
                // One window edits the toolbar at a time: Customize Toolbar
                // in another brings the one editing it forward.
                if action == Action::EditToolbar
                    && let Some((_, other)) = self
                        .windows
                        .iter()
                        .enumerate()
                        .find(|(k, (_, w))| *k != i && w.st.toolbar.edit.is_some())
                {
                    other.1.window.focus_window();
                    other.1.window.request_redraw();
                    return;
                }
                let clip = self.clipboard.get_or_insert_with(Clipboard::new);
                let w = &mut self.windows[i].1;
                let action = match action {
                    Action::Cmd(Cmd::Sort) if Mods::from_winit(w.mods).shift => {
                        Action::Cmd(Cmd::SortDescending)
                    }
                    a => a,
                };
                let fits_visible_page = matches!(
                    action,
                    Action::Cmd(Cmd::ZoomFitWidth)
                        | Action::Zoom(
                            crate::app_menus::ZOOM_FILL_HORIZONTAL
                                | crate::app_menus::ZOOM_FILL_VERTICAL
                        )
                );
                let effect = w.st.act(action, clip);
                if let Some(fonts) = self.fonts.as_mut() {
                    w.st.view.update_layout(fonts);
                }
                if !fits_visible_page && !opens_preferences(&effect) {
                    w.st.view.scroll_to_caret();
                }
                w.window.request_redraw();
                self.handle_effect(el, id, effect);
            }
        }
    }
}

/// Settings and Default Font change nothing in the
/// document, so opening one must not pull a scrolled view back to the caret.
pub(super) fn opens_preferences(effect: &Effect) -> bool {
    matches!(
        effect,
        Effect::Dialog(DialogId::Preferences | DialogId::DefaultFont)
    )
}
