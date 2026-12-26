"""Tests resumable uploads, tokens, restarts and conflicts in server/web/index/uploads.js under node.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import json
import os
import subprocess
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
WEB = os.path.join(HERE, "..", "server", "web")
PARTS = [os.path.join(WEB, *part.split("/")) for part in ["numbers.js", "index/base.js", "index/uploads.js"]]

DRIVER = r"""
const vm = require("node:vm");
const fs = require("node:fs");
const [parts, plan] = process.argv.slice(1).map((arg, at) => (at === 0 ? arg.split("\n") : JSON.parse(arg)));
let now = 0, timers = [], timerId = 0;
const elements = {}, events = [], notices = [], notes = [], rows = [];
function element(id = "") {
  const parts = {};
  return {
    id, hidden: true, disabled: false, dataset: {}, value: "", innerHTML: "", textContent: "", style: {},
    classList: { toggle() {}, add() {}, remove() {} },
    querySelector: (part) => (parts[part] ||= element()), querySelectorAll: () => [], getBoundingClientRect: () => ({ width: 40 }),
    setAttribute() {}, replaceChildren() {}, showModal() {}, close() {}, remove() {},
  };
}
const $ = (id) => (elements[id] ||= element(id));
let putIndex = 0, fetchIndex = 0;
// With `closes`, the keyboard is open until then, by path or for all.
const refused = (url) => (now < (plan.closes[url] ?? plan.closes.all) ? { status: 503, body: '{"code":"keyboard_open"}' } : null);
const made = new Set(["/"]);
const orphan = (url) => (made.has(url.slice(0, url.lastIndexOf("/")) || "/") ? null : { status: 409, body: '{"code":"parent_missing"}' });
function answered(method, url) {
  if (method === "POST") return { status: 200, body: { received: 0, keyboard_open: !!refused(url.replace(/^.*path=|&.*$/g, "").replaceAll("%2F", "/")) } };
  if (method !== "MKCOL") return { status: 200, body: { entries: [] } };
  const step = refused(url) || orphan(url) || { status: 201, body: "" };
  if (step.status === 201) made.add(url);
  return step;
}
class FakeXHR {
  constructor() { this.headers = {}; this.upload = {}; this.status = 0; this.responseText = ""; }
  open(method, url) { this.method = method; this.url = url; }
  setRequestHeader(name, value) { this.headers[name.toLowerCase()] = value; }
  getResponseHeader(name) { return (this.replyHeaders || {})[name.toLowerCase()] || null; }
  abort() {
    this.aborted = true;
    events.push({ kind: "abort", url: this.url, token: this.headers["x-kgb-upload"] || null });
    if (this.onabort) this.onabort();
  }
  send(body) {
    const step = (plan.closes ? refused(this.url) || orphan(this.url) : plan.puts[putIndex++]) || { status: 201, body: "" };
    events.push({
      kind: "put",
      at: now,
      status: step.status,
      url: this.url,
      range: this.headers["content-range"] || null,
      token: this.headers["x-kgb-upload"] || null,
      size: body.size,
    });
    if (step.hold) {
      context.__heldXhr = this;
      return;
    }
    context.setTimeout(() => {
      if (this.aborted) return;
      if (step.drop) return void (this.onerror && this.onerror());
      this.status = step.status;
      this.responseText = step.body || "";
      this.replyHeaders = step.headers || {};
      if (this.onload) this.onload();
    }, 0);
  }
}
function fakeFetch(url, options = {}) {
  const method = (options.method || "GET").toUpperCase();
  const headers = {};
  for (const [k, v] of Object.entries(options.headers || {})) headers[k.toLowerCase()] = v;
  const step = (plan.closes ? answered(method, url) : plan.fetches[fetchIndex++]) || { status: 200, body: "{}" };
  events.push({ kind: "fetch", method, url, status: step.status, token: headers["x-kgb-upload"] || null });
  const text = typeof step.body === "string" ? step.body : JSON.stringify(step.body);
  return Promise.resolve({
    ok: step.status >= 200 && step.status < 300,
    status: step.status,
    text: async () => text,
    json: async () => JSON.parse(text),
    clone() { return this; },
    headers: { get: () => null },
  });
}
const words = (table) => new Proxy({}, { get: (known, key) => (typeof key === "string" ? (known[key] ||= table(key)) : undefined) });
const context = {
  T: words((key) => key),
  F: words((key) => [key, "fix"]),
  C: words((key) => (key === "api" ? "/:api/" : key === "upload_header" ? "x-kgb-upload" : key === "page_header" ? "x-requested-with" : key === "undo_header" ? "x-undo" : key)),
  console,
  location: { host: "192.168.1.20", pathname: "/", replace() {} },
  document: { body: { appendChild: (n) => n }, styleSheets: [{ insertRule() {} }], getElementById: $, createElement: () => element(), querySelector: () => element(), querySelectorAll: () => [] },
  matchMedia: () => ({ matches: false }),
  HTMLInputElement: class {},
  XMLHttpRequest: FakeXHR,
  AbortController,
  performance: { now: () => now },
  fetch: fakeFetch,
  addEventListener() {},
  setTimeout: (fn, ms = 0) => (timers.push({ id: ++timerId, at: now + ms, fn }), timerId),
  clearTimeout: (id) => (timers = timers.filter((t) => t.id !== id)),
  notice: (msg) => notices.push(msg),
  tick() {}, jobsChanged() {}, schedule() {}, relist() {}, offerUndo() {}, poll() {}, restarting() {},
  warnedInstalls: new Set(), live: (j) => "live:" + j.id, installWarn: () => "", served: () => null, warnInstall() {},
  types: { install: ".cia,.3dsx", packages: ".cia", archives: "", pictures: "", hint: "" },
};
context.window = context;
vm.createContext(context);
vm.runInContext(parts.map((p) => fs.readFileSync(p, "utf8")).join("\n"), context);
const page = (code) => vm.runInContext(code, context);
page('types = { install: ".cia,.3dsx", packages: ".cia", archives: "", pictures: "", hint: "" }');
const origNotice = page("notice");
context.notice = (msg, info, act) => { notices.push(msg); return origNotice(msg, info, act); };
const settle = async () => { for (let n = 0; n < 30; n++) await new Promise((wake) => setImmediate(wake)); };
async function advance(ms) {
  const end = now + ms;
  for (;;) {
    await settle();
    timers.sort((a, b) => a.at - b.at || a.id - b.id);
    if (!timers.length || timers[0].at > end) break;
    const t = timers.shift();
    now = t.at;
    t.fn();
  }
  now = end;
  await settle();
}
function fakeFile(name, size) {
  return { name, size, slice(start) { return { size: size - start }; } };
}
(async () => {
  for (const action of plan.actions) {
    if (action.op === "enqueue") {
      context.__file = fakeFile(action.name, action.size);
      page(`enqueue(__file, ${JSON.stringify(action.target)}, ${JSON.stringify(action.parents || [])}, ${!!action.replace}, ${!!action.install})`);
    } else if (action.op === "drop") {
      context.__items = action.files.map(([target, parents]) => ({ file: fakeFile(target, 100), target, parents }));
      page(`guard(() => queue(__items, "/", false, ${JSON.stringify(action.folders)}))()`);
    } else if (action.op === "cancel") {
      page(`cancelJob(jobs[${action.index}])`);
    } else if (action.op === "note") {
      await advance(0);
      notes.push([page("jobs[0].note"), !$("notice").hidden]);
    } else if (action.op === "rows") {
      await advance(action.ms);
      rows.push({ waiting: page("jobs.map((j) => [j.target, j.note])"), ended: page("ended.map((j) => [j.target, j.status])"), isNoticed: !$("notice").hidden });
    } else if (action.op === "advance") {
      await advance(action.ms);
    }
    await settle();
  }
  await advance(plan.waitMs || 0);
  const ended = page("ended.map((j) => ({ target: j.target, status: j.status, token: j.token, cause: j.cause || '' }))");
  console.log(JSON.stringify({ events, ended, notices, notes, rows, isNoticed: !$("notice").hidden }));
})();
"""


def run(plan):
    done = subprocess.run(
        ["node", "-e", DRIVER, "\n".join(PARTS), json.dumps(plan)],
        capture_output=True,
        text=True,
        check=False,
        timeout=60,
    )
    if done.returncode:
        raise AssertionError(done.stderr)
    return json.loads(done.stdout)


# What a console without the upload answers.
NOTHING = {"status": 200, "body": {"received": 0}}
# And what it answers while its system keyboard is open.
OPEN = {"status": 200, "body": {"received": 0, "keyboard_open": True}}


class WebUploads(unittest.TestCase):
    def test_resume_sends_one_token_across_drop_probe_and_continuation(self):
        got = run({
            "puts": [{"drop": True}, {"status": 201}],
            "fetches": [NOTHING, {"status": 200, "body": {"received": 400}}],
            "actions": [{"op": "enqueue", "name": "clip.bin", "target": "/clip.bin", "size": 1000}],
            "waitMs": 5000,
        })
        puts = [e for e in got["events"] if e["kind"] == "put"]
        fetches = [e for e in got["events"] if e["kind"] == "fetch"]
        self.assertEqual(len(puts), 2)
        token = puts[0]["token"]
        self.assertTrue(token)
        self.assertEqual([f["token"] for f in fetches], [token, token])
        self.assertEqual(puts[1]["token"], token)
        self.assertEqual(puts[0]["range"], "bytes 0-999/1000")
        self.assertEqual(puts[1]["range"], "bytes 400-999/1000")
        self.assertEqual(got["ended"][0]["status"], "done")

    def test_restart_after_zero_received_keeps_the_same_token(self):
        got = run({
            "puts": [{"status": 416, "body": '{"code":"resume_mismatch"}'}, {"status": 201}],
            "fetches": [NOTHING, NOTHING],
            "actions": [{"op": "enqueue", "name": "note.bin", "target": "/note.bin", "size": 500}],
            "waitMs": 5000,
        })
        puts = [e for e in got["events"] if e["kind"] == "put"]
        fetches = [e for e in got["events"] if e["kind"] == "fetch"]
        self.assertEqual(puts[0]["token"], fetches[0]["token"])
        self.assertEqual(puts[0]["token"], puts[1]["token"])
        self.assertEqual(puts[1]["range"], "bytes 0-499/500")
        self.assertEqual(got["ended"][0]["status"], "done")

    def test_conflict_stops_without_retrying_or_deleting_the_other_senders_part(self):
        got = run({
            "puts": [{"status": 409, "body": '{"code":"upload_in_progress","error":"upload already in progress","fix":"Wait"}'}],
            "fetches": [NOTHING],
            "actions": [{"op": "enqueue", "name": "clip.bin", "target": "/clip.bin", "size": 1000}],
            "waitMs": 20000,
        })
        self.assertEqual([e["kind"] for e in got["events"]], ["fetch", "put"])
        self.assertEqual(got["ended"][0]["status"], "failed")
        self.assertEqual(len(got["notices"]), 1)

    def test_an_upload_the_console_puts_off_says_why_once_and_goes_on(self):
        got = run({
            "puts": [{"status": 201}],
            "fetches": [OPEN, OPEN, NOTHING],
            "actions": [{"op": "enqueue", "name": "clip.bin", "target": "/clip.bin", "size": 1000}, {"op": "note"}],
            "waitMs": 5000,
        })
        self.assertEqual(got["notes"], [["job_waiting", True]])
        self.assertEqual(got["notices"], ["keyboard_open, fix"])
        self.assertFalse(got["isNoticed"], "the upload went on")
        self.assertEqual([e["kind"] for e in got["events"]], ["fetch", "fetch", "fetch", "put"])
        self.assertEqual(got["ended"][0]["status"], "done")

    def test_the_notice_is_gone_while_an_upload_that_waited_is_sent(self):
        got = run({
            "puts": [{"hold": True}],
            "fetches": [OPEN, NOTHING],
            "actions": [
                {"op": "enqueue", "name": "clip.bin", "target": "/clip.bin", "size": 1000},
                {"op": "rows", "ms": 500},
                {"op": "rows", "ms": 1000},
            ],
        })
        self.assertEqual([row["waiting"] for row in got["rows"]], [[["/clip.bin", note]] for note in ("job_waiting", "update_starting")])
        self.assertEqual([row["isNoticed"] for row in got["rows"]], [True, False])

    def test_a_folder_dropped_under_the_keyboard_waits_whole_and_goes_on(self):
        files = [["/trip/a.jpg", ["/trip"]], ["/trip/day/b.jpg", ["/trip", "/trip/day"]], ["/trip/c.jpg", ["/trip"]]]
        got = run({
            "closes": {"all": 40000},
            "actions": [
                {"op": "drop", "files": files, "folders": ["/trip", "/trip/day", "/trip/empty", "/trip/empty/deep"]},
                {"op": "rows", "ms": 1000},
            ],
            "waitMs": 60000,
        })
        held, waits = got["rows"][0], "job_waiting"
        self.assertEqual(held["waiting"], [["/trip/a.jpg", waits], ["/trip/day/b.jpg", waits], ["/trip/c.jpg", ""]])
        self.assertTrue(held["isNoticed"])
        self.assertEqual({(j["target"], j["status"]) for j in got["ended"]}, {(target, "done") for target, _ in files})
        made = [e["url"] for e in got["events"] if e.get("method") == "MKCOL" and e["status"] == 201]
        self.assertEqual(sorted(made), ["/trip", "/trip/day", "/trip/empty", "/trip/empty/deep"])
        self.assertEqual(got["notices"], ["keyboard_open, fix"])
        self.assertFalse(got["isNoticed"])

    def test_files_queued_before_the_keyboard_opened_wait_for_their_folders(self):
        got = run({
            "closes": {"all": 20000},
            "actions": [
                {"op": "enqueue", "name": "a.jpg", "target": "/new/a.jpg", "parents": ["/new"], "size": 100},
                {"op": "enqueue", "name": "b.jpg", "target": "/b.jpg", "size": 100},
                {"op": "enqueue", "name": "c.jpg", "target": "/new/c.jpg", "parents": ["/new"], "size": 100},
                {"op": "rows", "ms": 5000},
            ],
            "waitMs": 60000,
        })
        self.assertEqual(got["rows"][0]["ended"], [])
        self.assertEqual([j["status"] for j in got["ended"]], ["done"] * 3)
        # Nothing was sent for it before its folder was there.
        self.assertEqual([e["status"] for e in got["events"] if e["kind"] == "put" and e["url"] == "/new/a.jpg"], [201])

    def test_a_long_text_at_the_keyboard_costs_no_upload(self):
        for size in (1000, 0):
            got = run({
                "closes": {"all": 20 * 60000},
                "actions": [{"op": "enqueue", "name": "clip.bin", "target": "/clip.bin", "size": size}],
                "waitMs": 21 * 60000,
            })
            self.assertEqual([j["status"] for j in got["ended"]], ["done"], size)
            self.assertEqual(got["notices"], ["keyboard_open, fix"])
            # Its bytes went out once, and none under the keyboard.
            puts = [(e["at"] >= 20 * 60000, e["size"]) for e in got["events"] if e["kind"] == "put"]
            self.assertEqual(puts, [(True, size)])

    def test_what_follows_a_write_is_sent_without_asking(self):
        files = [[f"/trip/{at}.jpg", ["/trip"]] for at in range(5)]
        got = run({"closes": {"all": 0}, "actions": [{"op": "drop", "files": files, "folders": ["/trip"]}], "waitMs": 1000})
        self.assertEqual([j["status"] for j in got["ended"]], ["done"] * 5)
        self.assertNotIn("POST", [e.get("method") for e in got["events"]])

    def test_the_notice_stays_while_another_upload_waits(self):
        got = run({
            "closes": {"/a.bin": 5000, "/b.bin": 100000},
            "actions": [
                {"op": "enqueue", "name": "a.bin", "target": "/a.bin", "size": 100},
                {"op": "enqueue", "name": "b.bin", "target": "/b.bin", "size": 100},
                {"op": "rows", "ms": 20000},
            ],
            "waitMs": 100000,
        })
        self.assertEqual(got["rows"][0], {"waiting": [["/b.bin", "job_waiting"]], "ended": [["/a.bin", "done"]], "isNoticed": True})
        self.assertEqual(got["notices"], ["keyboard_open, fix"])
        self.assertFalse(got["isNoticed"])

    def test_a_cancelled_upload_waits_for_no_keyboard(self):
        got = run({
            "closes": {"all": 100000},
            "actions": [
                {"op": "enqueue", "name": "a.jpg", "target": "/new/a.jpg", "parents": ["/new"], "size": 100},
                {"op": "rows", "ms": 1000},
                {"op": "cancel", "index": 0},
                {"op": "rows", "ms": 0},
            ],
        })
        self.assertEqual([row["isNoticed"] for row in got["rows"]], [True, False])
        self.assertEqual(got["rows"][1]["ended"], [["/new/a.jpg", "cancelled"]])
        self.assertEqual([e["method"] for e in got["events"]], ["MKCOL"] * len(got["events"]))

    def test_a_lost_connection_shows_the_next_try_and_no_notice(self):
        got = run({
            "puts": [{"drop": True}, {"status": 201}],
            "fetches": [NOTHING, NOTHING],
            "actions": [{"op": "enqueue", "name": "clip.bin", "target": "/clip.bin", "size": 1000}, {"op": "note"}],
            "waitMs": 5000,
        })
        self.assertEqual(got["notes"], [["web_reconnecting", False]])
        self.assertEqual(got["notices"], [])

    def test_two_jobs_get_distinct_tokens_and_cancelling_an_unstarted_job_skips_delete(self):
        got = run({
            "puts": [{"hold": True}, {"hold": True}],
            "fetches": [NOTHING, NOTHING, {"status": 204, "body": ""}],
            "actions": [
                {"op": "enqueue", "name": "a.bin", "target": "/a.bin", "size": 100},
                {"op": "enqueue", "name": "b.bin", "target": "/b.bin", "size": 100},
                {"op": "enqueue", "name": "c.bin", "target": "/c.bin", "size": 100},
                # Third job is still waiting locally; cancelling sends no DELETE.
                {"op": "cancel", "index": 2},
                # First job started; cancelling sends DELETE with its own token.
                {"op": "cancel", "index": 0},
            ],
        })
        puts = [e for e in got["events"] if e["kind"] == "put"]
        deletes = [e for e in got["events"] if e["kind"] == "fetch" and e["method"] == "DELETE"]
        self.assertNotEqual(puts[0]["token"], puts[1]["token"])
        self.assertEqual(len(deletes), 1)
        self.assertEqual(deletes[0]["url"], "/:api/part?path=%2Fa.bin")
        self.assertEqual(deletes[0]["token"], puts[0]["token"])

    def test_install_upload_sends_token_on_put_probe_and_cancel(self):
        got = run({
            "puts": [{"drop": True}, {"hold": True}],
            "fetches": [NOTHING, {"status": 200, "body": {"received": 50}}, {"status": 204, "body": ""}],
            "actions": [
                {"op": "enqueue", "name": "game.cia", "target": "/:api/install/game.cia", "size": 200, "install": True},
                {"op": "advance", "ms": 2000},
                {"op": "cancel", "index": 0},
            ],
        })
        puts = [e for e in got["events"] if e["kind"] == "put"]
        fetches = [e for e in got["events"] if e["kind"] == "fetch"]
        token = puts[0]["token"]
        self.assertEqual([f["method"] for f in fetches], ["POST", "POST", "DELETE"])
        self.assertEqual([f["token"] for f in fetches], [token] * 3)
        self.assertEqual(puts[1]["token"], token)


if __name__ == "__main__":
    unittest.main()
