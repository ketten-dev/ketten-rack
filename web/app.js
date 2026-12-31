import { KettenMidiController, defaultMpkMidiMappings } from "./midi.js";
import { KettenVisualizer } from "./visualizer.js";

const STORAGE_KEY = "ketten-rack-web-mapping-v1";
const NOTE_NAMES = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const midiNoteName = (n) => `${NOTE_NAMES[n % 12]}${Math.floor(n / 12) - 1}`;

// Exact source IDs matching `ketten_rack::params::SoundSource::to_index()`
const CATEGORIES = [
  {
    id: "keys",
    label: "Keys & Organ",
    color: "#fcf6ba",
    sources: [
      { id: 0, name: "Ketten Piano", short: "Piano" },
      { id: 12, name: "Rhodes EP", short: "Rhodes" },
      { id: 13, name: "FM DX Keys", short: "FM Keys" },
      { id: 14, name: "Hammond Orgel", short: "Hammond" },
      { id: 15, name: "Klavecimbel", short: "Clavcm" },
    ],
  },
  {
    id: "synth",
    label: "Synths & Leads",
    color: "#c084fc",
    sources: [
      { id: 16, name: "Analog Polysynth", short: "Analog" },
      { id: 17, name: "Acid 303 Bass", short: "Acid303" },
      { id: 18, name: "Supersaw Lead", short: "SprSaw" },
      { id: 19, name: "Ambient Pad", short: "AmbPad" },
      { id: 20, name: "Chiptune 8-Bit", short: "Chip8b" },
    ],
  },
  {
    id: "orch",
    label: "Bass, Pluck & Orkest",
    color: "#22c55e",
    sources: [
      { id: 21, name: "808 Sub Bass", short: "808Bass" },
      { id: 22, name: "Acoustic Harp", short: "Harp" },
      { id: 23, name: "Marimba / Kalimba", short: "Marimba" },
      { id: 24, name: "Brass Ensemble", short: "Brass" },
      { id: 25, name: "Choir Pad", short: "Choir" },
      { id: 26, name: "Flute / Woodwind", short: "Flute" },
    ],
  },
  {
    id: "doom",
    label: "Doom Metal",
    color: "#f87171",
    sources: [
      { id: 3, name: "Doom Orgel", short: "DoomOrg" },
      { id: 4, name: "Doom Fuzz Bass", short: "FuzzBas" },
      { id: 5, name: "Doom Gitaar", short: "DoomGtr" },
      { id: 6, name: "Doom Klok", short: "DoomBel" },
      { id: 7, name: "Dark Strings", short: "Strings" },
    ],
  },
  {
    id: "drums",
    label: "Hardstyle & Drums",
    color: "#3b5bff",
    sources: [
      { id: 8, name: "Hardstyle Kick", short: "HS Kick" },
      { id: 9, name: "Frenchcore Kick", short: "FC Kick" },
      { id: 10, name: "Hard/FC Perc Kit", short: "HardKit" },
      { id: 27, name: "808 / 909 Drum Kit", short: "808Kit" },
    ],
  },
  {
    id: "sf2",
    label: "SoundFont (.sf2)",
    color: "#d4af37",
    sources: [{ id: 1, name: "SoundFont (.sf2)", short: "SF2" }],
  },
  {
    id: "sampler",
    label: "Sampler & Audio In",
    color: "#e5e5e5",
    sources: [{ id: 11, name: "Stem Sampler", short: "Sampler" }],
  },
];

const ALL_SOURCES = CATEGORIES.flatMap((c) =>
  c.sources.map((s) => ({ ...s, category: c.label, catId: c.id, color: c.color })),
);

const skew = (n, min, max, pow2) => {
  const f = Math.pow(2, pow2);
  return min + (max - min) * Math.pow(Math.max(0, Math.min(1, n)), 1 / f);
};

// Exact parameter index map matching `crates/ketten-wasm/src/lib.rs`
const PARAMS = {
  0:  { label: "Helder",  def: 0.65,   fmt: (n) => `${Math.round(n * 100)}%` },
  1:  { label: "Hamer",   def: 0.45,   fmt: (n) => `${Math.round(n * 100)}%` },
  2:  { label: "Release", def: 0.478,  fmt: (n) => `${skew(n, 0.08, 3.5, -1.2).toFixed(2)}s` },
  3:  { label: "Inst Vol",def: 0.80,   fmt: (n) => `${Math.round(n * 100)}%`, accent: "#fcf6ba" },
  4:  { label: "Drive",   def: 0.25,   fmt: (n) => `${Math.round(n * 100)}%` },
  5:  { label: "Tone",    def: 0.60,   fmt: (n) => `${Math.round(n * 100)}%` },
  6:  { label: "Mix",     def: 0.45,   fmt: (n) => `${Math.round(n * 100)}%` },
  7:  { label: "LowCut",  def: 0.448,  fmt: (n) => { const v = skew(n, 20, 1000, -1.8); return v >= 1000 ? `${(v/1000).toFixed(1)}kHz` : `${Math.round(v)}Hz`; } },
  8:  { label: "HighCut", def: 0.824,  fmt: (n) => { const v = skew(n, 1000, 20000, -1.5); return v >= 1000 ? `${(v/1000).toFixed(1)}kHz` : `${Math.round(v)}Hz`; } },
  9:  { label: "Rate",    def: 0.452,  fmt: (n) => `${skew(n, 0.1, 5.0, -1.0).toFixed(2)}Hz` },
  10: { label: "Depth",   def: 0.45,   fmt: (n) => `${Math.round(n * 100)}%` },
  11: { label: "Mix",     def: 0.0,    fmt: (n) => `${Math.round(n * 100)}%` },
  12: { label: "Tijd",    def: 0.521,  fmt: (n) => `${Math.round(skew(n, 20, 1200, -1.0))}ms` },
  13: { label: "Fdbk",    def: 0.389,  fmt: (n) => `${Math.round(n * 100)}%` },
  14: { label: "Mix",     def: 0.0,    fmt: (n) => `${Math.round(n * 100)}%` },
  15: { label: "Size",    def: 0.58,   fmt: (n) => `${Math.round(n * 100)}%` },
  16: { label: "Damp",    def: 0.45,   fmt: (n) => `${Math.round(n * 100)}%` },
  17: { label: "Mix",     def: 0.22,   fmt: (n) => `${Math.round(n * 100)}%` },
  18: { label: "Master",  def: 0.7143, fmt: (n) => { const db = -30 + n * 42; return db <= -29.9 ? "-inf" : `${db >= 0 ? "+" : ""}${db.toFixed(1)}dB`; }, accent: "#fcf6ba" },
  19: { label: "Attack",  def: 0.0,    fmt: (n) => { const v = skew(n, 0, 0.8, -1.5); return v < 0.002 ? "0ms" : `${Math.round(v * 1000)}ms`; } },
  20: { label: "Filter",  def: 1.0,    fmt: (n) => { const v = skew(n, 80, 20000, -2.0); return v >= 1000 ? `${(v/1000).toFixed(1)}k` : `${Math.round(v)}Hz`; } },
  21: { label: "Reso",    def: 0.0,    fmt: (n) => `${Math.round(n * 100)}%` },
  22: { label: "Bass",    def: 0.5,    fmt: (n) => { const d = -12 + n * 24; return `${d >= 0 ? "+" : ""}${d.toFixed(1)}dB`; } },
  23: { label: "Vibrato", def: 0.0,    fmt: (n) => `${Math.round(n * 100)}%`, accent: "#d4a86a" },
  24: { label: "Tremolo", def: 0.0,    fmt: (n) => `${Math.round(n * 100)}%`, accent: "#d4a86a" },
  25: { label: "LFO Hz",  def: 0.599,  fmt: (n) => `${skew(n, 0.3, 12.0, -1.0).toFixed(1)}Hz`, accent: "#d4a86a" },
  26: { label: "Air",     def: 0.5,    fmt: (n) => { const d = -12 + n * 24; return `${d >= 0 ? "+" : ""}${d.toFixed(1)}dB`; }, accent: "#d4a86a" },
  27: { label: "Breedte", def: 0.5,    fmt: (n) => `${Math.round(n * 200)}%`, accent: "#d4a86a" },
  28: { label: "Sub Oct", def: 0.0,    fmt: (n) => `${Math.round(n * 100)}%`, accent: "#d4a86a" },
  29: { label: "Lo-Fi",   def: 0.0,    fmt: (n) => `${Math.round(n * 100)}%`, accent: "#d4a86a" },
};

