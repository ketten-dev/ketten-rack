use crate::convolver::{read_wav_stereo, read_wav_stereo_from_bytes, resample_linear};
use hound::{SampleFormat, WavSpec, WavWriter};
use std::f32::consts::{PI, TAU};
use std::path::Path;

pub const MAX_SAMPLER_VOICES: usize = 16;
const MAX_REC_SECONDS: f32 = 10.0;

const NOTE_NAMES: [&str; 12] = [
    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
];

/// Converts MIDI note number (e.g. 48) to human-readable name (e.g. "C3").
pub fn midi_note_name(note: u8) -> String {
    let name = NOTE_NAMES[(note % 12) as usize];
    let octave = (note as i32 / 12) - 1;
    format!("{name}{octave}")
}

#[derive(Clone, Debug)]
pub struct SampleBuffer {
    pub name: String,
    pub path: String,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub sample_rate: f32,
    pub detected_root: u8,
    pub detected_hz: f32,
}

impl SampleBuffer {
    pub fn length_secs(&self) -> f32 {
        if self.sample_rate <= 0.0 {
            0.0
        } else {
            self.left.len() as f32 / self.sample_rate
        }
    }
}

/// Detects fundamental vocal/instrument pitch via normalized autocorrelation over 65..880 Hz.
/// Falls back cleanly to `(48, 130.81)` (`C3`) if the signal is quiet or unpitched.
pub fn detect_pitch_midi(samples: &[f32], sample_rate: f32) -> (u8, f32) {
    let sr = sample_rate.max(8000.0);
    if samples.len() < 1024 {
        return (48, 130.81);
    }

    // Take a stable slice from the middle of the sample (up to 4096 samples)
    let win_len = samples.len().min(4096);
    let start = (samples.len() - win_len) / 2;
    let slice = &samples[start..start + win_len];

    let min_lag = (sr / 880.0).floor().max(8.0) as usize;
    let max_lag = (sr / 65.0).ceil().min((win_len / 2) as f32) as usize;
    if max_lag <= min_lag + 2 {
        return (48, 130.81);
    }

    // Remove DC offset for clean autocorrelation
    let mean = slice.iter().copied().sum::<f32>() / slice.len() as f32;
    let centered: Vec<f32> = slice.iter().map(|s| s - mean).collect();

    let energy0: f64 = centered.iter().map(|&x| (x as f64) * (x as f64)).sum();
    if energy0 < 1e-4 {
        return (48, 130.81);
    }

    let n = centered.len();
    let mut best_lag = 0usize;
    let mut best_corr = 0.0_f64;

    // Normalized autocorrelation: corr(lag) = sum x[i]*x[i+lag] / sqrt(e1 * e2)
    let mut corrs = vec![0.0_f64; max_lag + 2];
    for lag in min_lag..=max_lag {
        let len = n - lag;
        let mut sum = 0.0_f64;
        let mut e1 = 0.0_f64;
        let mut e2 = 0.0_f64;
        for i in 0..len {
            let a = centered[i] as f64;
            let b = centered[i + lag] as f64;
            sum += a * b;
            e1 += a * a;
            e2 += b * b;
        }
        let denom = (e1 * e2).sqrt();
        let c = if denom > 1e-9 { sum / denom } else { 0.0 };
        corrs[lag] = c;
        if c > best_corr {
            best_corr = c;
            best_lag = lag;
        }
    }

    if best_corr < 0.35 || best_lag == 0 {
        return (48, 130.81);
    }

    // Prefer the shortest lag whose local peak reaches >= 92% of the global maximum
    // (avoids octave-down doubling errors on rich vocal hums).
    let thresh = best_corr * 0.92;
    let mut chosen_lag = best_lag;
    for lag in (min_lag + 1)..max_lag {
        if corrs[lag] >= thresh && corrs[lag] >= corrs[lag - 1] && corrs[lag] >= corrs[lag + 1] {
            chosen_lag = lag;
            break;
        }
    }

    // Parabolic interpolation around chosen lag for sub-sample frequency accuracy
    let c_prev = corrs[chosen_lag.saturating_sub(1)];
    let c_curr = corrs[chosen_lag];
    let c_next = corrs[(chosen_lag + 1).min(max_lag)];
    let denom = 2.0 * (2.0 * c_curr - c_prev - c_next);
    let lag_f = if denom.abs() > 1e-9 {
        (chosen_lag as f64 + (c_prev - c_next) / denom).max(min_lag as f64)
    } else {
        chosen_lag as f64
    };

    let hz = (sr as f64 / lag_f).clamp(65.0, 880.0) as f32;
    let midi = (69.0 + 12.0 * (hz / 440.0).log2()).round().clamp(36.0, 84.0) as u8;
    (midi, hz)
}

