const api = C.api;
const MB = 1e6;
const KIB = 1024;
const MIB = KIB * KIB;
// Run sizes are whole multiples of this.
const CHUNK = 64 * KIB;
const PROBE_BYTES = 2 * MIB;
const MIN_RUN_BYTES = MIB;
const MAX_RUN_BYTES = 32 * MIB;
const LARGE_BYTES = 50 * MB;
const PARALLEL_BYTES = 15 * MB;
const PARALLEL_FILES = 3;
// Seconds one run aims for, in tests and in the sweep.
const TEST_RUN_S = 4;
const SWEEP_RUN_S = 2;
const TEST_RUNS = 3;
// A run slower than this ends its series.
const SLOW_RUN_MS = 8000;
// Runs further apart than this get a third.
const SPREAD = 0.15;
const RESTART_TIMEOUT_MS = 30000;
const RECONNECT_POLL_MS = 500;
// Answers in a row that show the new server is up.
const ANSWERS_UP = 2;
const RESULTS_FILE = C.app_dir + "/speed.json";
const TRIP_FOLDER = C.app_dir + "/speed-test";
const TRIP_FILE = TRIP_FOLDER + "/trip.bin";
const SIDES = ["to_3ds", "to_mac"];
const LABEL = { to_3ds: T.kind_upload, to_mac: T.kind_download };
// Fills a text's `{}` gaps in order.
// Gaps in turn, or numbered as the table writes named ones.
const fill = (text, ...values) => {
  let at = 0;
  return text.replace(/\{(\d*)\}/g, (_, n) => values[n ? n - 1 : at++]);
};
const size = (n) =>
  !n
    ? T.debug_system
    : n >= MIB
      ? fill(T.unit_mib, number(n / MIB, n % MIB ? 1 : 0))
      : fill(T.unit_kib, number(n / KIB, n % KIB ? 1 : 0));
const pause = (n) => fill(T.unit_ms, count(n));
const word = (w) => String(w);
// Values tried, and the most the console takes.
const CALL_SIZES = [0x4000, 0x8000, 0x10000, 0x20000];
const KNOBS = [
  { key: "socket", name: T.debug_socket_buffer, values: [0, 0x4000, 0x8000, 0xc000, 0xffff], most: C.max_socket_bytes, sides: SIDES, show: size },
  { key: "read", name: T.debug_read_size, values: CALL_SIZES, most: C.max_call_bytes, sides: ["to_3ds"], show: size },
  { key: "read_pause", name: T.debug_read_pause, values: [0, 4, 8, 12, 16, 24], most: C.max_pause_ms, sides: ["to_3ds"], show: pause },
  { key: "write", name: T.debug_write_size, values: CALL_SIZES, most: C.max_call_bytes, sides: ["to_mac"], show: size },
  { key: "write_pause", name: T.debug_write_pause, values: [0, 1, 2, 4, 8], most: C.max_pause_ms, sides: ["to_mac"], show: pause },
];
// Switches for A/B runs, set through the tune query.
const SWITCHES = [
  { key: "receive", name: T.debug_receive_buffer, show: (n) => (n ? size(n) : T.debug_socket_buffer) },
  { key: "send", name: T.debug_send_buffer, show: (n) => (n ? size(n) : T.debug_socket_buffer) },
  { key: "wait", name: T.web_wait, show: word },
  { key: "pause_on", name: T.web_pause_on, show: word },
  { key: "queue", name: T.web_card_queue, show: (n) => fill(T.web_blocks, count(n)) },
  { key: "rest", name: T.web_poller_rest, show: (n) => fill(T.unit_us, count(n)) },
  { key: "clock", name: T.web_clock, show: word },
];
// Seconds each test takes, about; the sweep is counted.
const EXPECTED_S = { network: 26, card: 6, trip: 10, internet: 15, final: 36, large: 240, parallel: 150 };
const $ = (id) => document.getElementById(id);
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
const round = (n) => Math.round(n * 100) / 100;
// Rates as measured, two decimals.
const rated = (n) => number(n, 2);
const rates = (list) => list.map(rated).join(" ");
const rate = (bytes, ms) => bytes / MB / (Math.max(ms, 1) / 1000);
const median = (list) => {
  const sorted = [...list].sort((a, b) => a - b), mid = sorted.length >> 1;
  return sorted.length % 2 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
};
const spread = (list) => (Math.max(...list) - Math.min(...list)) / (median(list) || 1);
// Bytes that take `seconds` at `mbPerS`.
const sized = (mbPerS, seconds) =>
  Math.min(MAX_RUN_BYTES, Math.max(MIN_RUN_BYTES, Math.round((mbPerS * MB * seconds) / CHUNK) * CHUNK));
