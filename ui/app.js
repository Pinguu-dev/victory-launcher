"use strict";

const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => [...r.querySelectorAll(s)];
const bridge = window.ipc;
const wait = ms => new Promise(r => setTimeout(r, ms));
const BY_KEY = Object.fromEntries(ITEMS.map(it => [it.key, it]));
const CHEV_L = `<svg viewBox="0 0 24 24"><path d="M14.5 6l-6 6 6 6"/></svg>`;
const CHEV_R = `<svg viewBox="0 0 24 24"><path d="M9.5 6l6 6-6 6"/></svg>`;
const UNDO = `<svg viewBox="0 0 24 24"><path d="M4 9h11a5 5 0 0 1 0 10H9"/><path d="M8 5L4 9l4 4"/></svg>`;
const QUICK = [
  ["VICTORY_MENU_CONSOLE", "Console"],
  ["VICTORY_MENU_DLSS", "DLSS"],
  ["VICTORY_MENU_FRAMEGEN", "Frame gen"],
  ["VICTORY_MENU_FPS", "FPS cap"],
  ["VICTORY_BVH_BUILDER", "Ray tracing"],
];
const PHASES = ["Translate shaders", "Build pipelines", "Pipeline library"];
const WEIGHTS = [0.6, 0.3, 0.1];

const state = {
  config: null, settings: {}, settingsPath: "", scan: null, gpus: [], gpusKnown: false,
  running: null, version: "", booted: false, pending: null, cat: "display", query: "",
};

function send(cmd, data = {}) {
  if (bridge) bridge.postMessage(JSON.stringify({ cmd, ...data }));
  else demo(cmd, data);
}

window.__victory = msg => {
  const handler = handlers[msg.type];
  if (handler) handler(msg);
};

const handlers = {
  state(msg) {
    const first = !state.config;
    const dirChanged = state.config && state.config.game_dir !== msg.config.game_dir;
    const settingsChanged = JSON.stringify(state.settings) !== JSON.stringify(msg.settings || {});
    state.config = msg.config;
    state.settings = msg.settings || {};
    state.settingsPath = msg.settings_path || "";
    state.scan = msg.scan;
    state.version = msg.version;
    if (msg.gpus && msg.gpus.length) { state.gpus = msg.gpus; state.gpusKnown = true; }
    if (msg.running && !state.running) state.running = { kind: msg.running.kind, pid: msg.running.pid, since: Date.now() - msg.running.seconds * 1000 };
    if (first) return boot();
    renderBuild(state.pending === "rescan" || dirChanged);
    renderDir();
    if (settingsChanged) refreshSettings();
    renderDock();
    if (document.body.classList.contains("modal-open") && msg.scan.ok) {
      closeModal();
      toast("Folder set", msg.config.game_dir);
    } else if (state.pending === "rescan") {
      toast("Rescanned", msg.scan.ok ? `${msg.config.build} is ready` : msg.scan.problem, msg.scan.ok ? "" : "warn");
    } else if (dirChanged) {
      toast("Folder set", msg.config.game_dir);
    }
    state.pending = null;
  },
  gpus(msg) {
    state.gpus = msg.list || [];
    state.gpusKnown = true;
    renderGpu();
    if (state.cat === "display" && document.body.classList.contains("settings-open")) renderSetList(false);
  },
  picked(msg) {
    const input = $("#pathInput");
    input.value = msg.path;
    input.focus();
    $("#pathError").textContent = "";
  },
  dir_invalid(msg) {
    $("#pathError").textContent = msg.reason;
    shake($("#modal .modal-card"));
  },
  saved() {
    flash($("#quickSaved"));
    flash($("#setSaved"));
  },
  save_failed(msg) {
    toast("Could not save", msg.reason, "error", 6000);
  },
  reset_done() {
    toast("Settings reset", "Every F1 setting is back to its default.");
  },
  notice(msg) {
    toast(msg.title, msg.text, "warn", 6000);
  },
  launched(msg) {
    state.running = { kind: msg.kind, pid: msg.pid, since: Date.now() };
    if (msg.kind === "play") toast("Game started", `${state.config.build} · PID ${msg.pid}`);
    renderDock();
  },
  launch_failed(msg) {
    state.running = null;
    if (msg.kind === "preload") closeCompile(true);
    setPlay("idle");
    setStatus("error", msg.kind === "clear" ? "Could not clear" : "Start failed", msg.reason, "");
    toast(msg.kind === "clear" ? "Could not clear the cache" : "Start failed", msg.reason, "error", 6000);
  },
  lines(msg) {
    if (msg.kind === "preload") msg.lines.forEach(compileLine);
  },
  exited(msg) {
    const was = state.running;
    state.running = null;
    const played = clock(msg.seconds);
    setPlay("idle");
    if (msg.kind === "clear") {
      if (msg.code === 0) { toast("Shader cache cleared", "The next start builds every shader again."); renderDock(); }
      else { setStatus("error", "Clearing failed", `Exit code ${msg.code}. The last log tells why.`, ""); toast("Clearing failed", `Exit code ${msg.code}`, "error", 6000); }
      return;
    }
    if (msg.kind === "preload" && cp.active && !cp.gameStarted) {
      closeCompile(true);
      setStatus(msg.code === 0 ? "idle" : "error", "Preload stopped", "What was built is kept. The next preload continues from there.", played);
      toast("Preload stopped", `After ${played}. Finished shaders are kept.`, "warn");
      return;
    }
    if (cp.active) closeCompile(true);
    if (msg.code === 0 || !was) {
      setStatus("idle", "Game closed", `Played ${played}. Ready for the next round.`, played);
      toast("Game closed", `Session ${played}`);
    } else {
      setStatus("error", `Exited with code ${msg.code}`, "The console window or the last log shows what happened.", played);
      toast(`Exited with code ${msg.code}`, `After ${played}`, "error", 6000);
    }
  },
};

function item(key) { return BY_KEY[key]; }

function value(key) {
  if (key in state.settings) return state.settings[key];
  const it = item(key);
  return it ? it.def : "";
}

function options(it) {
  let opts = it.values.slice();
  if (it.gpu) opts = opts.concat(state.gpus.map(g => [g, g]));
  const cur = value(it.key);
  if (!opts.some(([v]) => v === cur)) opts.push([cur, cur || "Off"]);
  return opts;
}

function labelOf(key) {
  const it = item(key);
  const cur = value(key);
  const hit = options(it).find(([v]) => v === cur);
  return hit ? hit[1] : cur;
}

