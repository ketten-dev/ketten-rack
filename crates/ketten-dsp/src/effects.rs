use std::f32::consts::TAU;

// ==================== DRIVE ====================
pub struct DriveEffect {
    sample_rate: f32,
    lp_l: f32,
    lp_r: f32,
}

impl DriveEffect {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8000.0),
            lp_l: 0.0,
            lp_r: 0.0,
        }
    }

    pub fn set_sample_rate(&mut self, sr: f32) {
        self.sample_rate = sr.max(8000.0);
    }

    pub fn reset(&mut self) {
        self.lp_l = 0.0;
        self.lp_r = 0.0;
    }

    #[inline]
    pub fn process_sample(&mut self, in_l: f32, in_r: f32, drive: f32, tone: f32) -> (f32, f32) {
        let d = drive.clamp(0.0, 1.0);
        let pre_gain = 1.0 + d * 14.0;
        let sat_l = (in_l * pre_gain + d * 0.08).tanh() - (d * 0.08).tanh();
        let sat_r = (in_r * pre_gain + d * 0.08).tanh() - (d * 0.08).tanh();

        let cutoff = 1000.0 + tone.clamp(0.0, 1.0) * 11_000.0;
        let alpha = 1.0 - (-TAU * cutoff.min(self.sample_rate * 0.45) / self.sample_rate).exp();
        self.lp_l += alpha * (sat_l - self.lp_l);
        self.lp_r += alpha * (sat_r - self.lp_r);

        let comp = 1.0 / (1.0 + d * 1.45);
        (self.lp_l * comp, self.lp_r * comp)
    }
}

// ==================== CHORUS ====================
pub struct ChorusEffect {
    sample_rate: f32,
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    write_pos: usize,
    phase: f32,
}

impl ChorusEffect {
    pub fn new(sample_rate: f32) -> Self {
        let max_len = ((sample_rate.max(8000.0) * 0.06) as usize).max(256);
        Self {
            sample_rate: sample_rate.max(8000.0),
            buf_l: vec![0.0; max_len],
            buf_r: vec![0.0; max_len],
            write_pos: 0,
            phase: 0.0,
        }
    }

    pub fn set_sample_rate(&mut self, sr: f32) {
        self.sample_rate = sr.max(8000.0);
        let max_len = ((self.sample_rate * 0.06) as usize).max(256);
        self.buf_l.resize(max_len, 0.0);
        self.buf_r.resize(max_len, 0.0);
        self.reset();
    }

    pub fn reset(&mut self) {
        self.buf_l.fill(0.0);
        self.buf_r.fill(0.0);
        self.write_pos = 0;
        self.phase = 0.0;
    }

    #[inline]
    fn read_interp(buf: &[f32], write_pos: usize, delay_samples: f32) -> f32 {
        let len = buf.len() as f32;
        let mut read_pos = write_pos as f32 - delay_samples;
        while read_pos < 0.0 {
            read_pos += len;
        }
        let i0 = read_pos as usize % buf.len();
        let i1 = (i0 + 1) % buf.len();
        let frac = read_pos - read_pos.floor();
        buf[i0] + (buf[i1] - buf[i0]) * frac
    }

    #[inline]
    pub fn process_sample(
        &mut self,
        in_l: f32,
        in_r: f32,
        rate_hz: f32,
        depth: f32,
        mix: f32,
    ) -> (f32, f32) {
        let len = self.buf_l.len();
        self.buf_l[self.write_pos] = in_l;
        self.buf_r[self.write_pos] = in_r;

        self.phase = (self.phase + rate_hz.clamp(0.05, 6.0) / self.sample_rate) % 1.0;
        let lfo_l = (self.phase * TAU).sin();
        let lfo_r = ((self.phase + 0.25) * TAU).sin(); // quadrature stereo

        let base_ms = 11.0;
        let mod_ms = depth.clamp(0.0, 1.0) * 6.5;
        let dl = ((base_ms + lfo_l * mod_ms) * 0.001 * self.sample_rate).clamp(1.0, (len - 2) as f32);
        let dr = ((base_ms + lfo_r * mod_ms) * 0.001 * self.sample_rate).clamp(1.0, (len - 2) as f32);

        let wet_l = Self::read_interp(&self.buf_l, self.write_pos, dl);
        let wet_r = Self::read_interp(&self.buf_r, self.write_pos, dr);

        self.write_pos = (self.write_pos + 1) % len;
        let m = mix.clamp(0.0, 1.0);
        (in_l * (1.0 - m * 0.5) + wet_l * m * 0.75, in_r * (1.0 - m * 0.5) + wet_r * m * 0.75)
    }
}

// ==================== STEREO DELAY ====================
pub struct DelayEffect {
    sample_rate: f32,
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    write_pos: usize,
    lp_l: f32,
    lp_r: f32,
}

