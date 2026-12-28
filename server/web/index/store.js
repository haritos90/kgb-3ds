// The Store: Homebrew and Games, read from the console in windows.
const storeWindow = 50,
  storeMostWindows = 4,
  // Rows asked for around those in view.
  storeAhead = 8,
  storeTypingMs = 300,
  storeScrollMs = 16,
  storeRegions = ["USA", "EUR", "JPN"],
  storeKey = "store",
  storeFilters = {
    homebrew: [["all", T.chip_all], ["installed", T.chip_installed], ["updates", T.chip_updates], ["new", T.chip_new], ["essentials", T.chip_essentials]],
    games: [["all", T.chip_all], ["installed", T.chip_installed], ["not_installed", T.chip_not_installed], ["play_later", T.chip_play_later]],
  },
  // Each list's orders; Play later has its own.
  storeOrders = {
    homebrew: [["stars", T.view_key_stars], ["name", T.view_key_name], ["newest", T.view_key_newest]],
    games: [["name", T.view_key_name], ["publisher", T.view_key_publisher], ["released", T.view_key_released]],
    later: [["added", T.view_key_added], ["name", T.view_key_name], ["publisher", T.view_key_publisher], ["released", T.view_key_released]],
  };

// The first and last window that the rows in view need.
function storeNeeds(top, height, rowPx, matched) {
  const last = Math.max(0, matched - 1),
    row = (px) => Math.min(last, Math.max(0, Math.floor(px / rowPx))),
    from = Math.max(0, row(top) - storeAhead),
    to = Math.min(last, row(top + Math.max(1, height) - 1) + storeAhead);
  return [Math.floor(from / storeWindow), Math.floor(to / storeWindow)];
}
// The windows to keep: those needed, then the nearest to them.
function storeKeeps(loaded, [first, last]) {
  const far = (n) => Math.max(first - n, n - last, 0);
  return [...loaded].sort((a, b) => far(a) - far(b)).slice(0, Math.max(storeMostWindows, last - first + 1));
}
// Rows drawn from those windows, and the rows left out around them.
function storeDrawn([first, last], matched) {
  const from = Math.min(matched, first * storeWindow),
    to = Math.min(matched, (last + 1) * storeWindow);
  return { from, to, above: from, below: matched - to };
}

const isStoreView = (v = S.v) => v === "homebrew" || v === "store";
const storeSection = (v = S.v) => (v === "homebrew" ? "homebrew" : "games");
const storePlaces = {
  homebrew: { filter: "all", category: "" },
  games: { filter: "all", kind: "", genre: "", copies: "one", region: "console" },
};
S.q.homebrew = S.q.games = "";
Object.assign(S.sort, { homebrew: ["stars", -1], games: ["name", 1], later: ["added", -1] });
// The choices as this browser kept them; unknown ones start anew.
function storeRecall() {
  const kept = keptViews(storeKey),
    { homebrew, games } = storePlaces;
  for (const list of ["homebrew", "games"]) storePlaces[list].filter = keptOne(kept[list]?.filter, storeFilters[list].map(([key]) => key), "all");
  homebrew.category = String(kept.homebrew?.category || "");
  games.kind = keptOne(kept.games?.kind, Object.keys(storeKinds), "");
  games.genre = keptOne(kept.games?.genre, Object.keys(genreNames), "");
  games.copies = keptOne(kept.copies, ["all"], "one");
  games.region = keptOne(kept.region, storeRegions, "console");
  for (const list of Object.keys(storeOrders)) S.sort[list] = keptSort(kept.sort?.[list], storeOrders[list].map(([key]) => key), S.sort[list]);
}
function storeKeep() {
  const { copies, region, ...games } = storePlaces.games,
    sort = { homebrew: S.sort.homebrew, games: S.sort.games, later: S.sort.later },
    choices = ({ filter, category, kind, genre }) => ({ filter, category, kind, genre });
  keepIn(storeKey, { copies, region, homebrew: choices(storePlaces.homebrew), games: choices(games), sort });
}
let storeTurn = null,
  // Measured once rows are drawn.
  storeRowPx = 28,
  storeTyping = 0,
  storeScrolling = 0;

