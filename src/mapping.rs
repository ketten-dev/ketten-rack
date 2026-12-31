use crate::a49;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub const NUM_TARGET_PARAMS: usize = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TargetParam {
    PianoBrightness,
    PianoHammer,
    PianoRelease,
    PianoLevel,
    DriveAmount,
    DriveTone,
    IrMix,
    IrLowCut,
    IrHighCut,
    ChorusRate,
    ChorusDepth,
    ChorusMix,
    DelayTime,
    DelayFeedback,
    DelayMix,
    ReverbSize,
    ReverbDamping,
    ReverbMix,
    MasterGain,
    // Global Instrument Shaper (11 new parameters -> 14 shaping + 2 volume in top 2x8 bank)
    InstAttack,
    InstFilterCutoff,
    InstFilterReso,
    InstBass,
    InstVibrato,
    InstTremolo,
    InstModRate,
    InstAir,
    InstWidth,
    InstSub,
    InstCrush,
}

impl TargetParam {
    pub const ALL: &[TargetParam] = &[
        Self::PianoBrightness,
        Self::PianoHammer,
        Self::PianoRelease,
        Self::PianoLevel,
        Self::DriveAmount,
        Self::DriveTone,
        Self::IrMix,
        Self::IrLowCut,
        Self::IrHighCut,
        Self::ChorusRate,
        Self::ChorusDepth,
        Self::ChorusMix,
        Self::DelayTime,
        Self::DelayFeedback,
        Self::DelayMix,
        Self::ReverbSize,
        Self::ReverbDamping,
        Self::ReverbMix,
        Self::MasterGain,
        Self::InstAttack,
        Self::InstFilterCutoff,
        Self::InstFilterReso,
        Self::InstBass,
        Self::InstVibrato,
        Self::InstTremolo,
        Self::InstModRate,
        Self::InstAir,
        Self::InstWidth,
        Self::InstSub,
        Self::InstCrush,
    ];

    /// Curated default Guided Learn order matching the physical feel of the A49 8 knobs + Shift 8 knobs.
    pub const GUIDED_ORDER: &[TargetParam] = &[
        Self::PianoBrightness,
        Self::PianoHammer,
        Self::InstAttack,
        Self::PianoRelease,
        Self::InstFilterCutoff,
        Self::InstFilterReso,
        Self::InstBass,
        Self::PianoLevel,
        Self::InstVibrato,
        Self::InstTremolo,
        Self::InstModRate,
        Self::InstAir,
        Self::InstWidth,
        Self::InstSub,
        Self::InstCrush,
        Self::MasterGain,
    ];

