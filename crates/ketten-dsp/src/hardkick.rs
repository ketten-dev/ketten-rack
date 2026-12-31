use std::f32::consts::{PI, TAU};

pub const MAX_PERC_VOICES: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HardMode {
    HardstyleKick,
    FrenchcoreKick,
    PercKit,
    ClassicKit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VoiceKind {
    HardstyleKick,
    RawZaagKick,
    FrenchcoreKick,
    PiepKick,
    HardSnare,
    IndustrialClap,
    HatClosed,
    HatPedal,
    HatOpen,
    ReverseBass,
    TomLow,
    TomMid,
    IndustrialClang,
    HardCrash,
    LaserTomHi,
    Ride909,
    // Classic 808 / 909 drum kit voices
    Kick808,
    Kick909,
    Snare808,
    Clap808,
    Cowbell808,
    Rimshot808,
}

/// Human-readable drum name for MIDI note in `HardMode::ClassicKit`.
pub fn classic_kit_drum_name(note: u8) -> &'static str {
    let slot = if note < 36 {
        note % 12
    } else {
        (note - 36).min(15)
    };
    match slot {
        0 => "808 Kick",
        1 => "909 Kick / Rim",
        2 => "808 Snare",
        3 => "808 Clap",
        4 => "909 Snare",
        5 => "808 Tom Low",
        6 => "909 CHat",
        7 => "Tom Mid",
        8 => "909 PHat",
        9 => "808 Rimshot",
        10 => "909 OHat",
        11 => "808 Cowbell",
        12 => "909 Tom Hi",
        13 => "Crash",
        14 => "909 Ride",
        15 => "808 Sub Drop",
        _ => "Drum",
    }
}

/// Human-readable drum name for MIDI note in `HardMode::PercKit`.
pub fn kit_drum_name(note: u8) -> &'static str {
    let slot = if note >= 52 {
        return "Pitched FC Kick";
    } else if note < 36 {
        note % 12
    } else {
        note - 36
    };
    match slot {
        0 => "HS Kick",
        1 => "Raw Zaag",
        2 => "Hard Snare",
        3 => "Ind. Clap",
        4 => "FC Kick",
        5 => "Piep Kick",
        6 => "909 CHat",
        7 => "Rev Bass",
        8 => "909 PHat",
        9 => "Tom Low",
        10 => "909 OHat",
        11 => "Tom Mid",
        12 => "Ind. Clang",
        13 => "Hard Crash",
        14 => "Laser/TomHi",
        15 => "909 Ride",
        _ => "Perc",
    }
}

/// Folds any MIDI note cleanly into the sub-kick fundamental sweet spot (38..110 Hz)
/// while preserving exact musical pitch class so melodies stay in tune.
fn kick_root_freq(note: u8, min_hz: f32, max_hz: f32) -> f32 {
    let mut f = 440.0 * 2.0_f32.powf((note as f32 - 69.0) / 12.0);
    while f > max_hz {
        f *= 0.5;
    }
    while f < min_hz {
        f *= 2.0;
    }
    f
}

#[derive(Clone)]
struct PercVoice {
    active: bool,
    kind: VoiceKind,
    note: u8,
    velocity: f32,
    t: f32, // elapsed time in seconds
    duration: f32,
    phase: f32,
    phases: [f32; 6],
    root_freq: f32,
    choking: bool,
    choke_gain: f32,
    lp_state: f32,
    hp_prev: f32,
    hp_state: f32,
    bp_low: f32,
    bp_band: f32,
    rng: u32,
    pan_l: f32,
    pan_r: f32,
}

impl Default for PercVoice {
    fn default() -> Self {
        Self {
            active: false,
            kind: VoiceKind::HardstyleKick,
            note: 36,
            velocity: 1.0,
            t: 0.0,
            duration: 0.5,
            phase: 0.0,
            phases: [0.0; 6],
            root_freq: 55.0,
            choking: false,
            choke_gain: 1.0,
            lp_state: 0.0,
            hp_prev: 0.0,
            hp_state: 0.0,
            bp_low: 0.0,
            bp_band: 0.0,
            rng: 0xABCD_1234,
            pan_l: 0.707,
            pan_r: 0.707,
        }
    }
}

