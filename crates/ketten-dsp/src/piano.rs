use std::f32::consts::TAU;

pub const MAX_VOICES: usize = 32;

#[derive(Clone, Debug)]
struct Voice {
    active: bool,
    note: u8,
    velocity: f32,
    held_by_key: bool,
    held_by_sustain: bool,
    age: u64,
    phase: f32,
    phase2: f32,
    phase3: f32,
    phase4: f32,
    env: f32,
    env_h2: f32,
    env_h3: f32,
    env_h4: f32,
    attack_env: f32,
    hammer_env: f32,
    hammer_lp: f32,
    lp_state: f32,
    releasing: bool,
    pan_l: f32,
    pan_r: f32,
    base_freq: f32,
    inharmonicity: f32,
    rng_state: u32,
}

impl Default for Voice {
    fn default() -> Self {
        Self {
            active: false,
            note: 60,
            velocity: 0.0,
            held_by_key: false,
            held_by_sustain: false,
            age: 0,
            phase: 0.0,
            phase2: 0.0,
            phase3: 0.0,
            phase4: 0.0,
            env: 0.0,
            env_h2: 0.0,
            env_h3: 0.0,
            env_h4: 0.0,
            attack_env: 0.0,
            hammer_env: 0.0,
            hammer_lp: 0.0,
            lp_state: 0.0,
            releasing: false,
            pan_l: 0.707,
            pan_r: 0.707,
            base_freq: 440.0,
            inharmonicity: 0.0002,
            rng_state: 0x1234_5678,
        }
    }
}