    pub fn index(self) -> usize {
        match self {
            Self::PianoBrightness => 0,
            Self::PianoHammer => 1,
            Self::PianoRelease => 2,
            Self::PianoLevel => 3,
            Self::DriveAmount => 4,
            Self::DriveTone => 5,
            Self::IrMix => 6,
            Self::IrLowCut => 7,
            Self::IrHighCut => 8,
            Self::ChorusRate => 9,
            Self::ChorusDepth => 10,
            Self::ChorusMix => 11,
            Self::DelayTime => 12,
            Self::DelayFeedback => 13,
            Self::DelayMix => 14,
            Self::ReverbSize => 15,
            Self::ReverbDamping => 16,
            Self::ReverbMix => 17,
            Self::MasterGain => 18,
            Self::InstAttack => 19,
            Self::InstFilterCutoff => 20,
            Self::InstFilterReso => 21,
            Self::InstBass => 22,
            Self::InstVibrato => 23,
            Self::InstTremolo => 24,
            Self::InstModRate => 25,
            Self::InstAir => 26,
            Self::InstWidth => 27,
            Self::InstSub => 28,
            Self::InstCrush => 29,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::PianoBrightness => "Piano Helder",
            Self::PianoHammer => "Piano Hamer",
            Self::PianoRelease => "Piano Release",
            Self::PianoLevel => "Inst Volume",
            Self::DriveAmount => "Drive",
            Self::DriveTone => "Drive Tone",
            Self::IrMix => "IR Mix",
            Self::IrLowCut => "IR LowCut",
            Self::IrHighCut => "IR HighCut",
            Self::ChorusRate => "Chorus Rate",
            Self::ChorusDepth => "Chorus Depth",
            Self::ChorusMix => "Chorus Mix",
            Self::DelayTime => "Delay Tijd",
            Self::DelayFeedback => "Delay Fdbk",
            Self::DelayMix => "Delay Mix",
            Self::ReverbSize => "Reverb Size",
            Self::ReverbDamping => "Reverb Damp",
            Self::ReverbMix => "Reverb Mix",
            Self::MasterGain => "Master Gain",
            Self::InstAttack => "Attack",
            Self::InstFilterCutoff => "Filter",
            Self::InstFilterReso => "Reso",
            Self::InstBass => "Bass EQ",
            Self::InstVibrato => "Vibrato",
            Self::InstTremolo => "Tremolo",
            Self::InstModRate => "LFO Rate",
            Self::InstAir => "Air EQ",
            Self::InstWidth => "Breedte",
            Self::InstSub => "Sub Oct",
            Self::InstCrush => "Lo-Fi",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::PianoBrightness => "Draai de knop voor Helderheid / Tone (bijv. K1)",
            Self::PianoHammer => "Draai de knop voor Hamer / Character (bijv. K2)",
            Self::PianoRelease => "Draai de knop voor Release (bijv. K4)",
            Self::PianoLevel => "Draai de knop voor Instrument Volume (bijv. K8)",
            Self::DriveAmount => "Draai de knop voor Overdrive / Saturation",
            Self::DriveTone => "Draai de knop voor Drive Tone",
            Self::IrMix => "Draai de knop voor Valeton GP-5 IR Mix",
            Self::IrLowCut => "Draai de knop voor IR Low Cut filter",
            Self::IrHighCut => "Draai de knop voor IR High Cut filter",
            Self::ChorusRate => "Draai de knop voor Chorus snelheid",
            Self::ChorusDepth => "Draai de knop voor Chorus diepte",
            Self::ChorusMix => "Draai de knop voor Chorus Mix",
            Self::DelayTime => "Draai de knop voor Delay tijd",
            Self::DelayFeedback => "Draai de knop voor Delay feedback",
            Self::DelayMix => "Draai de knop voor Delay Mix",
            Self::ReverbSize => "Draai de knop voor Reverb grootte",
            Self::ReverbDamping => "Draai de knop voor Reverb demping",
            Self::ReverbMix => "Draai de knop voor Reverb Mix",
            Self::MasterGain => "Draai de knop voor Master Volume (bijv. Shift+K8)",
            Self::InstAttack => "Draai de knop voor Attack Swell (bijv. K3)",
            Self::InstFilterCutoff => "Draai de knop voor Filter Cutoff (bijv. K5)",
            Self::InstFilterReso => "Draai de knop voor Filter Resonantie (bijv. K6)",
            Self::InstBass => "Draai de knop voor Bass Shelf EQ (bijv. K7)",
            Self::InstVibrato => "Draai de knop voor Vibrato (bijv. Shift+K1)",
            Self::InstTremolo => "Draai de knop voor Tremolo (bijv. Shift+K2)",
            Self::InstModRate => "Draai de knop voor LFO snelheid (bijv. Shift+K3)",
            Self::InstAir => "Draai de knop voor Air High-Shelf EQ (bijv. Shift+K4)",
            Self::InstWidth => "Draai de knop voor Stereo Breedte (bijv. Shift+K5)",
            Self::InstSub => "Draai de knop voor Sub-Octaaf laag (bijv. Shift+K6)",
            Self::InstCrush => "Draai de knop voor Lo-Fi Bitcrush (bijv. Shift+K7)",
        }
    }

