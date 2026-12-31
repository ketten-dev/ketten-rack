use std::f32::consts::{PI, TAU};

pub const MAX_DOOM_VOICES: usize = 16;
const KS_BUF_LEN: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoomInstrumentKind {
    Organ,
    FuzzBass,
    Guitar,
    Bell,
    Strings,
}

#[derive(Clone)]
struct DoomVoice {
    active: bool,
    kind: DoomInstrumentKind,
    note: u8,
    velocity: f32,
    held_by_key: bool,
    held_by_sustain: bool,
    releasing: bool,
    age: u64,
    base_freq: f32,
    pan_l: f32,
    pan_r: f32,
    // Oscillator phases (shared across organ/bass/bell/strings)
    phases: [f32; 8],
    partial_envs: [f32; 8],
    env: f32,
    attack_env: f32,
    transient_env: f32,
    // Filter states
    lp1: f32,
    lp2: f32,
    bp_state: f32,
    bp_low: f32,
    hp_prev: f32,
    hp_state: f32,
    // Karplus-Strong delay buffers for Doom Guitar (+ power fifth string)
    ks_buf: Vec<f32>,
    ks_pos: usize,
    ks_lp: f32,
    ks5_buf: Vec<f32>,
    ks5_pos: usize,
    ks5_lp: f32,
    rng: u32,
}

impl Default for DoomVoice {
    fn default() -> Self {
        Self {
            active: false,
            kind: DoomInstrumentKind::Organ,
            note: 38,
            velocity: 0.0,
            held_by_key: false,
            held_by_sustain: false,
            releasing: false,
            age: 0,
            base_freq: 73.42,
            pan_l: 0.707,
            pan_r: 0.707,
            phases: [0.0; 8],
            partial_envs: [0.0; 8],
            env: 0.0,
            attack_env: 0.0,
            transient_env: 0.0,
            lp1: 0.0,
            lp2: 0.0,
            bp_state: 0.0,
            bp_low: 0.0,
            hp_prev: 0.0,
            hp_state: 0.0,
            ks_buf: vec![0.0; KS_BUF_LEN],
            ks_pos: 0,
            ks_lp: 0.0,
            ks5_buf: vec![0.0; KS_BUF_LEN],
            ks5_pos: 0,
            ks5_lp: 0.0,
            rng: 0xDEAD_BEEF,
        }
    }
}

impl DoomVoice {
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
fn soft_tri(phase: f32) -> f32 {
    let t = phase * 4.0;
    if t < 1.0 {
        t
    } else if t < 3.0 {
        2.0 - t
    } else {
        t - 4.0
    }
}

/// 5-instrument Doom Metal synthesizer engine (zero allocations in `process_sample`).
pub struct DoomSynth {
    sample_rate: f32,
    voices: Vec<DoomVoice>,
    sustain: bool,
    pitch_bend_semitones: f32,
    mod_wheel: f32,
    age_counter: u64,
    lfo_phase: f32,
}

impl DoomSynth {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8000.0),
            voices: (0..MAX_DOOM_VOICES).map(|_| DoomVoice::default()).collect(),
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
            v.ks_buf.fill(0.0);
            v.ks5_buf.fill(0.0);
            v.lp1 = 0.0;
            v.lp2 = 0.0;
            v.bp_state = 0.0;
            v.bp_low = 0.0;
            v.hp_prev = 0.0;
            v.hp_state = 0.0;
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

