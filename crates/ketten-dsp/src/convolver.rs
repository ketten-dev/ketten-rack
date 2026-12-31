use hound::{SampleFormat, WavReader, WavSpec, WavWriter};
use rustfft::{num_complex::Complex, Fft, FftPlanner};
use std::f32::consts::TAU;
use std::fs;
use std::path::Path;
use std::sync::Arc;

pub const PARTITION_SIZE: usize = 256;
pub const FFT_SIZE: usize = PARTITION_SIZE * 2;
pub const MAX_PARTITIONS: usize = 750; // ~4.0 s at 48 kHz

#[derive(Clone, Debug)]
pub struct LoadedIrData {
    pub name: String,
    pub path: String,
    pub sample_rate: u32,
    pub num_channels: usize,
    pub length_samples: usize,
    pub convolver: PartitionedConvolver,
}

/// Real-time safe uniformly partitioned overlap-save FFT stereo convolver.
/// Zero allocations inside `process_sample`.
pub struct PartitionedConvolver {
    fft: Arc<dyn Fft<f32>>,
    ifft: Arc<dyn Fft<f32>>,
    num_partitions: usize,
    // Frequency-domain IR partitions [channel][partition][bin]
    ir_l: Vec<Vec<Complex<f32>>>,
    ir_r: Vec<Vec<Complex<f32>>>,
    // Frequency delay line [partition][bin]
    fdl_l: Vec<Vec<Complex<f32>>>,
    fdl_r: Vec<Vec<Complex<f32>>>,
    fdl_pos: usize,
    // Time-domain overlap-save buffers
    prev_in_l: [f32; PARTITION_SIZE],
    prev_in_r: [f32; PARTITION_SIZE],
    cur_in_l: [f32; PARTITION_SIZE],
    cur_in_r: [f32; PARTITION_SIZE],
    out_l: [f32; PARTITION_SIZE],
    out_r: [f32; PARTITION_SIZE],
    dry_delay_l: [f32; PARTITION_SIZE],
    dry_delay_r: [f32; PARTITION_SIZE],
    pos: usize,
    // Scratch buffers for FFT
    fft_buf: Vec<Complex<f32>>,
    accum_buf: Vec<Complex<f32>>,
    // Tone filters (1-pole HPF & LPF on wet path)
    hp_state_l: f32,
    hp_state_r: f32,
    hp_prev_l: f32,
    hp_prev_r: f32,
    lp_state_l: f32,
    lp_state_r: f32,
    sample_rate: f32,
}

impl Clone for PartitionedConvolver {
    fn clone(&self) -> Self {
        Self {
            fft: Arc::clone(&self.fft),
            ifft: Arc::clone(&self.ifft),
            num_partitions: self.num_partitions,
            ir_l: self.ir_l.clone(),
            ir_r: self.ir_r.clone(),
            fdl_l: self.fdl_l.clone(),
            fdl_r: self.fdl_r.clone(),
            fdl_pos: self.fdl_pos,
            prev_in_l: self.prev_in_l,
            prev_in_r: self.prev_in_r,
            cur_in_l: self.cur_in_l,
            cur_in_r: self.cur_in_r,
            out_l: self.out_l,
            out_r: self.out_r,
            dry_delay_l: self.dry_delay_l,
            dry_delay_r: self.dry_delay_r,
            pos: self.pos,
            fft_buf: self.fft_buf.clone(),
            accum_buf: self.accum_buf.clone(),
            hp_state_l: self.hp_state_l,
            hp_state_r: self.hp_state_r,
            hp_prev_l: self.hp_prev_l,
            hp_prev_r: self.hp_prev_r,
            lp_state_l: self.lp_state_l,
            lp_state_r: self.lp_state_r,
            sample_rate: self.sample_rate,
        }
    }
}

impl std::fmt::Debug for PartitionedConvolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PartitionedConvolver")
            .field("num_partitions", &self.num_partitions)
            .field("sample_rate", &self.sample_rate)
            .finish()
    }
}

impl PartitionedConvolver {
    pub fn identity(sample_rate: f32) -> Self {
        Self::from_stereo_ir(&[1.0], &[1.0], sample_rate, false)
    }

