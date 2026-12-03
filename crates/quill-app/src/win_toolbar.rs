//! Flat Win32 toolbar buttons and split fields for the document toolbars.

use std::cell::{Cell, RefCell};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, COLOR_BTNFACE, CreateBitmap, CreateDIBSection, DEFAULT_GUI_FONT,
    DIB_RGB_COLORS, DeleteObject, FillRect, GetStockObject, GetSysColorBrush, HDC, HFONT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    BCN_DROPDOWN, BS_SPLITBUTTON, BTNS_BUTTON, CCS_NODIVIDER, CCS_NOPARENTALIGN, CCS_NORESIZE,
    HIMAGELIST, ICC_BAR_CLASSES, ILC_COLOR32, INITCOMMONCONTROLSEX, ImageList_Create,
    ImageList_Destroy, ImageList_ReplaceIcon, InitCommonControlsEx, NMHDR, TB_ADDBUTTONSW,
    TB_AUTOSIZE, TB_BUTTONSTRUCTSIZE, TB_SETBITMAPSIZE, TB_SETBUTTONSIZE, TB_SETIMAGELIST,
    TB_SETPADDING, TB_SETSTATE, TBBUTTON, TBSTATE_CHECKED, TBSTATE_ENABLED, TBSTYLE_FLAT,
    TOOLBARCLASSNAMEW, TOOLTIPS_CLASSW, TTF_IDISHWND, TTF_SUBCLASS, TTM_ADDTOOLW, TTM_DELTOOLW,
    TTM_POP, TTM_UPDATETIPTEXTW, TTS_NOPREFIX, TTTOOLINFOW,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, PWSTR, w};
use winit::event_loop::EventLoopProxy;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{Window, WindowId};

use crate::app::UserEvent;
use crate::canvas::{Canvas, Label, Rect};

#[derive(Clone, Copy, PartialEq)]
pub enum Picture {
    Vector(&'static str, (u32, u32)),
    Swatch(u32),
}

#[derive(PartialEq)]
pub struct Button {
    pub rect: Rect,
    pub caption: String,
    pub tip: String,
    pub picture: Option<Picture>,
    pub split: bool,
    pub checked: bool,
    pub enabled: bool,
}

const FIRST_TOOL_COMMAND: usize = 0xA000;

struct Events {
    proxy: EventLoopProxy<UserEvent>,
    window: WindowId,
    buttons: RefCell<Vec<(HWND, Option<usize>, Rect)>>,
    destroyed: Cell<bool>,
}

pub struct Toolbar {
    hwnd: HWND,
    events: Box<Events>,
    buttons: Vec<Control>,
    tooltip: HWND,
    font: Option<Font>,
    dpi: u32,
    scale: f32,
    visible: bool,
}

impl Toolbar {
    pub fn install(window: &Window, proxy: EventLoopProxy<UserEvent>) -> Option<Self> {
        let RawWindowHandle::Win32(raw) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        let hwnd = HWND(raw.hwnd.get() as _);
        let events = Box::new(Events {
            proxy,
            window: window.id(),
            buttons: RefCell::new(Vec::new()),
            destroyed: Cell::new(false),
        });
        unsafe {
            if !SetWindowSubclass(
                hwnd,
                Some(toolbar_proc),
                0,
                std::ptr::from_ref(events.as_ref()) as usize,
            )
            .as_bool()
            {
                return None;
            }
            let style = GetWindowLongW(hwnd, GWL_STYLE);
            SetWindowLongW(hwnd, GWL_STYLE, style | WS_CLIPCHILDREN.0 as i32);
        }
        let tooltip = unsafe {
            let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX {
                dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_BAR_CLASSES,
            });
            CreateWindowExW(
                WS_EX_TOPMOST,
                TOOLTIPS_CLASSW,
                PCWSTR::null(),
                WS_POPUP | WINDOW_STYLE(TTS_NOPREFIX),
                0,
                0,
                0,
                0,
                Some(hwnd),
                None,
                None,
                None,
            )
            .unwrap_or_default()
        };
        Some(Self {
            hwnd,
            events,
            tooltip,
            font: None,
            dpi: 0,
            buttons: Vec::new(),
            scale: 0.0,
            visible: true,
        })
    }

