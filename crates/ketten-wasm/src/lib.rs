use ketten_dsp::convolver::{load_wav_ir_from_bytes, PartitionedConvolver};
use ketten_dsp::doom::{DoomInstrumentKind, DoomSynth};
use ketten_dsp::effects::{ChorusEffect, DelayEffect, DriveEffect, ReverbEffect};
use ketten_dsp::hardkick::{HardMode, HardPercEngine};
use ketten_dsp::piano::KettenPiano;
use ketten_dsp::sampler::{
    build_sample_from_pcm, create_default_hum_sample, load_wav_sample_from_bytes, VoiceSampler,
};
use ketten_dsp::sf2::{load_soundfont_from_bytes, Sf2Engine, Sf2PresetInfo};
use ketten_dsp::shaper::{InstrumentShaper, ShaperParams};
use ketten_dsp::versatile::{VersatileKind, VersatileSynth};

pub const NUM_PARAMS: usize = 30;

// Parameter indices matching `ketten_rack::mapping::TargetParam`
pub const P_PIANO_BRIGHT: usize = 0;
pub const P_PIANO_HAMMER: usize = 1;
pub const P_PIANO_RELEASE: usize = 2;
pub const P_PIANO_LEVEL: usize = 3;
pub const P_DRIVE_AMT: usize = 4;
pub const P_DRIVE_TONE: usize = 5;
pub const P_IR_MIX: usize = 6;
pub const P_IR_LOWCUT: usize = 7;
pub const P_IR_HIGHCUT: usize = 8;
pub const P_CHORUS_RATE: usize = 9;
pub const P_CHORUS_DEPTH: usize = 10;
pub const P_CHORUS_MIX: usize = 11;
pub const P_DELAY_TIME: usize = 12;
pub const P_DELAY_FB: usize = 13;
pub const P_DELAY_MIX: usize = 14;
pub const P_REV_SIZE: usize = 15;
pub const P_REV_DAMP: usize = 16;
pub const P_REV_MIX: usize = 17;
pub const P_MASTER_GAIN: usize = 18;
pub const P_INST_ATTACK: usize = 19;
pub const P_INST_CUTOFF: usize = 20;
pub const P_INST_RESO: usize = 21;
pub const P_INST_BASS: usize = 22;
pub const P_INST_VIBRATO: usize = 23;
pub const P_INST_TREMOLO: usize = 24;
pub const P_INST_MOD_RATE: usize = 25;
pub const P_INST_AIR: usize = 26;
pub const P_INST_WIDTH: usize = 27;
pub const P_INST_SUB: usize = 28;
pub const P_INST_CRUSH: usize = 29;

#[inline]
fn skew_unnorm(norm: f32, min: f32, max: f32, skew_pow2: f32) -> f32 {
    let n = norm.clamp(0.0, 1.0);
    let factor = 2.0_f32.powf(skew_pow2);
    min + (max - min) * n.powf(factor.recip())
}

#[inline]
pub fn norm_to_plain(idx: usize, norm: f32) -> f32 {
    let n = norm.clamp(0.0, 1.0);
    match idx {
        P_PIANO_RELEASE => skew_unnorm(n, 0.08, 3.5, -1.2),
        P_IR_LOWCUT => skew_unnorm(n, 20.0, 1000.0, -1.8),
        P_IR_HIGHCUT => skew_unnorm(n, 1000.0, 20_000.0, -1.5),
        P_CHORUS_RATE => skew_unnorm(n, 0.1, 5.0, -1.0),
        P_DELAY_TIME => skew_unnorm(n, 20.0, 1200.0, -1.0),
        P_DELAY_FB => n * 0.9,
        P_INST_ATTACK => skew_unnorm(n, 0.0, 0.8, -1.5),
        P_INST_CUTOFF => skew_unnorm(n, 80.0, 20_000.0, -2.0),
        P_INST_RESO => n * 0.9,
        P_INST_BASS | P_INST_AIR => -12.0 + n * 24.0,
        P_INST_MOD_RATE => skew_unnorm(n, 0.3, 12.0, -1.0),
        P_INST_WIDTH => n * 2.0,
        P_MASTER_GAIN => {
            let db = -30.0 + n * 42.0;
            10.0_f32.powf(db / 20.0)
        }
        _ => n,
    }
}