function visible(it) { return !it.when || it.when(Object.fromEntries(ITEMS.map(i => [i.key, value(i.key)]))); }
function changed(it) { return value(it.key) !== it.def; }
function seriesS() { return value("VICTORY_MENU_CONSOLE") === "series-s"; }
function upscaled(mode) { return mode !== "off" && mode !== "dlaa"; }

function setRaw(key, v) {
  state.settings[key] = v;
  send("set_setting", { key, value: v });
}

function set(key, v, from) {
  if (value(key) === v && key in state.settings) return;
  setRaw(key, v);
  let linked = false;
  const modeFor = size => (S_SIZES.find(([s]) => s === size) || [])[1];
  if (seriesS() && (key === "VICTORY_MENU_S_RES" || key === "VICTORY_MENU_CONSOLE") && upscaled(value("VICTORY_MENU_DLSS"))) {
    const mode = modeFor(value("VICTORY_MENU_S_RES"));
    if (mode && mode !== value("VICTORY_MENU_DLSS")) { setRaw("VICTORY_MENU_DLSS", mode); linked = true; }
  }
  if (seriesS() && key === "VICTORY_MENU_DLSS" && upscaled(v)) {
    const size = (S_SIZES.find(([, m]) => m === v) || [])[0];
    if (size && size !== value("VICTORY_MENU_S_RES")) { setRaw("VICTORY_MENU_S_RES", size); linked = true; }
  }
  renderChips(true);
  renderCatCounts();
  if (from !== "quick" || linked) renderQuick();
  if (from !== "page" || linked || key === "VICTORY_MENU_CONSOLE") renderSetList(false);
  else decorateRow(key);
  if (key === "VICTORY_ADAPTER") renderGpu();
}

function refreshSettings() {
  renderQuick();
  renderChips(true);
  renderCatCounts();
  renderGpu();
  if (document.body.classList.contains("settings-open")) renderSetList(false);
}

async function boot() {
  const checks = state.scan.checks;
  await wait(900);
  for (let i = 0; i < checks.length; i++) {
    step(`Checking ${checks[i].label.toLowerCase()}`, 20 + Math.round(((i + 1) / checks.length) * 70));
    await wait(320);
  }
  step(state.scan.ok ? "Ready" : "Game folder needed", 100);
  await wait(500);
  renderDir();
  renderBuild(false);
  renderGpu();
  renderQuick();
  renderChips(false);
  renderCats();
  renderDock();
  document.body.classList.remove("booting");
  document.body.classList.add("ready");
  state.booted = true;
  startCarousel();
  if (!state.scan.ok) setTimeout(openModal, 1100);
}

function step(text, pct) {
  const el = $("#spStep");
  el.style.opacity = 0;
  setTimeout(() => { el.textContent = text; el.style.opacity = 1; }, 160);
  $("#spBar").style.width = pct + "%";
  countTo($("#spPct"), pct, "%");
}

