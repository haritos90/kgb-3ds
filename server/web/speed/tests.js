async function network() {
  const io = await counters();
  const test = { settings: pick(io), rcvbuf: io.rcvbuf, sndbuf: io.sndbuf, clock_mhz: io.clock_mhz };
  for (const side of SIDES) {
    step(T.panel_network + " " + LABEL[side]);
    estimate[side] = 0;
    test[side] = await series(side, sized(await estimateOf(side), TEST_RUN_S), TEST_RUNS, TEST_RUNS);
    estimate[side] = test[side].median;
  }
  return test;
}
async function card() {
  step(T.web_card);
  const probe = await post("debug/card?size=" + PROBE_BYTES);
  const slower = Math.min(rate(probe.bytes, probe.write_ms), rate(probe.bytes, probe.read_ms));
  const t = await post("debug/card?size=" + sized(slower, TEST_RUN_S / 2));
  return { ...t, write_mb_per_s: round(rate(t.bytes, t.write_ms)), read_mb_per_s: round(rate(t.bytes, t.read_ms)) };
}
// Through the card and back, as files go.
async function trip(bytes) {
  bytes = bytes || sized(await estimateOf("to_3ds"), TEST_RUN_S);
  const test = { settings: pick(await counters()), bytes };
  step(T.web_round_trip + " " + LABEL.to_3ds);
  await folder();
  try {
    const sent = await toCard(TRIP_FILE, bytes);
    test.to_3ds = { ms: Math.round(sent.ms), mb_per_s: round(rate(bytes, sent.ms)) };
    step(T.web_round_trip + " " + LABEL.to_mac);
    const got = await toMac(pathURL(TRIP_FILE));
    const amount = (n) => fill(T.size_bytes, count(n));
    if (got.bytes !== bytes) throw Error(T.web_round_trip + " · " + fill(T.amount_of, amount(got.bytes), amount(bytes)));
    test.to_mac = { ms: Math.round(got.ms), mb_per_s: round(rate(got.bytes, got.ms)) };
  } finally {
    await tidy([TRIP_FILE]);
  }
  return test;
}
async function internet() {
  step(T.web_internet);
  const url = $("url").value.trim();
  const t = await post("debug/internet" + (url ? "?url=" + encodeURIComponent(url) : ""));
  return { ...t, mb_per_s: round(rate(t.bytes, t.ms - t.first_ms)) };
}
// Series the sweep runs, and the restarts it needs.
function sweepPlan(io) {
  const series = KNOBS.reduce((n, knob) => n + candidates(knob, io[knob.key]).length * knob.sides.length, 0);
  return { series, restarts: candidates(KNOBS[0], io.socket).length + 1 };
}
function expected(name) {
  if (name !== "sweep") return EXPECTED_S[name];
  const plan = sweepPlan(inForce || results.defaults || {});
  return plan.series * (2.3 * SWEEP_RUN_S + 0.4) + plan.restarts * 3;
}
// One knob at a time, others at their best so far.
async function sweep() {
  const start = pick(await counters()), began = performance.now();
  results.start = start;
  const test = { rows: [] }, seen = new Map();
  let best = { ...start };
  try {
    for (const knob of KNOBS) {
      let top = null;
      for (const value of candidates(knob, best[knob.key])) {
        const settings = { ...best, [knob.key]: value };
        const row = { knob: knob.key, value, settings };
        step(T.web_sweep + " · " + knob.name + " " + knob.show(value));
        const io = await apply(settings);
        Object.assign(row, { rcvbuf: io.rcvbuf, sndbuf: io.sndbuf });
        for (const side of knob.sides) {
          const key = side + " " + query(settings);
          if (!seen.has(key)) seen.set(key, await series(side, sized(await estimateOf(side), SWEEP_RUN_S), 2, 3));
          row[side] = seen.get(key);
        }
        row.score = round(knob.sides.reduce((n, side) => n + row[side].median, 0));
        test.rows.push(row);
        results.tests.sweep = test;
        render();
        if (!top || row.score > top.score) top = row;
      }
      best = { ...best, [knob.key]: top.value };
      test.rows.forEach((row) => (row.chosen = row.knob === knob.key ? row === top : row.chosen));
    }
    results.best = best;
    await apply(best);
  } catch (e) {
    if (!e.unreachable) await apply(start, "", { signal: null }).catch(() => {});
    throw e;
  } finally {
    test.seconds = Math.round((performance.now() - began) / 1000);
  }
  return test;
}
async function final() {
  const test = await network();
  test.trip = await trip();
  return test;
}
async function large() {
  const test = { settings: pick(await counters()) };
  for (const side of SIDES) {
    step(T.web_large + " " + LABEL[side]);
    test[side] = await series(side, LARGE_BYTES, 1, 1);
  }
  test.trip = await trip(LARGE_BYTES);
  return test;
}
// Starts `jobs` together; each rate, and all of them as one.
async function together(name, jobs) {
  step(T.web_parallel + " · " + name);
  const started = performance.now();
  const done = await Promise.all(jobs.map((go) => go()));
  const ms = performance.now() - started, bytes = done.reduce((n, d) => n + d.bytes, 0);
  return { runs: done.map((d) => round(rate(d.bytes, d.ms))), total: round(rate(bytes, ms)), bytes, ms: Math.round(ms) };
}
async function parallel() {
  const test = { settings: pick(await counters()), bytes: PARALLEL_BYTES };
  const files = [...Array(PARALLEL_FILES).keys()].map((n) => TRIP_FOLDER + "/parallel" + n + ".bin");
  const extra = TRIP_FOLDER + "/both.bin";
  await folder();
  try {
    const name = (side) => PARALLEL_FILES + " × " + LABEL[side];
    test.to_3ds = await together(name("to_3ds"), files.map((f) => () => toCard(f, PARALLEL_BYTES)));
    test.to_mac = await together(name("to_mac"), files.map((f) => () => toMac(pathURL(f))));
    const both = [() => toCard(extra, PARALLEL_BYTES), () => toMac(pathURL(files[0]))];
    test.both = await together(T.web_both_ways, both);
  } finally {
    await tidy([...files, extra]);
  }
  return test;
}
const TESTS = { network, card, trip, internet, sweep, final, large, parallel };

