//! Windows integration: Explorer context menu registration, file dialogs, opening
//! links with the default handler, and message boxes.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify, ShellExecuteW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MB_ICONERROR, MB_OK, MB_USERICON, MSGBOXPARAMSW, MessageBoxIndirectW, SW_SHOWNORMAL,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

pub const MARKDOWN_EXTENSIONS: &[&str] = &["md", "markdown", "mdown", "mkd", "mkdn", "mdwn", "mdtxt", "mdtext"];
const VERB: &str = "GFMViewer";
const MENU_TEXT: &str = "View with GFM Viewer";
const EXE_NAME: &str = "gfmviewer.exe";

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
}

pub fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| MARKDOWN_EXTENSIONS.iter().any(|m| m.eq_ignore_ascii_case(e)))
}

// ---- Explorer integration ------------------------------------------------------------------

fn exe_path() -> std::io::Result<PathBuf> {
    std::env::current_exe()
}

/// Adds "View with GFM Viewer" to the Explorer context menu of Markdown files and lists the
/// app under "Open with". Everything lives under HKCU, so no administrator rights are needed.
pub fn register() -> std::io::Result<()> {
    let exe = exe_path()?;
    let exe = exe.to_string_lossy();
    let command = format!("\"{exe}\" \"%1\"");
    let icon = format!("\"{exe}\",0");
    let classes = RegKey::predef(HKEY_CURRENT_USER).create_subkey("Software\\Classes")?.0;

    for ext in MARKDOWN_EXTENSIONS {
        let (verb, _) =
            classes.create_subkey(format!("SystemFileAssociations\\.{ext}\\shell\\{VERB}"))?;
        verb.set_value("", &MENU_TEXT)?;
        verb.set_value("Icon", &icon)?;
        let (cmd, _) = verb.create_subkey("command")?;
        cmd.set_value("", &command)?;
    }

    let (app, _) = classes.create_subkey(format!("Applications\\{EXE_NAME}"))?;
    app.set_value("FriendlyAppName", &"GFM Viewer")?;
    let (types, _) = app.create_subkey("SupportedTypes")?;
    for ext in MARKDOWN_EXTENSIONS {
        types.set_value(format!(".{ext}"), &"")?;
    }
    let (open, _) = app.create_subkey("shell\\open\\command")?;
    open.set_value("", &command)?;
    let (default_icon, _) = app.create_subkey("DefaultIcon")?;
    default_icon.set_value("", &icon)?;
    for ext in MARKDOWN_EXTENSIONS {
        let (with, _) = classes.create_subkey(format!(".{ext}\\OpenWithList\\{EXE_NAME}"))?;
        drop(with);
    }

    notify_assoc_changed();
    Ok(())
}

pub fn unregister() -> std::io::Result<()> {
    let classes = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(
        "Software\\Classes",
        winreg::enums::KEY_ALL_ACCESS,
    )?;
    let ignore_missing = |r: std::io::Result<()>| match r {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    };
    for ext in MARKDOWN_EXTENSIONS {
        ignore_missing(classes.delete_subkey_all(format!("SystemFileAssociations\\.{ext}\\shell\\{VERB}")))?;
        ignore_missing(classes.delete_subkey_all(format!(".{ext}\\OpenWithList\\{EXE_NAME}")))?;
    }
    ignore_missing(classes.delete_subkey_all(format!("Applications\\{EXE_NAME}")))?;
    notify_assoc_changed();
    Ok(())
}

/// True when the context menu entry exists and points at this executable.
pub fn is_registered() -> bool {
    let Ok(exe) = exe_path() else { return false };
    let key = format!("Software\\Classes\\SystemFileAssociations\\.md\\shell\\{VERB}\\command");
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(key)
        .and_then(|k| k.get_value::<String, _>(""))
        .is_ok_and(|cmd| cmd.to_lowercase().contains(&exe.to_string_lossy().to_lowercase()))
}

fn notify_assoc_changed() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };
}

// ---- Dialogs and shell actions ---------------------------------------------------------------

pub fn open_file_dialog(owner: HWND, initial_dir: Option<&Path>) -> Option<PathBuf> {
    let filter: Vec<u16> = "Markdown files\0*.md;*.markdown;*.mdown;*.mkd;*.mkdn;*.mdwn;*.mdtxt;*.mdtext\0Text files\0*.txt\0All files\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title = wide("Open Markdown file");
    let dir = initial_dir.map(|d| wide(d.as_os_str()));
    let mut buffer = vec![0u16; 32768];
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.nFilterIndex = 1;
    ofn.lpstrFile = buffer.as_mut_ptr();
    ofn.nMaxFile = buffer.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.lpstrInitialDir = dir.as_ref().map_or(std::ptr::null(), |d| d.as_ptr());
    ofn.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST;
    if unsafe { GetOpenFileNameW(&mut ofn) } == 0 {
        return None;
    }
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    Some(PathBuf::from(String::from_utf16_lossy(&buffer[..len])))
}

/// Opens a URL or file with its default handler.
pub fn shell_open(target: impl AsRef<OsStr>) {
    let op = wide("open");
    let file = wide(target);
    unsafe {
        ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
    }
}

/// Shows a file selected in a File Explorer window.
pub fn reveal_in_explorer(path: &Path) {
    let _ = std::process::Command::new("explorer.exe").arg("/select,").arg(path).spawn();
}

/// Shows a message. Errors get the standard error icon; everything else (About, Keyboard
/// Shortcuts, confirmations) gets the app's own icon, resource 1 in resources.rc.
pub fn message(owner: HWND, text: &str, error: bool) {
    let text = wide(text);
    let caption = wide("GFM Viewer");
    let mut params = MSGBOXPARAMSW {
        cbSize: std::mem::size_of::<MSGBOXPARAMSW>() as u32,
        hwndOwner: owner,
        hInstance: unsafe { GetModuleHandleW(std::ptr::null()) },
        lpszText: text.as_ptr(),
        lpszCaption: caption.as_ptr(),
        dwStyle: MB_OK | MB_ICONERROR,
        lpszIcon: std::ptr::null(),
        dwContextHelpId: 0,
        lpfnMsgBoxCallback: None,
        dwLanguageId: 0,
    };
    if !error {
        params.dwStyle = MB_OK | MB_USERICON;
        params.lpszIcon = 1 as *const u16; // MAKEINTRESOURCE(1)
    }
    unsafe { MessageBoxIndirectW(&params) };
}

/// Per-user folder for settings and the WebView2 cache.
pub fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("GFMViewer")
}
