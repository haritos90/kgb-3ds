// The Store's rows, choices and pane, worded as the console's.
const genreNames = {
  action: T.genre_action,
  adventure: T.genre_adventure,
  arcade: T.genre_arcade,
  board: T.genre_board,
  communication: T.genre_communication,
  education: T.genre_education,
  fighting: T.genre_fighting,
  lifestyle: T.genre_lifestyle,
  multiplayer: T.genre_multiplayer,
  music: T.genre_music,
  party: T.genre_party,
  platformer: T.genre_platformer,
  puzzle: T.genre_puzzle,
  racing: T.genre_racing,
  rpg: T.genre_role_playing,
  shooter: T.genre_shooter,
  simulation: T.genre_simulation,
  sports: T.genre_sports,
  strategy: T.genre_strategy,
  training: T.genre_training,
  utility: T.genre_utility,
};
// Sold as, or the system it first came out on.
const platformFacts = {
  card_download: [T.fact_sold_as, T.platform_card_and_download],
  card: [T.fact_sold_as, T.platform_card],
  download: [T.fact_sold_as, T.platform_download],
  nes: [T.fact_system, T.platform_nes],
  snes: [T.fact_system, T.platform_super_nes],
  game_boy: [T.fact_system, T.platform_game_boy],
  game_boy_color: [T.fact_system, T.platform_game_boy_color],
  game_boy_advance: [T.fact_system, T.platform_game_boy_advance],
  game_gear: [T.fact_system, T.platform_game_gear],
  pc_engine: [T.fact_system, T.platform_pc_engine],
};
const storeKinds = { game: T.title_type_game, dsiware: T.title_type_dsiware, virtual_console: T.title_type_virtual_console, demo: T.title_type_demo };
const appStandings = { absent: T.store_standing_absent, new: T.store_standing_new, installed: T.store_standing_installed, update: T.store_standing_update };
// The table's day, and a second counted from 1970.
const storeDay = (text) => (text ? dateText(new Date(text + "T00:00:00Z")) : "");
const storeAdded = (seconds) => (seconds ? dateText(new Date(seconds * 1000)) : "");
// Plain versions lose their v, as on the console.
const storeVersion = (text) => String(text || "").replace(/^v(?=\d[\d.]*$)/i, "");
const gameStanding = (g) =>
  g.installed ? T.store_standing_installed : g.found === false ? (storePlace().shown.answer.table ? T.store_standing_missing : T.store_standing_absent) : g.listed ? T.store_standing_listed : T.store_standing_absent;
// What keeps a DS-type app from starting.
const readiness = { title_missing: T.store_standing_no_title, files_missing: T.store_standing_no_files };
const troubleOf = (row) => (readiness[row.state] ? row.state : "");
const troubleHtml = (state) => `<span class="tr">${esc(readiness[state])}</span>`;
const storeStanding = (row) => (row.key ? readiness[troubleOf(row)] || appStandings[row.standing] : gameStanding(row));
const nameHtml = (row) => {
  const name = mid(row.name || row.id);
  return troubleOf(row) ? `<span class="nm">${name}${troubleHtml(troubleOf(row))}</span>` : name;
};
function storeMark(row) {
  const is = troubleOf(row) || row.standing || (row.installed ? "installed" : row.listed ? "listed" : ""),
    ic = { installed: "check", title_missing: "warn", files_missing: "warn", update: "up", new: "dot", listed: "later" }[is];
  return ic ? `<span class="mk ${is}" role="img" aria-label="${esc(storeStanding(row))}">${ic === "dot" ? `<i class="dot"></i>` : icon(ic)}</span>` : "";
}
// Each column beside the name: its order, class, heading, cell.
const storeColumns = {
  homebrew: [
    ["", "c-by", T.fact_author, (a) => a.author],
    ["", "c-vn", T.fact_version, (a) => storeVersion(a.version)],
    ["newest", "c-dy", T.fact_released, (a) => storeDay(a.released)],
    ["stars", "c-st n", T.fact_stars, (a) => (a.stars == null ? "" : count(a.stars))],
  ],
  games: [
    ["publisher", "c-by", T.fact_publisher, (g) => g.publisher],
    ["released", "c-dy", T.fact_released, (g) => storeDay(g.released)],
    ["", "c-kd", T.fact_type, (g) => storeKinds[g.kind]],
    ["", "c-rn", T.fact_region, (g) => g.region],
  ],
};
storeColumns.later = [...storeColumns.games, ["added", "c-dy", T.fact_added, (g) => storeAdded(g.added)]];
// Phones show the name and the fact the order follows.
const storeFact = (order) => Math.max(0, storeColumns[order].findIndex(([key]) => key && key === S.sort[order][0]));

