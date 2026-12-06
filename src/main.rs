#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! ViewMark: a standalone Windows viewer that renders GitHub Flavored Markdown the way
//! github.com does, refreshes when the file changes, and shows a table of contents. Documents
//! open in tabs drawn in the title bar, in the style of Windows 11 Notepad.

mod assets;
mod frame;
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
    /// The file shown in the tab with this id changed on disk.
    FileChanged(u32),
    Menu(u16),
    Ipc(Source, String),
    /// Files dropped on the window or sent by another instance.
    OpenFiles(Vec<PathBuf>),
    /// The window became active (true) or inactive.
    Activated(bool),
    /// The title bar colors may have changed.
    FrameChanged,
}

/// Which page an IPC message came from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Source {
    Tab(u32),
    Tabs,
    MenuBar,
}

/// The document shown in a tab; shared with that tab's custom protocol handler.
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

/// One open document (or the welcome page) and its web view.
struct Tab {
    id: u32,
    view: WebView,
    doc: SharedDoc,
    watcher: Option<notify::RecommendedWatcher>,
    reload_at: Option<Instant>,
    read_retries: u32,
    /// Last contents panel state reported by the page, mirrored in the View menu.
    toc: Value,
}

impl Tab {
    fn path(&self) -> Option<PathBuf> {
        self.doc.lock().unwrap().path.clone()
    }

    fn title(&self) -> String {
        match self.path() {
            Some(p) => p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            None => "Welcome".into(),
        }
    }

    fn status(&self, msg: &str) {
        let _ = self.view.evaluate_script(&format!("window.__viewmark && __viewmark.status({});", Value::from(msg)));
    }
}

/// Where `open_document` puts a file.
#[derive(Clone, Copy, PartialEq)]
enum Target {
    /// The current tab (following a link).
    Current,
    /// A new tab, unless the file is already open or the current tab is the welcome page.
    Auto,
    /// A new tab unless the file is already open (ctrl-click or middle-click on a link).
    NewTab,
}

/// Height of the tab strip and of the menu row (with its bottom line) in logical pixels,
/// as in Windows 11 Notepad.
const TITLE_HEIGHT: f64 = 41.0;
const MENU_HEIGHT: f64 = 33.0;

struct App {
    proxy: EventLoopProxy<UserEvent>,
    window: Window,
    context: WebContext,
    tabs: Vec<Tab>,
    active: usize,
    next_id: u32,
    tabs_view: WebView,
    menu_view: WebView,
    menu: menu::Menu,
    /// Menu label rectangles in CSS pixels of the menu row page.
    menu_labels: Vec<[f64; 4]>,
    /// Top of the menu row and of the documents, in client pixels.
    menu_top: i32,
    doc_top: i32,
    window_active: bool,
    settings: Settings,
}

/// Zoom steps, as in Edge and Chrome.
const ZOOM_LEVELS: &[f64] = &[0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0];

fn bounds(x: i32, y: i32, w: i32, h: i32) -> wry::Rect {
    wry::Rect {
        position: wry::dpi::PhysicalPosition::new(x, y).into(),
        size: wry::dpi::PhysicalSize::new(w.max(0) as u32, h.max(0) as u32).into(),
    }
}

fn welcome_url() -> String {
    format!("{ORIGIN}{}welcome.html", assets::PREFIX)
}

fn background(theme: Theme) -> (u8, u8, u8, u8) {
    if theme == Theme::Dark { (13, 17, 23, 255) } else { (255, 255, 255, 255) }
}

impl App {
    fn hwnd(&self) -> windows_sys::Win32::Foundation::HWND {
        self.window.hwnd() as _
    }

    fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    fn index_of(&self, id: u32) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    // ---- Layout -------------------------------------------------------------------------------

