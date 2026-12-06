#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! GFM Viewer: a standalone Windows viewer that renders GitHub Flavored Markdown the way
//! github.com does, refreshes when the file changes, and shows a floating table of contents.

mod assets;
mod menu;
mod render;
mod settings;
mod shell;

use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use notify::{RecursiveMode, Watcher};
use serde_json::Value;
use tao::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::platform::windows::{IconExtWindows, WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Icon, Theme, Window, WindowBuilder};
use wry::http::{Request, Response, StatusCode};
use wry::{DragDropEvent, NewWindowResponse, WebContext, WebView, WebViewBuilder};

use assets::ORIGIN;
use settings::{Rect, Settings};

#[derive(Debug)]
pub enum UserEvent {
    FileChanged,
    Menu(u16),
    Ipc(String),
    Dropped(PathBuf),
}

/// The document currently shown; shared with the custom protocol handler.
#[derive(Default)]
struct Doc {
    path: Option<PathBuf>,
    /// Folder that "/" maps to: the enclosing git repository, else the drive root. Like
    /// github.com, absolute links and images resolve against the repository root.
    root: PathBuf,
    /// URL path of the document page, e.g. "/docs/guide.md".
    url_path: String,
    /// HTML last sent to the page, so unchanged saves do not cause a refresh.
    last_html: Option<String>,
}

type SharedDoc = Arc<Mutex<Doc>>;

// ---- Paths and URLs -----------------------------------------------------------------------

fn find_root(dir: &Path) -> PathBuf {
    dir.ancestors()
        .find(|a| a.join(".git").exists())
        .or_else(|| dir.ancestors().last())
        .unwrap_or(dir)
        .to_path_buf()
}

