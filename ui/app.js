"use strict";

const SECTION_NAMES = { picture: "Bild", untested: "Ungetestet" };
const ADD_ON_KEYS = ["ultimate", "vicecity"];
const BUSY_UPDATE = ["downloading", "installing", "launcher"];

const app = {
  s: null,
  update: { status: "idle" },
  progress: null,
  updateEta: new Eta(20),
  running: null,
  booted: false,
  view: "home",
  section: null,
  query: "",
  settingsKey: "",
  logLines: [],
};

const pl = { active: false, hidden: false, eta: new Eta(30), made: 0, of: 0, listed: false, timer: 0, thenPlay: false, seen: false };

handlers.state = message => {
  const first = !app.s;
  app.s = message;
  app.update = message.update;
  if (message.running && !app.running) {
    app.running = { kind: message.running.kind, pid: message.running.pid, since: Date.now() - message.running.seconds * 1000, external: message.running.external };
  }
  if (!message.running && app.running && app.running.external) app.running = null;
  if (first) boot();
  renderAll();
};

handlers.update = message => {
  const before = app.update.status;
  app.update = message.update;
  if (!BUSY_UPDATE.includes(app.update.status)) app.progress = null;
  if (BUSY_UPDATE.includes(app.update.status) && !BUSY_UPDATE.includes(before)) app.updateEta.reset();
  if (app.update.status === "installed" && before !== "installed") toast("Update installiert", app.s && app.s.installed ? `Build ${app.s.installed.build}` : "");
  if (app.update.status === "error") toast("Update fehlgeschlagen", app.update.detail, "error", 8000);
  renderUpdate();
  renderDock();
};

handlers.update_progress = message => {
  app.progress = message.progress;
  if (app.progress.phase === "download" || app.progress.phase === "launcher") app.updateEta.add(app.progress.done_bytes);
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
    toast("Spielordner gespeichert", message.value || "");
  }
  ["#quickSaved", "#optSaved", "#cfgSaved"].forEach(id => flash($(id)));
  const row = message.key && $(`.row[data-key="${CSS.escape(message.key)}"]`);
  if (row) flash(row);
};

handlers.save_failed = message => {
  if (message.key === "game_dir" && document.body.classList.contains("modal-open")) {
    $("#pathError").textContent = message.reason;
    shake($("#modal .modal-card"));
    return;
  }
  toast("Nicht gespeichert", message.reason, "error", 7000);
};

handlers.notice = message => toast(message.title, message.text, "warn", 6000);

handlers.launched = message => {
  app.running = { kind: message.kind, pid: message.pid, since: Date.now(), external: false };
  if (message.kind === "preload") openPreload(message.then_play);
  else {
    if (pl.active) closePreload();
    app.logLines = [];
    $("#log").textContent = "";
    toast("Spiel gestartet", `pinguu.exe · PID ${message.pid}`);
  }
  renderDock();
};

handlers.launch_failed = message => {
  if (message.kind === "preload") closePreload();
  toast(message.kind === "preload" ? "Vorladen nicht möglich" : "Start nicht möglich", message.reason, "error", 7000);
  if (message.need_dir) openModal();
  renderDock();
};

handlers.lines = message => {
  app.logLines.push(...message.lines);
  if (app.logLines.length > 300) app.logLines.splice(0, app.logLines.length - 300);
  const log = $("#log");
  const atBottom = log.scrollTop + log.clientHeight >= log.scrollHeight - 8;
  log.textContent = app.logLines.join("\n");
  if (atBottom) log.scrollTop = log.scrollHeight;
  if (message.kind === "preload") $("#plLog").textContent = app.logLines.slice(-6).join("\n");
};

handlers.preload_progress = message => {
  pl.made = message.made;
  pl.of = message.of;
  pl.listed = message.listed;
  pl.seen = true;
  pl.eta.add(message.made);
  renderPreload();
};