pub fn default_norms() -> [f32; NUM_PARAMS] {
    [
        0.65,   // 0 piano_bright
        0.45,   // 1 piano_hammer
        0.478,  // 2 piano_release (~0.85s)
        0.80,   // 3 piano_level
        0.25,   // 4 drive_amt
        0.60,   // 5 drive_tone
        0.45,   // 6 ir_mix
        0.448,  // 7 ir_lowcut (~80Hz)
        0.824,  // 8 ir_highcut (~12kHz)
        0.452,  // 9 chorus_rate (~1.1Hz)
        0.45,   // 10 chorus_depth
        0.0,    // 11 chorus_mix
        0.521,  // 12 delay_time (~340ms)
        0.389,  // 13 delay_fb (~0.35)
        0.0,    // 14 delay_mix
        0.58,   // 15 rev_size
        0.45,   // 16 rev_damp
        0.22,   // 17 rev_mix
        0.7143, // 18 master_gain (0 dB)
        0.0,    // 19 inst_attack
        1.0,    // 20 inst_cutoff
        0.0,    // 21 inst_reso
        0.5,    // 22 inst_bass (0 dB)
        0.0,    // 23 inst_vibrato
        0.0,    // 24 inst_tremolo
        0.599,  // 25 inst_mod_rate (~4.5Hz)
        0.5,    // 26 inst_air (0 dB)
        0.5,    // 27 inst_width (100%)
        0.0,    // 28 inst_sub
        0.0,    // 29 inst_crush
    ]
}

fn escape_json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {}
            c => out.push(c),
        }
    }
    out
}

fn encode_presets_json(presets: &[Sf2PresetInfo]) -> String {
    let mut s = String::from("[");
    for (i, p) in presets.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!(
            "{{\"b\":{},\"p\":{},\"n\":\"{}\"}}",
            p.bank,
            p.program,
            escape_json_str(&p.name)
        ));
    }
    s.push(']');
    s
}

pub struct WasmKettenEngine {
    sample_rate: f32,
    source_idx: u8,
    piano: KettenPiano,
    doom: DoomSynth,
    versatile: VersatileSynth,
    hard_perc: HardPercEngine,
    sampler: VoiceSampler,
    sf2: Sf2Engine,
    shaper: InstrumentShaper,
    drive: DriveEffect,
    convolver: PartitionedConvolver,
    chorus: ChorusEffect,
    delay: DelayEffect,
    reverb: ReverbEffect,
    scratch_l: Vec<f32>,
    scratch_r: Vec<f32>,
    target_plain: [f32; NUM_PARAMS],
    smooth_plain: [f32; NUM_PARAMS],
    smooth_alpha: f32,
    // 0=Drive, 1=IR, 2=Chorus, 3=Delay, 4=Reverb
    bypass: [bool; 5],
    peak_l: f32,
    peak_r: f32,
    peak_decay: f32,
    sampler_root_note: u8,
    sf2_presets_json: Vec<u8>,
    // Built-in smart test chord/sequence playback
    test_chord_remaining: usize,
    test_chord_notes: [u8; 4],
    test_chord_len: usize,
    test_seq_active: bool,
    test_seq_step: usize,
    test_seq_counter: usize,
    test_seq_interval: usize,
    test_seq_notes: [u8; 4],
    test_seq_len: usize,
}

impl WasmKettenEngine {
    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate.max(8000.0);
        let norms = default_norms();
        let plain: [f32; NUM_PARAMS] = std::array::from_fn(|i| norm_to_plain(i, norms[i]));
        let mut sampler = VoiceSampler::new(sr);
        sampler.swap_sample(create_default_hum_sample(sr));

