# GFM Viewer

A standalone Windows viewer for GitHub Flavored Markdown. It renders a file the way github.com
does, refreshes automatically when the file changes on disk, and has a floating table of
contents window.

## Features

- **GitHub rendering.** Markdown is converted by [comrak](https://github.com/kivikakk/comrak), a
  Rust port of GitHub's `cmark-gfm`, with GitHub's extensions: tables, task lists,
  strikethrough, autolinks, footnotes, alerts (`> [!NOTE]`), emoji shortcodes, math, heading
  anchors and front matter. The page uses GitHub's own stylesheet
  ([github-markdown-css](https://github.com/sindresorhus/github-markdown-css)) and follows the
  Windows light or dark theme.
- **Code, diagrams and math.** Code blocks are highlighted with highlight.js using GitHub's
  themes, ` ```mermaid ` blocks are drawn with Mermaid, and `$…$`, `$$…$$` and ` ```math `
  are typeset with MathJax, all offline.
- **Live refresh.** The file's folder is watched, so saves from any editor (including ones
  that save by renaming a temporary file) update the view in place without losing the scroll
  position. If you are at the bottom of the document, the view stays at the bottom.
- **Table of contents.** A contents panel lists the headings. It can be docked on the left
  or right as a sidebar (drag the divider to resize it) or float over the page (drag its
  header to move it, the corner to resize it); the buttons in its header switch between these.
  Toggle it with the button at the top right of the page or <kbd>Ctrl</kbd>+<kbd>T</kbd>. It
  highlights the section you are reading, jumps to a heading when clicked, has a filter box,
  and remembers its layout.
- **Links.** Relative links to other Markdown files open in the viewer (including `#heading`
  fragments). Links to folders open their README. Web links open in your browser. As on GitHub,
  a link or image path starting with `/` resolves from the root of the git repository.
- **Explorer integration.** "View with GFM Viewer" in the File Explorer context menu for
  `.md`, `.markdown` and similar files, and an entry in "Open with".
- **One file.** Everything (styles, scripts, icon) is embedded in `gfmviewer.exe`. The
  only runtime requirement is the Microsoft Edge WebView2 Runtime, which is part of Windows 10
  and 11. No .NET and no Visual C++ Redistributable are needed.

## Using it

```powershell
gfmviewer.exe path\to\README.md
```

Or start it without arguments and use **Open a Markdown file…**, or drop a file on the window.

Every command is also on the **File**, **View** and **Help** menus, which show the shortcut keys and the
current state of the contents panel and zoom level. Press <kbd>Alt</kbd> or <kbd>F10</kbd> (or <kbd>Alt</kbd> plus the
underlined letter) to use the menu bar from the keyboard.

| Shortcut | Action |
| --- | --- |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | Open a file |
| <kbd>Ctrl</kbd>+<kbd>T</kbd> | Show or hide the table of contents |
| <kbd>F5</kbd> | Reload |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> | Find in page |
| <kbd>Ctrl</kbd>+<kbd>+</kbd> / <kbd>-</kbd> / <kbd>0</kbd> | Zoom |
| <kbd>Ctrl</kbd>+<kbd>W</kbd> | Close |
| <kbd>Alt</kbd> / <kbd>F10</kbd> | Menu bar |

### Adding it to File Explorer

Put `gfmviewer.exe` where you want to keep it (for example `%LOCALAPPDATA%\Programs\GFMViewer`),
run it once without a file, and click **Add to Explorer menu**. Or from a terminal:

```powershell
gfmviewer.exe --register
```

`--unregister` removes it again. Registration is per user (HKCU), so it needs no administrator
rights. It records the exe's current location, so register again if you move it. On Windows 11
the entry appears under **Show more options** (or <kbd>Shift</kbd>+right-click), because the
new compact menu only accepts packaged apps.

Settings and the WebView2 cache are kept in `%LOCALAPPDATA%\GFMViewer`.

## Building

Requirements:

- Rust (stable, `x86_64-pc-windows-msvc`), installed with [rustup](https://rustup.rs).
- Visual Studio 2022 or later (Community is fine) or the Build Tools, with the
  **Desktop development with C++** workload, which provides the linker, the Windows SDK and the
  resource compiler used to embed the icon.

```powershell
cargo build --release
```

The result is `target\release\gfmviewer.exe` (about 8 MB). `cargo test` runs the unit tests.

If cargo reports `link.exe not found` or `cannot open file 'ucrt.lib'`, the Windows SDK's
registry entry is missing. Repairing the Windows SDK component in the Visual Studio Installer
fixes it; until then, load the build environment into the current PowerShell first:

```powershell
. .\tools\msvc-env.ps1
```

### Project layout

| Path | Purpose |
| --- | --- |
| `src/main.rs` | Windows, event loop, file watching, IPC with the pages, link handling |
| `src/menu.rs` | Native menu bar (File, View, Help) |
| `src/render.rs` | Markdown to HTML with GitHub's options, HTML tag filtering |
| `src/assets.rs` | Embedded web assets, page templates, content security policy |
| `src/shell.rs` | Explorer registration, open dialog, opening links |
| `src/settings.rs` | Saved window position and zoom level |
| `assets/viewer.js` | Page script: anchors, alert icons, highlighting, Mermaid, math, scroll keeping, contents panel |
| `assets/vendor/` | Third-party web assets (see below) |
| `samples/` | Test documents covering every feature |
| `tools/make-icon.ps1` | Regenerates `assets/app.ico` |

### Updating the bundled web assets

The files in `assets/vendor` and `assets/octicons` come from npm via jsDelivr:

| File | Package |
| --- | --- |
| `github-markdown.css` | `github-markdown-css@5` |
| `highlight.min.js`, `hljs-github*.min.css` | `@highlightjs/cdn-assets@11` |
| `mermaid.min.js` | `mermaid@11` (`dist/mermaid.min.js`) |
| `tex-svg-full.js` | `mathjax@3` (`es5/tex-svg-full.js`) |
| `assets/octicons/*.svg` | `@primer/octicons@19` (`build/svg`) |

Download newer versions over the old files and rebuild. Their licenses are next to them.

## Security

Markdown files can contain raw HTML. As on GitHub, `<script>`, `<style>`, `<iframe>` and
similar tags are removed, and a content security policy only lets the viewer's own embedded
scripts run, so a document cannot run code. Links to programs or scripts are shown in File
Explorer rather than started.
