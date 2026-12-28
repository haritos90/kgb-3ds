// Requests: one status read for every view; lists and the log only on screen.
const docked = () => !narrow.matches && !S.min && ["files", "titles", "homebrew", "store"].includes(S.v);
const activityShown = () => S.v === "activity" || (narrow.matches ? S.v === "home" : docked() && S.dock === "activity");
const logShown = () => S.v === "log" || (docked() && S.dock === "log");
function takeInfo(i) {
  if (!themeSending && i.settings.web_theme !== webTheme) takeTheme(i.settings.web_theme);
  const now = performance.now();
  if (lastInfo) {
    const seconds = (now - lastInfo.at) / 1000;
    rates = { rx: Math.max(0, (i.rx - lastInfo.rx) / seconds), tx: Math.max(0, (i.tx - lastInfo.tx) / seconds) };
  }
  lastInfo = { at: now, rx: i.rx, tx: i.tx };
  const sameTitles = S.info && S.info.titles === i.titles,
    samePlan = S.info && S.info.when_done === i.when_done;
  S.info = i;
  const remarked = useMarks(i.marks),
    reshaped = useShape(i.settings);
  if (remarked || reshaped) render();
  if (!sameTitles) renderNav();
  if (!samePlan) tick();
  power = { battery: i.battery, lasts: i.battery_lasts_bytes };
  renderSide();
  if (S.v === "system" || S.v === "home") {
    const box = $("list"),
      top = box.scrollTop;
    $("bar").innerHTML = bars[S.v]();
    box.innerHTML = lists[S.v]();
    box.scrollTop = top;
    renderPane();
  }
  storeFollow(i.store + " " + i.titles);
  return checkEnded(i.ended);
}
const rowSig = (r) =>
  JSON.stringify([r.own, r.device, r.kind, r.name, r.job, r.text, r.size, r.ok, r.message, r.code, r.dsiware, r.needs_seed, r.state]);
// Rows added since `prev`, even across ring eviction.
function freshRecent(prev, rows, delta) {
  if (!delta || !rows.length) return [];
  const a = prev.map(rowSig),
    b = rows.map(rowSig);
  if (a.length === b.length && a.every((s, i) => s === b[i])) {
    return prev.some((r, i) => r.undo && !rows[i].undo) ? [] : rows.slice(-Math.min(rows.length, delta));
  }
  const hi = Math.min(a.length, b.length),
    lo = Math.max(0, b.length - delta);
  for (let m = hi; m >= lo; m--) {
    let ok = true;
    for (let i = 0; i < m && ok; i++) ok = a[a.length - m + i] === b[i];
    if (ok) return rows.slice(m);
  }
  return rows.slice(-Math.min(rows.length, delta));
}
// Reads the Done list only when it moves.
function checkEnded(stamp) {
  if (stamp === endedSeen) return;
  return request(api + "recent").then((rows) => {
    const added = endedSeen == null ? [] : freshRecent(S.recent, rows, (stamp - endedSeen) >>> 0);
    // A device's own request already told it what failed.
    const failedAdded = added.filter((r) => r.state === "failed" && !r.own && !r.device),
      unshown = [];
    for (const r of added) {
      const name = nameOf(r.name),
        alert = r.state === "warning" ? installWarn(r) : "";
      if (alert && warnedInstalls.get(name) !== alert) unshown.push(name + " · " + alert);
      warnedInstalls.delete(name);
    }
    if (failedAdded.length) notice(failedAdded.map((r) => r.name + ": " + onward(fault(r, r.message).brief)).join(" · "));
    else if (unshown.length) notice(unshown.join(" · "), "warn");
    // Work elsewhere, or an install and delete, changes the folder.
    if (endedSeen != null && S.v === "files" && performance.now() - listedAt > 4 * relistMs) list(true);
    endedSeen = stamp;
    S.recent = rows;
    // The strip is drawn now; the timer refreshes the rest.
    renderActivity();
    tick();
  });
}
function schedule() {
  clearTimeout(pollTimer);
  if (stopped || document.hidden) return;
  pollTimer = setTimeout(poll, failing ? lostPollMs : busy || jobs.length || S.v === "system" ? busyPollMs : idlePollMs);
}
async function poll() {
  if (stopped || document.hidden) return;
  if (polling) return void (pollAgain = true);
  polling = true;
  clearTimeout(pollTimer);
  const work = [request(api + "info" + (S.v === "system" ? "?load=1" : "")).then(takeInfo)];
  if (busy || jobs.length || activityShown())
    work.push(
      request(api + "transfers").then((items) => {
        busy = items.length > 0;
        const before = others().map((j) => j.id).join();
        S.transfers = items;
        transfersSeen = true;
        const liveIds = new Set(items.map((t) => t.id));
        for (const id of warnedTransfers.keys()) if (!liveIds.has(id)) warnedTransfers.delete(id);
        const alerts = [];
        for (const t of items) {
          const alert = installWarn(t);
          if (!alert || warnedTransfers.get(t.id) === alert) continue;
          warnedTransfers.set(t.id, alert);
          const name = nameOf(t.name);
          if (warnedInstalls.get(name) === alert) continue;
          warnedInstalls.set(name, alert);
          alerts.push(name + " · " + alert);
        }
        if (alerts.length) notice(alerts.join(" · "), "warn");
        if (S.v === "files" && others().map((j) => j.id).join() !== before) list(true);
        tick();
      }),
    );
  if (logShown()) work.push(request(api + "log?since=" + encodeURIComponent(logSeq)).then(takeLog));
  const failures = (await Promise.allSettled(work)).filter((r) => r.status === "rejected").map((r) => r.reason);
  // One notice per failure streak, not one per poll.
  if (!stopped && !failing) for (const e of failures) if (e.status && e.status !== 503) notice(e.message);
  failing = failures.length > 0;
  S.lost = failures.some((e) => e.status == null);
  renderStatus();
  polling = false;
  if (pollAgain) {
    pollAgain = false;
    return poll();
  }
  schedule();
}
document.addEventListener("visibilitychange", () => (document.hidden ? clearTimeout(pollTimer) : poll()));