handlers.exited = message => {
  app.running = null;
  if (message.kind === "preload") {
    closePreload();
    if (message.preload_done && message.code === 0) {
      toast("Shader vorgeladen", `Fertig nach ${clock(message.seconds)}.` + (message.then_play && !message.cancelled ? " Das Spiel startet." : ""));
    } else if (message.cancelled) {
      toast("Vorladen abgebrochen", "Alles, was schon übersetzt ist, bleibt erhalten.", "warn");
    } else if (!message.then_play) {
      toast("Vorladen beendet", `Exit-Code ${message.code} nach ${clock(message.seconds)}. Details in logs\\preload.log.`, "error", 8000);
    }
  } else if (message.code === 0 || message.cancelled) {
    toast("Spiel beendet", `Gespielt: ${clock(message.seconds)}`);
  } else {
    toast(`Spiel beendet mit Code ${message.code}`, `Nach ${clock(message.seconds)}. Details in logs\\play.log.`, "error", 8000);
  }
  renderDock();
};

handlers.preload_failed = message => {
  ask(
    "Vorladen fehlgeschlagen",
    `pinguu.exe hat das Vorladen mit Exit-Code ${message.code} beendet (Details in logs\\preload.log). Trotzdem ohne Vorladen spielen?`,
    "Ohne Vorladen spielen",
    () => send("play", { skip_preload: true }),
  );
};

function flash(element) {
  if (!element) return;
  element.classList.add("flash");
  clearTimeout(element._flash);
  element._flash = setTimeout(() => element.classList.remove("flash"), 1200);
}

function shake(element) {
  element.classList.remove("shake");
  void element.offsetWidth;
  element.classList.add("shake");
}

function boot() {
  $("#splashText").textContent = "Bereit";
  setTimeout(() => {
    document.body.classList.remove("booting");
    document.body.classList.add("ready");
    app.booted = true;
    if (app.s.exe_present && app.s.need_dir) setTimeout(openModal, 600);
  }, 350);
}

function renderAll() {
  renderBuild();
  renderQuick();
  renderUpdate();
  renderDock();
  renderSettings();
  renderOptions();
}

function renderBuild() {
  const s = app.s;
  const installed = s.installed;
  $("#buildMeta").textContent = installed
    ? `Build ${installed.build}${installed.commit ? " · " + installed.commit : ""}${installed.published ? " · " + dateText(installed.published) : ""}`
    : s.exe_present ? "Nicht über den Launcher installiert" : "Noch nicht installiert";
  if (installed && installed.notes) $("#heroNotes").textContent = installed.notes;
  const settings = s.settings;
  const checks = [
    ["Programm", s.exe_present, s.exe_present ? "bin\\pinguu.exe ist da" : "wird beim Update installiert"],
    ["Spielordner", !s.need_dir, s.need_dir ? "noch nicht gewählt" : s.options.game_dir],
    ["Spieleinstellungen", settings.exists, settings.exists ? "settings.ini vorhanden" : "legt das Spiel beim ersten Start an"],
    ["Shader", !s.preload_needed, s.preload_needed ? "werden vor dem nächsten Start vorgeladen" : "für diesen Build vorgeladen"],
  ];
  if (s.options.problems.length) checks.push(["options.ini", false, s.options.problems[0]]);
  const list = $("#checks");
  list.innerHTML = "";
  checks.forEach(([label, ok, note]) => {
    const item = h("li", "check" + (ok ? " ok" : ""));
    const text = h("div");
    text.append(h("b", "", label), h("small", "", note));
    item.append(h("i"), text);
    list.appendChild(item);
  });
}

function setOption(key, value) {
  send("set_option", { key, value });
}

function setConfig(key, value) {
  send("set_config", { key, value });
}

function resolutionOptions() {
  return [["default", "Standard"], ...app.s.resolutions.map(r => [r, r.replace("x", " × ")])];
}

function quickRow(label, control) {
  const row = h("div", "qrow");
  row.append(h("span", "", label), control);
  return row;
}