const INST_ROW_1 = [0, 1, 19, 2, 20, 21, 22, 3];
const INST_ROW_2 = [23, 24, 25, 26, 27, 28, 29, 18];
const FX_SLOTS = [
  [4, 5],
  [6, 7, 8],
  [9, 10, 11],
  [12, 13, 14],
  [15, 16, 17],
];

const QWERTY_MAP = {
  KeyA: 60, KeyW: 61, KeyS: 62, KeyE: 63, KeyD: 64,
  KeyF: 65, KeyT: 66, KeyG: 67, KeyY: 68, KeyH: 69,
  KeyU: 70, KeyJ: 71, KeyK: 72, KeyO: 73, KeyL: 74,
};

// ==================== STATE ====================
const paramValues = Object.fromEntries(Object.entries(PARAMS).map(([k, v]) => [Number(k), v.def]));
const bypassState = [true, false, true, true, false]; // Drive, IR, Chorus, Delay, Reverb
let ccToParam = loadCcMapping();
let currentSourceIdx = 0;
let learningParamIdx = null;
let ctxTargetParamIdx = null;

let audioCtx = null;
let workletNode = null;
let audioInitPromise = null;
let engineReady = false;
let assetManifest = { irs: [], soundfonts: [] };
let sf2Presets = [];
let sf2SelectedIdx = 0;
let sf2LoadedName = "";
let activeVoices = 0;
let samplerRoot = 48;
let samplerLoop = true;
let samplerLoadedName = "Ketten Hum (C3)";
let samplerMsg = "Klik ● Rec Stem (microfoon) of laad een .wav bestand.";
let micStream = null;
let micProcessor = null;
let micChunks = [];
let micRecording = false;
let oledHoldTimer = null;
const activeNoteEls = new Map();
const heldQwerty = new Set();

// ==================== DOM REFS ====================
const $ = (id) => document.getElementById(id);
const vis = new KettenVisualizer($("visCanvas"));
const knobEls = new Map();

function loadCcMapping() {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (raw) {
      const parsed = JSON.parse(raw);
      if (parsed && typeof parsed === "object") return parsed;
    }
  } catch { /* ignore */ }
  return defaultMpkMidiMappings();
}

function saveCcMapping() {
  localStorage.setItem(STORAGE_KEY, JSON.stringify(ccToParam));
}

function findCcForParam(paramIdx) {
  for (const [cc, p] of Object.entries(ccToParam)) {
    if (Number(p) === paramIdx) return `CC${cc}`;
  }
  return null;
}

function setToast(text) {
  const bar = $("toastBar");
  if (!text) {
    bar.classList.add("hidden");
    return;
  }
  bar.textContent = text;
  bar.classList.remove("hidden");
}

function showOled(line1, line2, holdMs = 2200) {
  $("oledLine1").textContent = line1;
  $("oledLine2").textContent = line2;
  clearTimeout(oledHoldTimer);
  if (holdMs > 0) {
    oledHoldTimer = setTimeout(() => updateDashboardOled(), holdMs);
  }
}

function updateDashboardOled() {
  const src = ALL_SOURCES.find((s) => s.id === currentSourceIdx) || ALL_SOURCES[0];
  $("oledLine1").textContent = "KETTEN";
  $("oledLine2").textContent = `WEB MIDI - ${src.short}`;
}

function currentCategoryAccent() {
  return (ALL_SOURCES.find((s) => s.id === currentSourceIdx) || ALL_SOURCES[0]).color;
}

// ==================== AUDIO WORKLET + WASM ====================
async function ensureAudio() {
  if (engineReady && audioCtx) {
    if (audioCtx.state === "suspended") await audioCtx.resume();
    updateAudioButton();
    return;
  }
  if (audioInitPromise) return audioInitPromise;

  audioInitPromise = (async () => {
    try {
      const AC = window.AudioContext || window.webkitAudioContext;
      audioCtx = new AC({ latencyHint: "interactive" });
      await audioCtx.audioWorklet.addModule("worklet.js?v=3");

      const wasmRes = await fetch("ketten_wasm.wasm");
      if (!wasmRes.ok) throw new Error(`ketten_wasm.wasm HTTP ${wasmRes.status}`);
      const wasmBytes = await wasmRes.arrayBuffer();

      workletNode = new AudioWorkletNode(audioCtx, "ketten-worklet-processor", {
        numberOfInputs: 0,
        numberOfOutputs: 1,
        outputChannelCount: [2],
      });
      workletNode.connect(audioCtx.destination);

      workletNode.port.onmessage = (ev) => onWorkletMessage(ev.data);
      workletNode.port.postMessage({ type: "init", wasmBytes }, [wasmBytes]);
    } catch (err) {
      audioInitPromise = null;
      setToast(`Audio fout: ${err.message || err}`);
      throw err;
    }
  })();

  return audioInitPromise;
}

