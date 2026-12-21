// Remote control: the console's screens, while this tab is visible.

// An answer: its head, a flagged readout, both screens' spans.
const remoteHead = 9,
  remoteReadout = 20,
  remoteBits = { keyframe: 1, top: 2, bottom: 4, dark: 8, slowed: 16, closing: 32, readout: 64 },
  // Top, then bottom; columns kept from the bottom row up.
  remoteShapes = [
    { w: 400, h: 240 },
    { w: 320, h: 240 },
  ],
  // Both screens' width and height per scale, by layout.
  remoteReaches = { stack: [400, 480], side: [720, 240] },
  // Rounds of measuring the drawing around the screens, and how far over still fits.
  remoteFitRounds = 5,
  remoteFitSlack = 0.5,
  remoteLateMs = 5000,
  remoteRetryMs = 2000,
  remoteBusyMs = 10000,
  // A question unanswered this long is asked again.
  remoteGiveUpMs = 15000,
  // Damaged answers in a row wait, doubling, up to this.
  remoteDamagedMostMs = 30000,
  // A whole scale must fill this much of the room's scale.
  remoteWholeShare = 0.75,
  // This page among watching ones, for its life; never zero.
  remoteWatcher = 1 + Math.floor(Math.random() * 0xfffffffe),
  // The console's keys, by the keyboard's.
  remoteCodes = { KeyA: "A", KeyB: "B", KeyX: "X", KeyY: "Y", KeyL: "L", KeyR: "R", KeyQ: "ZL", KeyE: "ZR", Enter: "START", Backspace: "SELECT", ArrowUp: "UP", ArrowDown: "DOWN", ArrowLeft: "LEFT", ArrowRight: "RIGHT" },
  // With Shift: ZL, ZR and the Circle Pad, fully tilted.
  remoteShifted = { L: "ZL", R: "ZR", UP: "^UP", DOWN: "^DOWN", LEFT: "^LEFT", RIGHT: "^RIGHT" },
  // Each button's key, label and keyboard key, by where it is drawn.
  remoteShoulders = [["L"], ["ZL", "ZL", "Q"], ["ZR", "ZR", "E"], ["R"]],
  remoteDpad = [["UP", "↑"], ["DOWN", "↓"], ["LEFT", "←"], ["RIGHT", "→"]],
  remoteFoot = [["SELECT", "SELECT", "⌫"], ["START", "START", "↵"]],
  remoteFace = [["Y"], ["X"], ["B"], ["A"]],
  // A pointer on the Circle Pad, among the held keys' words.
  remotePadHeld = "^PAD",
  // The Circle Pad's knob reaches its rim at this share of its size.
  remoteKnobTravel = 28,
  remoteReach = 156,
  remoteTyping = 2,
  remoteScanning = 4,
  remoteGatherMs = 50,
  remoteAliveMs = 400,
  remoteSaidMs = 3000,
  remoteMostLines = 64,
  remoteMostBytes = 1024;
// None while another tab is shown or the page hidden.
let remote = null,
  // Each press's number, rising for the page's life.
  remoteSeq = 0;