function renderQuick() {
  const s = app.s;
  const box = $("#quick");
  box.innerHTML = "";
  box.append(
    quickRow("Konsole", segmented([[false, "Series X"], [true, "Series S"]], s.config.series_s, v => setConfig("series_s", v))),
    quickRow("Bildrate", segmented(s.frame_rates.map(r => [r, r]), s.options.frame_rate, v => setOption("frame_rate", v))),
    quickRow("Auflösung", select(resolutionOptions(), s.options.resolution, v => setOption("resolution", v))),
    quickRow("Intro-Video", toggle(s.config.intro, v => setConfig("intro", v))),
  );
}

function updateBusy() {
  return BUSY_UPDATE.includes(app.update.status);
}

function renderUpdate() {
  const u = app.update;
  const card = $("#updateCard");
  card.dataset.status = u.status;
  let title = "Updates", sub = "";
  const show = { check: true, update: false, cancel: false, progress: false, notes: false };
  switch (u.status) {
    case "checking": title = "Suche nach Updates…"; sub = "Frage die Update-Quelle."; show.check = false; break;
    case "unreachable":
      title = "Kein Update-Server erreichbar";
      sub = app.s && !app.s.exe_present ? "Ohne Update-Server lässt sich das Programm nicht installieren. " + u.detail : u.detail;
      break;
    case "invalid": title = "Update-Manifest ungültig"; sub = u.detail; break;
    case "current": title = "Auf dem neuesten Stand"; sub = u.installed_build ? `Build ${u.installed_build}` : ""; break;
    case "available":
      title = u.fresh ? `Build ${u.build} bereit zur Installation` : `Update auf Build ${u.build} verfügbar`;
      sub = [u.files ? `${u.files} Datei${u.files === 1 ? "" : "en"} · ${fmtBytes(u.bytes)}` : "", u.removals ? `${u.removals} entfernt` : "", u.launcher && u.launcher_allowed ? `neuer Launcher ${u.launcher}` : ""].filter(Boolean).join(" · ") || "Kleinigkeiten";
      show.update = true;
      show.notes = !!u.notes;
      break;
    case "launcher": title = "Launcher wird aktualisiert…"; sub = "Danach startet er von selbst neu."; show.check = false; show.cancel = true; show.progress = true; break;
    case "downloading": title = u.fresh ? "Programm wird installiert…" : `Update auf Build ${u.build} läuft…`; show.check = false; show.cancel = true; show.progress = true; show.notes = !!u.notes; break;
    case "waiting": title = "Update wartet"; sub = u.detail; show.update = true; break;
    case "installed": title = "Update installiert"; sub = app.s && app.s.installed ? `Build ${app.s.installed.build} ist jetzt aktiv.` : ""; break;
    case "error": title = "Update fehlgeschlagen"; sub = u.detail + " Die bisherige Installation bleibt unverändert."; show.update = !!u.build; break;
    default: sub = "";
  }
  const p = app.progress;
  if (show.progress && p) {
    const pct = p.total_bytes ? p.done_bytes / p.total_bytes : 0;
    if (p.phase === "install") {
      sub = `Dateien werden ersetzt (${p.files_done}/${p.files_total})`;
      $("#updBar").style.width = "100%";
      $("#updEta").textContent = "";
    } else {
      sub = `${fmtBytes(p.done_bytes)} von ${fmtBytes(p.total_bytes)} · Datei ${Math.min(p.files_done + 1, p.files_total)}/${p.files_total}`;
      $("#updBar").style.width = (pct * 100).toFixed(1) + "%";
      const rate = app.updateEta.rate();
      $("#updEta").textContent = (rate ? fmtBytes(rate) + "/s · " : "") + etaText(app.updateEta.remaining(p.total_bytes));
    }
    $("#updFile").textContent = p.file || "";
  }
  $("#updTitle").textContent = title;
  $("#updSub").textContent = sub;
  $("#btnCheck").hidden = !show.check;
  $("#btnUpdate").hidden = !show.update;
  $("#btnUpdate").textContent = u.status === "error" ? "Erneut versuchen" : "Aktualisieren";
  $("#btnUpdateCancel").hidden = !show.cancel;
  $("#updProgress").hidden = !show.progress;
  $("#updNotes").hidden = !show.notes;
  $("#updNotes").textContent = u.notes || "";
}

