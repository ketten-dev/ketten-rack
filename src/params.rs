use crate::mapping::{MappingConfig, TargetParam};
use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use parking_lot::Mutex;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceCategory {
    Keys,
    Synth,
    BassOrch,
    Doom,
    HardDrums,
    SoundFont,
    SamplerIo,
}

impl SourceCategory {
    pub const ALL: &[SourceCategory] = &[
        Self::Keys,
        Self::Synth,
        Self::BassOrch,
        Self::Doom,
        Self::HardDrums,
        Self::SoundFont,
        Self::SamplerIo,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Keys => "Keys & Organ",
            Self::Synth => "Synths & Leads",
            Self::BassOrch => "Bass, Pluck & Orkest",
            Self::Doom => "Doom Metal",
            Self::HardDrums => "Hardstyle & Drums",
            Self::SoundFont => "SoundFont (.sf2)",
            Self::SamplerIo => "Sampler & Audio In",
        }
    }
}

#[derive(Enum, PartialEq, Eq, Clone, Copy, Debug)]
pub enum SoundSource {
    #[id = "piano"]
    #[name = "Ketten Piano"]
    Piano,
    #[id = "sf2"]
    #[name = "SoundFont (.sf2)"]
    SoundFont,
    #[id = "audio_in"]
    #[name = "Audio In (GP-5 / FX)"]
    AudioIn,
    #[id = "doom_organ"]
    #[name = "Doom Orgel"]
    DoomOrgan,
    #[id = "doom_fuzz_bass"]
    #[name = "Doom Fuzz Bass"]
    DoomFuzzBass,
    #[id = "doom_guitar"]
    #[name = "Doom Gitaar"]
    DoomGuitar,
    #[id = "doom_bell"]
    #[name = "Doom Klok"]
    DoomBell,
    #[id = "doom_strings"]
    #[name = "Dark Strings"]
    DoomStrings,
    #[id = "hs_kick"]
    #[name = "Hardstyle Kick"]
    HardstyleKick,
    #[id = "fc_kick"]
    #[name = "Frenchcore Kick"]
    FrenchcoreKick,
    #[id = "hard_perc"]
    #[name = "Hard/FC Perc Kit"]
    HardPercKit,
    #[id = "voice_sampler"]
    #[name = "Stem Sampler"]
    VoiceSampler,
    // New open-source Rust DSP instruments (12..=27)
    #[id = "rhodes_ep"]
    #[name = "Rhodes EP"]
    RhodesEp,
    #[id = "fm_keys"]
    #[name = "FM DX Keys"]
    FmKeys,
    #[id = "hammond_organ"]
    #[name = "Hammond Orgel"]
    HammondOrgan,
    #[id = "harpsichord"]
    #[name = "Klavecimbel"]
    Harpsichord,
    #[id = "analog_poly"]
    #[name = "Analog Polysynth"]
    AnalogPoly,
    #[id = "acid_303"]
    #[name = "Acid 303 Bass"]
    Acid303,
    #[id = "supersaw_lead"]
    #[name = "Supersaw Lead"]
    SupersawLead,
    #[id = "ambient_pad"]
    #[name = "Ambient Pad"]
    AmbientPad,
    #[id = "chiptune_8bit"]
    #[name = "Chiptune 8-Bit"]
    Chiptune8Bit,
    #[id = "sub_808_bass"]
    #[name = "808 Sub Bass"]
    Sub808Bass,
    #[id = "harp_pluck"]
    #[name = "Acoustic Harp"]
    HarpPluck,
    #[id = "marimba"]
    #[name = "Marimba / Kalimba"]
    Marimba,
    #[id = "brass_ensemble"]
    #[name = "Brass Ensemble"]
    BrassEnsemble,
    #[id = "choir_pad"]
    #[name = "Choir Pad"]
    ChoirPad,
    #[id = "flute"]
    #[name = "Flute / Woodwind"]
    Flute,
    #[id = "classic_drum_kit"]
    #[name = "808 / 909 Drum Kit"]
    ClassicDrumKit,
}

