"""Tests web install seed and DSiWare warnings across card, upload, poll and recent flows.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""

import json
import os
import subprocess
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
WEB = os.path.join(HERE, "..", "server", "web")
PARTS = [
    os.path.join(WEB, *part.split("/"))
    for part in [
        "numbers.js",
        "index/base.js",
        "index/moments.js",
        "index/files.js",
        "index/activity.js",
        "index/render.js",
        "index/poll.js",
        "index/uploads.js",
        "index/links.js",
    ]
]
DRIVER = r"""
const vm = require("node:vm");
const fs = require("node:fs");
const [parts, plan] = process.argv.slice(1).map((arg, at) => (at === 0 ? arg.split("\n") : JSON.parse(arg)));
let now = 0, timers = [], timerId = 0;
const elements = {}, notices = [], fetches = [], xhrReplies = [...(plan.xhrs || [])];
const state = { info: { ...(plan.info || {}) }, transfers: [], recent: [] };
function element(id = "") {
  const classes = new Set(), attrs = {};
  const el = {
    id, hidden: false, disabled: false, innerHTML: "", textContent: "", dataset: {}, style: {},
    children: [], listeners: {}, value: "",
    classList: {
      toggle: (name, on = !classes.has(name)) => (on ? classes.add(name) : classes.delete(name)),
      contains: (name) => classes.has(name),
      add: (name) => classes.add(name),
      remove: (name) => classes.delete(name),
    },
    addEventListener(type, fn) { (this.listeners[type] ||= []).push(fn); },
    querySelector(sel) {
      if (id === "notice" && sel === "span") return (this._span ||= element("notice-span"));
      return element();
    },
    querySelectorAll: () => [],
    getBoundingClientRect: () => ({ width: 40 }),
    setAttribute(name, value) { attrs[name] = value; },
    getAttribute(name) { return attrs[name]; },
    removeAttribute() {},
    replaceChildren(...kids) { this.children = kids; },
    showModal() { this.open = true; },
    close() { this.open = false; },
    focus() {},
    click() { if (this.onclick) this.onclick(); },
    remove() {},
    append() {},
    insertBefore(child) { if (!this.children.includes(child)) this.children.push(child); },
    get lastChild() { return this.children[this.children.length - 1]; },
  };
  return el;
}
const $ = (id) => (elements[id] ||= element(id));
for (const id of ["menu", "scrim", "notice"]) $(id).hidden = true;
const document = {
  body: element("body"), hidden: false, styleSheets: [{ insertRule() {} }],
  getElementById: $, querySelector: (sel) => (sel === "main" ? $("main") : element()),
  querySelectorAll: () => [], createElement: () => element(), addEventListener() {},
};
document.body.appendChild = (node) => node;
class FakeXHR {
  constructor() { this.upload = {}; }
  open(method, url) { this.method = method; this.url = url; }
  setRequestHeader() {}
  getResponseHeader() { return null; }
  send() {
    const next = xhrReplies.shift() || { status: 201, body: {} };
    this.status = next.status;
    this.responseText = JSON.stringify(next.body);
    if (this.onload) this.onload();
  }
}
function fetchReply(url) {
  fetches.push(url);
  let body = {};
  if (url.includes("/:api/info")) body = state.info;
  else if (url.includes("/:api/transfers")) body = state.transfers;
  else if (url.includes("/:api/recent")) body = state.recent;
  else if (url.includes("/:api/install?path=")) body = (plan.postReplies || []).shift() || { queued: true };
  else if (url.endsWith("/:api/install")) body = (plan.linkReplies || []).shift() || { queued: 1, links: [{ link: "http://192.168.1.20/seeded.cia", queued: true }] };
  else if (url.includes("/:api/install/")) body = { received: 0 };
  else if (url.includes("/:api/ls")) body = { entries: [] };
  const text = JSON.stringify(body);
  return Promise.resolve({ ok: true, status: 200, text: async () => text, json: async () => body, clone() { return this; }, headers: { get: () => null } });
}
const texts = new Proxy({}, {
  get: (_, key) => (key === "job_dsiware" ? "DSiWare {1} of {2}" : key === "prompt_needs_seed" ? "Needs a seed to start" : String(key)),
});
const context = {
  T: texts, F: new Proxy({}, { get: (_, key) => [String(key), "fix"] }),
  C: new Proxy({}, { get: (_, key) => (key === "api" ? "/:api/" : String(key)) }),
  console, document, location: { host: "192.168.1.20", pathname: "/" }, history: { state: null },
  innerWidth: 1280, innerHeight: 800, matchMedia: () => ({ matches: false }),
  HTMLInputElement: class {}, XMLHttpRequest: FakeXHR, performance: { now: () => now },
  fetch: fetchReply, AbortController, stored: () => null, addEventListener() {},
  setTimeout: (fn, ms = 0) => (timers.push({ id: ++timerId, at: now + ms, fn }), timerId),
  clearTimeout: (id) => (timers = timers.filter((t) => t.id !== id)),
  useMarks: () => false, useShape: () => false, takeTheme() {}, themeSending: false, webTheme: "dark",
  remoteFollow() {}, storeFollow() {}, restarting() {},
};
context.window = context;
vm.createContext(context);
vm.runInContext(parts.map((part) => fs.readFileSync(part, "utf8")).join("\n"), context);
const page = (code) => vm.runInContext(code, context);
page('types = { packages: ".cia,.tik", archives: ".zip", pictures: ".jpg", install: ".cia,.tik", hint: "" }');
// Record every notice shown, with its tone and text.
const rawNotice = context.notice;
context.notice = (message, tone = false, act = null) => {
  rawNotice(message, tone, act);
  notices.push({
    message,
    tone,
    role: $("notice").getAttribute("role"),
    warn: $("notice").classList.contains("warn"),
    ok: $("notice").classList.contains("ok"),
  });
};
const settle = async () => { for (let n = 0; n < 30; n++) await new Promise((wake) => setImmediate(wake)); };
(async () => {
  const snaps = [];
  for (const [step, value] of plan.steps) {
    if (step === "state") Object.assign(state, value);
    else if (step === "eval") page(value);
    else if (step === "poll") { await page("poll()"); await settle(); }
    else if (step === "links") { await page(`sendLinks(${JSON.stringify(value)})`); await settle(); }
    else if (step === "installFrom") {
      page(`installFrom(${JSON.stringify(value)}, false)`);
      $("dlgActions").children[0].click();
      await settle();
    } else if (step === "put") {
      page(`enqueue({ name: ${JSON.stringify(value.name)}, size: ${value.size} }, installTarget(${JSON.stringify(value.name)}), [], false, true)`);
      await settle();
    } else if (step === "card") {
      const item = page("serverItem(" + JSON.stringify(value) + ")");
      snaps.push(page("jobCard(" + JSON.stringify(item) + ")"));
    } else if (step === "ended") snaps.push(page("ended.map((j) => ({ target: j.target, status: j.status, cause: j.cause }))"));
    else if (step === "fetches") snaps.push(fetches.splice(0));
    else if (step === "busy") snaps.push(page("busy"));
    else if (step === "notices") snaps.push(notices.splice(0));
  }
  console.log(JSON.stringify(snaps));
})();
"""


def info_with(**more):
    return {
        "version": "0.1", "model": "New 3DS", "ip": "192.168.1.10", "port": 8080,
        "rx": 0, "tx": 0, "sd": {"free": 100, "total": 200}, "wifi": 3, "devices": 1,
        "uptime": 1, "clock": "12:00", "titles": 1, "when_done": "nothing",
        "ended": 0, "settings": {"web_theme": "dark"}, "marks": {}, **more,
    }


def run(steps, post_replies=None, xhrs=None, info=None):
    plan = {"steps": steps, "postReplies": post_replies or [], "xhrs": xhrs or [], "info": info_with(**(info or {}))}
    done = subprocess.run(["node", "-e", DRIVER, "\n".join(PARTS), json.dumps(plan)], capture_output=True, text=True, check=False, timeout=60)
    if done.returncode:
        raise AssertionError(done.stderr)
    return json.loads(done.stdout)


def transfer(tid, name, **more):
    return {
        "id": tid, "kind": "install", "job": "install", "phase": "running", "name": name,
        "done": 4096, "total": 65536, "rate": 1024, "eta": 60, "bytes": True,
        "needs_seed": False, "dsiware": None, **more,
    }


def recent_warn(name, **more):
    return {"own": True, "kind": "install", "job": "install", "name": name, "state": "warning", "ok": True, "size": 9792, **more}


class WebInstallWarnings(unittest.TestCase):
    def test_post_from_card_shows_seed_and_dsiware_warnings_once_across_polls(self):
        steps = [
            ("poll", None),
            ("installFrom", {"name": "seeded.cia", "size": 1024}),
            ("notices", None),
            ("state", {"transfers": [transfer(1, "seeded.cia", kind="queued", job="queued", phase="waiting", needs_seed=True)]}),
            ("poll", None),
            ("state", {"info": info_with(ended=1), "transfers": [], "recent": [recent_warn("seeded.cia", needs_seed=True, message="Needs a seed to start")]}),
            ("poll", None),
            ("notices", None),
            ("installFrom", {"name": "dsi.cia", "size": 1024}),
            ("notices", None),
        ]
        first, during_and_end, dsi = run(
            steps,
            post_replies=[{"queued": True, "needs_seed": True}, {"queued": True, "dsiware": {"installed": 41, "limit": 40}}],
        )
        self.assertEqual(first, [{"message": "seeded.cia · job_queued · Needs a seed to start", "tone": "warn", "role": "alert", "warn": True, "ok": False}])
        self.assertEqual(during_and_end, [], "already warned on POST must not duplicate on transfer or recent")
        self.assertEqual(dsi, [{"message": "dsi.cia · job_queued · DSiWare 41 of 40", "tone": "warn", "role": "alert", "warn": True, "ok": False}])

    def test_direct_and_spooled_put_replies_warn_and_mark_ended_row(self):
        steps = [
            ("poll", None),
            ("put", {"name": "fast.cia", "size": 8192}),
            ("put", {"name": "spooled.cia", "size": 8192}),
            ("notices", None),
            ("ended", None),
        ]
        notices, ended = run(
            steps,
            xhrs=[
                {"status": 201, "body": {"ok": True, "title": "0004000000000100", "media": "sd", "needs_seed": True}},
                {"status": 202, "body": {"queued": True, "position": 1, "dsiware": {"installed": 41, "limit": 40}}},
            ],
        )
        self.assertEqual(
            [n["message"] for n in notices],
            ["fast.cia · Needs a seed to start", "spooled.cia · job_queued · DSiWare 41 of 40"],
        )
        self.assertTrue(all(n["warn"] and n["role"] == "alert" for n in notices))
        self.assertEqual(
            [(e["status"], e["cause"]) for e in ended],
            [("warning", "job_queued · DSiWare 41 of 40"), ("warning", "Needs a seed to start")],
        )

    def test_running_transfer_and_late_recent_warn_and_job_card_shows_warning(self):
        steps = [
            ("state", {"recent": [recent_warn("old.cia", needs_seed=True, message="Needs a seed to start")]}),
            ("poll", None),
            ("notices", None),
            ("state", {"transfers": [transfer(5, "stream.cia", needs_seed=True)]}),
            ("poll", None),
            ("notices", None),
            ("card", transfer(5, "stream.cia", needs_seed=True)),
            ("state", {
                "info": info_with(ended=1),
                "transfers": [],
                "recent": [
                    recent_warn("old.cia", needs_seed=True, message="Needs a seed to start"),
                    recent_warn("stream.cia", needs_seed=True, message="Needs a seed to start"),
                    recent_warn("quick-link.cia", dsiware={"installed": 41, "limit": 40}, message="DSiWare 41 of 40"),
                ],
            }),
            ("poll", None),
            ("notices", None),
        ]
        initial, running, card_html, finished = run(steps)
        self.assertEqual(initial, [], "historical warnings on page load must not pop a toast")
        self.assertEqual([n["message"] for n in running], ["stream.cia · Needs a seed to start"])
        self.assertIn("web_type_warning", card_html)
        self.assertIn("Needs a seed to start", card_html)
        self.assertEqual([n["message"] for n in finished], ["quick-link.cia · DSiWare 41 of 40"])

    def test_link_install_polls_transfers_and_warns_even_when_activity_is_hidden(self):
        steps = [
            ("eval", "S.v = 'files'; S.min = true; busy = false;"),
            ("poll", None),
            ("fetches", None),
            ("state", {"transfers": [transfer(10, "seeded.cia", needs_seed=True)]}),
            ("links", "http://192.168.1.20/seeded.cia"),
            ("fetches", None),
            ("busy", None),
            ("notices", None),
        ]
        _initial, after_links, is_busy, notices = run(steps)
        self.assertIn("/:api/transfers", after_links)
        self.assertTrue(is_busy)
        self.assertEqual([n["message"] for n in notices], ["seeded.cia · Needs a seed to start"])

    def test_silent_console_install_does_not_suppress_later_web_install_warning(self):
        steps = [
            ("poll", None),
            ("state", {"transfers": [transfer(11, "seeded.cia", needs_seed=True)]}),
            ("poll", None),
            ("notices", None),
            ("state", {
                "info": info_with(ended=1),
                "transfers": [],
                "recent": [{"kind": "install", "job": "install", "name": "seeded.cia", "state": "done", "ok": True, "size": 9792, "message": "OK"}],
            }),
            ("poll", None),
            ("notices", None),
            ("put", {"name": "seeded.cia", "size": 8192}),
            ("notices", None),
        ]
        during_console, after_console, after_web = run(
            steps,
            xhrs=[{"status": 201, "body": {"ok": True, "title": "0004000000000100", "media": "sd", "needs_seed": True}}],
        )
        self.assertEqual([n["message"] for n in during_console], ["seeded.cia · Needs a seed to start"])
        self.assertEqual(after_console, [])
        self.assertEqual([n["message"] for n in after_web], ["seeded.cia · Needs a seed to start"])

    def test_cancelled_link_install_does_not_suppress_retry_warning(self):
        steps = [
            ("poll", None),
            ("state", {"transfers": [transfer(12, "retry.cia", needs_seed=True)]}),
            ("poll", None),
            ("notices", None),
            ("state", {
                "info": info_with(ended=1),
                "transfers": [],
                "recent": [{"kind": "install", "job": "install", "name": "retry.cia", "state": "cancelled", "ok": False, "size": 9792, "message": "cancelled"}],
            }),
            ("poll", None),
            ("state", {"transfers": [transfer(13, "retry.cia", needs_seed=True)]}),
            ("poll", None),
            ("notices", None),
        ]
        first, retry = run(steps)
        self.assertEqual([n["message"] for n in first], ["retry.cia · Needs a seed to start"])
        self.assertEqual([n["message"] for n in retry], ["retry.cia · Needs a seed to start"])

    def test_thirty_third_warned_install_still_warns_when_evicting_full_recent_buffer(self):
        ring = [recent_warn(f"w{n}.cia", needs_seed=True, message="Needs a seed to start") for n in range(32)]
        ring[0] = {**ring[0], "undo": 7}
        dropped = [{**ring[0], "undo": None}, *ring[1:]]
        shifted = [*dropped[1:], recent_warn("w32.cia", needs_seed=True, message="Needs a seed to start")]
        same = [recent_warn("same.cia", needs_seed=True, message="Needs a seed to start") for _ in range(32)]
        steps = [
            ("state", {"info": info_with(ended=32), "recent": ring}),
            ("poll", None),
            ("notices", None),
            ("state", {"info": info_with(ended=33), "recent": dropped}),
            ("poll", None),
            ("notices", None),
            ("state", {"info": info_with(ended=34), "recent": shifted}),
            ("poll", None),
            ("notices", None),
            ("state", {"info": info_with(ended=66), "recent": same}),
            ("poll", None),
            ("notices", None),
            ("state", {"info": info_with(ended=67), "recent": same}),
            ("poll", None),
            ("notices", None),
        ]
        initial, after_undo, on_33rd, _fill_same, on_identical_33rd = run(steps)
        self.assertEqual(initial, [])
        self.assertEqual(after_undo, [], "dropping undo must not re-warn an old row")
        self.assertEqual([n["message"] for n in on_33rd], ["w32.cia · Needs a seed to start"])
        self.assertEqual([n["message"] for n in on_identical_33rd], ["same.cia · Needs a seed to start"])


if __name__ == "__main__":
    unittest.main()
