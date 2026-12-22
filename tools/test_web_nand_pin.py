"""Tests the web page's question for the NAND PIN, in server/web/index/commands.js, under node.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import json
import os
import subprocess
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
WEB = os.path.join(HERE, "..", "server", "web")
PARTS = [os.path.join(WEB, *part.split("/")) for part in ["numbers.js", "index/base.js", "index/commands.js"]]

# Types each PIN of the plan into the question and tells what the page showed.
DRIVER = r"""
const vm = require("node:vm");
const fs = require("node:fs");
const [parts, plan] = process.argv.slice(1).map((arg, at) => (at === 0 ? arg.split("\n") : JSON.parse(arg)));
const elements = {}, sent = [], shown = [], notices = [];
let reloads = 0, listings = 0;
function element() {
  return {
    hidden: true, disabled: false, dataset: {}, value: "", textContent: "", style: {}, children: [],
    querySelector: () => element(), setAttribute() {}, append() {}, remove() {}, focus() {}, setSelectionRange() {},
    appendChild: (child) => child, getBoundingClientRect: () => ({ width: 40 }),
    replaceChildren(...children) { this.children = children; },
    showModal() { this.open = true; },
    close() { this.open = false; },
  };
}
const $ = (id) => (elements[id] ||= element());
function fakeFetch(url, options) {
  sent.push([url, options.body]);
  const { status, code } = plan.replies.shift();
  const text = code ? JSON.stringify({ code }) : "";
  return Promise.resolve({ ok: status < 300, status, text: async () => text, clone() { return this; } });
}
const words = (word) => {
  const kept = {};
  return new Proxy({}, { get: (_, key) => (typeof key === "string" ? (kept[key] ||= word(key)) : undefined) });
};
const context = {
  T: words((key) => key),
  F: words((key) => [key, "fix"]),
  C: words((key) => (key === "api" ? "/:api/" : key)),
  location: { pathname: "/", replace: () => reloads++ },
  document: {
    documentElement: element(), body: element(), getElementById: $, createElement: element, addEventListener() {},
    querySelector: () => element(), querySelectorAll: () => [], styleSheets: [{ insertRule() {} }],
  },
  matchMedia: () => ({ matches: false }),
  HTMLInputElement: class {},
  fetch: fakeFetch,
  addEventListener() {},
  setTimeout() {},
  clearTimeout() {},
  keepTheme() {},
  list: async () => void listings++,
};
context.window = context;
vm.createContext(context);
vm.runInContext(parts.map((part) => fs.readFileSync(part, "utf8")).join("\n"), context);
context.notice = (text) => notices.push(text);
const look = () => shown.push($("dlg").open ? $("dlgText").textContent : null);
(async () => {
  vm.runInContext("askNandPin()", context);
  look();
  const input = $("dlgInput"), field = [input.inputMode, input.autocomplete, input.type ?? null];
  for (const pin of plan.pins) {
    $("dlgInput").value = pin;
    $("dlgActions").children[0].onclick();
    for (let turn = 0; turn < 30; turn++) await new Promise((wake) => setImmediate(wake));
    look();
  }
  console.log(JSON.stringify({ sent, shown, field, notices, reloads, listings, title: $("dlgTitle").textContent }));
})();
"""


def run(pins, replies):
    plan = json.dumps({"pins": pins, "replies": replies})
    done = subprocess.run(
        ["node", "-e", DRIVER, "\n".join(PARTS), plan], capture_output=True, text=True, timeout=60, check=False
    )
    if done.returncode:
        raise AssertionError(done.stderr)
    return json.loads(done.stdout)


class WebNandPin(unittest.TestCase):
    def test_a_refused_pin_is_asked_again_with_the_reason_and_the_page_stays(self):
        got = run(
            ["111111", "222222", "333 333"],
            [{"status": 401, "code": "nand_pin_needed"}, {"status": 401, "code": "pin_expired"}, {"status": 204}],
        )
        self.assertEqual(got["shown"], ["", "web_pin_wrong", "web_pin_expired", None])
        self.assertEqual(got["title"], "web_nand_pin")
        bodies = ["nand_field=111111", "nand_field=222222", "nand_field=333%20333"]
        self.assertEqual(got["sent"], [["/:api/session", body] for body in bodies])
        self.assertEqual((got["reloads"], got["listings"], got["notices"]), (0, 1, []))

    def test_the_digits_show_as_typed_and_no_browser_saves_them(self):
        self.assertEqual(run([], [])["field"], ["numeric", "one-time-code", None])

    def test_a_page_signed_out_meanwhile_loads_again(self):
        got = run(["111111"], [{"status": 401, "code": "unauthorized"}])
        self.assertEqual(got["reloads"], 1)


if __name__ == "__main__":
    unittest.main()