    pub fn from_stereo_ir(ir_l_raw: &[f32], ir_r_raw: &[f32], sample_rate: f32, normalize: bool) -> Self {
        let mut planner = FftPlanner::new();
        let fft = planner.plan_fft_forward(FFT_SIZE);
        let ifft = planner.plan_fft_inverse(FFT_SIZE);

        let max_len = (ir_l_raw.len().max(ir_r_raw.len()))
            .max(1)
            .min(MAX_PARTITIONS * PARTITION_SIZE);
        let num_partitions = ((max_len + PARTITION_SIZE - 1) / PARTITION_SIZE).max(1);

        // Energy/RMS normalization with safety clamp so cab IRs & hall IRs sit cleanly in mix
        let gain = if normalize {
            let mut energy = 0.0_f64;
            for i in 0..max_len {
                let l = ir_l_raw.get(i).copied().unwrap_or(0.0) as f64;
                let r = ir_r_raw.get(i).copied().unwrap_or(0.0) as f64;
                energy += 0.5 * (l * l + r * r);
            }
            let rms_energy = energy.sqrt();
            if rms_energy > 1e-6 {
                (0.75 / rms_energy).clamp(0.05, 8.0) as f32
            } else {
                1.0
            }
        } else {
            1.0
        };

        let mut ir_l = Vec::with_capacity(num_partitions);
        let mut ir_r = Vec::with_capacity(num_partitions);
        let mut work = vec![Complex::new(0.0, 0.0); FFT_SIZE];

        for p in 0..num_partitions {
            let start = p * PARTITION_SIZE;
            // Left partition
            work.fill(Complex::new(0.0, 0.0));
            for i in 0..PARTITION_SIZE {
                let idx = start + i;
                if idx < max_len {
                    let s = ir_l_raw.get(idx).copied().unwrap_or(0.0) * gain;
                    work[i] = Complex::new(s, 0.0);
                }
            }
            fft.process(&mut work);
            ir_l.push(work.clone());

            // Right partition
            work.fill(Complex::new(0.0, 0.0));
            for i in 0..PARTITION_SIZE {
                let idx = start + i;
                if idx < max_len {
                    let s = ir_r_raw.get(idx).copied().unwrap_or(0.0) * gain;
                    work[i] = Complex::new(s, 0.0);
                }
            }
            fft.process(&mut work);
            ir_r.push(work.clone());
        }

        let fdl_l = vec![vec![Complex::new(0.0, 0.0); FFT_SIZE]; num_partitions];
        let fdl_r = vec![vec![Complex::new(0.0, 0.0); FFT_SIZE]; num_partitions];

        Self {
            fft,
            ifft,
            num_partitions,
            ir_l,
            ir_r,
            fdl_l,
            fdl_r,
            fdl_pos: 0,
            prev_in_l: [0.0; PARTITION_SIZE],
            prev_in_r: [0.0; PARTITION_SIZE],
            cur_in_l: [0.0; PARTITION_SIZE],
            cur_in_r: [0.0; PARTITION_SIZE],
            out_l: [0.0; PARTITION_SIZE],
            out_r: [0.0; PARTITION_SIZE],
            dry_delay_l: [0.0; PARTITION_SIZE],
            dry_delay_r: [0.0; PARTITION_SIZE],
            pos: 0,
            fft_buf: vec![Complex::new(0.0, 0.0); FFT_SIZE],
            accum_buf: vec![Complex::new(0.0, 0.0); FFT_SIZE],
            hp_state_l: 0.0,
            hp_state_r: 0.0,
            hp_prev_l: 0.0,
            hp_prev_r: 0.0,
            lp_state_l: 0.0,
            lp_state_r: 0.0,
            sample_rate: sample_rate.max(8000.0),
        }
    }

    pub fn num_partitions(&self) -> usize {
        self.num_partitions
    }