    /// Places the tab strip, the menu row and the documents. The tab strip stops short of the
    /// caption buttons and leaves the top edge free for resizing.
    fn layout(&mut self) {
        let hwnd = self.hwnd();
        let size = self.window.inner_size();
        let (w, h) = (size.width as i32, size.height as i32);
        let scale = self.window.scale_factor();
        let buttons = frame::caption_buttons(hwnd);
        let hidden = frame::hidden_top(hwnd);
        let title_h = (hidden + (TITLE_HEIGHT * scale).round() as i32).max(buttons.map_or(0, |b| b.bottom));
        let tabs_right = buttons.map_or(w - (140.0 * scale) as i32, |b| b.left);
        let menu_h = (MENU_HEIGHT * scale).round() as i32;
        frame::TITLE_HEIGHT.store(title_h, std::sync::atomic::Ordering::Relaxed);
        self.menu_top = title_h;
        self.doc_top = title_h + menu_h;
        let _ = self.tabs_view.set_bounds(bounds(0, hidden, tabs_right, title_h - hidden));
        let _ = self.menu_view.set_bounds(bounds(0, title_h, w, menu_h));
        let _ = self
            .menu_view
            .evaluate_script(&format!("window.__chrome && __chrome.setHeight({});", menu_h as f64 / scale));
        for tab in &self.tabs {
            let _ = tab.view.set_bounds(bounds(0, self.doc_top, w, h - self.doc_top));
        }
        self.update_frame();
    }

    /// Tells the tab strip whether the window is active (inactive tabs are dimmed) and how
    /// tall the top resize band is.
    fn update_frame(&self) {
        let grip = frame::top_inset(self.hwnd()) as f64 / self.window.scale_factor();
        let state = serde_json::json!({ "active": self.window_active, "grip": grip });
        let _ = self.tabs_view.evaluate_script(&format!("window.__chrome && __chrome.setFrame({state});"));
    }

    fn doc_bounds(&self) -> wry::Rect {
        let size = self.window.inner_size();
        bounds(0, self.doc_top, size.width as i32, size.height as i32 - self.doc_top)
    }

    // ---- Tabs -----------------------------------------------------------------------------------

    fn new_tab(&mut self, url: String) -> Option<usize> {
        let id = self.next_id;
        self.next_id += 1;
        let doc: SharedDoc = Arc::new(Mutex::new(Doc::default()));
        let theme = self.window.theme();
        let doc_bounds = self.doc_bounds();
        let view = build_webview(&mut self.context, &doc, &self.proxy, Source::Tab(id), url)
            .with_bounds(doc_bounds)
            .with_visible(false)
            .with_background_color(background(theme))
            .build_as_child(&self.window);
        let view = match view {
            Ok(v) => v,
            Err(e) => {
                shell::message(self.hwnd(), &format!("Unable to open a new tab: {e}"), true);
                return None;
            }
        };
        let _ = view.zoom(self.settings.zoom);
        // New tabs go to the right of the current one, as in Notepad.
        let at = if self.tabs.is_empty() { 0 } else { self.active + 1 };
        self.tabs.insert(at, Tab { id, view, doc, watcher: None, reload_at: None, read_retries: 0, toc: Value::Null });
        if at <= self.active && self.tabs.len() > 1 {
            self.active += 1;
        }
        Some(at)
    }

    fn select(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        if index != self.active && self.active < self.tabs.len() {
            let _ = self.tabs[self.active].view.set_visible(false);
        }
        self.active = index;
        let tab = &self.tabs[index];
        let _ = tab.view.set_visible(true);
        let _ = tab.view.focus();
        let toc = tab.toc.clone();
        self.toc_state(&toc);
        self.update_tabs();
    }

    fn close_tab(&mut self, index: usize, control_flow: &mut ControlFlow) {
        if index >= self.tabs.len() {
            return;
        }
        if self.tabs.len() == 1 {
            *control_flow = ControlFlow::Exit;
            return;
        }
        let was_active = index == self.active;
        self.tabs.remove(index); // drops the web view and the file watcher
        if index < self.active || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        if was_active {
            // Like Notepad, go to the tab that took the closed one's place.
            let next = index.min(self.tabs.len() - 1);
            self.active = next;
            self.select(next);
        } else {
            self.update_tabs();
        }
    }

    fn move_tab(&mut self, id: u32, to: usize) {
        let Some(from) = self.index_of(id) else { return };
        let active_id = self.tab().id;
        let tab = self.tabs.remove(from);
        let to = to.min(self.tabs.len());
        self.tabs.insert(to, tab);
        self.active = self.index_of(active_id).unwrap_or(0);
        self.update_tabs();
    }

