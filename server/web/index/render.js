const views = [
  ["files", T.tab_files, "folder"],
  ["titles", T.tab_titles, "grid"],
  ["homebrew", T.tab_homebrew, "homebrew"],
  ["store", T.tab_store, "store"],
  ["activity", T.tab_activity, "act"],
  ["system", T.tab_system, "gauge"],
  ["log", T.head_log, "log"],
  ["remote", T.web_remote_control, "remote"],
];
const tabs = [["home", T.tab_home, "home"], views[4], views[1], views[0], views[2], views[3], views[5], ["remote", T.web_remote_tab, "remote"]];
const empty = (ic, text, error = false, extra = "") => `<div class="empty${error ? " e" : ""}">${icon(ic)}<b>${esc(text)}</b>${extra}</div>`;
const filterBox = (v) =>
  `<label class="filter wide">${icon("search")}<input data-filter="${v}" value="${esc(S.q[v])}" placeholder="${esc(T.web_filter)}" ` +
  `aria-label="${esc(T.web_filter)}" autocomplete="off" spellcheck="false" /></label>`;
const iconButton = (a, ic, label, extra = "") =>
  `<button class="b ic${extra}" data-a="${a}" aria-label="${esc(label)}">${icon(ic)}</button>`;
// Phones reach each row's options by Tab too.
const optionsCell = () =>
  `<td class="c-op"><button class="b ic op" data-a="opts" tabindex="${narrow.matches ? 0 : -1}" aria-haspopup="menu" aria-label="${esc(T.control_options)}">${icon("more")}</button></td>`;
const th = (v, key, label, cls = "") => {
  const [k, d] = S.sort[v];
  return `<th class="${cls}" data-sort="${key}"${k === key ? ` aria-sort="${d > 0 ? "ascending" : "descending"}"` : ""}>${esc(label)}</th>`;
};
const address = (i) => i.ip + (i.port ? ":" + i.port : "");
const url = (i, host) => "http://" + host + (i.port && i.port !== 80 ? ":" + i.port : "");
const signal = (n) => `<span class="wf">${[1, 2, 3].map((k) => `<i class="${k <= n ? "on" : ""}"></i>`).join("")}</span>`;
const charge = (i) => fill(i.charging ? T.power_charging : T.percent_small, count(i.battery));
// The battery's use rate, worded as the console words it.
const useRate = (i) => {
  const state = i.battery_rate_state;
  if (state === "charging") return T.diag_use_rate_charging;
  if (state === "measuring") return T.diag_use_rate_measuring;
  if (state === "under") return fill(T.diag_use_rate_under, count(i.battery_rate));
  if (state !== "figure") return "—";
  return fill(T.diag_use_rate_figure, count(i.battery_rate), number(i.battery_watts_tenths / 10, 1), count(i.battery_rate_minutes));
};
const meter = (part, whole) => `<progress max="100" value="${whole ? percent(part, whole) : 0}"></progress>`;
const ghostSize = (j) =>
  `<span class="sz">${meter(j.done, j.size)}${fill(T.percent_small, count(j.size ? shareOf(j.done, j.size) : 0))}</span>`;