function onWorkletMessage(msg) {
  switch (msg.type) {
    case "ready":
      engineReady = true;
      updateAudioButton();
      // Sync current UI state into WASM engine
      workletNode.port.postMessage({ type: "setSource", index: currentSourceIdx });
      for (const [idx, norm] of Object.entries(paramValues)) {
        workletNode.port.postMessage({ type: "setParam", index: Number(idx), norm });
      }
      bypassState.forEach((b, slot) => {
        workletNode.port.postMessage({ type: "setBypass", slot, bypassed: b });
      });
      workletNode.port.postMessage({
        type: "setSamplerOpts",
        rootNote: samplerRoot,
        loop: samplerLoop,
      });
      setToast("Rust/WASM audio-engine actief!");
      loadInitialAssetsIntoEngine();
      break;
    case "telemetry": {
      activeVoices = msg.voices || 0;
      const pl = Math.min(100, Math.round((msg.peakL || 0) * 100));
      const pr = Math.min(100, Math.round((msg.peakR || 0) * 100));
      const elL = $("peakL");
      const elR = $("peakR");
      elL.style.height = `${Math.max(2, pl)}%`;
      elR.style.height = `${Math.max(2, pr)}%`;
      elL.style.background = pl > 88 ? "#f87171" : pl > 65 ? "#fcf6ba" : "#d4af37";
      elR.style.background = pr > 88 ? "#f87171" : pr > 65 ? "#fcf6ba" : "#d4af37";
      if (msg.scope) {
        vis.setScopeData(msg.scope, audioCtx?.sampleRate || 48000);
      }
      break;
    }
    case "irLoaded":
      if (msg.ok) {
        $("irInfo").textContent = `Geladen: ${msg.name}`;
        showOled("GP-5 IR", msg.name);
      } else {
        $("irInfo").textContent = `IR fout (${msg.rc})`;
      }
      break;
    case "sf2Loaded":
      if (msg.ok) {
        sf2LoadedName = msg.name;
        sf2Presets = msg.presets || [];
        sf2SelectedIdx = 0;
        renderSourceMenu();
        updateSourceLabel();
        if (currentSourceIdx === 1) renderContextArea();
        setToast(`SoundFont geladen: ${msg.name} (${sf2Presets.length} presets)`);
      } else {
        setToast(`SoundFont laden mislukt: ${msg.name}`);
      }
      break;
    case "sampleLoaded":
      if (msg.ok) {
        samplerLoadedName = msg.name;
        samplerRoot = msg.root;
        samplerMsg = `Geladen: ${msg.name} · Root ${midiNoteName(msg.root)} (${msg.root})`;
        showOled("SAMPLE", `${msg.name} (${midiNoteName(msg.root)})`);
        if (currentSourceIdx === 11) renderContextArea();
      } else {
        samplerMsg = `Sample fout: ${msg.name}`;
        if (currentSourceIdx === 11) renderContextArea();
      }
      break;
    case "error":
      setToast(`Engine melding: ${msg.message}`);
      break;
  }
}

function updateAudioButton() {
  const btn = $("btnAudioStart");
  if (engineReady && audioCtx?.state === "running") {
    btn.textContent = "Audio Actief";
    btn.classList.add("btn-active");
  } else {
    btn.textContent = "Audio Aan";
    btn.classList.remove("btn-active");
  }
}

async function fetchManifest() {
  try {
    const res = await fetch("assets/manifest.json");
    if (!res.ok) return;
    assetManifest = await res.json();
    const sel = $("selIr");
    sel.innerHTML = "";
    for (const ir of assetManifest.irs || []) {
      const opt = document.createElement("option");
      opt.value = ir.file;
      opt.textContent = ir.name;
      sel.appendChild(opt);
    }
    if ((assetManifest.irs || []).length > 0) {
      $("irInfo").textContent = `${assetManifest.irs.length} IRs · klik Audio Aan`;
    }
  } catch { /* ignore */ }
}

async function loadIrFromUrl(name, url) {
  await ensureAudio();
  const res = await fetch(url);
  if (!res.ok) return;
  const bytes = new Uint8Array(await res.arrayBuffer());
  workletNode?.port.postMessage({ type: "loadIr", name, bytes }, [bytes.buffer]);
}

async function loadSf2FromUrl(name, url) {
  if (!workletNode) return;
  const res = await fetch(url);
  if (!res.ok) return;
  const bytes = new Uint8Array(await res.arrayBuffer());
  workletNode.port.postMessage({ type: "loadSf2", name, bytes }, [bytes.buffer]);
}

async function loadInitialAssetsIntoEngine() {
  const firstIr = assetManifest.irs?.[0];
  if (firstIr) {
    loadIrFromUrl(firstIr.name, firstIr.file).catch(() => {});
  }
  const firstSf2 = assetManifest.soundfonts?.[0];
  if (firstSf2) {
    loadSf2FromUrl(firstSf2.name, firstSf2.file).catch(() => {});
  }
}

// ==================== NOTE / PARAM DISPATCH ====================
async function sendNoteOn(note, velocity = 0.85, label = "") {
  await ensureAudio();
  workletNode?.port.postMessage({ type: "noteOn", note, velocity });
  const keyEl = activeNoteEls.get(note);
  if (keyEl) keyEl.classList.add("active");
  const info = label || `Note ${note} (${midiNoteName(note)}, vel ${Math.round(velocity * 100)}%)`;
  const pill = $("midiActivityPill");
  pill.textContent = `MIDI: ${info}`;
  pill.className = "pill pill-green";
}

function sendNoteOff(note) {
  workletNode?.port.postMessage({ type: "noteOff", note });
  const keyEl = activeNoteEls.get(note);
  if (keyEl) keyEl.classList.remove("active");
}

