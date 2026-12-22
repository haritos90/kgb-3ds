// The user's own links to look a game up, kept in this browser.
const lookupKey = "lookups",
  lookupMost = 20,
  lookupLabelMost = 40,
  lookupAddressMost = 500,
  // A row names its system; the games table's are all this one.
  lookupSystem = (row) => row.system || "3ds",
  lookupSystems = [["", T.chip_all], ["3ds", T.chip_games]];
// Without a leading article, dashes and colons, as search forms like it.
const cleanName = (name) =>
  String(name || "")
    .trim()
    .replace(/^(the|an?)\s+/i, "")
    .replace(/[-:]/g, " ")
    .replace(/\s+/g, " ")
    .trim();
// What each token stands for; a row may lack some.
const lookupTokens = {
  title_id: (row) => row.id,
  product: (row) => row.product,
  code: (row) => String(row.product || "").split("-").pop(),
  name: (row) => row.name,
  name_clean: (row) => cleanName(row.name),
  publisher: (row) => row.publisher,
  year: (row) => row.year,
  system: lookupSystem,
  region: (row) => row.region,
  crc: (row) => row.crc,
};
// No games table row has these.
const lookupUnoffered = ["crc"];
const isWebAddress = (text) => {
  try {
    return ["http:", "https:"].includes(new URL(text).protocol);
  } catch {
    return false;
  }
};
// The address with every token filled, or null where one lacks.
function lookupFill(address, row) {
  let isWhole = true;
  const filled = address.replace(/\{(\w+)\}/g, (_, token) => {
    const value = lookupTokens[token]?.(row);
    if (value == null || value === "") isWhole = false;
    return encodeURIComponent(value ?? "");
  });
  return isWhole && isWebAddress(filled) ? filled : null;
}
// Why a template is refused, in words; empty when it is good.
function lookupFault({ label, address }) {
  if (!label) return T.web_lookup_unlabelled;
  if (label.length > lookupLabelMost) return fill(T.web_lookup_long, T.web_lookup_label, count(lookupLabelMost));
  if (!/^https?:\/\//i.test(address)) return T.web_lookup_scheme;
  if (address.length > lookupAddressMost) return fill(T.web_lookup_long, T.gauge_address, count(lookupAddressMost));
  const known = address.replace(/\{(\w+)\}/g, (all, token) => (Object.hasOwn(lookupTokens, token) ? "0" : all)),
    stray = known.match(/\{[^{}]*\}?|\}/);
  if (stray) return fill(T.web_lookup_unknown, stray[0]);
  return isWebAddress(known) && !/\s/.test(known) ? "" : T.web_lookup_invalid;
}
// The kept templates; what is not one is left out.
function lookupRead(text) {
  const kept = parsed(text || "[]");
  if (!Array.isArray(kept)) return [];
  const isSystem = (system) => lookupSystems.some(([known]) => known === system);
  return kept
    .filter((one) => one && typeof one.label === "string" && typeof one.address === "string")
    .map(({ label, address, system }) => ({ label, address, system: system || "" }))
    .filter((one) => isSystem(one.system) && !lookupFault(one))
    .slice(0, lookupMost);
}
const lookups = () => lookupRead(stored(() => localStorage.getItem(lookupKey)));
const lookupKeep = (list) => stored(() => (localStorage.setItem(lookupKey, JSON.stringify(list)), true));
function lookupLinks(list, row) {
  const own = list.filter(({ system }) => !system || system === lookupSystem(row));
  return own.map(({ label, address }) => [label, lookupFill(address, row)]).filter(([, href]) => href);
}
function lookupHtml(row) {
  const links = lookupLinks(lookups(), row),
    link = ([label, href]) => `<a class="b" href="${esc(href)}" target="_blank" rel="noopener noreferrer">${icon("link")}<span>${esc(label)}</span></a>`;
  return links.length ? `<h3 class="lbl">${esc(T.web_lookup_links)}</h3><div class="lks">${links.map(link).join("")}</div>` : "";
}

