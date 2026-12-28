// The log: lines above the console's level hidden, types and words filtered.
function renderLogBar() {
  const counts = {};
  for (const row of $("logLines").children) if (!row.hidden) counts[row.classList[1]] = (counts[row.classList[1]] || 0) + 1;
  const chip = (t) => `<button class="chip ${t}" data-a="type" data-v="${t}" aria-pressed="${!S.hide.has(t)}">${esc(typeNames[t])} <span>${counts[t] || 0}</span></button>`;
  const chips = `<div class="chips">${Object.keys(typeNames).map(chip).join("")}</div>`;
  if (!document.activeElement || !$("logBar").contains(document.activeElement)) $("logBar").innerHTML = chips + `<span class="gap"></span>` + filterBox("log");
  else $("logBar").querySelector(".chips").outerHTML = chips;
}
const matchLine = (row) => row.classList.toggle("nq", !!S.q.log && !row.textContent.toLowerCase().includes(S.q.log.toLowerCase()));
function takeLog(data) {
  logSeq = data.seq;
  const box = $("logLines"),
    levels = ["key", "normal", "verbose"],
    most = levels.indexOf(data.level),
    hide = (row) => (row.hidden = levels.indexOf(row.dataset.level) > most),
    near = box.scrollTop + box.clientHeight >= box.scrollHeight - 8;
  // A new level shows or hides the lines already here.
  if (data.level !== logLevel) for (const row of box.children) hide(row);
  logLevel = data.level;
  for (const line of data.lines) {
    const row = document.createElement("div");
    row.className = "ll " + line.type;
    row.dataset.level = line.level;
    row.innerHTML = `<span class="tm">${esc(line.time)}</span><span class="ty">${esc(typeNames[line.type] || "")}</span><span class="tx">${esc(line.text)}</span>`;
    hide(row);
    matchLine(row);
    box.append(row);
  }
  while (box.children.length > keptLines) box.firstChild.remove();
  if (near) box.scrollTop = box.scrollHeight;
  if (S.v === "log" && data.lines.length) renderLogBar();
}

// Pointer: one menu feeds the pane, Options, right click and long press.
// Where the last-clicked control sits, for the menu it opens.
let opener = { x: 0, y: 0 },
  // What had focus before the menu, to take it back.
  menuFrom = null,
  // Phones: an open menu's history entry lets Back close it.
  menuEntry = false,
  menuPop = false,
  scrimPressed = false;