function setStatus(kind, title, sub, meta) {
  $("#status").dataset.state = kind;
  $("#stTitle").textContent = title;
  $("#stSub").textContent = sub;
  $("#stMeta").textContent = meta || "";
}

let dockTimer = 0;
function renderDock() {
  clearInterval(dockTimer);
  const s = app.s;
  if (!s) return;
  const play = $("#btnPlay");
  const label = $("#playLabel");
  $("#stRight").textContent = `Launcher ${s.version}`;
  play.classList.remove("running", "busy");
  play.disabled = false;
  $("#btnPreload").disabled = !!app.running || updateBusy() || !!s.launch_problem;
  $("#dockBar").style.width = "0%";
  if (app.running && app.running.kind === "preload") {
    play.classList.add("busy");
    label.textContent = "VORLADEN…";
    play.disabled = true;
    const tick = () => {
      const pct = pl.of ? Math.round((pl.made / pl.of) * 100) : 0;
      setStatus("compiling", `Shader werden vorgeladen · ${pct} %`, pl.hidden ? "Klicken, um den Fortschritt zu zeigen" : "pinguu.exe baut alle Pipelines", clock((Date.now() - app.running.since) / 1000));
      $("#dockBar").style.width = pct + "%";
    };
    tick();
    dockTimer = setInterval(tick, 1000);
    return;
  }
  if (app.running) {
    play.classList.add("running");
    label.textContent = "BEENDEN";
    const tick = () => setStatus("running", "Spiel läuft", app.running.external ? "außerhalb des Launchers gestartet" : `pinguu.exe · PID ${app.running.pid}`, app.running.external ? "" : clock((Date.now() - app.running.since) / 1000));
    tick();
    dockTimer = setInterval(tick, 1000);
    return;
  }
  if (updateBusy()) {
    play.classList.add("busy");
    play.disabled = true;
    label.textContent = "UPDATE…";
    const p = app.progress;
    setStatus("compiling", "Update läuft", p && p.file ? p.file : "", "");
    if (p && p.total_bytes) $("#dockBar").style.width = ((p.done_bytes / p.total_bytes) * 100).toFixed(1) + "%";
    return;
  }
  label.textContent = "SPIELEN";
  if (!s.exe_present) {
    play.disabled = true;
    setStatus("error", "Programm nicht installiert", app.update.status === "checking" ? "Update-Quelle wird gefragt…" : "Installiere es über „Aktualisieren“.", "");
    return;
  }
  if (s.launch_problem) {
    setStatus("error", "Noch nicht startklar", s.launch_problem, "");
    return;
  }
  const parts = [s.config.series_s ? "Series S" : "Series X", `${s.options.frame_rate} FPS`, s.options.resolution === "default" ? "Auflösung Standard" : s.options.resolution];
  setStatus("idle", "Bereit zum Spielen", parts.join(" · ") + (s.preload_needed && s.config.preload_before_play ? " · Shader werden vorher vorgeladen" : ""), "");
}

function openPreload(thenPlay) {
  Object.assign(pl, { active: true, hidden: false, made: 0, of: 0, listed: false, thenPlay, seen: false });
  pl.eta.reset();
  $("#plTitle").textContent = thenPlay ? "Vor dem Start: Shader vorladen" : "Shader vorladen";
  $("#plSub").textContent = "pinguu.exe liest die Liste der Pipelines.";
  $("#plLog").textContent = "";
  $("#plCancel").textContent = "Abbrechen";
  $("#plCancel").disabled = false;
  renderPreload();
  clearInterval(pl.timer);
  pl.timer = setInterval(renderPreload, 1000);
  document.body.classList.add("preload-open");
  $("#preload").setAttribute("aria-hidden", "false");
}

function closePreload() {
  clearInterval(pl.timer);
  pl.active = false;
  document.body.classList.remove("preload-open");
  $("#preload").setAttribute("aria-hidden", "true");
  $("#status").classList.remove("clickable");
}

