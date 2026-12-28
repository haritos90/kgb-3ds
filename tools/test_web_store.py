"""Tests the Store's windowed list, server/web/index/{store,storecard}.js, under node.

The parts run over a stand-in page and a stand-in console that answers windows of a made-up table. Texts read as
their keys.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import json
import os
import subprocess
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
WEB = os.path.join(HERE, "..", "server", "web")
PARTS = [os.path.join(WEB, *part.split("/")) for part in ["numbers.js", "index/views.js", "index/store.js", "index/storecard.js"]]
DRIVER = r"""
const vm = require("node:vm");
const fs = require("node:fs");
const [parts, steps, kept] = process.argv.slice(1).map((arg, at) => (at === 0 ? arg.split("\n") : JSON.parse(arg)));
const words = new Proxy({}, { get: (_, key) => String(key) });
let now = 0, timers = [], timerId = 0;
const elements = {}, asked = [], notices = [], storage = { ...kept };
function element() {
  const box = { innerHTML: "", dataset: {}, style: {}, scrollTop: 0, scrollLeft: 0, clientHeight: 560, offsetHeight: 28, hidden: false,
    classList: { add() {}, remove() {}, toggle() {} }, addEventListener() {}, contains: () => false, focus() {}, scrollIntoView() {} };
  // Rows are 28 high; the two blank stretches keep their own style.
  const ends = [{ style: {} }, { style: {} }];
  box.querySelector = (what) => (what === ".wt tbody" ? body : what === "thead" ? { offsetHeight: 28 } : element());
  const body = { innerHTML: "", querySelectorAll: () => ends };
  box.body = body;
  box.ends = ends;
  box.querySelectorAll = (what) => {
    if (what === "[data-count]") return (box.counts = [...box.innerHTML.matchAll(/data-count="(\w+)"/g)].map(([, key]) => ({ dataset: { count: key } })));
    if (what !== "[data-n]") return [];
    const rows = body.innerHTML.split("data-n=").length - 1;
    return Array.from({ length: rows }, (_, n) => ({ getBoundingClientRect: () => ({ top: n * 28, bottom: n * 28 + 28 }) }));
  };
  return box;
}
const table = { games: 2656, homebrew: 412, turn: 0, shift: 0, state: "current", table: true, failure: null, marked: 3 };
const row = (section, n) =>
  section === "games"
    ? { id: "G" + (n + table.shift), name: "Game " + (n + table.shift), publisher: "Brindle Works", kind: "game", genres: [], languages: [], installed: n === 1, listed: n === 2 }
    : { key: "A" + n, name: "App " + n, author: "Lena Brook", standing: "absent", categories: [] };