    pub fn default_norm(self) -> f32 {
        match self {
            Self::PianoBrightness => 0.65,
            Self::PianoHammer => 0.45,
            Self::PianoRelease => 0.25,
            Self::PianoLevel => 0.80,
            Self::DriveAmount => 0.25,
            Self::DriveTone => 0.60,
            Self::IrMix => 0.45,
            Self::IrLowCut => 0.12,
            Self::IrHighCut => 0.82,
            Self::ChorusRate => 0.25,
            Self::ChorusDepth => 0.45,
            Self::ChorusMix => 0.0,
            Self::DelayTime => 0.30,
            Self::DelayFeedback => 0.35,
            Self::DelayMix => 0.0,
            Self::ReverbSize => 0.58,
            Self::ReverbDamping => 0.45,
            Self::ReverbMix => 0.22,
            Self::MasterGain => 0.72,
            Self::InstAttack => 0.0,
            Self::InstFilterCutoff => 1.0,
            Self::InstFilterReso => 0.0,
            Self::InstBass => 0.5,
            Self::InstVibrato => 0.0,
            Self::InstTremolo => 0.0,
            Self::InstModRate => 0.36,
            Self::InstAir => 0.5,
            Self::InstWidth => 0.5,
            Self::InstSub => 0.0,
            Self::InstCrush => 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ControlSource {
    A49Knob { slot: u8, shifted: bool },
    A49Button { id: u8 },
    A49Encoder4D,
    MidiCc { channel: u8, cc: u8 },
}

impl ControlSource {
    pub fn badge(self) -> String {
        match self {
            Self::A49Knob { slot, shifted: false } => format!("K{}", slot + 1),
            Self::A49Knob { slot, shifted: true } => format!("SK{}", slot + 1),
            Self::A49Button { id } => a49::button_name(id).to_string(),
            Self::A49Encoder4D => "4D".to_string(),
            Self::MidiCc { cc, .. } => format!("CC{cc}"),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ParamMapping {
    pub target: TargetParam,
    pub source: ControlSource,
    pub min: f32,
    pub max: f32,
    pub invert: bool,
    pub sensitivity: f32,
}

fn default_encoder_sensitivity() -> f32 {
    0.0025
}

fn default_touch_deadzone() -> u8 {
    4
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KnobFilterResult {
    /// Capacitive touch/brush inside deadzone — show current value on OLED without changing it.
    PeekOnly,
    /// Intentional turn past deadzone — emit delta to update the parameter.
    Move(f32),
}

#[derive(Clone, Debug)]
struct KnobSlotFilter {
    accum: i32,
    unlocked: bool,
    last_tick: Option<Instant>,
}

impl Default for KnobSlotFilter {
    fn default() -> Self {
        Self {
            accum: 0,
            unlocked: false,
            last_tick: None,
        }
    }
}

/// Filters capacitive touch / micro-jitter from detentless Komplete Kontrol A49 encoders.
/// Requires `deadzone` consecutive same-direction ticks before unlocking a knob; re-locks after 280 ms idle.
pub struct KnobTouchFilter {
    slots: [KnobSlotFilter; 16],
}

impl Default for KnobTouchFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl KnobTouchFilter {
    pub fn new() -> Self {
        Self {
            slots: std::array::from_fn(|_| KnobSlotFilter::default()),
        }
    }

    pub fn filter_turn(
        &mut self,
        slot: u8,
        shifted: bool,
        delta: f32,
        deadzone: u8,
    ) -> KnobFilterResult {
        let idx = ((shifted as usize) * 8 + (slot.min(7) as usize)).min(15);
        let st = &mut self.slots[idx];
        let now = Instant::now();

        if let Some(prev) = st.last_tick {
            if now.duration_since(prev) > Duration::from_millis(280) {
                st.unlocked = false;
                st.accum = 0;
            }
        }
        st.last_tick = Some(now);

        if deadzone == 0 || st.unlocked {
            st.unlocked = true;
            return KnobFilterResult::Move(delta);
        }

        let dir = if delta > 0.0 {
            1
        } else if delta < 0.0 {
            -1
        } else {
            0
        };
        if dir == 0 {
            return KnobFilterResult::PeekOnly;
        }

        // Reset accumulator if direction reverses while locked so ±1 jitter never unlocks!
        if (st.accum > 0 && dir < 0) || (st.accum < 0 && dir > 0) {
            st.accum = dir;
        } else {
            st.accum += dir;
        }

        if st.accum.unsigned_abs() >= deadzone as u32 {
            st.unlocked = true;
            st.accum = 0;
            KnobFilterResult::Move(delta)
        } else {
            KnobFilterResult::PeekOnly
        }
    }
}

impl ParamMapping {
    pub fn new(target: TargetParam, source: ControlSource) -> Self {
        Self {
            target,
            source,
            min: 0.0,
            max: 1.0,
            invert: false,
            sensitivity: default_encoder_sensitivity(),
        }
    }

    pub fn apply_absolute(&self, raw_0_to_1: f32) -> f32 {
        let mut t = raw_0_to_1.clamp(0.0, 1.0);
        if self.invert {
            t = 1.0 - t;
        }
        (self.min + (self.max - self.min) * t).clamp(0.0, 1.0)
    }

    pub fn apply_relative(&self, current_norm: f32, delta_step: f32) -> f32 {
        self.apply_relative_with_scale(current_norm, delta_step, self.sensitivity)
    }

    pub fn apply_relative_with_scale(&self, current_norm: f32, delta_step: f32, step_size: f32) -> f32 {
        let sign = if self.invert { -1.0 } else { 1.0 };
        let lo = self.min.min(self.max).clamp(0.0, 1.0);
        let hi = self.min.max(self.max).clamp(0.0, 1.0);
        (current_norm + delta_step * sign * step_size.clamp(0.001, 0.1)).clamp(lo, hi)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum TargetAction {
    ReaperOsc { label: String, osc_addr: String, value: Option<f32> },
    NextIr,
    PrevIr,
    NextSf2Preset,
    PrevSf2Preset,
    ToggleIrBypass,
    ToggleReverbBypass,
    ToggleDriveBypass,
    ToggleChorusBypass,
    ToggleDelayBypass,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ButtonMapping {
    pub button_id: u8,
    pub action: TargetAction,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MappingConfig {
    pub profile_name: String,
    pub osc_enabled: bool,
    pub osc_target: String,
    #[serde(default = "default_encoder_sensitivity")]
    pub encoder_sensitivity: f32,
    #[serde(default = "default_touch_deadzone")]
    pub touch_deadzone: u8,
    pub knob_mappings: Vec<ParamMapping>,
    pub button_mappings: Vec<ButtonMapping>,
}

impl Default for MappingConfig {
    fn default() -> Self {
        let knob_pairs: &[(u8, bool, TargetParam)] = &[
            // Unshifted Bank: K1..K8 -> Top row (7 Klank + Instrument Volume)
            (0, false, TargetParam::PianoBrightness),
            (1, false, TargetParam::PianoHammer),
            (2, false, TargetParam::InstAttack),
            (3, false, TargetParam::PianoRelease),
            (4, false, TargetParam::InstFilterCutoff),
            (5, false, TargetParam::InstFilterReso),
            (6, false, TargetParam::InstBass),
            (7, false, TargetParam::PianoLevel),
            // Shifted Bank: SK1..SK8 -> Bottom row (7 Modulatie/Kleur + Master Volume)
            (0, true, TargetParam::InstVibrato),
            (1, true, TargetParam::InstTremolo),
            (2, true, TargetParam::InstModRate),
            (3, true, TargetParam::InstAir),
            (4, true, TargetParam::InstWidth),
            (5, true, TargetParam::InstSub),
            (6, true, TargetParam::InstCrush),
            (7, true, TargetParam::MasterGain),
        ];

        let knob_mappings = knob_pairs
            .iter()
            .map(|&(slot, shifted, target)| {
                ParamMapping::new(target, ControlSource::A49Knob { slot, shifted })
            })
            .collect();

        let button_mappings = vec![
            ButtonMapping {
                button_id: a49::BTN_PLAY,
                action: TargetAction::ReaperOsc {
                    label: "Play".to_string(),
                    osc_addr: "/play".to_string(),
                    value: Some(1.0),
                },
            },
            ButtonMapping {
                button_id: a49::BTN_STOP,
                action: TargetAction::ReaperOsc {
                    label: "Stop".to_string(),
                    osc_addr: "/stop".to_string(),
                    value: Some(1.0),
                },
            },
            ButtonMapping {
                button_id: a49::BTN_REC,
                action: TargetAction::ReaperOsc {
                    label: "Record".to_string(),
                    osc_addr: "/record".to_string(),
                    value: Some(1.0),
                },
            },
            ButtonMapping {
                button_id: a49::BTN_RESTART,
                action: TargetAction::ReaperOsc {
                    label: "Naar start".to_string(),
                    osc_addr: "/action/40042".to_string(),
                    value: None,
                },
            },
            ButtonMapping {
                button_id: a49::BTN_LOOP,
                action: TargetAction::ReaperOsc {
                    label: "Loop".to_string(),
                    osc_addr: "/repeat".to_string(),
                    value: Some(1.0),
                },
            },
            ButtonMapping {
                button_id: a49::BTN_METRO,
                action: TargetAction::ReaperOsc {
                    label: "Metronoom".to_string(),
                    osc_addr: "/click".to_string(),
                    value: Some(1.0),
                },
            },
            ButtonMapping {
                button_id: a49::BTN_TEMPO,
                action: TargetAction::ReaperOsc {
                    label: "Tap Tempo".to_string(),
                    osc_addr: "/action/1134".to_string(),
                    value: None,
                },
            },
            ButtonMapping {
                button_id: a49::BTN_UNDO,
                action: TargetAction::ReaperOsc {
                    label: "Undo".to_string(),
                    osc_addr: "/action/40029".to_string(),
                    value: None,
                },
            },
            ButtonMapping {
                button_id: a49::BTN_REDO,
                action: TargetAction::ReaperOsc {
                    label: "Redo".to_string(),
                    osc_addr: "/action/40030".to_string(),
                    value: None,
                },
            },
            ButtonMapping {
                button_id: a49::BTN_QUANTIZE,
                action: TargetAction::ReaperOsc {
                    label: "Quantize".to_string(),
                    osc_addr: "/action/40728".to_string(),
                    value: None,
                },
            },
            ButtonMapping {
                button_id: a49::BTN_AUTO,
                action: TargetAction::ReaperOsc {
                    label: "Auto Latch".to_string(),
                    osc_addr: "/action/40074".to_string(),
                    value: None,
                },
            },
            ButtonMapping {
                button_id: a49::BTN_CLEAR,
                action: TargetAction::ReaperOsc {
                    label: "Clear".to_string(),
                    osc_addr: "/action/40006".to_string(),
                    value: None,
                },
            },
            ButtonMapping {
                button_id: a49::BTN_ENCODER_PRESS,
                action: TargetAction::NextIr,
            },
        ];

        Self {
            profile_name: "Standaard A49 (Ketten)".to_string(),
            osc_enabled: true,
            osc_target: "127.0.0.1:8000".to_string(),
            encoder_sensitivity: default_encoder_sensitivity(),
            touch_deadzone: default_touch_deadzone(),
            knob_mappings,
            button_mappings,
        }
    }
}

impl MappingConfig {
    pub fn find_for_target(&self, target: TargetParam) -> Option<&ParamMapping> {
        self.knob_mappings.iter().find(|m| m.target == target)
    }

    pub fn find_for_target_mut(&mut self, target: TargetParam) -> Option<&mut ParamMapping> {
        self.knob_mappings.iter_mut().find(|m| m.target == target)
    }

    pub fn find_for_slot(&self, slot: u8, shifted: bool) -> Option<&ParamMapping> {
        self.knob_mappings
            .iter()
            .find(|m| m.source == ControlSource::A49Knob { slot, shifted })
    }

    pub fn bind(&mut self, target: TargetParam, source: ControlSource) {
        // Remove previous mapping using the same physical control OR targeting the same param
        self.knob_mappings
            .retain(|m| m.target != target && m.source != source);
        self.knob_mappings.push(ParamMapping::new(target, source));
    }

    pub fn unmap_target(&mut self, target: TargetParam) {
        self.knob_mappings.retain(|m| m.target != target);
    }

    pub fn find_button(&self, btn_id: u8) -> Option<&ButtonMapping> {
        self.button_mappings.iter().find(|b| b.button_id == btn_id)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn from_json(s: &str) -> Result<Self, String> {
        serde_json::from_str(s).map_err(|e| format!("Ongeldig profiel JSON: {e}"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LearnState {
    Idle,
    SingleParam(TargetParam),
    GuidedSequence {
        queue: Vec<TargetParam>,
        index: usize,
    },
}

pub struct LearnController {
    pub state: LearnState,
    last_bound_source: Option<ControlSource>,
    last_bound_at: Option<Instant>,
    pending_source: Option<ControlSource>,
    pending_ticks: u8,
    pending_at: Option<Instant>,
    pub last_feedback: String,
}

impl Default for LearnController {
    fn default() -> Self {
        Self {
            state: LearnState::Idle,
            last_bound_source: None,
            last_bound_at: None,
            pending_source: None,
            pending_ticks: 0,
            pending_at: None,
            last_feedback: String::new(),
        }
    }
}

impl LearnController {
    pub fn start_single(&mut self, target: TargetParam) {
        self.state = LearnState::SingleParam(target);
        self.last_bound_source = None;
        self.last_bound_at = None;
        self.pending_source = None;
        self.pending_ticks = 0;
        self.pending_at = None;
        self.last_feedback = format!("Draai knop stevig voor {}...", target.label());
    }

    pub fn start_guided(&mut self, queue: Vec<TargetParam>) {
        if queue.is_empty() {
            self.state = LearnState::Idle;
            return;
        }
        self.state = LearnState::GuidedSequence { queue, index: 0 };
        self.last_bound_source = None;
        self.last_bound_at = None;
        self.pending_source = None;
        self.pending_ticks = 0;
        self.pending_at = None;
        if let Some(t) = self.current_target() {
            self.last_feedback = format!("Stap 1: {}", t.hint());
        }
    }

    pub fn stop(&mut self) {
        self.state = LearnState::Idle;
        self.last_bound_source = None;
        self.last_bound_at = None;
        self.pending_source = None;
        self.pending_ticks = 0;
        self.pending_at = None;
    }

    pub fn skip(&mut self) {
        if let LearnState::GuidedSequence { queue, index } = &mut self.state {
            if *index + 1 < queue.len() {
                *index += 1;
                self.last_bound_source = None;
                self.pending_source = None;
                self.pending_ticks = 0;
                self.last_feedback = format!("Overgeslagen -> {}", queue[*index].label());
            } else {
                self.state = LearnState::Idle;
                self.last_feedback = "Guided Learn afgerond!".to_string();
            }
        }
    }

    pub fn prev(&mut self) {
        if let LearnState::GuidedSequence { index, .. } = &mut self.state {
            if *index > 0 {
                *index -= 1;
                self.last_bound_source = None;
                self.pending_source = None;
                self.pending_ticks = 0;
            }
        }
    }

    pub fn current_target(&self) -> Option<TargetParam> {
        match &self.state {
            LearnState::Idle => None,
            LearnState::SingleParam(t) => Some(*t),
            LearnState::GuidedSequence { queue, index } => queue.get(*index).copied(),
        }
    }

    pub fn progress(&self) -> Option<(usize, usize)> {
        match &self.state {
            LearnState::GuidedSequence { queue, index } => Some((*index + 1, queue.len())),
            _ => None,
        }
    }

    /// Attempts to bind `source` if Learn is active.
    /// - For detentless A49 encoders, requires 6 deliberate ticks on the same knob within 600 ms
    ///   so accidentally brushing a capacitive knob never triggers a false bind.
    /// - Respects a 450 ms cooldown for the same source after binding.
    pub fn try_capture(&mut self, config: &mut MappingConfig, source: ControlSource) -> Option<TargetParam> {
        let target = self.current_target()?;
        if let (Some(prev), Some(at)) = (self.last_bound_source, self.last_bound_at) {
            if prev == source && at.elapsed() < Duration::from_millis(450) {
                return None;
            }
        }

        let required_ticks: u8 = match source {
            ControlSource::A49Knob { .. } => 6,
            ControlSource::MidiCc { .. } => 2,
            _ => 1,
        };
        if required_ticks > 1 {
            let fresh = self
                .pending_at
                .map(|t| t.elapsed() > Duration::from_millis(600))
                .unwrap_or(true);
            if self.pending_source == Some(source) && !fresh {
                self.pending_ticks = self.pending_ticks.saturating_add(1);
            } else {
                self.pending_source = Some(source);
                self.pending_ticks = 1;
            }
            self.pending_at = Some(Instant::now());
            if self.pending_ticks < required_ticks {
                self.last_feedback = format!(
                    "Draai door... {} ({}/{})",
                    source.badge(),
                    self.pending_ticks,
                    required_ticks
                );
                return None;
            }
        }

        self.pending_source = None;
        self.pending_ticks = 0;
        self.pending_at = None;
        config.bind(target, source);
        self.last_bound_source = Some(source);
        self.last_bound_at = Some(Instant::now());
        self.last_feedback = format!("OK: {} -> {}", target.label(), source.badge());

        match &mut self.state {
            LearnState::SingleParam(_) => {
                self.state = LearnState::Idle;
            }
            LearnState::GuidedSequence { queue, index } => {
                if *index + 1 < queue.len() {
                    *index += 1;
                } else {
                    self.state = LearnState::Idle;
                    self.last_feedback = "Alle knoppen gekoppeld!".to_string();
                }
            }
            LearnState::Idle => {}
        }

        Some(target)
    }
}

/// Lock-free bridge between A49/MIDI controller input, audio thread DSP, and `egui` ParamSetter.
/// Uses a controller-authority hold window so stale host reads never snap knobs back mid-turn.
pub struct ParamBridge {
    started_at: Instant,
    values: [AtomicU32; NUM_TARGET_PARAMS],
    last_host_norm: [AtomicU32; NUM_TARGET_PARAMS],
    last_ctrl_ms: [AtomicU64; NUM_TARGET_PARAMS],
    dirty_mask: AtomicU64,
}

impl Default for ParamBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl ParamBridge {
    pub fn new() -> Self {
        let defaults = std::array::from_fn(|i| {
            TargetParam::ALL
                .get(i)
                .map(|p| p.default_norm())
                .unwrap_or(0.5)
        });
        Self::from_defaults(defaults)
    }

    pub fn from_defaults(defaults: [f32; NUM_TARGET_PARAMS]) -> Self {
        let values = std::array::from_fn(|i| AtomicU32::new(defaults[i].clamp(0.0, 1.0).to_bits()));
        let last_host_norm =
            std::array::from_fn(|i| AtomicU32::new(defaults[i].clamp(0.0, 1.0).to_bits()));
        let last_ctrl_ms = std::array::from_fn(|_| AtomicU64::new(0));
        Self {
            started_at: Instant::now(),
            values,
            last_host_norm,
            last_ctrl_ms,
            dirty_mask: AtomicU64::new(0),
        }
    }

    #[inline]
    fn now_ms(&self) -> u64 {
        (self.started_at.elapsed().as_millis() as u64).max(1)
    }

    pub fn set_from_controller(&self, target: TargetParam, norm: f32) {
        let clamped = norm.clamp(0.0, 1.0);
        let idx = target.index();
        self.values[idx].store(clamped.to_bits(), Ordering::Relaxed);
        self.last_ctrl_ms[idx].store(self.now_ms(), Ordering::Release);
        self.dirty_mask.fetch_or(1u64 << idx, Ordering::Release);
    }

    /// Backwards-compatible alias for controller updates.
    pub fn set_normalized(&self, target: TargetParam, norm: f32) {
        self.set_from_controller(target, norm);
    }

    pub fn set_from_host_drag(&self, target: TargetParam, norm: f32) {
        let clamped = norm.clamp(0.0, 1.0);
        let idx = target.index();
        self.values[idx].store(clamped.to_bits(), Ordering::Relaxed);
        self.last_host_norm[idx].store(clamped.to_bits(), Ordering::Relaxed);
        self.last_ctrl_ms[idx].store(0, Ordering::Release);
    }

    pub fn get_normalized(&self, target: TargetParam) -> f32 {
        f32::from_bits(self.values[target.index()].load(Ordering::Relaxed)).clamp(0.0, 1.0)
    }

    pub fn is_controller_active(&self, target: TargetParam) -> bool {
        let idx = target.index();
        if (self.dirty_mask.load(Ordering::Acquire) & (1u64 << idx)) != 0 {
            return true;
        }
        let stamp = self.last_ctrl_ms[idx].load(Ordering::Acquire);
        if stamp == 0 {
            return false;
        }
        self.now_ms().saturating_sub(stamp) < 350
    }

    pub fn record_host_sync(&self, target: TargetParam, norm: f32) {
        self.last_host_norm[target.index()].store(norm.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn sync_from_host_if_changed(&self, target: TargetParam, host_norm: f32) {
        if self.is_controller_active(target) {
            return;
        }
        let idx = target.index();
        let clamped = host_norm.clamp(0.0, 1.0);
        let prev_host = f32::from_bits(self.last_host_norm[idx].load(Ordering::Relaxed));
        if (clamped - prev_host).abs() > 1e-4 {
            self.last_host_norm[idx].store(clamped.to_bits(), Ordering::Relaxed);
            self.values[idx].store(clamped.to_bits(), Ordering::Relaxed);
        }
    }

    pub fn take_dirty_mask(&self) -> u64 {
        self.dirty_mask.swap(0, Ordering::AcqRel)
    }

    pub fn clear_dirty_bit(&self, target: TargetParam) {
        self.dirty_mask
            .fetch_and(!(1u64 << target.index()), Ordering::Release);
    }

    pub fn is_dirty(&self, target: TargetParam) -> bool {
        (self.dirty_mask.load(Ordering::Acquire) & (1u64 << target.index())) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guided_learn_advances_and_debounces_same_control() {
        let mut cfg = MappingConfig::default();
        let mut learn = LearnController::default();
        learn.start_guided(vec![TargetParam::IrMix, TargetParam::ReverbMix]);

        assert_eq!(learn.current_target(), Some(TargetParam::IrMix));
        let k1 = ControlSource::A49Knob {
            slot: 3,
            shifted: false,
        };
        // First 5 ticks must NOT bind (prevents accidental capacitive brush!)
        for _ in 0..5 {
            assert_eq!(learn.try_capture(&mut cfg, k1), None);
        }
        assert_eq!(learn.try_capture(&mut cfg, k1), Some(TargetParam::IrMix));
        assert_eq!(learn.current_target(), Some(TargetParam::ReverbMix));

        // Same knob immediately should be debounced
        assert_eq!(learn.try_capture(&mut cfg, k1), None);

        // Different knob advances after 6 deliberate ticks
        let k2 = ControlSource::A49Knob {
            slot: 6,
            shifted: false,
        };
        for _ in 0..5 {
            assert_eq!(learn.try_capture(&mut cfg, k2), None);
        }
        assert_eq!(learn.try_capture(&mut cfg, k2), Some(TargetParam::ReverbMix));
        assert_eq!(learn.state, LearnState::Idle);
    }

    #[test]
    fn knob_touch_filter_ignores_touch_jitter_and_unlocks_on_deliberate_turn() {
        let mut f = KnobTouchFilter::new();
        // Alternating ±1 brush noise never unlocks the knob
        assert_eq!(f.filter_turn(0, false, 1.0, 4), KnobFilterResult::PeekOnly);
        assert_eq!(f.filter_turn(0, false, -1.0, 4), KnobFilterResult::PeekOnly);
        assert_eq!(f.filter_turn(0, false, 1.0, 4), KnobFilterResult::PeekOnly);
        assert_eq!(f.filter_turn(0, false, -1.0, 4), KnobFilterResult::PeekOnly);

        // 4 consecutive clockwise ticks unlock the knob cleanly
        assert_eq!(f.filter_turn(0, false, 1.0, 4), KnobFilterResult::PeekOnly);
        assert_eq!(f.filter_turn(0, false, 1.0, 4), KnobFilterResult::PeekOnly);
        assert_eq!(f.filter_turn(0, false, 1.0, 4), KnobFilterResult::PeekOnly);
        assert_eq!(f.filter_turn(0, false, 1.0, 4), KnobFilterResult::Move(1.0));
        // Subsequent turns pass straight through while unlocked
        assert_eq!(f.filter_turn(0, false, 1.0, 4), KnobFilterResult::Move(1.0));
    }

    #[test]
    fn mapping_min_max_and_invert_math() {
        let mut m = ParamMapping::new(
            TargetParam::IrMix,
            ControlSource::MidiCc { channel: 0, cc: 20 },
        );
        m.min = 0.2;
        m.max = 0.8;
        m.invert = true;

        assert!((m.apply_absolute(0.0) - 0.8).abs() < 1e-5);
        assert!((m.apply_absolute(1.0) - 0.2).abs() < 1e-5);
        assert!((m.apply_absolute(0.5) - 0.5).abs() < 1e-5);
    }

    #[test]
    fn mapping_config_json_roundtrip() {
        let cfg = MappingConfig::default();
        let json = cfg.to_json();
        let parsed = MappingConfig::from_json(&json).expect("Should deserialize default profile");
        assert_eq!(parsed.knob_mappings.len(), cfg.knob_mappings.len());
        assert_eq!(parsed.button_mappings.len(), cfg.button_mappings.len());
        assert_eq!(parsed.osc_target, "127.0.0.1:8000");
    }

    #[test]
    fn param_bridge_holds_controller_value_without_snapback() {
        let bridge = ParamBridge::new();
        let target = TargetParam::IrMix;
        bridge.set_from_controller(target, 0.77);

        // GUI drains dirty mask immediately (before REAPER has committed the change)
        let mask = bridge.take_dirty_mask();
        assert_ne!(mask & (1u64 << target.index()), 0);
        assert!(bridge.is_controller_active(target));

        // Audio thread reads stale host value 0.0 -> must NOT overwrite controller value!
        bridge.sync_from_host_if_changed(target, 0.0);
        assert!((bridge.get_normalized(target) - 0.77).abs() < 1e-5);
    }

    #[test]
    fn default_mapping_covers_16_top_knobs_across_k_and_sk() {
        let cfg = MappingConfig::default();
        assert_eq!(cfg.knob_mappings.len(), 16);
        for slot in 0..8u8 {
            assert!(
                cfg.find_for_slot(slot, false).is_some(),
                "Missing unshifted K{} mapping",
                slot + 1
            );
            assert!(
                cfg.find_for_slot(slot, true).is_some(),
                "Missing shifted SK{} mapping",
                slot + 1
            );
        }
        assert_eq!(
            cfg.find_for_slot(7, false).map(|m| m.target),
            Some(TargetParam::PianoLevel)
        );
        assert_eq!(
            cfg.find_for_slot(7, true).map(|m| m.target),
            Some(TargetParam::MasterGain)
        );
        assert_eq!(TargetParam::ALL.len(), NUM_TARGET_PARAMS);
    }
}
