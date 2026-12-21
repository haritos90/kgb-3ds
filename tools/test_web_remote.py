"""Tests the Remote control tab's script, server/web/index/remote.js, under node.

The answers come from tools/fixtures/remote-answers.bin, which a server test writes from the store: each record is
the Rust decoder's verdict, the answer's length and bytes, then the SHA-256 of both screens after it.

Run: python3 -I -m unittest discover -s tools -p "test_*.py"
"""
import json
import os
import struct
import subprocess
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
PART = os.path.join(HERE, "..", "server", "web", "index", "remote.js")
FIXTURE = os.path.join(HERE, "fixtures", "remote-answers.bin")
VERDICTS = ["", "header", "short", "place", "pixels", "trailing"]
TEXTS = {
    key: key
    for key in [
        "web_remote_control",
        "web_remote_withheld",
        "web_remote_slowed",
        "web_remote_waiting",
        "web_remote_closed",
        "web_remote_watching",
        "control_screens_off",
        "web_screens_on",
        "web_remote_typing",
        "web_remote_scanning",
        "web_remote_console_only",
        "web_remote_touch_held",
    ]
}
# A stand-in page: its elements, requests and a stepped clock.
DRIVER = r"""
const vm = require("node:vm");
const fs = require("node:fs");
const crypto = require("node:crypto");
const [part, texts, answers, steps] = process.argv.slice(1).map((arg, at) => (at ? JSON.parse(arg) : arg));
let now = 0, timers = [], timerId = 0, created = [], pending = 0;
const asked = [], replies = [], posted = [], elements = {}, listeners = {}, inner = ["remoteStage", "remoteMarks", "remoteNote", "remoteConsole", "remotePad", "remoteSaid"];
let rect = { left: 0, top: 0, width: 640, height: 480 };
// Around the screens, by layout: width, height, the controls' column beside the bottom screen, and whether it fills the width.
let around = { stack: [24, 36, 0], side: [36, 24, 0] };
const controls = {};
// The drawing's box: its screens laid out, and what is around them.
function drawn() {
  const [top, bottom] = page("remote.screens").map(({ canvas }) => [parseFloat(canvas.style.width), parseFloat(canvas.style.height)]),
    layout = elements.remoteStage.dataset.layout,
    [w, h, column, filling] = around[layout],
    tall = Math.max(bottom[1], column),
    room = elements.remoteStage.clientWidth,
    // Rows wrap: the screens stay side by side only while both fit across.
    beside = layout === "side" && !(filling && top[0] + bottom[0] + w > room),
    [wide, high] = beside ? [top[0] + bottom[0] + w, Math.max(top[1], tall) + h] : [Math.max(top[0], bottom[0]) + w, top[1] + tall + h];
  // Rows take the stage's width, give or take a fraction.
  return [filling ? room + 0.25 : wide, high];
}
// A drawn control: whether it looks held.
function control() {
  const held = { on: false };
  return Object.assign(held, { classList: { toggle: (name, on) => (held[name] = on) } });
}
function element(id) {
  const set = new Set();
  return { id, html: "", textContent: "", hidden: false, children: [], dataset: {}, style: { setProperty(name, value) { this[name] = String(value); } }, clientWidth: 1236, clientHeight: 830, on: {},
    getBoundingClientRect() { const [width, height] = drawn(); return { width, height }; },
    querySelector: (selector) => { const word = (selector.match(/data-k="(.*)"/) || [])[1]; return word ? (controls[word] ||= control()) : null; },
    addEventListener(type, fn) { this.on[type] = fn; },
    classList: { toggle: (name, on) => (on ? set.add(name) : set.delete(name)), contains: (name) => set.has(name) },
    set innerHTML(html) { this.html = html; if (id === "remote") for (const kid of inner) if (html.includes(`id="${kid}"`)) elements[kid] = element(kid); },
    get innerHTML() { return this.html; },
    append(...kids) { this.children.push(...kids); },
    prepend(...kids) { this.children.unshift(...kids); },
    replaceChildren() { this.children = []; this.html = ""; if (id === "remote") for (const kid of inner) delete elements[kid]; } };
}
elements.remote = element("remote");
elements.dlg = { open: false };
elements.menu = { hidden: true };
function reply(url, options) {
  asked.push({ method: options.method || "GET", url, keepalive: !!options.keepalive, body: options.body });
  if (options.method === "DELETE") return Promise.resolve({ status: 204 });
  if (options.method === "POST") {
    const next = posted.shift() || { status: 204 };
    return new Promise((done, fail) => context.setTimeout(() => (next.lost ? fail(new Error("lost")) : done({ status: next.status, text: async () => next.text || "" })), next.after || 0));
  }
  const next = replies.shift() || { status: 204, after: 2000 };
  pending++;
  let open = true;
  const close = () => open && !(open = false) && pending--;
  return new Promise((done, fail) => {
    options.signal.addEventListener("abort", () => close() && fail(new Error("aborted")));
    if (next.never) return;
    context.setTimeout(() => close() && done({
      status: next.status,
      arrayBuffer: async () => Uint8Array.from(Buffer.from(answers[next.answer], "hex")).buffer,
      text: async () => next.text || "",
    }), next.after || 0);
  });
}
const context = {
  T: texts, F: { remote_busy: ["busy"], console_only: ["only"], touch_held: ["held"] }, S: { v: "files" }, api: "/:api/", devicePixelRatio: 2,
  performance: { now: () => now }, keyNames: { Escape: "⎋" },
  $: (id) => elements[id] || null,
  esc: String, icon: (id) => id, count: String, fill: (text, ...values) => text + " " + values.join(" "),
  failure: (text, status) => ({ message: "failed " + status, failure: Object.keys(context.F).filter((code) => text.includes(code)).map((code) => context.F[code])[0] || null }),
  clicks: {}, screensTo: () => {},
  fetch: reply, AbortController,
  setTimeout: (fn, ms = 0) => (timers.push({ id: ++timerId, at: now + ms, fn }), timerId),
  clearTimeout: (id) => (timers = timers.filter((timer) => timer.id !== id)),
  addEventListener: (type, fn) => (listeners[type] = fn),
  ResizeObserver: class { constructor(fn) { this.fn = fn; } observe() { this.fn(); } disconnect() {} },
  document: {
    visibilityState: "visible",
    addEventListener: (type, fn) => (listeners[type] = fn),
    createElement(tag) {
      created.push(tag);
      return { tag, style: {}, classList: { toggle() {} }, innerHTML: "", prepend() {}, append() {}, closest: () => null, setPointerCapture() {}, getBoundingClientRect: () => rect,
        getContext: () => ({ createImageData: (w, h) => ({ data: new Uint8ClampedArray(w * h * 4) }), putImageData() {} }) };
    },
  },
};
vm.createContext(context);
vm.runInContext(fs.readFileSync(part, "utf8"), context);
const page = (code) => vm.runInContext(code, context);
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
const digest = (pixels) => crypto.createHash("sha256").update(Buffer.from(pixels.buffer)).digest("hex");
(async () => {
  const out = [];
  for (const [step, value] of steps) {
    if (step === "decode") {
      const screens = page("remoteShapes.map(({ w, h }) => new Uint16Array(w * h))");
      for (const hex of answers) {
        const header = page("remoteDecode")(Uint8Array.from(Buffer.from(hex, "hex")), screens);
        out.push({ header, top: digest(screens[0]), bottom: digest(screens[1]) });
      }
    } else if (step === "paint") {
      const [w, h, pixels] = value, image = { data: new Uint8ClampedArray(w * h * 4) };
      const screen = { shape: { w, h }, pixels: Uint16Array.from(pixels), image, rgba: new Uint32Array(image.data.buffer), context: { putImageData() {} } };
      page("remotePaint")(screen, [0, w - 1]);
      out.push([...image.data]);
    } else if (step === "show") {
      context.S.v = value;
      page("remoteFollow()");
      await settle();
    } else if (step === "visibility") {
      context.document.visibilityState = value;
      listeners.visibilitychange();
      await settle();
    } else if (step === "pagehide") {
      listeners.pagehide();
      await settle();
    } else if (step === "fit") {
      const stage = elements.remoteStage;
      [stage.clientWidth, stage.clientHeight, context.devicePixelRatio] = value;
      if (value[3]) around = value[3];
      page("remoteFit()");
      out.push({ layout: stage.dataset.layout, width: page("remote.screens[0].canvas.style.width"), soft: stage.classList.contains("soft") });
    } else if (step === "spots") {
      out.push(value.map(([box, x, y]) => page("remoteSpot")(box, x, y, page("remoteShapes[1]"))));
    } else if (step === "key") {
      const [type, code, shiftKey = false, repeat = false] = value;
      const key = code === "Escape" ? "Escape" : code;
      listeners[type]({ type, code, key, shiftKey, repeat, altKey: false, ctrlKey: false, metaKey: false, target: { closest: () => null }, preventDefault() {} });
    } else if (step === "point") {
      const [type, on, pointerId, clientX, clientY] = value;
      const canvas = (n) => page(`remote && remote.screens[${n}].canvas`),
        pad = { getBoundingClientRect: () => rect },
        target =
          on === "bottom" ? canvas(1)
          : on === "top" ? canvas(0)
          : on === "pad" ? { closest: (sel) => (sel === "[data-pad]" ? pad : null), setPointerCapture() {} }
          : { closest: (sel) => (sel === "[data-k]" ? { dataset: { k: on } } : null), setPointerCapture() {} };
      elements.remote.on[type]({ type, pointerId, button: 0, clientX, clientY, target, preventDefault() {} });
    } else if (step === "rect") rect = value;
    else if (step === "blur") listeners.blur();
    else if (step === "posted") posted.push(value);
    else if (step === "marks") {
      page("remoteMarks")(page("remote"), value);
      out.push(elements.remoteMarks.innerHTML);
    } else if (step === "html") out.push(elements.remote.html);
    else if (step === "reply") replies.push(value);
    else if (step === "advance") await advance(value);
    else if (step === "snap") {
      const note = elements.remoteNote, stage = elements.remoteStage;
      const said = elements.remoteSaid;
      out.push({ asked: asked.splice(0), created: created.splice(0), watching: page("remote !== null"), since: page("remote && remote.since"), said: said && !said.hidden ? said.textContent : "",
        note: note && !note.hidden ? note.textContent : "", late: !!stage && stage.classList.contains("late"), stage: !!stage, pending,
        held: Object.keys(controls).filter((word) => controls[word].on), knob: elements.remotePad ? elements.remotePad.style.transform : null });
    }
  }
  console.log(JSON.stringify(out));
})();
"""