// A screen's spans from `at`: their end, or the damage.
function remoteSpans(bytes, view, at, { w, h }, pixels, dirty) {
  if (at + 4 > bytes.length) return "short";
  const spans = view.getUint32(at, true);
  at += 4;
  for (let n = 0; n < spans; n++) {
    if (at + 4 > bytes.length) return "short";
    const x = view.getUint16(at, true),
      start = bytes[at + 2],
      length = bytes[at + 3] + 1;
    at += 4;
    if (x >= w || start + length > h) return "place";
    for (let filled = 0; filled < length; ) {
      if (at >= bytes.length) return "short";
      const control = bytes[at++],
        run = control >= 128,
        count = run ? control - 126 : control + 1,
        place = x * h + start + filled;
      if (filled + count > length) return "pixels";
      if (at + (run ? 2 : 2 * count) > bytes.length) return "short";
      if (run && pixels) pixels.fill(view.getUint16(at, true), place, place + count);
      else if (pixels) for (let k = 0; k < count; k++) pixels[place + k] = view.getUint16(at + 2 * k, true);
      at += run ? 2 : 2 * count;
      filled += count;
    }
    if (dirty) [dirty[0], dirty[1]] = [Math.min(dirty[0], x), Math.max(dirty[1], x)];
  }
  return at;
}
// Like the server's decoder: all checked first, refused changes nothing.
function remoteDecode(bytes, screens) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength),
    flags = bytes[1],
    readout = (flags & remoteBits.readout) !== 0,
    start = remoteHead + (readout ? remoteReadout : 0);
  if (bytes.length < start || bytes[0] !== 1 || bytes[2] > 2 || bytes[8] > remoteScanning) return { damage: "header" };
  if (screens.some((pixels, n) => pixels.length !== remoteShapes[n].w * remoteShapes[n].h)) return { damage: "place" };
  let at = start;
  for (const shape of remoteShapes) {
    at = remoteSpans(bytes, view, at, shape);
    if (typeof at === "string") return { damage: at };
  }
  if (at !== bytes.length) return { damage: "trailing" };
  at = start;
  // Each screen's first and last column written, or none.
  const dirty = remoteShapes.map((shape, n) => {
    const columns = [Infinity, -1];
    at = remoteSpans(bytes, view, at, shape, screens[n], columns);
    return columns[1] < 0 ? null : columns;
  });
  const is = (bit) => (flags & bit) !== 0,
    field = (n) => view.getUint32(remoteHead + 4 * n, true);
  return {
    keyframe: is(remoteBits.keyframe),
    withheld: [is(remoteBits.top), is(remoteBits.bottom)],
    dark: is(remoteBits.dark),
    slowed: is(remoteBits.slowed),
    closing: is(remoteBits.closing),
    slide: bytes[2],
    watchers: bytes[3],
    number: view.getUint32(4, true),
    consoleOnly: bytes[8],
    readout: readout ? { drawUs: field(0), compareUs: field(1), encodeUs: field(2), topBytes: field(3), bottomBytes: field(4) } : null,
    dirty,
  };
}