        Self {
            sample_rate: sr,
            source_idx: 0,
            piano: KettenPiano::new(sr),
            doom: DoomSynth::new(sr),
            versatile: VersatileSynth::new(sr),
            hard_perc: HardPercEngine::new(sr),
            sampler,
            sf2: Sf2Engine::new(sr),
            shaper: InstrumentShaper::new(sr),
            drive: DriveEffect::new(sr),
            convolver: PartitionedConvolver::identity(sr),
            chorus: ChorusEffect::new(sr),
            delay: DelayEffect::new(sr),
            reverb: ReverbEffect::new(sr),
            scratch_l: vec![0.0; 256],
            scratch_r: vec![0.0; 256],
            target_plain: plain,
            smooth_plain: plain,
            smooth_alpha: 1.0 - (-1.0 / (0.010_f32 * sr)).exp(),
            // Default bypass matching KettenParams: Drive=true, IR=false, Chorus=true, Delay=true, Reverb=false
            bypass: [true, false, true, true, false],
            peak_l: 0.0,
            peak_r: 0.0,
            peak_decay: 0.25_f32.powf((sr * 0.18).recip()),
            sampler_root_note: 48,
            sf2_presets_json: b"[]".to_vec(),
            test_chord_remaining: 0,
            test_chord_notes: [60, 64, 67, 74],
            test_chord_len: 4,
            test_seq_active: false,
            test_seq_step: 0,
            test_seq_counter: 0,
            test_seq_interval: 19_200,
            test_seq_notes: [36, 42, 38, 40],
            test_seq_len: 4,
        }
    }

    fn doom_kind(idx: u8) -> Option<DoomInstrumentKind> {
        match idx {
            3 => Some(DoomInstrumentKind::Organ),
            4 => Some(DoomInstrumentKind::FuzzBass),
            5 => Some(DoomInstrumentKind::Guitar),
            6 => Some(DoomInstrumentKind::Bell),
            7 => Some(DoomInstrumentKind::Strings),
            _ => None,
        }
    }

    fn versatile_kind(idx: u8) -> Option<VersatileKind> {
        match idx {
            12 => Some(VersatileKind::RhodesEp),
            13 => Some(VersatileKind::FmKeys),
            14 => Some(VersatileKind::HammondOrgan),
            15 => Some(VersatileKind::Harpsichord),
            16 => Some(VersatileKind::AnalogPoly),
            17 => Some(VersatileKind::Acid303),
            18 => Some(VersatileKind::SupersawLead),
            19 => Some(VersatileKind::AmbientPad),
            20 => Some(VersatileKind::Chiptune8Bit),
            21 => Some(VersatileKind::Sub808Bass),
            22 => Some(VersatileKind::HarpPluck),
            23 => Some(VersatileKind::Marimba),
            24 => Some(VersatileKind::BrassEnsemble),
            25 => Some(VersatileKind::ChoirPad),
            26 => Some(VersatileKind::Flute),
            _ => None,
        }
    }

    fn hard_mode(idx: u8) -> Option<HardMode> {
        match idx {
            8 => Some(HardMode::HardstyleKick),
            9 => Some(HardMode::FrenchcoreKick),
            10 => Some(HardMode::PercKit),
            27 => Some(HardMode::ClassicKit),
            _ => None,
        }
    }

    pub fn set_source(&mut self, idx: u8) {
        if idx != self.source_idx {
            self.piano.all_notes_off();
            self.doom.all_notes_off();
            self.versatile.all_notes_off();
            self.sampler.all_notes_off();
            self.sf2.reset();
            self.shaper.all_notes_off();
            self.test_chord_remaining = 0;
            self.test_seq_active = false;
            self.source_idx = idx;
        }
    }

    pub fn note_on(&mut self, note: u8, velocity: f32) {
        let vel = velocity.clamp(0.0, 1.0);
        self.shaper.note_on(note, vel);
        let src = self.source_idx;
        if let Some(kind) = Self::doom_kind(src) {
            self.doom.note_on(kind, note, vel);
        } else if let Some(kind) = Self::versatile_kind(src) {
            self.versatile.note_on(kind, note, vel);
        } else if let Some(mode) = Self::hard_mode(src) {
            self.hard_perc.note_on(mode, note, vel);
        } else if src == 11 {
            self.sampler.note_on(note, vel);
        } else if src == 1 {
            self.sf2.note_on(note, (vel * 127.0) as u8);
            if !self.sf2.is_loaded() {
                self.piano.note_on(note, vel);
            }
        } else {
            self.piano.note_on(note, vel);
        }
    }

    pub fn note_off(&mut self, note: u8) {
        self.shaper.note_off(note);
        self.piano.note_off(note);
        self.doom.note_off(note);
        self.versatile.note_off(note);
        self.sampler.note_off(note);
        self.sf2.note_off(note);
    }

    pub fn control_change(&mut self, cc: u8, value: f32) {
        let v = value.clamp(0.0, 1.0);
        if cc == 64 {
            let on = v >= 0.5;
            self.piano.set_sustain(on);
            self.doom.set_sustain(on);
            self.versatile.set_sustain(on);
            self.sampler.set_sustain(on);
            self.sf2.control_change(64, (v * 127.0) as u8);
        } else if cc == 1 {
            self.piano.set_mod_wheel(v);
            self.doom.set_mod_wheel(v);
            self.versatile.set_mod_wheel(v);
            self.sf2.control_change(1, (v * 127.0) as u8);
        } else {
            self.sf2.control_change(cc, (v * 127.0) as u8);
        }
    }

    pub fn pitch_bend(&mut self, centered: f32) {
        let c = centered.clamp(-1.0, 1.0);
        self.piano.set_pitch_bend(c);
        self.doom.set_pitch_bend(c);
        self.versatile.set_pitch_bend(c);
        self.hard_perc.set_pitch_bend(c);
        self.sampler.set_pitch_bend(c);
        self.sf2.pitch_bend(c);
    }

    pub fn set_param_norm(&mut self, idx: usize, norm: f32) {
        if idx < NUM_PARAMS {
            self.target_plain[idx] = norm_to_plain(idx, norm);
        }
    }

    pub fn set_bypass(&mut self, slot: usize, bypassed: bool) {
        if slot < self.bypass.len() {
            self.bypass[slot] = bypassed;
        }
    }

    pub fn set_sampler_opts(&mut self, root_note: u8, loop_on: bool) {
        self.sampler_root_note = root_note.clamp(24, 96);
        self.sampler.set_root_note(self.sampler_root_note);
        self.sampler.set_loop_enabled(loop_on);
    }

    pub fn trigger_test(&mut self) {
        self.test_chord_remaining = 0;
        self.test_seq_active = false;
        match self.source_idx {
            11 => {
                // VoiceSampler: root -> -3 -> +4
                let root = self.sampler_root_note;
                self.test_seq_active = true;
                self.test_seq_step = 0;
                self.test_seq_counter = 0;
                self.test_seq_interval = (self.sample_rate * 0.55) as usize;
                self.test_seq_notes = [root, root.saturating_sub(3), root.saturating_add(4), 0];
                self.test_seq_len = 3;
            }
            8 => {
                self.test_seq_active = true;
                self.test_seq_step = 0;
                self.test_seq_counter = 0;
                self.test_seq_interval = (self.sample_rate * 0.40) as usize;
                self.test_seq_notes = [40, 40, 43, 38];
                self.test_seq_len = 4;
            }
            9 => {
                self.test_seq_active = true;
                self.test_seq_step = 0;
                self.test_seq_counter = 0;
                self.test_seq_interval = (self.sample_rate * 0.30) as usize;
                self.test_seq_notes = [45, 45, 48, 43];
                self.test_seq_len = 4;
            }
            10 => {
                self.test_seq_active = true;
                self.test_seq_step = 0;
                self.test_seq_counter = 0;
                self.test_seq_interval = (self.sample_rate * 0.24) as usize;
                self.test_seq_notes = [36, 42, 38, 40];
                self.test_seq_len = 4;
            }
            27 => {
                self.test_seq_active = true;
                self.test_seq_step = 0;
                self.test_seq_counter = 0;
                self.test_seq_interval = (self.sample_rate * 0.24) as usize;
                self.test_seq_notes = [36, 42, 38, 47];
                self.test_seq_len = 4;
            }
            17 | 21 => {
                self.test_seq_active = true;
                self.test_seq_step = 0;
                self.test_seq_counter = 0;
                self.test_seq_interval = (self.sample_rate * 0.24) as usize;
                self.test_seq_notes = [36, 36, 39, 43];
                self.test_seq_len = 4;
            }
            22 | 23 | 26 => {
                self.test_seq_active = true;
                self.test_seq_step = 0;
                self.test_seq_counter = 0;
                self.test_seq_interval = (self.sample_rate * 0.28) as usize;
                self.test_seq_notes = [60, 64, 67, 72];
                self.test_seq_len = 4;
            }
            3 | 7 => {
                let notes = [38, 45, 50, 53];
                self.test_chord_notes = notes;
                self.test_chord_len = 4;
                self.test_chord_remaining = (self.sample_rate * 1.4) as usize;
                for n in notes {
                    self.note_on(n, 0.85);
                }
            }
            4 | 5 => {
                let notes = [38, 45];
                self.test_chord_notes = [38, 45, 0, 0];
                self.test_chord_len = 2;
                self.test_chord_remaining = (self.sample_rate * 1.4) as usize;
                for n in notes {
                    self.note_on(n, 0.92);
                }
            }
            6 => {
                let notes = [38, 50];
                self.test_chord_notes = [38, 50, 0, 0];
                self.test_chord_len = 2;
                self.test_chord_remaining = (self.sample_rate * 1.8) as usize;
                for n in notes {
                    self.note_on(n, 0.90);
                }
            }
            12..=26 => {
                let notes = [57, 60, 64, 67];
                self.test_chord_notes = notes;
                self.test_chord_len = 4;
                self.test_chord_remaining = (self.sample_rate * 1.25) as usize;
                for n in notes {
                    self.note_on(n, 0.80);
                }
            }
            _ => {
                let notes = [60, 64, 67, 74];
                self.test_chord_notes = notes;
                self.test_chord_len = 4;
                self.test_chord_remaining = (self.sample_rate * 1.1) as usize;
                for n in notes {
                    self.note_on(n, 0.78);
                }
            }
        }
    }

    pub fn load_ir(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let data = load_wav_ir_from_bytes(name, bytes, self.sample_rate)?;
        self.convolver = data.convolver;
        Ok(())
    }

    pub fn load_sf2(&mut self, name: &str, bytes: &[u8]) -> Result<usize, String> {
        let loaded = load_soundfont_from_bytes(name, bytes, self.sample_rate)?;
        let (b, p) = loaded
            .presets
            .first()
            .map(|x| (x.bank, x.program))
            .unwrap_or((0, 0));
        let json = encode_presets_json(&loaded.presets);
        let count = loaded.presets.len();
        self.sf2_presets_json = json.into_bytes();
        self.sf2.swap_synth(loaded.synthesizer, b, p);
        Ok(count)
    }

    pub fn select_sf2_preset(&mut self, bank: i32, program: i32) {
        self.sf2.select_preset(bank, program);
    }

    pub fn load_sample_wav(&mut self, name: &str, bytes: &[u8]) -> Result<u8, String> {
        let buf = load_wav_sample_from_bytes(name, bytes, self.sample_rate)?;
        let root = buf.detected_root;
        self.sampler_root_note = root;
        self.sampler.set_root_note(root);
        self.sampler.swap_sample(buf);
        Ok(root)
    }

    pub fn load_sample_pcm(&mut self, mono: &[f32], rec_sr: f32) -> i32 {
        if mono.is_empty() {
            return -1;
        }
        let buf = build_sample_from_pcm("Stem Opname", mono, mono, rec_sr, self.sample_rate);
        let root = buf.detected_root;
        self.sampler_root_note = root;
        self.sampler.set_root_note(root);
        self.sampler.swap_sample(buf);
        root as i32
    }

    pub fn active_voices(&self) -> u32 {
        (self.piano.active_voice_count()
            + self.doom.active_voice_count()
            + self.versatile.active_voice_count()
            + self.hard_perc.active_voice_count()
            + self.sampler.active_voice_count()) as u32
    }

    pub fn process(&mut self, out_l: &mut [f32], out_r: &mut [f32]) {
        let n = out_l.len().min(out_r.len());
        if self.scratch_l.len() < n {
            self.scratch_l.resize(n, 0.0);
            self.scratch_r.resize(n, 0.0);
            self.sf2.ensure_scratch(n);
        }

        let src = self.source_idx;
        if src == 1 {
            self.sf2
                .render_block(&mut self.scratch_l[..n], &mut self.scratch_r[..n], 1.0);
        }

        let drive_on = !self.bypass[0];
        let ir_on = !self.bypass[1];
        let chorus_on = !self.bypass[2];
        let delay_on = !self.bypass[3];
        let reverb_on = !self.bypass[4];
        let a = self.smooth_alpha;

        let mut blk_peak_l = 0.0_f32;
        let mut blk_peak_r = 0.0_f32;

        for i in 0..n {
            // Advance built-in test sequencer
            if self.test_seq_active {
                if self.test_seq_counter == 0 {
                    if self.test_seq_step > 0
                        && matches!(src, 11 | 17 | 21 | 22 | 23 | 26)
                    {
                        self.note_off(self.test_seq_notes[self.test_seq_step - 1]);
                    }
                    let note = self.test_seq_notes[self.test_seq_step];
                    self.note_on(note, 0.95);
                    self.test_seq_step += 1;
                    if self.test_seq_step >= self.test_seq_len {
                        self.test_seq_active = false;
                        if matches!(src, 11 | 17 | 21 | 22 | 23 | 26) {
                            self.test_chord_notes = [note, 0, 0, 0];
                            self.test_chord_len = 1;
                            self.test_chord_remaining = (self.sample_rate * 0.55) as usize;
                        }
                    } else {
                        self.test_seq_counter = self.test_seq_interval;
                    }
                } else {
                    self.test_seq_counter -= 1;
                }
            }

            if self.test_chord_remaining > 0 {
                self.test_chord_remaining -= 1;
                if self.test_chord_remaining == 0 {
                    let notes = self.test_chord_notes;
                    let nlen = self.test_chord_len;
                    for &note in &notes[..nlen] {
                        self.note_off(note);
                    }
                }
            }

            for idx in 0..NUM_PARAMS {
                self.smooth_plain[idx] += a * (self.target_plain[idx] - self.smooth_plain[idx]);
            }

            let p_bright = self.smooth_plain[P_PIANO_BRIGHT];
            let p_hammer = self.smooth_plain[P_PIANO_HAMMER];
            let p_release = self.smooth_plain[P_PIANO_RELEASE];
            let p_level = self.smooth_plain[P_PIANO_LEVEL];
            let shaper_params = ShaperParams {
                attack_sec: self.smooth_plain[P_INST_ATTACK],
                cutoff_hz: self.smooth_plain[P_INST_CUTOFF],
                resonance: self.smooth_plain[P_INST_RESO],
                bass_db: self.smooth_plain[P_INST_BASS],
                air_db: self.smooth_plain[P_INST_AIR],
                vibrato: self.smooth_plain[P_INST_VIBRATO],
                tremolo: self.smooth_plain[P_INST_TREMOLO],
                mod_rate_hz: self.smooth_plain[P_INST_MOD_RATE],
                width: self.smooth_plain[P_INST_WIDTH],
                sub_level: self.smooth_plain[P_INST_SUB],
                crush: self.smooth_plain[P_INST_CRUSH],
            };

            let (mut l, mut r) = match src {
                0 => self.piano.process_sample(p_bright, p_hammer, p_release, p_level),
                1 => {
                    if self.sf2.is_loaded() {
                        (self.scratch_l[i] * p_level, self.scratch_r[i] * p_level)
                    } else {
                        self.piano.process_sample(p_bright, p_hammer, p_release, p_level)
                    }
                }
                2 => (0.0, 0.0), // Audio In silent in browser unless mic routed
                3..=7 => self.doom.process_sample(p_bright, p_hammer, p_release, p_level),
                8..=10 | 27 => self.hard_perc.process_sample(p_bright, p_hammer, p_release, p_level),
                11 => self.sampler.process_sample(p_bright, p_hammer, p_release, p_level),
                12..=26 => self.versatile.process_sample(p_bright, p_hammer, p_release, p_level),
                _ => self.piano.process_sample(p_bright, p_hammer, p_release, p_level),
            };

            (l, r) = self.shaper.process_sample(l, r, &shaper_params);

            if drive_on {
                (l, r) = self.drive.process_sample(
                    l,
                    r,
                    self.smooth_plain[P_DRIVE_AMT],
                    self.smooth_plain[P_DRIVE_TONE],
                );
            }
            if ir_on {
                (l, r) = self.convolver.process_sample(
                    l,
                    r,
                    self.smooth_plain[P_IR_MIX],
                    self.smooth_plain[P_IR_LOWCUT],
                    self.smooth_plain[P_IR_HIGHCUT],
                );
            }
            if chorus_on && self.smooth_plain[P_CHORUS_MIX] > 0.001 {
                (l, r) = self.chorus.process_sample(
                    l,
                    r,
                    self.smooth_plain[P_CHORUS_RATE],
                    self.smooth_plain[P_CHORUS_DEPTH],
                    self.smooth_plain[P_CHORUS_MIX],
                );
            }
            if delay_on && self.smooth_plain[P_DELAY_MIX] > 0.001 {
                (l, r) = self.delay.process_sample(
                    l,
                    r,
                    self.smooth_plain[P_DELAY_TIME],
                    self.smooth_plain[P_DELAY_FB],
                    self.smooth_plain[P_DELAY_MIX],
                );
            }
            if reverb_on && self.smooth_plain[P_REV_MIX] > 0.001 {
                (l, r) = self.reverb.process_sample(
                    l,
                    r,
                    self.smooth_plain[P_REV_SIZE],
                    self.smooth_plain[P_REV_DAMP],
                    self.smooth_plain[P_REV_MIX],
                );
            }

            let master = self.smooth_plain[P_MASTER_GAIN];
            l = (l * master).tanh();
            r = (r * master).tanh();
            out_l[i] = l;
            out_r[i] = r;

            blk_peak_l = blk_peak_l.max(l.abs());
            blk_peak_r = blk_peak_r.max(r.abs());
        }

        let decay = self.peak_decay.powi(n as i32);
        self.peak_l = (self.peak_l * decay).max(blk_peak_l).min(1.0);
        self.peak_r = (self.peak_r * decay).max(blk_peak_r).min(1.0);
    }
}