    pub fn set_visible(&mut self, visible: bool) {
        if self.visible == visible || self.events.destroyed.get() {
            return;
        }
        self.visible = visible;
        if !visible {
            unsafe { SendMessageW(self.tooltip, TTM_POP, None, None) };
        }
        for button in &self.buttons {
            let _ = unsafe {
                ShowWindow(
                    button.hwnd,
                    if visible { SW_SHOWNOACTIVATE } else { SW_HIDE },
                )
            };
        }
    }

    pub fn sync(&mut self, buttons: Vec<Button>, scale: f32, label: &mut Label) {
        if self.events.destroyed.get() {
            return;
        }
        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
        let rebuild = self.dpi != dpi
            || self.scale != scale
            || self.buttons.len() != buttons.len()
            || self.buttons.iter().zip(&buttons).any(|(old, new)| {
                old.model.split != new.split
                    || old.model.picture.is_some() != new.picture.is_some()
                    || old.model.rect.w != new.rect.w
                    || old.model.rect.h != new.rect.h
            });
        if rebuild {
            self.events.buttons.borrow_mut().clear();
            self.buttons.clear();
            if self.dpi != dpi {
                let font = crate::win_dialog::message_font(dpi);
                self.font = (!font.is_invalid()).then_some(Font(font));
                self.dpi = dpi;
            }
            let font = self.font.as_ref().map_or_else(
                || unsafe { GetStockObject(DEFAULT_GUI_FONT).0 as usize },
                |font| font.0.0 as usize,
            );
            for (index, button) in buttons.into_iter().enumerate() {
                if let Some(control) = Control::new(
                    self.hwnd,
                    self.tooltip,
                    button,
                    (font, FIRST_TOOL_COMMAND + index),
                    scale,
                    label,
                ) {
                    self.buttons.push(control);
                }
            }
            self.scale = scale;
        } else {
            for (control, button) in self.buttons.iter_mut().zip(buttons) {
                control.sync(button, scale, label);
            }
        }
        *self.events.buttons.borrow_mut() = self
            .buttons
            .iter()
            .map(|button| (button.hwnd, button.command, button.model.rect))
            .collect();
    }
}

impl Drop for Toolbar {
    fn drop(&mut self) {
        if !self.events.destroyed.get() {
            unsafe {
                let _ = RemoveWindowSubclass(self.hwnd, Some(toolbar_proc), 0);
                self.buttons.clear();
                let _ = DestroyWindow(self.tooltip);
            }
        }
    }
}

fn control_top(rect: Rect, split: bool, scale: f32) -> i32 {
    // The flat common control draws its artwork higher than a split
    // button in the same row. Move the native window, not the shared layout.
    let offset = if split { 0.0 } else { 2.0 };
    ((rect.y + offset) * scale).round() as i32
}

struct Control {
    hwnd: HWND,
    model: Button,
    icon: Option<Icon>,
    command: Option<usize>,
    images: Option<ImageList>,
    parent: HWND,
    tooltip: HWND,
    tip_text: Vec<u16>,
}