impl PercVoice {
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

/// Hardstyle & Frenchcore kick and percussion drum engine (zero allocations in `process_sample`).
pub struct HardPercEngine {
    sample_rate: f32,
    voices: Vec<PercVoice>,
    pitch_bend_semitones: f32,
    age_counter: u32,
}

impl HardPercEngine {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8000.0),
            voices: vec![PercVoice::default(); MAX_PERC_VOICES],
            pitch_bend_semitones: 0.0,
            age_counter: 0,
        }
    }

    pub fn set_sample_rate(&mut self, sr: f32) {
        self.sample_rate = sr.max(8000.0);
    }

    pub fn reset(&mut self) {
        for v in &mut self.voices {
            *v = PercVoice::default();
        }
        self.pitch_bend_semitones = 0.0;
    }

    pub fn set_pitch_bend(&mut self, normalized_minus1_to_1: f32) {
        self.pitch_bend_semitones = normalized_minus1_to_1.clamp(-1.0, 1.0) * 2.0;
    }

    pub fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    pub fn note_on(&mut self, mode: HardMode, note: u8, velocity: f32) {
        let vel = velocity.clamp(0.0, 1.0);
        if vel <= 0.0001 {
            return;
        }

        let (kind, root_freq, duration, pan) = match mode {
            HardMode::HardstyleKick => (
                VoiceKind::HardstyleKick,
                kick_root_freq(note, 41.0, 88.0),
                0.78,
                0.0,
            ),
            HardMode::FrenchcoreKick => (
                VoiceKind::FrenchcoreKick,
                kick_root_freq(note, 46.0, 108.0),
                0.38,
                0.0,
            ),
            HardMode::PercKit => {
                if note >= 52 {
                    (
                        VoiceKind::FrenchcoreKick,
                        kick_root_freq(note, 46.0, 112.0),
                        0.36,
                        0.0,
                    )
                } else {
                    let slot = if note < 36 { note % 12 } else { note - 36 };
                    match slot {
                        0 => (VoiceKind::HardstyleKick, 55.0, 0.72, 0.0),
                        1 => (VoiceKind::RawZaagKick, 52.0, 0.52, 0.0),
                        2 => (VoiceKind::HardSnare, 195.0, 0.30, 0.0),
                        3 => (VoiceKind::IndustrialClap, 1180.0, 0.34, 0.06),
                        4 => (VoiceKind::FrenchcoreKick, 62.0, 0.32, 0.0),
                        5 => (VoiceKind::PiepKick, 66.0, 0.30, 0.0),
                        6 => (VoiceKind::HatClosed, 7800.0, 0.09, 0.18),
                        7 => (VoiceKind::ReverseBass, 55.0, 0.42, 0.0),
                        8 => (VoiceKind::HatPedal, 7200.0, 0.14, 0.18),
                        9 => (VoiceKind::TomLow, 98.0, 0.36, -0.25),
                        10 => (VoiceKind::HatOpen, 7500.0, 0.52, 0.22),
                        11 => (VoiceKind::TomMid, 145.0, 0.30, 0.18),
                        12 => (VoiceKind::IndustrialClang, 520.0, 0.44, -0.18),
                        13 => (VoiceKind::HardCrash, 6200.0, 1.35, -0.22),
                        14 => (VoiceKind::LaserTomHi, 240.0, 0.28, 0.28),
                        15 => (VoiceKind::Ride909, 5400.0, 0.85, 0.26),
                        _ => (VoiceKind::HardSnare, 195.0, 0.30, 0.0),
                    }
                }
            }
            HardMode::ClassicKit => {
                let slot = if note < 36 {
                    note % 12
                } else {
                    (note - 36).min(15)
                };
                match slot {
                    0 => (VoiceKind::Kick808, 49.0, 0.92, 0.0),
                    1 => (VoiceKind::Kick909, 56.0, 0.48, 0.0),
                    2 => (VoiceKind::Snare808, 185.0, 0.28, 0.0),
                    3 => (VoiceKind::Clap808, 1100.0, 0.34, 0.05),
                    4 => (VoiceKind::HardSnare, 210.0, 0.24, 0.0),
                    5 => (VoiceKind::TomLow, 92.0, 0.38, -0.24),
                    6 => (VoiceKind::HatClosed, 7800.0, 0.085, 0.18),
                    7 => (VoiceKind::TomMid, 140.0, 0.32, 0.16),
                    8 => (VoiceKind::HatPedal, 7200.0, 0.14, 0.18),
                    9 => (VoiceKind::Rimshot808, 420.0, 0.12, -0.12),
                    10 => (VoiceKind::HatOpen, 7500.0, 0.48, 0.22),
                    11 => (VoiceKind::Cowbell808, 540.0, 0.42, 0.12),
                    12 => (VoiceKind::LaserTomHi, 220.0, 0.26, 0.26),
                    13 => (VoiceKind::HardCrash, 6200.0, 1.35, -0.22),
                    14 => (VoiceKind::Ride909, 5400.0, 0.85, 0.26),
                    15 => (VoiceKind::Kick808, 36.7, 1.35, 0.0),
                    _ => (VoiceKind::Snare808, 185.0, 0.28, 0.0),
                }
            }
        };

        // Hi-Hat choke group: closed & pedal hats smoothly choke any open hat
        if matches!(kind, VoiceKind::HatClosed | VoiceKind::HatPedal) {
            for v in &mut self.voices {
                if v.active && v.kind == VoiceKind::HatOpen {
                    v.choking = true;
                }
            }
        }

        // Reuse free voice or steal oldest
        let idx = self
            .voices
            .iter()
            .position(|v| !v.active)
            .unwrap_or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .max_by(|(_, a), (_, b)| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal))
                    .map(|(i, _)| i)
                    .unwrap_or(0)
            });

        self.age_counter = self.age_counter.wrapping_add(1);
        let pan_angle = (pan + 1.0) * 0.25 * PI;

        let v = &mut self.voices[idx];
        v.active = true;
        v.kind = kind;
        v.note = note;
        v.velocity = vel;
        v.t = 0.0;
        v.duration = duration;
        v.phase = 0.0;
        v.phases = [0.0; 6];
        v.root_freq = root_freq;
        v.choking = false;
        v.choke_gain = 1.0;
        v.lp_state = 0.0;
        v.hp_prev = 0.0;
        v.hp_state = 0.0;
        v.bp_low = 0.0;
        v.bp_band = 0.0;
        v.rng = 0x51F7_A921 ^ (note as u32).wrapping_mul(0x85EB_CA6B) ^ self.age_counter;
        v.pan_l = pan_angle.cos();
        v.pan_r = pan_angle.sin();
    }

    #[inline]
    pub fn process_sample(
        &mut self,
        brightness: f32,
        punch: f32,
        tail_seconds: f32,
        level: f32,
    ) -> (f32, f32) {
        let sr = self.sample_rate;
        let dt = 1.0 / sr;
        let bright = brightness.clamp(0.0, 1.0);
        let punch = punch.clamp(0.0, 1.0);
        let tail_scale = (0.35 + tail_seconds.clamp(0.08, 3.0) * 0.72).clamp(0.35, 1.9);
        let bend_mult = 2.0_f32.powf(self.pitch_bend_semitones / 12.0);

        let mut out_l = 0.0_f32;
        let mut out_r = 0.0_f32;

        for v in &mut self.voices {
            if !v.active {
                continue;
            }

            let t = v.t;
            let f_root = v.root_freq * bend_mult;
            let eff_dur = (v.duration * tail_scale).clamp(0.06, 2.2);

            let sig = match v.kind {
                VoiceKind::HardstyleKick => {
                    // Authentic two-stage Hardstyle kick: resonant tok punch + distorted sub tail
                    let sweep_time = 0.018 + (1.0 - punch) * 0.012;
                    let pitch_env = (-t / sweep_time).exp();
                    let freq = f_root + (1150.0 + punch * 480.0) * pitch_env;
                    v.phase = (v.phase + freq.min(sr * 0.42) / sr) % 1.0;

                    let core = (v.phase * TAU).sin();
                    let tok_click = if t < 0.014 {
                        let e = (-t / 0.0045).exp();
                        (v.next_noise() * 0.45 + (t * TAU * (1850.0 + bright * 650.0)).sin() * 0.65)
                            * e
                            * (0.35 + punch * 0.85)
                    } else {
                        0.0
                    };

                    // Pre-EQ resonant peak for classic Hardstyle tail crunch
                    let f_res = 2.0 * (PI * (420.0 + bright * 1100.0) / sr).sin().min(0.65);
                    let hp_svf = core - v.bp_low - 0.35 * v.bp_band;
                    v.bp_band += f_res * hp_svf;
                    v.bp_low += f_res * v.bp_band;

                    let env = (-t / (eff_dur * 0.55)).exp() * (t / 0.0012).min(1.0);
                    let pre_clip = (core * 1.15 + v.bp_band * (0.45 + bright * 1.15) + tok_click)
                        * (2.8 + bright * 9.0)
                        * env;
                    // Asymmetric hard/soft clip + clean sub glue
                    let clipped = (pre_clip + 0.14).tanh() - 0.14_f32.tanh();
                    let sub_glue = core * env * 0.48;
                    let combined = clipped * 0.72 + sub_glue;

                    // Post-clip tone low-pass
                    let cut = (1200.0 + bright * 5200.0).min(sr * 0.42);
                    let alpha = 1.0 - (-TAU * cut / sr).exp();
                    v.lp_state += alpha * (combined - v.lp_state);
                    v.lp_state * 0.92
                }

                VoiceKind::RawZaagKick => {
                    // Rawstyle saw-modulated "zaag" crunch kick
                    let pitch_env = (-t / 0.015).exp();
                    let freq = f_root + 1350.0 * pitch_env;
                    v.phase = (v.phase + freq.min(sr * 0.42) / sr) % 1.0;
                    v.phases[0] = (v.phases[0] + (f_root * 2.0).min(sr * 0.42) / sr) % 1.0;

                    let env = (-t / (eff_dur * 0.58)).exp();
                    let sub = (v.phase * TAU).sin();
                    let zaag = (v.phases[0] * 2.0 - 1.0) * (0.35 + bright * 0.65);
                    let click = v.next_noise() * (-t / 0.006).exp() * 0.45 * (0.5 + punch);
                    let pre = (sub + zaag * 0.75 + click) * (4.0 + bright * 10.0) * env;
                    let clipped = pre.clamp(-1.0, 1.0) * 0.6 + pre.tanh() * 0.4;
                    clipped * 0.72 + sub * env * 0.35
                }

                VoiceKind::FrenchcoreKick => {
                    // Ultra-fast snappy Frenchcore kick (razor tok + tight clipped tail for 200 BPM)
                    let sweep_t = 0.0065 + (1.0 - punch) * 0.007;
                    let pitch_env = (-t / sweep_t).exp();
                    let freq = f_root + (1900.0 + punch * 950.0) * pitch_env;
                    v.phase = (v.phase + freq.min(sr * 0.44) / sr) % 1.0;

                    let core = (v.phase * TAU).sin();
                    // High-Q resonant tok formant (950..2200 Hz)
                    let f_tok = 2.0 * (PI * (980.0 + punch * 1150.0) / sr).sin().min(0.72);
                    let tok_in = core * (-t / 0.025).exp() + v.next_noise() * (-t / 0.004).exp() * 0.5;
                    let hp_svf = tok_in - v.bp_low - 0.22 * v.bp_band;
                    v.bp_band += f_tok * hp_svf;
                    v.bp_low += f_tok * v.bp_band;

                    let env = (-t / (eff_dur * 0.46)).exp() * (t / 0.0008).min(1.0);
                    let drive = 3.5 + bright * 11.0;
                    let clipped = ((core + v.bp_band * (0.85 + punch * 1.15)) * drive * env).tanh();

                    // 36 Hz sub-cleanup HPF so rapid 16th-note 200 BPM rolls stay tight & clear
                    let hp = 0.995 * (v.hp_state + clipped - v.hp_prev);
                    v.hp_prev = clipped;
                    v.hp_state = hp;
                    hp * 0.88
                }

                VoiceKind::PiepKick => {
                    // High-resonance metallic Frenchcore / Uptempo "piep" screech kick
                    let pitch_env = (-t / 0.008).exp();
                    let freq = f_root + 2200.0 * pitch_env;
                    v.phase = (v.phase + freq.min(sr * 0.44) / sr) % 1.0;
                    let piep_freq = (950.0 + bright * 1550.0) * (1.0 + 0.55 * (-t / 0.018).exp());
                    v.phases[0] = (v.phases[0] + piep_freq.min(sr * 0.44) / sr) % 1.0;

                    let env = (-t / (eff_dur * 0.48)).exp();
                    let sub = (v.phase * TAU).sin() * env;
                    let piep = (v.phases[0] * TAU).sin() * (-t / 0.048).exp() * (0.55 + punch * 0.65);
                    let raw = (sub * 1.2 + piep) * (3.5 + bright * 8.0);
                    let clipped = raw.tanh() * 0.80;
                    let hp = 0.995 * (v.hp_state + clipped - v.hp_prev);
                    v.hp_prev = clipped;
                    v.hp_state = hp;
                    hp
                }

                VoiceKind::HardSnare => {
                    let p_env = (-t / 0.022).exp();
                    let f = 195.0 + 260.0 * p_env;
                    v.phase = (v.phase + f / sr) % 1.0;
                    let body = (v.phase * TAU).sin() * (-t / 0.075).exp();
                    let noise = v.next_noise() * (-t / (0.11 * tail_scale)).exp();
                    let f_bp = 2.0 * (PI * (2400.0 + bright * 1800.0) / sr).sin().min(0.75);
                    let hp_svf = noise - v.bp_low - 0.5 * v.bp_band;
                    v.bp_band += f_bp * hp_svf;
                    v.bp_low += f_bp * v.bp_band;
                    ((body * 0.85 + v.bp_band * 1.35) * (1.8 + punch * 3.0)).tanh() * 0.78
                }

                VoiceKind::IndustrialClap => {
                    // 3 staggered clap bursts + resonant 1.2 kHz body + drive
                    let burst = if t < 0.011 {
                        1.0
                    } else if t >= 0.012 && t < 0.022 {
                        0.92
                    } else if t >= 0.023 && t < 0.035 {
                        0.85
                    } else {
                        (-((t - 0.035).max(0.0)) / (0.095 * tail_scale)).exp()
                    };
                    let n = v.next_noise() * burst;
                    let f_bp = 2.0 * (PI * (1200.0 + bright * 900.0) / sr).sin().min(0.7);
                    let hp_svf = n - v.bp_low - 0.35 * v.bp_band;
                    v.bp_band += f_bp * hp_svf;
                    v.bp_low += f_bp * v.bp_band;
                    (v.bp_band * (2.2 + punch * 2.5)).tanh() * 0.78
                }

                VoiceKind::HatClosed | VoiceKind::HatPedal | VoiceKind::HatOpen => {
                    // Classic 909-inspired 6 inharmonic metallic square oscillators + crisp HPF
                    const HAT_RATIOS: [f32; 6] = [263.0, 400.0, 421.0, 474.0, 587.0, 845.0];
                    let mut metal = 0.0_f32;
                    for (i, &hz) in HAT_RATIOS.iter().enumerate() {
                        v.phases[i] = (v.phases[i] + hz / sr) % 1.0;
                        metal += if v.phases[i] < 0.5 { 0.16 } else { -0.16 };
                    }
                    metal += v.next_noise() * 0.48;

                    let decay = match v.kind {
                        VoiceKind::HatClosed => 0.032 * tail_scale,
                        VoiceKind::HatPedal => 0.055 * tail_scale,
                        _ => 0.24 * tail_scale,
                    };
                    let env = (-t / decay.max(0.015)).exp();
                    let raw = metal * env;
                    // High-pass @ ~7.5 kHz
                    let hp = 0.56 * (v.hp_state + raw - v.hp_prev);
                    v.hp_prev = raw;
                    v.hp_state = hp;
                    hp * (0.65 + 0.35 * bright) * 0.85
                }

                VoiceKind::ReverseBass => {
                    // Pumping offbeat reverse-envelope distorted Hardstyle bass
                    let dur = eff_dur.max(0.18);
                    let pos = (t / dur).clamp(0.0, 1.0);
                    let rev_env = pos.powf(1.5) * (1.0 - (pos - 0.86).max(0.0) / 0.14).clamp(0.0, 1.0);
                    let f = f_root * (1.0 + 0.08 * (1.0 - pos));
                    v.phase = (v.phase + f / sr) % 1.0;
                    let saw = v.phase * 2.0 - 1.0;
                    let sub = (v.phase * TAU).sin();
                    let cut = 220.0 + rev_env * (1200.0 + bright * 2800.0);
                    let alpha = 1.0 - (-TAU * cut.min(sr * 0.42) / sr).exp();
                    let pre = ((sub * 0.75 + saw * 0.65) * (2.5 + punch * 4.5)).tanh();
                    v.lp_state += alpha * (pre - v.lp_state);
                    v.lp_state * rev_env * 0.88
                }

                VoiceKind::TomLow | VoiceKind::TomMid | VoiceKind::LaserTomHi => {
                    let mult = if v.kind == VoiceKind::LaserTomHi { 5.2 } else { 2.2 };
                    let sweep = if v.kind == VoiceKind::LaserTomHi { 0.045 } else { 0.032 };
                    let f = f_root * (1.0 + mult * (-t / sweep).exp());
                    v.phase = (v.phase + f.min(sr * 0.44) / sr) % 1.0;
                    let env = (-t / (eff_dur * 0.48)).exp();
                    ((v.phase * TAU).sin() * env * (1.8 + punch * 2.5)).tanh() * 0.78
                }

                VoiceKind::IndustrialClang => {
                    // Inharmonic FM metallic industrial anvil / rim clang
                    let f_car = 520.0 + bright * 380.0;
                    let f_mod = f_car * 2.71;
                    v.phases[0] = (v.phases[0] + f_mod / sr) % 1.0;
                    let mod_sig = (v.phases[0] * TAU).sin() * (4.5 + punch * 5.0) * (-t / 0.14).exp();
                    v.phase = (v.phase + ((f_car + mod_sig * 90.0).max(60.0).min(sr * 0.44)) / sr) % 1.0;
                    let env = (-t / (0.16 * tail_scale)).exp();
                    ((v.phase * TAU).sin() * env * 1.9).tanh() * 0.68
                }

                VoiceKind::HardCrash => {
                    const CRASH_RATIOS: [f32; 6] = [310.0, 467.0, 622.0, 811.0, 1085.0, 1430.0];
                    let mut metal = 0.0_f32;
                    for (i, &hz) in CRASH_RATIOS.iter().enumerate() {
                        v.phases[i] = (v.phases[i] + hz / sr) % 1.0;
                        metal += if v.phases[i] < 0.5 { 0.15 } else { -0.15 };
                    }
                    metal += v.next_noise() * 0.62;
                    let env = (-t / (0.48 * tail_scale)).exp();
                    let raw = metal * env;
                    let hp = 0.72 * (v.hp_state + raw - v.hp_prev);
                    v.hp_prev = raw;
                    v.hp_state = hp;
                    hp * 0.65
                }

                VoiceKind::Ride909 => {
                    const RIDE_RATIOS: [f32; 4] = [320.0, 505.0, 740.0, 1120.0];
                    let mut bell = 0.0_f32;
                    for (i, &hz) in RIDE_RATIOS.iter().enumerate() {
                        v.phases[i] = (v.phases[i] + hz / sr) % 1.0;
                        bell += (v.phases[i] * TAU).sin() * 0.25;
                    }
                    let shimmer = v.next_noise() * 0.35;
                    let env = (-t / (0.30 * tail_scale)).exp();
                    let raw = (bell * 0.6 + shimmer) * env;
                    let hp = 0.65 * (v.hp_state + raw - v.hp_prev);
                    v.hp_prev = raw;
                    v.hp_state = hp;
                    hp * (0.65 + 0.35 * bright) * 0.72
                }

                VoiceKind::Kick808 => {
                    let f = f_root * (1.0 + (2.6 + punch * 2.2) * (-t / 0.022).exp());
                    v.phase = (v.phase + f.min(sr * 0.42) / sr) % 1.0;
                    let env = (-t / (eff_dur * 0.58)).exp() * (t / 0.0015).min(1.0);
                    let click = v.next_noise() * (-t / 0.003).exp() * 0.14 * punch;
                    let s = (v.phase * TAU).sin() * env + click;
                    (s * (1.1 + bright * 2.2)).tanh() * 0.96
                }

                VoiceKind::Kick909 => {
                    let f = f_root * (1.0 + (4.2 + punch * 2.8) * (-t / 0.015).exp());
                    v.phase = (v.phase + f.min(sr * 0.42) / sr) % 1.0;
                    let env = (-t / (eff_dur * 0.45)).exp() * (t / 0.0008).min(1.0);
                    let click = v.next_noise() * (-t / 0.004).exp() * (0.25 + punch * 0.35);
                    let s = ((v.phase * TAU).sin() * env * (1.8 + bright * 2.5) + click).tanh();
                    s * 0.92
                }

                VoiceKind::Snare808 => {
                    let f1 = 185.0 * (1.0 + 0.45 * (-t / 0.018).exp());
                    v.phase = (v.phase + f1 / sr) % 1.0;
                    v.phases[0] = (v.phases[0] + 330.0 / sr) % 1.0;
                    let body = ((v.phase * TAU).sin() * 0.65 + (v.phases[0] * TAU).sin() * 0.35)
                        * (-t / 0.068).exp();
                    let snap = v.next_noise() * (-t / (0.11 * tail_scale)).exp();
                    let hp = 0.72 * (v.hp_state + snap - v.hp_prev);
                    v.hp_prev = snap;
                    v.hp_state = hp;
                    (body * 0.8 + hp * (0.65 + bright * 0.55)).tanh() * 0.86
                }

                VoiceKind::Clap808 => {
                    let burst = if t < 0.010 || (t >= 0.011 && t < 0.021) || (t >= 0.022 && t < 0.032) {
                        1.0
                    } else {
                        (-((t - 0.032).max(0.0)) / (0.095 * tail_scale)).exp()
                    };
                    let n = v.next_noise() * burst;
                    let f_bp = 2.0 * (PI * (1050.0 + bright * 700.0) / sr).sin().min(0.7);
                    let hp_svf = n - v.bp_low - 0.38 * v.bp_band;
                    v.bp_band += f_bp * hp_svf;
                    v.bp_low += f_bp * v.bp_band;
                    (v.bp_band * (1.6 + punch * 1.4)).tanh() * 0.82
                }

                VoiceKind::Cowbell808 => {
                    // Authentic TR-808 dual detuned square oscillators (540 Hz & 800 Hz)
                    v.phases[0] = (v.phases[0] + 540.0 / sr) % 1.0;
                    v.phases[1] = (v.phases[1] + 800.0 / sr) % 1.0;
                    let sq = (if v.phases[0] < 0.5 { 0.5 } else { -0.5 })
                        + (if v.phases[1] < 0.5 { 0.5 } else { -0.5 });
                    let f_bp = 2.0 * (PI * (760.0 + bright * 340.0) / sr).sin().min(0.7);
                    let hp_svf = sq - v.bp_low - 0.35 * v.bp_band;
                    v.bp_band += f_bp * hp_svf;
                    v.bp_low += f_bp * v.bp_band;
                    let env = (-t / (0.14 * tail_scale)).exp();
                    v.bp_band * env * 1.25
                }

                VoiceKind::Rimshot808 => {
                    v.phases[0] = (v.phases[0] + 465.0 / sr) % 1.0;
                    v.phases[1] = (v.phases[1] + 1660.0 / sr) % 1.0;
                    let s = (v.phases[0] * TAU).sin() * (-t / 0.012).exp()
                        + (v.phases[1] * TAU).sin() * (-t / 0.008).exp() * 0.7;
                    let click = v.next_noise() * (-t / 0.0025).exp() * 0.45;
                    ((s + click) * 1.8).tanh() * 0.78
                }
            };

            if v.choking {
                v.choke_gain *= (-1.0 / (0.008 * sr)).exp();
            }

            // Post-saturation raised-cosine fade-out so distorted/resonant drum tails never pop or click
            let fade_len = (eff_dur * 0.22).clamp(0.015, 0.065).min(eff_dur * 0.45);
            let rem = (eff_dur - t).max(0.0);
            let end_fade = if rem < fade_len {
                let u = (rem / fade_len).clamp(0.0, 1.0);
                0.5 - 0.5 * (u * PI).cos()
            } else {
                1.0
            };

            let amp = sig * v.velocity * v.choke_gain * end_fade * 0.85;
            out_l += amp * v.pan_l;
            out_r += amp * v.pan_r;

            v.t += dt;
            if v.t > eff_dur || v.choke_gain < 0.0005 {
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
    fn hardstyle_and_frenchcore_kicks_output_punchy_finite_audio() {
        let sr = 48_000.0;
        for mode in [HardMode::HardstyleKick, HardMode::FrenchcoreKick] {
            for note in [48u8, 60u8] {
                let mut eng = HardPercEngine::new(sr);
                eng.note_on(mode, note, 1.0);
                let mut peak = 0.0_f32;
                for _ in 0..(sr as usize / 2) {
                    let (l, r) = eng.process_sample(0.65, 0.75, 0.8, 0.85);
                    assert!(l.is_finite() && r.is_finite(), "{mode:?} NaN/Inf");
                    peak = peak.max(l.abs()).max(r.abs());
                }
                assert!(peak > 0.15, "{mode:?} note {note} too quiet: peak={peak}");
            }
        }
    }

    #[test]
    fn perc_kit_all_core_pieces_and_hihat_choke() {
        let sr = 48_000.0;
        for note in 36u8..=51u8 {
            let mut eng = HardPercEngine::new(sr);
            eng.note_on(HardMode::PercKit, note, 0.95);
            let mut peak = 0.0_f32;
            for _ in 0..8192 {
                let (l, r) = eng.process_sample(0.65, 0.7, 0.85, 0.85);
                assert!(l.is_finite() && r.is_finite(), "Kit note {note} NaN/Inf");
                peak = peak.max(l.abs()).max(r.abs());
            }
            assert!(
                peak > 0.03,
                "Kit piece {} (note {note}) too quiet: peak={peak}",
                kit_drum_name(note)
            );
        }

        // Verify hi-hat choke: Open Hat (46) choked by Closed Hat (42)
        let mut eng = HardPercEngine::new(sr);
        eng.note_on(HardMode::PercKit, 46, 0.9);
        for _ in 0..2000 {
            eng.process_sample(0.65, 0.7, 0.85, 0.85);
        }
        eng.note_on(HardMode::PercKit, 42, 0.9);
        for _ in 0..10_000 {
            eng.process_sample(0.65, 0.7, 0.85, 0.85);
        }
        assert_eq!(eng.active_voice_count(), 0, "Closed hat must choke open hat quickly");
    }

    #[test]
    fn classic_kit_core_hits_output_finite_audio() {
        let sr = 48_000.0;
        for note in 36u8..=51u8 {
            let mut eng = HardPercEngine::new(sr);
            eng.note_on(HardMode::ClassicKit, note, 0.95);
            let mut peak = 0.0_f32;
            for _ in 0..8192 {
                let (l, r) = eng.process_sample(0.6, 0.6, 0.85, 0.85);
                assert!(l.is_finite() && r.is_finite(), "Classic kit note {note} NaN/Inf");
                peak = peak.max(l.abs()).max(r.abs());
            }
            assert!(
                peak > 0.03,
                "Classic kit {} (note {note}) too quiet: peak={peak}",
                classic_kit_drum_name(note)
            );
        }
    }

    #[test]
    fn drum_voices_fade_smoothly_to_zero_without_end_click() {
        let sr = 48_000.0;
        let cases: &[(HardMode, &[u8])] = &[
            (HardMode::HardstyleKick, &[40, 48]),
            (HardMode::FrenchcoreKick, &[45, 52]),
            (HardMode::PercKit, &[36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51]),
            (HardMode::ClassicKit, &[36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51]),
        ];

        for &(mode, notes) in cases {
            for &note in notes {
                let mut eng = HardPercEngine::new(sr);
                eng.note_on(mode, note, 1.0);
                let mut last_amp = 0.0_f32;
                let max_steps = (sr * 3.0) as usize;
                let mut ended = false;
                for _ in 0..max_steps {
                    let (l, r) = eng.process_sample(1.0, 1.0, 0.85, 1.0);
                    let amp = l.abs().max(r.abs());
                    if eng.active_voice_count() == 0 {
                        ended = true;
                        last_amp = amp;
                        break;
                    }
                    last_amp = amp;
                }
                assert!(ended, "{mode:?} note {note} did not finish within 3s");
                assert!(
                    last_amp < 0.005,
                    "{mode:?} note {note} ended with abrupt step/click: final_amp={last_amp}"
                );
            }
        }
    }
}
