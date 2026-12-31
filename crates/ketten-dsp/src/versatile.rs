use std::f32::consts::{PI, TAU};

pub const MAX_VERSATILE_VOICES: usize = 16;
const KS_BUF_LEN: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VersatileKind {
    RhodesEp,
    FmKeys,
    HammondOrgan,
    Harpsichord,
    AnalogPoly,
    Acid303,
    SupersawLead,
    AmbientPad,
    Chiptune8Bit,
    Sub808Bass,
    HarpPluck,
    Marimba,
    BrassEnsemble,
    ChoirPad,
    Flute,
}

#[derive(Clone)]
struct VersatileVoice {
    active: bool,
    kind: VersatileKind,
    note: u8,
    velocity: f32,
    held_by_key: bool,
    held_by_sustain: bool,
    releasing: bool,
    age: u64,
    t: f32,
    base_freq: f32,
    pan_l: f32,
    pan_r: f32,
    phases: [f32; 9],
    env: f32,
    mod_env: f32,
    lp1: f32,
    lp2: f32,
    bp1_low: f32,
    bp1_band: f32,
    bp2_low: f32,
    bp2_band: f32,
    ks_buf: Vec<f32>,
    ks_pos: usize,
    ks_lp: f32,
    rng: u32,
}

impl Default for VersatileVoice {
    fn default() -> Self {
        Self {
            active: false,
            kind: VersatileKind::RhodesEp,
            note: 60,
            velocity: 0.0,
            held_by_key: false,
            held_by_sustain: false,
            releasing: false,
            age: 0,
            t: 0.0,
            base_freq: 261.63,
            pan_l: 0.707,
            pan_r: 0.707,
            phases: [0.0; 9],
            env: 0.0,
            mod_env: 0.0,
            lp1: 0.0,
            lp2: 0.0,
            bp1_low: 0.0,
            bp1_band: 0.0,
            bp2_low: 0.0,
            bp2_band: 0.0,
            ks_buf: vec![0.0; KS_BUF_LEN],
            ks_pos: 0,
            ks_lp: 0.0,
            rng: 0xC0FF_EE11,
        }
    }
}

