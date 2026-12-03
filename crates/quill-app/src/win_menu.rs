//! The document window's Win32 menu bar.

use std::cell::{Cell, RefCell};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateMenu, CreatePopupMenu, DefWindowProcW, DestroyMenu, HMENU, MENU_ITEM_FLAGS,
    MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, SetMenu, WM_COMMAND,
    WM_ENTERMENULOOP, WM_EXITMENULOOP, WM_NCDESTROY, WM_SYSCHAR,
};
use windows::core::{PCWSTR, Result};
use winit::event_loop::EventLoopProxy;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowId};

use crate::app::UserEvent;
use crate::app_menus::Action;
use crate::menu::Menu;

struct OwnedMenu(HMENU);

impl OwnedMenu {
    fn into_raw(self) -> HMENU {
        let handle = self.0;
        std::mem::forget(self);
        handle
    }

    fn append(&self, flags: MENU_ITEM_FLAGS, id: usize, label: &str) -> Result<()> {
        let wide: Vec<u16> = label.encode_utf16().chain([0]).collect();
        unsafe { AppendMenuW(self.0, flags, id, PCWSTR(wide.as_ptr())) }
    }

    fn popup(&self, flags: MENU_ITEM_FLAGS, label: &str, popup: OwnedMenu) -> Result<()> {
        self.append(flags | MF_POPUP, popup.0.0 as usize, label)?;
        // The parent now destroys this popup along with its other items.
        popup.into_raw();
        Ok(())
    }
}

impl Drop for OwnedMenu {
    fn drop(&mut self) {
        let _ = unsafe { DestroyMenu(self.0) };
    }
}

struct Events {
    proxy: EventLoopProxy<UserEvent>,
    window: WindowId,
    actions: RefCell<Vec<Action>>,
    tracking: Cell<bool>,
    refresh: Cell<bool>,
    destroyed: Cell<bool>,
}

pub struct NativeMenu {
    hwnd: HWND,
    events: Box<Events>,
    bar: HMENU,
    menus: Vec<Menu>,
    blocked: bool,
}

impl NativeMenu {
    pub fn install(
        window: &Window,
        proxy: EventLoopProxy<UserEvent>,
        menus: Vec<Menu>,
        actions: Vec<Action>,
    ) -> Option<Self> {
        let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        let hwnd = HWND(handle.hwnd.get() as _);
        let bar = build_bar(&menus, false).ok()?;
        let events = Box::new(Events {
            proxy,
            window: window.id(),
            actions: RefCell::new(actions),
            tracking: Cell::new(false),
            refresh: Cell::new(false),
            destroyed: Cell::new(false),
        });
        let data = std::ptr::from_ref(events.as_ref()) as usize;
        unsafe {
            if !SetWindowSubclass(hwnd, Some(menu_proc), 0, data).as_bool() {
                return None;
            }
            if SetMenu(hwnd, Some(bar.0)).is_err() {
                let _ = RemoveWindowSubclass(hwnd, Some(menu_proc), 0);
                return None;
            }
        }
        Some(Self {
            hwnd,
            events,
            bar: bar.into_raw(),
            menus,
            blocked: false,
        })
    }

    pub fn sync(&mut self, menus: Vec<Menu>, actions: Vec<Action>, blocked: bool) -> Result<()> {
        if self.menus == menus
            && self.blocked == blocked
            && *self.events.actions.borrow() == actions
        {
            return Ok(());
        }
        // Windows is still using these handles while a native menu is open.
        if self.events.tracking.get() {
            self.events.refresh.set(true);
            return Ok(());
        }
        let bar = build_bar(&menus, blocked)?;
        unsafe { SetMenu(self.hwnd, Some(bar.0))? };
        // SetMenu leaves the old menu allocated. The window owns the new one.
        let previous = std::mem::replace(&mut self.bar, bar.into_raw());
        let _ = unsafe { DestroyMenu(previous) };
        self.menus = menus;
        self.blocked = blocked;
        *self.events.actions.borrow_mut() = actions;
        Ok(())
    }
}

impl Drop for NativeMenu {
    fn drop(&mut self) {
        if !self.events.destroyed.get() {
            // DocWindow normally drops the menu before releasing the window.
            unsafe {
                let _ = RemoveWindowSubclass(self.hwnd, Some(menu_proc), 0);
                if SetMenu(self.hwnd, None).is_ok() {
                    let _ = DestroyMenu(self.bar);
                }
            }
        }
    }
}

fn build_bar(menus: &[Menu], blocked: bool) -> Result<OwnedMenu> {
    let bar = OwnedMenu(unsafe { CreateMenu()? });
    let flags = if blocked { MF_GRAYED } else { MF_STRING };
    for menu in menus {
        // Keep File, Format and Font on different Alt keys.
        let label = match menu.title.as_str() {
            "Format" => "F&ormat".into(),
            "Font" => "Fo&nt".into(),
            title => format!("&{}", title.replace('&', "&&")),
        };
        bar.popup(flags, &label, build_popup(menu)?)?;
    }
    Ok(bar)
}

fn build_popup(menu: &Menu) -> Result<OwnedMenu> {
    let popup = OwnedMenu(unsafe { CreatePopupMenu()? });
    for item in &menu.items {
        if item.separator {
            popup.append(MF_SEPARATOR, 0, "")?;
            continue;
        }
        let mut flags = MF_STRING;
        if !item.enabled {
            flags |= MF_GRAYED;
        }
        if item.checked {
            flags |= MF_CHECKED;
        }
        let mut label = item.label.replace('&', "&&");
        if !item.key.is_empty() {
            label.push('\t');
            label.push_str(&crate::commands::display_key(&item.key));
        }
        if let Some(submenu) = &item.submenu {
            popup.popup(flags, &label, build_popup(submenu)?)?;
        } else {
            popup.append(flags, item.id as usize, &label)?;
        }
    }
    Ok(popup)
}

unsafe extern "system" fn menu_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    // The subclass is removed before this allocation can be freed.
    let events = unsafe { &*(data as *const Events) };
    match msg {
        WM_NCDESTROY => {
            events.destroyed.set(true);
            // Windows frees the menu attached to a window it destroys.
            let _ = unsafe { RemoveWindowSubclass(hwnd, Some(menu_proc), 0) };
        }
        WM_ENTERMENULOOP => events.tracking.set(true),
        WM_EXITMENULOOP => {
            events.tracking.set(false);
            if events.refresh.replace(false) {
                let _ = events.proxy.send_event(UserEvent::WindowsMenuRefresh);
            }
        }
        // winit consumes system characters as editor input. Let Windows
        // handle Alt plus a menu mnemonic (or Space for the system menu).
        // Ctrl+Alt may be AltGr and must still reach the editor.
        WM_SYSCHAR
            if lparam.0 & (1 << 29) != 0
                && u8::try_from(wparam.0)
                    .is_ok_and(|key| b"efhinotvw ".contains(&key.to_ascii_lowercase()))
                && unsafe { GetKeyState(VK_CONTROL.0 as i32) } >= 0 =>
        {
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        // Only commands from this menu bar. Child controls and accelerators
        // have a control handle or a nonzero high word.
        WM_COMMAND if lparam.0 == 0 && wparam.0 <= u16::MAX as usize => {
            if let Some(action) = events.actions.borrow().get(wparam.0).cloned() {
                let _ = events.proxy.send_event(UserEvent::WindowsMenu {
                    window: events.window,
                    action,
                });
                return LRESULT(0);
            }
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}