impl Control {
    fn new(
        parent: HWND,
        tooltip: HWND,
        model: Button,
        (font, command): (usize, usize),
        scale: f32,
        label: &mut Label,
    ) -> Option<Self> {
        let rect = model.rect;
        let at = |n: f32| (n * scale).round() as i32;
        let caption: Vec<u16> = model
            .caption
            .replace('&', "&&")
            .encode_utf16()
            .chain([0])
            .collect();
        let (class, style, command) = if model.split {
            let style = if model.picture.is_some() {
                BS_ICON
            } else {
                BS_LEFT
            };
            (w!("BUTTON"), (BS_SPLITBUTTON | style) as u32, None)
        } else {
            (
                TOOLBARCLASSNAMEW,
                TBSTYLE_FLAT | (CCS_NOPARENTALIGN | CCS_NORESIZE | CCS_NODIVIDER) as u32,
                Some(command),
            )
        };
        let icon = match model.picture {
            Some(picture) => Some(Icon::new(picture, scale, label)?),
            None => None,
        };
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class,
                PCWSTR(caption.as_ptr()),
                WS_CHILD | WINDOW_STYLE(style),
                at(rect.x),
                control_top(rect, model.split, scale),
                at(rect.right()) - at(rect.x),
                at(rect.bottom()) - at(rect.y),
                Some(parent),
                None,
                Some(GetModuleHandleW(None).ok()?.into()),
                None,
            )
            .ok()?
        };
        let tip_text = model.tip.encode_utf16().chain([0]).collect();
        let mut control = Self {
            hwnd,
            model,
            icon,
            command,
            images: None,
            parent,
            tooltip,
            tip_text,
        };
        if command.is_some() {
            control.setup_flat_icon(scale)?;
        }
        control.tip_message(TTM_ADDTOOLW);
        unsafe {
            let _ = SetWindowSubclass(hwnd, Some(button_proc), 0, usize::from(command.is_some()));
            SendMessageW(hwnd, WM_SETFONT, Some(WPARAM(font)), None);
            if command.is_none() {
                control.apply_icon();
            }
            control.apply_state();
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        Some(control)
    }

    fn setup_flat_icon(&mut self, scale: f32) -> Option<()> {
        let command = self.command?;
        let icon = self.icon.as_ref()?;
        let rect = self.model.rect;
        let width = (rect.right() * scale).round() as i32 - (rect.x * scale).round() as i32;
        let height = (rect.bottom() * scale).round() as i32 - (rect.y * scale).round() as i32;
        let image_width = icon.width.min((width - 2).max(1));
        let image_height = icon.height.min((height - 2).max(1));
        let images =
            ImageList(unsafe { ImageList_Create(image_width, image_height, ILC_COLOR32, 1, 1) });
        if images.0.is_invalid() || unsafe { ImageList_ReplaceIcon(images.0, -1, icon.handle) } < 0
        {
            return None;
        }
        let button = TBBUTTON {
            iBitmap: 0,
            idCommand: command as i32,
            fsStyle: BTNS_BUTTON as u8,
            iString: -1,
            ..Default::default()
        };
        let pair = |w, h| Some(LPARAM(w as isize | ((h as isize) << 16)));
        unsafe {
            SendMessageW(
                self.hwnd,
                TB_BUTTONSTRUCTSIZE,
                Some(WPARAM(std::mem::size_of::<TBBUTTON>())),
                None,
            );
            SendMessageW(
                self.hwnd,
                TB_SETIMAGELIST,
                None,
                Some(LPARAM(images.0.0 as isize)),
            );
            self.images = Some(images);
            SendMessageW(self.hwnd, TB_SETPADDING, None, pair(0, 0));
            SendMessageW(
                self.hwnd,
                TB_SETBITMAPSIZE,
                None,
                pair(image_width, image_height),
            );
            if SendMessageW(
                self.hwnd,
                TB_ADDBUTTONSW,
                Some(WPARAM(1)),
                Some(LPARAM(std::ptr::from_ref(&button) as isize)),
            )
            .0 == 0
            {
                return None;
            }
            SendMessageW(self.hwnd, TB_SETBUTTONSIZE, None, pair(width, height));
            SendMessageW(self.hwnd, TB_AUTOSIZE, None, None);
        }
        Some(())
    }

    fn tip_message(&mut self, msg: u32) {
        if self.tooltip.is_invalid() {
            return;
        }
        let tip = TTTOOLINFOW {
            cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_IDISHWND | TTF_SUBCLASS,
            hwnd: self.parent,
            uId: self.hwnd.0 as usize,
            lpszText: PWSTR(self.tip_text.as_mut_ptr()),
            ..Default::default()
        };
        unsafe {
            SendMessageW(
                self.tooltip,
                msg,
                None,
                Some(LPARAM(std::ptr::from_ref(&tip) as isize)),
            )
        };
    }

    fn sync(&mut self, model: Button, scale: f32, label: &mut Label) {
        if model == self.model {
            return;
        }
        if model.rect != self.model.rect {
            let rect = model.rect;
            let at = |n: f32| (n * scale).round() as i32;
            let _ = unsafe {
                SetWindowPos(
                    self.hwnd,
                    None,
                    at(rect.x),
                    control_top(rect, model.split, scale),
                    at(rect.right()) - at(rect.x),
                    at(rect.bottom()) - at(rect.y),
                    SWP_NOACTIVATE | SWP_NOZORDER,
                )
            };
        }
        if model.tip != self.model.tip {
            let previous = std::mem::replace(
                &mut self.tip_text,
                model.tip.encode_utf16().chain([0]).collect(),
            );
            self.tip_message(TTM_UPDATETIPTEXTW);
            drop(previous);
        }
        if model.caption != self.model.caption {
            let caption: Vec<u16> = model
                .caption
                .replace('&', "&&")
                .encode_utf16()
                .chain([0])
                .collect();
            let _ = unsafe { SetWindowTextW(self.hwnd, PCWSTR(caption.as_ptr())) };
        }
        if model.picture != self.model.picture
            && let Some(icon) = model
                .picture
                .and_then(|picture| Icon::new(picture, scale, label))
        {
            let old = self.icon.replace(icon);
            unsafe { self.apply_icon() };
            drop(old);
        }
        self.model = model;
        unsafe { self.apply_state() };
    }

    unsafe fn apply_icon(&self) {
        if let Some(icon) = &self.icon {
            unsafe {
                if let Some(images) = &self.images {
                    let _ = ImageList_ReplaceIcon(images.0, 0, icon.handle);
                    let _ =
                        windows::Win32::Graphics::Gdi::InvalidateRect(Some(self.hwnd), None, true);
                } else {
                    SendMessageW(
                        self.hwnd,
                        BM_SETIMAGE,
                        Some(WPARAM(IMAGE_ICON.0 as usize)),
                        Some(LPARAM(icon.handle.0 as isize)),
                    );
                }
            }
        }
    }

    unsafe fn apply_state(&self) {
        unsafe {
            if let Some(command) = self.command {
                let mut state = 0;
                if self.model.checked {
                    state |= TBSTATE_CHECKED;
                }
                if self.model.enabled {
                    state |= TBSTATE_ENABLED;
                }
                SendMessageW(
                    self.hwnd,
                    TB_SETSTATE,
                    Some(WPARAM(command)),
                    Some(LPARAM(state as isize)),
                );
            } else {
                let _ = EnableWindow(self.hwnd, self.model.enabled);
            }
        }
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        self.tip_message(TTM_DELTOOLW);
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

struct Font(HFONT);

impl Drop for Font {
    fn drop(&mut self) {
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

struct ImageList(HIMAGELIST);

impl Drop for ImageList {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { ImageList_Destroy(Some(self.0)) };
        }
    }
}

struct Icon {
    handle: HICON,
    width: i32,
    height: i32,
}

impl Icon {
    fn new(picture: Picture, scale: f32, label: &mut Label) -> Option<Self> {
        let (width, height, pixels) = match picture {
            Picture::Vector(spec, (w, h)) => {
                let image = crate::icon::render(spec, w, h, scale, crate::bars::background());
                let height = image.px.len() as u32 / image.w;
                let mut pixels = if image.texts.is_empty() {
                    image.px
                } else {
                    // The text rasterizer blends against a solid surface.
                    // Two backgrounds recover coverage for a transparent icon.
                    let paint = |back, label: &mut Label| {
                        let mut pixels = vec![back; image.px.len()];
                        let mut canvas = Canvas::new(&mut pixels, image.w, height, scale);
                        crate::icon::paint(&mut canvas, label, &image, 0.0, 0.0, 255, back);
                        pixels
                    };
                    paint(0, label)
                        .into_iter()
                        .zip(paint(0xFFFFFF, label))
                        .map(|(black, white)| {
                            let uncovered = (white & 255).saturating_sub(black & 255);
                            (black & 0xFFFFFF) | ((255 - uncovered) << 24)
                        })
                        .collect()
                };
                for pixel in &mut pixels {
                    // These pixels are premultiplied, so scale both the ink
                    // and its alpha to keep antialiased edges intact.
                    *pixel =
                        u32::from_le_bytes(pixel.to_le_bytes().map(|channel| channel.div_ceil(2)));
                }
                (image.w, height, pixels)
            }
            Picture::Swatch(color) => {
                let width = (12.0 * scale).round().max(1.0) as u32;
                let height = (10.0 * scale).round().max(1.0) as u32;
                (
                    width,
                    height,
                    vec![0xFF000000 | color; (width * height) as usize],
                )
            }
        };
        let (width, height) = (width as i32, height as i32);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let mut data = std::ptr::null_mut();
            let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut data, None, 0).ok()?;
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), data.cast(), pixels.len());
            let mask_bits = vec![0u16; (width as usize).div_ceil(16) * height as usize];
            let mask = CreateBitmap(width, height, 1, 1, Some(mask_bits.as_ptr().cast()));
            let icon = CreateIconIndirect(&ICONINFO {
                fIcon: true.into(),
                hbmMask: mask,
                hbmColor: bitmap,
                ..Default::default()
            });
            let _ = DeleteObject(mask.into());
            let _ = DeleteObject(bitmap.into());
            icon.ok().map(|handle| Self {
                handle,
                width,
                height,
            })
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        let _ = unsafe { DestroyIcon(self.handle) };
    }
}

