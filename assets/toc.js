// Table of contents window: shows the document outline, follows the reader's
// position and asks the main window to scroll when an entry is clicked.
(function () {
  "use strict";
  const send = (msg) => window.ipc.postMessage(JSON.stringify(msg));
  const list = document.getElementById("list");
  const filter = document.getElementById("filter");
  const empty = document.getElementById("empty");
  let items = [];
  let active = null;

  function render() {
    const q = filter.value.trim().toLowerCase();
    const minLevel = items.reduce((m, i) => Math.min(m, i.level), 6);
    list.textContent = "";
    let shown = 0;
    for (const item of items) {
      if (q && !item.text.toLowerCase().includes(q)) continue;
      const li = document.createElement("li");
      li.className = "l" + (item.level - minLevel + 1) + (item.id === active ? " active" : "");
      li.dataset.id = item.id;
      const a = document.createElement("a");
      a.textContent = item.text || "(untitled)";
      a.title = item.text;
      a.style.paddingLeft = 12 + (q ? 0 : (item.level - minLevel) * 14) + "px";
      li.appendChild(a);
      list.appendChild(li);
      shown++;
    }
    empty.style.display = shown ? "none" : "block";
    empty.textContent = items.length ? "No matching headings" : "No headings";
  }

  function setActive(id) {
    active = id;
    let current = null;
    for (const li of list.children) {
      const on = li.dataset.id === id;
      li.classList.toggle("active", on);
      if (on) current = li;
    }
    if (current) current.scrollIntoView({ block: "nearest" });
  }

  list.addEventListener("click", (ev) => {
    const li = ev.target.closest("li");
    if (li) send({ cmd: "goto", id: li.dataset.id });
  });
  filter.addEventListener("input", render);

  document.addEventListener("keydown", (ev) => {
    const key = ev.key.toLowerCase();
    if (ev.ctrlKey && key === "t") { ev.preventDefault(); send({ cmd: "toggle-toc" }); }
    else if (key === "escape") {
      if (filter.value) { filter.value = ""; render(); }
      else send({ cmd: "toggle-toc" });
    } else if (key === "enter" && document.activeElement === filter) {
      const first = list.querySelector("li");
      if (first) send({ cmd: "goto", id: first.dataset.id });
    }
  });

  window.__toc = {
    set(newItems) { items = newItems || []; render(); setActive(active); },
    active: setActive,
  };
  send({ cmd: "toc-ready" });
})();