function countTo(el, to, suffix = "") {
  const from = parseInt(el.textContent, 10) || 0;
  const t0 = performance.now();
  const tick = now => {
    const k = Math.min(1, (now - t0) / 500);
    el.textContent = Math.round(from + (to - from) * (1 - Math.pow(1 - k, 3))) + suffix;
    if (k < 1) requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
}

function renderDir() {
  const dir = state.config.game_dir;
  $("#dirText").textContent = dir || "No folder chosen";
  $("#dirChip").title = dir ? `${dir} · click to change` : "Choose the game folder";
  $("#modalBuild").textContent = state.config.build;
}

function renderBuild(again) {
  const b = state.scan.build;
  $("#buildName").textContent = (b.name || state.config.build).replace(/\.exe$/i, "");
  $("#buildMeta").textContent = b.found ? `${b.size_mb.toFixed(1)} MB · built ${when(b.modified)}` : "Not in the game folder";
  const list = $("#checkList");
  list.innerHTML = "";
  state.scan.checks.forEach((c, i) => {
    const li = document.createElement("li");
    li.className = "check" + (c.ok ? " ok" : "");
    li.title = c.note || "";
    li.innerHTML = `<i></i><span></span>`;
    $("span", li).textContent = c.label === "F1 settings" ? `F1 · ${c.note}` : c.label;
    list.appendChild(li);
    setTimeout(() => li.classList.add("in"), (again || state.booted ? 80 : 900) + i * 90);
  });
}

function renderGpu() {
  const chosen = value("VICTORY_ADAPTER");
  const el = $("#gpuName");
  if (chosen) el.textContent = chosen;
  else if (state.gpus.length) el.textContent = state.gpus[0] + (state.gpus.length > 1 ? ` (+${state.gpus.length - 1})` : "");
  else el.textContent = state.gpusKnown ? "No graphics card found" : "Detecting graphics card…";
}

function h(tag, cls, text) {
  const el = document.createElement(tag);
  if (cls) el.className = cls;
  if (text !== undefined) el.textContent = text;
  return el;
}

function toggleKind(it) {
  if (it.values.length !== 2) return null;
  const on = it.values.find(([, l]) => l === "On");
  const off = it.values.find(([, l]) => l === "Off");
  return on && off ? { on: on[0], off: off[0] } : null;
}

function control(it, onPick, compact) {
  const cur = value(it.key);
  const tk = toggleKind(it);
  if (tk) {
    const lab = h("label", "toggle");
    lab.innerHTML = `<input type="checkbox"><i></i>`;
    const input = $("input", lab);
    input.checked = cur === tk.on;
    input.addEventListener("change", () => onPick(input.checked ? tk.on : tk.off));
    return lab;
  }
  const opts = options(it);
  if (it.slider) {
    const box = h("div", "slider");
    box.innerHTML = `<input type="range" min="0" step="1"><b></b>`;
    const input = $("input", box), out = $("b", box);
    input.max = opts.length - 1;
    input.value = Math.max(0, opts.findIndex(([v]) => v === cur));
    const paint = () => { out.textContent = opts[input.value][1]; input.style.setProperty("--fill", (input.value / (opts.length - 1)) * 100 + "%"); };
    paint();
    input.addEventListener("input", paint);
    input.addEventListener("change", () => onPick(opts[input.value][0]));
    return box;
  }
  const chars = opts.reduce((n, [, l]) => n + l.length, 0);
  if (!compact && opts.length <= 4 && chars <= 30) {
    const seg = h("div", "seg");
    seg.innerHTML = `<i class="pill"></i>`;
    opts.forEach(([v, l]) => {
      const b = h("button", v === cur ? "on" : "", l);
      b.addEventListener("click", () => {
        if (b.classList.contains("on")) return;
        $$("button", seg).forEach(x => x.classList.toggle("on", x === b));
        placePill(seg, true);
        onPick(v);
      });
      seg.appendChild(b);
    });
    requestAnimationFrame(() => placePill(seg, false));
    return seg;
  }
  return stepper(opts, cur, onPick, !compact && chars > 60);
}

function stepper(opts, cur, onPick, wide) {
  const el = h("div", "stepper" + (wide ? " wide" : ""));
  el.innerHTML = `<button aria-label="Previous">${CHEV_L}</button><div class="val"><span></span></div><button aria-label="Next">${CHEV_R}</button>`;
  let i = Math.max(0, opts.findIndex(([v]) => v === cur));
  $(".val span", el).textContent = opts[i][1];
  const move = d => {
    i = (i + d + opts.length) % opts.length;
    const val = $(".val", el);
    const s = h("span", d > 0 ? "in-r" : "in-l", opts[i][1]);
    val.innerHTML = "";
    val.appendChild(s);
    onPick(opts[i][0]);
  };
  const [prev, next] = $$("button", el);
  prev.addEventListener("click", () => move(-1));
  next.addEventListener("click", () => move(1));
  return el;
}

function placePill(seg, animate) {
  const pill = $(".pill", seg);
  const on = $("button.on", seg);
  if (!on) { pill.style.opacity = 0; return; }
  if (!animate) pill.style.transition = "none";
  pill.style.opacity = 1;
  pill.style.left = on.offsetLeft + "px";
  pill.style.width = on.offsetWidth + "px";
  if (!animate) requestAnimationFrame(() => { pill.style.transition = ""; });
}

function renderQuick() {
  const box = $("#quickList");
  box.innerHTML = "";
  QUICK.forEach(([key, label]) => {
    const row = h("div", "qrow");
    row.appendChild(h("span", "", label));
    row.appendChild(control(item(key), v => set(key, v, "quick"), true));
    box.appendChild(row);
  });
}

function renderChips(animate) {
  const fg = value("VICTORY_MENU_FRAMEGEN");
  const picture = seriesS() ? labelOf("VICTORY_MENU_S_RES").replace(/ \(.*\)$/, "") : labelOf("VICTORY_MENU_RES");
  const list = [
    ["Console", seriesS() ? "Series S" : "Series X", seriesS()],
    ["Picture", picture, changed(item(seriesS() ? "VICTORY_MENU_S_RES" : "VICTORY_MENU_RES"))],
    ["DLSS", labelOf("VICTORY_MENU_DLSS"), changed(item("VICTORY_MENU_DLSS"))],
    ["FG", fg !== "0" ? `${fg}× · ${labelOf("VICTORY_MENU_FG_TYPE")}` : "Off", fg !== "0"],
    ["FPS", labelOf("VICTORY_MENU_FPS"), changed(item("VICTORY_MENU_FPS"))],
    ["RT", value("VICTORY_BVH_BUILDER") === "1" ? "On" : "Off", value("VICTORY_BVH_BUILDER") === "1"],
  ];
  const box = $("#chips");
  const old = $$(".chip", box).map(x => x.textContent);
  box.innerHTML = "";
  list.forEach(([k, v, hot], i) => {
    const el = h("span", "chip" + (hot ? " hot" : ""));
    el.innerHTML = `<b></b><span></span>`;
    $("b", el).textContent = k;
    $("span", el).textContent = v;
    if (animate && old[i] !== el.textContent) el.classList.add("pop");
    box.appendChild(el);
  });
}

function renderCats() {
  const nav = $("#cats");
  nav.innerHTML = `<i class="cat-pill"></i>`;
  CATEGORIES.forEach(c => {
    const b = h("button", "cat" + (c.id === state.cat ? " on" : ""));
    b.dataset.cat = c.id;
    b.innerHTML = `<svg viewBox="0 0 24 24"><path d="${c.icon}"/></svg><span></span><em></em>`;
    $("span", b).textContent = c.label;
    b.addEventListener("click", () => pickCat(c.id));
    nav.appendChild(b);
  });
  renderCatCounts();
}

function renderCatCounts() {
  $$("#cats .cat").forEach(b => {
    const n = ITEMS.filter(it => it.cat === b.dataset.cat && visible(it) && changed(it)).length;
    const em = $("em", b);
    em.textContent = n || "";
    em.classList.toggle("on", n > 0);
    em.title = n ? `${n} changed from the default` : "";
  });
}

function placeCatPill(animate) {
  const pill = $("#cats .cat-pill");
  const on = $(`#cats .cat[data-cat="${state.cat}"]`);
  if (!pill) return;
  if (!on || state.query) { pill.style.opacity = 0; return; }
  if (!animate) pill.style.transition = "none";
  pill.style.opacity = 1;
  pill.style.top = on.offsetTop + "px";
  pill.style.height = on.offsetHeight + "px";
  if (!animate) requestAnimationFrame(() => { pill.style.transition = ""; });
}

function pickCat(id) {
  state.cat = id;
  state.query = "";
  $("#search").value = "";
  $$("#cats .cat").forEach(b => b.classList.toggle("on", b.dataset.cat === id));
  placeCatPill(true);
  renderSetList(true);
}

function escapeHtml(s) {
  return s.replace(/[&<>"]/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", "\"": "&quot;" }[c]));
}

function marked(text) {
  const safe = escapeHtml(text);
  if (!state.query) return safe;
  const q = escapeHtml(state.query).replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return safe.replace(new RegExp(q, "gi"), m => `<mark>${m}</mark>`);
}

function renderSetList(animate) {
  const list = $("#setList");
  const q = state.query.toLowerCase();
  const cat = CATEGORIES.find(c => c.id === state.cat);
  if (q) {
    $("#catTitle").textContent = "Search";
    $("#catSub").textContent = `Results for “${state.query}”`;
  } else {
    $("#catTitle").textContent = cat.label;
    $("#catSub").textContent = cat.sub;
  }
  const top = list.scrollTop;
  list.innerHTML = "";
  let i = 0;
  const add = row => {
    row.style.setProperty("--i", i++);
    if (!animate) row.classList.add("static");
    list.appendChild(row);
  };
  if (!q && state.cat === "launcher") launcherRows().forEach(add);
  else {
    const shown = ITEMS.filter(it => visible(it) && (q
      ? (it.label + " " + it.about + " " + it.key).toLowerCase().includes(q)
      : it.cat === state.cat));
    if (!shown.length) list.appendChild(h("p", "none", "No setting matches."));
    shown.forEach(it => add(settingRow(it)));
  }
  list.scrollTop = animate ? 0 : top;
}