impl Voice {
    #[inline]
    fn next_noise(&mut self) -> f32 {
        // Fast deterministic xorshift32
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng_state = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

pub struct KettenPiano {
    sample_rate: f32,
    voices: Vec<Voice>,
    sustain: bool,
    pitch_bend_semitones: f32,
    mod_wheel: f32,
    age_counter: u64,
    vibrato_phase: f32,
}

impl KettenPiano {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8000.0),
            voices: vec![Voice::default(); MAX_VOICES],
            sustain: false,
            pitch_bend_semitones: 0.0,
            mod_wheel: 0.0,
            age_counter: 0,
            vibrato_phase: 0.0,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8000.0);
    }

    pub fn reset(&mut self) {
        for v in &mut self.voices {
            *v = Voice::default();
        }
        self.sustain = false;
        self.pitch_bend_semitones = 0.0;
        self.mod_wheel = 0.0;
        self.vibrato_phase = 0.0;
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

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        let vel = velocity.clamp(0.0, 1.0);
        if vel <= 0.0001 {
            self.note_off(note);
            return;
        }

        self.age_counter += 1;

        // Re-trigger same note if already active, else pick free voice, else steal quietest/oldest
        let idx = self
            .voices
            .iter()
            .position(|v| v.active && v.note == note)
            .or_else(|| self.voices.iter().position(|v| !v.active))
            .unwrap_or_else(|| {
                self.voices
                    .iter()
                    .enumerate()
                    .min_by(|(_, a), (_, b)| {
                        let score_a = a.env * 1.0 + if a.releasing { 0.0 } else { 0.5 };
                        let score_b = b.env * 1.0 + if b.releasing { 0.0 } else { 0.5 };
                        score_a
                            .partial_cmp(&score_b)
                            .unwrap_or(std::cmp::Ordering::Equal)
                            .then_with(|| a.age.cmp(&b.age))
                    })
                    .map(|(i, _)| i)
                    .unwrap_or(0)
            });

        let freq = 440.0 * 2.0_f32.powf((note as f32 - 69.0) / 12.0);
        // Subtle acoustic piano string inharmonicity (higher on treble/bass extremes)
        let norm_note = ((note as f32 - 21.0) / 87.0).clamp(0.0, 1.0);
        let inharm = 0.00008 + norm_note * norm_note * 0.0014;
        // Stereo key-position pan: bass left, treble right (-0.55 .. +0.55)
        let pan = (norm_note - 0.5) * 1.1;
        let pan_angle = (pan + 1.0) * 0.25 * std::f32::consts::PI;

        let v = &mut self.voices[idx];
        v.active = true;
        v.note = note;
        v.velocity = vel;
        v.held_by_key = true;
        v.held_by_sustain = self.sustain;
        v.age = self.age_counter;
        v.phase = 0.0;
        v.phase2 = 0.0;
        v.phase3 = 0.0;
        v.phase4 = 0.0;
        v.env = 1.0;
        v.env_h2 = 1.0;
        v.env_h3 = 1.0;
        v.env_h4 = 1.0;
        v.attack_env = 0.0;
        v.hammer_env = 1.0;
        v.hammer_lp = 0.0;
        v.lp_state = 0.0;
        v.releasing = false;
        v.pan_l = pan_angle.cos();
        v.pan_r = pan_angle.sin();
        v.base_freq = freq;
        v.inharmonicity = inharm;
        v.rng_state = 0x9E37_79B9 ^ (note as u32).wrapping_mul(0x85EB_CA6B) ^ (self.age_counter as u32);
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

    #[inline]
    pub fn process_sample(
        &mut self,
        brightness: f32,
        hammer_amount: f32,
        release_seconds: f32,
        level: f32,
    ) -> (f32, f32) {
        let sr = self.sample_rate;
        let bright = brightness.clamp(0.0, 1.0);
        let hammer = hammer_amount.clamp(0.0, 1.0);
        let rel_s = release_seconds.clamp(0.06, 4.5);

        self.vibrato_phase = (self.vibrato_phase + 5.2 / sr) % 1.0;
        let vibrato = (self.vibrato_phase * TAU).sin() * self.mod_wheel * 0.18;
        let bend_mult = 2.0_f32.powf((self.pitch_bend_semitones + vibrato) / 12.0);

        let release_coeff = (-5.5 / (rel_s * sr)).exp();
        let attack_step = 1.0 / (0.0028 * sr).max(1.0);
        let hammer_decay = (-1.0 / (0.0075 * sr)).exp();

        let mut out_l = 0.0_f32;
        let mut out_r = 0.0_f32;

        for v in &mut self.voices {
            if !v.active {
                continue;
            }

            let freq = (v.base_freq * bend_mult).min(sr * 0.45);
            // Bass notes naturally sustain longer than treble notes
            let pitch_factor = (440.0 / v.base_freq.max(40.0)).powf(0.45).clamp(0.28, 2.6);
            let body_decay = (-1.0 / (1.85 * pitch_factor * sr)).exp();
            let h2_decay = (-1.0 / (1.05 * pitch_factor * sr)).exp();
            let h3_decay = (-1.0 / (0.58 * pitch_factor * sr)).exp();
            let h4_decay = (-1.0 / (0.32 * pitch_factor * sr)).exp();

            // Stretched harmonic partials (subtle acoustic piano character)
            let b = v.inharmonicity;
            let f1 = freq;
            let f2 = (freq * 2.0 * (1.0 + 4.0 * b).sqrt()).min(sr * 0.46);
            let f3 = (freq * 3.0 * (1.0 + 9.0 * b).sqrt()).min(sr * 0.46);
            let f4 = (freq * 4.0 * (1.0 + 16.0 * b).sqrt()).min(sr * 0.46);

            let s1 = (v.phase * TAU).sin();
            let s2 = (v.phase2 * TAU).sin();
            let s3 = (v.phase3 * TAU).sin();
            let s4 = (v.phase4 * TAU).sin();

            // Velocity + brightness shaped harmonic weights
            let vel_b = (0.28 + 0.72 * v.velocity) * (0.35 + 0.65 * bright);
            let mut sig = s1 * v.env
                + s2 * v.env_h2 * 0.48 * vel_b
                + s3 * v.env_h3 * 0.24 * vel_b * vel_b
                + s4 * v.env_h4 * 0.13 * vel_b * vel_b;

            // Subtle warm even-order string body resonance
            sig += (s1 * s2) * 0.04 * v.env_h2;

            // Velocity-sensitive hammer attack click / felt thump
            if v.hammer_env > 0.0005 {
                let noise = v.next_noise();
                let h_cut = (0.06 + 0.32 * v.velocity * (0.4 + 0.6 * bright)).clamp(0.03, 0.7);
                v.hammer_lp += h_cut * (noise - v.hammer_lp);
                sig += v.hammer_lp * v.hammer_env * hammer * (0.14 + 0.32 * v.velocity);
                v.hammer_env *= hammer_decay;
            }

            // Dynamic per-voice low-pass filter controlled by velocity & brightness
            let target_cut_hz = (550.0 + bright * 4800.0 + v.velocity * 3200.0 + v.hammer_env * 2800.0)
                .clamp(250.0, sr * 0.42);
            let alpha = 1.0 - (-TAU * target_cut_hz / sr).exp();
            v.lp_state += alpha * (sig - v.lp_state);

            let sample = v.lp_state * v.attack_env * v.velocity * 0.26;
            out_l += sample * v.pan_l;
            out_r += sample * v.pan_r;

            // Advance phases
            v.phase = (v.phase + f1 / sr) % 1.0;
            v.phase2 = (v.phase2 + f2 / sr) % 1.0;
            v.phase3 = (v.phase3 + f3 / sr) % 1.0;
            v.phase4 = (v.phase4 + f4 / sr) % 1.0;

            // Advance envelopes
            if v.attack_env < 1.0 {
                v.attack_env = (v.attack_env + attack_step).min(1.0);
            }

            if v.releasing {
                v.env *= release_coeff;
                v.env_h2 *= release_coeff * 0.9992;
                v.env_h3 *= release_coeff * 0.9985;
                v.env_h4 *= release_coeff * 0.9975;
            } else {
                v.env *= body_decay;
                v.env_h2 *= h2_decay;
                v.env_h3 *= h3_decay;
                v.env_h4 *= h4_decay;
            }

            if v.env < 0.00018 && v.hammer_env < 0.001 {
                v.active = false;
            }
        }

        (out_l * level, out_r * level)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_on_produces_audio_and_note_off_decays_to_silence() {
        let sr = 48_000.0;
        let mut piano = KettenPiano::new(sr);
        piano.note_on(60, 0.85);
        assert_eq!(piano.active_voice_count(), 1);

        let mut peak = 0.0_f32;
        for _ in 0..2048 {
            let (l, r) = piano.process_sample(0.65, 0.45, 0.25, 0.85);
            peak = peak.max(l.abs()).max(r.abs());
        }
        assert!(peak > 0.05, "Expected audible piano output, got peak {peak}");

        piano.note_off(60);
        for _ in 0..(sr as usize * 2) {
            piano.process_sample(0.65, 0.45, 0.18, 0.85);
        }
        assert_eq!(
            piano.active_voice_count(),
            0,
            "Voice should finish decaying to silence after note_off"
        );
    }

    #[test]
    fn sustain_pedal_holds_released_voice() {
        let sr = 48_000.0;
        let mut piano = KettenPiano::new(sr);
        piano.set_sustain(true);
        piano.note_on(64, 0.8);
        piano.note_off(64);

        for _ in 0..24_000 {
            piano.process_sample(0.6, 0.3, 0.08, 0.8);
        }
        assert_eq!(piano.active_voice_count(), 1, "Sustain pedal must keep voice alive");

        piano.set_sustain(false);
        for _ in 0..48_000 {
            piano.process_sample(0.6, 0.3, 0.08, 0.8);
        }
        assert_eq!(piano.active_voice_count(), 0, "Releasing sustain must release voice");
    }
}