let storeRowsHtml = "",
  storeToolsHtml = "";
const storeChoice = (pick, label, now, options, cls = "") =>
  `<label class="par${cls}"><span>${esc(label)}</span><select data-pick="${pick}">${options.map(([v, text]) => `<option value="${esc(v)}"${v === now ? " selected" : ""}>${esc(text)}</option>`).join("")}</select></label>`;
// The answer once its numbers are known.
const storeCounted = ({ shown }) => (shown && shown.answer.state !== "loading" ? shown.answer : null);
function storeTools() {
  const section = storeSection(),
    place = storePlace(),
    answer = storeCounted(place),
    order = storeOrder(),
    [sort, d] = S.sort[order],
    all = ["", T.chip_all],
    isOne = place.copies === "one",
    chip = ([k, label]) => `<button class="chip" data-a="filter" data-v="${k}" aria-pressed="${place.filter === k}">${esc(label)} <span data-count="${k}"></span></button>`,
    orders = storeOrders[order].flatMap(([key, label]) => {
      const both = [[key + " 1", fill(T.view_order_ascending, label)], [key + " -1", fill(T.view_order_descending, label)]];
      return storeStarts(key) > 0 ? both : both.reverse();
    });
  let choices;
  if (section === "homebrew") {
    const found = answer?.categories || [],
      named = found.some((c) => c.name === place.category) || !place.category ? found : [...found, { name: place.category, apps: 0 }];
    choices = storeChoice("category", T.view_category, place.category, [all, ...named.map((c) => [c.name, capital(c.name) + (answer ? " · " + count(c.apps) : "")])]);
  } else {
    choices =
      storeChoice("kind", T.view_type, place.kind, [all, ...Object.entries(storeKinds)]) +
      storeChoice("genre", T.view_genre, place.genre, [all, ...Object.entries(genreNames)]);
    // Play later lists each marked copy.
    if (order === "games")
      choices +=
        `<button class="chip" data-a="copies" aria-pressed="${isOne}">${esc(T.view_one_per_game)}</button>` +
        (isOne ? storeChoice("region", T.view_region_first, place.region, [["console", T.view_region_console], ...storeRegions.map((r) => [r, r])]) : "");
  }
  const html = `<div class="chips">${storeFilters[section].map(chip).join("")}</div>${choices}${storeChoice("sort", T.view_order, sort + " " + d, orders, " so")}`,
    bar = $("storeTools");
  if (html !== storeToolsHtml) {
    // The choice in use keeps its focus and place.
    const { a, v, pick } = bar.contains(document.activeElement) ? document.activeElement.dataset : {},
      left = bar.scrollLeft;
    bar.innerHTML = storeToolsHtml = html;
    bar.scrollLeft = left;
    if (a || pick) bar.querySelector(pick ? `[data-pick="${pick}"]` : `[data-a="${a}"]` + (v ? `[data-v="${v}"]` : ""))?.focus({ preventScroll: true });
  }
  for (const span of bar.querySelectorAll("[data-count]")) span.textContent = answer ? count(answer.counts[span.dataset.count]) : "";
}
const storeBar = (section) => {
  const isGames = section === "games";
  return (
    `<h2>${esc(isGames ? T.tab_store : T.tab_homebrew)}</h2><span class="gap"></span>` +
    (isGames ? `<button class="b lb" data-a="lookups" aria-label="${esc(T.web_lookup_links)}">${icon("link")}<span class="wide">${esc(T.web_lookup_links)}</span></button>` : "") +
    `<label class="filter wide">${icon("search")}<input type="search" data-filter="${section}" value="${esc(S.q[section])}" placeholder="${esc(T.store_search)}" aria-label="${esc(T.store_search)}" autocomplete="off" spellcheck="false" /></label>` +
    (S.q[section].trim() ? iconButton("unseek", "x", T.store_clear_search, " narrow") : iconButton("seek", "search", T.store_search, " narrow"))
  );
};
bars.homebrew = () => storeBar("homebrew");
bars.store = () => storeBar("games");
function storeEmpty({ shown, failed, kind, genre }) {
  const section = storeSection(),
    ic = section === "homebrew" ? "homebrew" : "store";
  if (!shown) return failed ? empty("warn", failed, true) : empty(ic, T.empty_loading);
  const { state, table } = shown.answer,
    isLater = shown.order === "later",
    words = S.q[section].trim(),
    clear = words ? `<button class="b" data-a="unseek">${esc(T.store_clear_search)}</button>` : "";
  if (isLater && !words && !kind && !genre) return empty("later", T.empty_play_later);
  if (isLater || table) return empty("search", section === "games" ? T.empty_no_match : T.empty_no_apps, false, clear);
  if (state === "loading") return empty(ic, T.empty_loading);
  if (state === "failed") return empty("warn", T.empty_store_failed, true);
  return empty(ic, state === "checking" ? T.empty_store_checking : T.empty_store_never);
}
function storeFoot() {
  const place = storePlace(),
    { state, table, matched } = place.shown?.answer || {},
    hasRows = table || matched > 0,
    note = !hasRows ? "" : state === "checking" ? T.store_checking : state === "failed" ? T.store_check_failed : "",
    words = S.q[storeSection()].trim();
  $("foot").hidden = false;
  $("foot").innerHTML =
    `<span>${storeCounted(place) ? esc(counted(T.count_items, matched)) : ""}</span>` +
    (note ? `<span class="aw">${esc(note)}</span>` : "") +
    (words ? `<span class="r">“${esc(words)}”</span>` : "");
}
// Everything but the bar with the search box.
function storePaint() {
  const place = storePlace(),
    { shown } = place,
    box = $("list");
  rows = [];
  box.dataset.at = S.v;
  box.classList.remove("ticks");
  storeTools();
  storeRowsHtml = "";
  if (shown?.matched) {
    const { order } = shown,
      fact = storeFact(order),
      heads = storeColumns[order].map(([key, cls, label], n) => (key ? th(order, key, label, n === fact ? cls + " fact" : cls) : `<th class="${cls}${n === fact ? " fact" : ""}">${esc(label)}</th>`));
    box.innerHTML = `<table class="t wt ${order}"><thead><tr><th class="c-mk"></th>${th(order, "name", T.view_key_name, "c-nm")}${heads.join("")}</tr></thead><tbody></tbody></table>`;
    storeRows();
    // The rows' real height counts from the first ones drawn.
    const drawn = box.querySelectorAll("[data-n]"),
      px = (drawn[drawn.length - 1].getBoundingClientRect().bottom - drawn[0].getBoundingClientRect().top) / drawn.length;
    if (px > 0 && px !== storeRowPx) {
      storeRowPx = px;
      storeRowsHtml = "";
      storeRows();
    }
    box.scrollTop = place.top || 0;
    place.top = box.scrollTop;
  } else box.innerHTML = storeEmpty(place);
  storeFoot();
  renderPane();
}
// The rows of the windows in view, between two blank stretches.
function storeRows() {
  const place = storePlace(),
    { shown } = place,
    body = $("list").querySelector(".wt tbody");
  if (!shown?.matched || !body) return;
  const { order } = shown,
    drawn = storeDrawn(storeNeeded(place, shown), shown.matched),
    fact = storeFact(order),
    // One cell: more would take room from the columns shown.
    blank = `<tr class="sp" aria-hidden="true"><td></td></tr>`;
  let html = blank;
  for (let n = drawn.from; n < drawn.to; n++) {
    const row = storeRow(shown, n),
      isHere = n === shown.at && (shown.picked || narrow.matches),
      cell = ([, cls, , text], at) => `<td class="${cls}${at === fact ? " fact" : ""}">${row ? esc(text(row) || "") : ""}</td>`;
    html +=
      `<tr data-n="${n}" class="${isHere ? "cur" : ""}${row?.found === false ? " gone" : ""}" aria-selected="${isHere}">` +
      `<td class="c-mk">${row ? storeMark(row) : ""}</td><td class="c-nm">${row ? nameHtml(row) : ""}</td>${storeColumns[order].map(cell).join("")}</tr>`;
  }
  html += blank;
  if (html !== storeRowsHtml) body.innerHTML = storeRowsHtml = html;
  const ends = body.querySelectorAll(".sp td");
  ends[0].style.height = drawn.above * storeRowPx + "px";
  ends[1].style.height = drawn.below * storeRowPx + "px";
}