function settingRow(it) {
  const row = h("div", "row");
  row.dataset.key = it.key;
  row.innerHTML = `<div class="row-text"><b></b><p></p></div><div class="row-ctrl"><button class="undo" title="Back to the default">${UNDO}</button></div>`;
  const title = $("b", row);
  title.innerHTML = marked(it.label);
  if (state.query) title.appendChild(h("em", "tagline cat-tag", CATEGORIES.find(x => x.id === it.cat).label));
  if (it.live) title.appendChild(h("em", "tagline live", "Live in game"));
  title.appendChild(h("em", "tagline changed", "Changed"));
  $("p", row).innerHTML = marked(it.about);
  const ctrl = $(".row-ctrl", row);
  if (it.bindings) {
    const b = h("button", "ghost", "Edit keys");
    b.addEventListener("click", () => send("open_bindings"));
    ctrl.appendChild(b);
  }
  ctrl.appendChild(control(it, v => set(it.key, v, "page"), false));
  $(".undo", row).addEventListener("click", () => set(it.key, it.def, "reset"));
  decorate(row, it);
  return row;
}

function decorate(row, it) {
  const c = changed(it);
  $(".tagline.changed", row).style.display = c ? "" : "none";
  $(".undo", row).classList.toggle("on", c);
}

function decorateRow(key) {
  const row = $(`#setList .row[data-key="${key}"]`);
  if (row) decorate(row, item(key));
}

function launcherRows() {
  const c = state.config;
  const rows = [];
  const row = (label, about, ctrl) => {
    const r = h("div", "row");
    r.innerHTML = `<div class="row-text"><b></b><p></p></div><div class="row-ctrl"></div>`;
    $("b", r).textContent = label;
    $("p", r).textContent = about;
    [].concat(ctrl).forEach(x => $(".row-ctrl", r).appendChild(x));
    rows.push(r);
  };
  const text = (key, placeholder) => {
    const input = h("input", "input text-input");
    input.spellcheck = false;
    input.placeholder = placeholder;
    input.value = c[key] || "";
    input.addEventListener("input", () => { c[key] = input.value; saveLauncher(key === "build"); });
    return input;
  };
  const toggle = key => {
    const lab = h("label", "toggle");
    lab.innerHTML = `<input type="checkbox"><i></i>`;
    const input = $("input", lab);
    input.checked = !!c[key];
    input.addEventListener("change", () => { c[key] = input.checked; saveLauncher(false); });
    return lab;
  };
  const button = (label, cmd, cls = "ghost") => {
    const b = h("button", cls, label);
    b.addEventListener("click", typeof cmd === "function" ? cmd : () => send(cmd));
    return b;
  };
  row("Build", "The VIctory executable in the game folder that the launcher starts.", text("build", "victory-pr.exe"));
  row("Console window", "Show the game's console window with its log when you press Play.", toggle("show_console"));
  row("Small caches", "Smaller upload and buffer pools for PCs with less memory.", toggle("small_caches"));
  row("Extra arguments", "Added after play <game>, for example --set VICTORY_X=1.", text("extra_args", "--set VICTORY_X=1"));
  row("Files", "The F1 settings file, the folder it lives in, and the log of the last preload or start.", [
    button("Settings file", "open_settings_file"), button("Folder", "open_home"), button("Last log", "open_log"),
  ]);
  row("Shader cache", "Deletes every translated shader and pipeline. The next start or preload builds them again.", button("Clear cache", clearShaders, "ghost danger"));
  return rows;
}

let launcherTimer = 0;
function saveLauncher(rescan) {
  clearTimeout(launcherTimer);
  launcherTimer = setTimeout(() => {
    send("save_launcher", { config: state.config });
    handlers.saved();
  }, rescan ? 600 : 250);
}

function openSettings(cat) {
  if (cat) { state.cat = cat; state.query = ""; $("#search").value = ""; }
  $$("#cats .cat").forEach(b => b.classList.toggle("on", b.dataset.cat === state.cat));
  $("#setFile").textContent = state.settingsPath || "–";
  $("#setFile").title = "Open in Notepad";
  renderCatCounts();
  renderSetList(true);
  document.body.classList.add("settings-open");
  $("#settings").setAttribute("aria-hidden", "false");
  requestAnimationFrame(() => placeCatPill(false));
}

function closeSettings() {
  document.body.classList.remove("settings-open");
  $("#settings").setAttribute("aria-hidden", "true");
}

function openModal() {
  closeSettings();
  $("#pathInput").value = state.config.game_dir || "";
  $("#pathError").textContent = "";
  document.body.classList.add("modal-open");
  setTimeout(() => $("#pathInput").focus(), 300);
}

function closeModal() {
  document.body.classList.remove("modal-open");
}

let confirmed = null;
function ask(title, text, yes, then) {
  $("#cfTitle").textContent = title;
  $("#cfText").textContent = text;
  $("#cfYes").textContent = yes;
  confirmed = then;
  document.body.classList.add("confirm-open");
  setTimeout(() => $("#cfYes").focus(), 200);
}

function closeAsk() {
  document.body.classList.remove("confirm-open");
  confirmed = null;
}

function clearShaders() {
  if (state.running) return toast("Not now", "Close the game first.", "warn");
  ask("Clear the shader cache?", "Every translated shader and pipeline is deleted. The next start or preload has to build them all again, which takes a while.", "Clear cache", () => {
    setStatus("busy", "Clearing shader cache", "Deleting the shaders and pipelines folders…", "");
    send("clear_shaders");
  });
}

function setStatus(kind, title, sub, meta) {
  $("#status").dataset.state = kind;
  $("#stTitle").textContent = title;
  $("#stSub").textContent = sub;
  $("#stMeta").textContent = meta || "";
  if (kind !== "compiling") $("#dockBar").style.width = "";
}

function setPlay(mode) {
  const btn = $("#btnPlay");
  btn.classList.toggle("busy", mode === "busy");
  btn.classList.toggle("running", mode === "running");
  btn.classList.remove("holding");
  const text = { idle: "PLAY", busy: "STARTING…", running: "HOLD TO STOP" }[mode];
  const lab = $("#playLabel");
  if (lab.textContent !== text) lab.innerHTML = `<b>${text}</b>`;
  btn.disabled = mode === "idle" && !(state.scan && state.scan.ok);
  $("#btnPreload").disabled = mode !== "idle" || !(state.scan && state.scan.ok);
}

