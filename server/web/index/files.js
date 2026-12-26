function readLocation() {
  try {
    S.folder = "/" + location.pathname.split("/").filter(Boolean).map(decodeURIComponent).join("/");
  } catch {
    S.folder = "/";
    notice(failed(F.invalid_path).message);
  }
}
// Another folder starts with no selection, cursor or filter.
function leaveFolder() {
  S.sel.clear();
  delete S.cursor.files;
  S.q.files = "";
}
// Marks this page load's entries, so Back never leaves it.
const visit = Math.random();
// Folders shown before this one in this visit.
const behind = () => (history.state && history.state.visit === visit ? history.state.depth : 0);
async function navigate(p, push = true) {
  const from = S.folder;
  if (p !== from) leaveFolder();
  S.folder = p;
  // An open menu's own entry gives way to the folder.
  if (push && p !== from) history[menuHeld() ? "replaceState" : "pushState"]({ visit, depth: behind() + 1 }, "", dirURL(p));
  show("files");
  await list();
}
function goUp() {
  if (S.folder !== "/") navigate(parentOf(S.folder));
}
// Back to the folder shown before; an open menu closes first.
function goBack() {
  if (!$("menu").hidden) closeMenu();
  else if (behind()) history.back();
}
window.onpopstate = () => {
  if (menuPopped()) return;
  const was = S.folder;
  readLocation();
  if (S.folder !== was) leaveFolder();
  S.sel.clear();
  show("files");
  list();
};
const takeRoots = (entries) =>
  (S.roots = entries.filter((e) => e.dir && e.read_only && e.name in storeNames).map((e) => "/" + e.name));
async function list(quiet = false) {
  listedAt = performance.now();
  const version = ++listingVersion,
    p = S.folder;
  if (!quiet) {
    S.listing = "loading";
    S.entries = [];
    if (S.v === "files") renderMain();
  }
  try {
    const data = await request(api + "ls?path=" + encodeURIComponent(p));
    if (version !== listingVersion) return;
    S.readOnly = !!data.read_only;
    if (p === "/") takeRoots(data.entries);
    S.entries = data.entries.filter((e) => !(p === "/" && e.read_only && e.name in storeNames));
    S.listing = "";
  } catch (e) {
    if (version !== listingVersion) return;
    S.listing = e.brief || e.message;
    S.entries = [];
    if (e.failure === F.nand_pin_needed) askNandPin();
    else notice(e.message);
  }
  if (S.v === "files") renderMain();
  renderSide();
}
// One listing after a run of finished uploads into this folder.
function relist(target) {
  if (!target.startsWith(join(S.folder, ""))) return;
  clearTimeout(relistTimer);
  relistTimer = setTimeout(() => S.v === "files" && list(true), relistMs);
}
async function loadTitles(refresh = false) {
  const version = ++titleVersion;
  clearTimeout(titleTimer);
  try {
    const { reading, titles } = await request(api + "titles?names=1", refresh ? { method: "POST" } : {});
    if (version !== titleVersion) return;
    // A title without a name takes its game's.
    const games = new Map(titles.filter((t) => t.name).map((t) => [t.id.slice(8), t.name]));
    for (const t of titles) {
      t.named = t.name || games.get(t.id.slice(8)) || "";
      t.label = t.named || t.product || t.id;
      t.key = t.id + t.media;
    }
    S.titles = titles;
    S.reading = reading;
    S.titleError = "";
    // Names the console still reads come with the next answer.
    if (reading && S.v === "titles" && !document.hidden) titleTimer = setTimeout(() => loadTitles(), busyPollMs);
  } catch (e) {
    if (version !== titleVersion) return;
    if (!S.titles) S.titleError = e.brief || e.message;
    notice(e.message);
  }
  if (S.v === "titles") renderMain();
}

const keyOf = (r) => (S.v === "files" ? r.name : r.key);
const curIndex = () => (S.cursor[S.v] == null ? -1 : rows.findIndex((r) => keyOf(r) === S.cursor[S.v]));
const curRow = () => rows[curIndex()];
const more = (names, n) => (n > shownNames ? fill(T.names_and_more, names, count(n - shownNames)) : names);
const by = (a, b) => a.localeCompare(b, undefined, { sensitivity: "base", numeric: true });
const live = (j) => (j.install ? nameOf(j.target) : j.target);
// This page's upload as the console lists it, with its time left.
const served = (j) => S.transfers.find((t) => (t.kind === "upload" || t.kind === "install") && t.name === live(j));
// Another device's row carries the console's estimate itself.
const jobNote = (j) => {
  const t = j.tid == null ? served(j) : j;
  return j.note || (j.status === "waiting" ? T.job_waiting : t?.eta_stalled ? T.job_stalled : T.fact_eta + " " + eta(t?.eta ?? null));
};
// Uploads other devices send into the open folder, as rows.
const others = () =>
  S.transfers
    .filter((t) => t.kind === "upload" && t.device && parentOf(t.name) === S.folder)
    .map((t) => ({ id: "t" + t.id, tid: t.id, target: t.name, size: t.total || 0, done: t.done, eta: t.eta, eta_stalled: t.eta_stalled, note: "", device: t.device, status: t.phase === "waiting" ? "waiting" : "running" }));