const lookupNode = (cls, html) => {
  const box = document.createElement("div");
  box.className = cls;
  box.innerHTML = html;
  return box;
};
// The dialog's last button, which only closes or steps back.
function lookupLeave(text, fn) {
  const last = $("dlgActions").lastElementChild;
  last.textContent = text;
  last.onclick = fn;
}
function lookupOpen() {
  const list = lookups(),
    systemName = (system) => lookupSystems.find(([known]) => known === system)[1],
    row = ({ label, address, system }, n) =>
      `<li><button type="button" class="lu" data-edit="${n}" aria-label="${esc(T.action_edit + " " + label)}"><b>${esc(label)}</b><small>${esc(systemName(system))}</small><span class="mono">${esc(address)}</span></button>` +
      `<button type="button" class="b ic" data-up="${n}" aria-label="${esc(T.action_move_up)}"${n ? "" : " disabled"}>${icon("up")}</button>` +
      `<button type="button" class="b ic" data-up="${n + 1}" aria-label="${esc(T.action_move_down)}"${n < list.length - 1 ? "" : " disabled"}>${icon("up", "flip")}</button></li>`,
    body = lookupNode("", list.length ? `<ol class="lul">${list.map(row).join("")}</ol>` : `<p class="dtx">${esc(T.value_none)}</p>`),
    add = button(T.web_lookup_add, () => lookupEdit(lookups().length), "p");
  add.disabled = list.length >= lookupMost;
  body.addEventListener("click", (e) => {
    const { edit, up } = e.target.closest("button")?.dataset || {};
    if (edit) return lookupEdit(Number(edit));
    if (!up) return;
    const moved = lookups();
    moved.splice(up - 1, 0, ...moved.splice(up, 1));
    lookupStore(moved);
  });
  showDialog(T.web_lookup_links, "", [add], null, [body]);
  lookupLeave(T.control_close, closeDialog);
}
// Keeps the list and shows it, in the dialog and the pane.
function lookupStore(list) {
  const isKept = lookupKeep(list);
  lookupOpen();
  if (!isKept) lookupSay(T.web_lookup_not_kept);
  if (S.v === "store") renderPane();
}
function lookupSay(text) {
  const line = lookupNode("dtx le", esc(text));
  line.setAttribute("role", "alert");
  $("dlgBody").querySelector(".le")?.remove();
  $("dlgBody").append(line);
}
// One template's form; `n` past the last adds one.
function lookupEdit(n) {
  const was = lookups()[n] || { label: "", address: "", system: "" },
    offered = Object.keys(lookupTokens).filter((token) => !lookupUnoffered.includes(token)),
    body = lookupNode(
      "",
      `<label class="fld"><span>${esc(T.web_lookup_label)}</span><input id="lookupLabel" value="${esc(was.label)}" maxlength="${lookupLabelMost}" autocomplete="off" /></label>` +
        `<label class="fld"><span>${esc(T.gauge_address)}</span><input id="lookupAddress" class="mono" value="${esc(was.address)}" placeholder="https://" inputmode="url" autocomplete="off" autocapitalize="off" spellcheck="false" /></label>` +
        `<div class="fld"><span>${esc(T.web_lookup_tokens)}</span><div class="lut">${offered.map((token) => `<button type="button" class="chip mono" data-token="${token}">{${token}}</button>`).join("")}</div></div>` +
        `<label class="fld"><span>${esc(T.fact_system)}</span><select id="lookupSystem">${lookupSystems.map(([v, text]) => `<option value="${v}"${v === was.system ? " selected" : ""}>${esc(text)}</option>`).join("")}</select></label>`,
    ),
    save = button(T.control_save, () => {
      const one = { label: $("lookupLabel").value.trim(), address: $("lookupAddress").value.trim(), system: $("lookupSystem").value },
        fault = lookupFault(one),
        list = lookups();
      if (fault) return lookupSay(fault);
      list[Math.min(n, list.length)] = one;
      lookupStore(list);
    }, "p"),
    remove = button(T.control_remove, () => lookupStore(lookups().filter((_, at) => at !== n)), "df");
  body.addEventListener("click", (e) => {
    const { token } = e.target.closest("button")?.dataset || {},
      box = $("lookupAddress");
    if (!token) return;
    box.setRangeText("{" + token + "}", box.selectionStart, box.selectionEnd, "end");
    box.focus();
  });
  showDialog(was.label ? T.web_lookup_edit : T.web_lookup_add, "", was.label ? [save, remove] : [save], null, [body]);
  lookupLeave(T.button_cancel, lookupOpen);
  $("dlgForm").onsubmit = (e) => {
    e.preventDefault();
    save.click();
  };
  $("lookupLabel").focus();
}
clicks.lookups = lookupOpen;
// Another tab of this browser may change them.
addEventListener("storage", (e) => e.key === lookupKey && S.v === "store" && renderPane());