function setSource(idx) {
  currentSourceIdx = idx;
  workletNode?.port.postMessage({ type: "setSource", index: idx });
  updateSourceLabel();
  renderContextArea();
  updateContextualKnobLabels();
  renderSourceMenu();
  updateDashboardOled();
  const src = ALL_SOURCES.find((s) => s.id === idx);
  if (src) showOled(src.category, src.name, 1800);
}

function stepSource(dir) {
  const pos = ALL_SOURCES.findIndex((s) => s.id === currentSourceIdx);
  const next = ALL_SOURCES[(pos + dir + ALL_SOURCES.length) % ALL_SOURCES.length];
  setSource(next.id);
}

function setParam(idx, norm, fromMidi = false) {
  const clamped = Math.max(0, Math.min(1, norm));
  paramValues[idx] = clamped;
  workletNode?.port.postMessage({ type: "setParam", index: idx, norm: clamped });
  updateKnobVisual(idx);
  const p = PARAMS[idx];
  const valStr = p.fmt(clamped);
  const barLen = 10;
  const filled = Math.round(clamped * barLen);
  const bar = "#".repeat(filled) + "-".repeat(barLen - filled);
  showOled(p.label, `[${bar}] ${valStr}`, fromMidi ? 2000 : 1800);
}

// ==================== KNOB RENDERING (SVG ROTARY) ====================
function polar(cx, cy, r, deg) {
  const rad = (deg * Math.PI) / 180;
  return [cx + r * Math.cos(rad), cy + r * Math.sin(rad)];
}

function arcPath(cx, cy, r, startDeg, endDeg) {
  const sweep = endDeg - startDeg;
  if (sweep < 0.5) return "";
  const [x1, y1] = polar(cx, cy, r, startDeg);
  const [x2, y2] = polar(cx, cy, r, endDeg);
  const large = sweep > 180 ? 1 : 0;
  return `M ${x1.toFixed(2)} ${y1.toFixed(2)} A ${r} ${r} 0 ${large} 1 ${x2.toFixed(2)} ${y2.toFixed(2)}`;
}

function createKnob(paramIdx, size = 34, extraClass = "") {
  const p = PARAMS[paramIdx];
  const wrap = document.createElement("div");
  wrap.className = `knob-wrap ${extraClass}`.trim();
  wrap.dataset.param = String(paramIdx);

  const labelEl = document.createElement("div");
  labelEl.className = "knob-label";
  labelEl.textContent = p.label;

  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("width", String(size));
  svg.setAttribute("height", String(size));
  svg.setAttribute("viewBox", "0 0 40 40");
  svg.classList.add("knob-svg");

  const track = document.createElementNS(ns, "path");
  track.setAttribute("d", arcPath(20, 20, 16, 135, 405));
  track.setAttribute("fill", "none");
  track.setAttribute("stroke", "#2f241b");
  track.setAttribute("stroke-width", "3.2");
  track.setAttribute("stroke-linecap", "round");

  const arc = document.createElementNS(ns, "path");
  arc.setAttribute("fill", "none");
  arc.setAttribute("stroke-width", "3.4");
  arc.setAttribute("stroke-linecap", "round");

  const body = document.createElementNS(ns, "circle");
  body.setAttribute("cx", "20");
  body.setAttribute("cy", "20");
  body.setAttribute("r", "12");
  body.setAttribute("fill", "#0c0a09");
  body.setAttribute("stroke", "#4a3525");
  body.setAttribute("stroke-width", "1.3");

  const needle = document.createElementNS(ns, "line");
  needle.setAttribute("stroke", "#fcf6ba");
  needle.setAttribute("stroke-width", "2.1");
  needle.setAttribute("stroke-linecap", "round");

  svg.append(track, arc, body, needle);

  const valEl = document.createElement("div");
  valEl.className = "knob-val";

  const badgeEl = document.createElement("div");
  badgeEl.className = "knob-badge";

  wrap.append(labelEl, svg, valEl, badgeEl);
  knobEls.set(paramIdx, { wrap, labelEl, arc, body, needle, valEl, badgeEl });
  updateKnobVisual(paramIdx);

  // Vertical drag + Shift fine mode
  let dragging = false;
  let lastY = 0;
  wrap.addEventListener("pointerdown", (ev) => {
    if (ev.button !== 0) return;
    dragging = true;
    lastY = ev.clientY;
    wrap.setPointerCapture(ev.pointerId);
    ensureAudio().catch(() => {});
  });
  wrap.addEventListener("pointermove", (ev) => {
    if (!dragging) return;
    const dy = lastY - ev.clientY;
    lastY = ev.clientY;
    const speed = ev.shiftKey ? 0.002 : 0.006;
    setParam(paramIdx, paramValues[paramIdx] + dy * speed);
  });
  wrap.addEventListener("pointerup", () => { dragging = false; });
  wrap.addEventListener("pointercancel", () => { dragging = false; });

  // Double-click reset
  wrap.addEventListener("dblclick", () => setParam(paramIdx, PARAMS[paramIdx].def));

  // Right-click Learn context menu
  wrap.addEventListener("contextmenu", (ev) => {
    ev.preventDefault();
    openKnobCtxMenu(paramIdx, ev.clientX, ev.clientY);
  });

  return wrap;
}

function updateKnobVisual(paramIdx) {
  const refs = knobEls.get(paramIdx);
  if (!refs) return;
  const p = PARAMS[paramIdx];
  const norm = paramValues[paramIdx];
  const learning = learningParamIdx === paramIdx;
  const color = learning ? "#f87171" : p.accent || "#d4af37";

  const endDeg = 135 + norm * 270;
  refs.arc.setAttribute("d", arcPath(20, 20, 16, 135, endDeg));
  refs.arc.setAttribute("stroke", color);
  refs.body.setAttribute("stroke", learning ? "#f87171" : "#4a3525");

  const [nx1, ny1] = polar(20, 20, 4.2, endDeg);
  const [nx2, ny2] = polar(20, 20, 10.2, endDeg);
  refs.needle.setAttribute("x1", nx1.toFixed(2));
  refs.needle.setAttribute("y1", ny1.toFixed(2));
  refs.needle.setAttribute("x2", nx2.toFixed(2));
  refs.needle.setAttribute("y2", ny2.toFixed(2));

  refs.valEl.textContent = p.fmt(norm);
  refs.wrap.classList.toggle("learning", learning);

  const badge = learning ? "LEARN..." : findCcForParam(paramIdx);
  if (badge) {
    refs.badgeEl.textContent = badge;
    refs.badgeEl.classList.remove("hidden");
  } else {
    refs.badgeEl.classList.add("hidden");
  }
}

