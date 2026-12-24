"""Tests the Files tab's taps, menus and selection, server/web/index/{files,render,input}.js, under node.

The parts run with the page's own helpers over a stand-in page: elements that keep what is set on them, listings
from a made-up card, a history of entries and a stepped clock. Texts read as their keys.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import json
import os
import subprocess
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
WEB = os.path.join(HERE, "..", "server", "web")
PARTS = [os.path.join(WEB, *part.split("/")) for part in ["numbers.js", "index/base.js", "index/views.js", "index/moments.js", "index/files.js", "index/render.js", "index/input.js"]]
DAY = 1_790_000_000
CARD = {
    "/": {"entries": [{"name": "Packages", "dir": True, "mtime": DAY}, {"name": "Photos", "dir": True, "mtime": DAY}]},
    "/Photos": {
        "entries": [
            {"name": "Harbor trip", "dir": True, "mtime": DAY},
            {"name": "harbor-sunrise.jpg", "size": 684000, "mtime": DAY},
            {"name": "market-day.jpg", "size": 802000, "mtime": DAY},
            {"name": "night-bridge.jpg", "size": 1130000, "mtime": DAY},
        ]
    },
    "/Packages": {
        "entries": [
            {"name": "sample-app.cia", "size": 9_000_000, "mtime": DAY},
            {"name": "Race.nds", "size": 64_000_000, "mtime": DAY},
            {"name": "Star Quest.nes", "size": 262_144, "mtime": DAY},
            {"name": "notes.txt", "size": 120, "mtime": DAY},
        ]
    },
    "/Locked": {"read_only": True, "entries": [{"name": "SecureInfo_A", "size": 273, "mtime": DAY, "unreadable": True}]},
    "/Long": {
        "entries": [
            {"name": ".~" + "A" * 32 + ".kgb-part", "size": 500, "mtime": DAY},
            {"name": ".~" + "B" * 32 + ".kgb-part", "size": 90, "mtime": DAY},
            {"name": "notes.txt", "size": 120, "mtime": DAY},
        ]
    },
}
DRIVER = r"""
const vm = require("node:vm");
const fs = require("node:fs");
const [parts, card, steps] = process.argv.slice(1).map((arg, at) => (at === 0 ? arg.split("\n") : JSON.parse(arg)));
let now = 0, timers = [], timerId = 0;
const asked = [], opened = [], elements = {};
const box = { left: 0, top: 0, right: 40, bottom: 40, width: 40, height: 40 };
// An element keeps what is set on it; queries find a blank one.
function element(id = "") {
  const classes = new Set();
  return { id, hidden: false, disabled: false, innerHTML: "", textContent: "", dataset: {}, style: {}, rows: [], children: [], listeners: {}, isConnected: true,
    scrollTop: 0, scrollLeft: 0, scrollWidth: 0, offsetWidth: 0,
    classList: { toggle: (name, on = !classes.has(name)) => (on ? classes.add(name) : classes.delete(name)), contains: (name) => classes.has(name), add: (name) => classes.add(name), remove: (name) => classes.delete(name) },
    addEventListener(type, fn) { (this.listeners[type] ||= []).push(fn); },
    querySelector: () => element(), querySelectorAll: () => [], getBoundingClientRect: () => box,
    contains: () => false, matches: () => false, closest: () => null, setAttribute() {}, focus() {}, append() {}, replaceChildren() {}, remove() {}, click() {} };
}
const $ = (id) => (elements[id] ||= element(id));
// The page starts with these hidden.
for (const id of ["menu", "scrim", "notice"]) $(id).hidden = true;
const entries = [{ state: null, url: "/" }];
let at = 0;
const location = { host: "192.168.1.20", pathname: "/" };
const history = {
  get state() { return entries[at].state; },
  get length() { return entries.length; },
  pushState(state, _, url = entries[at].url) { entries.splice(at + 1, Infinity, { state, url }); at++; location.pathname = url; },
  replaceState(state, _, url = entries[at].url) { entries[at] = { state, url }; location.pathname = url; },
  back() { context.setTimeout(() => { at--; location.pathname = entries[at].url; context.onpopstate(); }, 0); },
  forward() { context.setTimeout(() => { at++; location.pathname = entries[at].url; context.onpopstate(); }, 0); },
};
const media = { matches: false, addEventListener() {} };
const document = { body: element("body"), activeElement: null, listeners: {}, styleSheets: [{ insertRule() {} }], documentElement: element("html"),
  getElementById: $, querySelector: (selector) => (selector === "main" ? $("main") : element()), querySelectorAll: () => [],
  createElement: () => element(), addEventListener(type, fn) { (this.listeners[type] ||= []).push(fn); } };