fn encode_path(rel: &Path) -> String {
    let mut out = String::new();
    for part in rel.components() {
        if let Component::Normal(seg) = part {
            out.push('/');
            for b in seg.to_string_lossy().bytes() {
                if b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=@".contains(&b) {
                    out.push(b as char);
                } else {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
        }
    }
    if out.is_empty() { "/".into() } else { out }
}

fn percent_decode(s: &str) -> String {
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Maps a decoded URL path onto the file system below `root`, refusing to climb above it.
fn url_to_file(root: &Path, url_path: &str) -> Option<PathBuf> {
    let mut path = root.to_path_buf();
    for seg in url_path.split('/') {
        match seg {
            "" | "." => {}
            ".." => return None,
            s if s.contains(['\\', ':']) => return None,
            s => path.push(s),
        }
    }
    Some(path)
}

fn mime_for(path: &Path) -> &'static str {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "css" => "text/css",
        "txt" | "md" | "markdown" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

// ---- Custom protocol -------------------------------------------------------------------------

fn respond(status: StatusCode, mime: &str, body: Cow<'static, [u8]>) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .header("Content-Security-Policy", assets::CSP)
        .header("Cache-Control", "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .body(body)
        .unwrap()
}

fn not_found() -> Response<Cow<'static, [u8]>> {
    respond(StatusCode::NOT_FOUND, "text/plain", Cow::Borrowed(b"Not found"))
}

fn render_document(path: &Path) -> (String, String) {
    match std::fs::read(path) {
        Ok(bytes) => (render::markdown(&render::decode(&bytes)), String::new()),
        Err(e) => (String::new(), format!("Unable to read {}: {e}", path.display())),
    }
}

fn handle_request(doc: &SharedDoc, request: &Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let path = percent_decode(request.uri().path());
    if let Some(name) = path.strip_prefix(assets::PREFIX) {
        if name == "welcome.html" {
            let html = assets::welcome(shell::is_registered());
            return respond(StatusCode::OK, "text/html; charset=utf-8", Cow::Owned(html.into_bytes()));
        }
        return match assets::get(name) {
            Some((body, mime)) => respond(StatusCode::OK, mime, body),
            None => not_found(),
        };
    }

    let mut doc = doc.lock().unwrap();
    if let Some(doc_path) = doc.path.clone()
        && path == doc.url_path {
            let (html, status) = render_document(&doc_path);
            let title = doc_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let page = assets::page(&title, &html, &status, true);
            doc.last_html = Some(html);
            return respond(StatusCode::OK, "text/html; charset=utf-8", Cow::Owned(page.into_bytes()));
        }
    let Some(file) = url_to_file(&doc.root, &path) else { return not_found() };
    drop(doc);
    match std::fs::read(&file) {
        Ok(bytes) => respond(StatusCode::OK, mime_for(&file), Cow::Owned(bytes)),
        Err(_) => not_found(),
    }
}

// ---- Application ------------------------------------------------------------------------------

struct App {
    proxy: EventLoopProxy<UserEvent>,
    doc: SharedDoc,
    main_window: Window,
    main_view: WebView,
    watcher: Option<notify::RecommendedWatcher>,
    reload_at: Option<Instant>,
    read_retries: u32,
    settings: Settings,
    menu: menu::Menu,
}

/// Zoom steps, as in Edge and Chrome.
const ZOOM_LEVELS: &[f64] = &[0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0];

impl App {
    fn hwnd(&self) -> windows_sys::Win32::Foundation::HWND {
        self.main_window.hwnd() as _
    }

    fn doc_path(&self) -> Option<PathBuf> {
        self.doc.lock().unwrap().path.clone()
    }

    fn set_title(&self) {
        let title = match self.doc_path() {
            Some(p) => format!(
                "{} - GFM Viewer",
                p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
            ),
            None => "GFM Viewer".into(),
        };
        self.main_window.set_title(&title);
    }

    fn open_document(&mut self, path: PathBuf, hash: &str) {
        let path = std::path::absolute(&path).unwrap_or(path);
        if !path.is_file() {
            shell::message(self.hwnd(), &format!("File not found:\n{}", path.display()), true);
            return;
        }
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let root = find_root(&dir);
        let url_path = encode_path(path.strip_prefix(&root).unwrap_or(&path));
        {
            let mut doc = self.doc.lock().unwrap();
            doc.path = Some(path.clone());
            doc.root = root;
            doc.url_path = url_path.clone();
            doc.last_html = None;
        }
        self.settings.last_dir = Some(dir.clone());
        self.watch(&path);
        let fragment = if hash.is_empty() { String::new() } else { format!("#{hash}") };
        let _ = self.main_view.load_url(&format!("{ORIGIN}{url_path}{fragment}"));
        self.set_title();
    }

    fn show_welcome(&mut self) {
        let _ = self.main_view.load_url(&format!("{ORIGIN}{}welcome.html", assets::PREFIX));
    }

    /// Watches the document's folder (editors often save by writing a temp file and renaming
    /// it over the original, which a watch on the file itself would miss).
    fn watch(&mut self, path: &Path) {
        self.watcher = None;
        let Some(dir) = path.parent() else { return };
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_lowercase()) else { return };
        let proxy = self.proxy.clone();
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(event) = res {
                if event.kind.is_access() {
                    return;
                }
                let hit = event.paths.iter().any(|p| {
                    p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase() == name)
                });
                if hit {
                    let _ = proxy.send_event(UserEvent::FileChanged);
                }
            }
        });
        if let Ok(mut w) = watcher
            && w.watch(dir, RecursiveMode::NonRecursive).is_ok() {
                self.watcher = Some(w);
            }
    }

    /// Re-reads the file and swaps the new content into the page without reloading it.
    fn refresh(&mut self, force: bool) {
        let Some(path) = self.doc_path() else {
            self.show_welcome();
            return;
        };
        match std::fs::read(&path) {
            Ok(bytes) => {
                self.read_retries = 0;
                let html = render::markdown(&render::decode(&bytes));
                let mut doc = self.doc.lock().unwrap();
                if !force && doc.last_html.as_deref() == Some(html.as_str()) {
                    return;
                }
                let script = format!("window.__gfmv && __gfmv.update({});", Value::String(html.clone()));
                doc.last_html = Some(html);
                drop(doc);
                let _ = self.main_view.evaluate_script(&script);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let msg = "The file was deleted or renamed. The view will update if it comes back.";
                let _ = self
                    .main_view
                    .evaluate_script(&format!("window.__gfmv && __gfmv.status({});", Value::from(msg)));
            }
            Err(_) if self.read_retries < 20 => {
                // Probably still locked by the editor that is saving it: try again shortly.
                self.read_retries += 1;
                self.reload_at = Some(Instant::now() + Duration::from_millis(250));
            }
            Err(e) => {
                self.read_retries = 0;
                let msg = format!("Unable to read the file: {e}");
                let _ = self
                    .main_view
                    .evaluate_script(&format!("window.__gfmv && __gfmv.status({});", Value::from(msg)));
            }
        }
    }

    fn open_dialog(&mut self) {
        let start = self
            .doc_path()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .or_else(|| self.settings.last_dir.clone());
        if let Some(path) = shell::open_file_dialog(self.hwnd(), start.as_deref()) {
            self.open_document(path, "");
        }
    }

    /// A relative link was clicked in the document.
    fn open_link(&mut self, url_path: &str, hash: &str) {
        let root = self.doc.lock().unwrap().root.clone();
        let Some(target) = url_to_file(&root, url_path) else { return };
        if target.is_dir() {
            let readme = std::fs::read_dir(&target).ok().and_then(|entries| {
                entries.flatten().map(|e| e.path()).find(|p| {
                    p.is_file()
                        && p.file_stem().is_some_and(|s| s.eq_ignore_ascii_case("readme"))
                        && shell::is_markdown(p)
                })
            });
            match readme {
                Some(readme) => self.open_document(readme, hash),
                None => shell::shell_open(&target),
            }
        } else if target.is_file() && shell::is_markdown(&target) {
            self.open_document(target, hash);
        } else if target.is_file() {
            // Hand documents and media to their default app, but never run programs or
            // scripts from a link: show those in Explorer instead.
            const SAFE: &[&str] = &[
                "png", "jpg", "jpeg", "gif", "svg", "webp", "bmp", "avif", "pdf", "txt", "log", "csv",
                "json", "xml", "yaml", "yml", "toml", "html", "htm", "mp4", "webm", "mp3", "wav",
            ];
            let ext = target.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
            if SAFE.contains(&ext.as_str()) {
                shell::shell_open(&target);
            } else {
                shell::reveal_in_explorer(&target);
            }
        } else {
            shell::message(self.hwnd(), &format!("Link target not found:\n{}", target.display()), true);
        }
    }

    fn handle_ipc(&mut self, body: &str, control_flow: &mut ControlFlow) {
        let Ok(msg) = serde_json::from_str::<Value>(body) else { return };
        let cmd = msg["cmd"].as_str().unwrap_or("");
        match cmd {
            "open-link" => {
                let path = msg["path"].as_str().unwrap_or("").to_owned();
                let hash = msg["hash"].as_str().unwrap_or("").to_owned();
                self.open_link(&path, &hash);
            }
            "open-external" => {
                if let Some(url) = msg["url"].as_str() {
                    let lower = url.to_ascii_lowercase();
                    if ["http://", "https://", "mailto:"].iter().any(|p| lower.starts_with(p)) {
                        shell::shell_open(url);
                    }
                }
            }
            "open-dialog" => self.open_dialog(),
            "reload" => self.refresh(true),
            "close" => *control_flow = ControlFlow::Exit,
            "register" | "unregister" => self.registration(cmd == "register"),
            "toc-state" => self.toc_state(&msg),
            "zoom" => self.zoom_step(msg["step"].as_i64().unwrap_or(0) as i32),
            "menu-key" => self.menu_key(msg["key"].as_str().unwrap_or("")),
            _ => {}
        }
    }

    fn handle_menu(&mut self, id: u16, control_flow: &mut ControlFlow) {
        match id {
            menu::OPEN => self.open_dialog(),
            menu::RELOAD => self.refresh(true),
            menu::EXPLORER => {
                let cmd = if shell::is_registered() { "unregister" } else { "register" };
                self.registration(cmd == "register");
            }
            menu::CLOSE => *control_flow = ControlFlow::Exit,
            menu::FIND => self.find(),
            menu::TOC => self.page_toc("toggle"),
            menu::DOCK_LEFT => self.page_toc("left"),
            menu::FLOAT => self.page_toc("float"),
            menu::DOCK_RIGHT => self.page_toc("right"),
            menu::ZOOM_IN => self.zoom_step(1),
            menu::ZOOM_OUT => self.zoom_step(-1),
            menu::ZOOM_RESET => self.zoom_step(0),
            menu::SHORTCUTS => shell::message(self.hwnd(), assets::SHORTCUTS_TEXT, false),
            menu::ABOUT => shell::message(
                self.hwnd(),
                &format!(
                    "GFM Viewer {}\n\nViews GitHub Flavored Markdown the way github.com renders it.\n\n\
                     Rendering: comrak. Styles: github-markdown-css. Highlighting: highlight.js.\n\
                     Diagrams: Mermaid. Math: MathJax. Display: Microsoft Edge WebView2.",
                    env!("CARGO_PKG_VERSION")
                ),
                false,
            ),
            _ => {}
        }
    }

    fn page_toc(&self, action: &str) {
        let _ = self.main_view.evaluate_script(&format!("window.__gfmv && __gfmv.toc({action:?});"));
    }

    /// Opens WebView2's built-in find bar, which is bound to Ctrl+F inside the page.
    /// Opens the menu bar for an Alt access key (or F10/a lone Alt when `key` is empty).
    /// WebView2 keeps keyboard focus, so the page forwards these keys here.
    fn menu_key(&self, key: &str) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, SC_KEYMENU, WM_SYSCOMMAND};
        let ch = key.chars().next().map_or(0, |c| c as isize);
        unsafe { PostMessageW(self.hwnd(), WM_SYSCOMMAND, SC_KEYMENU as usize, ch) };
    }

    fn find(&self) {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_CONTROL,
        };
        let _ = self.main_view.focus();
        let key = |vk: u16, up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { 0 }, time: 0, dwExtraInfo: 0 },
            },
        };
        let inputs = [key(VK_CONTROL, false), key(b'F' as u16, false), key(b'F' as u16, true), key(VK_CONTROL, true)];
        unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
    }

    /// `direction`: 1 zooms in, -1 zooms out, 0 resets to 100%.
    fn zoom_step(&mut self, direction: i32) {
        let current = self.settings.zoom;
        let next = match direction {
            0 => 1.0,
            d if d > 0 => ZOOM_LEVELS.iter().copied().find(|&z| z > current + 0.001).unwrap_or(current),
            _ => ZOOM_LEVELS.iter().rev().copied().find(|&z| z < current - 0.001).unwrap_or(current),
        };
        self.set_zoom(next);
    }

    fn set_zoom(&mut self, zoom: f64) {
        self.settings.zoom = zoom;
        let _ = self.main_view.zoom(zoom);
        self.menu.set_text(menu::ZOOM_RESET, &format!("&Actual Size ({:.0}%)\tCtrl+0", zoom * 100.0));
    }

    fn registration(&mut self, register: bool) {
        let result = if register { shell::register() } else { shell::unregister() };
        match result {
            Ok(()) if register => shell::message(
                self.hwnd(),
                "\"View with GFM Viewer\" was added to the File Explorer context menu for Markdown files.\n\n\
                 On Windows 11 it is under \"Show more options\". GFM Viewer is also listed under \"Open with\".",
                false,
            ),
            Ok(()) => shell::message(self.hwnd(), "GFM Viewer was removed from the File Explorer menus.", false),
            Err(e) => shell::message(self.hwnd(), &format!("Unable to update the registry: {e}"), true),
        }
        self.update_explorer_item();
        if self.doc_path().is_none() {
            self.show_welcome();
        }
    }

    fn update_explorer_item(&self) {
        let text = if shell::is_registered() {
            "Remove from &Explorer Context Menu"
        } else {
            "Add to &Explorer Context Menu"
        };
        self.menu.set_text(menu::EXPLORER, text);
    }

    /// Mirrors the page's contents panel state in the View menu.
    fn toc_state(&self, msg: &Value) {
        let available = msg["available"].as_bool().unwrap_or(false);
        for id in [menu::TOC, menu::DOCK_LEFT, menu::FLOAT, menu::DOCK_RIGHT] {
            self.menu.set_enabled(id, available);
        }
        self.menu.set_checked(menu::TOC, available && msg["visible"].as_bool().unwrap_or(false));
        let id = match msg["mode"].as_str() {
            Some("left") => menu::DOCK_LEFT,
            Some("float") => menu::FLOAT,
            _ => menu::DOCK_RIGHT,
        };
        self.menu.set_dock(id);
    }

    fn save_settings(&mut self) {
        self.settings.maximized = self.main_window.is_maximized();
        if !self.settings.maximized && !self.main_window.is_minimized()
            && let Some(r) = window_rect(&self.main_window) {
                self.settings.main = Some(r);
            }
        self.settings.save();
    }
}