// ==================== ZERO-GLUE C ABI FOR AUDIOWORKLET ====================

#[no_mangle]
pub extern "C" fn ketten_alloc(len: usize) -> *mut u8 {
    let mut buf = Vec::<u8>::with_capacity(len.max(1));
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr
}

#[no_mangle]
pub unsafe extern "C" fn ketten_free(ptr: *mut u8, len: usize) {
    if !ptr.is_null() {
        let _ = Vec::from_raw_parts(ptr, 0, len.max(1));
    }
}

#[no_mangle]
pub extern "C" fn ketten_create(sample_rate: f32) -> *mut WasmKettenEngine {
    Box::into_raw(Box::new(WasmKettenEngine::new(sample_rate)))
}

#[no_mangle]
pub unsafe extern "C" fn ketten_destroy(ptr: *mut WasmKettenEngine) {
    if !ptr.is_null() {
        let _ = Box::from_raw(ptr);
    }
}

#[no_mangle]
pub unsafe extern "C" fn ketten_note_on(ptr: *mut WasmKettenEngine, note: u8, velocity: f32) {
    if let Some(e) = ptr.as_mut() {
        e.note_on(note, velocity);
    }
}

#[no_mangle]
pub unsafe extern "C" fn ketten_note_off(ptr: *mut WasmKettenEngine, note: u8) {
    if let Some(e) = ptr.as_mut() {
        e.note_off(note);
    }
}