const menuHeld = () => !!(history.state && history.state.menu);
// The entry keeps the folder's count, for Back.
function holdMenu() {
  if (!narrow.matches || menuEntry || menuPop) return;
  if (!menuHeld()) history.pushState({ ...history.state, menu: true }, "");
  menuEntry = true;
}
// Gives the entry back unless a folder took its place.
function releaseMenu() {
  if (!menuEntry) return;
  menuEntry = false;
  if (!menuHeld()) return;
  menuPop = true;
  history.back();
}
// Whether a step back was the menu's own.
function menuPopped() {
  if (menuPop) return !(menuPop = false);
  if (menuEntry) {
    menuEntry = false;
    hideMenu();
    return true;
  }
  // Forward onto a closed menu's entry steps off it again.
  if (!menuHeld()) return false;
  menuPop = true;
  history.back();
  return true;
}
// Acts may end with a note, shown on the row.
function openMenu(acts, title, x, y) {
  if (!acts.length) return;
  const m = $("menu");
  if (!m.contains(document.activeElement)) menuFrom = document.activeElement;
  holdMenu();
  scrimPressed = false;
  menuActs = acts;
  m.innerHTML =
    (title ? `<div class="mh">${esc(title)}</div>` : "") +
    acts
      .map(
        (a, n) =>
          (n && a[3] === "d" && acts[n - 1][3] !== "d" ? "<hr>" : "") +
          `<button role="menuitem" data-n="${n}" class="${a[3] || ""}"${a[4] ? " disabled" : ""}${a[5] ? ' aria-checked="true"' : ""}><span>${esc(a[0])}</span>${a[1] ? `<kbd>${esc(a[1])}</kbd>` : ""}${a[6] ? `<small>${esc(a[6])}</small>` : ""}</button>`,
      )
      .join("");
  m.hidden = false;
  $("scrim").hidden = !narrow.matches;
  const r = m.getBoundingClientRect();
  m.style.left = Math.max(8, Math.min(x, innerWidth - r.width - 8)) + "px";
  m.style.top = Math.max(8, Math.min(y, innerHeight - r.height - 8)) + "px";
  const first = m.querySelector("button:not(:disabled)");
  if (first) first.focus();
}
const menuAt = (el, acts) => {
  const r = el.getBoundingClientRect();
  openMenu(acts, "", r.left, r.bottom + 4);
};
function hideMenu() {
  const inside = $("menu").contains(document.activeElement);
  $("menu").hidden = $("scrim").hidden = true;
  if (inside && menuFrom && menuFrom.isConnected) menuFrom.focus({ preventScroll: true });
}
function closeMenu() {
  hideMenu();
  releaseMenu();
}
$("menu").addEventListener("click", (e) => {
  const b = e.target.closest("[data-n]");
  if (!b) return;
  const box = $("menu").getBoundingClientRect();
  opener = { x: box.left, y: box.top };
  hideMenu();
  menuActs[b.dataset.n][2]();
  // A menu the act opened keeps the entry.
  if ($("menu").hidden) releaseMenu();
});
// Tapping a phone's dimmed page closes the menu, nothing else.
document.addEventListener("pointerdown", (e) => !$("menu").hidden && !e.target.closest("#menu, #scrim") && closeMenu(), true);
// The opening long press lifts here; only a fresh tap closes.
$("scrim").addEventListener("pointerdown", () => (scrimPressed = true));
$("scrim").addEventListener("click", () => scrimPressed && closeMenu());
function pickRow(node) {
  if (node.matches(".ar")) S.cursor.activity = node.dataset.key;
  else {
    const key = keyOf(rows[node.sectionRowIndex]);
    if (!S.sel.has(key)) S.sel = new Set(narrow.matches ? [] : [key]);
    S.cursor[S.v] = key;
    paintSel();
  }
}
// Files on a phone: rows open at a tap.
const tapping = () => S.v === "files" && narrow.matches;
function toggle(key) {
  S.sel.has(key) ? S.sel.delete(key) : S.sel.add(key);
  S.cursor[S.v] = key;
  paintSel();
}
// A running upload's or install's menu holds only Cancel.
function tapRow(tr, e) {
  const r = rows[tr.sectionRowIndex];
  if (r.job) rowOptions(r, e.clientX, e.clientY);
  else if (S.sel.size) toggle(r.name);
  else openRow(r);
}
function longPress(at) {
  const tr = at.target.closest("#list tbody tr");
  if (tr && tapping() && !at.target.closest("[data-a]") && !rows[tr.sectionRowIndex].job) toggle(rows[tr.sectionRowIndex].name);
  else rowMenu(at);
}
function rowMenu(e) {
  const node = e.target.closest("tbody tr, .ar[data-key]");
  if (!node) return;
  if (S.v === "homebrew" || S.v === "store") return storeMenu(e);
  if (tapping() && !node.matches(".ar")) return rowOptions(rows[node.sectionRowIndex], e.clientX, e.clientY);
  pickRow(node);
  if (!node.matches(".ar")) return openMenu(paneActs(), $("paneTitle").textContent, e.clientX, e.clientY);
  const item = activityRow(node.dataset.key);
  if (S.v === "activity") renderActivity(), renderPane();
  openMenu(activityActions(item), item ? nameOf(item.name) : "", e.clientX, e.clientY);
}
function range(to) {
  const from = Math.max(0, curIndex()),
    [a, b] = from < to ? [from, to] : [to, from];
  rows.slice(a, b + 1).filter((r) => !r.job).forEach((r) => S.sel.add(keyOf(r)));
}
function moveCursor(step, extend, only) {
  const to = Math.max(0, Math.min(rows.length - 1, Math.max(0, curIndex()) + step)),
    key = keyOf(rows[to]);
  if (S.v === "activity") {
    S.cursor.activity = key;
    return renderActivity(), renderPane();
  }
  if (extend && S.v === "files") range(to);
  else if (!only) S.sel = new Set([key]);
  S.cursor[S.v] = key;
  paintSel();
  const tr = $("list").querySelector("tbody").rows[to];
  if (tr) tr.scrollIntoView({ block: "nearest" });
}
let pressed = false,
  pressTimer = 0,
  pressAt = [0, 0];
