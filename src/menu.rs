//! Native Win32 menu bar. Menu commands arrive as WM_COMMAND on the main window, which a
//! window subclass forwards to the event loop as `UserEvent::Menu`.

use std::os::windows::ffi::OsStrExt;

use tao::event_loop::EventLoopProxy;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CheckMenuItem, CheckMenuRadioItem, CreateMenu, CreatePopupMenu, DrawMenuBar,
    EnableMenuItem, HMENU, MF_BYCOMMAND, MF_CHECKED, MF_ENABLED, MF_GRAYED, MF_POPUP, MF_SEPARATOR,
    MF_STRING, MF_UNCHECKED, ModifyMenuW, WM_COMMAND,
};

use crate::UserEvent;

pub const OPEN: u16 = 101;
pub const RELOAD: u16 = 102;
pub const EXPLORER: u16 = 103;
pub const CLOSE: u16 = 104;
pub const FIND: u16 = 201;
pub const TOC: u16 = 202;
pub const DOCK_LEFT: u16 = 203;
pub const FLOAT: u16 = 204;
pub const DOCK_RIGHT: u16 = 205;
pub const ZOOM_IN: u16 = 206;
pub const ZOOM_OUT: u16 = 207;
pub const ZOOM_RESET: u16 = 208;
pub const SHORTCUTS: u16 = 301;
pub const ABOUT: u16 = 302;

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn item(menu: HMENU, id: u16, text: &str) {
    let text = wide(text);
    unsafe { AppendMenuW(menu, MF_STRING, id as usize, text.as_ptr()) };
}

fn separator(menu: HMENU) {
    unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null()) };
}

fn popup(bar: HMENU, text: &str) -> HMENU {
    let menu = unsafe { CreatePopupMenu() };
    let text = wide(text);
    unsafe { AppendMenuW(bar, MF_POPUP, menu as usize, text.as_ptr()) };
    menu
}

/// The menu bar. Shortcut keys are handled by the page; the text after the tab only shows them.
pub struct Menu {
    pub bar: HMENU,
    hwnd: HWND,
}

impl Menu {
    pub fn new() -> Self {
        let bar = unsafe { CreateMenu() };

        let file = popup(bar, "&File");
        item(file, OPEN, "&Open...\tCtrl+O");
        item(file, RELOAD, "&Reload\tF5");
        separator(file);
        item(file, EXPLORER, "Add to &Explorer Context Menu");
        separator(file);
        item(file, CLOSE, "&Close\tCtrl+W");

        let view = popup(bar, "&View");
        item(view, FIND, "&Find...\tCtrl+F");
        separator(view);
        item(view, TOC, "&Table of Contents\tCtrl+T");
        item(view, DOCK_LEFT, "Contents Docked &Left");
        item(view, FLOAT, "Contents &Floating");
        item(view, DOCK_RIGHT, "Contents Docked &Right");
        separator(view);
        item(view, ZOOM_IN, "Zoom &In\tCtrl++");
        item(view, ZOOM_OUT, "Zoom &Out\tCtrl+-");
        item(view, ZOOM_RESET, "&Actual Size\tCtrl+0");

        let help = popup(bar, "&Help");
        item(help, SHORTCUTS, "&Keyboard Shortcuts");
        separator(help);
        item(help, ABOUT, "&About GFM Viewer");

        Menu { bar, hwnd: std::ptr::null_mut() }
    }

    /// Starts forwarding menu commands from `hwnd` (the window the bar is attached to).
    pub fn attach(&mut self, hwnd: HWND, proxy: EventLoopProxy<UserEvent>) {
        self.hwnd = hwnd;
        let data = Box::into_raw(Box::new(proxy)) as usize; // lives as long as the window
        unsafe { SetWindowSubclass(hwnd, Some(subclass_proc), 1, data) };
    }

    pub fn set_checked(&self, id: u16, checked: bool) {
        let flag = if checked { MF_CHECKED } else { MF_UNCHECKED };
        unsafe { CheckMenuItem(self.bar, id as u32, MF_BYCOMMAND | flag) };
    }

    pub fn set_enabled(&self, id: u16, enabled: bool) {
        let flag = if enabled { MF_ENABLED } else { MF_GRAYED };
        unsafe { EnableMenuItem(self.bar, id as u32, MF_BYCOMMAND | flag) };
    }

    /// Shows a radio bullet on `id` among the contents panel placements.
    pub fn set_dock(&self, id: u16) {
        unsafe {
            CheckMenuRadioItem(self.bar, DOCK_LEFT as u32, DOCK_RIGHT as u32, id as u32, MF_BYCOMMAND)
        };
    }

    pub fn set_text(&self, id: u16, text: &str) {
        let text = wide(text);
        unsafe {
            ModifyMenuW(self.bar, id as u32, MF_BYCOMMAND | MF_STRING, id as usize, text.as_ptr());
            DrawMenuBar(self.hwnd);
        }
    }
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    // HIWORD(wParam) is 0 for menu commands (1 for accelerators, else a control notification).
    if msg == WM_COMMAND && (wparam >> 16) & 0xFFFF == 0 && lparam == 0 {
        let proxy = unsafe { &*(data as *const EventLoopProxy<UserEvent>) };
        let _ = proxy.send_event(UserEvent::Menu((wparam & 0xFFFF) as u16));
        return 0;
    }
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}