function hidePreload() {
  pl.hidden = true;
  document.body.classList.remove("preload-open");
  $("#status").classList.add("clickable");
  renderDock();
}

function showPreload() {
  if (!pl.active) return;
  pl.hidden = false;
  $("#status").classList.remove("clickable");
  document.body.classList.add("preload-open");
  renderDock();
}

function renderPreload() {
  if (!pl.active) return;
  const fraction = pl.of ? Math.min(1, pl.made / pl.of) : 0;
  $("#plPct").textContent = Math.floor(fraction * 100);
  $("#plBar").style.width = (fraction * 100).toFixed(1) + "%";
  $("#plCount").textContent = pl.seen ? `${fmtNum(pl.made)} / ${fmtNum(pl.of)}` : "–";
  const rate = pl.eta.rate();
  $("#plRate").textContent = rate === null ? "–" : `${rate >= 10 ? fmtNum(rate) : rate.toFixed(1).replace(".", ",")}/s`;
  $("#plEta").textContent = !pl.seen ? "–" : pl.listed ? etaText(pl.eta.remaining(pl.of)) : "Liste wird gelesen…";
  $("#plElapsed").textContent = clock(pl.eta.elapsed());
  if (pl.seen) $("#plSub").textContent = pl.listed ? "Pipelines werden gebaut und Shader übersetzt." : "Die Liste der Pipelines wird noch gelesen; die Gesamtzahl kann noch wachsen.";
}

function sectionLabel(name) {
  return SECTION_NAMES[name] || (name ? name.charAt(0).toUpperCase() + name.slice(1) : "Allgemein");
}

function renderSettings() {
  const settings = app.s.settings;
  const key = JSON.stringify(settings) + (app.running ? "1" : "0");
  if (key === app.settingsKey) return;
  app.settingsKey = key;
  $("#setPath").textContent = settings.path;
  $("#btnOpenSettings").disabled = !settings.exists;
  const banner = $("#setBanner");
  const notes = [];
  if (!settings.exists) notes.push("Diese Datei gibt es noch nicht: das Spiel legt settings.ini bei seinem ersten Start an. Danach kannst du hier alles einstellen.");
  if (settings.error) notes.push("settings.ini ist nicht lesbar: " + settings.error);
  if (app.running) notes.push("Das Spiel läuft. Änderungen im Spiel gehen sofort über das Menü (F10); was du hier änderst, liest das Spiel spätestens beim nächsten Start.");
  banner.hidden = !notes.length;
  banner.textContent = notes.join(" ");
  const nav = $("#sections");
  nav.innerHTML = "";
  if (!settings.sections.some(section => section.name === app.section)) app.section = settings.sections.length ? settings.sections[0].name : null;
  settings.sections.forEach(section => {
    const button = h("button", "sec" + (section.name === app.section && !app.query ? " on" : ""));
    button.append(h("span", "", sectionLabel(section.name)), h("em", "", String(section.settings.length)));
    button.addEventListener("click", () => {
      app.section = section.name;
      app.query = "";
      $("#search").value = "";
      app.settingsKey = "";
      renderSettings();
      $("#setList").scrollTop = 0;
    });
    nav.appendChild(button);
  });
  renderSettingList();
}

function settingControl(section, setting) {
  const change = value => send("set_game_setting", { section: section.name, key: setting.key, value });
  if (setting.values.length) {
    const options = setting.values.map(v => [v, v === "default" ? "default (Standard)" : v]);
    return select(options, setting.value, change);
  }
  const input = h("input", "input text-input");
  input.value = setting.value;
  input.spellcheck = false;
  input.addEventListener("change", () => {
    const value = input.value.trim();
    if (value) change(value);
    else input.value = setting.value;
  });
  return input;
}