let clockTimer = 0;
function renderDock() {
  clearInterval(clockTimer);
  $("#stRight").textContent = `Launcher v${state.version}`;
  if (state.running && state.running.kind !== "clear") {
    setPlay("running");
    const tick = () => {
      if (cp.active && !cp.gameStarted) return dockCompile();
      setStatus("running", "Game running", `${state.config.build} · PID ${state.running.pid} · hold the button to stop`, clock((Date.now() - state.running.since) / 1000));
    };
    tick();
    clockTimer = setInterval(tick, 1000);
    return;
  }
  if (state.running) return;
  setPlay("idle");
  if (!state.scan.ok) setStatus("error", "Check the game folder", state.scan.problem, "");
  else setStatus("idle", "Ready to play", `${state.config.build} · ${state.config.game_dir}`, "");
}

const cp = { active: false };
function resetCompile() {
  Object.assign(cp, {
    active: true, hidden: false, gameStarted: false, started: Date.now(), phase: -1,
    frac: [0, 0, 0], done: [false, false, false], total: [0, 0, 0], count: [0, 0, 0],
    eta: null, etaAt: 0, rate: "", timer: 0, streamTimer: 0, lastPct: 0,
  });
}

function openCompile() {
  resetCompile();
  $("#compile").classList.remove("done");
  $("#cpTitle").textContent = "Getting ready";
  $("#cpSub").textContent = "Starting the build and reading the game files…";
  $("#cpLog").innerHTML = "";
  $("#cpPct").textContent = "0";
  $("#cpPhaseShort").textContent = "Step 1 of 3";
  $("#cpEta").textContent = "–";
  $("#cpRate").textContent = "–";
  $("#cpCount").textContent = "–";
  $("#cpElapsed").textContent = "0:00";
  $("#cpBar").style.width = "0%";
  $("#cpCancel").textContent = "Cancel";
  $("#ringFg").style.strokeDashoffset = "";
  $(".ring").classList.add("spin");
  $$("#phases li").forEach((li, i) => { li.className = ""; $(`#ph${i}`).textContent = "Waiting"; });
  $("#compile").setAttribute("aria-hidden", "false");
  document.body.classList.add("compile-open");
  cp.timer = setInterval(compileTick, 1000);
  cp.streamTimer = setInterval(spawnStream, 140);
}

function closeCompile(now) {
  clearInterval(cp.timer);
  clearInterval(cp.streamTimer);
  cp.active = false;
  document.body.classList.remove("compile-open");
  $("#compile").setAttribute("aria-hidden", "true");
  $("#status").classList.remove("clickable");
  if (!now) renderDock();
}

function hideCompile() {
  cp.hidden = true;
  document.body.classList.remove("compile-open");
  $("#status").classList.add("clickable");
  dockCompile();
}

function showCompile() {
  if (!cp.active || cp.gameStarted) return;
  cp.hidden = false;
  $("#status").classList.remove("clickable");
  document.body.classList.add("compile-open");
}

function phaseStart(n, detail) {
  for (let i = 0; i < n; i++) if (!cp.done[i]) phaseDone(i, null);
  if (cp.phase === n) return;
  cp.phase = n;
  cp.eta = null;
  cp.rate = "";
  $(".ring").classList.add("spin");
  $(`#phases li[data-phase="${n}"]`).className = "active";
  $(`#ph${n}`).textContent = detail || "Starting…";
  $("#cpTitle").textContent = PHASES[n];
}

function phaseDone(n, detail) {
  cp.done[n] = true;
  cp.frac[n] = 1;
  $(`#phases li[data-phase="${n}"]`).className = "done";
  if (detail !== null) $(`#ph${n}`).textContent = detail || "Done";
  else if ($(`#ph${n}`).textContent === "Waiting") $(`#ph${n}`).textContent = "Nothing to do";
  if (cp.phase === n) { cp.eta = 0; cp.etaAt = Date.now(); $(".ring").classList.remove("spin"); }
}

function progress(n, frac, secs, count, total, unit) {
  phaseStart(n);
  $(".ring").classList.remove("spin");
  cp.frac[n] = Math.max(cp.frac[n], Math.min(1, frac));
  cp.count[n] = count;
  cp.total[n] = total;
  if (frac > 0.005 && secs > 0) {
    const fresh = secs * (1 - frac) / frac;
    const shown = cp.eta === null ? fresh : Math.max(0, cp.eta - (Date.now() - cp.etaAt) / 1000);
    cp.eta = shown * 0.55 + fresh * 0.45;
    cp.etaAt = Date.now();
  }
  if (secs > 0) cp.rate = `${fmtNum(count / secs)}/s`;
  $(`#ph${n}`).textContent = total ? `${fmtNum(count)} of ${fmtNum(total)} ${unit}` : `${fmtNum(count)} ${unit}`;
}

const RX = {
  translate: /^(\d+) shaders in the cache, file (\d+) of (\d+) \((\d+) %, (\d+) % of bytes\), (\d+) s/,
  translated: /^(\d+) shaders in the cache, (\d+) do not translate, (\d+) s/,
  warmup: /^Pipeline warm-up:/,
  warmHead: /^(\d+) pipelines known, (\d+) made before .*; (\d+) to make, (\d+) processes/,
  warmStep: /^(\d+) of (\d+), (\d+) s$/,
  warmDone: /^(\d+) made in (\d+) s/,
  libHead: /^(?:into the pipeline library: (\d+) pipelines|host pipeline library: making (\d+) pipelines)/,
  libStep: /^(\d+) of (\d+) in the library, (\d+) s/,
  libDone: /^(?:(\d+) of (\d+) in the pipeline library in (\d+) s|host pipeline library: (\d+) of (\d+) stored and marked, (\d+) s)/,
  ok: /^Shaders preloaded in ([\d.]+) min/,
  stopped: /^The preload (stopped|did not start)/,
};

