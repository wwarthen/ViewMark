// ViewMark page script: post-processes comrak output to match github.com
// (heading anchors, alert icons, syntax highlighting, Mermaid, math), keeps the
// scroll position across live reloads, and reports the outline to the TOC window.
(function () {
  "use strict";

  const send = (msg) => window.ipc.postMessage(JSON.stringify(msg));
  const content = () => document.getElementById("content");
  const icons = window.__VIEWMARK_ICONS || {};
  const dark = window.matchMedia("(prefers-color-scheme: dark)");

  // ---- Lazy loading of the large libraries -------------------------------------------
  const loaded = {};
  function loadScript(name, before) {
    if (!loaded[name]) {
      loaded[name] = new Promise((resolve, reject) => {
        if (before) before();
        const s = document.createElement("script");
        s.src = "/__viewmark/" + name;
        s.onload = resolve;
        s.onerror = () => reject(new Error("failed to load " + name));
        document.head.appendChild(s);
      });
    }
    return loaded[name];
  }

  // ---- Static post-processing (synchronous) ------------------------------------------
  function decorateHeadings(root) {
    root.querySelectorAll("h1, h2, h3, h4, h5, h6").forEach((h) => {
      const a = h.querySelector(":scope > a.anchor");
      if (!a) return;
      h.classList.add("heading-element");
      if (!a.querySelector(".octicon-link")) {
        const span = document.createElement("span");
        span.className = "octicon octicon-link";
        span.setAttribute("aria-hidden", "true");
        a.appendChild(span);
      }
      h.insertBefore(a, h.firstChild); // github.com places the anchor before the text
    });
  }

  function decorateAlerts(root) {
    root.querySelectorAll(".markdown-alert").forEach((div) => {
      const title = div.querySelector(".markdown-alert-title");
      if (!title || title.querySelector("svg")) return;
      const kind = [...div.classList].find((c) => c.startsWith("markdown-alert-"));
      const svg = icons[kind ? kind.slice("markdown-alert-".length) : ""];
      if (svg) title.insertAdjacentHTML("afterbegin", svg);
    });
  }

  function languageOf(code) {
    const cls = [...code.classList].find((c) => c.startsWith("language-"));
    return cls ? cls.slice("language-".length).toLowerCase() : "";
  }

  function highlight(root) {
    if (!window.hljs) return;
    root.querySelectorAll("pre > code[class*='language-']").forEach((code) => {
      const lang = languageOf(code);
      if (lang === "mermaid" || lang === "math" || code.hasAttribute("data-math-style")) return;
      if (code.dataset.highlighted || !hljs.getLanguage(lang)) return;
      try { hljs.highlightElement(code); } catch (_) { /* leave plain */ }
    });
  }

  // ---- Asynchronous renderers ---------------------------------------------------------
  let mermaidSeq = 0;
  async function renderMermaid(root) {
    const blocks = [...root.querySelectorAll("pre > code.language-mermaid")];
    if (!blocks.length) return;
    await loadScript("mermaid.min.js");
    const draw = (theme, source) => {
      mermaid.initialize({ startOnLoad: false, securityLevel: "strict", theme });
      return mermaid.render("viewmark-mermaid-" + ++mermaidSeq, source);
    };
    for (const code of blocks) {
      const pre = code.parentElement;
      const source = code.textContent;
      const div = document.createElement("div");
      div.className = "mermaid-diagram";
      div.dataset.source = source;
      try {
        const { svg } = await draw(dark.matches ? "dark" : "default", source);
        div.innerHTML = svg;
        if (dark.matches) {
          // Documents print in the light theme, so keep a light copy for the printer.
          div.firstElementChild.classList.add("mermaid-screen");
          const light = document.createElement("div");
          light.className = "mermaid-print";
          light.innerHTML = (await draw("default", source)).svg;
          div.appendChild(light);
        }
      } catch (e) {
        div.innerHTML = "";
        const err = document.createElement("pre");
        err.className = "render-error";
        err.textContent = "Unable to render Mermaid diagram:\n" + (e && e.message ? e.message : e);
        div.appendChild(err);
      }
      pre.replaceWith(div);
    }
  }

  async function renderMath(root) {
    const nodes = [...root.querySelectorAll("[data-math-style]")];
    if (!nodes.length) return;
    await loadScript("tex-svg-full.js", () => {
      window.MathJax = {
        startup: { typeset: false },
        svg: { fontCache: "local" },
        options: { enableMenu: false },
      };
    });
    await MathJax.startup.promise;
    if (!document.getElementById("MJX-SVG-styles")) {
      // tex2svg() does not add MathJax's stylesheet itself; without it the hidden
      // assistive MathML is shown next to every formula.
      document.head.appendChild(MathJax.svgStylesheet());
    }
    for (const node of nodes) {
      const display = node.getAttribute("data-math-style") === "display";
      const target = node.parentElement && node.parentElement.tagName === "PRE" ? node.parentElement : node;
      try {
        const out = await MathJax.tex2svgPromise(node.textContent, { display });
        const wrap = document.createElement(display ? "div" : "span");
        wrap.className = display ? "math-display" : "math-inline";
        wrap.appendChild(out);
        target.replaceWith(wrap);
      } catch (e) {
        node.classList.add("render-error");
      }
    }
  }

  // ---- Contents panel ------------------------------------------------------------------
  // An in-page panel listing the headings. It can float (drag the header, resize from the
  // corner) or dock to the left or right edge as a sidebar with a draggable divider.
  // Its state is kept in localStorage, which WebView2 stores in the user's profile.
  const TOC_KEY = "viewmark.toc";
  const toc = Object.assign(
    { visible: true, mode: "right", width: 280, x: null, y: 72, w: 300, h: 460 },
    (() => { try { return JSON.parse(localStorage.getItem(TOC_KEY)) || {}; } catch (_) { return {}; } })()
  );
  const saveToc = () => { try { localStorage.setItem(TOC_KEY, JSON.stringify(toc)); } catch (_) {} };

  const ICONS = {
    left: '<svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><rect x="1.75" y="2.75" width="12.5" height="10.5" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.5"/><rect x="2.5" y="3.5" width="4" height="9" fill="currentColor"/></svg>',
    float: '<svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><rect x="1.75" y="2.75" width="12.5" height="10.5" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.5"/><rect x="7" y="5.5" width="5" height="5" rx="0.5" fill="currentColor"/></svg>',
    right: '<svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><rect x="1.75" y="2.75" width="12.5" height="10.5" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.5"/><rect x="9.5" y="3.5" width="4" height="9" fill="currentColor"/></svg>',
    close: '<svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true"><path fill="currentColor" d="M3.72 3.72a.75.75 0 0 1 1.06 0L8 6.94l3.22-3.22a.749.749 0 0 1 1.275.326.749.749 0 0 1-.215.734L9.06 8l3.22 3.22a.749.749 0 0 1-.326 1.275.749.749 0 0 1-.734-.215L8 9.06l-3.22 3.22a.751.751 0 0 1-1.042-.018.751.751 0 0 1-.018-1.042L6.94 8 3.72 4.78a.75.75 0 0 1 0-1.06Z"/></svg>',
  };

  let panel = null, listEl = null, filterEl = null, emptyEl = null, tocButton = null;
  let headings = [];
  let items = [];
  let activeId = null;

  function buildPanel() {
    tocButton = document.getElementById("viewmark-toc-btn");
    if (!tocButton || panel) return; // only document pages have a contents panel
    panel = document.createElement("aside");
    panel.id = "viewmark-toc";
    panel.setAttribute("aria-label", "Table of contents");
    panel.innerHTML =
      '<div class="toc-header"><span class="toc-title">Contents</span><div class="toc-tools">' +
      '<button data-mode="left" title="Dock on the left">' + ICONS.left + "</button>" +
      '<button data-mode="float" title="Float">' + ICONS.float + "</button>" +
      '<button data-mode="right" title="Dock on the right">' + ICONS.right + "</button>" +
      '<button data-action="close" title="Close (Ctrl+T)">' + ICONS.close + "</button>" +
      "</div></div>" +
      '<div class="toc-filter"><input type="search" placeholder="Filter headings" spellcheck="false"></div>' +
      '<ul class="toc-list"></ul><div class="toc-empty"></div>' +
      '<div class="toc-divider" title="Drag to resize"></div><div class="toc-grip"></div>';
    document.body.appendChild(panel);
    listEl = panel.querySelector(".toc-list");
    filterEl = panel.querySelector("input");
    emptyEl = panel.querySelector(".toc-empty");

    tocButton.addEventListener("click", () => setTocVisible(!toc.visible));
    panel.querySelector(".toc-tools").addEventListener("click", (ev) => {
      const b = ev.target.closest("button");
      if (!b) return;
      if (b.dataset.action === "close") setTocVisible(false);
      else if (b.dataset.mode) { toc.mode = b.dataset.mode; saveToc(); layoutToc(); }
    });
    listEl.addEventListener("click", (ev) => {
      const li = ev.target.closest("li");
      if (li && scrollToId(li.dataset.id)) setActive(li.dataset.id);
    });
    filterEl.addEventListener("input", renderToc);
    filterEl.addEventListener("keydown", (ev) => {
      if (ev.key === "Escape" && filterEl.value) { ev.stopPropagation(); filterEl.value = ""; renderToc(); }
      else if (ev.key === "Enter") { const li = listEl.querySelector("li"); if (li) scrollToId(li.dataset.id); }
    });

    // Divider between a docked panel and the document.
    dragWith(panel.querySelector(".toc-divider"), (ev) => {
      toc.width = toc.mode === "left" ? ev.clientX : document.documentElement.clientWidth - ev.clientX;
      layoutToc();
    });
    // Moving and resizing the floating panel.
    let grab = null;
    dragWith(panel.querySelector(".toc-header"), (ev, start) => {
      if (toc.mode !== "float") return;
      if (start) grab = { dx: ev.clientX - panel.offsetLeft, dy: ev.clientY - panel.offsetTop };
      toc.x = ev.clientX - grab.dx;
      toc.y = ev.clientY - grab.dy;
      layoutToc();
    }, (ev) => !ev.target.closest("button"));
    let corner = null;
    dragWith(panel.querySelector(".toc-grip"), (ev, start) => {
      if (start) corner = { dx: panel.offsetWidth - ev.clientX, dy: panel.offsetHeight - ev.clientY };
      toc.w = ev.clientX + corner.dx;
      toc.h = ev.clientY + corner.dy;
      layoutToc();
    });
    window.addEventListener("resize", layoutToc);
    layoutToc();
  }

  // Pointer dragging helper: calls move(ev, isStart) while the pointer is held down.
  function dragWith(el, move, accept) {
    el.addEventListener("pointerdown", (ev) => {
      if (ev.button !== 0 || (accept && !accept(ev))) return;
      ev.preventDefault();
      el.setPointerCapture(ev.pointerId);
      document.documentElement.classList.add("viewmark-dragging");
      move(ev, true);
      const onMove = (e) => move(e, false);
      const onUp = () => {
        el.removeEventListener("pointermove", onMove);
        el.removeEventListener("pointerup", onUp);
        el.removeEventListener("pointercancel", onUp);
        document.documentElement.classList.remove("viewmark-dragging");
        saveToc();
      };
      el.addEventListener("pointermove", onMove);
      el.addEventListener("pointerup", onUp);
      el.addEventListener("pointercancel", onUp);
    });
  }

  const clamp = (v, lo, hi) => Math.max(lo, Math.min(hi, v));

  function layoutToc() {
    if (!panel) return;
    const root = document.documentElement.style;
    // Use the client area so a docked panel never covers the page's scrollbar.
    const vw = document.documentElement.clientWidth, vh = window.innerHeight;
    const scrollbar = window.innerWidth - vw;
    const mode = ["left", "right", "float"].includes(toc.mode) ? toc.mode : "right";
    panel.hidden = !toc.visible;
    panel.className = "mode-" + mode;
    panel.querySelectorAll("[data-mode]").forEach((b) => b.setAttribute("aria-pressed", String(b.dataset.mode === mode)));
    tocButton.setAttribute("aria-pressed", String(toc.visible));
    reportToc(mode);
    root.setProperty("--viewmark-dock-left", "0px");
    root.setProperty("--viewmark-dock-right", "0px");
    // Keeps the contents button clear of the document's scrollbar.
    root.setProperty("--viewmark-scrollbar", (document.body.offsetWidth - document.body.clientWidth) + "px");
    panel.style.cssText = "";
    if (mode === "float") {
      const w = clamp(toc.w, 200, Math.max(200, vw - 16));
      const h = clamp(toc.h, 160, Math.max(160, vh - 16));
      const x = clamp(toc.x == null ? vw - w - 72 : toc.x, 0, Math.max(0, vw - w));
      const y = clamp(toc.y, 0, Math.max(0, vh - 40));
      Object.assign(panel.style, { left: x + "px", top: y + "px", width: w + "px", height: h + "px" });
    } else {
      const width = clamp(toc.width, 160, Math.max(160, Math.min(640, vw * 0.6)));
      panel.style.width = width + "px";
      if (mode === "right") panel.style.right = scrollbar + "px";
      if (toc.visible) root.setProperty("--viewmark-dock-" + mode, width + "px");
    }
  }

  // Keeps the View menu's check marks in step with the panel.
  let reported = "";
  function reportToc(mode) {
    const state = JSON.stringify({ cmd: "toc-state", available: !!panel, visible: !!toc.visible, mode });
    if (state !== reported) { reported = state; window.ipc.postMessage(state); }
  }

  // Menu commands: "toggle", or a placement ("left", "float", "right"), which also shows it.
  function tocCommand(action) {
    if (!panel) return;
    if (action === "toggle") { setTocVisible(!toc.visible); return; }
    toc.mode = action;
    toc.visible = true;
    saveToc();
    layoutToc();
  }

  function setTocVisible(visible) {
    toc.visible = visible;
    saveToc();
    layoutToc();
    if (visible) setActive(activeId);
  }

  function renderToc() {
    if (!listEl) return;
    const q = filterEl.value.trim().toLowerCase();
    const minLevel = items.reduce((m, i) => Math.min(m, i.level), 6);
    listEl.textContent = "";
    let shown = 0;
    for (const item of items) {
      if (q && !item.text.toLowerCase().includes(q)) continue;
      const li = document.createElement("li");
      li.dataset.id = item.id;
      li.textContent = item.text || "(untitled)";
      li.title = item.text;
      li.className = (item.level === minLevel ? "top" : "") + (item.id === activeId ? " active" : "");
      li.style.paddingLeft = 12 + (q ? 0 : (item.level - minLevel) * 14) + "px";
      listEl.appendChild(li);
      shown++;
    }
    emptyEl.style.display = shown ? "none" : "block";
    emptyEl.textContent = items.length ? "No matching headings" : "No headings";
  }

  function setActive(id) {
    activeId = id;
    if (!listEl) return;
    for (const li of listEl.children) {
      const on = li.dataset.id === id;
      li.classList.toggle("active", on);
      if (on && toc.visible) {
        const r = li.getBoundingClientRect(), box = listEl.getBoundingClientRect();
        if (r.top < box.top || r.bottom > box.bottom) li.scrollIntoView({ block: "nearest" });
      }
    }
  }

  function publishToc() {
    headings = [...content().querySelectorAll("h1[id], h2[id], h3[id], h4[id], h5[id], h6[id]")];
    items = headings.map((h) => ({
      id: h.id,
      level: Number(h.tagName.substring(1)),
      text: h.textContent.trim(),
    }));
    activeId = null;
    renderToc();
    layoutToc(); // the scrollbar may have appeared or gone
    updateActive();
  }

  function updateActive() {
    let current = headings.length ? headings[0].id : null;
    for (const h of headings) {
      if (h.getBoundingClientRect().top <= 24) current = h.id;
      else break;
    }
    if (current !== activeId) setActive(current);
  }

  let scrollQueued = false;
  document.body.addEventListener("scroll", () => {
    if (scrollQueued) return;
    scrollQueued = true;
    requestAnimationFrame(() => { scrollQueued = false; updateActive(); });
  }, { passive: true });

  function findTarget(id) {
    if (!id) return null;
    return document.getElementById(id) ||
      (id.startsWith("user-content-") ? document.getElementById(id.slice(13)) : null) ||
      document.getElementsByName(id)[0] || null;
  }

  function scrollToId(id) {
    const el = findTarget(id);
    if (el) el.scrollIntoView({ block: "start" });
    return !!el;
  }

  // ---- Rendering pipeline ---------------------------------------------------------------
  let generation = 0;

  async function enhance(onSettled) {
    const root = content();
    const gen = ++generation;
    decorateHeadings(root);
    decorateAlerts(root);
    highlight(root);
    publishToc();
    try {
      await Promise.all([renderMermaid(root), renderMath(root)]);
    } catch (e) {
      console.error(e);
    }
    if (gen === generation && onSettled) onSettled();
    if (gen === generation) updateActive();
  }

  function initialHash() {
    if (!location.hash) return;
    const id = decodeURIComponent(location.hash.slice(1));
    scrollToId(id);
    return id;
  }

  // Replace the document body after the file changed on disk, keeping the reader's place.
  function update(html) {
    const scroller = document.body; // see viewer.css: the body scrolls, not the window
    const atBottom = scroller.scrollTop > 0 &&
      scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 4;
    const top = scroller.scrollTop;
    // Freeze the page height so the browser does not clamp the scroll position while
    // diagrams and math are re-rendered.
    const minHeight = scroller.scrollHeight;
    const root = content();
    root.style.minHeight = minHeight + "px";
    root.innerHTML = html;
    const restore = () => {
      scroller.scrollTop = atBottom ? scroller.scrollHeight : top;
    };
    restore();
    enhance(() => {
      root.style.minHeight = "";
      restore();
    });
    status("");
  }

  function status(text) {
    let bar = document.getElementById("viewmark-status");
    if (!bar) return;
    bar.textContent = text || "";
    bar.classList.toggle("visible", !!text);
  }

  // ---- Links, buttons and keys ------------------------------------------------------------
  document.addEventListener("click", onClick, true);
  function onClick(ev) {
    const btn = ev.target.closest && ev.target.closest("[data-cmd]");
    if (btn) {
      ev.preventDefault();
      send({ cmd: btn.dataset.cmd });
      return;
    }
    const a = ev.target.closest && ev.target.closest("a");
    if (!a) return;
    const raw = a.getAttribute("href") || a.getAttribute("xlink:href");
    if (raw == null || raw === "") return;
    ev.preventDefault();
    if (raw.startsWith("#")) {
      const id = decodeURIComponent(raw.slice(1));
      if (scrollToId(id)) history.replaceState(null, "", "#" + raw.slice(1));
      return;
    }
    let url;
    try { url = new URL(raw, location.href); } catch (_) { return; }
    if (url.origin === location.origin) {
      if (url.pathname === location.pathname) {
        scrollToId(decodeURIComponent(url.hash.slice(1)));
      } else {
        send({ cmd: "open-link", path: decodeURIComponent(url.pathname), hash: url.hash.slice(1), newTab: ev.ctrlKey || ev.button === 1 });
      }
    } else if (/^(https?|mailto):$/.test(url.protocol)) {
      send({ cmd: "open-external", url: url.href });
    }
  }

  window.addEventListener("wheel", (ev) => {
    if (!ev.ctrlKey) return;
    ev.preventDefault();
    send({ cmd: "zoom", step: ev.deltaY < 0 ? 1 : -1 });
  }, { passive: false });

  // Middle-click opens Markdown links in a new tab (and would otherwise ask for a new window).
  document.addEventListener("auxclick", (ev) => {
    if (!(ev.target.closest && ev.target.closest("a"))) return;
    ev.preventDefault();
    if (ev.button === 1) onClick(ev);
  }, true);

  let altAlone = false;
  document.addEventListener("keyup", (ev) => {
    if (ev.key === "Alt" && altAlone) {
      altAlone = false;
      ev.preventDefault();
      send({ cmd: "menu-key", key: "" });
    }
  });
  document.addEventListener("mousedown", () => { altAlone = false; }, true);

  document.addEventListener("keydown", (ev) => {
    const key = ev.key.toLowerCase();
    const ctrl = ev.ctrlKey && !ev.altKey;
    // WebView2 keeps Alt key presses to itself, so pass menu access keys on to the menu bar.
    altAlone = key === "alt" && !ev.repeat;
    if (ev.altKey && !ev.ctrlKey && !ev.shiftKey && ["f", "v", "h"].includes(key)) {
      ev.preventDefault();
      send({ cmd: "menu-key", key });
      return;
    }
    if (key === "f10" && !ev.ctrlKey && !ev.altKey) {
      ev.preventDefault();
      send({ cmd: "menu-key", key: "" });
      return;
    }
    // Zoom is handled by the app so the View menu shows the current level.
    if (ctrl && ["=", "+", "-", "_", "0"].includes(ev.key)) {
      ev.preventDefault();
      send({ cmd: "zoom", step: ev.key === "0" ? 0 : ev.key === "-" || ev.key === "_" ? -1 : 1 });
      return;
    }
    if (ctrl && key === "t") {
      ev.preventDefault();
      if (panel) setTocVisible(!toc.visible);
      return;
    }
    // Tabs.
    const ids = window.__VIEWMARK_MENU_IDS || {};
    let id = null;
    if (ctrl && key === "tab") id = ev.shiftKey ? ids.PREV_TAB : ids.NEXT_TAB;
    else if (ctrl && key === "pagedown") id = ids.NEXT_TAB;
    else if (ctrl && key === "pageup") id = ids.PREV_TAB;
    else if (ctrl && /^[1-9]$/.test(key)) {
      ev.preventDefault();
      send({ cmd: "tab-index", index: Number(key) - 1 });
      return;
    }
    if (id != null) {
      ev.preventDefault();
      send({ cmd: "command", id });
      return;
    }
    let cmd = null;
    if (ctrl && key === "o") cmd = "open-dialog";
    else if (ctrl && key === "w") cmd = "close";
    else if (key === "f5" || (ctrl && key === "r")) cmd = "reload";
    if (cmd) {
      ev.preventDefault();
      send({ cmd });
    }
  });

  window.__viewmark = { update, scrollToId, status, toc: tocCommand };

  function start() {
    if (!content()) return;
    // The body is the scroller (see viewer.css). Keyboard scrolling (arrows, Page Up/Down,
    // Space, Home/End) only reaches a scroller that has focus, so give it focus.
    document.body.tabIndex = -1;
    document.body.focus({ preventScroll: true });
    buildPanel();
    if (!panel) reportToc("right"); // no contents panel on this page
    const hashId = initialHash();
    enhance(() => { if (hashId) scrollToId(hashId); });
  }
  // The browser's own right-click menu (Back, Refresh, Save as, Inspect...) means nothing in a
  // viewer, so it is turned off. Text boxes keep it for cut and paste; Ctrl+C still copies.
  document.addEventListener("contextmenu", (ev) => {
    if (!ev.target.closest("input, textarea")) ev.preventDefault();
  });
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", start);
  else start();

  // Re-render diagrams when the system theme flips.
  dark.addEventListener("change", () => send({ cmd: "reload" }));
})();