function settingRow(section, setting) {
  const row = h("div", "row");
  row.dataset.key = setting.key;
  const text = h("div", "row-text");
  const title = h("b", "", setting.title);
  if (setting.value !== "default" && setting.values.length) title.appendChild(h("em", "tag", "geändert"));
  text.appendChild(title);
  if (setting.about) text.appendChild(h("p", "", setting.about));
  const meta = h("small", "meta");
  meta.append(h("code", "", setting.key));
  if (setting.effect) meta.append(document.createTextNode(" · " + setting.effect));
  text.appendChild(meta);
  const control = h("div", "row-ctrl");
  control.appendChild(settingControl(section, setting));
  row.append(text, control);
  return row;
}

function renderSettingList() {
  const settings = app.s.settings;
  const list = $("#setList");
  const top = list.scrollTop;
  list.innerHTML = "";
  if (!settings.exists) {
    const empty = h("div", "empty");
    empty.append(h("b", "", "Noch keine Spieleinstellungen"), h("p", "", "Starte das Spiel einmal: es schreibt data\\7952987A\\settings.ini mit allen Einstellungen und ihren Beschreibungen."));
    list.appendChild(empty);
    return;
  }
  const query = app.query.toLowerCase();
  const sections = query ? settings.sections : settings.sections.filter(section => section.name === app.section);
  let shown = 0;
  sections.forEach(section => {
    const rows = section.settings.filter(setting => !query || `${setting.title} ${setting.about} ${setting.key}`.toLowerCase().includes(query));
    if (!rows.length) return;
    const head = h("div", "group-head");
    head.appendChild(h("h3", "", sectionLabel(section.name)));
    if (section.about) head.appendChild(h("p", "", section.about));
    list.appendChild(head);
    rows.forEach(setting => { list.appendChild(settingRow(section, setting)); shown++; });
  });
  if (!shown) list.appendChild(h("p", "none", "Keine Einstellung passt."));
  if (!query && settings.header && sections.length) {
    const note = h("p", "file-note", settings.header);
    list.appendChild(note);
  }
  list.scrollTop = top;
}

function optionRow(label, about, controls) {
  const row = h("div", "row compact");
  const text = h("div", "row-text");
  text.appendChild(h("b", "", label));
  if (about) text.appendChild(h("p", "", about));
  const box = h("div", "row-ctrl");
  [].concat(controls).forEach(control => box.appendChild(control));
  row.append(text, box);
  return row;
}

function button(label, onClick, className = "ghost small") {
  const element = h("button", className, label);
  element.addEventListener("click", onClick);
  return element;
}

function ownedParts(owned) {
  return (owned || "").split(",").map(part => part.trim().toLowerCase()).filter(part => part && part !== "none");
}

function setOwned(names, extra) {
  const ids = extra.split(/[,\s]+/).map(id => id.trim().toLowerCase()).filter(Boolean);
  const list = [...names, ...ids];
  setOption("owned", list.length ? list.join(", ") : "none");
}