// Columns `from` to `to` onto the canvas, from RGB565.
function remotePaint(screen, [from, to]) {
  const { w, h } = screen.shape;
  for (let x = from; x <= to; x++)
    for (let y = 0; y < h; y++) {
      const p = screen.pixels[x * h + h - 1 - y],
        r = (p >> 11) & 31,
        g = (p >> 5) & 63,
        b = p & 31;
      screen.rgba[y * w + x] = 0xff000000 | (((b << 3) | (b >> 2)) << 16) | (((g << 2) | (g >> 4)) << 8) | (r << 3) | (r >> 2);
    }
  screen.context.putImageData(screen.image, 0, 0, from, 0, to - from + 1, h);
}
// Device pixels per console pixel, stacked or side by side.
function remoteFit() {
  const stage = $("remoteStage"),
    drawing = $("remoteConsole");
  if (!remote || !stage) return;
  const ratio = devicePixelRatio || 1,
    room = [stage.clientWidth, stage.clientHeight],
    sized = (scale) => {
      for (const screen of remote.screens) {
        screen.canvas.style.width = (screen.shape.w * scale) / ratio + "px";
        screen.canvas.style.height = (screen.shape.h * scale) / ratio + "px";
      }
    },
    // Whole numbers stay sharp, unless they waste the room.
    shown = (fits) => (fits >= 1 && Math.floor(fits) >= remoteWholeShare * fits ? Math.floor(fits) : fits),
    // The drawing grows unevenly with the screens, so each round measures it and follows its growth.
    fitted = (layout) => {
      stage.dataset.layout = layout;
      let [fits, before, best] = [1, null, 0];
      for (let round = 0; round < remoteFitRounds; round++) {
        sized(fits * ratio);
        const { width, height } = drawing.getBoundingClientRect(),
          size = [width, height],
          // Since the last round, else as the screens alone grow.
          growth = (at) => (before && before.fits !== fits ? (size[at] - before.size[at]) / (fits - before.fits) : remoteReaches[layout][at]),
          filled = (at) => (growth(at) > 0 ? fits + (room[at] - size[at]) / growth(at) : size[at] <= room[at] + remoteFitSlack ? Infinity : 0);
        if (size.every((side, at) => side <= room[at] + remoteFitSlack)) best = Math.max(best, fits);
        [before, fits] = [{ fits, size }, Math.max(0.1 / ratio, Math.min(filled(0), filled(1)))];
      }
      return { seen: best > 0, scale: shown((best || fits) * ratio) };
    },
    stacked = fitted("stack"),
    side = fitted("side"),
    // A layout seen to fit wins over one never seen to.
    isSide = side.seen !== stacked.seen ? side.seen : side.scale > stacked.scale,
    scale = Math.max(isSide ? side.scale : stacked.scale, 0.1);
  stage.dataset.layout = isSide ? "side" : "stack";
  // Below one device pixel, smoothing keeps thin lines.
  stage.classList.toggle("soft", scale < 1);
  sized(scale);
}
// The newest picture's marks, beside the heading.
function remoteMarks(r, header) {
  const marks = [
    header.slowed ? `<span class="m">${esc(T.web_remote_slowed)}</span>` : "",
    header.dark ? `<span class="m">${esc(T.control_screens_off)}</span><button class="b" data-a="lightScreens">${esc(T.web_screens_on)}</button>` : "",
    header.watchers > 1 ? `<span class="m">${esc(fill(T.web_remote_watching, count(header.watchers)))}</span>` : "",
    header.consoleOnly === remoteTyping ? `<span class="m">${esc(T.web_remote_typing)}</span>` : "",
    header.consoleOnly === remoteScanning ? `<span class="m">${esc(T.web_remote_scanning)}</span>` : "",
  ].join("");
  if (r.marks !== marks) $("remoteMarks").innerHTML = r.marks = marks;
}
// Why no picture comes, under the screens; `late` dims them.
function remoteNote(text, late = false) {
  const note = $("remoteNote");
  note.textContent = text;
  note.hidden = !text;
  $("remoteStage").classList.toggle("late", late);
}
// Takes an answer; whether to ask on.
function remoteTake(r, bytes) {
  const header = remoteDecode(
    bytes,
    r.screens.map((screen) => screen.pixels),
  );
  // A damaged answer: the next asks for both screens whole.
  if (header.damage) return (r.since = 0), r.damaged++, true;
  [r.since, r.damaged] = [header.number, 0];
  r.screens.forEach((screen, n) => {
    screen.frame.classList.toggle("held", header.withheld[n]);
    if (header.dirty[n]) remotePaint(screen, header.dirty[n]);
  });
  remoteMarks(r, header);
  remoteNote(header.closing ? T.web_remote_closed : "");
  return !header.closing;
}
async function remoteLoop(r) {
  while (remote === r) {
    r.late = setTimeout(() => remoteNote(T.web_remote_waiting, true), remoteLateMs);
    const question = (r.question = new AbortController()),
      giveUp = setTimeout(() => question.abort(), remoteGiveUpMs);
    let bytes = null,
      refused = null;
    try {
      const reply = await fetch(api + "remote/frame?since=" + r.since + "&w=" + remoteWatcher, { cache: "no-store", signal: question.signal });
      if (reply.status === 200) bytes = new Uint8Array(await reply.arrayBuffer());
      else if (reply.status !== 204) refused = failure(await reply.text(), reply.status);
    } catch {
      refused = { message: T.web_remote_waiting, late: true };
    }
    clearTimeout(giveUp);
    clearTimeout(r.late);
    if (remote !== r) return;
    if (bytes && !remoteTake(r, bytes)) return;
    if (r.damaged > 1) refused = { message: T.web_remote_waiting, late: true, wait: Math.min(remoteRetryMs * 2 ** (r.damaged - 2), remoteDamagedMostMs) };
    if (!refused) {
      if (!bytes) remoteNote("");
      continue;
    }
    remoteNote(refused.message, !!refused.late);
    await new Promise((wake) => {
      r.wake = wake;
      r.nap = setTimeout(wake, refused.wait || (refused.failure === F.remote_busy ? remoteBusyMs : remoteRetryMs));
    });
  }
}

