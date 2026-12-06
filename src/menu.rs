//! The File, View and Help menus. The menu row itself is drawn by a web page (so it follows
//! the light or dark theme), and each menu opens as a native popup under its label. While a
//! popup is open, Left and Right or moving the mouse to another label switches menus, the way
//! a classic menu bar does. Commands arrive as WM_COMMAND on the main window.

use std::cell::RefCell;
use std::os::windows::ffi::OsStrExt;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_LEFT, VK_RIGHT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CallNextHookEx, CheckMenuItem, CheckMenuRadioItem, CreateMenu, CreatePopupMenu,
    EnableMenuItem, EndMenu, GetSubMenu, HMENU, MF_BYCOMMAND, MF_CHECKED, MF_ENABLED, MF_GRAYED,
    MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, MSGF_MENU, ModifyMenuW, PostMessageW,
    SetForegroundWindow, SetWindowsHookExW, TPM_LEFTALIGN, TPM_TOPALIGN, TPM_VERTICAL, TPMPARAMS,
    TrackPopupMenuEx, UnhookWindowsHookEx, WH_MSGFILTER, WM_KEYDOWN, WM_LBUTTONDOWN, WM_MOUSEMOVE,
};

pub const OPEN: u16 = 101;
pub const RELOAD: u16 = 102;
pub const EXPLORER: u16 = 103;
pub const CLOSE: u16 = 104;
pub const EXIT: u16 = 105;
pub const PRINT: u16 = 106;
pub const FIND: u16 = 201;
pub const TOC: u16 = 202;
pub const DOCK_LEFT: u16 = 203;
pub const FLOAT: u16 = 204;
pub const DOCK_RIGHT: u16 = 205;
pub const ZOOM_IN: u16 = 206;
pub const ZOOM_OUT: u16 = 207;
pub const ZOOM_RESET: u16 = 208;
pub const NEXT_TAB: u16 = 209;
pub const PREV_TAB: u16 = 210;
pub const SHORTCUTS: u16 = 301;
pub const ABOUT: u16 = 302;

/// Menu labels, in order, with their access keys.
pub const TITLES: &[(&str, char)] = &[("File", 'f'), ("View", 'v'), ("Help", 'h')];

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

/// The menus. Shortcut keys are handled by the pages; the text after the tab only shows them.
pub struct Menu {
    /// Holds the popups so items can be found by command id; never attached to the window.
    bar: HMENU,
}

/// State shared with the message hook while a popup is open.
struct Tracking {
    /// Screen rectangles of the labels.
    labels: Vec<RECT>,
    current: usize,
    next: Option<usize>,
}

thread_local! {
    static TRACKING: RefCell<Option<Tracking>> = const { RefCell::new(None) };
}

fn contains(r: &RECT, pt: POINT) -> bool {
    pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == MSGF_MENU as i32 {
        let msg = unsafe { &*(lparam as *const MSG) };
        let handled = TRACKING.with_borrow_mut(|t| {
            let Some(t) = t.as_mut() else { return false };
            let n = t.labels.len();
            match msg.message {
                WM_KEYDOWN if msg.wParam == VK_LEFT as usize || msg.wParam == VK_RIGHT as usize => {
                    let step = if msg.wParam == VK_LEFT as usize { n - 1 } else { 1 };
                    t.next = Some((t.current + step) % n);
                    true
                }
                WM_MOUSEMOVE => match t.labels.iter().position(|r| contains(r, msg.pt)) {
                    Some(i) if i != t.current => {
                        t.next = Some(i);
                        true
                    }
                    _ => false,
                },
                // A click on the open menu's own label closes it.
                WM_LBUTTONDOWN if contains(&t.labels[t.current], msg.pt) => true,
                _ => false,
            }
        });
        if handled {
            unsafe { EndMenu() };
            return 1;
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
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
        item(file, PRINT, "&Print...\tCtrl+P");
        separator(file);
        item(file, CLOSE, "&Close Tab\tCtrl+W");
        item(file, EXIT, "E&xit\tAlt+F4");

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
        separator(view);
        item(view, NEXT_TAB, "&Next Tab\tCtrl+Tab");
        item(view, PREV_TAB, "&Previous Tab\tCtrl+Shift+Tab");

        let help = popup(bar, "&Help");
        item(help, SHORTCUTS, "&Keyboard Shortcuts");
        separator(help);
        item(help, ABOUT, "&About GFM Viewer");

        Menu { bar }
    }

    /// Shows menu `index` under its label and runs it until it closes, moving to other menus
    /// as the user asks. `labels` are the labels' screen rectangles; `highlight` is told which
    /// label to show as open (None when done). Chosen commands are posted to `hwnd`.
    pub fn track(&self, hwnd: HWND, mut index: usize, labels: Vec<RECT>, keyboard: bool, highlight: impl Fn(Option<usize>)) {
        if labels.len() != TITLES.len() || index >= labels.len() {
            return;
        }
        let mut keyboard = keyboard;
        TRACKING.with_borrow_mut(|t| *t = Some(Tracking { labels: labels.clone(), current: index, next: None }));
        unsafe { SetForegroundWindow(hwnd) };
        loop {
            TRACKING.with_borrow_mut(|t| {
                if let Some(t) = t.as_mut() {
                    t.current = index;
                    t.next = None;
                }
            });
            highlight(Some(index));
            let r = labels[index];
            let params = TPMPARAMS { cbSize: std::mem::size_of::<TPMPARAMS>() as u32, rcExclude: r };
            if keyboard {
                // Select the first item, as a menu bar does when opened from the keyboard.
                unsafe { PostMessageW(hwnd, WM_KEYDOWN, VK_DOWN as usize, 0) };
            }
            unsafe {
                let hook = SetWindowsHookExW(WH_MSGFILTER, Some(hook_proc), std::ptr::null_mut(), GetCurrentThreadId());
                TrackPopupMenuEx(
                    GetSubMenu(self.bar, index as i32),
                    TPM_LEFTALIGN | TPM_TOPALIGN | TPM_VERTICAL,
                    r.left,
                    r.bottom,
                    hwnd,
                    &params,
                );
                UnhookWindowsHookEx(hook);
            }
            let next = TRACKING.with_borrow(|t| t.as_ref().and_then(|t| t.next));
            match next {
                Some(n) => {
                    // Keep the keyboard style if the user switched with the arrow keys.
                    keyboard = keyboard && n != index;
                    index = n;
                }
                None => break,
            }
        }
        TRACKING.with_borrow_mut(|t| *t = None);
        highlight(None);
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
        unsafe { ModifyMenuW(self.bar, id as u32, MF_BYCOMMAND | MF_STRING, id as usize, text.as_ptr()) };
    }
}