def records():
    """The fixture's records: (verdict, answer, top digest, bottom digest)."""
    with open(FIXTURE, "rb") as file:
        data = file.read()
    found, at = [], 0
    while at < len(data):
        verdict, length = struct.unpack_from("<BI", data, at)
        at += 5
        answer = data[at : at + length]
        at += length
        found.append((VERDICTS[verdict], answer, data[at : at + 32].hex(), data[at + 32 : at + 64].hex()))
        at += 64
    return found


def run(steps, answers=()):
    done = subprocess.run(
        ["node", "-e", DRIVER, PART, json.dumps(TEXTS), json.dumps([answer.hex() for answer in answers]), json.dumps(steps)],
        capture_output=True,
        text=True,
        check=True,
        timeout=60,
    )
    return json.loads(done.stdout)


def gets(snap):
    return [request["url"] for request in snap["asked"] if request["method"] == "GET"]


def leaves(snap):
    return [request for request in snap["asked"] if request["method"] == "DELETE"]


class WebRemoteDecoder(unittest.TestCase):
    def test_every_answer_reads_as_the_rust_decoder_read_it(self):
        fixture = records()
        got = run([("decode", None)], [answer for _, answer, _, _ in fixture])
        self.assertEqual(len(got), len(fixture))
        self.assertEqual({verdict for verdict, _, _, _ in fixture}, set(VERDICTS))
        for n, ((verdict, _, top, bottom), read) in enumerate(zip(fixture, got)):
            self.assertEqual(read["header"].get("damage", ""), verdict, f"answer {n}")
            self.assertEqual((read["top"], read["bottom"]), (top, bottom), f"answer {n}")

    def test_a_heads_fields_are_read_as_written(self):
        fixture = [answer for verdict, answer, _, _ in records() if not verdict]
        for answer, read in zip(fixture, run([("decode", None)], fixture)):
            header = read["header"]
            flags, slide, watchers, number, console_only = struct.unpack_from("<xBBBIB", answer)
            bits = [bool(flags & bit) for bit in (1, 2, 4, 8, 16, 32)]
            self.assertEqual(
                [header["keyframe"], *header["withheld"], header["dark"], header["slowed"], header["closing"]], bits
            )
            self.assertEqual((header["slide"], header["watchers"], header["number"]), (slide, watchers, number))
            self.assertEqual(header["consoleOnly"], console_only)
            readout = list(struct.unpack_from("<5I", answer, 9)) if flags & 64 else None
            self.assertEqual(readout and list(header["readout"].values()), readout)
        marked = [read["header"] for read in run([("decode", None)], fixture) if read["header"]["readout"]]
        self.assertEqual(len(marked), 1, "the fixture holds one answer with every mark")
        self.assertTrue(marked[0]["dark"] and marked[0]["slowed"] and marked[0]["closing"])

    def test_a_keyframe_paints_every_column_and_a_withheld_screen_none(self):
        fixture = [answer for verdict, answer, _, _ in records() if not verdict]
        dirty = [read["header"]["dirty"] for read in run([("decode", None)], fixture)]
        self.assertEqual(dirty[0], [[0, 399], [0, 319]])
        withheld = [read["header"] for read in run([("decode", None)], fixture) if read["header"]["withheld"][0]]
        self.assertEqual([header["dirty"][0] for header in withheld], [None])

    def test_pixels_paint_upright_in_full_colour(self):
        # Columns kept bottom up: red over green, blue over white.
        got = run([("paint", [2, 2, [0x07E0, 0xF800, 0xFFFF, 0x001F]])])[0]
        rows = [got[at : at + 4] for at in range(0, len(got), 4)]
        self.assertEqual(rows, [[255, 0, 0, 255], [0, 0, 255, 255], [0, 255, 0, 255], [255, 255, 255, 255]])


