#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! GFM Viewer: a standalone Windows viewer that renders GitHub Flavored Markdown the way
//! github.com does, refreshes when the file changes, and shows a floating table of contents.

mod assets;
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

#[derive(Debug, Clone, Copy, PartialEq)]
enum Source {
    Main,
    Toc,
}

#[derive(Debug)]
enum UserEvent {
    FileChanged,
    Ipc(Source, String),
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
    /// Whether the contents window is showing, for the page's toolbar button.
    toc_visible: bool,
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
            let page = assets::page(&title, &html, &status, Some(doc.toc_visible));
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
    toc_window: Window,
    toc_view: WebView,
    toc_ready: bool,
    /// Whether the contents window is currently shown (tao can report a never-shown window as visible).
    toc_shown: bool,
    toc_items: String,
    toc_active: String,
    watcher: Option<notify::RecommendedWatcher>,
    reload_at: Option<Instant>,
    read_retries: u32,
    settings: Settings,
}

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
        self.toc_items = "[]".into();
        self.toc_active = "null".into();
        self.push_toc();
        if self.settings.toc_visible && !self.toc_shown {
            self.set_toc_visible(true);
        }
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

    fn push_toc(&self) {
        if self.toc_ready {
            let _ = self.toc_view.evaluate_script(&format!(
                "__toc.set({}); __toc.active({});",
                self.toc_items, self.toc_active
            ));
        }
    }

    fn set_toc_visible(&mut self, visible: bool) {
        if visible {
            self.ensure_toc_on_screen();
        }
        self.toc_window.set_visible(visible);
        self.toc_shown = visible;
        // Keep the keyboard in the document so scrolling keys keep working.
        self.main_window.set_focus();
        self.settings.toc_visible = visible;
        self.doc.lock().unwrap().toc_visible = visible;
        let _ = self
            .main_view
            .evaluate_script(&format!("window.__gfmv && __gfmv.tocState({visible});"));
    }

    /// Moves the contents window next to the main window if it is not on any monitor
    /// (for example after a monitor was disconnected).
    fn ensure_toc_on_screen(&self) {
        let Some(r) = window_rect(&self.toc_window) else { return };
        let visible = self.main_window.available_monitors().any(|m| {
            let (p, s) = (m.position(), m.size());
            r.x + 40 < p.x + s.width as i32
                && r.x + r.w as i32 - 40 > p.x
                && r.y >= p.y - 8
                && r.y + 40 < p.y + s.height as i32
        });
        if !visible {
            self.toc_window.set_outer_position(default_toc_position(&self.main_window));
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

    fn handle_ipc(&mut self, source: Source, body: &str, control_flow: &mut ControlFlow) {
        let Ok(msg) = serde_json::from_str::<Value>(body) else { return };
        let cmd = msg["cmd"].as_str().unwrap_or("");
        match (source, cmd) {
            (Source::Main, "toc") => {
                self.toc_items = msg["items"].to_string();
                self.push_toc();
            }
            (Source::Main, "active") => {
                self.toc_active = msg["id"].to_string();
                if self.toc_ready {
                    let _ = self.toc_view.evaluate_script(&format!("__toc.active({});", self.toc_active));
                }
            }
            (Source::Main, "open-link") => {
                let path = msg["path"].as_str().unwrap_or("").to_owned();
                let hash = msg["hash"].as_str().unwrap_or("").to_owned();
                self.open_link(&path, &hash);
            }
            (Source::Main, "open-external") => {
                if let Some(url) = msg["url"].as_str() {
                    let lower = url.to_ascii_lowercase();
                    if ["http://", "https://", "mailto:"].iter().any(|p| lower.starts_with(p)) {
                        shell::shell_open(url);
                    }
                }
            }
            (Source::Main, "open-dialog") => self.open_dialog(),
            (Source::Main, "reload") => self.refresh(true),
            (Source::Main, "close") => *control_flow = ControlFlow::Exit,
            (Source::Main, "register") | (Source::Main, "unregister") => {
                let register = cmd == "register";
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
                if self.doc_path().is_none() {
                    self.show_welcome();
                }
            }
            (Source::Toc, "toc-ready") => {
                self.toc_ready = true;
                self.push_toc();
            }
            (Source::Toc, "goto") => {
                let id = msg["id"].to_string();
                let _ = self.main_view.evaluate_script(&format!("__gfmv.scrollToId({id});"));
            }
            (_, "toggle-toc") => {
                let visible = !self.toc_shown;
                self.set_toc_visible(visible);
            }
            _ => {}
        }
    }

    fn save_settings(&mut self) {
        self.settings.maximized = self.main_window.is_maximized();
        if !self.settings.maximized && !self.main_window.is_minimized()
            && let Some(r) = window_rect(&self.main_window) {
                self.settings.main = Some(r);
            }
        if let Some(r) = window_rect(&self.toc_window)
            && self.toc_shown {
                self.settings.toc = Some(r);
            }
        self.settings.save();
    }
}

/// Top right of the main window's content area, clear of the page's contents button.
fn default_toc_position(main: &Window) -> PhysicalPosition<i32> {
    let Ok(pos) = main.outer_position() else { return PhysicalPosition::new(100, 100) };
    let scale = main.scale_factor();
    let width = main.outer_size().width as i32;
    let x = pos.x + width - (340.0 * scale) as i32;
    let y = pos.y + (100.0 * scale) as i32;
    PhysicalPosition::new(x.max(pos.x), y)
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
    source: Source,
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
        .with_hotkeys_zoom(source == Source::Main)
        .with_custom_protocol("app".into(), move |_id, request| handle_request(&protocol_doc, &request))
        .with_ipc_handler(move |request: Request<String>| {
            let _ = ipc_proxy.send_event(UserEvent::Ipc(source, request.body().clone()));
        })
        .with_navigation_handler(|url| url.starts_with("http://app.localhost/"))
        .with_new_window_req_handler(|url, _features| {
            let lower = url.to_ascii_lowercase();
            if lower.starts_with("https://") || (lower.starts_with("http://") && !lower.starts_with("http://app.localhost")) {
                shell::shell_open(&url);
            }
            NewWindowResponse::Deny
        });
    if source == Source::Main {
        builder = builder.with_drag_drop_handler(move |event| {
            if let DragDropEvent::Drop { paths, .. } = event
                && let Some(p) = paths.into_iter().next() {
                    let _ = drop_proxy.send_event(UserEvent::Dropped(p));
                }
            true
        });
    }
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
    let mut main_builder = WebViewWindow::main(&settings, icon.clone());
    if let Some(r) = settings.main.filter(|r| on_screen(&event_loop, r)) {
        main_builder = main_builder
            .with_position(PhysicalPosition::new(r.x, r.y))
            .with_inner_size(PhysicalSize::new(r.w, r.h));
    }
    let main_window = main_builder.build(&event_loop).expect("create main window");
    // Outer size was saved; correct for the frame so the window does not grow each launch.
    if let Some(r) = settings.main.filter(|r| on_screen(&event_loop, r)) {
        let outer = main_window.outer_size();
        let inner = main_window.inner_size();
        let (fw, fh) = (outer.width.saturating_sub(inner.width), outer.height.saturating_sub(inner.height));
        main_window.set_inner_size(PhysicalSize::new(r.w.saturating_sub(fw), r.h.saturating_sub(fh)));
    }

    // Floating table of contents, owned by the main window so it stays above it.
    let mut toc_builder = WindowBuilder::new()
        .with_title("Contents")
        .with_window_icon(icon.clone())
        .with_inner_size(LogicalSize::new(300.0, 520.0))
        .with_min_inner_size(LogicalSize::new(180.0, 160.0))
        .with_visible(false)
        .with_skip_taskbar(true)
        .with_owner_window(main_window.hwnd());
    match settings.toc.filter(|r| on_screen(&event_loop, r)) {
        Some(r) => {
            toc_builder = toc_builder.with_position(PhysicalPosition::new(r.x, r.y));
        }
        None => {
            toc_builder = toc_builder.with_position(default_toc_position(&main_window));
        }
    }
    let toc_window = toc_builder.build(&event_loop).expect("create contents window");
    if let Some(r) = settings.toc.filter(|r| on_screen(&event_loop, r)) {
        let outer = toc_window.outer_size();
        let inner = toc_window.inner_size();
        let (fw, fh) = (outer.width.saturating_sub(inner.width), outer.height.saturating_sub(inner.height));
        toc_window.set_inner_size(PhysicalSize::new(r.w.saturating_sub(fw), r.h.saturating_sub(fh)));
    }

    let doc: SharedDoc = Arc::new(Mutex::new(Doc::default()));
    let mut context = WebContext::new(Some(shell::data_dir().join("WebView2")));
    let welcome = format!("{ORIGIN}{}welcome.html", assets::PREFIX);
    let main_view = match build_webview(&mut context, &main_window, &doc, &proxy, Source::Main, welcome) {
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
    let toc_url = format!("{ORIGIN}{}toc.html", assets::PREFIX);
    let toc_view = build_webview(&mut context, &toc_window, &doc, &proxy, Source::Toc, toc_url)
        .expect("create contents view");

    let mut app = App {
        proxy: proxy.clone(),
        doc,
        main_window,
        main_view,
        toc_window,
        toc_view,
        toc_ready: false,
        toc_shown: false,
        toc_items: "[]".into(),
        toc_active: "null".into(),
        watcher: None,
        reload_at: None,
        read_retries: 0,
        settings,
    };
    // The contents window opens with the first document (it would be empty before that).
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
            Event::UserEvent(UserEvent::Ipc(source, body)) => app.handle_ipc(source, &body, control_flow),
            Event::UserEvent(UserEvent::Dropped(path)) => {
                if path.is_file() {
                    app.open_document(path, "");
                }
            }
            Event::WindowEvent { window_id, event: WindowEvent::CloseRequested, .. } => {
                if window_id == app.toc_window.id() {
                    app.set_toc_visible(false);
                } else {
                    *control_flow = ControlFlow::Exit;
                }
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