const pick = (io) => Object.fromEntries(KNOBS.map((knob) => [knob.key, io[knob.key]]));
const query = (settings) => KNOBS.map((knob) => knob.key + "=" + settings[knob.key]).join("&");
const brief = (settings) => KNOBS.map((knob) => knob.show(settings[knob.key])).join(" · ");
const candidates = (knob, now) =>
  [...new Set([...knob.values, ...(now <= knob.most ? [now] : [])])].sort((a, b) => a - b);
const clock = (s) => Math.floor(s / 60) + ":" + String(Math.round(s % 60)).padStart(2, "0");
const pathURL = (p) => "/" + p.split("/").filter(Boolean).map(encodeURIComponent).join("/");
class Stopped extends Error {}
const results = { app: null, console: null, browser: navigator.userAgent, started: null, saved: null,
  start: null, kept: null, defaults: null, best: null, tests: {}, errors: [] };
// MB/s each way, for sizing runs.
const estimate = { to_3ds: 0, to_mac: 0 };
let job = null, inForce = null;

function el(tag, text, cls) {
  const node = document.createElement(tag);
  if (text != null) node.textContent = text;
  if (cls) node.className = cls;
  return node;
}
function notice(text) {
  $("notice").querySelector("span").textContent = text;
  $("notice").hidden = false;
}
$("dismiss").onclick = () => ($("notice").hidden = true);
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
  const line = cause + (fix ? ", " + fix.toLowerCase() : "") + (detail ? " (" + detail + ")" : "");
  return Object.assign(Error(line), { failure: known, brief: cause });
}
// A reply's failure by code, else in its own words.
const fault = (body, words) => failed(F[body.code] || [body.error || words, body.fix], body.detail);
const failure = (text, status) =>
  Object.assign(fault(parsed(text), text || fill(T.web_http_status, status)), { status });
