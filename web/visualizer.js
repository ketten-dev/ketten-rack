// KettenRack Live Obsidian & Gold Oscilloscope + 32-Band FFT Spectrum (1-op-1 VST port)

const FFT_SIZE = 512;
const BANDS = 32;
const TAU = Math.PI * 2;
const MODES = ["BOTH", "SCOPE", "SPECTRUM"];
const MODE_LABELS = {
  BOTH: "SCOPE + FFT",
  SCOPE: "OSCILLOSCOPE",
  SPECTRUM: "SPECTRUM",
};

// Precompute Hann window & bit-reversal tables once
const HANN = new Float32Array(FFT_SIZE);
for (let i = 0; i < FFT_SIZE; i++) {
  HANN[i] = 0.5 - 0.5 * Math.cos((TAU * i) / (FFT_SIZE - 1));
}

function fft512Mag(input, outRe, outIm) {
  const n = FFT_SIZE;
  // Bit reversal
  let j = 0;
  for (let i = 0; i < n; i++) {
    outRe[i] = input[i] * HANN[i];
    outIm[i] = 0;
  }
  for (let i = 0; i < n; i++) {
    if (i < j) {
      const tr = outRe[i];
      outRe[i] = outRe[j];
      outRe[j] = tr;
      const ti = outIm[i];
      outIm[i] = outIm[j];
      outIm[j] = ti;
    }
    let m = n >> 1;
    while (j >= m && m >= 1) {
      j -= m;
      m >>= 1;
    }
    j += m;
  }
  // Iterative Cooley-Tukey
  for (let size = 2; size <= n; size <<= 1) {
    const half = size >> 1;
    const step = -TAU / size;
    const wrStep = Math.cos(step);
    const wiStep = Math.sin(step);
    for (let start = 0; start < n; start += size) {
      let wr = 1;
      let wi = 0;
      for (let k = 0; k < half; k++) {
        const i0 = start + k;
        const i1 = i0 + half;
        const tr = wr * outRe[i1] - wi * outIm[i1];
        const ti = wr * outIm[i1] + wi * outRe[i1];
        outRe[i1] = outRe[i0] - tr;
        outIm[i1] = outIm[i0] - ti;
        outRe[i0] += tr;
        outIm[i0] += ti;
        const nwr = wr * wrStep - wi * wiStep;
        wi = wr * wiStep + wi * wrStep;
        wr = nwr;
      }
    }
  }
}

export class KettenVisualizer {
  constructor(canvas) {
    this.canvas = canvas;
    this.ctx = canvas.getContext("2d");
    this.modeIdx = 0;
    this.idlePhase = 0;
    this.sampleRate = 48000;
    this.scope = new Float32Array(1024);
    this.tail = new Float32Array(FFT_SIZE);
    this.re = new Float32Array(FFT_SIZE);
    this.im = new Float32Array(FFT_SIZE);
    this.bands = new Float32Array(BANDS);
    this.peaks = new Float32Array(BANDS);

    canvas.addEventListener("click", () => {
      this.modeIdx = (this.modeIdx + 1) % MODES.length;
    });
    this.resize();
    window.addEventListener("resize", () => this.resize());
  }

  setScopeData(arr, sampleRate) {
    if (arr && arr.length === this.scope.length) {
      this.scope.set(arr);
    }
    if (sampleRate > 8000) this.sampleRate = sampleRate;
  }

  resize() {
    const rect = this.canvas.getBoundingClientRect();
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const w = Math.max(200, Math.round(rect.width * dpr));
    const h = Math.max(90, Math.round(rect.height * dpr));
    if (this.canvas.width !== w || this.canvas.height !== h) {
      this.canvas.width = w;
      this.canvas.height = h;
    }
    this.dpr = dpr;
  }