const cancelTransfer = guard(async (id) => {
  await request(api + "cancel?id=" + encodeURIComponent(id), { method: "POST" });
  poll();
});
function fileRows() {
  const q = S.q.files.toLowerCase(),
    [k, d] = S.sort.files,
    here = new Map([...jobs.filter((j) => parentOf(j.target) === S.folder), ...others()].map((j) => [nameOf(j.target), j])),
    // The part the server names for each upload listed here.
    parts = new Set(S.transfers.filter((t) => t.part && parentOf(t.name) === S.folder && here.has(nameOf(t.name))).map((t) => t.part)),
    isPart = (n) => (n.startsWith(".") && n.endsWith(C.part_ending) && here.has(n.slice(1, -C.part_ending.length))) || parts.has(n),
    // The server's part of an upload this page shows as its row.
    listed = S.entries.filter((e) => !isPart(e.name)).map((e) => (here.has(e.name) ? { ...e, job: here.get(e.name) } : e)),
    names = new Set(S.entries.map((e) => e.name)),
    ghosts = [...here].filter(([n]) => !names.has(n)).map(([name, job]) => ({ name, size: job.size, job }));
  return [...listed, ...ghosts]
    .filter((e) => !q || e.name.toLowerCase().includes(q))
    .sort((a, b) => !!b.dir - !!a.dir || d * (k === "name" ? 0 : (a[k] || 0) - (b[k] || 0)) || d * by(a.name, b.name));
}
function titleRows() {
  const q = S.q.titles.toLowerCase(),
    [k, d] = S.sort.titles,
    value = (t) => (k === "media" ? media[t.media] || "" : t[k]),
    named = (a, b) => !a.named - !b.named || by(a.label, b.label);
  return (S.titles || [])
    .filter((t) => (!S.kind || kindOf(t)[0] === S.kind) && (!q || (t.label + " " + t.product + " " + t.id).toLowerCase().includes(q)))
    .sort((a, b) => {
      const x = value(a),
        y = value(b);
      return d * (k === "name" ? named(a, b) : x < y ? -1 : x > y ? 1 : 0) || named(a, b);
    });
}
// Rows actions take: the selection, else Titles' cursor on phones.
function picked() {
  const chosen = S.sel.size ? rows.filter((r) => S.sel.has(keyOf(r))) : narrow.matches && S.v !== "files" && curRow() ? [curRow()] : [];
  return chosen.length > 1 ? chosen.filter((r) => !r.job) : chosen;
}
function save(href) {
  const a = document.createElement("a");
  a.href = href;
  a.download = "";
  document.body.append(a);
  a.click();
  a.remove();
}
const download = (r) => save(pathURL(join(S.folder, r.name)) + "?dl=1");
function openRow(r) {
  if (S.v !== "files" || !r || r.job) return;
  if (r.unreadable) return notice(failed(F.unique_to_console).message);
  if (r.dir) navigate(join(S.folder, r.name));
  else window.open(pathURL(join(S.folder, r.name)), "_blank", "noopener");
}
function pick(input) {
  $(input).dataset.base = S.folder;
  $(input).click();
}
const pickUpload = () => pick("fileInput"),
  pickFolder = () => pick("folderInput"),
  pickInstall = () => pick("installInput");