function renderOptions() {
  const s = app.s;
  const o = s.options;
  const active = document.activeElement;
  if (active && active.closest("#view-options") && active.tagName === "INPUT" && active.type !== "checkbox") return;
  const box = $("#launchOptions");
  box.innerHTML = "";
  const dir = h("span", "path selectable", o.game_dir || "nicht gewählt");
  box.appendChild(optionRow("Spielordner", o.game_dir_from === "game-dir.txt" ? "Aus game-dir.txt übernommen." : "Der Ordner mit game_scarlett_master.exe.", [dir, button("Ändern", openModal)]));
  box.appendChild(optionRow("Auflösung", "Ausgabegröße; das Spiel legt sie einmal beim Start fest.", select(resolutionOptions(), o.resolution, v => setOption("resolution", v))));
  box.appendChild(optionRow("Bildrate", "Bilder pro Sekunde, die das Spiel anstrebt. Gewinnt gegen die Begrenzung im Menü (F10).", segmented(s.frame_rates.map(r => [r, r]), o.frame_rate, v => setOption("frame_rate", v))));
  const budget = h("input", "input number-input");
  budget.placeholder = "default";
  budget.value = o.stream_budget === "default" ? "" : o.stream_budget;
  budget.spellcheck = false;
  budget.addEventListener("change", () => setOption("stream_budget", budget.value.trim() || "default"));
  budget.addEventListener("keydown", e => { if (e.key === "Enter") budget.blur(); });
  box.appendChild(optionRow("Streaming-Budget (MB)", "Leer = Standard. Eine kleinere Zahl als die des Spiels (6236 als Series X, 3977 als Series S) für Karten mit wenig Speicher, etwa 2000.", budget));
  const parts = ownedParts(o.owned);
  const names = ADD_ON_KEYS.filter(name => parts.includes(name));
  const extraIds = parts.filter(part => !ADD_ON_KEYS.includes(part)).join(", ");
  const extra = h("input", "input");
  extra.placeholder = "weitere Store-IDs";
  extra.value = extraIds;
  extra.spellcheck = false;
  const ultimate = toggle(names.includes("ultimate"), on => setOwned(ADD_ON_KEYS.filter(n => n === "ultimate" ? on : names.includes(n)), extra.value));
  const vicecity = toggle(names.includes("vicecity"), on => setOwned(ADD_ON_KEYS.filter(n => n === "vicecity" ? on : names.includes(n)), extra.value));
  extra.addEventListener("change", () => setOwned(names, extra.value));
  extra.addEventListener("keydown", e => { if (e.key === "Enter") extra.blur(); });
  box.appendChild(optionRow("Ultimate Edition Upgrade", "Besitzt du es auf deinem Konsolenkonto?", ultimate));
  box.appendChild(optionRow("Vice City Pack", "Besitzt du es auf deinem Konsolenkonto?", vicecity));
  box.appendChild(optionRow("Weitere Add-ons", "Store-IDs aus 12 Zeichen, durch Kommas getrennt.", extra));
  if (o.problems.length) {
    const problems = h("div", "problems");
    o.problems.forEach(problem => problems.appendChild(h("p", "", problem)));
    box.appendChild(problems);
  }

  const launcher = $("#launcherOptions");
  launcher.innerHTML = "";
  launcher.appendChild(optionRow("Automatisch aktualisieren", "Installiert neue Builds beim Start, bevor etwas anderes passiert.", toggle(s.config.auto_update, v => setConfig("auto_update", v))));
  const source = h("input", "input");
  source.value = s.config.update_url;
  source.spellcheck = false;
  source.addEventListener("change", () => setConfig("update_url", source.value.trim()));
  source.addEventListener("keydown", e => { if (e.key === "Enter") source.blur(); });
  launcher.appendChild(optionRow("Update-Quelle", "Adresse der manifest.json (oder ein Ordner).", [source, button("Prüfen", () => send("check_update"))]));
  launcher.appendChild(optionRow("Shader vor dem Spielen vorladen", "Nach jedem neuen pinguu.exe einmal alle Pipelines bauen, bevor das Spiel startet.", toggle(s.config.preload_before_play, v => setConfig("preload_before_play", v))));
  launcher.appendChild(optionRow("Als Xbox Series S", "Sonst sieht das Spiel eine Series X.", toggle(s.config.series_s, v => setConfig("series_s", v))));
  launcher.appendChild(optionRow("Intro-Video zeigen", "Sonst springt das Spiel direkt ins Menü (-skipToIIS).", toggle(s.config.intro, v => setConfig("intro", v))));
  launcher.appendChild(optionRow("Ordner und Dateien", "", [
    button("Installation", () => send("open", { what: "root" })),
    button("Logs", () => send("open", { what: "logs" })),
    button("options.ini", () => send("open", { what: "options_file" })),
  ]));
  $("#aboutVersion").textContent = `Pinguu Launcher ${s.version}`;
  $("#aboutRoot").textContent = s.root;
}

function openModal() {
  $("#pathInput").value = app.s ? app.s.options.game_dir : "";
  $("#pathError").textContent = "";
  document.body.classList.add("modal-open");
  setTimeout(() => $("#pathInput").focus(), 250);
}

function closeModal() {
  document.body.classList.remove("modal-open");
}

function switchView(view) {
  app.view = view;
  $$("#tabs button").forEach(b => b.classList.toggle("on", b.dataset.view === view));
  $$(".view").forEach(v => v.classList.toggle("on", v.id === "view-" + view));
}