// The console pixel under a point of a shown `rect`.
const remoteSpot = ({ left, top, width, height }, x, y, { w, h }) => [
  Math.min(w - 1, Math.max(0, Math.floor(((x - left) * w) / width))),
  Math.min(h - 1, Math.max(0, Math.floor(((y - top) * h) / height))),
];
// One line for the console; moves wait to go together.
function remoteQueue(r, words, wait = 0) {
  r.lines.push({ seq: ++remoteSeq, words, at: performance.now() });
  if (!r.sending && !r.gather) r.gather = setTimeout(() => remoteSend(r), wait);
}
// One request at a time; a lost one goes again.
async function remoteSend(r) {
  r.gather = 0;
  if (r.sending || !r.lines.length || remote !== r) return;
  const first = r.lines[0].at;
  let text = "",
    taken = 0;
  for (const { seq, words, at } of r.lines) {
    const line = `${seq} ${words} ${Math.round(at - first)}`;
    if (taken === remoteMostLines || text.length + line.length + 1 > remoteMostBytes) break;
    text += (taken++ ? "\n" : "") + line;
  }
  r.sending = true;
  let again = false;
  try {
    const reply = await fetch(api + "remote/input?w=" + remoteWatcher, { method: "POST", body: text });
    again = reply.status >= 500;
    if (reply.status >= 400) remoteSay(r, failure(await reply.text(), reply.status));
  } catch {
    again = true;
  }
  r.sending = false;
  if (!again) r.lines.splice(0, taken);
  if (remote === r && r.lines.length) r.gather = setTimeout(() => remoteSend(r), again ? remoteRetryMs : 0);
}
// Why a press was refused, for a while.
function remoteSay(r, e) {
  const said = $("remoteSaid");
  said.textContent = e.failure === F.console_only ? T.web_remote_console_only : e.failure === F.touch_held ? T.web_remote_touch_held : e.message;
  said.hidden = false;
  clearTimeout(r.said);
  r.said = setTimeout(() => (said.hidden = true), remoteSaidMs);
}
// `word` held once more (`step` 1) or once less (-1).
function remoteHold(r, word, step) {
  const held = (r.keys.get(word) || 0) + step;
  held > 0 ? r.keys.set(word, held) : r.keys.delete(word);
  if (word.startsWith("^")) return remoteStick(r);
  $("remote").querySelector(`[data-k="${word}"]`)?.classList.toggle("on", held > 0);
  if (held === 1 && step > 0) remoteQueue(r, "d " + word);
  if (held === 0) remoteQueue(r, "u " + word);
}
// The Circle Pad's tilt: a pointer's drag, else Shift and the arrows.
function remoteStick(r, wait = 0) {
  const tilt = (one, other) => remoteReach * (r.keys.has(one) - r.keys.has(other)),
    [x, y] = r.drag ? r.drag.tilt : [tilt("^RIGHT", "^LEFT"), tilt("^UP", "^DOWN")],
    stick = x + " " + y,
    knob = $("remotePad"),
    travel = (tilt) => (tilt * remoteKnobTravel) / remoteReach + "%";
  if (stick === r.stick) return;
  remoteQueue(r, "c " + (r.stick = stick), wait);
  if (!knob) return;
  knob.style.transform = `translate(${travel(x)}, ${travel(-y)})`;
  knob.classList.toggle("on", stick !== "0 0");
}
// A drag from where the pad was pressed, as far as its rim.
function remoteDrag(r, e) {
  const { x, y, radius } = r.drag,
    [right, up] = [(e.clientX - x) / radius, (y - e.clientY) / radius],
    far = Math.max(1, Math.hypot(right, up));
  r.drag.tilt = [right, up].map((share) => Math.round((remoteReach * share) / far));
  remoteStick(r, remoteGatherMs);
}
function remoteTouch(r, e, wait) {
  const bottom = r.screens[1],
    spot = remoteSpot(bottom.canvas.getBoundingClientRect(), e.clientX, e.clientY, bottom.shape).join(" ");
  if (spot !== r.spot) remoteQueue(r, "t " + (r.spot = spot), wait);
}
// Lets go of keys, the finger and the Circle Pad.
function remoteLetGo(r) {
  r.drag = null;
  for (const word of [...r.keys.keys()]) remoteHold(r, word, -r.keys.get(word));
  remoteStick(r);
  if (r.spot) remoteQueue(r, "l");
  [r.spot, r.codes, r.pointers] = [null, new Map(), new Map()];
}
// Buttons, the Circle Pad and the bottom screen, by finger or mouse.
function remotePointer(e) {
  const r = remote,
    held = r && r.pointers.get(e.pointerId);
  if (!r) return;
  if (e.type === "pointerdown") {
    const word = e.target.closest("[data-k]")?.dataset.k,
      pad = !word && e.target.closest("[data-pad]");
    if (held !== undefined || e.button > 0) return;
    if (word) remoteHold(r, word, 1);
    else if (pad && !r.drag) r.drag = { x: e.clientX, y: e.clientY, radius: pad.getBoundingClientRect().width / 2, tilt: [0, 0] };
    else if (pad || e.target !== r.screens[1].canvas || r.spot) return;
    else remoteTouch(r, e, 0);
    r.pointers.set(e.pointerId, word || (pad ? remotePadHeld : ""));
    e.target.setPointerCapture(e.pointerId);
    e.preventDefault();
  } else if (e.type === "pointermove") {
    if (held === "") remoteTouch(r, e, remoteGatherMs);
    else if (held === remotePadHeld) remoteDrag(r, e);
  } else if (held !== undefined) {
    r.pointers.delete(e.pointerId);
    if (held === remotePadHeld) return (r.drag = null), remoteStick(r);
    if (held) return remoteHold(r, held, -1);
    r.spot = null;
    remoteQueue(r, "l");
  }
}
// The keyboard on this tab; Escape lets go of all.
function remoteKey(e) {
  const r = remote,
    plain = remoteCodes[e.code],
    held = r && r.codes.get(e.code);
  if (!r || e.altKey || e.ctrlKey || e.metaKey || $("dlg").open || !$("menu").hidden || e.target.closest("input, select, textarea")) return;
  if (e.type === "keydown" && keyNames[e.key] === "⎋") return remoteLetGo(r);
  if (!plain) return;
  e.preventDefault();
  if (e.type === "keyup") return held && (r.codes.delete(e.code), remoteHold(r, held, -1));
  if (held || e.repeat) return;
  const word = (e.shiftKey && remoteShifted[plain]) || plain;
  r.codes.set(e.code, word);
  remoteHold(r, word, 1);
}
// While anything is held, the console hears the page still.
function remoteAlive(r) {
  r.alive = setTimeout(() => {
    if (r.keys.size || r.spot) remoteQueue(r, "k");
    remoteAlive(r);
  }, remoteAliveMs);
}