    pub fn note_on(&mut self, kind: DoomInstrumentKind, note: u8, velocity: f32) {
        let vel = velocity.clamp(0.0, 1.0);
        if vel <= 0.0001 {
            self.note_off(note);
            return;
        }

        self.age_counter += 1;
        let idx = self
            .voices
            .iter()
            .position(|v| v.active && v.note == note && v.kind == kind)
            .or_else(|| self.voices.iter().position(|v| !v.active))
            .unwrap_or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .min_by(|(_, a), (_, b)| {
                        let sa = a.env + if a.releasing { 0.0 } else { 0.6 };
                        let sb = b.env + if b.releasing { 0.0 } else { 0.6 };
                        sa.partial_cmp(&sb)
                            .unwrap_or(std::cmp::Ordering::Equal)
                            .then_with(|| a.age.cmp(&b.age))
                    })
                    .map(|(i, _)| i)
                    .unwrap_or(0)
            });

        let freq = 440.0 * 2.0_f32.powf((note as f32 - 69.0) / 12.0);
        let norm_note = ((note as f32 - 24.0) / 72.0).clamp(0.0, 1.0);
        let pan = match kind {
            DoomInstrumentKind::FuzzBass => 0.0,
            DoomInstrumentKind::Strings => (norm_note - 0.5) * 0.85,
            _ => (norm_note - 0.5) * 0.6,
        };
        let pan_angle = (pan + 1.0) * 0.25 * PI;
        let sr = self.sample_rate;

        let v = &mut self.voices[idx];
        v.active = true;
        v.kind = kind;
        v.note = note;
        v.velocity = vel;
        v.held_by_key = true;
        v.held_by_sustain = self.sustain;
        v.releasing = false;
        v.age = self.age_counter;
        v.base_freq = freq;
        v.pan_l = pan_angle.cos();
        v.pan_r = pan_angle.sin();
        v.phases = [0.0; 8];
        v.partial_envs = [1.0; 8];
        v.env = 1.0;
        v.attack_env = 0.0;
        v.transient_env = 1.0;
        v.lp1 = 0.0;
        v.lp2 = 0.0;
        v.bp_state = 0.0;
        v.bp_low = 0.0;
        v.hp_prev = 0.0;
        v.hp_state = 0.0;
        v.rng = 0x9E37_79B9 ^ (note as u32).wrapping_mul(0x85EB_CA6B) ^ (self.age_counter as u32);

        if kind == DoomInstrumentKind::Guitar {
            // Seed Karplus-Strong delay lines with a warm shaped pick pluck excitation
            let period1 = (sr / freq.max(32.0)).round().clamp(16.0, (KS_BUF_LEN - 4) as f32) as usize;
            let period5 = (sr / (freq * 1.498_307).max(32.0))
                .round()
                .clamp(16.0, (KS_BUF_LEN - 4) as f32) as usize;
            v.ks_buf.fill(0.0);
            v.ks5_buf.fill(0.0);
            let mut prev = 0.0_f32;
            for i in 0..period1 {
                let n = v.next_noise() * 0.75 + (i as f32 / period1 as f32 * TAU).sin() * 0.35;
                prev += 0.45 * (n - prev);
                v.ks_buf[i] = prev * vel;
            }
            let mut prev5 = 0.0_f32;
            for i in 0..period5 {
                let n = v.next_noise() * 0.72 + (i as f32 / period5 as f32 * TAU).sin() * 0.3;
                prev5 += 0.45 * (n - prev5);
                v.ks5_buf[i] = prev5 * vel;
            }
            v.ks_pos = 0;
            v.ks_lp = 0.0;
            v.ks5_pos = 0;
            v.ks5_lp = 0.0;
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
        grit: f32,
        release_seconds: f32,
        level: f32,
    ) -> (f32, f32) {
        let sr = self.sample_rate;
        let bright = brightness.clamp(0.0, 1.0);
        let grit = grit.clamp(0.0, 1.0);
        let rel_s = release_seconds.clamp(0.08, 4.5);

        self.lfo_phase = (self.lfo_phase + 3.6 / sr) % 1.0;
        let lfo = (self.lfo_phase * TAU).sin();
        let vib_semi = lfo * (0.04 + self.mod_wheel * 0.25);
        let bend_mult = 2.0_f32.powf((self.pitch_bend_semitones + vib_semi) / 12.0);

        let mut out_l = 0.0_f32;
        let mut out_r = 0.0_f32;

        for v in &mut self.voices {
            if !v.active {
                continue;
            }

            let base_f = (v.base_freq * bend_mult).clamp(24.0, sr * 0.42);
            let (sig_l, sig_r) = match v.kind {
                DoomInstrumentKind::Organ => {
                    // Cathedral pipe organ drawbars: 16', 8', 4', 2 2/3', 2', 1 1/3'
                    const RATIOS: [f32; 6] = [0.5, 1.0, 2.0, 3.0, 4.0, 6.0];
                    const DETUNES: [f32; 6] = [0.9985, 1.0, 1.0018, 0.9992, 1.0024, 1.0011];
                    let mix = 0.25 + 0.75 * grit;
                    let weights = [0.46, 0.50, 0.34, 0.20 * mix, 0.16 * mix, 0.11 * mix];

                    let mut sum = 0.0_f32;
                    for r_idx in 0..6 {
                        let f = (base_f * RATIOS[r_idx] * DETUNES[r_idx]).min(sr * 0.44);
                        v.phases[r_idx] = (v.phases[r_idx] + f / sr) % 1.0;
                        let s = (v.phases[r_idx] * TAU).sin();
                        // Mild pipe harmonic breath
                        sum += (s + 0.12 * (v.phases[r_idx] * TAU * 2.0).sin()) * weights[r_idx];
                    }
                    // Wind-chest chiff burst on attack
                    if v.transient_env > 0.001 {
                        sum += v.next_noise() * v.transient_env * (0.08 + 0.20 * grit);
                        v.transient_env *= (-1.0 / (0.022 * sr)).exp();
                    }

                    let cut = (420.0 + bright * 4600.0).clamp(200.0, sr * 0.42);
                    let alpha = 1.0 - (-TAU * cut / sr).exp();
                    v.lp1 += alpha * (sum - v.lp1);
                    v.lp2 += alpha * (v.lp1 - v.lp2);

                    let atk = 1.0 / (0.022 * sr).max(1.0);
                    v.attack_env = (v.attack_env + atk).min(1.0);
                    let rel_coeff = (-5.0 / ((rel_s * 1.15).max(0.12) * sr)).exp();
                    if v.releasing {
                        v.env *= rel_coeff;
                    }
                    let amp = v.lp2 * v.attack_env * v.env * (0.45 + 0.55 * v.velocity) * 0.42;
                    (amp * v.pan_l, amp * v.pan_r)
                }

                DoomInstrumentKind::FuzzBass => {
                    // Stoner/drone fuzz bass: sub-octave sine + dual detuned saw/sq + Muff-style scoop fuzz
                    let f_sub = (base_f * 0.5).max(20.0);
                    let f_a = (base_f * 0.996).min(sr * 0.44);
                    let f_b = (base_f * 1.004).min(sr * 0.44);
                    v.phases[0] = (v.phases[0] + f_sub / sr) % 1.0;
                    v.phases[1] = (v.phases[1] + f_a / sr) % 1.0;
                    v.phases[2] = (v.phases[2] + f_b / sr) % 1.0;

                    let sub = (v.phases[0] * TAU).sin() * (0.45 + 0.35 * grit);
                    let saw_a = poly_saw(v.phases[1]);
                    let sq_b = if v.phases[2] < 0.5 { 0.8 } else { -0.8 };
                    let raw = sub + (saw_a + sq_b) * 0.38;

                    // Big Muff / FZ-2 asymmetric fuzz saturation
                    let fuzz_drive = 1.8 + grit * 14.0;
                    let fuzzed = (raw * fuzz_drive + 0.12 * grit).tanh() - (0.12 * grit).tanh();
                    let comp = 1.0 / (1.0 + grit * 0.65);

                    // Subtle mid scoop + resonant low-pass
                    let cut = (180.0 + bright * 2100.0 + v.transient_env * 650.0)
                        .clamp(120.0, sr * 0.40);
                    let alpha = 1.0 - (-TAU * cut / sr).exp();
                    v.lp1 += alpha * (fuzzed * comp - v.lp1);
                    v.lp2 += alpha * (v.lp1 - v.lp2);

                    // Gentle 32 Hz sub cleanup
                    let hp_out = 0.9955 * (v.hp_state + v.lp2 - v.hp_prev);
                    v.hp_prev = v.lp2;
                    v.hp_state = hp_out;

                    v.transient_env *= (-1.0 / (0.12 * sr)).exp();
                    let atk = 1.0 / (0.006 * sr).max(1.0);
                    v.attack_env = (v.attack_env + atk).min(1.0);
                    let rel_coeff = (-5.2 / ((rel_s * 0.85).max(0.08) * sr)).exp();
                    if v.releasing {
                        v.env *= rel_coeff;
                    } else {
                        v.env *= (-1.0 / (4.5 * sr)).exp();
                    }

                    let amp = hp_out * v.attack_env * v.env * (0.4 + 0.6 * v.velocity) * 0.55;
                    (amp, amp)
                }

                DoomInstrumentKind::Guitar => {
                    // Karplus-Strong drop-tuned sludge guitar + optional power-fifth string
                    let period1 = (sr / base_f).round().clamp(16.0, (KS_BUF_LEN - 4) as f32) as usize;
                    let period5 = (sr / (base_f * 1.498_307))
                        .round()
                        .clamp(16.0, (KS_BUF_LEN - 4) as f32) as usize;

                    let p1 = v.ks_pos % period1;
                    let p1_next = (p1 + 1) % period1;
                    let s1 = v.ks_buf[p1];
                    let damp = if v.releasing { 0.92 } else { 0.9945 - (1.0 - bright) * 0.006 };
                    let filt1 = (s1 + v.ks_buf[p1_next]) * 0.5;
                    v.ks_lp += (0.28 + 0.62 * bright) * (filt1 - v.ks_lp);
                    v.ks_buf[p1] = (v.ks_lp * damp).clamp(-1.5, 1.5);
                    v.ks_pos = (p1 + 1) % period1;

                    let p5 = v.ks5_pos % period5;
                    let p5_next = (p5 + 1) % period5;
                    let s5 = v.ks5_buf[p5];
                    let filt5 = (s5 + v.ks5_buf[p5_next]) * 0.5;
                    v.ks5_lp += (0.28 + 0.62 * bright) * (filt5 - v.ks5_lp);
                    v.ks5_buf[p5] = (v.ks5_lp * damp).clamp(-1.5, 1.5);
                    v.ks5_pos = (p5 + 1) % period5;

                    let strings = s1 + s5 * (0.2 + 0.72 * grit);
                    // High-gain sludge amp preamp saturation (feeds cleanly into GP-5 Cab IR)
                    let gain = 2.6 + grit * 13.0;
                    let clipped = (strings * gain + 0.08).tanh() - 0.08_f32.tanh();
                    let cut = (950.0 + bright * 4200.0).clamp(400.0, sr * 0.42);
                    let alpha = 1.0 - (-TAU * cut / sr).exp();
                    v.lp1 += alpha * (clipped - v.lp1);

                    let atk = 1.0 / (0.0025 * sr).max(1.0);
                    v.attack_env = (v.attack_env + atk).min(1.0);
                    let rel_coeff = (-5.5 / ((rel_s * 0.65).max(0.08) * sr)).exp();
                    if v.releasing {
                        v.env *= rel_coeff;
                    } else {
                        v.env *= (-1.0 / (3.4 * sr)).exp();
                    }

                    let amp = v.lp1 * v.attack_env * v.env * (0.45 + 0.55 * v.velocity) * 0.46;
                    (amp * v.pan_l, amp * v.pan_r)
                }

                DoomInstrumentKind::Bell => {
                    // Authentic funeral church bell inharmonic partials (minor-third tierce 1.183!)
                    const BELL_RATIOS: [f32; 8] = [0.5, 1.0, 1.183, 1.506, 2.0, 2.514, 2.99, 4.07];
                    const BELL_WEIGHTS: [f32; 8] = [0.38, 0.55, 0.42, 0.28, 0.24, 0.16, 0.13, 0.10];
                    const BELL_DECAYS: [f32; 8] = [5.2, 4.0, 3.3, 2.5, 1.9, 1.4, 1.1, 0.75];

                    let tail_scale = (0.4 + rel_s * 0.95).clamp(0.4, 5.0);
                    let mut sum = 0.0_f32;
                    for p in 0..8 {
                        let f = (base_f * BELL_RATIOS[p]).min(sr * 0.45);
                        v.phases[p] = (v.phases[p] + f / sr) % 1.0;
                        let bright_tilt = if p <= 1 { 1.0 } else { 0.25 + 0.85 * bright };
                        sum += (v.phases[p] * TAU).sin()
                            * BELL_WEIGHTS[p]
                            * v.partial_envs[p]
                            * bright_tilt;
                        let dec_time = (BELL_DECAYS[p] * tail_scale).max(0.15);
                        v.partial_envs[p] *= (-1.0 / (dec_time * sr)).exp();
                    }

                    // Metallic iron clapper strike transient
                    if v.transient_env > 0.001 {
                        let n = v.next_noise();
                        sum += n * v.transient_env * (0.14 + 0.36 * grit) * (0.5 + 0.5 * bright);
                        v.transient_env *= (-1.0 / (0.011 * sr)).exp();
                    }

                    let atk = 1.0 / (0.0015 * sr).max(1.0);
                    v.attack_env = (v.attack_env + atk).min(1.0);
                    if v.releasing {
                        v.env *= (-3.8 / ((rel_s * 1.45).max(0.25) * sr)).exp();
                    } else {
                        v.env = v.partial_envs[0].max(v.partial_envs[1]);
                    }
                    let amp = (sum * 0.52).tanh() * v.attack_env * v.velocity * 0.55;
                    let spread_l = v.pan_l * (0.88 + 0.12 * lfo);
                    let spread_r = v.pan_r * (0.88 - 0.12 * lfo);
                    (amp * spread_l, amp * spread_r)
                }

                DoomInstrumentKind::Strings => {
                    // Dark Mellotron / funeral cello & choir pad
                    let det = [0.9935, 1.0, 1.0068];
                    let mut raw_l = 0.0_f32;
                    let mut raw_r = 0.0_f32;
                    for d_idx in 0..3 {
                        let f = (base_f * det[d_idx]).min(sr * 0.44);
                        v.phases[d_idx] = (v.phases[d_idx] + f / sr) % 1.0;
                        let osc = poly_saw(v.phases[d_idx]) * 0.65 + soft_tri(v.phases[d_idx]) * 0.35;
                        match d_idx {
                            0 => {
                                raw_l += osc * 0.52;
                                raw_r += osc * 0.24;
                            }
                            1 => {
                                raw_l += osc * 0.34;
                                raw_r += osc * 0.34;
                            }
                            _ => {
                                raw_l += osc * 0.24;
                                raw_r += osc * 0.52;
                            }
                        }
                    }

                    // Gentle tape/mellotron grit
                    let drv = 1.0 + grit * 2.2;
                    let mono = ((raw_l + raw_r) * 0.5 * drv).tanh();

                    // Formant-like dual filter (dark cello body + open vowel sweep)
                    let cut = (340.0 + bright * 2400.0).clamp(180.0, sr * 0.38);
                    let alpha = 1.0 - (-TAU * cut / sr).exp();
                    v.lp1 += alpha * (mono - v.lp1);
                    v.lp2 += alpha * (v.lp1 - v.lp2);

                    let f_bp = 2.0 * (PI * (650.0 + bright * 1100.0) / sr).sin().min(0.6);
                    let q = 0.45;
                    let high = v.lp2 - v.bp_low - q * v.bp_state;
                    v.bp_state += f_bp * high;
                    v.bp_low += f_bp * v.bp_state;

                    let shaped = v.lp2 * 0.72 + v.bp_state * 0.38;
                    let atk = 1.0 / (0.14 * sr).max(1.0); // slow gothic bow attack
                    v.attack_env = (v.attack_env + atk).min(1.0);
                    let rel_coeff = (-4.8 / ((rel_s * 1.4).max(0.22) * sr)).exp();
                    if v.releasing {
                        v.env *= rel_coeff;
                    }

                    let amp = shaped * v.attack_env * v.env * (0.35 + 0.65 * v.velocity) * 0.52;
                    let diff = (raw_l - raw_r) * 0.08 * v.attack_env * v.env;
                    (amp + diff, amp - diff)
                }
            };

            out_l += sig_l;
            out_r += sig_r;

            let still_alive = match v.kind {
                DoomInstrumentKind::Bell => v.env > 0.0003 || v.transient_env > 0.001,
                DoomInstrumentKind::Guitar => v.env > 0.0005,
                _ => v.env > 0.00025,
            };
            if !still_alive {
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

    #[test]
    fn all_doom_instruments_produce_finite_audible_output_and_decay() {
        let sr = 48_000.0;
        let kinds = [
            DoomInstrumentKind::Organ,
            DoomInstrumentKind::FuzzBass,
            DoomInstrumentKind::Guitar,
            DoomInstrumentKind::Bell,
            DoomInstrumentKind::Strings,
        ];

        for kind in kinds {
            let mut synth = DoomSynth::new(sr);
            let note = if kind == DoomInstrumentKind::FuzzBass {
                38
            } else {
                50
            };
            synth.note_on(kind, note, 0.9);
            assert_eq!(synth.active_voice_count(), 1, "{kind:?} should activate 1 voice");

            let mut peak = 0.0_f32;
            for _ in 0..8192 {
                let (l, r) = synth.process_sample(0.65, 0.60, 0.12, 0.85);
                assert!(l.is_finite() && r.is_finite(), "{kind:?} produced NaN/Inf");
                peak = peak.max(l.abs()).max(r.abs());
            }
            assert!(peak > 0.04, "{kind:?} too quiet: peak={peak}");

            synth.note_off(note);
            for _ in 0..(sr as usize * 3) {
                let (l, r) = synth.process_sample(0.65, 0.60, 0.10, 0.85);
                assert!(l.is_finite() && r.is_finite(), "{kind:?} NaN/Inf in release");
            }
            assert_eq!(
                synth.active_voice_count(),
                0,
                "{kind:?} voice should decay after note_off"
            );
        }
    }
}