/// Returns peak absolute sample amplitude across both channels.
pub fn buffer_peak(left: &[f32], right: &[f32]) -> f32 {
    left.iter()
        .chain(right.iter())
        .map(|s| s.abs())
        .fold(0.0_f32, f32::max)
}

/// Trims leading/trailing silence below `0.008`, applies smooth 2ms/5ms fades, and normalizes peak to `0.90`.
pub fn trim_and_normalize(left: &[f32], right: &[f32], sample_rate: f32) -> (Vec<f32>, Vec<f32>) {
    let len = left.len().min(right.len());
    if len == 0 {
        return (vec![0.0; 128], vec![0.0; 128]);
    }
    let threshold = 0.008_f32;
    let first = (0..len).find(|&i| left[i].abs().max(right[i].abs()) >= threshold);
    let last = (0..len)
        .rev()
        .find(|&i| left[i].abs().max(right[i].abs()) >= threshold);

    let (start, end) = match (first, last) {
        (Some(s), Some(e)) if e > s + 64 => (s, e + 1),
        _ => (0, len),
    };

    let mut out_l = left[start..end].to_vec();
    let mut out_r = right[start..end].to_vec();

    let fade_in = ((sample_rate * 0.002) as usize).min(out_l.len() / 4);
    for i in 0..fade_in {
        let g = i as f32 / fade_in.max(1) as f32;
        out_l[i] *= g;
        out_r[i] *= g;
    }
    let fade_out = ((sample_rate * 0.005) as usize).min(out_l.len() / 4);
    let n = out_l.len();
    for i in 0..fade_out {
        let g = 1.0 - (i as f32 / fade_out.max(1) as f32);
        out_l[n - fade_out + i] *= g;
        out_r[n - fade_out + i] *= g;
    }

    let peak = out_l
        .iter()
        .chain(out_r.iter())
        .map(|s| s.abs())
        .fold(0.0_f32, f32::max);
    if peak > 1e-5 {
        let gain = 0.90 / peak;
        for s in &mut out_l {
            *s = (*s * gain).clamp(-1.0, 1.0);
        }
        for s in &mut out_r {
            *s = (*s * gain).clamp(-1.0, 1.0);
        }
    }

    (out_l, out_r)
}

pub fn build_sample_from_pcm(
    name: &str,
    raw_l: &[f32],
    raw_r: &[f32],
    rec_sr: f32,
    target_sr: f32,
) -> SampleBuffer {
    let l_res = resample_linear(raw_l, rec_sr.max(8000.0) as u32, target_sr);
    let r_res = resample_linear(raw_r, rec_sr.max(8000.0) as u32, target_sr);
    let (left, right) = trim_and_normalize(&l_res, &r_res, target_sr);
    let mono: Vec<f32> = left
        .iter()
        .zip(right.iter())
        .map(|(a, b)| 0.5 * (a + b))
        .collect();
    let (detected_root, detected_hz) = detect_pitch_midi(&mono, target_sr);
    SampleBuffer {
        name: name.to_string(),
        path: String::new(),
        left,
        right,
        sample_rate: target_sr.max(8000.0),
        detected_root,
        detected_hz,
    }
}

pub fn load_wav_sample_from_bytes(
    name: &str,
    bytes: &[u8],
    target_sr: f32,
) -> Result<SampleBuffer, String> {
    let (raw_l, raw_r, src_sr, _) = read_wav_stereo_from_bytes(bytes)?;
    Ok(build_sample_from_pcm(name, &raw_l, &raw_r, src_sr as f32, target_sr))
}