function compileLine(line) {
  if (!cp.active || cp.gameStarted) return;
  const text = line.replace(/\x1b\[[0-9;]*m/g, "").trim();
  logLine(text);
  let m;
  if ((m = text.match(RX.translate))) {
    progress(0, Number(m[5]) / 100, Number(m[6]), Number(m[1]), 0, "shaders");
    $("#ph0").textContent = `${fmtNum(Number(m[1]))} shaders · file ${m[2]} of ${m[3]}`;
    $("#cpSub").textContent = `Translating the game's shaders for your card, file ${m[2]} of ${m[3]}.`;
  } else if ((m = text.match(RX.translated))) {
    phaseStart(0);
    phaseDone(0, `${fmtNum(Number(m[1]))} shaders in ${clock(Number(m[3]))}`);
  } else if (RX.warmup.test(text)) {
    phaseStart(1, "Looking for pipelines…");
    $("#cpSub").textContent = "Building the pipelines the game uses, so it does not stutter making them in play.";
  } else if ((m = text.match(RX.warmHead))) {
    phaseStart(1);
    const todo = Number(m[3]);
    cp.total[1] = todo;
    if (todo === 0) phaseDone(1, `All ${fmtNum(Number(m[1]))} built before`);
    else $("#ph1").textContent = `${fmtNum(todo)} to build on ${m[4]} processes`;
  } else if ((m = text.match(RX.libStep))) {
    progress(2, Number(m[1]) / Number(m[2]), Number(m[3]), Number(m[1]), Number(m[2]), "pipelines");
  } else if ((m = text.match(RX.warmStep)) && cp.phase === 1) {
    progress(1, Number(m[1]) / Number(m[2]), Number(m[3]), Number(m[1]), Number(m[2]), "pipelines");
  } else if ((m = text.match(RX.warmDone))) {
    phaseStart(1);
    phaseDone(1, `${fmtNum(Number(m[1]))} built in ${clock(Number(m[2]))}`);
  } else if ((m = text.match(RX.libHead))) {
    const n = Number(m[1] || m[2]);
    phaseStart(2, `${fmtNum(n)} pipelines to store`);
    cp.total[2] = n;
    $("#cpSub").textContent = "Storing the slow pipelines in the library the game loads at start.";
  } else if ((m = text.match(RX.libDone))) {
    phaseStart(2);
    phaseDone(2, `${fmtNum(Number(m[1] || m[4]))} stored in ${clock(Number(m[3] || m[6]))}`);
  } else if ((m = text.match(RX.ok))) {
    return finishCompile(true, `Built in ${m[1]} min`);
  } else if (RX.stopped.test(text)) {
    return finishCompile(false, text);
  }
  renderCompile();
}

function overall() {
  return WEIGHTS.reduce((n, w, i) => n + w * cp.frac[i], 0);
}

function renderCompile() {
  const phase = Math.max(0, cp.phase);
  const pct = cp.gameStarted ? 100 : Math.round(cp.frac[phase] * 100);
  const all = cp.gameStarted ? 1 : overall();
  if (pct !== cp.lastPct) countTo($("#cpPct"), pct);
  cp.lastPct = pct;
  $("#ringFg").style.strokeDashoffset = (540.35 * (1 - pct / 100)).toFixed(1);
  $("#cpBar").style.width = (all * 100).toFixed(1) + "%";
  $(".cp-scene").style.setProperty("--rise", Math.round(all * 200));
  $("#cpPhaseShort").textContent = cp.gameStarted ? "All done" : `Step ${phase + 1} of 3`;
  $("#cpRate").textContent = cp.rate || "–";
  const c = cp.count[phase], t = cp.total[phase];
  $("#cpCount").textContent = c ? (t ? `${fmtNum(c)} / ${fmtNum(t)}` : fmtNum(c)) : "–";
  compileTick();
}

function compileTick() {
  if (!cp.active) return;
  $("#cpElapsed").textContent = clock((Date.now() - cp.started) / 1000);
  let eta = "–";
  if (cp.gameStarted) eta = "Done";
  else if (cp.eta !== null) {
    const left = Math.max(0, cp.eta - (Date.now() - cp.etaAt) / 1000);
    eta = cp.done[cp.phase] ? "Next step…" : left < 1 ? "Almost" : clock(left);
  } else if (cp.phase >= 0) eta = "Measuring…";
  $("#cpEta").textContent = eta;
  if (cp.hidden) dockCompile();
}

function dockCompile() {
  if (!cp.active) return;
  const phase = Math.max(0, cp.phase);
  setStatus("compiling", `Preloading shaders · step ${phase + 1} of 3`, `${PHASES[phase]} · ${$(`#ph${phase}`).textContent} · click to show`, $("#cpEta").textContent);
  $("#dockBar").style.width = (overall() * 100).toFixed(1) + "%";
}

function finishCompile(ok, detail) {
  if (ok) [0, 1, 2].forEach(i => { if (!cp.done[i]) phaseDone(i, null); });
  cp.gameStarted = true;
  $(".ring").classList.remove("spin");
  $("#compile").classList.add("done");
  $("#cpTitle").textContent = ok ? "Shaders ready" : "Preload stopped";
  $("#cpSub").textContent = ok ? `${detail}. Starting the game…` : "What was built is kept. Starting the game…";
  toast(ok ? "Shaders ready" : "Preload stopped", ok ? `${detail}. The game is starting.` : "Finished shaders are kept. The game is starting.", ok ? "" : "warn");
  renderCompile();
  setTimeout(() => {
    if (!cp.active) return;
    const wipe = $("#wipe");
    wipe.classList.remove("go");
    void wipe.offsetWidth;
    wipe.classList.add("go");
    setTimeout(() => closeCompile(false), 350);
  }, 2200);
}

function logLine(text) {
  const log = $("#cpLog");
  log.appendChild(h("span", "", text));
  while (log.children.length > 6) log.firstChild.remove();
}

const STREAM_COLORS = ["#ff3d7f", "#ffa53c", "#2fd6c6", "#ffd36b"];
function spawnStream() {
  if (!cp.active || cp.hidden || cp.gameStarted || document.hidden) return;
  const box = $("#stream");
  if (box.children.length > 60) return;
  const i = document.createElement("i");
  i.style.left = (Math.random() * 100).toFixed(2) + "%";
  i.style.height = (20 + Math.random() * 70).toFixed(0) + "px";
  i.style.setProperty("--t", (2.2 + Math.random() * 2.6).toFixed(2) + "s");
  i.style.setProperty("--c", STREAM_COLORS[Math.floor(Math.random() * STREAM_COLORS.length)]);
  i.addEventListener("animationend", () => i.remove());
  box.appendChild(i);
}

function fmtNum(n) {
  if (n >= 100) return Math.round(n).toLocaleString("en-US");
  if (n >= 10) return n.toFixed(0);
  return n.toFixed(1).replace(/\.0$/, "");
}

function clock(seconds) {
  const s = Math.max(0, Math.floor(seconds));
  const hrs = Math.floor(s / 3600), m = Math.floor(s / 60) % 60, r = s % 60;
  return (hrs ? hrs + ":" + String(m).padStart(2, "0") : String(m)) + ":" + String(r).padStart(2, "0");
}

function when(sec) {
  const d = new Date(sec * 1000), now = new Date();
  const t = d.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
  const day = x => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const diff = Math.round((day(now) - day(d)) / 864e5);
  if (diff === 0) return "today " + t;
  if (diff === 1) return "yesterday " + t;
  return d.toLocaleDateString("en-GB", { day: "2-digit", month: "short" }) + " " + t;
}

function flash(el) {
  el.classList.add("on");
  clearTimeout(el._t);
  el._t = setTimeout(() => el.classList.remove("on"), 1300);
}

function shake(el) {
  el.classList.remove("shake");
  void el.offsetWidth;
  el.classList.add("shake");
}

function toast(title, text, kind = "", life = 4000) {
  const el = h("div", "toast " + kind);
  el.style.setProperty("--life", life + "ms");
  el.innerHTML = `<i></i><div><b></b><span></span></div>`;
  $("b", el).textContent = title;
  $("span", el).textContent = text;
  $("#toasts").appendChild(el);
  setTimeout(() => { el.classList.add("out"); setTimeout(() => el.remove(), 400); }, life);
}

const slides = $$(".slide");
let current = 0, autoTimer = 0, hovering = false;
function layoutSlides() {
  const n = slides.length;
  slides.forEach((s, i) => {
    const p = (i - current + n) % n;
    s.dataset.pos = p === 0 ? 0 : p === 1 ? 1 : p === n - 1 ? -1 : 2;
  });
  $$("#dots button").forEach((d, i) => d.classList.toggle("on", i === current));
}
function go(delta) {
  current = (current + delta + slides.length) % slides.length;
  layoutSlides();
  restartAuto();
}
function restartAuto() {
  clearInterval(autoTimer);
  autoTimer = setInterval(() => { if (!hovering && !document.hidden && !document.body.matches(".settings-open,.compile-open")) go(1); }, 7000);
}
function startCarousel() {
  const dots = $("#dots");
  slides.forEach((s, i) => {
    const d = document.createElement("button");
    d.addEventListener("click", () => { current = i; layoutSlides(); restartAuto(); });
    dots.appendChild(d);
    s.addEventListener("click", () => { if (s.dataset.pos === "1") go(1); });
  });
  layoutSlides();
  restartAuto();
}

function skyline(svg) {
  let seed = Number(svg.dataset.seed) || 1;
  const rnd = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  const near = svg.classList.contains("near");
  const colors = ["#ffcf8a", "#ff7bac", "#7ff3e6", "#ffe3b8"];
  let out = "", x = 0;
  while (x < 1000) {
    const w = 40 + rnd() * (near ? 80 : 60);
    const hgt = (near ? 60 : 90) + rnd() * (near ? 170 : 200);
    const y = 300 - hgt;
    out += `<rect class="bld" x="${x.toFixed(1)}" y="${y.toFixed(1)}" width="${(w - 3).toFixed(1)}" height="${hgt.toFixed(1)}"/>`;
    if (rnd() > .65) out += `<rect class="bld" x="${(x + w / 2 - 2).toFixed(1)}" y="${(y - 18).toFixed(1)}" width="3" height="18"/>`;
    for (let wy = y + 10; wy < 290; wy += 13) {
      for (let wx = x + 7; wx < x + w - 10; wx += 10) {
        if (rnd() < (near ? .14 : .22)) {
          const c = colors[Math.floor(rnd() * colors.length)];
          const tw = rnd() < .12 ? ` class="win" style="animation-delay:${(-rnd() * 4).toFixed(2)}s"` : "";
          out += `<rect${tw} x="${wx.toFixed(1)}" y="${wy.toFixed(1)}" width="4" height="6" fill="${c}" opacity="${near ? .9 : .55}"/>`;
        }
      }
    }
    x += w;
  }
  svg.innerHTML = out;
}
$$(".skyline").forEach(skyline);

$("#prev").addEventListener("click", () => go(-1));
$("#next").addEventListener("click", () => go(1));
$("#carousel").addEventListener("mouseenter", () => { hovering = true; });
$("#carousel").addEventListener("mouseleave", () => { hovering = false; });
$("#btnSettings").addEventListener("click", () => openSettings());
$("#btnTune").addEventListener("click", () => openSettings("display"));
$("#btnAll").addEventListener("click", () => openSettings());
$("#setClose").addEventListener("click", closeSettings);
$("#setDone").addEventListener("click", closeSettings);
$("#setFile").addEventListener("click", () => send("open_settings_file"));
$("#btnReset").addEventListener("click", () => ask("Reset every F1 setting?", "The settings file is deleted and every setting goes back to its default, in the launcher and in the game.", "Reset all", () => {
  state.settings = {};
  send("reset_settings");
  refreshSettings();
  renderSetList(false);
}));
$("#search").addEventListener("input", e => {
  state.query = e.target.value.trim();
  placeCatPill(true);
  renderSetList(true);
});
$("#scrim").addEventListener("click", () => {
  if (document.body.classList.contains("confirm-open")) return closeAsk();
  closeSettings();
  closeModal();
});
$("#dirChip").addEventListener("click", openModal);
$("#modalCancel").addEventListener("click", closeModal);
$("#btnBrowse").addEventListener("click", () => send("pick_dir"));
$("#modalOk").addEventListener("click", () => send("set_dir", { path: $("#pathInput").value }));
$("#pathInput").addEventListener("keydown", e => { if (e.key === "Enter") $("#modalOk").click(); });
$("#cfNo").addEventListener("click", closeAsk);
$("#cfYes").addEventListener("click", () => { const then = confirmed; closeAsk(); if (then) then(); });
$("#btnRescan").addEventListener("click", () => { state.pending = "rescan"; send("rescan"); });
$("#btnFolder").addEventListener("click", () => send("open_dir"));
$("#btnMin").addEventListener("click", () => send("minimize"));
$("#btnClose").addEventListener("click", () => {
  document.body.style.transition = "opacity .25s";
  document.body.style.opacity = 0;
  setTimeout(() => send("close"), 220);
});
$("#btnPreload").addEventListener("click", () => {
  if (state.running || !state.scan.ok) return;
  ask("Preload shaders?", "Translates every shader and builds the pipelines with your current settings, then starts the game. The first run takes a while; later runs only build what changed.", "Preload", () => {
    openCompile();
    send("preload");
  });
});
$("#cpHide").addEventListener("click", hideCompile);
$("#cpCancel").addEventListener("click", () => ask("Stop the preload?", "Everything built so far is kept, and the next preload continues from there.", "Stop", () => {
  $("#cpCancel").textContent = "Stopping…";
  send("stop");
}));
$("#status").addEventListener("click", () => { if (cp.active && cp.hidden) showCompile(); });

document.addEventListener("keydown", e => {
  const body = document.body.classList;
  if (e.key === "Escape") {
    if (body.contains("confirm-open")) return closeAsk();
    if (body.contains("modal-open")) return closeModal();
    if (body.contains("settings-open")) return closeSettings();
    if (body.contains("compile-open") && !cp.gameStarted) return hideCompile();
  }
  if (e.key === "Enter" && body.contains("confirm-open")) { e.preventDefault(); $("#cfYes").click(); }
  if (e.ctrlKey && e.key.toLowerCase() === "f" && body.contains("settings-open")) { e.preventDefault(); $("#search").focus(); }
  if (state.booted && !document.body.matches(".settings-open,.modal-open,.compile-open,.confirm-open") && e.target.tagName !== "INPUT") {
    if (e.key === "ArrowRight") go(1);
    if (e.key === "ArrowLeft") go(-1);
  }
});
document.addEventListener("mousedown", e => {
  if (e.button !== 0 || !e.target.closest("[data-drag]") || e.target.closest("button,input")) return;
  send("drag");
});
document.addEventListener("contextmenu", e => { if (!e.target.closest("input,code,.cp-log")) e.preventDefault(); });
window.addEventListener("focus", () => { if (state.booted && !state.running) send("rescan"); });

const play = $("#btnPlay");
let holdTimer = 0;
play.addEventListener("click", () => {
  if (state.running || play.classList.contains("busy")) return;
  if (!state.scan.ok) return openModal();
  setPlay("busy");
  setStatus("busy", "Starting the game", `${state.config.build} play ${state.config.game_dir}`, "");
  const wipe = $("#wipe");
  wipe.classList.remove("go");
  void wipe.offsetWidth;
  wipe.classList.add("go");
  setTimeout(() => send("launch"), 450);
});
const endHold = () => { play.classList.remove("holding"); clearTimeout(holdTimer); };
play.addEventListener("pointerdown", () => {
  if (!state.running) return;
  play.classList.add("holding");
  holdTimer = setTimeout(() => {
    play.classList.remove("holding");
    setStatus("busy", "Stopping", `${state.config.build} · PID ${state.running.pid}`, "");
    send("stop");
  }, 1200);
});
play.addEventListener("pointerup", endHold);
play.addEventListener("pointerleave", endHold);

const demoState = {
  config: { game_dir: "E:\\Games\\xbox", build: "victory-pr.exe", show_console: true, small_caches: false, extra_args: "" },
  settings: { VICTORY_MENU_DLSS: "balanced", VICTORY_MENU_FRAMEGEN: "2", VICTORY_BVH_BUILDER: "1" },
};
function demoMsg() {
  const ok = !!demoState.config.game_dir;
  return {
    type: "state", config: { ...demoState.config }, settings: { ...demoState.settings },
    settings_path: "C:\\Users\\you\\AppData\\Local\\victory\\victory-settings.txt", gpus: [], running: null, version: "0.2.0",
    scan: {
      ok, problem: ok ? "" : "Choose the folder that holds the game.",
      build: { found: ok, name: demoState.config.build, size_mb: 15.1, modified: Date.now() / 1000 - 900 },
      checks: [
        { label: "Game folder", ok, note: "Found" }, { label: "VIctory build", ok, note: demoState.config.build },
        { label: "Game executable", ok, note: "game_scarlett_master.exe" }, { label: "F1 settings", ok: true, note: "Saved" },
      ],
    },
  };
}
function demoPreload() {
  const out = [];
  let t = 0;
  const at = (ms, line) => out.push([t += ms, line]);
  at(400, "Preloading shaders before the game starts.");
  for (let k = 1; k <= 9; k++) at(700, `${k * 4000} shaders in the cache, file ${k * 260} of 2410 (${k * 11} %, ${Math.min(99, k * 11)} % of bytes), ${k * 21} s`);
  at(600, "38211 shaders in the cache, 14 do not translate, 201 s");
  at(400, "Pipeline warm-up: only pipelines used by earlier runs (--all warms every known pipeline)");
  at(300, "9120 pipelines known, 3120 made before (abc, on GeForce RTX 4080), 2 bad; 6000 to make, 8 processes");
  for (let k = 1; k <= 6; k++) at(650, `${k * 1000} of 6000, ${k * 14} s`);
  at(300, "6000 made in 86 s (0 have no host pipeline, 0 ended their process); ms each: median 9.1");
  at(300, "into the pipeline library: 1500 pipelines (loading and slow ones), 16 threads");
  for (let k = 1; k <= 3; k++) at(600, `${k * 500} of 1500 in the library, ${k * 6} s`);
  at(300, "1500 of 1500 in the pipeline library in 19 s");
  at(300, "Shaders preloaded in 5.2 min. Starting the game.");
  out.forEach(([ms, line]) => setTimeout(() => { if (state.running) window.__victory({ type: "lines", kind: "preload", lines: [line] }); }, ms));
}
function demo(cmd, data) {
  const reply = m => setTimeout(() => window.__victory(m), 120);
  if (cmd === "ready" || cmd === "rescan") reply(demoMsg());
  if (cmd === "ready") setTimeout(() => window.__victory({ type: "gpus", list: ["NVIDIA GeForce RTX 4080"] }), 1800);
  if (cmd === "set_setting") { demoState.settings[data.key] = data.value; reply({ type: "saved", key: data.key }); }
  if (cmd === "reset_settings") { demoState.settings = {}; reply({ type: "reset_done" }); reply(demoMsg()); }
  if (cmd === "save_launcher") Object.assign(demoState.config, data.config);
  if (cmd === "pick_dir") reply({ type: "picked", path: "E:\\Games\\xbox" });
  if (cmd === "set_dir") {
    if (!data.path.trim()) return reply({ type: "dir_invalid", reason: "Choose the folder that holds the game." });
    demoState.config.game_dir = data.path;
    reply(demoMsg());
  }
  if (cmd === "launch") reply({ type: "launched", kind: "play", pid: 18876 });
  if (cmd === "preload") { reply({ type: "launched", kind: "preload", pid: 18877 }); demoPreload(); }
  if (cmd === "clear_shaders") { reply({ type: "launched", kind: "clear", pid: 18878 }); setTimeout(() => window.__victory({ type: "exited", kind: "clear", code: 0, seconds: 1 }), 900); }
  if (cmd === "stop" && state.running) setTimeout(() => window.__victory({ type: "exited", kind: state.running.kind, code: 1, seconds: (Date.now() - state.running.since) / 1000 }), 500);
}

function ambientClock(fps) {
  let last = performance.now();
  setInterval(() => {
    const now = performance.now();
    const dt = now - last;
    last = now;
    for (const a of document.getAnimations()) {
      if (!(a instanceof CSSAnimation) || a.effect.getTiming().iterations !== Infinity) continue;
      if (a.playbackRate !== 0) a.playbackRate = 0;
      if (a.playState === "running") a.currentTime += dt;
    }
  }, 1000 / fps);
}
ambientClock(60);

send("shown");
setTimeout(() => {
  step("Starting up", 8);
  send("ready");
}, 250);
