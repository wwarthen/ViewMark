//! Web assets embedded in the executable and the HTML page templates.

use std::borrow::Cow;

/// Origin the custom `app` protocol is served from inside WebView2.
pub const ORIGIN: &str = "http://app.localhost";
/// Path prefix for the viewer's own assets (everything else maps to the document tree).
pub const PREFIX: &str = "/__viewmark/";

/// Content-Security-Policy applied to every page: only the viewer's own scripts may run,
/// so raw HTML inside a Markdown file can never execute script or reach the IPC bridge.
pub const CSP: &str = "default-src 'none'; \
    script-src http://app.localhost/__viewmark/; \
    style-src 'self' 'unsafe-inline'; \
    img-src * data: blob:; media-src *; font-src 'self' data:; \
    connect-src 'self'; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'";

const GITHUB_CSS: &str = include_str!("../assets/vendor/github-markdown.css");
const HLJS_LIGHT: &str = include_str!("../assets/vendor/hljs-github.min.css");
const HLJS_DARK: &str = include_str!("../assets/vendor/hljs-github-dark.min.css");
const VIEWER_CSS: &str = include_str!("../assets/viewer.css");

/// Returns (content, mime type) for a viewer asset by name.
pub fn get(name: &str) -> Option<(Cow<'static, [u8]>, &'static str)> {
    let js = "text/javascript; charset=utf-8";
    let css = "text/css; charset=utf-8";
    let s = |text: &'static str| Cow::Borrowed(text.as_bytes());
    Some(match name {
        "github-markdown.css" => (Cow::Owned(light_for_print(GITHUB_CSS).into_bytes()), css),
        "viewer.css" => (Cow::Owned(light_for_print(VIEWER_CSS).into_bytes()), css),
        "hljs.css" => (
            Cow::Owned(
                light_for_print(&format!(
                    "@media (prefers-color-scheme: light) {{ {HLJS_LIGHT} }}\n\
                     @media (prefers-color-scheme: dark) {{ {HLJS_DARK} }}\n"
                ))
                .into_bytes(),
            ),
            css,
        ),
        "viewer.js" => (s(include_str!("../assets/viewer.js")), js),
        "chrome.css" => (s(include_str!("../assets/chrome.css")), css),
        "chrome.js" => (s(include_str!("../assets/chrome.js")), js),
        "menu-ids.js" => (Cow::Owned(menu_ids_js().into_bytes()), js),
        "tabs.html" => (Cow::Owned(chrome_page("tabs").into_bytes()), "text/html; charset=utf-8"),
        "menubar.html" => (Cow::Owned(chrome_page("menubar").into_bytes()), "text/html; charset=utf-8"),
        "icons.js" => (Cow::Owned(icons_js().into_bytes()), js),
        "highlight.min.js" => (s(include_str!("../assets/vendor/highlight.min.js")), js),
        "mermaid.min.js" => (s(include_str!("../assets/vendor/mermaid.min.js")), js),
        "tex-svg-full.js" => (s(include_str!("../assets/vendor/tex-svg-full.js")), js),
        _ => return None,
    })
}

/// Paper is white, so documents always print in the light theme: dark rules apply on screen
/// only, and light rules apply in print too.
fn light_for_print(css: &str) -> String {
    css.replace("@media (prefers-color-scheme: dark)", "@media screen and (prefers-color-scheme: dark)")
        .replace("@media (prefers-color-scheme: light)", "@media print, (prefers-color-scheme: light)")
}

/// Octicons used in alert titles, exposed to the page as `window.__VIEWMARK_ICONS`.
fn icons_js() -> String {
    let icon = |svg: &str, name: &str| {
        svg.replacen(
            "<svg ",
            &format!("<svg class=\"octicon octicon-{name}\" aria-hidden=\"true\" "),
            1,
        )
    };
    let map = serde_json::json!({
        "note": icon(include_str!("../assets/octicons/info-16.svg"), "info"),
        "tip": icon(include_str!("../assets/octicons/light-bulb-16.svg"), "light-bulb"),
        "important": icon(include_str!("../assets/octicons/report-16.svg"), "report"),
        "warning": icon(include_str!("../assets/octicons/alert-16.svg"), "alert"),
        "caution": icon(include_str!("../assets/octicons/stop-16.svg"), "stop"),
    });
    format!("window.__VIEWMARK_ICONS = {map};")
}

/// Menu command ids, exposed to the pages as `window.__VIEWMARK_MENU_IDS`.
fn menu_ids_js() -> String {
    use crate::menu::*;
    let map = serde_json::json!({
        "OPEN": OPEN, "RELOAD": RELOAD, "PRINT": PRINT, "CLOSE": CLOSE, "FIND": FIND, "TOC": TOC,
        "ZOOM_IN": ZOOM_IN, "ZOOM_OUT": ZOOM_OUT, "ZOOM_RESET": ZOOM_RESET,
        "NEXT_TAB": NEXT_TAB, "PREV_TAB": PREV_TAB,
    });
    format!("window.__VIEWMARK_MENU_IDS = {map};")
}

