"""Tests which Activity rows the web page lets the user cancel, a job row's time left and the strip's, server/web/index/activity.js and files.js, under node.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import json
import os
import subprocess
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
PARTS = [os.path.join(HERE, "..", "server", "web", "index", name) for name in ("activity.js", "files.js")]
# A stand-in page; texts read as their keys.
DRIVER = r"""
const vm = require("node:vm");
const fs = require("node:fs");
const [activity, files, transfers, rows, recent] = process.argv.slice(1).map((arg, at) => (at < 2 ? arg : JSON.parse(arg)));
const cancelled = [];
function node() {
  const kid = (tag, attrs, inner) => ({ tag, attrs, innerHTML: inner, textContent: "", disabled: false, title: "", dataset: {},
    classList: { toggle() {} }, setAttribute(name, value) { this.attrs += ` ${name}="${value}"`; this[name] = value; },
    removeAttribute() {} });
  return {
    dataset: {}, children: [], className: "", classList: { toggle() {} },
    set innerHTML(html) { this.children = [...html.matchAll(/<(\w+)([^>]*)>(.*?)<\/\1>/g)].map(([, tag, attrs, inner]) => kid(tag, attrs, inner)); },
    get lastChild() { return this.children[this.children.length - 1]; },
  };
}
const texts = new Proxy({}, { get: (_, key) => String(key) });
const context = {
  T: texts, S: { transfers, recent: [], cursor: {}, v: "activity", info: null }, jobs: [], ended: [], keptEnded: 10,
  window: {}, location: { host: "192.168.1.10" }, localStorage: { getItem: () => null }, narrow: { matches: false },
  document: { createElement: node }, esc: String, icon: (name) => "[" + name + "]", kindName: String, inkOf: () => "jf",
  nameOf: (path) => path.slice(path.lastIndexOf("/") + 1), counted: String,
  fill: (text, ...values) => (values.length ? text + "(" + values.join(",") + ")" : text),
  fault: (body, words) => ({ brief: body.code || words, fix: body.fix }),
  count: String, size: String,
  percent: (done, total) => (100 * done) / total, speed: String, eta: String, guard: (run) => run, stored: () => null,
  cancelJob: () => {}, request: async (url) => cancelled.push(url), poll: () => {}, activeNow: 0, api: "/:api/",
};
vm.createContext(context);
const read = (path) => fs.readFileSync(path, "utf8");
const page = vm.runInContext(
  read(activity) + read(files) + "; ({ serverItem, makeActivity, fillActivity, activityActions, jobNote, activityItems, stripLeft, recentItem, endHtml, installWarn })",
  context,
);
const items = transfers.map(page.serverItem);
const names = [];
const shown = items.map((item) => {
  const row = page.makeActivity(item);
  page.fillActivity(row, item);
  names.push(row.children[1].innerHTML);
  const x = row.lastChild;
  return { button: x.innerHTML, label: x["aria-label"], disabled: x.disabled };
});
const actions = items.map((item) => page.activityActions(item).map((action) => action[0]));
for (const item of items) if (item.cancel) item.cancel();
const recents = rows.filter((r) => r.state).map((r, n) => page.recentItem(r, "r" + n));
const plainRows = rows.filter((r) => !r.state);
const endedHtml = recent.map((r, i) => page.endHtml(page.recentItem(r, "r" + i)));
console.log(JSON.stringify({ shown, names, actions, cancelled, recents, notes: plainRows.map(page.jobNote), strip: page.stripLeft(page.activityItems().active), endedHtml }));
"""


def row(id, phase="running", **more):
    return {"id": id, "kind": "file", "job": "copy", "phase": phase, "name": f"/game{id}", "done": 1, "total": 4, "rate": 1, "eta": 3, "bytes": True, **more}


def run(transfers, rows=(), recent=()):
    done = subprocess.run(["node", "-e", DRIVER, *PARTS, json.dumps(transfers), json.dumps(list(rows)), json.dumps(list(recent))], check=False, capture_output=True, text=True, timeout=60)
    if done.returncode:
        raise AssertionError(done.stderr)
    return json.loads(done.stdout)


class WebActivity(unittest.TestCase):
    def test_a_job_only_the_console_cancels_shows_a_lock_and_offers_no_cancel(self):
        got = run([row(1, console_only=True)])
        self.assertEqual(got["shown"], [{"button": "[lock]", "label": "toast_console_only", "disabled": True}])
        self.assertEqual(got["actions"], [[]])
        self.assertEqual(got["cancelled"], [])

    def test_other_jobs_keep_their_cancel_and_cancel_all(self):
        got = run([row(1, console_only=True), row(2, console_only=False)])
        self.assertEqual(got["shown"][1], {"button": "[x]", "label": "action_cancel", "disabled": False})
        self.assertEqual(got["actions"], [["action_cancel_all"], ["action_cancel", "action_cancel_all"]])
        self.assertEqual(got["cancelled"], ["/:api/cancel?id=2"])

    def test_a_stopping_job_keeps_its_cancel_greyed(self):
        got = run([row(3, phase="stopping")])
        self.assertEqual(got["shown"], [{"button": "[x]", "label": "action_cancel", "disabled": True}])
        self.assertEqual(got["actions"], [[]])

    def test_a_files_row_says_the_consoles_time_left_or_stalled(self):
        mine = {"id": 1, "target": "/Photos/clip.mp4", "size": 900, "done": 90, "note": "", "status": "running"}
        theirs = {"id": "t7", "tid": 7, "target": "/Photos/far.mp4", "eta": None, "eta_stalled": True, "note": "", "status": "running"}
        listed = row(3, kind="upload", job="upload", name="/Photos/clip.mp4", eta=12, eta_stalled=False)
        got = run([listed], [mine, theirs, {**mine, "target": "/Photos/new.mp4"}])
        self.assertEqual(got["notes"], ["fact_eta 12", "job_stalled", "fact_eta null"])

    def test_the_strip_says_the_longest_time_left_of_its_running_rows(self):
        slow = row(1, done=1, total=100, rate=1, eta=7)
        self.assertEqual(run([slow, row(2, eta=221)])["strip"], "fact_eta 221")
        self.assertEqual(run([slow, row(2, phase="waiting", eta=None)])["strip"], "fact_eta 7")
        self.assertEqual(run([slow, row(2, phase="stopping", eta=None)])["strip"], "fact_eta 7")

    def test_the_strip_says_no_time_left_until_every_running_row_has_one(self):
        self.assertEqual(run([row(1, eta=12), row(2, eta=None)])["strip"], "fact_eta null")
        self.assertEqual(run([row(1, phase="waiting", eta=None)])["strip"], "fact_eta null")

    def test_the_strip_says_stalled_when_a_running_row_is(self):
        self.assertEqual(run([row(1, eta=12), row(2, eta=None, eta_stalled=True)])["strip"], "job_stalled")
        self.assertEqual(run([row(1, eta=12), row(2, phase="stopping", eta=None, eta_stalled=True)])["strip"], "fact_eta 12")

    def test_install_transfers_show_seed_and_dsiware_warnings_inline(self):
        seed = row(1, kind="install", job="install", name="game.cia", needs_seed=True)
        dsi = row(2, kind="queued", job="queued", phase="waiting", name="app.cia", dsiware={"installed": 41, "limit": 40})
        plain = row(3, kind="install", job="install", name="plain.cia", needs_seed=False, dsiware=None)
        got = run([seed, dsi, plain])
        self.assertIn('<small class="aw">[warn]prompt_needs_seed</small>', got["names"][0])
        self.assertIn('<small class="aw">[warn]job_dsiware(41,40)</small>', got["names"][1])
        self.assertNotIn("aw", got["names"][2])

    def test_recent_warning_rows_carry_seed_and_dsiware_even_beside_a_code(self):
        rows = [
            {"kind": "install", "job": "install", "name": "a.cia", "state": "warning", "message": "Needs a seed to start", "needs_seed": True},
            {"kind": "install", "job": "install", "name": "b.cia", "state": "warning", "code": "list_stale", "message": "stale", "needs_seed": True},
            {"kind": "install", "job": "install", "name": "c.cia", "state": "warning", "message": "DSiWare 41 of 40", "dsiware": {"installed": 41, "limit": 40}},
        ]
        got = run([], rows)["recents"]
        self.assertEqual([r["cause"] for r in got], ["prompt_needs_seed", "list_stale · prompt_needs_seed", "job_dsiware(41,40)"])

    def test_a_row_cancelled_before_it_began_says_why_and_any_other_does_not(self):
        plain = {"kind": "copy", "name": "a.zip", "state": "cancelled", "message": "cancelled", "code": "cancelled", "error": "cancelled", "fix": "Try again"}
        dropped = {**plain, "message": "NAND access off", "code": "nand_off", "error": "NAND access off", "fix": "do it on the console"}
        got = run([], (), [plain, dropped])
        self.assertNotIn("Try again", got["endedHtml"][0])
        self.assertIn("nand_off", got["endedHtml"][1])

    def test_warning_and_cancelled_rows_show_save_status_and_backup_path(self):
        backup = "/3ds/kgb/saves/dsiware/000480044B4A4F4A/20261220-010203"
        rows = [
            {"kind": "install", "job": "install", "name": "blocks.cia", "size": 4096, "state": "warning", "code": "save_size_changed", "error": "save size changed, backup kept", "fix": "Find the backup in saves", "save": "backup_kept", "save_backup": backup},
            {"kind": "install", "job": "install", "name": "blocks.cia", "size": 4096, "state": "warning", "code": "list_stale", "error": "title list updating", "save": "restored"},
            {"kind": "install", "job": "downgrade", "name": "game.cia", "size": 4096, "state": "cancelled", "save": "backup_kept", "save_backup": backup},
        ]
        html = run([], (), rows)["endedHtml"]
        self.assertIn(backup, html[0])
        self.assertNotIn("job_save_backup_kept", html[0])
        self.assertIn("job_save_restored", html[1])
        self.assertIn("job_save_backup_kept", html[2])
        self.assertIn(backup, html[2])

    def test_a_stopped_install_says_that_the_old_version_is_gone_before_its_save(self):
        row = {"kind": "install", "job": "downgrade", "name": "game.cia", "size": 4096, "state": "cancelled", "save": "backup_kept"}
        gone, stayed = run([], (), [{**row, "old_version_gone": True}, row])["endedHtml"]
        self.assertLess(gone.index("job_old_gone"), gone.index("job_save_backup_kept"))
        self.assertNotIn("job_old_gone", stayed)


if __name__ == "__main__":
    unittest.main()

