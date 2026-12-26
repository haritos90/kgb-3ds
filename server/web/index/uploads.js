// One token per upload job, keeping senders apart.
function uploadToken() {
  if (typeof crypto !== "undefined" && crypto.getRandomValues) {
    const bytes = new Uint8Array(16);
    crypto.getRandomValues(bytes);
    return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
  }
  return Date.now().toString(36) + "-" + Math.random().toString(36).slice(2) + "-" + jobSeq;
}
const uploadHeaders = (j) => (j.token ? { [C.upload_header]: j.token } : {});
// Uploads: two at a time, installs one at a time; resumed after a break.
function enqueue(file, target, parents = [], replace = false, install = false) {
  if (install && !isType(file.name, types.install)) return notice(failed(F.unsupported_package, file.name).message);
  const j = { id: ++jobSeq, token: uploadToken(), file, size: file.size, target, parents, install, replace, status: "waiting", done: 0, rate: 0, note: "" };
  jobs.push(j);
  pump();
  jobsChanged(j);
  schedule();
}
function cancelJob(j) {
  if (j.cancelled) return;
  j.cancelled = true;
  if (j.xhr) j.xhr.abort();
  if (j.controller) j.controller.abort();
  if (j.wake) j.wake();
  if (j.status === "waiting") finish(j, "cancelled");
}
function finish(j, status) {
  const name = nameOf(j.target);
  tellWhy(j, "");
  Object.assign(j, { status, note: "", file: null, xhr: null });
  jobs.splice(jobs.indexOf(j), 1);
  ended.unshift(j);
  ended.length = Math.min(ended.length, keptEnded);
  if (!jobs.length) mkdirs.clear();
  if (status === "cancelled" || status === "failed") warnedInstalls.delete(live(j));
  if (status === "done") {
    if (parentOf(j.target) === S.folder && !S.entries.some((e) => e.name === name)) S.entries.push({ name, size: j.size });
    relist(j.target);
  }
  pump();
  jobsChanged(j);
}
function ensureDir(p) {
  if (!mkdirs.has(p))
    mkdirs.set(
      p,
      (async () => {
        const r = await fetch(pathURL(p), { method: "MKCOL" });
        if (r.ok) return void (wroteAt = performance.now());
        const e = failure(await r.text(), r.status);
        if (e.failure === F.collection_exists) {
          const data = await request(api + "ls?path=" + encodeURIComponent(p));
          if (Array.isArray(data.entries)) return;
        }
        throw e;
      })().catch((e) => {
        mkdirs.delete(p);
        throw e;
      }),
    );
  return mkdirs.get(p);
}
// After a write the console opens no system keyboard for three seconds.
let wroteAt = -Infinity;
const canSend = () => performance.now() - wroteAt < 2000;
// Jobs the system keyboard holds back.
const heldBack = new Set();
const isHeldBack = (e) => e.failure === F.keyboard_open;
// The first held back says why; the last to go on hides it.
function tellWhy(j, why) {
  if (why === (j.why || "")) return;
  const was = j.why;
  j.why = why;
  if (why) {
    if (!heldBack.size) notice(why);
    heldBack.add(j);
  } else if (heldBack.delete(j) && !heldBack.size) unnotice(was);
}
const longestPause = 15;
const pauseAfter = (tries) => Math.min(2 ** tries, longestPause);
// Ends early when `j` is cancelled.
const pause = (j, seconds) =>
  new Promise((resolve) => {
    const timer = setTimeout(wake, seconds * 1000);
    function wake() {
      clearTimeout(timer);
      j.wake = null;
      resolve();
    }
    j.wake = wake;
  });
