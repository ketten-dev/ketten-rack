// KettenRack AudioWorkletProcessor — Zero-glue Rust/WASM DSP Host
const SCOPE_LEN = 1024;

// AudioWorkletGlobalScope does not provide TextEncoder/TextDecoder in Chrome
function encodeUtf8(str) {
  const s = String(str || "");
  const out = [];
  for (let i = 0; i < s.length; i++) {
    let c = s.charCodeAt(i);
    if (c < 0x80) {
      out.push(c);
    } else if (c < 0x800) {
      out.push(0xc0 | (c >> 6), 0x80 | (c & 0x3f));
    } else if (c >= 0xd800 && c < 0xdc00 && i + 1 < s.length) {
      const c2 = s.charCodeAt(++i);
      const cp = 0x10000 + (((c & 0x3ff) << 10) | (c2 & 0x3ff));
      out.push(
        0xf0 | (cp >> 18),
        0x80 | ((cp >> 12) & 0x3f),
        0x80 | ((cp >> 6) & 0x3f),
        0x80 | (cp & 0x3f),
      );
    } else {
      out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 0x3f), 0x80 | (c & 0x3f));
    }
  }
  return new Uint8Array(out);
}

function decodeUtf8(bytes) {
  let out = "";
  let i = 0;
  while (i < bytes.length) {
    const b0 = bytes[i++];
    if (b0 < 0x80) {
      out += String.fromCharCode(b0);
    } else if ((b0 & 0xe0) === 0xc0 && i < bytes.length) {
      const b1 = bytes[i++];
      out += String.fromCharCode(((b0 & 0x1f) << 6) | (b1 & 0x3f));
    } else if ((b0 & 0xf0) === 0xe0 && i + 1 < bytes.length) {
      const b1 = bytes[i++];
      const b2 = bytes[i++];
      out += String.fromCharCode(((b0 & 0x0f) << 12) | ((b1 & 0x3f) << 6) | (b2 & 0x3f));
    } else if ((b0 & 0xf8) === 0xf0 && i + 2 < bytes.length) {
      const b1 = bytes[i++];
      const b2 = bytes[i++];
      const b3 = bytes[i++];
      const cp = ((b0 & 0x07) << 18) | ((b1 & 0x3f) << 12) | ((b2 & 0x3f) << 6) | (b3 & 0x3f);
      const v = cp - 0x10000;
      out += String.fromCharCode(0xd800 | (v >> 10), 0xdc00 | (v & 0x3ff));
    }
  }
  return out;
}

class KettenWorkletProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.ready = false;
    this.wasm = null;
    this.engine = 0;
    this.outLPtr = 0;
    this.outRPtr = 0;
    this.framesCap = 128;
    this.scope = new Float32Array(SCOPE_LEN);
    this.scopePos = 0;
    this.frameCounter = 0;

    this.port.onmessage = (ev) => this.handleMessage(ev.data);
  }

  ensureOutCap(frames) {
    if (frames <= this.framesCap) return;
    if (this.outLPtr) this.wasm.ketten_free(this.outLPtr, this.framesCap * 4);
    if (this.outRPtr) this.wasm.ketten_free(this.outRPtr, this.framesCap * 4);
    this.framesCap = frames;
    this.outLPtr = this.wasm.ketten_alloc(frames * 4);
    this.outRPtr = this.wasm.ketten_alloc(frames * 4);
  }

  copyBytesToWasm(bytes) {
    const u8 = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
    const ptr = this.wasm.ketten_alloc(u8.length || 1);
    new Uint8Array(this.wasm.memory.buffer, ptr, u8.length).set(u8);
    return { ptr, len: u8.length };
  }

  async handleMessage(msg) {
    try {
      if (msg.type === "init") {
        const { instance } = await WebAssembly.instantiate(msg.wasmBytes, {});
        this.wasm = instance.exports;
        this.engine = this.wasm.ketten_create(sampleRate);
        this.framesCap = 128;
        this.outLPtr = this.wasm.ketten_alloc(this.framesCap * 4);
        this.outRPtr = this.wasm.ketten_alloc(this.framesCap * 4);
        this.ready = true;
        this.port.postMessage({ type: "ready", sampleRate });
        return;
      }

      if (!this.ready) return;
      const w = this.wasm;
      const e = this.engine;

      switch (msg.type) {
        case "noteOn":
          w.ketten_note_on(e, msg.note & 0x7f, msg.velocity ?? 0.85);
          break;
        case "noteOff":
          w.ketten_note_off(e, msg.note & 0x7f);
          break;
        case "cc":
          w.ketten_control_change(e, msg.cc & 0x7f, msg.value ?? 0);
          break;
        case "pitchBend":
          w.ketten_pitch_bend(e, msg.value ?? 0);
          break;
        case "setSource":
          w.ketten_set_source(e, msg.index & 0xff);
          break;
        case "setParam":
          w.ketten_set_param_norm(e, msg.index >>> 0, msg.norm ?? 0);
          break;
        case "setBypass":
          w.ketten_set_bypass(e, msg.slot >>> 0, msg.bypassed ? 1 : 0);
          break;
        case "setSamplerOpts":
          w.ketten_set_sampler_opts(e, msg.rootNote & 0x7f, msg.loop ? 1 : 0);
          break;
        case "triggerTest":
          w.ketten_trigger_test(e);
          break;
        case "selectSf2Preset":
          w.ketten_select_sf2_preset(e, msg.bank | 0, msg.program | 0);
          break;
        case "loadIr": {
          const n = this.copyBytesToWasm(encodeUtf8(msg.name || "IR"));
          const d = this.copyBytesToWasm(msg.bytes);
          const rc = w.ketten_load_ir(e, n.ptr, n.len, d.ptr, d.len);
          w.ketten_free(n.ptr, n.len);
          w.ketten_free(d.ptr, d.len);
          this.port.postMessage({ type: "irLoaded", name: msg.name, ok: rc === 0, rc });
          break;
        }
        case "loadSf2": {
          const n = this.copyBytesToWasm(encodeUtf8(msg.name || "SoundFont"));
          const d = this.copyBytesToWasm(msg.bytes);
          const cnt = w.ketten_load_sf2(e, n.ptr, n.len, d.ptr, d.len);
          w.ketten_free(n.ptr, n.len);
          w.ketten_free(d.ptr, d.len);
          let presets = [];
          if (cnt >= 0) {
            const pPtr = w.ketten_sf2_presets_ptr(e);
            const pLen = w.ketten_sf2_presets_len(e);
            const jsonBytes = new Uint8Array(w.memory.buffer, pPtr, pLen);
            const jsonText = decodeUtf8(jsonBytes);
            presets = JSON.parse(jsonText);
          }
          this.port.postMessage({ type: "sf2Loaded", name: msg.name, ok: cnt >= 0, presets });
          break;
        }
        case "loadSampleWav": {
          const n = this.copyBytesToWasm(encodeUtf8(msg.name || "Sample"));
          const d = this.copyBytesToWasm(msg.bytes);
          const root = w.ketten_load_sample_wav(e, n.ptr, n.len, d.ptr, d.len);
          w.ketten_free(n.ptr, n.len);
          w.ketten_free(d.ptr, d.len);
          this.port.postMessage({ type: "sampleLoaded", name: msg.name, ok: root >= 0, root });
          break;
        }
        case "loadSamplePcm": {
          const f32 = msg.samples instanceof Float32Array ? msg.samples : new Float32Array(msg.samples);
          const bytes = f32.byteLength || 4;
          const ptr = w.ketten_alloc(bytes);
          new Float32Array(w.memory.buffer, ptr, f32.length).set(f32);
          const root = w.ketten_load_sample_pcm(e, ptr, f32.length, msg.sampleRate || sampleRate);
          w.ketten_free(ptr, bytes);
          this.port.postMessage({ type: "sampleLoaded", name: msg.name || "Stem Opname", ok: root >= 0, root });
          break;
        }
      }
    } catch (err) {
      this.port.postMessage({ type: "error", message: String(err) });
    }
  }

  process(_inputs, outputs) {
    if (!this.ready) return true;
    const output = outputs[0];
    if (!output || output.length === 0) return true;

    const frames = output[0].length;
    this.ensureOutCap(frames);

    this.wasm.ketten_process(this.engine, this.outLPtr, this.outRPtr, frames);

    const outL = new Float32Array(this.wasm.memory.buffer, this.outLPtr, frames);
    const outR = new Float32Array(this.wasm.memory.buffer, this.outRPtr, frames);
    const ch0 = output[0];
    const ch1 = output[1] || output[0];

    ch0.set(outL);
    if (output[1]) ch1.set(outR);

    for (let i = 0; i < frames; i++) {
      this.scope[this.scopePos] = 0.5 * (outL[i] + outR[i]);
      this.scopePos = (this.scopePos + 1) & (SCOPE_LEN - 1);
    }

    this.frameCounter += frames;
    // ~30 Hz UI telemetry
    if (this.frameCounter >= 1500) {
      this.frameCounter = 0;
      const ordered = new Float32Array(SCOPE_LEN);
      const head = this.scopePos;
      for (let i = 0; i < SCOPE_LEN; i++) {
        ordered[i] = this.scope[(head + i) & (SCOPE_LEN - 1)];
      }
      this.port.postMessage(
        {
          type: "telemetry",
          peakL: this.wasm.ketten_peak_l(this.engine),
          peakR: this.wasm.ketten_peak_r(this.engine),
          voices: this.wasm.ketten_active_voices(this.engine),
          scope: ordered,
        },
        [ordered.buffer],
      );
    }
    return true;
  }
}

registerProcessor("ketten-worklet-processor", KettenWorkletProcessor);