impl SoundSource {
    pub const ALL: &[SoundSource] = &[
        // Keys & Organ
        Self::Piano,
        Self::RhodesEp,
        Self::FmKeys,
        Self::HammondOrgan,
        Self::Harpsichord,
        // Synths & Leads
        Self::AnalogPoly,
        Self::Acid303,
        Self::SupersawLead,
        Self::AmbientPad,
        Self::Chiptune8Bit,
        // Bass, Pluck & Orkest
        Self::Sub808Bass,
        Self::HarpPluck,
        Self::Marimba,
        Self::BrassEnsemble,
        Self::ChoirPad,
        Self::Flute,
        // Doom Metal
        Self::DoomOrgan,
        Self::DoomFuzzBass,
        Self::DoomGuitar,
        Self::DoomBell,
        Self::DoomStrings,
        // Hardstyle & Drums
        Self::HardstyleKick,
        Self::FrenchcoreKick,
        Self::HardPercKit,
        Self::ClassicDrumKit,
        // SoundFont
        Self::SoundFont,
        // Sampler & Audio In
        Self::VoiceSampler,
        Self::AudioIn,
    ];

    pub fn category(self) -> SourceCategory {
        match self {
            Self::Piano | Self::RhodesEp | Self::FmKeys | Self::HammondOrgan | Self::Harpsichord => {
                SourceCategory::Keys
            }
            Self::AnalogPoly
            | Self::Acid303
            | Self::SupersawLead
            | Self::AmbientPad
            | Self::Chiptune8Bit => SourceCategory::Synth,
            Self::Sub808Bass
            | Self::HarpPluck
            | Self::Marimba
            | Self::BrassEnsemble
            | Self::ChoirPad
            | Self::Flute => SourceCategory::BassOrch,
            Self::DoomOrgan
            | Self::DoomFuzzBass
            | Self::DoomGuitar
            | Self::DoomBell
            | Self::DoomStrings => SourceCategory::Doom,
            Self::HardstyleKick
            | Self::FrenchcoreKick
            | Self::HardPercKit
            | Self::ClassicDrumKit => SourceCategory::HardDrums,
            Self::SoundFont => SourceCategory::SoundFont,
            Self::VoiceSampler | Self::AudioIn => SourceCategory::SamplerIo,
        }
    }