  draw() {
    this.resize();
    const ctx = this.ctx;
    const w = this.canvas.width;
    const h = this.canvas.height;
    const dpr = this.dpr || 1;
    const mode = MODES[this.modeIdx];

    this.idlePhase = (this.idlePhase + 0.045) % TAU;

    // Extract latest 512 samples + RMS
    const offset = this.scope.length - FFT_SIZE;
    let sumSq = 0;
    for (let i = 0; i < FFT_SIZE; i++) {
      const s = this.scope[offset + i];
      this.tail[i] = s;
      sumSq += s * s;
    }
    const rms = Math.sqrt(sumSq / FFT_SIZE);

    // 512-pt Hann FFT -> 32 log bands
    fft512Mag(this.tail, this.re, this.im);
    const sr = this.sampleRate;
    const fMin = 40;
    const fMax = Math.min(16000, sr * 0.45);
    const nyq = FFT_SIZE >> 1;

    for (let b = 0; b < BANDS; b++) {
      const t0 = b / BANDS;
      const t1 = (b + 1) / BANDS;
      const hz0 = fMin * Math.pow(fMax / fMin, t0);
      const hz1 = fMin * Math.pow(fMax / fMin, t1);
      const i0 = Math.max(1, Math.min(nyq - 1, Math.floor((hz0 / sr) * FFT_SIZE)));
      const i1 = Math.max(i0 + 1, Math.min(nyq, Math.ceil((hz1 / sr) * FFT_SIZE)));

      let mag = 0;
      for (let bin = i0; bin < i1; bin++) {
        const m = Math.hypot(this.re[bin], this.im[bin]);
        if (m > mag) mag = m;
      }
      const db = 20 * Math.log10(Math.max(1e-5, mag / (FFT_SIZE * 0.25)));
      const target = Math.max(0, Math.min(1, (db + 58) / 56));
      if (target > this.bands[b]) {
        this.bands[b] += 0.48 * (target - this.bands[b]);
      } else {
        this.bands[b] *= 0.86;
        if (this.bands[b] < 0.004) this.bands[b] = 0;
      }
      if (this.bands[b] > this.peaks[b]) {
        this.peaks[b] = this.bands[b];
      } else {
        this.peaks[b] = Math.max(0, this.peaks[b] - 0.011);
      }
    }

    // Background obsidian frame
    ctx.clearRect(0, 0, w, h);
    ctx.fillStyle = "#070605";
    ctx.fillRect(0, 0, w, h);

    const padX = 10 * dpr;
    const padY = 8 * dpr;
    const iw = w - padX * 2;
    const ih = h - padY * 2;

    // Grid lines
    ctx.lineWidth = 1 * dpr;
    for (const frac of [0.25, 0.5, 0.75]) {
      const y = padY + ih * frac;
      ctx.strokeStyle = Math.abs(frac - 0.5) < 0.01 ? "rgba(212,175,55,0.20)" : "rgba(74,53,37,0.28)";
      ctx.beginPath();
      ctx.moveTo(padX, y);
      ctx.lineTo(padX + iw, y);
      ctx.stroke();
    }
    ctx.strokeStyle = "rgba(74,53,37,0.26)";
    for (let i = 1; i < 8; i++) {
      const x = padX + iw * (i / 8);
      ctx.beginPath();
      ctx.moveTo(x, padY);
      ctx.lineTo(x, padY + ih);
      ctx.stroke();
    }

    // 1. 32-Band FFT Spectrum Bars
    if (mode === "BOTH" || mode === "SPECTRUM") {
      const slotW = iw / BANDS;
      const barW = Math.max(2 * dpr, slotW - 3 * dpr);
      const alpha = mode === "BOTH" ? 0.48 : 0.92;
      for (let b = 0; b < BANDS; b++) {
        const v = this.bands[b];
        const x0 = padX + b * slotW + 1.5 * dpr;
        if (v > 0.005) {
          const bh = (ih - 6 * dpr) * v;
          const yTop = padY + ih - bh;
          const rgb = v > 0.85 ? "248,113,113" : v > 0.55 ? "252,246,186" : "212,175,55";
          ctx.fillStyle = `rgba(${rgb},${alpha})`;
          ctx.fillRect(x0, yTop, barW, bh);
        }
        const pk = this.peaks[b];
        if (pk > 0.015) {
          const py = padY + ih - (ih - 6 * dpr) * pk;
          ctx.fillStyle = `rgba(252,246,186,${Math.max(0.65, alpha) * 0.9})`;
          ctx.fillRect(x0, py, barW, 2 * dpr);
        }
      }
    }

    // 2. Glowing Ketten Gold Oscilloscope
    if (mode === "BOTH" || mode === "SCOPE") {
      const cy = padY + ih * 0.5;
      const maxAmp = ih * 0.44;
      const nPts = 180;

      const trace = () => {
        ctx.beginPath();
        if (rms < 0.0012) {
          for (let i = 0; i < nPts; i++) {
            const t = i / (nPts - 1);
            const env = Math.sin(t * Math.PI);
            const w1 = Math.sin(t * TAU * 2 + this.idlePhase);
            const w2 = Math.sin(t * TAU * 4 - this.idlePhase * 0.6) * 0.3;
            const y = cy + (w1 + w2) * 3.5 * dpr * env;
            const x = padX + t * iw;
            if (i === 0) ctx.moveTo(x, y);
            else ctx.lineTo(x, y);
          }
        } else {
          let trig = 0;
          for (let i = 1; i < 512; i++) {
            if (this.scope[i - 1] <= 0 && this.scope[i] > 0) {
              trig = i;
              break;
            }
          }
          const span = Math.min(512, this.scope.length - trig);
          for (let i = 0; i < nPts; i++) {
            const t = i / (nPts - 1);
            const idx = Math.min(this.scope.length - 1, trig + Math.floor(t * Math.max(0, span - 1)));
            const s = Math.max(-1, Math.min(1, this.scope[idx]));
            const x = padX + t * iw;
            const y = cy - s * maxAmp;
            if (i === 0) ctx.moveTo(x, y);
            else ctx.lineTo(x, y);
          }
        }
      };

      ctx.lineJoin = "round";
      ctx.lineCap = "round";
      ctx.strokeStyle = rms < 0.0012 ? "rgba(212,175,55,0.18)" : "rgba(212,175,55,0.32)";
      ctx.lineWidth = 4.8 * dpr;
      trace();
      ctx.stroke();

      ctx.strokeStyle = rms < 0.0012 ? "rgba(212,175,55,0.72)" : "#fcf6ba";
      ctx.lineWidth = 1.8 * dpr;
      trace();
      ctx.stroke();
    }

    // Mode Badge top-right
    const label = MODE_LABELS[mode];
    const bw = 88 * dpr;
    const bh = 18 * dpr;
    const bx = w - bw - 8 * dpr;
    const by = 7 * dpr;
    ctx.fillStyle = "rgba(23,18,16,0.86)";
    ctx.strokeStyle = "#4a3525";
    ctx.lineWidth = 1 * dpr;
    ctx.beginPath();
    ctx.roundRect(bx, by, bw, bh, 4 * dpr);
    ctx.fill();
    ctx.stroke();

    ctx.fillStyle = "#d4af37";
    ctx.font = `${Math.round(9 * dpr)}px ui-monospace, SFMono-Regular, Consolas, monospace`;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillText(label, bx + bw * 0.5, by + bh * 0.5 + 0.5 * dpr);
  }
}