pub fn load_wav_sample(path: &Path, target_sr: f32) -> Result<SampleBuffer, String> {
    let (raw_l, raw_r, src_sr, _) = read_wav_stereo(path)?;
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Sample".to_string());
    let mut buf = build_sample_from_pcm(&name, &raw_l, &raw_r, src_sr as f32, target_sr);
    buf.path = path.to_string_lossy().to_string();
    Ok(buf)
}

pub fn save_wav_sample(
    path: &Path,
    left: &[f32],
    right: &[f32],
    sample_rate: u32,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Kan samples map niet maken: {e}"))?;
    }
    let spec = WavSpec {
        channels: 2,
        sample_rate: sample_rate.max(8000),
        bits_per_sample: 24,
        sample_format: SampleFormat::Int,
    };
    let mut writer =
        WavWriter::create(path, spec).map_err(|e| format!("Kan WAV niet schrijven: {e}"))?;
    let scale = 8_388_607.0_f32;
    let len = left.len().min(right.len());
    for i in 0..len {
        let l = (left[i].clamp(-1.0, 1.0) * scale) as i32;
        let r = (right[i].clamp(-1.0, 1.0) * scale) as i32;
        writer
            .write_sample(l)
            .map_err(|e| format!("WAV schrijffout: {e}"))?;
        writer
            .write_sample(r)
            .map_err(|e| format!("WAV schrijffout: {e}"))?;
    }
    writer
        .finalize()
        .map_err(|e| format!("WAV finalize fout: {e}"))
}

/// Generates a warm 1.6 s synthetic vocal "Ooh" hum at C3 (130.81 Hz, MIDI 48)
/// so the Stem Sampler is immediately playable before recording a custom voice take.
pub fn create_default_hum_sample(sample_rate: f32) -> SampleBuffer {
    let sr = sample_rate.max(8000.0);
    let len = (sr * 1.6) as usize;
    let f0 = 130.8128_f32; // C3
    let mut left = Vec::with_capacity(len);
    let mut right = Vec::with_capacity(len);
    let mut phase = 0.0_f32;
    let mut phase_det = 0.0_f32;

    for i in 0..len {
        let t = i as f32 / sr;
        let vib = (t * TAU * 4.8).sin() * 0.0045 * (t / 0.35).min(1.0);
        phase = (phase + (f0 * (1.0 + vib)) / sr) % 1.0;
        phase_det = (phase_det + (f0 * 1.0025 * (1.0 + vib)) / sr) % 1.0;

        // Soft vocal "Ooh" formant harmonic blend (warm fundamental + 2nd/3rd/4th)
        let v1 = (phase * TAU).sin() * 0.62
            + (phase * TAU * 2.0).sin() * 0.28
            + (phase * TAU * 3.0).sin() * 0.20
            + (phase * TAU * 4.0).sin() * 0.09
            + (phase * TAU * 5.0).sin() * 0.04;
        let v2 = (phase_det * TAU).sin() * 0.62
            + (phase_det * TAU * 2.0).sin() * 0.28
            + (phase_det * TAU * 3.0).sin() * 0.18
            + (phase_det * TAU * 4.0).sin() * 0.08;

        let atk = (t / 0.06).min(1.0);
        let rel = ((1.6 - t) / 0.14).clamp(0.0, 1.0);
        let env = atk * rel * 0.78;
        left.push(v1 * env);
        right.push((v1 * 0.45 + v2 * 0.55) * env);
    }

    SampleBuffer {
        name: "Ketten Hum (C3)".to_string(),
        path: String::new(),
        left,
        right,
        sample_rate: sr,
        detected_root: 48,
        detected_hz: 130.81,
    }
}

#[derive(Clone)]
struct SamplerVoice {
    active: bool,
    note: u8,
    velocity: f32,
    held_by_key: bool,
    held_by_sustain: bool,
    releasing: bool,
    age: u64,
    pos: f64,
    env: f32,
    attack_env: f32,
    lp_l: f32,
    lp_r: f32,
    pan_l: f32,
    pan_r: f32,
}

