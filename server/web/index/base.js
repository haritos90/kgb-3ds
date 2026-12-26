const signedOut = () => location.replace(location.pathname);
// A NAND PIN refused is asked again on the page.
const asksNandPin = (error) => error.failure === F.nand_pin_needed || error.failure === F.pin_expired;
// Marks the page's requests and asks for errors as JSON.
const pageHeaders = { [C.page_header]: "XMLHttpRequest", Accept: C.json_media };
const rawFetch = window.fetch.bind(window);
window.fetch = async (url, options = {}) => {
  const r = await rawFetch(url, { ...options, headers: { ...pageHeaders, ...options.headers } }).catch(() => {
    throw failed([T.web_unreachable]);
  });
  if (r.status === 401 && !asksNandPin(failure(await r.clone().text(), r.status))) signedOut();
  return r;
};
const $ = (id) => document.getElementById(id),
  api = C.api,
  root = document.querySelector("main"),
  narrow = matchMedia("(max-width: 899px)"),
  // Phones can neither drop files nor pick folders.
  finePointer = matchMedia("(pointer: fine)").matches,
  canPickFolders = finePointer && "webkitdirectory" in HTMLInputElement.prototype,
  jobs = [],
  ended = [],
  mkdirs = new Map(),
  hashes = new Set(),
  warnedInstalls = new Map(),
  warnedTransfers = new Map(),
  // Poll periods: work running, idle, console lost.
  busyPollMs = 2000,
  idlePollMs = 10000,
  lostPollMs = 30000,
  maxRetries = 10,
  longPressMs = 500,
  tickMs = 250,
  relistMs = 800,
  noticeMs = 5000,
  keptEnded = 100,
  keptLines = 1000,
  shownNames = 8;
const S = {
  v: "files",
  dock: "activity",
  min: false,
  open: false,
  folder: "/",
  entries: [],
  readOnly: false,
  listing: "",
  roots: [],
  sort: { files: ["name", 1], titles: ["name", 1] },
  q: { files: "", titles: "", log: "" },
  cursor: {},
  sel: new Set(),
  titles: null,
  kind: "",
  reading: 0,
  info: null,
  transfers: [],
  recent: [],
  hide: new Set(),
  counts: {},
};
let types = { install: "", packages: "", archives: "", pictures: "", hint: "" },
  rows = [],
  listingVersion = 0,
  titleVersion = 0,
  titleTimer = 0,
  logSeq = 0,
  logLevel = "",
  polling = false,
  pollAgain = false,
  pollTimer = 0,
  busy = false,
  failing = false,
  endedSeen = null,
  transfersSeen = false,
  listedAt = 0,
  stopped = false,
  jobSeq = 0,
  ticking = 0,
  relistTimer = 0,
  noticeTimer = 0,
  activeNow = 0,
  shownKeys = "",
  menuActs = [],
  keyActs = [],
  lastInfo = null,
  rates = { rx: null, tx: null },
  power = { battery: null, lasts: null };

