// Activities: this page's uploads, the console's work, what ended.
const ownKind = (j) => (j.install ? "install" : j.replace ? "replace" : "upload");
const ownItem = (j) => {
  const t = served(j);
  return {
    key: "j" + j.id,
    kind: ownKind(j),
    name: live(j),
    done: j.done,
    total: j.size,
    share: j.size && j.status !== "waiting" ? shareOf(j.done, j.size) : null,
    rate: j.status === "running" ? j.rate : null,
    eta: t?.eta ?? null,
    stalled: !!t?.eta_stalled,
    note: j.note || (j.status === "waiting" ? T.job_waiting : t?.eta_stalled ? T.job_stalled : ""),
    alert: installWarn(t) || j.alert || "",
    waiting: j.status === "waiting",
    warn: j.warn,
    cancel: () => cancelJob(j),
  };
};
const stepWords = { download: T.job_downloading, unpack: T.job_unpacking, install: T.job_installing };
const shareText = (a) => {
  const share = a.share == null ? "" : fill(T.percent_small, count(a.share));
  return a.step && share ? fill(T.job_step_share, a.step, share) : a.step || share;
};
const serverItem = (t) => ({
  key: "t" + t.id,
  kind: t.job,
  name: t.name,
  text: t.text,
  done: t.done,
  total: t.total,
  bytes: t.bytes,
  share: t.phase === "waiting" ? null : t.share,
  step: t.step ? stepWords[t.step] : "",
  // What follows has no size to count yet.
  more: t.more_steps,
  asking: t.asking,
  warn: t.asking,
  rate: t.rate,
  eta: t.eta,
  stalled: !!t.eta_stalled,
  note: t.phase === "waiting" ? (t.job === "queued" ? T.job_waiting : T.job_queued) : t.phase === "stopping" ? T.job_cancelling : t.asking ? T.job_needs_answer : t.eta_stalled ? T.job_stalled : "",
  alert: installWarn(t),
  waiting: t.phase === "waiting",
  stopping: t.phase === "stopping",
  device: t.device,
  // A job changing NAND stops only from the console.
  cancel: t.console_only ? null : () => cancelTransfer(t.id),
});
const endedItem = (j) => ({
  key: "e" + j.id,
  kind: ownKind(j),
  name: live(j),
  ended: j.status,
  size: j.size,
  cause: j.cause,
  fix: j.fix,
});
const saveWords = { kept: T.job_save_kept, restored: T.job_save_restored, backup_kept: T.job_save_backup_kept };
const saveWarnCodes = new Set(["save_not_restored", "save_size_changed", "save_missing"]);
function recentItem(r, key) {
  // A job cancelled before it began carries a reason of its own.
  const e = r.state === "failed" || r.state === "warning" || (r.state === "cancelled" && r.code !== "cancelled") ? fault(r, r.message) : {},
    warn = r.state === "warning" ? installWarn(r) : "",
    cause = r.code ? [e.brief, warn].filter(Boolean).join(" · ") : warn || e.brief;
  const redundant = r.state === "warning" && r.save === "backup_kept" && saveWarnCodes.has(r.code);
  const save = !redundant && r.save ? saveWords[r.save] : "";
  const kept = r.save_backup || "",
    old = r.old_version_gone ? T.job_old_gone : "";
  return { key, kind: r.job || r.kind, name: r.name, text: r.text, ended: r.state, size: r.size, cause, fix: e.fix, old, save, kept, undo: r.undo, tickets: r.tickets };
}
// Finished work keeps its key when older rows leave.
function recentItems() {
  const runs = new Map();
  return S.recent
    .slice()
    .reverse()
    .map((r) => {
      const work = r.kind + "/" + r.name,
        n = runs.get(work) || 0;
      runs.set(work, n + 1);
      return recentItem(r, "r" + work + "#" + n);
    });
}
function activityItems() {
  const mine = new Set(jobs.filter((j) => j.status === "running").map(live));
  // The console's own list holds the installs that reached it.
  const told = new Set(S.recent.map((r) => r.name));
  // A file this page sends is listed once, as the console does.
  const now = [...jobs.map(ownItem), ...S.transfers.filter((t) => !((t.kind === "upload" || t.kind === "install") && mine.has(t.name))).map(serverItem)];
  return {
    active: now.filter((a) => !a.waiting),
    queued: now.filter((a) => a.waiting),
    done: [...ended.filter((j) => !told.has(live(j))).map(endedItem), ...recentItems()].slice(0, keptEnded),
  };
}
// Done of the whole, each with its unit; plain counts for a job of items.
const progress = (a) => {
  const part = a.bytes === false ? count : size;
  return a.total ? part(a.done) + " / " + part(a.total) : part(a.done);
};
const activityRow = (key) => Object.values(activityItems()).flat().find((a) => a.key === key);
const endWords = { done: T.job_ok, warning: T.job_warning, failed: T.job_failed, cancelled: T.job_cancelled };
const endHtml = (a) =>
  `<b class="end ${a.ended}">${esc(endWords[a.ended])}</b>` +
  [a.size && size(a.size), a.cause, a.fix, a.old, a.save, a.kept].filter(Boolean).map((s, n) => `<span${n ? ' class="c"' : ""}>· ${esc(s)}</span>`).join("") +
  (a.undo
    ? `<span class="ua"><button class="b" data-a="undo" data-v="${a.undo}">${esc(T.action_undo)}</button>` +
      // Ticket copies are deleted only on the console, after its warning.
      (a.tickets ? "" : `<button class="b d" data-a="forget" data-v="${a.undo}">${esc(T.action_forget)}</button>`) +
      "</span>"
    : "");