    pub fn reset(&mut self) {
        for slot in &mut self.fdl_l {
            slot.fill(Complex::new(0.0, 0.0));
        }
        for slot in &mut self.fdl_r {
            slot.fill(Complex::new(0.0, 0.0));
        }
        self.fdl_pos = 0;
        self.prev_in_l = [0.0; PARTITION_SIZE];
        self.prev_in_r = [0.0; PARTITION_SIZE];
        self.cur_in_l = [0.0; PARTITION_SIZE];
        self.cur_in_r = [0.0; PARTITION_SIZE];
        self.out_l = [0.0; PARTITION_SIZE];
        self.out_r = [0.0; PARTITION_SIZE];
        self.dry_delay_l = [0.0; PARTITION_SIZE];
        self.dry_delay_r = [0.0; PARTITION_SIZE];
        self.pos = 0;
        self.hp_state_l = 0.0;
        self.hp_state_r = 0.0;
        self.hp_prev_l = 0.0;
        self.hp_prev_r = 0.0;
        self.lp_state_l = 0.0;
        self.lp_state_r = 0.0;
    }

    fn process_partition(&mut self) {
        let inv_n = 1.0 / FFT_SIZE as f32;
        let np = self.num_partitions;

        // Advance FDL ring pointer backward so index (fdl_pos + p) % np maps to p-th oldest block
        self.fdl_pos = if self.fdl_pos == 0 {
            np - 1
        } else {
            self.fdl_pos - 1
        };

        // --- LEFT CHANNEL ---
        for i in 0..PARTITION_SIZE {
            self.fft_buf[i] = Complex::new(self.prev_in_l[i], 0.0);
            self.fft_buf[PARTITION_SIZE + i] = Complex::new(self.cur_in_l[i], 0.0);
        }
        self.fft.process(&mut self.fft_buf);
        self.fdl_l[self.fdl_pos].copy_from_slice(&self.fft_buf);

        self.accum_buf.fill(Complex::new(0.0, 0.0));
        for p in 0..np {
            let fdl_idx = (self.fdl_pos + p) % np;
            let x_slice = &self.fdl_l[fdl_idx];
            let h_slice = &self.ir_l[p];
            for k in 0..FFT_SIZE {
                self.accum_buf[k] += x_slice[k] * h_slice[k];
            }
        }
        self.ifft.process(&mut self.accum_buf);
        for i in 0..PARTITION_SIZE {
            self.out_l[i] = self.accum_buf[PARTITION_SIZE + i].re * inv_n;
        }

        // --- RIGHT CHANNEL ---
        for i in 0..PARTITION_SIZE {
            self.fft_buf[i] = Complex::new(self.prev_in_r[i], 0.0);
            self.fft_buf[PARTITION_SIZE + i] = Complex::new(self.cur_in_r[i], 0.0);
        }
        self.fft.process(&mut self.fft_buf);
        self.fdl_r[self.fdl_pos].copy_from_slice(&self.fft_buf);

        self.accum_buf.fill(Complex::new(0.0, 0.0));
        for p in 0..np {
            let fdl_idx = (self.fdl_pos + p) % np;
            let x_slice = &self.fdl_r[fdl_idx];
            let h_slice = &self.ir_r[p];
            for k in 0..FFT_SIZE {
                self.accum_buf[k] += x_slice[k] * h_slice[k];
            }
        }
        self.ifft.process(&mut self.accum_buf);
        for i in 0..PARTITION_SIZE {
            self.out_r[i] = self.accum_buf[PARTITION_SIZE + i].re * inv_n;
        }

        // Shift overlap buffer
        self.prev_in_l = self.cur_in_l;
        self.prev_in_r = self.cur_in_r;
    }

