# KettenRack

Rust **VST3/CLAP** instrument & multi-FX plugin **plus** a 1-to-1 **WebAssembly + AudioWorklet + Web MIDI** browser studio, sharing the exact same pure-Rust DSP engine (`crates/ketten-dsp`).

Styled after [ketten.nl](https://www.ketten.nl) (Obsidian & Gold).

## Features
- **28 built-in open-source Rust DSP instruments** across 7 categories (`Keys & Organ`, `Synths & Leads`, `Bass, Pluck & Orkest`, `Doom Metal`, `Hardstyle & Drums`, `SoundFont`, `Sampler & Audio In`).
- **SoundFont (`.sf2`) playback** via `rustysynth` (bundled `TimGM6mb.sf2` with 136 presets, including GM Drums Bank 128).
- **Valeton GP-5 `.wav` IR Convolver** (partitioned FFT overlap-save, 13 bundled cabinet/room IRs + custom `.wav` upload).
- **14 Klank + 2 Volume Instrument Shaper (`2×8` bank)** — Attack swell, TPT SVF Filter & Resonance, Bass/Air shelf EQ, Vibrato, Tremolo, shared LFO Rate, Stereo Width, Sub-Octave layer, Lo-Fi crush, Instrument Volume & Master Gain.
- **5 Gold FX Cards** — `DRIVE`, `GP-5 IR`, `CHORUS`, `DELAY`, `REVERB`.
- **Voice Sampler** — record directly from microphone (Windows WASAPI or browser mic), auto root-pitch detection, chromatic keyboard transposition.
- **Controller Support**:
  - **VST3/CLAP**: Komplete Kontrol A49 direct USB HID + NIHIA OLED, 4D push-encoder FX Navigator, right-click Learn, Loop Station.
  - **Web**: Plug & play **Web MIDI API** (works on Chromebook / ChromeOS over HTTPS), **Akai MPK Mini MK3** default `CC70–CC77` mapping + non-destructive RAM SysEx `"KETTEN"` OLED naming, right-click MIDI Learn, toggleable 25-key piano (`C3–C5`), offline PWA.
- **Live Visualizer** — Ketten Gold trigger-locked oscilloscope + 32-band logarithmic FFT spectrum (`SCOPE + FFT`).

## Workspace Structure
- `crates/ketten-dsp/` — Shared pure-Rust DSP library (`convolver`, `doom`, `effects`, `hardkick`, `piano`, `sampler`, `sf2`, `shaper`, `versatile`).
- `crates/ketten-wasm/` — Zero-glue C-ABI WebAssembly AudioWorklet wrapper.
- `src/` — `nih-plug` + `egui` VST3/CLAP plugin with Komplete Kontrol A49 integration.
- `web/` — Self-contained static Web MIDI + AudioWorklet + PWA frontend (compiled `ketten_wasm.wasm` + `assets/`).

## Build Locally (Windows PowerShell)
- **VST3/CLAP plugin:** `.\build.ps1`
- **WebAssembly + static web assets:** `.\build-web.ps1` (requires `rustup target add wasm32-unknown-unknown`)
- **Local web server:** `.\serve-web.ps1` → `http://localhost:8080`
- **Run all tests:** `cargo test --workspace`
