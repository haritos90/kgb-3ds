"""Tests mobile tab bar stability, scroll reveal, CSS invariants and gauge icon balance.

Runs server/web/index/{render,poll}.js over a stand-in DOM under node and inspects index.css and index.html.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""

import json
import math
import os
import re
import subprocess
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
WEB = os.path.join(HERE, "..", "server", "web")
PARTS = [
    os.path.join(WEB, *part.split("/"))
    for part in [
        "numbers.js",
        "index/base.js",
        "index/views.js",
        "index/moments.js",
        "index/commands.js",
        "index/files.js",
        "index/activity.js",
        "index/render.js",
        "index/poll.js",
    ]
]

DRIVER = r"""
const vm = require("node:vm");
const fs = require("node:fs");
const [parts, steps] = process.argv.slice(1).map((arg, at) => (at === 0 ? arg.split("\n") : JSON.parse(arg)));
let now = 0, timers = [], timerId = 0;
const elements = {}, winListeners = {}, scrolled = [];

function parseButtons(html) {
  const out = [];
  for (const [, attrs, inner] of html.matchAll(/<button([^>]*)>([\s\S]*?)<\/button>/g)) {
    const v = (attrs.match(/data-v="([^"]*)"/) || [])[1] || "";
    const cur = (attrs.match(/aria-current="([^"]*)"/) || [])[1] || "false";
    const cntMatch = inner.match(/<i class="([^"]*)">([\s\S]*?)<\/i>/);
    const cnt = cntMatch
      ? (() => {
          let txt = cntMatch[2];
          return {
            className: cntMatch[1],
            get textContent() { return txt; },
            set textContent(v) { txt = v == null ? "" : String(v); },
          };
        })()
      : null;
    const attrMap = { "aria-current": cur };
    out.push({
      dataset: { a: "view", v },
      attrs: attrMap,
      cnt,
      setAttribute(name, value) { attrMap[name] = String(value); },
      getAttribute(name) { return attrMap[name]; },
      querySelector(sel) { return sel === ".cnt" ? cnt : null; },
      scrollIntoView(opts) { scrolled.push({ v, opts }); },
    });
  }
  return out;
}

function element(id = "") {
  const classes = new Set(), attrs = {};
  let rawHtml = "";
  const el = {
    id, hidden: false, disabled: false, textContent: "", dataset: {}, style: {},
    rows: [], children: [], listeners: {}, isConnected: true,
    scrollTop: 0, scrollLeft: 0, scrollWidth: 0, clientWidth: 0, offsetWidth: 0, rebuilds: 0,
    get innerHTML() { return rawHtml; },
    set innerHTML(html) {
      rawHtml = String(html);
      if (id === "tabs" || id === "views") {
        this.rebuilds++;
        this.scrollLeft = 0;
        this.children = parseButtons(rawHtml);
      } else if (rawHtml.includes('<span class="k">')) {
        this.children = Array.from({ length: 8 }, () => element());
      }
    },
    get lastChild() { return this.children[this.children.length - 1] || element(); },
    insertBefore(child) { if (!this.children.includes(child)) this.children.push(child); },
    classList: {
      toggle: (name, on = !classes.has(name)) => (on ? classes.add(name) : classes.delete(name)),
      contains: (name) => classes.has(name),
      add: (name) => classes.add(name),
      remove: (name) => classes.delete(name),
    },
    addEventListener(type, fn) { (this.listeners[type] ||= []).push(fn); },
    querySelector(sel) {
      if (sel === '[aria-current="true"]') return this.children.find((b) => b.attrs["aria-current"] === "true") || null;
      return element();
    },
    querySelectorAll: () => [],
    getBoundingClientRect: () => ({ width: 40, left: 0, right: 40, top: 0, bottom: 40 }),
    contains: () => false, matches: () => false, closest: () => null,
    setAttribute(name, value) { attrs[name] = String(value); },
    getAttribute(name) { return attrs[name]; },
    removeAttribute() {}, focus() {}, append() {}, replaceChildren() {}, remove() {}, click() {},
  };
  return el;
}

