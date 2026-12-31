use std::f32::consts::{PI, TAU};

const MAX_SUB_VOICES: usize = 8;

#[derive(Clone, Copy, Debug)]
pub struct ShaperParams {
    pub attack_sec: f32,
    pub cutoff_hz: f32,
    pub resonance: f32,
    pub bass_db: f32,
    pub air_db: f32,
    pub vibrato: f32,
    pub tremolo: f32,
    pub mod_rate_hz: f32,
    pub width: f32,
    pub sub_level: f32,
    pub crush: f32,
}

impl Default for ShaperParams {
    fn default() -> Self {
        Self {
            attack_sec: 0.0,
            cutoff_hz: 20_000.0,
            resonance: 0.0,
            bass_db: 0.0,
            air_db: 0.0,
            vibrato: 0.0,
            tremolo: 0.0,
            mod_rate_hz: 4.5,
            width: 1.0,
            sub_level: 0.0,
            crush: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct BiquadCoeffs {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl BiquadCoeffs {
    fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
        }
    }

    fn low_shelf(sr: f32, freq_hz: f32, gain_db: f32) -> Self {
        let a = 10.0_f32.powf(gain_db / 40.0);
        let w0 = TAU * (freq_hz.clamp(20.0, sr * 0.45) / sr);
        let cos_w = w0.cos();
        let sin_w = w0.sin();
        let alpha = sin_w * 0.5 * std::f32::consts::SQRT_2;
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;

        let b0 = a * ((a + 1.0) - (a - 1.0) * cos_w + two_sqrt_a_alpha);
        let b1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w);
        let b2 = a * ((a + 1.0) - (a - 1.0) * cos_w - two_sqrt_a_alpha);
        let a0 = (a + 1.0) + (a - 1.0) * cos_w + two_sqrt_a_alpha;
        let a1 = -2.0 * ((a - 1.0) + (a + 1.0) * cos_w);
        let a2 = (a + 1.0) + (a - 1.0) * cos_w - two_sqrt_a_alpha;
        let inv = if a0.abs() > 1e-6 { 1.0 / a0 } else { 1.0 };
        Self {
            b0: b0 * inv,
            b1: b1 * inv,
            b2: b2 * inv,
            a1: a1 * inv,
            a2: a2 * inv,
        }
    }

    fn high_shelf(sr: f32, freq_hz: f32, gain_db: f32) -> Self {
        let a = 10.0_f32.powf(gain_db / 40.0);
        let w0 = TAU * (freq_hz.clamp(20.0, sr * 0.45) / sr);
        let cos_w = w0.cos();
        let sin_w = w0.sin();
        let alpha = sin_w * 0.5 * std::f32::consts::SQRT_2;
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;

        let b0 = a * ((a + 1.0) + (a - 1.0) * cos_w + two_sqrt_a_alpha);
        let b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w);
        let b2 = a * ((a + 1.0) + (a - 1.0) * cos_w - two_sqrt_a_alpha);
        let a0 = (a + 1.0) - (a - 1.0) * cos_w + two_sqrt_a_alpha;
        let a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cos_w);
        let a2 = (a + 1.0) - (a - 1.0) * cos_w - two_sqrt_a_alpha;
        let inv = if a0.abs() > 1e-6 { 1.0 / a0 } else { 1.0 };
        Self {
            b0: b0 * inv,
            b1: b1 * inv,
            b2: b2 * inv,
            a1: a1 * inv,
            a2: a2 * inv,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct BiquadState {
    z1: f32,
    z2: f32,
}

impl BiquadState {
    #[inline]
    fn process(&mut self, x: f32, c: &BiquadCoeffs) -> f32 {
        let y = c.b0 * x + self.z1;
        self.z1 = c.b1 * x - c.a1 * y + self.z2;
        self.z2 = c.b2 * x - c.a2 * y;
        if !y.is_finite() {
            self.z1 = 0.0;
            self.z2 = 0.0;
            0.0
        } else {
            y
        }
    }

    fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct SubVoice {
    active: bool,
    releasing: bool,
    note: u8,
    age: u64,
    phase: f32,
    freq: f32,
    vel: f32,
    env: f32,
}

/// Zero-allocation global instrument shaper placed directly after sound synthesis
/// and before the FX rack (Drive -> GP-5 IR -> Chorus -> Delay -> Reverb -> Master).
/// Provides: Attack Swell, TPT SVF Filter (Cutoff + Reso), Bass/Air Shelving EQ,
/// Vibrato, Tremolo, Shared LFO Rate, Stereo Width, Sub-Octave Layer & Lo-Fi Crush.
pub struct InstrumentShaper {
    sample_rate: f32,
    // MIDI-gated attack swell
    held_mask: u128,
    attack_env: f32,
    // TPT SVF low-pass filter state
    svf_ic1_l: f32,
    svf_ic2_l: f32,
    svf_ic1_r: f32,
    svf_ic2_r: f32,
    // Bass & Air shelf EQ
    last_bass_db: f32,
    last_air_db: f32,
    bass_coeffs: BiquadCoeffs,
    air_coeffs: BiquadCoeffs,
    bass_l: BiquadState,
    bass_r: BiquadState,
    air_l: BiquadState,
    air_r: BiquadState,
    // Shared LFO for Vibrato & Tremolo
    lfo_phase: f32,
    vib_buf_l: Vec<f32>,
    vib_buf_r: Vec<f32>,
    vib_pos: usize,
    // Stack-allocated sub-octave synthesizer
    sub_voices: [SubVoice; MAX_SUB_VOICES],
    sub_age: u64,
    sub_lp: f32,
    // Lo-fi bitcrush / sample-rate reducer
    crush_accum: f32,
    crush_hold_l: f32,
    crush_hold_r: f32,
}

impl InstrumentShaper {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8000.0);
        let vib_len = ((sr * 0.025) as usize).max(1024);
        Self {
            sample_rate: sr,
            held_mask: 0,
            attack_env: 1.0,
            svf_ic1_l: 0.0,
            svf_ic2_l: 0.0,
            svf_ic1_r: 0.0,
            svf_ic2_r: 0.0,
            last_bass_db: 0.0,
            last_air_db: 0.0,
            bass_coeffs: BiquadCoeffs::identity(),
            air_coeffs: BiquadCoeffs::identity(),
            bass_l: BiquadState::default(),
            bass_r: BiquadState::default(),
            air_l: BiquadState::default(),
            air_r: BiquadState::default(),
            lfo_phase: 0.0,
            vib_buf_l: vec![0.0; vib_len],
            vib_buf_r: vec![0.0; vib_len],
            vib_pos: 0,
            sub_voices: [SubVoice::default(); MAX_SUB_VOICES],
            sub_age: 0,
            sub_lp: 0.0,
            crush_accum: 0.0,
            crush_hold_l: 0.0,
            crush_hold_r: 0.0,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        let sr = sample_rate.max(8000.0);
        self.sample_rate = sr;
        let vib_len = ((sr * 0.025) as usize).max(1024);
        self.vib_buf_l.resize(vib_len, 0.0);
        self.vib_buf_r.resize(vib_len, 0.0);
        self.last_bass_db = f32::NAN;
        self.last_air_db = f32::NAN;
        self.reset();
    }

    pub fn reset(&mut self) {
        self.held_mask = 0;
        self.attack_env = 1.0;
        self.svf_ic1_l = 0.0;
        self.svf_ic2_l = 0.0;
        self.svf_ic1_r = 0.0;
        self.svf_ic2_r = 0.0;
        self.bass_l.reset();
        self.bass_r.reset();
        self.air_l.reset();
        self.air_r.reset();
        self.lfo_phase = 0.0;
        self.vib_buf_l.fill(0.0);
        self.vib_buf_r.fill(0.0);
        self.vib_pos = 0;
        self.sub_voices = [SubVoice::default(); MAX_SUB_VOICES];
        self.sub_lp = 0.0;
        self.crush_accum = 0.0;
        self.crush_hold_l = 0.0;
        self.crush_hold_r = 0.0;
    }

    pub fn all_notes_off(&mut self) {
        self.held_mask = 0;
        self.attack_env = 1.0;
        for v in &mut self.sub_voices {
            if v.active {
                v.releasing = true;
            }
        }
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        let was_empty = self.held_mask == 0;
        self.held_mask |= 1u128 << (note.min(127) as u32);
        if was_empty {
            self.attack_env = 0.0;
        }

        // Allocate stack sub-octave voice (reuse same note, inactive, or oldest)
        let mut slot = 0usize;
        let mut oldest_age = u64::MAX;
        let mut found = false;
        for (i, v) in self.sub_voices.iter().enumerate() {
            if v.active && v.note == note {
                slot = i;
                break;
            }
            if !v.active && !found {
                slot = i;
                found = true;
                oldest_age = 0;
            } else if !found && v.age < oldest_age {
                oldest_age = v.age;
                slot = i;
            }
        }
        self.sub_age = self.sub_age.wrapping_add(1);
        let sub_note = note.saturating_sub(12);
        let freq = 440.0 * 2.0_f32.powf((sub_note as f32 - 69.0) / 12.0);
        self.sub_voices[slot] = SubVoice {
            active: true,
            releasing: false,
            note,
            age: self.sub_age,
            phase: 0.0,
            freq: freq.clamp(20.0, 2000.0),
            vel: velocity.clamp(0.0, 1.0),
            env: 0.0,
        };
    }

    pub fn note_off(&mut self, note: u8) {
        self.held_mask &= !(1u128 << (note.min(127) as u32));
        for v in &mut self.sub_voices {
            if v.active && v.note == note {
                v.releasing = true;
            }
        }
    }

    #[inline]
    fn read_vib(buf: &[f32], write_pos: usize, delay_samples: f32) -> f32 {
        let len = buf.len();
        let len_f = len as f32;
        let mut rp = write_pos as f32 - delay_samples;
        while rp < 0.0 {
            rp += len_f;
        }
        let i0 = (rp as usize) % len;
        let i1 = (i0 + 1) % len;
        let frac = rp - rp.floor();
        buf[i0] + (buf[i1] - buf[i0]) * frac
    }

    #[inline]
    pub fn process_sample(&mut self, in_l: f32, in_r: f32, p: &ShaperParams) -> (f32, f32) {
        let sr = self.sample_rate;
        let mut l = in_l;
        let mut r = in_r;

        // 1. Sub-Octave Layer (before filter/EQ/mod so it glues naturally with the instrument)
        let sub_amt = p.sub_level.clamp(0.0, 1.0);
        if sub_amt >= 0.002 {
            let mut sub_sum = 0.0_f32;
            let atk_step = 1.0 / (0.012 * sr);
            let rel_coeff = 1.0 - (-1.0 / (0.18 * sr)).exp();
            for v in &mut self.sub_voices {
                if !v.active {
                    continue;
                }
                if v.releasing {
                    v.env -= v.env * rel_coeff;
                    if v.env < 0.0008 {
                        v.active = false;
                        v.env = 0.0;
                        continue;
                    }
                } else {
                    v.env = (v.env + atk_step).min(1.0);
                }
                v.phase = (v.phase + v.freq / sr) % 1.0;
                let sine = (v.phase * TAU).sin();
                let tri = {
                    let t = v.phase * 4.0;
                    if t < 1.0 {
                        t
                    } else if t < 3.0 {
                        2.0 - t
                    } else {
                        t - 4.0
                    }
                };
                sub_sum += (sine * 0.8 + tri * 0.2) * v.env * v.vel;
            }
            let lp_a = 1.0 - (-TAU * 360.0 / sr).exp();
            self.sub_lp += lp_a * (sub_sum - self.sub_lp);
            let sub_out = (self.sub_lp * sub_amt * 0.45).clamp(-1.0, 1.0);
            l += sub_out;
            r += sub_out;
        } else {
            for v in &mut self.sub_voices {
                if v.active {
                    v.phase = (v.phase + v.freq / sr) % 1.0;
                    if v.releasing {
                        v.env *= 0.99;
                        if v.env < 0.001 {
                            v.active = false;
                        }
                    } else {
                        v.env = 1.0;
                    }
                }
            }
        }

        // 2. MIDI-Gated Attack Swell
        if p.attack_sec >= 0.002 {
            let step = 1.0 / (p.attack_sec.clamp(0.002, 0.8) * sr);
            self.attack_env = (self.attack_env + step).min(1.0);
            let g = self.attack_env * self.attack_env;
            l *= g;
            r *= g;
        } else {
            self.attack_env = 1.0;
        }

        // 3. Stereo TPT 12 dB/oct State-Variable Low-Pass Filter
        let fc = p.cutoff_hz.clamp(80.0, 20_000.0);
        let res = p.resonance.clamp(0.0, 0.90);
        if fc <= 19_500.0 || res >= 0.01 {
            let fc_clamped = fc.min(sr * 0.44);
            let g = (PI * fc_clamped / sr).tan().clamp(0.0005, 50.0);
            let k = (2.0 - 1.85 * res).clamp(0.15, 2.0);
            let a1 = 1.0 / (1.0 + g * (g + k));
            let a2 = g * a1;
            let a3 = g * a2;

            let v3_l = l - self.svf_ic2_l;
            let v1_l = a1 * self.svf_ic1_l + a2 * v3_l;
            let v2_l = self.svf_ic2_l + a2 * self.svf_ic1_l + a3 * v3_l;
            self.svf_ic1_l = 2.0 * v1_l - self.svf_ic1_l;
            self.svf_ic2_l = 2.0 * v2_l - self.svf_ic2_l;
            if !self.svf_ic1_l.is_finite() || !self.svf_ic2_l.is_finite() {
                self.svf_ic1_l = 0.0;
                self.svf_ic2_l = 0.0;
                l = 0.0;
            } else {
                l = v2_l.clamp(-8.0, 8.0);
            }

            let v3_r = r - self.svf_ic2_r;
            let v1_r = a1 * self.svf_ic1_r + a2 * v3_r;
            let v2_r = self.svf_ic2_r + a2 * self.svf_ic1_r + a3 * v3_r;
            self.svf_ic1_r = 2.0 * v1_r - self.svf_ic1_r;
            self.svf_ic2_r = 2.0 * v2_r - self.svf_ic2_r;
            if !self.svf_ic1_r.is_finite() || !self.svf_ic2_r.is_finite() {
                self.svf_ic1_r = 0.0;
                self.svf_ic2_r = 0.0;
                r = 0.0;
            } else {
                r = v2_r.clamp(-8.0, 8.0);
            }
        }

        // 4. Bass Low-Shelf EQ (140 Hz)
        if p.bass_db.abs() >= 0.05 {
            if (p.bass_db - self.last_bass_db).abs() > 0.02 || !self.last_bass_db.is_finite() {
                self.bass_coeffs = BiquadCoeffs::low_shelf(sr, 140.0, p.bass_db.clamp(-12.0, 12.0));
                self.last_bass_db = p.bass_db;
            }
            l = self.bass_l.process(l, &self.bass_coeffs);
            r = self.bass_r.process(r, &self.bass_coeffs);
        }

        // 5. Air High-Shelf EQ (4500 Hz)
        if p.air_db.abs() >= 0.05 {
            if (p.air_db - self.last_air_db).abs() > 0.02 || !self.last_air_db.is_finite() {
                self.air_coeffs = BiquadCoeffs::high_shelf(sr, 4500.0, p.air_db.clamp(-12.0, 12.0));
                self.last_air_db = p.air_db;
            }
            l = self.air_l.process(l, &self.air_coeffs);
            r = self.air_r.process(r, &self.air_coeffs);
        }

        // 6. Shared LFO for Vibrato & Tremolo
        let vib = p.vibrato.clamp(0.0, 1.0);
        let trem = p.tremolo.clamp(0.0, 1.0);
        let rate = p.mod_rate_hz.clamp(0.3, 12.0);
        let lfo = (self.lfo_phase * TAU).sin();
        if vib >= 0.002 || trem >= 0.002 {
            self.lfo_phase = (self.lfo_phase + rate / sr) % 1.0;
        }

        // Vibrato via fractional stereo delay line (keeps working seamlessly on SF2 & Sampler!)
        if vib >= 0.002 {
            let len = self.vib_buf_l.len();
            self.vib_buf_l[self.vib_pos] = l;
            self.vib_buf_r[self.vib_pos] = r;
            let delay_ms = 5.0 + lfo * 3.5 * vib;
            let delay_samp = (delay_ms * 0.001 * sr).clamp(1.0, (len - 2) as f32);
            l = Self::read_vib(&self.vib_buf_l, self.vib_pos, delay_samp);
            r = Self::read_vib(&self.vib_buf_r, self.vib_pos, delay_samp);
            self.vib_pos = (self.vib_pos + 1) % len;
        }

        // Tremolo amplitude modulation
        if trem >= 0.002 {
            let mod_gain = 1.0 - trem * 0.45 * (1.0 - lfo);
            l *= mod_gain;
            r *= mod_gain;
        }

        // 7. Lo-Fi Bitcrush & Sample-Rate Reduction
        let crush = p.crush.clamp(0.0, 1.0);
        if crush >= 0.005 {
            let hold_samples = 1.0 + crush * crush * 28.0;
            self.crush_accum += 1.0;
            if self.crush_accum >= hold_samples {
                self.crush_accum -= hold_samples;
                let bits = 16.0 - 12.5 * crush;
                let levels = 2.0_f32.powf(bits).max(4.0);
                self.crush_hold_l = (l * levels).round() / levels;
                self.crush_hold_r = (r * levels).round() / levels;
            }
            let wet = (crush * 4.0).min(1.0);
            l = l * (1.0 - wet) + self.crush_hold_l * wet;
            r = r * (1.0 - wet) + self.crush_hold_r * wet;
        }

        // 8. Mid / Side Stereo Width (0% mono, 100% original, 200% super wide)
        let width = p.width.clamp(0.0, 2.0);
        if (width - 1.0).abs() > 0.005 {
            let mid = 0.5 * (l + r);
            let side = 0.5 * (l - r) * width;
            l = mid + side;
            r = mid - side;
        }

        (l, r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn energy_diff(a: &[(f32, f32)], b: &[(f32, f32)]) -> f32 {
        a.iter()
            .zip(b.iter())
            .map(|(&(al, ar), &(bl, br))| (al - bl).abs() + (ar - br).abs())
            .sum::<f32>()
            / (a.len() as f32 * 2.0)
    }

    #[test]
    fn shaper_transparent_at_defaults_and_shapes_signal_when_active() {
        let sr = 48_000.0;
        let n = 1024usize;
        let dry: Vec<(f32, f32)> = (0..n)
            .map(|i| {
                let t = i as f32 / sr;
                let s1 = (t * TAU * 440.0).sin() * 0.4;
                let s2 = (t * TAU * 2200.0).sin() * 0.25;
                (s1 + s2, s1 * 0.6 - s2 * 0.5)
            })
            .collect();

        // Neutral defaults must be essentially bit-transparent
        let mut shaper = InstrumentShaper::new(sr);
        let def = ShaperParams::default();
        let out_def: Vec<(f32, f32)> = dry
            .iter()
            .map(|&(l, r)| shaper.process_sample(l, r, &def))
            .collect();
        let diff_def = energy_diff(&dry, &out_def);
        assert!(
            diff_def < 1e-4,
            "Expected transparent defaults, got mean diff {diff_def}"
        );

        let cases: Vec<(&str, ShaperParams)> = vec![
            (
                "attack",
                ShaperParams {
                    attack_sec: 0.25,
                    ..def
                },
            ),
            (
                "filter",
                ShaperParams {
                    cutoff_hz: 600.0,
                    resonance: 0.6,
                    ..def
                },
            ),
            (
                "bass",
                ShaperParams {
                    bass_db: 9.0,
                    ..def
                },
            ),
            (
                "air",
                ShaperParams {
                    air_db: -9.0,
                    ..def
                },
            ),
            (
                "vibrato",
                ShaperParams {
                    vibrato: 0.8,
                    mod_rate_hz: 6.0,
                    ..def
                },
            ),
            (
                "tremolo",
                ShaperParams {
                    tremolo: 0.85,
                    mod_rate_hz: 7.0,
                    ..def
                },
            ),
            (
                "width",
                ShaperParams {
                    width: 0.0,
                    ..def
                },
            ),
            (
                "sub",
                ShaperParams {
                    sub_level: 0.8,
                    ..def
                },
            ),
            (
                "crush",
                ShaperParams {
                    crush: 0.7,
                    ..def
                },
            ),
        ];

        for (name, params) in cases {
            let mut s = InstrumentShaper::new(sr);
            s.note_on(60, 0.9);
            let out: Vec<(f32, f32)> = dry
                .iter()
                .map(|&(l, r)| {
                    let (ol, or) = s.process_sample(l, r, &params);
                    assert!(
                        ol.is_finite() && or.is_finite(),
                        "Shaper '{name}' produced non-finite output"
                    );
                    (ol, or)
                })
                .collect();
            let d = energy_diff(&dry, &out);
            assert!(
                d > 0.01,
                "Shaper '{name}' did not audibly alter the signal (diff={d})"
            );
        }
    }
}