function updateAllKnobs() {
  for (const idx of knobEls.keys()) updateKnobVisual(idx);
}

function updateContextualKnobLabels() {
  const src = ALL_SOURCES.find((s) => s.id === currentSourceIdx) || ALL_SOURCES[0];
  let b = "Helder", h = "Hamer", r = "Release";
  if (src.catId === "doom") { b = "Tone"; h = "Grit"; }
  else if (src.catId === "drums") { b = "Crunch"; h = "Tok"; r = "Tail"; }
  else if (src.catId === "synth") { b = "Tone"; h = "Reso"; }
  else if (src.catId === "orch") { b = "Tone"; h = "Karakter"; }
  else if (src.catId === "keys" && src.id !== 0) { b = "Bell"; h = "Bark"; }
  else if (src.id === 11) { b = "Tone"; h = "Attack"; }

  const r0 = knobEls.get(0); if (r0) r0.labelEl.textContent = b;
  const r1 = knobEls.get(1); if (r1) r1.labelEl.textContent = h;
  const r2 = knobEls.get(2); if (r2) r2.labelEl.textContent = r;
}

// ==================== RIGHT-CLICK LEARN ====================
function startLearn(paramIdx) {
  learningParamIdx = paramIdx;
  $("learnBanner").classList.remove("hidden");
  $("btnStopLearn").classList.remove("hidden");
  $("learnText").textContent = `Draai een knop op je MPK Mini voor "${PARAMS[paramIdx].label}"...`;
  showOled("LEARN", PARAMS[paramIdx].label, 0);
  updateAllKnobs();
}

function stopLearn() {
  learningParamIdx = null;
  $("learnBanner").classList.add("hidden");
  $("btnStopLearn").classList.add("hidden");
  updateDashboardOled();
  updateAllKnobs();
}

function openKnobCtxMenu(paramIdx, x, y) {
  ctxTargetParamIdx = paramIdx;
  const menu = $("knobCtxMenu");
  $("ctxTitle").textContent = PARAMS[paramIdx].label;
  const isLearning = learningParamIdx === paramIdx;
  $("ctxLearn").classList.toggle("hidden", isLearning);
  $("ctxStopLearn").classList.toggle("hidden", !isLearning);
  const bound = findCcForParam(paramIdx);
  $("ctxUnmap").classList.toggle("hidden", !bound);
  $("ctxUnmap").textContent = bound ? `Koppeling wissen (${bound})` : "Koppeling wissen";
  menu.style.left = `${Math.min(window.innerWidth - 195, x)}px`;
  menu.style.top = `${Math.min(window.innerHeight - 135, y)}px`;
  menu.classList.remove("hidden");
}

function closeKnobCtxMenu() {
  $("knobCtxMenu").classList.add("hidden");
}

// ==================== SOURCE MENU & CONTEXT ====================
function updateSourceLabel() {
  const src = ALL_SOURCES.find((s) => s.id === currentSourceIdx) || ALL_SOURCES[0];
  let txt = `[${src.category}]  ${src.name}  v`;
  if (src.id === 1 && sf2Presets.length > 0) {
    const p = sf2Presets[Math.min(sf2SelectedIdx, sf2Presets.length - 1)];
    txt = `[${src.category}]  ${sf2LoadedName} — ${p.n}  v`;
  }
  const el = $("srcMenuLabel");
  el.textContent = txt;
  $("btnSrcMenu").style.color = src.color;
}

function renderSourceMenu() {
  const dd = $("srcMenuDropdown");
  dd.innerHTML = "";
  for (const cat of CATEGORIES) {
    const header = document.createElement("div");
    header.className = "dd-cat";
    header.style.color = cat.color;
    header.textContent = cat.label;
    dd.appendChild(header);

    for (const s of cat.sources) {
      const btn = document.createElement("button");
      btn.className = `dd-item ${currentSourceIdx === s.id ? "selected" : ""}`;
      btn.textContent =
        s.id === 1 && sf2Presets.length > 0
          ? `${sf2LoadedName} (${sf2Presets.length} presets)`
          : s.name;
      btn.addEventListener("click", () => {
        setSource(s.id);
        dd.classList.add("hidden");
      });
      dd.appendChild(btn);
    }
  }
}