#[no_mangle]
pub unsafe extern "C" fn ketten_control_change(ptr: *mut WasmKettenEngine, cc: u8, value: f32) {
    if let Some(e) = ptr.as_mut() {
        e.control_change(cc, value);
    }
}

#[no_mangle]
pub unsafe extern "C" fn ketten_pitch_bend(ptr: *mut WasmKettenEngine, centered: f32) {
    if let Some(e) = ptr.as_mut() {
        e.pitch_bend(centered);
    }
}

#[no_mangle]
pub unsafe extern "C" fn ketten_set_source(ptr: *mut WasmKettenEngine, source_idx: u8) {
    if let Some(e) = ptr.as_mut() {
        e.set_source(source_idx);
    }
}

#[no_mangle]
pub unsafe extern "C" fn ketten_set_param_norm(ptr: *mut WasmKettenEngine, param_idx: u32, norm: f32) {
    if let Some(e) = ptr.as_mut() {
        e.set_param_norm(param_idx as usize, norm);
    }
}

#[no_mangle]
pub unsafe extern "C" fn ketten_set_bypass(ptr: *mut WasmKettenEngine, fx_slot: u32, bypassed: u8) {
    if let Some(e) = ptr.as_mut() {
        e.set_bypass(fx_slot as usize, bypassed != 0);
    }
}

