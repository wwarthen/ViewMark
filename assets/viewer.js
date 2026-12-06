// GFM Viewer page script: post-processes comrak output to match github.com
// (heading anchors, alert icons, syntax highlighting, Mermaid, math), keeps the
// scroll position across live reloads, and reports the outline to the TOC window.
(function () {
  "use strict";

  const send = (msg) => window.ipc.postMessage(JSON.stringify(msg));
  const content = () => document.getElementById("content");
  const icons = window.__GFMV_ICONS || {};
  const dark = window.matchMedia("(prefers-color-scheme: dark)");

  // ---- Lazy loading of the large libraries -------------------------------------------
  const loaded = {};
  function loadScript(name, before) {
    if (!loaded[name]) {
      loaded[name] = new Promise((resolve, reject) => {
        if (before) before();
        const s = document.createElement("script");
        s.src = "/__gfmv/" + name;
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
    mermaid.initialize({
      startOnLoad: false,
      securityLevel: "strict",
      theme: dark.matches ? "dark" : "default",
    });
    for (const code of blocks) {
      const pre = code.parentElement;
      const source = code.textContent;
      const div = document.createElement("div");
      div.className = "mermaid-diagram";
      div.dataset.source = source;
      try {
        const { svg } = await mermaid.render("gfmv-mermaid-" + ++mermaidSeq, source);
        div.innerHTML = svg;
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

  // ---- Outline for the TOC window -----------------------------------------------------
  let headings = [];
  let activeId = null;

  function publishToc() {
    headings = [...content().querySelectorAll("h1[id], h2[id], h3[id], h4[id], h5[id], h6[id]")];
    const items = headings.map((h) => ({
      id: h.id,
      level: Number(h.tagName.substring(1)),
      text: h.textContent.trim(),
    }));
    activeId = null;
    send({ cmd: "toc", items });
    updateActive();
  }

  function updateActive() {
    let current = headings.length ? headings[0].id : null;
    for (const h of headings) {
      if (h.getBoundingClientRect().top <= 24) current = h.id;
      else break;
    }
    if (current !== activeId) {
      activeId = current;
      send({ cmd: "active", id: current });
    }
  }

  let scrollQueued = false;
  window.addEventListener("scroll", () => {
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
    const scroller = document.scrollingElement;
    const atBottom = scroller.scrollTop > 0 &&
      scroller.scrollTop + window.innerHeight >= scroller.scrollHeight - 4;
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
    let bar = document.getElementById("gfmv-status");
    if (!bar) return;
    bar.textContent = text || "";
    bar.classList.toggle("visible", !!text);
  }

  // ---- Links, buttons and keys ------------------------------------------------------------
  document.addEventListener("click", (ev) => {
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
        send({ cmd: "open-link", path: decodeURIComponent(url.pathname), hash: url.hash.slice(1) });
      }
    } else if (/^(https?|mailto):$/.test(url.protocol)) {
      send({ cmd: "open-external", url: url.href });
    }
  }, true);

  // Middle-click and ctrl-click would otherwise ask for a new window.
  document.addEventListener("auxclick", (ev) => {
    if (ev.target.closest && ev.target.closest("a")) ev.preventDefault();
  }, true);

  document.addEventListener("keydown", (ev) => {
    const key = ev.key.toLowerCase();
    const ctrl = ev.ctrlKey && !ev.altKey;
    let cmd = null;
    if (ctrl && key === "o") cmd = "open-dialog";
    else if (ctrl && key === "t") cmd = "toggle-toc";
    else if (ctrl && key === "w") cmd = "close";
    else if (key === "f5" || (ctrl && key === "r")) cmd = "reload";
    else if (key === "escape") cmd = "escape";
    if (cmd) {
      ev.preventDefault();
      send({ cmd });
    }
  });

  function tocState(visible) {
    const btn = document.getElementById("gfmv-toc-btn");
    if (btn) btn.setAttribute("aria-pressed", String(!!visible));
  }

  window.__gfmv = { update, scrollToId, status, tocState };

  function start() {
    if (!content()) return;
    const hashId = initialHash();
    enhance(() => { if (hashId) scrollToId(hashId); });
  }
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", start);
  else start();

  // Re-render diagrams when the system theme flips.
  dark.addEventListener("change", () => send({ cmd: "reload" }));
})();