const context = {
  T: words, F: { file_changed: ["replaced", ""] }, C: {}, api: "/:api/", console, URL, AbortController,
  setTimeout: (fn, ms = 0) => (timers.push({ id: ++timerId, at: now + ms, fn }), timerId),
  clearTimeout: (id) => (timers = timers.filter((timer) => timer.id !== id)),
  document: { activeElement: null }, location: { host: "192.168.1.20" }, narrow: { matches: false },
  S: { v: "homebrew", q: {}, sort: {} }, rows: [], bars: {}, panes: {}, lists: {}, clicks: {}, innerWidth: 0, innerHeight: 0,
  $: (id) => (elements[id] ||= element()),
  localStorage: { getItem: (key) => storage[key] ?? null, setItem: (key, value) => void (storage[key] = value) },
  stored: (read) => { try { return read(); } catch { return null; } },
  esc: String, icon: (id) => `<${id}>`, mid: String, kv: (key, value) => `${key}=${value};`, preview: String, dateText: (d) => d.toISOString().slice(0, 10),
  fill: (text, ...values) => [text, ...values].join(" "), counted: (text, n) => text + " " + n, empty: (ic, text) => "empty:" + text,
  th: (order, key, label) => `<th ${key}>${label}`, iconButton: () => "", button: () => ({}), showDialog() {}, closeDialog() {}, openMenu() {},
  lookupHtml: () => "", notice: (text) => notices.push(text), poll() {}, renderPane() {}, renderMain: () => context.storePaint(),
  request(url, { signal, method } = {}) {
    asked.push((method ? method + " " : "") + url);
    const at = new URL(url, "http://192.168.1.20"), section = at.pathname.split("/").pop();
    return new Promise((resolve, reject) => context.setTimeout(() => {
      if (signal?.aborted) return reject(Error("aborted"));
      const failure = table.failure;
      if (failure) {
        if (failure.once) table.failure = null;
        return reject(Object.assign(Error("refused"), { failure: failure.code ? context.F[failure.code] : null, brief: "refused" }));
      }
      if (section === "play_later") return resolve({ listed: method === "POST", added: 1 });
      const [first, count] = ["first", "count"].map((key) => Number(at.searchParams.get(key))),
        matched = at.searchParams.get("q") ? 10 : at.searchParams.get("filter") === "play_later" ? table.marked : table[section];
      const rows = Array.from({ length: Math.max(0, Math.min(count, matched - first)) }, (_, n) => row(section, first + n));
      resolve({ state: table.state, table: table.table, matched, counts: { all: matched, installed: 0, not_installed: matched, updates: 0, new: 0, essentials: 0, play_later: table.marked }, categories: [], first, [section === "games" ? "games" : "apps"]: rows });
    }, 1));
  },
};
vm.createContext(context);
vm.runInContext(parts.map((part) => fs.readFileSync(part, "utf8")).join("\n"), context);
vm.runInContext("globalThis.page = { storeNeeds, storeKeeps, storeDrawn, storePlaces, storeOpen, storeScrolled, storeFollow, storePick, storeMove, storeChoose, storeSort, storeSeek, storeTyped, storeActs, storeLater, storeVersion, storeMark, gameCard, appCard }; globalThis.storePaint = storePaint;", context);
const { page } = context;
const settle = async () => { for (let n = 0; n < 30; n++) await new Promise((wake) => setImmediate(wake)); };
async function rest(ms = 60) {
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
}
const shown = () => {
  const section = context.S.v === "homebrew" ? "homebrew" : "games",
    place = page.storePlaces[section], list = place.shown;
  return list && { matched: list.matched, windows: [...list.windows.keys()], at: list.at, picked: list.picked, row: list.row && (list.row.id || list.row.key), top: place.top, failed: place.failed,
    ends: elements.list.ends.map((end) => parseFloat(end.style.height) || 0), drawn: (elements.list.body.innerHTML.match(/data-n="\d+"/g) || []).length };
};
const calls = {
  open: (section) => { context.S.v = section === "homebrew" ? "homebrew" : "store"; page.storeOpen(); },
  view: (view) => { context.S.v = view; },
  type: (section, words) => { context.S.q[section] = words; page.storeTyped(); },
  hasNext: (section) => Boolean(page.storePlaces[section].next),
  scroll: (top) => { elements.list.scrollTop = top; page.storeScrolled(); },
  follow: (turn) => page.storeFollow(turn),
  table: (change) => Object.assign(table, change),
  narrow: (is) => (context.narrow.matches = is),
  later: async () => { const sent = page.storeLater(page.storePlaces.games.shown.row, "DELETE"); await rest(); return sent; },
  html: () => elements.list.innerHTML,
  bar: (view) => { context.S.v = view; return context.bars[view](); },
  pane: (view) => { context.S.v = view; return context.panes[view](); },
  hasSectionClick: () => Boolean(context.clicks.section),
  numbers: () => ({ filters: elements.storeTools.counts.map((span) => span.textContent), category: elements.storeTools.innerHTML.match(/ selected>([^<]*)/)[1], foot: elements.foot.innerHTML }),
  asked: () => asked.splice(0),
  notices: () => notices.splice(0),
  kept: () => storage,
  acts: () => page.storeActs(page.storePlaces.games.shown.row).map((act) => [act[0], act[1], !!act[4]]),
  shown, rest,
};
(async () => {
  const told = [];
  for (const [call, ...args] of steps) told.push((await (calls[call] || page[call])(...args)) ?? null);
  console.log(JSON.stringify(told));
  process.exit(0);
})();
"""


def run(*steps, kept=None):
    """Each step is (call, argument...); returns what each gave."""
    done = subprocess.run(
        ["node", "-e", DRIVER, "\n".join(PARTS), json.dumps(steps), json.dumps(kept or {})],
        capture_output=True,
        text=True,
        check=False,
        timeout=60,
    )
    if done.returncode:
        raise AssertionError(done.stderr)
    return json.loads(done.stdout)


def windows(asked):
    """The first row of each window asked for."""
    return [int(url.split("first=")[1].split("&")[0]) for url in asked]


class Arithmetic(unittest.TestCase):
    def test_the_rows_in_view_name_their_windows(self):
        first, edge, far, last, empty = run(
            ("storeNeeds", 0, 560, 28, 2656),
            ("storeNeeds", 35 * 28, 280, 28, 2656),
            ("storeNeeds", 2000 * 28, 560, 28, 2656),
            ("storeNeeds", 1e9, 560, 28, 2656),
            ("storeNeeds", 0, 560, 28, 0),
        )
        self.assertEqual(first, [0, 0])
        # Rows 35 to 44, and eight more on each side.
        self.assertEqual(edge, [0, 1])
        self.assertEqual(far, [39, 40])
        self.assertEqual(last, [52, 53])
        self.assertEqual(empty, [0, 0])

    def test_four_windows_are_kept_the_nearest_ones(self):
        near, few, many = run(
            ("storeKeeps", [0, 38, 39, 40, 41], [39, 40]),
            ("storeKeeps", [0, 1], [0, 0]),
            ("storeKeeps", [0, 1, 2, 3, 4, 5, 9], [1, 5]),
        )
        self.assertEqual(sorted(near), [38, 39, 40, 41])
        self.assertEqual(few, [0, 1])
        self.assertEqual(sorted(many), [1, 2, 3, 4, 5])

    def test_blank_stretches_stand_for_the_rows_left_out(self):
        middle, end, short = run(("storeDrawn", [39, 40], 2656), ("storeDrawn", [52, 53], 2656), ("storeDrawn", [0, 0], 7))
        self.assertEqual(middle, {"from": 1950, "to": 2050, "above": 1950, "below": 606})
        self.assertEqual(end, {"from": 2600, "to": 2656, "above": 2600, "below": 0})
        self.assertEqual(short, {"from": 0, "to": 7, "above": 0, "below": 0})


class Windows(unittest.TestCase):
    def test_only_the_windows_in_view_are_asked_for(self):
        *_, asked, shown = run(("open", "games"), ("rest",), ("scroll", 2000 * 28), ("rest",), ("asked",), ("shown",))
        self.assertEqual(windows(asked), [0, 1950, 2000])
        self.assertEqual((shown["windows"], shown["drawn"]), ([0, 39, 40], 100))
        self.assertEqual(shown["ends"], [1950 * 28, 606 * 28])

    def test_a_long_scroll_holds_four_windows(self):
        steps = [step for top in range(0, 2600, 100) for step in (("scroll", top * 28), ("rest",))]
        *_, shown = run(("open", "games"), ("rest",), *steps, ("shown",))
        self.assertEqual(len(shown["windows"]), 4)

    def test_a_moved_count_reloads_the_window_shown_and_keeps_the_place(self):
        *_, asked, shown = run(
            ("open", "games"), ("rest",), ("follow", "1"), ("scroll", 2000 * 28), ("rest",), ("storePick", 2003),
            ("asked",), ("table", {"shift": 1}), ("follow", "1"), ("follow", "2"), ("rest",), ("asked",), ("shown",),
        )
        self.assertEqual(windows(asked), [1950, 2000])
        # The table lost a row above, and the cursor follows its game.
        self.assertEqual((shown["at"], shown["row"], shown["picked"]), (2002, "G2003", True))
        self.assertEqual(shown["top"], 2000 * 28)

    def test_a_hidden_section_reloads_when_it_opens(self):
        *_, before, _, _, after = run(
            ("open", "games"), ("rest",), ("open", "homebrew"), ("rest",), ("follow", "1"), ("follow", "2"), ("rest",),
            ("asked",), ("open", "games"), ("rest",), ("asked",),
        )
        self.assertEqual([url.split("?")[0] for url in before], ["/:api/store/games", "/:api/store/homebrew", "/:api/store/homebrew"])
        self.assertEqual([url.split("?")[0] for url in after], ["/:api/store/games"])

    def test_new_choices_start_at_the_top(self):
        *_, asked, shown = run(
            ("open", "games"), ("rest",), ("scroll", 2000 * 28), ("rest",), ("asked",), ("storeSeek", "harbor co"), ("rest",), ("asked",), ("shown",)
        )
        self.assertEqual(windows(asked), [0])
        self.assertIn("q=harbor%20co", asked[0])
        self.assertEqual((shown["matched"], shown["top"], shown["at"], shown["picked"]), (10, 0, 0, False))

    def test_a_dropped_question_is_not_shown(self):
        *_, asked, shown = run(("open", "games"), ("storeSeek", "harbor"), ("storeSeek", ""), ("rest",), ("asked",), ("shown",))
        self.assertEqual(len(asked), 3)
        self.assertEqual(shown["matched"], 2656)


class Choices(unittest.TestCase):
    def test_the_console_is_asked_as_its_requests_read(self):
        *_, asked = run(
            ("open", "homebrew"), ("rest",), ("open", "games"), ("rest",), ("storeChoose", {"region": "JPN", "genre": "rpg"}), ("rest",),
            ("storeChoose", {"copies": "all", "genre": ""}), ("rest",), ("storeChoose", {"filter": "play_later"}), ("rest",), ("storeSort", "name"), ("rest",), ("asked",),
        )
        self.assertEqual(
            [url.removeprefix("/:api/store/").removesuffix("&first=0&count=50") for url in asked],
            [
                "homebrew?filter=all&sort=stars&desc=1",
                "games?filter=all&copies=one&region=console&sort=name&desc=0",
                "games?filter=all&genre=rpg&copies=one&region=JPN&sort=name&desc=0",
                "games?filter=all&copies=all&sort=name&desc=0",
                "games?filter=play_later&copies=all&sort=added&desc=1",
                "games?filter=play_later&copies=all&sort=name&desc=0",
            ],
        )

    def test_copies_and_region_stay_in_the_browser(self):
        *_, kept = run(("open", "games"), ("rest",), ("storeChoose", {"copies": "all"}), ("storeChoose", {"region": "EUR"}), ("kept",))
        self.assertEqual({key: json.loads(kept["store"])[key] for key in ("copies", "region")}, {"copies": "all", "region": "EUR"})
        *_, asked = run(("open", "games"), ("rest",), ("asked",), kept={"store": '{"copies":"one","region":"EUR"}'})
        self.assertIn("copies=one&region=EUR", asked[0])
        # What this page did not write reads as the first choice.
        *_, asked = run(("open", "games"), ("rest",), ("asked",), kept={"store": '{"copies":5,"region":"&x=1"}'})
        self.assertIn("copies=one&region=console", asked[0])

    def test_every_list_opens_with_the_choices_it_was_left_with(self):
        *_, kept = run(
            ("open", "homebrew"), ("rest",), ("storeSort", "newest"), ("storeChoose", {"filter": "installed"}), ("storeChoose", {"category": "utility"}),
            ("open", "games"), ("rest",), ("storeChoose", {"genre": "rpg", "kind": "demo"}), ("storeSort", "released", 1), ("storeChoose", {"filter": "play_later"}), ("storeSort", "name"),
            ("kept",),
        )
        *_, asked = run(("open", "homebrew"), ("rest",), ("open", "games"), ("rest",), ("storeChoose", {"filter": "all"}), ("rest",), ("asked",), kept=kept)
        self.assertEqual(
            [url.removeprefix("/:api/store/").removesuffix("&first=0&count=50") for url in asked],
            [
                "homebrew?filter=installed&category=utility&sort=newest&desc=1",
                "games?filter=play_later&kind=demo&genre=rpg&copies=one&region=console&sort=name&desc=0",
                "games?filter=all&kind=demo&genre=rpg&copies=one&region=console&sort=released&desc=0",
            ],
        )

    def test_kept_words_this_page_does_not_know_start_anew(self):
        odd = {"section": "arcade", "homebrew": {"filter": "play_later"}, "games": {"filter": 5, "kind": "theme", "genre": "chess"}, "sort": {"homebrew": ["size", 1], "games": ["name", 7], "later": "x"}}
        for kept in (json.dumps(odd), "5", "null", "{", '{"sort":5,"games":null}'):
            *_, asked = run(("open", "homebrew"), ("rest",), ("open", "games"), ("rest",), ("asked",), kept={"store": kept})
            self.assertIn("homebrew?filter=all&sort=stars&desc=1", asked[0], kept)
            self.assertIn("games?filter=all&copies=one&region=console&sort=name&desc=0", asked[1], kept)

    def test_homebrew_and_store_are_separate_top_level_views(self):
        hb_bar, store_bar, hb_pane, store_pane, has_section = run(
            ("bar", "homebrew"), ("bar", "store"), ("pane", "homebrew"), ("pane", "store"), ("hasSectionClick",)
        )
        self.assertIn("<h2>tab_homebrew</h2>", hb_bar)
        self.assertIn('data-filter="homebrew"', hb_bar)
        self.assertNotIn("seg", hb_bar)
        self.assertNotIn("lookups", hb_bar)
        self.assertIn("<h2>tab_store</h2>", store_bar)
        self.assertIn('data-filter="games"', store_bar)
        self.assertIn('data-a="lookups"', store_bar)
        self.assertNotIn("seg", store_bar)
        self.assertEqual(hb_pane["title"], "head_homebrew")
        self.assertEqual(store_pane["title"], "head_games")
        self.assertFalse(has_section)

    def test_typing_then_switching_views_keeps_queries_in_sync(self):
        *_, games_next, asked_away, _, _, asked_back, shown = run(
            ("open", "homebrew"), ("rest",), ("asked",),
            ("type", "homebrew", "xyz"), ("view", "files"), ("rest", 350),
            ("hasNext", "games"), ("asked",),
            ("open", "homebrew"), ("rest",), ("asked",), ("shown",),
        )
        self.assertFalse(games_next)
        self.assertEqual(asked_away, [])
        self.assertEqual(len(asked_back), 1)
        self.assertIn("homebrew?", asked_back[0])
        self.assertIn("q=xyz", asked_back[0])
        self.assertEqual(shown["matched"], 10)
        # Switching Homebrew to Store before debounce renews on return.
        *_, asked_store, _, _, asked_return, shown_return = run(
            ("open", "homebrew"), ("rest",), ("asked",),
            ("type", "homebrew", "abc"), ("open", "games"), ("rest", 350), ("asked",),
            ("open", "homebrew"), ("rest",), ("asked",), ("shown",),
        )
        self.assertTrue(all("games?" in url and "q=" not in url for url in asked_store), asked_store)
        self.assertEqual(len(asked_return), 1)
        self.assertIn("homebrew?", asked_return[0])
        self.assertIn("q=abc", asked_return[0])
        self.assertEqual(shown_return["matched"], 10)

    def test_clearing_search_before_switching_discards_stale_next(self):
        *_, has_next, shown = run(
            ("open", "homebrew"), ("rest",), ("asked",),
            ("storeSeek", "xyz"), ("type", "homebrew", ""), ("view", "files"), ("rest", 350),
            ("open", "homebrew"), ("rest",), ("hasNext", "homebrew"), ("shown",),
        )
        self.assertFalse(has_next)
        self.assertEqual(shown["matched"], 412)


class Failures(unittest.TestCase):
    def test_a_replaced_table_is_asked_once_more(self):
        *_, asked, notices, shown = run(
            ("open", "games"), ("rest",), ("asked",), ("table", {"failure": {"code": "file_changed", "once": True}}), ("scroll", 1000 * 28), ("rest",),
            ("asked",), ("notices",), ("shown",),
        )
        self.assertEqual(windows(asked), [950, 950, 1000])
        self.assertEqual((notices, shown["windows"]), ([], [19, 20]))

    def test_a_refusal_is_told_once_and_tried_with_the_next_info(self):
        *_, asked, notices, shown = run(
            ("open", "games"), ("rest",), ("asked",), ("table", {"failure": {}}), ("scroll", 1000 * 28), ("rest",), ("follow", "1"), ("rest",),
            ("asked",), ("notices",), ("shown",),
        )
        self.assertEqual((len(asked), notices), (2, ["refused"]))
        self.assertEqual((shown["matched"], shown["failed"]), (2656, "refused"))

    def test_an_empty_list_says_why(self):
        cases = [
            ({"games": 0}, "empty_no_match"),
            ({"games": 0, "table": False, "state": "never"}, "empty_store_never"),
            ({"games": 0, "table": False, "state": "checking"}, "empty_store_checking"),
            ({"games": 0, "table": False, "state": "failed"}, "empty_store_failed"),
            ({"failure": {}}, "refused"),
        ]
        for table, text in cases:
            *_, html = run(("table", table), ("open", "games"), ("rest",), ("html",))
            self.assertEqual(html, "empty:" + text)
        later = ("storeChoose", {"filter": "play_later"})
        *_, html = run(("table", {"marked": 0}), ("open", "games"), ("rest",), later, ("rest",), ("html",))
        self.assertEqual(html, "empty:empty_play_later")
        *_, html = run(("table", {"marked": 0}), ("open", "games"), ("rest",), later, ("storeChoose", {"genre": "rpg"}), ("rest",), ("html",))
        self.assertEqual(html, "empty:empty_no_match")


class Numbers(unittest.TestCase):
    def test_no_number_stands_until_the_console_has_read_its_apps(self):
        loading, read = {"homebrew": 0, "table": False, "state": "loading"}, {"homebrew": 412, "table": True, "state": "current"}
        *_, before, _, _, _, after = run(
            ("table", loading), ("follow", "1"), ("open", "homebrew"), ("rest",), ("storeChoose", {"category": "utility"}), ("rest",), ("numbers",),
            ("table", read), ("follow", "2"), ("rest",), ("numbers",),
        )
        self.assertEqual(before, {"filters": [""] * 5, "category": "Utility", "foot": "<span></span>"})
        self.assertEqual(after, {"filters": ["412", "0", "0", "0", "0"], "category": "Utility · 0", "foot": "<span>count_items 412</span>"})


class Card(unittest.TestCase):
    def test_a_marked_game_is_removed_and_an_installed_one_not_added(self):
        *_, listed, _, asked, removed, _, installed = run(
            ("open", "games"), ("rest",), ("asked",), ("storePick", 2), ("acts",), ("later",), ("asked",), ("acts",), ("storePick", 1), ("acts",)
        )
        self.assertEqual(listed, [["store_remove_later", "P", False]])
        self.assertEqual(asked, ["DELETE /:api/play_later?id=G2"])
        self.assertEqual(removed, [["store_add_later", "P", False]])
        self.assertEqual(installed, [["store_add_later", "P", True]])

    def test_marks_follow_the_console(self):
        marks = run(
            ("storeMark", {"id": "1", "installed": True, "listed": True}), ("storeMark", {"id": "2", "listed": True}), ("storeMark", {"id": "3"}),
            ("storeMark", {"key": "4", "standing": "update"}), ("storeMark", {"key": "5", "standing": "absent"}),
        )
        self.assertIn("<check>", marks[0])
        self.assertIn("<later>", marks[1])
        self.assertEqual((marks[2], marks[4]), ("", ""))
        self.assertIn("<up>", marks[3])

    def test_a_game_is_never_offered_for_download(self):
        [_, _, card] = run(("open", "games"), ("rest",), ("gameCard", {"id": "0004000000126300", "name": "Skyglider Resort", "installed": False}))
        self.assertIn("fact_download=value_not_offered;", card)

    def test_only_what_the_record_tells_is_marked(self):
        app = {"key": "1", "version": "v2.4.1", "installed": "v2.4.0", "categories": [], "standing": "update"}
        tells = [("title", "title"), ("record", "record"), ("record", "title"), ("file", "record")]
        cards = run(*(("appCard", {**app, "installed_from": version, "standing_from": standing}) for version, standing in tells))
        version, standing = "detail_pair 2.4.0 release_recorded;", "fact_status=detail_pair "
        self.assertEqual([(version in card, standing in card) for card in cards], [(False, False), (True, True), (True, False), (False, True)])
        [broken] = run(("appCard", {**app, "installed_from": "record", "standing_from": "record", "state": "files_missing"}))
        self.assertEqual((version in broken, standing in broken), (True, False))

    def test_the_copy_that_tells_is_named(self):
        app = {"key": "1", "version": "v2.4.1", "categories": [], "standing": "update", "title": "0004000000123400", "file": "/a.firm"}
        cards = run(*(("appCard", {**app, "told_by": copy}) for copy in ("title", "file", None)))
        named = [("fact_title_id=" in card, "fact_file=" in card) for card in cards]
        self.assertEqual(named, [(True, False), (False, True), (False, False)])

    def test_a_plain_version_loses_its_letter(self):
        self.assertEqual(
            run(("storeVersion", "v2.4.1"), ("storeVersion", "5.0"), ("storeVersion", "vita-1"), ("storeVersion", None)), ["2.4.1", "5.0", "vita-1", ""]
        )


if __name__ == "__main__":
    unittest.main()
