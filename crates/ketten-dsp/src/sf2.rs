use rustysynth::{SoundFont, Synthesizer, SynthesizerSettings};
use std::fs::File;
use std::path::Path;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sf2PresetInfo {
    pub bank: i32,
    pub program: i32,
    pub name: String,
}

pub struct LoadedSf2 {
    pub name: String,
    pub path: String,
    pub presets: Vec<Sf2PresetInfo>,
    pub synthesizer: Synthesizer,
}

fn build_loaded_sf2<R: std::io::Read + std::io::Seek>(
    mut reader: R,
    name: String,
    path: String,
    sample_rate: f32,
) -> Result<LoadedSf2, String> {
    let sf2 = Arc::new(
        SoundFont::new(&mut reader)
            .map_err(|e| format!("Ongeldig .sf2 bestand ({name}): {e}"))?,
    );

    let mut presets: Vec<Sf2PresetInfo> = sf2
        .get_presets()
        .iter()
        .map(|p| Sf2PresetInfo {
            bank: p.get_bank_number(),
            program: p.get_patch_number(),
            name: p.get_name().to_string(),
        })
        .collect();

    presets.sort_by_key(|p| (p.bank, p.program));

    let settings = SynthesizerSettings::new(sample_rate.max(8000.0) as i32);
    let mut synthesizer = Synthesizer::new(&sf2, &settings)
        .map_err(|e| format!("Kan rustysynth niet initialiseren: {e}"))?;

    if let Some(first) = presets.first() {
        if first.bank == 128 {
            synthesizer.process_midi_message(9, 0xC0, first.program.clamp(0, 127), 0);
        } else {
            synthesizer.process_midi_message(0, 0xB0, 0, first.bank.clamp(0, 127));
            synthesizer.process_midi_message(0, 0xC0, first.program.clamp(0, 127), 0);
        }
    }

    Ok(LoadedSf2 {
        name,
        path,
        presets,
        synthesizer,
    })
}

pub fn load_soundfont(path: &Path, sample_rate: f32) -> Result<LoadedSf2, String> {
    let file = File::open(path)
        .map_err(|e| format!("Kan SoundFont niet openen ({}): {e}", path.display()))?;
    let name = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "SoundFont".to_string());
    build_loaded_sf2(file, name, path.to_string_lossy().to_string(), sample_rate)
}

pub fn load_soundfont_from_bytes(
    name: &str,
    bytes: &[u8],
    sample_rate: f32,
) -> Result<LoadedSf2, String> {
    let cursor = std::io::Cursor::new(bytes);
    build_loaded_sf2(cursor, name.to_string(), String::new(), sample_rate)
}

pub struct Sf2Engine {
    synth: Option<Synthesizer>,
    scratch_l: Vec<f32>,
    scratch_r: Vec<f32>,
    sample_rate: f32,
    current_bank: i32,
    current_program: i32,
}

impl Sf2Engine {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            synth: None,
            scratch_l: vec![0.0; 256],
            scratch_r: vec![0.0; 256],
            sample_rate: sample_rate.max(8000.0),
            current_bank: 0,
            current_program: 0,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate.max(8000.0);
    }

    pub fn is_loaded(&self) -> bool {
        self.synth.is_some()
    }

    #[inline]
    fn active_channel(&self) -> i32 {
        if self.current_bank == 128 {
            9
        } else {
            0
        }
    }

    pub fn swap_synth(&mut self, synth: Synthesizer, bank: i32, program: i32) {
        self.synth = Some(synth);
        self.current_bank = bank;
        self.current_program = program;
        if let Some(s) = &mut self.synth {
            if bank == 128 {
                s.process_midi_message(9, 0xC0, program.clamp(0, 127), 0);
            } else {
                s.process_midi_message(0, 0xB0, 0, bank.clamp(0, 127));
                s.process_midi_message(0, 0xC0, program.clamp(0, 127), 0);
            }
        }
    }

    pub fn select_preset(&mut self, bank: i32, program: i32) {
        self.current_bank = bank;
        self.current_program = program;
        if let Some(s) = &mut self.synth {
            s.note_off_all(false);
            if bank == 128 {
                s.process_midi_message(9, 0xC0, program.clamp(0, 127), 0);
            } else {
                s.process_midi_message(0, 0xB0, 0, bank.clamp(0, 127));
                s.process_midi_message(0, 0xC0, program.clamp(0, 127), 0);
            }
        }
    }

    pub fn note_on(&mut self, note: u8, velocity: u8) {
        let ch = self.active_channel();
        if let Some(s) = &mut self.synth {
            s.note_on(ch, note as i32, velocity as i32);
        }
    }

    pub fn note_off(&mut self, note: u8) {
        let ch = self.active_channel();
        if let Some(s) = &mut self.synth {
            s.note_off(ch, note as i32);
        }
    }

    pub fn control_change(&mut self, cc: u8, value: u8) {
        let ch = self.active_channel();
        if let Some(s) = &mut self.synth {
            s.process_midi_message(ch, 0xB0, cc as i32, value as i32);
        }
    }

    pub fn pitch_bend(&mut self, value_minus1_to_1: f32) {
        let ch = self.active_channel();
        if let Some(s) = &mut self.synth {
            let v14 = ((value_minus1_to_1.clamp(-1.0, 1.0) * 8191.0) + 8192.0) as i32;
            let lsb = v14 & 0x7F;
            let msb = (v14 >> 7) & 0x7F;
            s.process_midi_message(ch, 0xE0, lsb, msb);
        }
    }

    pub fn reset(&mut self) {
        if let Some(s) = &mut self.synth {
            s.reset();
            if self.current_bank == 128 {
                s.process_midi_message(9, 0xC0, self.current_program.clamp(0, 127), 0);
            } else {
                s.process_midi_message(0, 0xB0, 0, self.current_bank.clamp(0, 127));
                s.process_midi_message(0, 0xC0, self.current_program.clamp(0, 127), 0);
            }
        }
    }

    pub fn ensure_scratch(&mut self, len: usize) {
        if self.scratch_l.len() < len {
            self.scratch_l.resize(len, 0.0);
            self.scratch_r.resize(len, 0.0);
        }
    }

    pub fn render_block(&mut self, out_l: &mut [f32], out_r: &mut [f32], level: f32) {
        let len = out_l.len().min(out_r.len());
        if let Some(s) = &mut self.synth {
            let mut offset = 0;
            while offset < len {
                let chunk = (len - offset).min(self.scratch_l.len());
                s.render(&mut self.scratch_l[..chunk], &mut self.scratch_r[..chunk]);
                for i in 0..chunk {
                    out_l[offset + i] = self.scratch_l[i] * level;
                    out_r[offset + i] = self.scratch_r[i] * level;
                }
                offset += chunk;
            }
        } else {
            out_l[..len].fill(0.0);
            out_r[..len].fill(0.0);
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }
}