    /// Sends the tab list to the tab strip and updates the window title (shown in the taskbar).
    fn update_tabs(&self) {
        let list: Vec<Value> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let path = t.path();
                serde_json::json!({
                    "id": t.id,
                    "title": t.title(),
                    "tooltip": path.map(|p| p.display().to_string()).unwrap_or_else(|| "Welcome".into()),
                    "active": i == self.active,
                })
            })
            .collect();
        let _ = self.tabs_view.evaluate_script(&format!("window.__chrome && __chrome.setTabs({});", Value::from(list)));
        let title = match self.tab().path() {
            Some(_) => format!("{} - ViewMark", self.tab().title()),
            None => "ViewMark".into(),
        };
        self.window.set_title(&title);
    }

    // ---- Documents ----------------------------------------------------------------------------

    fn open_document(&mut self, path: PathBuf, hash: &str, target: Target) {
        let path = std::path::absolute(&path).unwrap_or(path);
        if !path.is_file() {
            shell::message(self.hwnd(), &format!("File not found:\n{}", path.display()), true);
            return;
        }
        let index = match target {
            Target::Current => self.active,
            Target::Auto | Target::NewTab => {
                let open = self.tabs.iter().position(|t| t.path().is_some_and(|p| p == path));
                match open {
                    Some(i) => {
                        self.select(i);
                        if !hash.is_empty() {
                            let _ = self.tabs[i].view.evaluate_script(&format!(
                                "window.__viewmark && __viewmark.scrollToId({});",
                                Value::from(percent_decode(hash))
                            ));
                        }
                        return;
                    }
                    _ if target == Target::Auto && self.tab().path().is_none() => self.active,
                    _ => match self.new_tab(String::from("about:blank")) {
                        Some(i) => i,
                        None => return,
                    },
                }
            }
        };
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        let root = find_root(&dir);
        let url_path = encode_path(path.strip_prefix(&root).unwrap_or(&path));
        {
            let tab = &mut self.tabs[index];
            let mut doc = tab.doc.lock().unwrap();
            doc.path = Some(path.clone());
            doc.root = root;
            doc.url_path = url_path.clone();
            doc.last_html = None;
            drop(doc);
            tab.reload_at = None;
            tab.read_retries = 0;
        }
        self.settings.last_dir = Some(dir);
        self.watch(index, &path);
        let fragment = if hash.is_empty() { String::new() } else { format!("#{hash}") };
        let _ = self.tabs[index].view.load_url(&format!("{ORIGIN}{url_path}{fragment}"));
        self.select(index);
    }

    /// Watches the document's folder (editors often save by writing a temp file and renaming
    /// it over the original, which a watch on the file itself would miss).
    fn watch(&mut self, index: usize, path: &Path) {
        let tab = &mut self.tabs[index];
        tab.watcher = None;
        let Some(dir) = path.parent() else { return };
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_lowercase()) else { return };
        let proxy = self.proxy.clone();
        let id = tab.id;
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(event) = res {
                if event.kind.is_access() {
                    return;
                }
                let hit = event.paths.iter().any(|p| {
                    p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase() == name)
                });
                if hit {
                    let _ = proxy.send_event(UserEvent::FileChanged(id));
                }
            }
        });
        if let Ok(mut w) = watcher
            && w.watch(dir, RecursiveMode::NonRecursive).is_ok() {
                tab.watcher = Some(w);
            }
    }

    /// Re-reads a tab's file and swaps the new content into the page without reloading it.
    fn refresh(&mut self, index: usize, force: bool) {
        let tab = &mut self.tabs[index];
        let Some(path) = tab.path() else {
            let _ = tab.view.load_url(&welcome_url());
            return;
        };
        match std::fs::read(&path) {
            Ok(bytes) => {
                tab.read_retries = 0;
                let html = render::markdown(&render::decode(&bytes));
                let mut doc = tab.doc.lock().unwrap();
                if !force && doc.last_html.as_deref() == Some(html.as_str()) {
                    return;
                }
                let script = format!("window.__viewmark && __viewmark.update({});", Value::String(html.clone()));
                doc.last_html = Some(html);
                drop(doc);
                let _ = tab.view.evaluate_script(&script);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                tab.status("The file was deleted or renamed. The view will update if it comes back.");
            }
            Err(_) if tab.read_retries < 20 => {
                // Probably still locked by the editor that is saving it: try again shortly.
                tab.read_retries += 1;
                tab.reload_at = Some(Instant::now() + Duration::from_millis(250));
            }
            Err(e) => {
                tab.read_retries = 0;
                tab.status(&format!("Unable to read the file: {e}"));
            }
        }
    }

    fn open_dialog(&mut self) {
        let start = self
            .tab()
            .path()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .or_else(|| self.settings.last_dir.clone());
        if let Some(path) = shell::open_file_dialog(self.hwnd(), start.as_deref()) {
            self.open_document(path, "", Target::Auto);
        }
    }

    fn open_files(&mut self, paths: Vec<PathBuf>) {
        for path in paths {
            if path.is_file() {
                self.open_document(path, "", Target::Auto);
            }
        }
        // Sent from Explorer through a second instance: come to the front.
        if self.window.is_minimized() {
            self.window.set_minimized(false);
        }
        self.window.set_focus();
        let _ = self.tab().view.focus();
    }

    /// A relative link was clicked in the document.
    fn open_link(&mut self, url_path: &str, hash: &str, new_tab: bool) {
        let target_tab = if new_tab { Target::NewTab } else { Target::Current };
        let root = self.tab().doc.lock().unwrap().root.clone();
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
                Some(readme) => self.open_document(readme, hash, target_tab),
                None => shell::shell_open(&target),
            }
        } else if target.is_file() && shell::is_markdown(&target) {
            self.open_document(target, hash, target_tab);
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

    // ---- Commands -----------------------------------------------------------------------------

    fn handle_ipc(&mut self, source: Source, body: &str, control_flow: &mut ControlFlow) {
        let Ok(msg) = serde_json::from_str::<Value>(body) else { return };
        let cmd = msg["cmd"].as_str().unwrap_or("");
        // Messages that only make sense from the page shown in the current tab.
        let from_active = match source {
            Source::Tab(id) => self.tab().id == id,
            _ => true,
        };
        match cmd {
            "open-link" if from_active => {
                let path = msg["path"].as_str().unwrap_or("").to_owned();
                let hash = msg["hash"].as_str().unwrap_or("").to_owned();
                self.open_link(&path, &hash, msg["newTab"].as_bool().unwrap_or(false));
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
            "reload" => match source {
                // A page asks for a reload when the theme changes: redo that tab.
                Source::Tab(id) => {
                    if let Some(i) = self.index_of(id) {
                        self.refresh(i, true);
                    }
                }
                _ => self.refresh(self.active, true),
            },
            "close" if from_active => self.close_tab(self.active, control_flow),
            "register" | "unregister" => self.registration(cmd == "register"),
            "toc-state" => {
                if let Source::Tab(id) = source
                    && let Some(i) = self.index_of(id) {
                        self.tabs[i].toc = msg.clone();
                        if i == self.active {
                            self.toc_state(&msg);
                        }
                    }
            }
            "zoom" => self.zoom_step(msg["step"].as_i64().unwrap_or(0) as i32),
            "command" => {
                if let Some(id) = msg["id"].as_u64() {
                    self.handle_menu(id as u16, control_flow);
                }
            }
            "menu-key" => {
                let key = msg["key"].as_str().unwrap_or("");
                let index = menu::TITLES.iter().position(|(_, k)| key.starts_with(*k)).unwrap_or(0);
                self.open_menu(index, true);
            }
            "menu-open" => self.open_menu(msg["index"].as_u64().unwrap_or(0) as usize, false),
            "menu-layout" => {
                self.menu_labels = msg["rects"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|r| {
                                let n = |i: usize| r[i].as_f64().unwrap_or(0.0);
                                [n(0), n(1), n(2), n(3)]
                            })
                            .collect()
                    })
                    .unwrap_or_default();
            }
            "chrome-ready" => {
                if source == Source::Tabs {
                    self.update_tabs();
                    self.update_frame();
                } else {
                    self.layout();
                }
            }
            "resize-top" => {
                let _ = self.window.drag_resize_window(match msg["edge"].as_str() {
                    Some("left") => tao::window::ResizeDirection::NorthWest,
                    _ => tao::window::ResizeDirection::North,
                });
            }
            "tab-select" => {
                if let Some(i) = msg["id"].as_u64().and_then(|id| self.index_of(id as u32)) {
                    self.select(i);
                }
            }
            "tab-close" => {
                if let Some(i) = msg["id"].as_u64().and_then(|id| self.index_of(id as u32)) {
                    self.close_tab(i, control_flow);
                }
            }
            "tab-move" => {
                if let (Some(id), Some(to)) = (msg["id"].as_u64(), msg["to"].as_u64()) {
                    self.move_tab(id as u32, to as usize);
                }
            }
            "tab-index" => {
                // Ctrl+9 goes to the last tab, as in browsers.
                let n = msg["index"].as_u64().unwrap_or(0) as usize;
                let i = if n >= 8 { self.tabs.len() - 1 } else { n };
                if i < self.tabs.len() {
                    self.select(i);
                }
            }
            _ => {}
        }
    }

    fn handle_menu(&mut self, id: u16, control_flow: &mut ControlFlow) {
        match id {
            menu::OPEN => self.open_dialog(),
            menu::RELOAD => self.refresh(self.active, true),
            menu::EXPLORER => {
                let cmd = if shell::is_registered() { "unregister" } else { "register" };
                self.registration(cmd == "register");
            }
            menu::CLOSE => self.close_tab(self.active, control_flow),
            menu::EXIT => *control_flow = ControlFlow::Exit,
            menu::PRINT => {
                let _ = self.tab().view.print();
            }
            menu::FIND => self.find(),
            menu::TOC => self.page_toc("toggle"),
            menu::DOCK_LEFT => self.page_toc("left"),
            menu::FLOAT => self.page_toc("float"),
            menu::DOCK_RIGHT => self.page_toc("right"),
            menu::ZOOM_IN => self.zoom_step(1),
            menu::ZOOM_OUT => self.zoom_step(-1),
            menu::ZOOM_RESET => self.zoom_step(0),
            menu::NEXT_TAB => self.select((self.active + 1) % self.tabs.len()),
            menu::PREV_TAB => self.select((self.active + self.tabs.len() - 1) % self.tabs.len()),
            menu::SHORTCUTS => shell::message(self.hwnd(), assets::SHORTCUTS_TEXT, false),
            menu::ABOUT => shell::message(
                self.hwnd(),
                &format!(
                    "ViewMark {}\n\nViews GitHub Flavored Markdown the way github.com renders it.\n\n\
                     Rendering: comrak. Styles: github-markdown-css. Highlighting: highlight.js.\n\
                     Diagrams: Mermaid. Math: MathJax. Display: Microsoft Edge WebView2.",
                    env!("CARGO_PKG_VERSION")
                ),
                false,
            ),
            _ => {}
        }
    }

    /// Opens menu `index` under its label in the menu row.
    fn open_menu(&mut self, index: usize, keyboard: bool) {
        use windows_sys::Win32::Foundation::{POINT, RECT};
        use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
        let mut origin = POINT { x: 0, y: self.menu_top };
        unsafe { ClientToScreen(self.hwnd(), &mut origin) };
        let scale = self.window.scale_factor();
        let px = |v: f64| (v * scale).round() as i32;
        let labels: Vec<RECT> = self
            .menu_labels
            .iter()
            .map(|r| RECT {
                left: origin.x + px(r[0]),
                top: origin.y + px(r[1]),
                right: origin.x + px(r[2]),
                bottom: origin.y + px(r[3]),
            })
            .collect();
        let menu_view = &self.menu_view;
        self.menu.track(self.hwnd(), index, labels, keyboard, |open| {
            let index = open.map_or(-1, |i| i as i64);
            let _ = menu_view.evaluate_script(&format!("window.__chrome && __chrome.setOpen({index});"));
        });
        let _ = self.tab().view.focus();
    }

    fn page_toc(&self, action: &str) {
        let _ = self.tab().view.evaluate_script(&format!("window.__viewmark && __viewmark.toc({action:?});"));
    }

    /// Opens WebView2's built-in find bar, which is bound to Ctrl+F inside the page.
    fn find(&self) {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_CONTROL,
        };
        let _ = self.tab().view.focus();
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

    /// Zoom applies to every tab, as in Notepad.
    fn set_zoom(&mut self, zoom: f64) {
        self.settings.zoom = zoom;
        for tab in &self.tabs {
            let _ = tab.view.zoom(zoom);
        }
        self.menu.set_text(menu::ZOOM_RESET, &format!("&Actual Size ({:.0}%)\tCtrl+0", zoom * 100.0));
    }

    fn registration(&mut self, register: bool) {
        let result = if register { shell::register() } else { shell::unregister() };
        match result {
            Ok(()) if register => shell::message(
                self.hwnd(),
                "\"View with ViewMark\" was added to the File Explorer context menu for Markdown files.\n\n\
                 On Windows 11 it is under \"Show more options\". ViewMark is also listed under \"Open with\".",
                false,
            ),
            Ok(()) => shell::message(self.hwnd(), "ViewMark was removed from the File Explorer menus.", false),
            Err(e) => shell::message(self.hwnd(), &format!("Unable to update the registry: {e}"), true),
        }
        self.update_explorer_item();
        for tab in &self.tabs {
            if tab.path().is_none() {
                let _ = tab.view.load_url(&welcome_url());
            }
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

    /// Mirrors the current page's contents panel state in the View menu.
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

    fn set_theme(&self, theme: Theme) {
        frame::set_dark(self.hwnd(), theme == Theme::Dark);
        for tab in &self.tabs {
            let _ = tab.view.set_background_color(background(theme));
        }
    }

    /// Re-reads files whose change timers are due; returns when the next one is due.
    fn run_timers(&mut self) -> Option<Instant> {
        let now = Instant::now();
        for i in 0..self.tabs.len() {
            if self.tabs[i].reload_at.is_some_and(|at| now >= at) {
                self.tabs[i].reload_at = None;
                self.refresh(i, false);
            }
        }
        self.tabs.iter().filter_map(|t| t.reload_at).min()
    }

    fn save_settings(&mut self) {
        self.settings.maximized = self.window.is_maximized();
        if !self.settings.maximized && !self.window.is_minimized()
            && let Some(r) = window_rect(&self.window) {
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

/// Starts a web view for a tab or a title bar page, served from `doc`.
fn build_webview<'a>(
    context: &'a mut WebContext,
    doc: &SharedDoc,
    proxy: &EventLoopProxy<UserEvent>,
    source: Source,
    url: String,
) -> WebViewBuilder<'a> {
    let protocol_doc = doc.clone();
    let ipc_proxy = proxy.clone();
    let drop_proxy = proxy.clone();
    WebViewBuilder::new_with_web_context(context)
        .with_url(url)
        .with_devtools(cfg!(debug_assertions))
        .with_hotkeys_zoom(false) // zoom keys go through the page so the menu stays in step
        .with_custom_protocol("app".into(), move |_id, request| handle_request(&protocol_doc, &request))
        .with_ipc_handler(move |request: Request<String>| {
            let _ = ipc_proxy.send_event(UserEvent::Ipc(source, request.body().clone()));
        })
        .with_navigation_handler(|url| url.starts_with("http://app.localhost/") || url == "about:blank")
        .with_new_window_req_handler(|url, _features| {
            let lower = url.to_ascii_lowercase();
            if lower.starts_with("https://") || (lower.starts_with("http://") && !lower.starts_with("http://app.localhost")) {
                shell::shell_open(&url);
            }
            NewWindowResponse::Deny
        })
        .with_drag_drop_handler(move |event| {
            if let DragDropEvent::Drop { paths, .. } = event {
                let _ = drop_proxy.send_event(UserEvent::OpenFiles(paths));
            }
            true
        })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--register" | "/register") => {
            match shell::register() {
                Ok(()) => shell::message(std::ptr::null_mut(), "ViewMark was added to the File Explorer context menu.", false),
                Err(e) => shell::message(std::ptr::null_mut(), &format!("Registration failed: {e}"), true),
            }
            return;
        }
        Some("--unregister" | "/unregister") => {
            match shell::unregister() {
                Ok(()) => shell::message(std::ptr::null_mut(), "ViewMark was removed from the File Explorer menus.", false),
                Err(e) => shell::message(std::ptr::null_mut(), &format!("Unregistration failed: {e}"), true),
            }
            return;
        }
        _ => {}
    }
    let files: Vec<PathBuf> = args.iter().filter(|a| !a.starts_with("--")).map(PathBuf::from).collect();
    // Files opened from Explorer join the window that is already open, as tabs.
    let new_window = args.iter().any(|a| a == "--new-window");
    if !files.is_empty() && !new_window && frame::send_to_running(&files) {
        return;
    }

    let settings = Settings::load();
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let icon = Icon::from_resource(1, None).ok();

    let mut builder = WindowBuilder::new()
        .with_title("ViewMark")
        .with_window_icon(icon.clone())
        .with_taskbar_icon(icon)
        .with_inner_size(LogicalSize::new(1060.0, 860.0))
        .with_min_inner_size(LogicalSize::new(420.0, 260.0))
        .with_maximized(settings.maximized)
        .with_visible(false);
    let saved = settings.main.filter(|r| on_screen(&event_loop, r));
    if let Some(r) = saved {
        builder = builder.with_position(PhysicalPosition::new(r.x, r.y));
    }
    let window = builder.build(&event_loop).expect("create main window");
    frame::attach(window.hwnd() as _, proxy.clone());
    // The saved size is the outer size: restore it exactly (the frame changed above).
    if let Some(r) = saved {
        let outer = window.outer_size();
        let inner = window.inner_size();
        let (fw, fh) = (outer.width.saturating_sub(inner.width), outer.height.saturating_sub(inner.height));
        window.set_inner_size(PhysicalSize::new(r.w.saturating_sub(fw), r.h.saturating_sub(fh)));
    }

    let mut context = WebContext::new(Some(shell::data_dir().join("WebView2")));
    let chrome_doc: SharedDoc = Arc::new(Mutex::new(Doc::default()));
    let chrome_view = |context: &mut WebContext, source: Source, page: &str| {
        build_webview(context, &chrome_doc, &proxy, source, format!("{ORIGIN}{}{page}", assets::PREFIX))
            .with_transparent(true)
            .with_bounds(bounds(0, 0, 0, 0))
            .build_as_child(&window)
    };
    let views = chrome_view(&mut context, Source::Tabs, "tabs.html")
        .and_then(|tabs| Ok((tabs, chrome_view(&mut context, Source::MenuBar, "menubar.html")?)));
    let (tabs_view, menu_view) = match views {
        Ok(v) => v,
        Err(e) => {
            shell::message(
                window.hwnd() as _,
                &format!(
                    "ViewMark needs the Microsoft Edge WebView2 Runtime, which could not be started:\n{e}\n\n\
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
        window,
        context,
        tabs: Vec::new(),
        active: 0,
        next_id: 1,
        tabs_view,
        menu_view,
        menu: menu::Menu::new(),
        menu_labels: Vec::new(),
        menu_top: 0,
        doc_top: 0,
        window_active: true,
        settings,
    };
    app.set_theme(app.window.theme());
    app.layout();
    app.update_explorer_item();
    app.toc_state(&Value::Null);
    let zoom = app.settings.zoom;
    app.set_zoom(zoom);
    if app.new_tab(welcome_url()).is_none() {
        return;
    }
    app.select(0);
    for file in files {
        app.open_document(file, "", Target::Auto);
    }
    app.window.set_visible(true);
    let _ = app.tab().view.focus();

    event_loop.run(move |event, _target, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::NewEvents(StartCause::Init) => {}
            Event::UserEvent(UserEvent::FileChanged(id)) => {
                // Debounce: editors often write a file in several steps.
                if let Some(i) = app.index_of(id) {
                    app.tabs[i].reload_at = Some(Instant::now() + Duration::from_millis(150));
                }
            }
            Event::UserEvent(UserEvent::Ipc(source, body)) => app.handle_ipc(source, &body, control_flow),
            Event::UserEvent(UserEvent::Menu(id)) => app.handle_menu(id, control_flow),
            Event::UserEvent(UserEvent::OpenFiles(paths)) => app.open_files(paths),
            Event::UserEvent(UserEvent::Activated(active)) => {
                app.window_active = active;
                app.update_frame();
            }
            Event::UserEvent(UserEvent::FrameChanged) => app.update_frame(),
            Event::WindowEvent { event: WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }, .. } => {
                app.layout();
            }
            Event::WindowEvent { event: WindowEvent::ThemeChanged(theme), .. } => app.set_theme(theme),
            Event::WindowEvent { event: WindowEvent::Focused(true), .. } => {
                let _ = app.tab().view.focus();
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
        if let Some(at) = app.run_timers() {
            *control_flow = ControlFlow::WaitUntil(at);
        }
    });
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