const orDash = (text) => esc(text || "—");
// The table writes its categories small, such as `utility`.
const capital = (text) => text.charAt(0).toUpperCase() + text.slice(1);
const codeText = (text) => `<span class="mono">${esc(text)}</span>`;
// `text`, marked where the app's own record alone tells it.
const toldBy = (source, text) => (source === "record" ? fill(T.detail_pair, text, T.release_recorded) : text);
function appCard(a) {
  const about = a.description ? `<h3 class="lbl">${esc(T.fact_about)}</h3><p class="ab">${esc(a.description)}</p>` : "";
  return (
    `<dl class="kv">${kv(T.fact_status, troubleOf(a) ? troubleHtml(troubleOf(a)) : esc(toldBy(a.standing_from, storeStanding(a))))}${kv(T.release_latest, orDash(storeVersion(a.version)))}` +
    `${a.installed ? kv(T.release_installed, esc(toldBy(a.installed_from, storeVersion(a.installed)))) : ""}${kv(T.release_released, orDash(storeDay(a.released)))}` +
    `${kv(T.fact_author, orDash(a.author))}${kv(T.fact_licence, orDash(a.licence))}` +
    `${kv(T.fact_stars, a.stars == null ? orDash("") : count(a.stars))}${kv(T.fact_categories, orDash(a.categories.map(capital).join(", ")))}` +
    `${a.told_by === "title" ? kv(T.fact_title_id, codeText(a.title)) : a.told_by === "file" ? kv(T.fact_file, codeText(a.file)) : ""}</dl>${about}`
  );
}
function gameCard(g) {
  const [soldAs, platform] = platformFacts[g.platform] || [];
  return (
    `<dl class="kv">${kv(T.fact_status, esc(gameStanding(g)))}${g.listed && g.added ? kv(T.fact_added, esc(storeAdded(g.added))) : ""}` +
    `${kv(T.fact_publisher, orDash(g.publisher))}${kv(T.fact_released, orDash(storeDay(g.released)))}${kv(T.fact_type, orDash(storeKinds[g.kind]))}` +
    `${platform ? kv(soldAs, esc(platform)) : ""}${kv(T.fact_genre, orDash((g.genres || []).map((k) => genreNames[k] || k).join(", ")))}` +
    `${kv(T.fact_languages, orDash((g.languages || []).join(", ")))}${kv(T.fact_region, orDash(g.region))}` +
    `${kv(T.fact_title_id, codeText(g.id))}${g.product ? kv(T.web_product_code, codeText(g.product)) : ""}${kv(T.fact_download, esc(T.value_not_offered))}</dl>` +
    lookupHtml(g)
  );
}
const storePane = () => {
  const row = storePicked(),
    { shown } = storePlace();
  if (!row) return { title: storeSection() === "games" ? T.head_games : T.head_homebrew, card: "", acts: [] };
  const name = row.name || row.id;
  return {
    title: name,
    of: fill(T.value_items_of, count(shown.at + 1), count(shown.matched)),
    card: preview(`<span class="ti">${esc(name.charAt(0).toUpperCase())}</span>`) + `<div class="pn">${esc(name)}</div>` + (row.key ? appCard(row) : gameCard(row)),
    acts: storeActs(row),
  };
};
panes.homebrew = panes.store = storePane;
// The console refuses to mark an installed game.
function storeActs(row) {
  if (!row || row.key) return [];
  return [row.listed ? [T.store_remove_later, "P", () => storeLater(row, "DELETE")] : [T.store_add_later, "P", () => storeLater(row, "POST"), "p", row.installed]];
}
let storeMarking = false;
async function storeLater(row, verb) {
  if (storeMarking) return;
  storeMarking = true;
  try {
    const { listed, added } = await request(api + "play_later?id=" + row.id, { method: verb }),
      { shown } = storePlaces.games;
    if (shown) shown.answer.counts.play_later += listed - row.listed;
    Object.assign(row, { listed, added });
  } catch (e) {
    notice(e.message);
    storePlaces.games.stale = true;
  }
  storeMarking = false;
  if (S.v === "store") {
    storeTools();
    storeRows();
    renderPane();
  }
  // The next info counts the change, and the rows follow.
  poll();
}
storeRecall();
