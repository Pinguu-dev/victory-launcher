"use strict";

const SECTION_NAMES = { picture: "Picture", untested: "Untested" };
const ADD_ON_KEYS = ["ultimate", "vicecity"];
const BUSY_UPDATE = ["downloading", "installing", "launcher"];
const CARD_STATUSES = ["available", "downloading", "installing", "launcher", "waiting", "error", "invalid", "installed"];
const UNDO = `<svg viewBox="0 0 24 24"><path d="M4 9h11a5 5 0 0 1 0 10H9"/><path d="M8 5L4 9l4 4"/></svg>`;
const ICONS = {
  section: "M4 7h10M18 7h2M4 17h4M12 17h8M16 5v4M10 15v4",
  picture: "M3 5h18v11H3zM8 20h8M12 16v4",
  untested: "M9 3h6M10 3v6l-5 9a2 2 0 0 0 1.7 3h10.6a2 2 0 0 0 1.7-3l-5-9V3",
  launch: "M5 3l14 9-14 9V3z",
  launcher: "M12 3v12M7 10l5 5 5-5M5 20h14",
};
const LAUNCHER_CATS = [
  { id: "launch", label: "Launch options", sub: "Game folder, streaming budget, add-ons" },
  { id: "launcher", label: "Launcher", sub: "Updates, preload, console, folders" },
];

const app = {
  s: null,
  update: { status: "idle" },
  progress: null,
  dl: null,
  running: null,
  booted: false,
  cat: null,
  query: "",
  checksKey: "",
  settingsKey: "",
  installedTimer: 0,
  installedShown: false,
};

handlers.state = message => {
  const first = !app.s;
  app.s = message;
  app.update = message.update;
  if (message.running && !app.running) {
    app.running = { kind: message.running.kind, pid: message.running.pid, since: Date.now() - message.running.seconds * 1000, external: message.running.external };
  }
  if (!message.running && app.running && app.running.external) app.running = null;
  if (first) return boot();
  renderAll();
};

handlers.update = message => {
  const before = app.update.status;
  app.update = message.update;
  if (!BUSY_UPDATE.includes(app.update.status)) { app.progress = null; app.dl = null; }
  if (app.update.status === "installed" && before !== "installed") {
    toast("Update installed", app.s && app.s.installed ? `Build ${app.s.installed.build}` : "");
    clearTimeout(app.installedTimer);
    app.installedTimer = setTimeout(() => { if (app.update.status === "installed") $("#updateCard").classList.remove("on"); }, 6000);
  }
  if (app.update.status === "error" && before !== "error") toast("Update failed", app.update.detail, "error", 8000);
  renderUpdate();
  renderDock();
  renderChips(false);
};

handlers.update_progress = message => {
  const p = message.progress;
  app.progress = p;
  if (p.phase === "download" || p.phase === "launcher") {
    if (!app.dl || app.dl.phase !== p.phase || p.done_bytes < app.dl.base) app.dl = { phase: p.phase, t0: Date.now(), base: p.done_bytes };
  } else app.dl = null;
  renderUpdate();
  renderDock();
};

handlers.picked = message => {
  $("#pathInput").value = message.path;
  $("#pathError").textContent = "";
  $("#modalOk").click();
};

handlers.saved = message => {
  if (message.key === "game_dir" && document.body.classList.contains("modal-open")) {
    closeModal();
    toast("Game folder saved", message.value || "");
  }
  flash($("#quickSaved"));
  flash($("#setSaved"));
};

handlers.save_failed = message => {
  if (message.key === "game_dir" && document.body.classList.contains("modal-open")) {
    $("#pathError").textContent = message.reason;
    shake($("#modal .modal-card"));
    return;
  }
  toast("Not saved", message.reason, "error", 7000);
};

handlers.notice = message => toast(message.title, message.text, "warn", 6000);

handlers.launched = message => {
  app.running = { kind: message.kind, pid: message.pid, since: Date.now(), external: false };
  if (message.kind === "preload") openCompile(message.then_play);
  else {
    if (cp.active && !cp.finished) closeCompile();
    toast("Game started", `pinguu.exe · PID ${message.pid}`);
  }
  renderDock();
};

handlers.launch_failed = message => {
  if (message.kind === "preload") closeCompile();
  toast(message.kind === "preload" ? "Cannot preload" : "Cannot start", message.reason, "error", 7000);
  renderDock();
  if (message.reason) setStatus("error", message.kind === "preload" ? "Cannot preload" : "Start failed", message.reason, "");
  if (message.need_dir) openModal();
};

handlers.lines = message => {
  if (message.kind === "preload" && cp.active) message.lines.forEach(logLine);
};

handlers.preload_progress = message => {
  if (!cp.active) return;
  cp.made = message.made;
  cp.of = message.of;
  cp.seen = true;
  if (message.listed && !cp.listed) {
    cp.listed = true;
    phaseDone(0, `${fmtNum(message.of)} pipelines listed`);
    phaseStart(1);
    cp.eta.reset();
  }
  cp.eta.add(message.made);
  renderCompile();
};

handlers.exited = message => {
  app.running = null;
  if (message.kind === "preload") {
    if (message.preload_done && message.code === 0) {
      finishCompile(message);
    } else if (message.cancelled) {
      closeCompile();
      toast("Preload cancelled", "Everything already translated is kept.", "warn");
    } else {
      closeCompile();
      if (!message.then_play) toast("Preload ended", `Exit code ${message.code} after ${clock(message.seconds)}. Details in logs\\preload.log.`, "error", 8000);
    }
    renderDock();
    return;
  }
  renderDock();
  if (message.code === 0 || message.cancelled) {
    setStatus("idle", "Game closed", `Played ${clock(message.seconds)}. Ready for the next round.`, clock(message.seconds));
    toast("Game closed", `Played: ${clock(message.seconds)}`);
  } else {
    setStatus("error", `Exited with code ${message.code}`, "Details in logs\\play.log.", clock(message.seconds));
    toast(`Game exited with code ${message.code}`, `After ${clock(message.seconds)}. Details in logs\\play.log.`, "error", 8000);
  }
};