const storePlace = () => storePlaces[storeSection()];
const storeOrder = () => (storeSection() === "games" && storePlace().filter === "play_later" ? "later" : storeSection());
const storeRow = (list, n) => list.windows.get(Math.floor(n / storeWindow))?.[n % storeWindow];
const storeId = (row) => row && (row.id || row.key);
const isSameRow = (a, b) => storeId(a) === storeId(b);
// The row the pane shows; phones always show the cursor's.
const storePicked = () => {
  const list = storePlace().shown;
  return (list && (list.picked || narrow.matches) && list.row) || null;
};
// What the choices ask for, without the place of a window.
function storeQuery() {
  const section = storeSection(),
    { filter, category, kind, genre, copies, region } = storePlace(),
    [sort, d] = S.sort[storeOrder()],
    asked = { filter, category, kind, genre, copies, region: copies === "one" ? region : "", sort, desc: d < 0 ? 1 : 0, q: S.q[section].trim() };
  return "store/" + section + "?" + Object.keys(asked).filter((key) => asked[key] !== "" && asked[key] != null).map((key) => key + "=" + encodeURIComponent(asked[key])).join("&");
}

// Starts the list over; the rows shown stay until its answer.
function storeRenew() {
  const place = storePlace(),
    query = storeQuery();
  clearTimeout(storeTyping);
  for (const list of [place.shown, place.next]) list?.ask?.abort();
  place.next = { query, order: storeOrder(), windows: new Map(), matched: Infinity, answer: null, ask: null, at: 0, row: null, picked: false, keeps: place.shown?.query === query };
  place.stale = false;
  place.failed = "";
  storeAsk();
}
// The windows a list needs where it is, or will be, scrolled.
const storeNeeded = (place, list) => storeNeeds(list === place.next && !list.keeps ? 0 : place.top || 0, $("list").clientHeight, storeRowPx, list.matched);
// One request at a time: the next window the visible rows lack.
async function storeAsk() {
  const section = storeSection(),
    place = storePlaces[section],
    list = place.next || place.shown;
  if (!isStoreView() || !list || list.ask || place.failed) return;
  const [first, last] = storeNeeded(place, list);
  let missing = first;
  while (missing <= last && list.windows.has(missing)) missing++;
  if (missing > last) return place.next ? storeTurnTo(place) : undefined;
  const ask = (list.ask = new AbortController()),
    isGone = () => ask.signal.aborted || (list !== place.next && list !== place.shown);
  try {
    const answer = await request(api + list.query + "&first=" + missing * storeWindow + "&count=" + storeWindow, { signal: ask.signal });
    if (isGone()) return;
    storeTake(place, list, missing, answer);
    place.told = place.renewed = false;
  } catch (e) {
    if (isGone()) return;
    storeFailed(section, list, e);
  } finally {
    if (list.ask === ask) list.ask = null;
  }
  if (!isStoreView() || storeSection() !== section) return;
  if (list === place.shown) storeRows();
  storeAsk();
}
function storeTake(place, list, n, { apps, games, ...answer }) {
  list.answer = answer;
  list.matched = answer.matched;
  list.windows.set(n, apps || games);
  const keeps = storeKeeps(list.windows.keys(), storeNeeded(place, list));
  for (const kept of [...list.windows.keys()]) if (!keeps.includes(kept)) list.windows.delete(kept);
  list.at = Math.min(list.at, Math.max(0, list.matched - 1));
  const row = storeRow(list, list.at);
  if (!row || row === list.row) return;
  // Another game in its place is not the one picked.
  if (list.row && !isSameRow(row, list.row)) list.picked = false;
  list.row = row;
  if (list === place.shown) renderPane();
}
// The new list takes the old one's place, and its cursor.
function storeTurnTo(place) {
  const { shown, next: list } = place;
  if (list.keeps) {
    let at = Math.min(shown.at, Math.max(0, list.matched - 1));
    for (const [n, some] of list.windows) {
      const found = some.findIndex((row) => isSameRow(row, shown.row));
      if (found >= 0) at = n * storeWindow + found;
    }
    const row = storeRow(list, at);
    Object.assign(list, { at, row: row || (list.matched ? shown.row : null), picked: shown.picked && (!row || isSameRow(row, shown.row)) });
  } else place.top = 0;
  place.shown = list;
  place.next = null;
  storePaint();
  if (place.stale) storeRenew();
}
function storeFailed(section, list, e) {
  const place = storePlaces[section];
  // A table replaced meanwhile answers when asked anew.
  if (e.failure === F.file_changed && !place.renewed) {
    place.renewed = place.stale = true;
    if (isStoreView() && storeSection() === section) storeRenew();
    return;
  }
  // The rows of another question do not answer this one.
  if (place.shown && place.shown.query !== list.query) place.shown = null;
  place.next = null;
  place.failed = e.brief || T.web_unreachable;
  if (!isStoreView() || storeSection() !== section) return;
  // One notice per failure streak; each new info asks again.
  if (!place.told && place.shown) notice(e.brief ? e.message : place.failed);
  place.told = true;
  storePaint();
}
// The Homebrew or Store view opens.
function storeOpen() {
  clearTimeout(storeTyping);
  const place = storePlace(),
    query = storeQuery();
  if (place.next && place.next.query !== query) {
    place.next.ask?.abort();
    place.next = null;
  }
  if (place.next) storeAsk();
  else if (!place.shown || place.shown.query !== query || place.stale || place.failed) storeRenew();
  else storeAsk();
}
// The console's count of changes, or its titles, moved.
function storeFollow(turn) {
  const isMoved = storeTurn !== null && storeTurn !== turn;
  storeTurn = turn;
  if (isMoved) for (const place of Object.values(storePlaces)) place.stale = true;
  const place = storePlace();
  if (isStoreView() && !place.next && (place.stale || place.failed)) storeRenew();
}