impl Default for SamplerVoice {
    fn default() -> Self {
        Self {
            active: false,
            note: 48,
            velocity: 0.0,
            held_by_key: false,
            held_by_sustain: false,
            releasing: false,
            age: 0,
            pos: 0.0,
            env: 0.0,
            attack_env: 0.0,
            lp_l: 0.0,
            lp_r: 0.0,
            pan_l: 0.707,
            pan_r: 0.707,
        }
    }
}

#[inline]
fn read_cubic_hermite(buf: &[f32], pos: f64) -> f32 {
    let len = buf.len();
    if len == 0 {
        return 0.0;
    }
    let idx = pos.floor() as isize;
    let t = (pos - idx as f64) as f32;

    let sample = |i: isize| -> f32 {
        if i < 0 {
            buf[0]
        } else if (i as usize) >= len {
            buf[len - 1]
        } else {
            buf[i as usize]
        }
    };

    let y0 = sample(idx - 1);
    let y1 = sample(idx);
    let y2 = sample(idx + 1);
    let y3 = sample(idx + 2);

    // 4-point Catmull-Rom / Cubic Hermite interpolation
    let c0 = y1;
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * t + c2) * t + c1) * t + c0
}

/// 16-voice chromatic voice/WAV sampler with pre-allocated 10 s stereo recorder and crossfaded looping.
/// Zero allocations inside `process_sample`.
pub struct VoiceSampler {
    sample_rate: f32,
    sample: SampleBuffer,
    voices: Vec<SamplerVoice>,
    root_note: u8,
    loop_enabled: bool,
    sustain: bool,
    pitch_bend_semitones: f32,
    age_counter: u64,
    // Pre-allocated 10-second stereo recording buffer
    rec_l: Vec<f32>,
    rec_r: Vec<f32>,
    rec_len: usize,
    recording: bool,
}