    #[inline]
    pub fn process_sample(
        &mut self,
        in_l: f32,
        in_r: f32,
        mix: f32,
        low_cut_hz: f32,
        high_cut_hz: f32,
    ) -> (f32, f32) {
        let p = self.pos;
        let dry_l = self.dry_delay_l[p];
        let dry_r = self.dry_delay_r[p];
        let mut wet_l = self.out_l[p];
        let mut wet_r = self.out_r[p];

        self.dry_delay_l[p] = in_l;
        self.dry_delay_r[p] = in_r;
        self.cur_in_l[p] = in_l;
        self.cur_in_r[p] = in_r;

        self.pos += 1;
        if self.pos >= PARTITION_SIZE {
            self.pos = 0;
            self.process_partition();
        }

        // 1-pole High-Pass on wet path
        let sr = self.sample_rate;
        let hp_hz = low_cut_hz.clamp(20.0, 2000.0);
        if hp_hz > 25.0 {
            let rc = 1.0 / (TAU * hp_hz);
            let dt = 1.0 / sr;
            let a = rc / (rc + dt);
            let y_l = a * (self.hp_state_l + wet_l - self.hp_prev_l);
            self.hp_prev_l = wet_l;
            self.hp_state_l = y_l;
            wet_l = y_l;

            let y_r = a * (self.hp_state_r + wet_r - self.hp_prev_r);
            self.hp_prev_r = wet_r;
            self.hp_state_r = y_r;
            wet_r = y_r;
        }

        // 1-pole Low-Pass on wet path (bypassed when wide open >= 19.5 kHz)
        let lp_hz = high_cut_hz.clamp(800.0, sr * 0.45);
        if high_cut_hz < 19_500.0 {
            let lp_alpha = 1.0 - (-TAU * lp_hz / sr).exp();
            self.lp_state_l += lp_alpha * (wet_l - self.lp_state_l);
            self.lp_state_r += lp_alpha * (wet_r - self.lp_state_r);
            wet_l = self.lp_state_l;
            wet_r = self.lp_state_r;
        } else {
            self.lp_state_l = wet_l;
            self.lp_state_r = wet_r;
        }

        let m = mix.clamp(0.0, 1.0);
        (dry_l * (1.0 - m) + wet_l * m, dry_r * (1.0 - m) + wet_r * m)
    }
}

pub fn resample_linear(input: &[f32], src_rate: u32, dst_rate: f32) -> Vec<f32> {
    if input.is_empty() || src_rate == 0 || (src_rate as f32 - dst_rate).abs() < 1.0 {
        return input.to_vec();
    }
    let ratio = src_rate as f64 / dst_rate as f64;
    let out_len = ((input.len() as f64 / ratio).ceil() as usize).max(1);
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let idx = pos.floor() as usize;
        let frac = (pos - idx as f64) as f32;
        let s0 = input.get(idx).copied().unwrap_or(0.0);
        let s1 = input.get(idx + 1).copied().unwrap_or(s0);
        out.push(s0 + (s1 - s0) * frac);
    }
    out
}

fn decode_wav_reader<R: std::io::Read + std::io::Seek>(
    mut reader: WavReader<R>,
) -> Result<(Vec<f32>, Vec<f32>, u32, usize), String> {
    let spec = reader.spec();
    let channels = spec.channels as usize;
    if channels == 0 {
        return Err("WAV bestand heeft 0 kanalen.".to_string());
    }

    let interleaved: Vec<f32> = match spec.sample_format {
        SampleFormat::Float => reader
            .samples::<f32>()
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("Fout bij lezen float WAV: {e}"))?,
        SampleFormat::Int => {
            let max_val = match spec.bits_per_sample {
                8 => 128.0_f32,
                16 => 32_768.0_f32,
                24 => 8_388_608.0_f32,
                32 => 2_147_483_648.0_f32,
                b => return Err(format!("Niet-ondersteunde bitdiepte: {b}")),
            };
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 / max_val))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("Fout bij lezen int WAV: {e}"))?
        }
    };

    let frames = interleaved.len() / channels;
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(frames);
    for f in 0..frames {
        let l = interleaved[f * channels];
        let r = if channels >= 2 {
            interleaved[f * channels + 1]
        } else {
            l
        };
        left.push(l);
        right.push(r);
    }
    Ok((left, right, spec.sample_rate, channels))
}

pub fn read_wav_stereo(path: &Path) -> Result<(Vec<f32>, Vec<f32>, u32, usize), String> {
    let reader =
        WavReader::open(path).map_err(|e| format!("Kan WAV IR niet openen ({}): {e}", path.display()))?;
    decode_wav_reader(reader)
}