impl DelayEffect {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8000.0);
        let max_len = ((sr * 1.5) as usize).max(1024);
        Self {
            sample_rate: sr,
            buf_l: vec![0.0; max_len],
            buf_r: vec![0.0; max_len],
            write_pos: 0,
            lp_l: 0.0,
            lp_r: 0.0,
        }
    }

    pub fn set_sample_rate(&mut self, sr: f32) {
        self.sample_rate = sr.max(8000.0);
        let max_len = ((self.sample_rate * 1.5) as usize).max(1024);
        self.buf_l.resize(max_len, 0.0);
        self.buf_r.resize(max_len, 0.0);
        self.reset();
    }

    pub fn reset(&mut self) {
        self.buf_l.fill(0.0);
        self.buf_r.fill(0.0);
        self.write_pos = 0;
        self.lp_l = 0.0;
        self.lp_r = 0.0;
    }

    #[inline]
    pub fn process_sample(
        &mut self,
        in_l: f32,
        in_r: f32,
        time_ms: f32,
        feedback: f32,
        mix: f32,
    ) -> (f32, f32) {
        let len = self.buf_l.len();
        let delay_l = ((time_ms.clamp(20.0, 1200.0) * 0.001) * self.sample_rate)
            .clamp(1.0, (len - 2) as f32) as usize;
        // Subtle stereo ping-pong spread (75% on right channel)
        let delay_r = ((delay_l as f32 * 0.75).max(1.0)) as usize;

        let read_l = (self.write_pos + len - delay_l) % len;
        let read_r = (self.write_pos + len - delay_r) % len;

        let wet_l = self.buf_l[read_l];
        let wet_r = self.buf_r[read_r];

        // Feedback low-pass for warm analog repeats
        self.lp_l += 0.42 * (wet_l - self.lp_l);
        self.lp_r += 0.42 * (wet_r - self.lp_r);

        let fb = feedback.clamp(0.0, 0.9);
        self.buf_l[self.write_pos] = (in_l + self.lp_r * fb).clamp(-2.0, 2.0);
        self.buf_r[self.write_pos] = (in_r + self.lp_l * fb).clamp(-2.0, 2.0);

        self.write_pos = (self.write_pos + 1) % len;
        let m = mix.clamp(0.0, 1.0);
        (in_l + wet_l * m, in_r + wet_r * m)
    }
}

// ==================== STEREO FREEVERB-STYLE REVERB ====================
#[derive(Clone)]
struct Comb {
    buf: Vec<f32>,
    idx: usize,
    filter_store: f32,
}

impl Comb {
    fn new(size: usize) -> Self {
        Self {
            buf: vec![0.0; size.max(1)],
            idx: 0,
            filter_store: 0.0,
        }
    }

    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.idx = 0;
        self.filter_store = 0.0;
    }

    #[inline]
    fn process(&mut self, input: f32, feedback: f32, damp: f32) -> f32 {
        let output = self.buf[self.idx];
        self.filter_store = output * (1.0 - damp) + self.filter_store * damp;
        self.buf[self.idx] = input + self.filter_store * feedback;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        output
    }
}

#[derive(Clone)]
struct Allpass {
    buf: Vec<f32>,
    idx: usize,
}

impl Allpass {
    fn new(size: usize) -> Self {
        Self {
            buf: vec![0.0; size.max(1)],
            idx: 0,
        }
    }

    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.idx = 0;
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let buf_out = self.buf[self.idx];
        let output = -input + buf_out;
        self.buf[self.idx] = input + buf_out * 0.5;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        output
    }
}

pub struct ReverbEffect {
    combs_l: Vec<Comb>,
    combs_r: Vec<Comb>,
    allpasses_l: Vec<Allpass>,
    allpasses_r: Vec<Allpass>,
}

impl ReverbEffect {
    pub fn new(sample_rate: f32) -> Self {
        let scale = sample_rate.max(8000.0) / 44_100.0;
        let comb_tunings = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
        let ap_tunings = [556, 441, 341, 225];
        let spread = 23;

        let combs_l = comb_tunings
            .iter()
            .map(|&t| Comb::new((t as f32 * scale) as usize))
            .collect();
        let combs_r = comb_tunings
            .iter()
            .map(|&t| Comb::new(((t + spread) as f32 * scale) as usize))
            .collect();
        let allpasses_l = ap_tunings
            .iter()
            .map(|&t| Allpass::new((t as f32 * scale) as usize))
            .collect();
        let allpasses_r = ap_tunings
            .iter()
            .map(|&t| Allpass::new(((t + spread) as f32 * scale) as usize))
            .collect();

        Self {
            combs_l,
            combs_r,
            allpasses_l,
            allpasses_r,
        }
    }

    pub fn set_sample_rate(&mut self, sr: f32) {
        *self = Self::new(sr);
    }

    pub fn reset(&mut self) {
        for c in &mut self.combs_l {
            c.reset();
        }
        for c in &mut self.combs_r {
            c.reset();
        }
        for a in &mut self.allpasses_l {
            a.reset();
        }
        for a in &mut self.allpasses_r {
            a.reset();
        }
    }

    #[inline]
    pub fn process_sample(
        &mut self,
        in_l: f32,
        in_r: f32,
        room_size: f32,
        damping: f32,
        mix: f32,
    ) -> (f32, f32) {
        let input = (in_l + in_r) * 0.015;
        let feedback = 0.70 + room_size.clamp(0.0, 1.0) * 0.275;
        let damp = damping.clamp(0.0, 1.0) * 0.65;

        let mut out_l = 0.0_f32;
        let mut out_r = 0.0_f32;
        for c in &mut self.combs_l {
            out_l += c.process(input, feedback, damp);
        }
        for c in &mut self.combs_r {
            out_r += c.process(input, feedback, damp);
        }
        for a in &mut self.allpasses_l {
            out_l = a.process(out_l);
        }
        for a in &mut self.allpasses_r {
            out_r = a.process(out_r);
        }

        let m = mix.clamp(0.0, 1.0);
        (in_l * (1.0 - m * 0.35) + out_l * m, in_r * (1.0 - m * 0.35) + out_r * m)
    }
}
