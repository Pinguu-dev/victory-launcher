"use strict";

const $ = (selector, root = document) => root.querySelector(selector);
const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];
const bridge = window.ipc;
const handlers = {};

function send(cmd, data = {}) {
  if (bridge) bridge.postMessage(JSON.stringify({ cmd, ...data }));
}

window.__pinguu = message => {
  const handler = handlers[message.type];
  if (handler) handler(message);
};

window.addEventListener("error", e => send("log", { text: `${e.message} @ ${e.filename}:${e.lineno}:${e.colno}` }));
window.addEventListener("unhandledrejection", e => send("log", { text: `unhandled: ${e.reason}` }));

function h(tag, className, text) {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text !== undefined && text !== null) element.textContent = text;
  return element;
}

function fmtNum(n) {
  return Math.round(n).toLocaleString("de-DE");
}

function fmtBytes(bytes) {
  if (bytes >= 1073741824) return (bytes / 1073741824).toLocaleString("de-DE", { maximumFractionDigits: 2 }) + " GB";
  if (bytes >= 1048576) return (bytes / 1048576).toLocaleString("de-DE", { maximumFractionDigits: 1 }) + " MB";
  if (bytes >= 1024) return Math.round(bytes / 1024).toLocaleString("de-DE") + " KB";
  return bytes + " B";
}

function clock(seconds) {
  const s = Math.max(0, Math.floor(seconds));
  const hours = Math.floor(s / 3600), minutes = Math.floor(s / 60) % 60, rest = s % 60;
  return (hours ? hours + ":" + String(minutes).padStart(2, "0") : String(minutes)) + ":" + String(rest).padStart(2, "0");
}

function dateText(rfc) {
  if (!rfc) return "";
  const date = new Date(rfc);
  if (isNaN(date)) return rfc;
  return date.toLocaleDateString("de-DE", { day: "2-digit", month: "2-digit", year: "numeric" }) + " " +
    date.toLocaleTimeString("de-DE", { hour: "2-digit", minute: "2-digit" });
}

class Eta {
  constructor(windowSeconds = 30) {
    this.windowMs = windowSeconds * 1000;
    this.reset();
  }
  reset() {
    this.samples = [];
    this.started = Date.now();
  }
  add(value) {
    const now = Date.now();
    this.samples.push([now, value]);
    while (this.samples.length > 2 && now - this.samples[0][0] > this.windowMs) this.samples.shift();
  }
  rate() {
    if (this.samples.length < 2) return null;
    const [t0, v0] = this.samples[0];
    const [t1, v1] = this.samples[this.samples.length - 1];
    if (t1 - t0 < 3000) return null;
    return Math.max(0, (v1 - v0) / ((t1 - t0) / 1000));
  }
  remaining(total) {
    const rate = this.rate();
    if (rate === null || !this.samples.length) return null;
    const left = total - this.samples[this.samples.length - 1][1];
    if (left <= 0) return 0;
    if (rate <= 0) return Infinity;
    return left / rate;
  }
  elapsed() {
    return (Date.now() - this.started) / 1000;
  }
}

function etaText(seconds) {
  if (seconds === null) return "wird ermittelt…";
  if (seconds === Infinity) return "wartet…";
  if (seconds < 1) return "gleich fertig";
  return "noch " + clock(seconds);
}

function toast(title, text, kind = "", life = 4500) {
  const element = h("div", "toast " + kind);
  element.style.setProperty("--life", life + "ms");
  const box = h("div");
  box.append(h("b", "", title), h("span", "", text || ""));
  element.append(h("i"), box);
  $("#toasts").appendChild(element);
  setTimeout(() => { element.classList.add("out"); setTimeout(() => element.remove(), 400); }, life);
}

let confirmed = null;
let declined = null;
function ask(title, text, yes, onYes, no = "Abbrechen", onNo = null) {
  $("#cfTitle").textContent = title;
  $("#cfText").textContent = text;
  $("#cfYes").textContent = yes;
  $("#cfNo").textContent = no;
  confirmed = onYes;
  declined = onNo;
  document.body.classList.add("confirm-open");
  setTimeout(() => $("#cfYes").focus(), 150);
}

function closeAsk(choice) {
  document.body.classList.remove("confirm-open");
  const action = choice ? confirmed : declined;
  confirmed = null;
  declined = null;
  if (action) action();
}

function toggle(checked, onChange) {
  const label = h("label", "toggle");
  const input = h("input");
  input.type = "checkbox";
  input.checked = !!checked;
  input.addEventListener("change", () => onChange(input.checked));
  label.append(input, h("i"));
  return label;
}

function select(options, current, onChange) {
  const element = h("select", "select");
  const values = options.map(option => Array.isArray(option) ? option : [option, option]);
  if (current !== undefined && current !== null && !values.some(([value]) => value === current)) values.push([current, `${current} (aktuell)`]);
  values.forEach(([value, label]) => {
    const option = h("option", "", label);
    option.value = value;
    option.selected = value === current;
    element.appendChild(option);
  });
  element.addEventListener("change", () => onChange(element.value));
  return element;
}

function segmented(options, current, onChange) {
  const box = h("div", "seg");
  options.forEach(([value, label]) => {
    const button = h("button", value === current ? "on" : "", label);
    button.addEventListener("click", () => {
      if (button.classList.contains("on")) return;
      $$("button", box).forEach(other => other.classList.toggle("on", other === button));
      onChange(value);
    });
    box.appendChild(button);
  });
  return box;
}

function setupChrome() {
  $("#cfNo").addEventListener("click", () => closeAsk(false));
  $("#cfYes").addEventListener("click", () => closeAsk(true));
  $("#btnMin").addEventListener("click", () => send("minimize"));
  $("#btnClose").addEventListener("click", () => {
    if (window.beforeClose && !window.beforeClose()) return;
    document.body.style.transition = "opacity .2s";
    document.body.style.opacity = 0;
    setTimeout(() => send("close"), 180);
  });
  document.addEventListener("mousedown", e => {
    if (e.button !== 0 || !e.target.closest("[data-drag]") || e.target.closest("button,input,select,textarea,a")) return;
    send("drag");
  });
  document.addEventListener("keydown", e => {
    if (!document.body.classList.contains("confirm-open")) return;
    if (e.key === "Escape") closeAsk(false);
    if (e.key === "Enter") { e.preventDefault(); closeAsk(true); }
  });
  document.addEventListener("contextmenu", e => { if (!e.target.closest("input,textarea,.selectable")) e.preventDefault(); });
}
