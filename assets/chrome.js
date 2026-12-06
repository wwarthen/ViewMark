// GFM Viewer title bar pages: the tab strip (in the title bar) and the menu row below it.
// The app sends state with __chrome.*; user actions go back over IPC.
(function () {
  "use strict";

  const send = (msg) => window.ipc.postMessage(JSON.stringify(msg));
  const part = document.body.className;
  const ids = window.__GFMV_MENU_IDS;

  // ---- Keyboard shortcuts (the same as in documents) --------------------------------------
  let altAlone = false;
  document.addEventListener("keydown", (ev) => {
    const key = ev.key.toLowerCase();
    const ctrl = ev.ctrlKey && !ev.altKey;
    altAlone = key === "alt" && !ev.repeat;
    if (key === "alt") document.body.classList.add("keys");
    let id = null;
    if (ev.altKey && !ev.ctrlKey && !ev.shiftKey && ["f", "v", "h"].includes(key)) {
      send({ cmd: "menu-key", key });
    } else if (key === "f10" && !ev.ctrlKey && !ev.altKey) {
      send({ cmd: "menu-key", key: "" });
    } else if (ctrl && key === "tab") id = ev.shiftKey ? ids.PREV_TAB : ids.NEXT_TAB;
    else if (ctrl && key === "pagedown") id = ids.NEXT_TAB;
    else if (ctrl && key === "pageup") id = ids.PREV_TAB;
    else if (ctrl && /^[1-9]$/.test(key)) send({ cmd: "tab-index", index: Number(key) - 1 });
    else if (ctrl && (key === "=" || key === "+")) id = ids.ZOOM_IN;
    else if (ctrl && (key === "-" || key === "_")) id = ids.ZOOM_OUT;
    else if (ctrl && key === "0") id = ids.ZOOM_RESET;
    else if (ctrl && key === "o") id = ids.OPEN;
    else if (ctrl && key === "w") id = ids.CLOSE;
    else if (ctrl && key === "t") id = ids.TOC;
    else if (ctrl && key === "f") id = ids.FIND;
    else if (key === "f5" || (ctrl && key === "r")) id = ids.RELOAD;
    else return;
    ev.preventDefault();
    if (id != null) send({ cmd: "command", id });
  });
  document.addEventListener("keyup", (ev) => {
    if (ev.key !== "Alt") return;
    document.body.classList.remove("keys");
    if (altAlone) {
      altAlone = false;
      ev.preventDefault();
      send({ cmd: "menu-key", key: "" });
    }
  });
  document.addEventListener("mousedown", () => { altAlone = false; }, true);
  window.addEventListener("blur", () => document.body.classList.remove("keys"));
  document.addEventListener("contextmenu", (ev) => {
    if (part !== "tabs" || ev.target.closest(".tab, #add")) ev.preventDefault();
  });

  // ---- Tab strip ----------------------------------------------------------------------------
  const ICON = '<svg class="icon" width="16" height="16" viewBox="0 0 16 16" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.1" stroke-linejoin="round"><path d="M3.5 1.5h5.75L12.5 4.75v9.75h-9z"/><path d="M9 1.5v3.5h3.5"/><path d="M5.25 12V8.25l1.25 1.5 1.25-1.5V12M9.75 8.25V12m-1.1-1.1 1.1 1.1 1.1-1.1"/></svg>';
  const CLOSE = '<svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"><path d="M3.72 3.72a.75.75 0 0 1 1.06 0L8 6.94l3.22-3.22a.749.749 0 0 1 1.275.326.749.749 0 0 1-.215.734L9.06 8l3.22 3.22a.749.749 0 0 1-.326 1.275.749.749 0 0 1-.734-.215L8 9.06l-3.22 3.22a.751.751 0 0 1-1.042-.018.751.751 0 0 1-.018-1.042L6.94 8 3.72 4.78a.75.75 0 0 1 0-1.06Z"></path></svg>';
  const PLUS = '<svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true"><path d="M7.75 2a.75.75 0 0 1 .75.75V7h4.25a.75.75 0 0 1 0 1.5H8.5v4.25a.75.75 0 0 1-1.5 0V8.5H2.75a.75.75 0 0 1 0-1.5H7V2.75A.75.75 0 0 1 7.75 2Z"></path></svg>';

  function escapeHtml(s) {
    return s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
  }

  let drag = null; // tab being dragged to a new position

  function setTabs(list) {
    if (drag) return; // the app sends the new order when the drag ends
    const strip = document.getElementById("tabs");
    strip.innerHTML = list.map((t) =>
      `<div class="tab${t.active ? " active" : ""}" data-id="${t.id}" role="tab" aria-selected="${t.active}" title="${escapeHtml(t.tooltip)}">` +
      ICON + `<span class="title">${escapeHtml(t.title)}</span>` +
      `<button class="close" tabindex="-1" title="Close tab (Ctrl+W)" aria-label="Close tab">${CLOSE}</button></div>`
    ).join("");
    const active = strip.querySelector(".tab.active");
    if (active) active.scrollIntoView({ block: "nearest", inline: "nearest" });
  }

  function startTabs() {
    document.getElementById("add").innerHTML = PLUS;
    const grip = document.createElement("div");
    grip.id = "grip";
    grip.innerHTML = '<div class="corner"></div>';
    document.body.appendChild(grip);
    grip.addEventListener("mousedown", (ev) => {
      if (ev.button !== 0) return;
      ev.preventDefault();
      send({ cmd: "resize-top", edge: ev.target.classList.contains("corner") ? "left" : "top" });
    });
    document.getElementById("add").addEventListener("click", () => send({ cmd: "command", id: ids.OPEN }));
    const strip = document.getElementById("tabs");

    strip.addEventListener("pointerdown", (ev) => {
      const tab = ev.target.closest(".tab");
      if (!tab) return;
      const id = Number(tab.dataset.id);
      if (ev.button === 1) { ev.preventDefault(); send({ cmd: "tab-close", id }); return; }
      if (ev.button !== 0 || ev.target.closest(".close")) return;
      send({ cmd: "tab-select", id });
      drag = { tab, id, startX: ev.clientX, moved: false, pointer: ev.pointerId };
      tab.setPointerCapture(ev.pointerId);
    });
    strip.addEventListener("pointermove", (ev) => {
      if (!drag || ev.pointerId !== drag.pointer) return;
      const dx = ev.clientX - drag.startX;
      if (!drag.moved && Math.abs(dx) < 6) return;
      drag.moved = true;
      drag.tab.classList.add("dragging");
      drag.tab.style.transform = `translateX(${dx}px)`;
    });
    const endDrag = (ev) => {
      if (!drag || ev.pointerId !== drag.pointer) return;
      const d = drag;
      drag = null;
      d.tab.classList.remove("dragging");
      d.tab.style.transform = "";
      if (!d.moved) return;
      // New position: the number of other tabs whose centre is left of the dragged tab's centre.
      const rect = d.tab.getBoundingClientRect();
      const centre = rect.left + rect.width / 2 + (ev.clientX - d.startX);
      const others = [...strip.querySelectorAll(".tab")].filter((t) => t !== d.tab);
      const to = others.filter((t) => { const r = t.getBoundingClientRect(); return r.left + r.width / 2 < centre; }).length;
      send({ cmd: "tab-move", id: d.id, to });
    };
    strip.addEventListener("pointerup", endDrag);
    strip.addEventListener("pointercancel", endDrag);
    strip.addEventListener("click", (ev) => {
      const close = ev.target.closest(".close");
      if (close) send({ cmd: "tab-close", id: Number(close.closest(".tab").dataset.id) });
    });
    strip.addEventListener("auxclick", (ev) => ev.preventDefault());
    strip.addEventListener("wheel", (ev) => { strip.scrollLeft += ev.deltaY || ev.deltaX; }, { passive: true });
  }

  function luminance(hex) {
    const n = parseInt(hex.slice(1), 16);
    const c = [n >> 16, (n >> 8) & 255, n & 255].map((v) => {
      v /= 255;
      return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4);
    });
    return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
  }

  // Title bar state from the app: accent color (when Windows shows it on title bars and the
  // window is active), whether the window is active, and the top resize band height.
  function setFrame(state) {
    const body = document.body;
    body.classList.toggle("inactive", !state.active);
    if (state.accent) {
      body.style.setProperty("--strip-text", luminance(state.accent) > 0.4 ? "#000000" : "#ffffff");
      body.style.setProperty("--hover", luminance(state.accent) > 0.4 ? "rgba(0,0,0,0.08)" : "rgba(255,255,255,0.12)");
    } else {
      body.style.removeProperty("--strip-text");
      body.style.removeProperty("--hover");
    }
    const grip = document.getElementById("grip");
    if (grip) grip.style.height = (state.grip || 0) + "px";
  }

  // ---- Menu row -----------------------------------------------------------------------------
  function reportLayout() {
    const rects = [...document.querySelectorAll(".menu")].map((m) => {
      const r = m.getBoundingClientRect();
      return [r.left, r.top, r.right, r.bottom];
    });
    send({ cmd: "menu-layout", rects });
  }

  function setOpen(index) {
    document.querySelectorAll(".menu").forEach((m, i) => m.classList.toggle("open", i === index));
  }

  function startMenubar() {
    document.querySelectorAll(".menu").forEach((m, i) => {
      m.addEventListener("mousedown", (ev) => {
        if (ev.button !== 0) return;
        ev.preventDefault();
        send({ cmd: "menu-open", index: i });
      });
    });
    window.addEventListener("resize", reportLayout);
    document.fonts.ready.then(reportLayout);
    reportLayout();
  }

  window.__chrome = { setTabs, setOpen, reportLayout, setFrame };
  if (part === "tabs") startTabs(); else startMenubar();
  send({ cmd: "chrome-ready", part });
})();