function checkStop() {
  if (job && job.stopped) throw new Stopped(T.job_cancelled);
}
// A request; a lost connection is marked so it can be tried again.
async function call(path, options = {}) {
  // Test files stay out of Activity.
  const headers = { [C.page_header]: "XMLHttpRequest", [C.unlisted_header]: "1", Accept: C.json_media, ...options.headers };
  let r;
  try {
    r = await fetch(path, { cache: "no-store", signal: job && job.controller.signal, ...options, headers });
  } catch {
    checkStop();
    throw Object.assign(Error(T.web_unreachable), { lost: true });
  }
  if (r.status === 401) location.replace("/");
  if (!r.ok) throw Object.assign(failure(await r.text(), r.status), { lost: r.status >= 500 });
  return r;
}
const json = async (path, options) => {
  const text = await (await call(path, options)).text();
  return text ? JSON.parse(text) : null;
};
const post = (endpoint, options = {}) => json(api + endpoint, { method: "POST", ...options });
const counters = (options) => json(api + "debug/tune", options);
// Waits until the server answers twice in a row with new buffers.
async function reconnect() {
  step(T.update_restarting);
  const until = performance.now() + RESTART_TIMEOUT_MS;
  let answers = 0, io = null;
  while (answers < ANSWERS_UP) {
    if (performance.now() > until)
      throw Object.assign(Error(T.web_console_silent), { unreachable: true });
    await sleep(RECONNECT_POLL_MS);
    try {
      io = await counters({ signal: null });
      answers = io.restarting ? 0 : answers + 1;
    } catch {
      answers = 0;
    }
  }
  return io;
}
// Puts `settings` in force; `extra` keeps or resets them.
async function apply(settings, extra = "", options = {}) {
  const tuned = await post("debug/tune?" + (settings ? query(settings) : "") + extra, options);
  const io = tuned.restarting ? await reconnect() : tuned;
  show(io);
  return io;
}
// Reads a response to its end.
async function drain(r) {
  const reader = r.body.getReader();
  let bytes = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) return bytes;
    bytes += value.length;
  }
}
let blank = null;
function payload(bytes) {
  if (!blank || blank.size < bytes) blank = new Blob([new Uint8Array(bytes)]);
  return blank.slice(0, bytes);
}
const octets = { "Content-Type": "application/octet-stream" };
// Console to browser: what arrived here, timed here.
async function toMac(path) {
  const started = performance.now();
  const bytes = await drain(await call(path));
  return { bytes, ms: performance.now() - started };
}
// Browser to console by upload, answered once stored.
async function toCard(path, bytes) {
  const started = performance.now();
  await call(pathURL(path), { method: "PUT", body: payload(bytes), headers: octets });
  return { bytes, ms: performance.now() - started };
}
// One network run; the console times uploads.
async function run(side, bytes) {
  if (side === "to_mac") return toMac(api + "debug/zeros?size=" + bytes);
  const started = performance.now();
  const got = await json(api + "debug/null", { method: "PUT", body: payload(bytes), headers: octets });
  return { bytes: got.bytes, ms: got.ms, client_ms: Math.round(performance.now() - started) };
}
// One run with the socket counters read around it.
async function measure(side, bytes, retried = false) {
  try {
    const before = await counters();
    checkStop();
    const done = await run(side, bytes);
    const after = await counters();
    const delta = (key) => (after[key] - before[key]) >>> 0;
    const [calls, waits] = side === "to_3ds" ? ["reads", "read_waits"] : ["writes", "write_waits"];
    return { ...done, mb_per_s: rate(done.bytes, done.ms), calls: delta(calls), waits: delta(waits) };
  } catch (e) {
    if (!e.lost || retried) throw e;
    await reconnect();
    return measure(side, bytes, true);
  }
}
// `least` runs, more up to `most` while they disagree.
async function series(side, bytes, least, most) {
  const runs = [];
  while (runs.length < most) {
    checkStop();
    runs.push(await measure(side, bytes));
    const slow = runs[runs.length - 1].ms > SLOW_RUN_MS;
    if (slow || (runs.length >= least && spread(runs.map((r) => r.mb_per_s)) <= SPREAD)) break;
  }
  const total = (key) => runs.reduce((n, r) => n + r[key], 0);
  const calls = total("calls"), moved = calls - total("waits");
  return {
    bytes,
    runs: runs.map((r) => round(r.mb_per_s)),
    median: round(median(runs.map((r) => r.mb_per_s))),
    calls,
    waits: total("waits"),
    per_call: moved > 0 ? Math.round(total("bytes") / moved) : null,
    wait_share: calls ? round(total("waits") / calls) : null,
    slow: runs.some((r) => r.ms > SLOW_RUN_MS),
    client_ms: runs.map((r) => r.client_ms ?? null),
  };
}
async function estimateOf(side) {
  if (!estimate[side]) estimate[side] = (await measure(side, PROBE_BYTES)).mb_per_s;
  return estimate[side];
}
async function folder() {
  await call(pathURL(TRIP_FOLDER), { method: "MKCOL" }).catch((e) => {
    if (e.lost || e instanceof Stopped) throw e;
  });
}
// Removes the test files whatever happened.
async function tidy(paths) {
  for (const path of [...paths, TRIP_FOLDER])
    await call(pathURL(path), { method: "DELETE", signal: null }).catch(() => {});
}