function makeActivity(a) {
  const node = document.createElement("div");
  node.dataset.key = a.key;
  node.className = a.head ? "sh lbl" : a.none ? "de" : "ar " + inkOf(a.kind);
  if (a.ended) node.innerHTML = `<span class="k"></span><span class="an"></span><span class="st"></span>`;
  else if (!a.head && !a.none)
    node.innerHTML =
      `<span class="k"></span><span class="an"></span><progress max="100"></progress><span class="pc n"></span>` +
      `<span class="dn n"></span><span class="rt n"></span><span class="et n"></span>` +
      `<button class="b ic x" data-a="cancel" aria-label="${esc(T.action_cancel)}">${icon("x")}</button>`;
  return node;
}
function fillActivity(node, a) {
  if (a.none) return void (node.textContent = T.empty_no_activity);
  if (a.head) {
    const html = esc(a.head) + `<span>${esc(counted(T.count_items, a.count))}</span>`;
    if (node.dataset.html !== html) node.innerHTML = node.dataset.html = html;
    return;
  }
  const [kind, name, third, pc, dn, rt, et] = node.children;
  const label = a.name + a.text + a.device + (a.alert || "");
  if (node.dataset.name !== label) {
    const at = a.text ? 0 : a.name.lastIndexOf("/") + 1;
    node.dataset.name = label;
    kind.textContent = kindName(a.kind);
    // A path that does not fit loses its start, character by character.
    const shown = a.text || a.name.slice(at);
    name.innerHTML =
      (at ? `<span class="pt"><bdi dir="ltr">${esc(a.name.slice(0, at))}<b>${esc(shown)}</b></bdi></span>` : `<b>${esc(shown)}</b>`) +
      (a.device ? `<small>${esc(a.device)}</small>` : "") +
      (a.alert ? `<small class="aw">${icon("warn")}${esc(a.alert)}</small>` : "");
  }
  const cur = narrow.matches && S.v === "activity" && S.cursor.activity === a.key;
  node.classList.toggle("cur", cur);
  if (a.ended) {
    const html = endHtml(a);
    node.className = "ar " + inkOf(a.kind) + " " + ({ done: "ok", warning: "w", failed: "f" }[a.ended] || "q") + (cur ? " cur" : "");
    if (node.dataset.html !== html) third.innerHTML = node.dataset.html = html;
    return;
  }
  node.classList.toggle("q", a.waiting);
  node.classList.toggle("warn", !!a.warn);
  const x = node.lastChild,
    locked = !a.cancel;
  if (x.dataset.locked !== String(locked)) {
    x.dataset.locked = locked;
    x.innerHTML = icon(locked ? "lock" : "x");
    x.setAttribute("aria-label", locked ? T.toast_console_only : T.action_cancel);
    x.title = locked ? T.toast_console_only : "";
  }
  x.disabled = locked || !!a.stopping;
  if (a.share != null || (a.waiting && a.total)) third.value = a.share || 0;
  else third.removeAttribute("value");
  pc.textContent = a.asking ? "" : shareText(a);
  dn.textContent = a.waiting ? (a.total && a.bytes !== false ? size(a.total) : "") : progress(a);
  rt.textContent = a.waiting ? "" : speed(a.rate);
  et.textContent = a.note || T.fact_eta + " " + eta(a.eta);
}
// Rows stay in place, so focus and clicks survive a poll.
function sync(box, items) {
  const old = new Map([...box.children].map((n) => [n.dataset.key, n]));
  items.forEach((item, at) => {
    let node = old.get(item.key);
    if (node) old.delete(item.key);
    else node = makeActivity(item);
    fillActivity(node, item);
    if (box.children[at] !== node) box.insertBefore(node, box.children[at] || null);
  });
  for (const node of old.values()) node.remove();
}
// The cursor follows its work between sections, as on the console.
let followed = null;
function follow(list) {
  let a = list.find((x) => x.key === S.cursor.activity);
  if (!a && followed) a = list.find((x) => nameOf(x.name) === followed.name) || list[Math.min(followed.at, list.length - 1)];
  a = a || list[0];
  S.cursor.activity = a ? a.key : null;
  followed = a && { name: nameOf(a.name), at: list.indexOf(a) };
}
// The strip's time left: its running rows' longest.
const stripLeft = (active) => {
  const running = active.filter((a) => !a.stopping);
  if (running.some((a) => a.asking)) return T.job_needs_answer;
  if (running.some((a) => a.stalled)) return T.job_stalled;
  const known = running.length && running.every((a) => a.eta != null && !a.more);
  return T.fact_eta + " " + eta(known ? Math.max(...running.map((a) => a.eta)) : null);
};
function renderActivity() {
  const { active, queued, done } = activityItems(),
    items = [];
  if (S.v === "activity") follow((rows = [...active, ...queued, ...done]));
  for (const [key, head, list] of [["-a", T.section_active, active], ["-q", T.section_queued, queued], ["-d", T.section_done, done]])
    if (list.length) items.push({ key, head, count: list.length }, ...list);
  // Until both lists are heard the strip stays blank.
  if (!items.length && endedSeen != null && transfersSeen) items.push({ key: "-", none: true });
  sync($("acts"), items);
  activeNow = active.length + queued.length;
  // A script counts each step anew: beside others it is left out.
  const lone = active.length === 1 ? active[0] : null,
    sized = active.filter((a) => a.total && a.bytes !== false && (lone || !a.step)),
    total = sized.reduce((n, a) => n + a.total, 0),
    moved = sized.reduce((n, a) => n + a.done, 0),
    rate = active.reduce((n, a) => n + (a.rate || 0), 0),
    share = lone ? lone.share : total ? shareOf(moved, total) : null,
    told = shareText(lone || { share });
  $("agg").innerHTML = activeNow
    ? `<progress max="100"${share == null ? "" : ` value="${share}"`}></progress><b>${esc(told)}</b><span>${size(moved)} / ${size(total)}</span>` +
      `<span>${speed(rate)}</span><span>${stripLeft(active)}</span>`
    : "";
  document.title = told ? told + " · " + C.name : C.name;
  const word = planned(),
    chip = $("whenDone");
  chip.hidden = !activeNow && word === "nothing";
  chip.textContent = word === "nothing" ? T.control_when_done : leaves[word][3];
  chip.setAttribute("aria-pressed", word !== "nothing");
  for (const c of document.querySelectorAll(".cnt.a")) c.textContent = activeNow || "";
}
// Batches the redraws that running work asks for.
function tick() {
  if (ticking) return;
  ticking = setTimeout(() => {
    ticking = 0;
    renderActivity();
    for (const tr of $("list").querySelectorAll("tr[data-job]")) {
      const j = [...jobs, ...others()].find((x) => String(x.id) === tr.dataset.job);
      if (!j) continue;
      tr.cells[2].innerHTML = ghostSize(j);
      tr.cells[3].textContent = jobNote(j);
    }
    const t = S.v === "files" ? picked() : [];
    if (S.v === "activity") renderPane();
    else if (t.length === 1 && t[0].job) $("card").innerHTML = panes[S.v]().card;
  }, tickMs);
}
function jobsChanged(j) {
  if (S.v === "files" && parentOf(j.target) === S.folder) renderList();
  tick();
}