#[no_mangle]
pub unsafe extern "C" fn ketten_set_sampler_opts(ptr: *mut WasmKettenEngine, root_note: u8, loop_on: u8) {
    if let Some(e) = ptr.as_mut() {
        e.set_sampler_opts(root_note, loop_on != 0);
    }
}

#[no_mangle]
pub unsafe extern "C" fn ketten_trigger_test(ptr: *mut WasmKettenEngine) {
    if let Some(e) = ptr.as_mut() {
        e.trigger_test();
    }
}

#[no_mangle]
pub unsafe extern "C" fn ketten_load_ir(
    ptr: *mut WasmKettenEngine,
    name_ptr: *const u8,
    name_len: usize,
    data_ptr: *const u8,
    data_len: usize,
) -> i32 {
    let Some(e) = ptr.as_mut() else { return -1 };
    if data_ptr.is_null() || data_len == 0 {
        return -2;
    }
    let name = if !name_ptr.is_null() && name_len > 0 {
        std::str::from_utf8(std::slice::from_raw_parts(name_ptr, name_len)).unwrap_or("IR")
    } else {
        "IR"
    };
    let bytes = std::slice::from_raw_parts(data_ptr, data_len);
    match e.load_ir(name, bytes) {
        Ok(()) => 0,
        Err(_) => -3,
    }
}