fn window_rect(window: &Window) -> Option<Rect> {
    let pos = window.outer_position().ok()?;
    let size = window.outer_size();
    Some(Rect { x: pos.x, y: pos.y, w: size.width, h: size.height })
}

/// Only reuse a saved position if it is still visible on one of the connected monitors.
fn on_screen(target: &EventLoopWindowTarget<UserEvent>, r: &Rect) -> bool {
    target.available_monitors().any(|m| {
        let (p, s) = (m.position(), m.size());
        r.x + 40 < p.x + s.width as i32 && r.x + r.w as i32 - 40 > p.x && r.y >= p.y - 8 && r.y + 40 < p.y + s.height as i32
    })
}

fn build_webview(
    context: &mut WebContext,
    window: &Window,
    doc: &SharedDoc,
    proxy: &EventLoopProxy<UserEvent>,
    url: String,
) -> wry::Result<WebView> {
    let protocol_doc = doc.clone();
    let ipc_proxy = proxy.clone();
    let drop_proxy = proxy.clone();
    let dark = window.theme() == Theme::Dark;
    let mut builder = WebViewBuilder::new_with_web_context(context)
        .with_url(url)
        .with_background_color(if dark { (13, 17, 23, 255) } else { (255, 255, 255, 255) })
        .with_devtools(cfg!(debug_assertions))
        .with_hotkeys_zoom(false) // zoom keys go through the page so the menu stays in step
        .with_custom_protocol("app".into(), move |_id, request| handle_request(&protocol_doc, &request))
        .with_ipc_handler(move |request: Request<String>| {
            let _ = ipc_proxy.send_event(UserEvent::Ipc(request.body().clone()));
        })
        .with_navigation_handler(|url| url.starts_with("http://app.localhost/"))
        .with_new_window_req_handler(|url, _features| {
            let lower = url.to_ascii_lowercase();
            if lower.starts_with("https://") || (lower.starts_with("http://") && !lower.starts_with("http://app.localhost")) {
                shell::shell_open(&url);
            }
            NewWindowResponse::Deny
        });
    builder = builder.with_drag_drop_handler(move |event| {
        if let DragDropEvent::Drop { paths, .. } = event
            && let Some(p) = paths.into_iter().next() {
                let _ = drop_proxy.send_event(UserEvent::Dropped(p));
            }
        true
    });
    builder.build(window)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--register" | "/register") => {
            match shell::register() {
                Ok(()) => shell::message(std::ptr::null_mut(), "GFM Viewer was added to the File Explorer context menu.", false),
                Err(e) => shell::message(std::ptr::null_mut(), &format!("Registration failed: {e}"), true),
            }
            return;
        }
        Some("--unregister" | "/unregister") => {
            match shell::unregister() {
                Ok(()) => shell::message(std::ptr::null_mut(), "GFM Viewer was removed from the File Explorer menus.", false),
                Err(e) => shell::message(std::ptr::null_mut(), &format!("Unregistration failed: {e}"), true),
            }
            return;
        }
        _ => {}
    }
    let initial = args.iter().find(|a| !a.starts_with("--")).map(PathBuf::from);

    let settings = Settings::load();
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let icon = Icon::from_resource(1, None).ok();

    // Main window.
    let mut main_menu = menu::Menu::new();
    let mut main_builder = WebViewWindow::main(&settings, icon.clone()).with_menu(main_menu.bar as isize);
    if let Some(r) = settings.main.filter(|r| on_screen(&event_loop, r)) {
        main_builder = main_builder
            .with_position(PhysicalPosition::new(r.x, r.y))
            .with_inner_size(PhysicalSize::new(r.w, r.h));
    }
    let main_window = main_builder.build(&event_loop).expect("create main window");
    main_menu.attach(main_window.hwnd() as _, proxy.clone());
    // Outer size was saved; correct for the frame so the window does not grow each launch.
    if let Some(r) = settings.main.filter(|r| on_screen(&event_loop, r)) {
        let outer = main_window.outer_size();
        let inner = main_window.inner_size();
        let (fw, fh) = (outer.width.saturating_sub(inner.width), outer.height.saturating_sub(inner.height));
        main_window.set_inner_size(PhysicalSize::new(r.w.saturating_sub(fw), r.h.saturating_sub(fh)));
    }

    let doc: SharedDoc = Arc::new(Mutex::new(Doc::default()));
    let mut context = WebContext::new(Some(shell::data_dir().join("WebView2")));
    let welcome = format!("{ORIGIN}{}welcome.html", assets::PREFIX);
    let main_view = match build_webview(&mut context, &main_window, &doc, &proxy, welcome) {
        Ok(v) => v,
        Err(e) => {
            shell::message(
                main_window.hwnd() as _,
                &format!(
                    "GFM Viewer needs the Microsoft Edge WebView2 Runtime, which could not be started:\n{e}\n\n\
                     It is included with Windows 10 and 11. If it was removed, install it from\n\
                     https://developer.microsoft.com/microsoft-edge/webview2/"
                ),
                true,
            );
            return;
        }
    };
    let mut app = App {
        proxy: proxy.clone(),
        doc,
        main_window,
        main_view,
        watcher: None,
        reload_at: None,
        read_retries: 0,
        settings,
        menu: main_menu,
    };
    app.update_explorer_item();
    app.toc_state(&Value::Null);
    let zoom = app.settings.zoom;
    app.set_zoom(zoom);
    if let Some(path) = initial {
        app.open_document(path, "");
    }

    event_loop.run(move |event, _target, control_flow| {
        // Keep the WebContext alive for the lifetime of the event loop.
        let _ = &context;
        *control_flow = ControlFlow::Wait;

        match event {
            Event::NewEvents(StartCause::Init) => {}
            Event::UserEvent(UserEvent::FileChanged) => {
                // Debounce: editors often write a file in several steps.
                app.reload_at = Some(Instant::now() + Duration::from_millis(150));
            }
            Event::UserEvent(UserEvent::Ipc(body)) => app.handle_ipc(&body, control_flow),
            Event::UserEvent(UserEvent::Menu(id)) => app.handle_menu(id, control_flow),
            Event::UserEvent(UserEvent::Dropped(path)) => {
                if path.is_file() {
                    app.open_document(path, "");
                }
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                *control_flow = ControlFlow::Exit;
            }
            Event::LoopDestroyed => app.save_settings(),
            _ => {}
        }

        if *control_flow == ControlFlow::Exit {
            return;
        }
        if let Some(at) = app.reload_at
            && Instant::now() >= at {
                app.reload_at = None;
                app.refresh(false);
            }
        if let Some(at) = app.reload_at {
            *control_flow = ControlFlow::WaitUntil(at);
        }
    });
}

/// Builder for the main window, kept separate so the defaults are easy to find.
struct WebViewWindow;

impl WebViewWindow {
    fn main(settings: &Settings, icon: Option<Icon>) -> WindowBuilder {
        WindowBuilder::new()
            .with_title("GFM Viewer")
            .with_window_icon(icon.clone())
            .with_taskbar_icon(icon)
            .with_inner_size(LogicalSize::new(1060.0, 860.0))
            .with_min_inner_size(LogicalSize::new(360.0, 240.0))
            .with_maximized(settings.maximized)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_round_trip() {
        let rel = Path::new("docs\\My Guide #1.md");
        let url = encode_path(rel);
        assert_eq!(url, "/docs/My%20Guide%20%231.md");
        assert_eq!(percent_decode(&url), "/docs/My Guide #1.md");
        let file = url_to_file(Path::new("C:\\repo"), &percent_decode(&url)).unwrap();
        assert_eq!(file, Path::new("C:\\repo\\docs\\My Guide #1.md"));
        assert!(url_to_file(Path::new("C:\\repo"), "/../x").is_none());
        assert!(url_to_file(Path::new("C:\\repo"), "/C:/x").is_none());
    }
}