// Fills a text's `{}` gaps in order.
// Gaps in turn, or numbered as the table writes named ones.
const fill = (text, ...values) => {
  let at = 0;
  return text.replace(/\{(\d*)\}/g, (_, n) => values[n ? n - 1 : at++]);
};
// A counted text: one form for one, the last for the rest.
const counted = (text, n) => {
  const forms = text.split("|");
  return fill(forms[n === 1 ? 0 : forms.length - 1], count(n));
};
// Sizes read as on the console: 1024 steps, one decimal.
const size = (n) => {
  n = Number(n) || 0;
  if (n < 1024) return fill(T.size_bytes, count(n));
  const units = [T.size_kilobytes, T.size_megabytes, T.size_gigabytes, T.size_terabytes];
  let v = n / 1024,
    i = 0;
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024;
    i++;
  }
  return fill(units[i], number(v, 1));
};
const speed = (n) => (n == null ? "—" : fill(T.rate_per_second, size(n)));
const eta = (n) => {
  if (n == null || !Number.isFinite(n)) return "—";
  n = Math.max(0, Math.ceil(n));
  const h = Math.floor(n / 3600),
    m = Math.floor((n % 3600) / 60),
    s = String(n % 60).padStart(2, "0");
  return h ? h + ":" + String(m).padStart(2, "0") + ":" + s : m + ":" + s;
};
const percent = (done, total) => Math.min(100, (100 * done) / total);
// A running job shows 99 at most, never the whole.
const shareOf = (done, total) => Math.min(99, Math.floor(percent(done, total)));
const sum = (list) => list.reduce((n, r) => n + (r.size || 0), 0);
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => "&#" + c.charCodeAt(0) + ";");
const icon = (id, cls = "") => `<svg class="i ${cls}" aria-hidden="true"><use href="#i-${id}"/></svg>`;
// Long names lose their middle, so the ending stays.
const mid = (n) => {
  const cut = n.length > 30 ? n.length - 14 : n.length;
  return `<span class="mid"><span class="hd">${esc(n.slice(0, cut))}</span><span class="tl">${esc(n.slice(cut))}</span></span>`;
};
const kv = (key, value) => `<dt>${esc(key)}</dt><dd>${value}</dd>`;
const pathURL = (p) => "/" + p.split("/").filter(Boolean).map(encodeURIComponent).join("/");
const dirURL = (p) => (p === "/" ? "/" : pathURL(p) + "/");
const join = (p, n) => (p === "/" ? "" : p) + "/" + n;
const nameOf = (p) => p.slice(p.lastIndexOf("/") + 1);
const parentOf = (p) => p.slice(0, p.lastIndexOf("/")) || "/";
// An install's job target; no card path holds a colon, so no folder shows it.
const installTarget = (name) => api + "install/" + name;
const isType = (name, list) => list.split(",").some((t) => t && name.toLowerCase().endsWith(t));
// The server's storage folders in the shared root.
const storeNames = {
  "!ctrnand": [T.storage_ctr_nand, "chip", true],
  "!twlnand": [T.storage_twl_nand, "chip"],
  "!card": [T.storage_game_card, "sd"],
  "!saves": [T.storage_saves, "save"],
};
const storeOf = (p) => {
  const top = p.split("/")[1];
  return top in storeNames ? "/" + top : "/";
};
const storeLabel = (r) => (r === "/" ? T.storage_sd : storeNames[r.slice(1)][0]);
const placeLabel = (p) => (p === storeOf(p) ? storeLabel(p) : nameOf(p));
const iconOf = (e) =>
  e.dir
    ? "folder"
    : isType(e.name, types.packages)
      ? "pkg"
      : isType(e.name, types.archives)
        ? "zip"
        : isType(e.name, types.pictures)
          ? "pic"
        : /\.(gba|gbc?|nds|3dsx?|cci|cxi|nes|sfc|smc)$/i.test(e.name)
          ? "game"
          : /\.sav$/i.test(e.name)
            ? "save"
            : /\.(txt|ini|log|json|md|xml|cfg)$/i.test(e.name)
              ? "text"
              : "file";
// The console's name of each job kind.
const kindNames = {
  upload: T.kind_upload,
  replace: T.kind_replace,
  download: T.kind_download,
  install: T.kind_install,
  update: T.kind_update,
  downgrade: T.kind_downgrade,
  queued: T.kind_queued,
  hash: T.kind_checksum,
  files: T.kind_files,
  delete: T.action_delete,
  copy: T.action_copy,
  move: T.action_move,
  rename: T.action_rename,
  new_folder: T.control_new_folder,
  scan: T.kind_scan,
  title_scan: T.kind_scan,
  check: T.kind_check,
  uninstall: T.kind_uninstall,
};
// File work reads as Files, as on the console; its title says which.
const kindName = (k) => kindNames[k] || (k ? T.kind_files : "");
const inks = { upload: "ju", replace: "ju", download: "jd", install: "ji", update: "jn", downgrade: "jw", hash: "js", title_scan: "js", check: "jc", uninstall: "jw", queued: "" };
const inkOf = (k) => inks[k] ?? (k ? "jf" : "");
// Every kind oval is as wide as the widest kind name here.
{
  const probe = document.body.appendChild(document.createElement("span"));
  probe.className = "tag";
  probe.style.cssText = "position: fixed; visibility: hidden";
  const widths = Object.values(kindNames).map((name) => ((probe.textContent = name), probe.getBoundingClientRect().width));
  probe.remove();
  document.styleSheets[0].insertRule(`.ar .k, .tag:not(.dv) { width: ${Math.ceil(Math.max(...widths))}px }`);
}
const typeNames = {
  info: T.web_type_info,
  success: T.web_type_success,
  warning: T.web_type_warning,
  error: T.web_type_error,
};
const media = { sd: T.storage_sd, nand: T.value_nand, gamecard: T.storage_game_card };
const titleKinds = [
  [C.game, T.chip_games, T.title_type_game],
  [C.demo, T.title_type_demo, T.title_type_demo],
  [C.update, T.title_type_update, T.title_type_update],
  [C.dlc, T.title_type_dlc, T.title_type_dlc],
  [C.dsiware, T.title_type_dsiware, T.title_type_dsiware],
  ["-", T.value_other],
];
const kindOf = (t) => titleKinds.find(([p]) => t.id.toUpperCase().startsWith(p)) || titleKinds[titleKinds.length - 1];