class WebRemoteScale(unittest.TestCase):
    def test_whole_device_pixels_unless_they_waste_the_room(self):
        sizes = [(1236, 830, 2), (1236, 830, 1), (390, 700, 2), (390, 700, 3), (390, 700, 1), (844, 290, 2)]
        got = run([("show", "remote"), *[("fit", size) for size in sizes]])
        self.assertEqual(
            [(fit["layout"], fit["width"], fit["soft"]) for fit in got],
            [
                ("stack", "600px", False),
                ("side", "666.6666666666666px", False),
                ("stack", "366px", False),
                ("stack", "366px", False),
                ("stack", "366px", True),
                ("side", "400px", False),
            ],
        )

    def test_the_drawing_around_the_screens_is_measured_until_it_settles(self):
        desk = {"stack": [330, 170, 240], "side": [380, 110, 240]}
        # Sideways, the controls beside the bottom screen are taller than it.
        sideways = {"stack": [306, 160, 236], "side": [306, 16, 236]}
        got = run([("show", "remote"), ("fit", [1236, 786, 2, desk]), ("fit", [1400, 500, 2, desk]), ("fit", [844, 260, 3, sideways])])
        self.assertEqual(
            [(fit["layout"], fit["width"], fit["soft"]) for fit in got],
            [("stack", "400px", False), ("side", "566.6666666666667px", False), ("side", "266.6666666666667px", False)],
        )

    def test_rows_that_take_the_width_are_fitted_by_their_height(self):
        rows = {"stack": [0, 84, 0, True], "side": [6, 84, 0, True]}
        got = run([("show", "remote"), ("fit", [667, 250, 3, rows])])
        self.assertEqual([(fit["layout"], fit["width"]) for fit in got], [("side", "266.6666666666667px")])