$("list").addEventListener("click", (e) => {
  if (pressed) return (pressed = false);
  if (S.v === "homebrew" || S.v === "store") return storeClick(e);
  const head = e.target.closest("th[data-sort]");
  if (head) {
    const [k, d] = S.sort[S.v];
    S.sort[S.v] = [head.dataset.sort, k === head.dataset.sort ? -d : 1];
    keepViews();
    return renderList();
  }
  const tr = e.target.closest("tbody tr");
  if (!tr || e.target.closest("[data-a]")) return;
  const r = rows[tr.sectionRowIndex],
    key = keyOf(r),
    files = S.v === "files";
  if (tapping() && !e.metaKey && !e.ctrlKey && !e.shiftKey) return tapRow(tr, e);
  if (files && (e.target.closest(".ck") || e.metaKey || e.ctrlKey)) S.sel.has(key) ? S.sel.delete(key) : S.sel.add(key);
  else if (files && e.shiftKey) range(tr.sectionRowIndex);
  else S.sel = new Set([key]);
  S.cursor[S.v] = key;
  paintSel();
});
// Phones opened the row at its first tap.
$("list").addEventListener("dblclick", (e) => {
  const tr = e.target.closest("tbody tr");
  if (tr && S.v !== "homebrew" && S.v !== "store" && !tapping() && !e.target.closest("[data-a], .ck")) openRow(rows[tr.sectionRowIndex]);
});
$("acts").addEventListener("click", (e) => {
  if (pressed) return (pressed = false);
  const node = e.target.closest(".ar[data-key]");
  if (!node || e.target.closest("[data-a]") || S.v !== "activity") return;
  S.cursor.activity = node.dataset.key;
  renderActivity();
  renderPane();
});
const letGo = () => {
  clearTimeout(pressTimer);
  pressTimer = 0;
};
for (const box of [$("list"), $("acts")]) {
  box.addEventListener("contextmenu", (e) => {
    if (!e.target.closest("tbody tr, .ar[data-key]")) return;
    e.preventDefault();
    if (pressed) return;
    // Some phones report a finger's long press as this.
    if (pressTimer) {
      letGo();
      pressed = true;
      return longPress(e);
    }
    rowMenu(e);
  });
  box.addEventListener("pointerdown", (e) => {
    pressed = false;
    letGo();
    if (e.pointerType === "mouse") return;
    const at = { target: e.target, clientX: e.clientX, clientY: e.clientY };
    pressAt = [e.clientX, e.clientY];
    pressTimer = setTimeout(() => {
      pressTimer = 0;
      pressed = true;
      longPress(at);
    }, longPressMs);
  });
  box.addEventListener("pointermove", (e) => Math.hypot(e.clientX - pressAt[0], e.clientY - pressAt[1]) > 8 && letGo());
  for (const type of ["pointerup", "pointercancel", "scroll"]) box.addEventListener(type, letGo, { passive: true });
}
const clicks = {
  view: (v) => show(v),
  cd: (p) => navigate(p),
  up: goUp,
  back: goBack,
  dock(v) {
    if (S.v === "activity" || S.v === "log") return show(v);
    S.dock = v;
    S.min = false;
    renderDock();
    poll();
  },
  dmin() {
    S.min = !S.min;
    renderDock();
    if (!S.min) poll();
  },
  dmax: () => show(S.dock),
  fold() {
    S.open = !S.open;
    renderPane();
  },
  install: pickInstall,
  upload: pickUpload,
  mkdir,
  refresh: () => list(),
  trefresh: () => loadTitles(true),
  upmenu: (_, el) =>
    menuAt(el, [[T.web_upload_files, "U", pickUpload], ...(canPickFolders ? [[T.web_upload_folder, "", pickFolder]] : []), [T.web_install_files, "", pickInstall]]),
  stores: (_, el) =>
    menuAt(el, [
      ...["/", ...S.roots].map((r) => [storeLabel(r), "", () => navigate(r)]),
      ...places.map((p) => [placeLabel(p), "", () => navigate(p), absent(p) ? "dim" : ""]),
      [T.web_install_files, "", pickInstall],
    ]),
  unpin: (p) => unpin(p),
  opts(_, el, e) {
    const tr = el.closest("tr"),
      r = el.getBoundingClientRect();
    if (tapping()) return rowOptions(rows[tr.sectionRowIndex], r.left, r.bottom + 4);
    pickRow(tr);
    openMenu(paneActs(), $("paneTitle").textContent, r.left, r.bottom + 4);
    // Ends at the button, so the pane stays uncovered.
    const menu = $("menu");
    menu.style.left = Math.max(8, r.right - menu.offsetWidth) + "px";
    e.stopPropagation();
  },
  all() {
    const every = rows.length > 0 && rows.every((r) => S.sel.has(keyOf(r)));
    S.sel = new Set(every ? [] : rows.filter((r) => !r.job).map(keyOf));
    paintSel();
  },
  clear() {
    S.sel.clear();
    paintSel();
  },
  kind(v) {
    S.kind = v;
    keepViews();
    S.sel.clear();
    renderMain();
  },
  type(v) {
    S.hide.has(v) ? S.hide.delete(v) : S.hide.add(v);
    $("logLines").classList.toggle("hide-" + v, S.hide.has(v));
    keepViews();
    renderLogBar();
  },
  cancel(_, el) {
    const item = activityRow(el.closest("[data-key]").dataset.key);
    if (item && item.cancel) item.cancel();
  },
  bar: (v) => systemActions()[v][2](),
  undo: (v) => restoreEntry(v),
  forget: (v) => forgetEntry(v),
  whendone(_, el) {
    const r = el.getBoundingClientRect();
    whenDone(r.left, r.bottom + 4);
  },
};
document.addEventListener("click", (e) => {
  const el = e.target.closest("[data-a]");
  if (el && !el.disabled && clicks[el.dataset.a]) clicks[el.dataset.a](el.dataset.v, el, e);
});
$("keys").addEventListener("click", (e) => {
  const b = e.target.closest("[data-key]");
  if (!b) return;
  const box = b.getBoundingClientRect();
  opener = { x: box.left, y: box.bottom + 4 };
  keyActs[b.dataset.key][2]();
});
document.addEventListener("input", (e) => {
  const v = e.target.dataset.filter;
  if (!v) return;
  S.q[v] = e.target.value;
  if (v === "log") for (const row of $("logLines").children) matchLine(row);
  else if (S.v === "homebrew" || S.v === "store") storeTyped();
  else renderList();
});
// Keys: the key beside each action; arrows, Space, Enter, Backspace; 1-8 for views.
const keyNames = { Enter: "↵", Delete: "⌦", Backspace: "⌫", Escape: "⎋" };
document.addEventListener("keydown", (e) => {
  if ($("dlg").open) return;
  const named = keyNames[e.key],
    k = (e.metaKey || e.ctrlKey) && named === "⌫" ? "⌦" : named || (e.key.length === 1 ? e.key.toUpperCase() : e.key);
  if (!$("menu").hidden) {
    const items = [...$("menu").querySelectorAll("button:not(:disabled)")],
      step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (k === "⎋") closeMenu();
    else if (step) items[(items.indexOf(document.activeElement) + step + items.length) % items.length].focus();
    else return;
    return e.preventDefault();
  }
  if (e.target.closest("input, select, textarea")) return void (k === "⎋" && e.target.blur());
  if (e.altKey || (e.target.closest("button, a") && (k === "↵" || k === " "))) return;
  if ((e.metaKey || e.ctrlKey) && k !== "⌦") {
    if (k !== "A" || S.v !== "files") return;
    e.preventDefault();
    S.sel = new Set(rows.filter((r) => !r.job).map(keyOf));
    return paintSel();
  }
  const n = "12345678".indexOf(e.key),
    step = { ArrowDown: 1, ArrowUp: -1, PageDown: 10, PageUp: -10, Home: -1e9, End: 1e9 }[e.key];
  if (n >= 0) return show(views[n][0]);
  // Remote control takes the other keys itself.
  if (S.v === "remote") return;
  if (e.key === "/") {
    const f = document.querySelector(`[data-filter="${S.v === "store" ? "games" : S.v}"]`);
    return f && (e.preventDefault(), f.focus());
  }
  if (e.key === "`") return clicks.dmin();
  if (step && (S.v === "homebrew" || S.v === "store")) return e.preventDefault(), storeMove(step);
  if (step && rows.length && ["files", "titles", "activity"].includes(S.v)) return e.preventDefault(), moveCursor(step, e.shiftKey, e.ctrlKey);
  if (k === " " && S.v === "files" && curRow()) {
    e.preventDefault();
    S.sel.has(S.cursor.files) ? S.sel.delete(S.cursor.files) : S.sel.add(S.cursor.files);
    return paintSel();
  }
  if (k === "⎋") return S.sel.size && clicks.clear();
  if (k === "⌫" && S.v === "files") return goUp();
  if (k === "↵") return openRow(curRow());
  const extra = S.v === "files" ? folderActions() : S.v === "titles" ? titleActions(null) : [];
  const act = [...paneActs(), ...extra].find((a) => a[1] === k && !a[4]);
  if (act) {
    e.preventDefault();
    act[2]();
  }
});