unsafe extern "system" fn button_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    flat: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_ERASEBKGND && flat != 0 {
            let mut rect = RECT::default();
            if GetClientRect(hwnd, &mut rect).is_ok() {
                FillRect(HDC(wp.0 as _), &rect, GetSysColorBrush(COLOR_BTNFACE));
                return LRESULT(1);
            }
        }
        if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(button_proc), 0);
        }
        let result = DefSubclassProc(hwnd, msg, wp, lp);
        // A release outside the button cancels the click and never sends
        // BN_CLICKED, but focus still belongs back in the editor.
        if msg == WM_LBUTTONUP
            && GetFocus() == hwnd
            && let Ok(parent) = GetParent(hwnd)
        {
            let _ = SetFocus(Some(parent));
        }
        result
    }
}

unsafe extern "system" fn toolbar_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    let events = unsafe { &*(data as *const Events) };
    let (sender, dropdown) = match msg {
        WM_NCDESTROY => {
            events.destroyed.set(true);
            let _ = unsafe { RemoveWindowSubclass(hwnd, Some(toolbar_proc), 0) };
            (HWND::default(), false)
        }
        WM_COMMAND if (wp.0 >> 16) as u32 == BN_CLICKED => (HWND(lp.0 as _), false),
        WM_NOTIFY if lp.0 != 0 => {
            let header = unsafe { &*(lp.0 as *const NMHDR) };
            (header.hwndFrom, header.code == BCN_DROPDOWN)
        }
        _ => (HWND::default(), false),
    };
    if msg != WM_NOTIFY || dropdown {
        let rect = events
            .buttons
            .borrow()
            .iter()
            .find_map(|&(control, command, rect)| {
                let matches = if sender.is_invalid() {
                    msg == WM_COMMAND && command == Some(wp.0)
                } else {
                    control == sender
                };
                matches.then_some(rect)
            });
        if let Some(rect) = rect {
            // Keep editor shortcuts and typing with the document window.
            let _ = unsafe { SetFocus(Some(hwnd)) };
            let x = if dropdown {
                rect.right() - 3.0
            } else {
                rect.x + rect.w / 2.0
            };
            let _ = events.proxy.send_event(UserEvent::WindowsToolbar {
                window: events.window,
                x,
                y: rect.y + rect.h / 2.0,
            });
            return LRESULT(0);
        }
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}