class WebRemoteAsking(unittest.TestCase):
    def setUp(self):
        self.keyframe = next(answer for verdict, answer, _, _ in records() if not verdict)

    def test_pictures_are_asked_only_while_the_tab_is_shown_and_visible(self):
        steps = [("show", "files"), ("advance", 30_000), ("snap", None)]
        steps += [("reply", {"status": 200, "answer": 0, "after": 50}), ("show", "remote"), ("advance", 5_000), ("snap", None)]
        steps += [("show", "files"), ("snap", None), ("advance", 30_000), ("snap", None)]
        steps += [("show", "remote"), ("advance", 1_000), ("visibility", "hidden"), ("snap", None)]
        steps += [("advance", 30_000), ("snap", None), ("visibility", "visible"), ("advance", 1_000), ("snap", None)]
        steps += [("pagehide", None), ("snap", None), ("advance", 30_000), ("snap", None)]
        files, shown, left, after, hidden, still, back, closed, gone = run(steps, [self.keyframe])
        self.assertEqual((files["asked"], files["created"], files["watching"]), ([], [], False))
        self.assertEqual(shown["created"], ["div", "canvas", "div", "canvas"])
        self.assertTrue(shown["watching"] and shown["since"] == 1 and len(gets(shown)) >= 2)
        self.assertIn("since=0&", gets(shown)[0])
        self.assertTrue(all("since=1&" in url for url in gets(shown)[1:]))
        for leaving in (left, hidden, closed):
            self.assertEqual(len(leaves(leaving)), 1)
            self.assertTrue(leaves(leaving)[0]["keepalive"] and not leaving["watching"] and not leaving["stage"])
            self.assertEqual(leaving["pending"], 0, "the question waiting is ended")
        for quiet in (after, still, gone):
            self.assertEqual((quiet["asked"], quiet["created"]), ([], []))
        self.assertTrue(back["watching"] and gets(back) and gets(back)[0].startswith("/:api/remote/frame?since=0&w="))

    def test_the_same_tab_shown_again_starts_nothing_twice(self):
        got = run([("show", "remote"), ("show", "remote"), ("advance", 100), ("snap", None)])[0]
        self.assertEqual((len(got["created"]), len(gets(got))), (4, 1))

    def test_a_busy_console_is_asked_again_after_ten_seconds(self):
        busy = {"status": 503, "text": '{"code":"remote_busy"}'}
        steps = [("reply", busy), ("show", "remote"), ("advance", 9_900), ("snap", None), ("advance", 200), ("snap", None)]
        waiting, again = run(steps)
        self.assertEqual((len(gets(waiting)), waiting["note"]), (1, "failed 503"))
        self.assertEqual(len(gets(again)), 1)

    def test_no_answer_for_five_seconds_dims_the_screens(self):
        steps = [("reply", {"never": True}), ("show", "remote"), ("advance", 4_900), ("snap", None)]
        steps += [("advance", 200), ("snap", None)]
        early, late = run(steps)
        self.assertEqual((early["note"], early["late"]), ("", False))
        self.assertEqual((late["note"], late["late"]), ("web_remote_waiting", True))

    def test_a_damaged_answer_asks_for_both_screens_whole(self):
        damaged = self.keyframe[:-1]
        steps = [("reply", {"status": 200, "answer": 0}), ("reply", {"status": 200, "answer": 1})]
        steps += [("show", "remote"), ("advance", 100), ("snap", None)]
        got = run(steps, [self.keyframe, damaged])[0]
        self.assertEqual([url.split("&")[0] for url in gets(got)], ["/:api/remote/frame?since=0", "/:api/remote/frame?since=1", "/:api/remote/frame?since=0"])

    def test_a_question_that_never_ends_is_given_up_and_asked_again(self):
        # The console slept or Wi-Fi dropped: no answer, no close.
        steps = [("reply", {"never": True}) for _ in range(10)]
        steps += [("show", "remote"), ("advance", 14_900), ("snap", None), ("advance", 2_200), ("snap", None)]
        steps += [("advance", 102_900), ("snap", None)]
        first, again, later = run(steps)
        self.assertEqual((len(gets(first)), first["pending"], first["note"]), (1, 1, "web_remote_waiting"))
        self.assertEqual((len(gets(again)), again["pending"]), (1, 1), "given up at 15 s, asked again 2 s later")
        self.assertEqual((len(gets(later)), later["note"], later["late"]), (6, "web_remote_waiting", True))

    def test_damaged_answers_in_a_row_wait_two_seconds_doubling_to_thirty(self):
        # Besides the console's pace, the page pauses on its own.
        damaged = self.keyframe[:-1]
        steps = [("reply", {"status": 200, "answer": 0, "after": 100}) for _ in range(40)]
        steps += [("show", "remote"), ("advance", 1_000), ("snap", None), ("advance", 60_000), ("snap", None)]
        first, later = run(steps, [damaged])
        self.assertEqual((len(gets(first)), first["note"], first["late"]), (2, "web_remote_waiting", True))
        # Waits of 2, 4, 8, 16, then 30 s.
        self.assertEqual(len(gets(later)), 5)
        self.assertTrue(all("since=0&" in url for url in gets(first) + gets(later)))

    def test_a_good_answer_ends_the_waiting_for_damage(self):
        damaged = self.keyframe[:-1]
        steps = [("reply", {"status": 200, "answer": 0, "after": 100}) for _ in range(2)]
        steps += [("reply", {"status": 200, "answer": 1, "after": 100}), ("reply", {"status": 200, "answer": 0, "after": 100})]
        steps += [("show", "remote"), ("advance", 2_500), ("snap", None)]
        got = run(steps, [damaged, self.keyframe])[0]
        # After a keyframe, one damaged answer asks again at once.
        self.assertEqual(len(gets(got)), 5)

    def test_a_closing_console_ends_the_asking(self):
        closing = bytearray(self.keyframe)
        closing[1] |= 32
        steps = [("reply", {"status": 200, "answer": 0}), ("show", "remote"), ("advance", 30_000), ("snap", None)]
        got = run(steps, [bytes(closing)])[0]
        self.assertEqual((len(gets(got)), got["note"], got["watching"]), (1, "web_remote_closed", True))


if __name__ == "__main__":
    unittest.main()