const where = (p) => {
  const base = storeOf(p);
  return storeLabel(base) + " " + (p.slice(base === "/" ? 0 : base.length) || "/");
};
const bars = {
  files() {
    const base = storeOf(S.folder),
      off = shut() ? " disabled" : "";
    let at = base === "/" ? "" : base,
      crumbs = `<button data-a="cd" data-v="${esc(base)}">${esc(storeLabel(base))}</button>`;
    for (const name of S.folder.slice(at.length).split("/").filter(Boolean)) {
      at += "/" + name;
      crumbs += `<i>›</i><button data-a="cd" data-v="${esc(at)}">${esc(name)}</button>`;
    }
    return (
      `<button class="b ic wide" data-a="up" aria-label="${esc(T.control_up)}"${S.folder === "/" ? " disabled" : ""}>${icon("up")}</button>` +
      `<div class="crumbs" aria-label="${esc(T.keyboard_folder_path)}">${crumbs}</div>` +
      iconButton("stores", "chev", T.storage_list, " narrow") +
      filterBox("files") +
      `<span class="split wide"><button class="b p" data-a="upload"${off}>${icon("upload")}<span>${esc(T.kind_upload)}</span></button>` +
      `<button class="b p ic" data-a="upmenu" aria-label="${esc(T.head_options)}"${off}>${icon("chev")}</button></span>` +
      `<button class="b wide" data-a="mkdir"${off}>${icon("newf")}<span>${esc(T.web_new_folder)}</span></button>` +
      iconButton("refresh", "refresh", T.action_refresh)
    );
  },
  titles() {
    const all = S.titles || [];
    const chip = ([k, label]) => {
      const n = k ? all.filter((t) => kindOf(t)[0] === k).length : all.length;
      return n || !k || k === S.kind ? `<button class="chip" data-a="kind" data-v="${k}" aria-pressed="${S.kind === k}">${esc(label)} <span>${n}</span></button>` : "";
    };
    return `<div class="chips">${[["", T.chip_all], ...titleKinds].map(chip).join("")}</div><span class="gap"></span>${filterBox("titles")}${iconButton("trefresh", "refresh", T.action_refresh)}`;
  },
  system() {
    const acts = systemActions().slice(1);
    return (
      `<h2>${esc(T.head_system)}</h2><span class="gap"></span>` +
      acts.map((a, n) => `<button class="b wide ${a[3] || ""}" data-a="bar" data-v="${n + 1}">${esc(a[0])}</button>`).join("")
    );
  },
  home: () => `<h2>${esc(T.tab_home)}</h2><span class="gap"></span><span class="m">${esc(S.info ? S.info.model : "")}</span>`,
};
const lists = {
  files() {
    if (S.listing === "loading") return empty("folder", T.empty_loading);
    if (S.listing) return empty("warn", S.listing, true, isPinned(S.folder) ? `<button class="b" data-a="unpin" data-v="${esc(S.folder)}">${esc(T.web_unpin)}</button>` : "");
    const all = rows.length > 0 && rows.every((r) => S.sel.has(r.name));
    const head =
      `<th class="c-ic"><span class="ck all" data-a="all" role="checkbox" aria-checked="${all}" aria-label="${esc(T.action_select_all)}">` +
      `<span class="cb">${icon("check")}</span></span></th>${th("files", "name", T.view_key_name)}` +
      `${th("files", "size", T.view_key_size, "c-sz n")}${th("files", "mtime", T.fact_modified, "c-mt")}<th class="c-op"></th>`;
    return `<table class="t" aria-multiselectable="true"><thead><tr>${head}</tr></thead><tbody>${rows.map(fileRow).join("")}</tbody></table>` + (rows.length ? "" : empty("folder", T.empty_folder));
  },
  titles() {
    if (!S.titles) return S.titleError ? empty("warn", S.titleError, true) : empty("grid", T.empty_loading);
    const head =
      `<th class="c-ic"></th>${th("titles", "name", T.view_key_name)}${th("titles", "version", T.fact_version, "c-vr n")}` +
      `${th("titles", "size", T.view_key_size, "c-sz n")}${th("titles", "media", T.fact_storage, "c-md")}` +
      `${th("titles", "region", T.fact_region, "c-rg")}${th("titles", "product", T.web_product_code, "c-pc")}${th("titles", "id", T.fact_title_id, "c-id")}<th class="c-op"></th>`;
    return `<table class="t"><thead><tr>${head}</tr></thead><tbody>${rows.map(titleRow).join("")}</tbody></table>` + (rows.length ? "" : empty("grid", T.empty_no_titles));
  },
  system() {
    const i = S.info;
    if (!i) return empty("gauge", T.empty_loading);
    const space = (label, s) => kv(label, esc(fill(T.storage_free_of, size(s.free), size(s.total))) + meter(s.total - s.free, s.total));
    const panel = (title, facts, note = "") => `<section class="pnl"><h3 class="lbl">${esc(title)}<span>${esc(note)}</span></h3><dl class="kv">${facts}</dl></section>`;
    const live = i.load,
      mb = (n) => Math.round(n / 1048576),
      core = (c) => kv(fill(T.gauge_core, count(c.core)), c.load == null ? esc(T.gauge_system) : fill(T.percent_small, count(c.load)) + meter(c.load, 100)),
      ram = (s) => kv(T.gauge_ram, esc(fill(T.pool_used, count(mb(s.total - s.free)), count(mb(s.total)))) + meter(s.total - s.free, s.total));
    return (
      `<div class="sys">` +
      panel(
        T.panel_console,
        kv(T.gauge_model, esc(i.model)) +
          kv(T.gauge_system, esc(i.firmware)) +
          kv(T.fact_version, esc(i.version)) +
          kv(T.gauge_address, esc(address(i)) + (i.host ? "<br>" + esc(i.host) : "")) +
          kv(T.fact_uptime, eta(i.uptime)),
      ) +
      (live ? panel(T.panel_load, live.cores.map(core).join("") + ram(live.ram), fill(T.panel_clock, count(live.mhz))) : "") +
      (i.peers ? panel(T.home_devices, i.peers.map((d) => kv(d.name || d.address, size(d.received) + " / " + size(d.sent))).join(""), T.home_traffic) : "") +
      panel(
        T.panel_network,
        kv(T.gauge_wifi, live && live.network ? esc(fill(T.gauge_wifi_bars, count(live.network), count(i.wifi))) : signal(i.wifi)) +
          kv(T.gauge_receive, speed(rates.rx)) +
          kv(T.gauge_send, speed(rates.tx)) +
          kv(T.fact_received, size(i.rx)) +
          kv(T.fact_sent, size(i.tx)) +
          kv(T.gauge_devices, i.devices),
      ) +
      panel(
        T.panel_storage_power,
        space(T.gauge_sd_card, i.sd) + (i.nand ? space(T.gauge_nand, i.nand) : "") + (i.battery == null ? "" : kv(T.gauge_battery, esc(live && live.heat != null ? fill(T.power_heat, charge(i), count(live.heat)) : charge(i)) + meter(i.battery, 100)) + kv(T.diag_use_rate, esc(useRate(i)))),
      ) +
      `</div>`
    );
  },
  home() {
    const i = S.info;
    if (!i) return empty("home", T.empty_loading);
    return (
      `<div class="sys"><section class="pnl"><div class="nm m"><i class="dot"></i>${esc(T.server_serving)}</div>` +
      `<div class="big">${esc(url(i, i.host || i.ip))}</div><div class="m">${esc(url(i, i.ip))}</div></section>` +
      `<section class="pnl"><dl class="kv">${kv(T.gauge_devices, i.devices)}${kv(T.fact_uptime, eta(i.uptime))}` +
      `${kv(T.fact_received, size(i.rx))}${kv(T.fact_sent, size(i.tx))}${kv(T.fact_sd_free, size(i.sd.free))}</dl></section></div>`
    );
  },
};
function fileRow(r) {
  const j = r.job,
    tag = j ? `<span class="tag ${j.install ? "ji" : "ju"}${j.device ? " dv" : ""}">${esc(j.device || (j.install ? T.kind_install : T.kind_upload))}</span>` : "",
    cells = j ? [ghostSize(j), esc(jobNote(j))] : [r.dir ? `<span class="m">${esc(T.type_folder)}</span>` : size(r.size), stamp(r.mtime, T.time_moment_tight)];
  return (
    `<tr class="${r.dir ? "dir" : ""}${j ? " gh" : ""}${r.name === S.cursor.files ? " cur" : ""}" aria-selected="${S.sel.has(r.name)}"${j ? ` data-job="${j.id}"` : ""}${r.unreadable ? ` title="${esc(F.unique_to_console[0])}"` : ""}>` +
    `<td class="c-ic"><span class="ck">${icon(iconOf(r), "ty k-" + iconOf(r))}<span class="cb">${icon("check")}</span></span></td>` +
    `<td><span class="nm">${mid(r.name)}${tag}</span></td><td class="c-sz n">${cells[0]}</td><td class="c-mt m">${cells[1]}</td>${optionsCell()}</tr>`
  );
}
const titleRow = (t) =>
  `<tr class="${t.key === S.cursor.titles ? "cur" : ""}" aria-selected="${S.sel.has(t.key)}"><td class="c-ic"><span class="ti">${esc(t.label.charAt(0).toUpperCase())}</span></td>` +
  `<td>${mid(t.label)}</td><td class="c-vr n">${t.version ? esc(t.version_text) : ""}</td><td class="c-sz n">${size(t.size)}</td>` +
  `<td class="c-md">${esc(media[t.media] || "")}</td><td class="c-rg">${esc(t.region || "")}</td><td class="c-pc mono">${esc(t.product)}</td><td class="c-id mono">${esc(t.id)}</td>${optionsCell()}</tr>`;