#[no_mangle]
pub unsafe extern "C" fn ketten_load_sf2(
    ptr: *mut WasmKettenEngine,
    name_ptr: *const u8,
    name_len: usize,
    data_ptr: *const u8,
    data_len: usize,
) -> i32 {
    let Some(e) = ptr.as_mut() else { return -1 };
    if data_ptr.is_null() || data_len == 0 {
        return -2;
    }
    let name = if !name_ptr.is_null() && name_len > 0 {
        std::str::from_utf8(std::slice::from_raw_parts(name_ptr, name_len)).unwrap_or("SoundFont")
    } else {
        "SoundFont"
    };
    let bytes = std::slice::from_raw_parts(data_ptr, data_len);
    match e.load_sf2(name, bytes) {
        Ok(cnt) => cnt as i32,
        Err(_) => -3,
    }
}

#[no_mangle]
pub unsafe extern "C" fn ketten_sf2_presets_ptr(ptr: *const WasmKettenEngine) -> *const u8 {
    ptr.as_ref()
        .map(|e| e.sf2_presets_json.as_ptr())
        .unwrap_or(std::ptr::null())
}

#[no_mangle]
pub unsafe extern "C" fn ketten_sf2_presets_len(ptr: *const WasmKettenEngine) -> usize {
    ptr.as_ref().map(|e| e.sf2_presets_json.len()).unwrap_or(0)
}

#[no_mangle]
pub unsafe extern "C" fn ketten_select_sf2_preset(
    ptr: *mut WasmKettenEngine,
    bank: i32,
    program: i32,
) {
    if let Some(e) = ptr.as_mut() {
        e.select_sf2_preset(bank, program);
    }
}

