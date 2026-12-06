//! Custom window frame in the style of Windows 11 Notepad: the client area is extended into
//! the title bar so the tab strip can be drawn there, over a Mica backdrop, while Windows
//! (DWM) keeps drawing the real minimize, maximize and close buttons. Keeping the native
//! buttons means Snap Layouts, tooltips and accessibility all work as usual.
//!
//! The window subclass here also forwards menu commands (WM_COMMAND) and files sent by a
//! second instance (WM_COPYDATA) to the event loop.

use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, Ordering};

use tao::event_loop::EventLoopProxy;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMSBT_MAINWINDOW, DWMWA_CAPTION_BUTTON_BOUNDS, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmDefWindowProc,
    DwmExtendFrameIntoClientArea, DwmGetWindowAttribute, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    BLACK_BRUSH, BeginPaint, ClientToScreen, EndPaint, FillRect, GetStockObject, HDC, PAINTSTRUCT, ScreenToClient,
};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::UI::Controls::MARGINS;
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, EnumWindows, GetPropW, GetWindowRect,
    GetWindowThreadProcessId, HTCAPTION, HTCLIENT, HTTOP, HTTOPLEFT, HTTOPRIGHT, IsZoomed,
    NCCALCSIZE_PARAMS, SM_CXPADDEDBORDER, SM_CXSIZEFRAME, SM_CYSIZEFRAME, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetPropW, SetWindowPos,
    GetClientRect, WM_COMMAND, WM_COPYDATA, WM_DWMCOLORIZATIONCOLORCHANGED, WM_NCACTIVATE, WM_SETTINGCHANGE, WM_ERASEBKGND, WM_NCCALCSIZE, WM_NCHITTEST, WM_PAINT,
};

use crate::UserEvent;

/// Height of the title bar area (tab strip) in client pixels, kept up to date by the layout.
pub static TITLE_HEIGHT: AtomicI32 = AtomicI32::new(0);

const PROP: &str = "GFMViewer.MainWindow";
/// `dwData` of the WM_COPYDATA message that carries file paths ("GFMV").
const COPYDATA_OPEN: usize = 0x4746_4D56;

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// Turns on the custom frame for `hwnd` and starts forwarding its messages to `proxy`.
pub fn attach(hwnd: HWND, proxy: EventLoopProxy<UserEvent>) {
    let data = Box::into_raw(Box::new(proxy)) as usize; // lives as long as the window
    let prop = wide(PROP);
    unsafe {
        SetWindowSubclass(hwnd, Some(subclass_proc), 1, data);
        SetPropW(hwnd, prop.as_ptr(), 1 as _);
        let backdrop = DWMSBT_MAINWINDOW;
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE as u32,
            &backdrop as *const _ as _,
            std::mem::size_of_val(&backdrop) as u32,
        );
        // "Sheet of glass": the backdrop shows wherever the window draws nothing.
        let margins = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
        DwmExtendFrameIntoClientArea(hwnd, &margins);
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Switches the backdrop and caption buttons between the light and dark themes.
pub fn set_dark(hwnd: HWND, dark: bool) {
    let value: i32 = dark.into();
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            &value as *const _ as _,
            std::mem::size_of_val(&value) as u32,
        );
    }
}

/// The accent color as "#rrggbb" when Windows is set to show it on title bars.
pub fn title_bar_accent() -> Option<String> {
    let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\DWM")
        .ok()?;
    let prevalence: u32 = key.get_value("ColorPrevalence").ok()?;
    if prevalence == 0 {
        return None;
    }
    let abgr: u32 = key.get_value("AccentColor").ok()?;
    Some(format!("#{:02x}{:02x}{:02x}", abgr & 0xFF, (abgr >> 8) & 0xFF, (abgr >> 16) & 0xFF))
}