impl VersatileVoice {
    #[inline]
    fn next_noise(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

#[inline]
fn poly_saw(phase: f32) -> f32 {
    phase * 2.0 - 1.0
}

#[inline]
fn tri_wave(phase: f32) -> f32 {
    let t = phase * 4.0;
    if t < 1.0 {
        t
    } else if t < 3.0 {
        2.0 - t
    } else {
        t - 4.0
    }
}

#[inline]
fn pulse_wave(phase: f32, duty: f32) -> f32 {
    if phase < duty {
        1.0
    } else {
        -1.0
    }
}

#[inline]
fn midi_to_hz(note: u8) -> f32 {
    440.0 * 2.0_f32.powf((note as f32 - 69.0) / 12.0)
}

/// 15-instrument open-source Rust DSP synthesizer (zero allocations in `process_sample`).
pub struct VersatileSynth {
    sample_rate: f32,
    voices: Vec<VersatileVoice>,
    sustain: bool,
    pitch_bend_semitones: f32,
    mod_wheel: f32,
    age_counter: u64,
    lfo_phase: f32,
}

impl VersatileSynth {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8000.0),
            voices: (0..MAX_VERSATILE_VOICES)
                .map(|_| VersatileVoice::default())
                .collect(),
            sustain: false,
            pitch_bend_semitones: 0.0,
            mod_wheel: 0.0,
            age_counter: 0,
            lfo_phase: 0.0,
        }
    }

    pub fn set_sample_rate(&mut self, sr: f32) {
        self.sample_rate = sr.max(8000.0);
    }

    pub fn reset(&mut self) {
        for v in &mut self.voices {
            v.active = false;
            v.held_by_key = false;
            v.held_by_sustain = false;
            v.releasing = false;
            v.env = 0.0;
            v.mod_env = 0.0;
            v.lp1 = 0.0;
            v.lp2 = 0.0;
            v.bp1_low = 0.0;
            v.bp1_band = 0.0;
            v.bp2_low = 0.0;
            v.bp2_band = 0.0;
            v.ks_buf.fill(0.0);
        }
        self.sustain = false;
        self.pitch_bend_semitones = 0.0;
        self.mod_wheel = 0.0;
        self.lfo_phase = 0.0;
    }

    pub fn all_notes_off(&mut self) {
        self.sustain = false;
        for v in &mut self.voices {
            if v.active {
                v.held_by_key = false;
                v.held_by_sustain = false;
                v.releasing = true;
            }
        }
    }

    pub fn set_sustain(&mut self, on: bool) {
        self.sustain = on;
        if !on {
            for v in &mut self.voices {
                if v.active && v.held_by_sustain {
                    v.held_by_sustain = false;
                    if !v.held_by_key {
                        v.releasing = true;
                    }
                }
            }
        }
    }

    pub fn set_pitch_bend(&mut self, normalized_minus1_to_1: f32) {
        self.pitch_bend_semitones = normalized_minus1_to_1.clamp(-1.0, 1.0) * 2.0;
    }

    pub fn set_mod_wheel(&mut self, value: f32) {
        self.mod_wheel = value.clamp(0.0, 1.0);
    }

    pub fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    pub fn note_on(&mut self, kind: VersatileKind, note: u8, velocity: f32) {
        let vel = velocity.clamp(0.0, 1.0);
        if vel <= 0.0001 {
            self.note_off(note);
            return;
        }

        let idx = self
            .voices
            .iter()
            .position(|v| !v.active)
            .unwrap_or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, v)| v.age)
                    .map(|(i, _)| i)
                    .unwrap_or(0)
            });

        self.age_counter = self.age_counter.wrapping_add(1);
        let freq = midi_to_hz(note);
        let pan = ((note as f32 - 60.0) / 36.0).clamp(-0.65, 0.65) * 0.5;
        let pan_angle = (pan + 1.0) * 0.25 * PI;

        let sr = self.sample_rate;
        let v = &mut self.voices[idx];
        v.active = true;
        v.kind = kind;
        v.note = note;
        v.velocity = vel;
        v.held_by_key = true;
        v.held_by_sustain = false;
        v.releasing = false;
        v.age = self.age_counter;
        v.t = 0.0;
        v.base_freq = freq;
        v.pan_l = pan_angle.cos();
        v.pan_r = pan_angle.sin();
        v.phases = [0.0; 9];
        v.env = match kind {
            VersatileKind::AmbientPad | VersatileKind::ChoirPad => 0.0,
            VersatileKind::BrassEnsemble => 0.05,
            VersatileKind::Flute => 0.02,
            _ => 1.0,
        };
        v.mod_env = 1.0;
        v.lp1 = 0.0;
        v.lp2 = 0.0;
        v.bp1_low = 0.0;
        v.bp1_band = 0.0;
        v.bp2_low = 0.0;
        v.bp2_band = 0.0;
        v.rng = 0x9E37_79B9 ^ (note as u32).wrapping_mul(0x85EB_CA6B) ^ (self.age_counter as u32);

        if kind == VersatileKind::HarpPluck {
            let period = (sr / freq.max(32.0)).round().clamp(8.0, (KS_BUF_LEN - 2) as f32) as usize;
            v.ks_buf.fill(0.0);
            v.ks_pos = 0;
            v.ks_lp = 0.0;
            let mut prev = 0.0_f32;
            for i in 0..period {
                // Soft plucked triangular+filtered noise excitation
                let tri = 1.0 - (2.0 * (i as f32 / period as f32) - 1.0).abs();
                let n = v.next_noise() * 0.55;
                let s = (tri * 0.45 + n) * vel;
                prev = prev * 0.35 + s * 0.65;
                v.ks_buf[i] = prev;
            }
        }
    }

    pub fn note_off(&mut self, note: u8) {
        for v in &mut self.voices {
            if v.active && v.note == note && v.held_by_key {
                v.held_by_key = false;
                if self.sustain {
                    v.held_by_sustain = true;
                } else {
                    v.releasing = true;
                }
            }
        }
    }

    #[inline]
    pub fn process_sample(
        &mut self,
        brightness: f32,
        character: f32,
        release_secs: f32,
        level: f32,
    ) -> (f32, f32) {
        let sr = self.sample_rate;
        let dt = 1.0 / sr;
        let bright = brightness.clamp(0.0, 1.0);
        let char_amt = character.clamp(0.0, 1.0);
        let rel = release_secs.clamp(0.05, 4.0);
        let bend_mult = 2.0_f32.powf(self.pitch_bend_semitones / 12.0);
        let mod_w = self.mod_wheel;

        self.lfo_phase = (self.lfo_phase + (0.35 + mod_w * 4.5) * dt) % 1.0;
        let lfo = (self.lfo_phase * TAU).sin();

        let mut out_l = 0.0_f32;
        let mut out_r = 0.0_f32;

        for v in &mut self.voices {
            if !v.active {
                continue;
            }

            let t = v.t;
            let vib = 1.0 + lfo * (mod_w * 0.012);
            let f = (v.base_freq * bend_mult * vib).clamp(20.0, sr * 0.44);

            // Per-instrument envelope progression
            match v.kind {
                VersatileKind::AmbientPad | VersatileKind::ChoirPad => {
                    if v.releasing {
                        v.env *= (-dt / (rel * 0.95).max(0.18)).exp();
                    } else {
                        let atk = 0.32 + (1.0 - char_amt) * 0.45;
                        v.env = (v.env + dt / atk).min(1.0);
                    }
                }
                VersatileKind::BrassEnsemble => {
                    if v.releasing {
                        v.env *= (-dt / (rel * 0.55).max(0.08)).exp();
                    } else {
                        let atk = 0.065 + (1.0 - char_amt) * 0.14;
                        v.env = (v.env + dt / atk).min(1.0);
                    }
                }
                VersatileKind::Flute => {
                    if v.releasing {
                        v.env *= (-dt / (rel * 0.45).max(0.06)).exp();
                    } else {
                        v.env = (v.env + dt / 0.055).min(1.0);
                    }
                }
                VersatileKind::RhodesEp => {
                    let decay = if v.releasing {
                        (rel * 0.42).max(0.06)
                    } else {
                        2.1 + rel * 0.8
                    };
                    v.env *= (-dt / decay).exp();
                }
                VersatileKind::FmKeys => {
                    let decay = if v.releasing {
                        (rel * 0.38).max(0.05)
                    } else {
                        1.8 + rel * 0.7
                    };
                    v.env *= (-dt / decay).exp();
                }
                VersatileKind::Harpsichord => {
                    let decay = if v.releasing {
                        (rel * 0.25).max(0.04)
                    } else {
                        0.72 + rel * 0.35
                    };
                    v.env *= (-dt / decay).exp();
                }
                VersatileKind::Marimba => {
                    let decay = if v.releasing {
                        (rel * 0.3).max(0.04)
                    } else {
                        0.38 + rel * 0.28
                    };
                    v.env *= (-dt / decay).exp();
                }
                VersatileKind::Sub808Bass => {
                    let decay = if v.releasing {
                        (rel * 0.3).max(0.04)
                    } else {
                        0.95 + rel * 0.65
                    };
                    v.env *= (-dt / decay).exp();
                }
                VersatileKind::HarpPluck => {
                    let decay = if v.releasing {
                        (rel * 0.4).max(0.05)
                    } else {
                        2.4 + rel
                    };
                    v.env *= (-dt / decay).exp();
                }
                VersatileKind::HammondOrgan
                | VersatileKind::AnalogPoly
                | VersatileKind::Acid303
                | VersatileKind::SupersawLead
                | VersatileKind::Chiptune8Bit => {
                    if v.releasing {
                        v.env *= (-dt / (rel * 0.4).max(0.04)).exp();
                    }
                }
            }
            v.mod_env *= (-dt / (0.14 + rel * 0.22)).exp();

            let (sl, sr_s) = match v.kind {
                VersatileKind::RhodesEp => {
                    v.phases[0] = (v.phases[0] + f * dt) % 1.0;
                    v.phases[1] = (v.phases[1] + (f * 2.0).min(sr * 0.44) * dt) % 1.0;
                    v.phases[2] = (v.phases[2] + (f * 7.0).min(sr * 0.44) * dt) % 1.0;
                    v.phases[3] = (v.phases[3] + (3.6 + char_amt * 2.4) * dt) % 1.0;

                    let fundamental = (v.phases[0] * TAU).sin();
                    let overtone = (v.phases[1] * TAU).sin() * 0.24 * v.mod_env;
                    let tine = (v.phases[2] * TAU).sin() * (0.12 + bright * 0.32) * (-t / 0.095).exp();
                    let trem = 0.5 * (v.phases[3] * TAU).sin() * char_amt * 0.42;
                    let bark = (fundamental * (1.0 + char_amt * 0.9) + overtone + tine).tanh();
                    (bark * (1.0 + trem) * 0.85, bark * (1.0 - trem) * 0.85)
                }

                VersatileKind::FmKeys => {
                    // Classic 2-op DX7 electric piano (mod ratio 14 for bell, 1 for warmth)
                    let m_ratio = if bright > 0.55 { 14.0 } else { 7.0 };
                    v.phases[0] = (v.phases[0] + f * dt) % 1.0;
                    v.phases[1] = (v.phases[1] + (f * m_ratio).min(sr * 0.44) * dt) % 1.0;
                    v.phases[2] = (v.phases[2] + (f * 2.0).min(sr * 0.44) * dt) % 1.0;

                    let idx_bell = (0.4 + bright * 2.8) * (-t / 0.14).exp() * v.velocity;
                    let idx_body = (0.5 + char_amt * 1.9) * v.mod_env;
                    let m1 = (v.phases[1] * TAU).sin() * idx_bell;
                    let m2 = (v.phases[2] * TAU).sin() * idx_body;
                    let car = (v.phases[0] * TAU + m1 + m2).sin();
                    let sub = (v.phases[0] * TAU).sin() * 0.35;
                    let s = (car * 0.78 + sub * 0.35).tanh();
                    (s * 0.88, s * 0.88)
                }

                VersatileKind::HammondOrgan => {
                    // Classic 9-drawbar B3 tonewheel organ + gentle rotary spread
                    const DRAW_RATIOS: [f32; 9] = [0.5, 1.5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0];
                    let base_w: [f32; 9] = [
                        0.72, 0.38, 0.85, 0.52, 0.34, 0.28 + bright * 0.25,
                        0.16 + bright * 0.22, 0.12 + bright * 0.24, 0.10 + bright * 0.30,
                    ];
                    let mut sum = 0.0_f32;
                    for (i, (&rat, &wt)) in DRAW_RATIOS.iter().zip(base_w.iter()).enumerate() {
                        let fh = (f * rat).min(sr * 0.44);
                        v.phases[i] = (v.phases[i] + fh * dt) % 1.0;
                        sum += (v.phases[i] * TAU).sin() * wt;
                    }
                    let key_click = v.next_noise() * (-t / 0.0045).exp() * (0.18 + char_amt * 0.28);
                    let rot_l = 1.0 + (self.lfo_phase * TAU).sin() * char_amt * 0.22;
                    let rot_r = 1.0 + (self.lfo_phase * TAU + 1.8).sin() * char_amt * 0.22;
                    let out = ((sum * 0.32 + key_click) * (1.0 + char_amt * 0.9)).tanh();
                    (out * rot_l, out * rot_r)
                }

                VersatileKind::Harpsichord => {
                    // Bright baroque plucked double-string (8' + 4' octave)
                    v.phases[0] = (v.phases[0] + f * dt) % 1.0;
                    v.phases[1] = (v.phases[1] + (f * 2.0).min(sr * 0.44) * dt) % 1.0;
                    let s1 = pulse_wave(v.phases[0], 0.16 + char_amt * 0.14);
                    let s2 = poly_saw(v.phases[1]) * 0.45;
                    let pluck = v.next_noise() * (-t / 0.006).exp() * 0.22;
                    let raw = (s1 * 0.65 + s2 + pluck) * 0.65;
                    let cut = (1800.0 + bright * 8500.0).min(sr * 0.42);
                    let a = 1.0 - (-TAU * cut / sr).exp();
                    v.lp1 += a * (raw - v.lp1);
                    (v.lp1 * 0.85, v.lp1 * 0.85)
                }

                VersatileKind::AnalogPoly => {
                    let det = 0.0045 + char_amt * 0.014;
                    v.phases[0] = (v.phases[0] + f * (1.0 - det) * dt) % 1.0;
                    v.phases[1] = (v.phases[1] + f * (1.0 + det) * dt) % 1.0;
                    v.phases[2] = (v.phases[2] + (f * 0.5).max(20.0) * dt) % 1.0;

                    let l = poly_saw(v.phases[0]) * 0.55 + pulse_wave(v.phases[2], 0.5) * 0.30;
                    let r = poly_saw(v.phases[1]) * 0.55 + pulse_wave(v.phases[2], 0.5) * 0.30;
                    let cut = (260.0 + (bright * 4800.0 + 3800.0 * v.mod_env * v.velocity))
                        .min(sr * 0.42);
                    let f_svf = (2.0 * (PI * cut / sr).sin()).min(0.72);
                    let q = 0.45 + (1.0 - char_amt) * 0.35;
                    let hp_l = l - v.bp1_low - q * v.bp1_band;
                    v.bp1_band += f_svf * hp_l;
                    v.bp1_low += f_svf * v.bp1_band;
                    let hp_r = r - v.bp2_low - q * v.bp2_band;
                    v.bp2_band += f_svf * hp_r;
                    v.bp2_low += f_svf * v.bp2_band;
                    (v.bp1_low.tanh() * 0.78, v.bp2_low.tanh() * 0.78)
                }

                VersatileKind::Acid303 => {
                    // TB-303 squelchy resonant filter + saw/square morph + drive
                    v.phases[0] = (v.phases[0] + f * dt) % 1.0;
                    let saw = poly_saw(v.phases[0]);
                    let sq = pulse_wave(v.phases[0], 0.5);
                    let osc = saw * (1.0 - char_amt * 0.55) + sq * (char_amt * 0.55);

                    let env_cut = (-t / (0.09 + bright * 0.24)).exp();
                    let cut = (140.0 + bright * 1400.0 + env_cut * (2200.0 + v.velocity * 3200.0))
                        .min(sr * 0.42);
                    let f_svf = (2.0 * (PI * cut / sr).sin()).min(0.74);
                    let q = (0.34 - char_amt * 0.18).max(0.14);
                    let hp = osc - v.bp1_low - q * v.bp1_band;
                    v.bp1_band += f_svf * hp;
                    v.bp1_low += f_svf * v.bp1_band;
                    let driven = ((v.bp1_low * 1.45 + v.bp1_band * 0.35) * (1.4 + char_amt * 2.6)).tanh();
                    (driven * 0.85, driven * 0.85)
                }

                VersatileKind::SupersawLead => {
                    const DETUNES: [f32; 7] = [-0.032, -0.019, -0.008, 0.0, 0.008, 0.019, 0.032];
                    let spread = 0.35 + char_amt * 1.1;
                    let mut sum_l = 0.0_f32;
                    let mut sum_r = 0.0_f32;
                    for (i, &d) in DETUNES.iter().enumerate() {
                        let fh = (f * (1.0 + d * spread)).min(sr * 0.44);
                        v.phases[i] = (v.phases[i] + fh * dt) % 1.0;
                        let s = poly_saw(v.phases[i]);
                        let w = if i == 3 { 0.30 } else { 0.18 };
                        let p = (i as f32 / 6.0) * 0.85 + 0.075;
                        sum_l += s * w * (1.0 - p);
                        sum_r += s * w * p;
                    }
                    let cut = (650.0 + bright * 9500.0).min(sr * 0.42);
                    let a = 1.0 - (-TAU * cut / sr).exp();
                    v.lp1 += a * (sum_l - v.lp1);
                    v.lp2 += a * (sum_r - v.lp2);
                    ((v.lp1 * 1.4).tanh() * 0.88, (v.lp2 * 1.4).tanh() * 0.88)
                }

                VersatileKind::AmbientPad => {
                    const DET: [f32; 4] = [-0.008, -0.0025, 0.003, 0.0095];
                    let mut sl_acc = 0.0_f32;
                    let mut sr_acc = 0.0_f32;
                    for (i, &d) in DET.iter().enumerate() {
                        let fh = (f * (1.0 + d * (0.6 + char_amt))).min(sr * 0.44);
                        v.phases[i] = (v.phases[i] + fh * dt) % 1.0;
                        let s = poly_saw(v.phases[i]) * 0.65 + tri_wave(v.phases[i]) * 0.35;
                        if i % 2 == 0 {
                            sl_acc += s * 0.42;
                            sr_acc += s * 0.18;
                        } else {
                            sl_acc += s * 0.18;
                            sr_acc += s * 0.42;
                        }
                    }
                    let cut = (280.0 + bright * 2800.0 + (lfo * 0.5 + 0.5) * 900.0).min(sr * 0.40);
                    let a = 1.0 - (-TAU * cut / sr).exp();
                    v.lp1 += a * (sl_acc - v.lp1);
                    v.lp2 += a * (sr_acc - v.lp2);
                    (v.lp1 * 0.72, v.lp2 * 0.72)
                }

                VersatileKind::Chiptune8Bit => {
                    let duty = if char_amt < 0.33 {
                        0.125
                    } else if char_amt < 0.66 {
                        0.25
                    } else {
                        0.50
                    };
                    v.phases[0] = (v.phases[0] + f * dt) % 1.0;
                    v.phases[1] = (v.phases[1] + (f * 0.5).max(20.0) * dt) % 1.0;
                    let p = pulse_wave(v.phases[0], duty) * 0.58;
                    let tri = tri_wave(v.phases[1]) * 0.42;
                    let raw = p + tri;
                    let cut = (1200.0 + bright * 11_000.0).min(sr * 0.44);
                    let a = 1.0 - (-TAU * cut / sr).exp();
                    v.lp1 += a * (raw - v.lp1);
                    (v.lp1 * 0.68, v.lp1 * 0.68)
                }

                VersatileKind::Sub808Bass => {
                    let punch_f = f * (1.0 + (2.2 + char_amt * 2.5) * (-t / 0.018).exp());
                    v.phases[0] = (v.phases[0] + punch_f.min(sr * 0.42) * dt) % 1.0;
                    let sine = (v.phases[0] * TAU).sin();
                    let sat = (sine * (1.2 + char_amt * 3.8 + bright * 1.4)).tanh();
                    let click = v.next_noise() * (-t / 0.004).exp() * 0.14 * bright;
                    let cut = (260.0 + bright * 2800.0).min(sr * 0.42);
                    let a = 1.0 - (-TAU * cut / sr).exp();
                    v.lp1 += a * ((sat + click) - v.lp1);
                    (v.lp1 * 0.96, v.lp1 * 0.96)
                }

                VersatileKind::HarpPluck => {
                    let period = (sr / f.max(32.0)).round().clamp(8.0, (KS_BUF_LEN - 2) as f32) as usize;
                    let next_pos = (v.ks_pos + 1) % period;
                    let cur = v.ks_buf[v.ks_pos];
                    let nxt = v.ks_buf[next_pos];
                    let avg = 0.5 * (cur + nxt);
                    let damp = 0.992 + bright * 0.0068;
                    let tone_a = 0.25 + bright * 0.68;
                    v.ks_lp = v.ks_lp * (1.0 - tone_a) + avg * tone_a;
                    v.ks_buf[v.ks_pos] = v.ks_lp * damp;
                    v.ks_pos = next_pos;
                    (cur * 0.95, cur * 0.95)
                }

                VersatileKind::Marimba => {
                    v.phases[0] = (v.phases[0] + f * dt) % 1.0;
                    v.phases[1] = (v.phases[1] + (f * 3.98).min(sr * 0.44) * dt) % 1.0;
                    v.phases[2] = (v.phases[2] + (f * 9.2).min(sr * 0.44) * dt) % 1.0;
                    let body = (v.phases[0] * TAU).sin();
                    let bar4 = (v.phases[1] * TAU).sin() * (0.28 + bright * 0.28) * (-t / 0.055).exp();
                    let click = (v.phases[2] * TAU).sin() * (0.12 + char_amt * 0.22) * (-t / 0.012).exp();
                    let s = (body * 0.85 + bar4 + click).tanh();
                    (s * 0.90, s * 0.90)
                }

                VersatileKind::BrassEnsemble => {
                    const BR_DET: [f32; 4] = [-0.011, -0.003, 0.0035, 0.012];
                    let mut sum_l = 0.0_f32;
                    let mut sum_r = 0.0_f32;
                    for (i, &d) in BR_DET.iter().enumerate() {
                        let fh = (f * (1.0 + d * (0.7 + char_amt * 0.7))).min(sr * 0.44);
                        v.phases[i] = (v.phases[i] + fh * dt) % 1.0;
                        let s = poly_saw(v.phases[i]);
                        if i < 2 {
                            sum_l += s * 0.34;
                            sum_r += s * 0.16;
                        } else {
                            sum_l += s * 0.16;
                            sum_r += s * 0.34;
                        }
                    }
                    let swell = (t / (0.10 + (1.0 - char_amt) * 0.15)).min(1.0);
                    let cut = (260.0 + bright * 1800.0 + swell * (1400.0 + bright * 3400.0))
                        .min(sr * 0.42);
                    let a = 1.0 - (-TAU * cut / sr).exp();
                    v.lp1 += a * (sum_l - v.lp1);
                    v.lp2 += a * (sum_r - v.lp2);
                    ((v.lp1 * 1.25).tanh() * 0.82, (v.lp2 * 1.25).tanh() * 0.82)
                }

                VersatileKind::ChoirPad => {
                    v.phases[0] = (v.phases[0] + f * 0.996 * dt) % 1.0;
                    v.phases[1] = (v.phases[1] + f * 1.004 * dt) % 1.0;
                    let src = (poly_saw(v.phases[0]) + poly_saw(v.phases[1])) * 0.45
                        + v.next_noise() * 0.035;

                    // Morph smoothly from "Ooh" (low brightness) to "Aah" (high brightness)
                    let f1_hz = 320.0 + bright * 460.0;
                    let f2_hz = 740.0 + bright * 520.0;
                    let svf1 = (2.0 * (PI * f1_hz / sr).sin()).min(0.65);
                    let svf2 = (2.0 * (PI * f2_hz / sr).sin()).min(0.65);

                    let hp1 = src - v.bp1_low - 0.16 * v.bp1_band;
                    v.bp1_band += svf1 * hp1;
                    v.bp1_low += svf1 * v.bp1_band;

                    let hp2 = src - v.bp2_low - 0.19 * v.bp2_band;
                    v.bp2_band += svf2 * hp2;
                    v.bp2_low += svf2 * v.bp2_band;

                    let vow = (v.bp1_band * 0.72 + v.bp2_band * 0.56).tanh();
                    (vow * 0.92, vow * 0.92)
                }

                VersatileKind::Flute => {
                    // Warm breathy flute with delayed soft vibrato
                    let vib_env = ((t - 0.18).max(0.0) / 0.35).min(1.0);
                    let fl_vib = 1.0 + (t * TAU * 5.2).sin() * 0.0065 * vib_env * (0.4 + char_amt);
                    let fh = (f * fl_vib).min(sr * 0.44);
                    v.phases[0] = (v.phases[0] + fh * dt) % 1.0;
                    v.phases[1] = (v.phases[1] + (fh * 2.0).min(sr * 0.44) * dt) % 1.0;

                    let body = (v.phases[0] * TAU).sin() * 0.85 + (v.phases[1] * TAU).sin() * 0.18;
                    let breath = v.next_noise()
                        * ((0.06 + char_amt * 0.14) + 0.32 * (-t / 0.045).exp());
                    let cut = (fh * (2.2 + bright * 4.0)).min(sr * 0.42);
                    let a = 1.0 - (-TAU * cut / sr).exp();
                    v.lp1 += a * ((body + breath) - v.lp1);
                    (v.lp1 * 0.86, v.lp1 * 0.86)
                }
            };

            let amp = v.env * v.velocity * 0.65;
            out_l += sl * amp * v.pan_l;
            out_r += sr_s * amp * v.pan_r;

            v.t += dt;
            if v.env < 0.0005 && (v.releasing || t > 0.25) {
                v.active = false;
            }
        }

        (
            (out_l * level).clamp(-2.5, 2.5),
            (out_r * level).clamp(-2.5, 2.5),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_KINDS: &[VersatileKind] = &[
        VersatileKind::RhodesEp,
        VersatileKind::FmKeys,
        VersatileKind::HammondOrgan,
        VersatileKind::Harpsichord,
        VersatileKind::AnalogPoly,
        VersatileKind::Acid303,
        VersatileKind::SupersawLead,
        VersatileKind::AmbientPad,
        VersatileKind::Chiptune8Bit,
        VersatileKind::Sub808Bass,
        VersatileKind::HarpPluck,
        VersatileKind::Marimba,
        VersatileKind::BrassEnsemble,
        VersatileKind::ChoirPad,
        VersatileKind::Flute,
    ];

    #[test]
    fn all_versatile_instruments_produce_finite_audible_output_and_decay() {
        let sr = 48_000.0;
        for &kind in ALL_KINDS {
            let mut synth = VersatileSynth::new(sr);
            let note = if matches!(kind, VersatileKind::Sub808Bass | VersatileKind::Acid303) {
                36
            } else {
                60
            };
            synth.note_on(kind, note, 0.88);
            let mut peak = 0.0_f32;
            for _ in 0..24_000 {
                let (l, r) = synth.process_sample(0.65, 0.55, 0.22, 0.85);
                assert!(l.is_finite() && r.is_finite(), "{kind:?} produced NaN/Inf");
                peak = peak.max(l.abs()).max(r.abs());
            }
            assert!(peak > 0.04, "{kind:?} too quiet: peak={peak}");

            synth.note_off(note);
            for _ in 0..120_000 {
                synth.process_sample(0.65, 0.55, 0.22, 0.85);
            }
            assert_eq!(synth.active_voice_count(), 0, "{kind:?} voice stuck after note_off");
        }
    }
}