function show(io) {
  inForce = io;
  results.kept = io.kept;
  results.defaults = io.defaults;
  render();
}
function settingsRows() {
  const columns = [inForce, results.best, inForce && inForce.kept, inForce && inForce.defaults];
  const cells = (item, best) => columns.map((c, at) => (c && (best || at !== 1) ? item.show(c[item.key]) : "—"));
  const got = inForce ? size(inForce.rcvbuf) + " / " + size(inForce.sndbuf) : "—";
  const service = inForce ? size(inForce.socket_service) : "—";
  return [
    ...KNOBS.map((knob) => [knob.name, ...cells(knob, true)]),
    ...SWITCHES.map((item) => [item.name, ...cells(item, false)]),
    [T.web_socket_got, got, "", "", ""],
    [T.web_socket_service, "", "", service, ""],
    [T.monitor_cpu, inForce ? fill(T.unit_mhz, count(inForce.clock_mhz)) : "—", "", "", ""],
  ];
}
// The results table: test, settings, runs, median, per call, waits.
function resultRows() {
  const t = results.tests, rows = [];
  const measured = (test, settings, m, chosen) =>
    rows.push({
      cells: [test, settings, rates(m.runs) + (m.slow ? " " + T.web_slow : ""), rated(m.median),
        m.per_call == null ? "—" : size(m.per_call), m.wait_share == null ? "—" : fill(T.percent_small, count(m.wait_share * 100))],
      chosen,
    });
  const timed = (test, settings, mbPerS) => rows.push({ cells: [test, settings, "", rated(mbPerS), "", ""] });
  const pair = (label, test) =>
    test && SIDES.forEach((side) => test[side] && measured(label + " " + LABEL[side], brief(test.settings), test[side]));
  const trip = (label, test) =>
    test && SIDES.forEach((side) => test[side] && timed(label + " " + LABEL[side], size(test.bytes), test[side].mb_per_s));
  pair(T.panel_network, t.network);
  if (t.card) {
    timed(T.web_card_write, size(t.card.bytes), t.card.write_mb_per_s);
    timed(T.web_card_read, size(t.card.bytes), t.card.read_mb_per_s);
  }
  trip(T.web_round_trip, t.trip);
  if (t.internet) timed(T.web_internet, t.internet.url, t.internet.mb_per_s);
  for (const row of (t.sweep && t.sweep.rows) || []) {
    const knob = KNOBS.find((k) => k.key === row.knob);
    knob.sides.forEach((side) => measured(T.web_sweep + " " + LABEL[side], knob.name + " " + knob.show(row.value), row[side], row.chosen));
  }
  pair(T.web_best, t.final);
  trip(T.web_best_round_trip, t.final && t.final.trip);
  pair(T.web_large, t.large);
  trip(T.web_large_round_trip, t.large && t.large.trip);
  if (t.parallel)
    for (const [key, label] of [["to_3ds", PARALLEL_FILES + " × " + LABEL.to_3ds], ["to_mac", PARALLEL_FILES + " × " + LABEL.to_mac], ["both", T.web_both_ways]])
      if (t.parallel[key])
        rows.push({ cells: [T.web_parallel + " " + label, fill(T.web_each, size(t.parallel.bytes)), rates(t.parallel[key].runs), fill(T.web_total, rated(t.parallel[key].total)), "", ""] });
  return rows;
}
function fillTable(body, rows) {
  body.replaceChildren(
    ...rows.map((row) => {
      const tr = el("tr", null, row.chosen ? "best" : "");
      row.cells.forEach((cell, at) => tr.append(el(at ? "td" : "th", String(cell))));
      return tr;
    }),
  );
}
function render() {
  fillTable($("settings"), settingsRows().map((cells) => ({ cells })));
  fillTable($("results"), resultRows());
}
async function save() {
  results.saved = new Date().toISOString();
  try {
    await call(pathURL(RESULTS_FILE), {
      method: "PUT",
      body: JSON.stringify(results, null, 1),
      headers: { "Content-Type": "application/json" },
      signal: null,
    });
    $("saved").textContent = T.logpage_saved + " " + RESULTS_FILE + " · " + new Date().toLocaleTimeString();
  } catch (e) {
    notice(fill(T.web_results_not_saved, e.message));
  }
}