window.beforeClose = () => {
  if (updateBusy()) {
    ask("Update läuft", "Wenn du jetzt schließt, wird das Update unterbrochen. Die bisherige Installation bleibt nutzbar; beim nächsten Start geht es weiter.", "Trotzdem schließen", () => send("close"));
    return false;
  }
  if (app.running && app.running.kind === "preload") {
    ask("Vorladen läuft", "Ohne Launcher liefe das Vorladen unsichtbar weiter. Abbrechen und schließen? Fertiges bleibt erhalten.", "Abbrechen und schließen", () => { send("stop"); setTimeout(() => send("close"), 400); });
    return false;
  }
  return true;
};

setupChrome();
$$("#tabs button").forEach(b => b.addEventListener("click", () => switchView(b.dataset.view)));
$("#btnCheck").addEventListener("click", () => send("check_update"));
$("#btnUpdate").addEventListener("click", () => send("install_update"));
$("#btnUpdateCancel").addEventListener("click", () => send("cancel_update"));
$("#btnOpenLog").addEventListener("click", () => send("open", { what: app.running && app.running.kind === "preload" ? "preload_log" : "play_log" }));
$("#btnOpenSettings").addEventListener("click", () => send("open", { what: "settings_file" }));
$("#btnFolder").addEventListener("click", () => send("open", { what: "root" }));
$("#search").addEventListener("input", e => {
  app.query = e.target.value.trim();
  $$("#sections .sec").forEach(b => b.classList.toggle("on", !app.query && b.textContent.startsWith(sectionLabel(app.section))));
  renderSettingList();
  $("#setList").scrollTop = 0;
});
$("#modalCancel").addEventListener("click", closeModal);
$("#btnBrowse").addEventListener("click", () => send("pick_dir"));
$("#modalOk").addEventListener("click", () => setOption("game_dir", $("#pathInput").value));
$("#pathInput").addEventListener("keydown", e => { if (e.key === "Enter") $("#modalOk").click(); });
$("#scrim").addEventListener("click", () => {
  if (document.body.classList.contains("confirm-open")) return closeAsk(false);
  closeModal();
});
$("#plHide").addEventListener("click", hidePreload);
$("#plCancel").addEventListener("click", () => ask("Vorladen abbrechen?", "pinguu.exe wird beendet. Alles, was schon übersetzt ist, bleibt erhalten; das nächste Vorladen macht dort weiter.", "Abbrechen", () => {
  $("#plCancel").textContent = "Wird beendet…";
  $("#plCancel").disabled = true;
  send("stop");
}, "Weiter vorladen"));
$("#status").addEventListener("click", () => { if (pl.active && pl.hidden) showPreload(); });
$("#btnPreload").addEventListener("click", () => {
  if (app.running || updateBusy()) return;
  ask("Shader vorladen?", "pinguu.exe baut jetzt ohne Fenster jede bekannte Pipeline und übersetzt die Shader dafür. Mit fertigem Cache dauert das etwa 20 Sekunden, nach einer Änderung am Übersetzer auch 15 Minuten und mehr.", "Vorladen", () => send("preload"));
});
$("#btnPlay").addEventListener("click", () => {
  if (!app.s) return;
  if (app.running && app.running.kind === "play") {
    ask("Spiel beenden?", "pinguu.exe wird sofort beendet. Nicht gespeicherter Fortschritt geht verloren.", "Beenden", () => send("stop"));
    return;
  }
  if (app.running || updateBusy()) return;
  if (app.s.exe_present && app.s.need_dir) return openModal();
  send("play");
});
document.addEventListener("keydown", e => {
  if (e.key !== "Escape" || document.body.classList.contains("confirm-open")) return;
  if (document.body.classList.contains("modal-open")) closeModal();
  else if (document.body.classList.contains("preload-open")) hidePreload();
});
window.addEventListener("focus", () => { if (app.booted) send("state"); });

send("shown");
setTimeout(() => send("ready"), 120);
