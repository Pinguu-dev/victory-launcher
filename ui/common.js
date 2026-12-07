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
  return Math.round(n).toLocaleString("en-US");
}

function fmtBytes(bytes) {
  if (bytes >= 1073741824) return (bytes / 1073741824).toLocaleString("en-US", { maximumFractionDigits: 2 }) + " GB";
  if (bytes >= 1048576) return (bytes / 1048576).toLocaleString("en-US", { maximumFractionDigits: 1 }) + " MB";
  if (bytes >= 1024) return Math.round(bytes / 1024).toLocaleString("en-US") + " KB";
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
  return date.toLocaleDateString("en-GB", { day: "2-digit", month: "short", year: "numeric" }) + " " +
    date.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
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
  if (seconds === null) return "estimating…";
  if (seconds === Infinity) return "waiting…";
  if (seconds < 1) return "almost done";
  return clock(seconds) + " left";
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
function ask(title, text, yes, onYes, no = "Cancel", onNo = null) {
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
  if (current !== undefined && current !== null && !values.some(([value]) => value === current)) values.push([current, `${current} (current)`]);
  values.forEach(([value, label]) => {
    const option = h("option", "", label);
    option.value = value;
    option.selected = value === current;
    element.appendChild(option);
  });
  element.addEventListener("change", () => onChange(element.value));
  return element;
}

function placePill(box, animate) {
  const pill = $(".pill", box);
  const on = $("button.on", box);
  if (!pill) return;
  if (!on || !on.offsetWidth) { pill.style.opacity = 0; return; }
  if (!animate) pill.style.transition = "none";
  pill.style.opacity = 1;
  pill.style.left = on.offsetLeft + "px";
  pill.style.width = on.offsetWidth + "px";
  if (!animate) requestAnimationFrame(() => { pill.style.transition = ""; });
}

function segmented(options, current, onChange) {
  const box = h("div", "seg");
  box.appendChild(h("i", "pill"));
  options.forEach(([value, label]) => {
    const button = h("button", value === current ? "on" : "", label);
    button.addEventListener("click", () => {
      if (button.classList.contains("on")) return;
      $$("button", box).forEach(other => other.classList.toggle("on", other === button));
      placePill(box, true);
      onChange(value);
    });
    box.appendChild(button);
  });
  requestAnimationFrame(() => placePill(box, false));
  return box;
}

const CHEV_L = `<svg viewBox="0 0 24 24"><path d="M14.5 6l-6 6 6 6"/></svg>`;
const CHEV_R = `<svg viewBox="0 0 24 24"><path d="M9.5 6l6 6-6 6"/></svg>`;

function stepper(options, current, onChange, wide) {
  const values = options.map(option => Array.isArray(option) ? option : [option, option]);
  if (current !== undefined && current !== null && !values.some(([value]) => value === current)) values.push([current, `${current} (current)`]);
  const box = h("div", "stepper" + (wide ? " wide" : ""));
  box.innerHTML = `<button aria-label="Previous">${CHEV_L}</button><div class="val"><span></span></div><button aria-label="Next">${CHEV_R}</button>`;
  let index = Math.max(0, values.findIndex(([value]) => value === current));
  $(".val span", box).textContent = values[index][1];
  const move = step => {
    index = (index + step + values.length) % values.length;
    const val = $(".val", box);
    val.innerHTML = "";
    val.appendChild(h("span", step > 0 ? "in-r" : "in-l", values[index][1]));
    onChange(values[index][0]);
  };
  const [prev, next] = $$("button", box);
  prev.addEventListener("click", () => move(-1));
  next.addEventListener("click", () => move(1));
  return box;
}

function choice(options, current, onChange, compact) {
  const values = options.map(option => Array.isArray(option) ? option : [option, option]);
  const chars = values.reduce((n, [, label]) => n + String(label).length, 0);
  if (!compact && values.length <= 4 && chars <= 30 && values.some(([value]) => value === current)) return segmented(values, current, onChange);
  return stepper(values, current, onChange, !compact && chars > 60);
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