#[no_mangle]
pub unsafe extern "C" fn ketten_load_sample_wav(
    ptr: *mut WasmKettenEngine,
    name_ptr: *const u8,
    name_len: usize,
    data_ptr: *const u8,
    data_len: usize,
) -> i32 {
    let Some(e) = ptr.as_mut() else { return -1 };
    if data_ptr.is_null() || data_len == 0 {
        return -2;
    }
    let name = if !name_ptr.is_null() && name_len > 0 {
        std::str::from_utf8(std::slice::from_raw_parts(name_ptr, name_len)).unwrap_or("Sample")
    } else {
        "Sample"
    };
    let bytes = std::slice::from_raw_parts(data_ptr, data_len);
    match e.load_sample_wav(name, bytes) {
        Ok(root) => root as i32,
        Err(_) => -3,
    }
}

#[no_mangle]
pub unsafe extern "C" fn ketten_load_sample_pcm(
    ptr: *mut WasmKettenEngine,
    samples_ptr: *const f32,
    num_samples: usize,
    rec_sr: f32,
) -> i32 {
    let Some(e) = ptr.as_mut() else { return -1 };
    if samples_ptr.is_null() || num_samples == 0 {
        return -2;
    }
    let slice = std::slice::from_raw_parts(samples_ptr, num_samples);
    e.load_sample_pcm(slice, rec_sr)
}

#[no_mangle]
pub unsafe extern "C" fn ketten_process(
    ptr: *mut WasmKettenEngine,
    out_l_ptr: *mut f32,
    out_r_ptr: *mut f32,
    num_frames: usize,
) {
    let Some(e) = ptr.as_mut() else { return };
    if out_l_ptr.is_null() || out_r_ptr.is_null() || num_frames == 0 {
        return;
    }
    let out_l = std::slice::from_raw_parts_mut(out_l_ptr, num_frames);
    let out_r = std::slice::from_raw_parts_mut(out_r_ptr, num_frames);
    e.process(out_l, out_r);
}

#[no_mangle]
pub unsafe extern "C" fn ketten_peak_l(ptr: *const WasmKettenEngine) -> f32 {
    ptr.as_ref().map(|e| e.peak_l).unwrap_or(0.0)
}

#[no_mangle]
pub unsafe extern "C" fn ketten_peak_r(ptr: *const WasmKettenEngine) -> f32 {
    ptr.as_ref().map(|e| e.peak_r).unwrap_or(0.0)
}

#[no_mangle]
pub unsafe extern "C" fn ketten_active_voices(ptr: *const WasmKettenEngine) -> u32 {
    ptr.as_ref().map(|e| e.active_voices()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wasm_engine_all_sources_render_finite_audio() {
        let mut engine = WasmKettenEngine::new(48_000.0);
        let mut out_l = [0.0_f32; 512];
        let mut out_r = [0.0_f32; 512];

        for idx in 0..NUM_PARAMS {
            engine.set_param_norm(idx, default_norms()[idx]);
        }

        for src in 0u8..=27 {
            if src == 2 {
                continue; // AudioIn silent in WASM
            }
            engine.set_source(src);
            engine.note_on(if src == 10 || src == 27 { 36 } else { 60 }, 0.9);
            let mut max_amp = 0.0_f32;
            for _ in 0..4 {
                engine.process(&mut out_l, &mut out_r);
                for (&l, &r) in out_l.iter().zip(out_r.iter()) {
                    assert!(l.is_finite() && r.is_finite(), "Non-finite on src {src}");
                    max_amp = max_amp.max(l.abs()).max(r.abs());
                }
            }
            // Source 1 falls back to Piano when no SF2 is loaded yet
            assert!(max_amp > 1e-4, "Source {src} produced silence (peak={max_amp})");
            engine.note_off(60);
        }
    }

    #[test]
    fn wasm_engine_loads_wav_ir_from_bytes() {
        let mut engine = WasmKettenEngine::new(48_000.0);
        // Minimal 16-bit mono PCM WAV containing a single impulse sample
        let num_samples = 64u32;
        let data_bytes = num_samples * 2;
        let mut wav = Vec::with_capacity(44 + data_bytes as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&48_000u32.to_le_bytes());
        wav.extend_from_slice(&(48_000u32 * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_bytes.to_le_bytes());
        wav.extend_from_slice(&16384i16.to_le_bytes());
        for _ in 1..num_samples {
            wav.extend_from_slice(&0i16.to_le_bytes());
        }

        engine.load_ir("Dirac", &wav).expect("Valid WAV IR bytes should load");
        engine.note_on(60, 0.85);
        let mut out_l = [0.0_f32; 512];
        let mut out_r = [0.0_f32; 512];
        engine.process(&mut out_l, &mut out_r);
        assert!(out_l.iter().all(|x| x.is_finite()) && out_r.iter().all(|x| x.is_finite()));
    }
}