const feet = {
  files() {
    const items = rows.filter((r) => !r.job),
      t = S.sel.size ? picked() : [],
      base = storeOf(S.folder),
      free = base === "/" && S.info ? " · " + fill(T.files_free, size(S.info.sd.free)) : "";
    const chosen = t.length ? `<button class="chip" data-a="clear" aria-pressed="true">${esc(fill(T.files_selected_size, count(t.length), size(sum(t))))}</button>` : "";
    return `<span>${esc(counted(T.count_items, items.length))} · ${size(sum(items))}</span>${chosen}<span class="r">${esc(storeLabel(base) + free)}</span>`;
  },
  titles: () =>
    `<span>${esc(counted(T.count_items, rows.length))} · ${size(sum(rows))}</span>${S.reading ? `<span>${esc(T.files_reading)} · ${count(S.reading)}</span>` : ""}`,
};
const preview = (inner) => `<div class="pv">${inner}</div>`;
function jobCard(a) {
  const installs = ["install", "update", "downgrade"].includes(a.kind);
  const head = preview(icon(a.ended ? (a.ended === "done" ? "check" : "warn") : installs ? "install" : "upload")) + `<div class="pn">${esc(a.text || nameOf(a.name))}</div>`;
  const at = a.name.includes("/") ? kv(T.fact_location, esc(where(parentOf(a.name)))) : "";
  if (a.ended) return head + `<dl class="kv">${kv(kindName(a.kind), endHtml(a))}${at}</dl>`;
  const alert = a.alert ? kv(T.web_type_warning, `<span class="aw">${icon("warn")}${esc(a.alert)}</span>`) : "";
  return (
    head +
    (a.total ? meter(a.share || 0, 100) : "") +
    `<dl class="kv">${alert}${a.step ? kv(T.fact_status, esc(a.step)) : ""}${kv(T.fact_done, progress(a))}${kv(T.fact_speed, speed(a.rate))}` +
    `${kv(T.fact_eta, esc(a.note || eta(a.eta)))}${at}</dl>`
  );
}
const panes = {
  files() {
    const t = picked(),
      one = t.length === 1 ? t[0] : null,
      n = curIndex(),
      acts = t.length ? fileActions(t) : folderActions(),
      items = rows.filter((r) => !r.job);
    let card;
    if (one && one.job) card = jobCard(ownItem(one.job));
    else if (one)
      card =
        preview(icon(iconOf(one), "k-" + iconOf(one))) +
        `<div class="pn">${esc(one.name)}</div><dl class="kv">${kv(T.view_key_size, one.dir ? esc(T.type_folder) : size(one.size))}` +
        `${one.mtime ? kv(T.fact_modified, stamp(one.mtime, T.time_moment)) : ""}${kv(T.fact_location, esc(where(S.folder)))}</dl>`;
    else if (t.length)
      card =
        preview(icon("copy")) +
        `<div class="pn">${esc(fill(T.files_selected_size, count(t.length), size(sum(t))))}</div><ul class="sl">` +
        t.slice(0, shownNames).map((r) => `<li><span>${esc(r.name)}</span><span class="m">${r.dir ? "" : size(r.size)}</span></li>`).join("") +
        `</ul><p class="m">${esc(more("", t.length))}</p>`;
    else
      card =
        preview(icon("folder", "k-folder")) +
        `<div class="pn">${esc(placeLabel(S.folder))}</div><dl class="kv">${kv(T.fact_location, esc(where(S.folder)))}` +
        `${kv(T.fact_contains, esc(counted(T.count_items, items.length)) + " · " + size(sum(items)))}</dl>`;
    const title = one ? one.name : t.length ? fill(T.files_selected, count(t.length)) : placeLabel(S.folder),
      options = [T.control_options, "O", () => openMenu(acts, title, innerWidth, innerHeight)];
    return {
      title,
      of: n >= 0 && t.length === 1 ? fill(T.value_items_of, count(n + 1), count(rows.length)) : "",
      card,
      acts,
      phone: [
        [T.kind_upload, "", pickUpload, "", shut()],
        [T.web_new_folder, "", mkdir, "", shut()],
        options,
        // A disabled entry, such as a cause, stays in Options.
        ...(t.length ? acts.filter((a) => a[3] !== "d" && !a[4]).slice(0, 3) : []),
      ],
    };
  },
  titles() {
    const t = picked()[0],
      acts = titleActions(t),
      refresh = [T.action_refresh, "R", () => loadTitles(true)];
    if (!t) return { title: T.head_titles, card: "", acts };
    const kind = kindOf(t);
    const facts =
      kv(T.fact_type, esc(kind[2] || kind[1])) +
      (readiness[t.state] ? kv(T.fact_status, troubleHtml(t.state)) : "") +
      kv(T.fact_title_id, `<span class="mono">${esc(t.id)}</span>`) +
      (t.product ? kv(T.web_product_code, `<span class="mono">${esc(t.product)}</span>`) : "") +
      kv(T.fact_version, esc(t.version_text)) +
      kv(T.fact_region, esc(t.region || "—")) +
      kv(T.view_key_size, size(t.size)) +
      kv(T.fact_storage, esc(media[t.media] || "")) +
      (t.starts ? kv(t.game_missing ? T.fact_game_missing : T.fact_starts, `<span class="mono">${esc(t.starts)}</span>`) : "");
    return {
      title: t.label,
      of: fill(T.value_items_of, count(curIndex() + 1), count(rows.length)),
      card: preview(`<span class="ti">${esc(t.label.charAt(0).toUpperCase())}</span>`) + `<div class="pn">${esc(t.label)}</div><dl class="kv">${facts}</dl>`,
      acts,
      phone: [...acts.filter((a) => a[3] !== "d"), refresh],
    };
  },
  activity() {
    const a = curRow();
    if (!a) return { title: T.head_activity, card: "", acts: activityActions() };
    return { title: nameOf(a.name), of: fill(T.value_items_of, count(curIndex() + 1), count(rows.length)), card: jobCard(a), acts: activityActions(a) };
  },
  system: () => ({
    title: T.head_system,
    of: S.info ? S.info.model : "",
    card: "",
    acts: systemActions(),
  }),
  home: () => ({ title: T.tab_home, of: S.info ? S.info.model : "", card: "", acts: [[T.web_install_files, "", pickInstall, "p"], [T.web_remote_install, "", askLinks], [T.menu_log, "", () => show("log")]] }),
  log: () => ({ title: T.head_log, card: "", acts: [[T.control_back, "", () => show("system")]] }),
};
const keyHtml = (a, n) => `<button class="b ${a[3] || ""}" data-key="${n}"${a[4] ? " disabled" : ""}><span>${esc(a[0])}</span>${a[1] ? `<kbd>${esc(a[1])}</kbd>` : ""}</button>`;
function renderPane() {
  const p = panes[S.v] ? panes[S.v]() : null;
  if (!p) return;
  const acts = p.acts,
    main = narrow.matches && p.phone ? p.phone : acts.filter((a) => a[3] !== "d"),
    apart = acts.filter((a) => a[3] === "d");
  $("pane").classList.toggle("open", S.open);
  $("paneTitle").textContent = p.title;
  $("paneOf").textContent = p.of || "";
  $("card").innerHTML = p.card;
  document.querySelector("[data-a=fold]").hidden = !p.card;
  $("slot").hidden = S.v !== "system";
  $("paneBack").hidden = $("paneUp").hidden = S.v !== "files";
  $("paneBack").disabled = !behind();
  $("paneUp").disabled = S.folder === "/";
  keyActs = [...main, ...apart];
  $("keys").hidden = !keyActs.length;
  // Keys under a finger stay unless they change.
  const html = `<div class="kg">${main.map(keyHtml).join("")}</div>` + (apart.length ? `<div class="kz">${apart.map((a, n) => keyHtml(a, main.length + n)).join("")}</div>` : "");
  if (html !== shownKeys) $("keys").innerHTML = shownKeys = html;
}
function renderList() {
  const v = S.v,
    box = $("list"),
    at = v + S.folder,
    top = box.scrollTop;
  if (v === "homebrew" || v === "store") return storePaint();
  if (v === "files") rows = fileRows();
  else if (v === "titles") rows = titleRows();
  else if (v === "activity") rows = Object.values(activityItems()).flat();
  else rows = [];
  if (rows.length && !curRow() && v !== "activity") S.cursor[v] = keyOf(rows[0]);
  for (const key of S.sel) if (!rows.some((r) => keyOf(r) === key)) S.sel.delete(key);
  box.innerHTML = lists[v] ? lists[v]() : "";
  box.classList.toggle("ticks", S.sel.size > 0);
  box.scrollTop = box.dataset.at === at ? top : 0;
  box.dataset.at = at;
  $("foot").hidden = !feet[v];
  $("foot").innerHTML = feet[v] ? feet[v]() : "";
  renderPane();
}
function renderMain() {
  $("bar").innerHTML = bars[S.v] ? bars[S.v]() : "";
  const path = $("bar").querySelector(".crumbs");
  if (path) path.scrollLeft = path.scrollWidth;
  renderList();
}
function paintSel() {
  const body = $("list").querySelector("tbody"),
    all = $("list").querySelector(".all");
  if (body) [...body.rows].forEach((tr, n) => {
    const key = keyOf(rows[n]);
    tr.setAttribute("aria-selected", S.sel.has(key));
    tr.classList.toggle("cur", key === S.cursor[S.v]);
  });
  if (all) all.setAttribute("aria-checked", rows.length > 0 && rows.every((r) => S.sel.has(keyOf(r))));
  $("list").classList.toggle("ticks", S.sel.size > 0);
  $("foot").innerHTML = feet[S.v] ? feet[S.v]() : "";
  renderPane();
}
let navWired = false,
  tabShown = false;
