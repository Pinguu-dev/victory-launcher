"use strict";

const pub = { settings: null, loaded: false, preview: null, previewId: 0, busy: false, saveTimer: 0, refreshForm: false };

handlers.publisher = message => {
  const first = !pub.loaded;
  pub.settings = message.settings;
  if (first || pub.refreshForm) fillForm();
  pub.loaded = true;
  pub.refreshForm = false;
  renderFiles(message.files, message.list_error);
};

handlers.notice = message => toast(message.title, message.text, "warn", 7000);

handlers.preparing = () => {
  pub.busy = true;
  pub.preview = null;
  $("#prepareProgress").hidden = false;
  $("#preview").hidden = true;
  $("#pvEmpty").hidden = true;
  $("#hashBar").style.width = "0%";
  renderActions();
};

handlers.hash_progress = message => {
  $("#hashBar").style.width = (message.total ? (message.done / message.total) * 100 : 0).toFixed(1) + "%";
  $("#hashFile").textContent = message.file || "Vorheriges Manifest wird gelesen…";
  $("#hashCount").textContent = `${message.done} / ${message.total}`;
};

handlers.preview = message => {
  pub.busy = false;
  pub.preview = message.preview;
  pub.previewId = message.id;
  $("#prepareProgress").hidden = true;
  renderPreview();
  renderActions();
};

handlers.prepare_failed = message => {
  pub.busy = false;
  $("#prepareProgress").hidden = true;
  $("#pvEmpty").hidden = false;
  toast("Vorschau nicht möglich", message.reason, "error", 9000);
  log("Fehler: " + message.reason);
  renderActions();
};

handlers.publishing = () => {
  pub.busy = true;
  log(`Veröffentliche Build ${pub.preview.build} nach ${pub.preview.destination}`);
  renderActions();
};

handlers.publish_log = message => log(message.line);

handlers.published = () => {
  pub.busy = false;
  log("Fertig.");
  toast("Veröffentlicht", `Build ${pub.preview.build} ist online.`);
  pub.preview = null;
  $("#preview").hidden = true;
  $("#pvEmpty").hidden = false;
  renderActions();
};

handlers.publish_failed = message => {
  pub.busy = false;
  log("Fehler: " + message.reason);
  toast("Veröffentlichen fehlgeschlagen", message.reason, "error", 10000);
  renderActions();
};

function log(line) {
  const box = $("#pubLog");
  box.textContent += (box.textContent ? "\n" : "") + `[${new Date().toLocaleTimeString("de-DE")}] ${line}`;
  box.scrollTop = box.scrollHeight;
}

function fillForm() {
  const s = pub.settings;
  $("#fSource").value = s.source_bin;
  $("#fExcludes").value = s.excludes.join("\n");
  $("#fLauncher").value = s.launcher_exe;
  $("#fLauncherVersion").value = s.launcher_version;
  $("#fBuild").value = s.build === null || s.build === undefined ? "" : String(s.build);
  $("#fCommit").value = s.commit;
  $("#fRepoDir").value = s.source_repo;
  $("#fNotes").value = s.notes;
  $("#fRepo").value = s.repo;
  $("#fFolder").value = s.folder;
  const shader = $("#fShaderToggle");
  shader.innerHTML = "";
  shader.appendChild(toggle(s.ship_shader_list, on => { pub.settings.ship_shader_list = on; changed(true); }));
  const target = $("#fTarget");
  target.innerHTML = "";
  target.appendChild(segmented([["github", "GitHub-Release"], ["folder", "Ordner"]], s.target, value => { pub.settings.target = value; renderTarget(); changed(true); }));
  renderTarget();
}

function renderTarget() {
  $("#rowRepo").hidden = pub.settings.target !== "github";
  $("#rowFolder").hidden = pub.settings.target !== "folder";
}

function readForm() {
  const s = pub.settings;
  s.source_bin = $("#fSource").value.trim();
  s.excludes = $("#fExcludes").value.split(/\r?\n/).map(line => line.trim()).filter(Boolean);
  s.launcher_exe = $("#fLauncher").value.trim();
  s.launcher_version = $("#fLauncherVersion").value.trim();
  const build = $("#fBuild").value.trim();
  s.build = /^\d+$/.test(build) ? Number(build) : null;
  s.commit = $("#fCommit").value.trim();
  s.source_repo = $("#fRepoDir").value.trim();
  s.notes = $("#fNotes").value;
  s.repo = $("#fRepo").value.trim();
  s.folder = $("#fFolder").value.trim();
}