const $ = (id) => (elements[id] ||= element(id));
for (const id of ["menu", "scrim", "notice"]) $(id).hidden = true;
const media = { matches: true, addEventListener() {} };
const document = {
  body: element("body"), documentElement: element("html"), activeElement: null, hidden: false, styleSheets: [{ insertRule() {} }],
  getElementById: $,
  querySelector: (sel) => (sel === "main" ? $("main") : element()),
  querySelectorAll(sel) {
    if (sel === ".cnt.a") return [...$("views").children, ...$("tabs").children].map((b) => b.cnt).filter((c) => c && c.className.includes("a"));
    return [];
  },
  createElement: () => element(),
  addEventListener() {},
};
document.body.appendChild = (node) => node;
const words = (fn) => new Proxy({}, { get: (_, key) => (typeof key === "string" ? fn(key) : undefined) });
const context = {
  T: words((k) => k),
  F: words((k) => [k, "fix"]),
  C: words((k) => (k === "api" ? "/:api/" : k)),
  console, document, location: { host: "192.168.1.20", pathname: "/" }, history: { state: null },
  innerWidth: 390, innerHeight: 844, matchMedia: () => media,
  HTMLInputElement: class {}, performance: { now: () => now },
  fetch: () => Promise.resolve({ ok: true, status: 200, text: async () => "[]", clone() { return this; }, headers: { get: () => null } }),
  stored: () => null,
  addEventListener(type, fn) { (winListeners[type] ||= []).push(fn); },
  setTimeout: (fn, ms = 0) => (timers.push({ id: ++timerId, at: now + ms, fn }), timerId),
  clearTimeout: (id) => (timers = timers.filter((t) => t.id !== id)),
  useMarks: () => false, useShape: () => false, showTheme() {}, keepTheme() {}, takeLog() {},
  remoteFollow() {}, storeFollow() {}, storeOpen() {}, storePaint() {}, loadTitles() {},
  renderLogBar() {}, pickInstall() {}, askLinks() {}, pickUpload() {}, mkdir() {}, openMenu() {},
};
context.window = context;
vm.createContext(context);
vm.runInContext(parts.map((part) => fs.readFileSync(part, "utf8")).join("\n"), context);
const run = (code) => vm.runInContext(code, context);
let keptTabs = null, keptViews = null;

function navSnap(id) {
  const box = $(id);
  return {
    rebuilds: box.rebuilds,
    scrollLeft: box.scrollLeft,
    fl: box.classList.contains("fl"),
    fr: box.classList.contains("fr"),
    buttons: box.children.map((b) => ({ v: b.dataset.v, current: b.attrs["aria-current"] === "true", cnt: b.cnt ? b.cnt.textContent : null })),
  };
}