function tabEdges() {
  const bar = $("tabs");
  bar.classList.toggle("fl", bar.scrollLeft > 1);
  bar.classList.toggle("fr", bar.scrollLeft + bar.clientWidth < bar.scrollWidth - 1);
}
// Keeps nav buttons and scroll position across redraws.
function fillNav(box, list, here) {
  const titles = S.info && S.info.titles ? String(S.info.titles) : "",
    active = activeNow ? String(activeNow) : "";
  if (!box.children.length) {
    box.innerHTML = list
      .map(
        ([v, label, ic]) =>
          `<button class="si" data-a="view" data-v="${v}" aria-current="${here === v}">${icon(ic)}<span>${esc(label)}</span>${v === "activity" ? `<i class="cnt a">${active}</i>` : v === "titles" ? `<i class="cnt q">${titles}</i>` : ""}</button>`,
      )
      .join("");
  }
  for (const b of box.children) {
    const v = b.dataset.v;
    b.setAttribute("aria-current", String(here === v));
    if (v === "activity" || v === "titles") {
      const c = b.querySelector(".cnt");
      if (c) c.textContent = v === "activity" ? active : titles;
    }
  }
}
function renderNav() {
  if (!navWired) {
    navWired = true;
    $("tabs").addEventListener("scroll", tabEdges, { passive: true });
    window.addEventListener?.("resize", tabEdges);
  }
  fillNav($("views"), views, S.v);
  fillNav($("tabs"), tabs, S.v === "log" ? "system" : S.v);
  tabEdges();
}
function renderStatus() {
  const i = S.info,
    place = S.lost ? T.web_unreachable : i ? address(i) + (i.host ? " · " + i.host : "") : T.web_connecting;
  $("stat").classList.toggle("off", !!S.lost);
  $("stat").innerHTML =
    `<span class="nm"><b>${esc(C.name)}</b><span class="m">${esc(i ? i.version : "")}</span></span>` +
    `<button class="hx ad" data-a="view" data-v="system"><i class="dot"></i>${esc(place)}</button>` +
    (!i
      ? ""
      : `<button class="hx" data-a="view" data-v="system">${esc(T.gauge_devices)} ${i.devices}</button>` +
        `<span class="wi" aria-label="${esc(T.gauge_wifi + " " + fill(T.diag_wifi_bars, count(i.wifi)))}">${signal(i.wifi)}</span>` +
        (i.battery == null ? "" : `<span aria-label="${esc(T.gauge_battery)}">${icon("bat")}${esc(charge(i))}</span>`) +
        `<button class="hx" data-a="cd" data-v="/">${esc(T.gauge_sd_card)} ${esc(fill(T.files_free, size(i.sd.free)))}</button>` +
        `<span class="hx">${esc(T.gauge_receive)} ${speed(rates.rx)}</span><span class="hx">${esc(T.gauge_send)} ${speed(rates.tx)}</span>` +
        (i.debug ? `<span class="badge">${esc(T.status_debug)}</span>` : "") +
        (i.nand_access ? `<span class="badge e">${i.nand_locked ? icon("lock") : ""}<span class="wide">${esc(T.nand_pill)}</span><span class="narrow">${esc(T.nand_pill_short)}</span></span>` : "") +
        (i.log ? `<button class="hx ln mono" data-a="view" data-v="log">${esc(i.log.time + " " + i.log.text)}</button>` : "") +
        `<span class="tc">${esc(i.clock)}</span>`);
}
function renderSide() {
  const i = S.info,
    here = storeOf(S.folder);
  const store = (r) => {
    const space = i && (r === "/" ? i.sd : storeNames[r.slice(1)][2] && i.nand);
    return (
      `<button class="si st" data-a="cd" data-v="${esc(r)}" aria-current="${S.v === "files" && here === r}">${icon(r === "/" ? "sd" : storeNames[r.slice(1)][1])}` +
      `<span class="sx"><b>${esc(storeLabel(r))}</b>` +
      (space ? `<small>${esc(fill(T.files_free, size(space.free)))}</small>${meter(space.total - space.free, space.total)}` : "") +
      (r === "/!card" && i && i.gamecard ? `<small>${esc(i.gamecard.name)}</small>` : "") +
      `</span></button>`
    );
  };
  $("stores").innerHTML = ["/", ...S.roots].map(store).join("");
  const place = (p) =>
    `<button class="si pl${absent(p) ? " dim" : ""}" data-a="cd" data-v="${esc(p)}" aria-current="${S.v === "files" && S.folder === p}">` +
    `${icon("folder")}<span>${esc(placeLabel(p))}</span><small>${esc(storeOf(p) === "/" ? parentOf(p) : storeLabel(storeOf(p)))}</small></button>`;
  $("places").innerHTML = places.length ? `<h6 class="lbl">${esc(T.web_places)}</h6>` + places.map(place).join("") : "";
  $("version").textContent = i ? i.version : "";
}
function renderDock() {
  const full = S.v === "activity" || S.v === "log",
    tab = full ? S.v : S.dock;
  $("dock").classList.toggle("min", !full && S.min);
  for (const b of document.querySelectorAll(".dt")) b.setAttribute("aria-selected", b.dataset.v === tab);
  $("acts").hidden = tab !== "activity";
  $("logLines").hidden = tab !== "log";
  $("logBar").hidden = S.v !== "log";
  if (S.v === "log") renderLogBar();
  renderActivity();
}
function render() {
  root.dataset.v = S.v;
  renderNav();
  renderMain();
  renderDock();
  renderStatus();
  renderSide();
}
function show(v) {
  if (v === "home" && !narrow.matches) v = "files";
  const changed = v !== S.v;
  if (changed) {
    S.sel.clear();
    S.open = false;
  }
  S.v = v;
  render();
  if (narrow.matches) {
    if (changed || !tabShown) {
      $("tabs").querySelector('[aria-current="true"]')?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
      tabShown = true;
    }
    tabEdges();
  } else tabShown = false;
  if (v === "titles") loadTitles();
  if (v === "homebrew" || v === "store") storeOpen();
  if (activityShown() || logShown() || v === "system") poll();
  remoteFollow();
}