    pub fn for_category(cat: SourceCategory) -> &'static [SoundSource] {
        match cat {
            SourceCategory::Keys => &[
                Self::Piano,
                Self::RhodesEp,
                Self::FmKeys,
                Self::HammondOrgan,
                Self::Harpsichord,
            ],
            SourceCategory::Synth => &[
                Self::AnalogPoly,
                Self::Acid303,
                Self::SupersawLead,
                Self::AmbientPad,
                Self::Chiptune8Bit,
            ],
            SourceCategory::BassOrch => &[
                Self::Sub808Bass,
                Self::HarpPluck,
                Self::Marimba,
                Self::BrassEnsemble,
                Self::ChoirPad,
                Self::Flute,
            ],
            SourceCategory::Doom => &[
                Self::DoomOrgan,
                Self::DoomFuzzBass,
                Self::DoomGuitar,
                Self::DoomBell,
                Self::DoomStrings,
            ],
            SourceCategory::HardDrums => &[
                Self::HardstyleKick,
                Self::FrenchcoreKick,
                Self::HardPercKit,
                Self::ClassicDrumKit,
            ],
            SourceCategory::SoundFont => &[Self::SoundFont],
            SourceCategory::SamplerIo => &[Self::VoiceSampler, Self::AudioIn],
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Piano => "Ketten Piano",
            Self::SoundFont => "SoundFont (.sf2)",
            Self::AudioIn => "Audio In (GP-5)",
            Self::DoomOrgan => "Doom Orgel",
            Self::DoomFuzzBass => "Doom Fuzz Bass",
            Self::DoomGuitar => "Doom Gitaar",
            Self::DoomBell => "Doom Klok",
            Self::DoomStrings => "Dark Strings",
            Self::HardstyleKick => "Hardstyle Kick",
            Self::FrenchcoreKick => "Frenchcore Kick",
            Self::HardPercKit => "Hard/FC Perc Kit",
            Self::VoiceSampler => "Stem Sampler",
            Self::RhodesEp => "Rhodes EP",
            Self::FmKeys => "FM DX Keys",
            Self::HammondOrgan => "Hammond Orgel",
            Self::Harpsichord => "Klavecimbel",
            Self::AnalogPoly => "Analog Polysynth",
            Self::Acid303 => "Acid 303 Bass",
            Self::SupersawLead => "Supersaw Lead",
            Self::AmbientPad => "Ambient Pad",
            Self::Chiptune8Bit => "Chiptune 8-Bit",
            Self::Sub808Bass => "808 Sub Bass",
            Self::HarpPluck => "Acoustic Harp",
            Self::Marimba => "Marimba / Kalimba",
            Self::BrassEnsemble => "Brass Ensemble",
            Self::ChoirPad => "Choir Pad",
            Self::Flute => "Flute / Woodwind",
            Self::ClassicDrumKit => "808 / 909 Drum Kit",
        }
    }

    pub fn to_index(self) -> u8 {
        match self {
            Self::Piano => 0,
            Self::SoundFont => 1,
            Self::AudioIn => 2,
            Self::DoomOrgan => 3,
            Self::DoomFuzzBass => 4,
            Self::DoomGuitar => 5,
            Self::DoomBell => 6,
            Self::DoomStrings => 7,
            Self::HardstyleKick => 8,
            Self::FrenchcoreKick => 9,
            Self::HardPercKit => 10,
            Self::VoiceSampler => 11,
            Self::RhodesEp => 12,
            Self::FmKeys => 13,
            Self::HammondOrgan => 14,
            Self::Harpsichord => 15,
            Self::AnalogPoly => 16,
            Self::Acid303 => 17,
            Self::SupersawLead => 18,
            Self::AmbientPad => 19,
            Self::Chiptune8Bit => 20,
            Self::Sub808Bass => 21,
            Self::HarpPluck => 22,
            Self::Marimba => 23,
            Self::BrassEnsemble => 24,
            Self::ChoirPad => 25,
            Self::Flute => 26,
            Self::ClassicDrumKit => 27,
        }
    }

    pub fn from_index(idx: u8) -> Self {
        match idx {
            0 => Self::Piano,
            1 => Self::SoundFont,
            2 => Self::AudioIn,
            3 => Self::DoomOrgan,
            4 => Self::DoomFuzzBass,
            5 => Self::DoomGuitar,
            6 => Self::DoomBell,
            7 => Self::DoomStrings,
            8 => Self::HardstyleKick,
            9 => Self::FrenchcoreKick,
            10 => Self::HardPercKit,
            11 => Self::VoiceSampler,
            12 => Self::RhodesEp,
            13 => Self::FmKeys,
            14 => Self::HammondOrgan,
            15 => Self::Harpsichord,
            16 => Self::AnalogPoly,
            17 => Self::Acid303,
            18 => Self::SupersawLead,
            19 => Self::AmbientPad,
            20 => Self::Chiptune8Bit,
            21 => Self::Sub808Bass,
            22 => Self::HarpPluck,
            23 => Self::Marimba,
            24 => Self::BrassEnsemble,
            25 => Self::ChoirPad,
            26 => Self::Flute,
            27 => Self::ClassicDrumKit,
            _ => Self::Piano,
        }
    }

    pub fn oled_name(self) -> &'static str {
        match self {
            Self::Piano => "Ketten Piano",
            Self::SoundFont => "SoundFont .sf2",
            Self::VoiceSampler => "Stem Sampler",
            Self::AudioIn => "Audio In GP-5",
            Self::DoomOrgan => "Doom Orgel",
            Self::DoomFuzzBass => "Fuzz Bass",
            Self::DoomGuitar => "Doom Gitaar",
            Self::DoomBell => "Doom Klok",
            Self::DoomStrings => "Dark Strings",
            Self::HardstyleKick => "Hardstyle Kick",
            Self::FrenchcoreKick => "Frenchcore Kick",
            Self::HardPercKit => "Hard/FC Kit",
            Self::RhodesEp => "Rhodes EP",
            Self::FmKeys => "FM DX Keys",
            Self::HammondOrgan => "Hammond Orgel",
            Self::Harpsichord => "Klavecimbel",
            Self::AnalogPoly => "Analog Poly",
            Self::Acid303 => "Acid 303 Bass",
            Self::SupersawLead => "Supersaw Lead",
            Self::AmbientPad => "Ambient Pad",
            Self::Chiptune8Bit => "Chiptune 8-Bit",
            Self::Sub808Bass => "808 Sub Bass",
            Self::HarpPluck => "Acoustic Harp",
            Self::Marimba => "Marimba",
            Self::BrassEnsemble => "Brass Ensemble",
            Self::ChoirPad => "Choir Pad",
            Self::Flute => "Flute",
            Self::ClassicDrumKit => "808/909 Kit",
        }
    }

    pub fn dash_short(self) -> &'static str {
        match self {
            Self::Piano => "Piano",
            Self::SoundFont => "SF2",
            Self::VoiceSampler => "Sampler",
            Self::AudioIn => "AudioIn",
            Self::DoomOrgan => "DoomOrg",
            Self::DoomFuzzBass => "FuzzBas",
            Self::DoomGuitar => "DoomGtr",
            Self::DoomBell => "DoomBel",
            Self::DoomStrings => "Strings",
            Self::HardstyleKick => "HS Kick",
            Self::FrenchcoreKick => "FC Kick",
            Self::HardPercKit => "HardKit",
            Self::RhodesEp => "Rhodes",
            Self::FmKeys => "FM Keys",
            Self::HammondOrgan => "Hammond",
            Self::Harpsichord => "Clavcm",
            Self::AnalogPoly => "Analog",
            Self::Acid303 => "Acid303",
            Self::SupersawLead => "SprSaw",
            Self::AmbientPad => "AmbPad",
            Self::Chiptune8Bit => "Chip8b",
            Self::Sub808Bass => "808Bass",
            Self::HarpPluck => "Harp",
            Self::Marimba => "Marimba",
            Self::BrassEnsemble => "Brass",
            Self::ChoirPad => "Choir",
            Self::Flute => "Flute",
            Self::ClassicDrumKit => "808Kit",
        }
    }
}