handlers.preload_failed = message => {
  ask(
    "Preload failed",
    `pinguu.exe ended the preload with exit code ${message.code} (details in logs\\preload.log). Play without preloading anyway?`,
    "Play without preload",
    () => send("play", { skip_preload: true }),
  );
};

const wait = ms => new Promise(resolve => setTimeout(resolve, ms));

function flash(element) {
  if (!element) return;
  element.classList.add("on");
  clearTimeout(element._flash);
  element._flash = setTimeout(() => element.classList.remove("on"), 1300);
}

function shake(element) {
  element.classList.remove("shake");
  void element.offsetWidth;
  element.classList.add("shake");
}

function wipe() {
  const element = $("#wipe");
  element.classList.remove("go");
  void element.offsetWidth;
  element.classList.add("go");
}

async function boot() {
  await wait(700);
  step("Checking the install", 30);
  await wait(380);
  step("Checking for updates", 65);
  await wait(380);
  step(app.s.need_dir && app.s.exe_present ? "Game folder needed" : "Ready", 100);
  await wait(450);
  renderAll();
  document.body.classList.remove("booting");
  document.body.classList.add("ready");
  app.booted = true;
  startCarousel();
  if (app.s.exe_present && app.s.need_dir) setTimeout(openModal, 1100);
}

function step(text, pct) {
  const element = $("#spStep");
  element.style.opacity = 0;
  setTimeout(() => { element.textContent = text; element.style.opacity = 1; }, 160);
  $("#spBar").style.width = pct + "%";
  countTo($("#spPct"), pct, "%");
}