// Makes `folders`; those the system keyboard holds back come back.
async function makeFolders(folders) {
  for (const [at, p] of folders.entries())
    try {
      await ensureDir(p);
    } catch (e) {
      if (!isHeldBack(e)) throw e;
      return folders.slice(at);
    }
  return [];
}
// Makes `folders` once the system keyboard has closed.
async function makeLate(folders) {
  const wait = {};
  try {
    for (let tries = 0; folders.length; tries++) {
      tellWhy(wait, failed(F.keyboard_open).message);
      await pause(wait, pauseAfter(tries));
      folders = await makeFolders(folders);
    }
  } finally {
    tellWhy(wait, "");
  }
}
// Where a job's bytes go: an install by its name, a file by its path.
const sendURL = (j) => (j.install ? api + "install/" + encodeURIComponent(nameOf(j.target)) : pathURL(j.target));
const partURL = (j) => (j.install ? sendURL(j) : api + "part?path=" + encodeURIComponent(j.target));
async function cancelUpload(j) {
  if (!j.started) return finish(j, "cancelled");
  j.status = "running";
  try {
    await request(partURL(j), { method: "DELETE", headers: uploadHeaders(j) });
  } catch (e) {
    notice(nameOf(j.target) + ": " + onward(e.message));
  }
  finish(j, "cancelled");
}
function uploadAttempt(j, received) {
  return new Promise((resolve, reject) => {
    const x = (j.xhr = new XMLHttpRequest()),
      started = performance.now();
    let timer,
      settled = false,
      loadedBefore = 0;
    const done = (error, status) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      j.xhr = null;
      if (error) reject(error);
      else resolve(status);
    };
    const retry = (e) => Object.assign(e, { retry: true });
    const watch = () => {
      clearTimeout(timer);
      timer = setTimeout(() => x.abort(), 30000);
    };
    j.started = true;
    x.open("PUT", sendURL(j));
    for (const [name, value] of Object.entries({ ...pageHeaders, ...uploadHeaders(j) })) x.setRequestHeader(name, value);
    x.setRequestHeader("Content-Type", "application/octet-stream");
    // Never replace a file unless asked.
    if (!j.replace && !j.install) x.setRequestHeader("If-None-Match", "*");
    if (j.size) x.setRequestHeader("Content-Range", "bytes " + received + "-" + (j.size - 1) + "/" + j.size);
    x.upload.onprogress = (e) => {
      if (e.loaded > loadedBefore) {
        loadedBefore = e.loaded;
        watch();
      }
      j.done = Math.min(j.size, received + e.loaded);
      j.rate = (e.loaded * 1000) / Math.max(1, performance.now() - started);
      j.note = j.done >= j.size ? T.update_finishing : "";
      j.warn = false;
      tick();
    };
    x.onload = () => {
      if (x.status >= 200 && x.status < 300) {
        wroteAt = performance.now();
        const reply = parsed(x.responseText);
        if (reply.restarting) restarting();
        j.alert = installWarn(reply);
        j.undo = x.getResponseHeader(C.undo_header);
        return done(null, x.status);
      }
      const error = failure(x.responseText, x.status);
      if (x.status === 401 && !asksNandPin(error)) signedOut();
      error.retry = x.status === 0 || x.status === 416 || (x.status >= 500 && x.status !== 507);
      done(error);
    };
    x.onerror = x.ontimeout = x.onabort = () => done(retry(failed(F.upload_interrupted)));
    watch();
    try {
      x.send(received ? j.file.slice(received) : j.file);
    } catch (e) {
      done(e);
    }
  });
}
async function uploadPart(j) {
  const controller = (j.controller = new AbortController()),
    timer = setTimeout(() => controller.abort(), 30000);
  try {
    const r = await fetch(partURL(j) + (j.install ? "?" : "&") + "size=" + j.size, { method: "POST", cache: "no-store", headers: uploadHeaders(j), signal: controller.signal });
    if (!r.ok) {
      const error = failure(await r.text(), r.status);
      error.retry = (r.status >= 500 && r.status !== 507) || r.status === 416;
      throw error;
    }
    const data = await r.json();
    if (data.keyboard_open) throw failed(F.keyboard_open);
    if (!Number.isSafeInteger(data.received) || data.received < 0 || data.received > j.size) throw Object.assign(failed(F.resume_mismatch), { retry: false });
    return data.received;
  } catch (e) {
    if (e.retry == null) e.retry = true;
    throw e;
  } finally {
    clearTimeout(timer);
    j.controller = null;
  }
}
async function start(j) {
  j.status = "running";
  try {
    let retries = 0,
      waits = 0,
      status;
    while (!j.cancelled) {
      try {
        for (const p of j.parents) if (!j.cancelled) await ensureDir(p);
        if (j.cancelled) break;
        let received = 0;
        const reconnect = j.started && j.size > 0;
        // Asked first, so no body is sent only to be refused.
        if (reconnect || !canSend()) {
          received = await uploadPart(j);
          if (j.cancelled) break;
          if (reconnect && received === j.size) {
            status = 0;
            break;
          }
          j.done = received;
        }
        j.note = reconnect ? T.web_resuming : T.update_starting;
        tellWhy(j, "");
        tick();
        status = await uploadAttempt(j, received);
        break;
      } catch (e) {
        if (j.cancelled) break;
        const isHeld = isHeldBack(e);
        if (!isHeld && (!j.size || !e.retry || retries >= maxRetries)) throw e;
        // Typing may take long: only lost connections are counted.
        const delay = pauseAfter(isHeld ? waits++ : retries++);
        tellWhy(j, isHeld ? e.message : "");
        Object.assign(j, { note: isHeld ? T.job_waiting : fill(T.web_reconnecting, count(delay), count(retries), count(maxRetries)), warn: true, rate: 0 });
        tick();
        await pause(j, delay);
      }
    }
    if (j.cancelled) return await cancelUpload(j);
    const alert = j.alert || installWarn(served(j));
    j.cause = [status === 202 && T.job_queued, alert].filter(Boolean).join(" · ");
    finish(j, alert ? "warning" : "done");
    if (alert) warnInstall(live(j), alert, status === 202 ? T.job_queued : "");
    offerUndo([j.undo], nameOf(j.target));
    poll();
  } catch (e) {
    if (j.cancelled) return await cancelUpload(j);
    notice(e.message);
    Object.assign(j, { cause: e.brief || e.message, fix: e.fix });
    finish(j, "failed");
  }
}
function pump() {
  for (const install of [false, true]) {
    let count = jobs.filter((j) => j.status === "running" && j.install === install).length;
    for (const j of jobs) {
      if (count >= (install ? 1 : 2)) break;
      if (j.status === "waiting" && j.install === install) {
        count++;
        start(j);
      }
    }
  }
}
const lowBattery = (bytes) => power.lasts != null && bytes >= power.lasts;
const batteryNote = () => fill(T.prompt_battery, count(power.battery));
function addFiles(files, base, install = false) {
  const items = Array.from(files).map((file) => {
    const parts = (file.webkitRelativePath || file.name).split("/").filter(Boolean);
    const target = install ? installTarget(file.name) : join(base, parts.join("/"));
    let parent = base;
    const parents = install ? [] : parts.slice(0, -1).map((n) => (parent = join(parent, n)));
    return { file, target, parents };
  });
  guard(() => queue(items, base, install))();
}
// Lower-case targets that are files on the card already.
async function existing(items, base) {
  const prefix = join(base, ""),
    depths = new Map(),
    taken = new Set();
  for (const i of items) {
    const [top, ...below] = i.target.slice(prefix.length).split("/"),
      key = top.toLowerCase();
    if (below.length) depths.set(key, Math.max(depths.get(key) || 0, below.length));
  }
  const listing = await request(api + "ls?path=" + encodeURIComponent(base));
  for (const e of listing.entries) {
    const p = join(base, e.name),
      depth = depths.get(e.name.toLowerCase());
    if (!e.dir) taken.add(p.toLowerCase());
    else if (depth) {
      const r = await fetch(api + "tree?path=" + encodeURIComponent(p) + "&depth=" + depth, { cache: "no-store" });
      const t = await r.text();
      if (!r.ok) throw failure(t, r.status);
      for (const line of t.split("\n").filter(Boolean)) {
        const found = JSON.parse(line);
        if (found.size != null) taken.add(found.path.toLowerCase());
      }
    }
  }
  return taken;
}
async function queue(items, base, install, folders = []) {
  const add = async (list, replace = () => false) => {
    const late = await makeFolders(folders);
    for (const i of list) enqueue(i.file, i.target, i.parents, replace(i), install);
    // All of them: an empty folder needs the ones above it.
    await makeLate(late);
  };
  if (install) {
    const title = items.length === 1 ? T.prompt_install_one : counted(T.prompt_install_many, items.length);
    if (lowBattery(items.reduce((n, i) => n + i.file.size, 0))) confirmAction(title, batteryNote(), T.button_install, () => add(items));
    else await add(items);
    return;
  }
  const taken = await existing(items, base),
    clash = (i) => taken.has(i.target.toLowerCase()),
    clashes = items.filter(clash),
    many = clashes.length > 1,
    shown = clashes.slice(0, 5).map((i) => i.target.slice(join(base, "").length));
  if (!clashes.length) return add(items);
  const choose = (text, list, replace, cls) =>
    button(
      text,
      guard(async () => {
        closeDialog();
        await add(list, replace);
      }),
      cls,
    );
  const rest = clashes.length - shown.length;
  showDialog(fill(T.web_replace_ask, many ? counted(T.count_files, clashes.length) : clashes[0].file.name), many ? (rest ? fill(T.names_and_more, shown.join(", "), count(rest)) : shown.join(", ")) : "", [
    choose(many ? T.web_replace_all : T.web_replace, items, clash, "p"),
    choose(many ? T.web_skip_all : T.web_skip, items.filter((i) => !clash(i))),
  ]);
}
for (const [input, install] of [
  ["fileInput", false],
  ["folderInput", false],
  ["installInput", true],
])
  $(input).onchange = () => {
    addFiles($(input).files, $(input).dataset.base || S.folder, install);
    $(input).value = "";
  };