#[derive(Params)]
pub struct KettenParams {
    #[persist = "editor-state"]
    pub editor_state: Arc<EguiState>,

    #[persist = "mapping-config"]
    pub mapping_json: Arc<Mutex<String>>,

    #[persist = "last-ir-path"]
    pub last_ir_path: Arc<Mutex<String>>,

    #[persist = "last-sf2-path"]
    pub last_sf2_path: Arc<Mutex<String>>,

    #[persist = "last-sample-path"]
    pub last_sample_path: Arc<Mutex<String>>,

    // Source
    #[id = "source"]
    pub source: EnumParam<SoundSource>,

    // Piano
    #[id = "piano_bright"]
    pub piano_brightness: FloatParam,
    #[id = "piano_hammer"]
    pub piano_hammer: FloatParam,
    #[id = "piano_release"]
    pub piano_release: FloatParam,
    #[id = "piano_level"]
    pub piano_level: FloatParam,

    // Drive
    #[id = "drive_bypass"]
    pub drive_bypass: BoolParam,
    #[id = "drive_amt"]
    pub drive_amount: FloatParam,
    #[id = "drive_tone"]
    pub drive_tone: FloatParam,

    // Valeton GP-5 IR Convolver
    #[id = "ir_bypass"]
    pub ir_bypass: BoolParam,
    #[id = "ir_mix"]
    pub ir_mix: FloatParam,
    #[id = "ir_lowcut"]
    pub ir_lowcut: FloatParam,
    #[id = "ir_highcut"]
    pub ir_highcut: FloatParam,

    // Chorus
    #[id = "chorus_bypass"]
    pub chorus_bypass: BoolParam,
    #[id = "chorus_rate"]
    pub chorus_rate: FloatParam,
    #[id = "chorus_depth"]
    pub chorus_depth: FloatParam,
    #[id = "chorus_mix"]
    pub chorus_mix: FloatParam,

    // Delay
    #[id = "delay_bypass"]
    pub delay_bypass: BoolParam,
    #[id = "delay_time"]
    pub delay_time: FloatParam,
    #[id = "delay_fb"]
    pub delay_feedback: FloatParam,
    #[id = "delay_mix"]
    pub delay_mix: FloatParam,

    // Reverb
    #[id = "rev_bypass"]
    pub reverb_bypass: BoolParam,
    #[id = "rev_size"]
    pub reverb_size: FloatParam,
    #[id = "rev_damp"]
    pub reverb_damping: FloatParam,
    #[id = "rev_mix"]
    pub reverb_mix: FloatParam,

    // Master
    #[id = "master_gain"]
    pub master_gain: FloatParam,