const out = [];
for (const [cmd, arg] of steps) {
  if (cmd === "narrow") media.matches = arg;
  else if (cmd === "box") Object.assign($("tabs"), arg);
  else if (cmd === "render") run("render()");
  else if (cmd === "renderNav") run("renderNav()");
  else if (cmd === "show") run(`show(${JSON.stringify(arg)})`);
  else if (cmd === "keep") { keptTabs = [...$("tabs").children]; keptViews = [...$("views").children]; }
  else if (cmd === "same") out.push({
    tabs: keptTabs.length === $("tabs").children.length && keptTabs.every((b, i) => b === $("tabs").children[i]),
    views: keptViews.length === $("views").children.length && keptViews.every((b, i) => b === $("views").children[i]),
  });
  else if (cmd === "scroll") {
    $("tabs").scrollLeft = arg;
    ($("tabs").listeners.scroll || []).forEach((fn) => fn());
  } else if (cmd === "resize") (winListeners.resize || []).forEach((fn) => fn());
  else if (cmd === "transfers") run(`S.transfers = ${JSON.stringify(arg)}; renderActivity()`);
  else if (cmd === "info") run(`takeInfo(${JSON.stringify({ settings: { web_theme: "dark" }, rx: 0, tx: 0, marks: [], store: "", ended: 0, battery: 80, battery_lasts_bytes: 0, sd: { free: 1, total: 2 }, ...arg })})`);
  else if (cmd === "scrolled") out.push(scrolled.splice(0));
  else if (cmd === "snap") out.push({ tabs: navSnap("tabs"), views: navSnap("views") });
}
console.log(JSON.stringify(out));
"""


def drive(*steps):
    done = subprocess.run(
        ["node", "-e", DRIVER, "\n".join(PARTS), json.dumps(steps)],
        capture_output=True,
        text=True,
        check=False,
        timeout=60,
    )
    if done.returncode:
        raise AssertionError(done.stderr)
    return json.loads(done.stdout)


def mobile_css_block():
    with open(os.path.join(WEB, "index.css"), encoding="utf-8") as handle:
        css = handle.read()
    start = css.index("@media (max-width: 899px)")
    depth = 0
    for at in range(css.index("{", start), len(css)):
        depth += (css[at] == "{") - (css[at] == "}")
        if depth == 0:
            return css[start : at + 1]
    raise AssertionError("unclosed mobile media block")


def css_rule(block, selector):
    pattern = re.compile(rf"^\s*{re.escape(selector)}\s*\{{([^}}]*)\}}", re.MULTILINE)
    match = pattern.search(block)
    if not match:
        raise AssertionError(f"missing rule for {selector}")
    return match.group(1)


class MobileTabsBehavior(unittest.TestCase):
    def test_render_nav_preserves_buttons_and_scroll_position_across_updates(self):
        running = [
            {"id": n, "kind": "file", "job": "copy", "phase": "running", "name": f"/item{n}.bin", "done": 1, "total": 4, "rate": 1, "eta": 2, "bytes": True}
            for n in (1, 2, 3)
        ]
        same, snap_first, snap_after = drive(
            ("box", {"clientWidth": 390, "scrollWidth": 560}),
            ("render", None),
            ("keep", None),
            ("scroll", 140),
            ("info", {"titles": 93}),
            ("transfers", running),
            ("render", None),
            ("info", {"titles": 142}),
            ("same", None),
            ("snap", None),
            ("info", {"titles": 0}),
            ("transfers", []),
            ("renderNav", None),
            ("snap", None),
        )
        self.assertEqual(same, {"tabs": True, "views": True})
        self.assertEqual(snap_first["tabs"]["rebuilds"], 1)
        self.assertEqual(snap_first["views"]["rebuilds"], 1)
        self.assertEqual(snap_first["tabs"]["scrollLeft"], 140)
        tab_counts = {b["v"]: b["cnt"] for b in snap_first["tabs"]["buttons"]}
        view_counts = {b["v"]: b["cnt"] for b in snap_first["views"]["buttons"]}
        self.assertEqual((tab_counts["titles"], tab_counts["activity"]), ("142", "3"))
        self.assertEqual((view_counts["titles"], view_counts["activity"]), ("142", "3"))
        cleared = {b["v"]: b["cnt"] for b in snap_after["tabs"]["buttons"]}
        self.assertEqual((cleared["titles"], cleared["activity"]), ("", ""))
        self.assertEqual(snap_after["tabs"]["scrollLeft"], 140)

    def test_show_reveals_active_tab_only_on_mobile_view_change_or_entry(self):
        initial, same_view, to_system, to_log, on_desktop, back_mobile, snap = drive(
            ("box", {"clientWidth": 390, "scrollWidth": 560}),
            ("show", "files"),
            ("scrolled", None),
            ("scroll", 110),
            ("show", "files"),
            ("scrolled", None),
            ("show", "system"),
            ("scrolled", None),
            ("show", "log"),
            ("scrolled", None),
            ("narrow", False),
            ("show", "remote"),
            ("scrolled", None),
            ("narrow", True),
            ("show", "remote"),
            ("scrolled", None),
            ("snap", None),
        )
        opts = {"block": "nearest", "inline": "nearest"}
        self.assertEqual(initial, [{"v": "files", "opts": opts}])
        self.assertEqual(same_view, [])
        self.assertEqual(to_system, [{"v": "system", "opts": opts}])
        self.assertEqual(to_log, [{"v": "system", "opts": opts}])
        self.assertEqual(on_desktop, [])
        self.assertEqual(back_mobile, [{"v": "remote", "opts": opts}])
        active_tab = [b["v"] for b in snap["tabs"]["buttons"] if b["current"]]
        active_view = [b["v"] for b in snap["views"]["buttons"] if b["current"]]
        self.assertEqual(active_tab, ["remote"])
        self.assertEqual(active_view, ["remote"])

    def test_log_view_highlights_system_tab_and_log_sidebar_item(self):
        (snap,) = drive(("show", "log"), ("snap", None))
        self.assertEqual([b["v"] for b in snap["tabs"]["buttons"] if b["current"]], ["system"])
        self.assertEqual([b["v"] for b in snap["views"]["buttons"] if b["current"]], ["log"])

    def test_edge_fade_classes_track_horizontal_scroll_and_resize(self):
        at_start, at_mid, at_end, on_tablet = drive(
            ("box", {"clientWidth": 390, "scrollWidth": 560}),
            ("renderNav", None),
            ("snap", None),
            ("scroll", 80),
            ("snap", None),
            ("scroll", 170),
            ("snap", None),
            ("box", {"clientWidth": 768, "scrollWidth": 768, "scrollLeft": 0}),
            ("resize", None),
            ("snap", None),
        )
        self.assertEqual((at_start["tabs"]["fl"], at_start["tabs"]["fr"]), (False, True))
        self.assertEqual((at_mid["tabs"]["fl"], at_mid["tabs"]["fr"]), (True, True))
        self.assertEqual((at_end["tabs"]["fl"], at_end["tabs"]["fr"]), (True, False))
        self.assertEqual((on_tablet["tabs"]["fl"], on_tablet["tabs"]["fr"]), (False, False))


class MobileTabsStyleAndIcon(unittest.TestCase):
    def test_mobile_tab_css_keeps_scroll_cues_touch_targets_and_badge_bounds(self):
        mobile = mobile_css_block()
        tabs = css_rule(mobile, ".tabs")
        webkit = css_rule(mobile, ".tabs::-webkit-scrollbar")
        item = css_rule(mobile, ".tabs .si")
        badge = css_rule(mobile, ".tabs .cnt")

        self.assertIn("overflow-x: auto", tabs)
        self.assertIn("scrollbar-width: none", tabs)
        self.assertIn("touch-action: pan-x", tabs)
        self.assertIn("overscroll-behavior-x: contain", tabs)
        self.assertIn("scroll-padding-inline:", tabs)
        self.assertIn("display: none", webkit)
        self.assertIn(".tabs.fl::before, .tabs.fr::after", mobile)
        self.assertIn("pointer-events: none", css_rule(mobile, ".tabs::before, .tabs::after"))

        self.assertIn("overflow: hidden", item)
        min_w = re.search(r"min-width:\s*(\d+)px", item)
        flex_basis = re.search(r"flex:\s*\d+\s+0\s+(\d+)px", item)
        tab_min = int((min_w or flex_basis).group(1))
        self.assertGreaterEqual(tab_min, 64)
        min_h = int(re.search(r"min-height:\s*(\d+)px", item).group(1))
        self.assertGreaterEqual(min_h, 48)

        self.assertIn("position: absolute", badge)
        left_px = int(re.search(r"left:\s*calc\(50%\s*\+\s*(\d+)px\)", badge).group(1))
        font_px = int(re.search(r"font-size:\s*(\d+)px", badge).group(1))
        pad_x = int(re.search(r"padding:\s*0\s+(\d+)px", badge).group(1))
        self.assertLessEqual(font_px, 11)
        # Three bold digits plus padding fit inside tab half-width.
        max_three_digit = math.ceil(3 * font_px * 0.68 + 2 * pad_x)
        self.assertLessEqual(left_px + max_three_digit, tab_min / 2)

    def test_gauge_icon_is_vertically_balanced_within_viewbox(self):
        with open(os.path.join(WEB, "index.html"), encoding="utf-8") as handle:
            html = handle.read()
        match = re.search(r'<symbol id="i-gauge" viewBox="0 0 16 16">(.*?)</symbol>', html)
        self.assertIsNotNone(match)
        arc = re.search(
            r"M([0-9.]+)\s+([0-9.]+)a([0-9.]+)\s+([0-9.]+)\s+0\s+1\s+1\s+([0-9.]+)\s+([0-9.]+)",
            match.group(1),
        )
        self.assertIsNotNone(arc, match.group(1))
        _, y_end, rx, ry, dx, dy = (float(v) for v in arc.groups())
        self.assertEqual(rx, ry)
        self.assertEqual(dy, 0.0)
        # Center sits above the bottom chord of the dial.
        center_y = y_end - math.sqrt(rx * rx - (dx / 2) ** 2)
        y_min = center_y - ry
        y_max = y_end
        span = y_max - y_min
        mid = (y_min + y_max) / 2
        self.assertGreaterEqual(span, 9.0)
        self.assertLessEqual(y_min, 3.5)
        self.assertGreaterEqual(y_max, 12.5)
        self.assertLessEqual(abs(mid - 8.0), 1.0)


if __name__ == "__main__":
    unittest.main()