function renderContextArea() {
  const box = $("instContext");
  box.innerHTML = "";
  if (currentSourceIdx === 1) {
    // SoundFont controls
    const row = document.createElement("div");
    row.className = "ctx-row";

    const btnLoad = document.createElement("button");
    btnLoad.className = "btn btn-mini";
    btnLoad.textContent = "Laad .sf2";
    const fileInput = document.createElement("input");
    fileInput.type = "file";
    fileInput.accept = ".sf2";
    fileInput.className = "hidden";
    btnLoad.onclick = () => fileInput.click();
    fileInput.onchange = async () => {
      const f = fileInput.files?.[0];
      if (!f) return;
      await ensureAudio();
      const bytes = new Uint8Array(await f.arrayBuffer());
      workletNode?.port.postMessage({ type: "loadSf2", name: f.name.replace(/\.sf2$/i, ""), bytes }, [bytes.buffer]);
    };

    const sel = document.createElement("select");
    sel.className = "select-compact";
    sel.style.maxWidth = "250px";
    if (sf2Presets.length === 0) {
      const o = document.createElement("option");
      o.textContent = "Klik Audio Aan voor TimGM6mb...";
      sel.appendChild(o);
    } else {
      sf2Presets.forEach((p, i) => {
        const o = document.createElement("option");
        o.value = String(i);
        o.textContent = `${p.b === 128 ? "DRUM " : ""}${String(p.p).padStart(3, "0")} ${p.n}`;
        if (i === sf2SelectedIdx) o.selected = true;
        sel.appendChild(o);
      });
      sel.onchange = () => {
        sf2SelectedIdx = Number(sel.value);
        const p = sf2Presets[sf2SelectedIdx];
        if (p) {
          workletNode?.port.postMessage({ type: "selectSf2Preset", bank: p.b, program: p.p });
          updateSourceLabel();
          showOled("SF2 Preset", p.n);
        }
      };
    }

    row.append(btnLoad, fileInput, sel);
    box.appendChild(row);
  } else if (currentSourceIdx === 11) {
    // Stem Sampler controls (Chromebook mic recording!)
    const row1 = document.createElement("div");
    row1.className = "ctx-row";

    const btnRec = document.createElement("button");
    btnRec.className = `btn btn-mini btn-rec ${micRecording ? "recording" : ""}`;
    btnRec.textContent = micRecording ? "■ Stop Opname" : "● Rec Stem";
    btnRec.onclick = () => (micRecording ? stopMicRecording() : startMicRecording());

    const meter = document.createElement("div");
    meter.className = "mic-meter";
    const fill = document.createElement("div");
    fill.className = "mic-fill";
    fill.id = "micFill";
    meter.appendChild(fill);

    const btnWav = document.createElement("button");
    btnWav.className = "btn btn-mini";
    btnWav.textContent = "Laad .wav";
    const wavInput = document.createElement("input");
    wavInput.type = "file";
    wavInput.accept = ".wav,audio/wav";
    wavInput.className = "hidden";
    btnWav.onclick = () => wavInput.click();
    wavInput.onchange = async () => {
      const f = wavInput.files?.[0];
      if (!f) return;
      await ensureAudio();
      const bytes = new Uint8Array(await f.arrayBuffer());
      workletNode?.port.postMessage({ type: "loadSampleWav", name: f.name.replace(/\.wav$/i, ""), bytes }, [bytes.buffer]);
    };

    const lblSample = document.createElement("span");
    lblSample.className = "inst-mono";
    lblSample.textContent = samplerLoadedName;
    row1.append(btnRec, meter, btnWav, wavInput, lblSample);

    const row2 = document.createElement("div");
    row2.className = "ctx-row";
    const chkWrap = document.createElement("label");
    chkWrap.className = "field-row check-row";
    const chk = document.createElement("input");
    chk.type = "checkbox";
    chk.checked = samplerLoop;
    chk.onchange = () => {
      samplerLoop = chk.checked;
      workletNode?.port.postMessage({ type: "setSamplerOpts", rootNote: samplerRoot, loop: samplerLoop });
    };
    chkWrap.append(chk, Object.assign(document.createElement("span"), { textContent: "Loop" }));

    const btnMinus = document.createElement("button");
    btnMinus.className = "btn btn-mini";
    btnMinus.textContent = "-";
    btnMinus.onclick = () => {
      samplerRoot = Math.max(24, samplerRoot - 1);
      workletNode?.port.postMessage({ type: "setSamplerOpts", rootNote: samplerRoot, loop: samplerLoop });
      renderContextArea();
    };
    const rootLbl = document.createElement("span");
    rootLbl.className = "inst-mono";
    rootLbl.textContent = `Root: ${midiNoteName(samplerRoot)} (${samplerRoot})`;
    const btnPlus = document.createElement("button");
    btnPlus.className = "btn btn-mini";
    btnPlus.textContent = "+";
    btnPlus.onclick = () => {
      samplerRoot = Math.min(96, samplerRoot + 1);
      workletNode?.port.postMessage({ type: "setSamplerOpts", rootNote: samplerRoot, loop: samplerLoop });
      renderContextArea();
    };
    row2.append(chkWrap, btnMinus, rootLbl, btnPlus);

    const msg = document.createElement("div");
    msg.className = "inst-tip";
    msg.textContent = samplerMsg;
    box.append(row1, row2, msg);
  } else if (currentSourceIdx === 10) {
    const el = document.createElement("div");
    el.className = "inst-mono";
    el.textContent = "C2:HS · C#2:Raw · D2:Snare · D#2:Clap · E2:FC · F2:Piep · F#2/A#2:Hats · G2:RevBass · C3:Clang";
    box.appendChild(el);
  } else if (currentSourceIdx === 27) {
    const el = document.createElement("div");
    el.className = "inst-mono";
    el.textContent = "C2:808 · C#2:909 · D2:Snare · D#2:Clap · F#2/A#2:Hats · B2:Cowbell · C3:Crash · D3:Ride";
    box.appendChild(el);
  } else {
    const el = document.createElement("div");
    el.className = "inst-tip";
    el.textContent =
      currentSourceIdx >= 3 && currentSourceIdx <= 7
        ? "Tip: zet GP-5 IR + Drive aan voor zware doom-sound!"
        : currentSourceIdx === 8 || currentSourceIdx === 9
          ? "Pitched kick: speel melodieën op je MPK Mini of de pads!"
          : "28 ingebouwde Rust DSP instrumenten + 128+ SoundFont (.sf2) klanken in het menu.";
    box.appendChild(el);
  }
}

async function startMicRecording() {
  try {
    await ensureAudio();
    micStream = await navigator.mediaDevices.getUserMedia({ audio: true });
    const srcNode = audioCtx.createMediaStreamSource(micStream);
    micProcessor = audioCtx.createScriptProcessor(2048, 1, 1);
    micChunks = [];
    micRecording = true;
    showOled("OPNEMEN...", "Zing of hum in mic!", 0);
    micProcessor.onaudioprocess = (ev) => {
      if (!micRecording) return;
      const input = ev.inputBuffer.getChannelData(0);
      micChunks.push(new Float32Array(input));
      let peak = 0;
      for (let i = 0; i < input.length; i++) peak = Math.max(peak, Math.abs(input[i]));
      const fill = $("micFill");
      if (fill) fill.style.width = `${Math.min(100, Math.round(peak * 140))}%`;
      if (micChunks.length * 2048 > audioCtx.sampleRate * 8) {
        stopMicRecording();
      }
    };
    srcNode.connect(micProcessor);
    micProcessor.connect(audioCtx.destination);
    renderContextArea();
  } catch (err) {
    samplerMsg = `Mic fout: ${err.message || err}`;
    renderContextArea();
  }
}

function stopMicRecording() {
  micRecording = false;
  if (micProcessor) {
    micProcessor.disconnect();
    micProcessor = null;
  }
  if (micStream) {
    micStream.getTracks().forEach((t) => t.stop());
    micStream = null;
  }
  const total = micChunks.reduce((acc, c) => acc + c.length, 0);
  if (total > 2048) {
    const merged = new Float32Array(total);
    let off = 0;
    for (const c of micChunks) {
      merged.set(c, off);
      off += c.length;
    }
    workletNode?.port.postMessage(
      { type: "loadSamplePcm", name: "Stem Opname", samples: merged, sampleRate: audioCtx.sampleRate },
      [merged.buffer],
    );
  }
  micChunks = [];
  renderContextArea();
}