    // Global Instrument Shaper (11 new parameters -> 14 shaping + 2 volume in top 2x8 bank)
    #[id = "inst_attack"]
    pub inst_attack: FloatParam,
    #[id = "inst_cutoff"]
    pub inst_cutoff: FloatParam,
    #[id = "inst_reso"]
    pub inst_reso: FloatParam,
    #[id = "inst_bass"]
    pub inst_bass: FloatParam,
    #[id = "inst_vibrato"]
    pub inst_vibrato: FloatParam,
    #[id = "inst_tremolo"]
    pub inst_tremolo: FloatParam,
    #[id = "inst_mod_rate"]
    pub inst_mod_rate: FloatParam,
    #[id = "inst_air"]
    pub inst_air: FloatParam,
    #[id = "inst_width"]
    pub inst_width: FloatParam,
    #[id = "inst_sub"]
    pub inst_sub: FloatParam,
    #[id = "inst_crush"]
    pub inst_crush: FloatParam,
}

impl Default for KettenParams {
    fn default() -> Self {
        Self {
            editor_state: EguiState::from_size(1080, 740),
            mapping_json: Arc::new(Mutex::new(MappingConfig::default().to_json())),
            last_ir_path: Arc::new(Mutex::new(String::new())),
            last_sf2_path: Arc::new(Mutex::new(String::new())),
            last_sample_path: Arc::new(Mutex::new(String::new())),

            source: EnumParam::new("Bron", SoundSource::Piano),

            piano_brightness: FloatParam::new(
                "Piano Helder",
                0.65,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_value_to_string(formatters::v2s_f32_percentage(0)),

            piano_hammer: FloatParam::new(
                "Piano Hamer",
                0.45,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_value_to_string(formatters::v2s_f32_percentage(0)),

            piano_release: FloatParam::new(
                "Piano Release",
                0.85,
                FloatRange::Skewed {
                    min: 0.08,
                    max: 3.5,
                    factor: FloatRange::skew_factor(-1.2),
                },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_unit(" s")
            .with_value_to_string(formatters::v2s_f32_rounded(2)),

            piano_level: FloatParam::new(
                "Piano Volume",
                0.80,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_value_to_string(formatters::v2s_f32_percentage(0)),

            drive_bypass: BoolParam::new("Drive Bypass", true),
            drive_amount: FloatParam::new(
                "Drive",
                0.25,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_value_to_string(formatters::v2s_f32_percentage(0)),
            drive_tone: FloatParam::new(
                "Drive Tone",
                0.60,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_value_to_string(formatters::v2s_f32_percentage(0)),

            ir_bypass: BoolParam::new("IR Bypass", false),
            ir_mix: FloatParam::new("IR Mix", 0.45, FloatRange::Linear { min: 0.0, max: 1.0 })
                .with_smoother(SmoothingStyle::Linear(12.0))
                .with_value_to_string(formatters::v2s_f32_percentage(0)),
            ir_lowcut: FloatParam::new(
                "IR LowCut",
                80.0,
                FloatRange::Skewed {
                    min: 20.0,
                    max: 1000.0,
                    factor: FloatRange::skew_factor(-1.8),
                },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_unit(" Hz")
            .with_value_to_string(formatters::v2s_f32_rounded(0)),
            ir_highcut: FloatParam::new(
                "IR HighCut",
                12_000.0,
                FloatRange::Skewed {
                    min: 1000.0,
                    max: 20_000.0,
                    factor: FloatRange::skew_factor(-1.5),
                },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_unit(" Hz")
            .with_value_to_string(formatters::v2s_f32_rounded(0)),

            chorus_bypass: BoolParam::new("Chorus Bypass", true),
            chorus_rate: FloatParam::new(
                "Chorus Rate",
                1.1,
                FloatRange::Skewed {
                    min: 0.1,
                    max: 5.0,
                    factor: FloatRange::skew_factor(-1.0),
                },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_unit(" Hz")
            .with_value_to_string(formatters::v2s_f32_rounded(2)),
            chorus_depth: FloatParam::new(
                "Chorus Depth",
                0.45,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_value_to_string(formatters::v2s_f32_percentage(0)),
            chorus_mix: FloatParam::new(
                "Chorus Mix",
                0.0,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_value_to_string(formatters::v2s_f32_percentage(0)),

            delay_bypass: BoolParam::new("Delay Bypass", true),
            delay_time: FloatParam::new(
                "Delay Tijd",
                340.0,
                FloatRange::Skewed {
                    min: 20.0,
                    max: 1200.0,
                    factor: FloatRange::skew_factor(-1.0),
                },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_unit(" ms")
            .with_value_to_string(formatters::v2s_f32_rounded(0)),
            delay_feedback: FloatParam::new(
                "Delay Fdbk",
                0.35,
                FloatRange::Linear { min: 0.0, max: 0.9 },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_value_to_string(formatters::v2s_f32_percentage(0)),
            delay_mix: FloatParam::new(
                "Delay Mix",
                0.0,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_value_to_string(formatters::v2s_f32_percentage(0)),

            reverb_bypass: BoolParam::new("Reverb Bypass", false),
            reverb_size: FloatParam::new(
                "Reverb Size",
                0.58,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_value_to_string(formatters::v2s_f32_percentage(0)),
            reverb_damping: FloatParam::new(
                "Reverb Damp",
                0.45,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_value_to_string(formatters::v2s_f32_percentage(0)),
            reverb_mix: FloatParam::new(
                "Reverb Mix",
                0.22,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_value_to_string(formatters::v2s_f32_percentage(0)),

            master_gain: FloatParam::new(
                "Master Gain",
                util::db_to_gain(0.0),
                FloatRange::Skewed {
                    min: util::db_to_gain(-30.0),
                    max: util::db_to_gain(12.0),
                    factor: FloatRange::gain_skew_factor(-30.0, 12.0),
                },
            )
            .with_smoother(SmoothingStyle::Logarithmic(25.0))
            .with_unit(" dB")
            .with_value_to_string(formatters::v2s_f32_gain_to_db(1))
            .with_string_to_value(formatters::s2v_f32_gain_to_db()),

            inst_attack: FloatParam::new(
                "Attack",
                0.0,
                FloatRange::Skewed {
                    min: 0.0,
                    max: 0.8,
                    factor: FloatRange::skew_factor(-1.5),
                },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_unit(" s")
            .with_value_to_string(formatters::v2s_f32_rounded(3)),

            inst_cutoff: FloatParam::new(
                "Filter",
                20_000.0,
                FloatRange::Skewed {
                    min: 80.0,
                    max: 20_000.0,
                    factor: FloatRange::skew_factor(-2.0),
                },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_unit(" Hz")
            .with_value_to_string(formatters::v2s_f32_rounded(0)),

            inst_reso: FloatParam::new(
                "Reso",
                0.0,
                FloatRange::Linear { min: 0.0, max: 0.90 },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_value_to_string(formatters::v2s_f32_percentage(0)),

            inst_bass: FloatParam::new(
                "Bass EQ",
                0.0,
                FloatRange::Linear {
                    min: -12.0,
                    max: 12.0,
                },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_unit(" dB")
            .with_value_to_string(formatters::v2s_f32_rounded(1)),

            inst_vibrato: FloatParam::new(
                "Vibrato",
                0.0,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_value_to_string(formatters::v2s_f32_percentage(0)),

            inst_tremolo: FloatParam::new(
                "Tremolo",
                0.0,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_value_to_string(formatters::v2s_f32_percentage(0)),

            inst_mod_rate: FloatParam::new(
                "LFO Rate",
                4.5,
                FloatRange::Skewed {
                    min: 0.3,
                    max: 12.0,
                    factor: FloatRange::skew_factor(-1.0),
                },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_unit(" Hz")
            .with_value_to_string(formatters::v2s_f32_rounded(1)),

            inst_air: FloatParam::new(
                "Air EQ",
                0.0,
                FloatRange::Linear {
                    min: -12.0,
                    max: 12.0,
                },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_unit(" dB")
            .with_value_to_string(formatters::v2s_f32_rounded(1)),

            inst_width: FloatParam::new(
                "Breedte",
                1.0,
                FloatRange::Linear { min: 0.0, max: 2.0 },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_value_to_string(formatters::v2s_f32_percentage(0)),

            inst_sub: FloatParam::new(
                "Sub Oct",
                0.0,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_value_to_string(formatters::v2s_f32_percentage(0)),

            inst_crush: FloatParam::new(
                "Lo-Fi",
                0.0,
                FloatRange::Linear { min: 0.0, max: 1.0 },
            )
            .with_smoother(SmoothingStyle::Linear(12.0))
            .with_value_to_string(formatters::v2s_f32_percentage(0)),
        }
    }
}

impl KettenParams {
    pub fn float_param(&self, target: TargetParam) -> &FloatParam {
        match target {
            TargetParam::PianoBrightness => &self.piano_brightness,
            TargetParam::PianoHammer => &self.piano_hammer,
            TargetParam::PianoRelease => &self.piano_release,
            TargetParam::PianoLevel => &self.piano_level,
            TargetParam::DriveAmount => &self.drive_amount,
            TargetParam::DriveTone => &self.drive_tone,
            TargetParam::IrMix => &self.ir_mix,
            TargetParam::IrLowCut => &self.ir_lowcut,
            TargetParam::IrHighCut => &self.ir_highcut,
            TargetParam::ChorusRate => &self.chorus_rate,
            TargetParam::ChorusDepth => &self.chorus_depth,
            TargetParam::ChorusMix => &self.chorus_mix,
            TargetParam::DelayTime => &self.delay_time,
            TargetParam::DelayFeedback => &self.delay_feedback,
            TargetParam::DelayMix => &self.delay_mix,
            TargetParam::ReverbSize => &self.reverb_size,
            TargetParam::ReverbDamping => &self.reverb_damping,
            TargetParam::ReverbMix => &self.reverb_mix,
            TargetParam::MasterGain => &self.master_gain,
            TargetParam::InstAttack => &self.inst_attack,
            TargetParam::InstFilterCutoff => &self.inst_cutoff,
            TargetParam::InstFilterReso => &self.inst_reso,
            TargetParam::InstBass => &self.inst_bass,
            TargetParam::InstVibrato => &self.inst_vibrato,
            TargetParam::InstTremolo => &self.inst_tremolo,
            TargetParam::InstModRate => &self.inst_mod_rate,
            TargetParam::InstAir => &self.inst_air,
            TargetParam::InstWidth => &self.inst_width,
            TargetParam::InstSub => &self.inst_sub,
            TargetParam::InstCrush => &self.inst_crush,
        }
    }

    pub fn format_normalized(&self, target: TargetParam, norm: f32) -> String {
        let p = self.float_param(target);
        p.normalized_value_to_string(norm.clamp(0.0, 1.0), true)
    }

    pub fn format_value_short(&self, target: TargetParam, norm: f32) -> String {
        let p = self.float_param(target);
        let plain = p.preview_plain(norm.clamp(0.0, 1.0));
        let unit = p.unit();
        match target {
            TargetParam::PianoRelease => format!("{plain:.2}s"),
            TargetParam::InstAttack => {
                if plain < 0.002 {
                    "0ms".to_string()
                } else {
                    format!("{:.0}ms", plain * 1000.0)
                }
            }
            TargetParam::InstFilterCutoff => {
                if plain >= 1000.0 {
                    format!("{:.1}k", plain / 1000.0)
                } else {
                    format!("{plain:.0}Hz")
                }
            }
            TargetParam::IrLowCut | TargetParam::IrHighCut => {
                if plain >= 1000.0 {
                    format!("{:.1}kHz", plain / 1000.0)
                } else {
                    format!("{plain:.0}Hz")
                }
            }
            TargetParam::ChorusRate => format!("{plain:.2}Hz"),
            TargetParam::InstModRate => format!("{plain:.1}Hz"),
            TargetParam::DelayTime => format!("{plain:.0}ms"),
            TargetParam::InstBass | TargetParam::InstAir => format!("{plain:+.1}dB"),
            TargetParam::InstWidth => format!("{:.0}%", plain * 100.0),
            TargetParam::MasterGain => {
                let db = util::gain_to_db(plain);
                if db <= -29.9 {
                    "-inf".to_string()
                } else {
                    format!("{db:+.1}dB")
                }
            }
            _ => {
                if unit.is_empty() {
                    format!("{:.0}%", norm.clamp(0.0, 1.0) * 100.0)
                } else {
                    format!("{plain:.1}{unit}")
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_float_params_smoothed_start_at_default_not_zero() {
        let params = KettenParams::default();
        for &target in TargetParam::ALL {
            let p = params.float_param(target);
            p.smoothed.reset(p.modulated_plain_value());
            let smoothed_val = p.smoothed.next();
            let expected = p.default_plain_value();
            assert!(
                (smoothed_val - expected).abs() < 1e-4,
                "Param {:?}: expected smoothed {expected}, got {smoothed_val}",
                target
            );
        }
        assert!(params.piano_level.smoothed.next() > 0.7);
        assert!(params.piano_brightness.smoothed.next() > 0.5);
        assert!(params.master_gain.smoothed.next() > 0.9);
        assert!(params.ir_highcut.smoothed.next() > 10_000.0);
    }
}
