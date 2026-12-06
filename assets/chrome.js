// ViewMark title bar pages: the tab strip (in the title bar) and the menu row below it.
// The app sends state with __chrome.*; user actions go back over IPC.
(function () {
  "use strict";

  const send = (msg) => window.ipc.postMessage(JSON.stringify(msg));
  const part = document.body.className;
  const ids = window.__VIEWMARK_MENU_IDS;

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
    else if (ctrl && key === "p") id = ids.PRINT;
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
  // The app icon at 16 px, drawn from the same pixel layouts as tools/make-icon.ps1. The
  // layout matching the display scale is used (24 device pixels at 150%, and so on) so its
  // edges fall on whole pixels.
  const ICON_LAYOUTS = {
    16: { hash: [[3, 2, 1, 6], [6, 2, 1, 6], [2, 3, 6, 1], [2, 6, 6, 1]], bar: [9, 4, 5, 2],
          lines: [[2, 9, 12, 1], [2, 11, 10, 1], [2, 13, 7, 1]], radius: 3 },
    20: { hash: [[4, 3, 1, 7], [7, 3, 1, 7], [3, 4, 6, 1], [3, 7, 6, 1]], bar: [11, 5, 6, 2],
          lines: [[3, 12, 14, 1], [3, 14, 12, 1], [3, 16, 9, 1]], radius: 4 },
    24: { hash: [[4, 3, 2, 9], [9, 3, 2, 9], [3, 4, 9, 2], [3, 9, 9, 2]], bar: [14, 6, 7, 3],
          lines: [[3, 14, 18, 2], [3, 17, 15, 2], [3, 20, 11, 2]], radius: 4.5 },
  };
  function appIcon() {
    const ratio = window.devicePixelRatio || 1;
    const size = ratio >= 1.75 ? 16 : ratio >= 1.375 ? 24 : ratio >= 1.125 ? 20 : 16;
    const l = ICON_LAYOUTS[size];
    const rect = (r, fill) => `<rect x="${r[0]}" y="${r[1]}" width="${r[2]}" height="${r[3]}" fill="${fill}"/>`;
    return `<svg class="icon app-icon" width="16" height="16" viewBox="0 0 ${size} ${size}" aria-hidden="true">` +
      `<rect width="${size}" height="${size}" rx="${l.radius}" fill="#1f2328"/>` +
      `<g shape-rendering="crispEdges">` + l.hash.map((r) => rect(r, "#ffffff")).join("") +
      rect(l.bar, "#4493f8") + l.lines.map((r) => rect(r, "#9198a1")).join("") + `</g></svg>`;
  }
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
      appIcon() + `<span class="title">${escapeHtml(t.title)}</span>` +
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

  // Title bar state from the app: whether the window is active and the top resize band height.
  function setFrame(state) {
    document.body.classList.toggle("inactive", !state.active);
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

  // The row's exact height in CSS pixels. The page's own viewport is rounded up to whole
  // pixels, which would push the bottom line out of view at some scales.
  function setHeight(px) {
    document.body.style.height = px + "px";
    reportLayout();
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

  window.__chrome = { setTabs, setOpen, setHeight, reportLayout, setFrame };
  if (part === "tabs") startTabs(); else startMenubar();
  send({ cmd: "chrome-ready", part });
})();