async function walk(entry, base, parents, install, found) {
  if (entry.isFile) {
    const file = await new Promise((resolve, reject) => entry.file(resolve, reject));
    found.items.push({ file, target: install ? installTarget(file.name) : join(base, file.name), parents: install ? [] : parents });
  } else if (entry.isDirectory) {
    if (install) return notice(failed(F.install_needs_file).message);
    const p = join(base, entry.name),
      reader = entry.createReader();
    found.folders.push(p);
    for (;;) {
      const batch = await new Promise((resolve, reject) => reader.readEntries(resolve, reject));
      if (!batch.length) break;
      for (const child of batch) await walk(child, p, [...parents, p], false, found);
    }
  }
}
// Drops: on Install, a folder row or the open folder.
const hasFiles = (e) => e.dataTransfer && [...e.dataTransfer.types].some((t) => t.toLowerCase() === "files");
function dropTarget(node) {
  if (narrow.matches || !node.closest) return null;
  const box = node.closest(".inst"),
    pinned = node.closest(".pl");
  if (box) return { el: box, install: true };
  if (pinned) return { el: pinned, base: pinned.dataset.v, pinned: true };
  if (S.v !== "files" || !node.closest("#list")) return null;
  const tr = node.closest("tr.dir");
  return tr ? { el: tr, base: join(S.folder, rows[tr.sectionRowIndex].name) } : { el: $("list"), base: S.folder };
}
function markDrop(el) {
  for (const node of document.querySelectorAll(".drop")) if (node !== el) node.classList.remove("drop");
  if (el) el.classList.add("drop");
}
addEventListener("dragover", (e) => {
  if (!hasFiles(e)) return;
  e.preventDefault();
  const t = dropTarget(e.target);
  markDrop(t && t.el);
  e.dataTransfer.dropEffect = t ? "copy" : "none";
});
addEventListener("dragleave", (e) => e.relatedTarget || markDrop(null));
addEventListener("drop", async (e) => {
  if (!hasFiles(e)) return;
  e.preventDefault();
  const t = dropTarget(e.target);
  markDrop(null);
  if (!t) return;
  if (!t.install && !t.pinned && S.readOnly) return notice(failed(F.collection_read_only).message);
  const entries = Array.from(e.dataTransfer.items || []).map((i) => (i.webkitGetAsEntry ? i.webkitGetAsEntry() : null)),
    files = Array.from(e.dataTransfer.files),
    found = { items: [], folders: [] };
  if (!entries.some(Boolean)) return addFiles(files, t.base, t.install);
  try {
    for (const entry of entries.filter(Boolean)) await walk(entry, t.base, [], t.install, found);
  } catch (error) {
    notice(error.message);
  }
  guard(() => queue(found.items, t.base, t.install, found.folders))();
});