pub fn read_wav_stereo_from_bytes(bytes: &[u8]) -> Result<(Vec<f32>, Vec<f32>, u32, usize), String> {
    let cursor = std::io::Cursor::new(bytes);
    let reader = WavReader::new(cursor).map_err(|e| format!("Kan WAV data niet lezen: {e}"))?;
    decode_wav_reader(reader)
}

pub fn load_wav_ir_from_bytes(
    name: &str,
    bytes: &[u8],
    target_sample_rate: f32,
) -> Result<LoadedIrData, String> {
    let (raw_l, raw_r, src_sr, num_channels) = read_wav_stereo_from_bytes(bytes)?;
    let l = resample_linear(&raw_l, src_sr, target_sample_rate);
    let r = resample_linear(&raw_r, src_sr, target_sample_rate);
    let length_samples = l.len();
    let convolver = PartitionedConvolver::from_stereo_ir(&l, &r, target_sample_rate, true);
    Ok(LoadedIrData {
        name: name.to_string(),
        path: String::new(),
        sample_rate: src_sr,
        num_channels,
        length_samples,
        convolver,
    })
}

pub fn load_wav_ir(path: &Path, target_sample_rate: f32) -> Result<LoadedIrData, String> {
    let (raw_l, raw_r, src_sr, num_channels) = read_wav_stereo(path)?;
    let l = resample_linear(&raw_l, src_sr, target_sample_rate);
    let r = resample_linear(&raw_r, src_sr, target_sample_rate);
    let length_samples = l.len();
    let convolver = PartitionedConvolver::from_stereo_ir(&l, &r, target_sample_rate, true);
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "IR".to_string());

    Ok(LoadedIrData {
        name,
        path: path.to_string_lossy().to_string(),
        sample_rate: src_sr,
        num_channels,
        length_samples,
        convolver,
    })
}

fn write_stereo_wav(path: &Path, sample_rate: u32, left: &[f32], right: &[f32]) -> Result<(), String> {
    let spec = WavSpec {
        channels: 2,
        sample_rate,
        bits_per_sample: 24,
        sample_format: SampleFormat::Int,
    };
    let mut writer =
        WavWriter::create(path, spec).map_err(|e| format!("Kan starter IR niet maken: {e}"))?;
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

fn write_mono_wav(path: &Path, sample_rate: u32, samples: &[f32]) -> Result<(), String> {
    let spec = WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 24,
        sample_format: SampleFormat::Int,
    };
    let mut writer =
        WavWriter::create(path, spec).map_err(|e| format!("Kan starter IR niet maken: {e}"))?;
    let scale = 8_388_607.0_f32;
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) * scale) as i32;
        writer
            .write_sample(v)
            .map_err(|e| format!("WAV schrijffout: {e}"))?;
    }
    writer
        .finalize()
        .map_err(|e| format!("WAV finalize fout: {e}"))
}