function countTo(element, to, suffix = "") {
  const from = parseInt(element.textContent, 10) || 0;
  const t0 = performance.now();
  const tick = now => {
    const k = Math.min(1, (now - t0) / 500);
    element.textContent = Math.round(from + (to - from) * (1 - Math.pow(1 - k, 3))) + suffix;
    if (k < 1) requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
}

function renderAll() {
  renderDir();
  renderBuild();
  renderQuick();
  renderChips(true);
  renderUpdate();
  renderDock();
  if (document.body.classList.contains("settings-open")) renderSettings(false);
}

function renderDir() {
  const dir = app.s.options.game_dir;
  $("#dirText").textContent = dir || "No folder chosen";
  $("#dirChip").title = dir ? `${dir} · click to change` : "Choose the game folder";
}

function renderBuild() {
  const s = app.s;
  const installed = s.installed;
  $("#buildMeta").textContent = installed
    ? `Build ${installed.build}${installed.commit ? " · " + installed.commit : ""}${installed.published ? " · " + dateText(installed.published) : ""}`
    : s.exe_present ? "Not installed by the launcher" : "Not installed yet";
  const checks = [
    ["Program", s.exe_present, s.exe_present ? "bin\\pinguu.exe is there" : "installed by the update"],
    ["Game folder", !s.need_dir, s.need_dir ? "not chosen yet" : s.options.game_dir],
    ["Game settings", s.settings.exists, s.settings.exists ? "settings.ini is there" : "the game creates it on first start"],
    ["Shaders", !s.preload_needed, s.preload_needed ? "preloaded before the next start" : "preloaded for this build"],
  ];
  if (s.options.problems.length) checks.push(["options.ini", false, s.options.problems[0]]);
  const key = JSON.stringify(checks);
  if (key === app.checksKey) return;
  const again = !!app.checksKey;
  app.checksKey = key;
  const list = $("#checkList");
  list.innerHTML = "";
  checks.forEach(([label, ok, note], i) => {
    const item = h("li", "check" + (ok ? " ok" : ""));
    item.title = note;
    item.append(h("i"), h("span", "", label));
    list.appendChild(item);
    setTimeout(() => item.classList.add("in"), (again ? 80 : 300) + i * 90);
  });
}

function setOption(key, value) {
  send("set_option", { key, value });
}

function setConfig(key, value) {
  send("set_config", { key, value });
}

function pictureSetting(key) {
  const section = (app.s.settings.sections || []).find(x => x.name.toLowerCase() === "picture");
  return section ? section.settings.find(x => x.key === key) || null : null;
}

function setPicture(key, value) {
  send("set_game_setting", { section: "picture", key, value });
}

function pictureLabel(key, value) {
  if (value === "default") return "Default";
  if (value === "unlimited") return "Unlimited";
  if (key === "frame_rate") return /^\d+$/.test(value) ? `${value} FPS` : value;
  return value.replace("x", " × ");
}

function pictureOptions(setting) {
  const values = setting.values.includes(setting.value) ? setting.values : [setting.value, ...setting.values];
  return values.map(v => [v, pictureLabel(setting.key, v)]);
}

function pictureStepper(key) {
  const setting = pictureSetting(key);
  return setting && stepper(pictureOptions(setting), setting.value, v => setPicture(key, v));
}

function pictureShort(key) {
  const setting = pictureSetting(key);
  if (!setting) return "–";
  if (setting.value === "default") return "Default";
  if (setting.value === "unlimited") return "∞";
  return setting.value.replace("x", "×");
}

function quickRow(label, control) {
  const row = h("div", "qrow");
  row.append(h("span", "", label), control);
  return row;
}

function renderQuick() {
  const s = app.s;
  const box = $("#quickList");
  box.innerHTML = "";
  const frameRate = pictureStepper("frame_rate");
  const resolution = pictureStepper("resolution");
  box.append(
    quickRow("Console", stepper([[false, "Series X"], [true, "Series S"]], s.config.series_s, v => setConfig("series_s", v))),
    ...(frameRate ? [quickRow("Frame rate", frameRate)] : []),
    ...(resolution ? [quickRow("Resolution", resolution)] : []),
    quickRow("Intro video", toggle(s.config.intro, v => setConfig("intro", v))),
  );
}

function renderChips(animate) {
  const s = app.s;
  if (!s) return;
  const installed = s.installed;
  const list = [
    ["Console", s.config.series_s ? "Series S" : "Series X", s.config.series_s],
    ["FPS", pictureShort("frame_rate"), false],
    ["Resolution", pictureShort("resolution"), !["default", "–"].includes(pictureShort("resolution"))],
    ["Intro", s.config.intro ? "On" : "Off", s.config.intro],
    ["Shaders", s.preload_needed ? "Preload" : "Ready", s.preload_needed],
    ["Build", installed ? String(installed.build) : "–", false],
  ];
  const box = $("#chips");
  const old = $$(".chip", box).map(x => x.textContent);
  box.innerHTML = "";
  list.forEach(([k, v, hot], i) => {
    const chip = h("span", "chip" + (hot ? " hot" : ""));
    chip.append(h("b", "", k), h("span", "", v));
    if (animate && old.length && old[i] !== chip.textContent) chip.classList.add("pop");
    box.appendChild(chip);
  });
}

function updateBusy() {
  return BUSY_UPDATE.includes(app.update.status);
}

function downloadRate(p) {
  if (!app.dl) return null;
  const seconds = (Date.now() - app.dl.t0) / 1000;
  if (seconds < 1.5) return null;
  return Math.max(0, (p.done_bytes - app.dl.base) / seconds);
}

function renderUpdate() {
  const u = app.update;
  const s = app.s;
  const card = $("#updateCard");
  card.dataset.status = u.status;
  $("#updLine").dataset.status = u.status;
  let title = "Updates", sub = "", line = "Check for updates";
  const show = { update: false, cancel: false, progress: false, notes: false };
  switch (u.status) {
    case "checking": line = "Checking for updates…"; title = line; sub = "Asking the update source."; break;
    case "unreachable":
      line = "Update server not reachable";
      title = "No update server reachable";
      sub = s && !s.exe_present ? "Without it the game build cannot be installed. " + u.detail : u.detail;
      break;
    case "invalid": line = "Update manifest invalid"; title = line; sub = u.detail; break;
    case "current": line = u.installed_build ? `Up to date · build ${u.installed_build}` : "Up to date"; break;
    case "available":
      line = `Build ${u.build} available`;
      title = u.fresh ? `Build ${u.build} ready to install` : `Update to build ${u.build} available`;
      sub = [u.files ? `${u.files} file${u.files === 1 ? "" : "s"} · ${fmtBytes(u.bytes)}` : "", u.removals ? `${u.removals} removed` : "", u.launcher && u.launcher_allowed ? `new launcher ${u.launcher}` : ""].filter(Boolean).join(" · ") || "Minor changes";
      show.update = true;
      show.notes = !!u.notes;
      break;
    case "launcher": line = "Updating the launcher…"; title = line; sub = "It restarts on its own afterwards."; show.cancel = true; show.progress = true; break;
    case "downloading":
    case "installing":
      line = u.fresh ? "Installing the game build…" : `Updating to build ${u.build}…`;
      title = line;
      show.cancel = u.status === "downloading";
      show.progress = true;
      show.notes = !!u.notes;
      break;
    case "waiting": line = "Update waiting"; title = line; sub = u.detail; show.update = true; break;
    case "installed": line = s && s.installed ? `Build ${s.installed.build} installed` : "Update installed"; title = "Update installed"; sub = s && s.installed ? `Build ${s.installed.build} is now active.` : ""; break;
    case "error": line = "Update failed · click to retry"; title = "Update failed"; sub = u.detail + " The current install stays unchanged."; show.update = !!u.build; break;
  }
  const p = app.progress;
  if (show.progress && p) {
    if (p.phase === "install" || p.phase === "done") {
      sub = `Replacing files (${p.files_done}/${p.files_total})`;
      $("#updBar").style.width = "100%";
      $("#updEta").textContent = "";
    } else {
      const pct = p.total_bytes ? p.done_bytes / p.total_bytes : 0;
      sub = `${fmtBytes(p.done_bytes)} of ${fmtBytes(p.total_bytes)} · ${p.files_done}/${p.files_total} files`;
      line = `${line.replace(/…$/, "")} · ${Math.floor(pct * 100)}%`;
      $("#updBar").style.width = (pct * 100).toFixed(1) + "%";
      const rate = downloadRate(p);
      const left = rate ? (p.total_bytes - p.done_bytes) / rate : null;
      $("#updEta").textContent = rate === null ? "measuring…" : `${fmtBytes(rate)}/s · ${etaText(rate > 0 ? left : Infinity)}`;
    }
    $("#updFile").textContent = p.file || "";
  } else if (show.progress) {
    $("#updBar").style.width = "0%";
    $("#updFile").textContent = "";
    $("#updEta").textContent = "";
  }
  $("#updLineText").textContent = line;
  $("#updTitle").textContent = title;
  $("#updSub").textContent = sub;
  $("#btnUpdate").hidden = !show.update;
  $("#btnUpdate").textContent = u.status === "error" ? "Try again" : "Update";
  $("#btnUpdateCancel").hidden = !show.cancel;
  $("#updProgress").hidden = !show.progress;
  $("#updNotes").hidden = !show.notes;
  $("#updNotes").textContent = u.notes || "";
  const on = CARD_STATUSES.includes(u.status) || (u.status === "unreachable" && s && !s.exe_present);
  if (u.status === "installed") {
    if (!app.installedShown) card.classList.add("on");
    app.installedShown = true;
  } else {
    app.installedShown = false;
    card.classList.toggle("on", on);
  }
}

function setStatus(kind, title, sub, meta) {
  $("#status").dataset.state = kind;
  $("#stTitle").textContent = title;
  $("#stSub").textContent = sub;
  $("#stMeta").textContent = meta || "";
  if (kind !== "compiling") $("#dockBar").style.width = "";
}

function setPlay(mode, text) {
  const play = $("#btnPlay");
  play.classList.toggle("busy", mode === "busy");
  play.classList.toggle("running", mode === "running");
  if (mode !== "running") play.classList.remove("holding");
  const label = text || { idle: "PLAY", busy: "STARTING…", running: "HOLD TO STOP" }[mode];
  const lab = $("#playLabel");
  if (lab.textContent !== label) lab.innerHTML = `<b>${label}</b>`;
}

let dockTimer = 0;
function renderDock() {
  clearInterval(dockTimer);
  const s = app.s;
  if (!s) return;
  const play = $("#btnPlay");
  $("#stRight").textContent = `Launcher ${s.version}`;
  play.disabled = false;
  $("#btnPreload").disabled = !!app.running || updateBusy() || !!s.launch_problem || !s.exe_present;
  if (app.running && app.running.kind === "preload") {
    setPlay("busy", "PRELOADING…");
    play.disabled = true;
    dockCompile();
    dockTimer = setInterval(dockCompile, 1000);
    return;
  }
  if (app.running) {
    setPlay("running");
    const tick = () => setStatus("running", "Game running", app.running.external ? "started outside the launcher" : `pinguu.exe · PID ${app.running.pid} · hold the button to stop`, app.running.external ? "" : clock((Date.now() - app.running.since) / 1000));
    tick();
    dockTimer = setInterval(tick, 1000);
    return;
  }
  if (updateBusy()) {
    setPlay("busy", "UPDATING…");
    play.disabled = true;
    const p = app.progress;
    const pct = p && p.total_bytes ? (p.done_bytes / p.total_bytes) * 100 : 0;
    setStatus("compiling", "Updating", p && p.file ? p.file : "Preparing the download…", p && p.phase !== "install" ? `${Math.floor(pct)}%` : "");
    $("#dockBar").style.width = (p && p.phase === "install" ? 100 : pct).toFixed(1) + "%";
    return;
  }
  setPlay("idle");
  if (!s.exe_present) {
    play.disabled = true;
    setStatus("error", "Game build not installed", app.update.status === "checking" ? "Asking the update source…" : "Install it with “Update”.", "");
    return;
  }
  if (s.launch_problem) {
    setStatus("error", "Not ready to start yet", s.launch_problem, "");
    return;
  }
  const frameRate = pictureSetting("frame_rate");
  const resolution = pictureSetting("resolution");
  const parts = [s.config.series_s ? "Series S" : "Series X"];
  if (frameRate) parts.push(frameRate.value === "default" ? "default frame rate" : pictureLabel("frame_rate", frameRate.value).replace("Unlimited", "unlimited FPS"));
  if (resolution) parts.push(resolution.value === "default" ? "default resolution" : resolution.value);
  setStatus("idle", "Ready to play", parts.join(" · ") + (s.preload_needed && s.config.preload_before_play ? " · shaders are preloaded first" : ""), "");
}

const cp = { active: false, eta: new Eta(30) };

function openCompile(thenPlay) {
  Object.assign(cp, { active: true, hidden: false, finished: false, thenPlay, made: 0, of: 0, listed: false, seen: false, phase: -1, lastPct: 0, started: Date.now() });
  cp.eta.reset();
  $("#compile").classList.remove("done");
  $("#cpTitle").textContent = thenPlay ? "Before the start" : "Preloading shaders";
  $("#cpSub").textContent = "pinguu.exe is reading the pipeline list…";
  $("#cpLog").innerHTML = "";
  $("#cpPct").textContent = "0";
  $("#cpEta").textContent = "–";
  $("#cpRate").textContent = "–";
  $("#cpCount").textContent = "–";
  $("#cpElapsed").textContent = "0:00";
  $("#cpBar").style.width = "0%";
  $("#cpCancel").textContent = "Cancel";
  $("#cpCancel").disabled = false;
  $("#ringFg").style.strokeDashoffset = "";
  $(".ring").classList.add("spin");
  $$("#phases li").forEach((li, i) => { li.className = ""; $(`#ph${i}`).textContent = "Waiting"; });
  phaseStart(0, "Reading…");
  $("#compile").setAttribute("aria-hidden", "false");
  document.body.classList.add("compile-open");
  closeSettings();
  clearInterval(cp.timer);
  clearInterval(cp.streamTimer);
  cp.timer = setInterval(compileTick, 1000);
  cp.streamTimer = setInterval(spawnStream, 140);
}

function closeCompile() {
  clearInterval(cp.timer);
  clearInterval(cp.streamTimer);
  cp.active = false;
  document.body.classList.remove("compile-open");
  $("#compile").setAttribute("aria-hidden", "true");
  $("#status").classList.remove("clickable");
}

function hideCompile() {
  if (!cp.active || cp.finished) return;
  cp.hidden = true;
  document.body.classList.remove("compile-open");
  $("#status").classList.add("clickable");
  dockCompile();
}

function showCompile() {
  if (!cp.active || cp.finished) return;
  cp.hidden = false;
  $("#status").classList.remove("clickable");
  document.body.classList.add("compile-open");
}

function phaseStart(n, detail) {
  if (cp.phase === n) return;
  cp.phase = n;
  $(`#phases li[data-phase="${n}"]`).className = "active";
  $(`#ph${n}`).textContent = detail || "Starting…";
  $("#cpPhaseShort").textContent = `Step ${n + 1} of 3`;
}

function phaseDone(n, detail) {
  $(`#phases li[data-phase="${n}"]`).className = "done";
  $(`#ph${n}`).textContent = detail || "Done";
}

function fraction() {
  return cp.of ? Math.min(1, cp.made / cp.of) : 0;
}

function renderCompile() {
  if (!cp.active) return;
  const all = cp.finished ? 1 : fraction();
  const pct = Math.floor(all * 100);
  if (cp.seen && cp.of) $(".ring").classList.remove("spin");
  if (pct !== cp.lastPct) countTo($("#cpPct"), pct);
  cp.lastPct = pct;
  $("#ringFg").style.strokeDashoffset = (540.35 * (1 - all)).toFixed(1);
  $("#cpBar").style.width = (all * 100).toFixed(1) + "%";
  $(".cp-scene").style.setProperty("--rise", Math.round(all * 200));
  $("#cpCount").textContent = cp.seen ? `${fmtNum(cp.made)} / ${fmtNum(cp.of)}` : "–";
  if (!cp.finished && cp.seen) {
    if (cp.listed) {
      $("#ph1").textContent = `${fmtNum(cp.made)} of ${fmtNum(cp.of)} pipelines`;
      $("#cpTitle").textContent = "Building pipelines";
      $("#cpSub").textContent = "Building pipelines and translating their shaders for your card.";
    } else {
      $("#ph0").textContent = `${fmtNum(cp.of)} found so far`;
      $("#cpSub").textContent = "Still reading the pipeline list; the total can still grow.";
    }
  }
  compileTick();
}

function compileTick() {
  if (!cp.active) return;
  $("#cpElapsed").textContent = clock((Date.now() - cp.started) / 1000);
  const rate = cp.eta.rate();
  $("#cpRate").textContent = rate === null ? "–" : `${rate >= 10 ? fmtNum(rate) : rate.toFixed(1)}/s`;
  let eta = "–";
  if (cp.finished) eta = "Done";
  else if (!cp.seen) eta = "–";
  else if (!cp.listed) eta = "Reading…";
  else {
    const left = cp.eta.remaining(cp.of);
    eta = left === null ? "Measuring…" : left === Infinity ? "Waiting…" : left < 1 ? "Almost" : clock(left);
  }
  $("#cpEta").textContent = eta;
  if (cp.hidden) dockCompile();
}

function dockCompile() {
  if (!cp.active || !app.running || app.running.kind !== "preload") return;
  const pct = Math.floor(fraction() * 100);
  setStatus("compiling", `Preloading shaders · ${pct}%`, cp.hidden ? "Click to show the progress" : "pinguu.exe is building every pipeline", $("#cpEta").textContent);
  $("#dockBar").style.width = (fraction() * 100).toFixed(1) + "%";
}

function finishCompile(message) {
  cp.active = true;
  cp.finished = true;
  phaseDone(0, $("#ph0").textContent === "Reading…" ? "Done" : $("#ph0").textContent);
  phaseDone(1, cp.of ? `${fmtNum(cp.of)} pipelines ready` : "Nothing to build");
  phaseDone(2, "Kept for the next start");
  $(".ring").classList.remove("spin");
  $("#compile").classList.add("done");
  $("#cpTitle").textContent = "Shaders ready";
  const thenPlay = message.then_play && !message.cancelled;
  $("#cpSub").textContent = `Done after ${clock(message.seconds)}.` + (thenPlay ? " Starting the game…" : "");
  $("#cpPhaseShort").textContent = "All done";
  toast("Shaders preloaded", `Done after ${clock(message.seconds)}.` + (thenPlay ? " The game is starting." : ""));
  renderCompile();
  setTimeout(() => {
    if (!cp.active || !cp.finished) return;
    wipe();
    setTimeout(closeCompile, 350);
  }, 2200);
}

function logLine(line) {
  const text = String(line).replace(/\x1b\[[0-9;]*m/g, "").trim();
  if (!text) return;
  const log = $("#cpLog");
  log.appendChild(h("span", "", text));
  while (log.children.length > 6) log.firstChild.remove();
}

const STREAM_COLORS = ["#ff3d7f", "#ffa53c", "#2fd6c6", "#ffd36b"];
function spawnStream() {
  if (!cp.active || cp.hidden || cp.finished || document.hidden) return;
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

function sectionLabel(name) {
  return SECTION_NAMES[name] || (name ? name.charAt(0).toUpperCase() + name.slice(1) : "General");
}

function sections() {
  return app.s.settings.sections;
}

function isLauncherCat(id) {
  return LAUNCHER_CATS.some(c => c.id === id);
}

function changedSetting(setting) {
  return setting.values.length > 0 && setting.value !== "default";
}

function catButton(id, label, icon) {
  const button = h("button", "cat" + (id === app.cat ? " on" : ""));
  button.dataset.cat = id;
  button.innerHTML = `<svg viewBox="0 0 24 24"><path d="${icon}"/></svg><span></span><em></em>`;
  $("span", button).textContent = label;
  button.addEventListener("click", () => pickCat(id));
  return button;
}

function renderCats() {
  const nav = $("#cats");
  nav.innerHTML = `<i class="cat-pill"></i>`;
  sections().forEach(section => nav.appendChild(catButton(section.name, sectionLabel(section.name), ICONS[section.name] || ICONS.section)));
  nav.appendChild(h("div", "cat-sep", "Launcher"));
  LAUNCHER_CATS.forEach(c => nav.appendChild(catButton(c.id, c.label, ICONS[c.id])));
  renderCatCounts();
}

function renderCatCounts() {
  $$("#cats .cat").forEach(button => {
    const section = sections().find(x => x.name === button.dataset.cat);
    const n = section ? section.settings.filter(changedSetting).length : 0;
    const em = $("em", button);
    em.textContent = n || "";
    em.classList.toggle("on", n > 0);
    em.title = n ? `${n} changed from the default` : "";
  });
}

function placeCatPill(animate) {
  const pill = $("#cats .cat-pill");
  const on = $(`#cats .cat[data-cat="${CSS.escape(app.cat || "")}"]`);
  if (!pill) return;
  if (!on || app.query) { pill.style.opacity = 0; return; }
  if (!animate) pill.style.transition = "none";
  pill.style.opacity = 1;
  pill.style.top = on.offsetTop + "px";
  pill.style.height = on.offsetHeight + "px";
  if (!animate) requestAnimationFrame(() => { pill.style.transition = ""; });
}

function pickCat(id) {
  app.cat = id;
  app.query = "";
  $("#search").value = "";
  $$("#cats .cat").forEach(b => b.classList.toggle("on", b.dataset.cat === id));
  placeCatPill(true);
  renderSetList(true);
}

function validCat() {
  const names = sections().map(x => x.name);
  if (!app.cat || (!names.includes(app.cat) && !isLauncherCat(app.cat))) app.cat = names.length ? names[0] : "launch";
}

function renderSettings(animate) {
  const key = JSON.stringify(sections().map(x => [x.name, x.settings.length]));
  validCat();
  if (key !== app.settingsKey) {
    app.settingsKey = key;
    renderCats();
    requestAnimationFrame(() => placeCatPill(false));
  } else renderCatCounts();
  const active = document.activeElement;
  if (!animate && active && active.closest("#setList") && (active.tagName === "INPUT" || active.tagName === "SELECT")) return;
  renderSetList(animate);
}

function renderSetHead() {
  const s = app.s;
  const launcher = isLauncherCat(app.cat) && !app.query;
  const notes = [];
  if (!launcher) {
    if (!s.settings.exists) notes.push("settings.ini does not exist yet: the game creates it on its first start. After that you can set everything here.");
    if (s.settings.error) notes.push("settings.ini cannot be read: " + s.settings.error);
    if (app.running && app.running.kind === "play") notes.push("The game is running. For changes that apply at once use the in-game menu (F10); what you change here the game reads at the next start at the latest.");
  }
  $("#setBanner").hidden = !notes.length;
  $("#setBanner").textContent = notes.join(" ");
  $("#setEyebrow").textContent = launcher ? "Launcher" : "settings.ini";
  if (app.query) {
    $("#catTitle").textContent = "Search";
    $("#catSub").textContent = `Results for “${app.query}”`;
  } else if (launcher) {
    const c = LAUNCHER_CATS.find(x => x.id === app.cat);
    $("#catTitle").textContent = c.label;
    $("#catSub").textContent = c.sub;
  } else {
    const section = sections().find(x => x.name === app.cat);
    $("#catTitle").textContent = sectionLabel(app.cat);
    $("#catSub").textContent = section && section.about ? section.about : `${section ? section.settings.length : 0} settings`;
  }
  const what = !app.query && app.cat === "launch" ? "options_file" : !app.query && app.cat === "launcher" ? "logs" : "settings_file";
  $("#setFile").textContent = what === "settings_file" ? s.settings.path || "–" : `${s.root}\\${what === "logs" ? "logs" : "options.ini"}`;
  $("#btnOpenFile").textContent = what === "logs" ? "Open logs" : "Open file";
  $("#btnOpenFile").disabled = what === "settings_file" && !s.settings.exists;
  $("#btnOpenFile").dataset.what = what;
}

function escapeHtml(text) {
  return String(text).replace(/[&<>"]/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", "\"": "&quot;" }[c]));
}

function marked(text) {
  const safe = escapeHtml(text || "");
  if (!app.query) return safe;
  const q = escapeHtml(app.query).replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return safe.replace(new RegExp(q, "gi"), m => `<mark>${m}</mark>`);
}

function renderSetList(animate) {
  renderSetHead();
  const s = app.s;
  const list = $("#setList");
  const top = list.scrollTop;
  list.innerHTML = "";
  let i = 0;
  const add = row => {
    row.style.setProperty("--i", i++);
    if (!animate) row.classList.add("static");
    list.appendChild(row);
  };
  const query = app.query.toLowerCase();
  if (!query && app.cat === "launch") launchRows().forEach(add);
  else if (!query && app.cat === "launcher") launcherRows().forEach(add);
  else if (!s.settings.exists) {
    const empty = h("div", "empty");
    empty.append(h("b", "", "No game settings yet"), h("p", "", "Start the game once: it writes data\\7952987A\\settings.ini with every setting and its description."));
    list.appendChild(empty);
  } else {
    let shown = 0;
    sections().forEach(section => {
      if (!query && section.name !== app.cat) return;
      section.settings
        .filter(setting => !query || `${setting.title} ${setting.about} ${setting.key}`.toLowerCase().includes(query))
        .forEach(setting => { add(settingRow(section, setting)); shown++; });
    });
    if (!shown) list.appendChild(h("p", "none", "No setting matches."));
    else if (!query && s.settings.header) list.appendChild(h("p", "file-note", s.settings.header));
  }
  list.scrollTop = animate ? 0 : top;
}

function settingControl(section, setting) {
  const change = value => send("set_game_setting", { section: section.name, key: setting.key, value });
  if (setting.values.length) return choice(setting.values.map(v => [v, v === "default" ? "Default" : v]), setting.value, change);
  const input = h("input", "input text-input");
  input.value = setting.value;
  input.spellcheck = false;
  input.addEventListener("change", () => {
    const value = input.value.trim();
    if (value) change(value);
    else input.value = setting.value;
  });
  input.addEventListener("keydown", e => { if (e.key === "Enter") input.blur(); });
  return input;
}

function settingRow(section, setting) {
  const row = h("div", "row");
  row.dataset.key = setting.key;
  row.innerHTML = `<div class="row-text"><b></b><p></p></div><div class="row-ctrl"><button class="undo" title="Back to the default">${UNDO}</button></div>`;
  const title = $("b", row);
  title.innerHTML = marked(setting.title);
  if (app.query) title.appendChild(h("em", "tagline cat-tag", sectionLabel(section.name)));
  if (changedSetting(setting)) title.appendChild(h("em", "tagline changed", "Changed"));
  const about = $("p", row);
  if (setting.about) about.innerHTML = marked(setting.about);
  else about.remove();
  const meta = h("small", "meta");
  const code = h("code");
  code.innerHTML = marked(setting.key);
  meta.appendChild(code);
  if (setting.effect) meta.append(document.createTextNode(" · " + setting.effect));
  $(".row-text", row).appendChild(meta);
  $(".row-ctrl", row).appendChild(settingControl(section, setting));
  const undo = $(".undo", row);
  undo.classList.toggle("on", changedSetting(setting));
  undo.addEventListener("click", () => send("set_game_setting", { section: section.name, key: setting.key, value: "default" }));
  return row;
}

function optionRow(label, about, controls) {
  const row = h("div", "row");
  row.innerHTML = `<div class="row-text"><b></b><p></p></div><div class="row-ctrl"></div>`;
  $("b", row).textContent = label;
  if (about) $("p", row).textContent = about;
  else $("p", row).remove();
  [].concat(controls).forEach(control => $(".row-ctrl", row).appendChild(control));
  return row;
}

function button(label, onClick, className = "ghost") {
  const element = h("button", className, label);
  element.addEventListener("click", onClick);
  return element;
}

function textInput(value, placeholder, onChange, className = "input text-input") {
  const input = h("input", className);
  input.value = value;
  input.placeholder = placeholder || "";
  input.spellcheck = false;
  input.addEventListener("change", () => onChange(input.value.trim()));
  input.addEventListener("keydown", e => { if (e.key === "Enter") input.blur(); });
  return input;
}

function ownedParts(owned) {
  return (owned || "").split(",").map(part => part.trim().toLowerCase()).filter(part => part && part !== "none");
}

function setOwned(names, extra) {
  const ids = extra.split(/[,\s]+/).map(id => id.trim().toLowerCase()).filter(Boolean);
  const list = [...names, ...ids];
  setOption("owned", list.length ? list.join(", ") : "none");
}

function launchRows() {
  const s = app.s;
  const o = s.options;
  const rows = [];
  rows.push(optionRow("Game folder", o.game_dir_from === "game-dir.txt" ? "Taken from game-dir.txt." : "The folder with game_scarlett_master.exe.", [h("span", "path selectable", o.game_dir || "not chosen"), button("Change", openModal)]));
  rows.push(optionRow("Streaming budget (MB)", "Empty = default. A smaller number than the game's (6236 as Series X, 3977 as Series S) for cards with little memory, about 2000.",
    textInput(o.stream_budget === "default" ? "" : o.stream_budget, "default", v => setOption("stream_budget", v || "default"), "input number-input")));
  const parts = ownedParts(o.owned);
  const names = ADD_ON_KEYS.filter(name => parts.includes(name));
  const extra = textInput(parts.filter(part => !ADD_ON_KEYS.includes(part)).join(", "), "more store ids", v => setOwned(names, v));
  rows.push(optionRow("Ultimate Edition Upgrade", "Do you own it on your console account?", toggle(names.includes("ultimate"), on => setOwned(ADD_ON_KEYS.filter(n => n === "ultimate" ? on : names.includes(n)), extra.value))));
  rows.push(optionRow("Vice City Pack", "Do you own it on your console account?", toggle(names.includes("vicecity"), on => setOwned(ADD_ON_KEYS.filter(n => n === "vicecity" ? on : names.includes(n)), extra.value))));
  rows.push(optionRow("More add-ons", "12-character store ids, separated by commas.", extra));
  if (o.problems.length) {
    const problems = h("div", "row problems");
    o.problems.forEach(problem => problems.appendChild(h("p", "", problem)));
    rows.push(problems);
  }
  return rows;
}

function launcherRows() {
  const s = app.s;
  const rows = [];
  rows.push(optionRow("Update automatically", "Installs new builds at start, before anything else happens.", toggle(s.config.auto_update, v => setConfig("auto_update", v))));
  rows.push(optionRow("Check for updates", "Asks the update server for a new build now.", button("Check", () => send("check_update"))));
  rows.push(optionRow("Preload shaders before playing", "After every new pinguu.exe, build all pipelines once before the game starts.", toggle(s.config.preload_before_play, v => setConfig("preload_before_play", v))));
  rows.push(optionRow("As Xbox Series S", "Otherwise the game sees a Series X.", toggle(s.config.series_s, v => setConfig("series_s", v))));
  rows.push(optionRow("Show the intro video", "Otherwise the game goes straight to the menu (-skipToIIS).", toggle(s.config.intro, v => setConfig("intro", v))));
  rows.push(optionRow("Folders and files", `Pinguu Launcher ${s.version} · ${s.root}`, [
    button("Install folder", () => send("open", { what: "root" })),
    button("Logs", () => send("open", { what: "logs" })),
    button("Last log", () => send("open", { what: "play_log" })),
    button("options.ini", () => send("open", { what: "options_file" })),
  ]));
  return rows;
}

function openSettings(cat) {
  if (!app.s) return;
  if (cat) { app.cat = cat; app.query = ""; $("#search").value = ""; }
  app.settingsKey = "";
  renderSettings(true);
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
  $("#pathInput").value = app.s ? app.s.options.game_dir : "";
  $("#pathError").textContent = "";
  document.body.classList.add("modal-open");
  setTimeout(() => $("#pathInput").focus(), 300);
}

function closeModal() {
  document.body.classList.remove("modal-open");
}

function firstSection() {
  return app.s && sections().length ? sections()[0].name : "launch";
}

const slides = $$(".slide");
let current = 0, autoTimer = 0, hovering = false;
function layoutSlides() {
  const n = slides.length;
  slides.forEach((slide, i) => {
    const p = (i - current + n) % n;
    slide.dataset.pos = p === 0 ? 0 : p === 1 ? 1 : p === n - 1 ? -1 : 2;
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
  slides.forEach((slide, i) => {
    const d = document.createElement("button");
    d.addEventListener("click", () => { current = i; layoutSlides(); restartAuto(); });
    dots.appendChild(d);
    slide.addEventListener("click", () => { if (slide.dataset.pos === "1") go(1); });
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

window.beforeClose = () => {
  if (updateBusy()) {
    ask("Update running", "Closing now interrupts the update. The current install stays usable; the update continues at the next start.", "Close anyway", () => send("close"));
    return false;
  }
  if (app.running && app.running.kind === "preload") {
    ask("Preload running", "Without the launcher the preload would go on invisibly. Cancel and close? Finished work is kept.", "Cancel and close", () => { send("stop"); setTimeout(() => send("close"), 400); });
    return false;
  }
  return true;
};

setupChrome();
$$(".skyline").forEach(skyline);
$("#prev").addEventListener("click", () => go(-1));
$("#next").addEventListener("click", () => go(1));
$("#carousel").addEventListener("mouseenter", () => { hovering = true; });
$("#carousel").addEventListener("mouseleave", () => { hovering = false; });
$("#btnSettings").addEventListener("click", () => openSettings(firstSection()));
$("#btnOptions").addEventListener("click", () => openSettings("launch"));
$("#btnTune").addEventListener("click", () => openSettings("launch"));
$("#btnAll").addEventListener("click", () => openSettings(firstSection()));
$("#setClose").addEventListener("click", closeSettings);
$("#setDone").addEventListener("click", closeSettings);
$("#setFile").addEventListener("click", () => $("#btnOpenFile").click());
$("#btnOpenFile").addEventListener("click", e => { if (!e.currentTarget.disabled) send("open", { what: e.currentTarget.dataset.what || "settings_file" }); });
$("#search").addEventListener("input", e => {
  app.query = e.target.value.trim();
  placeCatPill(true);
  renderSetList(true);
});
$("#updLine").addEventListener("click", () => {
  if (updateBusy() || app.update.status === "checking") return;
  if (["available", "waiting"].includes(app.update.status)) return $("#updateCard").classList.add("on");
  send("check_update");
});
$("#btnUpdate").addEventListener("click", () => send("install_update"));
$("#btnUpdateCancel").addEventListener("click", () => send("cancel_update"));
$("#scrim").addEventListener("click", () => {
  if (document.body.classList.contains("confirm-open")) return closeAsk(false);
  closeSettings();
  closeModal();
});
$("#dirChip").addEventListener("click", openModal);
$("#modalCancel").addEventListener("click", closeModal);
$("#btnBrowse").addEventListener("click", () => send("pick_dir"));
$("#modalOk").addEventListener("click", () => setOption("game_dir", $("#pathInput").value));
$("#pathInput").addEventListener("keydown", e => { if (e.key === "Enter") $("#modalOk").click(); });
$("#btnFolder").addEventListener("click", () => send("open", { what: "root" }));
$("#btnPreload").addEventListener("click", () => {
  if (!app.s || app.running || updateBusy()) return;
  ask("Preload shaders?", "pinguu.exe now builds every known pipeline without a window and translates its shaders. With a finished cache this takes about 20 seconds, after a translator change 15 minutes or more.", "Preload", () => send("preload"));
});
$("#cpHide").addEventListener("click", hideCompile);
$("#cpCancel").addEventListener("click", () => ask("Cancel the preload?", "pinguu.exe is stopped. Everything already translated is kept; the next preload continues from there.", "Cancel preload", () => {
  $("#cpCancel").textContent = "Stopping…";
  $("#cpCancel").disabled = true;
  send("stop");
}, "Keep preloading"));
$("#status").addEventListener("click", () => { if (cp.active && cp.hidden) showCompile(); });

document.addEventListener("keydown", e => {
  const body = document.body.classList;
  if (body.contains("confirm-open")) return;
  if (e.key === "Escape") {
    if (body.contains("modal-open")) return closeModal();
    if (body.contains("settings-open")) return closeSettings();
    if (body.contains("compile-open")) return hideCompile();
  }
  if (e.ctrlKey && e.key.toLowerCase() === "f" && body.contains("settings-open")) { e.preventDefault(); $("#search").focus(); }
  if (app.booted && !document.body.matches(".settings-open,.modal-open,.compile-open") && e.target.tagName !== "INPUT") {
    if (e.key === "ArrowRight") go(1);
    if (e.key === "ArrowLeft") go(-1);
  }
});
window.addEventListener("focus", () => { if (app.booted) send("state"); });

const play = $("#btnPlay");
let holdTimer = 0;
play.addEventListener("click", () => {
  if (!app.s || app.running || updateBusy() || play.classList.contains("busy")) return;
  if (app.s.exe_present && app.s.need_dir) return openModal();
  setPlay("busy");
  setStatus("busy", "Starting the game", app.s.preload_needed && app.s.config.preload_before_play ? "Shaders are preloaded first…" : "pinguu.exe is starting…", "");
  wipe();
  setTimeout(() => send("play"), 450);
});
const endHold = () => { play.classList.remove("holding"); clearTimeout(holdTimer); };
play.addEventListener("pointerdown", () => {
  if (!app.running || app.running.kind !== "play") return;
  play.classList.add("holding");
  holdTimer = setTimeout(() => {
    play.classList.remove("holding");
    setStatus("busy", "Stopping", `pinguu.exe · PID ${app.running ? app.running.pid : ""}`, "");
    send("stop");
  }, 1200);
});
play.addEventListener("pointerup", endHold);
play.addEventListener("pointerleave", endHold);

ambientClock(60);
send("shown");
setTimeout(() => {
  step("Starting up", 8);
  send("ready");
}, 250);