// ==================== MINI 25-KEY KEYBOARD (C3..C5) ====================
function buildMiniKeyboard() {
  const container = $("pianoKeys");
  container.innerHTML = "";
  const whiteNotes = [48, 50, 52, 53, 55, 57, 59, 60, 62, 64, 65, 67, 69, 71, 72];
  const blackDefs = [
    { note: 49, afterIdx: 0 }, { note: 51, afterIdx: 1 },
    { note: 54, afterIdx: 3 }, { note: 56, afterIdx: 4 }, { note: 58, afterIdx: 5 },
    { note: 61, afterIdx: 7 }, { note: 63, afterIdx: 8 },
    { note: 66, afterIdx: 10 }, { note: 68, afterIdx: 11 }, { note: 70, afterIdx: 12 },
  ];

  const attachKeyEvents = (el, note) => {
    el.addEventListener("pointerdown", (ev) => {
      ev.preventDefault();
      el.setPointerCapture(ev.pointerId);
      sendNoteOn(note, 0.88);
    });
    const up = () => sendNoteOff(note);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
    el.addEventListener("pointerleave", (ev) => {
      if (ev.buttons === 1) up();
    });
    activeNoteEls.set(note, el);
  };

  whiteNotes.forEach((n) => {
    const el = document.createElement("div");
    el.className = "key-white";
    el.textContent = n % 12 === 0 ? midiNoteName(n) : "";
    attachKeyEvents(el, n);
    container.appendChild(el);
  });

  const wPct = 100 / whiteNotes.length;
  blackDefs.forEach(({ note, afterIdx }) => {
    const el = document.createElement("div");
    el.className = "key-black";
    el.style.left = `${(afterIdx + 1) * wPct - 2.05}%`;
    attachKeyEvents(el, note);
    container.appendChild(el);
  });
}

// ==================== WEB MIDI ====================
const midi = new KettenMidiController({
  onStatus(_ok, hasDevice, text) {
    const pill = $("midiPill");
    pill.textContent = `MIDI: ${text}`;
    pill.className = `pill ${hasDevice ? "pill-green" : "pill-red"}`;
  },
  onPorts(inputs, _outputs, hasMpk) {
    const sel = $("selMidiInput");
    const prev = sel.value;
    sel.innerHTML = `<option value="all">Alle MIDI keyboards</option>`;
    inputs.forEach((p) => {
      const opt = document.createElement("option");
      opt.value = p.id;
      opt.textContent = p.name || "MIDI Input";
      sel.appendChild(opt);
    });
    if ([...sel.options].some((o) => o.value === prev)) sel.value = prev;
    if (hasMpk) {
      $("mpkHint").textContent =
        "Akai MPK Mini herkend! Klik 'KETTEN → MPK OLED' om op MK3 het schermpje te updaten.";
    }
  },
  onNoteOn(note, vel, portName) {
    const label = /mpk/i.test(portName) ? `MPK ${midiNoteName(note)} (${Math.round(vel * 100)}%)` : "";
    sendNoteOn(note, vel, label);
  },
  onNoteOff(note) {
    sendNoteOff(note);
  },
  onCc(cc, norm) {
    if (cc === 64 || cc === 1) {
      workletNode?.port.postMessage({ type: "cc", cc, value: norm });
      return;
    }
    if (learningParamIdx !== null) {
      // Remove any previous mapping using this CC or targeting the same parameter
      for (const [k, v] of Object.entries(ccToParam)) {
        if (Number(k) === cc || Number(v) === learningParamIdx) delete ccToParam[k];
      }
      ccToParam[cc] = learningParamIdx;
      saveCcMapping();
      const targetName = PARAMS[learningParamIdx].label;
      showOled("GEKOPPELD", `${targetName} -> CC${cc}`);
      setToast(`OK: ${targetName} gekoppeld aan CC${cc}`);
      stopLearn();
      return;
    }
    const targetParam = ccToParam[cc];
    if (targetParam !== undefined) {
      setParam(Number(targetParam), norm, true);
    }
  },
  onPitchBend(centered) {
    workletNode?.port.postMessage({ type: "pitchBend", value: centered });
  },
  onOledNotice(line1, line2) {
    showOled(line1, line2, 2600);
    setToast(`${line1}: ${line2}`);
  },
});