// The tab's part of the page, made when shown.
function remoteStart() {
  if (remote) return;
  const keys = (list) => list.map(([word, label = word, key]) => `<button class="b" data-k="${word}">${esc(label)}${key ? `<kbd>${key}</kbd>` : ""}</button>`).join(""),
    [select, start] = remoteFoot.map((button) => keys([button]));
  // The halves, the hinge, the D-pad's middle and HOME's place are drawn only.
  $("remote").innerHTML =
    `<div class="tb"><h2>${esc(T.web_remote_control)}</h2><span class="gap"></span><span class="rk" id="remoteMarks"></span></div>` +
    `<div class="rv" id="remoteStage"><div class="rc" id="remoteConsole"><i class="ru"></i><i class="rh"></i><i class="rl"></i>${keys(remoteShoulders)}` +
    `<button class="rp" data-pad aria-label="${esc(T.pad_circle)}"><i id="remotePad"></i></button><span class="rd">${keys(remoteDpad)}<i></i></span>` +
    `<span class="rs">${select}<i></i>${start}</span><span class="ra">${keys(remoteFace)}</span></div></div>` +
    `<p class="rn m" id="remoteNote" hidden></p><p class="rn" id="remoteSaid" hidden></p>`;
  const screens = remoteShapes.map((shape, n) => {
    const frame = document.createElement("div"),
      canvas = document.createElement("canvas"),
      context = canvas.getContext("2d"),
      image = context.createImageData(shape.w, shape.h);
    frame.className = n ? "rf rt" : "rf";
    frame.innerHTML = `<div class="rw">${icon("lock")}<span>${esc(T.web_remote_withheld)}</span></div>`;
    [canvas.width, canvas.height] = [shape.w, shape.h];
    frame.prepend(canvas);
    // Why a press was refused shows over the bottom screen.
    if (n) frame.append($("remoteSaid"));
    $("remoteConsole").append(frame);
    return { shape, frame, canvas, context, image, rgba: new Uint32Array(image.data.buffer), pixels: new Uint16Array(shape.w * shape.h) };
  });
  remote = { since: 0, damaged: 0, screens, marks: "", question: null, late: 0, nap: 0, wake: null, sized: new ResizeObserver(remoteFit) };
  // Presses: lines unsent, what is held and by what.
  Object.assign(remote, { lines: [], sending: false, gather: 0, said: 0, alive: 0, keys: new Map(), codes: new Map(), pointers: new Map(), spot: null, stick: "0 0", drag: null });
  remote.sized.observe($("remoteStage"));
  remoteLoop(remote);
  remoteAlive(remote);
}
// Tells the console this page left, and lets pictures go.
function remoteStop() {
  const r = remote;
  if (!r) return;
  remote = null;
  if (r.question) r.question.abort();
  r.sized.disconnect();
  clearTimeout(r.late);
  clearTimeout(r.nap);
  [r.gather, r.said, r.alive].forEach(clearTimeout);
  if (r.wake) r.wake();
  // Leaving lets go of all this page held.
  fetch(api + "remote/frame?w=" + remoteWatcher, { method: "DELETE", keepalive: true }).catch(() => {});
  $("remote").replaceChildren();
}
const remoteFollow = () => (S.v === "remote" && document.visibilityState === "visible" ? remoteStart() : remoteStop());
document.addEventListener("visibilitychange", remoteFollow);
addEventListener("pagehide", remoteStop);
addEventListener("pageshow", remoteFollow);
addEventListener("blur", () => remote && remoteLetGo(remote));
for (const type of ["pointerdown", "pointermove", "pointerup", "pointercancel"]) $("remote").addEventListener(type, remotePointer);
document.addEventListener("keydown", remoteKey);
document.addEventListener("keyup", remoteKey);
clicks.lightScreens = () => screensTo(true);