function step(text) {
  if (!job) return status(text);
  job.step = text;
  tick();
}
function status(text) {
  $("status").textContent = text;
}
function tick() {
  if (!job) return;
  const elapsed = (performance.now() - job.began) / 1000;
  $("bar").value = Math.min(99, (elapsed / job.planned) * 100);
  status(job.step + " · " + T.fact_eta + " " + clock(Math.max(0, job.planned - elapsed)));
}
function running(on) {
  document.querySelectorAll("[data-test], #all, #keep, #defaults").forEach((b) => (b.disabled = on));
  $("stop").disabled = !on;
}
async function start(names) {
  if (job) return;
  job = { controller: new AbortController(), stopped: false, began: performance.now(), step: T.update_starting };
  job.planned = names.reduce((n, name) => n + expected(name), 0);
  job.timer = setInterval(tick, 500);
  running(true);
  results.started = new Date().toISOString();
  $("notice").hidden = true;
  let ended = null;
  try {
    for (const name of names) {
      try {
        results.tests[name] = await TESTS[name]();
      } catch (e) {
        if (e instanceof Stopped || job.stopped || e.unreachable) throw e;
        results.errors.push(name + ": " + e.message);
        notice(e.message);
      }
      render();
      await save();
    }
  } catch (e) {
    ended = job.stopped ? T.job_cancelled : e.message;
    if (!job.stopped) notice(e.message);
  } finally {
    clearInterval(job.timer);
    results.stopped = job.stopped;
    job = null;
    $("bar").value = ended ? 0 : 100;
    status(ended || T.job_ok);
    running(false);
    render();
    await save();
  }
}
$("all").onclick = () => start(["network", "card", "trip", "internet", "sweep", "final"]);
document.querySelectorAll("[data-test]").forEach((b) => (b.onclick = () => start([b.dataset.test])));
$("stop").onclick = () => {
  job.stopped = true;
  job.controller.abort();
  status(T.files_stopping);
};
async function change(extra, settings, done) {
  running(true);
  try {
    await apply(settings, extra);
    status(done);
  } catch (e) {
    notice(e.message);
  } finally {
    running(false);
  }
}
$("keep").onclick = () => change("&keep=1", results.best || (inForce && pick(inForce)), T.web_kept);
$("defaults").onclick = () => change("defaults=1", null, T.web_back_to_defaults);
async function load() {
  try {
    const [info, io] = await Promise.all([json(api + "info"), counters()]);
    keepTheme(info.settings.web_theme);
    useMarks(info.marks);
    results.app = info.name + " " + info.version;
    results.console = { model: info.model, ip: info.ip, wifi: info.wifi };
    $("device").textContent =
      info.model + " · " + info.ip + " · " + results.app + " · " + T.gauge_wifi + " " + fill(T.diag_wifi_bars, count(info.wifi));
    show(io);
  } catch (e) {
    notice(e.message);
  }
}
render();
load();