function mkdir() {
  const p = S.folder;
  nameAction(T.web_new_folder, "", async (n) => {
    await method(join(p, n), "MKCOL");
    await list(true);
  });
}
// Undo: what a restore brought back, or why not.
function undone(r) {
  const back = r.restored[0];
  if (r.failed && r.failed.length) notice(r.failed.map((f) => nameOf(f.path) + ": " + onward(fault(f, "").brief)).join(" · "));
  else if (r.kept && back) offerUndo([r.kept], nameOf(back.path));
  list(true);
  poll();
}
const restoreEntry = guard(async (id) => undone(await request(api + "undo/restore?id=" + id, { method: "POST" })));
const undoHere = guard(async () => {
  const r = await request(api + "undo/restore?folder=" + encodeURIComponent(S.folder), { method: "POST" });
  if (r.restored.length || (r.failed && r.failed.length)) undone(r);
  else notice(T.web_undo_nothing, true);
});
function offerUndo(ids, what) {
  ids = ids.filter(Boolean);
  if (ids.length) notice(what + " · " + T.job_undoable, true, [T.action_undo, async () => {
    for (const id of ids.reverse()) await restoreEntry(id);
  }]);
}
// Asked as a delete is: the names and what goes.
const forgetEntry = guard(async (id) => {
  const entry = (await request(api + "undo")).entries.find((e) => String(e.id) === String(id));
  if (!entry) return poll();
  const names = entry.items.map((i) => nameOf(i.path)),
    dirs = entry.items.filter((i) => i.dir).length,
    line = !dirs ? fill(T.prompt_frees, size(entry.bytes)) : dirs === 1 ? T.prompt_folder_one : counted(T.prompt_folders_many, dirs);
  const go = async () => {
    await request(api + "undo/forget?id=" + id, { method: "POST" });
    poll();
  };
  const title = names.length === 1 ? T.prompt_delete_title : counted(T.prompt_delete_many, names.length);
  confirmAction(title, names.slice(0, shownNames).join(", ") + " · " + line, T.button_delete, go, true);
});
// HOME Menu icons whose games the items are or hold.
const iconsNote = (items) => {
  const n = items.reduce((sum, r) => sum + (r.icons || 0), 0);
  return n ? counted(T.prompt_icons_break, n) : "";
};
function rename(item) {
  const p = S.folder;
  nameAction(
    T.action_rename,
    item.name,
    async (n) => {
      const id = await method(join(p, item.name), "MOVE", { destination: pathURL(join(p, n)), overwrite: "F" });
      await list(true);
      offerUndo([id], n);
    },
    iconsNote([item]),
  );
}
function remove(items) {
  const one = items.length === 1 ? items[0] : null,
    p = S.folder,
    text = one
      ? one.name + " · " + (one.dir ? T.prompt_folder_one : fill(T.prompt_frees, size(one.size)))
      : more(items.slice(0, shownNames).map((r) => r.name).join(", "), items.length);
  confirmAction(
    one ? T.prompt_delete_title : counted(T.prompt_delete_many, items.length),
    [text, iconsNote(items)].filter(Boolean).join(" · "),
    T.button_delete,
    async () => {
      try {
        const ids = [];
        for (const r of items) ids.push(await method(join(p, r.name), "DELETE"));
        offerUndo(ids, one ? one.name : counted(T.count_items, items.length));
      } finally {
        S.sel.clear();
        await list(true);
      }
    },
    true,
  );
}
// Moves or copies to a folder the path field names.
function transfer(items, move) {
  const p = S.folder,
    verb = move ? "MOVE" : "COPY",
    label = move ? T.action_move : T.action_copy;
  const go = button(
    label,
    guard(async () => {
      const to = ("/" + $("dlgInput").value.trim()).replace(/\/+/g, "/").replace(/(.)\/$/, "$1");
      closeDialog();
      try {
        const ids = [];
        for (const r of items) ids.push(await method(join(p, r.name), verb, { destination: pathURL(join(to, r.name)), overwrite: "F" }));
        offerUndo(ids, what);
      } finally {
        await list(true);
        poll();
      }
    }),
    "p",
  );
  const what = items.length === 1 ? items[0].name : counted(T.count_items, items.length);
  showDialog(label + " · " + what, move ? iconsNote(items) : "", [go], { label: T.keyboard_folder_path, value: p });
}
// Warning words carried by an install transfer, reply or row.
function installWarn(item) {
  if (!item) return "";
  return [
    item.dsiware && fill(T.job_dsiware, count(item.dsiware.installed), count(item.dsiware.limit)),
    item.needs_seed && T.prompt_needs_seed,
  ]
    .filter(Boolean)
    .join(" · ");
}
function installFrom(item, move) {
  const p = join(S.folder, item.name);
  const text = [item.name, lowBattery(item.size || 0) && batteryNote(), move && T.prompt_delete_after_install];
  confirmAction(T.prompt_install_one, text.filter(Boolean).join(" · "), T.button_install, async () => {
    const reply = await request(api + "install?path=" + encodeURIComponent(p) + (move ? "&delete=1" : ""), { method: "POST" });
    const alert = installWarn(reply);
    if (alert) warnInstall(item.name, alert, T.job_queued, true);
    else notice(item.name + " · " + T.job_queued, true);
    // A move hands the file to the install queue.
    if (move) S.entries = S.entries.filter((e) => e.name !== item.name);
    busy = true;
    renderList();
    relist(p);
    poll();
  });
}
// An action: label, key, run, look (p primary, d destructive), off.
function fileActions(items) {
  const one = items.length === 1 ? items[0] : null,
    ro = S.readOnly,
    files = items.filter((r) => !r.dir),
    // The server never sends these; the cause shows instead.
    unsent = items.some((r) => r.unreadable);
  if (one && one.job) return [[T.action_cancel, "X", () => (one.job.tid ? cancelTransfer(one.job.tid) : cancelJob(one.job)), "p"]];
  const pkg = one && !one.dir && !ro && !unsent && isType(one.name, types.packages),
    acts = [];
  if (one && one.dir) acts.push([T.action_open, "↵", () => openRow(one)]);
  if (pkg) acts.push([T.action_install, "I", () => installFrom(one, false)]);
  if (files.length === items.length && !unsent) acts.push([T.kind_download, "D", () => files.forEach(download)]);
  if (one && !ro) acts.push([T.action_rename, "F2", () => rename(one)]);
  if (!ro) acts.push([T.action_move, "M", () => transfer(items, true)]);
  if (!unsent) acts.push([T.action_copy, "C", () => transfer(items, false)]);
  if (one && !one.dir && !unsent) acts.push([T.action_open, "↵", () => openRow(one)]);
  if (one && !one.dir && !unsent) acts.push([T.kind_checksum, "H", guard(() => checksum(one))]);
  if (one && one.dir) acts.push(pinAct(join(S.folder, one.name)));
  if (pkg) acts.push([T.web_install_delete, "", () => installFrom(one, true)]);
  if (!ro) acts.push([T.action_delete, "⌦", () => remove(items), "d"]);
  if (unsent) acts.push([F.unique_to_console[0], "", () => {}, "", true]);
  if (!acts[0][4]) acts[0][3] = acts[0][3] || "p";
  return acts;
}
// One row's menu; phones add Select before Delete.
function rowOptions(r, x, y) {
  const acts = fileActions([r]);
  if (narrow.matches && !r.job && !S.sel.has(r.name)) {
    const at = acts.findIndex((a) => a[3] === "d" || a[4]);
    acts.splice(at < 0 ? acts.length : at, 0, [T.button_select, "", () => toggle(r.name)]);
  }
  openMenu(acts, r.name, x, y);
}
const shut = () => S.readOnly || !!S.listing;
const folderActions = () => [
  [T.kind_upload, "U", pickUpload, "p", shut()],
  ...(canPickFolders ? [[T.web_upload_folder, "", pickFolder, "", shut()]] : []),
  [T.web_new_folder, "N", mkdir, "", shut()],
  [T.web_install_files, "", pickInstall],
  ...(S.info && S.info.undo && storeOf(S.folder) === "/" ? [[T.action_undo, "Z", undoHere]] : []),
  pinAct(S.folder),
  [T.action_refresh, "R", () => list()],
];
// Places: pins each browser keeps for the console at this address.
const placesKey = "places " + location.host;
let places = stored(() => JSON.parse(localStorage.getItem(placesKey))) || [];
const isPinned = (p) => places.includes(p);
const absent = (p) => storeOf(p) !== "/" && !S.roots.includes(storeOf(p));
function keepPlaces(next) {
  places = next;
  stored(() => localStorage.setItem(placesKey, JSON.stringify(places)));
  renderSide();
  if (S.v === "files") renderList();
}
const unpin = (p) => keepPlaces(places.filter((x) => x !== p));
const pinAct = (p) => (isPinned(p) ? [T.web_unpin, "", () => unpin(p)] : [T.web_pin, "", () => keepPlaces([...places, p])]);
function titleActions(t) {
  if (!t) return [[T.action_refresh, "R", () => loadTitles(true)]];
  const at = "?id=" + encodeURIComponent(t.id) + "&media=" + encodeURIComponent(t.media);
  const launch = () =>
    confirmAction(T.prompt_launch_title, t.label + " · " + T.prompt_launch_closes, T.button_launch, () =>
      consoleAction("launch" + at, T.web_launching),
    );
  const uninstall = () =>
    confirmAction(
      T.uninstall_title,
      t.label,
      T.button_uninstall,
      async () => {
        await request(api + "titles/" + encodeURIComponent(t.id) + "?media=" + encodeURIComponent(t.media), { method: "DELETE" });
        S.sel.clear();
        await loadTitles();
      },
      true,
    );
  const backUp = guard(async () => {
    await request(api + "backup" + at, { method: "POST" });
    poll();
  });
  // A row per backup; a click saves it as a ZIP.
  const backups = guard(async () => {
    const from = opener;
    const found = (await request(api + "backups?id=" + encodeURIComponent(t.id))).backups;
    const get = (b) => () => save(api + "backups/zip?id=" + encodeURIComponent(t.id) + "&stamp=" + encodeURIComponent(b.stamp));
    const rows = found.map((b) => [b.when, "", get(b), "", false, false, size(b.size) + (b.kept ? " · " + T.web_kept : "")]);
    openMenu(rows.length ? rows : [[T.value_none, "", () => {}, "", true]], t.label + " · " + T.head_backups, from.x, from.y);
  });
  // What the console refuses to start is not offered.
  const refusal = t.state === "files_missing" ? readiness[t.state] : "";
  const actions = [
    ...(t.launchable ? [[T.title_launch, "L", launch, "p", !!refusal, false, refusal]] : []),
    ...(t.save ? [[T.save_back_up, "", backUp], [T.head_backups, "", backups]] : []),
  ];
  return [...actions, [T.title_uninstall, "⌦", uninstall, "d"]];
}
// Screens and the plan: the console acts on what the page asks.
const screensTo = guard(async (on) => {
  await request(api + "screens?on=" + (on ? 1 : 0), { method: "POST" });
  poll();
});
const leaves = {
  nothing: [T.when_done_nothing],
  exit: [T.when_done_exit, T.prompt_when_exit, T.when_done_effect_exit, T.when_done_note_exit],
  restart: [T.when_done_restart, T.prompt_when_restart, T.when_done_effect_restart, T.when_done_note_restart],
  power_off: [T.when_done_power_off, T.prompt_when_power_off, T.when_done_effect_power_off, T.when_done_note_power_off],
};
const planned = () => (S.info && S.info.when_done) || "nothing";
const plan = guard(async (word) => {
  await request(api + "when_done?value=" + word, { method: "POST" });
  poll();
});
function whenDone(x, y) {
  const choose = (word) => (word === "nothing" ? plan(word) : confirmAction(leaves[word][1], leaves[word][2], T.button_confirm, () => plan(word)));
  openMenu(Object.keys(leaves).map((word) => [leaves[word][0], "", () => choose(word), "", false, word === planned()]), T.when_done_title, x, y);
}
const systemActions = () => [
  [T.menu_log, "L", () => show("log")],
  ...(S.info && S.info.screens != null ? [[S.info.screens ? T.control_screens_off : T.web_screens_on, "", () => screensTo(!S.info.screens)]] : []),
  ...(S.info && S.info.debug ? [[T.web_speed, "", () => window.open(api + "debug/speed", "_blank", "noopener")]] : []),
  ...(S.info && S.info.settings.pin ? [[T.web_sign_out, "", signOut]] : []),
  [T.menu_reboot, "", reboot, "d"],
  [T.menu_power_off, "", powerOff, "d"],
];
// Every activity, this page's uploads too, as the console asks it.
const cancelAll = () =>
  confirmAction(
    T.prompt_cancel_all,
    T.prompt_cancel_all_line,
    T.button_cancel_all,
    async () => {
      jobs.slice().forEach(cancelJob);
      await request(api + "cancel?every=1", { method: "POST" });
      poll();
    },
    true,
  );
const activityActions = (a) => [
  ...(a && !a.ended && !a.stopping && a.cancel ? [[T.action_cancel, "X", a.cancel, "p"]] : []),
  ...(jobs.length || S.transfers.some((t) => t.phase !== "stopping" && !t.console_only) ? [[T.action_cancel_all, "", cancelAll, "d"]] : []),
  ...(a && a.undo ? [[T.action_undo, "Z", () => restoreEntry(a.undo), "p"]] : []),
  ...(a && a.undo && !a.tickets ? [[T.action_forget, "", () => forgetEntry(a.undo), "d"]] : []),
  ...(activeNow || planned() !== "nothing" ? [[T.control_when_done, "W", () => whenDone(innerWidth, innerHeight)]] : []),
];
function paneActs() {
  if (S.v === "files") return picked().length ? fileActions(picked()) : folderActions();
  if (S.v === "titles") return titleActions(picked()[0]);
  if (S.v === "store") return storeActs(storePicked());
  if (S.v === "activity") return activityActions(curRow());
  return S.v === "system" ? systemActions() : [];
}