// The cursor is a place among every matched row.
function storePick(at) {
  const list = storePlace().shown;
  if (!list || !list.matched) return;
  list.at = Math.max(0, Math.min(list.matched - 1, at));
  list.row = storeRow(list, list.at) || null;
  list.picked = true;
  storeRows();
  renderPane();
}
function storeMove(step) {
  const list = storePlace().shown,
    box = $("list");
  if (!list || !list.matched) return;
  // The first step shows where the cursor is.
  storePick(list.picked || narrow.matches ? list.at + step : list.at);
  const top = list.at * storeRowPx,
    view = box.clientHeight - box.querySelector("thead").offsetHeight;
  if (top < box.scrollTop) box.scrollTop = top;
  else if (top + storeRowPx > box.scrollTop + view) box.scrollTop = top + storeRowPx - view;
  storeScrolled();
}
function storeScrolled() {
  storeScrolling = 0;
  if (!isStoreView()) return;
  storePlace().top = $("list").scrollTop;
  storeRows();
  storeAsk();
}
function storeClick(e) {
  const head = e.target.closest("th[data-sort]"),
    tr = e.target.closest("tr[data-n]");
  if (head) storeSort(head.dataset.sort);
  else if (tr) storePick(Number(tr.dataset.n));
}
function storeMenu(e) {
  const tr = e.target.closest("tr[data-n]");
  if (!tr) return;
  storePick(Number(tr.dataset.n));
  openMenu(paneActs(), $("paneTitle").textContent, e.clientX, e.clientY);
}

// Choices: each one asks the console again.
function storeChoose(change) {
  Object.assign(storePlace(), change);
  storeKeep();
  storeTools();
  storeRenew();
}
// Names and publishers start at A, the rest at the newest or most.
const storeStarts = (key) => (key === "name" || key === "publisher" ? 1 : -1);
function storeSort(key, d) {
  const order = storeOrder(),
    [was, wasD] = S.sort[order];
  S.sort[order] = [key, d || (was === key ? -wasD : storeStarts(key))];
  storeKeep();
  storePaint();
  storeRenew();
}
function storeSearch() {
  clearTimeout(storeTyping);
  if (!isStoreView()) return;
  const place = storePlace();
  if ((place.next || place.shown)?.query !== storeQuery()) storeRenew();
}
function storeTyped() {
  clearTimeout(storeTyping);
  storeTyping = setTimeout(storeSearch, storeTypingMs);
}
function storeSeek(words) {
  S.q[storeSection()] = words;
  $("bar").innerHTML = bars[S.v]();
  storeSearch();
}
// Phones have no search box in the bar.
function storeAskWords() {
  const go = button(
    T.control_search,
    () => {
      const words = $("dlgInput").value;
      closeDialog();
      storeSeek(words);
    },
    "p",
  );
  const section = storeSection(),
    where = section === "homebrew" ? T.fact_author : T.fact_publisher;
  showDialog(T.store_search, "", [go], { label: T.view_key_name + " · " + where, value: S.q[section] });
}
Object.assign(clicks, {
  filter(v) {
    storeChoose({ filter: v });
    // Phones scroll the choices; the one taken shows whole.
    $("storeTools").querySelector(`[data-a="filter"][data-v="${v}"]`).scrollIntoView({ block: "nearest", inline: "nearest" });
  },
  copies: () => storeChoose({ copies: storePlace().copies === "one" ? "all" : "one" }),
  seek: storeAskWords,
  unseek: () => storeSeek(""),
});
$("storeTools").addEventListener("change", (e) => {
  const { pick } = e.target.dataset,
    [key, d] = e.target.value.split(" ");
  if (pick === "sort") storeSort(key, Number(d));
  else if (pick) storeChoose({ [pick]: e.target.value });
});
// Enter searches at once.
$("bar").addEventListener("change", (e) => isStoreView() && e.target.dataset.filter && storeSearch());
$("list").addEventListener("scroll", () => isStoreView() && (storeScrolling ||= setTimeout(storeScrolled, storeScrollMs)), { passive: true });