/// The tab strip (`part` = "tabs") or the menu row ("menubar") of the title bar.
fn chrome_page(part: &str) -> String {
    let body = if part == "tabs" {
        r#"<div id="tabs" role="tablist"></div><button id="add" title="Open a file in a new tab (Ctrl+O)" aria-label="Open a file"></button>"#.to_string()
    } else {
        crate::menu::TITLES
            .iter()
            .map(|(title, _)| format!(r#"<button class="menu" tabindex="-1"><u>{}</u>{}</button>"#, &title[..1], &title[1..]))
            .collect()
    };
    format!(
        r#"<!DOCTYPE html>
<html>
<head>
<meta charset="utf-8">
<link rel="stylesheet" href="/__viewmark/chrome.css">
<script src="/__viewmark/menu-ids.js"></script>
<script src="/__viewmark/chrome.js" defer></script>
</head>
<body class="{part}">{body}</body>
</html>
"#
    )
}

/// Shown by Help > Keyboard Shortcuts.
pub const SHORTCUTS_TEXT: &str = "Ctrl+O\tOpen a file\n\
    F5\tReload\n\
    Ctrl+F\tFind in page\n\
    Ctrl+P\tPrint\n\
    Ctrl+T\tShow or hide the table of contents\n\
    Ctrl++\tZoom in (also Ctrl+mouse wheel)\n\
    Ctrl+-\tZoom out\n\
    Ctrl+0\tActual size\n\
    Ctrl+Tab\tNext tab (Ctrl+Shift+Tab for the previous one)\n\
    Ctrl+1 to 9\tGo to a tab\n\
    Ctrl+W\tClose the tab\n\
    Alt or F10\tUse the menus from the keyboard";

pub fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// Wraps rendered Markdown (or the welcome screen) in the full viewer page.
pub fn page(title: &str, body_html: &str, status: &str, is_document: bool) -> String {
    let status_class = if status.is_empty() { "" } else { " class=\"visible\"" };
    // The contents panel is built by viewer.js; documents get its toggle button.
    let button = if is_document {
        format!(
            r#"<button id="viewmark-toc-btn" aria-pressed="false" title="Table of contents (Ctrl+T)" aria-label="Table of contents">{}</button>"#,
            include_str!("../assets/octicons/list-unordered-16.svg")
                .replacen("<svg ", "<svg class=\"octicon\" aria-hidden=\"true\" ", 1)
        )
    } else {
        String::new()
    };
    format!(
        r#"<!DOCTYPE html>
<html>
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<link rel="stylesheet" href="/__viewmark/github-markdown.css">
<link rel="stylesheet" href="/__viewmark/hljs.css">
<link rel="stylesheet" href="/__viewmark/viewer.css">
<script src="/__viewmark/icons.js"></script>
<script src="/__viewmark/menu-ids.js"></script>
<script src="/__viewmark/highlight.min.js"></script>
<script src="/__viewmark/viewer.js" defer></script>
</head>
<body>
{button}
<div id="viewmark-status"{status_class}>{status}</div>
<article class="markdown-body" id="content">
{body_html}
</article>
</body>
</html>
"#,
        title = escape_html(title),
        status = escape_html(status),
    )
}

/// The app icon (as drawn at large sizes by tools/make-icon.ps1), for the welcome screen.
const APP_ICON_SVG: &str = r##"<svg class="app-icon" width="96" height="96" viewBox="0 0 64 64" aria-hidden="true">
<rect x="2" y="2" width="60" height="60" rx="12" fill="#1f2328"/>
<g stroke="#ffffff" stroke-width="4" stroke-linecap="round">
<line x1="16" y1="12" x2="13" y2="30"/><line x1="25" y1="12" x2="22" y2="30"/>
<line x1="10" y1="18" x2="28" y2="18"/><line x1="9" y1="25" x2="27" y2="25"/>
</g>
<rect x="33" y="15" width="21" height="7" rx="3.5" fill="#4493f8"/>
<g fill="#9198a1"><rect x="10" y="37" width="44" height="4.5" rx="2.25"/><rect x="10" y="45" width="38" height="4.5" rx="2.25"/><rect x="10" y="53" width="28" height="4.5" rx="2.25"/></g>
</svg>"##;

pub fn welcome(registered: bool) -> String {
    let register_button = if registered {
        r#"<button data-cmd="unregister">Remove from Explorer menu</button>"#
    } else {
        r#"<button data-cmd="register">Add to Explorer menu</button>"#
    };
    let body = format!(
        r#"<div class="welcome">
{APP_ICON_SVG}
<h1>ViewMark</h1>
<p class="hint">View Markdown files exactly as GitHub renders them. The view refreshes whenever the file changes.</p>
<div class="actions">
<button class="primary" data-cmd="open-dialog">Open a Markdown file…</button>
{register_button}
</div>
<p class="hint">You can also drop a <code>.md</code> file on this window, or right-click one in File Explorer and choose <strong>View with ViewMark</strong>.</p>
<table>
<thead><tr><th>Shortcut</th><th>Action</th></tr></thead>
<tbody>
<tr><td><kbd>Ctrl</kbd>+<kbd>O</kbd></td><td>Open a file</td></tr>
<tr><td><kbd>Ctrl</kbd>+<kbd>T</kbd></td><td>Show or hide the table of contents</td></tr>
<tr><td><kbd>F5</kbd></td><td>Reload</td></tr>
<tr><td><kbd>Ctrl</kbd>+<kbd>F</kbd></td><td>Find in page</td></tr>
<tr><td><kbd>Ctrl</kbd>+<kbd>P</kbd></td><td>Print</td></tr>
<tr><td><kbd>Ctrl</kbd>+<kbd>+</kbd> / <kbd>Ctrl</kbd>+<kbd>-</kbd> / <kbd>Ctrl</kbd>+<kbd>0</kbd></td><td>Zoom</td></tr>
<tr><td><kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd></td><td>Next or previous tab</td></tr>
<tr><td><kbd>Ctrl</kbd>+<kbd>W</kbd></td><td>Close the tab</td></tr>
</tbody>
</table>
</div>"#
    );
    page("ViewMark", &body, "", false)
}