/// Generates 3 musical starter .wav IRs if they do not exist yet.
/// Also drops a helpful README explaining Valeton GP-5 IR compatibility.
pub fn ensure_starter_irs(dir: &Path) -> Result<Vec<std::path::PathBuf>, String> {
    fs::create_dir_all(dir).map_err(|e| format!("Kan IR map niet aanmaken: {e}"))?;
    let sr = 48_000_u32;
    let sr_f = sr as f32;
    let mut created = Vec::new();

    // 1. Warm 2x12 Guitar Cab IR (2048 samples ~42ms, Valeton GP-5 compatible mono WAV)
    let cab_path = dir.join("01_Ketten_Warm_2x12_Cab.wav");
    if !cab_path.exists() {
        let len = 2048;
        let mut ir = vec![0.0_f32; len];
        let mut rng: u32 = 0xCAFE_BABE;
        let mut lp1 = 0.0_f32;
        let mut lp2 = 0.0_f32;
        let mut hp = 0.0_f32;
        let mut hp_prev = 0.0_f32;
        for (i, sample) in ir.iter_mut().enumerate() {
            let t = i as f32 / sr_f;
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            let noise = (rng as f32 / u32::MAX as f32) * 2.0 - 1.0;

            let spike = if i == 4 { 0.85 } else { 0.0 };
            let cone_res = (TAU * 112.0 * t).sin() * (-t * 78.0).exp() * 0.42
                + (TAU * 235.0 * t).sin() * (-t * 110.0).exp() * 0.25
                + (TAU * 1480.0 * t).sin() * (-t * 280.0).exp() * 0.14
                + (TAU * 2650.0 * t).sin() * (-t * 420.0).exp() * 0.09
                + noise * (-t * 220.0).exp() * 0.12;

            let raw = spike + cone_res;
            // Smooth cab speaker roll-off (~4.2 kHz LPF, ~75 Hz HPF)
            lp1 += 0.36 * (raw - lp1);
            lp2 += 0.34 * (lp1 - lp2);
            let h = 0.990 * (hp + lp2 - hp_prev);
            hp_prev = lp2;
            hp = h;
            *sample = h;
        }
        // Normalize peak to 0.85
        let peak = ir.iter().map(|s| s.abs()).fold(0.0_f32, f32::max).max(1e-5);
        for s in &mut ir {
            *s = *s / peak * 0.85;
        }
        write_mono_wav(&cab_path, sr, &ir)?;
    }
    created.push(cab_path);

    // 2. Tight Warm Studio Room (~0.45s stereo)
    let room_path = dir.join("02_Ketten_Studio_Room.wav");
    if !room_path.exists() {
        let len = (sr_f * 0.45) as usize;
        let mut l = vec![0.0_f32; len];
        let mut r = vec![0.0_f32; len];
        let mut rng_l: u32 = 0x1337_BEEF;
        let mut rng_r: u32 = 0xDEAD_C0DE;
        let mut lp_l = 0.0_f32;
        let mut lp_r = 0.0_f32;

        // Early reflections
        let early = [
            (0.004, 0.55, 0.30),
            (0.009, 0.25, 0.50),
            (0.015, 0.40, 0.22),
            (0.022, 0.20, 0.38),
            (0.031, 0.28, 0.26),
        ];
        for (time, gl, gr) in early {
            let idx = (time * sr_f) as usize;
            if idx < len {
                l[idx] += gl;
                r[idx] += gr;
            }
        }
        for i in 0..len {
            let t = i as f32 / sr_f;
            rng_l ^= rng_l << 13;
            rng_l ^= rng_l >> 17;
            rng_l ^= rng_l << 5;
            rng_r ^= rng_r << 13;
            rng_r ^= rng_r >> 17;
            rng_r ^= rng_r << 5;
            let nl = (rng_l as f32 / u32::MAX as f32) * 2.0 - 1.0;
            let nr = (rng_r as f32 / u32::MAX as f32) * 2.0 - 1.0;
            let env = (-t * 11.5).exp() * (t / 0.012).min(1.0);
            let damp = 0.26 - (t * 0.22).min(0.18);
            lp_l += damp * (nl * env - lp_l);
            lp_r += damp * (nr * env - lp_r);
            l[i] += lp_l * 0.48;
            r[i] += lp_r * 0.48;
        }
        let peak = l
            .iter()
            .chain(r.iter())
            .map(|s| s.abs())
            .fold(0.0_f32, f32::max)
            .max(1e-5);
        for i in 0..len {
            l[i] = l[i] / peak * 0.85;
            r[i] = r[i] / peak * 0.85;
        }
        write_stereo_wav(&room_path, sr, &l, &r)?;
    }
    created.push(room_path);

    // 3. Lush Cathedral Hall (~1.8s stereo)
    let hall_path = dir.join("03_Ketten_Cathedral_Hall.wav");
    if !hall_path.exists() {
        let len = (sr_f * 1.8) as usize;
        let mut l = vec![0.0_f32; len];
        let mut r = vec![0.0_f32; len];
        let mut rng_l: u32 = 0x55AA_1234;
        let mut rng_r: u32 = 0xAA55_4321;
        let mut lp_l = 0.0_f32;
        let mut lp_r = 0.0_f32;

        let early = [
            (0.012, 0.42, 0.18),
            (0.024, 0.18, 0.39),
            (0.041, 0.32, 0.22),
            (0.063, 0.19, 0.28),
        ];
        for (time, gl, gr) in early {
            let idx = (time * sr_f) as usize;
            if idx < len {
                l[idx] += gl;
                r[idx] += gr;
            }
        }
        for i in 0..len {
            let t = i as f32 / sr_f;
            rng_l ^= rng_l << 13;
            rng_l ^= rng_l >> 17;
            rng_l ^= rng_l << 5;
            rng_r ^= rng_r << 13;
            rng_r ^= rng_r >> 17;
            rng_r ^= rng_r << 5;
            let nl = (rng_l as f32 / u32::MAX as f32) * 2.0 - 1.0;
            let nr = (rng_r as f32 / u32::MAX as f32) * 2.0 - 1.0;
            let env = (-t * 3.1).exp() * (t / 0.045).min(1.0);
            let damp = 0.22 - (t * 0.09).min(0.16);
            lp_l += damp * (nl * env - lp_l);
            lp_r += damp * (nr * env - lp_r);
            l[i] += lp_l * 0.55;
            r[i] += lp_r * 0.55;
        }
        let peak = l
            .iter()
            .chain(r.iter())
            .map(|s| s.abs())
            .fold(0.0_f32, f32::max)
            .max(1e-5);
        for i in 0..len {
            l[i] = l[i] / peak * 0.85;
            r[i] = r[i] / peak * 0.85;
        }
        write_stereo_wav(&hall_path, sr, &l, &r)?;
    }
    created.push(hall_path);

    let readme = dir.join("README.txt");
    if !readme.exists() {
        let _ = fs::write(
            &readme,
            "Plaats hier je Valeton GP-5 of andere Impulse Response (.wav) bestanden!\n\
             Ondersteund: mono of stereo, 16/24/32-bit PCM of 32-bit float WAV.\n\
             KettenRack resampled automatisch naar de sample rate van REAPER.\n",
        );
    }

    Ok(created)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirac_delta_ir_yields_delayed_identity() {
        let sr = 48_000.0;
        let mut ir = vec![0.0_f32; 64];
        ir[0] = 1.0;
        let mut conv = PartitionedConvolver::from_stereo_ir(&ir, &ir, sr, false);

        let mut input = vec![0.0_f32; 1024];
        input[10] = 0.75;
        input[42] = -0.5;
        input[300] = 0.33;

        let mut out = Vec::with_capacity(input.len());
        for &x in &input {
            let (yl, _) = conv.process_sample(x, x, 1.0, 20.0, 21_000.0);
            out.push(yl);
        }

        // Expect exact output shifted by PARTITION_SIZE (overlap-save framing latency)
        for &idx in &[10usize, 42, 300] {
            let diff = (out[idx + PARTITION_SIZE] - input[idx]).abs();
            assert!(
                diff < 0.03,
                "Dirac impulse response mismatch at idx {idx}: expected {}, got {}",
                input[idx],
                out[idx + PARTITION_SIZE]
            );
        }
    }

    #[test]
    fn resampling_adjusts_length_proportionally() {
        let input: Vec<f32> = (0..4410).map(|i| (i as f32 * 0.01).sin()).collect();
        let out = resample_linear(&input, 44_100, 48_000.0);
        assert!(
            (out.len() as isize - 4800).abs() <= 2,
            "Expected ~4800 samples, got {}",
            out.len()
        );
    }

    #[test]
    fn starter_ir_generation_and_roundtrip() {
        let tmp = std::env::temp_dir().join("ketten_rack_ir_test");
        let _ = fs::remove_dir_all(&tmp);
        let paths = ensure_starter_irs(&tmp).expect("Starter IRs should generate");
        assert_eq!(paths.len(), 3);
        for p in &paths {
            assert!(p.exists(), "Missing generated IR: {}", p.display());
            let loaded = load_wav_ir(p, 48_000.0).expect("Should load generated WAV IR");
            assert!(loaded.length_samples >= 1024);
            assert!(loaded.convolver.num_partitions() >= 4);
        }
        let _ = fs::remove_dir_all(&tmp);
    }
}