/// Thickness of the (invisible) resize border at the top of the window.
fn frame_y(hwnd: HWND) -> i32 {
    unsafe {
        let dpi = GetDpiForWindow(hwnd);
        GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

fn frame_x(hwnd: HWND) -> i32 {
    unsafe {
        let dpi = GetDpiForWindow(hwnd);
        GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

/// Rows at the top of the client area that are off screen (when maximized).
pub fn hidden_top(hwnd: HWND) -> i32 {
    if unsafe { IsZoomed(hwnd) } != 0 { frame_y(hwnd) } else { 0 }
}

/// Height of the band at the top of the window that resizes it (none when maximized).
pub fn top_inset(hwnd: HWND) -> i32 {
    if unsafe { IsZoomed(hwnd) } != 0 { 0 } else { frame_y(hwnd) }
}

/// Bounds of the caption buttons in client coordinates.
pub fn caption_buttons(hwnd: HWND) -> Option<RECT> {
    let mut bounds = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let mut window = bounds;
    let mut origin = POINT { x: 0, y: 0 };
    unsafe {
        let hr = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_BUTTON_BOUNDS as u32,
            &mut bounds as *mut _ as _,
            std::mem::size_of::<RECT>() as u32,
        );
        if hr != 0 || bounds.right <= bounds.left {
            return None;
        }
        GetWindowRect(hwnd, &mut window);
        ClientToScreen(hwnd, &mut origin);
    }
    let (dx, dy) = (window.left - origin.x, window.top - origin.y);
    Some(RECT { left: bounds.left + dx, top: bounds.top + dy, right: bounds.right + dx, bottom: bounds.bottom + dy })
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    // Lets DWM hit-test, highlight and press its caption buttons.
    let mut result: LRESULT = 0;
    if unsafe { DwmDefWindowProc(hwnd, msg, wparam, lparam, &mut result) } != 0 {
        return result;
    }
    let proxy = || unsafe { &*(data as *const EventLoopProxy<UserEvent>) };
    match msg {
        WM_NCCALCSIZE if wparam != 0 => {
            // Keep the standard left, right and bottom borders but drop the caption.
            let params = lparam as *mut NCCALCSIZE_PARAMS;
            let top = unsafe { (*params).rgrc[0].top };
            let r = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
            // A maximized window hangs over the screen edge by the border width. The client
            // area still starts at the window's top (DWM only hit-tests its caption buttons
            // in that layout); the content is moved down by `hidden_top` instead.
            unsafe { (*params).rgrc[0].top = top };
            r
        }
        WM_NCHITTEST => {
            let r = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
            if r as u32 != HTCLIENT {
                return r;
            }
            let mut pt = POINT { x: (lparam & 0xFFFF) as i16 as i32, y: ((lparam >> 16) & 0xFFFF) as i16 as i32 };
            unsafe { ScreenToClient(hwnd, &mut pt) };
            // Only the parts of the title bar not covered by the tab strip get here.
            if unsafe { IsZoomed(hwnd) } == 0 && pt.y < frame_y(hwnd) {
                let mut client = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                unsafe { GetClientRect(hwnd, &mut client) };
                let fx = frame_x(hwnd);
                return if pt.x < fx {
                    HTTOPLEFT as LRESULT
                } else if pt.x >= client.right - fx {
                    HTTOPRIGHT as LRESULT
                } else {
                    HTTOP as LRESULT
                };
            }
            if pt.y < TITLE_HEIGHT.load(Ordering::Relaxed) {
                return HTCAPTION as LRESULT;
            }
            r
        }
        // Paint the client area black, which the glass frame shows as the Mica backdrop.
        WM_ERASEBKGND => {
            let mut rc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            unsafe {
                GetClientRect(hwnd, &mut rc);
                FillRect(wparam as HDC, &rc, GetStockObject(BLACK_BRUSH));
            }
            1
        }
        WM_PAINT => {
            unsafe {
                let mut ps: PAINTSTRUCT = std::mem::zeroed();
                let hdc = BeginPaint(hwnd, &mut ps);
                FillRect(hdc, &ps.rcPaint, GetStockObject(BLACK_BRUSH));
                EndPaint(hwnd, &ps);
            }
            0
        }
        WM_NCACTIVATE => {
            let _ = proxy().send_event(UserEvent::Activated(wparam != 0));
            unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
        }
        WM_DWMCOLORIZATIONCOLORCHANGED | WM_SETTINGCHANGE => {
            let _ = proxy().send_event(UserEvent::FrameChanged);
            unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
        }
        // HIWORD(wParam) is 0 for menu commands (1 for accelerators, else a control notification).
        WM_COMMAND if (wparam >> 16) & 0xFFFF == 0 && lparam == 0 => {
            let _ = proxy().send_event(UserEvent::Menu((wparam & 0xFFFF) as u16));
            0
        }
        WM_COPYDATA => {
            let cds = unsafe { &*(lparam as *const COPYDATASTRUCT) };
            if cds.dwData != COPYDATA_OPEN || cds.lpData.is_null() {
                return 0;
            }
            let units = unsafe { std::slice::from_raw_parts(cds.lpData as *const u16, cds.cbData as usize / 2) };
            let paths: Vec<PathBuf> = units
                .split(|&u| u == 0)
                .filter(|s| !s.is_empty())
                .map(|s| PathBuf::from(String::from_utf16_lossy(s)))
                .collect();
            let _ = proxy().send_event(UserEvent::OpenFiles(paths));
            1
        }
        _ => unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) },
    }
}

/// Hands `paths` to a GFM Viewer window that is already open, so they open as tabs there.
/// Returns false when there is no such window.
pub fn send_to_running(paths: &[PathBuf]) -> bool {
    unsafe extern "system" fn find(hwnd: HWND, out: LPARAM) -> i32 {
        let prop = wide(PROP);
        if unsafe { !GetPropW(hwnd, prop.as_ptr()).is_null() } {
            unsafe { *(out as *mut HWND) = hwnd };
            return 0;
        }
        1
    }
    let mut target: HWND = std::ptr::null_mut();
    unsafe { EnumWindows(Some(find), &mut target as *mut HWND as LPARAM) };
    if target.is_null() {
        return false;
    }
    let mut data: Vec<u16> = Vec::new();
    for p in paths {
        let abs = std::path::absolute(p).unwrap_or_else(|_| p.clone());
        data.extend(abs.as_os_str().encode_wide());
        data.push(0);
    }
    let cds = COPYDATASTRUCT {
        dwData: COPYDATA_OPEN,
        cbData: (data.len() * 2) as u32,
        lpData: data.as_mut_ptr() as _,
    };
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(target, &mut pid);
        AllowSetForegroundWindow(pid); // so it can bring itself to the front
        SendMessageW(target, WM_COPYDATA, 0, &cds as *const _ as LPARAM) == 1
    }
}