document.body.appendChild = (node) => node;
function reply(url) {
  asked.push(url);
  const path = decodeURIComponent(url.split("path=")[1] || "/").replace(/(.)\/$/, "$1");
  const body = JSON.stringify(card[path] || { entries: [] });
  return Promise.resolve({ ok: true, status: 200, text: async () => body, clone() { return this; }, headers: { get: () => null } });
}
const words = (table) => new Proxy({}, { get: (_, key) => (typeof key === "string" ? table(key) : undefined) });
const context = {
  T: words((key) => key), F: words((key) => [key, "fix"]), C: words((key) => (key === "api" ? "/:api/" : key)), console, document, location, history, innerWidth: 390, innerHeight: 844,
  matchMedia: () => media, HTMLInputElement: class {}, performance: { now: () => now }, fetch: reply,
  open: (url) => opened.push(url), stored: () => null,
  setTimeout: (fn, ms = 0) => (timers.push({ id: ++timerId, at: now + ms, fn }), timerId),
  clearTimeout: (id) => (timers = timers.filter((timer) => timer.id !== id)),
  renderActivity() {}, poll() {}, remoteFollow() {}, activityShown: () => false, logShown: () => false,
};
context.window = context;
vm.createContext(context);
vm.runInContext(parts.map((part) => fs.readFileSync(part, "utf8")).join("\n"), context);
const page = (code) => vm.runInContext(code, context);
page('types = { packages: ".cia,.tik", archives: ".zip", pictures: ".jpg,.png", install: "", hint: "" }');
const settle = async () => { for (let n = 0; n < 30; n++) await new Promise((wake) => setImmediate(wake)); };
async function advance(ms) {
  const end = now + ms;
  for (;;) {
    await settle();
    timers.sort((a, b) => a.at - b.at || a.id - b.id);
    if (!timers.length || timers[0].at > end) break;
    const timer = timers.shift();
    now = timer.at;
    timer.fn();
  }
  now = end;
  await settle();
}
// A row and the parts of it an event can start from.
function row(name) {
  const n = page("rows").findIndex((r) => r.name === name);
  if (n < 0) throw new Error("no row " + name);
  const tr = { sectionRowIndex: n, matches: () => false, closest: (selector) => (selector === "tr" ? tr : null) };
  const dots = { dataset: { a: "opts" }, disabled: false, closest: (selector) => (selector === "tr" ? tr : null), getBoundingClientRect: () => box };
  const cell = { closest: (selector) => (["tbody tr", "#list tbody tr", "tbody tr, .ar[data-key]"].includes(selector) ? tr : null) };
  const onDots = { closest: (selector) => (selector === "[data-a]" ? dots : cell.closest(selector)) };
  return { cell, onDots };
}
const fire = (target, type, event) => (target.listeners[type] || []).forEach((fn) => fn({ preventDefault() {}, stopPropagation() {}, clientX: 20, clientY: 20, ...event }));
const control = (a, v) => ({ closest: (selector) => (selector === "[data-a]" ? { dataset: { a, v }, disabled: false, getBoundingClientRect: () => box } : null) });
// This load's entries read "this" for their visit.
const stateOf = (state) => state && { ...state, ...(state.visit === page("typeof visit === 'undefined' ? null : visit") ? { visit: "this" } : {}) };
const lit = (id) => !$(id).hidden && !$(id).disabled;
function snap() {
  const menu = $("menu");
  return { at: location.pathname, sel: [...page("S.sel")].sort(), opened: opened.splice(0), asked: asked.splice(0), entries: entries.length, state: stateOf(history.state),
    back: lit("paneBack"), up: lit("paneUp"), upArrow: (/data-a="up" aria-label="([^"]*)"/.exec($("bar").innerHTML) || [])[1],
    menu: menu.hidden ? null : [(menu.innerHTML.match(/class="mh">([^<]*)</) || [])[1], ...page("menuActs").map((a) => a[0] + (a[4] ? " (off)" : ""))],
    keys: page("keyActs").map((a) => a[0]), ticks: $("list").classList.contains("ticks"), notice: !$("notice").hidden, rows: page("rows").map((r) => r.name) };
}
(async () => {
  const out = [];
  for (const [step, value] of steps) {
    if (step === "width") media.matches = value === "phone";
    else if (step === "go") {
      entries.splice(0, Infinity, { state: null, url: value });
      at = 0;
      location.pathname = value;
      page("readLocation(); show('files'); list()");
    } else if (step === "earlier") entries[at].state = { visit: "earlier", depth: value };
    else if (step === "job") page(`jobs.push(${JSON.stringify(value)}); renderList()`);
    else if (step === "transfers") page(`S.transfers = ${JSON.stringify(value)}; renderList()`);
    else if (step === "tap" || step === "click" || step === "ctrl") {
      const { cell } = row(value), pointerType = step === "tap" ? "touch" : "mouse";
      fire($("list"), "pointerdown", { target: cell, pointerType });
      fire($("list"), "pointerup", { target: cell });
      fire($("list"), "click", { target: cell, ctrlKey: step === "ctrl" });
    } else if (step === "dblclick") fire($("list"), "dblclick", { target: row(value).cell });
    else if (step === "press") {
      fire($("list"), "pointerdown", { target: row(value).cell, pointerType: "touch" });
      await advance(600);
      fire($("list"), "pointerup", { target: row(value).cell });
    } else if (step === "dots") {
      fire($("list"), "click", { target: row(value).onDots });
      fire(document, "click", { target: row(value).onDots });
    } else if (step === "choose") {
      const n = page("menuActs").findIndex((a) => a[0] === value);
      fire($("menu"), "click", { target: { closest: () => ({ dataset: { n } }) } });
    } else if (step === "scrim") {
      const scrim = { closest: (selector) => (selector.includes("#scrim") ? $("scrim") : null) };
      if (value) fire(document, "pointerdown", { target: scrim }), fire($("scrim"), "pointerdown", {});
      fire($("scrim"), "click", { target: scrim });
    } else if (step === "control") fire(document, "click", { target: control(...value) });
    else if (step === "back") history.back();
    else if (step === "forward") history.forward();
    else if (step === "advance") await advance(value);
    else if (step === "snap") out.push(snap());
    if (step !== "advance" && step !== "snap") await advance(0);
  }
  console.log(JSON.stringify(out));
})();
"""


def run(steps):
    done = subprocess.run(
        ["node", "-e", DRIVER, "\n".join(PARTS), json.dumps(CARD), json.dumps(steps)],
        capture_output=True,
        text=True,
        check=True,
        timeout=60,
    )
    return json.loads(done.stdout)


def phone(path, *steps):
    return run([("width", "phone"), ("go", path), *steps])


FOLDER_MENU = ["Photos", "action_open", "action_rename", "action_move", "action_copy", "web_pin", "button_select", "action_delete"]
PACKAGE_MENU = ["sample-app.cia", "action_install", "kind_download", "action_rename", "action_move", "action_copy", "action_open", "kind_checksum"]
PACKAGE_MENU += ["web_install_delete", "button_select", "action_delete"]


class WebFilesOnAPhone(unittest.TestCase):
    def test_one_tap_opens_a_folder_and_a_file(self):
        folder, file = phone("/", ("tap", "Photos"), ("snap", None), ("tap", "night-bridge.jpg"), ("snap", None))
        self.assertEqual((folder["at"], folder["sel"], folder["state"]), ("/Photos/", [], {"visit": "this", "depth": 1}))
        self.assertIn("/:api/ls?path=%2FPhotos", folder["asked"])
        self.assertEqual((file["opened"], file["sel"], file["at"]), (["/Photos/night-bridge.jpg"], [], "/Photos/"))

    def test_a_tap_on_a_file_the_server_never_sends_opens_nothing(self):
        got = phone("/Locked/", ("tap", "SecureInfo_A"), ("snap", None))[0]
        self.assertEqual((got["opened"], got["menu"], got["sel"], got["notice"]), ([], None, [], True), "the cause shows instead")

    def test_the_dots_list_exactly_the_rows_actions_and_select(self):
        folder, package = run([("width", "phone"), ("go", "/"), ("dots", "Photos"), ("snap", None), ("back", None)] + [("go", "/Packages/"), ("dots", "sample-app.cia"), ("snap", None)])
        self.assertEqual(folder["menu"], FOLDER_MENU)
        self.assertEqual(package["menu"], PACKAGE_MENU)
        self.assertEqual((folder["sel"], package["sel"], folder["at"]), ([], [], "/"), "the dots tick nothing and open nothing")

    def test_the_dots_on_a_computer_offer_the_same_actions_without_select(self):
        got = run([("width", "desk"), ("go", "/Packages/"), ("dots", "sample-app.cia"), ("snap", None)])[0]
        self.assertEqual(got["menu"], [name for name in PACKAGE_MENU if name != "button_select"])

    def test_a_ds_game_and_a_text_file_offer_a_phone_what_a_computer_offers(self):
        for name in ("Race.nds", "Star Quest.nes", "notes.txt"):
            on_phone = run([("width", "phone"), ("go", "/Packages/"), ("dots", name), ("snap", None)])[0]["menu"]
            on_desk = run([("width", "desk"), ("go", "/Packages/"), ("dots", name), ("snap", None)])[0]["menu"]
            self.assertEqual([item for item in on_phone if item != "button_select"], on_desk, name)
            self.assertEqual((on_phone[0], on_phone[-2:]), (name, ["button_select", "action_delete"]), name)

    def test_a_file_never_sent_offers_its_cause_and_a_running_upload_only_cancel(self):
        steps = [("dots", "SecureInfo_A"), ("snap", None), ("back", None), ("go", "/Photos/")]
        steps += [("job", {"id": 9, "target": "/Photos/clip.mp4", "size": 900, "done": 90, "eta": 4, "note": "", "status": "running"})]
        locked, ghost = phone("/Locked/", *steps, ("tap", "clip.mp4"), ("snap", None))
        self.assertEqual(locked["menu"], ["SecureInfo_A", "button_select", "unique_to_console (off)"])
        self.assertEqual((ghost["menu"], ghost["opened"]), (["clip.mp4", "action_cancel"], []))

    def test_a_long_upload_hides_its_own_part_and_no_other(self):
        name = "x" * 250
        job = {"id": 9, "target": "/Long/" + name, "size": 900, "done": 90, "eta": 4, "note": "", "status": "running"}
        running = {"id": 9, "kind": "upload", "name": "/Long/" + name, "part": ".~" + "B" * 32 + ".kgb-part", "done": 90}
        got = phone("/Long/", ("job", job), ("transfers", [running]), ("snap", None))[0]
        self.assertEqual(sorted(got["rows"]), sorted([".~" + "A" * 32 + ".kgb-part", "notes.txt", name]), "another file's part stays")

    def test_a_long_press_ticks_a_row_and_taps_tick_more_for_the_bar(self):
        steps = [("press", "harbor-sunrise.jpg"), ("snap", None), ("tap", "market-day.jpg"), ("tap", "Harbor trip"), ("snap", None)]
        steps += [("tap", "Harbor trip"), ("snap", None), ("control", ["clear", None]), ("tap", "Harbor trip"), ("snap", None)]
        pressed, three, two, cleared = phone("/Photos/", *steps)
        self.assertEqual((pressed["sel"], pressed["ticks"], pressed["opened"], pressed["at"]), (["harbor-sunrise.jpg"], True, [], "/Photos/"))
        self.assertEqual((three["sel"], three["at"]), (["Harbor trip", "harbor-sunrise.jpg", "market-day.jpg"], "/Photos/"))
        self.assertEqual(three["keys"], ["kind_upload", "web_new_folder", "control_options", "action_move", "action_copy", "action_delete"])
        self.assertEqual(two["keys"], ["kind_upload", "web_new_folder", "control_options", "kind_download", "action_move", "action_copy", "action_delete"])
        self.assertEqual((cleared["sel"], cleared["ticks"], cleared["at"]), ([], False, "/Photos/Harbor%20trip/"), "with none ticked a tap opens")

    def test_select_in_the_dots_ticks_the_row(self):
        got = phone("/Photos/", ("dots", "night-bridge.jpg"), ("choose", "button_select"), ("advance", 10), ("snap", None))[0]
        self.assertEqual((got["sel"], got["menu"], got["at"], got["state"]), (["night-bridge.jpg"], None, "/Photos/", None), "the menu's entry is given back")

    def test_with_nothing_ticked_the_bar_holds_the_folders_actions(self):
        got = phone("/Photos/", ("snap", None))[0]
        self.assertEqual(got["keys"], ["kind_upload", "web_new_folder", "control_options"])

    def test_the_phones_back_closes_a_menu_and_stays_in_the_folder(self):
        opened, closed = phone("/Photos/", ("dots", "market-day.jpg"), ("snap", None), ("back", None), ("advance", 10), ("snap", None))
        self.assertEqual((opened["entries"], opened["state"]), (2, {"menu": True}))
        self.assertEqual((closed["menu"], closed["at"], closed["asked"], closed["entries"]), (None, "/Photos/", [], 2))

    def test_a_tap_outside_closes_a_menu_but_the_press_that_opened_it_does_not(self):
        steps = [("dots", "market-day.jpg"), ("scrim", False), ("snap", None), ("scrim", True), ("advance", 10), ("snap", None)]
        kept, closed = phone("/Photos/", *steps)
        self.assertEqual(kept["menu"][0], "market-day.jpg")
        self.assertEqual((closed["menu"], closed["at"], closed["opened"], closed["state"]), (None, "/Photos/", [], None))

    def test_open_in_a_menu_takes_the_menus_history_entry(self):
        steps = [("dots", "Photos"), ("choose", "action_open"), ("advance", 10), ("snap", None), ("control", ["back", None]), ("advance", 10), ("snap", None)]
        inside, back = phone("/", *steps)
        self.assertEqual((inside["at"], inside["entries"], inside["state"], inside["back"]), ("/Photos/", 2, {"visit": "this", "depth": 1}, True))
        self.assertEqual((back["at"], back["entries"], back["back"]), ("/", 2, False))


class BackAndUpOnAPhone(unittest.TestCase):
    def test_both_dim_at_the_root_and_light_after_a_tap(self):
        root, inside = phone("/", ("snap", None), ("tap", "Photos"), ("snap", None))
        self.assertEqual((root["back"], root["up"], root["entries"]), (False, False, 1))
        self.assertEqual((inside["back"], inside["up"], inside["entries"], inside["at"]), (True, True, 2, "/Photos/"))

    def test_up_adds_an_entry_and_back_returns_below(self):
        steps = [("tap", "Photos"), ("tap", "Harbor trip"), ("control", ["up", None]), ("snap", None)]
        steps += [("control", ["back", None]), ("snap", None), ("control", ["back", None]), ("control", ["back", None]), ("snap", None)]
        up, back, first = phone("/", *steps)
        self.assertEqual((up["at"], up["back"], up["up"], up["entries"], up["state"]), ("/Photos/", True, True, 4, {"visit": "this", "depth": 3}))
        self.assertEqual((back["at"], back["back"], back["entries"], back["state"]["depth"]), ("/Photos/Harbor%20trip/", True, 4, 2))
        self.assertEqual((first["at"], first["back"], first["up"], first["entries"]), ("/", False, False, 4))

    def test_up_goes_to_the_parent_whatever_came_before(self):
        got = phone("/Photos/Harbor%20trip/", ("control", ["up", None]), ("snap", None))[0]
        self.assertEqual((got["at"], got["entries"], got["back"], got["up"]), ("/Photos/", 2, True, True))

    def test_back_never_leaves_the_page(self):
        steps = [("snap", None), ("control", ["back", None]), ("advance", 10), ("snap", None)]
        dimmed, kept = phone("/Photos/", ("earlier", 3), *steps)
        self.assertEqual((dimmed["back"], dimmed["up"]), (False, True), "entries of an earlier load are not this visit's")
        self.assertEqual((kept["at"], kept["entries"], kept["asked"]), ("/Photos/", 1, []))

    def test_back_closes_an_open_menu_first(self):
        steps = [("tap", "Photos"), ("dots", "market-day.jpg"), ("control", ["back", None]), ("advance", 10), ("snap", None)]
        got = phone("/", *steps)[0]
        self.assertEqual((got["menu"], got["at"], got["entries"], got["state"]), (None, "/Photos/", 3, {"visit": "this", "depth": 1}))

    def test_the_browsers_back_and_forward_keep_back_in_step(self):
        steps = [("tap", "Photos"), ("back", None), ("snap", None), ("forward", None), ("snap", None)]
        steps += [("dots", "market-day.jpg"), ("back", None), ("forward", None), ("advance", 10), ("snap", None)]
        back, forward, closed = phone("/", *steps)
        self.assertEqual((back["at"], back["back"], forward["at"], forward["back"]), ("/", False, "/Photos/", True))
        self.assertEqual((closed["at"], closed["menu"], closed["state"]), ("/Photos/", None, {"visit": "this", "depth": 1}), "Forward steps off a closed menu's entry")


class WebFilesOnAComputer(unittest.TestCase):
    def test_a_click_selects_a_double_click_opens_and_ctrl_adds(self):
        steps = [("click", "harbor-sunrise.jpg"), ("ctrl", "night-bridge.jpg"), ("snap", None), ("dblclick", "Harbor trip"), ("snap", None)]
        chosen, inside = run([("width", "desk"), ("go", "/Photos/"), *steps])
        self.assertEqual((chosen["sel"], chosen["at"], chosen["opened"]), (["harbor-sunrise.jpg", "night-bridge.jpg"], "/Photos/", []))
        self.assertEqual(chosen["keys"], ["kind_download", "action_move", "action_copy", "action_delete"])
        self.assertEqual(inside["at"], "/Photos/Harbor%20trip/")

    def test_the_path_rows_up_arrow_is_unchanged(self):
        up = run([("width", "desk"), ("go", "/Photos/"), ("control", ["up", None]), ("snap", None)])[0]
        self.assertEqual((up["at"], up["entries"], up["upArrow"]), ("/", 2, "control_up"))
        with open(os.path.join(WEB, "index.html"), encoding="utf-8") as page:
            buttons = [line for line in page if 'id="paneBack"' in line or 'id="paneUp"' in line]
        self.assertEqual([('class="b narrow go"' in line) for line in buttons], [True, True], "the two are for phones only")

    def test_the_dots_select_the_row_and_open_its_menu(self):
        got = run([("width", "desk"), ("go", "/"), ("dots", "Photos"), ("snap", None)])[0]
        self.assertEqual((got["menu"], got["sel"], got["entries"]), ([name for name in FOLDER_MENU if name != "button_select"], ["Photos"], 1))


if __name__ == "__main__":
    unittest.main()