const parsed = (text) => {
  try {
    return JSON.parse(text) || {};
  } catch {
    return {};
  }
};
// A failure of `F`, as the server writes its line.
function failed(known, detail) {
  const [cause, fix] = known;
  const line = cause + (fix ? ", " + onward(fix) : "") + (detail ? " (" + detail + ")" : "");
  return Object.assign(Error(line), { failure: known, brief: cause, fix });
}
// A reply's failure by code, else in its own words.
const fault = (body, words) => failed(F[body.code] || [body.error || words, body.fix], body.detail);
const failure = (text, status) =>
  Object.assign(fault(parsed(text), text || fill(T.web_http_status, status)), { status });
async function request(url, options = {}) {
  const r = await fetch(url, { cache: "no-store", ...options });
  const t = await r.text();
  if (!r.ok) throw failure(t, r.status);
  return t ? JSON.parse(t) : null;
}
// The undo entry of what it changed, if kept.
async function method(path, verb, headers = {}) {
  const r = await fetch(pathURL(path), { method: verb, headers });
  if (!r.ok) throw failure(await r.text(), r.status);
  return r.headers.get(C.undo_header);
}
function guard(fn) {
  return async (...args) => {
    try {
      await fn(...args);
    } catch (e) {
      if (e.failure === F.nand_pin_needed) askNandPin();
      else notice(e.message);
    }
  };
}
// `act` adds a button; `tone` sets its kind.
function notice(message, tone = false, act = null) {
  const n = $("notice"),
    b = $("noticeDo"),
    isInfo = tone === true;
  n.setAttribute("role", isInfo ? "status" : "alert");
  n.classList.toggle("ok", isInfo);
  n.classList.toggle("warn", tone === "warn");
  n.querySelector("span").textContent = message;
  n.hidden = false;
  b.hidden = !act;
  if (act) {
    b.textContent = act[0];
    b.onclick = () => (n.hidden = true) && act[1]();
  }
  clearTimeout(noticeTimer);
  if (isInfo) noticeTimer = setTimeout(() => (n.hidden = true), act ? 2 * noticeMs : noticeMs);
}
// Hides `message`, unless another took its place.
function unnotice(message) {
  const n = $("notice");
  if (n.querySelector("span").textContent === message) n.hidden = true;
}
// Shows an install warning once for this run.
function warnInstall(name, alert, extra = "", force = false) {
  if (!alert || (!force && warnedInstalls.get(name) === alert)) return;
  warnedInstalls.set(name, alert);
  notice([name, extra, alert].filter(Boolean).join(" · "), "warn");
}
$("dismiss").onclick = () => ($("notice").hidden = true);
function button(text, fn, cls = "") {
  const b = document.createElement("button");
  b.type = "button";
  b.className = "b " + cls;
  b.textContent = text;
  b.onclick = fn;
  return b;
}
const closeDialog = () => $("dlg").close();
// `field` asks for a name, a path or a PIN.
function showDialog(title, text, actions, field = null, body = []) {
  const input = $("dlgInput");
  $("dlgTitle").textContent = title;
  $("dlgText").textContent = text;
  $("dlgText").hidden = !text;
  $("dlgBody").replaceChildren(...body);
  $("dlgField").hidden = !field;
  input.disabled = !field;
  if (field) {
    $("dlgLabel").textContent = field.label;
    input.inputMode = field.pin ? "numeric" : "text";
    input.autocomplete = field.pin ? "one-time-code" : "off";
    input.value = field.value || "";
  }
  $("dlgActions").replaceChildren(...actions, button(T.button_cancel, closeDialog));
  $("dlgForm").onsubmit = (e) => {
    e.preventDefault();
    if (field && actions[0]) actions[0].click();
  };
  $("dlg").showModal();
  if (field) {
    input.focus();
    const dot = input.value.lastIndexOf(".");
    input.setSelectionRange(0, dot > 0 ? dot : input.value.length);
  } else if (actions[0]) actions[0].focus();
}
function confirmAction(title, text, label, fn, danger = false) {
  const go = guard(async () => {
    closeDialog();
    await fn();
  });
  showDialog(title, text, [button(label, go, danger ? "df" : "p")]);
}
// Asks for a name; these would change the path, the server checks the rest.
function nameAction(title, value, fn, text = "") {
  const save = button(
    T.control_save,
    guard(async () => {
      const n = $("dlgInput").value;
      if (!n || n === "." || n === ".." || n.includes("/")) return notice(failed(F.invalid_path).message);
      closeDialog();
      await fn(n);
    }),
    "p",
  );
  showDialog(title, text, [save], { label: T.keyboard_name, value });
}