// ==================== BOOT UI ====================
function initUi() {
  // Build 2x8 Instrument knobs
  INST_ROW_1.forEach((p) => $("instRow1").appendChild(createKnob(p, 34)));
  INST_ROW_2.forEach((p) => $("instRow2").appendChild(createKnob(p, 34)));
  // Build 5 FX card knobs
  FX_SLOTS.forEach((list, slot) => {
    const target = $(`fxKnobs${slot}`);
    const sz = slot === 0 ? 38 : 34;
    list.forEach((p) => target.appendChild(createKnob(p, sz, "fx-knob")));
  });

  // Bypass LED toggles
  document.querySelectorAll(".led-toggle").forEach((btn) => {
    btn.addEventListener("click", () => {
      const slot = Number(btn.dataset.bypassSlot);
      bypassState[slot] = !bypassState[slot];
      const on = !bypassState[slot];
      btn.classList.toggle("on", on);
      btn.closest(".fx-card")?.classList.toggle("active", on);
      workletNode?.port.postMessage({ type: "setBypass", slot, bypassed: bypassState[slot] });
    });
  });

  // Header controls
  $("btnAudioStart").addEventListener("click", () => ensureAudio());
  $("btnMidiConnect").addEventListener("click", () => {
    ensureAudio().catch(() => {});
    midi.connect();
  });
  $("btnStopLearn").addEventListener("click", stopLearn);
  $("btnLearnCancel").addEventListener("click", stopLearn);

  $("btnMidiSettings").addEventListener("click", (ev) => {
    ev.stopPropagation();
    $("midiSettingsMenu").classList.toggle("hidden");
  });
  $("selMidiInput").addEventListener("change", (ev) => midi.setSelectedInput(ev.target.value));
  $("btnSendMpkOled").addEventListener("click", () => midi.sendKettenToMpkOled("KETTEN"));
  $("btnOledMpk").addEventListener("click", () => midi.sendKettenToMpkOled("KETTEN"));
  $("btnResetMpkMap").addEventListener("click", () => {
    ccToParam = defaultMpkMidiMappings();
    saveCcMapping();
    updateAllKnobs();
    setToast("Standaard MPK Mini mapping geladen (CC 70–77 -> K1–K8)");
  });

  const toggleKeys = (show) => {
    $("miniKeyboardCard").classList.toggle("hidden", !show);
    $("btnToggleKeys").classList.toggle("btn-active", show);
    $("chkShowKeyboard").checked = show;
  };
  $("chkShowKeyboard").addEventListener("change", (ev) => toggleKeys(ev.target.checked));
  $("btnToggleKeys").addEventListener("click", () =>
    toggleKeys($("miniKeyboardCard").classList.contains("hidden")),
  );

  // Save / Load JSON mapping profile
  $("btnSaveProfile").addEventListener("click", () => {
    const blob = new Blob([JSON.stringify({ ccToParam, paramValues, bypassState }, null, 2)], {
      type: "application/json",
    });
    const a = document.createElement("a");
    a.href = URL.createObjectURL(blob);
    a.download = "ketten_web_midi_profiel.json";
    a.click();
    setToast("Profiel opgeslagen als JSON.");
  });
  $("btnLoadProfile").addEventListener("click", () => $("fileLoadProfile").click());
  $("fileLoadProfile").addEventListener("change", async (ev) => {
    const f = ev.target.files?.[0];
    if (!f) return;
    try {
      const data = JSON.parse(await f.text());
      if (data.ccToParam) {
        ccToParam = data.ccToParam;
        saveCcMapping();
        updateAllKnobs();
      }
      if (data.paramValues) {
        for (const [k, v] of Object.entries(data.paramValues)) {
          if (PARAMS[k]) setParam(Number(k), Number(v));
        }
      }
      setToast(`Profiel geladen: ${f.name}`);
    } catch (err) {
      setToast(`Ongeldig profiel: ${err.message || err}`);
    }
  });

  // Instrument menu + Test Geluid
  $("btnPrevSrc").addEventListener("click", () => stepSource(-1));
  $("btnNextSrc").addEventListener("click", () => stepSource(1));
  $("btnSrcMenu").addEventListener("click", (ev) => {
    ev.stopPropagation();
    $("srcMenuDropdown").classList.toggle("hidden");
  });
  $("btnTestSound").addEventListener("click", async () => {
    await ensureAudio();
    const waitReady = async () => {
      for (let i = 0; i < 40 && !engineReady; i++) await new Promise((r) => setTimeout(r, 50));
    };
    await waitReady();
    workletNode?.port.postMessage({ type: "triggerTest" });
    const src = ALL_SOURCES.find((s) => s.id === currentSourceIdx) || ALL_SOURCES[0];
    $("midiActivityPill").textContent = `MIDI: Test ${src.name}`;
    $("midiActivityPill").className = "pill pill-green";
  });

  // GP-5 IR picker & upload
  $("selIr").addEventListener("change", (ev) => {
    const url = ev.target.value;
    const opt = ev.target.selectedOptions[0];
    if (url && opt) loadIrFromUrl(opt.textContent, url).catch(() => {});
  });
  $("btnUploadIr").addEventListener("click", () => $("fileIr").click());
  $("fileIr").addEventListener("change", async (ev) => {
    const f = ev.target.files?.[0];
    if (!f) return;
    await ensureAudio();
    const bytes = new Uint8Array(await f.arrayBuffer());
    workletNode?.port.postMessage({ type: "loadIr", name: f.name.replace(/\.wav$/i, ""), bytes }, [bytes.buffer]);
  });

  // Context menu items
  $("ctxLearn").addEventListener("click", () => {
    if (ctxTargetParamIdx !== null) startLearn(ctxTargetParamIdx);
    closeKnobCtxMenu();
  });
  $("ctxStopLearn").addEventListener("click", () => {
    stopLearn();
    closeKnobCtxMenu();
  });
  $("ctxUnmap").addEventListener("click", () => {
    if (ctxTargetParamIdx !== null) {
      for (const [k, v] of Object.entries(ccToParam)) {
        if (Number(v) === ctxTargetParamIdx) delete ccToParam[k];
      }
      saveCcMapping();
      updateKnobVisual(ctxTargetParamIdx);
    }
    closeKnobCtxMenu();
  });
  $("ctxReset").addEventListener("click", () => {
    if (ctxTargetParamIdx !== null) setParam(ctxTargetParamIdx, PARAMS[ctxTargetParamIdx].def);
    closeKnobCtxMenu();
  });

  // Close menus on outside click
  document.addEventListener("click", (ev) => {
    if (!ev.target.closest("#knobCtxMenu")) closeKnobCtxMenu();
    if (!ev.target.closest("#srcMenuDropdown") && !ev.target.closest("#btnSrcMenu")) {
      $("srcMenuDropdown").classList.add("hidden");
    }
    if (!ev.target.closest("#midiSettingsMenu") && !ev.target.closest("#btnMidiSettings")) {
      $("midiSettingsMenu").classList.add("hidden");
    }
  });

  // QWERTY keyboard play
  window.addEventListener("keydown", (ev) => {
    if (ev.repeat || ev.target.matches("input, select, textarea")) return;
    const note = QWERTY_MAP[ev.code];
    if (note !== undefined) {
      heldQwerty.add(ev.code);
      sendNoteOn(note, 0.85, `Toets ${midiNoteName(note)}`);
    }
  });
  window.addEventListener("keyup", (ev) => {
    const note = QWERTY_MAP[ev.code];
    if (note !== undefined && heldQwerty.has(ev.code)) {
      heldQwerty.delete(ev.code);
      sendNoteOff(note);
    }
  });

  buildMiniKeyboard();
  renderSourceMenu();
  updateSourceLabel();
  renderContextArea();
  updateContextualKnobLabels();
  updateDashboardOled();
  fetchManifest();

  // Auto-try MIDI on load (non-blocking if permission prompt needed)
  midi.connect().catch(() => {});

  // Register PWA service worker for offline Chromebook app support
  if ("serviceWorker" in navigator) {
    navigator.serviceWorker.register("sw.js", { updateViaCache: "none" }).catch(() => {});
  }

  // Smooth visualizer loop (~60 FPS display, ~30 Hz audio snapshots)
  const tick = () => {
    vis.draw();
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
}

initUi();
