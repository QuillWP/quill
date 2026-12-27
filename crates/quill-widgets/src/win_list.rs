//! Windows list boxes for the dialog model's lists: the Settings
//! sidebar, the style lists and the two-line font source and color lists.
//! Each row is drawn here, so a row can be taller than the font, hold a
//! name over a gray detail line, or start with a color.
use crate::listbox::ListBox;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_SELECTED};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The list box's style: rows drawn by Quill at one fixed height, the
/// text kept by the list, a message when the chosen row changes, and a
/// scroll bar when the rows outgrow it.
pub const STYLE: i32 = LBS_OWNERDRAWFIXED
    | LBS_HASSTRINGS
    | LBS_NOTIFY
    | LBS_NOINTEGRALHEIGHT
    | WS_VSCROLL.0 as i32
    | WS_BORDER.0 as i32;

/// How a list's rows are drawn, kept in the list box's user data.
const TALL: isize = 1;
const SWATCHES: isize = 2;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// Set up a new list box for `state`: how its rows are drawn and how
/// tall they are, in the dialog's `scale`.
pub unsafe fn prepare(hwnd: HWND, state: &ListBox, scale: f32) {
    let bits = if state.tall { TALL } else { 0 } | if state.swatches { SWATCHES } else { 0 };
    let row = if state.sidebar {
        24.0
    } else if state.tall {
        crate::listbox::TALL_ROW
    } else {
        18.0
    };
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, bits);
        SendMessageW(
            hwnd,
            LB_SETITEMHEIGHT,
            Some(WPARAM(0)),
            Some(LPARAM((row * scale).round() as isize)),
        );
    }
}

/// Bring list box `hwnd` into line with the model: its `rows`, which
/// `shown` remembers so an unchanged list is not refilled (that would
/// scroll it back to the top), and the `selected` row.
pub unsafe fn sync(hwnd: HWND, rows: &[String], shown: &mut Vec<String>, selected: usize) {
    unsafe {
        if shown.as_slice() != rows {
            SendMessageW(hwnd, WM_SETREDRAW, Some(WPARAM(0)), None);
            SendMessageW(hwnd, LB_RESETCONTENT, None, None);
            for row in rows {
                let text: Vec<u16> = row.encode_utf16().chain(Some(0)).collect();
                SendMessageW(
                    hwnd,
                    LB_ADDSTRING,
                    None,
                    Some(LPARAM(text.as_ptr() as isize)),
                );
            }
            SendMessageW(hwnd, WM_SETREDRAW, Some(WPARAM(1)), None);
            let _ = InvalidateRect(Some(hwnd), None, true);
            *shown = rows.to_vec();
        }
        if rows.is_empty() {
            return;
        }
        let row = selected.min(rows.len() - 1);
        if selected_row(hwnd) != Some(row) {
            SendMessageW(hwnd, LB_SETCURSEL, Some(WPARAM(row)), None);
        }
    }
}

/// The chosen row, if there is one.
pub unsafe fn selected_row(hwnd: HWND) -> Option<usize> {
    let row = unsafe { SendMessageW(hwnd, LB_GETCURSEL, None, None).0 };
    usize::try_from(row).ok()
}

/// Paint one row of a list box, for the dialog's WM_DRAWITEM.
pub unsafe fn draw(item: &DRAWITEMSTRUCT) -> LRESULT {
    unsafe {
        let (hwnd, dc, rect) = (item.hwndItem, item.hDC, item.rcItem);
        let Some(text) = row_text(hwnd, item.itemID) else {
            // An empty list draws only its focus.
            if item.itemState.0 & ODS_FOCUS.0 != 0 {
                let _ = DrawFocusRect(dc, &rect);
            }
            return LRESULT(1);
        };
        let bits = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
        let selected = item.itemState.0 & ODS_SELECTED.0 != 0;
        let (back, fore, gray) = if selected {
            (COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_HIGHLIGHTTEXT)
        } else {
            (COLOR_WINDOW, COLOR_WINDOWTEXT, COLOR_GRAYTEXT)
        };
        FillRect(dc, &rect, GetSysColorBrush(back));
        SetBkMode(dc, TRANSPARENT);
        let font = HFONT(SendMessageW(hwnd, WM_GETFONT, None, None).0 as *mut _);
        let old = SelectObject(dc, font.into());
        let pad = (6 * GetDpiForWindow(hwnd) / 96) as i32;
        let mut text_rect = RECT {
            left: rect.left + pad,
            right: rect.right - pad,
            ..rect
        };
        let (name, detail) = if bits & TALL != 0 {
            text.split_once('\n').unwrap_or((&text, ""))
        } else {
            (text.as_str(), "")
        };
        if bits & SWATCHES != 0
            && let Some(rgb) = crate::palette::parse_hex(detail)
        {
            text_rect.left += swatch(dc, &rect, pad, rgb.0) + pad;
        }
        let format = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS;
        SetTextColor(dc, COLORREF(GetSysColor(fore)));
        if bits & TALL != 0 {
            let middle = (rect.top + rect.bottom) / 2;
            let mut top = RECT {
                bottom: middle,
                ..text_rect
            };
            DrawTextW(dc, &mut wide(name), &mut top, format);
            SetTextColor(dc, COLORREF(GetSysColor(gray)));
            let mut bottom = RECT {
                top: middle,
                ..text_rect
            };
            DrawTextW(dc, &mut wide(detail), &mut bottom, format);
        } else {
            DrawTextW(dc, &mut wide(name), &mut text_rect, format);
        }
        SelectObject(dc, old);
        if item.itemState.0 & ODS_FOCUS.0 != 0 {
            let _ = DrawFocusRect(dc, &rect);
        }
        LRESULT(1)
    }
}

/// Row `index`'s text, or None past the last row.
unsafe fn row_text(hwnd: HWND, index: u32) -> Option<String> {
    unsafe {
        let index = WPARAM(usize::try_from(index).ok()?);
        let len = usize::try_from(SendMessageW(hwnd, LB_GETTEXTLEN, Some(index), None).0).ok()?;
        let mut text = vec![0u16; len + 1];
        let got = SendMessageW(
            hwnd,
            LB_GETTEXT,
            Some(index),
            Some(LPARAM(text.as_mut_ptr() as isize)),
        )
        .0;
        let got = usize::try_from(got).ok()?.min(len);
        Some(String::from_utf16_lossy(&text[..got]))
    }
}

/// A square of color `rgb` at the start of row `rect`, framed in gray.
/// Gives its width.
unsafe fn swatch(dc: HDC, rect: &RECT, pad: i32, rgb: u32) -> i32 {
    let side = (rect.bottom - rect.top) * 3 / 5;
    let top = rect.top + (rect.bottom - rect.top - side) / 2;
    let chip = RECT {
        left: rect.left + pad,
        top,
        right: rect.left + pad + side,
        bottom: top + side,
    };
    unsafe {
        let fill = CreateSolidBrush(crate::win_dialog::colorref(rgb));
        FillRect(dc, &chip, fill);
        let _ = DeleteObject(fill.into());
        let edge = CreateSolidBrush(crate::win_dialog::colorref(0x808080));
        FrameRect(dc, &chip, edge);
        let _ = DeleteObject(edge.into());
    }
    side
}