function changed(now) {
  if (pub.preview) {
    pub.preview = null;
    $("#preview").hidden = true;
    $("#pvEmpty").hidden = false;
    renderActions();
  }
  clearTimeout(pub.saveTimer);
  pub.saveTimer = setTimeout(() => {
    readForm();
    send("pub_save", { settings: pub.settings });
    const saved = $("#pubSaved");
    saved.classList.add("flash");
    setTimeout(() => saved.classList.remove("flash"), 1000);
  }, now ? 0 : 500);
}

function renderFiles(files, error) {
  const list = $("#fileList");
  list.innerHTML = "";
  if (error) {
    list.appendChild(h("p", "problems", error));
    $("#fileTotals").textContent = "";
    return;
  }
  let count = 0, bytes = 0;
  files.forEach(file => {
    const row = h("div", file.excluded ? "excluded" : "");
    row.append(h("span", "", file.path), h("span", "", fmtBytes(file.size)));
    list.appendChild(row);
    if (!file.excluded) { count++; bytes += file.size; }
  });
  $("#fileTotals").textContent = `${count} Dateien · ${fmtBytes(bytes)}`;
}

function renderPreview() {
  const p = pub.preview;
  if (!p) return;
  $("#preview").hidden = false;
  $("#pvEmpty").hidden = true;
  $("#pvBuild").textContent = p.build + (p.previous_build ? ` (vorher ${p.previous_build})` : "");
  $("#pvFiles").textContent = `${p.files} · ${fmtBytes(p.total_bytes)}`;
  $("#pvUpload").textContent = `${p.uploads} · ${fmtBytes(p.upload_bytes)}`;
  $("#pvLauncher").textContent = p.diff.launcher_changed ? "neu" : "unverändert";
  $("#pvTarget").textContent = `Ziel: ${p.destination}` + (p.commit ? ` · Commit ${p.commit}` : "") + (p.previous_note ? ` · ${p.previous_note}` : "");
  const diff = $("#pvDiff");
  diff.innerHTML = "";
  const lines = [
    ...p.diff.added.map(c => ["add", "+ " + c.path, c.size]),
    ...p.diff.changed.map(c => ["chg", "~ " + c.path, c.size]),
    ...p.diff.removed.map(c => ["del", "- " + c.path, c.size]),
  ];
  if (!lines.length) diff.appendChild(h("div", "", "Keine Datei geändert."));
  lines.forEach(([kind, text, size]) => {
    const row = h("div", kind);
    row.textContent = `${text}  (${fmtBytes(size)})`;
    diff.appendChild(row);
  });
  diff.appendChild(h("div", "", `${p.diff.unchanged} Dateien unverändert.`));
  $("#pvManifest").textContent = p.manifest;
}

function renderActions() {
  $("#btnPrepare").disabled = pub.busy;
  $("#btnPublish").disabled = pub.busy || !pub.preview;
  $("#pvNote").textContent = pub.preview ? "Nichts wird hochgeladen, bevor du hier klickst." : "";
}

setupChrome();
["#fSource", "#fExcludes", "#fLauncher", "#fLauncherVersion", "#fBuild", "#fCommit", "#fRepoDir", "#fNotes", "#fRepo", "#fFolder"].forEach(id => {
  $(id).addEventListener("input", () => changed(false));
});
function saveNow() {
  clearTimeout(pub.saveTimer);
  readForm();
  send("pub_save", { settings: pub.settings });
}

function viaRust(e, cmd, data = {}) {
  e.preventDefault();
  saveNow();
  pub.refreshForm = true;
  send(cmd, data);
}

$("#pickSource").addEventListener("click", e => viaRust(e, "pub_pick", { field: "source_bin" }));
$("#pickLauncher").addEventListener("click", e => viaRust(e, "pub_pick", { field: "launcher_exe" }));
$("#pickFolder").addEventListener("click", e => viaRust(e, "pub_pick", { field: "folder" }));
$("#readCommit").addEventListener("click", e => viaRust(e, "pub_commit"));
$("#resetExcludes").addEventListener("click", e => viaRust(e, "pub_reset_excludes"));
$("#btnPrepare").addEventListener("click", () => {
  saveNow();
  send("pub_prepare");
});
$("#btnPublish").addEventListener("click", () => {
  const p = pub.preview;
  if (!p) return;
  ask(
    `Build ${p.build} veröffentlichen?`,
    `${p.uploads} Datei(en) mit ${fmtBytes(p.upload_bytes)} gehen nach ${p.destination}; danach sehen alle Launcher dieses Update.`,
    "Veröffentlichen",
    () => send("pub_publish", { id: pub.previewId }),
  );
});
$("#scrim").addEventListener("click", () => closeAsk(false));
window.beforeClose = () => {
  if (!pub.busy) return true;
  ask("Noch beschäftigt", "Gerade wird gehasht oder veröffentlicht. Trotzdem schließen?", "Schließen", () => send("close"));
  return false;
};

send("shown");
setTimeout(() => send("ready"), 100);