impl VoiceSampler {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8000.0);
        let max_rec = (sr * MAX_REC_SECONDS) as usize;
        Self {
            sample_rate: sr,
            sample: create_default_hum_sample(sr),
            voices: vec![SamplerVoice::default(); MAX_SAMPLER_VOICES],
            root_note: 48,
            loop_enabled: true,
            sustain: false,
            pitch_bend_semitones: 0.0,
            age_counter: 0,
            rec_l: vec![0.0; max_rec],
            rec_r: vec![0.0; max_rec],
            rec_len: 0,
            recording: false,
        }
    }

    pub fn set_sample_rate(&mut self, sr: f32) {
        let sr = sr.max(8000.0);
        self.sample_rate = sr;
        let max_rec = (sr * MAX_REC_SECONDS) as usize;
        if self.rec_l.len() != max_rec {
            self.rec_l.resize(max_rec, 0.0);
            self.rec_r.resize(max_rec, 0.0);
            self.rec_len = 0;
            self.recording = false;
        }
    }

    pub fn reset(&mut self) {
        for v in &mut self.voices {
            *v = SamplerVoice::default();
        }
        self.sustain = false;
        self.pitch_bend_semitones = 0.0;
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

    pub fn swap_sample(&mut self, sample: SampleBuffer) {
        self.all_notes_off();
        self.sample = sample;
        for v in &mut self.voices {
            v.active = false;
        }
    }

    pub fn set_root_note(&mut self, root: u8) {
        self.root_note = root.clamp(24, 96);
    }

    pub fn set_loop_enabled(&mut self, enabled: bool) {
        self.loop_enabled = enabled;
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

    pub fn start_recording(&mut self) {
        self.rec_len = 0;
        self.recording = true;
    }

    /// Feeds one stereo input sample while recording. Returns `true` if the 10 s buffer just filled up.
    #[inline]
    pub fn feed_recording(&mut self, in_l: f32, in_r: f32) -> bool {
        if !self.recording {
            return false;
        }
        if self.rec_len < self.rec_l.len() {
            self.rec_l[self.rec_len] = in_l;
            self.rec_r[self.rec_len] = in_r;
            self.rec_len += 1;
            if self.rec_len >= self.rec_l.len() {
                self.recording = false;
                return true;
            }
        }
        false
    }

    /// Stops recording and returns the captured stereo take (if any audio was recorded).
    pub fn take_recorded_take(&mut self) -> Option<(Vec<f32>, Vec<f32>, f32)> {
        self.recording = false;
        if self.rec_len < (self.sample_rate * 0.05) as usize {
            self.rec_len = 0;
            return None;
        }
        let n = self.rec_len;
        self.rec_len = 0;
        Some((self.rec_l[..n].to_vec(), self.rec_r[..n].to_vec(), self.sample_rate))
    }

    pub fn is_recording(&self) -> bool {
        self.recording
    }

    pub fn recording_seconds(&self) -> f32 {
        self.rec_len as f32 / self.sample_rate.max(8000.0)
    }

    pub fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        let vel = velocity.clamp(0.0, 1.0);
        if vel <= 0.0001 {
            self.note_off(note);
            return;
        }
        if self.sample.left.is_empty() {
            return;
        }

        self.age_counter += 1;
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
                        let sa = a.env + if a.releasing { 0.0 } else { 0.5 };
                        let sb = b.env + if b.releasing { 0.0 } else { 0.5 };
                        sa.partial_cmp(&sb)
                            .unwrap_or(std::cmp::Ordering::Equal)
                            .then_with(|| a.age.cmp(&b.age))
                    })
                    .map(|(i, _)| i)
                    .unwrap_or(0)
            });

        let norm_note = ((note as f32 - 36.0) / 48.0).clamp(0.0, 1.0);
        let pan = (norm_note - 0.5) * 0.55;
        let pan_angle = (pan + 1.0) * 0.25 * PI;

        let v = &mut self.voices[idx];
        v.active = true;
        v.note = note;
        v.velocity = vel;
        v.held_by_key = true;
        v.held_by_sustain = self.sustain;
        v.releasing = false;
        v.age = self.age_counter;
        v.pos = 0.0;
        v.env = 1.0;
        v.attack_env = 0.0;
        v.lp_l = 0.0;
        v.lp_r = 0.0;
        v.pan_l = pan_angle.cos();
        v.pan_r = pan_angle.sin();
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
        tone: f32,
        attack_knob: f32,
        release_seconds: f32,
        level: f32,
    ) -> (f32, f32) {
        let len = self.sample.left.len();
        if len < 4 {
            return (0.0, 0.0);
        }

        let sr = self.sample_rate;
        let sr_ratio = (self.sample.sample_rate / sr) as f64;
        let tone = tone.clamp(0.0, 1.0);
        let atk_s = 0.002 + attack_knob.clamp(0.0, 1.0) * 0.318;
        let atk_step = 1.0 / (atk_s * sr).max(1.0);
        let rel_coeff = (-5.2 / (release_seconds.clamp(0.05, 4.5) * sr)).exp();

        let cut_hz = (500.0 + tone * 14_500.0).clamp(300.0, sr * 0.45);
        let lp_alpha = 1.0 - (-TAU * cut_hz / sr).exp();

        let can_loop = self.loop_enabled && (len as f32) > self.sample.sample_rate * 0.25;
        let loop_start = (len as f64) * 0.25;
        let loop_end = (len as f64) * 0.80;
        let xfade_len = ((self.sample.sample_rate * 0.030) as f64)
            .min((loop_end - loop_start) * 0.35)
            .max(16.0);

        let mut out_l = 0.0_f32;
        let mut out_r = 0.0_f32;

        for v in &mut self.voices {
            if !v.active {
                continue;
            }

            let semis = (v.note as f32 - self.root_note as f32) + self.pitch_bend_semitones;
            let speed = sr_ratio * 2.0_f64.powf(semis as f64 / 12.0);

            let (mut sl, mut sr_samp) = (
                read_cubic_hermite(&self.sample.left, v.pos),
                read_cubic_hermite(&self.sample.right, v.pos),
            );

            if can_loop && v.pos >= loop_end - xfade_len {
                // Smooth equal-power-like crossfade back to loop_start
                let fade = ((v.pos - (loop_end - xfade_len)) / xfade_len).clamp(0.0, 1.0) as f32;
                let wrap_pos = loop_start + (v.pos - (loop_end - xfade_len));
                let wl = read_cubic_hermite(&self.sample.left, wrap_pos);
                let wr = read_cubic_hermite(&self.sample.right, wrap_pos);
                sl = sl * (1.0 - fade) + wl * fade;
                sr_samp = sr_samp * (1.0 - fade) + wr * fade;
            }

            v.lp_l += lp_alpha * (sl - v.lp_l);
            v.lp_r += lp_alpha * (sr_samp - v.lp_r);

            let gain = v.attack_env * v.env * v.velocity * 0.72;
            out_l += v.lp_l * gain * v.pan_l;
            out_r += v.lp_r * gain * v.pan_r;

            v.pos += speed;
            if can_loop {
                if v.pos >= loop_end {
                    v.pos = loop_start + (v.pos - (loop_end - xfade_len));
                }
            } else if v.pos >= (len - 1) as f64 {
                v.active = false;
                continue;
            }

            if v.attack_env < 1.0 {
                v.attack_env = (v.attack_env + atk_step).min(1.0);
            }
            if v.releasing {
                v.env *= rel_coeff;
                if v.env < 0.00025 {
                    v.active = false;
                }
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

    fn count_zero_crossings(buf: &[f32]) -> usize {
        buf.windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count()
    }

    #[test]
    fn pitch_detector_finds_a2_and_c4_accurately() {
        let sr = 48_000.0;
        for (target_hz, expected_midi) in [(110.0_f32, 45u8), (261.63_f32, 60u8)] {
            let sig: Vec<f32> = (0..8192)
                .map(|i| {
                    let t = i as f32 / sr;
                    (t * TAU * target_hz).sin() * 0.7 + (t * TAU * target_hz * 2.0).sin() * 0.25
                })
                .collect();
            let (midi, hz) = detect_pitch_midi(&sig, sr);
            assert_eq!(midi, expected_midi, "Expected MIDI {expected_midi}, got {midi} ({hz} Hz)");
            assert!((hz - target_hz).abs() < 2.5, "Expected ~{target_hz} Hz, got {hz} Hz");
        }
    }

    #[test]
    fn sampler_transposes_root_and_lower_note_cleanly() {
        let sr = 48_000.0;
        let mut s = VoiceSampler::new(sr);
        s.set_loop_enabled(false);
        s.set_root_note(48); // C3

        // Capture root C3 (48)
        s.note_on(48, 0.9);
        let mut c3_out = Vec::with_capacity(8192);
        for _ in 0..8192 {
            let (l, _) = s.process_sample(0.9, 0.01, 0.2, 0.9);
            assert!(l.is_finite());
            c3_out.push(l);
        }
        let zc_c3 = count_zero_crossings(&c3_out[1024..]);

        // Capture lower A2 (45) — 3 semitones lower (~0.841x frequency)
        s.reset();
        s.note_on(45, 0.9);
        let mut a2_out = Vec::with_capacity(8192);
        for _ in 0..8192 {
            let (l, _) = s.process_sample(0.9, 0.01, 0.2, 0.9);
            assert!(l.is_finite());
            a2_out.push(l);
        }
        let zc_a2 = count_zero_crossings(&a2_out[1024..]);

        assert!(zc_c3 > 10 && zc_a2 > 8);
        assert!(
            zc_a2 < zc_c3,
            "Lower note A2 ({zc_a2} cycles) must be lower pitch than root C3 ({zc_c3} cycles)"
        );
    }

    #[test]
    fn wav_sample_save_and_reload_roundtrip() {
        let tmp = std::env::temp_dir().join("ketten_sampler_test.wav");
        let sr = 48_000.0;
        let hum = create_default_hum_sample(sr);
        save_wav_sample(&tmp, &hum.left, &hum.right, sr as u32).expect("Save WAV should succeed");
        let reloaded = load_wav_sample(&tmp, sr).expect("Reload WAV should succeed");
        assert_eq!(reloaded.detected_root, 48, "Reloaded hum should detect C3 (48)");
        assert!(reloaded.left.len() > 10_000);
        let _ = std::fs::remove_file(&tmp);
    }
}
